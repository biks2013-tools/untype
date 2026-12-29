//! SwiftUI's `.dropDestination(for: URL.self) { … } isTargeted: { … }`: files dragged from the
//! Finder onto a GPUI view.
//!
//! GPUI's window is the dragging destination and turns a file drag into an active drag of
//! [`ExternalPaths`]. [`FileDrop`] keeps "targeted" from the moves (`on_drag_move` tells an element of
//! moves anywhere in the window) and forgets it when the drag leaves the window or ends.
//!
//! PORT-NOTE: SwiftUI's destination also takes a web address dragged from a browser (a `URL` that
//! is not a file); GPUI hands over files only.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::{App, DragMoveEvent, EntityId, ExternalPaths, InteractiveElement, Window};

/// Whether files are being dragged over a view. Keep it in the view's state.
#[derive(Clone, Default)]
pub struct FileDrop {
    targeted: Rc<Cell<bool>>,
    forced: Rc<Cell<bool>>,
}

impl FileDrop {
    pub fn new() -> Self {
        FileDrop::default()
    }

    /// `isTargeted`: read it in `render`.
    pub fn is_targeted(&self, cx: &App) -> bool {
        if !cx.has_active_drag() {
            self.targeted.set(false);
        }
        self.targeted.get() || self.forced.get()
    }

    /// Shows the targeted state whatever is dragged: for probes.
    pub fn set_targeted(&self, targeted: bool) {
        self.forced.set(targeted);
    }

    /// Makes `element` a destination for files; `view` is drawn again when the targeted state
    /// changes, `on_drop` gets the dropped paths.
    pub fn attach<E: InteractiveElement>(
        &self,
        element: E,
        view: EntityId,
        on_drop: impl Fn(&[PathBuf], &mut Window, &mut App) + 'static,
    ) -> E {
        let moving = self.targeted.clone();
        let dropped = self.targeted.clone();
        let left = self.targeted.clone();
        element
            .on_drag_move::<ExternalPaths>(move |event: &DragMoveEvent<ExternalPaths>, _, cx| {
                let inside = event.bounds.contains(&event.event.position);
                if moving.replace(inside) != inside {
                    cx.notify(view);
                }
            })
            .on_file_drop_exit(move |_, _, cx| {
                if left.replace(false) {
                    cx.notify(view);
                }
            })
            .on_drop::<ExternalPaths>(move |paths, window, cx| {
                dropped.set(false);
                on_drop(paths.paths(), window, cx);
                cx.notify(view);
            })
    }
}
