//! The design system of the untype macOS UI, for GPUI.
//!
//! `untype_design_system` is the port of `Sources/UntypeMac/UntypeDesignSystem.swift`. The other
//! modules resolve what SwiftUI takes from the system — semantic colours, the system font, SF Symbols,
//! materials, animation curves — to values that GPUI can draw, measured on
//! macOS (see `docs/design/ui-inventory.md`, "Design system").

pub mod animations;
pub mod appearance;
pub mod bitmap;
pub mod controls;
pub mod grouped_form;
pub mod materials;
pub mod multiline_text;
pub mod rich_text;
mod sf_symbol_table;
pub mod sf_symbols;
pub mod shapes;
pub mod swift_text;
pub mod system_colors;
pub mod system_fonts;
pub mod untype_design_system;

pub use animations::*;
pub use appearance::*;
pub use controls::*;
pub use grouped_form::*;
pub use materials::*;
pub use multiline_text::*;
pub use gpui_lib::appkit::native_view;
pub use rich_text::*;
pub use sf_symbols::*;
pub use shapes::*;
pub use swift_text::*;
pub use system_colors::*;
pub use system_fonts::*;
pub use untype_design_system::*;
