//! Port of Tests/UntypeMacTests/SonioxBalanceTests.swift
#![cfg(feature = "stt")]

use std::collections::HashMap;

use jiff::Timestamp;
use untype_core::env_chain::EnvChain;
use untype_core::soniox_balance::{BalanceWarningPolicy, SonioxBalance, SonioxBalanceClient};

#[test]
fn soniox_balance_parses_the_organization_balance_response() {
    let json = br#"
    {"available_balance_usd": "3.40", "free_balance_usd": "0.00", "used_balance_usd": "46.60",
     "invoice_billing_enabled": false, "balance_exhausted": false, "autopay_enabled": true,
     "autopay_threshold_usd": null, "autopay_amount_usd": null, "has_payment_method": true, "has_payment_error": false}
    "#;
    let balance = SonioxBalance::parse(json).unwrap();
    assert_eq!(balance, SonioxBalance::new(3.4, false).with_autopay_enabled(true));
    assert!(SonioxBalance::parse(b"{}").is_err());
}

#[test]
fn balance_warning_shows_once_when_low_then_daily_and_again_after_top_up() {
    let mut policy = BalanceWarningPolicy::new(3600.0);
    let at = |seconds: i64| Timestamp::from_second(1_000_000 + seconds).unwrap();
    let low = SonioxBalance::new(3.4, false);
    let high = SonioxBalance::new(20.0, false);

    let off = policy.warning(&low, None, at(0));
    let above_threshold = policy.warning(&high, Some(5.0), at(0));
    let first = policy.warning(&low, Some(5.0), at(0));
    let repeated = policy.warning(&low, Some(5.0), at(600));
    let next_day = policy.warning(&low, Some(5.0), at(3601));
    let _ = policy.warning(&high, Some(5.0), at(3700));
    let after_top_up_and_drop = policy.warning(&low, Some(5.0), at(3800));

    assert_eq!(off, None);
    assert_eq!(above_threshold, None);
    let first = first.unwrap();
    assert!(first.contains("$3.40 left"));
    assert!(first.contains("below your $5.00 warning"));
    assert!(first.contains("28 h"));
    assert_eq!(repeated, None);
    assert!(next_day.is_some());
    assert!(after_top_up_and_drop.is_some());
}

#[test]
fn balance_warning_says_when_the_balance_is_used_up() {
    let message = BalanceWarningPolicy::message(&SonioxBalance::new(0.0, true), 5.0);
    assert!(message.contains("used up"));
}

#[test]
fn soniox_balance_is_read_with_the_organization_key_only() {
    let temp = tempfile::tempdir().unwrap();
    let chain = |shell: &[(&str, &str)]| {
        let shell: HashMap<String, String> =
            shell.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect();
        EnvChain::new(temp.path(), temp.path(), shell).unwrap()
    };
    let both = chain(&[("SONIOX_API_KEY", "project"), ("SONIOX_ORGANIZATION_API_KEY", "org")]);
    let project_only = chain(&[("SONIOX_API_KEY", "project")]);
    let none = chain(&[]);

    assert_eq!(SonioxBalanceClient::api_key(&both).as_deref(), Some("org"));
    assert_eq!(SonioxBalanceClient::api_key(&project_only), None);
    assert_eq!(SonioxBalanceClient::api_key(&none), None);
}

/// The part of `transcriptionWindowKeepsTheBalanceWarningUntilClosedOrChanged`
/// about the notice. The rest needs `MeetingTranscriptFeed` (UntypeMac), which
/// is not ported yet.
#[test]
fn transcription_window_keeps_the_balance_warning_until_closed_or_changed_notice_part() {
    let notice = |available| BalanceWarningPolicy::low_balance_notice(&SonioxBalance::new(available, false), Some(10.0));
    assert!(notice(9.02).unwrap().contains("$9.02 left"));
    assert_eq!(notice(20.0), None);
}

#[test]
fn the_notification_is_only_for_a_used_up_balance_and_once_per_time_it_runs_out() {
    let mut policy = BalanceWarningPolicy::default();
    let low = SonioxBalance::new(3.0, false);
    let empty = SonioxBalance::new(0.0, true);

    assert!(!policy.should_notify_used_up(&low));
    assert!(policy.should_notify_used_up(&empty));
    assert!(!policy.should_notify_used_up(&empty));
    let _ = policy.should_notify_used_up(&low);
    assert!(policy.should_notify_used_up(&empty));
}
