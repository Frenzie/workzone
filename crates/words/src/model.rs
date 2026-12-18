//! The document model: styled characters grouped into formatted paragraphs,
//! plus the low-level operations that cut, join and splice them.

use crate::layout::Layout;

// ---- character style bits ----
pub const ST_BOLD: u8 = 1;
pub const ST_UNDER: u8 = 2;
pub const ST_ITALIC: u8 = 4;
pub const ST_STRIKE: u8 = 8;
pub const ST_SUPER: u8 = 16;
pub const ST_SUB: u8 = 32;

// ---- special characters stored inside the text ----
/// Manual line break ("end-of-line mark").
pub const LINE_BREAK: char = '\u{000B}';
/// Manual page break.
pub const PAGE_BREAK: char = '\u{000C}';
pub const TAB: char = '\t';
/// Non-breaking space.
pub const NBSP: char = '\u{00A0}';
/// Print codes, expanded when printing.
pub const CODE_PAGE: char = '\u{E001}';
pub const CODE_FILE: char = '\u{E002}';
pub const CODE_DATE: char = '\u{E003}';
pub const CODE_TIME: char = '\u{E004}';
/// Footnote reference; its text lives in `Para::notes`.
pub const NOTE_MARK: char = '\u{E005}';

/// Columns per inch on screen and on paper.
pub const CPI: f64 = 10.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Ch {
    pub c: char,
    pub st: u8,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct Pos {
    pub p: usize,
    pub o: usize,
}

impl Pos {
    pub const fn new(p: usize, o: usize) -> Pos {
        Pos { p, o }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    Left,
    Center,
    Right,
    Justified,
}

impl Align {
    pub fn code(self) -> char {
        match self {
            Align::Left => 'L',
            Align::Center => 'C',
            Align::Right => 'R',
            Align::Justified => 'J',
        }
    }
    pub fn from_code(c: char) -> Align {
        match c.to_ascii_uppercase() {
            'C' => Align::Center,
            'R' => Align::Right,
            'J' => Align::Justified,
            _ => Align::Left,
        }
    }
    pub fn index(self) -> usize {
        match self {
            Align::Left => 0,
            Align::Center => 1,
            Align::Right => 2,
            Align::Justified => 3,
        }
    }
    pub fn from_index(i: usize) -> Align {
        match i {
            1 => Align::Center,
            2 => Align::Right,
            3 => Align::Justified,
            _ => Align::Left,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TabAlign {
    Left,
    Center,
    Right,
    Decimal,
}

impl TabAlign {
    pub fn code(self) -> char {
        match self {
            TabAlign::Left => 'L',
            TabAlign::Center => 'C',
            TabAlign::Right => 'R',
            TabAlign::Decimal => 'D',
        }
    }
    pub fn from_code(c: char) -> TabAlign {
        match c.to_ascii_uppercase() {
            'C' => TabAlign::Center,
            'R' => TabAlign::Right,
            'D' => TabAlign::Decimal,
            _ => TabAlign::Left,
        }
    }
    pub fn index(self) -> usize {
        match self {
            TabAlign::Left => 0,
            TabAlign::Center => 1,
            TabAlign::Right => 2,
            TabAlign::Decimal => 3,
        }
    }
    pub fn from_index(i: usize) -> TabAlign {
        match i {
            1 => TabAlign::Center,
            2 => TabAlign::Right,
            3 => TabAlign::Decimal,
            _ => TabAlign::Left,
        }
    }
}

/// The leader characters a tab stop may use (` ` = none).
pub const LEADERS: [char; 5] = [' ', '.', '-', '_', '='];

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TabStop {
    /// Distance from the left margin in inches.
    pub pos: f64,
    pub align: TabAlign,
    /// One of `LEADERS`.
    pub leader: char,
}

pub const B_TOP: u8 = 1;
pub const B_BOTTOM: u8 = 2;
pub const B_LEFT: u8 = 4;
pub const B_RIGHT: u8 = 8;
pub const B_OUTLINE: u8 = 15;

#[derive(Clone, PartialEq, Debug)]
pub struct ParaFmt {
    pub align: Align,
    /// Indents in inches; `first` is relative to `left` (negative = hanging indent).
    pub left: f64,
    pub first: f64,
    pub right: f64,
    /// Line spacing in lines (1 = single).
    pub spacing: f64,
    /// Blank lines before and after the paragraph.
    pub before: f64,
    pub after: f64,
    pub tabs: Vec<TabStop>,
    pub keep_together: bool,
    pub keep_next: bool,
    pub borders: u8,
}

impl Default for ParaFmt {
    fn default() -> Self {
        ParaFmt {
            align: Align::Left,
            left: 0.0,
            first: 0.0,
            right: 0.0,
            spacing: 1.0,
            before: 0.0,
            after: 0.0,
            tabs: Vec::new(),
            keep_together: false,
            keep_next: false,
            borders: 0,
        }
    }
}

impl ParaFmt {
    /// Add a tab stop, replacing one at (nearly) the same position; keeps the list sorted.
    pub fn set_tab(&mut self, t: TabStop) {
        self.tabs.retain(|x| (x.pos - t.pos).abs() >= 0.05);
        self.tabs.push(t);
        self.tabs.sort_by(|a, b| a.pos.partial_cmp(&b.pos).unwrap_or(std::cmp::Ordering::Equal));
    }
    /// Remove the stop at (nearly) `pos`. Returns true if one was removed.
    pub fn clear_tab(&mut self, pos: f64) -> bool {
        let n = self.tabs.len();
        self.tabs.retain(|x| (x.pos - pos).abs() >= 0.05);
        self.tabs.len() != n
    }
}

#[derive(Debug)]
pub struct Para {
    pub text: Vec<Ch>,
    pub fmt: ParaFmt,
    /// Bookmarks: (name, character offset).
    pub marks: Vec<(String, usize)>,
    /// Footnote texts, one for each `NOTE_MARK` in `text`, in order.
    pub notes: Vec<String>,
    /// Cached line layout; `None` after any change.
    pub lay: Option<Layout>,
}

impl Clone for Para {
    /// Copies never carry the layout cache.
    fn clone(&self) -> Para {
        Para { text: self.text.clone(), fmt: self.fmt.clone(), marks: self.marks.clone(), notes: self.notes.clone(), lay: None }
    }
}

impl PartialEq for Para {
    fn eq(&self, o: &Para) -> bool {
        self.text == o.text && self.fmt == o.fmt && self.marks == o.marks && self.notes == o.notes
    }
}

impl Para {
    pub fn new(fmt: ParaFmt) -> Para {
        Para { text: Vec::new(), fmt, marks: Vec::new(), notes: Vec::new(), lay: None }
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    /// Number of footnote marks in `text[a..b]`.
    pub fn note_count(&self, a: usize, b: usize) -> usize {
        let b = b.min(self.text.len());
        let a = a.min(b);
        self.text[a..b].iter().filter(|c| c.c == NOTE_MARK).count()
    }

    /// Make `notes` match the number of footnote marks (after loading or odd edits).
    pub fn fix_notes(&mut self) {
        let n = self.note_count(0, self.text.len());
        self.notes.resize(n, String::new());
        let len = self.text.len();
        for m in &mut self.marks {
            m.1 = m.1.min(len);
        }
    }

    /// A copy of `text[a..b]` with its footnotes (bookmarks are not copied).
    pub fn slice(&self, a: usize, b: usize) -> Para {
        let b = b.min(self.text.len());
        let a = a.min(b);
        let n0 = self.note_count(0, a);
        let n1 = n0 + self.note_count(a, b);
        let notes = self.notes.get(n0..n1.min(self.notes.len())).map(|s| s.to_vec()).unwrap_or_default();
        let mut p = Para { text: self.text[a..b].to_vec(), fmt: self.fmt.clone(), marks: Vec::new(), notes, lay: None };
        p.fix_notes();
        p
    }

    /// Remove `text[a..b]` and the footnotes that belong to it.
    pub fn remove(&mut self, a: usize, b: usize) {
        let b = b.min(self.text.len());
        let a = a.min(b);
        if a == b {
            return;
        }
        let n0 = self.note_count(0, a);
        let n1 = (n0 + self.note_count(a, b)).min(self.notes.len());
        if n0 < n1 {
            self.notes.drain(n0..n1);
        }
        self.text.drain(a..b);
        for m in &mut self.marks {
            if m.1 >= b {
                m.1 -= b - a;
            } else if m.1 > a {
                m.1 = a;
            }
        }
        self.lay = None;
    }

    /// Insert plain styled characters (never footnote marks) at `at`.
    pub fn insert(&mut self, at: usize, chars: &[Ch]) {
        let at = at.min(self.text.len());
        self.text.splice(at..at, chars.iter().copied().filter(|c| c.c != NOTE_MARK));
        let added = chars.iter().filter(|c| c.c != NOTE_MARK).count();
        for m in &mut self.marks {
            if m.1 > at {
                m.1 += added;
            }
        }
        self.lay = None;
    }

    /// Insert another paragraph's text (with its footnotes) at `at`.
    pub fn insert_para(&mut self, at: usize, other: Para) {
        let at = at.min(self.text.len());
        let ni = self.note_count(0, at).min(self.notes.len());
        let added = other.text.len();
        self.notes.splice(ni..ni, other.notes);
        self.text.splice(at..at, other.text);
        for m in &mut self.marks {
            if m.1 > at {
                m.1 += added;
            }
        }
        self.fix_notes();
        self.lay = None;
    }

    /// Cut the paragraph in two at `at`; returns the tail (same format).
    pub fn split_off(&mut self, at: usize) -> Para {
        let at = at.min(self.text.len());
        let ni = self.note_count(0, at).min(self.notes.len());
        let text = self.text.split_off(at);
        let notes = self.notes.split_off(ni);
        let mut marks = Vec::new();
        let mut keep = Vec::new();
        for m in self.marks.drain(..) {
            if m.1 > at {
                marks.push((m.0, m.1 - at));
            } else {
                keep.push(m);
            }
        }
        self.marks = keep;
        self.lay = None;
        Para { text, fmt: self.fmt.clone(), marks, notes, lay: None }
    }

    /// Join `other` onto the end (its format is dropped).
    pub fn append(&mut self, other: Para) {
        let base = self.text.len();
        self.text.extend(other.text);
        self.notes.extend(other.notes);
        self.marks.extend(other.marks.into_iter().map(|(n, o)| (n, o + base)));
        self.lay = None;
    }

    pub fn plain(&self) -> String {
        let mut s = String::new();
        for c in &self.text {
            push_plain(&mut s, c.c);
        }
        s
    }
}

/// Append the plain-text form of one document character.
pub fn push_plain(s: &mut String, c: char) {
    match c {
        LINE_BREAK => s.push('\n'),
        CODE_PAGE => s.push_str("*page*"),
        CODE_FILE => s.push_str("*file*"),
        CODE_DATE => s.push_str("*date*"),
        CODE_TIME => s.push_str("*time*"),
        NOTE_MARK => {}
        c => s.push(c),
    }
}

/// Plain text of a run of paragraphs, one line each.
pub fn text_of(paras: &[Para]) -> String {
    let mut s = String::new();
    for (i, p) in paras.iter().enumerate() {
        if i > 0 {
            s.push('\n');
        }
        for c in &p.text {
            push_plain(&mut s, c.c);
        }
    }
    s
}

/// Turn plain text into paragraphs that all use `fmt` and style `st`.
pub fn paras_from_text(s: &str, st: u8, fmt: &ParaFmt) -> Vec<Para> {
    let mut out = Vec::new();
    for line in s.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let mut p = Para::new(fmt.clone());
        for c in line.chars() {
            let keep = match c {
                TAB | PAGE_BREAK => true,
                c if (c as u32) < 32 || c == '\u{7f}' => false,
                c if ('\u{E000}'..='\u{F8FF}').contains(&c) => false,
                _ => true,
            };
            if keep {
                p.text.push(Ch { c, st });
            }
        }
        out.push(p);
    }
    if out.is_empty() {
        out.push(Para::new(fmt.clone()));
    }
    out
}

pub fn clamp_pos(paras: &[Para], pos: Pos) -> Pos {
    if paras.is_empty() {
        return Pos::new(0, 0);
    }
    let p = pos.p.min(paras.len() - 1);
    let o = if p == pos.p { pos.o.min(paras[p].len()) } else { paras[p].len() };
    Pos::new(p, o)
}

/// Copy the text between two positions as a fragment: a list of paragraphs whose
/// first and last entries are partial.
pub fn slice(paras: &[Para], a: Pos, b: Pos) -> Vec<Para> {
    let a = clamp_pos(paras, a);
    let b = clamp_pos(paras, b);
    if paras.is_empty() || b <= a {
        return Vec::new();
    }
    if a.p == b.p {
        return vec![paras[a.p].slice(a.o, b.o)];
    }
    let mut out = Vec::with_capacity(b.p - a.p + 1);
    out.push(paras[a.p].slice(a.o, paras[a.p].len()));
    for p in &paras[a.p + 1..b.p] {
        let mut c = p.clone();
        c.marks.clear();
        out.push(c);
    }
    out.push(paras[b.p].slice(0, b.o));
    out
}

/// Delete the text between two positions, joining the paragraphs at the seam.
pub fn delete(paras: &mut Vec<Para>, a: Pos, b: Pos) {
    let a = clamp_pos(paras, a);
    let b = clamp_pos(paras, b);
    if paras.is_empty() || b <= a {
        return;
    }
    if a.p == b.p {
        paras[a.p].remove(a.o, b.o);
        return;
    }
    let tail = paras[b.p].split_off(b.o);
    let len = paras[a.p].len();
    paras[a.p].remove(a.o, len);
    if a.o == 0 {
        // nothing of the first paragraph is left: the survivor keeps the last one's format
        paras[a.p].fmt = paras[b.p].fmt.clone();
    }
    // bookmarks inside the deleted text collapse to the seam
    let mut moved: Vec<(String, usize)> = Vec::new();
    for p in paras.drain(a.p + 1..=b.p) {
        moved.extend(p.marks.into_iter().map(|(n, _)| (n, a.o)));
    }
    paras[a.p].marks.extend(moved);
    paras[a.p].append(tail);
}

/// Insert a fragment at `at`; returns the position just after the inserted text.
pub fn insert(paras: &mut Vec<Para>, at: Pos, mut frag: Vec<Para>) -> Pos {
    if paras.is_empty() {
        paras.push(Para::new(ParaFmt::default()));
    }
    let at = clamp_pos(paras, at);
    if frag.is_empty() {
        return at;
    }
    if frag.len() == 1 {
        let f = frag.pop().unwrap();
        let n = f.len();
        paras[at.p].insert_para(at.o, f);
        return Pos::new(at.p, at.o + n);
    }
    let tail = paras[at.p].split_off(at.o);
    let orig_fmt = paras[at.p].fmt.clone();
    let mut it = frag.into_iter();
    let first = it.next().unwrap();
    paras[at.p].fmt = first.fmt.clone();
    paras[at.p].append(first);
    let mut rest: Vec<Para> = it.collect();
    let cnt = rest.len();
    let mut end_o = 0;
    if let Some(last) = rest.last_mut() {
        end_o = last.len();
        last.fmt = orig_fmt;
        last.append(tail);
    }
    paras.splice(at.p + 1..at.p + 1, rest);
    Pos::new(at.p + cnt, end_o)
}

/// Where position `q` ends up after the text `a..b` has been deleted.
pub fn adjust_after_delete(q: Pos, a: Pos, b: Pos) -> Pos {
    if q <= a {
        q
    } else if q < b {
        a
    } else if q.p == b.p {
        Pos::new(a.p, a.o + (q.o - b.o))
    } else {
        Pos::new(q.p - (b.p - a.p), q.o)
    }
}

pub fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '\'' || c == '_'
}
