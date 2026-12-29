//! From an observable model of `untype-mac` to a GPUI view: SwiftUI's `@ObservedObject`.
use std::sync::Arc;

use gpui_kit::{Context, Task};
use tokio::sync::Notify;
use untype_mac::observable::ObserverToken;

/// Keeps a view subscribed to a model. Hold it in the view; dropping it ends the subscription.
pub struct ModelSubscription {
    _token: ObserverToken,
    _task: Task<()>,
}

/// Redraws the view after every change of a model. `observe` registers the callback it is given
/// (`|callback| model.observe(callback)`). The callback may come on any thread and with the model
/// in the middle of its work, so it only wakes a main-thread task; changes made before that task
/// runs give one redraw, as in SwiftUI.
pub fn observe_model<V: 'static>(
    cx: &mut Context<V>,
    observe: impl FnOnce(Arc<dyn Fn() + Send + Sync>) -> ObserverToken,
) -> ModelSubscription {
    observe_model_with(cx, observe, |_, cx| cx.notify())
}

/// As [`observe_model`], with the view's own work after a change (SwiftUI's `onChange`); it must
/// call `cx.notify()` itself when the view has to be drawn again.
pub fn observe_model_with<V: 'static>(
    cx: &mut Context<V>,
    observe: impl FnOnce(Arc<dyn Fn() + Send + Sync>) -> ObserverToken,
    mut changed: impl FnMut(&mut V, &mut Context<V>) + 'static,
) -> ModelSubscription {
    let wake = Arc::new(Notify::new());
    let callback_wake = wake.clone();
    let token = observe(Arc::new(move || callback_wake.notify_one()));
    let task = cx.spawn(async move |view, cx| {
        loop {
            wake.notified().await;
            if view.update(cx, |view, cx| changed(view, cx)).is_err() {
                return;
            }
        }
    });
    ModelSubscription { _token: token, _task: task }
}
