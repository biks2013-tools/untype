//! The model's files: shared with untype studio, downloaded once, checked,
//! then used from disk.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};
use untype_core::resolved_config::STTProvider;
use untype_core::swift_compat;
use untype_core::untype_home::untype_home_directory;

/// A file at a fixed revision.
pub(super) struct ModelFile {
    pub(super) name: &'static str,
    pub(super) url: &'static str,
    pub(super) size: u64,
    pub(super) sha256: &'static str,
}

/// Cohere Transcribe 2, 8 bit (Apache 2.0).
pub(super) const TRANSCRIBE: ModelFile = ModelFile {
    name: "cohere-transcribe-2.0-Q8_0.gguf",
    url: "https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf/resolve/c5ee570b152bafdede71a08da15a10526d889209/cohere-transcribe-2.0-Q8_0.gguf",
    size: 2_352_361_856,
    sha256: "5541edf296d1c2eac72aa299d653ad750dc1161c8986e1a3df560c3f1507d9ca",
};
/// Silero VAD 6.2 (MIT): finds speech.
pub(super) const SPEECH: ModelFile = ModelFile {
    name: "silero-vad-v6.2-F32.gguf",
    url: "https://huggingface.co/handy-computer/silero-vad-v6.2-gguf/resolve/a9b2d61c20ae4ddf3644edb34969e8185a485448/silero-vad-v6.2-F32.gguf",
    size: 1_241_056,
    sha256: "0d871a800c420fdd5d1b17a3aea4296d1c39608f0ff4a9295eb76457eb1c88e6",
};
/// VoxLingua107 ECAPA-TDNN (Apache 2.0): recognises the language.
pub(super) const LANGUAGE: ModelFile = ModelFile {
    name: "lang-id-voxlingua107-ecapa-Q8_0.gguf",
    url: "https://huggingface.co/handy-computer/lang-id-voxlingua107-ecapa-gguf/resolve/e59f0f3847e77723b7d58447ef9456fa0c7e9436/lang-id-voxlingua107-ecapa-Q8_0.gguf",
    size: 26_693_632,
    sha256: "063e6cb0af3d53085fc7d68356dfde5ecee2ffa7bc79855f7e4ff930081bfe3a",
};

/// Whisper Large v3 Turbo (OpenAI; MIT), whisper.cpp's file of it.
pub(super) const WHISPER: ModelFile = ModelFile {
    name: "ggml-large-v3-turbo.bin",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo.bin",
    size: 1_624_555_275,
    sha256: "1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69",
};

/// What finds the speech and its language, for every model.
const HELPERS: [&ModelFile; 2] = [&SPEECH, &LANGUAGE];
/// The models that write.
const WRITERS: [&ModelFile; 2] = [&TRANSCRIBE, &WHISPER];

/// The file that writes, by the model's name in the settings.
pub(super) fn writer(model: &str) -> &'static ModelFile {
    if model == STTProvider::WHISPER { &WHISPER } else { &TRANSCRIBE }
}

/// What a model needs, the large file last.
pub(super) fn files(model: &str) -> [&'static ModelFile; 3] {
    [HELPERS[0], HELPERS[1], writer(model)]
}

/// The bytes of them.
pub(super) fn size(model: &str) -> u64 {
    files(model).iter().map(|file| file.size).sum()
}

/// The folder of untype studio's models: one copy for both apps.
pub(super) fn folder() -> PathBuf {
    in_home("Library/Application Support/untype-studio/Models")
}

/// Where whisper.cpp's own tools are often given their models: a file that
/// is there is not downloaded again. On one volume the copy takes no room.
pub(super) fn elsewhere() -> PathBuf {
    in_home("whisper-models")
}

fn in_home(path: &str) -> PathBuf {
    swift_compat::appending_path_component(&untype_home_directory(), path)
}

pub(super) fn is_installed(model: &str, folder: &Path) -> bool {
    files(model).iter().all(|file| file.is_in(folder))
}

/// Removes a model; what the others need too stays while one of them is there
/// or on its way.
pub(super) fn remove_model(model: &str, folder: &Path) -> Result<(), String> {
    remove(&[writer(model)], folder)?;
    if WRITERS.iter().any(|file| file.is_in(folder) || file.partial(folder).exists()) { Ok(()) } else { remove(&HELPERS, folder) }
}

/// Downloads what is missing. `report` gets the share that is there, 0 to 1.
pub(super) async fn download(
    files: &[&ModelFile],
    folder: &Path,
    elsewhere: &Path,
    cancelled: &AtomicBool,
    report: &(dyn Fn(f64) + Send + Sync),
) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(|e| format!("could not make {}: {e}", folder.display()))?;
    let total: u64 = files.iter().map(|file| file.size).sum();
    let mut before = 0;
    for file in files {
        if !file.is_in(folder) {
            file.bring(folder, elsewhere, cancelled, &|done| report((before + done) as f64 / total as f64)).await?;
        }
        before += file.size;
        report(before as f64 / total as f64);
    }
    Ok(())
}

/// Removes the files, whole and partial.
fn remove(files: &[&ModelFile], folder: &Path) -> Result<(), String> {
    for path in files.iter().flat_map(|file| [folder.join(file.name), file.partial(folder)]) {
        match fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("could not remove {}: {e}", path.display()));
            }
            _ => {}
        }
    }
    Ok(())
}

impl ModelFile {
    pub(super) fn is_in(&self, folder: &Path) -> bool {
        fs::metadata(folder.join(self.name)).is_ok_and(|m| m.len() == self.size)
    }

    /// Not the name untype studio downloads to: both may do it at once.
    fn partial(&self, folder: &Path) -> PathBuf {
        folder.join(format!("{}.untype-partial", self.name))
    }

    /// Copies the file from `elsewhere` or, where it is not there, downloads it.
    async fn bring(
        &self,
        folder: &Path,
        elsewhere: &Path,
        cancelled: &AtomicBool,
        report: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<(), String> {
        if self.is_in(elsewhere) {
            let (from, partial) = (elsewhere.join(self.name), self.partial(folder));
            // A clone, where the volume makes them. Then it is checked like a download.
            tokio::task::spawn_blocking(move || fs::copy(from, partial))
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| format!("could not copy {}: {e}", self.name))?;
        }
        self.download(folder, cancelled, report).await
    }

    /// An interrupted download goes on from where it stopped. The file gets
    /// its name only once its content is checked.
    async fn download(&self, folder: &Path, cancelled: &AtomicBool, report: &(dyn Fn(u64) + Send + Sync)) -> Result<(), String> {
        let cannot = |what: &str, why: &dyn std::fmt::Display| format!("could not {what} {}: {why}", self.name);
        let partial = self.partial(folder);
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&partial)
            .map_err(|e| cannot("write", &e))?;
        let mut done = file.metadata().map_err(|e| cannot("read", &e))?.len();
        if done != self.size {
            let client = reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(60))
                .read_timeout(Duration::from_secs(60))
                .build()
                .map_err(|e| cannot("download", &e))?;
            let mut request = client.get(self.url).header("User-Agent", "untype");
            if done > 0 && done < self.size {
                request = request.header("Range", format!("bytes={done}-"));
            }
            let mut response =
                request.send().await.and_then(reqwest::Response::error_for_status).map_err(|e| cannot("download", &e))?;
            if response.status().as_u16() != 206 {
                // From the beginning, whatever was asked.
                done = 0;
            }
            file.set_len(done).and_then(|()| file.seek(SeekFrom::Start(done))).map_err(|e| cannot("write", &e))?;
            while let Some(chunk) = response.chunk().await.map_err(|e| cannot("download", &e))? {
                if cancelled.load(Ordering::SeqCst) {
                    return Err("cancelled".to_string());
                }
                done += chunk.len() as u64;
                if done > self.size {
                    return Err(cannot("download", &"more came than expected"));
                }
                file.write_all(&chunk).map_err(|e| cannot("write", &e))?;
                report(done);
            }
            if done < self.size {
                return Err(cannot("download", &"the connection ended early; download again to go on from there"));
            }
        }
        let found = tokio::task::spawn_blocking(move || sha256(&mut file))
            .await
            .map_err(|e| cannot("check", &e))?
            .map_err(|e| cannot("read", &e))?;
        if found != self.sha256 {
            fs::remove_file(&partial).map_err(|e| cannot("remove", &e))?;
            return Err(cannot("use", &"the download is damaged; try again"));
        }
        fs::rename(&partial, folder.join(self.name)).map_err(|e| cannot("put in place", &e))
    }
}

fn sha256(file: &mut File) -> std::io::Result<String> {
    file.seek(SeekFrom::Start(0))?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
    }
    Ok(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    use super::*;

    const HASH: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

    /// Serves `body` once and gives back the request's lines.
    fn serve(status: &'static str, body: &'static [u8]) -> (&'static str, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/m", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let lines =
                BufReader::new(stream.try_clone().unwrap()).lines().map(Result::unwrap).take_while(|l| !l.is_empty()).collect();
            write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
            stream.write_all(body).unwrap();
            lines
        });
        (Box::leak(url.into_boxed_str()), server)
    }

    fn file(url: &'static str) -> ModelFile {
        ModelFile { name: "m.gguf", url, size: 5, sha256: HASH }
    }

    #[tokio::test]
    async fn a_download_goes_on_and_is_checked() {
        let dir = tempfile::tempdir().unwrap();
        let go = AtomicBool::new(false);
        let (url, server) = serve("206 Partial Content", b"llo");
        let model = file(url);
        fs::write(model.partial(dir.path()), b"he").unwrap();
        let shares = std::sync::Mutex::new(Vec::new());
        download(&[&model], dir.path(), Path::new("/nowhere"), &go, &|share| shares.lock().unwrap().push(share)).await.unwrap();
        assert!(server.join().unwrap().iter().any(|line| line.eq_ignore_ascii_case("range: bytes=2-")));
        assert_eq!(fs::read(dir.path().join("m.gguf")).unwrap(), b"hello");
        assert_eq!(shares.lock().unwrap().last(), Some(&1.0));
        // The server is gone: nothing is asked again.
        download(&[&model], dir.path(), Path::new("/nowhere"), &go, &|_| {}).await.unwrap();
        remove(&[&model], dir.path()).unwrap();
        assert!(!model.is_in(dir.path()));
        remove(&[&model], dir.path()).unwrap();
    }

    #[tokio::test]
    async fn a_damaged_or_cancelled_download_is_not_used() {
        let dir = tempfile::tempdir().unwrap();
        let (url, _server) = serve("200 OK", b"hellO");
        let error = download(&[&file(url)], dir.path(), Path::new("/nowhere"), &AtomicBool::new(false), &|_| {}).await.unwrap_err();
        assert!(error.contains("damaged"), "{error}");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        let (url, _server) = serve("200 OK", b"hello");
        let error = download(&[&file(url)], dir.path(), Path::new("/nowhere"), &AtomicBool::new(true), &|_| {}).await.unwrap_err();
        assert_eq!(error, "cancelled");
        assert!(!dir.path().join("m.gguf").exists());
    }

    #[tokio::test]
    async fn a_file_that_is_on_the_mac_is_copied_not_downloaded() {
        let (dir, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        fs::write(other.path().join("m.gguf"), b"hello").unwrap();
        let model = file("http://127.0.0.1:1/never");
        download(&[&model], dir.path(), other.path(), &AtomicBool::new(false), &|_| {}).await.unwrap();
        assert_eq!(fs::read(dir.path().join("m.gguf")).unwrap(), b"hello");
        // Another file of the same name and size is found out.
        fs::write(other.path().join("m.gguf"), b"hellO").unwrap();
        remove(&[&model], dir.path()).unwrap();
        let error = download(&[&model], dir.path(), other.path(), &AtomicBool::new(false), &|_| {}).await.unwrap_err();
        assert!(error.contains("damaged"), "{error}");
        assert!(other.path().join("m.gguf").exists());
    }

    #[test]
    fn what_both_models_need_stays_until_the_last_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let put = |file: &ModelFile| File::create(dir.path().join(file.name)).unwrap().set_len(file.size).unwrap();
        HELPERS.iter().chain(&WRITERS).for_each(|file| put(file));
        let (cohere, whisper) = (STTProvider::COHERE_TRANSCRIBE, STTProvider::WHISPER);
        remove_model(cohere, dir.path()).unwrap();
        assert!(!is_installed(cohere, dir.path()) && is_installed(whisper, dir.path()));
        remove_model(whisper, dir.path()).unwrap();
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
