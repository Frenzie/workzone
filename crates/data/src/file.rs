//! The native text format and CSV import.

use crate::cx::*;
use crate::model::*;
use crate::report::{Report, ReportRow, RowKind, REPORT_COLS, REPORT_ROWS};
use common::print::PageSetup;

pub const MAGIC: &str = "WORKSHOP-DATA";

pub struct Loaded {
    pub db: Database,
    /// Open in List view instead of Form view.
    pub list_view: bool,
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}

fn unesc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some(o) => out.push(o),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn save_native(db: &Database, list_view: bool) -> String {
    let mut s = String::new();
    s.push_str(&format!("{} 1\n", MAGIC));
    s.push_str(&format!("PAGE {}\n", db.setup.to_line()));
    s.push_str(&format!(
        "OPT {} {} {} {}\n",
        db.protect_data as u8,
        db.protect_form as u8,
        db.record_page_breaks as u8,
        if list_view { "list" } else { "form" }
    ));
    for f in &db.fields {
        s.push_str(&format!(
            "FIELD {}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            f.width,
            fmt_code(f.format),
            align_code(f.align),
            style_bits(f.style),
            f.locked as u8,
            esc(&f.name),
            esc(f.formula.as_deref().unwrap_or(""))
        ));
    }
    for it in &db.form {
        match it {
            FormItem::Label { row, col, text, style } => {
                s.push_str(&format!("LABEL {} {} {}\t{}\n", row, col, style_bits(*style), esc(text)));
            }
            FormItem::Field { row, col, field, width, show_name } => {
                s.push_str(&format!("FITEM {} {} {} {} {}\n", row, col, field, width, *show_name as u8));
            }
        }
    }
    if !db.sort_keys.is_empty() {
        s.push_str("SORT");
        for (f, asc) in &db.sort_keys {
            s.push_str(&format!(" {} {}", f, if *asc { 'a' } else { 'd' }));
        }
        s.push('\n');
    }
    for (i, c) in db.criteria.iter().enumerate() {
        if !c.is_empty() {
            s.push_str(&format!("QUERY {}\t{}\n", i, esc(c)));
        }
    }
    for b in &db.form_breaks {
        s.push_str(&format!("FBREAK {}\n", b));
    }
    for r in &db.reports {
        s.push_str(&format!("REPORT {}\n", esc(&r.name)));
        s.push_str("RWIDTHS");
        for w in &r.widths {
            s.push_str(&format!(" {}", w));
        }
        s.push('\n');
        for row in &r.rows {
            s.push_str(&format!("RROW {}", esc(&row.kind.code())));
            let n = row.cells.iter().rposition(|c| !c.is_empty()).map_or(0, |p| p + 1);
            for c in &row.cells[..n] {
                s.push('\t');
                s.push_str(&esc(c));
            }
            s.push('\n');
        }
        s.push_str("ENDREPORT\n");
    }
    for r in &db.records {
        s.push_str("REC ");
        if r.hidden {
            s.push('H');
        }
        if r.page_break {
            s.push('B');
        }
        if !r.hidden && !r.page_break {
            s.push('-');
        }
        let n = r.cells.iter().rposition(|c| !c.is_empty()).map_or(0, |p| p + 1);
        for c in &r.cells[..n.min(db.fields.len())] {
            s.push('\t');
            s.push_str(&esc(c));
        }
        s.push('\n');
    }
    s
}

fn num(s: Option<&str>) -> usize {
    s.and_then(|x| x.trim().parse::<usize>().ok()).unwrap_or(0)
}

/// Reads the native format. Unknown lines are skipped and bad numbers are
/// clamped, so a damaged file still loads as far as possible.
pub fn load_native(text: &str) -> Result<Loaded, String> {
    let mut lines = text.lines();
    match lines.next() {
        Some(l) if l.trim_start_matches('\u{feff}').starts_with(MAGIC) => {}
        _ => return Err("Not a database file.".to_string()),
    }
    let mut db = Database::new();
    let mut list_view = false;
    let mut report: Option<Report> = None;
    for line in lines {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let (key, rest) = match line.find(|c| c == ' ' || c == '\t') {
            Some(p) => (&line[..p], &line[p + 1..]),
            None => (line, ""),
        };
        match key {
            "PAGE" => db.setup = PageSetup::from_line(rest),
            "OPT" => {
                let mut p = rest.split_whitespace();
                db.protect_data = p.next() == Some("1");
                db.protect_form = p.next() == Some("1");
                db.record_page_breaks = p.next() != Some("0");
                list_view = p.next() == Some("list");
            }
            "FIELD" => {
                if db.fields.len() >= MAX_FIELDS {
                    continue;
                }
                let p: Vec<&str> = rest.split('\t').collect();
                let raw_name = unesc(p.get(5).copied().unwrap_or(""));
                let name = match db.validate_name(&raw_name, None) {
                    Ok(n) => n,
                    Err(_) => db.unique_name(&raw_name),
                };
                let mut f = Field::new(&name);
                f.width = num(p.first().copied()).clamp(1, MAX_WIDTH);
                f.format = fmt_from_code(p.get(1).copied().unwrap_or("G"));
                f.align = align_from_code(p.get(2).copied().unwrap_or("G"));
                f.style = style_from_bits(num(p.get(3).copied()) as u8);
                f.locked = p.get(4).map_or(true, |x| x.trim() != "0");
                let fm = unesc(p.get(6).copied().unwrap_or(""));
                f.formula = if fm.trim().is_empty() { None } else { Some(fm) };
                db.fields.push(f);
            }
            "LABEL" => {
                let (head, text) = rest.split_once('\t').unwrap_or((rest, ""));
                let mut p = head.split_whitespace();
                let row = num(p.next()).min(FORM_ROWS - 1);
                let col = num(p.next()).min(FORM_COLS - 1);
                let style = style_from_bits(num(p.next()) as u8);
                let text = unesc(text);
                if !text.is_empty() {
                    db.form.push(FormItem::Label { row, col, text, style });
                }
            }
            "FITEM" => {
                let mut p = rest.split_whitespace();
                let row = num(p.next()).min(FORM_ROWS - 1);
                let col = num(p.next()).min(FORM_COLS - 1);
                let field = num(p.next());
                let width = num(p.next()).clamp(1, MAX_WIDTH);
                let show_name = p.next() != Some("0");
                db.form.push(FormItem::Field { row, col, field, width, show_name });
            }
            "SORT" => {
                let p: Vec<&str> = rest.split_whitespace().collect();
                for pair in p.chunks(2).take(3) {
                    if let (Some(f), Some(d)) = (pair.first().and_then(|x| x.parse::<usize>().ok()), pair.get(1)) {
                        db.sort_keys.push((f, *d != "d"));
                    }
                }
            }
            "QUERY" => {
                let (f, c) = rest.split_once('\t').unwrap_or((rest, ""));
                let f = num(Some(f));
                if f < MAX_FIELDS {
                    if db.criteria.len() <= f {
                        db.criteria.resize(f + 1, String::new());
                    }
                    db.criteria[f] = unesc(c);
                }
            }
            "FBREAK" => {
                let r = num(Some(rest));
                if r < FORM_ROWS && !db.form_breaks.contains(&r) {
                    db.form_breaks.push(r);
                }
            }
            "REPORT" => {
                if let Some(r) = report.take() {
                    db.reports.push(r);
                }
                report = Some(Report::new(&unesc(rest)));
            }
            "RWIDTHS" => {
                if let Some(r) = report.as_mut() {
                    r.widths = rest.split_whitespace().take(REPORT_COLS).map(|w| w.parse::<usize>().unwrap_or(DEFAULT_WIDTH).clamp(1, MAX_WIDTH)).collect();
                }
            }
            "RROW" => {
                if let Some(r) = report.as_mut() {
                    if r.rows.len() < REPORT_ROWS {
                        let mut p = rest.split('\t');
                        let mut row = ReportRow::new(RowKind::from_code(&unesc(p.next().unwrap_or("R"))));
                        row.cells = p.take(REPORT_COLS).map(unesc).collect();
                        r.rows.push(row);
                    }
                }
            }
            "ENDREPORT" => {
                if let Some(r) = report.take() {
                    db.reports.push(r);
                }
            }
            "REC" => {
                if db.records.len() >= MAX_RECORDS {
                    continue;
                }
                let mut p = rest.split('\t');
                let flags = p.next().unwrap_or("");
                let cells: Vec<String> = p.take(MAX_FIELDS).map(unesc).collect();
                db.records.push(Record { cells, hidden: flags.contains('H'), page_break: flags.contains('B') });
            }
            _ => {}
        }
    }
    if let Some(r) = report.take() {
        db.reports.push(r);
    }
    db.reports.truncate(MAX_REPORTS);
    // drop references to fields that are not there
    let n = db.fields.len();
    db.form.retain(|it| it.field().map_or(true, |f| f < n));
    db.sort_keys.retain(|k| k.0 < n);
    db.criteria.truncate(n);
    for r in &mut db.records {
        r.cells.truncate(n);
    }
    Ok(Loaded { db, list_view })
}

/// Split delimited text into rows of cells (quotes may hold separators and line breaks).
pub fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let text = text.trim_start_matches('\u{feff}');
    let first = text.lines().next().unwrap_or("");
    let count = |c: char| first.chars().filter(|x| *x == c).count();
    let sep = if count('\t') > count(',') && count('\t') >= count(';') {
        '\t'
    } else if count(';') > count(',') {
        ';'
    } else {
        ','
    };
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut in_q = false;
    let mut was_q = false;
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        if in_q {
            if c == '"' {
                if it.peek() == Some(&'"') {
                    cell.push('"');
                    it.next();
                } else {
                    in_q = false;
                }
            } else {
                cell.push(c);
            }
            continue;
        }
        if c == '"' && cell.is_empty() && !was_q {
            in_q = true;
            was_q = true;
        } else if c == sep {
            row.push(std::mem::take(&mut cell));
            was_q = false;
        } else if c == '\n' {
            row.push(std::mem::take(&mut cell));
            was_q = false;
            rows.push(std::mem::take(&mut row));
        } else if c != '\r' {
            cell.push(c);
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows.retain(|r| r.iter().any(|c| !c.is_empty()));
    rows
}

pub fn load_csv(text: &str) -> Result<Loaded, String> {
    let rows = parse_csv(text);
    let mut db = Database::new();
    let head = match rows.first() {
        Some(h) => h,
        None => return Err("The file is empty.".to_string()),
    };
    let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(0).min(MAX_FIELDS);
    for i in 0..ncols {
        let raw = head.get(i).map(|s| s.as_str()).unwrap_or("");
        let name = db.unique_name(if raw.trim().is_empty() { "" } else { raw });
        db.fields.push(Field::new(&name));
    }
    for r in rows.iter().skip(1).take(MAX_RECORDS) {
        let mut cells: Vec<String> = r.iter().take(ncols).map(|c| text_entry(c.trim())).collect();
        while cells.last().map_or(false, |c| c.is_empty()) {
            cells.pop();
        }
        db.records.push(Record { cells, hidden: false, page_break: false });
    }
    for (i, f) in db.fields.iter_mut().enumerate() {
        let longest = db.records.iter().take(200).map(|r| r.cells.get(i).map_or(0, |c| c.chars().count())).max().unwrap_or(0);
        f.width = (longest.max(f.name.chars().count()) + 1).clamp(6, 30);
    }
    db.make_default_form();
    Ok(Loaded { db, list_view: true })
}
