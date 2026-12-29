//! Port of Sources/UntypeCore/EnvChain.swift

use std::collections::HashMap;
use std::path::Path;

use crate::dotenv::Dotenv;
use crate::swift_compat;
use crate::untype_error::UntypeError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EnvSource {
    Flag,
    LocalEnv,
    UserEnv,
    ShellEnv,
}

impl EnvSource {
    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Flag => "flag",
            Self::LocalEnv => ".env",
            Self::UserEnv => "user",
            Self::ShellEnv => "env",
        }
    }

    /// Swift `EnvSource(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        match raw_value {
            "flag" => Some(Self::Flag),
            ".env" => Some(Self::LocalEnv),
            "user" => Some(Self::UserEnv),
            "env" => Some(Self::ShellEnv),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvValue {
    pub value: String,
    pub source: EnvSource,
}

#[derive(Clone, Debug)]
pub struct EnvChain {
    local: HashMap<String, String>,
    user: HashMap<String, String>,
    shell: HashMap<String, String>,
}

impl EnvChain {
    pub fn new(cwd: &Path, home: &Path, shell: HashMap<String, String>) -> Result<Self, UntypeError> {
        let local = Dotenv::read_if_exists(&swift_compat::appending_path_component(cwd, ".env"))?;
        let user = Dotenv::read_if_exists(&swift_compat::appending_path_component(
            &swift_compat::appending_path_component(&swift_compat::appending_path_component(home, ".tool-agents"), "untype"),
            ".env",
        ))?;
        Ok(Self { local, user, shell })
    }

    pub fn get(&self, key: &str) -> Option<EnvValue> {
        if let Some(value) = Self::non_blank(self.local.get(key)) {
            return Some(EnvValue { value, source: EnvSource::LocalEnv });
        }
        if let Some(value) = Self::non_blank(self.user.get(key)) {
            return Some(EnvValue { value, source: EnvSource::UserEnv });
        }
        if let Some(value) = Self::non_blank(self.shell.get(key)) {
            return Some(EnvValue { value, source: EnvSource::ShellEnv });
        }
        None
    }

    fn non_blank(value: Option<&String>) -> Option<String> {
        let trimmed = swift_compat::trim_whitespaces_and_newlines(value?);
        if trimmed.is_empty() {
            return None;
        }
        Some(trimmed.to_string())
    }
}
