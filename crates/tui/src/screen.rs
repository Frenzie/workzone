//! Character-cell screen buffer with the 16-colour text-mode palette.

pub const BOLD: u8 = 1;
pub const UNDER: u8 = 2;
pub const ITALIC: u8 = 4;
pub const STRIKE: u8 = 8;

/// The 16 colours the original programs into the display for its colour set, as RGB.
pub const PALETTE: [(u8, u8, u8); 16] = [
    (0x00, 0x00, 0x00),
    (0x00, 0x00, 0xBE),
    (0x00, 0xC6, 0xC6),
    (0x00, 0xB2, 0xB2),
    (0xD6, 0x00, 0x00),
    (0x24, 0x71, 0xBE),
    (0x24, 0x71, 0xE6),
    (0xB2, 0xB2, 0xB2),
    (0x6D, 0x6D, 0x6D),
    (0x81, 0x81, 0xFF),
    (0x59, 0x7D, 0x7D),
    (0x4C, 0x59, 0x5D),
    (0x4C, 0x59, 0x5D),
    (0xCE, 0x89, 0xE6),
    (0xEA, 0xEA, 0x95),
    (0xFF, 0xFF, 0xFF),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Style {
    pub fg: u8,
    pub bg: u8,
    pub attr: u8,
}

impl Style {
    pub const fn new(fg: u8, bg: u8) -> Style {
        Style { fg, bg, attr: 0 }
    }
    /// Build from a classic attribute byte (high nibble background, low nibble foreground).
    pub const fn dos(b: u8) -> Style {
        Style { fg: b & 15, bg: (b >> 4) & 15, attr: 0 }
    }
    pub const fn with(self, attr: u8) -> Style {
        Style { fg: self.fg, bg: self.bg, attr: self.attr | attr }
    }
    pub const fn reversed(self) -> Style {
        Style { fg: self.bg, bg: self.fg, attr: self.attr }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cell {
    pub ch: char,
    pub st: Style,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn inset(&self, d: i32) -> Rect {
        Rect::new(self.x + d, self.y + d, (self.w - 2 * d).max(0), (self.h - 2 * d).max(0))
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        let r = self.right().min(o.right());
        let b = self.bottom().min(o.bottom());
        Rect::new(x, y, (r - x).max(0), (b - y).max(0))
    }
}

pub struct Screen {
    pub w: i32,
    pub h: i32,
    pub cells: Vec<Cell>,
    /// Where the hardware cursor should be shown (None = hidden).
    pub cursor: Option<(i32, i32)>,
    clip: Rect,
}

const BLANK: Cell = Cell { ch: ' ', st: Style::new(7, 0) };

/// Display width helper: every char is treated as one cell; control chars become spaces.
fn clean(ch: char) -> char {
    if (ch as u32) < 32 || ch == '\u{7f}' {
        ' '
    } else {
        ch
    }
}

impl Screen {
    pub fn new(w: i32, h: i32) -> Screen {
        Screen { w, h, cells: vec![BLANK; (w * h).max(0) as usize], cursor: None, clip: Rect::new(0, 0, w, h) }
    }
    pub fn resize(&mut self, w: i32, h: i32) {
        self.w = w;
        self.h = h;
        self.cells = vec![BLANK; (w * h).max(0) as usize];
        self.clip = Rect::new(0, 0, w, h);
    }
    pub fn area(&self) -> Rect {
        Rect::new(0, 0, self.w, self.h)
    }
    /// Restrict drawing to a rectangle; returns the previous clip so it can be restored.
    pub fn set_clip(&mut self, r: Rect) -> Rect {
        let old = self.clip;
        self.clip = r.intersect(&self.area());
        old
    }
    pub fn reset_clip(&mut self) {
        self.clip = self.area();
    }
    pub fn clip(&self) -> Rect {
        self.clip
    }
    pub fn get(&self, x: i32, y: i32) -> Cell {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            BLANK
        } else {
            self.cells[(y * self.w + x) as usize]
        }
    }
    pub fn put(&mut self, x: i32, y: i32, ch: char, st: Style) {
        if self.clip.contains(x, y) {
            self.cells[(y * self.w + x) as usize] = Cell { ch: clean(ch), st };
        }
    }
    /// Print a string; returns the x after the last character.
    pub fn print(&mut self, x: i32, y: i32, s: &str, st: Style) -> i32 {
        let mut cx = x;
        for ch in s.chars() {
            self.put(cx, y, ch, st);
            cx += 1;
        }
        cx
    }
    /// Print at most `max` characters, padding with spaces up to `max`.
    pub fn print_pad(&mut self, x: i32, y: i32, s: &str, max: i32, st: Style) {
        let mut n = 0;
        for ch in s.chars() {
            if n >= max {
                break;
            }
            self.put(x + n, y, ch, st);
            n += 1;
        }
        while n < max {
            self.put(x + n, y, ' ', st);
            n += 1;
        }
    }
    /// Print text where `~` marks the next character as the hot letter (drawn in `hot`).
    /// Returns the x after the last character.
    pub fn print_hot(&mut self, x: i32, y: i32, s: &str, st: Style, hot: Style) -> i32 {
        let mut cx = x;
        let mut next_hot = false;
        for ch in s.chars() {
            if ch == '~' && !next_hot {
                next_hot = true;
                continue;
            }
            self.put(cx, y, ch, if next_hot { hot } else { st });
            next_hot = false;
            cx += 1;
        }
        cx
    }
    pub fn fill(&mut self, r: Rect, ch: char, st: Style) {
        for y in r.y..r.bottom() {
            for x in r.x..r.right() {
                self.put(x, y, ch, st);
            }
        }
    }
    /// Change only the colours of a region, keeping the characters.
    pub fn recolor(&mut self, r: Rect, st: Style) {
        for y in r.y..r.bottom() {
            for x in r.x..r.right() {
                if self.clip.contains(x, y) {
                    let i = (y * self.w + x) as usize;
                    let a = self.cells[i].st.attr;
                    self.cells[i].st = Style { fg: st.fg, bg: st.bg, attr: a | st.attr };
                }
            }
        }
    }
    pub fn hline(&mut self, x: i32, y: i32, w: i32, ch: char, st: Style) {
        for i in 0..w {
            self.put(x + i, y, ch, st);
        }
    }
    pub fn vline(&mut self, x: i32, y: i32, h: i32, ch: char, st: Style) {
        for i in 0..h {
            self.put(x, y + i, ch, st);
        }
    }
    /// Draw a box outline. `double` selects double-line characters.
    pub fn frame(&mut self, r: Rect, st: Style, double: bool) {
        if r.w < 2 || r.h < 2 {
            return;
        }
        let (h, v, tl, tr, bl, br) =
            if double { ('═', '║', '╔', '╗', '╚', '╝') } else { ('─', '│', '┌', '┐', '└', '┘') };
        self.hline(r.x + 1, r.y, r.w - 2, h, st);
        self.hline(r.x + 1, r.bottom() - 1, r.w - 2, h, st);
        self.vline(r.x, r.y + 1, r.h - 2, v, st);
        self.vline(r.right() - 1, r.y + 1, r.h - 2, v, st);
        self.put(r.x, r.y, tl, st);
        self.put(r.right() - 1, r.y, tr, st);
        self.put(r.x, r.bottom() - 1, bl, st);
        self.put(r.right() - 1, r.bottom() - 1, br, st);
    }
    /// Darken the cells to the right of and below a box, like a drop shadow.
    pub fn shadow(&mut self, r: Rect) {
        let sh = Style::new(8, 0);
        for y in r.y + 1..r.bottom() + 1 {
            for x in r.right()..r.right() + 2 {
                if self.clip.contains(x, y) {
                    let i = (y * self.w + x) as usize;
                    self.cells[i].st = sh;
                }
            }
        }
        for x in r.x + 2..r.right() + 2 {
            let y = r.bottom();
            if self.clip.contains(x, y) {
                let i = (y * self.w + x) as usize;
                self.cells[i].st = sh;
            }
        }
    }
    pub fn save(&self, r: Rect) -> Vec<Cell> {
        let mut v = Vec::with_capacity((r.w * r.h).max(0) as usize);
        for y in r.y..r.bottom() {
            for x in r.x..r.right() {
                v.push(self.get(x, y));
            }
        }
        v
    }
    pub fn restore(&mut self, r: Rect, saved: &[Cell]) {
        let mut i = 0;
        for y in r.y..r.bottom() {
            for x in r.x..r.right() {
                if i < saved.len() && x >= 0 && y >= 0 && x < self.w && y < self.h {
                    self.cells[(y * self.w + x) as usize] = saved[i];
                }
                i += 1;
            }
        }
    }
}

/// Length of a label once the `~` hot-letter markers are removed.
pub fn hot_len(s: &str) -> i32 {
    s.chars().filter(|&c| c != '~').count() as i32
}

/// The hot letter of a `~`-marked label, lower-cased.
pub fn hot_char(s: &str) -> Option<char> {
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '~' {
            return it.next().map(|c| c.to_ascii_lowercase());
        }
    }
    None
}

/// Remove the `~` markers from a label.
pub fn strip_hot(s: &str) -> String {
    s.chars().filter(|&c| c != '~').collect()
}
