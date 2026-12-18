//! Report definitions and turning them into lines of text.
//!
//! A definition is a small grid. Every row has a type that says when it is
//! printed; cells hold text, `=Field` (the field's contents) or a summary
//! such as `=SUM(Field)`.

use crate::cx::*;
use crate::model::{place, Database, DEFAULT_WIDTH};

pub const REPORT_COLS: usize = 40;
pub const REPORT_ROWS: usize = 60;

#[derive(Clone, PartialEq, Debug)]
pub enum RowKind {
    IntrReport,
    IntrPage,
    /// Printed whenever the named field changes from one record to the next.
    IntrGroup(String),
    Record,
    SummGroup(String),
    SummReport,
}

impl RowKind {
    pub fn label(&self) -> String {
        match self {
            RowKind::IntrReport => "Intr Report".to_string(),
            RowKind::IntrPage => "Intr Page".to_string(),
            RowKind::IntrGroup(f) => format!("Intr {}", f),
            RowKind::Record => "Record".to_string(),
            RowKind::SummGroup(f) => format!("Summ {}", f),
            RowKind::SummReport => "Summ Report".to_string(),
        }
    }
    /// Position in the fixed top-to-bottom order of row types.
    pub fn rank(&self) -> u8 {
        match self {
            RowKind::IntrReport => 0,
            RowKind::IntrPage => 1,
            RowKind::IntrGroup(_) => 2,
            RowKind::Record => 3,
            RowKind::SummGroup(_) => 4,
            RowKind::SummReport => 5,
        }
    }
    pub fn code(&self) -> String {
        match self {
            RowKind::IntrReport => "IR".to_string(),
            RowKind::IntrPage => "IP".to_string(),
            RowKind::IntrGroup(f) => format!("IG:{}", f),
            RowKind::Record => "R".to_string(),
            RowKind::SummGroup(f) => format!("SG:{}", f),
            RowKind::SummReport => "SR".to_string(),
        }
    }
    pub fn from_code(s: &str) -> RowKind {
        if let Some(f) = s.strip_prefix("IG:") {
            return RowKind::IntrGroup(f.to_string());
        }
        if let Some(f) = s.strip_prefix("SG:") {
            return RowKind::SummGroup(f.to_string());
        }
        match s {
            "IR" => RowKind::IntrReport,
            "IP" => RowKind::IntrPage,
            "SR" => RowKind::SummReport,
            _ => RowKind::Record,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ReportRow {
    pub kind: RowKind,
    pub cells: Vec<String>,
}

impl ReportRow {
    pub fn new(kind: RowKind) -> ReportRow {
        ReportRow { kind, cells: Vec::new() }
    }
    pub fn cell(&self, c: usize) -> &str {
        self.cells.get(c).map(|s| s.as_str()).unwrap_or("")
    }
    pub fn set(&mut self, c: usize, text: &str) {
        if c >= REPORT_COLS {
            return;
        }
        if self.cells.len() <= c {
            if text.is_empty() {
                return;
            }
            self.cells.resize(c + 1, String::new());
        }
        self.cells[c] = text.to_string();
    }
}

#[derive(Clone, Debug)]
pub struct Report {
    pub name: String,
    pub rows: Vec<ReportRow>,
    /// Column widths; columns past the end use the default width.
    pub widths: Vec<usize>,
}

pub const STATS: [&str; 7] = ["SUM", "AVG", "COUNT", "MAX", "MIN", "STD", "VAR"];

/// A summary statistic over the given records of one field.
pub fn stat(db: &Database, name: &str, field: usize, scope: &[usize]) -> Value {
    let mut nums = Vec::new();
    let mut filled = 0usize;
    for &r in scope {
        let v = db.value(r, field);
        if !is_blank(&v) {
            filled += 1;
        }
        if let Value::Number(x) = v {
            nums.push(x);
        }
    }
    let n = nums.len() as f64;
    let sum: f64 = nums.iter().sum();
    match name {
        "COUNT" => Value::Number(filled as f64),
        "SUM" => Value::Number(sum),
        _ if nums.is_empty() => Value::Err,
        "AVG" => Value::Number(sum / n),
        "MAX" => Value::Number(nums.iter().cloned().fold(f64::MIN, f64::max)),
        "MIN" => Value::Number(nums.iter().cloned().fold(f64::MAX, f64::min)),
        "STD" | "VAR" => {
            let mean = sum / n;
            let var = nums.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / n;
            Value::Number(if name == "VAR" { var } else { var.sqrt() })
        }
        _ => Value::Err,
    }
}

/// Finds `STAT(Field)` calls in a formula body. Returns (start, end, stat, field).
fn find_stat(db: &Database, body: &[char], from: usize) -> Option<(usize, usize, &'static str, usize)> {
    let mut i = from;
    let mut in_str = false;
    while i < body.len() {
        if body[i] == '"' {
            in_str = !in_str;
        }
        let boundary = i == 0 || !(body[i - 1].is_alphanumeric() || body[i - 1] == '_');
        if !in_str && boundary && body[i].is_alphabetic() {
            for s in STATS {
                let n = s.len();
                if i + n < body.len() && body[i..i + n].iter().collect::<String>().eq_ignore_ascii_case(s) {
                    let mut k = i + n;
                    while k < body.len() && body[k] == ' ' {
                        k += 1;
                    }
                    if k < body.len() && body[k] == '(' {
                        if let Some(close) = (k + 1..body.len()).find(|&j| body[j] == ')') {
                            let arg: String = body[k + 1..close].iter().collect();
                            if let Some(f) = db.field_index(&arg) {
                                return Some((i, close + 1, s, f));
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// What a report cell prints: the text and whether it is right-aligned.
pub fn eval_cell(db: &Database, text: &str, rec: Option<usize>, scope: &[usize], width: usize) -> (String, Align) {
    let t = text.trim_end();
    let body = match t.strip_prefix('=') {
        Some(b) => b.trim(),
        None => {
            // a plain number lines up with the figures; anything else is text
            if let Entry::Number(x, hint) = calc::parse_entry(t) {
                let w = width.saturating_sub(1).max(1);
                return (calc::format_value(&Value::Number(x), hint.unwrap_or(Format::General), w), Align::Right);
            }
            let shown = t.strip_prefix('"').unwrap_or(t);
            return (shown.to_string(), Align::Left);
        }
    };
    // =Field
    if let Some(f) = db.field_index(body) {
        return match rec {
            Some(r) => db.cell_text(r, f, width),
            None => (String::new(), Align::Left),
        };
    }
    let chars: Vec<char> = body.chars().collect();
    // =STAT(Field) on its own keeps the field's number format
    if let Some((s, e, name, f)) = find_stat(db, &chars, 0) {
        if s == 0 && e == chars.len() {
            let v = stat(db, name, f, scope);
            let fmt = if name == "COUNT" { Format::General } else { db.cell_format(f, first_hint(db, f, scope)) };
            return (calc::format_value(&v, fmt, width.saturating_sub(1).max(1)), Align::Right);
        }
    }
    // anything else: replace the summaries by their values and calculate
    let mut expr: Vec<char> = chars;
    let mut from = 0;
    while let Some((s, e, name, f)) = find_stat(db, &expr, from) {
        let rep = match stat(db, name, f, scope) {
            Value::Number(x) => format!("({})", num_text(x)),
            _ => "(0/0)".to_string(),
        };
        let rep: Vec<char> = rep.chars().collect();
        from = s + rep.len();
        expr.splice(s..e, rep);
    }
    let expr: String = expr.into_iter().collect();
    let v = match rec {
        Some(r) => db.eval_for_record(&expr, r),
        None => db.eval_for_record(&expr, usize::MAX),
    };
    // a calculation is shown the way the first field it mentions is shown
    let fmt = db.first_field_in(body).map(|f| db.fields[f].format).unwrap_or(Format::General);
    match v {
        Value::Text(s) => (s, Align::Left),
        v => (calc::format_value(&v, fmt, width.saturating_sub(1).max(1)), Align::Right),
    }
}

fn first_hint(db: &Database, field: usize, scope: &[usize]) -> Option<Format> {
    scope.iter().take(50).find_map(|&r| db.values(r).get(field).and_then(|cv| cv.hint).filter(|h| matches!(h, Format::DateTime(_))))
}

impl Report {
    pub fn new(name: &str) -> Report {
        Report { name: name.to_string(), rows: Vec::new(), widths: Vec::new() }
    }

    pub fn width(&self, c: usize) -> usize {
        self.widths.get(c).copied().unwrap_or(DEFAULT_WIDTH).clamp(1, 79)
    }

    pub fn set_width(&mut self, c: usize, w: usize) {
        if c >= REPORT_COLS {
            return;
        }
        if self.widths.len() <= c {
            self.widths.resize(c + 1, DEFAULT_WIDTH);
        }
        self.widths[c] = w.clamp(1, 79);
    }

    pub fn cols_used(&self) -> usize {
        self.rows.iter().map(|r| r.cells.iter().rposition(|c| !c.is_empty()).map_or(0, |p| p + 1)).max().unwrap_or(0)
    }

    /// The standard report: a title, a line of field names, one line per
    /// record with every field, and a summary row to fill in.
    pub fn default_for(db: &Database, name: &str, title: &str) -> Report {
        let mut rep = Report::new(name);
        let n = db.fields.len().min(REPORT_COLS);
        let mut t = ReportRow::new(RowKind::IntrReport);
        t.set(0, title);
        rep.rows.push(t);
        rep.rows.push(ReportRow::new(RowKind::IntrReport));
        let mut head = ReportRow::new(RowKind::IntrPage);
        let mut rec = ReportRow::new(RowKind::Record);
        for (i, f) in db.fields.iter().take(n).enumerate() {
            head.set(i, &f.name);
            rec.set(i, &format!("={}", f.name));
            rep.set_width(i, f.width.max(f.name.chars().count() + 1));
        }
        rep.rows.push(head);
        rep.rows.push(ReportRow::new(RowKind::IntrPage));
        rep.rows.push(rec);
        rep.rows.push(ReportRow::new(RowKind::SummReport));
        rep
    }

    /// Where a new row of this type belongs: before `at` if that row has the
    /// same type, otherwise after the last row that may come before it.
    pub fn insert_pos(&self, kind: &RowKind, at: usize) -> usize {
        if let Some(r) = self.rows.get(at) {
            if r.kind == *kind {
                return at;
            }
        }
        let rank = kind.rank();
        self.rows.iter().rposition(|r| r.kind.rank() <= rank).map_or(0, |p| p + 1)
    }

    fn render(&self, db: &Database, row: &ReportRow, rec: Option<usize>, scope: &[usize]) -> String {
        let mut line: Vec<char> = Vec::new();
        let mut x = 0usize;
        let last = row.cells.iter().rposition(|c| !c.is_empty());
        let last = match last {
            Some(l) => l,
            None => return String::new(),
        };
        for c in 0..=last {
            let w = self.width(c);
            let text = row.cell(c);
            if !text.is_empty() {
                let (s, align) = eval_cell(db, text, rec, scope, w);
                // text may run on over the empty cells that follow
                let mut room = w;
                if align == Align::Left {
                    let mut k = c + 1;
                    while k <= last && row.cell(k).is_empty() {
                        room += self.width(k);
                        k += 1;
                    }
                    if k > last {
                        room = room.max(s.chars().count());
                    }
                }
                let shown = if align == Align::Left { s.chars().take(room).collect::<String>() } else { place(&s, w, align) };
                if line.len() < x {
                    line.resize(x, ' ');
                }
                for (i, ch) in shown.chars().enumerate() {
                    if x + i < line.len() {
                        line[x + i] = ch;
                    } else {
                        line.push(ch);
                    }
                }
            }
            x += w;
        }
        line.into_iter().collect::<String>().trim_end().to_string()
    }

    /// Print the report for the shown records in their current order.
    /// `page_rows` is the number of lines on a page (0 = no paging), used to
    /// repeat the Intr Page rows at the top of every page.
    pub fn generate(&self, db: &Database, page_rows: usize) -> Vec<String> {
        let recs = db.shown();
        let first = recs.first().copied();
        let mut out: Vec<String> = Vec::new();
        let heads = self.rows.iter().filter(|r| r.kind == RowKind::IntrPage).count();
        let page_rows = if page_rows > heads { page_rows } else { 0 };

        // group levels: fields named in Intr/Summ group rows, sort fields first
        let mut levels: Vec<usize> = Vec::new();
        for r in &self.rows {
            if let RowKind::IntrGroup(n) | RowKind::SummGroup(n) = &r.kind {
                if let Some(f) = db.field_index(n) {
                    if !levels.contains(&f) {
                        levels.push(f);
                    }
                }
            }
        }
        levels.sort_by_key(|f| db.sort_keys.iter().position(|k| k.0 == *f).unwrap_or(usize::MAX));

        let page_head = |out: &mut Vec<String>, rec: Option<usize>| {
            for r in self.rows.iter().filter(|r| r.kind == RowKind::IntrPage) {
                out.push(self.render(db, r, rec, &recs));
            }
        };
        let push = |out: &mut Vec<String>, line: String, rec: Option<usize>| {
            if page_rows > 0 && !out.is_empty() && out.len() % page_rows == 0 {
                page_head(out, rec);
            }
            out.push(line);
        };
        let is_group = |kind: &RowKind, intro: bool, field: usize| match kind {
            RowKind::IntrGroup(n) if intro => db.field_index(n) == Some(field),
            RowKind::SummGroup(n) if !intro => db.field_index(n) == Some(field),
            _ => false,
        };

        for r in self.rows.iter().filter(|r| r.kind == RowKind::IntrReport) {
            out.push(self.render(db, r, first, &recs));
        }
        page_head(&mut out, first);

        let mut starts: Vec<usize> = vec![0; levels.len()];
        for (i, &rec) in recs.iter().enumerate() {
            // which group level changes here?
            let mut brk: Option<usize> = None;
            if !levels.is_empty() {
                if i == 0 {
                    brk = Some(0);
                } else {
                    let prev = recs[i - 1];
                    brk = levels.iter().position(|&f| db.cell_plain(prev, f).to_lowercase() != db.cell_plain(rec, f).to_lowercase());
                }
            }
            if let Some(l) = brk {
                if i > 0 {
                    for lv in (l..levels.len()).rev() {
                        let scope = &recs[starts[lv]..i];
                        for r in self.rows.iter().filter(|r| is_group(&r.kind, false, levels[lv])) {
                            push(&mut out, self.render(db, r, Some(recs[i - 1]), scope), Some(rec));
                        }
                    }
                }
                for lv in l..levels.len() {
                    starts[lv] = i;
                    for r in self.rows.iter().filter(|r| is_group(&r.kind, true, levels[lv])) {
                        push(&mut out, self.render(db, r, Some(rec), &recs), Some(rec));
                    }
                }
            }
            for r in self.rows.iter().filter(|r| r.kind == RowKind::Record) {
                push(&mut out, self.render(db, r, Some(rec), &recs), Some(rec));
            }
        }
        let last = recs.last().copied();
        if !recs.is_empty() {
            for lv in (0..levels.len()).rev() {
                let scope = &recs[starts[lv]..];
                for r in self.rows.iter().filter(|r| is_group(&r.kind, false, levels[lv])) {
                    push(&mut out, self.render(db, r, last, scope), last);
                }
            }
        }
        for r in self.rows.iter().filter(|r| r.kind == RowKind::SummReport) {
            push(&mut out, self.render(db, r, last, &recs), last);
        }
        out
    }
}
