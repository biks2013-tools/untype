//! Port of Sources/UntypeMac/PushToActPanel.swift
//!
//! The Push-to-Act pop-up without its window: the state, the keys, the place
//! on the screen and the life of the panel.
// PORT-NOTE: what the GPUI crate draws from this file:
// - `PushToActKeyPanel` (140-152), the non-activating key panel (level
//   modalPanel, all Spaces, no title bar): [`PushToActPanel`], made by
//   [`PushToActPanelSystem::make_panel`];
// - `PushToActView` (211-348), from [`PushToActPanelState`]: `character_line`,
//   `model_pills`, `operator_pills`, `translation_pills`, `footer_line`,
//   [`PushToActView::label`], [`PushToActView::WIDTH`];
// - `FlowRow` (352-391): [`FlowRow`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use untype_core::resolved_config::TranslationPolicy;
use untype_core::swift_compat;

use crate::observable::{ObserverToken, Observers};
use crate::selection_hotkey::{PushToActChoice, PushToActModel};
use crate::untype_overlay_controller::{ScreenInfo, screen_under_mouse};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The pop-up's window, `PushToActKeyPanel` (140-152): it can become key and
/// never main, and gives every key press to
/// [`PushToActPanelRequest::on_key_down`] first.
pub trait PushToActPanel: Send + Sync {
    fn is_visible(&self) -> bool;
    /// `hosting.fittingSize` (70): the size the view needs.
    fn fitting_size(&self) -> CGSize;
    /// `setFrame(_:display: true)`.
    fn set_frame(&self, frame: CGRect);
    /// `makeKeyAndOrderFront(nil)`.
    fn make_key_and_order_front(&self);
    /// `orderOut(nil)`.
    fn order_out(&self);
    fn close(&self);
}

/// What a new panel is made from (51-69, 83-91).
#[derive(Clone)]
pub struct PushToActPanelRequest {
    pub state: Arc<PushToActPanelState>,
    pub content_size: CGSize,
    /// True: the key was handled and goes no further.
    pub on_key_down: Arc<dyn Fn(&KeyPress) -> bool + Send + Sync>,
    /// `NSWindow.didResignKeyNotification` of this panel.
    pub on_resign_key: Arc<dyn Fn() + Send + Sync>,
}

/// The AppKit calls of the controller.
pub trait PushToActPanelSystem: Send + Sync {
    fn make_panel(&self, request: PushToActPanelRequest) -> Arc<dyn PushToActPanel>;
    /// `NSEvent.mouseLocation`.
    fn mouse_location(&self) -> CGPoint;
    /// `NSScreen.screens`.
    fn screens(&self) -> Vec<ScreenInfo>;
    /// `NSScreen.main`.
    fn main_screen(&self) -> Option<ScreenInfo>;
    /// `NSSound.beep()`.
    fn beep(&self);
}

pub type OnRun = Box<dyn FnOnce(PushToActChoice) + Send>;
pub type OnCancel = Box<dyn FnOnce() + Send>;

/// The arguments of Swift's `show(…)`.
pub struct PushToActPanelContent {
    pub choice: PushToActChoice,
    pub selected_text: String,
    pub whole_field_name: Option<String>,
    pub primary_model: String,
    pub alternative_model: Option<String>,
    pub alternative2_model: Option<String>,
}

struct Open {
    panel: Arc<dyn PushToActPanel>,
    state: Arc<PushToActPanelState>,
    /// False once closed: the keys and the notification are not heard anymore.
    listening: Arc<AtomicBool>,
    on_run: OnRun,
    on_cancel: OnCancel,
}

/// The Push-to-Act pop-up: shows the selected text and lets the user pick
/// the model (primary / Alternative), the operators and the translation
/// direction. It opens with the choices of the last Push-to-Act run, which
/// are remembered again on Run (Push-to-Act's own, separate from the
/// push-to-talk operators). Enter runs, Esc cancels without saving.
///
/// The panel is non-activating but can become key, so it takes the keyboard
/// while the app holding the selection stays frontmost (the result is then
/// delivered back into it, and a push-to-talk press still targets it).
///
/// Main thread (`@MainActor`).
pub struct PushToActPanelController {
    this: Weak<Self>,
    system: Arc<dyn PushToActPanelSystem>,
    open: Mutex<Option<Open>>,
}

impl PushToActPanelController {
    pub fn new(system: Arc<dyn PushToActPanelSystem>) -> Arc<Self> {
        Arc::new_cyclic(|this| Self { this: this.clone(), system, open: Mutex::new(None) })
    }

    pub fn is_visible(&self) -> bool {
        let panel = lock(&self.open).as_ref().map(|open| open.panel.clone());
        panel.is_some_and(|panel| panel.is_visible())
    }

    pub fn show(&self, content: PushToActPanelContent, on_run: OnRun, on_cancel: OnCancel) {
        self.close();
        let state = PushToActPanelState::new(content, self.system.clone());
        let me = self.this.clone();
        state.set_run(Arc::new(move || {
            if let Some(this) = me.upgrade() {
                this.run();
            }
        }));
        let me = self.this.clone();
        state.set_cancel(Arc::new(move || {
            if let Some(this) = me.upgrade() {
                this.cancel();
            }
        }));

        let listening = Arc::new(AtomicBool::new(true));
        let (keys_on, keys_state) = (listening.clone(), Arc::downgrade(&state));
        let (resign_on, me) = (listening.clone(), self.this.clone());
        let panel = self.system.make_panel(PushToActPanelRequest {
            state: state.clone(),
            content_size: CGSize::new(PushToActView::WIDTH, 300.0),
            on_key_down: Arc::new(move |event| {
                keys_on.load(Ordering::SeqCst) && keys_state.upgrade().is_some_and(|state| state.handle_key(event))
            }),
            on_resign_key: Arc::new(move || {
                if resign_on.load(Ordering::SeqCst)
                    && let Some(this) = me.upgrade()
                {
                    this.cancel();
                }
            }),
        });
        let size = panel.fitting_size();
        let screen =
            screen_under_mouse(self.system.mouse_location(), &self.system.screens(), || self.system.main_screen());
        if let Some(screen) = screen {
            panel.set_frame(Self::panel_frame(size, screen.visible_frame));
        }
        *lock(&self.open) = Some(Open { panel: panel.clone(), state, listening, on_run, on_cancel });
        panel.make_key_and_order_front();
    }

    /// Where the pop-up goes (72-79): centred, a little above the middle.
    pub fn panel_frame(size: CGSize, visible_frame: CGRect) -> CGRect {
        let mid_x = visible_frame.origin.x + visible_frame.size.width / 2.0;
        let mid_y = visible_frame.origin.y + visible_frame.size.height / 2.0;
        CGRect::new(
            CGPoint::new(mid_x - size.width / 2.0, mid_y - size.height / 2.0 + visible_frame.size.height * 0.12),
            size,
        )
    }

    /// Closes the pop-up without running (Esc, a click elsewhere, or a
    /// push-to-talk press).
    pub fn cancel(&self) {
        if let Some(open) = self.close() {
            (open.on_cancel)();
        }
    }

    fn run(&self) {
        let choice = lock(&self.open).as_ref().map(|open| open.state.choice()).filter(PushToActChoice::can_run);
        let Some(choice) = choice else {
            self.system.beep();
            return;
        };
        if let Some(open) = self.close() {
            (open.on_run)(choice);
        }
    }

    fn close(&self) -> Option<Open> {
        let open = lock(&self.open).take()?;
        open.listening.store(false, Ordering::SeqCst);
        open.panel.order_out();
        open.panel.close();
        Some(open)
    }
}

/// The parts of an `NSEvent` key press the pop-up reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyPress {
    pub key_code: u16,
    pub command: bool,
    pub control: bool,
    pub option: bool,
    /// `charactersIgnoringModifiers`.
    pub characters_ignoring_modifiers: Option<String>,
}

type Action = Arc<dyn Fn() + Send + Sync>;

/// Swift `PushToActPanelState` (155-209).
pub struct PushToActPanelState {
    choice: Mutex<PushToActChoice>,
    pub selected_text: String,
    /// Nothing was selected: what the text is instead ("whole field",
    /// "terminal prompt").
    pub whole_field_name: Option<String>,
    pub primary_model: String,
    pub alternative_model: Option<String>,
    pub alternative2_model: Option<String>,
    actions: Mutex<(Action, Action)>,
    system: Arc<dyn PushToActPanelSystem>,
    observers: Observers,
}

impl PushToActPanelState {
    pub fn new(content: PushToActPanelContent, system: Arc<dyn PushToActPanelSystem>) -> Arc<Self> {
        Arc::new(Self {
            choice: Mutex::new(content.choice),
            selected_text: content.selected_text,
            whole_field_name: content.whole_field_name,
            primary_model: content.primary_model,
            alternative_model: content.alternative_model,
            alternative2_model: content.alternative2_model,
            actions: Mutex::new((Arc::new(|| {}), Arc::new(|| {}))),
            system,
            observers: Observers::new(),
        })
    }

    pub fn choice(&self) -> PushToActChoice {
        lock(&self.choice).clone()
    }

    /// Changes `choice` (`@Published`) and tells the view.
    pub fn change<T>(&self, change: impl FnOnce(&mut PushToActChoice) -> T) -> T {
        let result = change(&mut lock(&self.choice));
        self.observers.changed();
        result
    }

    pub fn observe(&self, callback: Arc<dyn Fn() + Send + Sync>) -> ObserverToken {
        self.observers.observe(callback)
    }

    pub fn set_run(&self, run: Arc<dyn Fn() + Send + Sync>) {
        lock(&self.actions).0 = run;
    }

    pub fn set_cancel(&self, cancel: Arc<dyn Fn() + Send + Sync>) {
        lock(&self.actions).1 = cancel;
    }

    /// The Run button.
    pub fn run(&self) {
        let run = lock(&self.actions).0.clone();
        run();
    }

    /// The Cancel button.
    pub fn cancel(&self) {
        let cancel = lock(&self.actions).1.clone();
        cancel();
    }

    /// Enter / keypad Enter run, Esc cancels, r t a f c toggle, l switches
    /// the model, 1 2 3 pick (and turn on Translate) the translation direction. true: the key was handled.
    pub fn handle_key(&self, event: &KeyPress) -> bool {
        match event.key_code {
            36 | 76 => {
                self.run();
                return true;
            }
            53 => {
                self.cancel();
                return true;
            }
            _ => {}
        }
        if event.command || event.control || event.option {
            return false;
        }
        let characters = swift_compat::lowercased(event.characters_ignoring_modifiers.as_deref().unwrap_or_default());
        let Some(key) = swift_compat::first(&characters) else {
            return false;
        };
        if let Some(policy) = whole_number_to_three(key).and_then(|digit| TranslationPolicy::ALL_CASES.get(digit - 1)) {
            self.change(|choice| choice.select_translation(*policy));
            return true;
        }
        if !self.change(|choice| choice.toggle(key)) {
            self.system.beep();
        }
        true
    }
}

/// `Character.wholeNumberValue`, as far as it is 1, 2 or 3 (the number of
/// translation directions).
///
/// PORT-NOTE: the property is true for the numbers of every script and for
/// numbers in circles and brackets, so the characters are listed as Swift
/// gives them (macOS 27).
#[doc(hidden)]
pub fn whole_number_to_three(character: &str) -> Option<usize> {
    let mut scalars = character.chars();
    let scalar = scalars.next().filter(|_| scalars.next().is_none())?;
    WHOLE_NUMBERS.iter().position(|characters| characters.contains(scalar)).map(|index| index + 1)
}

const WHOLE_NUMBERS: [&str; 3] = [
    "1¹١۱߁१১੧૧୧௧౧౹౼೧൧෧๑໑༡၁႑፩១៱᠑᥇᧑᧚᪁᪑᭑᮱᱁᱑₁⅟Ⅰⅰ①⑴⒈⓵❶➀➊〡㆒㈠㊀一壱壹幺弌꘡ꛦ꣑꤁꧑꧱꩑꯱１𐄇𐅂𐅘𐅙𐅚𐋡𐌠𐏑𐒡𐡘𐡹𐢧𐣻𐤖𐧀𐩀𐩽𐪝𐫫𐭘𐭸𐮩𐳺𐴱𐵁𐹠𐼝𐽑𐿅𑁒𑁧𑃱𑄷𑇑𑇡𑋱𑑑𑓑𑙑𑛁𑛑𑛛𑜱𑣡𑥑𑯱𑱑𑱚𑵑𑶡𑷡𑽑𒀸𒀹𒁹𒌋𒐕𒐞𒐬𒐴𒑏𒑘𖄱𖩡𖫁𖭑𖵱𖺁𖺔𖿴𜳱𝋁𝋡𝍠𝍲𝍷𝟏𝟙𝟣𝟭𝟷𞅁𞋱𞓱𞗲𞣇𞥑𞱱𞲣𞲱𞴁🄂🯱𠤪",
    "2²٢۲߂२২੨૨୨௨౨౺౽೨൨෨๒໒༢၂႒፪២៲᠒᥈᧒᪂᪒᭒᮲᱂᱒₂Ⅱⅱ②⑵⒉⓶❷➁➋〢㆓㈡㊁㒃两二俩倆兩弍弐貮貳贰꘢ꛧ꣒꤂꧒꧲꩒꯲兩２𐄈𐅛𐅜𐅝𐅞𐋢𐏒𐒢𐡙𐡺𐢨𐤚𐧁𐩁𐭙𐭹𐮪𐴲𐵂𐹡𐼞𐿆𑁓𑁨𑃲𑄸𑇒𑇢𑋲𑑒𑓒𑙒𑛂𑛒𑛜𑜲𑣢𑥒𑯲𑱒𑱛𑵒𑶢𑷢𑽒𒈫𒎙𒐀𒐖𒐟𒐣𒐭𒐵𒑊𒑐𒑖𒑙𖄲𖩢𖫂𖭒𖵲𖺂𖺕𖿶𜳲𝋂𝋢𝍡𝍳𝟐𝟚𝟤𝟮𝟸𞅂𞋲𞓲𞗳𞣈𞥒𞱲𞲤𞲲𞴂𞴯🄃🯲𢎐",
    "3³٣۳߃३৩੩૩୩௩౩౻౾೩൩෩๓໓༣၃႓፫៣៳᠓᥉᧓᪃᪓᭓᮳᱃᱓₃Ⅲⅲ③⑶⒊⓷❸➂➌〣㆔㈢㊂三仨叁参參叄弎꘣ꛨ꣓꤃꧓꧳꩓꯳參３𐄉𐋣𐒣𐡚𐡻𐢩𐤛𐧂𐩂𐭚𐭺𐮫𐴳𐵃𐹢𐼟𐿇𑁔𑁩𑃳𑄹𑇓𑇣𑋳𑑓𑓓𑙓𑛃𑛓𑛝𑜳𑣣𑥓𑯳𑱓𑱜𑵓𑶣𑷣𑽓𒌍𒐁𒐈𒐗𒐠𒐤𒐥𒐮𒐯𒐶𒐷𒐺𒐻𒑋𒑑𒑗𖄳𖩣𖫃𖭓𖵳𖺃𖺖𜳳𝋃𝋣𝍢𝍴𝟑𝟛𝟥𝟯𝟹𞅃𞋳𞓳𞗴𞣉𞥓𞱳𞲥𞴃𞴰🄄🯳𠫽𠬙𢦘𣬛",
];

// ---- view logic of PushToActPanel.swift ----

/// One pill of a section (321-347): its title, its key and whether it is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushToActPill<T> {
    pub title: String,
    pub key: Option<String>,
    pub is_on: bool,
    /// What a click changes; see `press_…`.
    pub value: T,
}

/// The operators of the pop-up, in their order (262-267).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushToActOperator {
    Refine,
    Translate,
    Ask,
    Followup,
    Screenshot,
    Clipboard,
}

/// The rules of Swift's `PushToActView` (211-348).
pub enum PushToActView {}

impl PushToActView {
    pub const WIDTH: CGFloat = 440.0;

    /// Swift `label(_:)` (302-308).
    pub const fn label(policy: TranslationPolicy) -> &'static str {
        match policy {
            TranslationPolicy::Opposite => "Greek ↔ English",
            TranslationPolicy::ToEnglish => "→ English",
            TranslationPolicy::ToGreek => "→ Greek",
        }
    }
}

impl PushToActPanelState {
    /// The line next to the title (222-223).
    pub fn character_line(&self) -> String {
        let count = swift_compat::count(&self.selected_text);
        match &self.whole_field_name {
            Some(name) => format!("Nothing selected · {name}, {count} characters"),
            None => format!("{count} characters selected"),
        }
    }

    /// The Model section (240-253).
    pub fn model_pills(&self) -> Vec<PushToActPill<PushToActModel>> {
        let current = self.choice().model();
        let pill = |title: String, value| PushToActPill { title, key: None, is_on: current == value, value };
        let mut pills = vec![pill(format!("Primary · {}", self.primary_model), PushToActModel::Primary)];
        if let Some(model) = &self.alternative_model {
            pills.push(pill(format!("Alternative · {model}"), PushToActModel::Alternative));
        }
        if let Some(model) = &self.alternative2_model {
            pills.push(pill(format!("Alternative 2 · {model}"), PushToActModel::Alternative2));
        }
        pills
    }

    /// The note of the Model section when there is only one (254-258).
    pub fn no_alternative_note(&self) -> Option<&'static str> {
        (self.alternative_model.is_none() && self.alternative2_model.is_none()).then_some("No Alternative LLM configured")
    }

    /// The Operators section (261-268).
    pub fn operator_pills(&self) -> Vec<PushToActPill<PushToActOperator>> {
        let choice = self.choice();
        [
            ("Refine", "R", choice.refine, PushToActOperator::Refine),
            ("Translate", "T", choice.translate, PushToActOperator::Translate),
            ("Ask", "A", choice.ask, PushToActOperator::Ask),
            ("Follow-up", "F", choice.followup, PushToActOperator::Followup),
            ("Screenshot", "W", choice.screenshot, PushToActOperator::Screenshot),
            ("Clipboard", "C", choice.clipboard, PushToActOperator::Clipboard),
        ]
        .into_iter()
        .map(|(title, key, is_on, value)| PushToActPill {
            title: title.to_string(),
            key: Some(key.to_string()),
            is_on,
            value,
        })
        .collect()
    }

    /// The Translation section (270-276).
    pub fn translation_pills(&self) -> Vec<PushToActPill<TranslationPolicy>> {
        let choice = self.choice();
        TranslationPolicy::ALL_CASES
            .into_iter()
            .enumerate()
            .map(|(index, policy)| PushToActPill {
                title: PushToActView::label(policy).to_string(),
                key: Some((index + 1).to_string()),
                is_on: choice.translate && choice.translation_policy == policy,
                value: policy,
            })
            .collect()
    }

    pub fn press_model(&self, model: PushToActModel) {
        self.change(|choice| choice.select(model));
    }

    pub fn press_operator(&self, operator: PushToActOperator) {
        self.change(|choice| {
            let flag = match operator {
                PushToActOperator::Refine => &mut choice.refine,
                PushToActOperator::Translate => &mut choice.translate,
                PushToActOperator::Ask => &mut choice.ask,
                PushToActOperator::Followup => &mut choice.followup,
                PushToActOperator::Screenshot => &mut choice.screenshot,
                PushToActOperator::Clipboard => &mut choice.clipboard,
            };
            *flag = !*flag;
        });
    }

    pub fn press_translation(&self, policy: TranslationPolicy) {
        self.change(|choice| choice.select_translation(policy));
    }

    /// The line at the bottom (281); drawn as a warning when nothing can run.
    pub fn footer_line(&self) -> &'static str {
        if self.choice().can_run() {
            "L model · letters toggle · 1–3 translate to · Esc cancel"
        } else {
            "Turn on Refine, Translate or Ask"
        }
    }
}

/// Lays its children out left to right, wrapping to a new line when the
/// width runs out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlowRow {
    pub spacing: CGFloat,
}

impl FlowRow {
    /// Swift `sizeThatFits` (355-373). `width`: the proposed one.
    pub fn size_that_fits(&self, width: Option<CGFloat>, children: &[CGSize]) -> CGSize {
        let limit = width.unwrap_or(CGFloat::INFINITY);
        let (mut x, mut y, mut row_height, mut max_x): (CGFloat, CGFloat, CGFloat, CGFloat) = (0.0, 0.0, 0.0, 0.0);
        for size in children {
            if x > 0.0 && x + size.width > limit {
                x = 0.0;
                y += row_height + self.spacing;
                row_height = 0.0;
            }
            x += size.width + self.spacing;
            max_x = max_x.max(x - self.spacing);
            row_height = row_height.max(size.height);
        }
        CGSize::new(width.unwrap_or(max_x), y + row_height)
    }

    /// Swift `placeSubviews` (375-390): the top-left corner of every child.
    pub fn places(&self, bounds: CGRect, children: &[CGSize]) -> Vec<CGPoint> {
        let min_x = bounds.origin.x;
        let max_x = bounds.origin.x + bounds.size.width;
        let (mut x, mut y, mut row_height): (CGFloat, CGFloat, CGFloat) = (min_x, bounds.origin.y, 0.0);
        let mut places = Vec::with_capacity(children.len());
        for size in children {
            if x > min_x && x + size.width > max_x {
                x = min_x;
                y += row_height + self.spacing;
                row_height = 0.0;
            }
            places.push(CGPoint::new(x, y));
            x += size.width + self.spacing;
            row_height = row_height.max(size.height);
        }
        places
    }
}
