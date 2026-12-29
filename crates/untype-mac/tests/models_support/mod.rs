//! What the fixture tests of the models group share.
#![allow(dead_code)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

/// `fixtures/models_group.json`: inputs, and what the real Swift code of
/// untype-s made of them (macOS 27).
pub static FIXTURE: LazyLock<Value> = LazyLock::new(|| {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/models_group.json");
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
});

pub fn program(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Takes out of `text` what differs from run to run.
pub fn clean(text: &str, replacements: &[(&str, &str)]) -> String {
    static WORK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"/[^\s"]*untype-video-[0-9A-F-]{36}"#).unwrap());
    static SECONDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[0-9]+\.[0-9] s").unwrap());
    let mut text = text.to_string();
    for (from, to) in replacements {
        text = text.replace(from, to);
    }
    let text = WORK.replace_all(&text, "WORK");
    SECONDS.replace_all(&text, "N s").into_owned()
}
