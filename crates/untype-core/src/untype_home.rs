//! Port of Sources/UntypeCore/UntypeHome.swift

use std::ffi::CStr;
use std::path::PathBuf;

/// The folder untype keeps its files under (`.tool-agents/untype/…`):
/// the user's home folder on macOS; on iOS, where an app has no home
/// folder of the user, the app's Application Support folder.
///
/// Swift: `FileManager.default.untypeHomeDirectory`. On macOS that is
/// `homeDirectoryForCurrentUser`, which does not read `$HOME`: it is the
/// home folder of the user's account, unless `CFFIXED_USER_HOME` is set.
///
/// PORT-NOTE: iOS is outside the port; every system gets the macOS branch.
pub fn untype_home_directory() -> PathBuf {
    if let Some(fixed) = std::env::var_os("CFFIXED_USER_HOME").filter(|value| !value.is_empty()) {
        return PathBuf::from(fixed);
    }
    account_home_directory().unwrap_or_else(|| PathBuf::from("/"))
}

fn account_home_directory() -> Option<PathBuf> {
    let mut buffer = vec![0 as libc::c_char; 4096];
    // SAFETY: `passwd` is plain data that getpwuid_r fills in; `buffer`
    // outlives the read of `pw_dir`, which points into it.
    unsafe {
        let mut entry: libc::passwd = std::mem::zeroed();
        let mut result: *mut libc::passwd = std::ptr::null_mut();
        let status = libc::getpwuid_r(libc::getuid(), &mut entry, buffer.as_mut_ptr(), buffer.len(), &mut result);
        if status != 0 || result.is_null() || entry.pw_dir.is_null() {
            return None;
        }
        let home = CStr::from_ptr(entry.pw_dir).to_string_lossy().into_owned();
        if home.is_empty() { None } else { Some(PathBuf::from(home)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_directory_is_the_accounts_folder() {
        let home = untype_home_directory();
        assert!(home.is_absolute());
        if std::env::var_os("CFFIXED_USER_HOME").is_none() {
            assert_eq!(Some(home), account_home_directory());
        }
    }
}
