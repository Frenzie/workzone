use crate::cmds::*;
use crate::cx::*;
use crate::model::*;
use crate::query::{criterion_matches, wild_match};
use crate::report::{Report, ReportRow, RowKind};
use crate::{file, wdb, DataDoc, View};
use common::{Ctx, Doc, Settings};
use std::path::Path;
use tui::{Event, Key, KeyEvent, Rect, Ui};

struct Rig {
    ui: Ui,
    settings: Settings,
    clip: String,
}

impl Rig {
    fn new() -> Rig {
        Rig { ui: Ui::new_headless(80, 25, None), settings: Settings::default(), clip: String::new() }
    }
    fn press(&mut self, doc: &mut DataDoc, k: KeyEvent) -> bool {
        let mut ctx = Ctx { settings: &mut self.settings, clipboard: &mut self.clip };
        doc.on_key(&mut self.ui, k, &mut ctx)
    }
    fn key(&mut self, doc: &mut DataDoc, k: Key) -> bool {
        self.press(doc, KeyEvent::plain(k))
    }
    fn ctrl(&mut self, doc: &mut DataDoc, k: Key) -> bool {
        self.press(doc, KeyEvent { key: k, ctrl: true, alt: false, shift: false })
    }
    fn shift(&mut self, doc: &mut DataDoc, k: Key) -> bool {
        self.press(doc, KeyEvent { key: k, ctrl: false, alt: false, shift: true })
    }
    fn text(&mut self, doc: &mut DataDoc, s: &str) {
        for c in s.chars() {
            self.key(doc, Key::Char(c));
        }
    }
    /// Queue keys for a dialog that the next action will open.
    fn script(&mut self, keys: &[Key]) {
        for k in keys {
            self.ui.push_event(Event::Key(KeyEvent::plain(*k)));
        }
    }
    fn script_text(&mut self, s: &str) {
        for c in s.chars() {
            self.ui.push_event(Event::Key(KeyEvent::plain(Key::Char(c))));
        }
    }
    fn cmd(&mut self, doc: &mut DataDoc, cmd: u32) {
        let mut ctx = Ctx { settings: &mut self.settings, clipboard: &mut self.clip };
        doc.command(&mut self.ui, cmd, &mut ctx);
    }
    fn draw(&mut self, doc: &mut DataDoc) {
        let (w, h) = (self.ui.screen.w, self.ui.screen.h);
        doc.draw(&mut self.ui, Rect::new(0, 1, w, h - 3), true);
    }
    fn lines(&self) -> Vec<String> {
        let s = &self.ui.screen;
        (0..s.h).map(|y| (0..s.w).map(|x| s.get(x, y).ch).collect::<String>()).collect()
    }
    fn shows(&self, text: &str) -> bool {
        self.lines().iter().any(|l| l.contains(text))
    }
}

fn sample_db() -> Database {
    let mut db = Database::new();
    for n in ["Name", "City", "Amount", "Date"] {
        db.add_field(n).unwrap();
    }
    let rows = [
        ["Smith", "Paris", "250", "3/15/89"],
        ["jones", "Rome", "75.5", "1/2/90"],
        ["Adams", "paris", "1,200", "12/31/88"],
        ["Brown", "London", "5", ""],
        ["Clark", "", "", "6/1/91"],
    ];
    for (r, row) in rows.iter().enumerate() {
        for (c, v) in row.iter().enumerate() {
            db.set_raw(r, c, v);
        }
    }
    db.make_default_form();
    db
}

fn matching(db: &Database, field: usize, crit: &str) -> Vec<usize> {
    (0..db.records.len()).filter(|&r| criterion_matches(db, r, field, crit)).collect()
}

// ---------- model ----------

#[test]
fn entries_are_parsed_and_formatted() {
    let mut db = sample_db();
    assert!(matches!(db.value(0, 0), Value::Text(ref s) if s == "Smith"));
    assert!(matches!(db.value(0, 2), Value::Number(x) if x == 250.0));
    assert!(matches!(db.value(2, 2), Value::Number(x) if x == 1200.0));
    assert!(matches!(db.value(4, 2), Value::Empty));
    // a date typed as text becomes a serial number shown as a date
    let d = db.value(0, 3);
    assert!(matches!(d, Value::Number(x) if x > 32000.0 && x < 33000.0), "{:?}", d);
    assert_eq!(db.cell_plain(0, 3), "3/15/89");
    // the field format applies to numbers
    db.fields[2].format = Format::Currency(2);
    assert_eq!(db.cell_plain(1, 2), "$75.50");
    // numbers are right-aligned with one blank after them, text is left-aligned
    assert_eq!(db.cell_padded(0, 2, 10), "  $250.00 ");
    assert_eq!(db.cell_padded(0, 0, 8), "Smith   ");
    assert_eq!(db.cell_padded(0, 0, 3), "Smi");
    // a number too wide for its column
    assert_eq!(db.cell_padded(2, 2, 6).trim(), "#####");
    // a leading quote keeps digits as text
    db.set_raw(0, 0, "\"12345");
    assert!(matches!(db.value(0, 0), Value::Text(ref s) if s == "12345"));
    // beyond the last record everything is blank
    assert_eq!(db.cell_plain(99, 0), "");
    db.fields[2].align = Align::Left;
    assert_eq!(db.cell_padded(3, 2, 8), "$5.00   ");
    db.fields[0].align = Align::Center;
    assert_eq!(db.cell_padded(1, 0, 9), "  jones  ");
}

#[test]
fn calculated_fields() {
    let mut db = Database::new();
    for n in ["Price", "Qty", "Unit Cost", "Total", "Margin"] {
        db.add_field(n).unwrap();
    }
    db.set_raw(0, 0, "10");
    db.set_raw(0, 1, "3");
    db.set_raw(0, 2, "4");
    db.set_raw(1, 0, "2.5");
    db.set_raw(1, 1, "4");
    db.set_raw(1, 2, "1");
    db.set_formula(3, Some("=Price*Qty".to_string()));
    // names with spaces, and a calculated field using another one
    db.set_formula(4, Some("=Total-Unit Cost*Qty".to_string()));
    assert!(matches!(db.value(0, 3), Value::Number(x) if x == 30.0));
    assert!(matches!(db.value(1, 3), Value::Number(x) if x == 10.0));
    assert!(matches!(db.value(0, 4), Value::Number(x) if x == 18.0));
    assert!(matches!(db.value(1, 4), Value::Number(x) if x == 6.0));
    // the cache follows changes to the record
    db.set_raw(0, 1, "5");
    assert!(matches!(db.value(0, 3), Value::Number(x) if x == 50.0));
    assert!(matches!(db.value(1, 3), Value::Number(x) if x == 10.0));
    // a field that depends on itself is an error, not a hang
    db.set_formula(3, Some("=Total+1".to_string()));
    assert!(matches!(db.value(0, 3), Value::Err));
    // unknown names are errors
    db.set_formula(3, Some("=Nothing*2".to_string()));
    assert!(matches!(db.value(0, 3), Value::Err));
    // text functions and comparisons work on field values
    db.set_formula(3, Some("=Price>5".to_string()));
    assert!(matches!(db.value(0, 3), Value::Number(x) if x == 1.0));
    assert!(matches!(db.value(1, 3), Value::Number(x) if x == 0.0));
    // the blank record past the end shows nothing
    assert!(matches!(db.value(2, 3), Value::Empty));
}

#[test]
fn field_names_are_checked() {
    let mut db = sample_db();
    assert!(db.add_field("name").is_err());
    assert!(db.add_field("A name that is far too long").is_err());
    assert!(db.add_field("a:b").is_err());
    assert!(db.add_field("").is_err());
    assert_eq!(db.validate_name("Phone:", None).unwrap(), "Phone");
    assert_eq!(db.unique_name("Name"), "Name2");
    assert_eq!(db.unique_name("A name that is far too long"), "A name that is");
    // inserting and deleting keeps data, form and criteria in step
    db.criteria = vec![String::new(), "Paris".to_string()];
    let f = db.insert_field(1, "Zip").unwrap();
    assert_eq!(f, 1);
    assert_eq!(db.raw(0, 2), "Paris");
    assert_eq!(db.criteria[2], "Paris");
    assert_eq!(db.form.iter().filter_map(|i| i.field()).collect::<Vec<_>>(), vec![0, 2, 3, 4]);
    db.delete_field(0);
    assert_eq!(db.fields[0].name, "Zip");
    assert_eq!(db.raw(0, 1), "Paris");
    assert_eq!(db.form.iter().filter_map(|i| i.field()).collect::<Vec<_>>(), vec![1, 2, 3]);
    db.permute_fields(&[3, 2, 1, 0]);
    assert_eq!(db.fields[0].name, "Date");
    assert_eq!(db.raw(0, 2), "Paris");
    assert_eq!(db.criteria[2], "Paris");
}

#[test]
fn limits_hold() {
    let mut db = Database::new();
    for i in 0..MAX_FIELDS {
        db.add_field(&format!("F{}", i)).unwrap();
    }
    assert!(db.add_field("Extra").is_err());
    assert!(db.set_raw(MAX_RECORDS - 1, 0, "x"));
    assert_eq!(db.records.len(), MAX_RECORDS);
    assert!(!db.set_raw(MAX_RECORDS, 0, "x"));
    assert!(!db.insert_record(0));
}

// ---------- queries ----------

#[test]
fn wildcards() {
    assert!(wild_match("par", "Paris", true));
    assert!(!wild_match("par", "Paris", false));
    assert!(wild_match("p*s", "PARIS", false));
    assert!(wild_match("?ome", "Rome", false));
    assert!(!wild_match("?ome", "Home town", false));
    assert!(wild_match("?ome", "Home town", true));
    assert!(wild_match("*on", "London", false));
    assert!(wild_match("*", "", false));
    assert!(!wild_match("a*b*c", "aXbX", false));
    assert!(wild_match("a*b*c", "aXbXc", false));
}

#[test]
fn query_matching() {
    let db = sample_db();
    // plain text: starts with, any case
    assert_eq!(matching(&db, 1, "par"), vec![0, 2]);
    assert_eq!(matching(&db, 1, "ar"), Vec::<usize>::new());
    assert_eq!(matching(&db, 1, "*on"), vec![3]);
    assert_eq!(matching(&db, 1, "?o"), vec![1, 3]);
    assert_eq!(matching(&db, 0, "\"smith"), vec![0]);
    // numbers match equal values
    assert_eq!(matching(&db, 2, "250"), vec![0]);
    assert_eq!(matching(&db, 2, "1200"), vec![2]);
    assert_eq!(matching(&db, 2, "$250.00"), vec![0]);
    // dates
    assert_eq!(matching(&db, 3, "1/2/90"), vec![1]);
    assert_eq!(matching(&db, 3, ">1/1/90"), vec![1, 4]);
    assert_eq!(matching(&db, 3, "<1/1/89"), vec![2]);
    // comparisons
    assert_eq!(matching(&db, 2, ">100"), vec![0, 2]);
    assert_eq!(matching(&db, 2, ">=250"), vec![0, 2]);
    assert_eq!(matching(&db, 2, "<=75.5"), vec![1, 3]);
    assert_eq!(matching(&db, 2, "=5"), vec![3]);
    assert_eq!(matching(&db, 2, "<>250"), vec![1, 2, 3, 4]);
    assert_eq!(matching(&db, 2, ">100&<500"), vec![0]);
    assert_eq!(matching(&db, 2, "<10|>1000"), vec![2, 3]);
    assert_eq!(matching(&db, 2, "~>100"), vec![1, 3, 4]);
    assert_eq!(matching(&db, 1, "=Rome"), vec![1]);
    assert_eq!(matching(&db, 1, "=\"paris\""), vec![0, 2]);
    assert_eq!(matching(&db, 1, "<>paris"), vec![1, 3, 4]);
    assert_eq!(matching(&db, 0, ">=c"), vec![0, 1, 4]);
    assert_eq!(matching(&db, 1, "=p*"), vec![0, 2]);
    // formulas with field names
    assert_eq!(matching(&db, 0, "=City=\"Paris\"|City=\"Rome\""), vec![0, 1, 2]);
    assert_eq!(matching(&db, 0, "=Amount*2>400"), vec![0, 2]);
    assert_eq!(matching(&db, 0, "=City=\"Paris\"&Amount>500"), vec![2]);
    assert_eq!(matching(&db, 0, "=~(City=\"Paris\")&Amount>1"), vec![1, 3]);
    // an empty criterion accepts everything
    assert_eq!(matching(&db, 0, "  ").len(), 5);
}

#[test]
fn criteria_in_several_fields_are_anded_and_hide_records() {
    let mut db = sample_db();
    db.criteria = vec![String::new(), "par".to_string(), ">500".to_string()];
    db.apply_query();
    assert_eq!(db.shown(), vec![2]);
    assert_eq!(db.shown_count(), 1);
    db.switch_hidden();
    assert_eq!(db.shown(), vec![0, 1, 3, 4]);
    db.show_all();
    assert_eq!(db.shown_count(), 5);
    db.criteria.clear();
    db.apply_query();
    assert_eq!(db.shown_count(), 5);
}

// ---------- sorting ----------

#[test]
fn sorting() {
    let mut db = sample_db();
    let names = |db: &Database| db.records.iter().map(|r| r.cells[0].clone()).collect::<Vec<_>>();
    db.sort(&[(0, true)]);
    assert_eq!(names(&db), ["Adams", "Brown", "Clark", "jones", "Smith"]);
    db.sort(&[(0, false)]);
    assert_eq!(names(&db), ["Smith", "jones", "Clark", "Brown", "Adams"]);
    // numbers ascending, blanks last
    db.sort(&[(2, true)]);
    assert_eq!(names(&db), ["Brown", "jones", "Smith", "Adams", "Clark"]);
    // descending still keeps blanks last
    db.sort(&[(2, false)]);
    assert_eq!(names(&db), ["Adams", "Smith", "jones", "Brown", "Clark"]);
    // two keys: city (case-insensitive, blank last), then amount descending
    db.sort(&[(1, true), (2, false)]);
    assert_eq!(names(&db), ["Brown", "Adams", "Smith", "jones", "Clark"]);
    assert_eq!(db.sort_keys, vec![(1, true), (2, false)]);
    // numbers sort before text in the same field
    db.set_raw(0, 2, "n/a");
    db.sort(&[(2, true)]);
    assert_eq!(names(&db), ["jones", "Smith", "Adams", "Brown", "Clark"]);
    // hidden flags travel with their records
    db.records[0].hidden = true;
    db.sort(&[(0, true)]);
    assert_eq!(names(&db)[3], "jones");
    assert!(db.records[3].hidden);
}

// ---------- files ----------

#[test]
fn native_round_trip() {
    let mut db = sample_db();
    db.fields[2].format = Format::Currency(2);
    db.fields[2].align = Align::Right;
    db.fields[2].style = Style { bold: true, underline: false, italic: true };
    db.fields[2].width = 14;
    db.fields[3].format = Format::DateTime(DateFmt::MDYLong);
    db.fields[1].locked = false;
    db.add_field("Double").unwrap();
    db.set_formula(4, Some("=Amount*2".to_string()));
    db.form.push(FormItem::Label { row: 0, col: 5, text: "Customers:\twith a tab \\ and more".to_string(), style: Style { bold: true, underline: true, italic: false } });
    db.form.push(FormItem::Field { row: 9, col: 3, field: 4, width: 12, show_name: false });
    db.records[1].hidden = true;
    db.records[3].page_break = true;
    db.set_raw(4, 0, "multi\tcell \\n text");
    db.criteria = vec!["s*".to_string(), String::new(), ">100&<500".to_string()];
    db.sort_keys = vec![(1, true), (2, false)];
    db.form_breaks = vec![4];
    db.protect_data = true;
    db.record_page_breaks = false;
    db.setup.left = 0.75;
    db.setup.header = "&lCustomers&r&d".to_string();
    db.setup.footer = "Page &p".to_string();
    let mut rep = Report::default_for(&db, "Totals", "CUSTOMERS");
    rep.rows.push(ReportRow::new(RowKind::SummGroup("City".to_string())));
    rep.rows.last_mut().unwrap().set(2, "=SUM(Amount)");
    rep.set_width(1, 22);
    db.reports.push(rep);

    let text = file::save_native(&db, true);
    assert!(text.starts_with("WORKSHOP-DATA 1\n"));
    let l = file::load_native(&text).unwrap();
    assert!(l.list_view);
    let back = l.db;
    assert_eq!(file::save_native(&back, true), text);
    assert_eq!(back.fields.len(), 5);
    assert_eq!(back.fields[2].format, Format::Currency(2));
    assert_eq!(back.fields[2].align, Align::Right);
    assert!(back.fields[2].style.bold && back.fields[2].style.italic);
    assert_eq!(back.fields[3].format, Format::DateTime(DateFmt::MDYLong));
    assert!(!back.fields[1].locked && back.fields[0].locked);
    assert_eq!(back.fields[4].formula.as_deref(), Some("=Amount*2"));
    assert_eq!(back.records.len(), 5);
    assert!(back.records[1].hidden && back.records[3].page_break);
    assert_eq!(back.raw(4, 0), "multi\tcell \\n text");
    assert_eq!(back.criteria[2], ">100&<500");
    assert_eq!(back.sort_keys, vec![(1, true), (2, false)]);
    assert_eq!(back.form.len(), db.form.len());
    assert!(back.form.iter().any(|i| matches!(i, FormItem::Label { text, style, .. } if text.contains('\t') && style.underline)));
    assert_eq!(back.setup, db.setup);
    assert_eq!(back.reports.len(), 1);
    assert_eq!(back.reports[0].rows.len(), db.reports[0].rows.len());
    assert_eq!(back.reports[0].rows.last().unwrap().kind, RowKind::SummGroup("City".to_string()));
    assert_eq!(back.reports[0].width(1), 22);
    assert!(back.protect_data && !back.protect_form && !back.record_page_breaks);
    assert!(matches!(back.value(0, 4), Value::Number(x) if x == 500.0));
}

#[test]
fn native_loader_is_tolerant() {
    assert!(file::load_native("something else").is_err());
    let text = "WORKSHOP-DATA 1\nFIELD x\tZZ\t?\tq\t1\tName\t\nFIELD 10\tG\tG\t0\t1\tName\t\nFITEM 999 999 7 0 1\nFITEM 1 1 0 500 1\nJUNK line\nSORT 9 a 0 d\nQUERY 77\tx\nREC -\ta\tb\tc\td\nREC\nRROW R\torphan\n";
    let l = file::load_native(text).unwrap();
    assert_eq!(l.db.fields.len(), 2);
    assert_ne!(l.db.fields[0].name, l.db.fields[1].name);
    assert_eq!(l.db.form.len(), 1);
    assert_eq!(l.db.sort_keys, vec![(0, false)]);
    assert_eq!(l.db.records.len(), 2);
    assert_eq!(l.db.records[0].cells.len(), 2);
    assert!(l.db.reports.is_empty());
    // drawing whatever was loaded must work
    let mut doc = DataDoc::with_db(l.db, "X.WDB".to_string());
    let mut rig = Rig::new();
    rig.draw(&mut doc);
}

#[test]
fn csv_import() {
    let csv = "Name,City,\"Amount, net\",Name\r\n\"Smith, John\",Paris,12.50,x\r\nJones,\"Rome \"\"Italy\"\"\",7,\n=cmd,2024-01-15,(503) 555-1212,\n";
    let l = file::load_csv(csv).unwrap();
    let db = l.db;
    assert!(l.list_view);
    let names: Vec<&str> = db.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["Name", "City", "Amount, net", "Name2"]);
    assert_eq!(db.records.len(), 3);
    assert_eq!(db.cell_plain(0, 0), "Smith, John");
    assert_eq!(db.cell_plain(1, 1), "Rome \"Italy\"");
    assert!(matches!(db.value(0, 2), Value::Number(x) if x == 12.5));
    // things that look like formulas stay text
    assert_eq!(db.cell_plain(2, 0), "=cmd");
    assert_eq!(db.cell_plain(2, 1), "2024-01-15");
    assert_eq!(db.cell_plain(2, 2), "(503) 555-1212");
    // the default form: one named field per line
    assert_eq!(db.form.len(), 4);
    let rows: Vec<usize> = db.form.iter().map(|i| i.row()).collect();
    assert_eq!(rows, [1, 2, 3, 4]);
    assert!(db.form.iter().all(|i| matches!(i, FormItem::Field { show_name: true, .. })));
    assert!(db.form_lines(0)[1].contains("Name: Smith, John"));
    // semicolons and tabs work as separators too
    assert_eq!(file::load_csv("a;b\n1;2\n").unwrap().db.fields.len(), 2);
    assert_eq!(file::load_csv("a\tb\tc\n1\t2\t3\n").unwrap().db.fields.len(), 3);
    assert!(file::load_csv("").is_err());
}

fn sample(name: &str) -> Option<Vec<u8>> {
    std::fs::read(Path::new("/tmp/mswx/d1").join(name)).ok()
}

#[test]
fn wdb_address() {
    let data = match sample("ADDRESS.WDB") {
        Some(d) => d,
        None => return,
    };
    let db = wdb::load_wdb(&data).unwrap();
    let names: Vec<&str> = db.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["Title", "Last", "First", "Init", "Home", "Business", "Street", "City", "State", "Zip"]);
    assert_eq!(db.records.len(), 10);
    assert_eq!(db.cell_plain(0, 0), "Ms.");
    assert_eq!(db.cell_plain(0, 1), "Bonfort");
    assert_eq!(db.cell_plain(0, 4), "(503) 663-1155");
    assert_eq!(db.cell_plain(0, 5), "294-3000");
    assert_eq!(db.cell_plain(0, 9), "97030");
    assert!(matches!(db.value(0, 9), Value::Text(_)));
    assert_eq!(db.cell_plain(9, 9), "60078-1285");
    assert_eq!(db.cell_plain(8, 9), "01460");
    // list widths: 0x0008 records, default 10 where there is none
    assert_eq!(db.fields[0].width, 5);
    assert_eq!(db.fields[6].width, 28);
    assert_eq!(db.fields[2].width, 10);
    // the State column is centred (label prefix ^)
    assert_eq!(db.fields[8].align, Align::Center);
    // form: title label and fields
    assert!(db.form.iter().any(|i| matches!(i, FormItem::Label { row: 1, col: 22, text, .. } if text == "ADDRESS AND TELEPHONE RECORD")));
    assert_eq!(db.form.iter().filter(|i| i.field().is_some()).count(), 10);
    // every entry area of a named field starts in column 22, next to First at 22
    for (i, it) in db.form.iter().enumerate() {
        if let FormItem::Field { show_name: true, .. } = it {
            assert_eq!(db.entry_area(i).unwrap().1, 22);
        }
    }
    let zip = db.item_of_field(9).unwrap();
    assert_eq!(db.entry_area(zip).unwrap().2, 10);
    let lines = db.form_lines(0);
    assert_eq!(lines[1].trim(), "ADDRESS AND TELEPHONE RECORD");
    assert!(lines[6].contains("Last: Bonfort"), "{:?}", lines);
    assert!(lines[7].contains("First/Init: Sally        J."), "{:?}", lines);
    assert!(lines[11].contains("City/State: Gresham        , OR"), "{:?}", lines);
    // the report definition that follows the data is not mixed into the records
    assert_eq!(db.reports.len(), 1);
    let rep = &db.reports[0];
    assert_eq!(rep.name, "Names & Numbers");
    assert_eq!(rep.rows[0].kind, RowKind::IntrReport);
    assert_eq!(rep.rows[0].cell(0), "Address and Phone Directory");
    assert_eq!(rep.rows[2].kind, RowKind::Record);
    assert_eq!(rep.rows[2].cell(0), "=Last");
    assert_eq!(rep.rows[2].cell(6), "=Home");
    assert_eq!(rep.rows[6].kind, RowKind::SummReport);
    assert_eq!(rep.rows[6].cell(3), "=COUNT(Last)");
    let out = rep.generate(&db, 0);
    assert_eq!(out[0], "Address and Phone Directory");
    assert!(out.iter().any(|l| l.starts_with("Bonfort") && l.contains("(503) 663-1155")), "{:#?}", out);
    assert!(out.last().unwrap().contains("Names in Directory") && out.last().unwrap().trim_end().ends_with("10"), "{:#?}", out);
    assert!((db.setup.top - 1.0).abs() < 1e-9 && (db.setup.left - 0.5).abs() < 1e-9 && (db.setup.width - 8.5).abs() < 1e-9);
}

#[test]
fn wdb_inventory_checks_appointments() {
    if let Some(data) = sample("INVENTRY.WDB") {
        let db = wdb::load_wdb(&data).unwrap();
        assert_eq!(db.fields.len(), 9);
        assert_eq!(db.fields[4].name, "Purchase Value");
        assert_eq!(db.records.len(), 3);
        assert_eq!(db.cell_plain(0, 0), "Television");
        assert!(matches!(db.value(0, 4), Value::Number(x) if x == 469.25));
        assert_eq!(db.fields[4].format, Format::Comma(2));
        assert_eq!(db.cell_plain(0, 4), "469.25");
        // a date held as an integer serial, shown as a date
        assert!(matches!(db.fields[6].format, Format::DateTime(_)));
        assert!(matches!(db.value(0, 6), Value::Number(x) if x == 32656.0));
        assert_eq!(db.cell_plain(0, 6), "5/28/89");
        assert!(db.form.iter().any(|i| matches!(i, FormItem::Label { text, .. } if text == "| Paste photo here |")));
        assert!(db.reports.is_empty());
    }
    if let Some(data) = sample("CHECKS.WDB") {
        let db = wdb::load_wdb(&data).unwrap();
        let names: Vec<&str> = db.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["Number", "Date", "Description", "Check", "Deposit", "Balance", "Cleared", "Unclrd Check", "Unclrd Deposit"]);
        assert_eq!(db.records.len(), 31);
        assert_eq!(db.cell_plain(0, 2), "Starting Balance");
        // the template cell between 0x5410 and 0x5411 is not data
        assert_eq!(db.raw(0, 1), "");
        assert!(matches!(db.value(1, 0), Value::Number(x) if x == 323.0));
        assert_eq!(db.fields[3].format, Format::Currency(2));
        assert!(matches!(db.value(0, 5), Value::Number(x) if (x - 1599.44).abs() < 1e-6));
        assert_eq!(db.reports.len(), 1);
        let rep = &db.reports[0];
        assert_eq!(rep.name, "Summary");
        assert!(rep.rows.iter().any(|r| r.cell(1) == "=SUM(Check)"), "{:#?}", rep.rows);
        assert!(rep.rows.iter().any(|r| r.cell(1) == "=Balance+SUM(Unclrd Check)-SUM(Unclrd Deposit)"), "{:#?}", rep.rows);
        let out = rep.generate(&db, 0);
        assert!(out.iter().any(|l| l.starts_with("Checks Written:") && l.contains("2,772.11")), "{:#?}", out);
        // field formulas (0x540F): same-record ones become calculated fields ...
        assert_eq!(db.fields[7].formula.as_deref(), Some("=(~Cleared)*Check"));
        assert_eq!(db.fields[8].formula.as_deref(), Some("=(~Cleared)*Deposit"));
        // ... and the running balance (previous Balance - Check + Deposit) is worked out
        assert!(db.fields[5].formula.is_none());
        assert!(matches!(db.value(1, 5), Value::Number(x) if (x - 1032.63).abs() < 1e-6));
        assert!(matches!(db.value(30, 5), Value::Number(x) if (x - 5170.97).abs() < 1e-6), "{:?}", db.value(30, 5));
        // the same figures the original program left in the report cells
        assert!(out.iter().any(|l| l.starts_with("Uncleared Checks:") && l.contains("$100.90")), "{:#?}", out);
        assert!(out.iter().any(|l| l.starts_with("Ending Balance:") && l.contains("$5,170.97")), "{:#?}", out);
        assert!(out.iter().any(|l| l.starts_with("Calculated Statement:") && l.contains("$5,271.87")), "{:#?}", out);
        assert!(out.iter().any(|l| l.starts_with("Bank's Statement:") && l.trim_end().ends_with("$1,912.93")), "{:#?}", out);
    }
    if let Some(data) = sample("APPOINT.WDB") {
        let db = wdb::load_wdb(&data).unwrap();
        assert_eq!(db.fields.len(), 15);
        let names: Vec<&str> = db.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(&names[..4], ["Date", "6 AM", "7", "8"]);
        assert_eq!(names[14], "EVE");
        assert_eq!(db.records.len(), 1);
        assert!(db.cell_plain(0, 3).starts_with("Meet with John"));
        assert_eq!(db.fields[0].width, 16);
        // unprotected cells (format bit 7 clear) give unlocked fields
        assert!(db.fields[0].locked && !db.fields[3].locked);
        assert!(db.form.iter().any(|i| matches!(i, FormItem::Label { row: 1, col: 0, .. })));
        // entry areas line up although the stored names are padded with blanks
        let cols: Vec<usize> = (0..db.form.len()).filter(|&i| matches!(db.form[i], FormItem::Field { show_name: true, .. })).map(|i| db.entry_area(i).unwrap().1).collect();
        assert_eq!(cols.len(), 14);
        assert!(cols.iter().all(|&c| c == 7), "{:?}", cols);
    }
}

#[test]
fn wdb_damaged_input_never_panics() {
    assert!(wdb::load_wdb(&[]).is_err());
    assert!(wdb::load_wdb(&[0x0b, 0x00, 0xff, 0xff, 1, 2, 3]).is_err());
    // a field record that is too short, a cell with a wild position, items pointing nowhere
    let mut d: Vec<u8> = Vec::new();
    let mut rec = |t: u16, p: &[u8]| {
        d.extend_from_slice(&t.to_le_bytes());
        d.extend_from_slice(&(p.len() as u16).to_le_bytes());
        d.extend_from_slice(p);
    };
    rec(0x000B, b"Short\0");
    let mut name = b"Good\0junkjunkjunk".to_vec();
    name.truncate(16);
    name.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0xff, 0x0f]);
    rec(0x000B, &name);
    rec(0x000F, &[0xf1, 0xff, 0xff, 0xff, 0xff, b'\'', b'x', 0]);
    rec(0x000F, &[0xf1, 0, 0, 0, 0, b'\'', b'o', b'k']);
    rec(0x000E, &[0xf1, 0, 0, 1, 0, 1, 2]);
    rec(0x000D, &[0xf1, 0, 0]);
    rec(0x5409, &[0, 0, 1, 0, 2, 0, 0xff, 0xff, 0, 0, 0, 0, 1, 0, 1, 0, 1, 0, 0xff, 0x7f, 5, 0, 1, 0, 9, 9]);
    rec(0x540A, b"abc");
    rec(0x5417, b"R");
    rec(0x0010, &[0xf1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xf0, 0x7f, 0xff, 0xff, 1, 2]);
    rec(0x5419, &[0xff, 0xff, 8, 0]);
    let db = wdb::load_wdb(&d).unwrap();
    assert_eq!(db.fields.len(), 1);
    assert_eq!(db.fields[0].name, "Good");
    assert_eq!(db.cell_plain(0, 0), "ok");
    assert_eq!(db.form.len(), 1); // the default form
    // real files cut off or corrupted anywhere
    for name in ["ADDRESS.WDB", "INVENTRY.WDB", "CHECKS.WDB", "APPOINT.WDB"] {
        if let Some(data) = sample(name) {
            let mut n = 0usize;
            while n < data.len() {
                let _ = wdb::load_wdb(&data[..n]);
                n += 37;
            }
            let mut seed = 12345u32;
            for _ in 0..300 {
                let mut bad = data.clone();
                for _ in 0..8 {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let pos = (seed >> 8) as usize % bad.len();
                    bad[pos] = (seed >> 24) as u8;
                }
                if let Ok(db) = wdb::load_wdb(&bad) {
                    // whatever came out can be shown and printed
                    let _ = db.form_lines(0);
                    for r in &db.reports {
                        let _ = r.generate(&db, 54);
                    }
                }
            }
        }
    }
}

#[test]
fn load_detects_the_file_type() {
    let dir = std::env::temp_dir().join(format!("data-crate-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let native = dir.join("people.wdb");
    let mut doc = DataDoc::with_db(sample_db(), "PEOPLE.WDB".to_string());
    doc.dirty = true;
    doc.save(&native).unwrap();
    assert!(!doc.dirty());
    let back = DataDoc::load(&native).unwrap();
    assert_eq!(back.db.fields.len(), 4);
    assert_eq!(back.path(), Some(native.clone()));
    assert_eq!(back.kind(), common::DocKind::Data);
    let csv = dir.join("list.csv");
    std::fs::write(&csv, "A,B\n1,2\n").unwrap();
    let c = DataDoc::load(&csv).unwrap();
    assert_eq!(c.title(), "LIST.WDB");
    assert_eq!(c.path(), None);
    assert_eq!(c.view(), View::List);
    assert!(DataDoc::load(&dir.join("missing.wdb")).is_err());
    if Path::new("/tmp/mswx/d1/ADDRESS.WDB").exists() {
        let a = DataDoc::load(Path::new("/tmp/mswx/d1/ADDRESS.WDB")).unwrap();
        assert_eq!(a.title(), "ADDRESS.WDB");
        assert_eq!(a.path(), None);
        assert_eq!(a.view(), View::Form);
        assert!(a.status().starts_with("1 Title         10/10     FORM"), "{}", a.status());
    }
    let _ = std::fs::remove_file(&native);
    let _ = std::fs::remove_file(&csv);
    let _ = std::fs::remove_dir(&dir);
}

// ---------- reports ----------

#[test]
fn report_output() {
    let mut db = sample_db();
    db.fields[2].format = Format::Fixed(2);
    let mut rep = Report::default_for(&db, "Report1", "SALES");
    assert_eq!(rep.rows.iter().map(|r| r.kind.label()).collect::<Vec<_>>(), ["Intr Report", "Intr Report", "Intr Page", "Intr Page", "Record", "Summ Report"]);
    assert_eq!(rep.rows[4].cell(2), "=Amount");
    let last = rep.rows.len() - 1;
    rep.rows[last].set(0, "Total:");
    rep.rows[last].set(2, "=SUM(Amount)");
    rep.rows.push(ReportRow::new(RowKind::SummReport));
    rep.rows[last + 1].set(0, "Count/Avg/Max/Min:");
    rep.rows[last + 1].set(2, "=COUNT(Name)");
    rep.rows[last + 1].set(3, "=AVG(Amount)");
    rep.rows.push(ReportRow::new(RowKind::SummReport));
    rep.rows[last + 2].set(0, "=MAX(Amount)-MIN(Amount)");
    rep.rows[last + 2].set(1, "=STD(Amount)");
    rep.rows[last + 2].set(2, "=VAR(Amount)");
    let out = rep.generate(&db, 0);
    assert_eq!(out[0], "SALES");
    assert_eq!(out[1], "");
    assert_eq!(out[2], "Name      City      Amount    Date");
    assert_eq!(out[3], "");
    assert_eq!(out[4], "Smith     Paris        250.00   3/15/89");
    assert_eq!(out[8], "Clark                            6/1/91");
    assert_eq!(out[9], "Total:                1530.50");
    assert_eq!(out[10], "Count/Avg/Max/Min:          5    382.63");
    assert!(out[11].trim_start().starts_with("1195"), "{}", out[11]);
    assert_eq!(out.len(), 12);
    // hidden records are left out, and the order is the current order
    db.records[2].hidden = true;
    db.sort(&[(0, true)]);
    let out = rep.generate(&db, 0);
    assert!(out[4].starts_with("Brown"));
    assert_eq!(out[8], "Total:                 330.50");

    // group breaks on a sort field
    db.show_all();
    db.set_raw(3, 1, "Rome"); // jones -> Rome already; make another Rome
    db.sort(&[(1, true)]);
    let mut g = Report::new("Groups");
    let mut r = ReportRow::new(RowKind::IntrGroup("City".to_string()));
    r.set(0, "City:");
    r.set(1, "=City");
    g.rows.push(r);
    let mut r = ReportRow::new(RowKind::Record);
    r.set(1, "=Name");
    g.rows.push(r);
    let mut r = ReportRow::new(RowKind::SummGroup("City".to_string()));
    r.set(1, "=COUNT(Name)");
    g.rows.push(r);
    let mut r = ReportRow::new(RowKind::SummReport);
    r.set(0, "All:");
    r.set(1, "=COUNT(Name)");
    g.rows.push(r);
    let out = g.generate(&db, 0);
    let starts: Vec<&String> = out.iter().filter(|l| l.starts_with("City:")).collect();
    assert_eq!(starts.len(), 4, "{:#?}", out); // London, Paris, Rome, blank
    assert!(out.iter().any(|l| l.starts_with("City:     paris")), "{:#?}", out);
    assert_eq!(out.last().unwrap().trim_end(), "All:              5");
    // Intr Page rows come back at the top of every page
    let mut p = Report::new("Pages");
    let mut r = ReportRow::new(RowKind::IntrPage);
    r.set(0, "HEAD");
    p.rows.push(r);
    let mut r = ReportRow::new(RowKind::Record);
    r.set(0, "=Name");
    p.rows.push(r);
    let out = p.generate(&db, 4);
    assert_eq!(out.iter().filter(|l| *l == "HEAD").count(), 2, "{:#?}", out);
    assert_eq!(out[4], "HEAD");
}

// ---------- screen ----------

#[test]
fn ui_field_creation_and_entry_in_form_view() {
    let mut rig = Rig::new();
    let mut doc = DataDoc::new("DATA1.WDB".to_string());
    assert_eq!(doc.status(), "1               0/0       FORM Pg 1   X1.30\"  Y1.00\"");
    rig.key(&mut doc, Key::Down);
    rig.text(&mut doc, "Last Name:");
    assert!(doc.status().ends_with("EDIT"));
    rig.draw(&mut doc);
    assert!(rig.lines()[1].contains("Last Name:"), "entry bar shows what is typed");
    rig.script(&[Key::Enter]); // accept the width of 20
    rig.key(&mut doc, Key::Enter);
    assert_eq!(doc.db.fields.len(), 1);
    assert_eq!(doc.db.fields[0].name, "Last Name");
    assert!(matches!(doc.db.form[0], FormItem::Field { row: 1, col: 0, field: 0, width: 20, show_name: true }));
    assert!(doc.dirty());
    // the cursor went on to the next line; back on the field, typing enters data
    rig.key(&mut doc, Key::Up);
    rig.key(&mut doc, Key::Right);
    rig.text(&mut doc, "Smith");
    rig.key(&mut doc, Key::Enter);
    assert_eq!(doc.db.raw(0, 0), "Smith");
    assert!(doc.status().starts_with("1 Last Name     1/1       FORM"), "{}", doc.status());
    // a second field with another width, two lines down
    rig.key(&mut doc, Key::Down);
    rig.key(&mut doc, Key::Down);
    rig.key(&mut doc, Key::Home);
    rig.text(&mut doc, "Amount:");
    rig.script_text("8");
    rig.script(&[Key::Enter]);
    rig.key(&mut doc, Key::Enter);
    assert!(matches!(doc.db.form[1], FormItem::Field { row: 3, col: 0, field: 1, width: 8, .. }));
    rig.key(&mut doc, Key::Up);
    rig.key(&mut doc, Key::Right);
    rig.text(&mut doc, "12.5");
    rig.key(&mut doc, Key::Tab); // Tab confirms and moves on; past the last field = next record
    assert_eq!(doc.db.raw(0, 1), "12.5");
    assert!(doc.status().starts_with("2 Last Name     1/1       FORM"), "{}", doc.status());
    rig.text(&mut doc, "Jones");
    rig.key(&mut doc, Key::Down); // an arrow confirms too
    assert_eq!(doc.db.raw(1, 0), "Jones");
    assert_eq!(doc.db.records.len(), 2);
    // labels: plain text, and text with a colon forced to be a label by a leading quote
    rig.key(&mut doc, Key::Down);
    rig.key(&mut doc, Key::Down);
    rig.key(&mut doc, Key::Down);
    rig.text(&mut doc, "Customers");
    rig.key(&mut doc, Key::Enter);
    rig.key(&mut doc, Key::Down);
    rig.text(&mut doc, "\"Note:");
    rig.key(&mut doc, Key::Enter);
    assert_eq!(doc.db.fields.len(), 2);
    assert!(doc.db.form.iter().any(|i| matches!(i, FormItem::Label { text, .. } if text == "Customers")));
    assert!(doc.db.form.iter().any(|i| matches!(i, FormItem::Label { text, .. } if text == "Note:")));
    // duplicate names are refused with a message, and the typing can be cancelled
    rig.key(&mut doc, Key::Down);
    rig.text(&mut doc, "amount:");
    rig.script(&[Key::Enter]); // the alert
    rig.key(&mut doc, Key::Enter);
    assert!(doc.status().ends_with("EDIT"));
    rig.key(&mut doc, Key::Esc);
    assert_eq!(doc.db.fields.len(), 2);
    // record navigation
    rig.ctrl(&mut doc, Key::Home);
    assert!(doc.status().starts_with("1 "));
    rig.ctrl(&mut doc, Key::PgDn);
    assert!(doc.status().starts_with("2 "));
    rig.ctrl(&mut doc, Key::End);
    assert!(doc.status().starts_with("3 "));
    rig.ctrl(&mut doc, Key::PgUp);
    rig.ctrl(&mut doc, Key::PgUp);
    assert!(doc.status().starts_with("1 "));
    rig.draw(&mut doc);
    assert!(rig.shows("Last Name: Smith"));
    assert!(rig.shows("Amount:    12.5"));
    assert!(rig.shows("Customers"));
    assert!(rig.shows("DATA1.WDB"));
    // F2 edits the existing entry; Delete clears it
    doc.form_home();
    assert!(doc.status().starts_with("1 Last Name     2/2       FORM"), "{}", doc.status());
    rig.key(&mut doc, Key::F(2));
    rig.text(&mut doc, "son");
    rig.key(&mut doc, Key::Enter);
    assert_eq!(doc.db.raw(0, 0), "Smithson");
    rig.key(&mut doc, Key::Delete);
    assert_eq!(doc.db.raw(0, 0), "");
    // a calculated field: typed as a formula, cannot be typed over, can be replaced
    rig.key(&mut doc, Key::Tab);
    rig.text(&mut doc, "=Amount*2");
    rig.key(&mut doc, Key::Enter);
    assert_eq!(doc.db.fields[1].formula.as_deref(), Some("=Amount*2"));
    rig.text(&mut doc, "5");
    rig.script(&[Key::Enter]); // the alert
    rig.key(&mut doc, Key::Enter);
    rig.key(&mut doc, Key::Esc);
    assert!(doc.db.fields[1].formula.is_some());
    rig.key(&mut doc, Key::Delete);
    assert!(doc.db.fields[1].formula.is_none());
    // keys the tool has no use for are handed back
    assert!(!rig.key(&mut doc, Key::F(1)));
    assert!(!rig.press(&mut doc, KeyEvent { key: Key::Char('f'), ctrl: false, alt: true, shift: false }));
    assert!(!rig.key(&mut doc, Key::F(10)));
}

#[test]
fn ui_form_design_move_lines_and_protection() {
    let mut rig = Rig::new();
    let mut doc = DataDoc::with_db(sample_db(), "T.WDB".to_string());
    // the default form: fields on rows 1..4, colons lined up
    assert_eq!((doc.frow, doc.fcol), (1, 8));
    // move the first field two lines down and three columns right with F3
    rig.key(&mut doc, Key::F(3));
    assert!(doc.status().ends_with("MOVE"));
    assert!(!doc.message().is_empty());
    for _ in 0..5 {
        rig.key(&mut doc, Key::Down);
    }
    for _ in 0..3 {
        rig.key(&mut doc, Key::Right);
    }
    rig.key(&mut doc, Key::Enter);
    assert!(matches!(doc.db.form[0], FormItem::Field { row: 6, col: 5, .. }));
    assert!(!doc.status().contains("MOVE"));
    // Esc puts it back
    rig.key(&mut doc, Key::F(3));
    rig.key(&mut doc, Key::Up);
    rig.key(&mut doc, Key::Esc);
    assert!(matches!(doc.db.form[0], FormItem::Field { row: 6, col: 5, .. }));
    // insert a line above City (row 2): everything from there moves down
    doc.frow = 2;
    doc.fcol = 0;
    rig.cmd(&mut doc, CMD_INSERT_LINE);
    assert!(matches!(doc.db.form[1], FormItem::Field { row: 3, .. }));
    assert!(matches!(doc.db.form[0], FormItem::Field { row: 7, .. }));
    // the new blank line can be deleted again; a line with a field cannot
    rig.cmd(&mut doc, CMD_DELETE_LINE);
    assert!(matches!(doc.db.form[1], FormItem::Field { row: 2, .. }));
    rig.script(&[Key::Enter]);
    rig.cmd(&mut doc, CMD_DELETE_LINE);
    assert_eq!(doc.db.form.len(), 4);
    // show/hide the field name keeps the entry area in place
    doc.fcol = 8;
    let before = doc.db.entry_area(1).unwrap();
    rig.cmd(&mut doc, CMD_SHOW_FIELD_NAME);
    assert!(matches!(doc.db.form[1], FormItem::Field { show_name: false, .. }));
    assert_eq!(doc.db.entry_area(1).unwrap(), before);
    rig.cmd(&mut doc, CMD_SHOW_FIELD_NAME);
    assert_eq!(doc.db.entry_area(1).unwrap(), before);
    // field width
    rig.script_text("30");
    rig.script(&[Key::Enter]);
    rig.cmd(&mut doc, CMD_FIELD_WIDTH);
    assert!(matches!(doc.db.form[1], FormItem::Field { width: 30, .. }));
    // Protect Form refuses design changes with an alert
    rig.cmd(&mut doc, CMD_PROTECT_FORM);
    assert!(doc.db.protect_form);
    doc.frow = 20;
    doc.fcol = 0;
    rig.script(&[Key::Enter]);
    rig.key(&mut doc, Key::Char('x'));
    assert!(doc.editor.is_none());
    rig.script(&[Key::Enter]);
    rig.cmd(&mut doc, CMD_INSERT_LINE);
    doc.frow = 2;
    doc.fcol = 8;
    rig.script(&[Key::Enter]);
    rig.cmd(&mut doc, CMD_DELETE_FIELD);
    assert_eq!(doc.db.fields.len(), 4);
    // ... but data entry still works
    rig.text(&mut doc, "Madrid");
    rig.key(&mut doc, Key::Enter);
    assert_eq!(doc.db.raw(0, 1), "Madrid");
    // Protect Data refuses changes to locked fields
    rig.cmd(&mut doc, CMD_PROTECT_FORM);
    rig.cmd(&mut doc, CMD_PROTECT_DATA);
    rig.script(&[Key::Enter]);
    rig.key(&mut doc, Key::Char('x'));
    assert!(doc.editor.is_none());
    assert_eq!(doc.db.raw(0, 1), "Madrid");
    rig.cmd(&mut doc, CMD_PROTECT_DATA);
    // Delete Field asks first
    rig.script(&[Key::Enter]);
    rig.cmd(&mut doc, CMD_DELETE_FIELD);
    assert_eq!(doc.db.fields.len(), 3);
    assert_eq!(doc.db.fields[1].name, "Amount");
    assert_eq!(doc.db.form.len(), 3);
    // Delete on a label removes it
    doc.frow = 12;
    doc.fcol = 0;
    rig.text(&mut doc, "A label");
    rig.key(&mut doc, Key::Enter);
    assert_eq!(doc.db.form.len(), 4);
    rig.key(&mut doc, Key::Delete);
    assert_eq!(doc.db.form.len(), 3);
}

#[test]
fn ui_list_view() {
    let mut rig = Rig::new();
    let mut doc = DataDoc::with_db(sample_db(), "T.WDB".to_string());
    rig.key(&mut doc, Key::F(9));
    assert_eq!(doc.view(), View::List);
    assert_eq!(doc.status(), "1 Name          5/5       LIST");
    rig.draw(&mut doc);
    let lines = rig.lines();
    assert!(lines[3].contains("   Name      City     Amount     Date"), "{:#?}", &lines[..6]);
    assert!(lines[4].contains("1    Smith     Paris           250   3/15/89"), "{:#?}", &lines[..6]);
    // typing replaces an entry; arrows confirm
    rig.key(&mut doc, Key::Right);
    rig.key(&mut doc, Key::Down);
    rig.text(&mut doc, "Milan");
    assert!(doc.status().ends_with("EDIT"));
    rig.key(&mut doc, Key::Right);
    assert_eq!(doc.db.raw(1, 1), "Milan");
    assert_eq!(doc.status(), "2 Amount        5/5       LIST");
    // F2 edits, Esc cancels
    rig.key(&mut doc, Key::F(2));
    rig.text(&mut doc, "9");
    rig.key(&mut doc, Key::Esc);
    assert_eq!(doc.db.raw(1, 2), "75.5");
    // a new record below the last one
    rig.ctrl(&mut doc, Key::End);
    assert_eq!(doc.status(), "5 Date          5/5       LIST");
    rig.key(&mut doc, Key::Down);
    rig.key(&mut doc, Key::Home);
    rig.text(&mut doc, "Zed");
    rig.key(&mut doc, Key::Enter);
    assert_eq!(doc.db.records.len(), 6);
    assert_eq!(doc.db.raw(5, 0), "Zed");
    // extend with F8 and clear with Delete
    rig.ctrl(&mut doc, Key::Home);
    rig.key(&mut doc, Key::F(8));
    assert!(doc.status().ends_with("EXT"));
    rig.key(&mut doc, Key::Down);
    rig.key(&mut doc, Key::Right);
    rig.key(&mut doc, Key::Delete);
    rig.key(&mut doc, Key::Esc);
    assert!(!doc.status().contains("EXT"));
    assert_eq!(doc.db.raw(0, 0), "");
    assert_eq!(doc.db.raw(1, 1), "");
    assert_eq!(doc.db.raw(2, 0), "Adams");
    // copy with Ctrl+C / paste with Ctrl+V (tab-separated)
    rig.ctrl(&mut doc, Key::Home);
    rig.key(&mut doc, Key::Down);
    rig.key(&mut doc, Key::Down);
    rig.shift(&mut doc, Key::Right);
    rig.shift(&mut doc, Key::Down);
    rig.ctrl(&mut doc, Key::Char('c'));
    assert_eq!(rig.clip, "Adams\tparis\nBrown\tLondon\n");
    rig.ctrl(&mut doc, Key::Home);
    rig.ctrl(&mut doc, Key::Char('v'));
    assert_eq!(doc.db.raw(0, 0), "Adams");
    assert_eq!(doc.db.raw(1, 1), "London");
    // Move: select a record with Ctrl+F8, F3, go to the top, Enter
    rig.ctrl(&mut doc, Key::End);
    rig.ctrl(&mut doc, Key::F(8));
    rig.key(&mut doc, Key::F(3));
    assert!(doc.status().ends_with("MOVE"));
    assert_eq!(doc.message(), "Select new location and press ENTER or press ESC to cancel.");
    rig.ctrl(&mut doc, Key::Home);
    rig.key(&mut doc, Key::Enter);
    assert_eq!(doc.db.raw(0, 0), "Zed");
    assert_eq!(doc.db.raw(1, 0), "Adams");
    assert_eq!(doc.db.records.len(), 6);
    // Copy a block of cells with Shift+F3
    rig.key(&mut doc, Key::Down);
    rig.shift(&mut doc, Key::F(3));
    assert!(doc.status().ends_with("COPY"));
    rig.key(&mut doc, Key::Up);
    rig.key(&mut doc, Key::Enter);
    assert_eq!(doc.db.raw(0, 0), "Adams");
    // Shift+F8 selects the field; Column Width and Currency apply to it
    rig.key(&mut doc, Key::End);
    rig.key(&mut doc, Key::Left);
    rig.shift(&mut doc, Key::F(8));
    rig.script_text("14");
    rig.script(&[Key::Enter]);
    rig.cmd(&mut doc, CMD_COLUMN_WIDTH);
    assert_eq!(doc.db.fields[2].width, 14);
    rig.script(&[Key::Enter]); // 2 decimals
    rig.cmd(&mut doc, CMD_FMT_CURRENCY);
    assert_eq!(doc.db.fields[2].format, Format::Currency(2));
    rig.script_text("9");
    rig.script(&[Key::Enter, Key::Enter]); // 9 decimals: refused with an alert
    rig.cmd(&mut doc, CMD_FMT_FIXED);
    assert_eq!(doc.db.fields[2].format, Format::Currency(2));
    // Time/Date dialog: Month, year + Long
    rig.key(&mut doc, Key::Right);
    rig.script(&[Key::Down, Key::Tab, Key::Down, Key::Enter]);
    rig.cmd(&mut doc, CMD_FMT_TIME_DATE);
    assert_eq!(doc.db.fields[3].format, Format::DateTime(DateFmt::MYLong));
    // Style dialog: Center + Bold
    rig.script(&[Key::Char('c'), Key::Tab, Key::Char(' '), Key::Enter]);
    rig.cmd(&mut doc, CMD_STYLE);
    assert_eq!(doc.db.fields[3].align, Align::Center);
    assert!(doc.db.fields[3].style.bold);
    // Field Name in an empty column creates a field (and puts it on the form)
    rig.key(&mut doc, Key::Right);
    rig.script(&[Key::Enter]); // "there is no field here"
    rig.key(&mut doc, Key::Char('x'));
    assert!(doc.editor.is_none() || doc.db.fields.len() == 4);
    doc.editor = None;
    rig.script_text("Phone");
    rig.script(&[Key::Enter]);
    rig.cmd(&mut doc, CMD_FIELD_NAME);
    assert_eq!(doc.db.fields.len(), 5);
    assert_eq!(doc.db.fields[4].name, "Phone");
    assert!(doc.db.item_of_field(4).is_some());
    // Fill Down and Fill Series
    rig.ctrl(&mut doc, Key::Home);
    rig.key(&mut doc, Key::End);
    rig.text(&mut doc, "1");
    rig.key(&mut doc, Key::Enter);
    rig.shift(&mut doc, Key::Down);
    rig.shift(&mut doc, Key::Down);
    rig.cmd(&mut doc, CMD_FILL_DOWN);
    assert_eq!(doc.db.raw(2, 4), "1");
    rig.script(&[Key::Tab]);
    rig.script_text("5");
    rig.script(&[Key::Enter]);
    rig.cmd(&mut doc, CMD_FILL_SERIES);
    assert_eq!((doc.db.raw(0, 4), doc.db.raw(1, 4), doc.db.raw(2, 4)), ("1", "6", "11"));
    // Delete Record with a record selected needs no question
    rig.key(&mut doc, Key::Esc);
    rig.ctrl(&mut doc, Key::Home);
    rig.ctrl(&mut doc, Key::F(8));
    rig.cmd(&mut doc, CMD_DELETE);
    assert_eq!(doc.db.records.len(), 5);
    rig.ctrl(&mut doc, Key::F(8));
    rig.cmd(&mut doc, CMD_INSERT);
    assert_eq!(doc.db.records.len(), 6);
    assert!(doc.db.records[0].cells.iter().all(|c| c.is_empty()));
    rig.draw(&mut doc);
    assert!(rig.shows("Phone"));
}

#[test]
fn ui_query_sort_hide_search() {
    let mut rig = Rig::new();
    let mut doc = DataDoc::with_db(sample_db(), "T.WDB".to_string());
    rig.cmd(&mut doc, CMD_VIEW_QUERY);
    assert_eq!(doc.view(), View::Query);
    assert!(doc.status().ends_with("QUERY"));
    // typing off a field does nothing in Query view
    doc.frow = 30;
    rig.key(&mut doc, Key::Char('x'));
    assert!(doc.editor.is_none());
    doc.form_home();
    rig.key(&mut doc, Key::Tab);
    rig.text(&mut doc, "par");
    rig.key(&mut doc, Key::Enter);
    rig.draw(&mut doc);
    assert!(rig.shows("City: par"));
    assert!(!rig.shows("Smith"));
    rig.key(&mut doc, Key::Tab);
    rig.text(&mut doc, ">500");
    rig.key(&mut doc, Key::F(10)); // confirms the entry and applies the query
    assert_eq!(doc.view(), View::Form);
    assert_eq!(doc.db.criteria, vec!["".to_string(), "par".to_string(), ">500".to_string()]);
    assert!(doc.status().starts_with("3 Amount        1/5       FORM"), "{}", doc.status());
    // hidden records are skipped while paging
    rig.ctrl(&mut doc, Key::PgUp);
    assert!(doc.status().starts_with("3 "));
    rig.cmd(&mut doc, CMD_SWITCH_HIDDEN);
    assert!(doc.status().contains("4/5"));
    rig.cmd(&mut doc, CMD_SHOW_ALL);
    assert!(doc.status().contains("5/5"));
    // Hide Record in Form view
    rig.ctrl(&mut doc, Key::Home);
    rig.cmd(&mut doc, CMD_HIDE_RECORD);
    assert!(doc.status().starts_with("2 Amount        4/5       FORM"), "{}", doc.status());
    // the list shows only the others, numbered by record
    rig.cmd(&mut doc, CMD_VIEW_LIST);
    rig.draw(&mut doc);
    assert!(!rig.shows("Smith"));
    assert!(rig.lines()[4].contains("2    jones"));
    rig.cmd(&mut doc, CMD_SHOW_ALL);
    // Delete Query, then Apply Query shows everything
    rig.cmd(&mut doc, CMD_VIEW_QUERY);
    rig.cmd(&mut doc, CMD_DELETE_QUERY);
    rig.cmd(&mut doc, CMD_APPLY_QUERY);
    assert_eq!(doc.view(), View::List);
    assert!(doc.status().contains("5/5"));
    // Sort Records: type a field name, choose Descend
    rig.script_text("name");
    rig.script(&[Key::Tab, Key::Down, Key::Enter]);
    rig.cmd(&mut doc, CMD_SORT);
    assert_eq!(doc.db.raw(0, 0), "Smith");
    assert_eq!(doc.db.raw(4, 0), "Adams");
    assert_eq!(doc.db.sort_keys, vec![(0, false)]);
    // a wrong name is refused, then Esc leaves
    rig.script_text("nope");
    rig.script(&[Key::Enter, Key::Enter, Key::Esc]);
    rig.cmd(&mut doc, CMD_SORT);
    assert_eq!(doc.db.sort_keys, vec![(0, false)]);
    // Search: next match after the cursor, in the list and on the form
    rig.ctrl(&mut doc, Key::Home);
    rig.script_text("lon");
    rig.script(&[Key::Enter]);
    rig.cmd(&mut doc, CMD_SEARCH);
    assert_eq!(doc.status(), "4 City          5/5       LIST");
    rig.key(&mut doc, Key::F(9));
    assert!(doc.status().starts_with("4 City          5/5       FORM"), "{}", doc.status());
    rig.script_text("par");
    rig.script(&[Key::Enter]);
    rig.cmd(&mut doc, CMD_SEARCH);
    assert!(doc.status().starts_with("5 City          5/5       FORM"), "{}", doc.status());
    // Search, all records: the others are hidden
    rig.script(&[Key::Tab, Key::Down, Key::Enter]);
    rig.cmd(&mut doc, CMD_SEARCH);
    assert!(doc.status().contains("2/5"));
    // nothing found: an alert
    rig.script_text("zzz");
    rig.script(&[Key::Enter, Key::Enter]);
    rig.cmd(&mut doc, CMD_SEARCH);
    assert!(doc.status().contains("2/5"));
}

#[test]
fn ui_reports() {
    let mut rig = Rig::new();
    let mut doc = DataDoc::with_db(sample_db(), "SALES.WDB".to_string());
    rig.cmd(&mut doc, CMD_NEW_REPORT);
    assert_eq!(doc.view(), View::Report);
    assert_eq!(doc.db.reports.len(), 1);
    assert_eq!(doc.status(), "1 Report1       5/5       REPORT");
    rig.draw(&mut doc);
    let lines = rig.lines();
    assert!(lines.iter().any(|l| l.contains("Intr Report  SALES")), "{:#?}", lines);
    assert!(lines.iter().any(|l| l.contains("Record       =Name     =City     =Amount   =Date")), "{:#?}", lines);
    assert!(rig.shows("Summ Report"));
    // go to the summary row, third column, and insert a field summary through the dialog
    rig.ctrl(&mut doc, Key::Home);
    for _ in 0..5 {
        rig.key(&mut doc, Key::Down);
    }
    rig.key(&mut doc, Key::Right);
    rig.key(&mut doc, Key::Right);
    rig.script(&[Key::Down, Key::Down, Key::Enter]); // third field in the list: Amount, statistic SUM
    rig.cmd(&mut doc, CMD_REP_FIELD_SUMMARY);
    assert_eq!(doc.db.reports[0].rows[5].cell(2), "=SUM(Amount)");
    // type a label into the first cell
    rig.key(&mut doc, Key::Home);
    rig.text(&mut doc, "Total");
    rig.key(&mut doc, Key::Enter);
    assert_eq!(doc.db.reports[0].rows[5].cell(0), "Total");
    let body = doc.report_body();
    assert_eq!(body.last().unwrap(), "Total                  1530.5");
    // Insert Row: a second Record row
    rig.key(&mut doc, Key::Up);
    rig.script(&[Key::Enter, Key::Enter]); // Row; the type of the current row (Record) is preselected
    rig.cmd(&mut doc, CMD_INSERT);
    assert_eq!(doc.db.reports[0].rows.len(), 7);
    assert_eq!(doc.db.reports[0].rows[4].kind, RowKind::Record);
    assert!(doc.db.reports[0].rows[4].cells.is_empty());
    rig.script(&[Key::Enter]);
    rig.cmd(&mut doc, CMD_DELETE);
    assert_eq!(doc.db.reports[0].rows.len(), 6);
    // field name and field contents
    rig.script(&[Key::Down, Key::Enter]);
    rig.cmd(&mut doc, CMD_REP_FIELD_NAME);
    assert_eq!(doc.db.reports[0].rows[4].cell(0), "City");
    rig.script(&[Key::Enter]);
    rig.cmd(&mut doc, CMD_REP_FIELD_CONTENTS);
    assert_eq!(doc.db.reports[0].rows[4].cell(0), "=Name");
    rig.key(&mut doc, Key::Delete);
    assert_eq!(doc.db.reports[0].rows[4].cell(0), "");
    // a second report; the Reports dialog copies, renames and deletes
    rig.cmd(&mut doc, CMD_NEW_REPORT);
    assert_eq!(doc.db.reports.len(), 2);
    assert_eq!(doc.db.reports[1].name, "Report2");
    rig.ui.push_event(Event::Key(KeyEvent { key: Key::Char('c'), ctrl: false, alt: true, shift: false })); // Copy
    rig.ui.push_event(Event::Key(KeyEvent { key: Key::Char('n'), ctrl: false, alt: true, shift: false })); // Name box
    rig.script_text("Yearly");
    rig.ui.push_event(Event::Key(KeyEvent { key: Key::Char('r'), ctrl: false, alt: true, shift: false })); // Rename
    rig.script(&[Key::Esc]);
    rig.cmd(&mut doc, CMD_REPORTS);
    let names: Vec<&str> = doc.db.reports.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Report1", "Yearly", "Report3"]);
    rig.ui.push_event(Event::Key(KeyEvent { key: Key::Char('d'), ctrl: false, alt: true, shift: false })); // Delete
    rig.script(&[Key::Esc]);
    rig.cmd(&mut doc, CMD_REPORTS);
    assert_eq!(doc.db.reports.len(), 2);
    // the View menu lists the reports
    let menus = doc.menus();
    let view = menus.iter().find(|m| m.title == "~View").unwrap();
    assert!(view.items.iter().any(|i| i.label == "~1 Report1" && i.cmd == CMD_VIEW_REPORT));
    rig.cmd(&mut doc, CMD_VIEW_REPORT);
    assert_eq!(doc.cur_report, 0);
    // at most eight reports
    for _ in 0..10 {
        rig.script(&[Key::Enter]);
        rig.cmd(&mut doc, CMD_NEW_REPORT);
    }
    assert_eq!(doc.db.reports.len(), MAX_REPORTS);
    rig.cmd(&mut doc, CMD_VIEW_FORM);
    assert_eq!(doc.view(), View::Form);
}

#[test]
fn print_bodies() {
    let mut rig = Rig::new();
    let mut doc = DataDoc::with_db(sample_db(), "T.WDB".to_string());
    // form: one record per page
    let body = doc.form_body(true);
    assert_eq!(body.iter().filter(|l| *l == "\x0c").count(), 4);
    assert_eq!(body[1], "  Name: Smith");
    assert_eq!(body[3], "Amount:            250");
    doc.db.record_page_breaks = false;
    assert_eq!(doc.form_body(true).iter().filter(|l| *l == "\x0c").count(), 0);
    assert_eq!(doc.form_body(false).len(), 5);
    // a page break inside the form
    doc.frow = 3;
    rig.cmd(&mut doc, CMD_INSERT_BREAK);
    assert_eq!(doc.db.form_breaks, vec![3]);
    assert_eq!(doc.form_body(false)[3], "\x0c");
    rig.cmd(&mut doc, CMD_DELETE_BREAK);
    assert!(doc.db.form_breaks.is_empty());
    // list: headings, and fields that do not fit continue on a later page
    rig.cmd(&mut doc, CMD_VIEW_LIST);
    let body = doc.list_body();
    assert_eq!(body[0], "Name      City      Amount    Date");
    assert_eq!(body[1], "Smith     Paris           250   3/15/89");
    assert_eq!(body.len(), 6);
    doc.db.fields[0].width = 40;
    doc.db.fields[1].width = 30;
    let body = doc.list_body();
    assert_eq!(body.iter().filter(|l| *l == "\x0c").count(), 1);
    assert!(body[7].starts_with("City"));
    // a page break in front of a record
    doc.lrow = 2;
    rig.cmd(&mut doc, CMD_INSERT_BREAK);
    assert!(doc.db.records[2].page_break);
    assert_eq!(doc.list_body().iter().filter(|l| *l == "\x0c").count(), 3);
    // the preview runs on these lines (Esc leaves it)
    rig.script(&[Key::PgDn, Key::Esc]);
    rig.cmd(&mut doc, CMD_PREVIEW);
    // in Form view Print asks which records first; Esc backs out
    rig.cmd(&mut doc, CMD_VIEW_FORM);
    rig.script(&[Key::Esc]);
    rig.cmd(&mut doc, CMD_PRINT);
    rig.script(&[Key::Enter, Key::Esc]);
    rig.cmd(&mut doc, CMD_PREVIEW);
}

#[test]
fn menus_are_complete() {
    let mut doc = DataDoc::with_db(sample_db(), "T.WDB".to_string());
    let mut rig = Rig::new();
    for v in [View::Form, View::List, View::Query] {
        rig.cmd(&mut doc, match v {
            View::Form => CMD_VIEW_FORM,
            View::List => CMD_VIEW_LIST,
            _ => CMD_VIEW_QUERY,
        });
        let menus = doc.menus();
        let titles: Vec<&str> = menus.iter().map(|m| m.title.as_str()).collect();
        assert_eq!(titles, ["~Edit", "~Print", "~Select", "Forma~t", "~Options", "~View"]);
        for m in &menus {
            let mut hot = Vec::new();
            for i in m.items.iter().filter(|i| !i.sep) {
                assert!(i.cmd >= common::CMD_DOC_BASE || i.cmd < 20, "{}", i.label);
                assert!(!i.hint.is_empty(), "{} has no hint", i.label);
                let h = tui::hot_char(&i.label);
                assert!(h.is_some(), "{} has no hot letter", i.label);
                assert!(!hot.contains(&h), "{}: hot letter used twice in {}", i.label, m.title);
                hot.push(h);
            }
        }
        let options = &menus[4];
        assert_eq!(options.items[0].cmd, common::CMD_SETTINGS);
        assert!(options.items[4].sep);
        assert!(options.items.iter().any(|i| i.cmd == CMD_PROTECT_FORM));
    }
}

#[test]
fn draws_at_any_size_and_stays_quick_with_a_full_database() {
    let mut db = Database::new();
    for f in 0..30 {
        db.add_field(&format!("Field{}", f)).unwrap();
    }
    db.set_formula(29, Some("=Field0+Field1*2".to_string()));
    for r in 0..MAX_RECORDS {
        let mut cells = Vec::with_capacity(29);
        for f in 0..29 {
            cells.push(if f % 3 == 0 { format!("{}", r * 31 + f) } else { format!("text {} {}", r, f) });
        }
        db.records.push(Record { cells, hidden: false, page_break: false });
    }
    db.make_default_form();
    db.reports.push(Report::default_for(&db, "Report1", "BIG"));
    let mut doc = DataDoc::with_db(db, "BIG.WDB".to_string());
    let start = std::time::Instant::now();
    for (w, h) in [(80, 24), (132, 50), (200, 60), (80, 25)] {
        let mut rig = Rig::new();
        rig.ui.screen.resize(w, h);
        for cmd in [CMD_VIEW_FORM, CMD_VIEW_LIST, CMD_VIEW_QUERY, CMD_VIEW_REPORT] {
            rig.cmd(&mut doc, cmd);
            rig.draw(&mut doc);
            for k in [Key::PgDn, Key::Right, Key::Down, Key::End, Key::PgUp, Key::Home] {
                rig.key(&mut doc, k);
                rig.draw(&mut doc);
            }
        }
        // tiny areas are ignored rather than drawn wrongly
        doc.draw(&mut rig.ui, Rect::new(0, 0, 5, 3), true);
        doc.draw(&mut rig.ui, Rect::new(0, 0, 12, 6), true);
    }
    rig_list_walk(&mut doc);
    assert!(start.elapsed().as_secs() < 20, "too slow: {:?}", start.elapsed());
    // the calculated field is right at the far end
    assert!(matches!(doc.db.value(4095, 29), Value::Number(x) if x == (4095.0 * 31.0)));
}

fn rig_list_walk(doc: &mut DataDoc) {
    let mut rig = Rig::new();
    rig.cmd(doc, CMD_VIEW_LIST);
    rig.ctrl(doc, Key::Home);
    rig.draw(doc);
    for _ in 0..200 {
        rig.key(doc, Key::PgDn);
        rig.draw(doc);
    }
    assert_eq!(doc.status(), format!("{} Field0     4096/4096 LIST", 200 * 17 + 1));
    rig.ctrl(doc, Key::End);
    rig.draw(doc);
    assert!(rig.shows("4096"));
    assert!(rig.shows("Field29"));
    // the list cannot grow past the limit
    rig.key(doc, Key::Down);
    assert!(doc.status().starts_with("4096 "));
}

#[test]
fn mouse_in_list_and_form() {
    use tui::{MouseEvent, MouseKind};
    let mut rig = Rig::new();
    let mut doc = DataDoc::with_db(sample_db(), "T.WDB".to_string());
    let area = Rect::new(0, 1, 80, 22);
    let click = |doc: &mut DataDoc, rig: &mut Rig, x: i32, y: i32, kind: MouseKind| {
        let mut ctx = Ctx { settings: &mut rig.settings, clipboard: &mut rig.clip };
        doc.on_mouse(&mut rig.ui, MouseEvent { x, y, kind, double: false }, area, &mut ctx);
    };
    // form: the area's first row is the entry bar, then the frame; inside starts at (1, 3)
    click(&mut doc, &mut rig, 3 + 8, 3 + 2, MouseKind::Down);
    assert!(doc.status().starts_with("1 City          5/5       FORM"), "{}", doc.status());
    click(&mut doc, &mut rig, 10, 10, MouseKind::ScrollDown);
    assert_eq!(doc.ftop, 3);
    click(&mut doc, &mut rig, 10, 10, MouseKind::ScrollUp);
    rig.key(&mut doc, Key::F(9));
    // list: header row at y=3, first record at y=4; columns start at x=1+5
    click(&mut doc, &mut rig, 6 + 12, 4 + 2, MouseKind::Down);
    assert_eq!(doc.status(), "3 City          5/5       LIST");
    click(&mut doc, &mut rig, 6 + 25, 4 + 3, MouseKind::Drag);
    click(&mut doc, &mut rig, 6 + 25, 4 + 3, MouseKind::Up);
    let s = doc.sel();
    assert_eq!((s.r0, s.c0, s.r1, s.c1), (2, 1, 3, 2));
    // row header selects the record, column header the field
    click(&mut doc, &mut rig, 2, 4, MouseKind::Down);
    assert!(doc.sel().rows);
    click(&mut doc, &mut rig, 6 + 2, 3, MouseKind::Down);
    assert!(doc.sel().cols && !doc.sel().rows);
    click(&mut doc, &mut rig, 10, 10, MouseKind::ScrollDown);
    assert_eq!(doc.ltop, 3);
    rig.draw(&mut doc);
}
