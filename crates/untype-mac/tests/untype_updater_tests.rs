//! Port of Tests/UntypeMacTests/UntypeUpdaterTests.swift
//!
//! plan-079: untype looks for a newer release and installs it.
#![cfg(feature = "models")]

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use jiff::Timestamp;
use objc2::AnyThread as _;
use objc2::rc::Retained;
use objc2_foundation::{NSString, NSUserDefaults};
use untype_core::untype_app_version::UntypeAppVersion;
use untype_mac::main_queue::immediate_hop;
use untype_mac::untype_updater::{
    CodeRequirement, UntypeRelease, UntypeUpdateError, UntypeUpdateInstaller, UntypeUpdateModel, UntypeUpdatePhase,
    UntypeUpdatePolicy,
};
use uuid::Uuid;

const LATEST_JSON: &str = r#"
{"tag_name":"v0.1.0-b90","html_url":"https://github.com/biks2013-tools/untype-s/releases/tag/v0.1.0-b90","draft":false,"prerelease":false,
 "body":"untype 0.1.0, build 90.\n\n## Download\n\nstuff\n\n## Changes in build 90\n\n- **One.** First.\n- Two.\n\nFor older changes see b89.\n\n## Install\n\nmore",
 "assets":[{"name":"SHA256SUMS","browser_download_url":"https://example.invalid/SHA256SUMS"},
           {"name":"untype-0.1.0-notarized.zip","browser_download_url":"https://example.invalid/untype-0.1.0-notarized.zip"},
           {"name":"untype-0.1.0.dmg","browser_download_url":"https://example.invalid/untype-0.1.0.dmg"}]}
"#;

const TEAM: &str = r#"identifier "com.local.untype" and anchor apple generic and certificate leaf[subject.OU] = "9F9H8NCAUB""#;

fn latest() -> UntypeRelease {
    UntypeRelease::parse_latest_release(LATEST_JSON.as_bytes()).unwrap()
}

#[test]
fn a_release_is_read_from_git_hubs_answer() {
    let release = latest();
    assert_eq!(release.tag, "v0.1.0-b90");
    assert_eq!(release.version, "0.1.0");
    assert_eq!(release.build, 90);
    assert_eq!(release.archive_name, "untype-0.1.0-notarized.zip");
    assert_eq!(release.archive, "https://example.invalid/untype-0.1.0-notarized.zip");
    assert_eq!(release.checksums, "https://example.invalid/SHA256SUMS");
    // The offer shows what changed, not how to download or install.
    assert_eq!(release.changes(), "- **One.** First.\n- Two.\n\nFor older changes see b89.");

    assert_eq!(UntypeRelease::parse_tag("v0.1.0-b8").unwrap().1, 8);
    assert_eq!(UntypeRelease::parse_tag("1.2.3-b100").unwrap().0, "1.2.3");
    assert_eq!(UntypeRelease::parse_tag("pre-meeting-agent"), None);
    assert_eq!(UntypeRelease::parse_tag("v0.1.0"), None);
    // Not a release of the app: a draft, another tag, no notarized zip.
    let parse = |from: &str, to: &str| {
        assert!(LATEST_JSON.contains(from));
        UntypeRelease::parse_latest_release(LATEST_JSON.replace(from, to).as_bytes())
    };
    assert_eq!(parse("\"draft\":false", "\"draft\":true"), None);
    assert_eq!(parse("v0.1.0-b90\",\"html", "deck-1\",\"html"), None);
    assert_eq!(parse("-notarized.zip", ".tar"), None);
    assert_eq!(UntypeRelease::parse_latest_release(b"{\"message\":\"rate limit\"}"), None);
}

#[test]
fn the_download_is_checked_against_the_published_checksum() {
    let sums = "cb3d5ebcc3c5430b80f0f06f904d1e9d94307aa87907adbc1fc848d03db5b82d  untype-0.1.0.dmg\n\
                F9A922DA91E2C38030C50AF1C209C367A7A841C61849EA49CA8D7BDDC483734D  untype-0.1.0-notarized.zip";
    assert_eq!(
        UntypeRelease::checksum("untype-0.1.0-notarized.zip", sums).as_deref(),
        Some("f9a922da91e2c38030c50af1c209c367a7a841c61849ea49ca8d7bddc483734d")
    );
    assert_eq!(UntypeRelease::checksum("other.zip", sums), None);
    assert_eq!(UntypeRelease::checksum("untype-0.1.0.dmg", "short  untype-0.1.0.dmg"), None);

    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("untype-sha");
    std::fs::write(&file, "abc").unwrap();
    assert_eq!(
        UntypeUpdateInstaller::sha256(&file).unwrap(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn a_newer_build_is_offered_once_per_start_and_never_in_the_middle_of_work() {
    let release = latest();
    let at = |second| Timestamp::from_second(second).unwrap();
    let mut policy = UntypeUpdatePolicy::default();
    assert!(policy.is_check_due(Timestamp::now()));
    policy.last_check = Some(at(1_000));
    assert!(!policy.is_check_due(at(1_000 + 3_600)));
    assert!(policy.is_check_due(at(1_000 + 6 * 3_600)));

    assert!(UntypeUpdatePolicy::is_newer(&release, Some(89)));
    assert!(!UntypeUpdatePolicy::is_newer(&release, Some(90)));
    assert!(!UntypeUpdatePolicy::is_newer(&release, None));

    assert!(policy.should_offer(&release, Some(89), false));
    // A meeting is being recorded: later.
    assert!(!policy.should_offer(&release, Some(89), true));
    policy.offered_build = Some(90);
    assert!(!policy.should_offer(&release, Some(89), false));
    policy.offered_build = None;
    policy.skipped_build = Some(90);
    assert!(!policy.should_offer(&release, Some(89), false));
    policy.skipped_build = Some(89);
    assert!(policy.should_offer(&release, Some(88), false));
}

/// Runs the swap script on folders standing in for the apps, with the
/// process id of a process that has ended.
fn swap(new_exists: bool) -> (Option<String>, String, Vec<String>) {
    let folder = tempfile::Builder::new().prefix("untype swap's ").tempdir().unwrap();
    let work = folder.path();
    let installed = work.join("Applications/untype.app");
    let new = work.join("unpacked/untype.app");
    std::fs::create_dir_all(&installed).unwrap();
    std::fs::write(installed.join("marker"), "old").unwrap();
    if new_exists {
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(new.join("marker"), "new").unwrap();
    }
    let mut ended = Command::new("/usr/bin/true").spawn().unwrap();
    ended.wait().unwrap();
    let log = work.join("update.log");
    // `open` is replaced by a no-op: nothing is launched by the test.
    let script =
        UntypeUpdateInstaller::swap_script(ended.id() as i32, &new, &installed, &work.join("previous.app"), &log)
            .replace("/usr/bin/open ", "/usr/bin/true ");
    let file = work.join("swap.sh");
    std::fs::write(&file, script).unwrap();
    Command::new("/bin/sh").arg(&file).status().unwrap();
    let leftovers = std::fs::read_dir(work)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    (
        std::fs::read_to_string(installed.join("marker")).ok(),
        std::fs::read_to_string(&log).unwrap_or_default(),
        leftovers,
    )
}

#[test]
fn the_new_app_takes_the_place_of_the_old_one_and_the_old_one_comes_back_when_that_fails() {
    let (installed, log, leftovers) = swap(true);
    assert_eq!(installed.as_deref(), Some("new"));
    assert!(log.contains("update: installed"));
    assert!(!leftovers.contains(&"previous.app".to_string()));

    let (installed, log, leftovers) = swap(false);
    assert_eq!(installed.as_deref(), Some("old"));
    assert!(log.contains("the previous one is back"));
    assert!(!leftovers.contains(&"previous.app".to_string()));
}

#[test]
fn only_an_app_signed_as_untype_is_accepted() {
    // The installed untype stands in for a downloaded one; skipped where it is not installed.
    let app = Path::new("/Applications/untype.app");
    if !app.exists() {
        return;
    }
    let requirement = |text: &str| CodeRequirement::from_text(text).unwrap();
    let refused = |app: &Path, text: &str| {
        matches!(UntypeUpdateInstaller::verify(app, &requirement(text)), Err(UntypeUpdateError::Signature(_)))
    };
    UntypeUpdateInstaller::verify(app, &requirement(TEAM)).unwrap();
    // Another developer's signature, or another app's identifier: refused.
    assert!(refused(app, &TEAM.replace("9F9H8NCAUB", "AAAAAAAAAA")));
    assert!(refused(app, r#"identifier "com.example.other" and anchor apple generic"#));
    // Something that is not an app at all.
    let folder = tempfile::Builder::new().prefix("untype-notapp-").suffix(".app").tempdir().unwrap();
    assert!(refused(folder.path(), r#"identifier "com.local.untype" and anchor apple generic"#));
}

/// Defaults of their own, deleted at the end of the test.
struct ScratchDefaults(Retained<NSUserDefaults>, Retained<NSString>);

impl ScratchDefaults {
    fn new() -> Self {
        let name = NSString::from_str(&format!("untype-updater-{}", Uuid::new_v4()));
        Self(NSUserDefaults::initWithSuiteName(NSUserDefaults::alloc(), Some(&name)).unwrap(), name)
    }
}

impl Drop for ScratchDefaults {
    fn drop(&mut self) {
        self.0.removePersistentDomainForName(&self.1);
    }
}

#[test]
fn a_copy_that_is_not_an_installed_app_does_not_update_itself() {
    let scratch = ScratchDefaults::new();
    let defaults = &scratch.0;
    let none = UntypeAppVersion::new(None, None);
    let model = UntypeUpdateModel::new_with(defaults.clone(), &none, immediate_hop());
    assert!(!model.can_update());
    assert!(model.checks_automatically());
    model.check(true);
    assert_eq!(model.phase(), UntypeUpdatePhase::Idle);
    model.set_checks_automatically(false);
    assert!(!UntypeUpdateModel::new_with(defaults.clone(), &none, immediate_hop()).checks_automatically());
}

/// Not in the Swift tests: the half of `prepare` after the download, on an
/// archive made here of an app signed for this Mac only.
#[test]
fn a_checked_archive_gives_the_app_only_when_it_is_whole_signed_and_newer() {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path();
    let app = work.join("made/untype.app");
    std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    let info = r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleExecutable</key><string>untype</string><key>CFBundleIdentifier</key><string>com.local.untype</string><key>CFBundlePackageType</key><string>APPL</string><key>CFBundleVersion</key><string>90</string></dict></plist>"#;
    std::fs::write(app.join("Contents/Info.plist"), info).unwrap();
    std::fs::copy("/usr/bin/true", app.join("Contents/MacOS/untype")).unwrap();
    let run = |tool: &str, arguments: &[&Path]| {
        assert!(Command::new(tool).args(arguments).output().unwrap().status.success(), "{tool}");
    };
    let archive = work.join("a.zip");
    let zip = || run("/usr/bin/ditto", &[Path::new("-c"), Path::new("-k"), Path::new("--keepParent"), &app, &archive]);
    run("/usr/bin/codesign", &[Path::new("--force"), Path::new("--sign"), Path::new("-"), &app]);
    zip();

    let release = latest();
    let installed = Path::new("/Applications/untype.app");
    let unpack = |installed: &Path, current_build, requirement: &str| {
        let requirement = CodeRequirement::from_text(requirement).unwrap();
        let _ = std::fs::remove_dir_all(work.join("unpacked"));
        UntypeUpdateInstaller::unpack(&release, installed, current_build, &requirement, work, &archive)
            .map_err(|error| error.downcast::<UntypeUpdateError>().unwrap())
    };
    const SAME: &str = r#"identifier "com.local.untype""#;
    assert_eq!(unpack(installed, 89, SAME), Ok(work.join("unpacked/untype.app")));
    assert_eq!(unpack(installed, 90, SAME), Err(UntypeUpdateError::NotNewer));
    assert!(matches!(unpack(installed, 89, TEAM), Err(UntypeUpdateError::Signature(_))));
    assert_eq!(
        unpack(Path::new("/Applications/other.app"), 89, SAME),
        Err(UntypeUpdateError::Unpack("it does not hold other.app".to_string()))
    );
    // Changed after it was signed.
    std::fs::write(app.join("Contents/Info.plist"), info.replace("90", "91")).unwrap();
    std::fs::remove_file(&archive).unwrap();
    zip();
    assert!(matches!(unpack(installed, 89, SAME), Err(UntypeUpdateError::Signature(_))));
    std::fs::write(&archive, "not a zip").unwrap();
    assert!(matches!(unpack(installed, 89, SAME), Err(UntypeUpdateError::Unpack(_))));
}

/// Not in the Swift tests: what the model does with GitHub's answer.
#[test]
fn an_answer_is_offered_once_and_a_skipped_build_stays_skipped() {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    let scratch = ScratchDefaults::new();
    let defaults = &scratch.0;
    let current = UntypeAppVersion::new(Some("0.1.0".to_string()), Some("89".to_string()));
    let events: Arc<Mutex<Vec<String>>> = Arc::default();
    let busy = Arc::new(AtomicBool::new(true));
    let make = || {
        let model = UntypeUpdateModel::new_with(defaults.clone(), &current, immediate_hop());
        let seen = events.clone();
        model.set_on_event(Arc::new(move |line| seen.lock().unwrap().push(line.to_string())));
        let seen = events.clone();
        model.set_show_offer(Arc::new(move || seen.lock().unwrap().push("offer".to_string())));
        let is_busy = busy.clone();
        model.set_busy_reason(Arc::new(move || is_busy.load(Ordering::SeqCst).then(|| "Busy.".to_string())));
        model
    };
    let happened = || std::mem::take(&mut *events.lock().unwrap());
    let model = make();
    let available = "diagnostic.info: [untype] update: build 90 is available (this is build 89)";
    // Busy: known, and offered at the next look that finds the user free, once.
    model.checked(Ok(Some(latest())), false);
    assert_eq!(model.phase(), UntypeUpdatePhase::Available);
    assert!(model.is_update_available() && model.last_checked().is_some());
    assert_eq!(happened(), [available]);
    busy.store(false, Ordering::SeqCst);
    model.checked(Ok(Some(latest())), false);
    model.checked(Ok(Some(latest())), false);
    assert_eq!(happened(), ["offer"]);
    model.skip();
    assert_eq!(happened(), ["diagnostic.info: [untype] update: build 90 skipped on request"]);

    // The next start: not offered, unless the user asks.
    let model = make();
    model.checked(Ok(Some(latest())), false);
    assert_eq!(happened(), [available]);
    model.checked(Ok(Some(latest())), true);
    assert_eq!(happened(), ["offer"]);
    model.checked(Ok(None), false);
    assert_eq!((model.phase(), model.release()), (UntypeUpdatePhase::UpToDate, None));
    let failure = || Err(UntypeUpdateError::Network("GitHub answered 403".to_string()).into());
    model.checked(failure(), false);
    assert_eq!(model.phase(), UntypeUpdatePhase::Idle);
    model.checked(failure(), true);
    let text = "The download failed: GitHub answered 403";
    assert_eq!(model.phase(), UntypeUpdatePhase::Failed(format!("Could not look for updates: {text}")));
    let line = format!("diagnostic.warning: [untype] update check failed: {text}");
    assert_eq!(happened(), [line.clone(), line]);
}

/// Against GitHub itself: the latest release is found, downloaded, checked
/// and unpacked next to a stand-in for the installed app. Only when asked
/// for (UNTYPE_UPDATE_LIVE_TEST=1): it downloads the whole release.
#[tokio::test(flavor = "multi_thread")]
async fn the_latest_release_is_downloaded_checked_and_unpacked() {
    if std::env::var("UNTYPE_UPDATE_LIVE_TEST").as_deref() != Ok("1") {
        return;
    }
    let release = UntypeUpdateInstaller::latest_release().await.unwrap().unwrap();
    assert!(release.build >= 88);
    let work = tempfile::tempdir().unwrap();
    let installed = work.path().join("untype.app");
    std::fs::create_dir_all(&installed).unwrap();
    let requirement = CodeRequirement::from_text(TEAM).unwrap();
    let prepare = |build| {
        UntypeUpdateInstaller::prepare_with(&release, &installed, build, Some(requirement.clone()), Arc::new(|_| {}))
    };

    let new = prepare(release.build - 1).await.unwrap();
    let is_program = |name: &str| {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::metadata(new.join(name)).unwrap().permissions().mode() & 0o111 != 0
    };
    assert!(is_program("Contents/MacOS/untype"));
    assert!(is_program("Contents/MacOS/untype-node"));
    std::fs::remove_dir_all(new.parent().unwrap().parent().unwrap()).unwrap();

    // The same download is refused as "not newer" by a copy already on that build.
    let refused = prepare(release.build).await.unwrap_err();
    assert_eq!(refused.downcast_ref(), Some(&UntypeUpdateError::NotNewer));
}
