# Meeting recording — manual smoke check

Real ScreenCaptureKit capture, the real microphone and the real Soniox connection are not exercised by the automated tests.

1. Without Screen Recording permission, start a meeting: the macOS prompt appears, the permission error shows, no folder is left behind. Grant it, reopen, start works.
2. `UNTYPE_LIVE_AUDIO=1 cargo test -p untype-mac --test meeting_audio_live_tests -- --ignored --nocapture --test-threads 1` on the loudspeakers, no call in progress: both pass.
3. Record 2 minutes of a real call: "You" and numbered speakers appear live, the five text files grow, untype's own sounds are not in the system audio.
4. Pause and resume each side, and dictate during the meeting: that side is silent meanwhile, the other goes on, times stay aligned.
5. Wi-Fi off for 30 s: one "lost its connection" line, the audio files keep growing; after it returns "is connected again after N s" and one gap line per side in the transcript. Repeat and stop while disconnected: the transcript is saved.
6. Wrong Soniox key: the meeting still starts, both sides report the loss, retries slow down to every 30 s.
7. Silent for the configured minutes: stops with "N min of silence". With one side paused it does not stop.
8. Echo cancellation on, call through the loudspeakers: the call is not under "You"; the statistics line is logged at the end.
9. Stop sharing from the macOS menu bar during a recording: ends with "system audio: …", the transcript is saved.
10. Unplug or switch the microphone during a meeting; compare the result with the Swift app.
11. "Only my voice" and room speakers with a learned voice: the summary line has plausible counts.
12. Name a meeting by voice: words appear live, it ends after 4 s of quiet, the folder gets an English title. Cancel leaves the name unchanged.
13. Record in English with Greek speech: the main transcript is translated; `.transcript.original.txt` stays as spoken.
