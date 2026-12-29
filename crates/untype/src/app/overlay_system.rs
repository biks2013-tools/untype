//! Port of the panel of Sources/UntypeMac/NativeUntypeUILauncher.swift — `UntypeOverlayController.createPanel`
//! (4970–4998) and `UntypeOverlayHostingView` (5157–5197): the overlay's window, and the overlay as
//! `UntypeUIModel` sees it.
//!
//! When the overlay shows, where it is and what is under the mouse is decided by the ported
//! `UntypeOverlayController`; here are only the AppKit calls it asks for.

use std::rc::Rc;
use std::sync::{Arc, Weak};

use dispatch2::MainThreadBound;
use gpui_kit::{AppContext as _, Bounds, point, px, size};
use jiff::Timestamp;
use objc2::Message;
use objc2::rc::Retained;
use objc2_app_kit::{NSEventType, NSPanel, NSWindow, NSWindowAnimationBehavior};
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use untype_core::protocol_state_machine::OperatorKey;
use untype_mac::untype_overlay_controller::{
    OverlayNotice, OverlayPanel, OverlaySystem, ScreenInfo, UntypeOverlayController, UntypeOverlayModel, UntypeOverlayMouse,
};
use untype_mac::untype_overlay_layout::UntypeWaveformBuffer;
use untype_mac::untype_ui_model::UntypeUIModel;
use untype_mac::untype_ui_model::collaborators::{UntypeUINotice, UntypeUIOverlay};
use untype_mac::untype_ui_settings::{UntypeOverlayPosition, UntypeUISettings, UntypeUISettingsPatch};

use super::hosted_window::{HostedWindow, intercept_events, open_view, main_screen, mouse_location, screen_of, screens};
use super::main_thread::main_thread;
use super::overlay_view::UntypeOverlayView;
use crate::shell::panel::{make_overlay_panel, panel_options};

/// The overlay's `NSPanel`.
pub struct GpuiOverlayPanel(MainThreadBound<Rc<HostedWindow>>);

impl GpuiOverlayPanel {
    fn host(&self) -> &Rc<HostedWindow> {
        self.0.get(main_thread())
    }
}

/// The `NSPanel` side of a window GPUI opened as a pop-up (its class is a subclass of `NSPanel`).
pub(super) fn as_panel(window: &NSWindow) -> Option<Retained<NSPanel>> {
    window.retain().downcast::<NSPanel>().ok()
}

impl OverlayPanel for GpuiOverlayPanel {
    fn is_visible(&self) -> bool {
        self.host().is_visible()
    }

    fn alpha_value(&self) -> CGFloat {
        self.host().alpha()
    }

    fn set_alpha_value(&self, alpha: CGFloat) {
        self.host().set_alpha(alpha);
    }

    fn frame(&self) -> CGRect {
        self.host().frame()
    }

    fn set_frame(&self, frame: CGRect) {
        self.host().set_frame(frame);
    }

    fn set_frame_origin(&self, origin: CGPoint) {
        self.host().set_frame_origin(origin);
    }

    fn screen(&self) -> Option<u32> {
        screen_of(self.host().frame(), &screens())
    }

    fn order_front_regardless(&self) {
        self.host().order_front_regardless();
    }

    fn order_out(&self) {
        self.host().order_out();
    }

    fn close(&self) {
        self.host().close();
    }

    fn ignores_mouse_events(&self) -> bool {
        self.host().ignores_mouse()
    }

    fn set_ignores_mouse_events(&self, ignores: bool) {
        self.host().set_ignores_mouse(ignores);
    }
}

/// The AppKit calls of the overlay.
pub struct GpuiOverlaySystem;

impl OverlaySystem for GpuiOverlaySystem {
    fn make_panel(&self, controller: &Arc<UntypeOverlayController>, panel_size: CGSize) -> Arc<dyn OverlayPanel> {
        let content = size(px(panel_size.width as f32), px(panel_size.height as f32));
        let options = panel_options(Bounds::new(point(px(0.0), px(0.0)), content));
        let (shown, moved) = (controller.clone(), Arc::downgrade(controller));
        let host = HostedWindow::open(
            CGRect::new(CGPoint::new(0.0, 0.0), panel_size),
            // Only the operator chips take clicks (see `follow_mouse`). The panel never becomes
            // key, so a click leaves the focus in the app being dictated into.
            true,
            open_view(options, move |_, cx| cx.new(|cx| UntypeOverlayView::new(shown, cx))),
            move |window, _| {
                let ns_window = make_overlay_panel(window, true)?;
                if let Some(panel) = as_panel(&ns_window) {
                    panel.setBecomesKeyOnlyIfNeeded(true);
                }
                ns_window.setAnimationBehavior(NSWindowAnimationBehavior::UtilityWindow);
                follow_drags(&ns_window, moved);
                Some(ns_window)
            },
        );
        Arc::new(GpuiOverlayPanel(MainThreadBound::new(host, main_thread())))
    }

    fn mouse_location(&self) -> CGPoint {
        mouse_location()
    }

    fn screens(&self) -> Vec<ScreenInfo> {
        screens()
    }

    fn main_screen(&self) -> Option<ScreenInfo> {
        main_screen()
    }
}

/// `UntypeOverlayHostingView`: a press on the hover tray outside its controls moves the panel; every
/// other event is GPUI's.
///
/// PORT-NOTE: taken from the window's events, before the view, so that the drag never runs inside
/// a GPUI update. `acceptsFirstMouse` is true for every GPUI view.
fn follow_drags(window: &NSWindow, controller: Weak<UntypeOverlayController>) {
    let mouse = UntypeOverlayMouse::default();
    intercept_events(window, move |event| {
        let controller = controller.upgrade();
        match event.r#type() {
            NSEventType::LeftMouseDown => mouse.mouse_down(controller.as_deref(), event.clickCount() as i64),
            NSEventType::LeftMouseDragged => mouse.mouse_dragged(controller.as_deref()),
            NSEventType::LeftMouseUp => mouse.mouse_up(controller.as_deref()),
            _ => false,
        }
    });
}

/// `UntypeUIModel` as the overlay uses it.
pub struct OverlayModel(pub Weak<UntypeUIModel>);

impl OverlayModel {
    fn with<T>(&self, call: impl FnOnce(&UntypeUIModel) -> T) -> Option<T> {
        self.0.upgrade().map(|model| call(&model))
    }
}

impl UntypeOverlayModel for OverlayModel {
    fn settings(&self) -> UntypeUISettings {
        self.with(UntypeUIModel::settings).unwrap_or_default()
    }

    fn can_reshape_session(&self) -> bool {
        self.with(UntypeUIModel::can_reshape_session).unwrap_or(false)
    }

    fn update(&self, patch: UntypeUISettingsPatch) {
        self.with(|model| model.update(patch));
    }

    fn toggle_operator(&self, key: OperatorKey) {
        self.with(|model| model.toggle_operator(key));
    }

    fn toggle_pinned_operator(&self, letter: &str) {
        self.with(|model| model.toggle_pinned_operator(letter));
    }

    fn set_overlay_position(&self, position: Option<UntypeOverlayPosition>) {
        self.with(|model| model.set_overlay_position(position));
    }

    fn microphone_waveform(&self) -> Option<Arc<UntypeWaveformBuffer>> {
        self.with(|model| model.microphone_waveform().map(|control| control.waveform.clone())).flatten()
    }

    fn meeting_waveforms(&self) -> (Arc<UntypeWaveformBuffer>, Arc<UntypeWaveformBuffer>) {
        self.with(|model| (model.meeting_recorder.mic_waveform(), model.meeting_recorder.call_waveform()))
            .unwrap_or_default()
    }

    fn naming_waveform(&self) -> Arc<UntypeWaveformBuffer> {
        self.with(|model| model.meeting_namer.waveform()).unwrap_or_default()
    }

    fn finish_meeting_naming(&self) {
        self.with(UntypeUIModel::finish_meeting_naming);
    }

    fn cancel_meeting_naming(&self) {
        self.with(UntypeUIModel::cancel_meeting_naming);
    }

    fn record_reminded_meeting(&self) {
        self.with(UntypeUIModel::record_reminded_meeting);
    }

    fn dismiss_reminder(&self) {
        self.with(UntypeUIModel::dismiss_reminder);
    }

    fn toggle_meeting_recording(&self) {
        self.with(UntypeUIModel::toggle_meeting_recording);
    }

    fn attach_clipboard_to_meeting(&self) {
        self.with(UntypeUIModel::attach_clipboard_to_meeting);
    }

    fn show_settings_window(&self) {
        self.with(|model| model.show_settings_window(None));
    }

    fn show_transcription_window(&self) {
        self.with(UntypeUIModel::show_transcription_window);
    }
}

/// The overlay as `UntypeUIModel` uses it: `UntypeOverlayController`, call by call.
pub struct ModelOverlay(pub Arc<UntypeOverlayController>);

impl UntypeUIOverlay for ModelOverlay {
    fn show(&self, phase: &str) {
        self.0.show(phase);
    }

    fn apply_always_visible(&self) {
        self.0.apply_always_visible();
    }

    fn refresh_operators(&self) {
        self.0.refresh_operators();
    }

    fn set_hands_free_hint(&self, hint: Option<&str>) {
        self.0.set_hands_free_hint(hint);
    }

    fn set_meeting(&self, start: Option<Timestamp>) {
        self.0.set_meeting(start);
    }

    fn refresh_theme(&self) {
        self.0.refresh_theme();
    }

    fn show_notice(&self, notice: UntypeUINotice) {
        let UntypeUINotice { text, detail, seconds, action, rename_action, rename_label } = notice;
        self.0.show_notice(OverlayNotice { text, detail, seconds, action, rename_action, rename_label });
    }

    fn show_reminder(&self, id: &str, caption: &str, title: &str, detail: &str) {
        self.0.show_reminder(id, caption, title, detail);
    }

    fn update_reminder_caption(&self, caption: &str) {
        self.0.update_reminder_caption(caption);
    }

    fn show_naming(&self) {
        self.0.show_naming();
    }

    fn set_naming_heard(&self, text: &str) {
        self.0.set_naming_heard(text);
    }

    fn show_naming_working(&self, heard: &str) {
        self.0.show_naming_working(heard);
    }

    fn hide_after_delay(&self) {
        self.0.hide_after_delay();
    }

    fn hide_now(&self) {
        self.0.hide_now();
    }

    fn reset_position(&self) {
        self.0.reset_position();
    }

    fn reminder_meeting_id(&self) -> Option<String> {
        self.0.reminder_meeting_id()
    }

    fn overlay_phase(&self) -> String {
        self.0.phase()
    }
}
