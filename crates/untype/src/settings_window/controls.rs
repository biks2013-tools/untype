//! The controls behind the rows: made when a row with a new key is drawn, brought in step with the
//! row's data at every drawing, dropped when their row is gone.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::{App, Div, Rgba, Subscription, Window};
use objc2_app_kit::NSLineBreakMode;

use super::form::{Act, Button, Field, FieldStyle, PopUp, Segmented, Set, Stepper, Switch};
use crate::design::{
    ButtonLabel, LabelledButton, NativeText, PopUpControl, SegmentedControl, StepperControl, SwitchControl, SystemFont, TextField, TextFieldEvent,
    TextFieldStyle, button_size, labelled_button, native_selectable_text, pop_up, segmented, stepper, switch, text_field,
};

/// What the view does after a control ran its handler: carry out requests, draw again.
pub(super) type AfterEvent = Rc<dyn Fn(&mut Window, &mut App)>;
/// Where the wheel over a selectable text goes.
pub(super) type Wheel = Rc<dyn Fn(f32)>;

/// What a text field does, and what it last showed of its setting.
struct FieldState {
    field: RefCell<Field>,
    /// The text of the setting that the field was last brought in step with.
    shown: RefCell<String>,
    /// The user edited the field since the last drawing.
    edited: Cell<bool>,
    /// Editing ended: show the setting again.
    ended: Cell<bool>,
    /// The field had the keyboard at the last drawing.
    focused: Cell<bool>,
}

enum Control {
    Field { field: TextField, state: Rc<FieldState>, _focus: Subscription },
    Switch { switch: SwitchControl, set: Rc<RefCell<Set<bool>>> },
    PopUp { pop_up: PopUpControl, set: Rc<RefCell<Set<usize>>> },
    Segmented { segmented: SegmentedControl, set: Rc<RefCell<Set<usize>>> },
    Button { button: LabelledButton, click: Rc<RefCell<Act>>, title: Rc<RefCell<String>> },
    Stepper { stepper: StepperControl, step: Rc<RefCell<Set<i64>>> },
    /// The selection of a `.textSelection(.enabled)` text.
    Selection { native: NativeText, text: Rc<RefCell<String>> },
}

struct Entry {
    control: Control,
    seen: Cell<u64>,
}

/// The controls of the pane that is shown, by the key of their row.
pub(super) struct ControlStore {
    entries: HashMap<String, Entry>,
    drawing: u64,
    after: AfterEvent,
    wheel: Wheel,
}

macro_rules! control {
    ($store:ident, $key:expr, $variant:ident { $($field:ident),* }, $make:expr) => {{
        let stale = !matches!($store.entries.get($key), Some(Entry { control: Control::$variant { .. }, .. }));
        if stale {
            let control = $make;
            $store.entries.insert($key.to_string(), Entry { control, seen: Cell::new(0) });
        }
        let entry = &$store.entries[$key];
        entry.seen.set($store.drawing);
        let Control::$variant { $($field),* } = &entry.control else { unreachable!() };
        ($($field),*)
    }};
}

impl ControlStore {
    pub(super) fn new(after: AfterEvent, wheel: Wheel) -> Self {
        ControlStore { entries: HashMap::new(), drawing: 1, after, wheel }
    }

    /// Starts a drawing.
    pub(super) fn begin(&mut self) {
        self.drawing += 1;
    }

    /// Ends a drawing: gives back the controls whose rows are gone. Drop them outside of GPUI's
    /// update (removing a native label that has the keyboard makes AppKit call back).
    pub(super) fn end(&mut self) -> Vec<Box<dyn std::any::Any>> {
        let gone: Vec<String> =
            self.entries.iter().filter(|(_, entry)| entry.seen.get() != self.drawing).map(|(key, _)| key.clone()).collect();
        gone.into_iter()
            .filter_map(|key| self.entries.remove(&key))
            .map(|entry| Box::new(entry) as Box<dyn std::any::Any>)
            .collect()
    }

    /// `TextField`, `width` points wide.
    pub(super) fn field(&mut self, field: &Field, name: &str, width: f32, window: &mut Window, cx: &mut App) -> Div {
        let after = self.after.clone();
        let (made, state, _) = control!(self, &field.key, Field { field, state, _focus }, {
            let state = Rc::new(FieldState {
                field: RefCell::new(field.clone()),
                shown: RefCell::new(field.text.clone()),
                edited: Cell::new(false),
                ended: Cell::new(false),
                focused: Cell::new(false),
            });
            let style = match field.style {
                FieldStyle::Leading => TextFieldStyle::Plain,
                FieldStyle::FormRow => TextFieldStyle::FormRow,
                FieldStyle::RoundedBorder(_) => TextFieldStyle::RoundedBorder,
            };
            let for_events = state.clone();
            let made = text_field(style, &field.text, field.prompt.as_deref(), &SystemFont::system(13.0), window, cx, move |event, window, cx| {
                field_event(&for_events, event);
                after(window, cx);
            });
            if matches!(field.style, FieldStyle::RoundedBorder(_)) {
                // In a form the text stands at the trailing edge, also in a frame.
                made.align_trailing();
            }
            // Getting the keyboard does not draw the view by itself.
            let after = self.after.clone();
            let _focus = window.on_focus_in(&made.focus_handle(cx), cx, move |window, cx| after(window, cx));
            Control::Field { field: made, state, _focus }
        });
        *state.field.borrow_mut() = field.clone();
        made.set_name(name);
        let focused = made.is_focused(window, cx);
        if sync_field(made, state, &field.text, focused, window, cx) {
            // Not from inside the drawing: the model tells its observers.
            let (set, text, after) = (field.changed.clone(), made.text(cx), self.after.clone());
            window.defer(cx, move |window, cx| {
                set(text);
                after(window, cx);
            });
        }
        made.set_enabled(field.enabled);
        made.set_width(width);
        made.element(window, cx)
    }

    /// `Toggle`.
    pub(super) fn switch(&mut self, switch_row: &Switch, name: &str, window: &mut Window, cx: &mut App) -> Div {
        let after = self.after.clone();
        let (made, set) = control!(self, &switch_row.key, Switch { switch, set }, {
            let set = Rc::new(RefCell::new(switch_row.set.clone()));
            let handler = set.clone();
            let switch = switch(switch_row.on, window, move |on, window, cx| {
                let set = handler.borrow().clone();
                set(on);
                after(window, cx);
            });
            Control::Switch { switch, set }
        });
        *set.borrow_mut() = switch_row.set.clone();
        made.set_on(switch_row.on);
        made.set_enabled(switch_row.enabled);
        made.set_name(name);
        made.element(window, cx)
    }

    /// `Picker`, as wide as the title it shows, or `width`. Its element and its width.
    pub(super) fn pop_up(&mut self, row: &PopUp, width: Option<f32>, window: &mut Window, cx: &mut App) -> (Div, f32) {
        let after = self.after.clone();
        let (made, set) = control!(self, &row.key, PopUp { pop_up, set }, {
            let set = Rc::new(RefCell::new(row.set.clone()));
            let handler = set.clone();
            let pop_up = pop_up(&[], None, row.small, window, move |index, window, cx| {
                let set = handler.borrow().clone();
                set(index);
                after(window, cx);
            });
            Control::PopUp { pop_up, set }
        });
        *set.borrow_mut() = row.set.clone();
        made.set_items(&row.items, row.selected);
        made.set_enabled(row.enabled);
        made.set_tooltip(row.help.as_deref());
        made.set_width(width);
        let width = made.layout_size(window).0;
        (made.element(window, cx), width)
    }

    /// `Picker(…).pickerStyle(.segmented)`, `width` points wide.
    pub(super) fn segmented(&mut self, row: &Segmented, width: f32, window: &mut Window, cx: &mut App) -> Div {
        let after = self.after.clone();
        let (made, set) = control!(self, &row.key, Segmented { segmented, set }, {
            let set = Rc::new(RefCell::new(row.set.clone()));
            let handler = set.clone();
            let titles: Vec<&str> = row.items.iter().map(String::as_str).collect();
            let segmented = segmented(&titles, row.selected, false, window, move |index, window, cx| {
                let set = handler.borrow().clone();
                set(index);
                after(window, cx);
            });
            Control::Segmented { segmented, set }
        });
        *set.borrow_mut() = row.set.clone();
        made.set_selected(row.selected);
        made.set_width(Some(width));
        made.element(window, cx)
    }

    /// `Button`.
    pub(super) fn button(&mut self, row: &Button, window: &mut Window, cx: &mut App) -> Div {
        let after = self.after.clone();
        let (made, click, title) = control!(self, &row.key, Button { button, click, title }, {
            let click = Rc::new(RefCell::new(row.click.clone()));
            let handler = click.clone();
            let button = labelled_button(row.small, window, move |window, cx| {
                let click = handler.borrow().clone();
                click();
                after(window, cx);
            });
            Control::Button { button, click, title: Rc::default() }
        });
        *click.borrow_mut() = row.click.clone();
        title.borrow_mut().clone_from(&row.title);
        made.set_tooltip(row.help.as_deref());
        made.element(ButtonLabel::text(row.title.clone()), row.enabled, window, cx)
    }

    /// `Stepper(…).labelsHidden()`.
    pub(super) fn stepper(&mut self, row: &Stepper, window: &mut Window, cx: &mut App) -> Div {
        let after = self.after.clone();
        let (made, step) = control!(self, &row.key, Stepper { stepper, step }, {
            let step = Rc::new(RefCell::new(row.step.clone()));
            let handler = step.clone();
            let stepper = stepper(window, move |delta, window, cx| {
                let step = handler.borrow().clone();
                step(delta);
                after(window, cx);
            });
            Control::Stepper { stepper, step }
        });
        *step.borrow_mut() = row.step.clone();
        // At an end of the range that direction does nothing.
        made.set_can_step(row.can_step);
        made.set_enabled(row.enabled);
        made.element(window, cx)
    }

    /// The selection of a text GPUI draws (`.textSelection(.enabled)`; the values of a grouped form
    /// have it by themselves): put the text over the element that this returns.
    ///
    /// SwiftUI draws such a text itself and lays an `NSTextField` with transparent text over it
    /// (view dump: `SelectionTextField`). GPUI shows a native view below what is drawn after it, so
    /// here the field lies under the text: the selection and its highlight are AppKit's, the
    /// letters are the ones drawn.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn selection(
        &mut self,
        key: &str,
        text: &str,
        font: SystemFont,
        size: (f32, f32),
        truncates: bool,
        backing: Rgba,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let wheel = self.wheel.clone();
        let clear = Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
        let (native, shown) = control!(self, key, Selection { native, text }, {
            let native = native_selectable_text(text, &font.ns_font(), clear, size.0, window, cx).expect("a label");
            native.set_on_wheel(move |delta| wheel(delta));
            Control::Selection { native, text: Rc::new(RefCell::new(text.to_string())) }
        });
        if *shown.borrow() != text {
            native.set_text(text);
            *shown.borrow_mut() = text.to_string();
        }
        if truncates {
            native.control.setUsesSingleLineMode(true);
            native.control.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
        }
        let insets = native.insets();
        native.set_frame_size(size.0 + insets.left + insets.right, size.1 + insets.top + insets.bottom);
        native.set_backing(backing, cx);
        native.element()
    }

    // MARK: For the behaviour script: operating a control inside the process

    /// The keys of the controls that are shown, sorted.
    pub(super) fn keys(&self) -> Vec<String> {
        let mut keys: Vec<String> =
            self.entries.iter().filter(|(_, entry)| !matches!(entry.control, Control::Selection { .. })).map(|(key, _)| key.clone()).collect();
        keys.sort();
        keys
    }

    fn control(&self, key: &str) -> Option<&Control> {
        self.entries.get(key).map(|entry| &entry.control)
    }

    /// Clicks a switch or a button. False: no such control, or it cannot be clicked now.
    pub(super) fn click(&self, key: &str, cx: &mut App) -> bool {
        match self.control(key) {
            Some(Control::Switch { switch, .. }) => {
                switch.perform_click(cx);
                switch.is_enabled()
            }
            Some(Control::Button { button, .. }) => {
                button.perform_click(cx);
                button.is_enabled()
            }
            _ => false,
        }
    }

    /// Chooses an item of a pop-up or a segment.
    pub(super) fn choose(&self, key: &str, index: usize, cx: &mut App) -> bool {
        match self.control(key) {
            Some(Control::PopUp { pop_up, .. }) if pop_up.is_enabled() => pop_up.choose(index, cx),
            Some(Control::Segmented { segmented, .. }) => segmented.choose(index, cx),
            _ => return false,
        }
        true
    }

    /// Presses a stepper's upper (1) or lower (-1) half.
    pub(super) fn step(&self, key: &str, delta: i64, cx: &mut App) -> bool {
        let Some(Control::Stepper { stepper, .. }) = self.control(key) else { return false };
        stepper.step(delta, cx);
        stepper.is_enabled()
    }

    fn text_field(&self, key: &str) -> Option<&TextField> {
        match self.control(key)? {
            Control::Field { field, .. } => Some(field),
            _ => None,
        }
    }

    /// The field that has the keyboard.
    pub(super) fn focused_field(&self, window: &Window, cx: &App) -> Option<String> {
        self.entries.iter().find_map(|(key, entry)| match &entry.control {
            Control::Field { field, .. } => field.is_focused(window, cx).then(|| key.clone()),
            _ => None,
        })
    }

    /// Gives a field the keyboard.
    pub(super) fn focus(&self, key: &str, window: &mut Window, cx: &mut App) -> bool {
        self.text_field(key).map(|field| field.focus(window, cx)).is_some()
    }

    /// Types into the field that has the keyboard, as the input method gives it to the window
    /// (`NSTextInputClient`, see `design::probe_insert_text`); `select_all` replaces the text.
    pub(super) fn type_text(&self, key: &str, text: &str, select_all: bool, window: &mut Window, cx: &mut App) -> bool {
        let Some(field) = self.text_field(key).filter(|field| field.is_focused(window, cx)) else { return false };
        field.state().update(cx, |state, cx| {
            let end = state.text().len();
            state.set_selected_range(if select_all { 0..end } else { end..end }, cx);
        });
        crate::design::probe_insert_text(text, window);
        true
    }

    /// Return in the field that has the keyboard.
    pub(super) fn press_return(&self, key: &str, window: &Window, cx: &mut App) -> bool {
        if self.text_field(key).is_none_or(|field| !field.is_focused(window, cx)) {
            return false;
        }
        crate::design::probe_key("enter", window, cx);
        true
    }

    /// What a control shows: the text of a field, the title of a button, on or off, enabled.
    pub(super) fn describe(&self, key: &str, cx: &App) -> Option<String> {
        let enabled = |enabled: bool| if enabled { "" } else { " (disabled)" };
        Some(match self.control(key)? {
            Control::Field { field, .. } => format!("{:?}{}", field.text(cx), enabled(field.is_enabled())),
            Control::Switch { switch, .. } => format!("{}{}", if switch.is_on() { "on" } else { "off" }, enabled(switch.is_enabled())),
            Control::PopUp { pop_up, .. } => format!("{:?}{}", pop_up.title(), enabled(pop_up.is_enabled())),
            Control::Segmented { segmented, .. } => format!("{:?}", segmented.selected()),
            Control::Button { button, title, .. } => format!("{:?}{}", title.borrow(), enabled(button.is_enabled())),
            Control::Stepper { stepper, .. } => format!("stepper{}", enabled(stepper.is_enabled())),
            Control::Selection { text, .. } => format!("text {:?}", text.borrow()),
        })
    }
}

/// The layout width of a button.
pub(super) fn button_width(button: &Button, window: &Window) -> f32 {
    button_size(&ButtonLabel::text(button.title.clone()), button.small, window).0
}

fn field_event(state: &FieldState, event: TextFieldEvent) {
    // The handler may lead to a drawing that replaces it.
    let field = state.field.borrow().clone();
    match event {
        TextFieldEvent::Changed(text) => {
            state.edited.set(true);
            (field.changed)(text);
        }
        TextFieldEvent::Submitted(text) => {
            if let Some(submitted) = &field.submitted {
                submitted(text);
            }
        }
        TextFieldEvent::EditingEnded(_) => state.ended.set(true),
    }
}

/// Brings the field in step with its setting, as SwiftUI's `TextField` does on macOS. True: the
/// text the field shows now must be written to the setting.
///
/// Measured in the Swift app (scenes `settings-typing*` of the reference harness, which type into
/// the real panes through the field editor):
/// - while the user edits, the field keeps what is typed, also when the setting refuses it (an
///   unfinished hotkey) or writes it differently ("fr,d" is kept as "fr, d");
/// - a change that comes from elsewhere (the Latest button) is shown at once, the caret at the end;
/// - when editing ends the field shows the setting;
/// - the text is also written when the field gets the keyboard, and when editing ended (so giving
///   the keyboard to a field with the old model "stt-rt-v5" already changes it to "stt-rt-v6", and
///   an amount of 3.499 becomes the 3.5 the field shows).
fn sync_field(field: &TextField, state: &FieldState, text: &str, focused: bool, window: &mut Window, cx: &mut App) -> bool {
    let changed = *state.shown.borrow() != text;
    let edited = state.edited.replace(false);
    let ended = state.ended.replace(false);
    if changed {
        *state.shown.borrow_mut() = text.to_string();
    }
    if (ended || (changed && !edited)) && field.text(cx) != text {
        field.set_text(text, window, cx);
    }
    let got_keyboard = focused && !state.focused.replace(focused);
    if !focused {
        state.focused.set(false);
    }
    got_keyboard || ended
}
