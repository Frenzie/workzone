//! The spreadsheet tool: grid display, cell entry, selection, commands and charts.

use crate::chart::{self, Chart, ChartKind};
use calc::{cell_name, col_name, Align, DateFmt, Format, Range, SeriesUnit, Sheet, Value, MAX_COLS, MAX_ROWS};
use common::print::{headers_footers_dialog, page_setup_dialog, preview_dialog, print_dialog, PageSetup};
use common::{common_options, draw_frame, draw_hscroll, draw_vscroll, styled, Ctx, Doc, DocKind, CMD_DOC_BASE};
use std::path::{Path, PathBuf};
use tui::{alert, confirm, Dialog, DlgAction, DlgEvent, Key, KeyEvent, Menu, MenuItem, MouseEvent, MouseKind, Rect, Style, Ui};

const C: u32 = CMD_DOC_BASE;
const EDIT_MOVE: u32 = C;
const EDIT_COPY: u32 = C + 1;
const EDIT_COPY_SPECIAL: u32 = C + 2;
const EDIT_CLEAR: u32 = C + 3;
const EDIT_DELETE: u32 = C + 4;
const EDIT_INSERT: u32 = C + 5;
const EDIT_FILL_RIGHT: u32 = C + 6;
const EDIT_FILL_DOWN: u32 = C + 7;
const EDIT_FILL_SERIES: u32 = C + 8;
const EDIT_RANGE_NAME: u32 = C + 9;
const PRINT_PRINT: u32 = C + 20;
const PRINT_SETUP: u32 = C + 21;
const PRINT_PREVIEW: u32 = C + 22;
const PRINT_AREA: u32 = C + 23;
const PRINT_INS_BREAK: u32 = C + 24;
const PRINT_DEL_BREAK: u32 = C + 25;
const PRINT_HF: u32 = C + 26;
const PRINT_PRINTER: u32 = C + 27;
const SEL_CELLS: u32 = C + 40;
const SEL_ROW: u32 = C + 41;
const SEL_COL: u32 = C + 42;
const SEL_ALL: u32 = C + 43;
const SEL_GOTO: u32 = C + 44;
const SEL_SEARCH: u32 = C + 45;
const SEL_SORT: u32 = C + 46;
const FMT_GENERAL: u32 = C + 60;
const FMT_FIXED: u32 = C + 61;
const FMT_CURRENCY: u32 = C + 62;
const FMT_COMMA: u32 = C + 63;
const FMT_PERCENT: u32 = C + 64;
const FMT_EXP: u32 = C + 65;
const FMT_TF: u32 = C + 66;
const FMT_TIMEDATE: u32 = C + 67;
const FMT_FONT: u32 = C + 68;
const FMT_STYLE: u32 = C + 69;
const FMT_WIDTH: u32 = C + 70;
const OPT_FREEZE: u32 = C + 80;
const OPT_FORMULAS: u32 = C + 81;
const OPT_PROTECT: u32 = C + 82;
const OPT_MANUAL: u32 = C + 83;
const OPT_CALC: u32 = C + 84;
const VIEW_SHEET: u32 = C + 100;
const VIEW_NEW_CHART: u32 = C + 101;
const VIEW_CHARTS: u32 = C + 102;
const VIEW_CHART0: u32 = C + 110; // + index (up to 8)
const DATA_Y1: u32 = C + 130; // .. +5
const DATA_X: u32 = C + 136;
const DATA_SERIES: u32 = C + 137;
const DATA_TITLES: u32 = C + 138;
const DATA_LEGENDS: u32 = C + 139;
const CF_KIND0: u32 = C + 150; // + index into ChartKind::MENU
const COPT_LEGEND: u32 = C + 170;
const COPT_BORDER: u32 = C + 171;
const COPT_XAXIS: u32 = C + 172;
const COPT_YAXIS: u32 = C + 173;
const COPT_BW: u32 = C + 174;
/// Menu entries that are listed, as in the original, but have no meaning on a text screen.
const NOT_HERE: u32 = C + 199;

/// Width of the row-number strip at the left of the grid.
const ROW_HDR: i32 = 5;
const MAX_CHARTS: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pend {
    Move,
    Copy,
    Values,
    Add,
    Subtract,
}

struct Point {
    start: usize,
    len: usize,
    r: usize,
    c: usize,
    anchor: Option<(usize, usize)>,
}

struct Edit {
    buf: Vec<char>,
    cur: usize,
    /// Typing a fresh entry (arrow keys finish it) rather than editing with F2.
    typed: bool,
    point: Option<Point>,
}

pub struct SheetDoc {
    sheet: Sheet,
    title: String,
    path: Option<PathBuf>,
    dirty: bool,
    cur: (usize, usize),
    anchor: Option<(usize, usize)>,
    top: usize,
    left: usize,
    vis_rows: usize,
    vis_cols: usize,
    edit: Option<Edit>,
    ext: bool,
    pending: Option<(Pend, Range)>,
    freeze: (usize, usize),
    charts: Vec<Chart>,
    view_chart: Option<usize>,
    print_area: Option<Range>,
    breaks: Vec<usize>,
    setup: PageSetup,
    last_search: String,
    search_by_rows: bool,
    grid_rect: Rect,
}

fn sheet_setup() -> PageSetup {
    PageSetup { footer: String::new(), ..PageSetup::default() }
}

impl SheetDoc {
    pub fn new(title: String) -> SheetDoc {
        SheetDoc::with_sheet(Sheet::new(), title)
    }

    fn with_sheet(sheet: Sheet, title: String) -> SheetDoc {
        let mut d = SheetDoc {
            sheet,
            title,
            path: None,
            dirty: false,
            cur: (0, 0),
            anchor: None,
            top: 0,
            left: 0,
            vis_rows: 18,
            vis_cols: 7,
            edit: None,
            ext: false,
            pending: None,
            freeze: (0, 0),
            charts: Vec::new(),
            view_chart: None,
            print_area: None,
            breaks: Vec::new(),
            setup: sheet_setup(),
            last_search: String::new(),
            search_by_rows: true,
            grid_rect: Rect::default(),
        };
        d.read_extras();
        d
    }

    /// Load a native file, a Lotus-style worksheet, or comma-separated text.
    pub fn load(path: &Path) -> Result<SheetDoc, String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let title = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let sheet = if bytes.starts_with(b"WORKSHOP-SHEET") {
            Sheet::load_text(&String::from_utf8_lossy(&bytes))?
        } else if bytes.len() >= 4 && bytes[0] == 0 && bytes[1] == 0 && bytes[2] == 2 && bytes[3] == 0 {
            Sheet::load_wks(&bytes)?
        } else {
            Sheet::from_csv(&String::from_utf8_lossy(&bytes))
        };
        let mut doc = SheetDoc::with_sheet(sheet, title);
        if doc.charts.is_empty() && !bytes.starts_with(b"WORKSHOP-SHEET") && bytes.first() == Some(&0) {
            doc.charts = chart::charts_from_wks(&bytes);
        }
        Ok(doc)
    }

    pub fn to_csv(&self) -> String {
        self.sheet.to_csv()
    }

    // ---- things stored in the file besides the cells ----

    fn write_extras(&mut self) {
        let mut x = Vec::new();
        x.push(format!("page {}", self.setup.to_line()));
        x.push(format!("freeze {} {}", self.freeze.0, self.freeze.1));
        if let Some(a) = self.print_area {
            x.push(format!("printarea {}", a.name()));
        }
        if !self.breaks.is_empty() {
            x.push(format!("breaks {}", self.breaks.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(" ")));
        }
        for c in &self.charts {
            x.push(format!("chart {}", c.to_line()));
        }
        self.sheet.extras = x;
    }

    fn read_extras(&mut self) {
        let extras = self.sheet.extras.clone();
        for line in extras {
            let (k, v) = line.split_once(' ').unwrap_or((line.as_str(), ""));
            match k {
                "page" => self.setup = PageSetup::from_line(v),
                "freeze" => {
                    let n: Vec<usize> = v.split_whitespace().filter_map(|s| s.parse().ok()).collect();
                    if n.len() == 2 {
                        self.freeze = (n[0].min(MAX_ROWS - 1), n[1].min(MAX_COLS - 1));
                    }
                }
                "printarea" => self.print_area = calc::parse_range(v),
                "breaks" => self.breaks = v.split_whitespace().filter_map(|s| s.parse().ok()).collect(),
                "chart" => {
                    if let Some(c) = Chart::from_line(v) {
                        if self.charts.len() < MAX_CHARTS {
                            self.charts.push(c);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    // ---- selection helpers ----

    fn selection(&self) -> Range {
        match self.anchor {
            Some((r, c)) => Range::new(r, c, self.cur.0, self.cur.1),
            None => Range::cell(self.cur.0, self.cur.1),
        }
    }

    fn move_to(&mut self, r: i64, c: i64, extend: bool) {
        let r = r.clamp(0, MAX_ROWS as i64 - 1) as usize;
        let c = c.clamp(0, MAX_COLS as i64 - 1) as usize;
        if extend || self.ext {
            if self.anchor.is_none() {
                self.anchor = Some(self.cur);
            }
        } else {
            self.anchor = None;
        }
        self.cur = (r, c);
        self.scroll_into_view();
    }

    fn scroll_into_view(&mut self) {
        let (fr, fc) = self.freeze;
        self.top = self.top.max(fr);
        self.left = self.left.max(fc);
        if self.cur.0 >= fr {
            if self.cur.0 < self.top {
                self.top = self.cur.0;
            }
            let rows = self.vis_rows.saturating_sub(fr).max(1);
            if self.cur.0 >= self.top + rows {
                self.top = self.cur.0 + 1 - rows;
            }
        }
        if self.cur.1 >= fc {
            if self.cur.1 < self.left {
                self.left = self.cur.1;
            }
            // widen-aware: scroll right until the cursor column fits
            loop {
                let cols = self.columns_from(self.left);
                if cols.iter().any(|&(c, _, _)| c == self.cur.1) || self.left >= self.cur.1 {
                    break;
                }
                self.left += 1;
            }
        }
    }

    /// Visible scrolling columns starting at `left`: (column, x offset within the cell area, width).
    fn columns_from(&self, left: usize) -> Vec<(usize, i32, i32)> {
        let total = (self.grid_rect.w - ROW_HDR).max(10);
        let mut v = Vec::new();
        let mut x = 0;
        for c in 0..self.freeze.1.min(MAX_COLS) {
            let w = self.sheet.col_width(c) as i32;
            if x + w > total {
                break;
            }
            v.push((c, x, w));
            x += w;
        }
        let mut c = left.max(self.freeze.1);
        while c < MAX_COLS {
            let w = self.sheet.col_width(c) as i32;
            if x + w > total && !v.is_empty() && v.len() > self.freeze.1 {
                break;
            }
            if x >= total {
                break;
            }
            v.push((c, x, w.min(total - x)));
            x += w;
            c += 1;
        }
        v
    }

    fn visible_rows(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.freeze.0.min(self.vis_rows)).collect();
        let rest = self.vis_rows.saturating_sub(v.len());
        let start = self.top.max(self.freeze.0);
        for r in start..(start + rest).min(MAX_ROWS) {
            v.push(r);
        }
        v
    }

    fn protected(&self, ui: &mut Ui, range: Range) -> bool {
        if !self.sheet.protect {
            return false;
        }
        let used = self.sheet.used_range();
        let r2 = range.r2.min(used.map(|u| u.r2).unwrap_or(0).max(range.r1));
        let c2 = range.c2.min(used.map(|u| u.c2).unwrap_or(0).max(range.c1));
        for r in range.r1..=r2 {
            for c in range.c1..=c2 {
                if self.sheet.locked(r, c) {
                    alert(ui, "Cannot change locked cells while Protect Data is on.");
                    return true;
                }
            }
        }
        false
    }

    // ---- cell entry ----

    fn start_edit(&mut self, initial: &str, typed: bool) {
        let buf: Vec<char> = initial.chars().collect();
        let cur = buf.len();
        self.edit = Some(Edit { buf, cur, typed, point: None });
        self.anchor = None;
        self.ext = false;
    }

    fn commit_edit(&mut self, ui: &mut Ui) -> bool {
        let Some(e) = self.edit.as_ref() else { return true };
        let text: String = e.buf.iter().collect();
        let (r, c) = self.cur;
        if self.protected(ui, Range::cell(r, c)) {
            self.edit = None;
            return false;
        }
        match self.sheet.set_input(r, c, &text) {
            Ok(()) => {
                self.edit = None;
                self.dirty = true;
                true
            }
            Err(msg) => {
                alert(ui, &msg);
                if let Some(e) = self.edit.as_mut() {
                    e.typed = false;
                    e.point = None;
                }
                false
            }
        }
    }

    /// Can the cursor keys point at cells right now (formula being typed, cursor after an operator)?
    fn can_point(e: &Edit) -> bool {
        if !e.typed || e.buf.first() != Some(&'=') && e.buf.first() != Some(&'+') && e.buf.first() != Some(&'-') {
            return false;
        }
        if e.point.is_some() {
            return true;
        }
        if e.cur != e.buf.len() {
            return false;
        }
        matches!(e.buf.last(), Some('=' | '+' | '-' | '*' | '/' | '^' | '(' | ',' | '<' | '>' | '&' | '|' | '~' | ':'))
    }

    fn point_move(&mut self, dr: i64, dc: i64, extend: bool) {
        let cur = self.cur;
        let Some(e) = self.edit.as_mut() else { return };
        let (pr, pc, anchor, start, old_len) = match &e.point {
            Some(p) => (p.r as i64, p.c as i64, p.anchor, p.start, p.len),
            None => (cur.0 as i64, cur.1 as i64, None, e.cur, 0),
        };
        let nr = (pr + dr).clamp(0, MAX_ROWS as i64 - 1) as usize;
        let nc = (pc + dc).clamp(0, MAX_COLS as i64 - 1) as usize;
        let anchor = if extend { anchor.or(Some((pr as usize, pc as usize))) } else { None };
        let text = match anchor {
            Some((ar, ac)) => Range::new(ar, ac, nr, nc).name(),
            None => cell_name(nr, nc),
        };
        let chars: Vec<char> = text.chars().collect();
        e.buf.splice(start..start + old_len, chars.iter().copied());
        e.cur = start + chars.len();
        e.point = Some(Point { start, len: chars.len(), r: nr, c: nc, anchor });
    }

    fn edit_key(&mut self, ui: &mut Ui, k: KeyEvent) -> bool {
        let pointing = self.edit.as_ref().map(Self::can_point).unwrap_or(false);
        let typed = self.edit.as_ref().map(|e| e.typed).unwrap_or(false);
        let dir = match k.key {
            Key::Up => Some((-1i64, 0i64)),
            Key::Down => Some((1, 0)),
            Key::Left => Some((0, -1)),
            Key::Right => Some((0, 1)),
            _ => None,
        };
        if let (Some((dr, dc)), true) = (dir, pointing) {
            self.point_move(dr, dc, k.shift);
            return true;
        }
        if let (Some((dr, dc)), true) = (dir, typed) {
            if self.commit_edit(ui) {
                self.move_to(self.cur.0 as i64 + dr, self.cur.1 as i64 + dc, false);
            }
            return true;
        }
        match k.key {
            Key::Enter => {
                self.commit_edit(ui);
            }
            Key::Tab => {
                if self.commit_edit(ui) {
                    self.move_to(self.cur.0 as i64, self.cur.1 as i64 + if k.shift { -1 } else { 1 }, false);
                }
            }
            Key::BackTab => {
                if self.commit_edit(ui) {
                    self.move_to(self.cur.0 as i64, self.cur.1 as i64 - 1, false);
                }
            }
            Key::Esc => self.edit = None,
            Key::Up | Key::Down => {
                if self.commit_edit(ui) {
                    let d = if k.key == Key::Up { -1 } else { 1 };
                    self.move_to(self.cur.0 as i64 + d, self.cur.1 as i64, false);
                }
            }
            _ => {
                let Some(e) = self.edit.as_mut() else { return true };
                e.point = None;
                match k.key {
                    Key::Left => e.cur = e.cur.saturating_sub(1),
                    Key::Right => e.cur = (e.cur + 1).min(e.buf.len()),
                    Key::Home => e.cur = 0,
                    Key::End => e.cur = e.buf.len(),
                    Key::Backspace => {
                        if e.cur > 0 {
                            e.cur -= 1;
                            e.buf.remove(e.cur);
                        } else if e.buf.is_empty() {
                            self.edit = None;
                        }
                    }
                    Key::Delete => {
                        if e.cur < e.buf.len() {
                            e.buf.remove(e.cur);
                        }
                    }
                    Key::F(2) => e.typed = false,
                    Key::Char(ch) if !k.ctrl && !k.alt => {
                        if e.buf.len() < 254 {
                            e.buf.insert(e.cur, ch);
                            e.cur += 1;
                        }
                    }
                    _ => {}
                }
            }
        }
        true
    }

    // ---- pending move / copy ----

    fn begin_pending(&mut self, ui: &mut Ui, kind: Pend) {
        let src = self.selection();
        if kind == Pend::Move && self.protected(ui, src) {
            return;
        }
        self.pending = Some((kind, src));
        self.anchor = None;
        self.ext = false;
    }

    fn finish_pending(&mut self, ui: &mut Ui) {
        let Some((kind, src)) = self.pending.take() else { return };
        let (r, c) = self.cur;
        let dest = Range::new(r, c, (r + src.rows() - 1).min(MAX_ROWS - 1), (c + src.cols() - 1).min(MAX_COLS - 1));
        if self.protected(ui, dest) {
            return;
        }
        match kind {
            Pend::Move => self.sheet.move_range(src, r, c),
            Pend::Copy => self.sheet.copy_range(src, r, c),
            Pend::Values => self.sheet.copy_values(src, r, c),
            Pend::Add | Pend::Subtract => {
                // combine the source values into the destination cells
                let mut vals = Vec::new();
                for rr in src.r1..=src.r2 {
                    for cc in src.c1..=src.c2 {
                        vals.push((rr - src.r1, cc - src.c1, self.sheet.value(rr, cc)));
                    }
                }
                for (dr, dc, v) in vals {
                    let (tr, tc) = (r + dr, c + dc);
                    if tr >= MAX_ROWS || tc >= MAX_COLS {
                        continue;
                    }
                    let a = self.sheet.value(tr, tc).as_number().unwrap_or(0.0);
                    let b = v.as_number().unwrap_or(0.0);
                    let res = if kind == Pend::Add { a + b } else { a - b };
                    let _ = self.sheet.set_input(tr, tc, &trim_num(res));
                }
            }
        }
        self.dirty = true;
    }

    // ---- drawing ----

    fn draw_grid(&mut self, ui: &mut Ui, inner: Rect, frame: Rect, active: bool) {
        let t = ui.theme.clone();
        self.grid_rect = inner;
        self.vis_rows = (inner.h - 1).max(1) as usize;
        self.scroll_into_view();
        let cols = self.columns_from(self.left);
        self.vis_cols = cols.len().max(1);
        let rows = self.visible_rows();
        let sel = self.selection();
        let has_sel = self.anchor.is_some();
        let cx0 = inner.x + ROW_HDR;
        // header row
        ui.screen.fill(Rect::new(inner.x, inner.y, inner.w, 1), ' ', t.header);
        for &(c, x, w) in &cols {
            let name = col_name(c);
            let off = ((w - name.len() as i32) / 2).max(0);
            ui.screen.print(cx0 + x + off, inner.y, &name, t.header);
        }
        let sel_style = t.menu;
        let old_clip = ui.screen.set_clip(Rect::new(inner.x, inner.y, inner.w, inner.h));
        for (ri, &r) in rows.iter().enumerate() {
            let y = inner.y + 1 + ri as i32;
            ui.screen.print_pad(inner.x, y, &format!("{}", r + 1), ROW_HDR, t.header);
            ui.screen.fill(Rect::new(cx0, y, inner.w - ROW_HDR, 1), ' ', t.text);
            // first pass: backgrounds
            for &(c, x, w) in &cols {
                let is_cur = (r, c) == self.cur;
                let st = if is_cur { t.cell_cursor } else if has_sel && sel.contains(r, c) { sel_style } else { t.text };
                if st != t.text {
                    ui.screen.fill(Rect::new(cx0 + x, y, w, 1), ' ', st);
                }
            }
            // second pass: contents
            for (ci, &(c, x, w)) in cols.iter().enumerate() {
                let is_cur = (r, c) == self.cur;
                let base = if is_cur { t.cell_cursor } else if has_sel && sel.contains(r, c) { sel_style } else { t.text };
                if is_cur && self.edit.is_some() {
                    let e = self.edit.as_ref().unwrap();
                    let n = e.buf.len();
                    let start = n.saturating_sub(w.max(1) as usize);
                    let s: String = e.buf[start..].iter().collect();
                    ui.screen.print_pad(cx0 + x, y, &s, w, base);
                    continue;
                }
                if self.sheet.is_empty(r, c) {
                    continue;
                }
                let v = self.sheet.value(r, c);
                let cs = self.sheet.style(r, c);
                let st = styled(base, t.text, cs.bold, cs.underline, cs.italic);
                let formula_shown = self.sheet.show_formulas && self.sheet.is_formula(r, c);
                let (text, is_text) = if formula_shown {
                    (self.sheet.input_text(r, c), true)
                } else {
                    match &v {
                        Value::Text(s) => (s.clone(), true),
                        other => (calc::format_value(other, self.sheet.format(r, c), (w - 1).max(1) as usize), false),
                    }
                };
                let len = text.chars().count() as i32;
                let align = if formula_shown { Align::Left } else { self.sheet.effective_align(r, c) };
                if is_text && align == Align::Left {
                    // long text runs on over empty neighbours
                    let mut room = w;
                    for &(c2, _, w2) in &cols[ci + 1..] {
                        if !self.sheet.is_empty(r, c2) || (r, c2) == self.cur && self.edit.is_some() {
                            break;
                        }
                        room += w2;
                    }
                    let shown: String = text.chars().take(room.max(0) as usize).collect();
                    // keep neighbour highlighting: draw char by char with each cell's own colours
                    let mut px = cx0 + x;
                    for ch in shown.chars() {
                        let under = ui.screen.get(px, y).st;
                        let here = if under.bg == st.bg { st } else { Style { fg: under.fg, bg: under.bg, attr: st.attr } };
                        ui.screen.put(px, y, ch, here);
                        px += 1;
                    }
                } else {
                    let shown: String = if len > w { text.chars().take(w as usize).collect() } else { text.clone() };
                    let len = shown.chars().count() as i32;
                    let px = match align {
                        Align::Left => cx0 + x,
                        Align::Center => cx0 + x + ((w - len) / 2).max(0),
                        _ => cx0 + x + (w - 1 - len).max(0),
                    };
                    ui.screen.print(px, y, &shown, st);
                }
            }
        }
        ui.screen.set_clip(old_clip);
        // scroll bars
        draw_vscroll(ui, frame.right() - 1, frame.y + 2, frame.h - 3, self.top, MAX_ROWS.min(self.sheet.used_range().map(|u| u.r2 + 50).unwrap_or(100)));
        draw_hscroll(ui, frame.x + 2, frame.bottom() - 1, frame.w - 3, self.left, MAX_COLS.min(self.sheet.used_range().map(|u| u.c2 + 20).unwrap_or(26)));
        // the two split-bar handles of the original
        ui.screen.put(frame.x + 1, frame.bottom() - 1, '║', t.scrollbar);
        ui.screen.put(frame.right() - 1, frame.y + 1, '═', t.scrollbar);
        let _ = active;
    }

    // ---- commands with dialogs ----

    fn decimals_dialog(&self, ui: &mut Ui) -> Option<u8> {
        let mut d = Dialog::new("", 33, 7);
        let n = d.text(2, 1, "Number of ~decimals:", 5, "2");
        d.ok_cancel();
        loop {
            d.run(ui)?;
            match d.text_value(n).parse::<u8>() {
                Ok(v) if v <= 7 => return Some(v),
                _ => alert(ui, "Number of decimals not valid: use 0 to 7."),
            }
        }
    }

    fn time_date_dialog(&self, ui: &mut Ui) -> Option<Format> {
        let mut d = Dialog::new("", 50, 13);
        let show = d.radio(2, 0, "Show:", &["~Month, day, year", "Month, ~year", "Month, ~day", "Month ~only", "~Hour, minute, second", "Hour, minu~te"], 0);
        let date = d.radio(32, 0, "Date:", &["~Short", "~Long"], 0);
        let time = d.radio(32, 4, "Time:", &["~24 hour", "~12 hour"], 1);
        d.ok_cancel();
        d.run(ui)?;
        let long = d.selected(date) == 1;
        let h24 = d.selected(time) == 0;
        let f = match d.selected(show) {
            0 => {
                if long {
                    DateFmt::MDYLong
                } else {
                    DateFmt::MDYShort
                }
            }
            1 => {
                if long {
                    DateFmt::MYLong
                } else {
                    DateFmt::MYShort
                }
            }
            2 => {
                if long {
                    DateFmt::MDLong
                } else {
                    DateFmt::MDShort
                }
            }
            3 => DateFmt::MonthOnly,
            4 => {
                if h24 {
                    DateFmt::HMS24
                } else {
                    DateFmt::HMS12
                }
            }
            _ => {
                if h24 {
                    DateFmt::HM24
                } else {
                    DateFmt::HM12
                }
            }
        };
        Some(Format::DateTime(f))
    }

    fn style_dialog(&mut self, ui: &mut Ui) {
        let (r, c) = self.cur;
        let a = self.sheet.align(r, c);
        let s = self.sheet.style(r, c);
        let mut d = Dialog::new("", 39, 11);
        let al = d.radio(
            2,
            0,
            "Alignment:",
            &["~General", "~Left", "~Right", "~Center"],
            match a {
                Align::General => 0,
                Align::Left => 1,
                Align::Right => 2,
                Align::Center => 3,
            },
        );
        d.label(19, 0, "Styles:");
        let b = d.check(19, 1, "~Bold", s.bold);
        let u = d.check(19, 2, "~Underline", s.underline);
        let i = d.check(19, 3, "~Italic", s.italic);
        let lk = d.check(2, 6, "Loc~ked", self.sheet.locked(r, c));
        d.ok_cancel();
        if d.run(ui).is_none() {
            return;
        }
        let range = self.selection();
        self.sheet.set_align(range, [Align::General, Align::Left, Align::Right, Align::Center][d.selected(al).min(3)]);
        self.sheet.set_style(range, calc::Style { bold: d.checked(b), underline: d.checked(u), italic: d.checked(i) });
        self.sheet.set_locked(range, d.checked(lk));
        self.dirty = true;
    }

    fn width_dialog(&mut self, ui: &mut Ui) {
        let mut d = Dialog::new("", 24, 7);
        let w = d.text(2, 1, "~Width:", 5, &self.sheet.col_width(self.cur.1).to_string());
        d.ok_cancel();
        loop {
            if d.run(ui).is_none() {
                return;
            }
            match d.text_value(w).parse::<usize>() {
                Ok(v) if v <= 79 => {
                    let sel = self.selection();
                    for c in sel.c1..=sel.c2 {
                        self.sheet.set_col_width(c, v);
                    }
                    self.dirty = true;
                    return;
                }
                _ => alert(ui, "Column width not valid: use 0 to 79."),
            }
        }
    }

    fn row_or_col_dialog(&self, ui: &mut Ui) -> Option<bool> {
        let sel = self.selection();
        // whole rows or columns selected: no need to ask
        if sel.c1 == 0 && sel.c2 == MAX_COLS - 1 {
            return Some(true);
        }
        if sel.r1 == 0 && sel.r2 == MAX_ROWS - 1 {
            return Some(false);
        }
        let mut d = Dialog::new("", 24, 7);
        let rc = d.radio(2, 0, "", &["~Row", "~Column"], 0);
        d.ok_cancel();
        d.run(ui)?;
        Some(d.selected(rc) == 0)
    }

    fn fill_series_dialog(&mut self, ui: &mut Ui) {
        let mut d = Dialog::new("", 24, 13);
        let units = d.radio(2, 0, "Units:", &["~Number", "~Day", "~Weekday", "~Month", "~Year"], 0);
        let step = d.text(2, 7, "~Step by:", 5, "1");
        d.ok_cancel();
        loop {
            if d.run(ui).is_none() {
                return;
            }
            match d.text_value(step).parse::<f64>() {
                Ok(s) => {
                    let unit = [SeriesUnit::Number, SeriesUnit::Day, SeriesUnit::Weekday, SeriesUnit::Month, SeriesUnit::Year][d.selected(units).min(4)];
                    let sel = self.selection();
                    if self.sheet.value(sel.r1, sel.c1).as_number().is_none() {
                        alert(ui, "Starting value must be a number or date.");
                        return;
                    }
                    self.sheet.fill_series(sel, unit, s);
                    self.dirty = true;
                    return;
                }
                Err(_) => alert(ui, "Step value not valid."),
            }
        }
    }

    fn range_name_dialog(&mut self, ui: &mut Ui) {
        loop {
            let names = self.sheet.names();
            let items: Vec<String> = names.iter().map(|(n, r)| format!("{:<16} {}", n, r.name())).collect();
            let mut d = Dialog::new("", 40, 14);
            let name = d.text(2, 0, "~Name:", 16, "");
            let list = d.list(1, 2, 35, 8, "N~ames:", items, 0);
            d.button_row(&[("~Create", 1), ("~Delete", 2), ("Done", 0)]);
            let out = d.run_with(ui, &mut |d, ev| match ev {
                DlgEvent::Changed(id) if *id == list => {
                    if let Some(s) = d.selected_item(list) {
                        d.set_text(name, s.split_whitespace().next().unwrap_or(""));
                    }
                    Some(DlgAction::Continue)
                }
                DlgEvent::Activate(_) => Some(DlgAction::Continue),
                _ => None,
            });
            let n = d.text_value(name);
            match out {
                Some(1) => {
                    if n.is_empty() || n.contains(' ') || calc::parse_cell_ref(&n).is_some() {
                        alert(ui, "Name not valid.");
                    } else {
                        self.sheet.set_name(&n, self.selection());
                        self.dirty = true;
                    }
                }
                Some(2) => {
                    if !n.is_empty() {
                        self.sheet.delete_name(&n);
                        self.dirty = true;
                    }
                }
                _ => return,
            }
        }
    }

    fn goto_dialog(&mut self, ui: &mut Ui) {
        let items: Vec<String> = self.sheet.names().iter().map(|(n, _)| n.clone()).collect();
        let mut d = Dialog::new("", 40, 14);
        let to = d.text(2, 0, "~Go to:", 16, "");
        let list = d.list(1, 2, 35, 8, "~Names:", items, 0);
        d.ok_cancel();
        loop {
            let out = d.run_with(ui, &mut |d, ev| match ev {
                DlgEvent::Changed(id) if *id == list => {
                    if let Some(s) = d.selected_item(list) {
                        d.set_text(to, &s);
                    }
                    Some(DlgAction::Continue)
                }
                _ => None,
            });
            if out.is_none() {
                return;
            }
            match self.sheet.resolve_range(&d.text_value(to)) {
                Some(r) => {
                    self.ext = false;
                    if r.rows() > 1 || r.cols() > 1 {
                        self.anchor = Some((r.r1, r.c1));
                        self.cur = (r.r2, r.c2);
                    } else {
                        self.anchor = None;
                        self.cur = (r.r1, r.c1);
                    }
                    self.scroll_into_view();
                    return;
                }
                None => alert(ui, "Reference not valid."),
            }
        }
    }

    fn search(&mut self, ui: &mut Ui, ask: bool) {
        if ask || self.last_search.is_empty() {
            let mut d = Dialog::new("", 40, 10);
            let s = d.text(2, 0, "~Search for:", 20, &self.last_search);
            let by = d.radio(2, 2, "Search by:", &["~Rows", "~Columns"], if self.search_by_rows { 0 } else { 1 });
            d.ok_cancel();
            if d.run(ui).is_none() {
                return;
            }
            self.last_search = d.text_value(s);
            self.search_by_rows = d.selected(by) == 0;
        }
        if self.last_search.is_empty() {
            return;
        }
        match self.sheet.find(&self.last_search, self.cur, self.search_by_rows) {
            Some((r, c)) => self.move_to(r as i64, c as i64, false),
            None => alert(ui, "No match found."),
        }
    }

    fn sort_dialog(&mut self, ui: &mut Ui) {
        let sel = self.selection();
        let mut d = Dialog::new("", 36, 15);
        let c1 = d.text(2, 0, "~1st Column:", 6, &col_name(sel.c1));
        let o1 = d.radio(4, 1, "", &["~Ascend", "~Descend"], 0);
        let c2 = d.text(2, 4, "~2nd Column:", 6, "");
        let o2 = d.radio(4, 5, "", &["A~scend", "D~escend"], 0);
        let c3 = d.text(2, 8, "~3rd Column:", 6, "");
        let o3 = d.radio(4, 9, "", &["As~cend", "Desce~nd"], 0);
        d.ok_cancel();
        loop {
            if d.run(ui).is_none() {
                return;
            }
            let mut keys = Vec::new();
            let mut bad = false;
            for (ci, oi) in [(c1, o1), (c2, o2), (c3, o3)] {
                let s = d.text_value(ci);
                if s.is_empty() {
                    continue;
                }
                match calc::parse_col(&s) {
                    Some(c) => keys.push((c, d.selected(oi) == 0)),
                    None => bad = true,
                }
            }
            if bad || keys.is_empty() {
                alert(ui, "Column not valid.");
                continue;
            }
            // one cell selected: sort every used row
            let range = if sel.rows() == 1 { self.sheet.used_range().map(|u| Range::new(u.r1, 0, u.r2, MAX_COLS - 1)).unwrap_or(sel) } else { sel };
            if self.protected(ui, range) {
                return;
            }
            self.sheet.sort_rows(range, &keys);
            self.dirty = true;
            return;
        }
    }

    // ---- printing ----

    /// The sheet as plain lines, split into strips of columns that fit the page width.
    fn print_lines(&self, labels: bool) -> Vec<String> {
        let Some(used) = self.sheet.used_range() else { return Vec::new() };
        let area = self.print_area.unwrap_or(used);
        let cols_per_page = self.setup.text_cols();
        let lead = if labels { 5 } else { 0 };
        // column strips
        let mut strips: Vec<(usize, usize)> = Vec::new();
        let mut start = area.c1;
        let mut w = lead;
        for c in area.c1..=area.c2 {
            let cw = self.sheet.col_width(c);
            if w + cw > cols_per_page && c > start {
                strips.push((start, c - 1));
                start = c;
                w = lead;
            }
            w += cw;
        }
        strips.push((start, area.c2));
        let mut out = Vec::new();
        for (si, &(s, e)) in strips.iter().enumerate() {
            if si > 0 {
                out.push("\x0c".to_string());
            }
            if labels {
                let mut line = " ".repeat(lead);
                for c in s..=e {
                    let cw = self.sheet.col_width(c);
                    let n = col_name(c);
                    let pad = cw.saturating_sub(n.len()) / 2;
                    line.push_str(&format!("{}{:<w$}", " ".repeat(pad), n, w = cw - pad.min(cw)));
                }
                out.push(line.trim_end().to_string());
            }
            for r in area.r1..=area.r2 {
                if self.breaks.contains(&r) && r > area.r1 {
                    out.push("\x0c".to_string());
                }
                let mut line: Vec<char> = Vec::new();
                if labels {
                    line.extend(format!("{:<5}", r + 1).chars());
                }
                let base = line.len();
                let mut x = 0usize;
                for c in s..=e {
                    let cw = self.sheet.col_width(c);
                    if !self.sheet.is_empty(r, c) {
                        let v = self.sheet.value(r, c);
                        let (text, is_text) = match &v {
                            Value::Text(t) => (t.clone(), true),
                            o => (calc::format_value(o, self.sheet.format(r, c), cw.saturating_sub(1).max(1)), false),
                        };
                        let len = text.chars().count();
                        let align = self.sheet.effective_align(r, c);
                        let px = match align {
                            Align::Left => x,
                            Align::Center => x + cw.saturating_sub(len) / 2,
                            _ => x + cw.saturating_sub(1 + len),
                        };
                        let limit = if is_text && align == Align::Left { usize::MAX } else { cw };
                        while line.len() < base + px {
                            line.push(' ');
                        }
                        for (i, ch) in text.chars().take(limit).enumerate() {
                            let pos = base + px + i;
                            if pos < line.len() {
                                if line[pos] == ' ' {
                                    line[pos] = ch;
                                }
                            } else {
                                line.push(ch);
                            }
                        }
                    }
                    x += cw;
                }
                let s: String = line.into_iter().collect();
                out.push(s.trim_end().chars().take(cols_per_page).collect());
            }
        }
        out
    }

    // ---- charts ----

    fn new_chart(&mut self, ui: &mut Ui) {
        if self.charts.len() >= MAX_CHARTS {
            alert(ui, "No more than 8 charts are allowed in each spreadsheet.");
            return;
        }
        let sel = self.selection();
        let mut n = self.charts.len() + 1;
        while self.charts.iter().any(|c| c.name == format!("Chart{}", n)) {
            n += 1;
        }
        match Chart::from_selection(&self.sheet, sel, format!("Chart{}", n)) {
            Some(c) => {
                self.charts.push(c);
                self.view_chart = Some(self.charts.len() - 1);
                self.dirty = true;
                self.show_chart(ui);
            }
            None => alert(ui, "Series not selected. Select the cells holding the numbers to chart, then choose New Chart."),
        }
    }

    /// Fill the whole screen with the current chart until a key is pressed.
    fn show_chart(&mut self, ui: &mut Ui) {
        let Some(ci) = self.view_chart.filter(|&i| i < self.charts.len()) else { return };
        loop {
            let t = ui.theme.clone();
            let full = Rect::new(0, 0, ui.screen.w, ui.screen.h);
            ui.screen.reset_clip();
            ui.screen.cursor = None;
            ui.screen.fill(full, ' ', t.text);
            chart::draw(&mut ui.screen, Rect::new(1, 0, full.w - 2, full.h), &self.charts[ci], &self.sheet, &t, true);
            match ui.read_event(std::time::Duration::from_millis(500)) {
                tui::Event::Key(_) => break,
                tui::Event::Mouse(m) if m.kind == MouseKind::Down => break,
                _ => {}
            }
        }
    }

    fn charts_dialog(&mut self, ui: &mut Ui) {
        loop {
            if self.charts.is_empty() {
                alert(ui, "No charts defined. Select cells and choose New Chart.");
                return;
            }
            let items: Vec<String> = self.charts.iter().map(|c| c.name.clone()).collect();
            let mut d = Dialog::new("", 40, 15);
            let list = d.list(1, 0, 20, 9, "~Charts:", items, self.view_chart.unwrap_or(0));
            let name = d.text(2, 10, "~Name:", 16, "");
            d.button_row(&[("~Rename", 1), ("~Delete", 2), ("~Copy", 3), ("Done", 0)]);
            let out = d.run_with(ui, &mut |_d, ev| match ev {
                DlgEvent::Activate(_) => Some(DlgAction::Continue),
                _ => None,
            });
            let i = d.selected(list).min(self.charts.len() - 1);
            let n = d.text_value(name);
            match out {
                Some(1) => {
                    if n.is_empty() || self.charts.iter().any(|c| c.name.eq_ignore_ascii_case(&n)) {
                        alert(ui, "Name not valid or already used.");
                    } else {
                        self.charts[i].name = n;
                        self.dirty = true;
                    }
                }
                Some(2) => {
                    if confirm(ui, &format!("OK to delete chart {}?", self.charts[i].name)) {
                        self.charts.remove(i);
                        self.view_chart = None;
                        self.dirty = true;
                        if self.charts.is_empty() {
                            return;
                        }
                    }
                }
                Some(3) => {
                    if self.charts.len() >= MAX_CHARTS {
                        alert(ui, "No more than 8 charts are allowed in each spreadsheet.");
                    } else {
                        let mut c = self.charts[i].clone();
                        c.name = if n.is_empty() || self.charts.iter().any(|x| x.name.eq_ignore_ascii_case(&n)) { format!("{}b", c.name) } else { n };
                        self.charts.push(c);
                        self.dirty = true;
                    }
                }
                _ => return,
            }
        }
    }

    /// Make the selected cells the given series (0-5 = Y-series, 6 = X-series).
    fn set_series(&mut self, ui: &mut Ui, which: usize) {
        let Some(ci) = self.view_chart else { return };
        let mut sel = self.selection();
        if let Some(u) = self.sheet.used_range() {
            // a whole row or column means its used part
            sel = Range::new(sel.r1, sel.c1, sel.r2.min(u.r2.max(sel.r1)), sel.c2.min(u.c2.max(sel.c1)));
        }
        if sel.rows() > 1 && sel.cols() > 1 {
            alert(ui, "A series must be part of one row or one column.");
            return;
        }
        if which == 6 {
            self.charts[ci].x = Some(sel);
        } else {
            self.charts[ci].y[which] = Some(sel);
        }
        self.dirty = true;
    }

    fn series_labels(&self, ci: usize) -> Vec<String> {
        let c = &self.charts[ci];
        let mut v = Vec::new();
        for (i, n) in ORDINALS.iter().enumerate() {
            v.push(match c.y[i] {
                Some(r) => format!("{} Y ({})", n, r.name()),
                None => format!("{} Y", n),
            });
        }
        v.push(match c.x {
            Some(r) => format!("X ({})", r.name()),
            None => "X".to_string(),
        });
        v
    }

    fn series_dialog(&mut self, ui: &mut Ui) {
        let Some(ci) = self.view_chart else { return };
        let mut at = 0;
        loop {
            let mut d = Dialog::new("", 31, 14);
            let list = d.list(1, 0, 25, 9, "~Series:", self.series_labels(ci), at);
            d.button_row(&[("~Go To", 1), ("~Delete", 2), ("Done", 0)]);
            let out = d.run_with(ui, &mut |_d, ev| match ev {
                DlgEvent::Activate(_) => Some(DlgAction::Close(Some(1))),
                _ => None,
            });
            at = d.selected(list).min(6);
            let range = if at == 6 { self.charts[ci].x } else { self.charts[ci].y[at] };
            match out {
                Some(1) => {
                    if let Some(r) = range {
                        self.ext = false;
                        self.anchor = if r.rows() > 1 || r.cols() > 1 { Some((r.r1, r.c1)) } else { None };
                        self.cur = (r.r2, r.c2);
                        self.scroll_into_view();
                    }
                    return;
                }
                Some(2) => {
                    if at == 6 {
                        self.charts[ci].x = None;
                    } else {
                        self.charts[ci].y[at] = None;
                    }
                    self.dirty = true;
                }
                _ => return,
            }
        }
    }

    fn titles_dialog(&mut self, ui: &mut Ui) {
        let Some(ci) = self.view_chart else { return };
        let c = &self.charts[ci];
        let mut d = Dialog::new("", 43, 9);
        let a = d.text(2, 0, "Chart ~title:", 21, &c.title);
        let b = d.text(2, 1, "~Subtitle:   ", 21, &c.subtitle);
        let x = d.text(2, 2, "~X-axis:     ", 21, &c.x_title);
        let y = d.text(2, 3, "~Y-axis:     ", 21, &c.y_title);
        d.ok_cancel();
        if d.run(ui).is_none() {
            return;
        }
        let c = &mut self.charts[ci];
        c.title = d.text_value(a);
        c.subtitle = d.text_value(b);
        c.x_title = d.text_value(x);
        c.y_title = d.text_value(y);
        self.dirty = true;
    }

    fn legends_dialog(&mut self, ui: &mut Ui) {
        let Some(ci) = self.view_chart else { return };
        let mut at = 0;
        loop {
            let items: Vec<String> = ORDINALS.iter().enumerate().map(|(i, n)| format!("{} Y  {}", n, self.charts[ci].legends[i])).collect();
            let mut d = Dialog::new("", 34, 16);
            let list = d.list(1, 0, 28, 8, "~Series:", items, at);
            let text = d.text(2, 9, "~Legend:", 16, &self.charts[ci].legends[at]);
            d.button_row(&[("~Create", 1), ("Done", 0)]);
            let legends = self.charts[ci].legends.clone();
            let out = d.run_with(ui, &mut |d, ev| match ev {
                DlgEvent::Changed(id) if *id == list => {
                    let i = d.selected(list).min(5);
                    d.set_text(text, &legends[i]);
                    Some(DlgAction::Continue)
                }
                DlgEvent::Activate(_) => Some(DlgAction::Continue),
                _ => None,
            });
            at = d.selected(list).min(5);
            match out {
                Some(1) => {
                    self.charts[ci].legends[at] = d.text_value(text);
                    self.dirty = true;
                    at = (at + 1).min(5);
                }
                _ => return,
            }
        }
    }

    fn x_axis_dialog(&mut self, ui: &mut Ui) {
        let Some(ci) = self.view_chart else { return };
        let mut d = Dialog::new("", 30, 9);
        let freq = d.text(2, 1, "~Label frequency:", 5, &self.charts[ci].label_freq.to_string());
        d.ok_cancel();
        loop {
            if d.run(ui).is_none() {
                return;
            }
            match d.text_value(freq).parse::<usize>() {
                Ok(n) if n >= 1 => {
                    self.charts[ci].label_freq = n;
                    self.dirty = true;
                    return;
                }
                _ => alert(ui, "Label frequency must be 1 or more."),
            }
        }
    }

    fn y_axis_dialog(&mut self, ui: &mut Ui) {
        let Some(ci) = self.view_chart else { return };
        let show = |v: Option<f64>| v.map(trim_num).unwrap_or_else(|| "Auto".to_string());
        let c = &self.charts[ci];
        let mut d = Dialog::new("", 30, 11);
        let lo = d.text(2, 0, "Mi~nimum: ", 8, &show(c.y_min));
        let hi = d.text(2, 1, "Ma~ximum: ", 8, &show(c.y_max));
        let step = d.text(2, 2, "~Interval:", 8, &show(c.y_step));
        let grid = d.check(2, 4, "~Grid lines", c.show_grid);
        d.ok_cancel();
        loop {
            if d.run(ui).is_none() {
                return;
            }
            let read = |s: String| -> Result<Option<f64>, ()> {
                let s = s.trim().to_string();
                if s.is_empty() || s.eq_ignore_ascii_case("auto") {
                    Ok(None)
                } else {
                    s.parse::<f64>().map(Some).map_err(|_| ())
                }
            };
            match (read(d.text_value(lo)), read(d.text_value(hi)), read(d.text_value(step))) {
                (Ok(a), Ok(b), Ok(st)) if !matches!((a, b), (Some(x), Some(y)) if x >= y) && st.map(|v| v > 0.0).unwrap_or(true) => {
                    let c = &mut self.charts[ci];
                    c.y_min = a;
                    c.y_max = b;
                    c.y_step = st;
                    c.show_grid = d.checked(grid);
                    self.dirty = true;
                    return;
                }
                _ => alert(ui, "Type a number or Auto; the maximum must be larger than the minimum."),
            }
        }
    }

    fn chart_menus(&self) -> Vec<Menu> {
        let ci = self.view_chart.unwrap_or(0);
        let ch = &self.charts[ci.min(self.charts.len().saturating_sub(1))];
        let mut data = Vec::new();
        for (i, n) in ORDINALS.iter().enumerate() {
            data.push(MenuItem::new(&format!("~{} Y-Series", n), DATA_Y1 + i as u32, "Specifies selection as this series."));
        }
        data.push(MenuItem::new("~X-Series", DATA_X, "Specifies selection as this series."));
        data.push(MenuItem::sep());
        data.push(MenuItem::new("~Series...", DATA_SERIES, "Lists the series; goes to or deletes one."));
        data.push(MenuItem::sep());
        data.push(MenuItem::new("~Titles...", DATA_TITLES, "Specifies chart and axis titles."));
        data.push(MenuItem::new("~Legends...", DATA_LEGENDS, "Specifies Y-series legends."));
        data.push(MenuItem::new("~Data Labels...", NOT_HERE, "Specifies Y-series data point labels.").enabled(false));
        let mut fmt = Vec::new();
        for (i, k) in ChartKind::MENU.iter().enumerate() {
            fmt.push(MenuItem::new(k.label(), CF_KIND0 + i as u32, "Applies this chart format to current chart.").checked(ch.kind == *k));
        }
        fmt.push(MenuItem::sep());
        fmt.push(MenuItem::new("Title ~Font...", NOT_HERE, "Selects font for the chart title.").enabled(false));
        fmt.push(MenuItem::new("~Other Font...", NOT_HERE, "Selects font for other chart text.").enabled(false));
        fmt.push(MenuItem::sep());
        fmt.push(MenuItem::new("~Data Format...", NOT_HERE, "Specifies colors, patterns, and markers for data series.").enabled(false));
        let mut opts = common_options();
        opts.push(MenuItem::sep());
        opts.push(MenuItem::new("~X-Axis...", COPT_XAXIS, "Specifies axis scale and format."));
        opts.push(MenuItem::new("~Y-Axis...", COPT_YAXIS, "Specifies axis scale and format."));
        opts.push(MenuItem::new("~Right Y-Axis...", NOT_HERE, "Specifies axis scale and format.").enabled(false));
        opts.push(MenuItem::new("~Two Y-Axes...", NOT_HERE, "Assigns series to the left or right axis.").enabled(false));
        opts.push(MenuItem::new("~Mixed Line & Bar...", NOT_HERE, "Shows some series as lines and others as bars.").enabled(false));
        opts.push(MenuItem::sep());
        opts.push(MenuItem::new("~Format For B&W", COPT_BW, "Shows the chart with patterns instead of colors.").checked(ch.bw));
        opts.push(MenuItem::new("Show ~Legends", COPT_LEGEND, "Shows or hides the legend.").checked(ch.show_legend));
        opts.push(MenuItem::new("Show ~Border", COPT_BORDER, "Shows or hides the border around the chart.").checked(ch.show_border));
        vec![
            Menu::new(
                "~Print",
                vec![
                    MenuItem::new("~Print...", PRINT_PRINT, "Prints active chart."),
                    MenuItem::new("Page Setup & ~Margins...", PRINT_SETUP, "Sets page size and margins."),
                    MenuItem::new("Pre~view...", PRINT_PREVIEW, "Shows the chart as it will be printed."),
                    MenuItem::sep(),
                    MenuItem::new("Printer ~Setup...", PRINT_PRINTER, "Selects printer.").enabled(false),
                ],
            ),
            Menu::new("~Data", data),
            Menu::new("Forma~t", fmt),
            Menu::new("~Options", opts),
            self.view_menu(),
        ]
    }

    fn view_menu(&self) -> Menu {
        let mut items = vec![
            MenuItem::new("~Spreadsheet", VIEW_SHEET, "Displays spreadsheet.").checked(self.view_chart.is_none()),
            MenuItem::new("~New Chart", VIEW_NEW_CHART, "Creates new chart from the selected cells."),
            MenuItem::new("~Charts...", VIEW_CHARTS, "Renames, deletes, or copies charts."),
        ];
        if !self.charts.is_empty() {
            items.push(MenuItem::sep());
        }
        for (i, c) in self.charts.iter().enumerate() {
            items.push(MenuItem::new(&format!("~{} {}", i + 1, c.name), VIEW_CHART0 + i as u32, "Displays this chart.").checked(self.view_chart == Some(i)));
        }
        Menu::new("~View", items)
    }

    fn chart_lines(&self, ci: usize) -> Vec<String> {
        let cols = self.setup.text_cols() as i32;
        let rows = (self.setup.text_rows() as i32).min(30);
        let mut scr = tui::Screen::new(cols, rows);
        let theme = tui::Theme::mono();
        chart::draw(&mut scr, Rect::new(0, 0, cols, rows), &self.charts[ci], &self.sheet, &theme, false);
        (0..rows).map(|y| (0..cols).map(|x| scr.get(x, y).ch).collect::<String>().trim_end().to_string()).collect()
    }
}

const ORDINALS: [&str; 6] = ["1st", "2nd", "3rd", "4th", "5th", "6th"];

fn trim_num(v: f64) -> String {
    let s = format!("{:.10}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-" || s == "-0" {
        "0".to_string()
    } else {
        s.to_string()
    }
}

impl Doc for SheetDoc {
    fn kind(&self) -> DocKind {
        DocKind::Sheet
    }
    fn path(&self) -> Option<PathBuf> {
        self.path.clone()
    }
    fn set_path(&mut self, p: PathBuf) {
        self.path = Some(p);
    }
    fn title(&self) -> String {
        self.title.clone()
    }
    fn set_title(&mut self, t: String) {
        self.title = t;
    }
    fn dirty(&self) -> bool {
        self.dirty
    }

    fn menus(&self) -> Vec<Menu> {
        if self.view_chart.is_some() && !self.charts.is_empty() {
            return self.chart_menus();
        }
        let s = &self.sheet;
        let frozen = self.freeze != (0, 0);
        let mut opts = common_options();
        opts.push(MenuItem::sep());
        opts.push(MenuItem::new(if frozen { "Unfreeze ~Titles" } else { "Freeze ~Titles" }, OPT_FREEZE, "Keeps rows above and columns left of the cursor on screen."));
        opts.push(MenuItem::new("Show ~Formulas", OPT_FORMULAS, "Shows formulas instead of values.").checked(s.show_formulas));
        opts.push(MenuItem::new("~Protect Data", OPT_PROTECT, "Turns on or off locks that prevent changes to cells.").checked(s.protect));
        opts.push(MenuItem::sep());
        opts.push(MenuItem::new("~Manual Calculation", OPT_MANUAL, "Turns automatic calculation on or off.").checked(s.manual_calc));
        opts.push(MenuItem::new("Calculate ~Now", OPT_CALC, "Calculates all formulas now."));
        vec![
            Menu::new(
                "~Edit",
                vec![
                    MenuItem::new("~Move", EDIT_MOVE, "Moves selection to another location."),
                    MenuItem::new("~Copy", EDIT_COPY, "Copies selection to another location."),
                    MenuItem::new("Copy ~Special...", EDIT_COPY_SPECIAL, "Copies values only, or adds or subtracts values."),
                    MenuItem::new("Cl~ear", EDIT_CLEAR, "Clears contents of selected cells."),
                    MenuItem::new("~Delete Row/Column", EDIT_DELETE, "Deletes selected rows or columns."),
                    MenuItem::new("~Insert Row/Column", EDIT_INSERT, "Inserts rows or columns."),
                    MenuItem::sep(),
                    MenuItem::new("Fill ~Right", EDIT_FILL_RIGHT, "Copies leftmost cells into the rest of the selection."),
                    MenuItem::new("~Fill Down", EDIT_FILL_DOWN, "Copies topmost cells into the rest of the selection."),
                    MenuItem::new("Fi~ll Series...", EDIT_FILL_SERIES, "Fills selection with a series of numbers or dates."),
                    MenuItem::sep(),
                    MenuItem::new("Range ~Name...", EDIT_RANGE_NAME, "Names, lists, or deletes range names."),
                ],
            ),
            Menu::new(
                "~Print",
                vec![
                    MenuItem::new("~Print...", PRINT_PRINT, "Prints active file."),
                    MenuItem::new("Page Setup & ~Margins...", PRINT_SETUP, "Sets page size and margins."),
                    MenuItem::new("Pre~view...", PRINT_PREVIEW, "Shows pages as they will be printed."),
                    MenuItem::sep(),
                    MenuItem::new("Set Print ~Area", PRINT_AREA, "Prints only the selected cells."),
                    MenuItem::new("~Insert Page Break", PRINT_INS_BREAK, "Starts a new page above the cursor row."),
                    MenuItem::new("~Delete Page Break", PRINT_DEL_BREAK, "Removes the page break above the cursor row.").enabled(self.breaks.contains(&self.cur.0)),
                    MenuItem::new("~Headers & Footers...", PRINT_HF, "Adds headers and footers to printed pages."),
                    MenuItem::sep(),
                    MenuItem::new("Printer ~Setup...", PRINT_PRINTER, "Selects printer.").enabled(false),
                ],
            ),
            Menu::new(
                "~Select",
                vec![
                    MenuItem::new("C~ells", SEL_CELLS, "Selects range of cells."),
                    MenuItem::new("~Row", SEL_ROW, "Selects entire row."),
                    MenuItem::new("~Column", SEL_COL, "Selects entire column."),
                    MenuItem::new("~All", SEL_ALL, "Selects entire spreadsheet."),
                    MenuItem::sep(),
                    MenuItem::new("~Go To...", SEL_GOTO, "Moves to specified cell or range."),
                    MenuItem::new("~Search...", SEL_SEARCH, "Finds specified text or number."),
                    MenuItem::sep(),
                    MenuItem::new("S~ort Rows...", SEL_SORT, "Sorts selected rows."),
                ],
            ),
            Menu::new(
                "Forma~t",
                vec![
                    MenuItem::new("~General", FMT_GENERAL, "Applies this number format to selection."),
                    MenuItem::new("Fi~xed...", FMT_FIXED, "Shows a fixed number of decimals."),
                    MenuItem::new("C~urrency...", FMT_CURRENCY, "Shows numbers as money."),
                    MenuItem::new("~Comma...", FMT_COMMA, "Shows numbers with thousands separators."),
                    MenuItem::new("~Percent...", FMT_PERCENT, "Shows numbers as percentages."),
                    MenuItem::new("~Exponential...", FMT_EXP, "Shows numbers in scientific notation."),
                    MenuItem::new("T~rue/False", FMT_TF, "Shows zero as FALSE and other numbers as TRUE."),
                    MenuItem::new("~Time/Date...", FMT_TIMEDATE, "Shows numbers as times or dates."),
                    MenuItem::sep(),
                    MenuItem::new("~Font...", FMT_FONT, "Selects font.").enabled(false),
                    MenuItem::new("~Style...", FMT_STYLE, "Sets alignment, style, and lock of selected cells."),
                    MenuItem::sep(),
                    MenuItem::new("Column ~Width...", FMT_WIDTH, "Changes width of selected columns."),
                ],
            ),
            Menu::new("~Options", opts),
            self.view_menu(),
        ]
    }

    fn draw(&mut self, ui: &mut Ui, area: Rect, active: bool) {
        let frame = Rect::new(area.x, area.y + 1, area.w, area.h - 1);
        let title = self.title.clone();
        let inner = draw_frame(ui, frame, &title, active);
        if self.view_chart.map(|i| i >= self.charts.len()).unwrap_or(false) {
            self.view_chart = None;
        }
        self.draw_grid(ui, inner, frame, active);
    }

    fn has_entry(&self) -> bool {
        true
    }

    fn draw_entry(&mut self, ui: &mut Ui, bar: Rect) {
        let st = ui.theme.formula_bar;
        if let Some(e) = &self.edit {
            let n = e.buf.len();
            let w = (bar.w - 1).max(1) as usize;
            let start = if e.cur >= w { e.cur + 1 - w } else { 0 };
            let s: String = e.buf[start..n.min(start + w)].iter().collect();
            ui.screen.print_pad(bar.x, bar.y, &s, bar.w, st);
            ui.screen.cursor = Some((bar.x + (e.cur - start) as i32, bar.y));
        } else {
            let s = self.sheet.input_text(self.cur.0, self.cur.1);
            ui.screen.print_pad(bar.x, bar.y, &s, bar.w, st);
        }
    }

    fn status(&self) -> String {
        let name = if self.anchor.is_some() { self.selection().name() } else { cell_name(self.cur.0, self.cur.1) };
        let mut ind = String::new();
        if let Some(e) = &self.edit {
            ind.push_str(if e.point.is_some() { "POINT " } else { "EDIT " });
        }
        if self.ext {
            ind.push_str("EXT ");
        }
        match self.pending {
            Some((Pend::Move, _)) => ind.push_str("MOVE "),
            Some(_) => ind.push_str("COPY "),
            None => {}
        }
        if self.sheet.manual_calc {
            ind.push_str("CALC ");
        }
        let chart = if self.view_chart.is_some() { "CHART" } else { "" };
        format!("{:<25}{:<29}{}", name, chart, ind)
    }

    fn message(&self) -> String {
        if self.pending.is_some() {
            "Select new location and press ENTER or press ESC to cancel.".into()
        } else if self.edit.is_some() {
            "Press ENTER, or ESC to cancel.".into()
        } else {
            "Press ALT+letter or F10 to choose commands, or F2 to edit.".into()
        }
    }

    fn on_key(&mut self, ui: &mut Ui, k: KeyEvent, ctx: &mut Ctx) -> bool {
        if self.edit.is_some() {
            return self.edit_key(ui, k);
        }
        let (r, c) = (self.cur.0 as i64, self.cur.1 as i64);
        let page = self.vis_rows.saturating_sub(self.freeze.0).max(1) as i64;
        let ext = k.shift;
        match k.key {
            Key::Up => self.move_to(r - 1, c, ext),
            Key::Down => self.move_to(r + 1, c, ext),
            Key::Left if k.ctrl => {
                // jump to the previous filled cell in the row
                let mut cc = c - 1;
                while cc > 0 && self.sheet.is_empty(self.cur.0, cc as usize) {
                    cc -= 1;
                }
                self.move_to(r, cc, ext);
            }
            Key::Right if k.ctrl => {
                let last = self.sheet.used_range().map(|u| u.c2 as i64).unwrap_or(0);
                let mut cc = c + 1;
                while cc < last && self.sheet.is_empty(self.cur.0, cc as usize) {
                    cc += 1;
                }
                self.move_to(r, cc.min(last.max(c)), ext);
            }
            Key::Left => self.move_to(r, c - 1, ext),
            Key::Right => self.move_to(r, c + 1, ext),
            Key::PgUp if k.ctrl => {
                let n = self.vis_cols.saturating_sub(self.freeze.1).max(1) as i64;
                self.left = self.left.saturating_sub(n as usize);
                self.move_to(r, c - n, ext);
            }
            Key::PgDn if k.ctrl => {
                let n = self.vis_cols.saturating_sub(self.freeze.1).max(1) as i64;
                self.left = (self.left + n as usize).min(MAX_COLS - 1);
                self.move_to(r, c + n, ext);
            }
            Key::PgUp => {
                self.top = self.top.saturating_sub(page as usize);
                self.move_to(r - page, c, ext);
            }
            Key::PgDn => {
                self.top = (self.top + page as usize).min(MAX_ROWS - 1);
                self.move_to(r + page, c, ext);
            }
            Key::Home if k.ctrl => {
                self.top = 0;
                self.left = 0;
                self.move_to(0, 0, ext);
            }
            Key::End if k.ctrl => {
                let u = self.sheet.used_range().unwrap_or(Range::cell(0, 0));
                self.move_to(u.r2 as i64, u.c2 as i64, ext);
            }
            Key::Home => self.move_to(r, 0, ext),
            Key::End => {
                let u = self.sheet.used_range().unwrap_or(Range::cell(0, 0));
                let mut cc = u.c2;
                while cc > 0 && self.sheet.is_empty(self.cur.0, cc) {
                    cc -= 1;
                }
                self.move_to(r, cc as i64, ext);
            }
            Key::Tab => self.move_to(r, c + if k.shift { -1 } else { 1 }, false),
            Key::BackTab => self.move_to(r, c - 1, false),
            Key::Enter => {
                if self.pending.is_some() {
                    self.finish_pending(ui);
                } else {
                    return false;
                }
            }
            Key::Esc => {
                if self.pending.take().is_none() {
                    if self.ext || self.anchor.is_some() {
                        self.ext = false;
                        self.anchor = None;
                    } else {
                        return false;
                    }
                }
            }
            Key::F(2) => {
                if !self.protected(ui, Range::cell(self.cur.0, self.cur.1)) {
                    let s = self.sheet.input_text(self.cur.0, self.cur.1);
                    self.start_edit(&s, false);
                }
            }
            Key::F(3) => self.begin_pending(ui, if k.shift { Pend::Copy } else { Pend::Move }),
            Key::F(5) => self.goto_dialog(ui),
            Key::F(7) => self.search(ui, false),
            Key::F(8) => {
                if k.ctrl && k.shift {
                    self.command(ui, SEL_ALL, ctx);
                } else if k.ctrl {
                    self.command(ui, SEL_ROW, ctx);
                } else if k.shift {
                    self.command(ui, SEL_COL, ctx);
                } else {
                    self.command(ui, SEL_CELLS, ctx);
                }
            }
            Key::F(9) => self.sheet.recalc(),
            Key::Delete => self.command(ui, EDIT_CLEAR, ctx),
            Key::Backspace => {
                if !self.protected(ui, Range::cell(self.cur.0, self.cur.1)) {
                    self.start_edit("", true);
                }
            }
            Key::Char(ch) if k.ctrl && !k.alt => match ch.to_ascii_lowercase() {
                'c' => {
                    let s = self.selection();
                    let mut out = String::new();
                    let u = self.sheet.used_range().unwrap_or(s);
                    for rr in s.r1..=s.r2.min(u.r2.max(s.r1)) {
                        let row: Vec<String> = (s.c1..=s.c2.min(u.c2.max(s.c1))).map(|cc| self.sheet.display(rr, cc)).collect();
                        out.push_str(&row.join("\t"));
                        out.push('\n');
                    }
                    *ctx.clipboard = out;
                }
                'v' => {
                    let text = ctx.clipboard.clone();
                    let rows: Vec<&str> = text.lines().collect();
                    let dest = Range::new(self.cur.0, self.cur.1, self.cur.0 + rows.len().max(1) - 1, self.cur.1);
                    if !self.protected(ui, dest) {
                        for (i, line) in rows.iter().enumerate() {
                            for (j, cell) in line.split('\t').enumerate() {
                                let (rr, cc) = (self.cur.0 + i, self.cur.1 + j);
                                if rr < MAX_ROWS && cc < MAX_COLS {
                                    let _ = self.sheet.set_input(rr, cc, cell);
                                }
                            }
                        }
                        self.dirty = true;
                    }
                }
                _ => return false,
            },
            Key::Char(ch) if !k.ctrl && !k.alt => {
                if self.pending.is_some() {
                    return true;
                }
                if !self.protected(ui, Range::cell(self.cur.0, self.cur.1)) {
                    self.start_edit(&ch.to_string(), true);
                }
            }
            _ => return false,
        }
        true
    }

    fn on_mouse(&mut self, ui: &mut Ui, m: MouseEvent, _area: Rect, _ctx: &mut Ctx) {
        let g = self.grid_rect;
        match m.kind {
            MouseKind::ScrollUp => {
                self.top = self.top.saturating_sub(3).max(self.freeze.0);
                let last = self.top + self.vis_rows.saturating_sub(self.freeze.0).max(1) - 1;
                if self.cur.0 > last {
                    self.cur.0 = last;
                }
                return;
            }
            MouseKind::ScrollDown => {
                self.top = (self.top + 3).min(MAX_ROWS - 1);
                if self.cur.0 < self.top {
                    self.cur.0 = self.top;
                }
                return;
            }
            MouseKind::Up => return,
            _ => {}
        }
        if !g.contains(m.x, m.y) {
            return;
        }
        let cols = self.columns_from(self.left);
        let rows = self.visible_rows();
        let col = cols.iter().find(|&&(_, x, w)| m.x >= g.x + ROW_HDR + x && m.x < g.x + ROW_HDR + x + w).map(|&(c, _, _)| c);
        let row = if m.y > g.y { rows.get((m.y - g.y - 1) as usize).copied() } else { None };
        if m.kind == MouseKind::Down && self.edit.is_some() && !self.commit_edit(ui) {
            return;
        }
        let drag = m.kind == MouseKind::Drag;
        match (row, col) {
            (Some(r), Some(c)) => {
                if drag && self.anchor.is_none() {
                    self.anchor = Some(self.cur);
                }
                if !drag {
                    self.anchor = None;
                    self.ext = false;
                }
                self.cur = (r, c);
            }
            (None, Some(c)) if !drag => {
                // column letter: whole column
                self.anchor = Some((0, c));
                self.cur = (MAX_ROWS - 1, c);
            }
            (Some(r), None) if !drag && m.x < g.x + ROW_HDR => {
                self.anchor = Some((r, 0));
                self.cur = (r, MAX_COLS - 1);
            }
            _ => {}
        }
    }

    fn command(&mut self, ui: &mut Ui, cmd: u32, ctx: &mut Ctx) {
        if self.edit.is_some() && !self.commit_edit(ui) {
            return;
        }
        let sel = self.selection();
        let set_fmt = |d: &mut SheetDoc, f: Format| {
            d.sheet.set_format(sel, f);
            d.dirty = true;
        };
        match cmd {
            EDIT_MOVE => self.begin_pending(ui, Pend::Move),
            EDIT_COPY => self.begin_pending(ui, Pend::Copy),
            EDIT_COPY_SPECIAL => {
                let mut d = Dialog::new("", 27, 8);
                let k = d.radio(2, 0, "", &["~Values only", "~Add values", "~Subtract values"], 0);
                d.ok_cancel();
                if d.run(ui).is_some() {
                    self.begin_pending(ui, [Pend::Values, Pend::Add, Pend::Subtract][d.selected(k).min(2)]);
                }
            }
            EDIT_CLEAR => {
                if !self.protected(ui, sel) {
                    self.sheet.clear(sel);
                    self.dirty = true;
                }
            }
            EDIT_DELETE | EDIT_INSERT => {
                if self.sheet.protect {
                    alert(ui, "Cannot insert or delete while Protect Data is on.");
                    return;
                }
                if let Some(rows) = self.row_or_col_dialog(ui) {
                    match (cmd == EDIT_INSERT, rows) {
                        (true, true) => self.sheet.insert_rows(sel.r1, sel.rows()),
                        (true, false) => self.sheet.insert_cols(sel.c1, sel.cols()),
                        (false, true) => self.sheet.delete_rows(sel.r1, sel.rows()),
                        (false, false) => self.sheet.delete_cols(sel.c1, sel.cols()),
                    }
                    self.anchor = None;
                    self.cur = (sel.r1, sel.c1);
                    self.dirty = true;
                }
            }
            EDIT_FILL_RIGHT | EDIT_FILL_DOWN => {
                if !self.protected(ui, sel) {
                    if cmd == EDIT_FILL_RIGHT {
                        self.sheet.fill_right(sel);
                    } else {
                        self.sheet.fill_down(sel);
                    }
                    self.dirty = true;
                }
            }
            EDIT_FILL_SERIES => {
                if !self.protected(ui, sel) {
                    self.fill_series_dialog(ui);
                }
            }
            EDIT_RANGE_NAME => self.range_name_dialog(ui),
            PRINT_PRINT => {
                if let Some(ci) = self.view_chart {
                    let lines = self.chart_lines(ci);
                    print_dialog(ui, &lines, &self.setup, &self.title);
                } else {
                    let lines = self.print_lines(false);
                    print_dialog(ui, &lines, &self.setup, &self.title);
                }
            }
            PRINT_PREVIEW => {
                let lines = match self.view_chart {
                    Some(ci) => self.chart_lines(ci),
                    None => self.print_lines(false),
                };
                preview_dialog(ui, &lines, &self.setup, &self.title);
            }
            PRINT_SETUP => {
                if page_setup_dialog(ui, &mut self.setup, ctx.settings) {
                    self.dirty = true;
                }
            }
            PRINT_HF => {
                if headers_footers_dialog(ui, &mut self.setup) {
                    self.dirty = true;
                }
            }
            PRINT_AREA => {
                self.print_area = if sel.rows() == 1 && sel.cols() == 1 { None } else { Some(sel) };
                self.dirty = true;
            }
            PRINT_INS_BREAK => {
                if !self.breaks.contains(&self.cur.0) && self.cur.0 > 0 {
                    self.breaks.push(self.cur.0);
                    self.dirty = true;
                }
            }
            PRINT_DEL_BREAK => {
                let r = self.cur.0;
                self.breaks.retain(|&b| b != r);
                self.dirty = true;
            }
            SEL_CELLS => {
                self.ext = !self.ext;
                if self.ext && self.anchor.is_none() {
                    self.anchor = Some(self.cur);
                }
            }
            SEL_ROW => {
                self.anchor = Some((sel.r1, 0));
                self.cur = (sel.r2, MAX_COLS - 1);
            }
            SEL_COL => {
                self.anchor = Some((0, sel.c1));
                self.cur = (MAX_ROWS - 1, sel.c2);
            }
            SEL_ALL => {
                self.anchor = Some((0, 0));
                self.cur = (MAX_ROWS - 1, MAX_COLS - 1);
            }
            SEL_GOTO => self.goto_dialog(ui),
            SEL_SEARCH => self.search(ui, true),
            SEL_SORT => self.sort_dialog(ui),
            FMT_GENERAL => set_fmt(self, Format::General),
            FMT_TF => set_fmt(self, Format::TrueFalse),
            FMT_FIXED | FMT_CURRENCY | FMT_COMMA | FMT_PERCENT | FMT_EXP => {
                if let Some(n) = self.decimals_dialog(ui) {
                    let f = match cmd {
                        FMT_FIXED => Format::Fixed(n),
                        FMT_CURRENCY => Format::Currency(n),
                        FMT_COMMA => Format::Comma(n),
                        FMT_PERCENT => Format::Percent(n),
                        _ => Format::Exponential(n),
                    };
                    set_fmt(self, f);
                }
            }
            FMT_TIMEDATE => {
                if let Some(f) = self.time_date_dialog(ui) {
                    set_fmt(self, f);
                }
            }
            FMT_STYLE => self.style_dialog(ui),
            FMT_WIDTH => self.width_dialog(ui),
            OPT_FREEZE => {
                self.freeze = if self.freeze != (0, 0) { (0, 0) } else { (self.cur.0.min(self.vis_rows.saturating_sub(2)), self.cur.1.min(self.vis_cols.saturating_sub(1))) };
                if self.freeze != (0, 0) {
                    self.top = self.freeze.0;
                    self.left = self.freeze.1;
                }
                self.dirty = true;
            }
            OPT_FORMULAS => self.sheet.show_formulas = !self.sheet.show_formulas,
            OPT_PROTECT => {
                self.sheet.protect = !self.sheet.protect;
                self.dirty = true;
            }
            OPT_MANUAL => {
                self.sheet.manual_calc = !self.sheet.manual_calc;
                if !self.sheet.manual_calc {
                    self.sheet.recalc();
                }
            }
            OPT_CALC => self.sheet.recalc(),
            VIEW_SHEET => self.view_chart = None,
            VIEW_NEW_CHART => self.new_chart(ui),
            VIEW_CHARTS => self.charts_dialog(ui),
            c if (VIEW_CHART0..VIEW_CHART0 + MAX_CHARTS as u32).contains(&c) => {
                let i = (c - VIEW_CHART0) as usize;
                if i < self.charts.len() {
                    self.view_chart = Some(i);
                    self.show_chart(ui);
                }
            }
            c if (DATA_Y1..DATA_Y1 + 6).contains(&c) => self.set_series(ui, (c - DATA_Y1) as usize),
            DATA_X => self.set_series(ui, 6),
            DATA_SERIES => self.series_dialog(ui),
            DATA_TITLES => self.titles_dialog(ui),
            DATA_LEGENDS => self.legends_dialog(ui),
            COPT_XAXIS => self.x_axis_dialog(ui),
            COPT_YAXIS => self.y_axis_dialog(ui),
            c if (CF_KIND0..CF_KIND0 + ChartKind::MENU.len() as u32).contains(&c) => {
                if let Some(ci) = self.view_chart {
                    self.charts[ci].kind = ChartKind::MENU[(c - CF_KIND0) as usize];
                    self.dirty = true;
                }
            }
            COPT_LEGEND | COPT_BORDER | COPT_BW => {
                if let Some(ci) = self.view_chart {
                    let ch = &mut self.charts[ci];
                    match cmd {
                        COPT_LEGEND => ch.show_legend = !ch.show_legend,
                        COPT_BORDER => ch.show_border = !ch.show_border,
                        _ => ch.bw = !ch.bw,
                    }
                    self.dirty = true;
                }
            }
            _ => {}
        }
    }

    fn save(&mut self, path: &Path) -> Result<(), String> {
        self.write_extras();
        std::fs::write(path, self.sheet.save_text()).map_err(|e| e.to_string())?;
        self.dirty = false;
        Ok(())
    }
}
