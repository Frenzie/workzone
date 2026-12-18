//! Line layout: wraps one paragraph into display rows, placing every character
//! on a column (tabs, alignment and justification included).

use crate::model::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RowKind {
    Text,
    /// Empty row produced by line spacing or space before/after.
    Blank,
    /// The dotted line of a manual page break.
    PageBreak,
    BorderTop,
    BorderBottom,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub kind: RowKind,
    /// Character range of the paragraph shown on this row.
    pub start: usize,
    pub end: usize,
    /// Column of each character in `start..end`, plus the column after the last one.
    pub xs: Vec<u16>,
    /// Tabs that are filled with a leader character: (character index, leader).
    pub leaders: Vec<(usize, char)>,
    /// Row lies inside the paragraph's border box (side bars are drawn).
    pub boxed: bool,
    /// The cursor may sit at `end` on this row (last row, or the row before a page break).
    pub open_end: bool,
}

impl Line {
    fn filler(kind: RowKind, at: usize, boxed: bool) -> Line {
        Line { kind, start: at, end: at, xs: Vec::new(), leaders: Vec::new(), boxed, open_end: false }
    }
    pub fn is_cursor_row(&self) -> bool {
        matches!(self.kind, RowKind::Text | RowKind::PageBreak)
    }
    /// Last offset the cursor can have on this row.
    pub fn max_o(&self) -> usize {
        if self.open_end || self.end == self.start {
            self.end
        } else {
            self.end - 1
        }
    }
    pub fn x_of(&self, o: usize) -> i64 {
        if self.xs.is_empty() {
            return 0;
        }
        let k = o.saturating_sub(self.start).min(self.xs.len() - 1);
        self.xs[k] as i64
    }
    pub fn end_x(&self) -> i64 {
        self.xs.last().copied().unwrap_or(0) as i64
    }
    /// The character offset whose cell contains column `x`.
    pub fn pos_at_x(&self, x: i64) -> usize {
        if self.kind != RowKind::Text {
            return self.start;
        }
        let cnt = self.end - self.start;
        let mut k = 0;
        while k < cnt && k + 1 < self.xs.len() && (self.xs[k + 1] as i64) <= x {
            k += 1;
        }
        (self.start + k).min(self.max_o())
    }
}

#[derive(Clone, Debug)]
pub struct Layout {
    pub lines: Vec<Line>,
    /// Contains a manual page break row.
    pub has_break: bool,
    /// Columns of the left/right border bars.
    pub box_l: Option<u16>,
    pub box_r: Option<u16>,
    /// Horizontal extent used for top/bottom border rows.
    pub left: u16,
    pub right: u16,
}

impl Layout {
    pub fn empty() -> Layout {
        Layout {
            lines: vec![Line { kind: RowKind::Text, start: 0, end: 0, xs: vec![0], leaders: Vec::new(), boxed: false, open_end: true }],
            has_break: false,
            box_l: None,
            box_r: None,
            left: 0,
            right: 0,
        }
    }

    /// The row and column where the cursor at offset `o` is shown.
    pub fn locate(&self, o: usize) -> (usize, i64) {
        let mut last = None;
        for (i, l) in self.lines.iter().enumerate() {
            if !l.is_cursor_row() {
                continue;
            }
            if (o >= l.start && o < l.end) || (o == l.end && l.open_end) {
                return (i, l.x_of(o));
            }
            last = Some(i);
        }
        match last {
            Some(i) => (i, self.lines[i].end_x()),
            None => (0, 0),
        }
    }
}

pub struct Cfg {
    /// Columns between the page margins (or the window width when wrapping for the screen).
    pub width: usize,
    /// Default tab spacing in inches.
    pub default_tab: f64,
    /// Footnote texts are shown in line.
    pub show_notes: bool,
}

pub fn cols(inches: f64) -> i64 {
    (inches * CPI).round() as i64
}

/// How a footnote looks when shown in line.
pub fn note_display(text: &str) -> String {
    let mut s = String::from("[");
    for (i, c) in text.chars().enumerate() {
        if i >= 38 {
            s.push('…');
            break;
        }
        s.push(c);
    }
    s.push(']');
    s
}

#[derive(PartialEq)]
enum End {
    Para,
    Wrap,
    Break,
    Page,
}

fn clamp16(v: i64) -> u16 {
    v.clamp(0, 60000) as u16
}

pub fn layout_para(text: &[Ch], notes: &[String], fmt: &ParaFmt, cfg: &Cfg) -> Layout {
    let n = text.len();
    let width = cfg.width.max(10) as i64;
    let mut left = cols(fmt.left).clamp(0, width - 4);
    let mut right = width - cols(fmt.right).max(0);
    let (outer_l, outer_r) = (left, right.max(left + 4));
    let mut box_l = None;
    let mut box_r = None;
    if fmt.borders & B_LEFT != 0 {
        box_l = Some(clamp16(left));
        left += 2;
    }
    if fmt.borders & B_RIGHT != 0 {
        box_r = Some(clamp16(right.max(left + 6) - 1));
        right -= 2;
    }
    if right < left + 4 {
        right = left + 4;
    }
    let first = (left + cols(fmt.first)).clamp(0, right - 2);
    let dt = cols(cfg.default_tab).max(1);
    let mut stops: Vec<(i64, TabAlign, char)> = fmt.tabs.iter().map(|t| (cols(t.pos), t.align, t.leader)).collect();
    stops.sort_by_key(|s| s.0);

    // display width of every character (tabs are worked out on the fly)
    let mut widths: Vec<i64> = Vec::with_capacity(n);
    let mut ni = 0;
    for ch in text {
        widths.push(match ch.c {
            CODE_PAGE | CODE_FILE | CODE_DATE | CODE_TIME => 6,
            NOTE_MARK => {
                let w = if cfg.show_notes { note_display(notes.get(ni).map(|s| s.as_str()).unwrap_or("")).chars().count() as i64 } else { 1 };
                ni += 1;
                w
            }
            _ => 1,
        });
    }

    let mut lines: Vec<Line> = Vec::new();
    let mut has_break = false;
    let boxed = fmt.borders & (B_LEFT | B_RIGHT) != 0;
    let before = fmt.before.clamp(0.0, 60.0).round() as usize;
    for _ in 0..before {
        lines.push(Line::filler(RowKind::Blank, 0, false));
    }
    if fmt.borders & B_TOP != 0 {
        lines.push(Line::filler(RowKind::BorderTop, 0, boxed));
    }
    let spacing = if fmt.spacing.is_finite() && fmt.spacing >= 0.5 { fmt.spacing.min(20.0) } else { 1.0 };
    let mut s = 0usize;
    let mut first_line = true;
    let mut tl = 0usize;
    loop {
        if s < n && text[s].c == PAGE_BREAK {
            lines.push(Line { kind: RowKind::PageBreak, start: s, end: s + 1, xs: vec![0, 1], leaders: Vec::new(), boxed: false, open_end: s + 1 >= n });
            has_break = true;
            s += 1;
            if s >= n {
                break;
            }
            continue;
        }
        let x0 = if first_line { first } else { left };
        let mut x = x0;
        let mut i = s;
        let mut xs: Vec<i64> = Vec::new();
        let mut leaders: Vec<(usize, char)> = Vec::new();
        let mut brk: Option<usize> = None;
        let ended;
        let end_x;
        loop {
            if i >= n {
                ended = End::Para;
                end_x = x;
                break;
            }
            let c = text[i].c;
            if c == PAGE_BREAK {
                ended = End::Page;
                end_x = x;
                break;
            }
            if c == LINE_BREAK {
                xs.push(x);
                i += 1;
                ended = End::Break;
                end_x = x + 1;
                break;
            }
            if c == ' ' {
                // spaces never start a new line; they hang past the right edge
                xs.push(x);
                x += 1;
                i += 1;
                brk = Some(i);
                continue;
            }
            let mut w = widths[i];
            let mut leader = ' ';
            if c == TAB {
                // find the stop this tab runs to
                let mut stop: Option<(i64, TabAlign, char)> = stops.iter().copied().find(|st| st.0 > x);
                if first_line && x < left {
                    // the left indent acts as a stop on a hanging first line
                    if stop.map(|st| st.0 > left).unwrap_or(true) {
                        stop = Some((left, TabAlign::Left, ' '));
                    }
                }
                let (sx, al, ld) = stop.unwrap_or(((x / dt + 1) * dt, TabAlign::Left, ' '));
                leader = ld;
                w = match al {
                    TabAlign::Left => sx - x,
                    _ => {
                        // measure the text that follows, up to the next tab or line end
                        let mut seg = 0;
                        let mut dec: Option<i64> = None;
                        let mut j = i + 1;
                        while j < n && !matches!(text[j].c, TAB | LINE_BREAK | PAGE_BREAK) {
                            if text[j].c == '.' && dec.is_none() {
                                dec = Some(seg);
                            }
                            seg += widths[j];
                            j += 1;
                        }
                        match al {
                            TabAlign::Right => sx - x - seg,
                            TabAlign::Center => sx - x - seg / 2,
                            _ => sx - x - dec.unwrap_or(seg),
                        }
                    }
                }
                .max(1);
            }
            if x + w > right && i > s {
                let e = match brk {
                    Some(b) if b > s => b,
                    _ => i,
                };
                let ex = if e == i { x } else { xs[e - s] };
                xs.truncate(e - s);
                leaders.retain(|l| l.0 < e);
                i = e;
                ended = End::Wrap;
                end_x = ex;
                break;
            }
            xs.push(x);
            if leader != ' ' {
                leaders.push((i, leader));
            }
            x += w;
            i += 1;
            // a line may also be broken after a tab, or after a hyphen inside a word
            if c == TAB || (c == '-' && i >= 2 && i < n && text[i - 2].c.is_alphanumeric() && text[i].c.is_alphabetic()) {
                brk = Some(i);
            }
        }
        xs.push(end_x);
        let e = i;
        align_line(text, s, e, &mut xs, right, fmt.align, ended == End::Wrap);
        // spaces hanging off the end of a line pile up at the right edge instead of
        // running on past it
        let mut vis = e;
        while vis > s && matches!(text[vis - 1].c, ' ' | LINE_BREAK) {
            vis -= 1;
        }
        let cap = xs[vis - s].max(right);
        for x in xs.iter_mut().skip(vis - s + 1) {
            *x = (*x).min(cap);
        }
        lines.push(Line {
            kind: RowKind::Text,
            start: s,
            end: e,
            xs: xs.iter().map(|&v| clamp16(v)).collect(),
            leaders,
            boxed,
            open_end: matches!(ended, End::Para | End::Page),
        });
        tl += 1;
        let extra = ((tl as f64 * spacing + 1e-6).floor() - ((tl - 1) as f64 * spacing + 1e-6).floor()) as i64 - 1;
        for _ in 0..extra.max(0) {
            lines.push(Line::filler(RowKind::Blank, e, boxed));
        }
        s = e;
        first_line = false;
        if s >= n && ended != End::Break {
            break;
        }
    }
    if fmt.borders & B_BOTTOM != 0 {
        lines.push(Line::filler(RowKind::BorderBottom, n, boxed));
    }
    let after = fmt.after.clamp(0.0, 60.0).round() as usize;
    for _ in 0..after {
        lines.push(Line::filler(RowKind::Blank, n, false));
    }
    Layout { lines, has_break, box_l, box_r, left: clamp16(outer_l), right: clamp16(outer_r) }
}

/// Shift or stretch one line's columns according to the paragraph alignment.
fn align_line(text: &[Ch], s: usize, e: usize, xs: &mut [i64], right: i64, align: Align, wrapped: bool) {
    if align == Align::Left || xs.len() != e - s + 1 {
        return;
    }
    let mut last = e;
    while last > s && matches!(text[last - 1].c, ' ' | LINE_BREAK) {
        last -= 1;
    }
    if last == s {
        return;
    }
    let extra = right - xs[last - s];
    if extra <= 0 {
        return;
    }
    match align {
        Align::Left => {}
        Align::Center => xs.iter_mut().for_each(|x| *x += extra / 2),
        Align::Right => xs.iter_mut().for_each(|x| *x += extra),
        Align::Justified => {
            if !wrapped {
                return;
            }
            // only the part after the last tab (and after leading spaces) is stretched
            let mut gs = s;
            for (k, ch) in text.iter().enumerate().take(last).skip(s) {
                if ch.c == TAB {
                    gs = k + 1;
                }
            }
            while gs < last && text[gs].c == ' ' {
                gs += 1;
            }
            let gaps: Vec<usize> = (gs..last).filter(|&k| text[k].c == ' ').collect();
            if gaps.is_empty() {
                return;
            }
            let g = gaps.len() as i64;
            let (each, rem) = (extra / g, extra % g);
            let mut add = 0;
            let mut gi = 0usize;
            for k in s..=e {
                xs[k - s] += add;
                if gi < gaps.len() && gaps[gi] == k {
                    add += each + if (gi as i64) >= g - rem { 1 } else { 0 };
                    gi += 1;
                }
            }
        }
    }
}
