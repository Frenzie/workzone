//! List view: one row per record, one column per field, worked like a spreadsheet.

use crate::cx::*;
use crate::model::*;
use crate::{DataDoc, Pending, Sel, Target, View};
use common::Ctx;
use tui::{Key, KeyEvent, MouseEvent, MouseKind, Rect, Ui};

/// Width of the record-number column at the left.
pub(crate) const HDR_W: i32 = 5;

impl DataDoc {
    pub(crate) fn list_col_width(&self, c: usize) -> usize {
        self.db.fields.get(c).map(|f| f.width).unwrap_or(DEFAULT_WIDTH).clamp(1, MAX_WIDTH)
    }

    fn list_page(&self) -> usize {
        (self.inner.h - 2).max(1) as usize
    }

    /// The selected block (the cursor cell when nothing is extended).
    pub(crate) fn sel(&self) -> Sel {
        let mut s = Sel {
            r0: self.arow.min(self.lrow),
            c0: self.acol.min(self.lcol),
            r1: self.arow.max(self.lrow),
            c1: self.acol.max(self.lcol),
            rows: self.sel_rows,
            cols: self.sel_cols,
        };
        if s.rows {
            s.c0 = 0;
            s.c1 = MAX_FIELDS - 1;
        }
        if s.cols {
            s.r0 = 0;
            s.r1 = self.list_rows_total() - 1;
        }
        s
    }

    fn collapse(&mut self) {
        self.arow = self.lrow;
        self.acol = self.lcol;
        self.sel_rows = false;
        self.sel_cols = false;
    }

    fn list_goto(&mut self, row: usize, col: usize, extend: bool) {
        self.lrow = row.min(self.list_rows_total() - 1);
        self.lcol = col.min(MAX_FIELDS - 1);
        if !extend {
            self.collapse();
        }
    }

    /// Rows of a selection that hold records, and its columns that are fields.
    fn sel_cells(&self, s: &Sel) -> (Vec<usize>, Vec<usize>) {
        let rows: Vec<usize> = (s.r0..=s.r1.min(self.visible.len().saturating_sub(1))).filter(|r| *r < self.visible.len()).collect();
        let cols: Vec<usize> = (s.c0..=s.c1.min(self.db.fields.len().saturating_sub(1))).filter(|c| *c < self.db.fields.len()).collect();
        (rows, cols)
    }

    fn writable(&self, field: usize) -> bool {
        match self.db.fields.get(field) {
            Some(f) => f.formula.is_none() && !(self.db.protect_data && f.locked),
            None => false,
        }
    }

    // ---------- keys ----------

    pub(crate) fn list_key(&mut self, ui: &mut Ui, k: KeyEvent) -> bool {
        let ext = k.shift || self.extend;
        let page = self.list_page();
        let last_field = self.db.fields.len().saturating_sub(1);
        let (r, c) = (self.lrow, self.lcol);
        if let Key::F(8) = k.key {
            if k.ctrl {
                self.acol = self.lcol;
                self.sel_rows = true;
                self.sel_cols = false;
            } else if k.shift {
                self.arow = self.lrow;
                self.sel_cols = true;
                self.sel_rows = false;
            } else {
                self.extend = !self.extend;
            }
            return true;
        }
        if k.ctrl {
            match k.key {
                Key::Home => self.list_goto(0, 0, ext),
                Key::End => self.list_goto(self.visible.len().saturating_sub(1), last_field, ext),
                Key::Left => self.list_goto(r, 0, ext),
                Key::Right => self.list_goto(r, last_field, ext),
                Key::Up => self.list_goto(0, c, ext),
                Key::Down => self.list_goto(self.visible.len().saturating_sub(1), c, ext),
                Key::PgUp => self.list_goto(r.saturating_sub(page), c, ext),
                Key::PgDn => self.list_goto(r + page, c, ext),
                _ => return false,
            }
            return true;
        }
        match k.key {
            Key::Up => self.list_goto(r.saturating_sub(1), c, ext),
            Key::Down => self.list_goto(r + 1, c, ext),
            Key::Left => self.list_goto(r, c.saturating_sub(1), ext),
            Key::Right => self.list_goto(r, c + 1, ext),
            Key::PgUp => self.list_goto(r.saturating_sub(page), c, ext),
            Key::PgDn => self.list_goto(r + page, c, ext),
            Key::Home => self.list_goto(r, 0, ext),
            Key::End => self.list_goto(r, last_field, ext),
            Key::Tab if k.shift => self.list_goto(r, c.saturating_sub(1), false),
            Key::Tab => self.list_goto(r, c + 1, false),
            Key::BackTab => self.list_goto(r, c.saturating_sub(1), false),
            Key::Enter => {
                if self.pending.is_some() {
                    self.list_finish_pending(ui);
                }
            }
            Key::Esc => {
                if self.pending.is_some() {
                    self.pending = None;
                } else if self.extend || self.sel_rows || self.sel_cols || self.arow != self.lrow || self.acol != self.lcol {
                    self.extend = false;
                    self.collapse();
                } else {
                    return false;
                }
            }
            Key::F(2) => self.list_begin(ui, None, true),
            Key::F(3) => self.list_start_pending(k.shift),
            Key::Delete => self.list_clear(ui),
            Key::Backspace => self.list_begin(ui, None, false),
            Key::Char(ch) if !k.ctrl => self.list_begin(ui, Some(ch), false),
            _ => return false,
        }
        true
    }

    fn list_begin(&mut self, ui: &mut Ui, first: Option<char>, f2: bool) {
        if self.pending.is_some() {
            return;
        }
        let (row, col) = (self.lrow, self.lcol);
        if col >= self.db.fields.len() {
            tui::alert(ui, "There is no field here. Use Field Name on the Edit menu to create one.");
            return;
        }
        if self.db.protect_data && self.db.fields[col].locked {
            tui::alert(ui, "Cannot change a locked field while the data is protected.");
            return;
        }
        self.extend = false;
        self.collapse();
        let init = if f2 { self.field_entry_text(self.rec_of_row(row), col) } else { String::new() };
        self.begin_edit(Target::ListCell { row, col }, &init, f2);
        if let (Some(ch), Some(ed)) = (first, self.editor.as_mut()) {
            ed.buf.push(ch);
            ed.pos = ed.buf.len();
        }
    }

    // ---------- editing commands ----------

    /// Empty the selected cells. Clearing a calculated field removes its formula.
    pub(crate) fn list_clear(&mut self, ui: &mut Ui) {
        let s = self.sel();
        let (rows, cols) = self.sel_cells(&s);
        let mut refused = false;
        for &c in &cols {
            if self.db.protect_data && self.db.fields[c].locked {
                refused = true;
                continue;
            }
            if self.db.fields[c].formula.is_some() {
                self.db.set_formula(c, None);
                self.touch();
                continue;
            }
            for &r in &rows {
                let rec = self.visible[r];
                if !self.db.raw(rec, c).is_empty() {
                    self.db.set_raw(rec, c, "");
                    self.touch();
                }
            }
        }
        if refused {
            tui::alert(ui, "Cannot change a locked field while the data is protected.");
        }
    }

    pub(crate) fn list_start_pending(&mut self, copy: bool) {
        self.pending = Some(Pending { copy, sel: self.sel() });
        self.extend = false;
        self.collapse();
    }

    fn list_finish_pending(&mut self, ui: &mut Ui) {
        let p = match self.pending.take() {
            Some(p) => p,
            None => return,
        };
        let s = p.sel;
        let (rows, cols) = self.sel_cells(&s);
        if s.rows {
            // whole records: move or copy them in front of the cursor row
            let recs: Vec<usize> = rows.iter().map(|&r| self.visible[r]).collect();
            if recs.is_empty() {
                return;
            }
            let mut dest = self.rec_of_row(self.lrow).min(self.db.records.len());
            let copies: Vec<Record> = recs.iter().map(|&r| self.db.records[r].clone()).collect();
            if p.copy {
                if self.db.records.len() + copies.len() > MAX_RECORDS {
                    tui::alert(ui, "The database is full.");
                    return;
                }
            } else {
                for &r in recs.iter().rev() {
                    self.db.records.remove(r);
                    if r < dest {
                        dest -= 1;
                    }
                }
            }
            for (i, rec) in copies.into_iter().enumerate() {
                self.db.records.insert((dest + i).min(self.db.records.len()), rec);
            }
            self.db.invalidate_all();
            self.touch();
            self.sync();
            self.lrow = self.row_of_rec(dest);
            self.collapse();
            return;
        }
        if s.cols && !p.copy {
            // whole fields: move them in front of the cursor column
            if cols.is_empty() || !self.design_ok(ui) {
                return;
            }
            let n = self.db.fields.len();
            let dest = self.lcol.min(n);
            let mut order: Vec<usize> = (0..dest).filter(|c| !cols.contains(c)).collect();
            let at = order.len();
            order.extend(cols.iter().copied());
            order.extend((dest..n).filter(|c| !cols.contains(c)));
            self.db.permute_fields(&order);
            self.touch();
            self.lcol = at;
            self.collapse();
            return;
        }
        if rows.is_empty() || cols.is_empty() {
            return;
        }
        // a block of cells
        let block: Vec<Vec<String>> = rows.iter().map(|&r| cols.iter().map(|&c| self.db.raw(self.visible[r], c).to_string()).collect()).collect();
        if !p.copy {
            for &r in &rows {
                for &c in &cols {
                    if self.writable(c) {
                        self.db.set_raw(self.visible[r], c, "");
                    }
                }
            }
        }
        self.write_block(ui, &block);
    }

    /// Write rows of raw entries starting at the cursor cell. Rows past the
    /// last record create new records; calculated and locked fields are skipped.
    fn write_block(&mut self, ui: &mut Ui, block: &[Vec<String>]) {
        let (r0, c0) = (self.lrow, self.lcol);
        let total = self.list_rows_total();
        // decide the target records before anything is added
        let targets: Vec<usize> = (0..block.len()).filter(|i| r0 + i < total).map(|i| self.rec_of_row(r0 + i)).collect();
        let mut skipped = false;
        for (i, &rec) in targets.iter().enumerate() {
            for (j, text) in block[i].iter().enumerate() {
                let c = c0 + j;
                if c >= self.db.fields.len() {
                    skipped = skipped || !text.is_empty();
                    continue;
                }
                if !self.writable(c) {
                    skipped = true;
                    continue;
                }
                if self.db.raw(rec, c) != text {
                    self.db.set_raw(rec, c, text);
                }
            }
        }
        self.touch();
        self.sync();
        if skipped || targets.len() < block.len() {
            tui::alert(ui, "Some entries were not copied: they fall outside the fields, or into calculated or locked fields.");
        }
    }

    pub(crate) fn list_fill(&mut self, ui: &mut Ui, down: bool) {
        let s = self.sel();
        let (rows, cols) = self.sel_cells(&s);
        if cols.is_empty() {
            return;
        }
        if down {
            // rows past the last record are filled too, unless whole fields are selected
            let last = if s.cols { self.visible.len().saturating_sub(1) } else { s.r1.min(self.list_rows_total() - 1) };
            if s.r0 >= self.visible.len() || last <= s.r0 {
                tui::alert(ui, "Select the cell to copy and the cells below it first.");
                return;
            }
            let src = self.visible[s.r0];
            let targets: Vec<usize> = (s.r0 + 1..=last).map(|r| self.rec_of_row(r)).collect();
            for &c in &cols {
                if !self.writable(c) {
                    continue;
                }
                let text = self.db.raw(src, c).to_string();
                for &rec in &targets {
                    self.db.set_raw(rec, c, &text);
                }
            }
        } else {
            if cols.len() < 2 {
                tui::alert(ui, "Select the cell to copy and the cells to its right first.");
                return;
            }
            for &r in &rows {
                let rec = self.visible[r];
                let text = self.db.raw(rec, cols[0]).to_string();
                for &c in &cols[1..] {
                    if self.writable(c) {
                        self.db.set_raw(rec, c, &text);
                    }
                }
            }
        }
        self.touch();
    }

    /// Fill the selection with a series that starts at its first cell.
    /// `unit`: 0 number, 1 day, 2 weekday, 3 month, 4 year.
    pub(crate) fn list_fill_series(&mut self, ui: &mut Ui, unit: usize, step: f64) {
        let s = self.sel();
        let (_, cols) = self.sel_cells(&s);
        if cols.is_empty() || s.r0 >= self.visible.len() {
            return;
        }
        let src = self.visible[s.r0];
        let c0 = cols[0];
        let vals = self.db.values(src);
        let (start, hint) = match vals.get(c0) {
            Some(CV { value: Value::Number(x), hint }) => (*x, *hint),
            _ => {
                tui::alert(ui, "The first cell of the selection must hold a number or a date.");
                return;
            }
        };
        let fmt = self.db.cell_format(c0, hint);
        let down = s.r1 > s.r0 || cols.len() < 2;
        let last_row = if s.cols { self.visible.len().saturating_sub(1) } else { s.r1.min(self.list_rows_total() - 1) };
        let count = if down { last_row.saturating_sub(s.r0) } else { cols.len() - 1 };
        let mut cur = start;
        let targets: Vec<usize> = if down { (s.r0 + 1..=last_row).map(|r| self.rec_of_row(r)).collect() } else { Vec::new() };
        for k in 1..=count {
            cur = match unit {
                0 | 1 => start + step * k as f64,
                2 => {
                    // step whole weekdays, skipping Saturday (serial % 7 == 0) and Sunday (== 1)
                    let dir = if step < 0.0 { -1.0 } else { 1.0 };
                    let mut left = step.abs().round() as i64;
                    let mut d = cur;
                    while left > 0 {
                        d += dir;
                        let wd = (d.floor() as i64).rem_euclid(7);
                        if wd != 0 && wd != 1 {
                            left -= 1;
                        }
                    }
                    d
                }
                _ => {
                    let months = if unit == 3 { step.round() as i64 * k as i64 } else { step.round() as i64 * 12 * k as i64 };
                    match calc::serial_to_date(start) {
                        Some((y, m, d)) => {
                            let total = y as i64 * 12 + (m as i64 - 1) + months;
                            let (ny, nm) = (total.div_euclid(12) as i32, total.rem_euclid(12) as u32 + 1);
                            let mut out = None;
                            for day in (1..=d).rev() {
                                if let Some(sv) = calc::date_to_serial(ny, nm, day) {
                                    out = Some(sv + (start - start.floor()));
                                    break;
                                }
                            }
                            match out {
                                Some(v) => v,
                                None => break,
                            }
                        }
                        None => break,
                    }
                }
            };
            let text = number_entry(cur, fmt);
            if down {
                if self.writable(c0) {
                    self.db.set_raw(targets[k - 1], c0, &text);
                }
            } else if self.writable(cols[k]) {
                self.db.set_raw(src, cols[k], &text);
            }
        }
        self.touch();
    }

    /// Insert blank records above the selected rows.
    pub(crate) fn list_insert_records(&mut self, ui: &mut Ui) {
        let s = self.sel();
        if s.r0 >= self.visible.len() {
            return;
        }
        let n = if s.rows { s.r1.min(self.visible.len() - 1) - s.r0 + 1 } else { 1 };
        let at = self.visible[s.r0];
        for _ in 0..n {
            if !self.db.insert_record(at) {
                tui::alert(ui, "The database is full.");
                break;
            }
        }
        self.touch();
    }

    pub(crate) fn list_delete_records(&mut self) {
        let s = self.sel();
        let (rows, _) = self.sel_cells(&s);
        let recs: Vec<usize> = rows.iter().map(|&r| self.visible[r]).collect();
        for &r in recs.iter().rev() {
            self.db.delete_record(r);
        }
        if !recs.is_empty() {
            self.touch();
        }
        self.lrow = s.r0;
        self.collapse();
    }

    pub(crate) fn list_insert_field(&mut self, ui: &mut Ui) {
        if !self.design_ok(ui) {
            return;
        }
        let at = self.sel().c0.min(self.db.fields.len());
        if let Some(name) = tui::prompt(ui, "Insert Field", "Field ~name:", "", 15) {
            match self.db.insert_field(at, &name) {
                Ok(f) => {
                    self.db.add_field_to_form(f);
                    self.lcol = f;
                    self.collapse();
                    self.touch();
                }
                Err(e) => tui::alert(ui, &e),
            }
        }
    }

    pub(crate) fn list_delete_fields(&mut self, ui: &mut Ui) {
        let s = self.sel();
        let (_, cols) = self.sel_cells(&s);
        if cols.is_empty() || !self.design_ok(ui) {
            return;
        }
        if !tui::confirm(ui, "OK to delete the selected field(s) and all their data?") {
            return;
        }
        for &c in cols.iter().rev() {
            self.db.delete_field(c);
        }
        self.lcol = s.c0;
        self.collapse();
        self.touch();
    }

    /// Edit > Field Name: rename the field at the cursor, or create one in an empty column.
    pub(crate) fn list_field_name(&mut self, ui: &mut Ui) {
        if !self.design_ok(ui) {
            return;
        }
        let col = self.lcol;
        let cur = self.db.fields.get(col).map(|f| f.name.clone()).unwrap_or_default();
        let name = match tui::prompt(ui, "Field Name", "~Name:", &cur, 15) {
            Some(n) => n,
            None => return,
        };
        if col < self.db.fields.len() {
            match self.db.validate_name(&name, Some(col)) {
                Ok(n) => {
                    self.db.fields[col].name = n;
                    self.db.invalidate_all();
                    self.touch();
                }
                Err(e) => tui::alert(ui, &e),
            }
        } else {
            match self.db.add_field(&name) {
                Ok(f) => {
                    self.db.add_field_to_form(f);
                    self.lcol = f;
                    self.collapse();
                    self.touch();
                }
                Err(e) => tui::alert(ui, &e),
            }
        }
    }

    // ---------- clipboard ----------

    pub(crate) fn copy_selection(&mut self, ctx: &mut Ctx) {
        match self.view {
            View::List => {
                let s = self.sel();
                let (rows, cols) = self.sel_cells(&s);
                let mut out = String::new();
                for &r in &rows {
                    let rec = self.visible[r];
                    let line: Vec<String> = cols
                        .iter()
                        .map(|&c| if self.db.fields[c].formula.is_some() { self.db.cell_plain(rec, c) } else { self.db.raw(rec, c).to_string() })
                        .collect();
                    out.push_str(&line.join("\t"));
                    out.push('\n');
                }
                if !out.is_empty() {
                    *ctx.clipboard = out;
                }
            }
            View::Form => match self.db.item_at(self.frow, self.fcol).and_then(|i| self.db.form.get(i)) {
                Some(FormItem::Field { field, .. }) => *ctx.clipboard = self.db.cell_plain(self.cur_rec, *field),
                Some(FormItem::Label { text, .. }) => *ctx.clipboard = text.clone(),
                None => {
                    // nothing under the cursor: the whole record, one field per column
                    let line: Vec<String> = (0..self.db.fields.len()).map(|c| self.db.cell_plain(self.cur_rec, c)).collect();
                    *ctx.clipboard = line.join("\t");
                }
            },
            View::Query => {
                if let Some(f) = self.form_field_under() {
                    *ctx.clipboard = self.db.criteria.get(f).cloned().unwrap_or_default();
                }
            }
            View::Report => {
                if let Some(r) = self.db.reports.get(self.cur_report).and_then(|r| r.rows.get(self.rrow)) {
                    *ctx.clipboard = r.cell(self.rcol).to_string();
                }
            }
        }
    }

    pub(crate) fn paste(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        let text = ctx.clipboard.clone();
        if text.is_empty() {
            return;
        }
        match self.view {
            View::List => {
                let block: Vec<Vec<String>> = text
                    .split('\n')
                    .map(|l| l.strip_suffix('\r').unwrap_or(l))
                    .map(|l| l.split('\t').map(text_entry).collect::<Vec<String>>())
                    .collect();
                let mut block = block;
                while block.last().map_or(false, |r| r.iter().all(|c| c.is_empty())) {
                    block.pop();
                }
                if !block.is_empty() {
                    self.write_block(ui, &block);
                }
            }
            View::Form => {
                if let Some(f) = self.form_field_under() {
                    let first = text.lines().next().unwrap_or("").split('\t').next().unwrap_or("");
                    let entry = text_entry(first);
                    self.enter_value(ui, self.cur_rec, f, &entry);
                }
            }
            View::Query => {
                if let Some(f) = self.form_field_under() {
                    if self.db.criteria.len() <= f {
                        self.db.criteria.resize(f + 1, String::new());
                    }
                    self.db.criteria[f] = text.lines().next().unwrap_or("").trim().to_string();
                    self.touch();
                }
            }
            View::Report => {
                let (row, col) = (self.rrow, self.rcol);
                if let Some(r) = self.db.reports.get_mut(self.cur_report).and_then(|r| r.rows.get_mut(row)) {
                    r.set(col, text.lines().next().unwrap_or("").split('\t').next().unwrap_or(""));
                    self.dirty = true;
                }
            }
        }
    }

    // ---------- mouse ----------

    /// The list cell at a screen position inside the grid.
    fn list_cell_at(&self, inner: Rect, x: i32, y: i32) -> (usize, usize) {
        let row = self.ltop + (y - inner.y - 1).max(0) as usize;
        let mut cx = inner.x + HDR_W;
        let mut col = self.lleft;
        while col < MAX_FIELDS - 1 {
            let w = self.list_col_width(col) as i32;
            if x < cx + w {
                break;
            }
            cx += w;
            col += 1;
        }
        (row, col)
    }

    pub(crate) fn list_mouse(&mut self, ui: &mut Ui, m: MouseEvent, frame: Rect, inner: Rect) {
        let page = (inner.h - 1).max(1) as usize;
        let max_top = self.list_rows_total().saturating_sub(1);
        match m.kind {
            MouseKind::Down => {
                self.dragging = false;
                if inner.contains(m.x, m.y) {
                    self.finish_edit(ui);
                    let (row, col) = self.list_cell_at(inner, m.x, m.y);
                    let in_hdr_col = m.x < inner.x + HDR_W;
                    let in_hdr_row = m.y == inner.y;
                    self.extend = false;
                    if in_hdr_col && in_hdr_row {
                        return;
                    }
                    if in_hdr_row {
                        self.list_goto(self.lrow, col, false);
                        self.sel_cols = true;
                    } else if in_hdr_col {
                        self.list_goto(row, self.lcol, false);
                        self.sel_rows = true;
                    } else {
                        self.list_goto(row, col, false);
                        if m.double && self.pending.is_none() {
                            self.list_begin(ui, None, true);
                        }
                    }
                    self.dragging = true;
                } else if m.x == frame.right() - 1 && m.y > frame.y && m.y < frame.bottom() - 1 {
                    let track = (frame.h - 4).max(1) as usize;
                    if m.y == frame.y + 1 {
                        self.ltop = self.ltop.saturating_sub(1);
                    } else if m.y == frame.bottom() - 2 {
                        self.ltop = (self.ltop + 1).min(max_top);
                    } else {
                        let span = self.visible.len().max(page);
                        self.ltop = ((m.y - frame.y - 2) as usize * span / track).min(max_top);
                    }
                } else if m.y == frame.bottom() - 1 && m.x > frame.x && m.x < frame.right() - 1 {
                    let track = (frame.w - 4).max(1) as usize;
                    let span = self.db.fields.len().max(1);
                    if m.x == frame.x + 1 {
                        self.lleft = self.lleft.saturating_sub(1);
                    } else if m.x == frame.right() - 2 {
                        self.lleft = (self.lleft + 1).min(MAX_FIELDS - 1);
                    } else {
                        self.lleft = ((m.x - frame.x - 2) as usize * span / track).min(span - 1);
                    }
                }
            }
            MouseKind::Drag => {
                if self.dragging && self.editor.is_none() {
                    let x = m.x.clamp(inner.x + HDR_W, inner.right() - 1);
                    let y = m.y.clamp(inner.y + 1, inner.bottom() - 1);
                    let (row, col) = self.list_cell_at(inner, x, y);
                    self.lrow = row.min(self.list_rows_total() - 1);
                    self.lcol = col;
                }
            }
            MouseKind::Up => self.dragging = false,
            MouseKind::Move => {}
            MouseKind::ScrollUp => self.ltop = self.ltop.saturating_sub(3),
            MouseKind::ScrollDown => self.ltop = (self.ltop + 3).min(max_top),
        }
    }

    // ---------- drawing ----------

    pub(crate) fn draw_list(&mut self, ui: &mut Ui, frame: Rect, inner: Rect, active: bool) {
        let t = ui.theme.clone();
        let rows = (inner.h - 1).max(1) as usize;
        let avail = (inner.w - HDR_W).max(1) as usize;
        let total = self.list_rows_total();
        if self.follow {
            if self.lrow < self.ltop {
                self.ltop = self.lrow;
            }
            if self.lrow >= self.ltop + rows {
                self.ltop = self.lrow + 1 - rows;
            }
            if self.lcol < self.lleft {
                self.lleft = self.lcol;
            }
            loop {
                let used: usize = (self.lleft..=self.lcol).map(|c| self.list_col_width(c)).sum();
                if used <= avail || self.lleft >= self.lcol {
                    break;
                }
                self.lleft += 1;
            }
        }
        self.ltop = self.ltop.min(total - 1);
        self.lleft = self.lleft.min(MAX_FIELDS - 1);
        let s = self.sel();
        let selecting = self.sel_rows || self.sel_cols || self.arow != self.lrow || self.acol != self.lcol;
        let old = ui.screen.set_clip(inner);
        ui.screen.fill(Rect::new(inner.x, inner.y, inner.w, 1), ' ', t.header);
        // columns on screen: (field column, x, width)
        let mut cols: Vec<(usize, i32, usize)> = Vec::new();
        let mut x = inner.x + HDR_W;
        let mut c = self.lleft;
        while x < inner.right() && c < MAX_FIELDS {
            let w = self.list_col_width(c);
            cols.push((c, x, w));
            x += w as i32;
            c += 1;
        }
        for &(c, x, w) in &cols {
            if let Some(f) = self.db.fields.get(c) {
                let st = if active && c == self.lcol { t.header.with(tui::BOLD) } else { t.header };
                let name: String = f.name.chars().take(w).collect();
                let pad = (w as i32 - name.chars().count() as i32) / 2;
                ui.screen.print(x + pad, inner.y, &name, st);
            }
        }
        for i in 0..rows {
            let row = self.ltop + i;
            let y = inner.y + 1 + i as i32;
            if row >= total {
                break;
            }
            let rec = self.rec_of_row(row);
            let exists = row < self.visible.len();
            let num_st = if active && row == self.lrow { t.header.with(tui::BOLD) } else { t.header };
            let mark = if exists && self.db.records[rec].page_break { '»' } else { ' ' };
            ui.screen.print(inner.x, y, &format!("{:<4}{}", rec + 1, mark), num_st);
            for &(c, x, w) in &cols {
                let in_sel = selecting && row >= s.r0 && row <= s.r1 && c >= s.c0 && c <= s.c1;
                let is_cur = row == self.lrow && c == self.lcol;
                let mut st = if is_cur && active {
                    t.cell_cursor
                } else if in_sel {
                    t.text_sel
                } else {
                    t.text
                };
                let text = if exists && c < self.db.fields.len() {
                    st = st.with(style_attr(self.db.fields[c].style));
                    self.db.cell_padded(rec, c, w)
                } else {
                    " ".repeat(w)
                };
                ui.screen.print(x, y, &text, st);
            }
        }
        ui.screen.set_clip(old);
        common::draw_vscroll(ui, frame.right() - 1, frame.y + 1, frame.h - 2, self.ltop, self.visible.len().max(self.ltop + 1) + 1);
        common::draw_hscroll(ui, frame.x + 1, frame.bottom() - 1, frame.w - 2, self.lleft, self.db.fields.len().max(self.lleft + 1) + 1);
        if active && self.editor.is_none() {
            if let Some(&(_, x, _)) = cols.iter().find(|c| c.0 == self.lcol) {
                if self.lrow >= self.ltop && self.lrow < self.ltop + rows && x < inner.right() {
                    ui.screen.cursor = Some((x, inner.y + 1 + (self.lrow - self.ltop) as i32));
                }
            }
        }
    }
}
