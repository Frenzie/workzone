//! The shell: desktop, menu bar, document windows, status and message lines,
//! and the commands every tool shares (File, Window, Help, settings, accessories).

use crate::files;
use crate::sheet::SheetDoc;
use common::{Ctx, Doc, DocKind, Settings, Units, CMD_ALARM, CMD_CALCULATOR, CMD_DIAL, CMD_DOC_BASE, CMD_SETTINGS};
use data::DataDoc;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tui::{alert, ask_yes_no, menu_at, run_menu, Dialog, DlgAction, DlgEvent, Event, Key, KeyEvent, Menu, MenuItem, MouseEvent, MouseKind, Rect, Style, Theme, Ui};
use words::WordDoc;

pub const APP_NAME: &str = "Workshop";

const CMD_NEW: u32 = 1;
const CMD_OPEN: u32 = 2;
const CMD_SAVE: u32 = 3;
const CMD_SAVE_AS: u32 = 4;
const CMD_CLOSE: u32 = 5;
const CMD_FILE_MGMT: u32 = 6;
const CMD_RUN: u32 = 7;
const CMD_CONVERT: u32 = 8;
const CMD_EXIT: u32 = 9;
const CMD_WIN_MOVE: u32 = 20;
const CMD_WIN_SIZE: u32 = 21;
const CMD_WIN_MAX: u32 = 22;
const CMD_WIN_ARRANGE: u32 = 23;
const CMD_WIN_SPLIT: u32 = 24;
const CMD_HELP_USING: u32 = 30;
const CMD_HELP_INDEX: u32 = 31;
const CMD_HELP_START: u32 = 32;
const CMD_HELP_KEYS: u32 = 33;
const CMD_HELP_MOUSE: u32 = 34;
const CMD_HELP_TUTORIAL: u32 = 35;
const CMD_WIN_DOC: u32 = 100; // + index

/// The original allows eight open files.
const MAX_DOCS: usize = 8;
/// A new window opens this far right of and below the active one.
const CASCADE: (i32, i32) = (3, 1);
/// The smallest a window can be made.
const MIN_WIN: (i32, i32) = (18, 5);
/// Column of the MOVE / SIZE indicator on the status line.
const TRACK_COL: i32 = 54;

/// Rows between the entry line and the status line: where windows live.
fn desk(ui: &Ui) -> Rect {
    Rect::new(0, 2, ui.screen.w, (ui.screen.h - 4).max(MIN_WIN.1))
}

/// A window can be moved until only its top-left corner is left on the desk.
fn fit_move(d: Rect, r: Rect) -> Rect {
    let x = r.x.min(d.right() - 1).max(d.x);
    let y = r.y.min(d.bottom() - 1).max(d.y);
    Rect::new(x, y, r.w, r.h)
}

/// Keep a window whose top-left corner stays put between the smallest size and the desk's edges.
fn fit_size(d: Rect, r: Rect) -> Rect {
    let w = r.w.min(d.right() - r.x).max(MIN_WIN.0);
    let h = r.h.min(d.bottom() - r.y).max(MIN_WIN.1);
    Rect::new(r.x, r.y, w, h)
}

/// An inactive window: one colour throughout, a plain single-line frame, no scroll bars.
fn draw_inactive(ui: &mut Ui, r: Rect, title: &str) {
    let st = ui.theme.win_frame_inactive;
    ui.screen.recolor(r, st);
    ui.screen.frame(r, st, false);
    let label = format!(" {} ", title);
    let n = label.chars().count() as i32;
    if n < r.w - 4 {
        ui.screen.print(r.x + (r.w - n) / 2, r.y, &label, st);
    }
}

pub enum AnyDoc {
    Word(WordDoc),
    Sheet(SheetDoc),
    Data(DataDoc),
}

impl AnyDoc {
    pub fn doc(&mut self) -> &mut dyn Doc {
        match self {
            AnyDoc::Word(d) => d,
            AnyDoc::Sheet(d) => d,
            AnyDoc::Data(d) => d,
        }
    }
    pub fn doc_ref(&self) -> &dyn Doc {
        match self {
            AnyDoc::Word(d) => d,
            AnyDoc::Sheet(d) => d,
            AnyDoc::Data(d) => d,
        }
    }
}

#[derive(Clone, Debug)]
struct Alarm {
    message: String,
    /// Local date `YYYY-MM-DD` and time `HH:MM`.
    date: String,
    time: String,
    /// 0 once, 1 daily, 2 weekday, 3 weekly, 4 monthly, 5 yearly
    freq: usize,
    last_fired: String,
}

pub struct App {
    docs: Vec<AnyDoc>,
    active: usize,
    settings: Settings,
    clipboard: String,
    dir: PathBuf,
    counters: [u32; 3],
    /// Window rectangle of each document (same index as `docs`).
    wins: Vec<Rect>,
    /// Document indexes from the bottom window to the top one; the top one is active.
    order: Vec<usize>,
    /// While set, only the active window shows, filling the desk.
    maximized: bool,
    /// Outline shown while a window is being moved (false) or sized (true).
    outline: Option<(Rect, bool)>,
    /// Screen size at the last draw, to notice the terminal changing size.
    last_size: (i32, i32),
    quit: bool,
    alarms: Vec<Alarm>,
    alarms_suspended: bool,
    last_alarm_check: Instant,
    /// The start-up box stays until the first command is chosen.
    show_about: bool,
    /// False for pictures and scripted runs: the settings file is left alone.
    persist: bool,
}

fn config_dir() -> PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|_| std::env::var("HOME").map(PathBuf::from).unwrap_or_default().join(".config"));
    base.join("workshop")
}

/// Local date `YYYY-MM-DD`, time `HH:MM` and weekday (1 Monday .. 7 Sunday), from the
/// same clock the spreadsheet's NOW() uses.
fn local_now() -> Option<(String, String, u32)> {
    let now = calc::today_serial();
    let (y, m, d) = calc::serial_to_date(now)?;
    let mins = (((now - now.floor()) * 1440.0) as u32).min(1439);
    let weekday = ((now.floor() as i64 + 5).rem_euclid(7) + 1) as u32;
    Some((format!("{:04}-{:02}-{:02}", y, m, d), format!("{:02}:{:02}", mins / 60, mins % 60), weekday))
}

fn alarm_lines(alarms: &[Alarm]) -> Vec<String> {
    const F: [&str; 6] = ["Only once", "Daily", "Weekday", "Weekly", "Monthly", "Yearly"];
    alarms.iter().map(|a| format!("{} {}  {:<9}  {}", a.date, a.time, F[a.freq.min(5)], a.message)).collect()
}

/// Accepts `M/D/YY`, `M/D/YYYY` or `YYYY-MM-DD`; returns `YYYY-MM-DD`.
fn parse_date(s: &str) -> Option<String> {
    let s = s.trim();
    if let Some((y, rest)) = s.split_once('-') {
        let (m, d) = rest.split_once('-')?;
        let (y, m, d): (u32, u32, u32) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
        if (1..=12).contains(&m) && (1..=31).contains(&d) {
            return Some(format!("{:04}-{:02}-{:02}", y, m, d));
        }
        return None;
    }
    let parts: Vec<&str> = s.split('/').collect();
    if parts.len() != 3 {
        return None;
    }
    let (m, d, mut y): (u32, u32, u32) = (parts[0].parse().ok()?, parts[1].parse().ok()?, parts[2].parse().ok()?);
    if y < 100 {
        y += if y < 80 { 2000 } else { 1900 };
    }
    if (1..=12).contains(&m) && (1..=31).contains(&d) {
        Some(format!("{:04}-{:02}-{:02}", y, m, d))
    } else {
        None
    }
}

/// Accepts `H:MM`, `H:MM AM/PM`, `HH:MM`; returns `HH:MM` (24 hour).
fn parse_time(s: &str) -> Option<String> {
    let u = s.trim().to_ascii_uppercase();
    let (body, pm, am) = if let Some(b) = u.strip_suffix("PM") {
        (b.trim().to_string(), true, false)
    } else if let Some(b) = u.strip_suffix("AM") {
        (b.trim().to_string(), false, true)
    } else {
        (u.clone(), false, false)
    };
    let (h, m) = body.split_once(':').unwrap_or((&body, "0"));
    let (mut h, m): (u32, u32) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    if pm && h < 12 {
        h += 12;
    }
    if am && h == 12 {
        h = 0;
    }
    if h < 24 && m < 60 {
        Some(format!("{:02}:{:02}", h, m))
    } else {
        None
    }
}

impl App {
    pub fn new(persist: bool) -> App {
        let mut app = App {
            docs: Vec::new(),
            active: 0,
            settings: Settings::default(),
            clipboard: String::new(),
            dir: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            counters: [0; 3],
            wins: Vec::new(),
            order: Vec::new(),
            maximized: false,
            outline: None,
            last_size: (0, 0),
            quit: false,
            alarms: Vec::new(),
            alarms_suspended: false,
            last_alarm_check: Instant::now(),
            show_about: true,
            persist,
        };
        if persist {
            app.load_config();
        }
        app
    }

    fn load_config(&mut self) {
        if let Ok(s) = std::fs::read_to_string(config_dir().join("settings")) {
            for line in s.lines() {
                let (k, v) = line.split_once('=').unwrap_or((line, ""));
                match k {
                    "units" => {
                        self.settings.units = match v {
                            "cm" => Units::Centimeters,
                            "p10" => Units::Pitch10,
                            "p12" => Units::Pitch12,
                            "pt" => Units::Points,
                            _ => Units::Inches,
                        }
                    }
                    "colour" => self.settings.colour = v != "0",
                    "suspend" => self.alarms_suspended = v == "1",
                    "alarm" => {
                        let p: Vec<&str> = v.splitn(5, '\t').collect();
                        if p.len() == 5 {
                            self.alarms.push(Alarm { date: p[0].into(), time: p[1].into(), freq: p[2].parse().unwrap_or(0), last_fired: p[3].into(), message: p[4].into() });
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn save_config(&self) {
        if !self.persist {
            return;
        }
        let mut s = String::new();
        s.push_str(&format!(
            "units={}\n",
            match self.settings.units {
                Units::Inches => "in",
                Units::Centimeters => "cm",
                Units::Pitch10 => "p10",
                Units::Pitch12 => "p12",
                Units::Points => "pt",
            }
        ));
        s.push_str(&format!("colour={}\n", self.settings.colour as u8));
        s.push_str(&format!("suspend={}\n", self.alarms_suspended as u8));
        for a in &self.alarms {
            s.push_str(&format!("alarm={}\t{}\t{}\t{}\t{}\n", a.date, a.time, a.freq, a.last_fired, a.message));
        }
        let dir = config_dir();
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("settings"), s);
    }

    pub fn apply_theme(&self, ui: &mut Ui) {
        ui.theme = if self.settings.colour { Theme::colour() } else { Theme::mono() };
    }

    // ------------------------------------------------------------------ menus

    fn file_menu(&self) -> Menu {
        let has = !self.docs.is_empty();
        Menu::new(
            "~File",
            vec![
                MenuItem::new("Create ~New File...", CMD_NEW, "Creates new file."),
                MenuItem::new("~Open Existing File...", CMD_OPEN, "Opens existing file."),
                MenuItem::new("~Save", CMD_SAVE, "Saves active file on disk.").enabled(has),
                MenuItem::new("Save ~As...", CMD_SAVE_AS, "Saves active file with new name or format.").enabled(has),
                MenuItem::new("~Close", CMD_CLOSE, "Closes active file.").enabled(has),
                MenuItem::sep(),
                MenuItem::new("~File Management...", CMD_FILE_MGMT, "Copies, deletes, or renames files; creates or removes directories."),
                MenuItem::new("~Run Other Programs...", CMD_RUN, "Runs programs other than this one."),
                MenuItem::new("Con~vert...", CMD_CONVERT, "Converts files to and from other formats."),
                MenuItem::sep(),
                MenuItem::new(&format!("E~xit {}", APP_NAME), CMD_EXIT, "Closes all files and exits."),
            ],
        )
    }

    fn window_menu(&self) -> Menu {
        let mut items = vec![
            MenuItem::new("~Move", CMD_WIN_MOVE, "Moves window to new location."),
            MenuItem::new("~Size", CMD_WIN_SIZE, "Changes window size."),
            MenuItem::new("Ma~ximize", CMD_WIN_MAX, "Makes window full-screen size or restores it.").checked(self.maximized),
            MenuItem::new("~Arrange All", CMD_WIN_ARRANGE, "Arranges all open windows side by side."),
            MenuItem::new("Spli~t", CMD_WIN_SPLIT, "Splits window into panes.").enabled(false),
            MenuItem::sep(),
        ];
        for (i, d) in self.docs.iter().enumerate() {
            items.push(MenuItem::new(&format!("~{} {}", i + 1, d.doc_ref().title()), CMD_WIN_DOC + i as u32, "Switches to this file.").checked(i == self.active));
        }
        Menu::new("~Window", items)
    }

    fn help_menu(&self) -> Menu {
        Menu::new(
            "~Help",
            vec![
                MenuItem::new("~Using Help", CMD_HELP_USING, "Explains how to use help."),
                MenuItem::new("~Help Index", CMD_HELP_INDEX, "Displays Help Index."),
                MenuItem::sep(),
                MenuItem::new("~Getting Started", CMD_HELP_START, "Help to get started."),
                MenuItem::new("~Keyboard", CMD_HELP_KEYS, "Help with the keyboard."),
                MenuItem::new("~Mouse", CMD_HELP_MOUSE, "Help with your mouse."),
                MenuItem::sep(),
                MenuItem::new("~Tutorial", CMD_HELP_TUTORIAL, "Starts the tutorial.").enabled(false),
            ],
        )
    }

    fn menus(&self) -> Vec<Menu> {
        let mut v = vec![self.file_menu()];
        if let Some(d) = self.docs.get(self.active) {
            v.extend(d.doc_ref().menus());
            v.push(self.window_menu());
        } else {
            let mut opts = common::common_options();
            opts[3].enabled = false;
            v.push(Menu::new("~Options", opts));
        }
        v.push(self.help_menu());
        v
    }

    // ------------------------------------------------------------------ drawing

    /// Make document `i` the active one and bring its window to the top.
    fn activate(&mut self, i: usize) {
        if i < self.docs.len() {
            self.active = i;
            self.order.retain(|&d| d != i);
            self.order.push(i);
        }
    }

    /// The window of document `i` as it shows right now. A maximized word processor
    /// window also takes the row the other tools use for their entry line.
    fn frame_of(&self, ui: &Ui, i: usize) -> Rect {
        if !self.maximized {
            return self.wins[i];
        }
        let d = desk(ui);
        if self.docs[i].doc_ref().has_entry() {
            d
        } else {
            Rect::new(d.x, d.y - 1, d.w, d.h + 1)
        }
    }

    /// What a document is handed for the window `frame`: tools with an entry line
    /// expect that line's row above their window.
    fn doc_area(&self, i: usize, frame: Rect) -> Rect {
        if self.docs[i].doc_ref().has_entry() {
            Rect::new(frame.x, frame.y - 1, frame.w, frame.h + 1)
        } else {
            frame
        }
    }

    /// Where the next new window goes: the first step of the cascade (each step
    /// further right and down from the desk's corner) where no window starts yet.
    /// It reaches to the right and bottom edges of the desk.
    fn next_window(&self, ui: &Ui) -> Rect {
        let d = desk(ui);
        for k in 0.. {
            let (x, y) = (d.x + k * CASCADE.0, d.y + k * CASCADE.1);
            if d.right() - x < MIN_WIN.0 || d.bottom() - y < MIN_WIN.1 {
                break;
            }
            if !self.wins.iter().any(|w| (w.x, w.y) == (x, y)) {
                return Rect::new(x, y, d.right() - x, d.bottom() - y);
            }
        }
        d
    }

    /// Arrange All: the active window first, then the others in the order they were
    /// opened. Up to two sit side by side; more go in two rows, and with an odd number
    /// the active window takes the whole height of the first column. Width and height
    /// left over after dividing go to the first column and the top row.
    fn arrange_all(&mut self, ui: &Ui) {
        let n = self.docs.len();
        if n == 0 {
            return;
        }
        self.maximized = false;
        let mut d = desk(ui);
        if self.docs.iter().all(|x| !x.doc_ref().has_entry()) {
            // nothing needs the entry line, so its row is used as well
            d = Rect::new(d.x, d.y - 1, d.w, d.h + 1);
        }
        let mut ids = vec![self.active];
        ids.extend((0..n).filter(|&i| i != self.active));
        let cols = (if n <= 2 { n } else { (n + 1) / 2 }) as i32;
        let low_h = if n <= 2 { 0 } else { d.h / 2 };
        let top_h = d.h - low_h;
        let (cw, extra) = (d.w / cols, d.w % cols);
        let cell = |c: i32, row: i32, tall: bool| -> Rect {
            let x = if c == 0 { d.x } else { d.x + extra + c * cw };
            let w = if c == 0 { cw + extra } else { cw };
            if tall {
                Rect::new(x, d.y, w, d.h)
            } else if row == 0 {
                Rect::new(x, d.y, w, top_h)
            } else {
                Rect::new(x, d.y + top_h, w, low_h)
            }
        };
        let tall_first = n > 2 && n % 2 == 1;
        for (k, &i) in ids.iter().enumerate() {
            let k = k as i32;
            self.wins[i] = if n <= 2 {
                cell(k, 0, true)
            } else if tall_first {
                if k == 0 {
                    cell(0, 0, true)
                } else {
                    cell(1 + (k - 1) % (cols - 1), (k - 1) / (cols - 1), false)
                }
            } else {
                cell(k % cols, k / cols, false)
            };
        }
    }

    /// The terminal changed size: windows touching the right or bottom edge keep
    /// touching it, and every window is pulled back onto the desk.
    fn refit(&mut self, ui: &Ui) {
        let (w, h) = (ui.screen.w, ui.screen.h);
        let (ow, oh) = self.last_size;
        self.last_size = (w, h);
        if (ow, oh) == (0, 0) || (ow, oh) == (w, h) {
            return;
        }
        let d = desk(ui);
        for r in self.wins.iter_mut() {
            if r.right() == ow {
                r.w += w - ow;
            }
            if r.bottom() == oh - 2 {
                r.h += h - oh;
            }
            r.w = r.w.max(MIN_WIN.0);
            r.h = r.h.max(MIN_WIN.1);
            r.x = r.x.min(d.right() - 1);
            r.y = r.y.min(d.bottom() - 1);
        }
    }

    /// Window > Move and Window > Size: the arrow keys shift an outline of the
    /// active window; ENTER puts the window there, ESC leaves it alone.
    fn track_window(&mut self, ui: &mut Ui, size: bool) {
        if self.docs.is_empty() {
            return;
        }
        let i = self.active;
        if self.maximized {
            // a maximized window has nowhere to go: give it back its own place first
            self.maximized = false;
        }
        let d = desk(ui);
        let mut r = self.wins[i];
        loop {
            self.outline = Some((r, size));
            self.draw(ui);
            let Event::Key(k) = ui.read_event(Duration::from_millis(500)) else { continue };
            let (dx, dy) = match k.key {
                Key::Left => (-1, 0),
                Key::Right => (1, 0),
                Key::Up => (0, -1),
                Key::Down => (0, 1),
                Key::Enter => {
                    self.wins[i] = r;
                    break;
                }
                Key::Esc => break,
                _ => continue,
            };
            r = if size { fit_size(d, Rect::new(r.x, r.y, r.w + dx, r.h + dy)) } else { fit_move(d, Rect::new(r.x + dx, r.y + dy, r.w, r.h)) };
        }
        self.outline = None;
    }

    /// Mouse: drag the title bar to move the active window, or its bottom-right
    /// corner to size it. Releasing the button puts it there; ESC cancels.
    fn drag_window(&mut self, ui: &mut Ui, from: MouseEvent, size: bool) {
        let i = self.active;
        let d = desk(ui);
        let start = self.wins[i];
        let mut r = start;
        loop {
            self.outline = Some((r, size));
            self.draw(ui);
            match ui.read_event(Duration::from_millis(500)) {
                Event::Mouse(m) => match m.kind {
                    MouseKind::Drag => {
                        let (dx, dy) = (m.x - from.x, m.y - from.y);
                        r = if size { fit_size(d, Rect::new(start.x, start.y, start.w + dx, start.h + dy)) } else { fit_move(d, Rect::new(start.x + dx, start.y + dy, start.w, start.h)) };
                    }
                    MouseKind::Up => {
                        self.wins[i] = r;
                        break;
                    }
                    _ => {}
                },
                Event::Key(k) if k.key == Key::Esc => break,
                _ => {}
            }
        }
        self.outline = None;
    }

    /// A mouse event below the menu bar: find the top window under the pointer.
    /// A press on a window behind brings it forward; on the active window the
    /// title bar and corners are the shell's, the rest goes to the document.
    fn on_mouse(&mut self, ui: &mut Ui, m: MouseEvent) {
        if self.docs.is_empty() {
            return;
        }
        let hit = if self.maximized {
            Some(self.active).filter(|&i| self.frame_of(ui, i).contains(m.x, m.y))
        } else {
            self.order.iter().rev().copied().find(|&i| self.wins[i].contains(m.x, m.y))
        };
        let Some(i) = hit else { return };
        if i != self.active {
            if m.kind == MouseKind::Down {
                self.activate(i);
            }
            return;
        }
        let frame = self.frame_of(ui, i);
        if m.kind == MouseKind::Down {
            if m.y == frame.y {
                if m.x == frame.x {
                    self.close_active(ui);
                } else if m.x == frame.right() - 1 || m.double {
                    self.maximized = !self.maximized;
                } else if !self.maximized {
                    self.drag_window(ui, m, false);
                }
                return;
            }
            if !self.maximized && m.x == frame.right() - 1 && m.y == frame.bottom() - 1 {
                self.drag_window(ui, m, true);
                return;
            }
        }
        let area = self.doc_area(i, frame);
        let mut ctx = Ctx { settings: &mut self.settings, clipboard: &mut self.clipboard };
        self.docs[i].doc().on_mouse(ui, m, area, &mut ctx);
    }

    fn draw_about(&self, ui: &mut Ui) {
        let t = ui.theme.clone();
        let lines = [
            format!("{} for the terminal", APP_NAME),
            "Version 0.1".to_string(),
            String::new(),
            "Word Processor - Spreadsheet - Database".to_string(),
            "A text-mode office suite in the style".to_string(),
            "of the classic 1989 integrated packages.".to_string(),
        ];
        let w = 46;
        let h = lines.len() as i32 + 2;
        let x = (ui.screen.w - w - 3).max(0);
        let y = (ui.screen.h - h - 4).max(2);
        let r = Rect::new(x, y, w, h);
        ui.screen.fill(r, ' ', t.dialog);
        ui.screen.frame(r, t.dialog, true);
        for (i, l) in lines.iter().enumerate() {
            let lx = x + (w - l.chars().count() as i32) / 2;
            ui.screen.print(lx, y + 1 + i as i32, l, t.dialog);
        }
    }

    fn draw(&mut self, ui: &mut Ui) {
        let t = ui.theme.clone();
        let (w, h) = (ui.screen.w, ui.screen.h);
        self.refit(ui);
        ui.screen.reset_clip();
        ui.screen.cursor = None;
        ui.screen.fill(Rect::new(0, 0, w, h), ' ', t.desktop);
        let menus = self.menus();
        tui::draw_bar(ui, &menus, None, false);
        if self.docs.is_empty() {
            if self.show_about {
                self.draw_about(ui);
            }
        } else {
            // windows from the bottom one to the top (active) one
            let active = self.active;
            let work = Rect::new(0, 1, w, h - 3);
            for i in self.order.clone() {
                if self.maximized && i != active {
                    continue;
                }
                let frame = self.frame_of(ui, i);
                let area = self.doc_area(i, frame);
                ui.screen.set_clip(frame.intersect(&work));
                let saved_cursor = ui.screen.cursor;
                self.docs[i].doc().draw(ui, area, i == active);
                if i != active {
                    ui.screen.cursor = saved_cursor;
                    let title = self.docs[i].doc_ref().title();
                    draw_inactive(ui, frame, &title);
                }
            }
            if self.docs[active].doc_ref().has_entry() {
                let bar = Rect::new(0, 1, w, 1);
                ui.screen.set_clip(bar);
                ui.screen.fill(bar, ' ', t.formula_bar);
                self.docs[active].doc().draw_entry(ui, bar);
            }
            if let Some((r, _)) = self.outline {
                ui.screen.set_clip(work);
                ui.screen.frame(r, Style::dos(0x07), false);
                ui.screen.cursor = None;
            }
            ui.screen.reset_clip();
        }
        // status line
        ui.screen.fill(Rect::new(0, h - 2, w, 1), ' ', t.status);
        if let Some(d) = self.docs.get(self.active) {
            ui.screen.print_pad(0, h - 2, &d.doc_ref().status(), w - 11, t.status);
        }
        // message line
        let mut msg = self.docs.get(self.active).map(|d| d.doc_ref().message()).unwrap_or_default();
        if msg.is_empty() {
            msg = "Press ALT+letter or F10 to choose commands.".to_string();
        }
        match self.outline {
            Some((_, size)) => {
                ui.screen.print_pad(TRACK_COL.min(w - 5), h - 2, if size { "SIZE" } else { "MOVE" }, w, t.status);
                msg = format!("Use DIRECTION keys to {} window, and press ENTER. Press ESC to cancel.", if size { "resize" } else { "move" });
            }
            None => {
                ui.screen.print(w - 10, h - 2, "<F1=HELP>", t.status);
            }
        }
        ui.screen.fill(Rect::new(0, h - 1, w, 1), ' ', t.message);
        ui.screen.print_pad(0, h - 1, &msg, w, t.message);
    }

    // ------------------------------------------------------------------ main loop

    pub fn run(&mut self, ui: &mut Ui) {
        self.apply_theme(ui);
        if self.docs.is_empty() {
            self.draw(ui);
            let menus = self.menus();
            if let Some(cmd) = run_menu(ui, &menus, 0, true) {
                self.command(ui, cmd);
            }
        }
        while !self.quit {
            self.draw(ui);
            match ui.read_event(Duration::from_millis(500)) {
                Event::Key(k) => self.on_key(ui, k),
                Event::Mouse(m) => {
                    if m.y == 0 {
                        if m.kind == MouseKind::Down {
                            let menus = self.menus();
                            if let Some(i) = menu_at(&menus, m.x) {
                                if let Some(cmd) = run_menu(ui, &menus, i, true) {
                                    self.command(ui, cmd);
                                }
                            }
                        }
                    } else {
                        self.on_mouse(ui, m);
                    }
                }
                Event::Tick => self.check_alarms(ui),
                Event::Resize => {}
            }
        }
        self.save_config();
    }

    fn on_key(&mut self, ui: &mut Ui, k: KeyEvent) {
        // Alt+letter opens the matching menu.
        if k.alt && !k.ctrl {
            if let Key::Char(c) = k.key {
                let menus = self.menus();
                let c = c.to_ascii_lowercase();
                if let Some(i) = menus.iter().position(|m| tui::hot_char(&m.title) == Some(c)) {
                    if let Some(cmd) = run_menu(ui, &menus, i, true) {
                        self.command(ui, cmd);
                    }
                    return;
                }
            }
        }
        if k.key == Key::F(1) && !k.ctrl && !k.alt {
            crate::help::help_index(ui, 0);
            return;
        }
        if k.key == Key::F(6) && k.ctrl {
            if !self.docs.is_empty() {
                let n = self.docs.len();
                self.activate(if k.shift { (self.active + n - 1) % n } else { (self.active + 1) % n });
            }
            return;
        }
        let mut used = false;
        if let Some(d) = self.docs.get_mut(self.active) {
            let mut ctx = Ctx { settings: &mut self.settings, clipboard: &mut self.clipboard };
            used = d.doc().on_key(ui, k, &mut ctx);
        }
        if !used && k.key == Key::F(10) {
            let menus = self.menus();
            if let Some(cmd) = run_menu(ui, &menus, 0, false) {
                self.command(ui, cmd);
            }
        }
    }

    fn command(&mut self, ui: &mut Ui, cmd: u32) {
        if self.show_about {
            self.show_about = false;
            self.draw(ui);
        }
        if cmd >= CMD_DOC_BASE {
            if let Some(d) = self.docs.get_mut(self.active) {
                let mut ctx = Ctx { settings: &mut self.settings, clipboard: &mut self.clipboard };
                d.doc().command(ui, cmd, &mut ctx);
            }
            return;
        }
        match cmd {
            CMD_NEW => self.create_new(ui),
            CMD_OPEN => {
                if let Some(p) = files::open_dialog(ui, &mut self.dir, "", "*.*") {
                    self.open_path(ui, &p);
                }
            }
            CMD_SAVE => {
                self.save_active(ui, false);
            }
            CMD_SAVE_AS => {
                self.save_active(ui, true);
            }
            CMD_CLOSE => {
                self.close_active(ui);
            }
            CMD_FILE_MGMT => files::file_management(ui, &mut self.dir),
            CMD_RUN => self.run_other(ui),
            CMD_CONVERT => alert(
                ui,
                "To bring a file in, use Open Existing File: it reads text files, comma-separated files, Lotus-style worksheets and the original suite's own documents. To write text, use Save As and choose the Text format.",
            ),
            CMD_EXIT => self.exit(ui),
            CMD_SETTINGS => self.settings_dialog(ui),
            CMD_CALCULATOR => self.calculator(ui),
            CMD_ALARM => self.alarm_dialog(ui),
            CMD_DIAL => alert(ui, "Dialing needs a modem, which this version does not support."),
            CMD_WIN_MOVE => self.track_window(ui, false),
            CMD_WIN_SIZE => self.track_window(ui, true),
            CMD_WIN_MAX => self.maximized = !self.maximized,
            CMD_WIN_ARRANGE => self.arrange_all(ui),
            CMD_HELP_USING => crate::help::show_topic(ui, "Using Help"),
            CMD_HELP_INDEX => crate::help::help_index(ui, 0),
            CMD_HELP_START => crate::help::show_topic(ui, "Getting Started"),
            CMD_HELP_KEYS => crate::help::help_index(ui, 2),
            CMD_HELP_MOUSE => crate::help::help_index(ui, 3),
            c if c >= CMD_WIN_DOC => self.activate((c - CMD_WIN_DOC) as usize),
            _ => {}
        }
    }

    // ------------------------------------------------------------------ files

    fn add_doc(&mut self, ui: &mut Ui, d: AnyDoc) {
        if self.docs.len() >= MAX_DOCS {
            alert(ui, "Too many files open. Close a file first.");
            return;
        }
        let r = self.next_window(ui);
        self.docs.push(d);
        self.wins.push(r);
        self.activate(self.docs.len() - 1);
    }

    fn next_title(&mut self, kind: DocKind) -> String {
        let i = match kind {
            DocKind::Word => 0,
            DocKind::Sheet => 1,
            DocKind::Data => 2,
        };
        self.counters[i] += 1;
        format!("{}{}.{}", kind.base(), self.counters[i], kind.ext())
    }

    pub fn new_doc(&mut self, ui: &mut Ui, kind: DocKind) {
        if self.docs.len() >= MAX_DOCS {
            alert(ui, "Too many files open. Close a file first.");
            return;
        }
        let title = self.next_title(kind);
        let d = match kind {
            DocKind::Word => AnyDoc::Word(WordDoc::new(title)),
            DocKind::Sheet => AnyDoc::Sheet(SheetDoc::new(title)),
            DocKind::Data => AnyDoc::Data(DataDoc::new(title)),
        };
        self.add_doc(ui, d);
    }

    fn create_new(&mut self, ui: &mut Ui) {
        let mut d = Dialog::new("", 28, 8);
        d.button(2, 0, " New ~Word Processor ", 1, true);
        d.button(2, 1, " New ~Spreadsheet    ", 2, false);
        d.button(2, 2, " New ~Database       ", 3, false);
        d.button(2, 3, " New ~Communications ", 4, false);
        d.button(16, 5, "Cancel", 0, false);
        match d.run(ui) {
            Some(1) => self.new_doc(ui, DocKind::Word),
            Some(2) => self.new_doc(ui, DocKind::Sheet),
            Some(3) => self.new_doc(ui, DocKind::Data),
            Some(4) => alert(ui, "Communications needs a modem and is not part of this version."),
            _ => {}
        }
    }

    pub fn open_path(&mut self, ui: &mut Ui, p: &Path) {
        if let Some(i) = self.docs.iter().position(|d| d.doc_ref().path().as_deref() == Some(p)) {
            self.activate(i);
            return;
        }
        let bytes = match std::fs::read(p) {
            Ok(b) => b,
            Err(_) => {
                alert(ui, &format!("File not found: {}", p.display()));
                return;
            }
        };
        let ext = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(32)]).to_string();
        let kind = if head.starts_with("WORKSHOP-WORD") {
            DocKind::Word
        } else if head.starts_with("WORKSHOP-SHEET") {
            DocKind::Sheet
        } else if head.starts_with("WORKSHOP-DATA") {
            DocKind::Data
        } else if bytes.starts_with(&[0x01, 0xFE]) {
            DocKind::Word
        } else if ext == "wdb" || bytes.starts_with(&[0x20, 0x54]) {
            DocKind::Data
        } else if ext == "wks" || ext == "wk1" || ext == "csv" || bytes.starts_with(&[0x00, 0x00, 0x02, 0x00]) {
            DocKind::Sheet
        } else {
            DocKind::Word
        };
        let res: Result<AnyDoc, String> = match kind {
            DocKind::Word => WordDoc::load(p).map(AnyDoc::Word),
            DocKind::Sheet => SheetDoc::load(p).map(AnyDoc::Sheet),
            DocKind::Data => DataDoc::load(p).map(AnyDoc::Data),
        };
        match res {
            Ok(mut d) => {
                d.doc().set_path(p.to_path_buf());
                if let Some(n) = p.file_name() {
                    d.doc().set_title(n.to_string_lossy().to_string());
                }
                if let Some(parent) = p.parent() {
                    if parent.is_dir() {
                        self.dir = parent.to_path_buf();
                    }
                }
                self.add_doc(ui, d);
            }
            Err(e) => alert(ui, &format!("Cannot open file: {}", e)),
        }
    }

    /// Save the active document. Returns false if the user cancelled or it failed.
    fn save_active(&mut self, ui: &mut Ui, ask_name: bool) -> bool {
        let Some(d) = self.docs.get_mut(self.active) else { return false };
        let kind = d.doc_ref().kind();
        let native_path = d.doc_ref().path().filter(|p| {
            // only write back in place if the file is already in the native format
            std::fs::read(p).map(|b| b.starts_with(b"WORKSHOP-")).unwrap_or(true)
        });
        let (path, fmt) = match (ask_name, native_path) {
            (false, Some(p)) => (p, 0),
            _ => {
                let formats: &[&str] = match kind {
                    DocKind::Word => &["~Workshop", "~Text"],
                    DocKind::Sheet => &["~Workshop", "~Text & Commas"],
                    DocKind::Data => &["~Workshop"],
                };
                let current = d.doc_ref().title();
                match files::save_dialog(ui, &mut self.dir, &current, formats) {
                    Some(x) => x,
                    None => return false,
                }
            }
        };
        let d = &mut self.docs[self.active];
        let res = if fmt == 0 {
            let r = d.doc().save(&path);
            if r.is_ok() {
                d.doc().set_path(path.clone());
                if let Some(n) = path.file_name() {
                    d.doc().set_title(n.to_string_lossy().to_string());
                }
            }
            r
        } else {
            let text = match d {
                AnyDoc::Word(w) => w.plain_text(),
                AnyDoc::Sheet(s) => s.to_csv(),
                AnyDoc::Data(_) => String::new(),
            };
            std::fs::write(&path, text).map_err(|e| e.to_string())
        };
        match res {
            Ok(()) => true,
            Err(e) => {
                alert(ui, &format!("Cannot save file: {}", e));
                false
            }
        }
    }

    /// Close the active document, offering to save changes. Returns false if cancelled.
    fn close_active(&mut self, ui: &mut Ui) -> bool {
        let Some(d) = self.docs.get(self.active) else { return true };
        let (dirty, title) = (d.doc_ref().dirty(), d.doc_ref().title());
        if dirty {
            self.draw(ui);
            match ask_yes_no(ui, &format!("Save changes to: {}?", title)) {
                None => return false,
                Some(true) => {
                    if !self.save_active(ui, false) {
                        return false;
                    }
                }
                Some(false) => {}
            }
        }
        // the window that was underneath becomes the active one
        let gone = self.active;
        self.docs.remove(gone);
        self.wins.remove(gone);
        self.order.retain(|&d| d != gone);
        for d in self.order.iter_mut() {
            if *d > gone {
                *d -= 1;
            }
        }
        self.active = self.order.last().copied().unwrap_or(0);
        if self.docs.is_empty() {
            self.maximized = false;
        }
        true
    }

    fn exit(&mut self, ui: &mut Ui) {
        while !self.docs.is_empty() {
            if !self.close_active(ui) {
                return;
            }
        }
        self.quit = true;
    }

    fn run_other(&mut self, ui: &mut Ui) {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string());
        let mut d = Dialog::new("", 44, 9);
        d.label(2, 0, "Leave the command empty for a shell prompt.");
        d.label(2, 1, "Type exit there to come back.");
        let c = d.text(2, 3, "~Command:", 26, "");
        d.button_row(&[(" ~Run ", 1), ("Cancel", 0)]);
        if d.run(ui).is_none() {
            return;
        }
        if ui.is_headless() {
            return;
        }
        let cmd = d.text_value(c);
        ui.suspend();
        let status = if cmd.is_empty() {
            std::process::Command::new(&shell).current_dir(&self.dir).status()
        } else {
            std::process::Command::new("/bin/sh").arg("-c").arg(&cmd).current_dir(&self.dir).status()
        };
        if !cmd.is_empty() {
            println!("\nPress ENTER to return to {}.", APP_NAME);
            let mut s = String::new();
            let _ = std::io::stdin().read_line(&mut s);
        }
        ui.resume();
        if status.is_err() {
            alert(ui, "Cannot run the program.");
        }
    }

    // ------------------------------------------------------------------ accessories

    fn settings_dialog(&mut self, ui: &mut Ui) {
        let mut d = Dialog::new("", 50, 12);
        let units = d.radio(
            2,
            0,
            "Units:",
            &["~Inches", "Centi~meters", "1~0 Pitch", "1~2 Pitch", "~Points"],
            match self.settings.units {
                Units::Inches => 0,
                Units::Centimeters => 1,
                Units::Pitch10 => 2,
                Units::Pitch12 => 3,
                Units::Points => 4,
            },
        );
        let colours = d.radio(26, 0, "Screen colors:", &["~Color", "~Black & white"], if self.settings.colour { 0 } else { 1 });
        d.label(2, 7, &format!("{} Version 0.1", APP_NAME));
        d.ok_cancel();
        if d.run(ui).is_none() {
            return;
        }
        self.settings.units = [Units::Inches, Units::Centimeters, Units::Pitch10, Units::Pitch12, Units::Points][d.selected(units).min(4)];
        self.settings.colour = d.selected(colours) == 0;
        self.apply_theme(ui);
        self.save_config();
    }

    fn calculator(&mut self, ui: &mut Ui) {
        let mut display = String::from("0");
        let mut acc: f64 = 0.0;
        let mut op: Option<char> = None;
        let mut fresh = true;
        let fmt = |v: f64| -> String {
            if !v.is_finite() {
                return "ERR".to_string();
            }
            let s = format!("{:.10}", v);
            let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
            if s.is_empty() || s == "-" { "0".into() } else { s }
        };
        let apply = |a: f64, b: f64, o: char| -> f64 {
            match o {
                '+' => a + b,
                '-' => a - b,
                '*' => a * b,
                '/' => {
                    if b == 0.0 {
                        f64::NAN
                    } else {
                        a / b
                    }
                }
                _ => b,
            }
        };
        let rows: [[&str; 5]; 4] = [["7", "8", "9", "+", "CHS"], ["4", "5", "6", "-", "CL"], ["1", "2", "3", "*", "CE"], ["0", ".", "%", "/", " = "]];
        let full = ui.screen.area();
        let saved = ui.screen.save(full);
        let insert;
        loop {
            if ui.screen.w == full.w && ui.screen.h == full.h {
                ui.screen.restore(full, &saved);
            }
            let t = ui.theme.clone();
            let r = Rect::new((ui.screen.w - 28) / 2 + 10, (ui.screen.h - 15) / 2, 28, 15);
            ui.screen.fill(r, ' ', t.dialog);
            ui.screen.frame(r, t.dialog, false);
            ui.screen.shadow(r);
            ui.screen.frame(Rect::new(r.x + 3, r.y + 1, 22, 3), t.dialog, false);
            let shown: String = display.chars().rev().take(20).collect::<Vec<_>>().into_iter().rev().collect();
            ui.screen.print(r.x + 4 + 20 - shown.chars().count() as i32, r.y + 2, &shown, t.dialog);
            for (ri, row) in rows.iter().enumerate() {
                let y = r.y + 5 + ri as i32 * 2;
                let mut x = r.x + 3;
                for (ci, b) in row.iter().enumerate() {
                    if ci == 4 {
                        x += 1;
                    }
                    ui.screen.put(x, y, '<', t.dialog);
                    ui.screen.print(x + 1, y, b, t.dialog_hot);
                    ui.screen.put(x + 1 + b.len() as i32, y, '>', t.dialog);
                    x += b.len() as i32 + 3;
                }
            }
            let y = r.bottom() - 3;
            ui.screen.put(r.x, y, '├', t.dialog);
            ui.screen.hline(r.x + 1, y, r.w - 2, '─', t.dialog);
            ui.screen.put(r.right() - 1, y, '┤', t.dialog);
            ui.screen.print_hot(r.x + 7, y + 1, "<~Insert>  <Cancel>", t.dialog, t.dialog_hot);
            ui.screen.cursor = None;
            let key = match ui.read_event(Duration::from_millis(250)) {
                Event::Key(k) => k,
                Event::Mouse(m) if m.kind == MouseKind::Down => {
                    // translate a click on a button into its key
                    let mut hit: Option<KeyEvent> = None;
                    for (ri, row) in rows.iter().enumerate() {
                        let y = r.y + 5 + ri as i32 * 2;
                        let mut x = r.x + 3;
                        for (ci, b) in row.iter().enumerate() {
                            if ci == 4 {
                                x += 1;
                            }
                            if m.y == y && m.x >= x && m.x < x + b.len() as i32 + 2 {
                                let c = match *b {
                                    "CHS" => 's',
                                    "CL" => 'c',
                                    "CE" => 'e',
                                    " = " => '=',
                                    o => o.chars().next().unwrap_or(' '),
                                };
                                hit = Some(KeyEvent::plain(Key::Char(c)));
                            }
                            x += b.len() as i32 + 3;
                        }
                    }
                    if m.y == r.bottom() - 2 {
                        if m.x >= r.x + 7 && m.x < r.x + 15 {
                            hit = Some(KeyEvent::plain(Key::Char('i')));
                        } else if m.x >= r.x + 18 && m.x < r.x + 26 {
                            hit = Some(KeyEvent::plain(Key::Esc));
                        }
                    }
                    match hit {
                        Some(k) => k,
                        None => continue,
                    }
                }
                _ => continue,
            };
            match key.key {
                Key::Esc => {
                    insert = false;
                    break;
                }
                Key::Char(c) if c.is_ascii_digit() || c == '.' => {
                    if fresh {
                        display.clear();
                        fresh = false;
                    }
                    if c == '.' && display.contains('.') {
                        continue;
                    }
                    if display == "0" && c != '.' {
                        display.clear();
                    }
                    if display.is_empty() && c == '.' {
                        display.push('0');
                    }
                    display.push(c);
                }
                Key::Char(c @ ('+' | '-' | '*' | '/')) => {
                    let v: f64 = display.parse().unwrap_or(0.0);
                    acc = match op {
                        Some(o) if !fresh => apply(acc, v, o),
                        Some(_) => acc,
                        None => v,
                    };
                    op = Some(c);
                    display = fmt(acc);
                    fresh = true;
                }
                Key::Char('=') | Key::Enter => {
                    let v: f64 = display.parse().unwrap_or(0.0);
                    if let Some(o) = op.take() {
                        acc = apply(acc, v, o);
                        display = fmt(acc);
                    }
                    fresh = true;
                }
                Key::Char('%') => {
                    let v: f64 = display.parse().unwrap_or(0.0);
                    let p = if op.is_some() { acc * v / 100.0 } else { v / 100.0 };
                    display = fmt(p);
                    fresh = false;
                }
                Key::Char('s') | Key::Char('S') => {
                    let v: f64 = display.parse().unwrap_or(0.0);
                    display = fmt(-v);
                }
                Key::Char('c') | Key::Char('C') => {
                    display = "0".into();
                    acc = 0.0;
                    op = None;
                    fresh = true;
                }
                Key::Char('e') | Key::Char('E') | Key::Delete => {
                    display = "0".into();
                    fresh = true;
                }
                Key::Backspace => {
                    display.pop();
                    if display.is_empty() || display == "-" {
                        display = "0".into();
                    }
                }
                Key::Char('i') | Key::Char('I') => {
                    insert = true;
                    break;
                }
                _ => {}
            }
        }
        if ui.screen.w == full.w && ui.screen.h == full.h {
            ui.screen.restore(full, &saved);
        }
        if insert && display != "ERR" {
            self.clipboard = display.clone();
            if let Some(d) = self.docs.get_mut(self.active) {
                let mut ctx = Ctx { settings: &mut self.settings, clipboard: &mut self.clipboard };
                for ch in display.chars() {
                    d.doc().on_key(ui, KeyEvent::plain(Key::Char(ch)), &mut ctx);
                }
            }
        }
    }

    fn alarm_dialog(&mut self, ui: &mut Ui) {
        let (today, now) = local_now().map(|(d, t, _)| (d, t)).unwrap_or_default();
        let mut d = Dialog::new("", 72, 19);
        d.label(2, 0, "New alarm:");
        let msg = d.text(3, 2, "~Message:", 22, "");
        let date = d.text(3, 3, "D~ate:   ", 22, &today);
        let time = d.text(3, 4, "~Time:   ", 22, &now);
        let freq = d.radio(42, 0, "~Frequency:", &["~Only once", "Da~ily", "Wee~kday", "~Weekly", "Month~ly", "~Yearly"], 0);
        let susp = d.check(42, 8, "S~uspend alarms", self.alarms_suspended);
        let list = d.list(1, 8, 68, 8, "~Current alarms:", alarm_lines(&self.alarms), 0);
        d.button_row(&[(" ~Set ", 1), ("~Delete", 2), ("Do~ne", 0)]);
        let alarms = std::cell::RefCell::new(std::mem::take(&mut self.alarms));
        let err = std::cell::RefCell::new(None::<&str>);
        loop {
            let out = d.run_with(ui, &mut |d, ev| match ev {
                DlgEvent::Button(1) => {
                    let (dt, tm) = (parse_date(&d.text_value(date)), parse_time(&d.text_value(time)));
                    match (dt, tm) {
                        (Some(dt), Some(tm)) => {
                            alarms.borrow_mut().push(Alarm { message: d.text_value(msg), date: dt, time: tm, freq: d.selected(freq), last_fired: String::new() });
                            d.set_items(list, alarm_lines(&alarms.borrow()));
                            d.set_text(msg, "");
                            Some(DlgAction::Continue)
                        }
                        (None, _) => {
                            *err.borrow_mut() = Some("Date not valid. Use month/day/year.");
                            Some(DlgAction::Close(Some(9)))
                        }
                        _ => {
                            *err.borrow_mut() = Some("Time not valid. Use hours:minutes, with AM or PM if you like.");
                            Some(DlgAction::Close(Some(9)))
                        }
                    }
                }
                DlgEvent::Button(2) => {
                    let i = d.selected(list);
                    if i < alarms.borrow().len() {
                        alarms.borrow_mut().remove(i);
                        d.set_items(list, alarm_lines(&alarms.borrow()));
                    }
                    Some(DlgAction::Continue)
                }
                DlgEvent::Activate(_) => Some(DlgAction::Continue),
                _ => None,
            });
            if out == Some(9) {
                if let Some(e) = err.borrow_mut().take() {
                    alert(ui, e);
                }
                continue;
            }
            break;
        }
        self.alarms_suspended = d.checked(susp);
        self.alarms = alarms.into_inner();
        self.save_config();
    }

    fn check_alarms(&mut self, ui: &mut Ui) {
        if ui.is_headless() || self.alarms.is_empty() || self.alarms_suspended || self.last_alarm_check.elapsed() < Duration::from_secs(20) {
            return;
        }
        self.last_alarm_check = Instant::now();
        let Some((today, now, weekday)) = local_now() else { return };
        let stamp = format!("{} {}", today, now);
        let mut due = Vec::new();
        for (i, a) in self.alarms.iter().enumerate() {
            if a.last_fired.starts_with(&today) && a.freq != 0 {
                continue;
            }
            if now < a.time || (a.date.as_str() > today.as_str()) {
                continue;
            }
            let on_day = match a.freq {
                0 => a.last_fired.is_empty() && format!("{} {}", a.date, a.time) <= stamp,
                1 => true,
                2 => weekday <= 5,
                3 => days_between(&a.date, &today).map(|d| d % 7 == 0).unwrap_or(false),
                4 => a.date[8..] == today[8..],
                _ => a.date[5..] == today[5..],
            };
            if on_day {
                due.push(i);
            }
        }
        for &i in &due {
            self.alarms[i].last_fired = stamp.clone();
        }
        if !due.is_empty() {
            let msgs: Vec<String> = due.iter().map(|&i| format!("Alarm: {} {}", self.alarms[i].time, self.alarms[i].message)).collect();
            self.alarms.retain(|a| !(a.freq == 0 && !a.last_fired.is_empty()));
            self.save_config();
            ui.beep();
            self.draw(ui);
            for m in msgs {
                alert(ui, &m);
            }
        }
    }
}

fn day_number(s: &str) -> Option<i64> {
    let serial = calc::date_to_serial(s.get(0..4)?.parse().ok()?, s.get(5..7)?.parse().ok()?, s.get(8..10)?.parse().ok()?)?;
    Some(serial as i64)
}

fn days_between(a: &str, b: &str) -> Option<i64> {
    Some(day_number(b)? - day_number(a)?)
}
