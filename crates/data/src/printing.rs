//! What gets printed in each view, as plain lines for the shared print code.
//! A line holding only a form feed starts a new page.

use crate::model::*;
use crate::{DataDoc, View};
use tui::{Dialog, Ui};

const FF: &str = "\x0c";

impl DataDoc {
    /// The lines to print for the current view. In Form view the user is
    /// first asked which records to print (when `ask` is set).
    pub(crate) fn print_body(&mut self, ui: &mut Ui, ask: bool) -> Option<Vec<String>> {
        match self.view {
            View::Form | View::Query => {
                let mut all = true;
                if ask {
                    let mut d = Dialog::new("Print Records", 50, 10);
                    let which = d.radio(2, 1, "Print which records:", &["~All records", "~Current record only"], 0);
                    let brk = d.check(2, 5, "~Page breaks between records", self.db.record_page_breaks);
                    d.ok_cancel();
                    d.run(ui)?;
                    all = d.selected(which) == 0;
                    if self.db.record_page_breaks != d.checked(brk) {
                        self.db.record_page_breaks = d.checked(brk);
                        self.touch();
                    }
                }
                Some(self.form_body(all))
            }
            View::List => Some(self.list_body()),
            View::Report => Some(self.report_body()),
        }
    }

    /// One record after another as laid out on the form.
    pub(crate) fn form_body(&self, all: bool) -> Vec<String> {
        let recs: Vec<usize> = if all { self.db.shown() } else { vec![self.cur_rec] };
        let mut out = Vec::new();
        for (i, &rec) in recs.iter().enumerate() {
            if i > 0 {
                out.push(if self.db.record_page_breaks { FF.to_string() } else { String::new() });
            }
            for (row, line) in self.db.form_lines(rec).into_iter().enumerate() {
                if row > 0 && self.db.form_breaks.contains(&row) {
                    out.push(FF.to_string());
                }
                out.push(line);
            }
        }
        out
    }

    /// The list as a table with the field names on top of every page. Fields
    /// that do not fit across the page follow on later pages.
    pub(crate) fn list_body(&self) -> Vec<String> {
        let cols = self.db.setup.text_cols().max(10);
        let rows = self.db.setup.text_rows().max(3);
        let recs = self.db.shown();
        let width = |c: usize| self.db.fields[c].width.clamp(1, MAX_WIDTH).min(cols);
        // split the fields into groups that fit across the page
        let mut groups: Vec<Vec<usize>> = Vec::new();
        let mut cur: Vec<usize> = Vec::new();
        let mut used = 0usize;
        for i in 0..self.db.fields.len() {
            let w = width(i);
            if !cur.is_empty() && used + w > cols {
                groups.push(std::mem::take(&mut cur));
                used = 0;
            }
            cur.push(i);
            used += w;
        }
        if !cur.is_empty() {
            groups.push(cur);
        }
        let mut out = Vec::new();
        for (gi, group) in groups.iter().enumerate() {
            if gi > 0 {
                out.push(FF.to_string());
            }
            let heading: String = group.iter().map(|&c| place(&self.db.fields[c].name, width(c), calc::Align::Left)).collect();
            let heading = heading.trim_end().to_string();
            let mut on_page = 0usize;
            for (ri, &rec) in recs.iter().enumerate() {
                let forced = ri > 0 && self.db.records[rec].page_break;
                if on_page == 0 || on_page >= rows || forced {
                    if on_page != 0 {
                        out.push(FF.to_string());
                    }
                    out.push(heading.clone());
                    on_page = 1;
                }
                let line: String = group.iter().map(|&c| self.db.cell_padded(rec, c, width(c))).collect();
                out.push(line.trim_end().to_string());
                on_page += 1;
            }
            if recs.is_empty() {
                out.push(heading);
            }
        }
        out
    }

    pub(crate) fn report_body(&self) -> Vec<String> {
        match self.db.reports.get(self.cur_report) {
            Some(r) => r.generate(&self.db, self.db.setup.text_rows()),
            None => Vec::new(),
        }
    }

    /// Insert or delete a page break at the cursor.
    pub(crate) fn page_break(&mut self, ui: &mut Ui, insert: bool) {
        match self.view {
            View::Form => {
                let row = self.frow;
                let has = self.db.form_breaks.contains(&row);
                if insert {
                    if row == 0 {
                        tui::alert(ui, "A page break cannot go on the first line.");
                    } else if !has {
                        self.db.form_breaks.push(row);
                        self.db.form_breaks.sort_unstable();
                        self.touch();
                    }
                } else if has {
                    self.db.form_breaks.retain(|b| *b != row);
                    self.touch();
                } else {
                    tui::alert(ui, "There is no page break on this line.");
                }
            }
            View::List => {
                let rec = self.rec_of_row(self.lrow);
                match self.db.records.get_mut(rec) {
                    Some(r) if r.page_break != insert => {
                        r.page_break = insert;
                        self.dirty = true;
                    }
                    Some(_) if !insert => tui::alert(ui, "There is no page break at this record."),
                    _ => {}
                }
            }
            _ => {}
        }
    }
}
