//! The database itself: fields, records, the form layout, cached values,
//! sorting and hiding. No screen code lives here.

use crate::cx::*;
use crate::report::Report;
use common::print::PageSetup;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

pub const MAX_FIELDS: usize = 256;
pub const MAX_RECORDS: usize = 4096;
pub const FORM_ROWS: usize = 256;
pub const FORM_COLS: usize = 128;
pub const MAX_NAME: usize = 15;
pub const MAX_REPORTS: usize = 8;
pub const DEFAULT_WIDTH: usize = 10;
pub const MAX_WIDTH: usize = 79;

#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    /// Column width in List view.
    pub width: usize,
    pub format: Format,
    pub align: Align,
    pub style: Style,
    /// A calculated field: the same formula for every record.
    pub formula: Option<String>,
    pub locked: bool,
}

impl Field {
    pub fn new(name: &str) -> Field {
        Field {
            name: name.to_string(),
            width: DEFAULT_WIDTH,
            format: Format::General,
            align: Align::General,
            style: Style::default(),
            formula: None,
            locked: true,
        }
    }
}

#[derive(Clone, Debug)]
pub enum FormItem {
    Label { row: usize, col: usize, text: String, style: Style },
    Field { row: usize, col: usize, field: usize, width: usize, show_name: bool },
}

impl FormItem {
    pub fn row(&self) -> usize {
        match self {
            FormItem::Label { row, .. } | FormItem::Field { row, .. } => *row,
        }
    }
    pub fn col(&self) -> usize {
        match self {
            FormItem::Label { col, .. } | FormItem::Field { col, .. } => *col,
        }
    }
    pub fn set_pos(&mut self, r: usize, c: usize) {
        match self {
            FormItem::Label { row, col, .. } | FormItem::Field { row, col, .. } => {
                *row = r.min(FORM_ROWS - 1);
                *col = c.min(FORM_COLS - 1);
            }
        }
    }
    pub fn field(&self) -> Option<usize> {
        match self {
            FormItem::Field { field, .. } => Some(*field),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Record {
    /// One raw entry per field, as typed. May be shorter than the field list.
    pub cells: Vec<String>,
    pub hidden: bool,
    /// Start a new page before this record when the list is printed.
    pub page_break: bool,
}

/// A computed cell: its value plus the format implied by how it was typed.
#[derive(Clone, Debug)]
pub struct CV {
    pub value: Value,
    pub hint: Option<Format>,
}

impl CV {
    fn empty() -> CV {
        CV { value: Value::Empty, hint: None }
    }
}

pub struct Database {
    pub fields: Vec<Field>,
    pub records: Vec<Record>,
    pub form: Vec<FormItem>,
    /// The last sort: (field, ascending).
    pub sort_keys: Vec<(usize, bool)>,
    /// Query criteria, one per field (empty = none).
    pub criteria: Vec<String>,
    pub reports: Vec<Report>,
    pub setup: PageSetup,
    /// Form rows that start a new page when records are printed.
    pub form_breaks: Vec<usize>,
    pub protect_data: bool,
    pub protect_form: bool,
    /// Print each record on its own page in Form view.
    pub record_page_breaks: bool,
    cache: RefCell<Vec<Option<Rc<Vec<CV>>>>>,
    alias_cache: RefCell<HashMap<String, String>>,
}

impl Default for Database {
    fn default() -> Self {
        Database::new()
    }
}

enum St {
    Todo,
    Busy,
    Done(CV),
}

/// Evaluates the fields of one record on demand, so calculated fields can
/// refer to each other; a field that depends on itself gives ERR.
struct RecEval<'a> {
    db: &'a Database,
    cells: &'a [String],
    st: RefCell<Vec<St>>,
}

impl<'a> RecEval<'a> {
    fn get(&self, f: usize) -> CV {
        {
            let st = self.st.borrow();
            match st.get(f) {
                Some(St::Done(cv)) => return cv.clone(),
                Some(St::Busy) => return CV { value: Value::Err, hint: None },
                None => return CV::empty(),
                Some(St::Todo) => {}
            }
        }
        let fld = &self.db.fields[f];
        let raw = self.cells.get(f).map(|s| s.as_str()).unwrap_or("");
        let cv = if let Some(fm) = &fld.formula {
            self.st.borrow_mut()[f] = St::Busy;
            CV { value: self.db.eval_text(fm, self), hint: None }
        } else if raw.trim_start().starts_with('=') {
            self.st.borrow_mut()[f] = St::Busy;
            CV { value: self.db.eval_text(raw.trim(), self), hint: None }
        } else {
            match calc::parse_entry(raw) {
                Entry::Empty => CV::empty(),
                Entry::Number(n, h) => CV { value: Value::Number(n), hint: h },
                Entry::Text(s) => CV { value: Value::Text(s), hint: None },
                Entry::Formula(s) => {
                    self.st.borrow_mut()[f] = St::Busy;
                    CV { value: self.db.eval_text(&s, self), hint: None }
                }
            }
        };
        self.st.borrow_mut()[f] = St::Done(cv.clone());
        cv
    }
}

impl<'a> NameResolver for RecEval<'a> {
    fn lookup(&self, name: &str) -> Option<Value> {
        self.db.resolve_name(name).map(|f| self.get(f).value)
    }
}

struct ValNames<'a> {
    db: &'a Database,
    vals: Rc<Vec<CV>>,
}

impl<'a> NameResolver for ValNames<'a> {
    fn lookup(&self, name: &str) -> Option<Value> {
        let f = self.db.resolve_name(name)?;
        Some(self.vals.get(f).map(|cv| cv.value.clone()).unwrap_or(Value::Empty))
    }
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn alias_of(i: usize) -> String {
    let a = (b'A' + ((i / 26) % 26) as u8) as char;
    let b = (b'A' + (i % 26) as u8) as char;
    format!("ZQF{}{}", a, b)
}

/// Fit text into exactly `width` characters. Right-aligned text keeps one
/// blank on the right, like values in a spreadsheet column.
pub fn place(s: &str, width: usize, align: Align) -> String {
    let n = s.chars().count();
    if width == 0 {
        return String::new();
    }
    match align {
        Align::Right if n < width => {
            let mut out = " ".repeat(width - 1 - n);
            out.push_str(s);
            out.push(' ');
            out
        }
        Align::Center if n < width => {
            let left = (width - n) / 2;
            let mut out = " ".repeat(left);
            out.push_str(s);
            out.push_str(&" ".repeat(width - n - left));
            out
        }
        _ => {
            let mut out: String = s.chars().take(width).collect();
            if n < width {
                out.push_str(&" ".repeat(width - n));
            }
            out
        }
    }
}

impl Database {
    pub fn new() -> Database {
        Database {
            fields: Vec::new(),
            records: Vec::new(),
            form: Vec::new(),
            sort_keys: Vec::new(),
            criteria: Vec::new(),
            reports: Vec::new(),
            setup: PageSetup::default(),
            form_breaks: Vec::new(),
            protect_data: false,
            protect_form: false,
            record_page_breaks: true,
            cache: RefCell::new(Vec::new()),
            alias_cache: RefCell::new(HashMap::new()),
        }
    }

    // ---------- names ----------

    pub fn field_index(&self, name: &str) -> Option<usize> {
        let n = name.trim().to_lowercase();
        self.fields.iter().position(|f| f.name.to_lowercase() == n)
    }

    /// Resolve an identifier coming back from the formula engine.
    fn resolve_name(&self, name: &str) -> Option<usize> {
        let up = name.to_ascii_uppercase();
        if let Some(rest) = up.strip_prefix("ZQF") {
            let b = rest.as_bytes();
            if b.len() == 2 && b[0].is_ascii_uppercase() && b[1].is_ascii_uppercase() {
                let i = (b[0] - b'A') as usize * 26 + (b[1] - b'A') as usize;
                if i < self.fields.len() {
                    return Some(i);
                }
            }
        }
        self.field_index(name)
    }

    /// Rewrite a formula so every field name (which may contain spaces or
    /// digits) becomes a plain identifier the formula engine accepts.
    pub fn aliased(&self, formula: &str) -> String {
        if let Some(s) = self.alias_cache.borrow().get(formula) {
            return s.clone();
        }
        let mut names: Vec<(Vec<char>, usize)> = self
            .fields
            .iter()
            .enumerate()
            .filter(|(_, f)| !f.name.is_empty() && f.name.trim().parse::<f64>().is_err())
            .map(|(i, f)| (f.name.to_lowercase().chars().collect(), i))
            .collect();
        names.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
        let src: Vec<char> = formula.chars().collect();
        let low: Vec<char> = formula.to_lowercase().chars().collect();
        let same_len = low.len() == src.len();
        let mut out = String::with_capacity(formula.len() + 8);
        let mut i = 0;
        let mut in_str = false;
        while i < src.len() {
            let c = src[i];
            if c == '"' {
                in_str = !in_str;
                out.push(c);
                i += 1;
                continue;
            }
            if in_str || !same_len {
                out.push(c);
                i += 1;
                continue;
            }
            let boundary = i == 0 || !is_ident_char(src[i - 1]);
            let mut hit = None;
            if boundary && (c.is_alphanumeric() || c == '_') {
                for (nm, idx) in &names {
                    let end = i + nm.len();
                    if end <= low.len() && low[i..end] == nm[..] {
                        if end < src.len() && is_ident_char(src[end]) {
                            continue;
                        }
                        // NAME( is a function call, not a field.
                        let mut k = end;
                        while k < src.len() && src[k] == ' ' {
                            k += 1;
                        }
                        if k < src.len() && src[k] == '(' {
                            continue;
                        }
                        hit = Some((end, *idx));
                        break;
                    }
                }
            }
            match hit {
                Some((end, idx)) => {
                    out.push_str(&alias_of(idx));
                    i = end;
                }
                None => {
                    // copy a whole identifier or number so we never match inside one
                    if is_ident_char(c) {
                        while i < src.len() && is_ident_char(src[i]) {
                            out.push(src[i]);
                            i += 1;
                        }
                    } else {
                        out.push(c);
                        i += 1;
                    }
                }
            }
        }
        self.alias_cache.borrow_mut().insert(formula.to_string(), out.clone());
        out
    }

    /// The first field a formula mentions.
    pub fn first_field_in(&self, formula: &str) -> Option<usize> {
        let a = self.aliased(formula);
        let mut rest = a.as_str();
        while let Some(p) = rest.find("ZQF") {
            let tail = &rest[p..];
            if let Some(name) = tail.get(..5) {
                if name.as_bytes()[3..].iter().all(|b| b.is_ascii_uppercase()) {
                    if let Some(f) = self.resolve_name(name) {
                        return Some(f);
                    }
                }
            }
            rest = &tail[3..];
        }
        None
    }

    fn eval_text(&self, formula: &str, names: &dyn NameResolver) -> Value {
        calc::eval_with_names(&self.aliased(formula), names)
    }

    /// Evaluate a formula written with field names against one record.
    pub fn eval_for_record(&self, formula: &str, rec: usize) -> Value {
        let names = ValNames { db: self, vals: self.values(rec) };
        self.eval_text(formula, &names)
    }

    /// Check a proposed field name. Returns the cleaned-up name.
    pub fn validate_name(&self, name: &str, except: Option<usize>) -> Result<String, String> {
        let n = name.trim().trim_end_matches(':').trim().to_string();
        if n.is_empty() || n.contains(':') || n.starts_with('"') || n.starts_with('=') {
            return Err("Field name not valid.".to_string());
        }
        if n.chars().count() > MAX_NAME {
            return Err(format!("Field name too long ({} characters at most).", MAX_NAME));
        }
        let low = n.to_lowercase();
        if self.fields.iter().enumerate().any(|(i, f)| Some(i) != except && f.name.to_lowercase() == low) {
            return Err("Field name already exists.".to_string());
        }
        Ok(n)
    }

    /// Turn any text into an acceptable, unique field name (for imports).
    pub fn unique_name(&self, raw: &str) -> String {
        let cleaned: String = raw.chars().filter(|c| *c != ':' && !c.is_control()).collect();
        let mut base: String = cleaned.trim().trim_start_matches(|c| c == '"' || c == '=').chars().take(MAX_NAME).collect();
        base = base.trim().to_string();
        if base.is_empty() {
            base = format!("Field{}", self.fields.len() + 1);
        }
        if self.field_index(&base).is_none() {
            return base;
        }
        for n in 2..10000 {
            let suffix = n.to_string();
            let keep = MAX_NAME.saturating_sub(suffix.len());
            let cand = format!("{}{}", base.chars().take(keep).collect::<String>(), suffix);
            if self.field_index(&cand).is_none() {
                return cand;
            }
        }
        base
    }

    // ---------- fields ----------

    pub fn add_field(&mut self, name: &str) -> Result<usize, String> {
        self.insert_field(self.fields.len(), name)
    }

    pub fn insert_field(&mut self, at: usize, name: &str) -> Result<usize, String> {
        if self.fields.len() >= MAX_FIELDS {
            return Err(format!("A database can have {} fields at most.", MAX_FIELDS));
        }
        let name = self.validate_name(name, None)?;
        let at = at.min(self.fields.len());
        self.fields.insert(at, Field::new(&name));
        for r in &mut self.records {
            if r.cells.len() > at {
                r.cells.insert(at, String::new());
            }
        }
        if self.criteria.len() > at {
            self.criteria.insert(at, String::new());
        }
        for it in &mut self.form {
            if let FormItem::Field { field, .. } = it {
                if *field >= at {
                    *field += 1;
                }
            }
        }
        for k in &mut self.sort_keys {
            if k.0 >= at {
                k.0 += 1;
            }
        }
        self.invalidate_all();
        Ok(at)
    }

    pub fn delete_field(&mut self, idx: usize) {
        if idx >= self.fields.len() {
            return;
        }
        self.fields.remove(idx);
        for r in &mut self.records {
            if r.cells.len() > idx {
                r.cells.remove(idx);
            }
        }
        if self.criteria.len() > idx {
            self.criteria.remove(idx);
        }
        self.form.retain(|it| it.field() != Some(idx));
        for it in &mut self.form {
            if let FormItem::Field { field, .. } = it {
                if *field > idx {
                    *field -= 1;
                }
            }
        }
        self.sort_keys.retain(|k| k.0 != idx);
        for k in &mut self.sort_keys {
            if k.0 > idx {
                k.0 -= 1;
            }
        }
        self.invalidate_all();
    }

    /// Reorder the fields: `order[new] = old`. `order` must be a permutation.
    pub fn permute_fields(&mut self, order: &[usize]) {
        let n = self.fields.len();
        if order.len() != n {
            return;
        }
        let mut seen = vec![false; n];
        for &o in order {
            if o >= n || seen[o] {
                return;
            }
            seen[o] = true;
        }
        let mut new_of_old = vec![0usize; n];
        for (new, &old) in order.iter().enumerate() {
            new_of_old[old] = new;
        }
        let old_fields = std::mem::take(&mut self.fields);
        self.fields = order.iter().map(|&o| old_fields[o].clone()).collect();
        for r in &mut self.records {
            if r.cells.iter().all(|c| c.is_empty()) {
                continue;
            }
            r.cells.resize(n, String::new());
            let old = std::mem::take(&mut r.cells);
            r.cells = order.iter().map(|&o| old[o].clone()).collect();
        }
        if !self.criteria.is_empty() {
            self.criteria.resize(n, String::new());
            let old = std::mem::take(&mut self.criteria);
            self.criteria = order.iter().map(|&o| old[o].clone()).collect();
        }
        for it in &mut self.form {
            if let FormItem::Field { field, .. } = it {
                if *field < n {
                    *field = new_of_old[*field];
                }
            }
        }
        for k in &mut self.sort_keys {
            if k.0 < n {
                k.0 = new_of_old[k.0];
            }
        }
        self.invalidate_all();
    }

    pub fn set_formula(&mut self, field: usize, formula: Option<String>) {
        if field >= self.fields.len() {
            return;
        }
        if formula.is_some() {
            for r in &mut self.records {
                if let Some(c) = r.cells.get_mut(field) {
                    c.clear();
                }
            }
        }
        self.fields[field].formula = formula;
        self.invalidate_all();
    }

    // ---------- records ----------

    pub fn raw(&self, rec: usize, field: usize) -> &str {
        self.records.get(rec).and_then(|r| r.cells.get(field)).map(|s| s.as_str()).unwrap_or("")
    }

    /// Store a raw entry. Records are created up to `rec` when needed.
    /// Returns false when the record limit is reached.
    pub fn set_raw(&mut self, rec: usize, field: usize, text: &str) -> bool {
        if field >= self.fields.len() || rec >= MAX_RECORDS {
            return false;
        }
        if rec >= self.records.len() {
            if text.is_empty() {
                return true;
            }
            while self.records.len() <= rec {
                self.records.push(Record::default());
            }
        }
        let r = &mut self.records[rec];
        if r.cells.len() <= field {
            if text.is_empty() {
                return true;
            }
            r.cells.resize(field + 1, String::new());
        }
        r.cells[field] = text.to_string();
        self.invalidate(rec);
        true
    }

    pub fn insert_record(&mut self, at: usize) -> bool {
        if self.records.len() >= MAX_RECORDS {
            return false;
        }
        let at = at.min(self.records.len());
        self.records.insert(at, Record::default());
        self.invalidate_all();
        true
    }

    pub fn delete_record(&mut self, idx: usize) {
        if idx < self.records.len() {
            self.records.remove(idx);
            self.invalidate_all();
        }
    }

    pub fn shown_count(&self) -> usize {
        self.records.iter().filter(|r| !r.hidden).count()
    }

    pub fn shown(&self) -> Vec<usize> {
        (0..self.records.len()).filter(|&i| !self.records[i].hidden).collect()
    }

    pub fn show_all(&mut self) {
        for r in &mut self.records {
            r.hidden = false;
        }
    }

    pub fn switch_hidden(&mut self) {
        for r in &mut self.records {
            r.hidden = !r.hidden;
        }
    }

    pub fn has_criteria(&self) -> bool {
        self.criteria.iter().any(|c| !c.trim().is_empty())
    }

    /// Hide every record that does not match the query criteria.
    pub fn apply_query(&mut self) {
        let flags: Vec<bool> = (0..self.records.len()).map(|i| !crate::query::record_matches(self, i)).collect();
        for (r, h) in self.records.iter_mut().zip(flags) {
            r.hidden = h;
        }
    }

    // ---------- values ----------

    pub fn invalidate(&self, rec: usize) {
        if let Some(slot) = self.cache.borrow_mut().get_mut(rec) {
            *slot = None;
        }
    }

    pub fn invalidate_all(&self) {
        self.cache.borrow_mut().clear();
        self.alias_cache.borrow_mut().clear();
    }

    /// The computed values of one record (cached until the record changes).
    pub fn values(&self, rec: usize) -> Rc<Vec<CV>> {
        let n = self.fields.len();
        let record = match self.records.get(rec) {
            Some(r) => r,
            None => return Rc::new(vec![CV::empty(); n]),
        };
        {
            let cache = self.cache.borrow();
            if let Some(Some(v)) = cache.get(rec) {
                if v.len() == n {
                    return v.clone();
                }
            }
        }
        let ev = RecEval { db: self, cells: &record.cells, st: RefCell::new((0..n).map(|_| St::Todo).collect()) };
        let vals: Vec<CV> = (0..n).map(|f| ev.get(f)).collect();
        let rc = Rc::new(vals);
        let mut cache = self.cache.borrow_mut();
        if cache.len() < self.records.len() {
            cache.resize(self.records.len(), None);
        }
        if rec < cache.len() {
            cache[rec] = Some(rc.clone());
        }
        rc
    }

    pub fn value(&self, rec: usize, field: usize) -> Value {
        self.values(rec).get(field).map(|cv| cv.value.clone()).unwrap_or(Value::Empty)
    }

    /// The format a cell is shown in: the field's own, or the one implied by
    /// the way the entry was typed (a date, a time) when the field is General.
    pub fn cell_format(&self, field: usize, hint: Option<Format>) -> Format {
        let f = self.fields.get(field).map(|f| f.format).unwrap_or(Format::General);
        match (f, hint) {
            (Format::General, Some(h)) => h,
            _ => f,
        }
    }

    /// Display text of a cell (unpadded) and how it should be aligned.
    pub fn cell_text(&self, rec: usize, field: usize, width: usize) -> (String, Align) {
        let vals = self.values(rec);
        let cv = match vals.get(field) {
            Some(cv) => cv,
            None => return (String::new(), Align::Left),
        };
        let fld = &self.fields[field];
        let is_text = matches!(cv.value, Value::Text(_) | Value::Empty);
        let w = if is_text { width } else { width.saturating_sub(1).max(1) };
        let s = calc::format_value(&cv.value, self.cell_format(field, cv.hint), w);
        let align = match fld.align {
            Align::General => {
                if is_text {
                    Align::Left
                } else {
                    Align::Right
                }
            }
            a => a,
        };
        (s, align)
    }

    /// Display text of a cell, exactly `width` characters wide.
    pub fn cell_padded(&self, rec: usize, field: usize, width: usize) -> String {
        let (s, a) = self.cell_text(rec, field, width);
        place(&s, width, a)
    }

    /// Display text without any width limit (searching, grouping, export).
    pub fn cell_plain(&self, rec: usize, field: usize) -> String {
        self.cell_text(rec, field, 40).0
    }

    // ---------- sorting ----------

    /// Sort the records by up to three fields. Numbers come before text,
    /// blanks always last; text compares without regard to case.
    pub fn sort(&mut self, keys: &[(usize, bool)]) {
        let keys: Vec<(usize, bool)> = keys.iter().copied().filter(|k| k.0 < self.fields.len()).take(3).collect();
        if keys.is_empty() {
            return;
        }
        let n = self.records.len();
        let kv: Vec<Vec<Value>> = (0..n)
            .map(|r| {
                let vals = self.values(r);
                keys.iter().map(|k| vals.get(k.0).map(|cv| cv.value.clone()).unwrap_or(Value::Empty)).collect()
            })
            .collect();
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by(|&a, &b| {
            for (i, k) in keys.iter().enumerate() {
                let o = cmp_values(&kv[a][i], &kv[b][i], k.1);
                if o != Ordering::Equal {
                    return o;
                }
            }
            Ordering::Equal
        });
        let mut old: Vec<Option<Record>> = std::mem::take(&mut self.records).into_iter().map(Some).collect();
        self.records = order.iter().filter_map(|&i| old[i].take()).collect();
        self.sort_keys = keys;
        self.invalidate_all();
    }

    // ---------- form ----------

    /// For a field item: (row, column of the entry area, entry width, field).
    pub fn entry_area(&self, item: usize) -> Option<(usize, usize, usize, usize)> {
        match self.form.get(item)? {
            FormItem::Field { row, col, field, width, show_name } => {
                let off = if *show_name { self.fields.get(*field).map(|f| f.name.chars().count() + 2).unwrap_or(0) } else { 0 };
                Some((*row, col + off, (*width).max(1), *field))
            }
            _ => None,
        }
    }

    /// (row, first column, total length) of an item as drawn.
    pub fn item_span(&self, item: usize) -> Option<(usize, usize, usize)> {
        match self.form.get(item)? {
            FormItem::Label { row, col, text, .. } => Some((*row, *col, text.chars().count().max(1))),
            FormItem::Field { row, col, .. } => {
                let (_, ec, w, _) = self.entry_area(item)?;
                Some((*row, *col, ec - col + w))
            }
        }
    }

    /// The item drawn at a form position (the topmost one if several overlap).
    pub fn item_at(&self, row: usize, col: usize) -> Option<usize> {
        (0..self.form.len()).rev().find(|&i| match self.item_span(i) {
            Some((r, c, len)) => r == row && col >= c && col < c + len,
            None => false,
        })
    }

    /// Indexes of the field items in reading order (top to bottom, left to right).
    pub fn field_items(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.form.len()).filter(|&i| self.form[i].field().map_or(false, |f| f < self.fields.len())).collect();
        v.sort_by_key(|&i| (self.form[i].row(), self.form[i].col()));
        v
    }

    pub fn item_of_field(&self, field: usize) -> Option<usize> {
        self.form.iter().position(|it| it.field() == Some(field))
    }

    /// Build the standard form: one field per line with its name, colons lined up.
    pub fn make_default_form(&mut self) {
        self.form.clear();
        let maxlen = self.fields.iter().map(|f| f.name.chars().count()).max().unwrap_or(0);
        for (i, f) in self.fields.iter().enumerate() {
            let row = (i + 1).min(FORM_ROWS - 1);
            let col = maxlen - f.name.chars().count();
            let width = f.width.max(15).min(FORM_COLS.saturating_sub(maxlen + 3)).max(1);
            self.form.push(FormItem::Field { row, col, field: i, width, show_name: true });
        }
    }

    /// Put a field that is not on the form yet on the first free line at the bottom.
    pub fn add_field_to_form(&mut self, field: usize) {
        if field >= self.fields.len() || self.item_of_field(field).is_some() {
            return;
        }
        let row = self.form.iter().map(|it| it.row() + 1).max().unwrap_or(1).min(FORM_ROWS - 1);
        let width = self.fields[field].width.max(15).min(60);
        self.form.push(FormItem::Field { row, col: 0, field, width, show_name: true });
    }

    /// Last form row that holds anything.
    pub fn form_height(&self) -> usize {
        self.form.iter().map(|it| it.row() + 1).max().unwrap_or(0)
    }

    /// One record laid out as text lines, the way the form shows it.
    pub fn form_lines(&self, rec: usize) -> Vec<String> {
        let h = self.form_height();
        let mut grid: Vec<Vec<char>> = vec![Vec::new(); h];
        let mut put = |row: usize, col: usize, s: &str| {
            if row >= h {
                return;
            }
            let line = &mut grid[row];
            for (i, ch) in s.chars().enumerate() {
                let x = col + i;
                if x >= FORM_COLS + MAX_WIDTH {
                    break;
                }
                if line.len() <= x {
                    line.resize(x + 1, ' ');
                }
                line[x] = ch;
            }
        };
        for (i, it) in self.form.iter().enumerate() {
            match it {
                FormItem::Label { row, col, text, .. } => put(*row, *col, text),
                FormItem::Field { row, col, field, show_name, .. } => {
                    if let Some((_, ec, w, f)) = self.entry_area(i) {
                        if *show_name {
                            if let Some(fl) = self.fields.get(*field) {
                                put(*row, *col, &format!("{}:", fl.name));
                            }
                        }
                        if f < self.fields.len() {
                            put(*row, ec, &self.cell_padded(rec, f, w));
                        }
                    }
                }
            }
        }
        grid.into_iter().map(|l| l.into_iter().collect::<String>().trim_end().to_string()).collect()
    }
}

fn class(v: &Value) -> u8 {
    match v {
        Value::Number(_) => 0,
        Value::Text(s) if s.is_empty() => 3,
        Value::Text(_) => 1,
        Value::Err | Value::NA => 2,
        Value::Empty => 3,
    }
}

/// Ordering used by Sort Records.
pub fn cmp_values(a: &Value, b: &Value, ascending: bool) -> Ordering {
    let (ca, cb) = (class(a), class(b));
    if ca == 3 || cb == 3 {
        return ca.cmp(&cb); // blanks last whatever the direction
    }
    let o = if ca != cb {
        ca.cmp(&cb)
    } else {
        match (a, b) {
            (Value::Number(x), Value::Number(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
            (Value::Text(x), Value::Text(y)) => x.to_lowercase().cmp(&y.to_lowercase()),
            _ => Ordering::Equal,
        }
    };
    if ascending {
        o
    } else {
        o.reverse()
    }
}
