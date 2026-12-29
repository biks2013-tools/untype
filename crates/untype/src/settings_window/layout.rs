//! Places the sections of a pane as SwiftUI's grouped `Form` does on macOS.
//!
//! The numbers of the texts come from the view dumps of the Swift app (`test_scripts/reference-ui`,
//! the `settings-*` scenes; points). The controls are the library's and have its sizes: a row of one
//! line is as tall as in the Swift app, 36 points, with the control in its middle. The rules, from
//! the top of the scroll view's document:
//!
//! - the content is inset 20 on each side and at most 704 wide (then it is centred); it starts 20
//!   below the top and ends 20 above the bottom of the document;
//! - a section header is 16 tall, its box starts 26 below the header's top; the footer starts 10
//!   below the box; the next section starts 30 below what is above it;
//! - rows are inset 10 on every side; between two rows there is a 1-pt separator, which has a place
//!   of its own;
//! - a label's top is always 10 below the row's top; a control stands so that its middle is the
//!   middle of the label's first line, whatever its height; a text on the trailing side has its first
//!   baseline on the label's; the row ends 10 below its text and as far below a control as above it;
//! - when the label, a gap of 8 and the natural width of the value are wider than the row, the
//!   value goes under the label (4 below it) and gets the whole width;
//! - a field without a natural width beside other items gets what they leave of 55 % of the row.

use gpui_kit::{Div, IntoElement, ParentElement, Styled, Window, div, px};

use super::controls::{ControlStore, button_width};
use super::form::{Field, FieldStyle, HeardForm, IconButton, Item, Note, NoteColor, OperatorRow, PopUp, Row, Section, Truncation};
use super::text::{truncate_middle, wrap};
use crate::design::{
    Appearance, CONTROL_HEIGHT, Design, FORM_INSET, GroupedFormColors, Palette, PlainButton, ROW_INSET, SMALL_CONTROL_HEIGHT, SPINNER_SIZE,
    STEPPER_SIZE, SWITCH_SIZE, SwiftTextStyle, SystemColor, SystemFont, UntypeDesignTokens, UntypeKbd, UntypeStatusDot, Weight,
    continuous_rounded_rectangle, grouped_form_box, grouped_form_separator, half_up, help, page_ink, pop_up_width, sf_symbol, spinner, swift_text,
    swift_text_exact_width, swift_text_width, symbol_bitmap, to_hsla, with_opacity,
};

/// The widest the form's content gets.
const MAX_CONTENT_WIDTH: f32 = 704.0;
const ITEM_SPACING: f32 = 8.0;
const LABEL_HEIGHT: f32 = 16.0;
/// What the footer's lines keep free at the end of the box.
const FOOTER_MARGIN: f32 = 10.0;
/// Above and below a control that is a row.
const CONTROL_MARGIN: f32 = 8.0;

const BODY: SystemFont = SystemFont::system(13.0);

/// Where a control of this height starts in a row whose label is at its place: their middles are at
/// one height.
fn beside_label(height: f32) -> f32 {
    10.0 + (LABEL_HEIGHT - height) / 2.0
}

/// What drawing a row needs.
pub(super) struct FormCanvas<'a> {
    pub controls: &'a mut ControlStore,
    pub window: &'a mut Window,
    pub cx: &'a mut gpui_kit::App,
    pub appearance: Appearance,
    pub colors: GroupedFormColors,
    pub palette: Palette,
    pub after: super::controls::AfterEvent,
    /// Where the text fields are in the document: key, top, height.
    pub fields: Vec<(String, f32, f32)>,
}

/// The document of the pane's scroll view, `width` points wide, and its height.
pub(super) fn form_document(sections: &[Section], width: f32, canvas: &mut FormCanvas) -> (Div, f32) {
    let inset = FORM_INSET.max(((width - MAX_CONTENT_WIDTH) / 2.0 * 2.0).floor() / 2.0);
    let mut form = FormLayout { left: inset, right: width - inset, doc: div().relative().w(px(width)), row_key: String::new(), canvas };
    let mut y = 20.0;
    for (index, section) in sections.iter().enumerate() {
        if index > 0 {
            y += 30.0;
        }
        y = form.section(index, section, y);
    }
    let height = y + 20.0;
    (form.doc.h(px(height)), height)
}

struct FormLayout<'a, 'b> {
    /// The box's edges in the document.
    left: f32,
    right: f32,
    doc: Div,
    /// The place of the row being drawn, for the controls that have no key of their own.
    row_key: String,
    canvas: &'a mut FormCanvas<'b>,
}

fn snap(value: f32) -> f32 {
    (value * 2.0 + 0.001).floor() / 2.0
}

impl FormLayout<'_, '_> {
    /// The leading edge of the rows.
    fn lead(&self) -> f32 {
        self.left + ROW_INSET
    }

    /// The trailing edge of the rows.
    fn trail(&self) -> f32 {
        self.right - ROW_INSET
    }

    fn row_width(&self) -> f32 {
        self.trail() - self.lead()
    }

    fn put(&mut self, x: f32, y: f32, child: impl IntoElement) {
        let doc = std::mem::replace(&mut self.doc, div());
        self.doc = doc.child(div().absolute().left(px(x)).top(px(y)).child(child));
    }

    fn put_text(&mut self, x: f32, y: f32, text: &str, font: SystemFont, color: gpui_kit::Rgba) {
        self.put(x, y, swift_text(text.to_string(), font, to_hsla(color)));
    }

    /// A text that is the value of a row: it stands at the trailing edge of its frame, which is its
    /// width rounded up.
    fn put_value(&mut self, x: f32, y: f32, width: f32, text: String, font: SystemFont) {
        let nudge = (width - swift_text_exact_width(&text, &font, self.canvas.window)).clamp(0.0, 0.5);
        let color = to_hsla(self.canvas.palette.secondary);
        self.put(x, y, swift_text(text, font, color).nudge(nudge));
    }

    fn text_width(&self, text: &str, font: SystemFont) -> f32 {
        half_up(swift_text_width(text, &font, 0.0, self.canvas.window))
    }

    /// Draws a section from `y`; where it ends.
    fn section(&mut self, section_index: usize, section: &Section, mut y: f32) -> f32 {
        let palette = self.canvas.palette;
        if let Some(header) = section.header {
            self.put(self.lead(), y, gpui_lib::controls::header(header, &page_ink(self.canvas.appearance)));
            y += 26.0;
        }
        // The box is behind its rows and as tall as they are.
        let rows = std::mem::replace(&mut self.doc, div());
        let mut bottom = y;
        let mut separators = Vec::new();
        self.doc = div().relative();
        for (index, row) in section.rows.iter().enumerate() {
            if index > 0 {
                separators.push(bottom);
                bottom += 1.0;
            }
            self.row_key = format!("text.{section_index}.{index}");
            bottom += self.row(row, bottom);
        }
        let drawn = std::mem::replace(&mut self.doc, rows);
        let appearance = self.canvas.appearance;
        let doc = std::mem::replace(&mut self.doc, div());
        self.doc = doc
            .child(grouped_form_box(self.left, y, self.right - self.left, bottom - y, appearance))
            .children(separators.into_iter().map(|at| grouped_form_separator(self.lead(), at, self.row_width(), appearance)))
            // As wide as the document: a text is cut at the edge of what it is in.
            .child(drawn.absolute().left(px(0.0)).top(px(0.0)).w(px(self.left + self.right)));
        if let Some(footer) = &section.footer {
            let font = SwiftTextStyle::Caption.font();
            let text = wrap(footer, font, self.right - self.left - FOOTER_MARGIN, None, true, self.canvas.window);
            let height = text.height;
            self.put(self.left, bottom + 10.0, text.element(to_hsla(palette.secondary)));
            bottom += 10.0 + height;
        }
        bottom
    }

    /// Draws a row from `top`; its height.
    fn row(&mut self, row: &Row, top: f32) -> f32 {
        match row {
            Row::Labeled { label, items } => self.labeled(label, items, top),
            Row::Operator(row) => self.operator(row, top),
            Row::Buttons(buttons) => {
                let mut right = self.trail();
                for button in buttons.iter().rev() {
                    let width = button_width(button, self.canvas.window);
                    self.button(button, right - width, top + CONTROL_MARGIN);
                    right -= width + ITEM_SPACING;
                }
                CONTROL_HEIGHT + 2.0 * CONTROL_MARGIN
            }
            Row::Note(note) => self.note(note, top),
            Row::AddWord { field, add } => {
                let width = button_width(add, self.canvas.window);
                let left = self.trail() - width;
                self.button(add, left, top + CONTROL_MARGIN);
                let text = top + CONTROL_MARGIN + (CONTROL_HEIGHT - LABEL_HEIGHT) / 2.0;
                self.field(field, "New word", self.lead(), text, left - ITEM_SPACING - self.lead());
                CONTROL_HEIGHT + 2.0 * CONTROL_MARGIN
            }
            Row::Word { term, teach, remove, heard } => self.word(term, teach, remove, heard, top),
            Row::Assistant { provider, model, choose, now } => {
                let palette = self.canvas.palette;
                let in_line = (CONTROL_HEIGHT - LABEL_HEIGHT) / 2.0;
                let mut y = top + CONTROL_MARGIN;
                for (title, pop_up) in [("Provider", provider), ("Model", model)] {
                    self.put_text(self.lead(), y + in_line, title, BODY, palette.primary);
                    self.pop_up(pop_up, self.trail(), y);
                    y += CONTROL_HEIGHT + 4.0;
                }
                self.button(choose, self.lead(), y);
                if let Some(now) = now {
                    let x = self.lead() + button_width(choose, self.canvas.window) + ITEM_SPACING;
                    self.put_text(x, y + (CONTROL_HEIGHT - 14.0) / 2.0, now, SystemFont::system(11.0), palette.secondary);
                }
                y + CONTROL_HEIGHT + CONTROL_MARGIN - top
            }
            Row::Waiting(key) => {
                let spinner = spinner(gpui_kit::SharedString::from(key.clone()), self.canvas.window, self.canvas.cx);
                self.put(self.lead(), top + 10.0, spinner);
                36.0
            }
        }
    }

    /// A text that is a row: at least 16 points tall, a shorter one is centred in them.
    fn note(&mut self, note: &Note, top: f32) -> f32 {
        let color = match note.color {
            NoteColor::Secondary => self.canvas.palette.secondary,
            NoteColor::Attention => UntypeDesignTokens::ACCENT_AMBER_STRONG,
        };
        let text = wrap(&note.text, note.font, self.row_width(), None, false, self.canvas.window);
        let height = text.height.max(LABEL_HEIGHT);
        let y = top + 10.0 + (height - text.height) / 2.0;
        if note.selectable {
            self.selection("note", &note.text, note.font, self.lead(), y, (text.width, text.height), false);
        }
        self.put(self.lead(), y, text.element(to_hsla(color)));
        height + 20.0
    }

    /// Puts the selection of a text under the text that is drawn next. Every value of a grouped
    /// form is selectable.
    #[allow(clippy::too_many_arguments)]
    fn selection(&mut self, item: &str, text: &str, font: SystemFont, x: f32, y: f32, size: (f32, f32), truncates: bool) {
        let key = format!("{}.{item}", self.row_key);
        let fill = self.canvas.colors.group_fill;
        let element = self.canvas.controls.selection(&key, text, font, size, truncates, fill, self.canvas.window, self.canvas.cx);
        self.put(x, y, element);
    }

    // MARK: A row with a label

    fn labeled(&mut self, label: &str, items: &[Item], top: f32) -> f32 {
        let palette = self.canvas.palette;
        let label_text = wrap(label, BODY, self.row_width(), None, false, self.canvas.window);
        let (label_width, label_height) = (label_text.width, label_text.height);
        self.put(self.lead(), top + 10.0, label_text.element(to_hsla(palette.primary)));

        // A picker, a switch or a field alone is the control of the row itself.
        match items {
            [Item::PopUp(pop_up)] => {
                self.pop_up(pop_up, self.trail(), top + beside_label(CONTROL_HEIGHT));
                return label_height + 20.0;
            }
            [Item::Switch(switch)] => {
                let element = self.canvas.controls.switch(switch, label, self.canvas.window, self.canvas.cx);
                self.put(self.trail() - SWITCH_SIZE.0, top + beside_label(SWITCH_SIZE.1), element);
                return label_height + 20.0;
            }
            [Item::Segmented(segmented)] => {
                let width = self.flexible_width();
                let element = self.canvas.controls.segmented(segmented, width, self.canvas.window, self.canvas.cx);
                self.put(self.trail() - width, top + beside_label(CONTROL_HEIGHT), element);
                return label_height + 20.0;
            }
            [Item::Field(field)] if field.style == FieldStyle::FormRow => {
                let x = self.lead() + label_width + ITEM_SPACING;
                self.field(field, label, x, top + 10.0, self.trail() - x);
                return label_height + 20.0;
            }
            _ => {}
        }

        let widths: Vec<Option<f32>> = items.iter().map(|item| self.natural_width(item)).collect();
        let spacing = ITEM_SPACING * (items.len().max(1) - 1) as f32;
        let natural: f32 = widths.iter().map(|width| width.unwrap_or(0.0)).sum::<f32>() + spacing;
        let stacked = label_width + ITEM_SPACING + natural > self.row_width();
        // What an item may take that has no width of its own, or that must be cut.
        let room = if stacked { self.row_width() } else if widths.contains(&None) { self.flexible_width() } else { natural };
        let height = items.iter().map(|item| self.item_height(item, room)).fold(0.0, f32::max);
        // The first baseline of the items on that of the label, or under the label.
        let y = if stacked {
            top + 10.0 + label_height + 4.0
        } else {
            top + 10.0 + 13.0 - self.first_baseline(items, height)
        };
        // Under a control as much as above it, when it stands beside the label.
        let is_control = |item: &Item| !matches!(item, Item::Text { .. } | Item::Mono(_) | Item::Status { .. } | Item::Kbd(_));
        let tallest_is_control = items.iter().any(|item| is_control(item) && (self.item_height(item, room) - height).abs() < 0.01);
        let below = if tallest_is_control && !stacked { beside_label(height) } else { 10.0 };
        let mut right = self.trail();
        // The first text gives way when there is not enough room.
        let too_wide = (natural - room).max(0.0);
        let shrinks = items.iter().position(|item| matches!(item, Item::Text { .. } | Item::Mono(_) | Item::Status { .. }));
        for (index, (item, width)) in items.iter().zip(&widths).enumerate().rev() {
            let width = match width {
                Some(width) if shrinks == Some(index) => width - too_wide,
                Some(width) => *width,
                None => room - natural,
            };
            let own = self.item_height(item, room);
            self.item(index, item, label, right - width, y + (height - own) / 2.0, width);
            right -= width;
            if index > 0 {
                right -= ITEM_SPACING;
            }
        }
        (y + height + below).max(top + 10.0 + label_height + 10.0) - top
    }

    /// 55 % of the row.
    fn flexible_width(&self) -> f32 {
        snap(self.row_width() * 0.55)
    }

    /// The width an item asks for; None: as much as there is.
    fn natural_width(&self, item: &Item) -> Option<f32> {
        Some(match item {
            Item::Text { text, .. } => self.text_width(text, BODY),
            Item::Mono(text) => self.text_width(text, mono_font()),
            Item::Status { value, .. } => 13.0 + self.text_width(value, BODY),
            Item::Kbd(keys) => 12.0 + self.text_width(keys, kbd_font()),
            Item::Spinner(_) => SPINNER_SIZE,
            Item::Field(field) => match field.style {
                FieldStyle::RoundedBorder(width) => width as f32,
                _ => return None,
            },
            Item::Switch(_) => SWITCH_SIZE.0,
            Item::PopUp(pop_up) => shown_pop_up_width(pop_up, self.canvas.window),
            Item::Segmented(_) => return None,
            Item::Button(button) => button_width(button, self.canvas.window),
            Item::Stepper(_) => STEPPER_SIZE.0,
        })
    }

    fn item_height(&self, item: &Item, room: f32) -> f32 {
        match item {
            Item::Text { text, truncation: Truncation::Wrap } => wrap(text, BODY, room, None, true, self.canvas.window).height,
            Item::Text { text, truncation: Truncation::Tail(lines) } => {
                wrap(text, BODY, room, Some(*lines), true, self.canvas.window).height
            }
            Item::Mono(_) => 15.0,
            Item::Kbd(_) => 18.0,
            Item::Field(Field { style: FieldStyle::RoundedBorder(_), .. }) => CONTROL_HEIGHT,
            Item::Switch(_) => SWITCH_SIZE.1,
            Item::PopUp(PopUp { small: true, .. }) | Item::Button(super::form::Button { small: true, .. }) => SMALL_CONTROL_HEIGHT,
            Item::PopUp(_) | Item::Segmented(_) | Item::Button(_) => CONTROL_HEIGHT,
            Item::Stepper(_) => STEPPER_SIZE.1,
            _ => LABEL_HEIGHT,
        }
    }

    /// The first baseline of a stack of items, below its top.
    fn first_baseline(&self, items: &[Item], height: f32) -> f32 {
        // Each kind of text puts its baseline here, below its own top (measured), a control the
        // baseline of a label whose middle is at its own; the stack's is that of its tallest item.
        let baseline = |item: &Item| match item {
            Item::Mono(_) => 12.0,
            Item::Text { .. } | Item::Status { .. } | Item::Kbd(_) => 13.0,
            control => 13.0 + 10.0 - beside_label(self.item_height(control, 0.0)),
        };
        items
            .iter()
            .filter(|item| (self.item_height(item, f32::INFINITY.min(1.0e6)) - height).abs() < 0.01)
            .map(baseline)
            .fold(f32::INFINITY, f32::min)
            .min(13.0 + 10.0 - beside_label(CONTROL_HEIGHT))
    }

    #[allow(clippy::too_many_arguments)]
    fn item(&mut self, index: usize, item: &Item, label: &str, x: f32, y: f32, width: f32) {
        let name = index.to_string();
        let palette = self.canvas.palette;
        match item {
            Item::Text { text, truncation } => match truncation {
                Truncation::Middle => {
                    self.selection(&name, text, BODY, x, y, (width, LABEL_HEIGHT), true);
                    let text = truncate_middle(text, BODY, width, self.canvas.window);
                    self.put_value(x, y, width, text, BODY);
                }
                Truncation::Wrap | Truncation::Tail(_) => {
                    let lines = if let Truncation::Tail(lines) = truncation { Some(*lines) } else { None };
                    let value = text;
                    let text = wrap(value, BODY, width, lines, true, self.canvas.window);
                    let x = x + width - text.width;
                    self.selection(&name, value, BODY, x, y, (text.width, text.height), false);
                    self.put(x, y, text.element(to_hsla(palette.secondary)));
                }
            },
            Item::Mono(value) => {
                let text = truncate_middle(value, mono_font(), width, self.canvas.window);
                self.selection(&name, value, mono_font(), x, y, (width, 15.0), true);
                self.put_value(x, y, width, text, mono_font());
            }
            Item::Status { value, tone, help: tip } => {
                let text = truncate_middle(value, BODY, width - 13.0, self.canvas.window);
                self.selection(&name, value, BODY, x + 13.0, y, (width - 13.0, LABEL_HEIGHT), true);
                // Over the field below the text, which would cut the dot's glow.
                self.put(x, y + 4.5, UntypeStatusDot::new(*tone));
                self.put_value(x + 13.0, y, width - 13.0, text, BODY);
                if let Some(tip) = tip {
                    let tip = help(("status.help", y as usize), tip.clone(), self.canvas.window, self.canvas.cx);
                    self.put(x, y, div().relative().w(px(width)).h(px(LABEL_HEIGHT)).child(tip));
                }
            }
            Item::Kbd(keys) => {
                self.selection(&name, keys, kbd_font(), x + 6.0, y + 2.0, (width - 12.0, 14.0), false);
                self.put(x, y, value_kbd(width, &palette));
                self.put_value(x + 6.0, y + 2.0, width - 12.0, keys.clone(), kbd_font());
            }
            Item::Spinner(key) => {
                let spinner = spinner(gpui_kit::SharedString::from(key.clone()), self.canvas.window, self.canvas.cx);
                self.put(x, y, spinner);
            }
            Item::Field(field) => self.field(field, label, x, y, width),
            Item::Switch(switch) => {
                let element = self.canvas.controls.switch(switch, label, self.canvas.window, self.canvas.cx);
                self.put(x, y, element);
            }
            Item::PopUp(pop_up) => self.pop_up(pop_up, x + width, y),
            Item::Segmented(segmented) => {
                let element = self.canvas.controls.segmented(segmented, width, self.canvas.window, self.canvas.cx);
                self.put(x, y, element);
            }
            Item::Button(button) => self.button(button, x, y),
            Item::Stepper(stepper) => {
                let element = self.canvas.controls.stepper(stepper, self.canvas.window, self.canvas.cx);
                self.put(x, y, element);
            }
        }
    }

    // MARK: Controls

    fn button(&mut self, button: &super::form::Button, x: f32, y: f32) {
        let element = self.canvas.controls.button(button, self.canvas.window, self.canvas.cx);
        self.put(x, y, element);
    }

    /// `name`: what VoiceOver reads, the row's label.
    fn field(&mut self, field: &Field, name: &str, x: f32, y: f32, width: f32) {
        self.canvas.fields.push((field.key.clone(), y, CONTROL_HEIGHT));
        let element = self.canvas.controls.field(field, name, width, self.canvas.window, self.canvas.cx);
        self.put(x, y, element);
    }

    /// The pop-up button of a labelled picker, ending at `right`.
    fn pop_up(&mut self, pop_up: &PopUp, right: f32, y: f32) {
        // A long title is cut, it does not run into the label.
        let width = shown_pop_up_width(pop_up, self.canvas.window).min((right - self.lead()) * 0.75);
        let (element, width) = self.canvas.controls.pop_up(pop_up, Some(width), self.canvas.window, self.canvas.cx);
        self.put(right - width, y, element);
    }

    /// `Button { Image(systemName:) }.buttonStyle(.borderless)`: the symbol in the control's colour.
    fn icon_button(&mut self, button: &IconButton, x: f32, y: f32) {
        let palette = self.canvas.palette;
        let color = if button.enabled {
            palette.secondary
        } else {
            SystemColor::DisabledControlText.resolve(self.canvas.appearance)
        };
        let (symbol, font, click, after) = (button.symbol, button.font, button.click.clone(), self.canvas.after.clone());
        let element = PlainButton::new(gpui_kit::SharedString::from(button.key.clone()), move |state, _, _| {
            // Disabled is a colour of its own here; pressed is the plain style's.
            let dim = if state == crate::design::PlainButtonState::Pressed { state.dim() } else { 1.0 };
            sf_symbol(symbol, font, with_opacity(color, dim)).into_any_element()
        })
        .disabled(!button.enabled)
        .on_click(move |_, window, cx| {
            click();
            after(window, cx);
        });
        let tip = help(
            gpui_kit::SharedString::from(format!("{}.help", button.key)),
            button.help.clone(),
            self.canvas.window,
            self.canvas.cx,
        );
        self.put(x, y, div().relative().child(element).child(tip));
    }

    // MARK: The rows of their own shape

    /// `operatorRow`: 50 points tall, everything centred on its middle.
    fn operator(&mut self, row: &OperatorRow, top: f32) -> f32 {
        let palette = self.canvas.palette;
        let kbd_width = 12.0 + self.text_width(row.letter, kbd_font());
        let x = self.lead() + kbd_width + 10.0;
        self.put(self.lead(), top + 16.0, UntypeKbd::new(row.letter));
        self.put_text(x, top + 10.0, row.label, BODY, palette.primary);
        self.put_text(x, top + 27.0, row.detail, SwiftTextStyle::Caption.font(), palette.secondary);
        const HEIGHT: f32 = 50.0;
        let toggle = self.canvas.controls.switch(&row.toggle, row.label, self.canvas.window, self.canvas.cx);
        let right = self.trail() - SWITCH_SIZE.0;
        self.put(right, top + (HEIGHT - SWITCH_SIZE.1) / 2.0, toggle);
        let (lasts, width) = self.canvas.controls.pop_up(&row.lasts, None, self.canvas.window, self.canvas.cx);
        self.put(right - 10.0 - width, top + (HEIGHT - SMALL_CONTROL_HEIGHT) / 2.0, lasts);
        HEIGHT
    }

    /// A word of the dictionary (881-925).
    fn word(&mut self, term: &str, teach: &super::form::Button, remove: &IconButton, heard: &[HeardForm], top: f32) -> f32 {
        let palette = self.canvas.palette;
        let bold = BODY.weight(Weight::Semibold);
        self.selection("term", term, bold, self.lead(), top + 12.0, (self.text_width(term, bold), LABEL_HEIGHT), false);
        self.put_text(self.lead(), top + 12.0, term, bold, palette.primary);
        let trash = 14.5;
        self.icon_button(remove, self.trail() - trash, top + 12.0);
        let width = button_width(teach, self.canvas.window);
        self.button(teach, self.trail() - trash - ITEM_SPACING - width, top + CONTROL_MARGIN);
        if heard.is_empty() {
            return 40.0;
        }
        let caption = SwiftTextStyle::Caption.font();
        self.put_text(self.lead(), top + 36.0, "Heard as", caption, palette.secondary);
        let mut x = self.lead() + self.text_width("Heard as", caption) + 6.0;
        for form in heard {
            let text_width = self.text_width(&form.text, caption);
            // Padding 6, text, 3, the button (12 x 12), padding 6.
            let width = 6.0 + text_width + 3.0 + 12.0 + 6.0;
            let capsule = div()
                .w(px(width))
                .h(px(17.0))
                .rounded(crate::design::CAPSULE_RADIUS)
                .bg(to_hsla(with_opacity(palette.secondary, 0.12)));
            self.put(x, top + 34.0, capsule);
            self.put_text(x + 6.0, top + 36.0, &form.text, caption, palette.primary);
            let icon = symbol_bitmap(form.remove.symbol, form.remove.font, palette.primary, self.canvas.window.scale_factor(), self.canvas.cx)
                .map_or(0.0, |bitmap| bitmap.frame.1);
            self.icon_button(&form.remove, x + 6.0 + text_width + 3.0, top + 36.5 + (12.0 - icon) / 2.0);
            x += width + 6.0;
        }
        61.0
    }
}

/// The key cap of `UntypeKbd` as the value of a row. Its text, which has no colour of its own, is
/// secondary there and is drawn as any value.
fn value_kbd(width: f32, palette: &Palette) -> Div {
    div()
        .relative()
        .w(px(width))
        .h(px(18.0))
        .child(
            continuous_rounded_rectangle(5.0)
                .fill(to_hsla(with_opacity(palette.primary, 0.06)))
                .stroke_border(with_opacity(palette.primary, 0.10), 1.0),
        )
}

/// The width of a pop-up button for the title it shows.
fn shown_pop_up_width(pop_up: &PopUp, window: &Window) -> f32 {
    pop_up_width(pop_up.selected.and_then(|index| pop_up.items.get(index)).map_or("", String::as_str), pop_up.small, window)
}

/// `UntypeKbd`'s font.
fn kbd_font() -> SystemFont {
    SystemFont::new(11.0, Weight::Semibold, Design::Monospaced)
}

/// `mono`'s font.
pub(super) fn mono_font() -> SystemFont {
    SystemFont::new(12.0, Weight::Regular, Design::Monospaced)
}
