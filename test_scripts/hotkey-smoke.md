# Push-to-talk hotkey — manual smoke check

No real event tap, Carbon registration or AppKit monitor is exercised by the automated tests.
Quit the Swift `untype` first; use a signed build with a stable identity.

1. Accessibility and Input Monitoring granted: status `global event tap + carbon hotkey ready`. Hold the hotkey in another app: one press, one release, no character reaches the app.
2. Hold for 3 seconds: no second press, nothing typed.
3. Release the modifier before the key, then the key before the modifier: exactly one release each time.
4. `CommandOrControl+…`: works with Command and with Control, not with both together.
5. While holding, press R T C I A F S L W X: each toggles its operator once and is not typed.
6. Selection hotkey: fires once per press; nothing while push-to-talk is held.
7. Accessibility removed, relaunch: the Accessibility warning appears; if the tap is refused, status `carbon global hotkey ready; event tap unavailable`; background press and release still work through `carbon-hotkey`.
8. Input Monitoring only removed: note the status; press and release still arrive.
9. Carbon refused, tap allowed (hotkey `F17`): Carbon warning, status `global event tap ready`. Return to a normal hotkey.
10. Both refused (`F17` without Accessibility): status `fallback monitor active; press again if release is blocked`. In untype's own window the first press starts and the second stops.
11. Tap disabled: pause the process in a debugger for a few seconds while typing, resume: status `event tap warning`, the re-enabled message appears, the next press works.
12. Virtual machine or remote desktop in front: the "left to it" line appears and the guest gets the hotkey; switch back: "untype's again". Switch while holding: the release still arrives, then the handover.
13. Hands-free: Enter and Esc swallowed (down and up); Shift+Enter passes; typing, Backspace, arrows and clicks are reported but not swallowed; after the turn Enter and Esc work normally.
14. Live typing during a hold: the synthetic keystrokes do not end the press.
15. Settings: change the hotkey, turn it off and on, quit: the old combination is free again, no duplicate events.
16. Delivery: release into a focused text field; the newest record in `~/.tool-agents/untype/release-latency.jsonl` has `focused_input.ok=true`.
