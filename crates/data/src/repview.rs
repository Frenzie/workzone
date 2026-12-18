//! Report view: the grid in which a report definition is edited.

use crate::model::*;
use crate::report::*;
use crate::{DataDoc, Target};
use tui::{Dialog, Key, KeyEvent, MouseEvent, MouseKind, Rect, Ui};

/// Width of the row-type column at the left.
const RH_W: i32 = 13;

/// Let the user pick one line from a list. Returns its index.
pub(crate) fn pick(ui: &mut Ui, title: &str, label: &str, items: Vec<String>, sel: usize) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    let h = (items.len() as i32 + 3).clamp(5, 12);
    let mut d = Dialog::new(title, 40, h + 6);
    let list = d.list(2, 1, 34, h, label, items, sel);
    d.ok_cancel();
    d.run(ui).map(|_| d.selected(list))
}

impl DataDoc {
    fn report_rows(&self) -> usize {
        self.db.reports.get(self.cur_report).map_or(0, |r| r.rows.len())
    }

    fn report_cell(&self) -> String {
        self.db.reports.get(self.cur_report).and_then(|r| r.rows.get(self.rrow)).map(|r| r.cell(self.rcol).to_string()).unwrap_or_default()
    }

    fn report_set(&mut self, text: &str) {
        let (row, col) = (self.rrow, self.rcol);
        if let Some(r) = self.db.reports.get_mut(self.cur_report).and_then(|r| r.rows.get_mut(row)) {
            r.set(col, text);
            self.dirty = true;
        }
    }

    pub(crate) fn report_key(&mut self, ui: &mut Ui, k: KeyEvent) -> bool {
        let last_row = self.report_rows().saturating_sub(1);
        let page = (self.inner.h - 2).max(1) as usize;
        if k.ctrl {
            match k.key {
                Key::Home => {
                    self.rrow = 0;
                    self.rcol = 0;
                }
                Key::End => {
                    self.rrow = last_row;
                    self.rcol = self.db.reports.get(self.cur_report).map_or(0, |r| r.cols_used().saturating_sub(1));
                }
                _ => return false,
            }
            return true;
        }
        match k.key {
            Key::Up => self.rrow = self.rrow.saturating_sub(1),
            Key::Down => self.rrow = (self.rrow + 1).min(last_row),
            Key::Left | Key::BackTab => self.rcol = self.rcol.saturating_sub(1),
            Key::Tab if k.shift => self.rcol = self.rcol.saturating_sub(1),
            Key::Right | Key::Tab => self.rcol = (self.rcol + 1).min(REPORT_COLS - 1),
            Key::PgUp => self.rrow = self.rrow.saturating_sub(page),
            Key::PgDn => self.rrow = (self.rrow + page).min(last_row),
            Key::Home => self.rcol = 0,
            Key::End => self.rcol = self.db.reports.get(self.cur_report).and_then(|r| r.rows.get(self.rrow)).map_or(0, |r| r.cells.iter().rposition(|c| !c.is_empty()).unwrap_or(0)),
            Key::Enter => {}
            Key::Delete => self.report_set(""),
            Key::F(2) => self.report_begin(ui, None, true),
            Key::Backspace => self.report_begin(ui, None, false),
            Key::Char(c) if !k.ctrl => self.report_begin(ui, Some(c), false),
            _ => return false,
        }
        true
    }

    fn report_begin(&mut self, ui: &mut Ui, first: Option<char>, f2: bool) {
        if self.rrow >= self.report_rows() {
            tui::alert(ui, "There is no row here. Use Insert Row/Column on the Edit menu first.");
            return;
        }
        let init = if f2 { self.report_cell() } else { String::new() };
        self.begin_edit(Target::ReportCell { row: self.rrow, col: self.rcol }, &init, f2);
        if let (Some(c), Some(ed)) = (first, self.editor.as_mut()) {
            ed.buf.push(c);
            ed.pos = ed.buf.len();
        }
    }

    // ---------- commands ----------

    pub(crate) fn report_clear(&mut self) {
        self.report_set("");
    }

    fn ask_row_or_col(ui: &mut Ui, title: &str) -> Option<bool> {
        let mut d = Dialog::new(title, 34, 8);
        let r = d.radio(2, 1, "", &["~Row", "~Column"], 0);
        d.ok_cancel();
        d.run(ui).map(|_| d.selected(r) == 0)
    }

    pub(crate) fn report_insert(&mut self, ui: &mut Ui) {
        let row = match Self::ask_row_or_col(ui, "Insert Row/Column") {
            Some(r) => r,
            None => return,
        };
        if !row {
            let col = self.rcol;
            if let Some(rep) = self.db.reports.get_mut(self.cur_report) {
                for r in &mut rep.rows {
                    if r.cells.len() > col {
                        r.cells.insert(col, String::new());
                        r.cells.truncate(REPORT_COLS);
                    }
                }
                if rep.widths.len() > col {
                    rep.widths.insert(col, DEFAULT_WIDTH);
                    rep.widths.truncate(REPORT_COLS);
                }
                self.dirty = true;
            }
            return;
        }
        // the row types on offer: group rows exist for the sort fields
        let mut kinds = vec![RowKind::IntrReport, RowKind::IntrPage];
        let sort_fields: Vec<String> = self.db.sort_keys.iter().filter_map(|k| self.db.fields.get(k.0)).map(|f| f.name.clone()).collect();
        for f in &sort_fields {
            kinds.push(RowKind::IntrGroup(f.clone()));
        }
        kinds.push(RowKind::Record);
        for f in sort_fields.iter().rev() {
            kinds.push(RowKind::SummGroup(f.clone()));
        }
        kinds.push(RowKind::SummReport);
        let cur_kind = self.db.reports.get(self.cur_report).and_then(|r| r.rows.get(self.rrow)).map(|r| r.kind.clone());
        let sel = cur_kind.and_then(|k| kinds.iter().position(|x| *x == k)).unwrap_or(0);
        let choice = match pick(ui, "Insert Row", "~Type:", kinds.iter().map(|k| k.label()).collect(), sel) {
            Some(c) => c,
            None => return,
        };
        let at = self.rrow;
        if let Some(rep) = self.db.reports.get_mut(self.cur_report) {
            if rep.rows.len() >= REPORT_ROWS {
                tui::alert(ui, "The report definition is full.");
                return;
            }
            let pos = rep.insert_pos(&kinds[choice], at);
            rep.rows.insert(pos, ReportRow::new(kinds[choice].clone()));
            self.rrow = pos;
            self.dirty = true;
        }
    }

    pub(crate) fn report_delete(&mut self, ui: &mut Ui) {
        let row = match Self::ask_row_or_col(ui, "Delete Row/Column") {
            Some(r) => r,
            None => return,
        };
        let (at, col) = (self.rrow, self.rcol);
        if let Some(rep) = self.db.reports.get_mut(self.cur_report) {
            if row {
                if at < rep.rows.len() {
                    rep.rows.remove(at);
                }
            } else {
                for r in &mut rep.rows {
                    if r.cells.len() > col {
                        r.cells.remove(col);
                    }
                }
                if rep.widths.len() > col {
                    rep.widths.remove(col);
                }
            }
            self.dirty = true;
        }
    }

    /// Insert Field Name (kind 0), Field Contents (1) or Field Summary (2) at the cursor.
    pub(crate) fn report_insert_field(&mut self, ui: &mut Ui, kind: u8) {
        if self.db.fields.is_empty() {
            tui::alert(ui, "The database has no fields yet.");
            return;
        }
        if self.rrow >= self.report_rows() {
            tui::alert(ui, "There is no row here. Use Insert Row/Column on the Edit menu first.");
            return;
        }
        let names: Vec<String> = self.db.fields.iter().map(|f| f.name.clone()).collect();
        let text = if kind == 2 {
            let h = (names.len() as i32 + 3).clamp(5, 11);
            let mut d = Dialog::new("Insert Field Summary", 60, h.max(9) + 6);
            let list = d.list(2, 1, 30, h, "~Fields:", names.clone(), 0);
            let stat = d.radio(36, 1, "Statistic:", &["~SUM", "~AVG", "~COUNT", "~MAX", "MI~N", "S~TD", "~VAR"], 0);
            d.ok_cancel();
            if d.run(ui).is_none() {
                return;
            }
            format!("={}({})", STATS[d.selected(stat).min(STATS.len() - 1)], names[d.selected(list).min(names.len() - 1)])
        } else {
            let title = if kind == 0 { "Insert Field Name" } else { "Insert Field Contents" };
            match pick(ui, title, "~Fields:", names.clone(), 0) {
                Some(i) if kind == 0 => names[i].clone(),
                Some(i) => format!("={}", names[i]),
                None => return,
            }
        };
        self.report_set(&text);
    }

    pub(crate) fn report_col_width(&mut self, ui: &mut Ui) {
        let col = self.rcol;
        let cur = self.db.reports.get(self.cur_report).map_or(DEFAULT_WIDTH, |r| r.width(col));
        if let Some(s) = tui::prompt(ui, "Column Width", "~Width:", &cur.to_string(), 4) {
            match s.parse::<usize>() {
                Ok(w) if (1..=MAX_WIDTH).contains(&w) => {
                    if let Some(rep) = self.db.reports.get_mut(self.cur_report) {
                        rep.set_width(col, w);
                        self.dirty = true;
                    }
                }
                _ => tui::alert(ui, &format!("Width must be between 1 and {}.", MAX_WIDTH)),
            }
        }
    }

    // ---------- mouse ----------

    pub(crate) fn report_mouse(&mut self, ui: &mut Ui, m: MouseEvent, _frame: Rect, inner: Rect) {
        let rows = self.report_rows();
        match m.kind {
            MouseKind::Down => {
                if inner.contains(m.x, m.y) && m.y > inner.y && m.x >= inner.x + RH_W {
                    self.finish_edit(ui);
                    let rep = match self.db.reports.get(self.cur_report) {
                        Some(r) => r,
                        None => return,
                    };
                    let mut x = inner.x + RH_W;
                    let mut col = self.rleft;
                    while col < REPORT_COLS - 1 && m.x >= x + rep.width(col) as i32 {
                        x += rep.width(col) as i32;
                        col += 1;
                    }
                    self.rcol = col;
                    self.rrow = (self.rtop + (m.y - inner.y - 1) as usize).min(rows.saturating_sub(1));
                    if m.double {
                        self.report_begin(ui, None, true);
                    }
                }
            }
            MouseKind::ScrollUp => self.rtop = self.rtop.saturating_sub(3),
            MouseKind::ScrollDown => self.rtop = (self.rtop + 3).min(rows.saturating_sub(1)),
            _ => {}
        }
    }

    // ---------- drawing ----------

    pub(crate) fn draw_report(&mut self, ui: &mut Ui, frame: Rect, inner: Rect, active: bool) {
        let t = ui.theme.clone();
        let rep = match self.db.reports.get(self.cur_report) {
            Some(r) => r,
            None => return,
        };
        let rows = (inner.h - 1).max(1) as usize;
        let avail = (inner.w - RH_W).max(1) as usize;
        self.rrow = self.rrow.min(rep.rows.len().saturating_sub(1));
        if self.follow {
            if self.rrow < self.rtop {
                self.rtop = self.rrow;
            }
            if self.rrow >= self.rtop + rows {
                self.rtop = self.rrow + 1 - rows;
            }
            if self.rcol < self.rleft {
                self.rleft = self.rcol;
            }
            loop {
                let used: usize = (self.rleft..=self.rcol).map(|c| rep.width(c)).sum();
                if used <= avail || self.rleft >= self.rcol {
                    break;
                }
                self.rleft += 1;
            }
        }
        self.rtop = self.rtop.min(rep.rows.len().saturating_sub(1));
        self.rleft = self.rleft.min(REPORT_COLS - 1);
        let old = ui.screen.set_clip(inner);
        ui.screen.fill(Rect::new(inner.x, inner.y, inner.w, 1), ' ', t.header);
        let mut cols: Vec<(usize, i32, usize)> = Vec::new();
        let mut x = inner.x + RH_W;
        let mut c = self.rleft;
        while x < inner.right() && c < REPORT_COLS {
            let w = rep.width(c);
            cols.push((c, x, w));
            x += w as i32;
            c += 1;
        }
        for &(c, x, w) in &cols {
            let name = calc::col_name(c);
            let pad = (w.saturating_sub(name.len())) / 2;
            let st = if active && c == self.rcol { t.header.with(tui::BOLD) } else { t.header };
            ui.screen.print(x + pad as i32, inner.y, &name, st);
        }
        for i in 0..rows {
            let row = self.rtop + i;
            let y = inner.y + 1 + i as i32;
            let r = match rep.rows.get(row) {
                Some(r) => r,
                None => break,
            };
            let st = if active && row == self.rrow { t.header.with(tui::BOLD) } else { t.header };
            ui.screen.print_pad(inner.x, y, &r.kind.label(), RH_W - 1, st);
            ui.screen.put(inner.x + RH_W - 1, y, ' ', t.header);
            // text runs on over the empty cells to its right, as in a spreadsheet
            for &(c, x, w) in &cols {
                let text = r.cell(c);
                if !text.is_empty() {
                    let mut room = w;
                    let mut k = c + 1;
                    while k < REPORT_COLS && r.cell(k).is_empty() && room < 80 {
                        room += rep.width(k);
                        k += 1;
                    }
                    let shown: String = text.chars().take(room).collect();
                    ui.screen.print(x, y, &shown, t.text);
                }
            }
            if active && row == self.rrow {
                if let Some(&(c, x, w)) = cols.iter().find(|c| c.0 == self.rcol) {
                    ui.screen.print_pad(x, y, r.cell(c), w as i32, t.cell_cursor);
                }
            }
        }
        ui.screen.set_clip(old);
        common::draw_vscroll(ui, frame.right() - 1, frame.y + 1, frame.h - 2, self.rtop, rep.rows.len().max(1));
        common::draw_hscroll(ui, frame.x + 1, frame.bottom() - 1, frame.w - 2, self.rleft, REPORT_COLS);
        if active && self.editor.is_none() {
            if let Some(&(_, x, _)) = cols.iter().find(|c| c.0 == self.rcol) {
                if self.rrow >= self.rtop && self.rrow < self.rtop + rows {
                    ui.screen.cursor = Some((x, inner.y + 1 + (self.rrow - self.rtop) as i32));
                }
            }
        }
    }
}
