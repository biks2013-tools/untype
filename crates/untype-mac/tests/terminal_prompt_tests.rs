//! Port of Tests/UntypeMacTests/TerminalPromptTests.swift
#![cfg(feature = "text")]

use untype_mac::live_focused_input_typer::LiveFocusedInputTyper;
use untype_mac::terminal_prompt::TerminalPromptParser;
use untype_mac::window_text_capture::WindowTextCollector;

fn rule() -> String {
    "─".repeat(40)
}

fn screen(prompt: &[&str]) -> String {
    let rule = rule();
    let mut lines = vec!["⏺ Done.", "", "✻ Cooked for 8s", "", &rule];
    lines.extend(prompt);
    lines.extend([
        rule.as_str(),
        "  Opus 5.5 · effort medium │ ██░░ 9%",
        "  ⏵⏵ bypass permissions on (shift+tab to cycle)",
    ]);
    lines.join("\n")
}

fn prompt(screen: &str) -> Option<String> {
    TerminalPromptParser::prompt(screen)
}

#[test]
fn terminal_prompt_is_read_from_the_claude_code_box() {
    assert_eq!(prompt(&screen(&["❯ κάνε commit και push το yazi"])).unwrap(), "κάνε commit και push το yazi");
}

#[test]
fn empty_terminal_prompt_or_no_box_is_nil() {
    assert_eq!(prompt(&screen(&["❯ "])), None);
    assert_eq!(prompt("$ ls\nfile.txt\n$ "), None);
}

#[test]
fn wrapped_terminal_prompt_lines_are_joined_with_a_space() {
    // Width 40: 38 columns for text after "❯ " / "  ".
    let prompt = prompt(&screen(&[
        "❯ please rewrite this paragraph so that",
        "  it reads better",
        "  second line typed by the user",
    ]));
    assert_eq!(
        prompt.unwrap(),
        "please rewrite this paragraph so that it reads better\nsecond line typed by the user"
    );
}

#[test]
fn terminal_prompt_box_may_have_a_label_in_its_top_rule() {
    let labeled = "─".repeat(30) + " .biks-configurations ─";
    let text = ["⏺ Done.", &labeled, "❯\u{A0}κάνε commit και push το yazi", &rule(), "  status"].join("\n");
    assert_eq!(prompt(&text).unwrap(), "κάνε commit και push το yazi");
}

#[test]
fn only_the_last_prompt_box_counts() {
    let text = screen(&["❯ old"]) + "\n" + &screen(&["❯ new text"]);
    assert_eq!(prompt(&text).unwrap(), "new text");
}

// plan-085: iTerm2 reports the cells Claude Code's renderer moved over (the
// spaces between words) as U+0000. Read as they were, a dictation looked
// edited and, retyped after a failed translation, came back glued.

#[test]
fn empty_cells_between_words_are_spaces() {
    let prompt = prompt(&screen(&["❯\u{A0}καλημέρα\0τι\0κάνεις\0σήμερα"])).unwrap();
    assert_eq!(prompt, "καλημέρα τι κάνεις σήμερα");
    // What untype typed and what it reads back are the same words, so the
    // turn is not taken for one the user edited.
    assert!(LiveFocusedInputTyper::same_words(&prompt, "καλημέρα τι κάνεις σήμερα"));
}

#[test]
fn empty_cells_at_the_ends_of_lines_do_not_break_wrapping() {
    // Width 40, as in `wrapped_terminal_prompt_lines_are_joined_with_a_space`,
    // with the words and the line ends as empty cells.
    let prompt = prompt(&screen(&[
        "❯ please\0rewrite\0this\0paragraph\0so\0that\0",
        "  it\0reads\0better\0\0\0",
    ]));
    assert_eq!(prompt.unwrap(), "please rewrite this paragraph so that it reads better");
}

#[test]
fn a_rule_with_empty_cells_is_still_a_rule() {
    let text = ["⏺\0Done.", &format!("\0\0{}", rule()), "❯ a\0b", &format!("{}\0", rule()), "  status"].join("\n");
    assert_eq!(prompt(&text).unwrap(), "a b");
}

#[test]
fn no_nul_is_left_in_a_prompt_read() {
    let text = TerminalPromptParser::box_text(&screen(&["❯ a\0b\0\0c"])).unwrap_or_default();
    assert!(!text.contains('\0'));
}

#[test]
fn window_text_of_a_terminal_keeps_its_spaces() {
    assert_eq!(
        WindowTextCollector::own_text("AXTextArea", None, Some("Το\0overlay\0είναι\0έτοιμο")).unwrap(),
        "Το overlay είναι έτοιμο"
    );
}
