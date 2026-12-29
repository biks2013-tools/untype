//! Behaviour of the tool windows, from inside the process: no keyboard or mouse event is made.
//! Prints `RESULT <what> <ok|FAILED> <detail>`.

use std::path::Path;

use untype::shell::dialog::open_dialog;
use untype::shell::panels::open_modal_panel;

use super::*;

pub fn check(what: &str, ok: bool, detail: impl std::fmt::Debug) {
    println!("RESULT {what} {} {detail:?}", if ok { "ok" } else { "FAILED" });
}

async fn capture(name: &str, window: &ToolWindow, cx: &AsyncApp) {
    wait(cx, 0.4).await;
    println!("CAPTURE {name} {}", window.ns_window.windowNumber());
    wait(cx, 1.6).await;
}

/// Replaces the text of the field that has the keyboard, as the input method does, and presses Return.
async fn type_and_return(window: AnyWindowHandle, text: &str, cx: &mut AsyncApp) {
    let on = |cx: &mut AsyncApp, work: &dyn Fn(&mut Window, &mut App)| cx.update(|cx| window.update(cx, |_, window, cx| work(window, cx))).unwrap();
    on(cx, &|window, cx| probe_key("cmd-a", window, cx));
    wait(cx, 0.1).await;
    on(cx, &|window, _| probe_insert_text(text, window));
    wait(cx, 0.1).await;
    on(cx, &|window, cx| probe_key("enter", window, cx));
}

pub fn run(name: &str, cx: &mut App) {
    let name = name.to_string();
    cx.spawn(async move |cx| {
        match name.as_str() {
            "transcript" => transcript(cx).await,
            "transcript-actions" => transcript_actions(cx).await,
            "assistant" => assistant_window(cx).await,
            "update" => update_window(cx).await,
            other => panic!("unknown probe {other}"),
        }
        finish();
    })
    .detach();
}

/// Several thousand lines: how long opening, adding and scrolling take, and the follow rule.
async fn transcript(cx: &mut AsyncApp) {
    let feed = MeetingTranscriptFeed::new();
    feed.begin("Long meeting");
    add_lines(&feed, 5000);
    let probe = TranscriptionProbe::default();
    let started = Instant::now();
    let opening = cx.update(|cx| open_transcription_with(feed.clone(), Arc::new(|| {}), probe.clone(), cx));
    let window = opening.await.unwrap();
    show(&window.ns_window, true, cx).await;
    println!("RESULT opened-and-shown info {:?}", started.elapsed());
    wait(cx, 0.5).await;
    let viewport = 620.0 - 38.0 - 1.0 - 26.0 - 1.0;
    let place = |cx: &mut AsyncApp| cx.update(|cx| (probe.offset(cx), probe.end(viewport, cx)));
    let (offset, end) = place(cx);
    check("starts at the end", (offset - end).abs() < 1.0 && end > 100_000.0, (offset, end));

    // Adding a line: from the call to the scrolled view, beside the same in a window of 60 lines.
    let long = time_of_adding(&feed, &probe, cx).await;
    let short_feed = MeetingTranscriptFeed::new();
    short_feed.begin("Short meeting");
    add_lines(&short_feed, 60);
    let short_probe = TranscriptionProbe::default();
    let short_window =
        cx.update(|cx| open_transcription_with(short_feed.clone(), Arc::new(|| {}), short_probe.clone(), cx)).await.unwrap();
    show(&short_window.ns_window, true, cx).await;
    wait(cx, 0.4).await;
    let short = time_of_adding(&short_feed, &short_probe, cx).await;
    short_window.close();
    show(&window.ns_window, true, cx).await;
    wait(cx, 0.3).await;
    check("adding a line (median, slowest, slowest render) with 5000 and with 60 lines", long.0 < short.0 + Duration::from_millis(17), (long, short));
    let started = Instant::now();
    for index in 0..60 {
        feed.set_in_progress(&"word ".repeat(index + 1), MeetingSide::You);
        wait(cx, 0.016).await;
    }
    println!("RESULT sixty updates of the words being spoken info {:?} last render {:?}", started.elapsed(), cx.update(|cx| probe.render_time(cx)));
    feed.set_in_progress("", MeetingSide::You);
    wait(cx, 0.2).await;

    // Scrolling through the whole transcript, by steps larger than a page.
    let (_, end) = place(cx);
    let mut renders = Vec::new();
    for step in 0..120 {
        cx.update(|cx| probe.scroll_to(end * (1.0 - step as f32 / 120.0), cx));
        wait(cx, 0.012).await;
        renders.push(cx.update(|cx| probe.render_time(cx)));
    }
    renders.sort();
    check("scrolling by pages", renders[renders.len() - 1] < Duration::from_millis(50), (renders[60], renders[renders.len() - 1]));

    // The follow rule. In sync: a new line brings the end back into view, wherever the user is.
    cx.update(|cx| probe.scroll_to(5_000.0, cx));
    wait(cx, 0.2).await;
    let (resting, _) = place(cx);
    check("stays where the user scrolled", (resting - 5_000.0).abs() < 80.0, resting);
    add_lines(&feed, 1);
    wait(cx, 0.3).await;
    let (offset, end) = place(cx);
    check("in sync, a new line shows the end", (offset - end).abs() < 1.0, (offset, end));
    // Out of sync: it stays, the text is added below.
    cx.update(|cx| probe.click_follow(cx));
    wait(cx, 0.2).await;
    cx.update(|cx| probe.scroll_to(5_000.0, cx));
    wait(cx, 0.2).await;
    let (before, _) = place(cx);
    add_lines(&feed, 3);
    feed.set_in_progress("some words", MeetingSide::Call);
    wait(cx, 0.3).await;
    let (after, _) = place(cx);
    check("out of sync, it stays", (after - before).abs() < 0.6, (before, after));
    cx.update(|cx| probe.click_follow(cx));
    wait(cx, 0.4).await;
    let (offset, end) = place(cx);
    check("back in sync, it jumps to the end", (offset - end).abs() < 1.0, (offset, end));
    cx.update(|cx| probe.choose_channel(TranscriptionChannel::Microphone, cx));
    wait(cx, 0.3).await;
    let (offset, end) = place(cx);
    check("another channel, in sync, shows the end", (offset - end).abs() < 1.0, (offset, end));
    capture("probe-transcript-end", &window, cx).await;
}

async fn time_of_adding(feed: &Arc<MeetingTranscriptFeed>, probe: &TranscriptionProbe, cx: &mut AsyncApp) -> (Duration, Duration, Duration) {
    let mut times = Vec::new();
    let mut render = Duration::ZERO;
    for _ in 0..40 {
        let before = cx.update(|cx| probe.offset(cx));
        let started = Instant::now();
        add_lines(feed, 1);
        while cx.update(|cx| probe.offset(cx)) <= before && started.elapsed() < Duration::from_secs(2) {
            wait(cx, 0.001).await;
        }
        times.push(started.elapsed());
        render = render.max(cx.update(|cx| probe.render_time(cx)));
        wait(cx, 0.05).await;
    }
    times.sort();
    (times[times.len() / 2], times[times.len() - 1], render)
}

/// The hovered row with its Delete button and native label, the drop border, the delete dialog and
/// the panel of "Attach a file".
async fn transcript_actions(cx: &mut AsyncApp) {
    let feed = transcript_feed();
    let deleted: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = deleted.clone();
    feed.set_on_delete_request(Some(Arc::new(move |row| seen.lock().unwrap().push(row.id()))));
    let probe = TranscriptionProbe::default();
    let window = cx.update(|cx| open_transcription_with(feed.clone(), Arc::new(|| {}), probe.clone(), cx)).await.unwrap();
    show(&window.ns_window, true, cx).await;
    wait(cx, 4.2).await;
    let last = feed.rows(TranscriptionChannel::Both).len() - 1;
    cx.update(|cx| probe.hover_row(last, cx));
    capture("probe-transcript-hover", &window, cx).await;
    check("a native label under the pointer", cx.update(|cx| probe.has_label(cx)), "");
    cx.update(|cx| probe.hover_row(1, cx));
    capture("probe-transcript-hover-attachment", &window, cx).await;
    cx.update(|cx| probe.target_drop(true, cx));
    capture("probe-transcript-drop", &window, cx).await;
    cx.update(|cx| probe.target_drop(false, cx));

    for (button, expected) in [(1isize, 0usize), (0, 1)] {
        let handle = window.handle;
        cx.update(|cx| handle.update(cx, |_, window, cx| probe.ask_to_delete(last, window, cx))).unwrap();
        wait(cx, 0.6).await;
        let Some(alert) = open_dialog() else {
            check("the delete dialog is open", false, "");
            return;
        };
        if button == 1 {
            capture("probe-transcript-dialog", &window, cx).await;
        }
        let buttons = alert.buttons();
        let titles: Vec<_> = buttons.iter().map(|button| (button.title().to_string(), button.hasDestructiveAction(), button.keyEquivalent().to_string())).collect();
        unsafe { buttons.objectAtIndex(button as usize).performClick(None) };
        wait(cx, 0.6).await;
        let count = deleted.lock().unwrap().len();
        check("the dialog's button", count == expected && open_dialog().is_none(), (titles, count));
    }

    let handle = window.handle;
    cx.update(|cx| handle.update(cx, |_, window, cx| probe.choose_files(window, cx))).unwrap();
    wait(cx, 1.0).await;
    let panel = open_modal_panel();
    let modal = app().modalWindow().is_some();
    check("the attach panel is open and not modal", panel.is_some() && !modal, panel.as_ref().map(|panel| (panel.title().to_string(), panel.prompt().to_string())));
    if let Some(panel) = panel {
        unsafe { panel.cancel(None) };
    }
    wait(cx, 0.4).await;
    check("the attach panel is closed", open_modal_panel().is_none(), "");
}

async fn assistant_window(cx: &mut AsyncApp) {
    let model = assistant(|state| {
        state.has_meeting = true;
        state.meeting_name = "M".into();
        state.messages = (0..14).map(|index| AssistantMessage::new(index, AssistantRole::Assistant, LONG)).collect();
    });
    let probe = AssistantProbe::default();
    let window = cx.update(|cx| open_assistant_with(model.clone(), probe.clone(), cx)).await.unwrap();
    show(&window.ns_window, true, cx).await;
    wait(cx, 0.5).await;
    let has_keyboard = |cx: &mut AsyncApp| cx.update(|cx| window.handle.update(cx, |_, window, cx| probe.input_has_keyboard(window, cx))).unwrap();
    check("the question has the keyboard", has_keyboard(cx), "");
    // Return on an empty field sends nothing; Return on a question sends it.
    type_and_return(window.handle, "   ", cx).await;
    wait(cx, 0.3).await;
    check("an empty question is not sent", model.calls().is_empty(), model.calls());
    type_and_return(window.handle, "What was said?", cx).await;
    wait(cx, 0.4).await;
    check("Return asks", model.calls() == ["ask What was said?"], model.calls());
    let kept = has_keyboard(cx);
    let left = cx.update(|cx| (probe.draft(cx), probe.field_text(cx), kept));
    check("the field is empty and keeps the keyboard", left == (String::new(), String::new(), true), left);
    // Every change of the answer shows the end.
    model.change(|state| {
        state.is_busy = true;
        state.streaming = LONG.repeat(6);
    });
    wait(cx, 0.3).await;
    let first = cx.update(|cx| probe.offset(cx));
    model.change(|state| state.streaming = LONG.repeat(12));
    wait(cx, 0.3).await;
    let second = cx.update(|cx| probe.offset(cx));
    check("the answer being written stays in view", first > 0.0 && second > first, (first, second));
    type_and_return(window.handle, "Another?", cx).await;
    wait(cx, 0.3).await;
    check("nothing is asked while it answers", model.calls().len() == 1, model.calls());
    for open in [true, false, true] {
        cx.update(|cx| probe.click_model_button(cx));
        wait(cx, 1.0).await;
        check("the model popover", cx.update(|cx| probe.popover_is_shown(cx)) == open, open);
    }
    model.change(|state| state.choice = None);
    wait(cx, 0.3).await;
    check("the popover stays while the model changes", cx.update(|cx| probe.popover_is_shown(cx)), "");
}

async fn update_window(cx: &mut AsyncApp) {
    let model = Scripted::new(update_state(UntypeUpdatePhase::Available, true));
    let front = || objc2_app_kit::NSWorkspace::sharedWorkspace().frontmostApplication().map(|app| app.processIdentifier());
    let before = front();
    let window = cx.update(|cx| open_update(model.clone(), cx)).await.unwrap();
    show(&window.ns_window, false, cx).await;
    wait(cx, 0.8).await;
    let ns = &window.ns_window;
    check("shown without taking the front", before == front() && !ns.isKeyWindow() && ns.isVisible() && ns.level() == 3, (before, front()));
    let top = |frame: objc2_foundation::NSRect| (frame.origin.x, frame.origin.y + frame.size.height, frame.size.height);
    let first = top(ns.frame());
    model.change(|state| state.phase = UntypeUpdatePhase::Installing("Downloading…".into()));
    wait(cx, 0.4).await;
    let second = top(ns.frame());
    check("it follows its content, its top stays", first.0 == second.0 && first.1 == second.1 && second.2 == 406.0, (first, second));
    window.close();
    wait(cx, 0.2).await;
    show(ns, false, cx).await;
    wait(cx, 0.3).await;
    check("the kept window shows again", ns.isVisible(), "");
}

fn transcript_feed() -> Arc<MeetingTranscriptFeed> {
    let feed = super::transcript(true);
    assert!(Path::new(&feed.meeting_folder().unwrap()).exists());
    feed
}
