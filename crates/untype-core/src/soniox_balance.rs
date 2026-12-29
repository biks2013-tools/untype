//! Port of Sources/UntypeCore/SonioxBalance.swift

use std::time::Duration;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::env_chain::EnvChain;
use crate::soniox_transcriber::url_session_error;
use crate::swift_compat;
use crate::untype_error::UntypeError;

/// Settings → Speech → Soniox balance: warn in History when the
/// Soniox credit drops below an amount the user chose.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BalanceAlertPreferences {
    /// Warn below this many US dollars (nil or 0: off).
    #[serde(rename = "thresholdUsd", default, skip_serializing_if = "Option::is_none")]
    pub threshold_usd: Option<f64>,
}

impl BalanceAlertPreferences {
    /// The amount offered when the user switches the warning on.
    pub const SUGGESTED_THRESHOLD_USD: f64 = 5.0;

    pub fn new(threshold_usd: Option<f64>) -> Self {
        Self { threshold_usd }
    }

    pub fn is_on(&self) -> bool {
        self.threshold_usd.unwrap_or(0.0) > 0.0
    }
}

/// The Soniox organization's credit, from GET /v1/organization/balance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SonioxBalance {
    pub available_usd: f64,
    pub exhausted: bool,
    pub autopay_enabled: bool,
}

impl SonioxBalance {
    /// The Swift initializer with `autopayEnabled` at its default, false.
    pub fn new(available_usd: f64, exhausted: bool) -> Self {
        Self { available_usd, exhausted, autopay_enabled: false }
    }

    pub fn with_autopay_enabled(mut self, autopay_enabled: bool) -> Self {
        self.autopay_enabled = autopay_enabled;
        self
    }

    /// Soniox sends the amounts as strings ("12.34"); numbers are accepted too.
    pub fn parse(data: &[u8]) -> Result<Self, UntypeError> {
        let Some(Value::Object(object)) = swift_compat::json_object(data) else {
            return Err(UntypeError::soniox_protocol("Soniox balance response is not a JSON object."));
        };
        let Some(available) = object.get("available_balance_usd").and_then(Self::amount) else {
            return Err(UntypeError::soniox_protocol("Soniox balance response has no available_balance_usd."));
        };
        Ok(Self {
            available_usd: available,
            exhausted: swift_compat::json_as_bool(object.get("balance_exhausted")).unwrap_or(available <= 0.0),
            autopay_enabled: swift_compat::json_as_bool(object.get("autopay_enabled")).unwrap_or(false),
        })
    }

    /// PORT-NOTE: Swift's `Double(String)` also reads hexadecimal numbers
    /// ("0x1p3"); Rust's does not. Amounts are decimal.
    fn amount(value: &Value) -> Option<f64> {
        match value {
            Value::Number(number) => number.as_f64(),
            // A JSON boolean is an NSNumber.
            Value::Bool(flag) => Some(if *flag { 1.0 } else { 0.0 }),
            Value::String(text) => swift_compat::trim_whitespaces(text).parse().ok(),
            _ => None,
        }
    }
}

pub enum SonioxBalanceClient {}

impl SonioxBalanceClient {
    pub const ENDPOINT: &'static str = "https://api.soniox.com/v1/organization/balance";
    /// Soniox serves the balance to organization keys only (prefix
    /// `snx_org_`); the transcription key, a project key, gets HTTP 403
    /// (checked live 2026-11-24), so it is never tried.
    pub const ORGANIZATION_KEY_NAME: &'static str = "SONIOX_ORGANIZATION_API_KEY";

    /// How to get the key, for the Settings status line.
    pub const HOW_TO_GET_KEY: &'static str = "In console.soniox.com open Settings → Organization API keys → Create API key (organization admins only), then paste it as Soniox organization key in Settings → Permissions & Keys.";

    /// Swift `apiKey(from:)`.
    pub fn api_key(env: &EnvChain) -> Option<String> {
        env.get(Self::ORGANIZATION_KEY_NAME).map(|found| found.value)
    }

    pub async fn fetch(api_key: &str) -> Result<SonioxBalance, UntypeError> {
        Self::fetch_from(Self::ENDPOINT, api_key).await
    }

    /// `fetch` from another address, for tests (Swift takes a `URLSession`
    /// for that).
    #[doc(hidden)]
    pub async fn fetch_from(endpoint: &str, api_key: &str) -> Result<SonioxBalance, UntypeError> {
        let (status, data) = Self::request(endpoint, api_key).await.map_err(|error| {
            UntypeError::soniox_network(format!("Soniox balance could not be read: {error}"))
        })?;
        match status {
            200..=299 => SonioxBalance::parse(&data),
            401 | 403 => Err(UntypeError::soniox_auth(format!(
                "Soniox refused the organization key (HTTP {status}). It must be an organization API key (it starts with snx_org_) with the balance permission on. {}",
                Self::HOW_TO_GET_KEY
            ))),
            _ => Err(UntypeError::soniox_network(format!("Soniox balance request failed (HTTP {status})."))),
        }
    }

    async fn request(endpoint: &str, api_key: &str) -> Result<(u16, bytes::Bytes), swift_compat::URLError> {
        let host = url::Url::parse(endpoint).ok().and_then(|url| url.host_str().map(str::to_string)).unwrap_or_default();
        let failed = |error: reqwest::Error| url_session_error(&error, &host);
        let client = reqwest::Client::builder().build().map_err(failed)?;
        let response = client
            .get(endpoint)
            .timeout(Duration::from_secs(15))
            .header("Authorization", format!("Bearer {api_key}"))
            .send()
            .await
            .map_err(failed)?;
        let status = response.status().as_u16();
        Ok((status, response.bytes().await.map_err(failed)?))
    }
}

/// Decides when a low balance is worth a Transcript warning: once when the
/// balance drops below the threshold, again only after `repeatInterval` while
/// it stays low, and afresh after it has been topped up above the threshold.
/// Pure, so the rule is testable apart from the network and the UI.
#[derive(Clone, Copy, Debug)]
pub struct BalanceWarningPolicy {
    /// Seconds.
    pub repeat_interval: f64,
    last_warned: Option<Timestamp>,
    notified_used_up: bool,
}

/// `repeatInterval` at its default, 24 hours.
impl Default for BalanceWarningPolicy {
    fn default() -> Self {
        Self::new(24.0 * 60.0 * 60.0)
    }
}

impl BalanceWarningPolicy {
    pub fn new(repeat_interval: f64) -> Self {
        Self { repeat_interval, last_warned: None, notified_used_up: false }
    }

    /// The warning to show now, or nil.
    pub fn warning(&mut self, balance: &SonioxBalance, threshold_usd: Option<f64>, now: Timestamp) -> Option<String> {
        let Some(threshold) =
            threshold_usd.filter(|threshold| *threshold > 0.0 && balance.available_usd < *threshold)
        else {
            self.last_warned = None;
            return None;
        };
        if let Some(last_warned) = self.last_warned
            && now.duration_since(last_warned).as_secs_f64() < self.repeat_interval
        {
            return None;
        }
        self.last_warned = Some(now);
        Some(Self::message(balance, threshold))
    }

    /// A macOS notification is posted only when the balance is used up (a low
    /// balance is told in History alone): once, and again only after a
    /// top-up has been spent.
    pub fn should_notify_used_up(&mut self, balance: &SonioxBalance) -> bool {
        if !(balance.exhausted || balance.available_usd <= 0.0) {
            self.notified_used_up = false;
            return false;
        }
        if self.notified_used_up {
            return false;
        }
        self.notified_used_up = true;
        true
    }

    /// The standing notice while the balance is below the threshold (not
    /// throttled: the Transcription window shows it for as long as it holds).
    pub fn low_balance_notice(balance: &SonioxBalance, threshold_usd: Option<f64>) -> Option<String> {
        let threshold = threshold_usd.filter(|threshold| *threshold > 0.0 && balance.available_usd < *threshold)?;
        Some(Self::message(balance, threshold))
    }

    pub fn message(balance: &SonioxBalance, threshold_usd: f64) -> String {
        if balance.exhausted || balance.available_usd <= 0.0 {
            return "Your Soniox balance is used up: dictation and meeting recording stop working. Add funds at console.soniox.com.".to_string();
        }
        let left = Self::format_usd(balance.available_usd);
        let hours = balance.available_usd / SonioxPricing::REALTIME_USD_PER_HOUR;
        let autopay = if balance.autopay_enabled { " Auto top-up is on in Soniox." } else { "" };
        format!(
            "Soniox balance is low: {left} left (below your {} warning), about {} h of dictation. Add funds at console.soniox.com.{autopay}",
            Self::format_usd(threshold_usd),
            hours.floor() as i64
        )
    }

    /// `String(format: "$%.2f", value)`: the exact binary value, a tie to
    /// the even digit, which is what Rust's formatting does as well.
    pub fn format_usd(value: f64) -> String {
        if value.is_nan() {
            return "$nan".to_string();
        }
        format!("${value:.2}")
    }
}

pub enum SonioxPricing {}

impl SonioxPricing {
    /// Real-time transcription, pay-as-you-go (soniox.com/pricing, 2026-11).
    pub const REALTIME_USD_PER_HOUR: f64 = 0.12;
}
