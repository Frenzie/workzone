//! Menus, menu commands and their dialog boxes.

use crate::cx::*;
use crate::model::*;
use crate::report::Report;
use crate::{DataDoc, View};
use common::Ctx;
use tui::{Dialog, DlgAction, DlgEvent, Menu, MenuItem, Ui};

const B: u32 = common::CMD_DOC_BASE;

// Edit
pub const CMD_MOVE: u32 = B + 1;
pub const CMD_COPY: u32 = B + 2;
pub const CMD_CLEAR: u32 = B + 3;
pub const CMD_DELETE: u32 = B + 4;
pub const CMD_INSERT: u32 = B + 5;
pub const CMD_FILL_RIGHT: u32 = B + 6;
pub const CMD_FILL_DOWN: u32 = B + 7;
pub const CMD_FILL_SERIES: u32 = B + 8;
pub const CMD_FIELD_NAME: u32 = B + 9;
pub const CMD_DELETE_FIELD: u32 = B + 10;
pub const CMD_INSERT_LINE: u32 = B + 11;
pub const CMD_DELETE_LINE: u32 = B + 12;
pub const CMD_DELETE_QUERY: u32 = B + 13;
pub const CMD_REP_FIELD_NAME: u32 = B + 14;
pub const CMD_REP_FIELD_CONTENTS: u32 = B + 15;
pub const CMD_REP_FIELD_SUMMARY: u32 = B + 16;
// Print
pub const CMD_PRINT: u32 = B + 20;
pub const CMD_PAGE_SETUP: u32 = B + 21;
pub const CMD_PREVIEW: u32 = B + 22;
pub const CMD_INSERT_BREAK: u32 = B + 23;
pub const CMD_DELETE_BREAK: u32 = B + 24;
pub const CMD_HEADERS: u32 = B + 25;
pub const CMD_PRINTER_SETUP: u32 = B + 26;
// Select
pub const CMD_SEARCH: u32 = B + 30;
pub const CMD_APPLY_QUERY: u32 = B + 31;
pub const CMD_HIDE_RECORD: u32 = B + 32;
pub const CMD_SHOW_ALL: u32 = B + 33;
pub const CMD_SWITCH_HIDDEN: u32 = B + 34;
pub const CMD_SORT: u32 = B + 35;
// Format
pub const CMD_FMT_GENERAL: u32 = B + 40;
pub const CMD_FMT_FIXED: u32 = B + 41;
pub const CMD_FMT_CURRENCY: u32 = B + 42;
pub const CMD_FMT_COMMA: u32 = B + 43;
pub const CMD_FMT_PERCENT: u32 = B + 44;
pub const CMD_FMT_EXPONENTIAL: u32 = B + 45;
pub const CMD_FMT_TRUE_FALSE: u32 = B + 46;
pub const CMD_FMT_TIME_DATE: u32 = B + 47;
pub const CMD_STYLE: u32 = B + 48;
pub const CMD_COLUMN_WIDTH: u32 = B + 49;
pub const CMD_SHOW_FIELD_NAME: u32 = B + 50;
pub const CMD_FIELD_WIDTH: u32 = B + 51;
// Options
pub const CMD_PROTECT_DATA: u32 = B + 60;
pub const CMD_PROTECT_FORM: u32 = B + 61;
// View
pub const CMD_VIEW_FORM: u32 = B + 70;
pub const CMD_VIEW_LIST: u32 = B + 71;
pub const CMD_VIEW_QUERY: u32 = B + 72;
pub const CMD_NEW_REPORT: u32 = B + 73;
pub const CMD_REPORTS: u32 = B + 74;
/// The first of up to eight "show report N" commands.
pub const CMD_VIEW_REPORT: u32 = B + 80;

fn ask_decimals(ui: &mut Ui, title: &str) -> Option<u8> {
    let s = tui::prompt(ui, title, "Number of ~decimals:", "2", 3)?;
    match s.parse::<u8>() {
        Ok(n) if n <= 7 => Some(n),
        _ => {
            tui::alert(ui, "Number of decimals must be between 0 and 7.");
            None
        }
    }
}

fn ask_time_date(ui: &mut Ui) -> Option<Format> {
    let mut d = Dialog::new("Time/Date", 58, 13);
    let show = d.radio(2, 1, "Show:", &["~Month, day, year", "Month, ~year", "Month, ~day", "Month ~only", "~Hour, minute, second", "Ho~ur, minute"], 0);
    let date = d.radio(32, 1, "Date:", &["~Short", "~Long"], 0);
    let time = d.radio(32, 5, "Time:", &["~24 hour", "~12 hour"], 1);
    d.ok_cancel();
    d.run(ui)?;
    let long = d.selected(date) == 1;
    let h12 = d.selected(time) == 1;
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
            if h12 {
                DateFmt::HMS12
            } else {
                DateFmt::HMS24
            }
        }
        _ => {
            if h12 {
                DateFmt::HM12
            } else {
                DateFmt::HM24
            }
        }
    };
    Some(Format::DateTime(f))
}

impl DataDoc {
    pub(crate) fn build_menus(&self) -> Vec<Menu> {
        let v = self.view;
        let form = v == View::Form;
        let list = v == View::List;
        let query = v == View::Query;
        let report = v == View::Report;
        let it = MenuItem::new;

        let edit = match v {
            View::Form => vec![
                it("~Move Field", CMD_MOVE, "Moves the field or label under the cursor (F3)"),
                it("Cl~ear Field Contents", CMD_CLEAR, "Removes the label or empties the field under the cursor"),
                MenuItem::sep(),
                it("De~lete Record", CMD_DELETE, "Deletes the record shown"),
                it("In~sert Record", CMD_INSERT, "Inserts a blank record in front of the one shown"),
                it("~Delete Field", CMD_DELETE_FIELD, "Removes the field under the cursor from the form and the database"),
                MenuItem::sep(),
                it("~Insert Line", CMD_INSERT_LINE, "Inserts a blank line in the form at the cursor"),
                it("Delete Li~ne", CMD_DELETE_LINE, "Deletes the form line the cursor is on"),
            ],
            View::List => vec![
                it("~Move", CMD_MOVE, "Moves the selection to a new location (F3)"),
                it("~Copy", CMD_COPY, "Copies the selection to a new location (Shift+F3)"),
                it("Cl~ear", CMD_CLEAR, "Empties the selected cells"),
                MenuItem::sep(),
                it("~Delete Record/Field", CMD_DELETE, "Deletes the selected records or fields"),
                it("~Insert Record/Field", CMD_INSERT, "Inserts a record or a field at the selection"),
                MenuItem::sep(),
                it("Fill ~Right", CMD_FILL_RIGHT, "Copies the leftmost entry of the selection to the right"),
                it("~Fill Down", CMD_FILL_DOWN, "Copies the top entry of the selection downward"),
                it("Fill ~Series...", CMD_FILL_SERIES, "Fills the selection with a series of numbers or dates"),
                MenuItem::sep(),
                it("Field ~Name...", CMD_FIELD_NAME, "Names the field in the cursor's column"),
            ],
            View::Query => vec![
                it("~Clear", CMD_CLEAR, "Removes the criterion under the cursor"),
                it("~Delete Query", CMD_DELETE_QUERY, "Removes all criteria"),
            ],
            View::Report => vec![
                it("Cl~ear", CMD_CLEAR, "Empties the cell"),
                MenuItem::sep(),
                it("~Delete Row/Column", CMD_DELETE, "Deletes the row or column at the cursor"),
                it("~Insert Row/Column", CMD_INSERT, "Inserts a row of a chosen type, or a column"),
                MenuItem::sep(),
                it("Insert Field ~Name...", CMD_REP_FIELD_NAME, "Puts the name of a field into the cell"),
                it("Insert Field C~ontents...", CMD_REP_FIELD_CONTENTS, "Makes the cell print the contents of a field"),
                it("Insert Field ~Summary...", CMD_REP_FIELD_SUMMARY, "Makes the cell print a statistic of a field"),
            ],
        };

        let print = vec![
            it("~Print...", CMD_PRINT, "Prints the records, the list or the report"),
            it("Page Setup & ~Margins...", CMD_PAGE_SETUP, "Sets page size and margins"),
            it("Pre~view...", CMD_PREVIEW, "Shows the pages as they will be printed"),
            MenuItem::sep(),
            it("~Insert Page Break", CMD_INSERT_BREAK, "Starts a new page at the cursor").enabled(form || list),
            it("~Delete Page Break", CMD_DELETE_BREAK, "Removes the page break at the cursor").enabled(form || list),
            MenuItem::sep(),
            it("~Headers & Footers...", CMD_HEADERS, "Sets the text printed at the top and bottom of every page"),
            it("Printer ~Setup...", CMD_PRINTER_SETUP, "Chooses a printer").enabled(false),
        ];

        let select = vec![
            it("~Search...", CMD_SEARCH, "Finds text in any field").enabled(form || list),
            MenuItem::sep(),
            it("~Apply Query", CMD_APPLY_QUERY, "Shows only the records that match the query (F10 in Query view)"),
            it("~Hide Record", CMD_HIDE_RECORD, "Hides the current record or the selected records").enabled(form || list),
            it("Show A~ll Records", CMD_SHOW_ALL, "Shows every record again"),
            it("S~witch Hidden Records", CMD_SWITCH_HIDDEN, "Shows the hidden records and hides the others"),
            MenuItem::sep(),
            it("S~ort Records...", CMD_SORT, "Sorts the records on up to three fields"),
        ];

        let cur_fmt = self.format_targets().first().and_then(|&f| self.db.fields.get(f)).map(|f| f.format);
        let is = |f: fn(&Format) -> bool| cur_fmt.as_ref().map_or(false, f);
        let fmt_ok = form || list;
        let mut format = vec![
            it("~General", CMD_FMT_GENERAL, "Shows numbers as precisely as the width allows").enabled(fmt_ok).checked(is(|f| matches!(f, Format::General))),
            it("Fi~xed...", CMD_FMT_FIXED, "Shows numbers with a set number of decimals").enabled(fmt_ok).checked(is(|f| matches!(f, Format::Fixed(_)))),
            it("C~urrency...", CMD_FMT_CURRENCY, "Shows numbers as money").enabled(fmt_ok).checked(is(|f| matches!(f, Format::Currency(_)))),
            it("~Comma...", CMD_FMT_COMMA, "Shows numbers with thousands separators").enabled(fmt_ok).checked(is(|f| matches!(f, Format::Comma(_)))),
            it("~Percent...", CMD_FMT_PERCENT, "Shows numbers as percentages").enabled(fmt_ok).checked(is(|f| matches!(f, Format::Percent(_)))),
            it("~Exponential...", CMD_FMT_EXPONENTIAL, "Shows numbers in scientific notation").enabled(fmt_ok).checked(is(|f| matches!(f, Format::Exponential(_)))),
            it("T~rue/False", CMD_FMT_TRUE_FALSE, "Shows zero as FALSE and other numbers as TRUE").enabled(fmt_ok).checked(is(|f| matches!(f, Format::TrueFalse))),
            it("~Time/Date...", CMD_FMT_TIME_DATE, "Shows numbers as times or dates").enabled(fmt_ok).checked(is(|f| matches!(f, Format::DateTime(_)))),
            MenuItem::sep(),
            it("~Style...", CMD_STYLE, "Sets alignment, bold, underline and italic").enabled(fmt_ok),
        ];
        if form {
            let shown = matches!(self.db.item_at(self.frow, self.fcol).and_then(|i| self.db.form.get(i)), Some(FormItem::Field { show_name: true, .. }));
            format.push(it("Show Field ~Name", CMD_SHOW_FIELD_NAME, "Shows or hides the name in front of the field").checked(shown));
            format.push(it("Field Si~ze...", CMD_FIELD_WIDTH, "Sets the width of the field on the form"));
        } else {
            format.push(it("Field ~Width...", CMD_COLUMN_WIDTH, "Sets the width of the column").enabled(list || report));
        }

        let mut options = common::common_options();
        options.push(MenuItem::sep());
        options.push(it("~Protect Data", CMD_PROTECT_DATA, "Keeps locked fields from being changed").checked(self.db.protect_data));
        options.push(it("Protect ~Form", CMD_PROTECT_FORM, "Keeps the form design from being changed").checked(self.db.protect_form));

        let mut view = vec![
            it("~Form", CMD_VIEW_FORM, "Shows one record at a time on the form (F9)").checked(form),
            it("~List", CMD_VIEW_LIST, "Shows the records as a list (F9)").checked(list),
            it("~Query", CMD_VIEW_QUERY, "Shows the form for typing query criteria").checked(query),
            MenuItem::sep(),
            it("~New Report", CMD_NEW_REPORT, "Creates a report definition"),
        ];
        for (i, r) in self.db.reports.iter().take(MAX_REPORTS).enumerate() {
            view.push(it(&format!("~{} {}", i + 1, r.name), CMD_VIEW_REPORT + i as u32, "Shows this report definition").checked(report && i == self.cur_report));
        }
        view.push(it("~Reports...", CMD_REPORTS, "Names, deletes or copies reports").enabled(!self.db.reports.is_empty()));

        vec![
            Menu::new("~Edit", edit),
            Menu::new("~Print", print),
            Menu::new("~Select", select),
            Menu::new("Forma~t", format),
            Menu::new("~Options", options),
            Menu::new("~View", view),
        ]
    }

    /// The fields a Format command applies to.
    fn format_targets(&self) -> Vec<usize> {
        match self.view {
            View::List => {
                let s = self.sel();
                (s.c0..=s.c1.min(self.db.fields.len().saturating_sub(1))).filter(|c| *c < self.db.fields.len()).collect()
            }
            View::Form => self.form_field_under().into_iter().collect(),
            _ => Vec::new(),
        }
    }

    fn set_format(&mut self, ui: &mut Ui, f: Format) {
        let targets = self.format_targets();
        if targets.is_empty() {
            tui::alert(ui, "Move the cursor to a field first.");
            return;
        }
        for c in targets {
            self.db.fields[c].format = f;
        }
        self.touch();
    }

    fn style_dialog(&mut self, ui: &mut Ui) {
        let targets = self.format_targets();
        let label = if self.view == View::Form && targets.is_empty() {
            self.db.item_at(self.frow, self.fcol).filter(|&i| matches!(self.db.form[i], FormItem::Label { .. }))
        } else {
            None
        };
        if targets.is_empty() && label.is_none() {
            tui::alert(ui, "Move the cursor to a field or label first.");
            return;
        }
        let (align, style) = match (targets.first(), label) {
            (Some(&f), _) => (self.db.fields[f].align, self.db.fields[f].style),
            (None, Some(i)) => match &self.db.form[i] {
                FormItem::Label { style, .. } => (Align::Left, *style),
                _ => (Align::General, Style::default()),
            },
            _ => return,
        };
        let asel = match align {
            Align::General => 0,
            Align::Left => 1,
            Align::Right => 2,
            Align::Center => 3,
        };
        let mut d = Dialog::new("Style", 46, 11);
        let al = d.radio(2, 1, "Alignment:", &["~General", "~Left", "~Right", "~Center"], asel);
        d.label(24, 1, "Styles:");
        let b = d.check(24, 2, "~Bold", style.bold);
        let u = d.check(24, 3, "~Underline", style.underline);
        let i = d.check(24, 4, "~Italic", style.italic);
        d.ok_cancel();
        if d.run(ui).is_none() {
            return;
        }
        let st = Style { bold: d.checked(b), underline: d.checked(u), italic: d.checked(i) };
        let a = [Align::General, Align::Left, Align::Right, Align::Center][d.selected(al).min(3)];
        if let Some(item) = label {
            if !self.design_ok(ui) {
                return;
            }
            if let FormItem::Label { style, .. } = &mut self.db.form[item] {
                *style = st;
            }
        }
        for c in targets {
            self.db.fields[c].align = a;
            self.db.fields[c].style = st;
        }
        self.touch();
    }

    fn column_width(&mut self, ui: &mut Ui) {
        if self.view == View::Report {
            self.report_col_width(ui);
            return;
        }
        let targets = self.format_targets();
        let first = match targets.first() {
            Some(&f) => f,
            None => {
                tui::alert(ui, "There is no field in this column.");
                return;
            }
        };
        if let Some(s) = tui::prompt(ui, "Column Width", "~Width:", &self.db.fields[first].width.to_string(), 4) {
            match s.parse::<usize>() {
                Ok(w) if (1..=MAX_WIDTH).contains(&w) => {
                    for c in targets {
                        self.db.fields[c].width = w;
                    }
                    self.touch();
                }
                _ => tui::alert(ui, &format!("Width must be between 1 and {}.", MAX_WIDTH)),
            }
        }
    }

    fn sort_dialog(&mut self, ui: &mut Ui) {
        if self.db.fields.is_empty() {
            tui::alert(ui, "The database has no fields yet.");
            return;
        }
        let mut names: Vec<String> = Vec::new();
        let mut dirs: Vec<usize> = Vec::new();
        for k in self.db.sort_keys.iter().take(3) {
            if let Some(f) = self.db.fields.get(k.0) {
                names.push(f.name.clone());
                dirs.push(if k.1 { 0 } else { 1 });
            }
        }
        if names.is_empty() {
            let cur = match self.view {
                View::List => self.lcol.min(self.db.fields.len() - 1),
                _ => self.form_field_under().unwrap_or(0),
            };
            names.push(self.db.fields[cur].name.clone());
            dirs.push(0);
        }
        names.resize(3, String::new());
        dirs.resize(3, 0);
        loop {
            let mut d = Dialog::new("Sort Records", 56, 15);
            let t1 = d.text(2, 1, "~1st Field:", 15, &names[0]);
            let r1 = d.radio(36, 1, "", &["Ascend  ~A", "Descend ~B"], dirs[0]);
            let t2 = d.text(2, 4, "~2nd Field:", 15, &names[1]);
            let r2 = d.radio(36, 4, "", &["Ascend  ~C", "Descend ~D"], dirs[1]);
            let t3 = d.text(2, 7, "~3rd Field:", 15, &names[2]);
            let r3 = d.radio(36, 7, "", &["Ascend  ~E", "Descend ~F"], dirs[2]);
            d.ok_cancel();
            if d.run(ui).is_none() {
                return;
            }
            let mut keys = Vec::new();
            let mut bad = false;
            for (i, (t, r)) in [(t1, r1), (t2, r2), (t3, r3)].iter().enumerate() {
                names[i] = d.text_value(*t);
                dirs[i] = d.selected(*r);
                if names[i].is_empty() {
                    continue;
                }
                match self.db.field_index(&names[i]) {
                    Some(f) => keys.push((f, dirs[i] == 0)),
                    None => bad = true,
                }
            }
            if bad || keys.is_empty() {
                tui::alert(ui, "Field name not valid.");
                continue;
            }
            self.db.sort(&keys);
            self.touch();
            return;
        }
    }

    fn search_dialog(&mut self, ui: &mut Ui) {
        let mut d = Dialog::new("Search", 50, 10);
        let t = d.text(2, 1, "~Search for:", 28, &self.search);
        let m = d.radio(2, 3, "Match:", &["~Next record", "~All records"], 0);
        d.ok_cancel();
        if d.run(ui).is_none() {
            return;
        }
        let needle = d.text_value(t);
        if needle.is_empty() {
            return;
        }
        self.search = needle.clone();
        let low = needle.to_lowercase();
        let nf = self.db.fields.len();
        let hit = |d: &DataDoc, rec: usize, f: usize| d.db.cell_plain(rec, f).to_lowercase().contains(&low);
        if d.selected(m) == 1 {
            let keep: Vec<bool> = self.visible.iter().map(|&r| (0..nf).any(|f| hit(self, r, f))).collect();
            if !keep.iter().any(|k| *k) {
                tui::alert(ui, "No match found.");
                return;
            }
            let vis = self.visible.clone();
            for (i, &r) in vis.iter().enumerate() {
                if !keep[i] {
                    self.db.records[r].hidden = true;
                }
            }
            self.touch();
            return;
        }
        let nv = self.visible.len();
        if nv == 0 || nf == 0 {
            tui::alert(ui, "No match found.");
            return;
        }
        // look at every cell once, starting just after the current position
        let (row0, col0) = match self.view {
            View::List => (self.lrow.min(nv - 1), self.lcol.min(nf - 1)),
            _ => (self.row_of_rec(self.cur_rec).min(nv - 1), nf - 1),
        };
        let start = row0 * nf + col0;
        for step in 1..=nv * nf {
            let pos = (start + step) % (nv * nf);
            let (row, f) = (pos / nf, pos % nf);
            if hit(self, self.visible[row], f) {
                if self.view == View::List {
                    self.lrow = row;
                    self.lcol = f;
                    self.arow = row;
                    self.acol = f;
                    self.sel_rows = false;
                    self.sel_cols = false;
                } else {
                    self.cur_rec = self.visible[row];
                    self.form_goto_field(f);
                }
                return;
            }
        }
        tui::alert(ui, "No match found.");
    }

    fn fill_series_dialog(&mut self, ui: &mut Ui) {
        let mut d = Dialog::new("Fill Series", 44, 12);
        let u = d.radio(2, 1, "Units:", &["~Number", "~Day", "~Weekday", "~Month", "~Year"], 0);
        let s = d.text(22, 2, "~Step by:", 6, "1");
        d.ok_cancel();
        if d.run(ui).is_none() {
            return;
        }
        match d.text_value(s).parse::<f64>() {
            Ok(step) if step.is_finite() => self.list_fill_series(ui, d.selected(u), step),
            _ => tui::alert(ui, "Step value not valid."),
        }
    }

    fn unique_report_name(&self, base: &str) -> String {
        let taken = |n: &str| self.db.reports.iter().any(|r| r.name.eq_ignore_ascii_case(n));
        if !base.is_empty() && !taken(base) {
            return base.to_string();
        }
        (1..100).map(|i| format!("Report{}", i)).find(|n| !taken(n)).unwrap_or_else(|| "Report".to_string())
    }

    fn new_report(&mut self, ui: &mut Ui) {
        if self.db.reports.len() >= MAX_REPORTS {
            tui::alert(ui, &format!("A database can have {} reports at most. Delete one first (View, Reports).", MAX_REPORTS));
            return;
        }
        if self.db.fields.is_empty() {
            tui::alert(ui, "The database has no fields yet.");
            return;
        }
        let name = self.unique_report_name("");
        let title = self.title.rsplit_once('.').map(|(a, _)| a.to_string()).unwrap_or_else(|| self.title.clone());
        let rep = Report::default_for(&self.db, &name, &title);
        self.db.reports.push(rep);
        self.cur_report = self.db.reports.len() - 1;
        self.rrow = 0;
        self.rcol = 0;
        self.touch();
        self.set_view(ui, View::Report);
    }

    fn reports_dialog(&mut self, ui: &mut Ui) {
        if self.db.reports.is_empty() {
            return;
        }
        let mut reports = std::mem::take(&mut self.db.reports);
        let names = |r: &Vec<Report>| r.iter().map(|x| x.name.clone()).collect::<Vec<String>>();
        let mut changed = false;
        let mut d = Dialog::new("Reports", 52, 16);
        let list = d.list(2, 1, 26, 10, "Re~ports:", names(&reports), self.cur_report.min(reports.len() - 1));
        let name = d.text(2, 11, "~Name:", 15, "");
        d.button(34, 2, "  ~View  ", 1, true);
        d.button(34, 4, " ~Rename ", 10, false);
        d.button(34, 6, " ~Delete ", 11, false);
        d.button(34, 8, "  ~Copy  ", 12, false);
        d.button(34, 10, " Cancel ", 0, false);
        let res = d.run_with(ui, &mut |d, ev| {
            let code = match ev {
                DlgEvent::Button(c) if *c >= 10 => *c,
                _ => return None,
            };
            let sel = d.selected(list);
            let typed = d.text_value(name);
            let free = !typed.is_empty() && !reports.iter().any(|r| r.name.eq_ignore_ascii_case(&typed));
            match code {
                10 => {
                    if free && sel < reports.len() {
                        reports[sel].name = typed.chars().take(15).collect();
                        changed = true;
                    }
                }
                11 => {
                    if sel < reports.len() {
                        reports.remove(sel);
                        changed = true;
                    }
                }
                _ => {
                    if sel < reports.len() && reports.len() < MAX_REPORTS {
                        let mut copy = reports[sel].clone();
                        copy.name = if free {
                            typed.chars().take(15).collect()
                        } else {
                            (1..100).map(|i| format!("Report{}", i)).find(|n| !reports.iter().any(|r| r.name.eq_ignore_ascii_case(n))).unwrap_or_default()
                        };
                        reports.push(copy);
                        changed = true;
                    }
                }
            }
            d.set_items(list, reports.iter().map(|x| x.name.clone()).collect());
            d.set_selected(list, sel);
            d.set_text(name, "");
            Some(DlgAction::Continue)
        });
        let sel = d.selected(list);
        self.db.reports = reports;
        if changed {
            self.touch();
        }
        if self.db.reports.is_empty() {
            if self.view == View::Report {
                self.view = View::Form;
            }
            return;
        }
        if res == Some(1) {
            self.cur_report = sel.min(self.db.reports.len() - 1);
            self.rrow = 0;
            self.rcol = 0;
            self.set_view(ui, View::Report);
        }
    }

    fn ask_record_or_field(ui: &mut Ui, title: &str) -> Option<bool> {
        let mut d = Dialog::new(title, 36, 8);
        let r = d.radio(2, 1, "", &["~Record", "~Field"], 0);
        d.ok_cancel();
        d.run(ui).map(|_| d.selected(r) == 0)
    }

    fn hide_records(&mut self) {
        match self.view {
            View::List => {
                let s = self.sel();
                for r in s.r0..=s.r1 {
                    if let Some(&rec) = self.visible.get(r) {
                        self.db.records[rec].hidden = true;
                    }
                }
                self.lrow = s.r0;
                self.arow = s.r0;
                self.sel_rows = false;
            }
            _ => {
                if let Some(r) = self.db.records.get_mut(self.cur_rec) {
                    r.hidden = true;
                }
            }
        }
        self.touch();
    }

    pub(crate) fn run_command(&mut self, ui: &mut Ui, cmd: u32, ctx: &mut Ctx) {
        let v = self.view;
        match cmd {
            CMD_MOVE => match v {
                View::Form => self.form_start_move(ui),
                View::List => self.list_start_pending(false),
                _ => {}
            },
            CMD_COPY => {
                if v == View::List {
                    self.list_start_pending(true);
                }
            }
            CMD_CLEAR => match v {
                View::Form | View::Query => self.form_clear(ui),
                View::List => self.list_clear(ui),
                View::Report => self.report_clear(),
            },
            CMD_DELETE => match v {
                View::Form => {
                    if self.cur_rec < self.db.records.len() {
                        self.db.delete_record(self.cur_rec);
                        self.touch();
                    }
                }
                View::List => {
                    let s = self.sel();
                    let records = if s.rows {
                        Some(true)
                    } else if s.cols {
                        Some(false)
                    } else {
                        Self::ask_record_or_field(ui, "Delete Record/Field")
                    };
                    match records {
                        Some(true) => self.list_delete_records(),
                        Some(false) => self.list_delete_fields(ui),
                        None => {}
                    }
                }
                View::Report => self.report_delete(ui),
                View::Query => {}
            },
            CMD_INSERT => match v {
                View::Form => {
                    if self.cur_rec < self.db.records.len() {
                        if self.db.insert_record(self.cur_rec) {
                            self.touch();
                        } else {
                            tui::alert(ui, "The database is full.");
                        }
                    }
                }
                View::List => {
                    let s = self.sel();
                    let records = if s.rows {
                        Some(true)
                    } else if s.cols {
                        Some(false)
                    } else {
                        Self::ask_record_or_field(ui, "Insert Record/Field")
                    };
                    match records {
                        Some(true) => self.list_insert_records(ui),
                        Some(false) => self.list_insert_field(ui),
                        None => {}
                    }
                }
                View::Report => self.report_insert(ui),
                View::Query => {}
            },
            CMD_FILL_RIGHT if v == View::List => self.list_fill(ui, false),
            CMD_FILL_DOWN if v == View::List => self.list_fill(ui, true),
            CMD_FILL_SERIES if v == View::List => self.fill_series_dialog(ui),
            CMD_FIELD_NAME if v == View::List => self.list_field_name(ui),
            CMD_DELETE_FIELD if v == View::Form => self.form_delete_field(ui),
            CMD_INSERT_LINE if v == View::Form => self.form_insert_line(ui),
            CMD_DELETE_LINE if v == View::Form => self.form_delete_line(ui),
            CMD_DELETE_QUERY => {
                if self.db.has_criteria() {
                    self.db.criteria.clear();
                    self.touch();
                }
            }
            CMD_REP_FIELD_NAME if v == View::Report => self.report_insert_field(ui, 0),
            CMD_REP_FIELD_CONTENTS if v == View::Report => self.report_insert_field(ui, 1),
            CMD_REP_FIELD_SUMMARY if v == View::Report => self.report_insert_field(ui, 2),

            CMD_PRINT => {
                if let Some(body) = self.print_body(ui, true) {
                    common::print::print_dialog(ui, &body, &self.db.setup, &self.title);
                }
            }
            CMD_PREVIEW => {
                if let Some(body) = self.print_body(ui, true) {
                    common::print::preview_dialog(ui, &body, &self.db.setup, &self.title);
                }
            }
            CMD_PAGE_SETUP => {
                if common::print::page_setup_dialog(ui, &mut self.db.setup, ctx.settings) {
                    self.touch();
                }
            }
            CMD_HEADERS => {
                if common::print::headers_footers_dialog(ui, &mut self.db.setup) {
                    self.touch();
                }
            }
            CMD_INSERT_BREAK | CMD_DELETE_BREAK => self.page_break(ui, cmd == CMD_INSERT_BREAK),
            CMD_PRINTER_SETUP => {}

            CMD_SEARCH => {
                if v == View::Form || v == View::List {
                    self.search_dialog(ui);
                }
            }
            CMD_APPLY_QUERY => {
                if v == View::Query {
                    let back = self.prev_view;
                    self.set_view(ui, back);
                } else {
                    self.db.apply_query();
                    self.touch();
                }
            }
            CMD_HIDE_RECORD => self.hide_records(),
            CMD_SHOW_ALL => {
                self.db.show_all();
                self.touch();
            }
            CMD_SWITCH_HIDDEN => {
                self.db.switch_hidden();
                self.touch();
            }
            CMD_SORT => self.sort_dialog(ui),

            CMD_FMT_GENERAL => self.set_format(ui, Format::General),
            CMD_FMT_FIXED => {
                if let Some(n) = ask_decimals(ui, "Fixed") {
                    self.set_format(ui, Format::Fixed(n));
                }
            }
            CMD_FMT_CURRENCY => {
                if let Some(n) = ask_decimals(ui, "Currency") {
                    self.set_format(ui, Format::Currency(n));
                }
            }
            CMD_FMT_COMMA => {
                if let Some(n) = ask_decimals(ui, "Comma") {
                    self.set_format(ui, Format::Comma(n));
                }
            }
            CMD_FMT_PERCENT => {
                if let Some(n) = ask_decimals(ui, "Percent") {
                    self.set_format(ui, Format::Percent(n));
                }
            }
            CMD_FMT_EXPONENTIAL => {
                if let Some(n) = ask_decimals(ui, "Exponential") {
                    self.set_format(ui, Format::Exponential(n));
                }
            }
            CMD_FMT_TRUE_FALSE => self.set_format(ui, Format::TrueFalse),
            CMD_FMT_TIME_DATE => {
                if let Some(f) = ask_time_date(ui) {
                    self.set_format(ui, f);
                }
            }
            CMD_STYLE => self.style_dialog(ui),
            CMD_COLUMN_WIDTH => self.column_width(ui),
            CMD_SHOW_FIELD_NAME if v == View::Form => self.form_toggle_name(ui),
            CMD_FIELD_WIDTH if v == View::Form => self.form_field_width(ui),

            CMD_PROTECT_DATA => {
                self.db.protect_data = !self.db.protect_data;
                self.touch();
            }
            CMD_PROTECT_FORM => {
                self.db.protect_form = !self.db.protect_form;
                self.touch();
            }

            CMD_VIEW_FORM => self.set_view(ui, View::Form),
            CMD_VIEW_LIST => self.set_view(ui, View::List),
            CMD_VIEW_QUERY => self.set_view(ui, View::Query),
            CMD_NEW_REPORT => self.new_report(ui),
            CMD_REPORTS => self.reports_dialog(ui),
            c if (CMD_VIEW_REPORT..CMD_VIEW_REPORT + MAX_REPORTS as u32).contains(&c) => {
                let i = (c - CMD_VIEW_REPORT) as usize;
                if i < self.db.reports.len() {
                    if self.view == View::Report {
                        self.finish_edit(ui);
                    }
                    self.cur_report = i;
                    self.rrow = 0;
                    self.rcol = 0;
                    self.set_view(ui, View::Report);
                }
            }
            _ => {}
        }
    }
}
