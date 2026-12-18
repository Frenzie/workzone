//! Drawing the document window (ruler, text, marks, scroll bars) and mouse handling.

use crate::layout::{cols, note_display, RowKind};
use crate::model::*;
use crate::WordDoc;
use tui::{MouseEvent, MouseKind, Rect, Style, Ui, BOLD, STRIKE};

/// The screen style of a character: the shared colour scheme for bold, underlined
/// and italic text (which also sets the terminal attributes), plus strikethrough.
fn cell_style(base: Style, normal: Style, st: u8) -> Style {
    let s = common::styled(base, normal, st & ST_BOLD != 0, st & ST_UNDER != 0, st & ST_ITALIC != 0);
    if st & ST_STRIKE != 0 {
        s.with(STRIKE)
    } else {
        s
    }
}

/// Where the parts of the window are for a given outer area.
struct Geometry {
    inner: Rect,
    /// Text rows and columns (without the margin strip).
    text: Rect,
    ruler_y: Option<i32>,
}

impl WordDoc {
    fn geometry(&self, area: Rect) -> Geometry {
        let inner = area.inset(1);
        let ruler = self.show_ruler && inner.h > 2;
        let rh = if ruler { 1 } else { 0 };
        Geometry {
            inner,
            text: Rect::new(inner.x + 2, inner.y + rh, (inner.w - 2).max(0), (inner.h - rh).max(0)),
            ruler_y: if ruler { Some(inner.y) } else { None },
        }
    }

    pub(crate) fn draw_window(&mut self, ui: &mut Ui, area: Rect, active: bool) {
        let t = ui.theme.clone();
        common::draw_frame(ui, area, &self.title, active);
        self.last_area = area;
        if area.w < 5 || area.h < 4 {
            return;
        }
        let geo = self.geometry(area);
        let tr = geo.text;
        self.win_rows = tr.h.max(1) as usize;
        self.win_cols = tr.w.max(1) as usize;
        self.update();
        if self.follow {
            self.scroll_to_cursor();
            self.follow = false;
        }
        self.top = self.top.min(self.max_top());
        // never draw outside what the shell lets this window use
        let old_clip = ui.screen.clip();
        let inner_clip = geo.inner.intersect(&old_clip);
        let text_clip = tr.intersect(&inner_clip);
        ui.screen.set_clip(inner_clip);
        if let Some(ry) = geo.ruler_y {
            self.draw_ruler(ui, tr.x, ry, tr.w);
        }
        let sel = self.sel();
        let src = self.pending.map(|p| (p.a, p.b));
        let in_sel = |pos: Pos| -> bool {
            sel.map(|(a, b)| pos >= a && pos < b).unwrap_or(false) || src.map(|(a, b)| pos >= a && pos < b).unwrap_or(false)
        };
        let total = self.total_rows();
        let left = self.left as i32;
        for r in 0..tr.h {
            let g = self.top + r as usize;
            let y = tr.y + r;
            if g > 0 && self.is_page_start(g) && g <= total {
                ui.screen.put(tr.x - 2, y, '»', t.text);
            }
            if g == total {
                // end-of-document mark
                ui.screen.set_clip(text_clip);
                ui.screen.put(tr.x - left, y, '♦', t.text);
                ui.screen.set_clip(inner_clip);
                continue;
            }
            let (p, li) = match self.row_info(g) {
                Some(v) => v,
                None => continue,
            };
            let para = &self.paras[p];
            let lay = self.lay(p);
            let line = match lay.lines.get(li) {
                Some(l) => l,
                None => continue,
            };
            ui.screen.set_clip(text_clip);
            let sx = |col: i64| -> i32 { tr.x + col as i32 - left };
            match line.kind {
                RowKind::Blank => {}
                RowKind::PageBreak => {
                    let st = if in_sel(Pos::new(p, line.start)) { t.text_sel } else { t.text };
                    ui.screen.hline(tr.x, y, tr.w, '·', st);
                }
                RowKind::BorderTop | RowKind::BorderBottom => {
                    let (l, r2) = (lay.left as i64, lay.right as i64);
                    let top = line.kind == RowKind::BorderTop;
                    for c in l..r2 {
                        ui.screen.put(sx(c), y, '─', t.text);
                    }
                    if let Some(bl) = lay.box_l {
                        ui.screen.put(sx(bl as i64), y, if top { '┌' } else { '└' }, t.text);
                    }
                    if let Some(br) = lay.box_r {
                        ui.screen.put(sx(br as i64), y, if top { '┐' } else { '┘' }, t.text);
                    }
                }
                RowKind::Text => {
                    let cnt = line.end - line.start;
                    let mut note_i = if para.text[line.start..line.end].iter().any(|c| c.c == NOTE_MARK) { para.note_count(0, line.start) } else { 0 };
                    for k in 0..cnt {
                        let idx = line.start + k;
                        let ch = para.text[idx];
                        let x0 = line.xs[k] as i64;
                        let w = (line.xs[k + 1] as i64 - x0).max(0);
                        let base = if in_sel(Pos::new(p, idx)) { t.text_sel } else { t.text };
                        let st = cell_style(base, t.text, ch.st);
                        match ch.c {
                            TAB => {
                                let leader = line.leaders.iter().find(|l| l.0 == idx).map(|l| l.1).unwrap_or(' ');
                                for j in 0..w {
                                    ui.screen.put(sx(x0 + j), y, leader, st);
                                }
                                if self.show_all && w > 0 {
                                    ui.screen.put(sx(x0), y, '→', st);
                                }
                            }
                            LINE_BREAK => {
                                ui.screen.put(sx(x0), y, if self.show_all { '↓' } else { ' ' }, base);
                            }
                            CODE_PAGE | CODE_FILE | CODE_DATE | CODE_TIME => {
                                let s = match ch.c {
                                    CODE_PAGE => "*page*",
                                    CODE_FILE => "*file*",
                                    CODE_DATE => "*date*",
                                    _ => "*time*",
                                };
                                ui.screen.print(sx(x0), y, s, st);
                            }
                            NOTE_MARK => {
                                if self.show_notes {
                                    let s = note_display(para.notes.get(note_i).map(|s| s.as_str()).unwrap_or(""));
                                    ui.screen.print(sx(x0), y, &s, st);
                                } else {
                                    ui.screen.put(sx(x0), y, '*', st.with(BOLD));
                                }
                                note_i += 1;
                            }
                            c => {
                                let shown = match c {
                                    ' ' if self.show_all => '·',
                                    NBSP => {
                                        if self.show_all {
                                            '°'
                                        } else {
                                            ' '
                                        }
                                    }
                                    c => c,
                                };
                                ui.screen.put(sx(x0), y, shown, st);
                                // a justified space is wider than one cell
                                for j in 1..w {
                                    ui.screen.put(sx(x0 + j), y, ' ', st);
                                }
                            }
                        }
                    }
                    // the paragraph mark sits after the last character of the paragraph
                    if line.end >= para.len() && line.open_end {
                        let ex = line.end_x();
                        if in_sel(Pos::new(p, para.len())) {
                            ui.screen.put(sx(ex), y, if self.show_all { '¶' } else { ' ' }, t.text_sel);
                        } else if self.show_all {
                            ui.screen.put(sx(ex), y, '¶', t.text);
                        }
                    }
                }
            }
            if line.boxed && !matches!(line.kind, RowKind::BorderTop | RowKind::BorderBottom) {
                if let Some(bl) = lay.box_l {
                    ui.screen.put(sx(bl as i64), y, '│', t.text);
                }
                if let Some(br) = lay.box_r {
                    ui.screen.put(sx(br as i64), y, '│', t.text);
                }
            }
            ui.screen.set_clip(inner_clip);
        }
        ui.screen.set_clip(old_clip);
        // scroll bars on the frame
        let max_top = self.max_top();
        // with the ruler on, its row holds the split handle and the bar starts below it
        let rh = if geo.ruler_y.is_some() { 1 } else { 0 };
        if rh == 1 {
            ui.screen.put(area.right() - 1, geo.inner.y, '═', ui.theme.scrollbar);
        }
        common::draw_vscroll(ui, area.right() - 1, geo.inner.y + rh, geo.inner.h - rh, self.top.min(max_top), max_top + 1);
        let max_left = self.max_left();
        common::draw_hscroll(ui, geo.inner.x, area.bottom() - 1, geo.inner.w, self.left.min(max_left), max_left + 1);
        if active {
            let (row, x) = self.row_of(self.cur);
            let cy = tr.y as i64 + row as i64 - self.top as i64;
            let cx = tr.x as i64 + x - self.left as i64;
            if cy >= tr.y as i64 && cy < tr.bottom() as i64 && cx >= tr.x as i64 && cx < tr.right() as i64 {
                ui.screen.cursor = Some((cx as i32, cy as i32));
            } else {
                ui.screen.cursor = None;
            }
        }
    }

    pub(crate) fn max_left(&self) -> usize {
        (self.wrap_width() + 2).saturating_sub(self.win_cols)
    }

    fn draw_ruler(&self, ui: &mut Ui, x: i32, y: i32, w: i32) {
        let st = ui.theme.ruler;
        let width = self.wrap_width() as i64;
        let fmt = &self.paras[self.cur.p.min(self.paras.len() - 1)].fmt;
        let li = cols(fmt.left).clamp(0, width);
        let ri = (width - cols(fmt.right).max(0)).clamp(li, width);
        let fi = (li + cols(fmt.first)).clamp(0, width);
        ui.screen.put(x - 1, y, ' ', st);
        ui.screen.put(x - 2, y, ' ', st);
        for i in 0..w {
            let c = self.left as i64 + i as i64;
            let mut ch = if c % 10 == 0 {
                char::from_digit(((c / 10) % 10) as u32, 10).unwrap_or('0')
            } else {
                '·'
            };
            if let Some(tb) = fmt.tabs.iter().find(|tb| cols(tb.pos) == c) {
                ch = tb.align.code();
            }
            if c == fi && fi != li {
                ch = '|';
            }
            if c == li {
                ch = '[';
            }
            if c == ri {
                ch = ']';
            }
            ui.screen.put(x + i, y, ch, st);
        }
    }

    /// Document position under a screen cell of the text area.
    fn pos_at_screen(&self, tr: Rect, mx: i32, my: i32) -> Pos {
        let total = self.total_rows();
        if total == 0 {
            return Pos::new(0, 0);
        }
        let row = (self.top as i64 + (my - tr.y) as i64).clamp(0, total as i64 - 1) as usize;
        let x = (mx - tr.x) as i64 + self.left as i64;
        // nearest row the cursor can rest on
        for d in 0..total {
            if row + d < total {
                if let Some(p) = self.pos_on_row(row + d, x) {
                    return p;
                }
            }
            if d > 0 && d <= row {
                if let Some(p) = self.pos_on_row(row - d, x) {
                    return p;
                }
            }
            if d > 200 {
                break;
            }
        }
        self.cur
    }

    pub(crate) fn handle_mouse(&mut self, m: MouseEvent, area: Rect) {
        let geo = self.geometry(area);
        let tr = geo.text;
        if tr.w > 0 && tr.h > 0 {
            self.win_rows = tr.h as usize;
            self.win_cols = tr.w as usize;
        }
        self.update();
        match m.kind {
            MouseKind::ScrollUp => {
                self.top = self.top.saturating_sub(3);
                self.follow = false;
            }
            MouseKind::ScrollDown => {
                self.top = (self.top + 3).min(self.max_top());
                self.follow = false;
            }
            MouseKind::Down => {
                self.dragging = false;
                let rh = if geo.ruler_y.is_some() { 1 } else { 0 };
                if m.x == area.right() - 1 && m.y >= geo.inner.y + rh && m.y < geo.inner.bottom() {
                    // vertical scroll bar
                    let h = geo.inner.h - rh;
                    if m.y == geo.inner.y + rh {
                        self.top = self.top.saturating_sub(1);
                    } else if m.y == geo.inner.bottom() - 1 {
                        self.top = (self.top + 1).min(self.max_top());
                    } else if h > 3 {
                        let frac = (m.y - geo.inner.y - rh - 1) as usize;
                        self.top = (self.max_top() * frac) / (h as usize - 3).max(1);
                        self.top = self.top.min(self.max_top());
                    }
                    self.follow = false;
                } else if m.y == area.bottom() - 1 && m.x >= geo.inner.x && m.x < geo.inner.right() {
                    // horizontal scroll bar
                    let w = geo.inner.w;
                    let ml = self.max_left();
                    if m.x == geo.inner.x {
                        self.left = self.left.saturating_sub(4);
                    } else if m.x == geo.inner.right() - 1 {
                        self.left = (self.left + 4).min(ml);
                    } else if w > 3 {
                        let frac = (m.x - geo.inner.x - 1) as usize;
                        self.left = ((ml * frac) / (w as usize - 3).max(1)).min(ml);
                    }
                    self.follow = false;
                } else if geo.inner.contains(m.x, m.y) && m.y >= tr.y {
                    let pos = self.pos_at_screen(tr, m.x.max(tr.x), m.y);
                    if m.double && self.pending.is_none() {
                        let (a, b) = self.word_around(pos);
                        self.ext = false;
                        self.select_range(a, b);
                    } else {
                        let keep = self.ext;
                        self.move_to(pos, keep);
                        self.dragging = true;
                    }
                    self.follow = false;
                }
            }
            MouseKind::Drag => {
                if self.dragging {
                    let my = m.y.clamp(tr.y, (tr.bottom() - 1).max(tr.y));
                    // dragging past the edge scrolls
                    if m.y < tr.y {
                        self.top = self.top.saturating_sub(1);
                    } else if m.y >= tr.bottom() {
                        self.top = (self.top + 1).min(self.max_top());
                    }
                    let pos = self.pos_at_screen(tr, m.x.max(tr.x), my);
                    self.move_to(pos, true);
                    self.follow = false;
                }
            }
            MouseKind::Move => {}
            MouseKind::Up => {
                self.dragging = false;
            }
        }
    }
}
