//! Hops to the main thread, as `DispatchQueue.main.async` and
//! `Task { @MainActor in … }` do in Swift. GPUI turns the same main run
//! loop, so blocks sent here run between GPUI's own main-thread work.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use dispatch2::DispatchQueue;

/// A hop to the main thread that a model takes as a parameter, so that
/// tests (where no main run loop turns) can run the block at once.
pub type MainHop = Arc<dyn Fn(Box<dyn FnOnce() + Send>) + Send + Sync>;

/// `DispatchQueue.main.async { … }`.
pub fn dispatch_main(block: impl FnOnce() + Send + 'static) {
    DispatchQueue::main().exec_async(block);
}

/// The hop used by the app.
pub fn main_hop() -> MainHop {
    Arc::new(|block| dispatch_main(block))
}

/// The hop used by tests: runs the block at once on the calling thread.
pub fn immediate_hop() -> MainHop {
    Arc::new(|block| block())
}

/// Cancels a block scheduled with [`dispatch_main_after`] if it has not run.
#[derive(Clone)]
pub struct MainTimer {
    cancelled: Arc<AtomicBool>,
}

impl MainTimer {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }
}

/// `DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { … }`.
pub fn dispatch_main_after(seconds: f64, block: impl FnOnce() + Send + 'static) -> MainTimer {
    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = cancelled.clone();
    let delay = Duration::from_secs_f64(seconds.max(0.0));
    let _ = DispatchQueue::main().after(dispatch2::DispatchTime::NOW.time(delay.as_nanos() as i64), move || {
        if !flag.load(Ordering::SeqCst) {
            block();
        }
    });
    MainTimer { cancelled }
}
