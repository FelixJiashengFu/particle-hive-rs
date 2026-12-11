//! The command palette (Ctrl/⌘ + K) and the keyboard shortcut sheet (F1 or ?), both glass cards
//! over the viewport. The palette finds presets, tools, colour modes and actions by fuzzy match
//! in either language.

mod catalog;
mod catalog_view;
mod help;
mod modal;
mod search;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub use catalog::entries;
#[allow(unused_imports)]
pub use help::{help_rows, show_help};
pub use modal::show_palette;
#[allow(unused_imports)]
pub use search::{
    fuzzy_score, search, trap_modal_focus, ModalFocusState, PaletteEntry, PaletteState,
};
