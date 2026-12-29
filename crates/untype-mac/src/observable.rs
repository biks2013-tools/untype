//! Observers of a model: the counterpart of SwiftUI's `ObservableObject`
//! change notification. See docs/design/porting-conventions.md.
use std::sync::{Arc, Mutex, Weak};

type Callback = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Inner {
    next: u64,
    entries: Vec<(u64, Callback)>,
}

/// The list of observers of one model.
#[derive(Clone, Default)]
pub struct Observers {
    inner: Arc<Mutex<Inner>>,
}

/// Removes its observer when dropped.
pub struct ObserverToken {
    id: u64,
    inner: Weak<Mutex<Inner>>,
}

impl Observers {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `callback`; it runs after every change, on the thread that
    /// made the change, with no lock of the list held.
    pub fn observe(&self, callback: Callback) -> ObserverToken {
        let mut inner = self.inner.lock().unwrap();
        let id = inner.next;
        inner.next += 1;
        inner.entries.push((id, callback));
        ObserverToken { id, inner: Arc::downgrade(&self.inner) }
    }

    /// Tells every observer that the model changed (`objectWillChange.send()`).
    pub fn changed(&self) {
        let callbacks: Vec<Callback> =
            self.inner.lock().unwrap().entries.iter().map(|(_, callback)| callback.clone()).collect();
        for callback in callbacks {
            callback();
        }
    }
}

impl Drop for ObserverToken {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.upgrade() {
            inner.lock().unwrap().entries.retain(|(id, _)| *id != self.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn observers_run_until_their_token_is_dropped() {
        let observers = Observers::new();
        let count = Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        let token = observers.observe(Arc::new(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        }));
        observers.changed();
        observers.changed();
        assert_eq!(count.load(Ordering::SeqCst), 2);
        drop(token);
        observers.changed();
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }
}
