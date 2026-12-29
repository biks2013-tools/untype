//! The Soniox balance (Swift lines 1143–1209, 1284–1311).

use untype_core::env_chain::EnvChain;
use untype_core::soniox_balance::{BalanceAlertPreferences, BalanceWarningPolicy, SonioxBalance, SonioxBalanceClient};
use untype_core::untype_error::UntypeError;
use untype_core::untype_home::untype_home_directory;

use super::{UntypeUIModel, dispatch_to, seconds_since};
use crate::untype_ui_settings::UntypeUISettingsPatch;

impl UntypeUIModel {
    /// How often the balance is read while the warning is on. A dictation
    /// costs fractions of a cent, so this is often enough to warn in time.
    pub const BALANCE_CHECK_INTERVAL: f64 = 15.0 * 60.0;

    /// Settings → Speech → Soniox balance (nil or 0: off).
    pub fn set_balance_alert_threshold(&self, threshold_usd: Option<f64>) {
        let patch = UntypeUISettingsPatch {
            balance_alert: Some(BalanceAlertPreferences::new(threshold_usd)),
            ..Default::default()
        };
        if let Err(error) = self.merge_and_save(patch) {
            self.append_event(&format!("diagnostic.warning: {error}"));
            return;
        }
        let is_on = self.read(|state| state.settings.balance_alert.is_on());
        self.append_event(&format!(
            "config.saved: low balance warning {}",
            if is_on {
                format!("below {}", BalanceWarningPolicy::format_usd(threshold_usd.unwrap_or(0.0)))
            } else {
                "off".to_string()
            }
        ));
        self.inner().balance_warning_policy = BalanceWarningPolicy::default();
        self.check_soniox_balance(true);
    }

    pub fn start_balance_watch(&self) {
        let previous = self.inner().balance_timer.take();
        if let Some(previous) = previous {
            previous.cancel();
        }
        let timer = self.repeating_timer(Self::BALANCE_CHECK_INTERVAL, |model| model.check_soniox_balance(true));
        self.inner().balance_timer = Some(timer);
        self.check_soniox_balance(true);
    }

    /// Reads the Soniox balance and, below the user's threshold, writes a
    /// warning row in History (and a macOS notification). Without
    /// `force` it is skipped when the last read is recent.
    pub fn check_soniox_balance(&self, force: bool) {
        if !self.read(|state| state.settings.balance_alert.is_on()) {
            self.publish(|state| state.balance_status.clear());
            self.transcript_feed.set_account_warning(None);
            return;
        }
        let last = self.inner().last_balance_check;
        if !force && last.is_some_and(|last| seconds_since(self.system.now(), last) < 5.0 * 60.0) {
            return;
        }
        if self.read(|state| state.balance_checking) {
            return;
        }
        let env = EnvChain::new(
            &std::env::current_dir().unwrap_or_else(|_| "/".into()),
            &untype_home_directory(),
            std::env::vars_os()
                .map(|(key, value)| (key.to_string_lossy().into_owned(), value.to_string_lossy().into_owned()))
                .collect(),
        );
        let Some(key) = env.ok().and_then(|env| SonioxBalanceClient::api_key(&env)) else {
            self.publish(|state| {
                state.balance_status = format!(
                    "The balance needs a Soniox organization API key; the transcription key cannot read it. {}",
                    SonioxBalanceClient::HOW_TO_GET_KEY
                );
            });
            return;
        };
        self.inner().last_balance_check = Some(self.system.now());
        self.publish(|state| state.balance_checking = true);
        let (main, model_box) = (self.main.clone(), self.model_box());
        let fetch = self.system.fetch_soniox_balance(key);
        self.main.detached(async move {
            let result = fetch.await;
            dispatch_to(&main, &model_box, move |model| model.balance_checked(result));
        });
    }

    fn balance_checked(&self, result: Result<SonioxBalance, UntypeError>) {
        self.publish(|state| state.balance_checking = false);
        let now = self.system.now();
        let time = self.system.short_time(now);
        let threshold = self.read(|state| state.settings.balance_alert.threshold_usd);
        match result {
            Ok(balance) => {
                let left = BalanceWarningPolicy::format_usd(balance.available_usd);
                self.publish(|state| state.balance_status = format!("{left} left · checked at {time}"));
                self.append_event(&format!("diagnostic.info: [untype] soniox balance {left}"));
                self.transcript_feed
                    .set_account_warning(BalanceWarningPolicy::low_balance_notice(&balance, threshold).as_deref());
                let warning = self.inner().balance_warning_policy.warning(&balance, threshold, now);
                if let Some(warning) = warning {
                    self.publish(|state| state.timeline.commit_error(&warning));
                    self.append_event(&format!("diagnostic.warning: {warning}"));
                }
                // The notification is kept for the moment nothing works any more;
                // it shares the billing alert's identifier, so the two never stack.
                let notify = self.inner().balance_warning_policy.should_notify_used_up(&balance);
                if notify {
                    self.system.notify(
                        "untype can't transcribe",
                        &BalanceWarningPolicy::message(&balance, threshold.unwrap_or(0.0)),
                        "soniox_billing",
                    );
                    self.append_event("diagnostic.info: [untype] user alerted: soniox balance used up");
                }
            }
            Err(error) => {
                let message = &error.message;
                self.publish(|state| state.balance_status = format!("Balance not read ({time}): {message}"));
                self.append_event(&format!("diagnostic.warning: {message}"));
            }
        }
    }
}
