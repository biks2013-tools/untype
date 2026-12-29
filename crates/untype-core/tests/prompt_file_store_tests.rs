//! Port of Tests/UntypeCoreTests/PromptFileStoreTests.swift

use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Mutex};

use untype_core::config_resolver::ConfigResolver;
use untype_core::prompt_config::UntypePromptDefaults;
use untype_core::prompt_file_store::{PromptFileDescriptor, PromptFileStore, PromptFileWatcher};
use untype_core::untype_error::UntypeError;

#[test]
fn prompt_store_describes_every_prompt_file_with_its_default() {
    let described: HashMap<&str, PromptFileDescriptor> =
        PromptFileStore::DESCRIPTORS.iter().map(|descriptor| (descriptor.name, *descriptor)).collect();
    // `Dictionary(uniqueKeysWithValues:)` traps on a repeated name.
    assert_eq!(described.len(), PromptFileStore::DESCRIPTORS.len());
    assert_eq!(described.len(), UntypePromptDefaults::PROMPT_FILES.len());
    for file in UntypePromptDefaults::PROMPT_FILES {
        assert_eq!(described.get(file.name).map(|descriptor| descriptor.default_content), Some(file.default_content));
        assert_eq!(described.get(file.name).map(|descriptor| descriptor.required), Some(file.required));
    }
}

#[test]
fn prompt_store_rejects_what_session_start_would_reject() {
    let template = PromptFileStore::descriptor("003-translation-user-template.txt").unwrap();
    assert_eq!(
        PromptFileStore::validation_error("Translate {text}", &template).map(|problem| problem.contains("{target_language}")),
        Some(true)
    );
    assert_eq!(PromptFileStore::validation_error("To {target_language}: {text}", &template), None);

    let system = PromptFileStore::descriptor("001-refinement-system.txt").unwrap();
    assert!(PromptFileStore::validation_error("  \n", &system).is_some());

    let context = PromptFileStore::descriptor("004-soniox-transcription-context.txt").unwrap();
    assert_eq!(PromptFileStore::validation_error("", &context), None);

    let keyterms = PromptFileStore::descriptor("006-elevenlabs-keyterms.txt").unwrap();
    assert_eq!(PromptFileStore::validation_error("untype\nSoniox", &keyterms), None);
    assert!(PromptFileStore::validation_error("a keyterm that is far too long", &keyterms).is_some());
}

#[test]
fn prompt_store_writes_private_files_that_session_start_loads() {
    let temp = tempfile::tempdir().unwrap();
    let store = PromptFileStore::new(PromptFileStore::user_directory(temp.path()));
    store.provision_missing().unwrap();
    let refinement = PromptFileStore::descriptor("001-refinement-system.txt").unwrap();

    store.write("Clean the transcript. Reply with the text only.", &refinement).unwrap();

    let attributes = std::fs::metadata(store.url(&refinement)).unwrap();
    assert_eq!(attributes.permissions().mode() & 0o7777, 0o600);
    let config = ConfigResolver::new(temp.path(), temp.path(), HashMap::new())
        .resolve(&["--api-key".to_string(), "test-key".to_string(), "--no-refine".to_string()])
        .unwrap();
    assert_eq!(config.prompts.refinement_system_prompt, "Clean the transcript. Reply with the text only.");

    let template = PromptFileStore::descriptor("003-translation-user-template.txt").unwrap();
    let refused = store.write("missing placeholders", &template).unwrap_err();
    assert!(refused.downcast_ref::<UntypeError>().is_some());
    assert_eq!(store.read(&template).unwrap(), template.default_content);
}

#[test]
fn prompt_watcher_reports_changed_files() {
    let temp = tempfile::tempdir().unwrap();
    let store = PromptFileStore::new(PromptFileStore::user_directory(temp.path()));
    store.provision_missing().unwrap();
    let reported: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = reported.clone();
    let watcher = PromptFileWatcher::new(store.clone(), Arc::new(move |changed| sink.lock().unwrap().push(changed)));

    watcher.check();
    assert!(reported.lock().unwrap().is_empty());

    let translation = PromptFileStore::descriptor("002-translation-system.txt").unwrap();
    store.write("Translate. Reply with the translation only, nothing else at all.", &translation).unwrap();
    watcher.check();
    assert_eq!(*reported.lock().unwrap(), vec![vec!["002-translation-system.txt".to_string()]]);

    watcher.check();
    assert_eq!(reported.lock().unwrap().len(), 1);
}

/// Not in the Swift tests: the two kinds of error `write` gives, with the
/// text Swift gives for each (checked against the Swift store).
#[test]
fn prompt_store_errors_keep_their_swift_types_and_texts() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join("file"), "x").unwrap();
    let store = PromptFileStore::new(temp.path().join("file").join("prompts"));
    let refinement = PromptFileStore::descriptor("001-refinement-system.txt").unwrap();

    // The folder cannot be made: Foundation's error, not an UntypeError.
    let folder = store.write("Clean it.", &refinement).unwrap_err();
    assert!(folder.downcast_ref::<UntypeError>().is_none());
    let temp_name = temp.path().file_name().unwrap().to_str().unwrap();
    let folder_text = format!("The file “file” couldn’t be saved in the folder “{temp_name}”.");
    assert_eq!(folder.to_string(), folder_text);
    let provision = store.provision_missing().unwrap_err();
    assert!(provision.downcast_ref::<UntypeError>().is_none());
    assert_eq!(provision.to_string(), folder_text);

    // The file cannot be read: an UntypeError naming the path.
    let missing = store.read(&refinement).unwrap_err();
    assert_eq!(missing.code, "invalid_configuration");
    assert_eq!(
        missing.message,
        format!(
            "Unable to read prompt file {}: The file “001-refinement-system.txt” couldn’t be opened.",
            store.url(&refinement).display()
        )
    );

    // The file cannot be written (its path is a folder).
    let blocked = PromptFileStore::new(temp.path().join("prompts"));
    std::fs::create_dir_all(blocked.url(&refinement)).unwrap();
    let written = blocked.write("Clean it.", &refinement).unwrap_err();
    assert_eq!(
        written.downcast_ref::<UntypeError>().map(|error| error.message.clone()),
        Some(format!("Unable to write prompt file {}: The file “001-refinement-system.txt” couldn’t be saved in the folder “prompts”.", blocked.url(&refinement).display()))
    );
}

/// Not in the Swift tests: the timer path (`start`, the check off the
/// timer's task, `stop`), which Swift runs on the main run loop.
#[tokio::test(flavor = "multi_thread")]
async fn prompt_watcher_timer_reports_changes_until_stopped() {
    let temp = tempfile::tempdir().unwrap();
    let store = PromptFileStore::new(PromptFileStore::user_directory(temp.path()));
    store.provision_missing().unwrap();
    let reported: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = reported.clone();
    let watcher = PromptFileWatcher::new(store.clone(), Arc::new(move |changed| sink.lock().unwrap().push(changed)));
    watcher.start(0.02);

    let ask = PromptFileStore::descriptor("010-ask-system.txt").unwrap();
    store.write("Answer the request. A longer text than the default one was.", &ask).unwrap();
    for _ in 0..200 {
        if !reported.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(*reported.lock().unwrap(), vec![vec!["010-ask-system.txt".to_string()]]);

    watcher.stop();
    store.write("Answer the request, once more with another length of text.", &ask).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    assert_eq!(reported.lock().unwrap().len(), 1);
}
