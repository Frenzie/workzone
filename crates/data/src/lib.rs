//! Database tool: records and fields with a Form view (data entry and form
//! design in one), a List view, a Query view and reports.

pub mod cmds;
mod cx;
mod file;
mod form;
mod list;
mod model;
mod printing;
mod query;
mod report;
mod repview;
mod wdb;

#[cfg(test)]
mod tests;

use common::{Ctx, Doc, DocKind};
use std::path::{Path, PathBuf};
use tui::{Key, KeyEvent, Menu, MouseEvent, Rect, Ui};

pub use model::{Database, Field, FormItem, Record, FORM_COLS, FORM_ROWS, MAX_FIELDS, MAX_RECORDS};
pub use report::{Report, ReportRow, RowKind};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    Form,
    List,
    Query,
    Report,
}

/// What the text being typed is for.
#[derive(Clone, Debug)]
pub(crate) enum Target {
    FormField(usize),
    FormText { row: usize, col: usize, replace: Option<usize> },
    Criteria(usize),
    ListCell { row: usize, col: usize },
    ReportCell { row: usize, col: usize },
}

pub(crate) struct Editor {
    pub buf: Vec<char>,
    pub pos: usize,
    pub target: Target,
    /// Started with F2: arrow keys move inside the text instead of confirming it.
    pub f2: bool,
}

pub(crate) struct Moving {
    pub item: usize,
    pub orig: (usize, usize),
}

/// A block of List view cells, inclusive on all sides.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sel {
    pub r0: usize,
    pub c0: usize,
    pub r1: usize,
    pub c1: usize,
    /// Whole records are selected.
    pub rows: bool,
    /// Whole fields are selected.
    pub cols: bool,
}

pub(crate) struct Pending {
    pub copy: bool,
    pub sel: Sel,
}

pub struct DataDoc {
    pub(crate) db: Database,
    pub(crate) title: String,
    pub(crate) path: Option<PathBuf>,
    pub(crate) dirty: bool,
    pub(crate) view: View,
    /// The view to go back to when the query is applied.
    pub(crate) prev_view: View,
    /// Current record; equal to the record count on the blank new record.
    pub(crate) cur_rec: usize,
    pub(crate) editor: Option<Editor>,
    // form and query views
    pub(crate) frow: usize,
    pub(crate) fcol: usize,
    pub(crate) ftop: usize,
    pub(crate) fleft: usize,
    pub(crate) moving: Option<Moving>,
    // list view
    pub(crate) lrow: usize,
    pub(crate) lcol: usize,
    pub(crate) arow: usize,
    pub(crate) acol: usize,
    pub(crate) ltop: usize,
    pub(crate) lleft: usize,
    pub(crate) extend: bool,
    pub(crate) sel_rows: bool,
    pub(crate) sel_cols: bool,
    pub(crate) pending: Option<Pending>,
    /// Indexes of the records that are not hidden.
    pub(crate) visible: Vec<usize>,
    // report view
    pub(crate) cur_report: usize,
    pub(crate) rrow: usize,
    pub(crate) rcol: usize,
    pub(crate) rtop: usize,
    pub(crate) rleft: usize,
    /// Inside of the window frame at the last draw.
    pub(crate) inner: Rect,
    /// Scroll so the cursor is in view at the next draw.
    pub(crate) follow: bool,
    pub(crate) search: String,
    pub(crate) dragging: bool,
}

impl DataDoc {
    /// An empty database in Form view, ready for its form to be designed.
    pub fn new(title: String) -> DataDoc {
        DataDoc::with_db(Database::new(), title)
    }

    pub(crate) fn with_db(db: Database, title: String) -> DataDoc {
        let mut d = DataDoc {
            db,
            title,
            path: None,
            dirty: false,
            view: View::Form,
            prev_view: View::Form,
            cur_rec: 0,
            editor: None,
            frow: 0,
            fcol: 0,
            ftop: 0,
            fleft: 0,
            moving: None,
            lrow: 0,
            lcol: 0,
            arow: 0,
            acol: 0,
            ltop: 0,
            lleft: 0,
            extend: false,
            sel_rows: false,
            sel_cols: false,
            pending: None,
            visible: Vec::new(),
            cur_report: 0,
            rrow: 0,
            rcol: 0,
            rtop: 0,
            rleft: 0,
            inner: Rect::new(0, 0, 78, 20),
            follow: true,
            search: String::new(),
            dragging: false,
        };
        d.sync();
        d.form_home();
        d
    }

    /// Open a file: the native format, delimited text (first line = field
    /// names) or an original binary database.
    pub fn load(path: &Path) -> Result<DataDoc, String> {
        let data = std::fs::read(path).map_err(|e| format!("Cannot read file: {}", e))?;
        let fname = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "DATA1.WDB".to_string());
        let start = data.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(&data);
        if start.starts_with(file::MAGIC.as_bytes()) {
            let text = String::from_utf8_lossy(&data);
            let l = file::load_native(&text)?;
            let mut d = DataDoc::with_db(l.db, fname);
            d.path = Some(path.to_path_buf());
            if l.list_view {
                d.view = View::List;
            }
            d.sync();
            return Ok(d);
        }
        // imports get the name of the file with our extension and no path, so
        // saving never overwrites the original
        let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "DATA1".to_string());
        let title = format!("{}.WDB", stem.to_uppercase());
        let binary = data.iter().take(1024).any(|&b| b == 0);
        if binary {
            let db = wdb::load_wdb(&data)?;
            return Ok(DataDoc::with_db(db, title));
        }
        let text = String::from_utf8_lossy(&data);
        let l = file::load_csv(&text)?;
        let mut d = DataDoc::with_db(l.db, title);
        d.view = View::List;
        d.sync();
        Ok(d)
    }

    /// Read access to the data (for other tools, such as mail merge).
    pub fn database(&self) -> &Database {
        &self.db
    }

    pub fn view(&self) -> View {
        self.view
    }

    // ---------- shared state upkeep ----------

    /// Recompute the list of shown records and pull every cursor back in range.
    pub(crate) fn sync(&mut self) {
        self.visible = self.db.shown();
        let total = self.list_rows_total();
        self.lrow = self.lrow.min(total - 1);
        self.arow = self.arow.min(total - 1);
        self.lcol = self.lcol.min(MAX_FIELDS - 1);
        self.acol = self.acol.min(MAX_FIELDS - 1);
        if self.view == View::List {
            self.cur_rec = self.rec_of_row(self.lrow);
        } else {
            let n = self.db.records.len();
            self.cur_rec = self.cur_rec.min(n).min(MAX_RECORDS - 1);
            if self.cur_rec < n && self.db.records[self.cur_rec].hidden {
                self.cur_rec = match self.visible.iter().find(|&&r| r > self.cur_rec).or(self.visible.last()) {
                    Some(&r) => r,
                    None => n.min(MAX_RECORDS - 1),
                };
            }
        }
        self.frow = self.frow.min(FORM_ROWS - 1);
        self.fcol = self.fcol.min(FORM_COLS - 1);
        if let Some(m) = &self.moving {
            if m.item >= self.db.form.len() {
                self.moving = None;
            }
        }
        if self.db.criteria.len() > self.db.fields.len() {
            self.db.criteria.truncate(self.db.fields.len());
        }
        self.cur_report = self.cur_report.min(self.db.reports.len().saturating_sub(1));
        if self.view == View::Report && self.db.reports.is_empty() {
            self.view = View::Form;
        }
        self.rrow = self.rrow.min(report::REPORT_ROWS - 1);
        self.rcol = self.rcol.min(report::REPORT_COLS - 1);
    }

    pub(crate) fn touch(&mut self) {
        self.dirty = true;
    }

    /// Number of rows List view can show: the shown records plus the room left for new ones.
    pub(crate) fn list_rows_total(&self) -> usize {
        (self.visible.len() + MAX_RECORDS.saturating_sub(self.db.records.len())).clamp(1, MAX_RECORDS)
    }

    /// The record shown on a List view row (rows past the end stand for new records).
    pub(crate) fn rec_of_row(&self, row: usize) -> usize {
        match self.visible.get(row) {
            Some(&r) => r,
            None => self.db.records.len() + (row - self.visible.len()),
        }
    }

    pub(crate) fn row_of_rec(&self, rec: usize) -> usize {
        if rec >= self.db.records.len() {
            return self.visible.len() + (rec - self.db.records.len());
        }
        match self.visible.binary_search(&rec) {
            Ok(i) => i,
            Err(i) => i.min(self.visible.len()),
        }
    }

    /// Store what was typed for a field of a record. A text starting with `=`
    /// turns the field into a calculated field. Returns false (after telling
    /// the user why) when the entry is refused.
    pub(crate) fn enter_value(&mut self, ui: &mut Ui, rec: usize, field: usize, text: &str) -> bool {
        if field >= self.db.fields.len() {
            tui::alert(ui, "There is no field here. Use Field Name on the Edit menu to create one.");
            return false;
        }
        if self.db.protect_data && self.db.fields[field].locked {
            tui::alert(ui, "Cannot change a locked field while the data is protected.");
            return false;
        }
        let t = if text.trim().is_empty() { "" } else { text.trim_end() };
        if t.trim_start().starts_with('=') && t.trim().chars().count() > 1 {
            self.db.set_formula(field, Some(t.trim().to_string()));
            self.touch();
            return true;
        }
        if self.db.fields[field].formula.is_some() {
            if t.is_empty() {
                self.db.set_formula(field, None);
                self.touch();
                return true;
            }
            tui::alert(ui, "This field is calculated by a formula. Type a new formula (starting with =) or clear the field first.");
            return false;
        }
        if rec >= MAX_RECORDS || (rec >= self.db.records.len() && !t.is_empty() && self.db.records.len() >= MAX_RECORDS) {
            tui::alert(ui, "The database is full.");
            return false;
        }
        if self.db.raw(rec, field) != t {
            self.db.set_raw(rec, field, t);
            self.touch();
        }
        true
    }

    /// What Protect Form refuses. Returns true when design changes are allowed.
    pub(crate) fn design_ok(&mut self, ui: &mut Ui) -> bool {
        if self.db.protect_form {
            tui::alert(ui, "The form is protected. Turn off Protect Form on the Options menu to change it.");
            return false;
        }
        true
    }

    // ---------- editing ----------

    pub(crate) fn begin_edit(&mut self, target: Target, text: &str, f2: bool) {
        let buf: Vec<char> = text.chars().collect();
        let pos = buf.len();
        self.editor = Some(Editor { buf, pos, target, f2 });
    }

    /// Apply the text being typed. Returns true when the editor is closed.
    pub(crate) fn commit_edit(&mut self, ui: &mut Ui) -> bool {
        let ed = match self.editor.take() {
            Some(e) => e,
            None => return true,
        };
        let text: String = ed.buf.iter().collect();
        let ok = match ed.target.clone() {
            Target::FormField(f) => self.enter_value(ui, self.cur_rec, f, &text),
            Target::Criteria(f) => {
                if f < self.db.fields.len() {
                    if self.db.criteria.len() <= f {
                        self.db.criteria.resize(f + 1, String::new());
                    }
                    self.db.criteria[f] = text.trim().to_string();
                    self.touch();
                }
                true
            }
            Target::FormText { row, col, replace } => self.commit_form_text(ui, row, col, replace, &text),
            Target::ListCell { row, col } => {
                let rec = self.rec_of_row(row);
                self.enter_value(ui, rec, col, &text)
            }
            Target::ReportCell { row, col } => {
                if let Some(r) = self.db.reports.get_mut(self.cur_report).and_then(|rep| rep.rows.get_mut(row)) {
                    r.set(col, text.trim_end());
                    self.dirty = true;
                }
                true
            }
        };
        if !ok {
            self.editor = Some(ed);
        }
        self.sync();
        ok
    }

    /// Close the editor before doing something else: confirm it, or drop it if it cannot be confirmed.
    pub(crate) fn finish_edit(&mut self, ui: &mut Ui) {
        if self.editor.is_some() && !self.commit_edit(ui) {
            self.editor = None;
        }
    }

    fn edit_key(&mut self, ui: &mut Ui, k: KeyEvent, ctx: &mut Ctx) -> bool {
        if k.alt {
            return false;
        }
        if k.is_ctrl('v') {
            let line: Vec<char> = ctx.clipboard.lines().next().unwrap_or("").chars().filter(|c| *c != '\t').collect();
            if let Some(ed) = self.editor.as_mut() {
                for c in line {
                    ed.buf.insert(ed.pos, c);
                    ed.pos += 1;
                }
            }
            return true;
        }
        let ed = match self.editor.as_mut() {
            Some(e) => e,
            None => return false,
        };
        match k.key {
            Key::Char(c) if !k.ctrl => {
                if ed.buf.len() < 254 {
                    ed.buf.insert(ed.pos, c);
                    ed.pos += 1;
                }
            }
            Key::Char(_) => return false,
            Key::Backspace => {
                if ed.pos > 0 {
                    ed.pos -= 1;
                    ed.buf.remove(ed.pos);
                }
            }
            Key::Delete => {
                if ed.pos < ed.buf.len() {
                    ed.buf.remove(ed.pos);
                }
            }
            Key::Home => ed.pos = 0,
            Key::End => ed.pos = ed.buf.len(),
            Key::Left if ed.f2 => ed.pos = ed.pos.saturating_sub(1),
            Key::Right if ed.f2 => ed.pos = (ed.pos + 1).min(ed.buf.len()),
            Key::F(2) => ed.f2 = true,
            Key::Esc => self.editor = None,
            Key::Enter => {
                self.commit_edit(ui);
            }
            Key::F(10) if self.view == View::Query => {
                if self.commit_edit(ui) {
                    return self.key_inner(ui, k, ctx);
                }
            }
            Key::Left | Key::Right | Key::Up | Key::Down | Key::Tab | Key::BackTab | Key::PgUp | Key::PgDn => {
                if self.commit_edit(ui) {
                    let plain = KeyEvent { key: k.key, ctrl: k.ctrl, alt: false, shift: false };
                    self.key_inner(ui, plain, ctx);
                }
            }
            _ => return false,
        }
        true
    }

    fn key_inner(&mut self, ui: &mut Ui, k: KeyEvent, ctx: &mut Ctx) -> bool {
        if self.editor.is_some() {
            return self.edit_key(ui, k, ctx);
        }
        if k.alt {
            return false;
        }
        if k.key == Key::F(9) && !k.ctrl && !k.shift {
            let to = if self.view == View::Form { View::List } else { View::Form };
            self.set_view(ui, to);
            return true;
        }
        if k.is_ctrl('c') {
            self.copy_selection(ctx);
            return true;
        }
        if k.is_ctrl('v') {
            self.paste(ui, ctx);
            return true;
        }
        match self.view {
            View::Form | View::Query => self.form_key(ui, k),
            View::List => self.list_key(ui, k),
            View::Report => self.report_key(ui, k),
        }
    }

    /// Switch views. Leaving Query view applies the query.
    pub(crate) fn set_view(&mut self, ui: &mut Ui, v: View) {
        self.finish_edit(ui);
        self.moving = None;
        self.pending = None;
        self.extend = false;
        if self.view == v {
            return;
        }
        let old = self.view;
        if v == View::Report && self.db.reports.is_empty() {
            return;
        }
        if old == View::Query {
            self.db.apply_query();
            self.touch();
        }
        if old == View::List {
            self.cur_rec = self.rec_of_row(self.lrow);
            let col = self.lcol;
            self.form_goto_field(col);
        }
        if v == View::Query {
            self.prev_view = if old == View::List { View::List } else { View::Form };
        }
        if v == View::List {
            self.visible = self.db.shown();
            self.lrow = self.row_of_rec(self.cur_rec);
            if let Some(f) = self.form_field_under() {
                self.lcol = f;
            }
            self.arow = self.lrow;
            self.acol = self.lcol;
            self.sel_rows = false;
            self.sel_cols = false;
        }
        self.view = v;
        self.sync();
        self.follow = true;
    }

    fn bar_text(&self) -> String {
        match self.view {
            View::Form | View::Query => match self.db.item_at(self.frow, self.fcol).and_then(|i| self.db.form.get(i)) {
                Some(FormItem::Field { field, .. }) => self.field_entry_text(self.cur_rec, *field),
                Some(FormItem::Label { text, .. }) if self.view == View::Form => text.clone(),
                _ => String::new(),
            },
            View::List => {
                if self.lcol < self.db.fields.len() {
                    self.field_entry_text(self.rec_of_row(self.lrow), self.lcol)
                } else {
                    String::new()
                }
            }
            View::Report => self.db.reports.get(self.cur_report).and_then(|r| r.rows.get(self.rrow)).map(|r| r.cell(self.rcol).to_string()).unwrap_or_default(),
        }
    }

    /// What the entry bar shows for a field: the criterion, the formula or the raw entry.
    pub(crate) fn field_entry_text(&self, rec: usize, field: usize) -> String {
        if self.view == View::Query {
            return self.db.criteria.get(field).cloned().unwrap_or_default();
        }
        match self.db.fields.get(field) {
            Some(f) => match &f.formula {
                Some(fm) => fm.clone(),
                None => self.db.raw(rec, field).to_string(),
            },
            None => String::new(),
        }
    }

    fn draw_bar(&mut self, ui: &mut Ui, area: Rect, active: bool) {
        let st = ui.theme.formula_bar;
        ui.screen.fill(Rect::new(area.x, area.y, area.w, 1), ' ', st);
        let w = (area.w - 2).max(1) as usize;
        match &self.editor {
            Some(ed) => {
                let start = if ed.pos >= w { ed.pos + 1 - w } else { 0 };
                let shown: String = ed.buf.iter().skip(start).take(w).collect();
                ui.screen.print(area.x, area.y, &shown, st);
                if active {
                    ui.screen.cursor = Some((area.x + (ed.pos - start) as i32, area.y));
                }
            }
            None => {
                let mut text = self.bar_text();
                if !text.is_empty() && !text.starts_with('=') && text.trim().parse::<f64>().is_err() {
                    text.insert(0, '"');
                }
                let text: String = text.chars().take(w).collect();
                ui.screen.print(area.x, area.y, &text, st);
            }
        }
    }
}

impl Doc for DataDoc {
    fn kind(&self) -> DocKind {
        DocKind::Data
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
        self.build_menus()
    }

    fn has_entry(&self) -> bool {
        true
    }

    fn draw_entry(&mut self, ui: &mut Ui, bar: Rect) {
        self.draw_bar(ui, bar, true);
    }

    fn draw(&mut self, ui: &mut Ui, area: Rect, active: bool) {
        self.sync();
        if area.w < 8 || area.h < 5 {
            return;
        }
        let frame = Rect::new(area.x, area.y + 1, area.w, area.h - 1);
        let inner = common::draw_frame(ui, frame, &self.title, active);
        self.inner = inner;
        if active {
            ui.screen.cursor = None;
        }
        match self.view {
            View::Form | View::Query => self.draw_form(ui, frame, Rect::new(inner.x + 2, inner.y, (inner.w - 2).max(1), inner.h), active),
            View::List => self.draw_list(ui, frame, inner, active),
            View::Report => self.draw_report(ui, frame, inner, active),
        }
        self.follow = false;
        self.draw_bar(ui, area, active);
    }

    fn status(&self) -> String {
        let total = self.db.records.len();
        let shown = self.db.shown_count();
        let (rec, name, view) = match self.view {
            View::Form | View::Query => {
                let name = self.form_field_under().and_then(|f| self.db.fields.get(f)).map(|f| f.name.clone()).unwrap_or_default();
                (self.cur_rec + 1, name, if self.view == View::Form { "FORM" } else { "QUERY" })
            }
            View::List => {
                let name = self.db.fields.get(self.lcol).map(|f| f.name.clone()).unwrap_or_default();
                (self.rec_of_row(self.lrow) + 1, name, "LIST")
            }
            View::Report => {
                let name = self.db.reports.get(self.cur_report).map(|r| r.name.clone()).unwrap_or_default();
                (self.cur_rec + 1, name, "REPORT")
            }
        };
        let mut s = format!("{:<16}{:<10}{}", format!("{} {}", rec, name), format!("{}/{}", shown, total), view);
        if self.view == View::Form {
            // position of the cursor on the printed page, as the original shows it
            let x = self.db.setup.left + self.fcol as f64 / common::print::CPI;
            let y = self.db.setup.top + self.frow as f64 / common::print::LPI;
            s.push_str(&format!(" Pg 1   X{:.2}\"  Y{:.2}\"", x, y));
        }
        if self.extend {
            s.push_str("  EXT");
        }
        if self.editor.is_some() {
            s.push_str("  EDIT");
        }
        if self.moving.is_some() {
            s.push_str("  MOVE");
        }
        if let Some(p) = &self.pending {
            s.push_str(if p.copy { "  COPY" } else { "  MOVE" });
        }
        s
    }

    fn message(&self) -> String {
        if self.pending.is_some() {
            return "Select new location and press ENTER or press ESC to cancel.".to_string();
        }
        if self.moving.is_some() {
            return "Use the arrow keys to move, then press ENTER. Press ESC to cancel.".to_string();
        }
        if self.view == View::Query {
            return "Type criteria into the fields. Press F10 to apply the query.".to_string();
        }
        if self.editor.is_some() {
            return "Press ENTER, or ESC to cancel.".to_string();
        }
        if self.view == View::Form && self.db.fields.is_empty() {
            return "Press ALT+letter for commands; type text followed by colon (:) to create field.".to_string();
        }
        match self.view {
            View::Form => "Press ALT+letter for commands, F2 to edit, or CTRL+PGDN/PGUP for next record.".to_string(),
            View::List => "Press ALT+letter or F10 to choose commands, or F2 to edit.".to_string(),
            _ => String::new(),
        }
    }

    fn on_key(&mut self, ui: &mut Ui, key: KeyEvent, ctx: &mut Ctx) -> bool {
        let used = self.key_inner(ui, key, ctx);
        self.sync();
        if used {
            self.follow = true;
        }
        used
    }

    fn on_mouse(&mut self, ui: &mut Ui, m: MouseEvent, area: Rect, _ctx: &mut Ctx) {
        if area.w < 8 || area.h < 5 {
            return;
        }
        let frame = Rect::new(area.x, area.y + 1, area.w, area.h - 1);
        let inner = frame.inset(1);
        self.inner = inner;
        match self.view {
            View::Form | View::Query => self.form_mouse(ui, m, frame, Rect::new(inner.x + 2, inner.y, (inner.w - 2).max(1), inner.h)),
            View::List => self.list_mouse(ui, m, frame, inner),
            View::Report => self.report_mouse(ui, m, frame, inner),
        }
        self.sync();
    }

    fn command(&mut self, ui: &mut Ui, cmd: u32, ctx: &mut Ctx) {
        self.finish_edit(ui);
        self.run_command(ui, cmd, ctx);
        self.sync();
        self.follow = true;
    }

    fn save(&mut self, path: &Path) -> Result<(), String> {
        let text = file::save_native(&self.db, self.view == View::List);
        std::fs::write(path, text).map_err(|e| format!("Cannot write file: {}", e))?;
        self.dirty = false;
        Ok(())
    }
}
