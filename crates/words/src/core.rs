//! Layout bookkeeping (row index, pagination), cursor movement and selection.

use crate::layout::{layout_para, Cfg, Layout, RowKind};
use crate::model::*;
use crate::WordDoc;

impl WordDoc {
    /// Columns that lines are wrapped to.
    pub(crate) fn wrap_width(&self) -> usize {
        if self.wrap_screen {
            self.win_cols.saturating_sub(1).max(20)
        } else {
            self.setup.text_cols()
        }
    }

    pub(crate) fn layout_cfg(&self) -> Cfg {
        Cfg { width: self.wrap_width(), default_tab: self.default_tab, show_notes: self.show_notes }
    }

    /// Throw away every cached layout (after a change that affects all paragraphs).
    pub(crate) fn relayout_all(&mut self) {
        for p in &mut self.paras {
            p.lay = None;
        }
        self.stale = true;
    }

    /// Bring layouts, the row index and the page breaks up to date. Cheap when nothing changed.
    pub(crate) fn update(&mut self) {
        if self.paras.is_empty() {
            self.paras.push(Para::new(ParaFmt::default()));
            self.stale = true;
        }
        let cfg = self.layout_cfg();
        let key = (cfg.width, cfg.show_notes, (cfg.default_tab * 1000.0).round() as i64);
        if key != self.layout_key {
            self.layout_key = key;
            self.relayout_all();
        }
        if !self.stale && self.row_start.len() == self.paras.len() + 1 {
            return;
        }
        for p in &mut self.paras {
            if p.lay.is_none() {
                p.lay = Some(layout_para(&p.text, &p.notes, &p.fmt, &cfg));
            }
        }
        // row index
        self.row_start.clear();
        self.row_start.reserve(self.paras.len() + 1);
        let mut g = 0usize;
        for p in &self.paras {
            self.row_start.push(g);
            g += p.lay.as_ref().map(|l| l.lines.len()).unwrap_or(1);
        }
        self.row_start.push(g);
        // page breaks
        let per = self.setup.text_rows().max(1);
        self.page_starts.clear();
        self.page_starts.push(0);
        let mut used = 0usize;
        let mut g = 0usize;
        for p in &self.paras {
            let lay = match &p.lay {
                Some(l) => l,
                None => continue,
            };
            let n = lay.lines.len();
            if !lay.has_break {
                if p.fmt.keep_together && n <= per && used > 0 && used + n > per {
                    self.page_starts.push(g);
                    used = 0;
                }
                let mut remaining = n;
                let mut gg = g;
                while used + remaining > per {
                    let fit = per - used;
                    gg += fit;
                    remaining -= fit;
                    self.page_starts.push(gg);
                    used = 0;
                }
                used += remaining;
            } else {
                for (k, l) in lay.lines.iter().enumerate() {
                    if l.kind == RowKind::PageBreak {
                        self.page_starts.push(g + k + 1);
                        used = 0;
                    } else {
                        if used >= per {
                            self.page_starts.push(g + k);
                            used = 0;
                        }
                        used += 1;
                    }
                }
            }
            g += n;
        }
        self.page_starts.dedup();
        self.cur = clamp_pos(&self.paras, self.cur);
        if let Some(a) = self.anchor {
            self.anchor = Some(clamp_pos(&self.paras, a));
        }
        self.stale = false;
    }

    pub(crate) fn lay(&self, p: usize) -> &Layout {
        self.paras.get(p).and_then(|x| x.lay.as_ref()).unwrap_or(&self.empty_layout)
    }

    /// Number of display rows in the document (without the end mark).
    pub(crate) fn total_rows(&self) -> usize {
        self.row_start.last().copied().unwrap_or(0)
    }

    /// Paragraph and line index of a global display row.
    pub(crate) fn row_info(&self, g: usize) -> Option<(usize, usize)> {
        if g >= self.total_rows() || self.row_start.len() < 2 {
            return None;
        }
        let p = self.row_start.partition_point(|&s| s <= g).saturating_sub(1).min(self.paras.len() - 1);
        Some((p, g - self.row_start[p]))
    }

    /// Global row and column where a position is displayed.
    pub(crate) fn row_of(&self, pos: Pos) -> (usize, i64) {
        let pos = clamp_pos(&self.paras, pos);
        let (li, x) = self.lay(pos.p).locate(pos.o);
        (self.row_start.get(pos.p).copied().unwrap_or(0) + li, x)
    }

    /// The position the cursor takes on row `g` when aiming for column `x`,
    /// or None if the cursor cannot rest on that row.
    pub(crate) fn pos_on_row(&self, g: usize, x: i64) -> Option<Pos> {
        let (p, li) = self.row_info(g)?;
        let lay = self.lay(p);
        let line = lay.lines.get(li)?;
        if !line.is_cursor_row() {
            return None;
        }
        let o = line.pos_at_x(x);
        if lay.locate(o).0 == li {
            Some(Pos::new(p, o))
        } else {
            None
        }
    }

    /// (current page, number of pages), both counted from 1.
    pub(crate) fn page_info(&self) -> (usize, usize) {
        let (row, _) = self.row_of(self.cur);
        let page = self.page_starts.partition_point(|&s| s <= row).max(1);
        (page, self.page_starts.len().max(1))
    }

    pub(crate) fn is_page_start(&self, g: usize) -> bool {
        self.page_starts.binary_search(&g).is_ok()
    }

    // ---- positions ----

    pub(crate) fn doc_end(&self) -> Pos {
        let p = self.paras.len().saturating_sub(1);
        Pos::new(p, self.paras.get(p).map(|x| x.len()).unwrap_or(0))
    }

    pub(crate) fn next_pos(&self, pos: Pos) -> Pos {
        let pos = clamp_pos(&self.paras, pos);
        if pos.o < self.paras[pos.p].len() {
            Pos::new(pos.p, pos.o + 1)
        } else if pos.p + 1 < self.paras.len() {
            Pos::new(pos.p + 1, 0)
        } else {
            pos
        }
    }

    pub(crate) fn prev_pos(&self, pos: Pos) -> Pos {
        let pos = clamp_pos(&self.paras, pos);
        if pos.o > 0 {
            Pos::new(pos.p, pos.o - 1)
        } else if pos.p > 0 {
            Pos::new(pos.p - 1, self.paras[pos.p - 1].len())
        } else {
            pos
        }
    }

    pub(crate) fn word_right(&self, pos: Pos) -> Pos {
        let pos = clamp_pos(&self.paras, pos);
        let t = &self.paras[pos.p].text;
        if pos.o >= t.len() {
            return self.next_pos(pos);
        }
        let mut o = pos.o;
        while o < t.len() && is_word_char(t[o].c) {
            o += 1;
        }
        while o < t.len() && !is_word_char(t[o].c) {
            o += 1;
        }
        Pos::new(pos.p, o)
    }

    pub(crate) fn word_left(&self, pos: Pos) -> Pos {
        let pos = clamp_pos(&self.paras, pos);
        let t = &self.paras[pos.p].text;
        if pos.o == 0 {
            return self.prev_pos(pos);
        }
        let mut o = pos.o;
        while o > 0 && !is_word_char(t[o - 1].c) {
            o -= 1;
        }
        while o > 0 && is_word_char(t[o - 1].c) {
            o -= 1;
        }
        Pos::new(pos.p, o)
    }

    // ---- selection ----

    /// The selected range in document order, if any text is selected.
    pub(crate) fn sel(&self) -> Option<(Pos, Pos)> {
        match self.anchor {
            Some(a) if a != self.cur => Some(if a < self.cur { (a, self.cur) } else { (self.cur, a) }),
            _ => None,
        }
    }

    /// Move the cursor; `extend` keeps (or starts) a selection.
    pub(crate) fn move_to(&mut self, pos: Pos, extend: bool) {
        let pos = clamp_pos(&self.paras, pos);
        if extend || self.ext {
            if self.anchor.is_none() {
                self.anchor = Some(self.cur);
            }
        } else {
            self.anchor = None;
        }
        self.cur = pos;
        self.want_x = None;
        self.ins_style = None;
        self.follow = true;
    }

    pub(crate) fn select_range(&mut self, a: Pos, b: Pos) {
        self.anchor = Some(clamp_pos(&self.paras, a));
        self.cur = clamp_pos(&self.paras, b);
        self.want_x = None;
        self.ins_style = None;
        self.follow = true;
    }

    pub(crate) fn select_all(&mut self) {
        self.ext = false;
        self.ext_level = 0;
        let e = self.doc_end();
        self.select_range(Pos::new(0, 0), e);
    }

    /// F8 grows the selection (word, sentence, paragraph, document); Shift+F8 shrinks it.
    pub(crate) fn extend_key(&mut self, shrink: bool) {
        if !self.ext {
            if shrink {
                return;
            }
            self.ext = true;
            self.ext_level = 0;
            self.ext_origin = self.cur;
            if self.anchor.is_none() {
                self.anchor = Some(self.cur);
            }
            return;
        }
        if shrink {
            if self.ext_level == 0 {
                return;
            }
            self.ext_level -= 1;
        } else if self.ext_level < 4 {
            self.ext_level += 1;
        }
        let o = clamp_pos(&self.paras, self.ext_origin);
        let (a, b) = match self.ext_level {
            0 => (o, o),
            1 => self.word_around(o),
            2 => self.sentence_around(o),
            3 => {
                let end = if o.p + 1 < self.paras.len() { Pos::new(o.p + 1, 0) } else { Pos::new(o.p, self.paras[o.p].len()) };
                (Pos::new(o.p, 0), end)
            }
            _ => (Pos::new(0, 0), self.doc_end()),
        };
        self.select_range(a, b);
    }

    pub(crate) fn word_around(&self, pos: Pos) -> (Pos, Pos) {
        let pos = clamp_pos(&self.paras, pos);
        let t = &self.paras[pos.p].text;
        if t.is_empty() {
            return (pos, pos);
        }
        let at = pos.o.min(t.len() - 1);
        let word = is_word_char(t[at].c);
        let same = |c: char| is_word_char(c) == word && (word || c == t[at].c);
        let mut a = at;
        while a > 0 && same(t[a - 1].c) {
            a -= 1;
        }
        let mut b = at + 1;
        while b < t.len() && same(t[b].c) {
            b += 1;
        }
        (Pos::new(pos.p, a), Pos::new(pos.p, b))
    }

    pub(crate) fn sentence_around(&self, pos: Pos) -> (Pos, Pos) {
        let pos = clamp_pos(&self.paras, pos);
        let t = &self.paras[pos.p].text;
        let is_end = |i: usize| matches!(t[i].c, '.' | '!' | '?') && (i + 1 >= t.len() || t[i + 1].c == ' ');
        let mut a = pos.o.min(t.len());
        while a > 0 && !(a >= 2 && t[a - 1].c == ' ' && is_end_before(t, a - 1)) {
            a -= 1;
        }
        let mut b = pos.o.min(t.len());
        while b < t.len() {
            if is_end(b) {
                b += 1;
                while b < t.len() && t[b].c == ' ' {
                    b += 1;
                }
                break;
            }
            b += 1;
        }
        (Pos::new(pos.p, a), Pos::new(pos.p, b))
    }

    // ---- movement ----

    pub(crate) fn move_vert(&mut self, delta: i64, extend: bool) {
        self.update();
        let (row, x) = self.row_of(self.cur);
        let want = self.want_x.unwrap_or(x);
        let total = self.total_rows() as i64;
        let dir = delta.signum();
        let mut steps = delta.abs();
        let mut r = row as i64;
        let mut best = None;
        while steps > 0 {
            r += dir;
            if r < 0 || r >= total {
                break;
            }
            if let Some(pos) = self.pos_on_row(r as usize, want) {
                best = Some(pos);
                steps -= 1;
            }
        }
        if let Some(pos) = best {
            self.move_to(pos, extend);
        }
        self.want_x = Some(want);
        self.follow = true;
    }

    pub(crate) fn page_move(&mut self, dir: i64, extend: bool) {
        let n = self.win_rows.saturating_sub(1).max(1);
        if dir < 0 {
            self.top = self.top.saturating_sub(n);
        } else {
            self.top = (self.top + n).min(self.max_top());
        }
        self.move_vert(dir * n as i64, extend);
    }

    pub(crate) fn max_top(&self) -> usize {
        (self.total_rows() + 1).saturating_sub(self.win_rows.max(1))
    }

    /// Home / End: the edge of the current display line.
    pub(crate) fn line_edge(&mut self, home: bool, extend: bool) {
        self.update();
        let c = clamp_pos(&self.paras, self.cur);
        let lay = self.lay(c.p);
        let (li, _) = lay.locate(c.o);
        let o = match lay.lines.get(li) {
            Some(l) if home => l.start,
            Some(l) => l.max_o(),
            None => c.o,
        };
        self.move_to(Pos::new(c.p, o), extend);
    }

    /// Ctrl+PgUp / Ctrl+PgDn: the first or last line shown in the window.
    pub(crate) fn window_edge(&mut self, top: bool, extend: bool) {
        self.update();
        let total = self.total_rows();
        if total == 0 {
            return;
        }
        let (_, x) = self.row_of(self.cur);
        let want = self.want_x.unwrap_or(x);
        let first = self.top.min(total - 1);
        let last = (self.top + self.win_rows.max(1) - 1).min(total - 1);
        let mut found = None;
        if top {
            for r in first..=last {
                if let Some(p) = self.pos_on_row(r, want) {
                    found = Some(p);
                    break;
                }
            }
        } else {
            for r in (first..=last).rev() {
                if let Some(p) = self.pos_on_row(r, want) {
                    found = Some(p);
                    break;
                }
            }
        }
        if let Some(p) = found {
            self.move_to(p, extend);
            self.want_x = Some(want);
        }
    }

    pub(crate) fn para_up(&mut self, extend: bool) {
        let c = self.cur;
        let pos = if c.o > 0 { Pos::new(c.p, 0) } else { Pos::new(c.p.saturating_sub(1), 0) };
        self.move_to(pos, extend);
    }

    pub(crate) fn para_down(&mut self, extend: bool) {
        let c = self.cur;
        let pos = if c.p + 1 < self.paras.len() { Pos::new(c.p + 1, 0) } else { self.doc_end() };
        self.move_to(pos, extend);
    }

    /// Scroll so the cursor is inside the window.
    pub(crate) fn scroll_to_cursor(&mut self) {
        let (row, x) = self.row_of(self.cur);
        let rows = self.win_rows.max(1);
        // on the last line the end-of-document mark below it is kept in view as well
        let bottom = if rows >= 2 && row + 1 >= self.total_rows() { row + 1 } else { row };
        if row < self.top {
            self.top = row;
        } else if bottom >= self.top + rows {
            self.top = bottom + 1 - rows;
        }
        let cols = self.win_cols.max(2);
        let x = x.max(0) as usize;
        if x < self.left {
            self.left = if x < cols { 0 } else { x.saturating_sub(8) };
        } else if x >= self.left + cols {
            self.left = x + 1 - cols + 8.min(cols / 2);
        }
    }

    /// Put a row near the top of the window (used while a dialog sits in the middle).
    pub(crate) fn show_near_top(&mut self, pos: Pos) {
        let (row, _) = self.row_of(pos);
        self.top = row.saturating_sub(2);
        self.follow = false;
        let (_, x) = self.row_of(self.cur);
        let cols = self.win_cols.max(2);
        let x = x.max(0) as usize;
        if x < self.left || x >= self.left + cols {
            self.left = x.saturating_sub(cols / 2);
        }
    }

    /// First position on a page (pages count from 1).
    pub(crate) fn page_pos(&self, page: usize) -> Option<Pos> {
        let g = *self.page_starts.get(page.checked_sub(1)?)?;
        let total = self.total_rows();
        let mut r = g;
        while r < total {
            if let Some(p) = self.pos_on_row(r, 0) {
                return Some(p);
            }
            r += 1;
        }
        Some(self.doc_end())
    }

    /// All bookmarks in document order: (name, position).
    pub(crate) fn bookmarks(&self) -> Vec<(String, Pos)> {
        let mut v = Vec::new();
        for (pi, p) in self.paras.iter().enumerate() {
            let mut m: Vec<&(String, usize)> = p.marks.iter().collect();
            m.sort_by_key(|x| x.1);
            for (name, o) in m {
                v.push((name.clone(), Pos::new(pi, (*o).min(p.len()))));
            }
        }
        v
    }

    /// The character style that typing at the cursor would use.
    pub(crate) fn cur_style(&self) -> u8 {
        if let Some(s) = self.ins_style {
            return s;
        }
        if let Some((a, _)) = self.sel() {
            return self.paras.get(a.p).and_then(|p| p.text.get(a.o)).map(|c| c.st).unwrap_or(0);
        }
        let c = clamp_pos(&self.paras, self.cur);
        let t = &self.paras[c.p].text;
        if c.o > 0 {
            t[c.o - 1].st
        } else {
            t.first().map(|c| c.st).unwrap_or(0)
        }
    }
}

fn is_end_before(t: &[Ch], space_at: usize) -> bool {
    // true when the run of spaces ending at `space_at` follows a sentence terminator
    let mut i = space_at;
    while i > 0 && t[i].c == ' ' {
        i -= 1;
    }
    matches!(t[i].c, '.' | '!' | '?')
}
