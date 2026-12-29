//! Port of Tests/UntypeCoreTests/UserDictionaryTests.swift
//!
//! Left for the module it needs (`ElevenLabsTranscriberOptions`, feature
//! `stt`): elevenLabsGetsTheDictionaryWordsItCanTake.
#![cfg(feature = "protocol")]

use std::os::unix::fs::PermissionsExt as _;

use untype_core::user_dictionary::*;

// plan-073: the user's dictionary of names, abbreviations and terms.

#[test]
fn a_word_is_added_once_as_typed() {
    let mut dictionary = UserDictionary::default();
    dictionary.add("  BikS2013 ").unwrap();
    dictionary.add("Claude   Code").unwrap();
    assert_eq!(dictionary.terms(), ["BikS2013", "Claude Code"]);
    assert!(dictionary.add("biks2013").is_err());
    assert!(dictionary.add("   ").is_err());
    assert!(dictionary.add(&"a".repeat(61)).is_err());
    dictionary.remove("BikS2013");
    assert_eq!(dictionary.terms(), ["Claude Code"]);
}

#[test]
fn what_a_word_is_heard_as_is_stored_once() {
    let mut dictionary = UserDictionary::default();
    dictionary.add("biks").unwrap();
    dictionary.add("cmux").unwrap();
    assert_eq!(dictionary.note_heard("Biks.", "biks"), HeardResult::Correct);
    assert_eq!(dictionary.note_heard(" “Bix”. ", "biks"), HeardResult::Added("Bix".to_string()));
    assert_eq!(dictionary.note_heard("bix", "biks"), HeardResult::Known("bix".to_string()));
    assert_eq!(dictionary.note_heard("bix", "cmux"), HeardResult::TakenBy("biks".to_string()));
    assert_eq!(dictionary.note_heard("biks", "cmux"), HeardResult::TakenBy("biks".to_string()));
    assert_eq!(dictionary.entries()[0].heard_as, ["Bix"]);
    dictionary.remove_heard("Bix", "biks");
    assert!(dictionary.entries()[0].heard_as.is_empty());
}

#[test]
fn recognised_text_is_rewritten_with_whole_words_only() {
    let corrector = DictionaryCorrector::new(&UserDictionary::new(vec![
        DictionaryEntry::new("biks").with_heard_as(["bix", "μπικς"]),
        DictionaryEntry::new("BikS2013").with_heard_as(["bix 2013", "biks 2013"]),
        DictionaryEntry::new("cmux").with_heard_as(["see mux"]),
    ]));
    assert_eq!(
        corrector.apply("Το Bix είναι ο λογαριασμός, όχι το bixby."),
        "Το biks είναι ο λογαριασμός, όχι το bixby."
    );
    assert_eq!(corrector.apply("στείλ' το στο μπικς."), "στείλ' το στο biks.");
    // The longer form wins, and spaces between its words may vary.
    assert_eq!(corrector.apply("user Bix  2013, repo biks 2013"), "user BikS2013, repo BikS2013");
    // The word itself gets its own capitals.
    assert_eq!(corrector.apply("BIKS2013 and CMUX"), "BikS2013 and cmux");
    assert_eq!(corrector.apply("I can See Mux now"), "I can cmux now");
    assert_eq!(corrector.apply("nothing to change"), "nothing to change");
}

#[test]
fn an_empty_dictionary_changes_nothing() {
    let corrector = DictionaryCorrector::new(&UserDictionary::EMPTY);
    assert!(corrector.is_empty());
    assert_eq!(corrector.apply("as it is"), "as it is");
}

#[test]
fn the_dictionary_is_saved_for_the_user_only_and_read_back() {
    let temp = tempfile::tempdir().unwrap();
    let url = temp.path().join("untype-dictionary").join("dictionary.json");
    assert_eq!(UserDictionaryStore::load(&url).unwrap(), UserDictionary::EMPTY);
    let mut dictionary = UserDictionary::default();
    dictionary.add("BikS2013").unwrap();
    dictionary.note_heard("bix 2013", "BikS2013");
    UserDictionaryStore::save(&dictionary, &url).unwrap();
    assert_eq!(UserDictionaryStore::load(&url).unwrap(), dictionary);
    assert_eq!(std::fs::metadata(&url).unwrap().permissions().mode() & 0o777, 0o600);
    std::fs::write(&url, "not a dictionary").unwrap();
    assert!(UserDictionaryStore::load(&url).is_err());
}
