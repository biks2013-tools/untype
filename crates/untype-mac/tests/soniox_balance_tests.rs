//! Port of Tests/UntypeMacTests/SonioxBalanceTests.swift
//!
//! The other tests of the file are in untype-core.
#![cfg(feature = "models")]

use untype_core::soniox_balance::{BalanceWarningPolicy, SonioxBalance};
use untype_mac::transcription_window::MeetingTranscriptFeed;

#[test]
fn transcription_window_keeps_the_balance_warning_until_closed_or_changed() {
    let feed = MeetingTranscriptFeed::new();
    let low = BalanceWarningPolicy::low_balance_notice(&SonioxBalance::new(9.02, false), Some(10.0));
    let lower = BalanceWarningPolicy::low_balance_notice(&SonioxBalance::new(8.5, false), Some(10.0));
    assert!(low.as_ref().unwrap().contains("$9.02 left"));
    assert_eq!(BalanceWarningPolicy::low_balance_notice(&SonioxBalance::new(20.0, false), Some(10.0)), None);

    feed.set_account_warning(low.as_deref());
    assert_eq!(feed.account_warning(), low);
    feed.dismiss_account_warning();
    feed.set_account_warning(low.as_deref());
    assert_eq!(feed.account_warning(), None);
    feed.set_account_warning(lower.as_deref());
    assert_eq!(feed.account_warning(), lower);
    feed.set_account_warning(None);
    assert_eq!(feed.account_warning(), None);
}
