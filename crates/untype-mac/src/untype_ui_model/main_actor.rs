//! `@MainActor` for the UI model: Swift's `Task { @MainActor in … }`,
//! `MainActor.run`, `Task.detached` and repeating timers.
//!
//! PORT-NOTE: a Swift task on the main actor runs every stretch between two
//! `await`s as one block of the main queue. [`MainActor::task`] does the
//! same: the future is polled in blocks sent through the hop (never on a
//! tokio thread), so its order against `dispatchToUI` blocks is Swift's, and
//! no other main-thread work runs inside a stretch. While it is polled, the
//! app's tokio runtime is entered, so what it awaits may use tokio.

use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Wake, Waker};

use futures_util::FutureExt as _;
use futures_util::future::BoxFuture;
use tokio::runtime::Handle;
use tokio::sync::oneshot;

use crate::main_queue::MainHop;

/// The main thread and the tokio runtime beside it.
#[derive(Clone)]
pub(crate) struct MainActor {
    hop: MainHop,
    runtime: Handle,
}

impl MainActor {
    pub fn new(hop: MainHop, runtime: Handle) -> Self {
        Self { hop, runtime }
    }

    pub fn runtime(&self) -> &Handle {
        &self.runtime
    }

    /// `dispatchToUI { … }`.
    pub fn dispatch(&self, work: impl FnOnce() + Send + 'static) {
        (self.hop)(Box::new(work));
    }

    /// `Task { … }` in a function of the main actor.
    pub fn task(&self, future: impl Future<Output = ()> + Send + 'static) {
        let task = Arc::new(MainTask {
            actor: self.clone(),
            future: Mutex::new(Some(future.boxed())),
            state: AtomicU8::new(IDLE),
        });
        task.wake();
    }

    /// `Task.detached { … }`.
    pub fn detached(&self, future: impl Future<Output = ()> + Send + 'static) {
        self.runtime.spawn(future);
    }

    /// `await` of a function that is not on the main actor, from one that
    /// is: it runs on the tokio runtime, the caller goes on here.
    pub async fn off_main<T: Send + 'static>(&self, future: impl Future<Output = T> + Send + 'static) -> T {
        self.runtime.spawn(future).await.expect("the task does not panic and is never aborted")
    }

    /// `await MainActor.run { … }`, and the call of a function of the main
    /// actor from outside it. None: the main thread is gone.
    pub async fn run<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        let (answer, result) = oneshot::channel();
        self.dispatch(move || {
            let _ = answer.send(work());
        });
        result.await.ok()
    }

    /// The same for an `async` function of the main actor.
    pub async fn run_async<T, F>(&self, work: impl FnOnce() -> F + Send + 'static) -> Option<T>
    where
        T: Send + 'static,
        F: Future<Output = T> + Send + 'static,
    {
        let (answer, result) = oneshot::channel();
        self.task(async move {
            let _ = answer.send(work().await);
        });
        result.await.ok()
    }
}

const IDLE: u8 = 0;
/// A block that polls the future is on its way to the main thread.
const SCHEDULED: u8 = 1;
const RUNNING: u8 = 2;
/// Woken while it was being polled.
const WOKEN: u8 = 3;

struct MainTask {
    actor: MainActor,
    future: Mutex<Option<BoxFuture<'static, ()>>>,
    state: AtomicU8,
}

impl MainTask {
    fn schedule(self: Arc<Self>) {
        let hop = self.actor.hop.clone();
        hop(Box::new(move || self.poll()));
    }

    fn poll(self: Arc<Self>) {
        self.state.store(RUNNING, Ordering::SeqCst);
        let waker = Waker::from(self.clone());
        let finished = {
            let _runtime = self.actor.runtime.enter();
            let mut slot = self.future.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(future) = slot.as_mut() else {
                return;
            };
            let finished = matches!(future.as_mut().poll(&mut Context::from_waker(&waker)), Poll::Ready(()));
            if finished {
                *slot = None;
            }
            finished
        };
        if finished {
            // Stays RUNNING or WOKEN: a late wake does nothing.
            return;
        }
        if self.state.compare_exchange(RUNNING, IDLE, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            self.state.store(SCHEDULED, Ordering::SeqCst);
            self.schedule();
        }
    }
}

impl Wake for MainTask {
    fn wake(self: Arc<Self>) {
        loop {
            match self.state.load(Ordering::SeqCst) {
                IDLE => {
                    if self.state.compare_exchange(IDLE, SCHEDULED, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                        self.schedule();
                        return;
                    }
                }
                RUNNING => {
                    if self.state.compare_exchange(RUNNING, WOKEN, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                        return;
                    }
                }
                _ => return,
            }
        }
    }
}

/// A flag that stands for `Task.cancel()` / `Timer.invalidate()`.
#[derive(Clone, Default)]
pub(crate) struct Cancellation(Arc<AtomicBool>);

impl Cancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::time::Duration;

    type Blocks = Arc<Mutex<VecDeque<Box<dyn FnOnce() + Send>>>>;

    fn queue() -> (Blocks, MainHop) {
        let blocks = Blocks::default();
        let sent = blocks.clone();
        (blocks, Arc::new(move |block| sent.lock().unwrap().push_back(block)))
    }

    /// Runs what is in the queue, in order; the thread is the main thread.
    fn drain(blocks: &Blocks) {
        loop {
            let Some(block) = blocks.lock().unwrap().pop_front() else { return };
            block();
        }
    }

    #[test]
    fn a_task_runs_in_blocks_of_the_main_queue_and_in_order() {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let (blocks, hop) = queue();
        let actor = MainActor::new(hop, runtime.handle().clone());
        let log = Arc::new(Mutex::new(Vec::<String>::new()));
        let main = std::thread::current().id();
        let (inner, note) = (actor.clone(), log.clone());
        actor.task(async move {
            note.lock().unwrap().push("task".into());
            let seen = inner.off_main(async { std::thread::current().id() }).await;
            assert_ne!(seen, main);
            tokio::time::sleep(Duration::from_millis(5)).await;
            assert_eq!(std::thread::current().id(), main);
            note.lock().unwrap().push("after".into());
        });
        let note = log.clone();
        actor.dispatch(move || note.lock().unwrap().push("block".into()));
        assert!(log.lock().unwrap().is_empty());
        drain(&blocks);
        assert_eq!(*log.lock().unwrap(), ["task", "block"]);
        while log.lock().unwrap().len() < 3 {
            std::thread::sleep(Duration::from_millis(1));
            drain(&blocks);
        }
        assert_eq!(*log.lock().unwrap(), ["task", "block", "after"]);
    }

    #[test]
    fn a_task_may_wake_itself_while_it_runs() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let actor = MainActor::new(crate::main_queue::immediate_hop(), runtime.handle().clone());
        let done = Arc::new(AtomicBool::new(false));
        let flag = done.clone();
        actor.task(async move {
            for _ in 0..3 {
                tokio::task::yield_now().await;
            }
            flag.store(true, Ordering::SeqCst);
        });
        runtime.block_on(async {
            for _ in 0..10 {
                tokio::task::yield_now().await;
            }
        });
        assert!(done.load(Ordering::SeqCst));
    }
}
