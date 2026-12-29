# Push-to-talk — manual smoke check (UI model)

Needs the built app with its own bundle id and permissions; never run against `com.local.untype`.

1. Launch: the Events list shows "hotkey monitor: … ready" and "push-to-talk warmed", then listening.
2. Hold the hotkey in a TextEdit document and speak: the overlay shows recording, the trace moves, words appear live.
3. Release: the processing wave shows, the text stays correct, the overlay fades, and the newest line of the release-latency log has `focused_input.ok=true`.
4. Repeat with Refine on: the live text is replaced, not duplicated.
5. Release, then press again at once: the second turn starts by itself after the first is delivered.
6. Tap, speak, then finish once each with Enter (text and Return), the hotkey (text only) and Esc (text removed).
7. Hold in one app, switch to another, release: the text goes to the first app and the focus comes back.
8. Dictate in the middle of a sentence with Refine on: the whole sentence is replaced once.
9. Edit the live text by hand before finishing a hands-free turn with Refine on: the edited text is what gets processed.
10. Repeat steps 2–3 in a terminal and with a virtual machine in front (there the text is pasted at release).
11. Press R while holding: Refine toggles and no letter is typed.
12. Leave the app idle for more than five minutes, then dictate: the first words are not lost.
13. Turn the network off and on: the session re-warms and dictation works again.
14. Dictate while a meeting is recorded with muting on: the dictation is not in the meeting's transcript.
15. Push-to-Act on selected text: Run replaces it; pressing push-to-talk with the pop-up open closes it and records.
16. Change the hotkey in Settings: the old one stops working and the new one records.
