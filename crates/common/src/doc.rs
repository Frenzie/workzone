//! What every document type (word processor, spreadsheet, database) provides to the shell,
//! plus drawing helpers they share.

use std::path::{Path, PathBuf};
use tui::{KeyEvent, Menu, MenuItem, MouseEvent, Rect, Ui};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DocKind {
    Word,
    Sheet,
    Data,
}

impl DocKind {
    pub fn ext(self) -> &'static str {
        match self {
            DocKind::Word => "WPS",
            DocKind::Sheet => "WKS",
            DocKind::Data => "WDB",
        }
    }
    pub fn base(self) -> &'static str {
        match self {
            DocKind::Word => "WORD",
            DocKind::Sheet => "SHEET",
            DocKind::Data => "DATA",
        }
    }
}

// ---- command numbers handled by the shell (documents put these in their menus as-is) ----
pub const CMD_SETTINGS: u32 = 10;
pub const CMD_CALCULATOR: u32 = 11;
pub const CMD_ALARM: u32 = 12;
pub const CMD_DIAL: u32 = 13;
/// Document commands start here; anything below is the shell's.
pub const CMD_DOC_BASE: u32 = 1000;

/// The four entries every Options menu starts with.
pub fn common_options() -> Vec<MenuItem> {
    vec![
        MenuItem::new("~Workshop Settings...", CMD_SETTINGS, "Sets units, screen colors, and other settings."),
        MenuItem::new("~Calculator...", CMD_CALCULATOR, "Shows calculator."),
        MenuItem::new("~Alarm Clock...", CMD_ALARM, "Shows alarm clock."),
        MenuItem::new("~Dial This Number", CMD_DIAL, "Dials the selected phone number (needs a modem)").enabled(false),
    ]
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Units {
    Inches,
    Centimeters,
    Pitch10,
    Pitch12,
    Points,
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub units: Units,
    pub colour: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { units: Units::Inches, colour: true }
    }
}

impl Settings {
    /// Format a length held in inches in the chosen unit, e.g. `1.3"` or `3.3cm`.
    pub fn show_len(&self, inches: f64) -> String {
        fn trim(v: f64) -> String {
            let s = format!("{:.2}", v);
            let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
            if s.is_empty() { "0".into() } else { s }
        }
        match self.units {
            Units::Inches => format!("{}\"", trim(inches)),
            Units::Centimeters => format!("{}cm", trim(inches * 2.54)),
            Units::Pitch10 => format!("{}p10", trim(inches * 10.0)),
            Units::Pitch12 => format!("{}p12", trim(inches * 12.0)),
            Units::Points => format!("{}pt", trim(inches * 72.0)),
        }
    }
    /// Parse a length typed by the user (a bare number uses the chosen unit). Returns inches.
    pub fn parse_len(&self, s: &str) -> Option<f64> {
        let s = s.trim().to_ascii_lowercase();
        let (num, unit) = if let Some(n) = s.strip_suffix('"') {
            (n, Units::Inches)
        } else if let Some(n) = s.strip_suffix("in") {
            (n, Units::Inches)
        } else if let Some(n) = s.strip_suffix("cm") {
            (n, Units::Centimeters)
        } else if let Some(n) = s.strip_suffix("p10") {
            (n, Units::Pitch10)
        } else if let Some(n) = s.strip_suffix("p12") {
            (n, Units::Pitch12)
        } else if let Some(n) = s.strip_suffix("pt") {
            (n, Units::Points)
        } else {
            (s.as_str(), self.units)
        };
        let v: f64 = num.trim().parse().ok()?;
        if v < 0.0 {
            return None;
        }
        Some(match unit {
            Units::Inches => v,
            Units::Centimeters => v / 2.54,
            Units::Pitch10 => v / 10.0,
            Units::Pitch12 => v / 12.0,
            Units::Points => v / 72.0,
        })
    }
}

/// Shared services the shell hands to a document while it handles input.
pub struct Ctx<'a> {
    pub settings: &'a mut Settings,
    /// Plain-text clipboard shared between all open documents.
    pub clipboard: &'a mut String,
}

pub trait Doc {
    fn kind(&self) -> DocKind;
    fn path(&self) -> Option<PathBuf>;
    fn set_path(&mut self, p: PathBuf);
    /// File name shown in the window title, e.g. `WORD1.WPS`.
    fn title(&self) -> String;
    fn set_title(&mut self, t: String);
    fn dirty(&self) -> bool;
    /// The tool's own menus in order, WITHOUT File, Window and Help (the shell adds those).
    fn menus(&self) -> Vec<Menu>;
    /// Draw the document window, frame included (use `draw_frame`), and set
    /// `ui.screen.cursor` when `active`. For the word processor `area` is the window
    /// itself; for tools with an entry line the window starts one row below `area.y`
    /// (that first row is theirs to ignore: the shell clips it away and asks for the
    /// entry line separately through `draw_entry`).
    fn draw(&mut self, ui: &mut Ui, area: Rect, active: bool);
    /// True if the tool has an entry line (spreadsheet, database).
    fn has_entry(&self) -> bool {
        false
    }
    /// Draw the entry line of the active document into the one-row `bar`.
    fn draw_entry(&mut self, _ui: &mut Ui, _bar: Rect) {}
    /// Left part of the status line (position, mode indicators).
    fn status(&self) -> String;
    /// Message line text; empty for the default hint.
    fn message(&self) -> String;
    /// Returns true if the key was used.
    fn on_key(&mut self, ui: &mut Ui, key: KeyEvent, ctx: &mut Ctx) -> bool;
    fn on_mouse(&mut self, ui: &mut Ui, m: MouseEvent, area: Rect, ctx: &mut Ctx);
    /// A menu command with a number >= CMD_DOC_BASE.
    fn command(&mut self, ui: &mut Ui, cmd: u32, ctx: &mut Ctx);
    /// Write the document to `path` in its native format and clear the dirty flag.
    fn save(&mut self, path: &Path) -> Result<(), String>;
}

/// Draw a document window in the original's style: a title bar across the top row
/// (close box at the left, title centred, size arrow at the right), a thin left edge,
/// and room for scroll bars on the right column and bottom row.
/// Returns the inside rectangle (everything but those four edges).
pub fn draw_frame(ui: &mut Ui, r: Rect, title: &str, active: bool) -> Rect {
    let t = ui.theme.clone();
    let edge = if active { t.win_frame } else { t.win_frame_inactive };
    let bar = if active { t.win_title } else { t.win_title_inactive };
    ui.screen.fill(r, ' ', t.text);
    if r.w < 4 || r.h < 3 {
        return r.inset(1);
    }
    // title bar
    let line = if t.win_double { '═' } else { '─' };
    ui.screen.hline(r.x, r.y, r.w, line, bar);
    ui.screen.put(r.x, r.y, '■', bar);
    ui.screen.put(r.right() - 1, r.y, '↕', bar);
    let label = format!(" {} ", title);
    let n = label.chars().count() as i32;
    if n < r.w - 4 {
        ui.screen.print(r.x + (r.w - n) / 2, r.y, &label, bar);
    }
    // left edge, right column, bottom row
    ui.screen.vline(r.x, r.y + 1, r.h - 2, '│', edge);
    ui.screen.vline(r.right() - 1, r.y + 1, r.h - 2, ' ', edge);
    ui.screen.hline(r.x, r.bottom() - 1, r.w, ' ', edge);
    ui.screen.put(r.x, r.bottom() - 1, '└', edge);
    ui.screen.put(r.right() - 1, r.bottom() - 1, if t.win_double { '╝' } else { '┘' }, edge);
    r.inset(1)
}

/// Vertical scroll bar on column `x`, rows `y..y+h`. `pos` of `total` positions the thumb.
pub fn draw_vscroll(ui: &mut Ui, x: i32, y: i32, h: i32, pos: usize, total: usize) {
    let st = ui.theme.scrollbar;
    let thumb = ui.theme.scroll_thumb;
    if h < 3 {
        return;
    }
    ui.screen.put(x, y, '↑', st);
    ui.screen.put(x, y + h - 1, '↓', st);
    let track = h - 2;
    let p = if total <= 1 { 0 } else { ((pos.min(total - 1)) as i64 * (track as i64 - 1) / (total as i64 - 1)) as i32 };
    for i in 0..track {
        if i == p {
            ui.screen.put(x, y + 1 + i, ' ', thumb);
        } else {
            ui.screen.put(x, y + 1 + i, '░', st);
        }
    }
}

/// Horizontal scroll bar on row `y`, columns `x..x+w`.
pub fn draw_hscroll(ui: &mut Ui, x: i32, y: i32, w: i32, pos: usize, total: usize) {
    let st = ui.theme.scrollbar;
    let thumb = ui.theme.scroll_thumb;
    if w < 3 {
        return;
    }
    ui.screen.put(x, y, '←', st);
    ui.screen.put(x + w - 1, y, '→', st);
    let track = w - 2;
    let p = if total <= 1 { 0 } else { ((pos.min(total - 1)) as i64 * (track as i64 - 1) / (total as i64 - 1)) as i32 };
    for i in 0..track {
        if i == p {
            ui.screen.put(x + 1 + i, y, ' ', thumb);
        } else {
            ui.screen.put(x + 1 + i, y, '░', st);
        }
    }
}

/// Colour styled text the way the original screen did: bold bright white,
/// underline yellow, italic light blue, any combination pink. The real
/// terminal attributes are set as well. `plain` is the style of unstyled
/// text at that spot (normal or selected).
pub fn styled(plain: tui::Style, normal: tui::Style, bold: bool, underline: bool, italic: bool) -> tui::Style {
    let n = bold as u8 + underline as u8 + italic as u8;
    if n == 0 {
        return plain;
    }
    let mut st = plain;
    if plain == normal {
        st.fg = if n > 1 {
            13
        } else if bold {
            15
        } else if underline {
            14
        } else {
            9
        };
    } else if plain.bg == 7 {
        st.fg = 13;
    }
    if bold {
        st = st.with(tui::BOLD);
    }
    if underline {
        st = st.with(tui::UNDER);
    }
    if italic {
        st = st.with(tui::ITALIC);
    }
    st
}
