//! Port of Sources/UntypeMac/NativeUntypeUILauncher.swift — UIEventTextOutput, WeakUntypeUIModelBox (lines 3694–3712)

use std::sync::{Arc, Weak};

use untype_core::stream_writer::TextOutput;

use crate::untype_ui_model::UntypeUIModel;

/// Gives every write to a closure (the UI's event list).
pub struct UIEventTextOutput {
    write_line: Arc<dyn Fn(&str) + Send + Sync>,
}

impl UIEventTextOutput {
    pub fn new(write_line: impl Fn(&str) + Send + Sync + 'static) -> Self {
        Self { write_line: Arc::new(write_line) }
    }
}

impl TextOutput for UIEventTextOutput {
    fn write(&self, text: &str) {
        (self.write_line)(text);
    }
}

/// The model as the closures of a session hold it: weakly, so a session does
/// not keep the model alive. Swift's `modelBox.model?` is
/// `model_box.model()`, to be asked on the main thread.
#[derive(Clone)]
pub struct WeakUntypeUIModelBox {
    model: Weak<UntypeUIModel>,
}

impl WeakUntypeUIModelBox {
    pub fn new(model: Weak<UntypeUIModel>) -> Self {
        Self { model }
    }

    pub fn model(&self) -> Option<Arc<UntypeUIModel>> {
        self.model.upgrade()
    }
}
