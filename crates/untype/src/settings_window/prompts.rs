//! Port of `UntypePromptSettingsView` (UntypePromptSettingsView.swift 11-259): the list of the
//! prompt files, and the editor of the selected one. Its state is `UntypePromptEditor`.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, Context, Div, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Render, Rgba,
    ScrollHandle, StatefulInteractiveElement, Styled, Window, div, point, px,
};
use untype_mac::pane_scroll_memory::{PromptEditorStatus, UntypePromptEditor};
use untype_mac::untype_ui_model::UntypeUIModel;

use super::context::SettingsHost;
use super::text::{WrappedText, truncate_middle, wrap};
use crate::design::{
    Appearance, ButtonLabel, ButtonTint, CONTROL_HEIGHT, Design, LABEL_SPACING, LEGACY_SCROLLER_WIDTH, LabelledButton, NativeText, Palette, PlainButton,
    SMALL_CONTROL_HEIGHT, SwiftTextStyle, SystemColor, SystemFont, TextEditor, UntypeDesignTokens, UntypeKbd, WHITE, Weight,
    continuous_rounded_rectangle, half_up, help, labelled_button, native_selectable_text, scroll_bar, sf_symbol, srgb, swift_text, swift_text_width,
    symbol_bitmap, text_editor, to_hsla, uses_legacy_scrollers, with_opacity,
};
use crate::model_view::{ModelSubscription, observe_model_with};

const LIST_WIDTH: f32 = 230.0;
const HEADER_HEIGHT: f32 = 28.0;
const ROW_HEIGHT: f32 = 24.0;
const PADDING: f32 = 16.0;

const fn rgb8(r: u8, g: u8, b: u8) -> Rgba {
    srgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
}

/// The colours of the inset list, as composited (sampled on `settings-prompts*`).
struct ListColors {
    background: Rgba,
    header: Rgba,
    header_line: (Rgba, Rgba),
    separator: Rgba,
}

fn list_colors(appearance: Appearance) -> ListColors {
    match appearance {
        Appearance::Light => ListColors {
            background: WHITE,
            header: WHITE,
            header_line: (rgb8(240, 240, 240), rgb8(221, 221, 221)),
            separator: rgb8(230, 230, 230),
        },
        Appearance::Dark => ListColors {
            background: rgb8(42, 40, 39),
            header: rgb8(41, 39, 39),
            header_line: (rgb8(56, 54, 54), rgb8(75, 73, 73)),
            separator: rgb8(63, 61, 60),
        },
    }
}

pub struct UntypePromptSettingsView {
    model: Arc<UntypeUIModel>,
    host: Rc<dyn SettingsHost>,
    editor: UntypePromptEditor,
    /// `onChange(of: model.promptRevision)`.
    prompt_revision: i64,
    text: TextEditor,
    /// The file whose text the editor holds.
    in_editor: &'static str,
    path: NativeText,
    reset: LabelledButton,
    revert: LabelledButton,
    save: LabelledButton,
    scroll: ScrollHandle,
    focus: FocusHandle,
    _subscription: ModelSubscription,
}

impl UntypePromptSettingsView {
    pub fn new(model: Arc<UntypeUIModel>, host: Rc<dyn SettingsHost>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut editor = UntypePromptEditor::new(model.prompt_store.clone());
        // `.onAppear(perform: loadAll)`: the view is in the window from the start.
        editor.load_all();
        let this = cx.weak_entity();
        let on_text = this.clone();
        let text = text_editor(editor.draft(editor.descriptor().name), &editor_font(), window, cx, move |text, _, cx| {
            let _ = on_text.update(cx, |view, cx| {
                let name = view.in_editor;
                view.editor.set_draft(name, &text);
                cx.notify();
            });
        });
        let button = |act: fn(&mut UntypePromptEditor)| {
            let this = this.clone();
            labelled_button(true, window, move |_, cx| {
                let _ = this.update(cx, |view, cx| {
                    act(&mut view.editor);
                    cx.notify();
                });
            })
        };
        let reset = button(UntypePromptEditor::reset_to_default);
        let revert = button(UntypePromptEditor::revert);
        let save = button(UntypePromptEditor::save);
        reset.set_tooltip(Some("Put the built-in prompt in the editor; Save to apply it"));
        save.set_tint(ButtonTint::Prominent(UntypeDesignTokens::ACCENT_AMBER));
        let clear = srgb(0.0, 0.0, 0.0, 0.0);
        let path = native_selectable_text("", &path_font().ns_font(), clear, 10.0, window, cx).expect("a label");
        path.control.setUsesSingleLineMode(true);
        path.control.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByTruncatingMiddle);
        let subscription = observe_model_with(cx, |callback| model.observe(callback), |view: &mut Self, cx| {
            let revision = view.model.read(|state| state.prompt_revision);
            if std::mem::replace(&mut view.prompt_revision, revision) != revision {
                view.editor.reload_from_disk();
                cx.notify();
            }
        });
        UntypePromptSettingsView {
            prompt_revision: model.read(|state| state.prompt_revision),
            model,
            host,
            in_editor: editor.descriptor().name,
            editor,
            text,
            path,
            reset,
            revert,
            save,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle().tab_stop(true),
            _subscription: subscription,
        }
    }

    pub fn editor(&self) -> &UntypePromptEditor {
        &self.editor
    }

    /// Selects a file, as a click in the list does.
    pub fn select(&mut self, name: &str, cx: &mut Context<Self>) {
        self.editor.select(name);
        cx.notify();
    }

    /// Types at the end of the text, or in its place, as the input method gives it to the window.
    pub fn type_text(&self, text: &str, replace: bool, window: &mut Window, cx: &mut App) {
        self.text.state().update(cx, |state, cx| {
            state.focus(window, cx);
            let end = state.text().len();
            state.set_selected_range(if replace { 0..end } else { end..end }, cx);
        });
        // The window's input client answers for the editor from the next drawing on.
        let (handle, text) = (window.window_handle(), text.to_string());
        cx.spawn(async move |cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
            let _ = cx.update(|cx| handle.update(cx, |_, window, _| crate::design::probe_insert_text(&text, window)));
        })
        .detach();
    }

    /// Clicks one of the three buttons: for the behaviour script.
    pub fn click(&self, title: &str, cx: &mut App) {
        match title {
            "Reset to Default" => self.reset.perform_click(cx),
            "Revert" => self.revert.perform_click(cx),
            "Save" => self.save.perform_click(cx),
            _ => panic!("no button {title}"),
        }
    }

    /// `.keyboardShortcut("s", modifiers: [.command])`: a disabled button does not answer.
    pub(super) fn save_shortcut(&mut self, cx: &mut Context<Self>) {
        if self.editor.can_save() {
            self.editor.save();
            cx.notify();
        }
    }

    fn file_list(&mut self, height: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let appearance = Appearance::of(window);
        let palette = Palette::new(appearance);
        let colors = list_colors(appearance);
        let legacy = uses_legacy_scrollers();
        let width = LIST_WIDTH - if legacy { LEGACY_SCROLLER_WIDTH } else { 0.0 };
        let focused = self.focus.is_focused(window) && window.is_window_active();
        let selection = self.editor.selection().to_string();
        let line = |y: f32, color: Rgba| div().absolute().left(px(16.0)).top(px(y)).w(px(width - 32.0)).h(px(1.0)).bg(color);
        let header = |title: &str| {
            div().absolute().left(px(16.0)).top(px(7.0)).child(swift_text(
                title.to_string(),
                SystemFont::system(11.0).weight(Weight::Semibold),
                to_hsla(palette.secondary),
            ))
        };

        let groups = UntypePromptEditor::file_list();
        // Where each section's header is in the document. The list starts 10 below the top; sections
        // are 20 apart.
        let mut headers = Vec::new();
        let mut document = div().relative().w(px(width));
        let mut y = 10.0;
        for (group, files) in &groups {
            headers.push((y, group.as_str(), files.first().is_none_or(|file| file.name != selection)));
            y += HEADER_HEIGHT;
            for (index, file) in files.iter().enumerate() {
                let selected = file.name == selection;
                let next_selected = files.get(index + 1).is_some_and(|next| next.name == selection);
                let color = if selected && focused { WHITE } else { palette.primary };
                let dirty = self.editor.is_dirty(file.name);
                let name = file.name;
                let mut row = div()
                    .absolute()
                    .left(px(0.0))
                    .top(px(y))
                    .w(px(width))
                    .h(px(ROW_HEIGHT))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |view, _, window, cx| {
                        window.focus(&view.focus, cx);
                        view.select(name, cx);
                    }));
                if selected {
                    let fill = if focused {
                        SystemColor::SelectedContentBackground.resolve(appearance)
                    } else {
                        SystemColor::UnemphasizedSelectedContentBackground.resolve(appearance)
                    };
                    row = row.child(
                        div()
                            .absolute()
                            .left(px(10.0))
                            .top(px(0.0))
                            .w(px(width - 20.0))
                            .h(px(ROW_HEIGHT))
                            .child(continuous_rounded_rectangle(5.0).fill(to_hsla(fill))),
                    );
                } else if !next_selected {
                    row = row.child(line(ROW_HEIGHT - 1.0, colors.separator));
                }
                // The text, 6, a spacer of at least 4, 6 and the dot (6 wide).
                let room = width - 32.0 - 10.0 - if dirty { 12.0 } else { 0.0 };
                row = row.child(div().absolute().left(px(16.0)).top(px(4.5)).max_w(px(room)).child(swift_text(
                    UntypePromptEditor::short_title(file),
                    SystemFont::system(12.0),
                    to_hsla(color),
                )));
                if dirty {
                    let tip = help(("prompts.unsaved", y as usize), "Unsaved changes", window, cx);
                    row = row.child(
                        div()
                            .absolute()
                            .left(px(width - 22.0))
                            .top(px(9.0))
                            .w(px(6.0))
                            .h(px(6.0))
                            .rounded(crate::design::CAPSULE_RADIUS)
                            .bg(UntypeDesignTokens::ACCENT_AMBER)
                            .child(tip),
                    );
                }
                document = document.child(row);
                y += ROW_HEIGHT;
            }
            y += 20.0;
        }
        let document_height = y - 20.0 + 10.0;

        // The header of the section at the top stays there until the next one pushes it out.
        let offset = (-f32::from(self.scroll.offset().y)).clamp(0.0, (document_height - height).max(0.0));
        let current = headers.iter().rposition(|(top, _, _)| *top <= offset).unwrap_or(0);
        for (index, (top, title, line_below)) in headers.iter().enumerate() {
            if index != current {
                document = document.child(
                    div()
                        .absolute()
                        .left(px(0.0))
                        .top(px(*top))
                        .w(px(width))
                        .h(px(HEADER_HEIGHT))
                        .child(header(title))
                        .children(line_below.then(|| line(HEADER_HEIGHT - 1.0, colors.separator))),
                );
            }
        }
        let pushed = headers.get(current + 1).map_or(0.0, |(next, _, _)| (next - offset - HEADER_HEIGHT).min(0.0));
        let pinned = div()
            .absolute()
            .left(px(0.0))
            .top(px(pushed))
            .w(px(width))
            .h(px(HEADER_HEIGHT))
            .bg(colors.header)
            .child(header(headers[current].1))
            .child(div().absolute().left(px(0.0)).top(px(HEADER_HEIGHT - 1.0)).w(px(width)).h(px(0.5)).bg(colors.header_line.0))
            .child(div().absolute().left(px(0.0)).top(px(HEADER_HEIGHT - 0.5)).w(px(width)).h(px(0.5)).bg(colors.header_line.1))
            .children(headers[current].2.then(|| line(HEADER_HEIGHT - 1.0, palette.separator)));

        let scroller = legacy
            .then(|| {
                let (this, scroll) = (cx.entity_id(), self.scroll.clone());
                let scrolled = move |to: f32, _: &mut Window, cx: &mut App| {
                    scroll.set_offset(point(px(0.0), px(-to)));
                    cx.notify(this);
                };
                scroll_bar("prompt-files-scroll-bar", height, document_height, offset, scrolled, window, cx)
            })
            .flatten()
            .map(|bar| div().absolute().left(px(width)).top(px(0.0)).child(bar));
        div()
            .absolute()
            .left(px(0.0))
            .top(px(0.0))
            .w(px(LIST_WIDTH))
            .h(px(height))
            .bg(colors.background)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|view, event, _, cx| view.list_key(event, cx)))
            .child(
                div()
                    .id("prompt-files")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                    .child(document.h(px(document_height))),
            )
            .child(div().absolute().left(px(0.0)).top(px(0.0)).w(px(width)).h(px(HEADER_HEIGHT)).overflow_hidden().child(pinned))
            .children(scroller)
    }

    /// The arrow keys in the list; the selected row is scrolled into view.
    fn list_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let names: Vec<&'static str> =
            UntypePromptEditor::file_list().into_iter().flat_map(|(_, files)| files).map(|file| file.name).collect();
        let index = names.iter().position(|name| *name == self.editor.selection()).unwrap_or(0);
        let next = match event.keystroke.key.as_str() {
            "up" => index.saturating_sub(1),
            "down" => (index + 1).min(names.len() - 1),
            _ => return,
        };
        cx.stop_propagation();
        if next != index {
            self.select(names[next], cx);
            self.scroll_to_selection();
        }
    }

    fn scroll_to_selection(&self) {
        let mut y = 10.0;
        for (_, files) in UntypePromptEditor::file_list() {
            y += HEADER_HEIGHT;
            for file in files {
                if file.name == self.editor.selection() {
                    let offset = -f32::from(self.scroll.offset().y);
                    let height = f32::from(self.scroll.bounds().size.height);
                    let wanted = offset.min(y - HEADER_HEIGHT).max(y + ROW_HEIGHT - height);
                    let highest = f32::from(self.scroll.max_offset().y);
                    self.scroll.set_offset(point(px(0.0), px(-wanted.clamp(0.0, highest))));
                    return;
                }
                y += ROW_HEIGHT;
            }
            y += 20.0;
        }
    }

    // MARK: Editor

    fn editor_pane(&mut self, size: (f32, f32), window: &mut Window, cx: &mut Context<Self>) -> Div {
        let appearance = Appearance::of(window);
        let palette = Palette::new(appearance);
        let caption = SwiftTextStyle::Caption.font();
        let file = self.editor.descriptor();
        let problem = self.editor.problem();
        let content = size.0 - 2.0 * PADDING;
        let place = |x: f32, y: f32| div().absolute().left(px(PADDING + x)).top(px(y));
        let mut pane = div().absolute().left(px(LIST_WIDTH + 1.0)).top(px(0.0)).w(px(size.0)).h(px(size.1)).bg(palette.window_background);

        // Title, summary, path: 4 apart.
        pane = pane
            .child(place(0.0, 16.0).max_w(px(content)).child(swift_text(
                file.title,
                SystemFont::system(15.0).weight(Weight::Semibold),
                to_hsla(palette.primary),
            )))
            .child(place(0.0, 39.0).child(wrap(file.summary, caption, content, None, false, window).element(to_hsla(palette.secondary))));
        // PORT-NOTE: the summaries are one line at every width the window can have (the longest is
        // 361 points, the pane at least 281): when one wraps, what is below moves down with it.
        let summary_height = wrap(file.summary, caption, content, None, false, window).height;
        let mut y = 39.0 + summary_height + 4.0;
        let folder_font = SystemFont::system(13.0);
        let folder_width = 17.5;
        let path = self.editor.path_label();
        let shown = truncate_middle(&path, path_font(), content - folder_width - 6.0, window);
        let shown_width = half_up(swift_text_width(&shown, &path_font(), 0.0, window));
        self.path.set_text(&path);
        let insets = self.path.insets();
        self.path.set_frame_size(shown_width + insets.left + insets.right, 14.0 + insets.top + insets.bottom);
        self.path.set_backing(palette.window_background, cx);
        let selection = self.path.element();
        pane = pane
            .child(place(0.0, y).child(selection))
            .child(place(0.0, y).child(swift_text(shown, path_font(), to_hsla(palette.secondary))))
            .child(place(shown_width + 6.0, y).child(self.reveal_button(folder_font, palette.secondary, window, cx)));
        y += 14.0;

        if UntypePromptEditor::shows_constraints(&file) {
            y += 10.0;
            let mut x = 0.0;
            for placeholder in file.placeholders {
                let width = 12.0 + half_up(swift_text_width(placeholder, &kbd_font(), 0.0, window));
                let opacity = if self.editor.has_placeholder(placeholder) { 1.0 } else { 0.45 };
                pane = pane.child(place(x, y).opacity(opacity).child(UntypeKbd::new(*placeholder)));
                x += width + 6.0;
            }
            let height = if file.placeholders.is_empty() { 13.0 } else { 18.0 };
            let note = UntypePromptEditor::constraint_note(&file);
            pane = pane.child(place(x, y + (height - 13.0) / 2.0).max_w(px(content - x)).child(swift_text(
                note,
                caption,
                to_hsla(palette.secondary),
            )));
            y += height;
        }
        y += 10.0;

        // The buttons, 8 apart, and the status beside them.
        let labels = [ButtonLabel::text("Reset to Default"), ButtonLabel::text("Revert"), ButtonLabel::text("Save")];
        let widths: Vec<f32> =
            [&self.reset, &self.revert, &self.save].iter().zip(&labels).map(|(button, label)| button.layout_size(label, window).0).collect();
        let buttons_width = widths.iter().sum::<f32>() + 16.0;
        let (status, status_height) = self.status_text(content - buttons_width - 24.0, &palette, window, cx);
        let bar_height = status_height.max(SMALL_CONTROL_HEIGHT);
        let bar_top = size.1 - PADDING - bar_height;
        pane = pane.child(place(0.0, bar_top + (bar_height - status_height) / 2.0).child(status));
        let enabled = [self.editor.can_reset(), self.editor.is_dirty(file.name), self.editor.can_save()];
        let mut x = content - buttons_width;
        for (((button, label), enabled), width) in
            [&self.reset, &self.revert, &self.save].into_iter().zip(labels).zip(enabled).zip(widths)
        {
            let element = button.element(label, enabled, window, cx);
            pane = pane.child(place(x, bar_top + (bar_height - SMALL_CONTROL_HEIGHT) / 2.0).child(element));
            x += width + 8.0;
        }

        // The editor takes what is left. A text with a problem has the frame in the warning's colour.
        let editor_height = (bar_top - 10.0 - y).max(CONTROL_HEIGHT);
        let draft = self.editor.draft(file.name).to_string();
        if self.in_editor != file.name {
            self.in_editor = file.name;
            self.text.set_text(&draft, window, cx);
        } else {
            self.text.follow(&draft, window, cx);
        }
        let text = self.text.element(content, editor_height, window, cx);
        let warning = problem.is_some().then(|| continuous_rounded_rectangle(6.0).stroke_border(with_opacity(UntypeDesignTokens::WARN_GOLD, 0.8), 1.0));
        pane.child(place(0.0, y).w(px(content)).h(px(editor_height)).child(text).children(warning))
    }

    fn reveal_button(&self, font: SystemFont, color: Rgba, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let this = cx.weak_entity();
        let button = PlainButton::new("prompts.reveal", move |state, _, _| {
            sf_symbol("folder", font, with_opacity(color, state.dim())).into_any_element()
        })
        .on_click(move |_, _, cx| {
            let _ = this.update(cx, |view, _| {
                let file = view.editor.descriptor();
                view.host.reveal(&view.model.prompt_store.url(&file));
            });
        });
        div().relative().child(button).child(help("prompts.reveal.help", "Reveal in Finder", window, cx))
    }

    /// `statusText(file:problem:)` (151-179), at most `width` wide; its height.
    fn status_text(&self, width: f32, palette: &Palette, window: &mut Window, cx: &mut App) -> (AnyElement, f32) {
        let caption = SwiftTextStyle::Caption.font();
        let status = self.editor.status();
        let (symbol, color) = match &status {
            PromptEditorStatus::Error(_) => (Some("exclamationmark.triangle.fill"), UntypeDesignTokens::WARN_GOLD),
            PromptEditorStatus::Problem(_) => (Some("exclamationmark.triangle"), UntypeDesignTokens::WARN_GOLD),
            PromptEditorStatus::Saved(_) => (Some("checkmark.circle.fill"), UntypeDesignTokens::SUCCESS_GREEN),
            PromptEditorStatus::Unsaved(_) | PromptEditorStatus::Info(_) => (None, palette.secondary),
        };
        let icon = symbol.and_then(|name| symbol_bitmap(name, caption, color, window.scale_factor(), cx).map(|bitmap| (name, bitmap)));
        let indent = icon.as_ref().map_or(0.0, |(_, bitmap)| bitmap.frame.0 + LABEL_SPACING);
        let text: WrappedText = wrap(status.text(), caption, width - indent, None, false, window);
        let height = text.height;
        let mut element = div().relative().w(px(width)).h(px(height));
        if let Some((name, bitmap)) = icon {
            // On the first baseline of the text (10 below its top).
            let top = caption.first_baseline() + bitmap.baseline_from_bottom - bitmap.frame.1;
            element = element.child(div().absolute().left(px(0.0)).top(px(top)).child(sf_symbol(name, caption, color)));
        }
        element = element.child(div().absolute().left(px(indent)).top(px(0.0)).child(text.element(to_hsla(color))));
        (element.into_any_element(), height)
    }
}

/// `.font(.system(size: 12.5, design: .monospaced))`.
fn editor_font() -> SystemFont {
    SystemFont::new(12.5, Weight::Regular, Design::Monospaced)
}

fn path_font() -> SystemFont {
    SystemFont::new(11.0, Weight::Regular, Design::Monospaced)
}

/// `UntypeKbd`'s font.
fn kbd_font() -> SystemFont {
    SystemFont::new(11.0, Weight::Semibold, Design::Monospaced)
}

impl Render for UntypePromptSettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The place the Settings window gives this pane: beside the sidebar, under the header.
        let viewport = window.viewport_size();
        let width = f32::from(viewport.width) - super::view::SIDEBAR_WIDTH - 1.0;
        let height = f32::from(viewport.height) - 53.0;
        let list = self.file_list(height, window, cx);
        let editor = self.editor_pane((width - LIST_WIDTH - 1.0, height), window, cx);
        let divider = super::view::divider_color(Appearance::of(window));
        div()
            .relative()
            .size_full()
            .child(list)
            .child(editor)
            .child(div().absolute().left(px(LIST_WIDTH)).top(px(0.0)).w(px(1.0)).h(px(height)).bg(divider))
    }
}
