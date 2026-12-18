//! Text-mode UI toolkit: a character-cell screen buffer in the classic 16-colour
//! palette, a terminal back end (and an off-screen one that saves PNG pictures),
//! pull-down menus and modal dialog boxes.

pub mod dialog;
#[cfg(target_os = "linux")]
mod eink;
pub mod menu;
pub mod png;
pub mod screen;
pub mod term;
pub mod theme;

pub use dialog::{alert, ask_yes_no, confirm, message_box, prompt, wrap, Dialog, DlgAction, DlgEvent, CANCEL, OK};
pub use menu::{draw_bar, menu_at, run_menu, Menu, MenuItem};
pub use screen::{hot_char, hot_len, strip_hot, Cell, Rect, Screen, Style, BOLD, ITALIC, PALETTE, STRIKE, UNDER};
pub use term::{install_panic_hook, Event, Key, KeyEvent, MouseEvent, MouseKind, Ui};
pub use theme::Theme;
