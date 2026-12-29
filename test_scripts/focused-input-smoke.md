# Text delivery and Accessibility — manual smoke check

The code that talks to macOS (Accessibility, key events, ScreenCaptureKit, the pasteboard) is not
exercised by the automated tests. Steps 1–7 need the helper executable; steps 8–14 need the app.
Grant Accessibility first. For the helper run
`sleep 3; printf 'Καλημέρα 👍🏽' | untype-input-helper send --method auto` and click into the target
during the pause. Put an image or styled text on the clipboard beforehand.

1. `diagnose` with TextEdit focused: `accessibility_trusted`, `focused_element_available`, `ax_selected_text_settable` true; role `AXTextArea`. Without the permission `send` gives `accessibility_not_trusted`, exit code 2.
2. TextEdit, rich text: `method` is `ax-value`; the text appears once at the caret; surrounding formatting unchanged. With a word selected only that word is replaced.
3. Safari and Chrome text areas: stderr says a browser was detected; `method` is `paste-keycode`; `clipboard_restored` true; the old clipboard content pastes afterwards.
4. Outlook compose body and a Slack or Teams field: the text appears once, never twice.
5. `--method unicode-events` in TextEdit: Greek and emoji arrive intact.
6. Terminal and iTerm2: the text appears once at the prompt.
7. Parallels or a remote desktop in front: `target_kind` is `keystroke-forwarding`; the text is pasted on the other side; the Mac clipboard is back after about 2.5 s.
8. Push-to-talk into a text field: the text appears live and is edited into the final text on release; holding the hotkey does not turn typed keys into shortcuts and untype's own keys do not end the turn; the newest record in `~/.tool-agents/untype/release-latency.jsonl` has `focused_input.ok=true`; switching to another app mid-turn types nothing there.
9. Refine with the caret mid-sentence (TextEdit, browser field): the whole sentence is replaced; the event log says `accessibility` or `keys`.
10. Edit the live text during a turn (text field, Claude Code prompt): the edited text is processed and replaced; text already in the prompt stays.
11. Selection operator in a terminal (⌘C path): the selection is read and the previous clipboard, including an image, comes back.
12. Push-to-Act: with nothing selected the whole field is selected and cancelling restores the caret; with a selection it is replaced even after focus moved to the pop-up.
13. Window text operator on Mail and a browser window: text in reading order, no toolbar text, no password, about 2 s at most.
14. Screenshot operator: without Screen Recording permission the system prompt and the error text appear; with it the image shows only the target window without the overlay, at most 1568 px on the long side, and pastes from the clipboard.
