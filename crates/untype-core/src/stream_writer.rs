//! Port of Sources/UntypeCore/StreamWriter.swift

use std::fs::File;
use std::io::Write as _;
use std::path::Path;
use std::sync::Mutex;

use crate::swift_compat;
use crate::untype_error::UntypeError;
use crate::untype_home::untype_home_directory;

/// Somewhere text goes: standard output, a file, memory. Shared as
/// `Arc<dyn TextOutput>`.
pub trait TextOutput: Send + Sync {
    fn write(&self, text: &str);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StandardStream {
    Stdout,
    Stderr,
}

/// Writes to standard output or standard error and flushes after every
/// write.
///
/// PORT-NOTE: Swift keeps a C `FILE*` (`stdout` or `stderr`, the only two
/// it is ever given) and calls `fputs` and `fflush`; here the stream is
/// named and written through `std::io`.
#[derive(Clone, Copy, Debug)]
pub struct StandardStreamWriter {
    stream: StandardStream,
}

impl StandardStreamWriter {
    /// Swift `StandardStreamWriter(file: stdout)`.
    pub fn stdout() -> Self {
        Self { stream: StandardStream::Stdout }
    }

    /// Swift `StandardStreamWriter(file: stderr)`.
    pub fn stderr() -> Self {
        Self { stream: StandardStream::Stderr }
    }
}

impl TextOutput for StandardStreamWriter {
    fn write(&self, text: &str) {
        match self.stream {
            StandardStream::Stdout => {
                let mut stream = std::io::stdout().lock();
                let _ = stream.write_all(text.as_bytes());
                let _ = stream.flush();
            }
            StandardStream::Stderr => {
                let mut stream = std::io::stderr().lock();
                let _ = stream.write_all(text.as_bytes());
                let _ = stream.flush();
            }
        }
    }
}

pub struct FileTextOutput {
    handle: Mutex<File>,
}

impl FileTextOutput {
    pub fn new(path: &str) -> Result<Self, UntypeError> {
        let url_path = swift_compat::file_url_path(&expanding_tilde_in_path(path));
        let url = Path::new(&url_path);
        let directory = swift_compat::deleting_last_path_component(url);
        let opened = (|| -> Result<File, swift_compat::CocoaError> {
            swift_compat::create_directory(&directory, true, None)?;
            // Swift ignores the result of `createFile`; a failure shows
            // when the file is opened.
            let _ = swift_compat::create_file(url, b"", None);
            let handle = swift_compat::open_for_writing(url)?;
            handle.set_len(0).map_err(swift_compat::CocoaError::other)?;
            Ok(handle)
        })();
        match opened {
            Ok(handle) => Ok(Self { handle: Mutex::new(handle) }),
            Err(error) => Err(UntypeError::invalid_configuration(format!(
                "Failed to open protocol output file at {url_path}: {error}"
            ))),
        }
    }
}

impl TextOutput for FileTextOutput {
    fn write(&self, text: &str) {
        let mut handle = self.handle.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let _ = handle.write_all(text.as_bytes());
    }
}

#[derive(Default)]
pub struct MemoryOutput {
    storage: Mutex<String>,
}

impl MemoryOutput {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn text(&self) -> String {
        self.storage.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }
}

impl TextOutput for MemoryOutput {
    fn write(&self, text: &str) {
        self.storage.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push_str(text);
    }
}

/// Swift: `private extension String { var expandingTildeInPath }`.
fn expanding_tilde_in_path(path: &str) -> String {
    if path == "~" {
        return swift_compat::path_string(&untype_home_directory());
    }
    if swift_compat::has_prefix(path, "~/") {
        return swift_compat::path_string(&swift_compat::appending_path_component(
            &untype_home_directory(),
            swift_compat::drop_first(path, 2),
        ));
    }
    path.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_output_collects_what_is_written() {
        let output = MemoryOutput::new();
        output.write("a");
        output.write("b\n");
        assert_eq!(output.text(), "ab\n");
    }

    #[test]
    fn file_output_creates_folders_and_starts_empty() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("deep/er/protocol.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "old contents").unwrap();
        let output = FileTextOutput::new(path.to_str().unwrap()).unwrap();
        output.write("{\"seq\":1}\n");
        output.write("{\"seq\":2}\n");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"seq\":1}\n{\"seq\":2}\n");

        let fresh = temp.path().join("new/folder/out.jsonl");
        let output = FileTextOutput::new(fresh.to_str().unwrap()).unwrap();
        output.write("x");
        assert_eq!(std::fs::read_to_string(&fresh).unwrap(), "x");
    }

    /// The texts are those the Swift `FileTextOutput(path:)` gave for the
    /// same four paths.
    #[test]
    fn file_output_reports_a_path_it_cannot_open() {
        use std::os::unix::fs::PermissionsExt as _;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let temp_name = root.file_name().unwrap().to_str().unwrap().to_string();
        std::fs::write(root.join("file"), "x").unwrap();
        std::fs::create_dir(root.join("prompts")).unwrap();
        std::fs::create_dir(root.join("ro")).unwrap();
        std::fs::set_permissions(root.join("ro"), std::fs::Permissions::from_mode(0o555)).unwrap();
        let message = |relative: &str| -> String {
            let error = FileTextOutput::new(root.join(relative).to_str().unwrap()).err().unwrap();
            assert_eq!(error.code, "invalid_configuration");
            error.message.replace(root.to_str().unwrap(), "<T>")
        };

        assert_eq!(
            message("file/under/out.jsonl"),
            format!(
                "Failed to open protocol output file at <T>/file/under/out.jsonl: The file “file” couldn’t be saved in the folder “{temp_name}”."
            )
        );
        assert_eq!(
            message("prompts"),
            format!(
                "Failed to open protocol output file at <T>/prompts: The file “prompts” couldn’t be saved in the folder “{temp_name}”."
            )
        );
        assert_eq!(
            message("ro/out.jsonl"),
            "Failed to open protocol output file at <T>/ro/out.jsonl: The file “out.jsonl” doesn’t exist."
        );
        assert_eq!(
            message("ro/sub/out.jsonl"),
            "Failed to open protocol output file at <T>/ro/sub/out.jsonl: You don’t have permission to save the file “sub” in the folder “ro”."
        );
        std::fs::set_permissions(root.join("ro"), std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn tilde_expands_to_the_untype_home() {
        let home = swift_compat::path_string(&untype_home_directory());
        assert_eq!(expanding_tilde_in_path("~"), home);
        assert_eq!(expanding_tilde_in_path("~/a/b"), format!("{home}/a/b"));
        assert_eq!(expanding_tilde_in_path("~user/x"), "~user/x");
        assert_eq!(expanding_tilde_in_path("/abs"), "/abs");
    }
}
