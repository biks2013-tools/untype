//! The calendar: reminders and names (Swift lines 3463–3622).

use jiff::Timestamp;
use jiff::tz::TimeZone;
use untype_core::swift_compat;

use super::{UntypeUIModel, seconds_since};
use crate::meeting_calendar::{CalendarCommand, CalendarMeeting, MeetingCalendar};

const CALENDAR_REFRESH_INTERVAL: f64 = 5.0 * 60.0;

impl UntypeUIModel {
    fn set_calendar_status(&self, status: impl Into<String>) {
        let status = status.into();
        self.publish(|state| state.calendar_status = status);
    }

    fn calendar_command_line(&self) -> Option<String> {
        self.read(|state| state.settings.meeting.calendar_command_line())
    }

    /// Starts (or stops, when the calendar is off) reading the calendar and
    /// checking for meetings that start.
    pub fn start_calendar_watch(&self) {
        let timer = {
            let mut inner = self.inner();
            inner.calendar_meetings.clear();
            inner.calendar_me = None;
            inner.calendar_refreshed_at = None;
            inner.calendar_timer.take()
        };
        if let Some(timer) = timer {
            timer.cancel();
        }
        if self.calendar_command_line().is_none() {
            self.set_calendar_status("");
            self.with_overlay(|overlay| {
                if overlay.reminder_meeting_id().is_some() {
                    overlay.hide_now();
                }
            });
            return;
        }
        self.set_calendar_status("Reading the calendar…");
        let timer = self.repeating_timer(15.0, |model| model.calendar_tick());
        self.inner().calendar_timer = Some(timer);
        self.calendar_tick();
    }

    fn calendar_tick(&self) {
        let now = self.system.now();
        let (refreshed_at, refreshing) = {
            let inner = self.inner();
            (inner.calendar_refreshed_at, inner.calendar_refreshing)
        };
        let stale = refreshed_at.is_none_or(|refreshed_at| {
            seconds_since(now, refreshed_at) >= CALENDAR_REFRESH_INTERVAL || !is_same_day(refreshed_at, now)
        });
        if stale && !refreshing {
            let model_box = self.model_box();
            self.main.task(async move {
                if let Some(model) = model_box.model() {
                    model.refresh_calendar().await;
                }
                if let Some(model) = model_box.model() {
                    model.check_reminder();
                }
            });
        }
        self.check_reminder();
    }

    /// Awaited on the main thread only; the views call `reload_calendar`.
    pub(super) async fn refresh_calendar(&self) {
        let Some(line) = self.calendar_command_line() else {
            return;
        };
        if std::mem::replace(&mut self.inner().calendar_refreshing, true) {
            return;
        }
        self.read_calendar(&line).await;
        let now = self.system.now();
        let mut inner = self.inner();
        inner.calendar_refreshing = false;
        inner.calendar_refreshed_at = Some(now);
    }

    /// Swift `Task { await model.refreshCalendar() }` of a view.
    pub fn reload_calendar(&self) {
        let model = self.strong();
        self.main.task(async move { model.refresh_calendar().await });
    }

    async fn read_calendar(&self, line: &str) {
        let day = match CalendarCommand::new(line) {
            Ok(command) => {
                let meetings = self.system.calendar_meetings(command, self.system.now());
                self.main.off_main(meetings).await
            }
            Err(error) => Err(error),
        };
        match day {
            Ok((me, meetings)) => {
                if self.calendar_command_line().as_deref() != Some(line) {
                    return;
                }
                {
                    let mut inner = self.inner();
                    inner.calendar_me = Some(me.clone());
                    inner.calendar_meetings = meetings.clone();
                }
                self.set_calendar_status(self.calendar_summary(&meetings, &me));
            }
            Err(error) => {
                let message = error.to_string();
                if self.read(|state| state.calendar_status != message) {
                    self.append_event(&format!("diagnostic.warning: [untype] calendar: {message}"));
                }
                self.set_calendar_status(message);
            }
        }
    }

    fn calendar_summary(&self, meetings: &[CalendarMeeting], me: &str) -> String {
        let attended: Vec<&CalendarMeeting> =
            meetings.iter().filter(|meeting| MeetingCalendar::is_attended(meeting, me)).collect();
        let now = self.system.now();
        let next = attended.iter().filter(|meeting| meeting.end > now).min_by_key(|meeting| meeting.start);
        let count = if attended.len() == 1 {
            "1 meeting today".to_string()
        } else {
            format!("{} meetings today", attended.len())
        };
        let Some(next) = next else {
            return count;
        };
        format!(
            "{count} · next: {} at {}",
            MeetingCalendar::clean_subject(&next.subject),
            self.system.hours_and_minutes(next.start)
        )
    }

    /// Shows the "starting now" card when a meeting starts (waiting while
    /// a dictation or another card is on screen), and takes it away when
    /// it is no longer due.
    fn check_reminder(&self) {
        let Some(overlay) = self.overlay() else {
            return;
        };
        let recording = self.meeting_recorder.is_recording() || self.read(|state| state.meeting_busy);
        let now = self.system.now();
        let (me, due) = {
            let inner = self.inner();
            let Some(me) = inner.calendar_me.clone() else {
                return;
            };
            let due = inner.reminder_queue.current(now, &inner.calendar_meetings, &me, recording).cloned();
            (me, due)
        };
        let shown = overlay.reminder_meeting_id();
        let Some(due) = due else {
            if shown.is_some() {
                overlay.hide_now();
            }
            return;
        };
        let caption = MeetingCalendar::reminder_caption(&due, now);
        if shown.as_deref() == Some(&*due.id) {
            overlay.update_reminder_caption(&caption);
        } else if overlay.overlay_phase() == "idle" && !self.is_hotkey_pressed() {
            overlay.show_reminder(
                &due.id,
                &caption,
                &MeetingCalendar::clean_subject(&due.subject),
                &MeetingCalendar::reminder_detail(&due, &me),
            );
            self.append_event(&format!("diagnostic.info: [untype] meeting reminder: {}", due.subject));
        }
    }

    /// The meeting of the reminder on screen.
    fn reminded_meeting(&self) -> Option<CalendarMeeting> {
        let id = self.overlay()?.reminder_meeting_id()?;
        self.inner().calendar_meetings.iter().find(|meeting| meeting.id == id).cloned()
    }

    /// Record on the reminder: the recording is that meeting.
    pub fn record_reminded_meeting(&self) {
        let Some(meeting) = self.reminded_meeting() else {
            self.with_overlay(|overlay| overlay.hide_now());
            return;
        };
        self.inner().reminder_queue.handle(&meeting);
        self.append_event(&format!("diagnostic.info: [untype] meeting reminder: Record ({})", meeting.subject));
        self.with_overlay(|overlay| overlay.hide_now());
        if self.meeting_recorder.is_recording() || self.read(|state| state.meeting_busy) {
            return;
        }
        self.inner().recording_calendar_meeting = Some(meeting);
        self.toggle_meeting_recording();
    }

    pub fn dismiss_reminder(&self) {
        if let Some(meeting) = self.reminded_meeting() {
            self.inner().reminder_queue.handle(&meeting);
            self.append_event(&format!("diagnostic.info: [untype] meeting reminder: dismissed ({})", meeting.subject));
        }
        self.with_overlay(|overlay| overlay.hide_now());
    }

    /// Settings → Meetings → Calendar → Calendar command (FR-87): saved
    /// trimmed (empty: the calendar is off), then read again.
    pub fn set_calendar_command(&self, line: &str) {
        let trimmed = swift_compat::trim_whitespaces_and_newlines(line);
        let command = (!trimmed.is_empty()).then(|| trimmed.to_string());
        let mut meeting = self.read(|state| state.settings.meeting.clone());
        if meeting.calendar_command_line() == command {
            return;
        }
        if command.is_some()
            && let Err(error) = CalendarCommand::new(trimmed)
        {
            let status = error.to_string();
            self.set_calendar_status(status.clone());
            self.append_event(&format!("diagnostic.warning: [untype] calendar: {status}"));
            return;
        }
        meeting.calendar_command = command;
        self.set_meeting_preferences(meeting);
        self.start_calendar_watch();
    }
}

/// `Calendar.current.isDate(_:inSameDayAs:)`.
fn is_same_day(a: Timestamp, b: Timestamp) -> bool {
    let zone = TimeZone::system();
    a.to_zoned_datetime(zone.clone()).date() == b.to_zoned_datetime(zone).date()
}
