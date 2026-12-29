//! The clocks of the animated views: `ProcessInfo.processInfo.systemUptime` and `Date()`.

use std::cell::Cell;

use jiff::Timestamp;
use untype_mac::av_foundation_audio_source::system_uptime;

thread_local! {
    static FROZEN: Cell<Option<(f64, Timestamp)>> = const { Cell::new(None) };
}

/// Stops both clocks (the scenes of `examples/app_scenes.rs`); None lets them run.
pub fn freeze(at: Option<(f64, Timestamp)>) {
    FROZEN.set(at);
}

pub fn is_frozen() -> bool {
    FROZEN.get().is_some()
}

/// `ProcessInfo.processInfo.systemUptime`.
pub fn uptime() -> f64 {
    FROZEN.get().map_or_else(system_uptime, |(uptime, _)| uptime)
}

/// `Date()`.
pub fn now() -> Timestamp {
    FROZEN.get().map_or_else(Timestamp::now, |(_, now)| now)
}

/// `Date().timeIntervalSinceReferenceDate`.
pub fn seconds_since_reference_date() -> f64 {
    now().as_nanosecond() as f64 / 1e9 - 978_307_200.0
}

/// `TimelineView(.animation(minimumInterval:))`: the time its content is drawn for. GPUI draws at
/// every refresh of the display; a frame that comes before the interval is over is drawn for the
/// same time as the one before, as SwiftUI leaves the content as it is then.
#[derive(Default)]
pub struct Timeline {
    shown: Option<f64>,
}

impl Timeline {
    pub fn tick(&mut self, minimum_interval: f64) -> f64 {
        let now = uptime();
        // A refresh is never early by more than a fraction of a frame.
        match self.shown {
            Some(shown) if now >= shown && now - shown < minimum_interval - 0.002 => shown,
            _ => {
                self.shown = Some(now);
                now
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timeline_keeps_its_time_until_the_interval_is_over() {
        let date = Timestamp::from_second(1_798_360_200).unwrap();
        let mut timeline = Timeline::default();
        let mut at = |uptime: f64| {
            freeze(Some((uptime, date)));
            timeline.tick(1.0 / 30.0)
        };
        assert_eq!(at(10.0), 10.0);
        assert_eq!(at(10.017), 10.0);
        assert_eq!(at(10.0334), 10.0334);
        // The clock was set back.
        assert_eq!(at(3.0), 3.0);
        assert_eq!(seconds_since_reference_date(), 820_053_000.0);
        freeze(None);
        assert!(!is_frozen());
    }
}
