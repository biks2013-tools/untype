# Microphone, meeting audio, volume, Apple Notes — manual smoke check

No real microphone, volume change or Notes write is exercised by the automated tests.

1. First permission: after `tccutil reset Microphone <bundle id of the Rust app, never com.local.untype>`, start a dictation. The macOS prompt appears; Allow starts capture. With Don't Allow expect `microphone_permission: Microphone permission was denied. …`; the next start says `… is denied. …`.
2. Capture: dictate 10 s with the built-in microphone, then with a 44.1/48 kHz USB or Bluetooth one. The text is complete, the pitch normal.
3. Start and stop 10 times in a row: the orange microphone indicator goes off each time; a second `start()` while running gives `microphone_capture: … called more than once.`
4. No input device: starting reports a `microphone_capture` error or fails exactly as the Swift app does.
5. Meeting files: record 1 minute with separate files, then mixed. Files grow during recording, play after a force quit, both sides line up.
6. Echo cancellation: play a call through the loudspeakers with it on. The call is gone from `.mic.m4a`, your voice is kept.
7. Volume: with sound at 70 %, dictate to the meeting assistant: it drops to 15 % and returns to 70 %. If you change it meanwhile, your level stays. HDMI display without volume control: nothing happens.
8. Apple Notes: switch on, finish a meeting: the Automation prompt appears and a note lands in the folder "untype" (created if missing). With permission denied the "not allowed to use Notes" message appears.
