//! What a pane of Settings consists of, as plain data: sections, rows and controls, with what
//! each control does when it is operated.
//!
//! PORT-NOTE: SwiftUI's `Form { Section { … } }` is a description that the framework lays out and
//! keeps in step with real controls. This is the same split: the pane modules port the Swift view
//! builders into these values (one function per Swift computed property, rows in the same order),
//! `layout` places them and `controls` keeps the control of each. So the bindings can be
//! operated without a window (`tests/settings_bindings.rs`).

use std::rc::Rc;

use crate::design::{SystemFont, UntypeStatusTone};

/// What a control does with its new value (the `set` of a Swift `Binding`).
pub type Set<T> = Rc<dyn Fn(T)>;
/// What a button does.
pub type Act = Rc<dyn Fn()>;

/// The look of a text field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldStyle {
    /// The automatic style in a form: no bezel, trailing text, as wide as there is room.
    FormRow,
    /// The automatic style in a stack: no bezel, leading text.
    Leading,
    /// `.textFieldStyle(.roundedBorder)` with this `maxWidth`.
    RoundedBorder(u16),
}

#[derive(Clone)]
pub struct Field {
    pub key: String,
    pub text: String,
    pub prompt: Option<String>,
    pub style: FieldStyle,
    pub enabled: bool,
    /// Every edit (a binding to a `String`), and the text shown when editing begins and ends.
    pub changed: Set<String>,
    /// `.onSubmit`: Return.
    pub submitted: Option<Set<String>>,
}

#[derive(Clone)]
pub struct Switch {
    pub key: String,
    pub on: bool,
    pub enabled: bool,
    pub set: Set<bool>,
}

#[derive(Clone)]
pub struct PopUp {
    pub key: String,
    pub items: Vec<String>,
    /// None: the setting has a value no item has; the face is empty.
    pub selected: Option<usize>,
    /// `.controlSize(.small)`.
    pub small: bool,
    pub enabled: bool,
    pub help: Option<String>,
    pub set: Set<usize>,
}

#[derive(Clone)]
pub struct Button {
    pub key: String,
    pub title: String,
    /// `.controlSize(.small)`.
    pub small: bool,
    pub enabled: bool,
    pub help: Option<String>,
    pub click: Act,
}

/// `Button { … } label: { Image(systemName:) }.buttonStyle(.borderless)`.
#[derive(Clone)]
pub struct IconButton {
    pub key: String,
    pub symbol: &'static str,
    pub font: SystemFont,
    pub enabled: bool,
    pub help: String,
    pub click: Act,
}

#[derive(Clone)]
pub struct Stepper {
    pub key: String,
    pub enabled: bool,
    /// +1 or -1.
    pub step: Set<i64>,
    /// Whether a step up and a step down change anything (the ends of the range).
    pub can_step: (bool, bool),
}

#[derive(Clone)]
pub struct Segmented {
    pub key: String,
    pub items: Vec<String>,
    pub selected: Option<usize>,
    pub set: Set<usize>,
}

/// Where a text that is too long is cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Truncation {
    /// Not cut: it goes on on the next line.
    Wrap,
    Middle,
    /// `.lineLimit(n)` with `.truncationMode(.tail)`.
    Tail(usize),
}

/// One item of a row's trailing side.
#[derive(Clone)]
pub enum Item {
    /// `Text(_)` in `.secondary`.
    Text { text: String, truncation: Truncation },
    /// `mono(_)` (1276-1283): 12 pt monospaced, `.secondary`, one line, selectable.
    Mono(String),
    /// `status(_:tone:)` (1267-1274).
    Status { value: String, tone: UntypeStatusTone, help: Option<String> },
    /// `UntypeKbd(_)`.
    Kbd(String),
    /// `ProgressView().controlSize(.small)`.
    Spinner(String),
    Field(Field),
    Switch(Switch),
    PopUp(PopUp),
    Segmented(Segmented),
    Button(Button),
    Stepper(Stepper),
}

impl Item {
    /// `Text(_).foregroundStyle(.secondary)`.
    pub fn text(text: impl Into<String>) -> Self {
        Item::Text { text: text.into(), truncation: Truncation::Wrap }
    }
}

/// A `Text` that is a row of its own.
#[derive(Clone)]
pub struct Note {
    pub text: String,
    pub font: SystemFont,
    pub color: NoteColor,
    /// `.textSelection(.enabled)`.
    pub selectable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteColor {
    Secondary,
    /// `UntypeDesignTokens.accentAmberStrong`.
    Attention,
}

/// `operatorRow` (1040-1067).
#[derive(Clone)]
pub struct OperatorRow {
    pub label: &'static str,
    pub detail: &'static str,
    pub letter: &'static str,
    pub lasts: PopUp,
    pub toggle: Switch,
}

/// A heard form of a dictionary word (907-921).
#[derive(Clone)]
pub struct HeardForm {
    pub text: String,
    pub remove: IconButton,
}

/// A row of a section.
#[derive(Clone)]
pub enum Row {
    /// `LabeledContent(label) { HStack(spacing: 8) { items } }`, `Toggle(label)`, `Picker(label)`,
    /// `TextField(label)`: the label at the leading edge, the rest at the trailing edge.
    Labeled { label: String, items: Vec<Item> },
    Operator(OperatorRow),
    /// `HStack { Spacer(); … }` (653-663).
    Buttons(Vec<Button>),
    Note(Note),
    /// The add row of the dictionary (873-879).
    AddWord { field: Field, add: Button },
    /// A word of the dictionary (880-926).
    Word { term: String, teach: Button, remove: IconButton, heard: Vec<HeardForm> },
    /// The assistant's pickers (MeetingAssistant.swift 742-767): one row with several lines.
    Assistant { provider: PopUp, model: PopUp, choose: Button, now: Option<String> },
    /// The spinner that stands for them while the list is read (773).
    Waiting(String),
}

/// `Section { rows } header: { Text(header) } footer: { caption(footer) }`.
#[derive(Clone, Default)]
pub struct Section {
    pub header: Option<&'static str>,
    pub rows: Vec<Row>,
    pub footer: Option<String>,
}

impl Section {
    pub fn new(header: Option<&'static str>, rows: Vec<Row>, footer: Option<String>) -> Self {
        Section { header, rows, footer }
    }
}

/// `LabeledContent(label) { … }`.
pub fn labeled(label: impl Into<String>, items: Vec<Item>) -> Row {
    Row::Labeled { label: label.into(), items }
}

/// `Toggle(label, isOn:)`.
pub fn toggle(key: &str, label: &str, on: bool, enabled: bool, set: impl Fn(bool) + 'static) -> Row {
    labeled(label, vec![Item::Switch(Switch { key: key.into(), on, enabled, set: Rc::new(set) })])
}

/// `Picker(label, selection:)` over `(title, tag)` pairs.
pub fn picker(
    key: &str,
    label: &str,
    options: Vec<(String, String)>,
    selection: &str,
    enabled: bool,
    set: impl Fn(String) + 'static,
) -> Row {
    labeled(label, vec![Item::PopUp(pop_up(key, options, selection, enabled, set))])
}

/// The pop-up button of a [`picker`].
pub fn pop_up(
    key: &str,
    options: Vec<(String, String)>,
    selection: &str,
    enabled: bool,
    set: impl Fn(String) + 'static,
) -> PopUp {
    let selected = options.iter().position(|(_, tag)| tag == selection);
    let (items, tags): (Vec<_>, Vec<_>) = options.into_iter().unzip();
    PopUp {
        key: key.into(),
        items,
        selected,
        small: false,
        enabled,
        help: None,
        set: Rc::new(move |index| {
            if let Some(tag) = tags.get(index) {
                set(tag.clone());
            }
        }),
    }
}

/// `Button(title) { … }`.
pub fn button(key: &str, title: impl Into<String>, enabled: bool, click: impl Fn() + 'static) -> Button {
    Button { key: key.into(), title: title.into(), small: false, enabled, help: None, click: Rc::new(click) }
}

/// `TextField(…, text:)` in its automatic style.
pub fn field(key: &str, text: impl Into<String>, enabled: bool, changed: impl Fn(String) + 'static) -> Field {
    Field {
        key: key.into(),
        text: text.into(),
        prompt: None,
        style: FieldStyle::FormRow,
        enabled,
        changed: Rc::new(changed),
        submitted: None,
    }
}

/// `options` of a picker from pairs of literals.
pub fn options(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs.iter().map(|(title, tag)| (title.to_string(), tag.to_string())).collect()
}
