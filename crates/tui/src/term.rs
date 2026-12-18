//! Terminal back end: input events, flushing the screen buffer, and an off-screen
//! mode that renders the same buffer to a PNG picture.

use crate::screen::{Cell, Screen, Style, BOLD, ITALIC, PALETTE, STRIKE, UNDER};
use crate::theme::Theme;
use crossterm::event::{self, Event as CEvent, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use crossterm::style::{Attribute, Color, Print, SetAttribute, SetBackgroundColor, SetForegroundColor};
use crossterm::{cursor, execute, queue, terminal};
use std::collections::VecDeque;
use std::io::{self, Write};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Char(char),
    Enter,
    Esc,
    Backspace,
    Tab,
    BackTab,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PgUp,
    PgDn,
    Insert,
    Delete,
    F(u8),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct KeyEvent {
    pub key: Key,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl KeyEvent {
    pub const fn plain(key: Key) -> KeyEvent {
        KeyEvent { key, ctrl: false, alt: false, shift: false }
    }
    /// True for an unmodified (or shift-only) key.
    pub fn is(&self, key: Key) -> bool {
        self.key == key && !self.ctrl && !self.alt
    }
    pub fn is_ctrl(&self, c: char) -> bool {
        self.ctrl && !self.alt && matches!(self.key, Key::Char(k) if k.to_ascii_lowercase() == c)
    }
    pub fn is_alt(&self, c: char) -> bool {
        self.alt && !self.ctrl && matches!(self.key, Key::Char(k) if k.to_ascii_lowercase() == c)
    }
    /// The typed character for plain text input, if any.
    pub fn text_char(&self) -> Option<char> {
        match self.key {
            Key::Char(c) if !self.ctrl && !self.alt => Some(c),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MouseKind {
    Down,
    Up,
    Drag,
    /// Pointer moved with no button held. Only delivered while `Ui::want_moves` is set.
    Move,
    ScrollUp,
    ScrollDown,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MouseEvent {
    pub x: i32,
    pub y: i32,
    pub kind: MouseKind,
    /// Second click on the same cell in quick succession.
    pub double: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    Key(KeyEvent),
    Mouse(MouseEvent),
    Resize,
    /// Nothing happened within the timeout.
    Tick,
}

pub struct Ui {
    pub screen: Screen,
    pub theme: Theme,
    /// Report plain pointer movement (menus follow the pointer); off elsewhere so
    /// that documents and dialogs only ever see clicks, drags and the wheel.
    pub want_moves: bool,
    front: Vec<Cell>,
    front_cursor: Option<(i32, i32)>,
    live: bool,
    script: VecDeque<Event>,
    idle_frames: u32,
    shot: Option<String>,
    last_click: Option<(i32, i32, std::time::Instant)>,
    force_full: bool,
}

/// A terminal that reports no size gets the classic 80x25; a very small one
/// is treated as the smallest layout the screens are designed for.
fn usable_size((w, h): (u16, u16)) -> (i32, i32) {
    if w == 0 || h == 0 {
        (80, 25)
    } else {
        ((w as i32).max(40), (h as i32).max(12))
    }
}

fn rgb(i: u8) -> Color {
    let (r, g, b) = PALETTE[(i & 15) as usize];
    Color::Rgb { r, g, b }
}

impl Ui {
    /// Take over the real terminal (raw mode, alternate screen, mouse).
    pub fn new_terminal() -> io::Result<Ui> {
        terminal::enable_raw_mode()?;
        let mut out = io::stdout();
        execute!(out, terminal::EnterAlternateScreen, event::EnableMouseCapture, cursor::Hide)?;
        let (w, h) = usable_size(terminal::size().unwrap_or((80, 25)));
        Ok(Ui {
            screen: Screen::new(w, h),
            theme: Theme::default(),
            want_moves: false,
            front: Vec::new(),
            front_cursor: None,
            live: true,
            script: VecDeque::new(),
            idle_frames: 0,
            shot: None,
            last_click: None,
            force_full: true,
        })
    }

    /// Off-screen mode: nothing is written to a terminal. Events come from `push_event`;
    /// once they run out and about 120 idle frames have been drawn, the picture is saved
    /// to `shot` (if set) and the process exits.
    pub fn new_headless(w: i32, h: i32, shot: Option<String>) -> Ui {
        Ui {
            screen: Screen::new(w, h),
            theme: Theme::default(),
            want_moves: false,
            front: Vec::new(),
            front_cursor: None,
            live: false,
            script: VecDeque::new(),
            idle_frames: 0,
            shot,
            last_click: None,
            force_full: true,
        }
    }

    pub fn is_headless(&self) -> bool {
        !self.live
    }

    pub fn push_event(&mut self, ev: Event) {
        self.script.push_back(ev);
    }

    /// Leave the alternate screen temporarily (to run another program).
    pub fn suspend(&mut self) {
        if self.live {
            let mut out = io::stdout();
            let _ = execute!(out, event::DisableMouseCapture, terminal::LeaveAlternateScreen, cursor::Show);
            let _ = terminal::disable_raw_mode();
        }
    }

    pub fn resume(&mut self) {
        if self.live {
            let _ = terminal::enable_raw_mode();
            let mut out = io::stdout();
            let _ = execute!(out, terminal::EnterAlternateScreen, event::EnableMouseCapture, cursor::Hide);
            if let Ok((w, h)) = terminal::size() {
                self.screen.resize(w as i32, h as i32);
            }
            self.force_full = true;
        }
    }

    pub fn beep(&mut self) {
        if self.live {
            let mut out = io::stdout();
            let _ = out.write_all(b"\x07");
            let _ = out.flush();
        }
    }

    /// Send the changed cells to the terminal.
    pub fn flush(&mut self) {
        if !self.live {
            return;
        }
        let n = self.screen.cells.len();
        let full = self.force_full || self.front.len() != n;
        let mut out = io::BufWriter::new(io::stdout());
        let _ = queue!(out, cursor::Hide);
        let mut cur: Option<Style> = None;
        let w = self.screen.w;
        let mut last_pos: Option<(i32, i32)> = None;
        for i in 0..n {
            let c = self.screen.cells[i];
            if !full && self.front[i] == c {
                continue;
            }
            let x = i as i32 % w;
            let y = i as i32 / w;
            if last_pos != Some((x, y)) {
                let _ = queue!(out, cursor::MoveTo(x as u16, y as u16));
            }
            if cur != Some(c.st) {
                let _ = queue!(out, SetAttribute(Attribute::Reset), SetForegroundColor(rgb(c.st.fg)), SetBackgroundColor(rgb(c.st.bg)));
                if c.st.attr & BOLD != 0 {
                    let _ = queue!(out, SetAttribute(Attribute::Bold));
                }
                if c.st.attr & UNDER != 0 {
                    let _ = queue!(out, SetAttribute(Attribute::Underlined));
                }
                if c.st.attr & ITALIC != 0 {
                    let _ = queue!(out, SetAttribute(Attribute::Italic));
                }
                if c.st.attr & STRIKE != 0 {
                    let _ = queue!(out, SetAttribute(Attribute::CrossedOut));
                }
                cur = Some(c.st);
            }
            let _ = queue!(out, Print(c.ch));
            last_pos = Some((x + 1, y));
        }
        let _ = queue!(out, SetAttribute(Attribute::Reset));
        if let Some((x, y)) = self.screen.cursor {
            if x >= 0 && y >= 0 && x < self.screen.w && y < self.screen.h {
                let _ = queue!(out, cursor::MoveTo(x as u16, y as u16), cursor::Show);
            }
        }
        let _ = out.flush();
        self.front = self.screen.cells.clone();
        self.front_cursor = self.screen.cursor;
        self.force_full = false;
    }

    /// Ask for the whole screen to be repainted on the next flush.
    pub fn invalidate(&mut self) {
        self.force_full = true;
    }

    /// Flush, then wait up to `timeout` for the next event.
    pub fn read_event(&mut self, timeout: Duration) -> Event {
        self.flush();
        if !self.live {
            while let Some(ev) = self.script.pop_front() {
                if matches!(ev, Event::Mouse(m) if m.kind == MouseKind::Move) && !self.want_moves {
                    continue;
                }
                return ev;
            }
            self.idle_frames += 1;
            if self.idle_frames >= 120 {
                if let Some(path) = self.shot.take() {
                    let saved = if path.ends_with(".txt") { self.save_text(&path) } else { crate::png::save_png(&self.screen, &path, 2) };
                    match saved {
                        Ok(()) => std::process::exit(0),
                        Err(e) => {
                            eprintln!("could not save picture: {e}");
                            std::process::exit(1)
                        }
                    }
                }
                std::process::exit(0);
            }
            return Event::Tick;
        }
        loop {
            match event::poll(timeout) {
                Ok(true) => {}
                _ => return Event::Tick,
            }
            let ev = match event::read() {
                Ok(e) => e,
                Err(_) => return Event::Tick,
            };
            match ev {
                CEvent::Key(k) => {
                    if k.kind == KeyEventKind::Release {
                        continue;
                    }
                    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
                    let alt = k.modifiers.contains(KeyModifiers::ALT);
                    let shift = k.modifiers.contains(KeyModifiers::SHIFT);
                    let key = match k.code {
                        KeyCode::Char(c) => Key::Char(c),
                        KeyCode::Enter => Key::Enter,
                        KeyCode::Esc => Key::Esc,
                        KeyCode::Backspace => Key::Backspace,
                        KeyCode::Tab => Key::Tab,
                        KeyCode::BackTab => Key::BackTab,
                        KeyCode::Left => Key::Left,
                        KeyCode::Right => Key::Right,
                        KeyCode::Up => Key::Up,
                        KeyCode::Down => Key::Down,
                        KeyCode::Home => Key::Home,
                        KeyCode::End => Key::End,
                        KeyCode::PageUp => Key::PgUp,
                        KeyCode::PageDown => Key::PgDn,
                        KeyCode::Insert => Key::Insert,
                        KeyCode::Delete => Key::Delete,
                        KeyCode::F(n) => Key::F(n),
                        _ => continue,
                    };
                    return Event::Key(KeyEvent { key, ctrl, alt, shift });
                }
                CEvent::Mouse(m) => {
                    let (x, y) = (m.column as i32, m.row as i32);
                    let kind = match m.kind {
                        MouseEventKind::Down(MouseButton::Left) => MouseKind::Down,
                        MouseEventKind::Up(MouseButton::Left) => MouseKind::Up,
                        MouseEventKind::Drag(MouseButton::Left) => MouseKind::Drag,
                        MouseEventKind::Moved if self.want_moves => MouseKind::Move,
                        MouseEventKind::ScrollUp => MouseKind::ScrollUp,
                        MouseEventKind::ScrollDown => MouseKind::ScrollDown,
                        _ => continue,
                    };
                    let mut double = false;
                    if kind == MouseKind::Down {
                        let now = std::time::Instant::now();
                        if let Some((lx, ly, t)) = self.last_click {
                            if lx == x && ly == y && now.duration_since(t) < Duration::from_millis(450) {
                                double = true;
                            }
                        }
                        self.last_click = if double { None } else { Some((x, y, now)) };
                    }
                    return Event::Mouse(MouseEvent { x, y, kind, double });
                }
                CEvent::Resize(w, h) => {
                    let (w, h) = usable_size((w, h));
                    self.screen.resize(w, h);
                    self.force_full = true;
                    return Event::Resize;
                }
                _ => continue,
            }
        }
    }

    /// Save the characters on screen as plain text, one line per row.
    pub fn save_text(&self, path: &str) -> Result<(), String> {
        let mut out = String::new();
        for y in 0..self.screen.h {
            let line: String = (0..self.screen.w).map(|x| self.screen.get(x, y).ch).collect();
            out.push_str(line.trim_end());
            out.push('\n');
        }
        std::fs::write(path, out).map_err(|e| e.to_string())
    }

    /// Save the current screen buffer as a PNG picture.
    pub fn save_png(&self, path: &str) -> Result<(), String> {
        crate::png::save_png(&self.screen, path, 2)
    }
}

impl Drop for Ui {
    fn drop(&mut self) {
        if self.live {
            let mut out = io::stdout();
            let _ = execute!(out, SetAttribute(Attribute::Reset), event::DisableMouseCapture, terminal::LeaveAlternateScreen, cursor::Show);
            let _ = terminal::disable_raw_mode();
        }
    }
}

/// Restore the terminal if the program panics, so the shell is left usable.
pub fn install_panic_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let mut out = io::stdout();
        let _ = execute!(out, SetAttribute(Attribute::Reset), event::DisableMouseCapture, terminal::LeaveAlternateScreen, cursor::Show);
        let _ = terminal::disable_raw_mode();
        prev(info);
    }));
}
