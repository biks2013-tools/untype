//! Port of Sources/UntypeMac/UntypeUpdater.swift
//!
//! plan-079: untype looks for a newer build among its GitHub releases, from
//! time to time, and offers to install it: the notarized zip of the release
//! is downloaded, checked (its SHA-256 against the release's SHA256SUMS, its
//! signature against this app's own designated requirement), put in the
//! place of the running app, and untype starts again.
// PORT-NOTE: views ported in the app crate: UntypeUpdateWindowController
// (548-584), UntypeUpdateView (586-661), UntypeUpdateSettingsRows (663-694).

use std::io::Read as _;
use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr::NonNull;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use jiff::Timestamp;
use objc2::MainThreadMarker;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_app_kit::NSApplication;
use objc2_core_foundation::{CFError, CFRetained, CFString, CFURL};
use objc2_foundation::{
    NSBundle, NSDictionary, NSFileManager, NSNumber, NSSearchPathDirectory, NSSearchPathDomainMask, NSString, NSURL,
    NSUserDefaults,
};
use objc2_security::{
    SecCSFlags, SecCode, SecRequirement, SecStaticCode, kSecCSCheckAllArchitectures, kSecCSCheckNestedCode,
    kSecCSStrictValidate,
};
use regex::Regex;
use serde_json::{Map, Value};
use sha2::{Digest as _, Sha256};
use tokio::io::AsyncWriteExt as _;
use unicode_segmentation::UnicodeSegmentation as _;
use untype_core::swift_compat::{self, CocoaError, URLError};
use untype_core::untype_app_version::UntypeAppVersion;
use untype_core::untype_home::untype_home_directory;

use crate::main_queue::{MainHop, dispatch_main_after, main_hop};
use crate::observable::{ObserverToken, Observers};

/// `url.pathExtension`.
pub(crate) fn path_extension(path: &Path) -> String {
    NSString::from_str(&swift_compat::path_string(path)).pathExtension().to_string()
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

fn file_url(path: &Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&swift_compat::path_string(path)))
}

/// `Bundle.main.bundleURL`.
fn main_bundle_path() -> PathBuf {
    PathBuf::from(NSBundle::mainBundle().bundlePath().to_string())
}

/// A release of untype on GitHub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UntypeRelease {
    pub tag: String,
    pub version: String,
    pub build: i64,
    /// The release's notes (Markdown).
    pub notes: String,
    /// The addresses are kept as Swift's `absoluteString`.
    pub page: String,
    /// The notarized zip of the app, and the file of checksums.
    pub archive: String,
    pub archive_name: String,
    pub checksums: String,
}

/// A line that begins with `prefix`, as `(?m)^prefix` finds it.
fn is_line_start(characters: &[&str], at: usize) -> bool {
    at == 0 || characters[at - 1].starts_with(swift_compat::is_newline_scalar)
}

fn matches_at(characters: &[&str], at: usize, text: &str) -> bool {
    let mut count = 0;
    text.graphemes(true).all(|expected| {
        count += 1;
        characters.get(at + count - 1).is_some_and(|found| *found == expected)
    })
}

impl UntypeRelease {
    /// `v0.1.0-b88` → ("0.1.0", 88). Swift `parse(tag:)`.
    pub fn parse_tag(tag: &str) -> Option<(String, i64)> {
        static PATTERN: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^v?(\d+(?:\.\d+)+)-b(\d+)$").expect("valid pattern"));
        let found = PATTERN.captures(tag)?;
        // `Int(_:)` takes ASCII digits only, `\d` every script's.
        let build = found[2].parse().ok()?;
        Some((found[1].to_string(), build))
    }

    /// The release in GitHub's answer to `releases/latest` (nil when it is
    /// not a release of the app: another tag, a draft, no notarized zip).
    /// Swift `parse(latestRelease:)`.
    pub fn parse_latest_release(data: &[u8]) -> Option<Self> {
        let Some(Value::Object(object)) = swift_compat::json_object(data) else {
            return None;
        };
        let tag = object.get("tag_name")?.as_str()?;
        let (version, build) = Self::parse_tag(tag)?;
        if swift_compat::json_as_bool(object.get("draft")) == Some(true)
            || swift_compat::json_as_bool(object.get("prerelease")) == Some(true)
        {
            return None;
        }
        let page = object.get("html_url")?.as_str().and_then(swift_compat::url_string)?;
        let assets: Vec<&Map<String, Value>> =
            object.get("assets")?.as_array()?.iter().map(Value::as_object).collect::<Option<_>>()?;
        let asset = |matches: &dyn Fn(&str) -> bool| -> Option<(String, String)> {
            assets.iter().find_map(|asset| {
                let name = asset.get("name")?.as_str().filter(|name| matches(name))?;
                let url = asset.get("browser_download_url")?.as_str().and_then(swift_compat::url_string)?;
                Some((name.to_string(), url))
            })
        };
        let (archive_name, archive) = asset(&|name| swift_compat::has_suffix(name, "-notarized.zip"))?;
        let (_, checksums) = asset(&|name| name == "SHA256SUMS")?;
        Some(Self {
            tag: tag.to_string(),
            version,
            build,
            notes: object.get("body").and_then(Value::as_str).unwrap_or_default().to_string(),
            page,
            archive,
            archive_name,
            checksums,
        })
    }

    /// What changed, for the offer: the "Changes in build N" part of the
    /// notes (everything when they have none), without Markdown headings.
    ///
    /// PORT-NOTE: the two patterns of Swift, `(?m)^## Changes in build \d+\s*$`
    /// and `(?m)^## `, are matched by hand, character by character as Swift
    /// does: the `regex` crate knows "\n" alone as the end of a line, while
    /// GitHub's notes have "\r\n".
    pub fn changes(&self) -> String {
        static DIGIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d").expect("valid pattern"));
        const HEADING: &str = "## Changes in build ";
        let characters: Vec<&str> = self.notes.graphemes(true).collect();
        let heading_end = |start: usize| -> Option<usize> {
            if !is_line_start(&characters, start) || !matches_at(&characters, start, HEADING) {
                return None;
            }
            let digits = start + HEADING.len();
            let count = characters[digits..].iter().take_while(|character| DIGIT.is_match(character)).count();
            if count == 0 {
                return None;
            }
            let spaces = digits + count;
            let end = spaces
                + characters[spaces..].iter().take_while(|space| swift_compat::is_whitespace_character(space)).count();
            // `\s*` takes all it can and gives back until a line ends there.
            (spaces..=end).rev().find(|at| {
                characters.get(*at).is_none_or(|next| next.starts_with(swift_compat::is_newline_scalar))
            })
        };
        let mut text = characters.as_slice();
        if let Some(end) = (0..characters.len()).find_map(heading_end) {
            text = &characters[end..];
            if let Some(next) = (0..text.len()).find(|at| is_line_start(text, *at) && matches_at(text, *at, "## ")) {
                text = &text[..next];
            }
        }
        swift_compat::trim_whitespaces_and_newlines(&text.concat()).to_string()
    }

    /// The checksum of `name` in a `shasum -a 256` file.
    pub fn checksum(name: &str, sums: &str) -> Option<String> {
        swift_compat::split_newlines(sums).into_iter().find_map(|line| {
            let parts = swift_compat::split_character(line, " ");
            (parts.len() == 2
                && swift_compat::strings_equal(parts[1].trim_matches('*'), name)
                && swift_compat::count(parts[0]) == 64)
                .then(|| swift_compat::lowercased(parts[0]))
        })
    }
}

/// `Display` is `errorDescription`.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum UntypeUpdateError {
    #[error("This copy of untype is not an installed app, so it cannot update itself.")]
    NotAnApp,
    #[error("untype cannot write in {0}. Download the new version from the release page and replace the app by hand.")]
    NotWritable(String),
    #[error("The download failed: {0}")]
    Network(String),
    #[error("The downloaded file does not match the checksum published with the release. Nothing was installed.")]
    Checksum,
    #[error("The downloaded file could not be opened: {0}")]
    Unpack(String),
    #[error("The downloaded app is not signed as this untype is ({0}). Nothing was installed.")]
    Signature(String),
    #[error("The downloaded app is not newer than the one running. Nothing was installed.")]
    NotNewer,
    #[error("{0} Install the update afterwards.")]
    Busy(String),
}

/// Swift `SecRequirement`: what the signature of an app must satisfy.
#[derive(Clone)]
pub struct CodeRequirement(CFRetained<SecRequirement>);

// SAFETY: a requirement does not change after it is made, and Core
// Foundation counts its references atomically.
unsafe impl Send for CodeRequirement {}
unsafe impl Sync for CodeRequirement {}

impl CodeRequirement {
    /// `SecRequirementCreateWithString`; the seam of the tests.
    #[doc(hidden)]
    pub fn from_text(text: &str) -> Option<Self> {
        let mut requirement: *mut SecRequirement = std::ptr::null_mut();
        // SAFETY: the pointer is to a live variable, which gets an object
        // this code owns ("Create" rule) when the call succeeds.
        unsafe {
            let status = SecRequirement::create_with_string(
                &CFString::from_str(text),
                SecCSFlags::DefaultFlags,
                NonNull::from(&mut requirement),
            );
            if status != 0 { None } else { NonNull::new(requirement).map(|made| Self(CFRetained::from_raw(made))) }
        }
    }
}

/// Reports a step of the installation to the user interface.
pub type Progress = Arc<dyn Fn(String) + Send + Sync>;

/// The steps of installing a release that do not need the user interface.
pub enum UntypeUpdateInstaller {}

impl UntypeUpdateInstaller {
    pub const LATEST_RELEASE_URL: &'static str =
        "https://api.github.com/repos/biks2013-tools/untype-s/releases/latest";

    /// A GET with Swift's headers and limits: a generic client name (nothing
    /// about the user or the Mac), and 60 s without any data at most.
    async fn get(url: &str, accept: Option<&str>) -> Result<reqwest::Response, URLError> {
        let patience = Duration::from_secs(60);
        let client = reqwest::Client::builder()
            .connect_timeout(patience)
            .read_timeout(patience)
            .redirect(reqwest::redirect::Policy::limited(20))
            .build()
            .map_err(|error| Self::url_error(&error, url))?;
        client
            .get(url)
            .header("User-Agent", "untype-updater")
            .header("Accept", accept.unwrap_or("*/*"))
            .send()
            .await
            .map_err(|error| Self::url_error(&error, url))
    }

    fn url_error(error: &reqwest::Error, asked: &str) -> URLError {
        // After a redirect the failing host is another one.
        let host = error
            .url()
            .cloned()
            .or_else(|| url::Url::parse(asked).ok())
            .and_then(|url| url.host_str().map(str::to_string))
            .unwrap_or_default();
        swift_compat::url_session_error(error, &host)
    }

    pub async fn latest_release() -> anyhow::Result<Option<UntypeRelease>> {
        let response = Self::get(Self::LATEST_RELEASE_URL, Some("application/vnd.github+json")).await?;
        let status = response.status().as_u16();
        let data = response.bytes().await.map_err(|error| Self::url_error(&error, Self::LATEST_RELEASE_URL))?;
        if status != 200 {
            return Err(UntypeUpdateError::Network(format!("GitHub answered {status}")).into());
        }
        Ok(UntypeRelease::parse_latest_release(&data))
    }

    /// Swift `sha256(of:)`.
    pub fn sha256(file: &Path) -> Result<String, CocoaError> {
        // PORT-NOTE: `FileHandle(forReadingFrom:)` says "doesn’t exist"
        // for a missing file; only a file just downloaded is read here.
        let mut handle = std::fs::File::open(file).map_err(CocoaError::other)?;
        let mut hasher = Sha256::new();
        let mut chunk = vec![0; 1 << 20];
        loop {
            let count = handle.read(&mut chunk).map_err(CocoaError::other)?;
            if count == 0 {
                break;
            }
            hasher.update(&chunk[..count]);
        }
        Ok(hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
    }

    /// The running app's own designated requirement: who signed it and as
    /// what. An app that satisfies it is the same app for macOS, so the
    /// permissions granted to untype stay.
    pub fn own_requirement() -> Result<CodeRequirement, UntypeUpdateError> {
        let none = || UntypeUpdateError::Signature("this untype has no signature to compare with".to_string());
        let mut code: *mut SecCode = std::ptr::null_mut();
        let mut static_code: *const SecStaticCode = std::ptr::null();
        let mut requirement: *mut SecRequirement = std::ptr::null_mut();
        // SAFETY: every pointer is to a live variable; each object is taken
        // over ("Copy" rule) only when its call succeeded.
        unsafe {
            if SecCode::copy_self(SecCSFlags::DefaultFlags, NonNull::from(&mut code)) != 0 {
                return Err(none());
            }
            let code = CFRetained::from_raw(NonNull::new(code).ok_or_else(none)?);
            if code.copy_static_code(SecCSFlags::DefaultFlags, NonNull::from(&mut static_code)) != 0 {
                return Err(none());
            }
            let static_code = CFRetained::from_raw(NonNull::new(static_code.cast_mut()).ok_or_else(none)?);
            if SecCode::copy_designated_requirement(
                &static_code,
                SecCSFlags::DefaultFlags,
                NonNull::from(&mut requirement),
            ) != 0
            {
                return Err(none());
            }
            Ok(CodeRequirement(CFRetained::from_raw(NonNull::new(requirement).ok_or_else(none)?)))
        }
    }

    /// Checks that `app` is whole, signed, and signed as `requirement`
    /// says. Swift `verify(_:satisfies:)`.
    pub fn verify(app: &Path, requirement: &CodeRequirement) -> Result<(), UntypeUpdateError> {
        let unreadable = || UntypeUpdateError::Signature("it cannot be read as an app".to_string());
        let url = if app.is_dir() { CFURL::from_directory_path(app) } else { CFURL::from_file_path(app) };
        let url = url.ok_or_else(unreadable)?;
        let mut static_code: *const SecStaticCode = std::ptr::null();
        // SAFETY: as in `own_requirement`; the error, when there is one, is
        // owned by the caller too.
        unsafe {
            if SecStaticCode::create_with_path(&url, SecCSFlags::DefaultFlags, NonNull::from(&mut static_code)) != 0 {
                return Err(unreadable());
            }
            let static_code = CFRetained::from_raw(NonNull::new(static_code.cast_mut()).ok_or_else(unreadable)?);
            let mut error: *mut CFError = std::ptr::null_mut();
            let flags =
                SecCSFlags::from_bits_retain(kSecCSCheckAllArchitectures | kSecCSCheckNestedCode | kSecCSStrictValidate);
            let status = static_code.check_validity_with_errors(flags, Some(&requirement.0), &mut error);
            let error = NonNull::new(error).map(|error| CFRetained::from_raw(error));
            if status != 0 {
                let reason = error
                    .and_then(|error| error.description())
                    .map_or_else(|| format!("status {status}"), |reason| reason.to_string());
                return Err(UntypeUpdateError::Signature(reason));
            }
        }
        Ok(())
    }

    /// Runs a tool and waits for it: its status, and what it wrote on both
    /// outputs, in the order it was written.
    fn run(tool: &str, arguments: &[&str]) -> Result<(i32, String), CocoaError> {
        let failed = |error| swift_compat::process_launch_error(Path::new(tool), None, error);
        let (mut reader, writer) = std::io::pipe().map_err(CocoaError::other)?;
        let mut child = {
            // The command holds the writing ends: it goes before the reading.
            let mut command = Command::new(tool);
            command
                .args(arguments)
                .stdout(writer.try_clone().map_err(CocoaError::other)?)
                .stderr(writer)
                // Foundation's `Process` makes the child the leader of a group.
                .process_group(0);
            command.spawn().map_err(failed)?
        };
        let mut data = Vec::new();
        reader.read_to_end(&mut data).map_err(CocoaError::other)?;
        let status = child.wait().map_err(CocoaError::other)?;
        let status = status.code().or(status.signal()).unwrap_or_default();
        Ok((status, String::from_utf8_lossy(&data).into_owned()))
    }

    /// Downloads, checks and unpacks `release` next to `installed` (same
    /// volume). Returns the new app, ready to take its place.
    pub async fn prepare(
        release: &UntypeRelease,
        installed: &Path,
        current_build: i64,
        progress: Progress,
    ) -> anyhow::Result<PathBuf> {
        Self::prepare_with(release, installed, current_build, None, progress).await
    }

    /// Swift `prepare(_:replacing:currentBuild:requirement:session:progress:)`:
    /// a test gives the requirement; without one it is the running app's own.
    pub async fn prepare_with(
        release: &UntypeRelease,
        installed: &Path,
        current_build: i64,
        given_requirement: Option<CodeRequirement>,
        progress: Progress,
    ) -> anyhow::Result<PathBuf> {
        if path_extension(installed) != "app" {
            return Err(UntypeUpdateError::NotAnApp.into());
        }
        let parent = swift_compat::deleting_last_path_component(installed);
        let is_writable = |path: &Path| {
            NSFileManager::defaultManager()
                .isWritableFileAtPath(&NSString::from_str(&swift_compat::path_string(path)))
        };
        if !is_writable(&parent) || !is_writable(installed) {
            return Err(UntypeUpdateError::NotWritable(swift_compat::path_string(&parent)).into());
        }
        // The running app's own requirement, unless a test gives one.
        let requirement = match given_requirement {
            Some(requirement) => requirement,
            None => Self::own_requirement()?,
        };
        let work = Self::replacement_directory(installed)?;

        progress(format!("Downloading build {}…", release.build));
        let archive = swift_compat::appending_path_component(&work, &release.archive_name);
        Self::download(release, &archive, &progress).await.map_err(|error| {
            match error.downcast::<UntypeUpdateError>() {
                Ok(error) => error,
                Err(error) => UntypeUpdateError::Network(swift_compat::localized_description(&error)),
            }
        })?;

        let (release, installed) = (release.clone(), installed.to_path_buf());
        // The tool and the check of the signature take their time.
        tokio::task::spawn_blocking(move || {
            Self::unpack(&release, &installed, current_build, &requirement, &work, &archive)
        })
        .await?
    }

    /// `url(for: .itemReplacementDirectory, …, appropriateFor: installed)`.
    fn replacement_directory(installed: &Path) -> Result<PathBuf, CocoaError> {
        NSFileManager::defaultManager()
            .URLForDirectory_inDomain_appropriateForURL_create_error(
                NSSearchPathDirectory::ItemReplacementDirectory,
                NSSearchPathDomainMask::UserDomainMask,
                Some(&file_url(installed)),
                true,
            )
            .map(|url| PathBuf::from(url.path().map(|path| path.to_string()).unwrap_or_default()))
            .map_err(|error| CocoaError { description: error.localizedDescription().to_string(), source: None })
    }

    /// The archive, written to `archive`, and its checksum.
    ///
    /// PORT-NOTE: `URLSession` downloads to a file of its own, also what
    /// comes with an error status, and Swift moves it; here an error status
    /// ends the download at once and the data goes straight to `archive`.
    async fn download(release: &UntypeRelease, archive: &Path, progress: &Progress) -> anyhow::Result<()> {
        let mut response = Self::get(&release.archive, None).await?;
        let status = response.status().as_u16();
        if status != 200 {
            return Err(UntypeUpdateError::Network(format!("the server answered {status}")).into());
        }
        let mut file = tokio::fs::File::create_new(archive).await.map_err(CocoaError::other)?;
        while let Some(chunk) =
            response.chunk().await.map_err(|error| Self::url_error(&error, &release.archive))?
        {
            file.write_all(&chunk).await.map_err(CocoaError::other)?;
        }
        file.flush().await.map_err(CocoaError::other)?;
        drop(file);
        let response = Self::get(&release.checksums, None).await?;
        let status = response.status().as_u16();
        let sums = response.bytes().await.map_err(|error| Self::url_error(&error, &release.checksums))?;
        if status != 200 {
            return Err(UntypeUpdateError::Network("the checksums could not be read".to_string()).into());
        }
        progress("Checking the download…".to_string());
        let expected = UntypeRelease::checksum(&release.archive_name, &String::from_utf8_lossy(&sums));
        if expected.is_none() || expected != Some(Self::sha256(archive)?) {
            return Err(UntypeUpdateError::Checksum.into());
        }
        Ok(())
    }

    /// The second half of `prepare`: opens the checked archive, and checks
    /// the app in it.
    #[doc(hidden)]
    pub fn unpack(
        release: &UntypeRelease,
        installed: &Path,
        current_build: i64,
        requirement: &CodeRequirement,
        work: &Path,
        archive: &Path,
    ) -> anyhow::Result<PathBuf> {
        let unpacked = swift_compat::appending_path_component(work, "unpacked");
        let (status, output) = Self::run(
            "/usr/bin/ditto",
            &["-x", "-k", &swift_compat::path_string(archive), &swift_compat::path_string(&unpacked)],
        )?;
        if status != 0 {
            let output = swift_compat::trim_whitespaces_and_newlines(&output).to_string();
            return Err(UntypeUpdateError::Unpack(output).into());
        }
        let name = file_name(installed);
        let app = swift_compat::appending_path_component(&unpacked, &name);
        if !swift_compat::file_exists(&app) {
            return Err(UntypeUpdateError::Unpack(format!("it does not hold {name}")).into());
        }
        autoreleasepool(|_| Self::verify(&app, requirement))?;
        match Self::bundle_build(&app) {
            Some(build) if build > current_build && build == release.build => Ok(app),
            _ => Err(UntypeUpdateError::NotNewer.into()),
        }
    }

    /// `CFBundleVersion` of the app's Info.plist, when it is a number.
    fn bundle_build(app: &Path) -> Option<i64> {
        let url = file_url(&swift_compat::appending_path_component(app, "Contents/Info.plist"));
        // SAFETY: the keys of a property list are strings.
        #[allow(deprecated)]
        let info: Retained<NSDictionary<NSString, AnyObject>> =
            unsafe { NSDictionary::dictionaryWithContentsOfURL(&url) }?;
        let build = info.objectForKey(&NSString::from_str("CFBundleVersion"))?.downcast::<NSString>().ok()?;
        build.to_string().parse().ok()
    }

    /// The script that takes over when untype quits: it waits for the
    /// process to end, puts the new app in the place of the old one (which
    /// comes back if that fails) and opens it.
    pub fn swap_script(pid: i32, new: &Path, installed: &Path, backup: &Path, log: &Path) -> String {
        let quoted = |path: &Path| format!("'{}'", swift_compat::path_string(path).replace('\'', "'\\''"));
        let (new, installed, backup, log) = (quoted(new), quoted(installed), quoted(backup), quoted(log));
        format!(
            r#"#!/bin/sh
exec >> {log} 2>&1
echo "$(date -u +%FT%TZ) update: waiting for untype ({pid}) to quit"
n=0
while kill -0 {pid} 2>/dev/null; do
  n=$((n + 1))
  if [ "$n" -gt 300 ]; then echo "update: untype did not quit; nothing was changed"; exit 1; fi
  sleep 0.2
done
if mv {installed} {backup}; then
  if mv {new} {installed}; then
    echo "$(date -u +%FT%TZ) update: installed"
    rm -rf {backup}
  else
    echo "update: the new app could not be put in place; the previous one is back"
    mv {backup} {installed}
  fi
else
  echo "update: the installed app could not be moved; nothing was changed"
fi
/usr/bin/open {installed}"#
        )
    }

    /// Starts the swap script, which outlives untype.
    pub fn start_swap(new: &Path, installed: &Path, log: &Path) -> Result<(), CocoaError> {
        let work = swift_compat::deleting_last_path_component(&swift_compat::deleting_last_path_component(new));
        let script = swift_compat::appending_path_component(&work, "swap.sh");
        let backup = swift_compat::appending_path_component(&work, "previous.app");
        let text = Self::swap_script(std::process::id() as i32, new, installed, &backup, log);
        swift_compat::write_string_atomically(&script, &text)?;
        Command::new("/bin/sh")
            .arg(&script)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            // Foundation's `Process` makes the child the leader of a group,
            // so what ends untype's group does not end the script.
            .process_group(0)
            .spawn()
            .map(|_| ())
            .map_err(|error| swift_compat::process_launch_error(Path::new("/bin/sh"), None, error))
    }
}

/// When to look for a release and when to offer it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UntypeUpdatePolicy {
    pub last_check: Option<Timestamp>,
    /// The build the user said to skip.
    pub skipped_build: Option<i64>,
    /// The build already offered since untype started.
    pub offered_build: Option<i64>,
}

impl UntypeUpdatePolicy {
    /// Between two looks at GitHub, in seconds.
    pub const CHECK_INTERVAL: f64 = 6.0 * 3600.0;

    pub fn is_check_due(&self, now: Timestamp) -> bool {
        self.last_check
            .is_none_or(|last_check| now.duration_since(last_check).as_secs_f64() >= Self::CHECK_INTERVAL)
    }

    /// Whether `release` is newer than the running build.
    pub fn is_newer(release: &UntypeRelease, current_build: Option<i64>) -> bool {
        current_build.is_some_and(|current_build| release.build > current_build)
    }

    /// Whether to put the offer in front of the user now: once per build
    /// and start of untype, not a skipped build, and not in the middle of a
    /// meeting recording or a dictation.
    pub fn should_offer(&self, release: &UntypeRelease, current_build: Option<i64>, busy: bool) -> bool {
        Self::is_newer(release, current_build)
            && Some(release.build) != self.skipped_build
            && Some(release.build) != self.offered_build
            && !busy
    }
}

/// Swift `UntypeUpdateModel.Phase`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UntypeUpdatePhase {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available,
    Installing(String),
    Failed(String),
}

/// The published properties of [`UntypeUpdateModel`].
#[derive(Clone, Debug)]
pub struct UntypeUpdateState {
    pub phase: UntypeUpdatePhase,
    pub release: Option<UntypeRelease>,
    pub last_checked: Option<Timestamp>,
    /// Look for new versions without being asked (on until switched off).
    pub checks_automatically: bool,
}

/// What the owner of the model gives it.
#[derive(Clone)]
struct Callbacks {
    on_event: Arc<dyn Fn(&str) + Send + Sync>,
    busy_reason: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    show_offer: Arc<dyn Fn() + Send + Sync>,
    quit: Arc<dyn Fn() + Send + Sync>,
}

struct Inner {
    published: UntypeUpdateState,
    policy: UntypeUpdatePolicy,
    has_timer: bool,
}

/// The updater as the app sees it.
///
/// Main thread (`@MainActor`). `check` and `install` do their network work
/// with `tokio::spawn`, so the main thread must be inside the app's Tokio
/// runtime (`Handle::enter`); what follows runs on the main thread again.
/// The callbacks and the observers are called with no lock held.
pub struct UntypeUpdateModel {
    this: Weak<Self>,
    defaults: Retained<NSUserDefaults>,
    current_build: Option<i64>,
    hop: MainHop,
    inner: Mutex<Inner>,
    callbacks: Mutex<Callbacks>,
    observers: Observers,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl UntypeUpdateModel {
    const AUTOMATIC_KEY: &'static str = "untype.updates.automatic";
    const SKIPPED_KEY: &'static str = "untype.updates.skippedBuild";

    /// Swift `init()`: the standard defaults, the running app's version.
    pub fn new() -> Arc<Self> {
        Self::new_with(NSUserDefaults::standardUserDefaults(), UntypeAppVersion::current(), main_hop())
    }

    /// Swift `init(defaults:current:)`, and the hop to the main thread.
    pub fn new_with(defaults: Retained<NSUserDefaults>, current: &UntypeAppVersion, hop: MainHop) -> Arc<Self> {
        let number = |key: &str| {
            defaults.objectForKey(&NSString::from_str(key)).and_then(|value| value.downcast::<NSNumber>().ok())
        };
        // `as? Bool`: the numbers 0 and 1 too.
        let automatic = number(Self::AUTOMATIC_KEY).and_then(|value| match value.as_f64() {
            0.0 => Some(false),
            1.0 => Some(true),
            _ => None,
        });
        // `as? Int`: a whole number.
        let skipped_build =
            number(Self::SKIPPED_KEY).filter(|value| value.as_f64().fract() == 0.0).map(|value| value.as_i64());
        Arc::new_cyclic(|this| Self {
            this: this.clone(),
            current_build: current.build.as_deref().and_then(|build| build.parse().ok()),
            defaults,
            hop,
            inner: Mutex::new(Inner {
                published: UntypeUpdateState {
                    phase: UntypeUpdatePhase::Idle,
                    release: None,
                    last_checked: None,
                    checks_automatically: automatic.unwrap_or(true),
                },
                policy: UntypeUpdatePolicy { skipped_build, ..Default::default() },
                has_timer: false,
            }),
            callbacks: Mutex::new(Callbacks {
                on_event: Arc::new(|_| {}),
                busy_reason: Arc::new(|| None),
                show_offer: Arc::new(|| {}),
                quit: Arc::new(|| {
                    if let Some(main_thread) = MainThreadMarker::new() {
                        NSApplication::sharedApplication(main_thread).terminate(None);
                    }
                }),
            }),
            observers: Observers::new(),
        })
    }

    pub fn state(&self) -> UntypeUpdateState {
        lock(&self.inner).published.clone()
    }

    pub fn phase(&self) -> UntypeUpdatePhase {
        lock(&self.inner).published.phase.clone()
    }

    pub fn release(&self) -> Option<UntypeRelease> {
        lock(&self.inner).published.release.clone()
    }

    pub fn last_checked(&self) -> Option<Timestamp> {
        lock(&self.inner).published.last_checked
    }

    pub fn checks_automatically(&self) -> bool {
        lock(&self.inner).published.checks_automatically
    }

    pub fn set_checks_automatically(&self, checks_automatically: bool) {
        lock(&self.inner).published.checks_automatically = checks_automatically;
        self.defaults.setBool_forKey(checks_automatically, &NSString::from_str(Self::AUTOMATIC_KEY));
        self.observers.changed();
    }

    pub fn observe(&self, callback: Arc<dyn Fn() + Send + Sync>) -> ObserverToken {
        self.observers.observe(callback)
    }

    fn set_phase(&self, phase: UntypeUpdatePhase) {
        lock(&self.inner).published.phase = phase;
        self.observers.changed();
    }

    fn callbacks(&self) -> Callbacks {
        lock(&self.callbacks).clone()
    }

    fn event(&self, line: String) {
        (self.callbacks().on_event)(&line);
    }

    /// Log lines.
    pub fn set_on_event(&self, on_event: Arc<dyn Fn(&str) + Send + Sync>) {
        lock(&self.callbacks).on_event = on_event;
    }

    /// Whether a meeting is being recorded or a dictation runs (and what
    /// to tell the user then).
    pub fn set_busy_reason(&self, busy_reason: Arc<dyn Fn() -> Option<String> + Send + Sync>) {
        lock(&self.callbacks).busy_reason = busy_reason;
    }

    /// Shows the offer window.
    pub fn set_show_offer(&self, show_offer: Arc<dyn Fn() + Send + Sync>) {
        lock(&self.callbacks).show_offer = show_offer;
    }

    /// The settings' "Show…" button.
    pub fn show_offer(&self) {
        (self.callbacks().show_offer)();
    }

    /// Quits untype (the swap script then installs and reopens it).
    pub fn set_quit(&self, quit: Arc<dyn Fn() + Send + Sync>) {
        lock(&self.callbacks).quit = quit;
    }

    /// An installed app can update itself; a binary run from a build folder cannot.
    pub fn can_update(&self) -> bool {
        self.current_build.is_some() && path_extension(&main_bundle_path()) == "app"
    }

    pub fn is_update_available(&self) -> bool {
        self.release().is_some_and(|release| UntypeUpdatePolicy::is_newer(&release, self.current_build))
    }

    /// Looks a little after the start, then keeps looking.
    pub fn start(&self) {
        if !self.can_update() || std::mem::replace(&mut lock(&self.inner).has_timer, true) {
            return;
        }
        Self::tick_every(self.this.clone(), 15.0 * 60.0);
        let this = self.this.clone();
        dispatch_main_after(30.0, move || {
            if let Some(this) = this.upgrade() {
                this.tick();
            }
        });
    }

    /// The repeating timer: each time it sets the next one, until the model
    /// is gone.
    fn tick_every(this: Weak<Self>, seconds: f64) {
        dispatch_main_after(seconds, move || {
            if let Some(model) = this.upgrade() {
                Self::tick_every(this, seconds);
                model.tick();
            }
        });
    }

    fn tick(&self) {
        let is_due = {
            let inner = lock(&self.inner);
            if !inner.published.checks_automatically {
                return;
            }
            inner.policy.is_check_due(Timestamp::now())
        };
        if is_due { self.check(false) } else { self.offer_if_due() }
    }

    /// Looks for a newer release now.
    pub fn check(&self, user_asked: bool) {
        if !self.can_update()
            || matches!(self.phase(), UntypeUpdatePhase::Checking | UntypeUpdatePhase::Installing(_))
        {
            return;
        }
        self.set_phase(UntypeUpdatePhase::Checking);
        let (this, hop) = (self.this.clone(), self.hop.clone());
        tokio::spawn(async move {
            let latest = UntypeUpdateInstaller::latest_release().await;
            hop(Box::new(move || {
                if let Some(this) = this.upgrade() {
                    this.checked(latest, user_asked);
                }
            }));
        });
    }

    /// What `check` does with GitHub's answer. Main thread.
    #[doc(hidden)]
    pub fn checked(&self, latest: anyhow::Result<Option<UntypeRelease>>, user_asked: bool) {
        let latest = match latest {
            Ok(latest) => latest,
            Err(error) => {
                let error = swift_compat::localized_description(&error);
                // An automatic look that fails is tried again later, quietly.
                self.set_phase(if user_asked {
                    UntypeUpdatePhase::Failed(format!("Could not look for updates: {error}"))
                } else {
                    UntypeUpdatePhase::Idle
                });
                self.event(format!("diagnostic.warning: [untype] update check failed: {error}"));
                return;
            }
        };
        let latest = latest.filter(|latest| UntypeUpdatePolicy::is_newer(latest, self.current_build));
        let build = latest.as_ref().map(|latest| latest.build);
        let is_news = {
            let mut inner = lock(&self.inner);
            let now = Timestamp::now();
            inner.policy.last_check = Some(now);
            inner.published.last_checked = Some(now);
            let is_news = build.is_some() && inner.published.release.as_ref().map(|release| release.build) != build;
            inner.published.phase =
                if latest.is_some() { UntypeUpdatePhase::Available } else { UntypeUpdatePhase::UpToDate };
            inner.published.release = latest;
            is_news
        };
        self.observers.changed();
        let Some(build) = build else {
            return;
        };
        if is_news {
            self.event(format!(
                "diagnostic.info: [untype] update: build {build} is available (this is build {})",
                self.current_build.unwrap_or(0)
            ));
        }
        if user_asked {
            lock(&self.inner).policy.offered_build = Some(build);
            self.show_offer();
        } else {
            self.offer_if_due();
        }
    }

    fn offer_if_due(&self) {
        let Some(release) = self.release() else {
            return;
        };
        let busy = (self.callbacks().busy_reason)().is_some();
        {
            let mut inner = lock(&self.inner);
            if !inner.policy.should_offer(&release, self.current_build, busy) {
                return;
            }
            inner.policy.offered_build = Some(release.build);
        }
        self.show_offer();
    }

    /// "Skip this version": it is not offered again; the next one is.
    pub fn skip(&self) {
        let Some(release) = self.release() else {
            return;
        };
        lock(&self.inner).policy.skipped_build = Some(release.build);
        self.defaults.setInteger_forKey(release.build as isize, &NSString::from_str(Self::SKIPPED_KEY));
        self.event(format!("diagnostic.info: [untype] update: build {} skipped on request", release.build));
    }

    /// Downloads, checks and installs the release, then restarts untype.
    pub fn install(&self) {
        let (Some(release), Some(current_build)) = (self.release(), self.current_build) else {
            return;
        };
        if matches!(self.phase(), UntypeUpdatePhase::Installing(_)) {
            return;
        }
        if let Some(reason) = (self.callbacks().busy_reason)() {
            self.set_phase(UntypeUpdatePhase::Failed(UntypeUpdateError::Busy(reason).to_string()));
            return;
        }
        self.set_phase(UntypeUpdatePhase::Installing("Starting…".to_string()));
        self.event(format!("diagnostic.info: [untype] update: installing build {}", release.build));
        let installed = main_bundle_path();
        let (this, hop) = (self.this.clone(), self.hop.clone());
        tokio::spawn(async move {
            let progress: Progress = {
                let (this, hop) = (this.clone(), hop.clone());
                Arc::new(move |message| {
                    let this = this.clone();
                    hop(Box::new(move || {
                        if let Some(this) = this.upgrade() {
                            this.set_phase(UntypeUpdatePhase::Installing(message));
                        }
                    }));
                })
            };
            let prepared = UntypeUpdateInstaller::prepare(&release, &installed, current_build, progress).await;
            hop(Box::new(move || {
                if let Some(this) = this.upgrade() {
                    this.prepared(prepared, &release, &installed);
                }
            }));
        });
    }

    /// The last step of `install`. Main thread.
    fn prepared(&self, prepared: anyhow::Result<PathBuf>, release: &UntypeRelease, installed: &Path) {
        let started = prepared.and_then(|new| {
            // The download took a while: a recording may have started.
            if let Some(reason) = (self.callbacks().busy_reason)() {
                return Err(UntypeUpdateError::Busy(reason).into());
            }
            self.set_phase(UntypeUpdatePhase::Installing("Restarting untype…".to_string()));
            let log = swift_compat::appending_path_component(&untype_home_directory(), ".tool-agents/untype/update.log");
            Ok(UntypeUpdateInstaller::start_swap(&new, installed, &log)?)
        });
        match started {
            Ok(()) => {
                self.event(format!(
                    "diagnostic.info: [untype] update: build {} downloaded and checked; restarting",
                    release.build
                ));
                (self.callbacks().quit)();
            }
            Err(error) => {
                let error = swift_compat::localized_description(&error);
                self.set_phase(UntypeUpdatePhase::Failed(error.clone()));
                self.event(format!("diagnostic.warning: [untype] update not installed: {error}"));
            }
        }
    }
}
