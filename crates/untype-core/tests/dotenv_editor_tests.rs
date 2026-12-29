//! Port of Tests/UntypeCoreTests/DotenvEditorTests.swift

use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;

use untype_core::config_resolver::ConfigResolver;
use untype_core::dotenv::Dotenv;
use untype_core::dotenv_editor::DotenvEditor;
use untype_core::swift_compat;

fn values(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

#[test]
fn dotenv_editor_activates_commented_template_line_in_place() {
    let template = "# Soniox API key. Required when UNTYPE_STT_PROVIDER is soniox (the default).\n# SONIOX_API_KEY=\n\n# ElevenLabs API key.\n# ELEVENLABS_API_KEY=\n";
    let result = DotenvEditor::apply(&values(&[("SONIOX_API_KEY", "sk_live_123")]), template);
    assert_eq!(
        result,
        "# Soniox API key. Required when UNTYPE_STT_PROVIDER is soniox (the default).\nSONIOX_API_KEY=sk_live_123\n\n# ElevenLabs API key.\n# ELEVENLABS_API_KEY=\n"
    );
}

#[test]
fn dotenv_editor_replaces_active_line_and_drops_duplicates() {
    let contents = "# header\nAZURE_OPENAI_DEPLOYMENT=gpt-5.1\nOTHER=keep me\nexport AZURE_OPENAI_DEPLOYMENT=gpt-4.1-mini";
    let result = DotenvEditor::apply(&values(&[("AZURE_OPENAI_DEPLOYMENT", "gpt-5.4")]), contents);
    assert_eq!(result, "# header\nAZURE_OPENAI_DEPLOYMENT=gpt-5.4\nOTHER=keep me");
}

#[test]
fn dotenv_editor_appends_unknown_key_and_unsets_by_commenting() {
    let contents = "SONIOX_API_KEY=abc\n";
    let appended = DotenvEditor::apply(&values(&[("GOOGLE_API_KEY", "g-1")]), contents);
    assert_eq!(appended, "SONIOX_API_KEY=abc\n\nGOOGLE_API_KEY=g-1\n");

    let unset = DotenvEditor::apply(&values(&[("SONIOX_API_KEY", "   ")]), &appended);
    assert_eq!(unset, "# SONIOX_API_KEY=\n\nGOOGLE_API_KEY=g-1\n");

    // Unsetting a key that is not active leaves the file untouched.
    assert_eq!(DotenvEditor::apply(&values(&[("ELEVENLABS_API_KEY", "")]), &unset), unset);
}

#[test]
fn dotenv_editor_quotes_values_the_parser_would_mangle() {
    let result = DotenvEditor::apply(
        &values(&[("AZURE_OPENAI_ENDPOINT", "https://x.openai.azure.com/#frag"), ("GOOGLE_API_KEY", " padded ")]),
        "",
    );
    let parsed = Dotenv::parse(&result, "test").unwrap();
    assert_eq!(parsed.get("AZURE_OPENAI_ENDPOINT").map(String::as_str), Some("https://x.openai.azure.com/#frag"));
    assert_eq!(parsed.get("GOOGLE_API_KEY").map(String::as_str), Some("padded"));
}

#[test]
fn dotenv_editor_upsert_creates_file_from_template_with_private_permissions() {
    let temp = tempfile::tempdir().unwrap();
    let url = DotenvEditor::user_env_url(temp.path());
    assert!(!url.exists());

    DotenvEditor::upsert(&values(&[("SONIOX_API_KEY", "sk_test")]), &url).unwrap();

    let attributes = std::fs::metadata(&url).unwrap();
    assert_eq!(attributes.permissions().mode() & 0o7777, 0o600);
    let folder_attributes = std::fs::metadata(swift_compat::deleting_last_path_component(&url)).unwrap();
    assert_eq!(folder_attributes.permissions().mode() & 0o7777, 0o700);

    let written = std::fs::read_to_string(&url).unwrap();
    assert!(written.contains("\nSONIOX_API_KEY=sk_test\n"));
    assert!(written.contains("# ELEVENLABS_API_KEY="));
    assert!(written.starts_with("# untype configuration"));
    assert_eq!(DotenvEditor::read(&url).unwrap(), values(&[("SONIOX_API_KEY", "sk_test")]));

    // The resolver picks the value up from the user-level file.
    let resolver = ConfigResolver::new(temp.path(), temp.path(), HashMap::new());
    let config = resolver.resolve(&["--no-refine".to_string()]).unwrap();
    assert_eq!(config.api_key, "sk_test");
}

#[test]
fn dotenv_editor_upsert_preserves_unrelated_content_of_existing_file() {
    let temp = tempfile::tempdir().unwrap();
    let url = DotenvEditor::user_env_url(temp.path());
    std::fs::create_dir_all(swift_compat::deleting_last_path_component(&url)).unwrap();
    std::fs::write(&url, "# my notes\nUNTYPE_LANGUAGES=el,en\nSONIOX_API_KEY=old\n").unwrap();

    DotenvEditor::upsert(&values(&[("SONIOX_API_KEY", "new"), ("ELEVENLABS_API_KEY", "xi")]), &url).unwrap();

    assert_eq!(
        std::fs::read_to_string(&url).unwrap(),
        "# my notes\nUNTYPE_LANGUAGES=el,en\nSONIOX_API_KEY=new\n\nELEVENLABS_API_KEY=xi\n"
    );
}

/// Not in the Swift tests: the errors of `upsert`, with the texts the Swift
/// `DotenvEditor.upsert` gave for the same files.
#[test]
fn dotenv_editor_upsert_errors_read_as_in_swift() {
    use std::os::unix::fs::PermissionsExt as _;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::write(root.join("file"), "x").unwrap();
    std::fs::create_dir(root.join("prompts")).unwrap();
    std::fs::create_dir(root.join("ro")).unwrap();
    std::fs::set_permissions(root.join("ro"), std::fs::Permissions::from_mode(0o555)).unwrap();
    std::fs::write(root.join("bad.env"), [0xff, 0xfe]).unwrap();
    let one = values(&[("A", "1")]);
    let message = |relative: &str| -> String {
        let error = DotenvEditor::upsert(&one, &root.join(relative)).unwrap_err();
        assert_eq!(error.code, "invalid_configuration");
        error.message.replace(root.to_str().unwrap(), "<T>")
    };

    assert_eq!(message("file/x/.env"), "Unable to write <T>/file/x/.env: The file “x” couldn’t be saved in the folder “file”.");
    assert_eq!(
        message("ro/.env"),
        "Unable to write <T>/ro/.env: You don’t have permission to save the file “.env” in the folder “ro”."
    );
    assert_eq!(
        message("ro/sub/.env"),
        "Unable to write <T>/ro/sub/.env: You don’t have permission to save the file “sub” in the folder “ro”."
    );
    assert_eq!(message("prompts"), "Unable to read <T>/prompts: The file “prompts” couldn’t be opened.");
    assert_eq!(
        message("bad.env"),
        "Unable to read <T>/bad.env: The file couldn’t be opened because it isn’t in the correct format."
    );
    std::fs::set_permissions(root.join("ro"), std::fs::Permissions::from_mode(0o755)).unwrap();
}
