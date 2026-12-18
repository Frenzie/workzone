//! E-reader back end, for Kobo and Kindle: draws the character screen and an on-screen
//! keyboard straight into the framebuffer, asks the kernel to refresh what changed, and turns
//! touches and buttons into events. The screen can also be a buffer in memory, which is how
//! this runs on a desktop.

mod input;
mod panel;

use crate::png::glyph;
use crate::screen::{Cell, Screen, BOLD, ITALIC, STRIKE, UNDER};
use crate::term::{Event, Key, KeyEvent, MouseEvent, MouseKind};
use input::Input;
use panel::{Panel, Update};
use std::collections::VecDeque;
use std::io;
use std::time::Duration;

/// The on-screen keyboard, sixteen key widths to a row. Two characters are a key's plain and
/// its shifted character.
const KEYS: [&str; 5] = [
    "Esc F1 F2 F3 F4 F5 F6 F7 F8 F9 F10 Home End PgUp PgDn Del",
    "`~ 1! 2@ 3# 4$ 5% 6^ 7& 8* 9( 0) -_ =+ \\| Bksp",
    "Tab qQ wW eE rR tT yY uU iI oO pP [{ ]} Enter",
    "Ctrl aA sS dD fF gG hH jJ kK lL ;: '\" ← ↑ ↓ →",
    "Shift Alt zZ xX cC vV bB nN mM ,< .> /? Space",
];

/// Each key's row, first column, width and name.
fn keys() -> impl Iterator<Item = (usize, usize, usize, &'static str)> {
    KEYS.iter().enumerate().flat_map(|(row, names)| {
        let mut column = 0;
        names.split(' ').map(move |name| {
            let width = match name {
                "Bksp" => 2,
                "Enter" => 3,
                "Space" => 4,
                _ => 1,
            };
            column += width;
            (row, column - width, width, name)
        })
    })
}

fn is_character(name: &str) -> bool {
    name.len() == 2 && !name.starts_with('F')
}

/// The black-and-white theme writes colour 7 on colour 0, which here is black on a white page.
/// Colour 8 is for what is dimmed; the others mark bold and such, which the font shows.
fn grey(colour: u8) -> u8 {
    match colour & 15 {
        0 => 255,
        8 => 146,
        _ => 0,
    }
}

/// Whether `WORKSHOP_EINK_LOG` asks for the input devices, their events, and the screen
/// updates to be printed.
fn logging() -> bool {
    std::env::var_os("WORKSHOP_EINK_LOG").is_some()
}

pub struct Eink {
    panel: Panel,
    inputs: Vec<input::Device>,
    /// Whether the touch screen's axes are swapped, and then mirrored, relative to the
    /// framebuffer.
    swap_axes: bool,
    mirror_x: bool,
    mirror_y: bool,
    /// Pixels to each pixel of the font.
    scale: usize,
    pub cols: i32,
    pub rows: i32,
    shown: Vec<Cell>,
    cursor: Option<(i32, i32)>,
    pages: u32,
    queue: VecDeque<Event>,
    shift: bool,
    ctrl: bool,
    alt: bool,
    /// The finger went down on the keyboard.
    typing: bool,
    touched: (i32, i32),
}

impl Eink {
    pub fn open() -> io::Result<Eink> {
        let mut eink = Eink::new(Panel::open()?);
        if eink.panel.fb.is_some() {
            eink.inputs = input::open();
        }
        if !eink.panel.kindle {
            // How the touch screen lies differs between Kobo's readers and cannot be asked
            // from the kernel. The reader's own software turns the screen to follow how the
            // reader is held, and leaves it that way. The scheme is the one Plato uses, and
            // agrees with FBInk's tables: there is a rotation at which both axes are
            // mirrored, 3 on the Libra 2 (model number 388) and 2 on most others.
            let version = std::fs::read_to_string("/mnt/onboard/.kobo/version").unwrap_or_default();
            let mirror_both = if version.trim().ends_with("388") { 3 } else { 2 };
            let turned = |quarters: u32| (mirror_both + quarters) % 4 == eink.panel.rotation;
            eink.swap_axes = eink.panel.rotation % 2 == 1;
            eink.mirror_x = turned(0) || turned(1);
            eink.mirror_y = turned(0) || turned(3);
        }
        Ok(eink)
    }

    fn new(panel: Panel) -> Eink {
        let (width, height) = panel.size();
        let scale = (width / 640).max(1);
        let mut eink = Eink {
            panel,
            inputs: Vec::new(),
            swap_axes: false,
            mirror_x: false,
            mirror_y: false,
            scale,
            cols: (width / (8 * scale)) as i32,
            rows: ((height - width * 3 / 16) / (16 * scale)) as i32,
            shown: Vec::new(),
            cursor: None,
            pages: 0,
            queue: VecDeque::new(),
            shift: false,
            ctrl: false,
            alt: false,
            typing: false,
            touched: (0, 0),
        };
        eink.draw_keyboard();
        eink
    }

    /// The keyboard's top, and the width and height of a key.
    fn keyboard(&self) -> (usize, usize, usize) {
        let (width, height) = self.panel.size();
        let top = self.rows as usize * 16 * self.scale;
        (top, width / 16, (height - top) / KEYS.len())
    }

    fn draw_keyboard(&mut self) {
        let (top, key_width, key_height) = self.keyboard();
        let scale = self.scale;
        for (row, column, width, name) in keys() {
            let (x, y, width) = (column * key_width, top + row * key_height, width * key_width);
            let armed = (name == "Shift" && self.shift) || (name == "Ctrl" && self.ctrl) || (name == "Alt" && self.alt);
            let (fg, bg) = if armed { (255, 0) } else { (0, 255) };
            for py in 0..key_height {
                for px in 0..width {
                    self.panel.put(x + px, y + py, if px < scale || py < scale { 0 } else { bg });
                }
            }
            let label = if is_character(name) { &name[self.shift as usize..][..1] } else { name };
            let x = x + width.saturating_sub(label.chars().count() * 8 * scale) / 2;
            for (i, ch) in label.chars().enumerate() {
                self.panel.blit(x + i * 8 * scale, y + (key_height - 16 * scale) / 2, scale, glyph(ch), fg, bg);
            }
        }
    }

    /// A tap on a key. Shift, Ctrl and Alt stay armed until the next key.
    fn press(&mut self, name: &str) {
        match name {
            "Shift" => self.shift = !self.shift,
            "Ctrl" => self.ctrl = !self.ctrl,
            "Alt" => self.alt = !self.alt,
            _ => {
                let key = match name {
                    "Esc" => Key::Esc,
                    "Bksp" => Key::Backspace,
                    "Enter" => Key::Enter,
                    "Tab" if self.shift => Key::BackTab,
                    "Tab" => Key::Tab,
                    "Home" => Key::Home,
                    "End" => Key::End,
                    "PgUp" => Key::PgUp,
                    "PgDn" => Key::PgDn,
                    "Del" => Key::Delete,
                    "←" => Key::Left,
                    "↑" => Key::Up,
                    "↓" => Key::Down,
                    "→" => Key::Right,
                    "Space" => Key::Char(' '),
                    _ if is_character(name) => Key::Char(name.as_bytes()[self.shift as usize] as char),
                    _ => Key::F(name[1..].parse().unwrap_or(0)),
                };
                self.queue.push_back(Event::Key(KeyEvent { key, ctrl: self.ctrl, alt: self.alt, shift: self.shift }));
                if !(self.shift || self.ctrl || self.alt) {
                    return;
                }
                (self.shift, self.ctrl, self.alt) = (false, false, false);
            }
        }
        self.draw_keyboard();
        let (top, ..) = self.keyboard();
        let (width, height) = self.panel.size();
        self.panel.refresh(0, top, width, height - top, Update::Partial);
    }

    /// Draws the cells that changed and refreshes that part of the panel.
    pub fn draw(&mut self, screen: &Screen) {
        let (cell_width, cell_height) = (8 * self.scale, 16 * self.scale);
        let (mut left, mut top, mut right, mut bottom) = (usize::MAX, usize::MAX, 0, 0);
        for (i, &cell) in screen.cells.iter().enumerate() {
            let (x, y) = (i % screen.w as usize, i / screen.w as usize);
            let at = Some((x as i32, y as i32));
            if self.shown.get(i) == Some(&cell) && (screen.cursor == at) == (self.cursor == at) {
                continue;
            }
            let mut glyph = glyph(cell.ch);
            if cell.st.attr & BOLD != 0 {
                for row in glyph.iter_mut() {
                    *row |= *row >> 1;
                }
            }
            if cell.st.attr & ITALIC != 0 {
                for row in &mut glyph[..8] {
                    *row >>= 1;
                }
            }
            let (mut fg, bg) = (grey(cell.st.fg), grey(cell.st.bg));
            if fg == bg {
                fg = !bg;
                // Bright on a bar, as the letters to press with Alt are: underlined instead.
                if cell.st.fg == 15 {
                    glyph[15] = 0xff;
                }
            }
            if cell.st.attr & UNDER != 0 {
                glyph[14] = 0xff;
            }
            if cell.st.attr & STRIKE != 0 {
                glyph[8] = 0xff;
            }
            if screen.cursor == at {
                glyph[13..].fill(0xff);
            }
            self.panel.blit(x * cell_width, y * cell_height, self.scale, glyph, fg, bg);
            (left, top, right, bottom) = (left.min(x), top.min(y), right.max(x + 1), bottom.max(y + 1));
        }
        if right == 0 {
            return;
        }
        let (width, height) = ((right - left) * cell_width, (bottom - top) * cell_height);
        let whole = self.panel.size();
        let update = if self.shown.is_empty() {
            Update::Full
        } else if width * height * 10 < whole.0 * whole.1 * 6 {
            Update::Partial
        } else {
            // Every sixth update of most of the screen flashes, to clear ghosting.
            self.pages += 1;
            if self.pages % 6 == 0 {
                Update::Full
            } else {
                Update::Page
            }
        };
        self.shown.clone_from(&screen.cells);
        self.cursor = screen.cursor;
        if update == Update::Full {
            self.panel.refresh(0, 0, whole.0, whole.1, update);
        } else {
            self.panel.refresh(left * cell_width, top * cell_height, width, height, update);
        }
    }

    /// Queues the events for a touch, given the largest coordinates of its touch screen, or
    /// for a button.
    fn handle(&mut self, input: Input, (mut max_x, mut max_y): (i32, i32)) {
        let plain = |key| Event::Key(KeyEvent::plain(key));
        match input {
            // There is no suspend: sleeping means leaving, through File, Exit, which asks
            // about files that were not saved.
            Input::Button(input::KEY_POWER | input::KEY_F1 | input::KEY_H) => {
                let alt_f = Event::Key(KeyEvent { alt: true, ..KeyEvent::plain(Key::Char('f')) });
                self.queue.extend([plain(Key::Esc), plain(Key::Esc), plain(Key::Esc), alt_f, plain(Key::Char('x'))]);
            }
            Input::Button(input::KEY_PAGE_BACK | input::KEY_PAGEUP) => self.queue.push_back(plain(Key::PgUp)),
            Input::Button(input::KEY_PAGE_FORWARD | input::KEY_PAGEDOWN) => self.queue.push_back(plain(Key::PgDn)),
            Input::Button(_) => {}
            Input::Touch(kind, mut x, mut y) => {
                if self.swap_axes {
                    (x, y) = (y, x);
                    (max_x, max_y) = (max_y, max_x);
                }
                if self.mirror_x {
                    x = max_x - x;
                }
                if self.mirror_y {
                    y = max_y - y;
                }
                // Some panels report a finer grid than the screen has pixels.
                let scale = |value: i32, max: i32, size: usize| (value.max(0) as usize * (size - 1) / max as usize).min(size - 1);
                let (x, y) = (scale(x, max_x, self.panel.width), scale(y, max_y, self.panel.height));
                let (x, y) = match self.panel.turns {
                    1 => (y, self.panel.width - 1 - x),
                    2 => (self.panel.width - 1 - x, self.panel.height - 1 - y),
                    3 => (self.panel.height - 1 - y, x),
                    _ => (x, y),
                };
                let (top, key_width, key_height) = self.keyboard();
                if kind == MouseKind::Down {
                    self.typing = y >= top;
                    let at = (y.saturating_sub(top) / key_height, x / key_width);
                    if let Some((.., name)) = keys().find(|&(row, column, width, _)| self.typing && row == at.0 && (column..column + width).contains(&at.1)) {
                        self.press(name);
                    }
                }
                let cell = ((x / (8 * self.scale)) as i32, (y / (16 * self.scale)) as i32);
                let cell = (cell.0.min(self.cols - 1), cell.1.min(self.rows - 1));
                if self.typing || (kind == MouseKind::Drag && cell == self.touched) {
                    return;
                }
                self.touched = cell;
                self.queue.push_back(Event::Mouse(MouseEvent { x: cell.0, y: cell.1, kind, double: false }));
            }
        }
    }

    /// Waits up to `timeout` for a touch or a button. `None` for a screen in memory, which
    /// has neither.
    pub fn read_event(&mut self, timeout: Duration) -> Option<Event> {
        self.panel.fb.as_ref()?;
        if self.queue.is_empty() {
            for (input, max) in input::wait(&mut self.inputs, timeout) {
                self.handle(input, max);
            }
        }
        Some(self.queue.pop_front().unwrap_or(Event::Tick))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taps_become_keys_and_clicks() {
        let mut panel = Panel::in_memory(1072, 1448);
        panel.turns = 1;
        let mut eink = Eink::new(panel);
        assert_eq!((eink.cols, eink.rows), (90, 25));
        // The picture's top is at the right edge of this touch screen.
        let mut tap = |x: i32, y: i32| {
            eink.handle(Input::Touch(MouseKind::Down, 1071 - y, x), (1071, 1447));
            eink.handle(Input::Touch(MouseKind::Up, 1071 - y, x), (1071, 1447));
        };
        tap(135, 1043);
        tap(405, 989);
        tap(100, 40);
        eink.handle(Input::Button(input::KEY_PAGE_FORWARD), (0, 0));
        let mouse = |kind| Event::Mouse(MouseEvent { x: 6, y: 1, kind, double: false });
        let alt_f = Event::Key(KeyEvent { alt: true, ..KeyEvent::plain(Key::Char('f')) });
        assert_eq!(eink.queue, [alt_f, mouse(MouseKind::Down), mouse(MouseKind::Up), Event::Key(KeyEvent::plain(Key::PgDn))]);
    }
}
