//! Port of Sources/UntypeMac/NativeUntypeUILauncher.swift, `UntypeCredentialsEditorView`
//! (6030-6197). Its rules are `untype_mac`'s `UntypeCredentialsEditor`.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{
    Context, Div, FocusHandle, InteractiveElement, IntoElement, KeyBinding, ParentElement, Render, Styled, Window, div, px,
};
use untype_mac::untype_overlay_controller::{CredentialField, UntypeCredentialsEditor};
use untype_mac::untype_ui_model::UntypeUIModel;

use super::sheets::OnDismiss;
use super::support::{ScrollPane, measure_text, scene, wrapped_text};
use super::window::apply_color_scheme;
use crate::design::*;
use crate::model_view::{ModelSubscription, observe_model};
use crate::shell::ns_window;

gpui_kit::actions!(untype_credentials, [CancelCredentials, SaveCredentials]);

const KEY_CONTEXT: &str = "UntypeCredentialsEditor";

/// `.keyboardShortcut(.cancelAction)` and `.keyboardShortcut(.defaultAction)`.
pub(super) fn bind_keys(cx: &mut gpui_kit::App) {
    cx.bind_keys([
        KeyBinding::new("escape", CancelCredentials, Some(KEY_CONTEXT)),
        KeyBinding::new("enter", SaveCredentials, Some(KEY_CONTEXT)),
    ]);
}

const WIDTH: f32 = 620.0;
const HEIGHT: f32 = 560.0;
const PADDING: f32 = 28.0;
/// A field with its frame, whose line is a point outside it.
const FIELD_ROW: f32 = CONTROL_HEIGHT + 2.0;
pub struct UntypeCredentialsEditorView {
    model: Arc<UntypeUIModel>,
    on_dismiss: OnDismiss,
    /// `values`, `original` and `errorMessage`.
    editor: UntypeCredentialsEditor,
    reveal_secrets: bool,
    /// `SecureField` or `TextField` of each key, and whether it is the secure one.
    fields: HashMap<&'static str, (TextField, bool)>,
    show: SwitchControl,
    cancel: LabelledButton,
    save: LabelledButton,
    scroll: ScrollPane,
    focus: FocusHandle,
    /// The first field has the keyboard when the sheet appears.
    focus_first: bool,
    /// The field that had the keyboard at the last drawing.
    focused: Option<&'static str>,
    _model: ModelSubscription,
}

impl UntypeCredentialsEditorView {
    pub(super) fn new(model: Arc<UntypeUIModel>, on_dismiss: OnDismiss, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut editor = UntypeCredentialsEditor::default();
        // `.onAppear(perform: load)`.
        editor.load(model.load_credential_values());
        let reveal_secrets = scene().reveal_secrets;
        let this = cx.entity().downgrade();
        let show = switch(reveal_secrets, window, {
            let this = this.clone();
            move |on, window, cx| {
                let _ = this.update(cx, |this, cx| this.set_reveal_secrets(on, window, cx));
            }
        });
        show.set_tooltip(Some("Reveal secret values while editing"));
        show.set_name("Show");
        let cancel = labelled_button(false, window, {
            let this = this.clone();
            move |window, cx| {
                let _ = this.update(cx, |this, cx| this.dismiss(window, cx));
            }
        });
        let save = labelled_button(false, window, move |window, cx| {
            let _ = this.update(cx, |this, cx| this.save(window, cx));
        });
        let subscription = {
            let model = model.clone();
            observe_model(cx, move |callback| model.observe(callback))
        };
        cx.observe_window_appearance(window, |_, _, cx| cx.notify()).detach();
        cx.observe_window_activation(window, |_, _, cx| cx.notify()).detach();
        let mut view = UntypeCredentialsEditorView {
            model,
            on_dismiss,
            editor,
            reveal_secrets,
            fields: HashMap::new(),
            show,
            cancel,
            save,
            scroll: ScrollPane::new("credentials-scroll", window, cx),
            focus: cx.focus_handle(),
            focus_first: true,
            focused: None,
            _model: subscription,
        };
        view.make_fields(window, cx);
        view
    }

    /// `if field.secret && !revealSecrets { SecureField } else { TextField }`: the fields whose
    /// kind is not the one wanted now are made (again).
    fn make_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let font = SystemFont::new(12.0, Weight::Regular, Design::Monospaced);
        for field in UntypeCredentialsEditor::SPEECH_FIELDS.iter().chain(&UntypeCredentialsEditor::LLM_FIELDS) {
            let secure = field.secret && !self.reveal_secrets;
            if self.fields.get(field.key).is_some_and(|made| made.1 == secure) {
                continue;
            }
            let key = field.key;
            let this = cx.entity().downgrade();
            let changed = {
                let this = this.clone();
                move |event: TextFieldEvent, _: &mut Window, cx: &mut gpui_kit::App| {
                    if let TextFieldEvent::Changed(text) = event {
                        let _ = this.update(cx, |this, cx| {
                            this.editor.set_value(key, &text);
                            cx.notify();
                        });
                    }
                }
            };
            // Return presses Save and Escape presses Cancel, also from a field.
            let command = move |key: FieldCommand, window: &mut Window, cx: &mut gpui_kit::App| {
                let _ = this.update(cx, |this, cx| match key {
                    FieldCommand::Return => this.save_by_key(window, cx),
                    FieldCommand::Escape => this.dismiss(window, cx),
                });
            };
            let text = self.editor.value(key).to_string();
            // A field that is made again keeps the keyboard, as AppKit's does not; the user turned
            // the switch, not the field.
            let had_keyboard = self.fields.remove(key).is_some_and(|(made, _)| made.is_focused(window, cx));
            let style = TextFieldStyle::RoundedBorder;
            let made = if secure {
                secure_field(style, &text, Some(field.hint), &font, window, cx, changed)
            } else {
                text_field(style, &text, Some(field.hint), &font, window, cx, changed)
            };
            made.set_name(field.label);
            made.on_command(command);
            if had_keyboard {
                made.focus(window, cx);
            }
            self.fields.insert(key, (made, secure));
        }
    }

    #[doc(hidden)]
    pub fn set_reveal_secrets(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.reveal_secrets = on;
        self.make_fields(window, cx);
        cx.notify();
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.on_dismiss.clone())(window, cx);
    }

    /// Return: only while the button is enabled.
    fn save_by_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.has_changes() {
            self.save(window, cx);
        }
    }

    /// `save()` (6181-6196).
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let model = self.model.clone();
        if self.editor.save(|changes| Ok(model.save_credentials(&changes)?)) {
            self.dismiss(window, cx);
        }
        cx.notify();
    }

    /// The controls, for the example that exercises them.
    #[doc(hidden)]
    pub fn probe(&self) -> (&LabelledButton, &LabelledButton, &SwitchControl, &UntypeCredentialsEditor) {
        (&self.cancel, &self.save, &self.show, &self.editor)
    }

    /// The field of a key, and whether it is a secure one, for the example that exercises it.
    #[doc(hidden)]
    pub fn probe_field(&self, key: &str) -> Option<(&TextField, bool)> {
        self.fields.get(key).map(|(field, secure)| (field, *secure))
    }

    #[doc(hidden)]
    pub fn focus_field(&self, key: &str, window: &mut Window, cx: &mut gpui_kit::App) {
        if let Some((field, _)) = self.fields.get(key) {
            field.focus(window, cx);
        }
    }

    /// AppKit scrolls a field that gets the keyboard into view.
    fn follow_focus(&mut self, height: f32, window: &Window, cx: &gpui_kit::App) {
        let focused = self.fields.iter().find(|(_, (field, _))| field.is_focused(window, cx));
        let focused = focused.map(|(key, _)| *key);
        if self.focused == focused {
            return;
        }
        self.focused = focused;
        let Some(top) = focused.and_then(field_top) else { return };
        let (from, to) = self.scroll.visible(height);
        if top < from {
            self.scroll.scroll_to(top + height, height);
        } else if top + FIELD_ROW > to {
            self.scroll.scroll_to(top + FIELD_ROW, height);
        }
    }

    /// `section(_:fields:)` (6120-6152).
    fn section(&self, title: &'static str, fields: &[CredentialField], width: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let palette = Palette::of(window);
        let vibrant = palette.on_material();
        let label_font = SystemFont::new(12.0, Weight::Semibold, Design::Default);
        let key_font = SystemFont::new(10.0, Weight::Regular, Design::Monospaced);
        let set_font = SystemFont::new(10.0, Weight::Bold, Design::Monospaced);
        let mut section = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .w(px(width))
            .child(section_header(title, &vibrant));
        for field in fields {
            let control = self.fields.get(field.key).map(|(control, _)| {
                control.set_width(width - 2.0);
                control.element(window, cx)
            });
            let is_set = self.editor.is_set(field.key);
            let set_width = swift_text_width("SET", &set_font, 0.0, window);
            section = section.child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .w(px(width))
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .w(px(width))
                            .h(px(label_font.line_height()))
                            .child(swift_text(field.label, label_font, vibrant.primary))
                            .child(swift_text(field.key, key_font, vibrant.secondary))
                            .children(is_set.then(|| {
                                div().absolute().left(px(width - set_width)).top(px(1.0)).child(swift_text(
                                    "SET",
                                    set_font,
                                    UntypeStatusTone::Ok.color(&palette),
                                ))
                            })),
                    )
                    .child(div().h(px(FIELD_ROW)).p(px(1.0)).children(control)),
            );
        }
        section
    }
}

/// `UntypeSectionHeader` on a material.
pub(super) fn section_header(title: &'static str, vibrant: &Palette) -> impl IntoElement {
    swift_text(title, SystemFont::new(11.0, Weight::Semibold, Design::Default), vibrant.secondary).uppercase().tracking(0.8)
}

/// Where the field of a key starts in the scrolled content.
fn field_top(key: &str) -> Option<f32> {
    let row = SystemFont::system(12.0).line_height() + 4.0;
    let in_section = |fields: &[CredentialField]| {
        fields.iter().position(|field| field.key == key).map(|index| section_height(index) + 10.0 + row)
    };
    in_section(&UntypeCredentialsEditor::SPEECH_FIELDS).or_else(|| {
        in_section(&UntypeCredentialsEditor::LLM_FIELDS)
            .map(|top| section_height(UntypeCredentialsEditor::SPEECH_FIELDS.len()) + 18.0 + top)
    })
}

fn section_height(fields: usize) -> f32 {
    let header = SystemFont::system(11.0).line_height();
    let row = SystemFont::system(12.0).line_height() + 4.0 + FIELD_ROW;
    header + fields as f32 * (10.0 + row)
}

impl Render for UntypeCredentialsEditorView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(window) = ns_window(window) {
            apply_color_scheme(&window, &self.model.read(|state| state.settings.appearance.clone()));
        }
        if self.focus_first {
            self.focus_first = false;
            self.focus_field(UntypeCredentialsEditor::SPEECH_FIELDS[0].key, window, cx);
        }
        let palette = Palette::of(window);
        let vibrant = palette.on_material();
        let amber = UntypeDesignTokens::ACCENT_AMBER;
        let inner = WIDTH - 2.0 * PADDING;
        let title_font = SystemFont::new(18.0, Weight::Semibold, Design::Default);
        let text_font = SystemFont::system(12.0);
        let show_font = SystemFont::system(13.0);

        // The header.
        let show_width = swift_text_width("Show", &show_font, 0.0, window);
        let toggle_width = show_width + 8.0 + SWITCH_SIZE.0;
        let text_width = inner - 36.0 - 12.0 - 12.0 - 8.0 - 12.0 - toggle_width;
        let saved = measure_text(
            "Saved to ~/.tool-agents/untype/.env (readable only by you). Empty fields leave the key unset.",
            text_font,
            text_width,
            window,
        );
        let header_height = title_font.line_height() + 4.0 + saved.lines.len() as f32 * text_font.line_height();
        self.show.set_on(self.reveal_secrets);
        let show = self.show.element(window, cx);
        let header = div()
            .relative()
            .w(px(inner))
            .h(px(header_height))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .w(px(36.0))
                    .h(px(36.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(continuous_rounded_rectangle(9.0).fill(to_hsla(with_opacity(amber, 0.14))))
                    .child(sf_symbol("key.fill", SystemFont::new(20.0, Weight::Semibold, Design::Default), amber)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(48.0))
                    .top_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(swift_text("Provider credentials", title_font, vibrant.primary))
                    .child(wrapped_text(&saved, text_font, vibrant.secondary)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(inner - toggle_width))
                    .top(px((SWITCH_SIZE.1 - show_font.line_height()) / 2.0))
                    .child(swift_text("Show", show_font, vibrant.primary)),
            )
            .child(div().absolute().left(px(inner - SWITCH_SIZE.0)).top_0().child(show));

        // The error, the footer, and what is left for the fields.
        let error = self.editor.error_message.clone().map(|message| measure_text(&message, text_font, inner, window));
        let error_height = error.as_ref().map_or(0.0, |error| error.lines.len() as f32 * text_font.line_height() + 18.0);
        let footer_height = CONTROL_HEIGHT;
        let scroll_height = HEIGHT - 2.0 * PADDING - header_height - 18.0 - error_height - 18.0 - footer_height;
        let content_height = section_height(UntypeCredentialsEditor::SPEECH_FIELDS.len())
            + 18.0
            + section_height(UntypeCredentialsEditor::LLM_FIELDS.len());
        self.follow_focus(scroll_height, window, cx);
        // The scroll view reaches as far left of the content as a focus ring does, or it would cut it.
        let field_width = ScrollPane::content_width(inner, scroll_height, content_height) - 4.0;
        let sections = div()
            .pl(px(FOCUS_RING))
            .flex()
            .flex_col()
            .gap(px(18.0))
            .child(self.section("Speech-to-text (at least one)", &UntypeCredentialsEditor::SPEECH_FIELDS, field_width, window, cx))
            .child(self.section(
                "LLM refinement and translation (optional)",
                &UntypeCredentialsEditor::LLM_FIELDS,
                field_width,
                window,
                cx,
            ));
        let scroll = self.scroll.element((inner + FOCUS_RING, scroll_height), content_height, sections, window, cx).ml(px(-FOCUS_RING));

        let (cancel_label, save_label) = (ButtonLabel::text("Cancel"), ButtonLabel::text("Save"));
        let has_changes = self.editor.has_changes();
        let mut footer = div().relative().w(px(inner)).h(px(footer_height)).child(
            div()
                .absolute()
                .left_0()
                .top(px((footer_height - text_font.line_height()) / 2.0))
                .child(swift_text(self.editor.changed_summary(), text_font, vibrant.secondary)),
        );
        let mut right = inner;
        self.save.set_tint(ButtonTint::Prominent(amber));
        for (button, label, enabled) in [(&self.save, save_label, has_changes), (&self.cancel, cancel_label, true)] {
            right -= button.layout_size(&label, window).0;
            footer = footer.child(div().absolute().top_0().left(px(right)).child(button.element(label, enabled, window, cx)));
            right -= 10.0;
        }

        with_focus_traversal(div())
            // Both contexts: Tab, and Return and Escape.
            .key_context("GpuiLibControls UntypeCredentialsEditor")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &CancelCredentials, window, cx| this.dismiss(window, cx)))
            .on_action(cx.listener(|this, _: &SaveCredentials, window, cx| this.save_by_key(window, cx)))
            .size_full()
            .child(
                swiftui_pixel_rounding().child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .gap(px(18.0))
                        .p(px(PADDING))
                        .w(px(WIDTH))
                        .h(px(HEIGHT))
                        .child(header)
                        .child(scroll)
                        .children(error.map(|error| wrapped_text(&error, text_font, UntypeStatusTone::Warn.color(&palette))))
                        .child(footer),
                ),
            )
    }
}
