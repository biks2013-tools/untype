import re
s=open("src/untype_ui_settings.rs").read()
b=s[s.index("pub struct UntypeUISettingsPatch {"):]; b=b[:b.index("\n}\n")]
f=re.findall(r"pub (\w+): Option<(.+)>,",b)
def camel(n): 
    p=n.split("_"); return p[0]+"".join(x[:1].upper()+x[1:] for x in p[1:])
out="".join(f'        {n}: field(object, "{camel(n)}"),\n' for n,_ in f)
open("tests/data_support/mod.rs","w").write('''//! What the tests of the data group share.
#![allow(dead_code)]

use std::collections::HashMap;
use std::path::Path;

use serde::de::DeserializeOwned;
use serde_json::Value;
use untype_core::swift_compat;
use untype_mac::untype_ui_settings::{UntypeUISettings, UntypeUISettingsPatch, UntypeUISettingsStore};

pub fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

pub fn shell(values: &[(&str, &str)]) -> HashMap<String, String> {
    values.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

pub fn text(value: &str) -> Option<String> {
    Some(value.to_string())
}

/// `UntypeUISettings.default.merged(patch)` that must work.
pub fn merged(patch: UntypeUISettingsPatch) -> UntypeUISettings {
    UntypeUISettings::default().merged(&patch).unwrap()
}

/// Writes `ui-state.json` as it is given.
pub fn write_state(home: &Path, contents: &str) {
    let path = UntypeUISettingsStore::path_with(home);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

/// Takes `key` out of the `settings` of the saved state file, as a file of
/// an older version has it.
pub fn remove_setting(home: &Path, key: &str) {
    let path = UntypeUISettingsStore::path_with(home);
    let mut root: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(root["settings"].as_object_mut().unwrap().shift_remove(key).is_some(), "{key} was saved");
    std::fs::write(&path, serde_json::to_vec(&root).unwrap()).unwrap();
}

fn field<T: DeserializeOwned>(object: &Value, key: &str) -> Option<T> {
    object.get(key).map(|value| serde_json::from_value(value.clone()).unwrap())
}

/// The patch a fixture gives as JSON, keyed by the Swift names.
pub fn patch_from_json(object: &Value) -> UntypeUISettingsPatch {
    UntypeUISettingsPatch {
'''+out+'''    }
}

/// `path` as Swift errors print it.
pub fn printed(path: &Path) -> String {
    swift_compat::path_string(path)
}
''')
