//! The worksheet: sparse cell storage, recalculation and editing commands.

use crate::date::{date_to_serial, days_in_month, format_serial, is_weekend, serial_to_date};
use crate::entry::{classify, Parsed};
use crate::eval::{eval, Ctx, NameVal};
use crate::format::{edit_number, format_value};
use crate::funcs::Func;
use crate::parse::{
    make_range, range_of, shift_ref, shift_relative, to_text, walk_mut, CRef, Expr, ParseEnv,
    E_REF,
};
use crate::value::{Align, DateFmt, Format, Range, SeriesUnit, Style, Value};
use crate::{parse_range, DEFAULT_COL_WIDTH, MAX_COLS, MAX_COL_WIDTH, MAX_ROWS};
use std::cmp::Ordering;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Content {
    Empty,
    Number(f64),
    Text(String),
    Formula(Box<Expr>),
}

const FRESH: u8 = 0;
/// Being calculated: one of the formulas leading to the current one.
const ACTIVE: u8 = 1;
const DONE: u8 = 2;
/// Being calculated and known to be part of a circular reference.
const CYCLIC: u8 = 3;

#[derive(Clone, Debug)]
pub(crate) struct Cell {
    pub content: Content,
    pub value: Value,
    pub fmt: Format,
    pub align: Align,
    pub style: Style,
    pub locked: bool,
    /// Recalculation mark (formula cells only).
    state: u8,
}

impl Cell {
    pub(crate) fn new() -> Cell {
        Cell {
            content: Content::Empty,
            value: Value::Empty,
            fmt: Format::General,
            align: Align::General,
            style: Style::default(),
            locked: true,
            state: FRESH,
        }
    }

    /// True when the cell holds nothing worth storing.
    fn is_default(&self) -> bool {
        self.content == Content::Empty
            && self.fmt == Format::General
            && self.align == Align::General
            && self.style == Style::default()
            && self.locked
    }

    fn set_content(&mut self, content: Content) {
        self.value = match &content {
            Content::Empty => Value::Empty,
            Content::Number(n) => Value::Number(*n),
            Content::Text(s) => Value::Text(s.clone()),
            Content::Formula(_) => Value::Number(0.0),
        };
        self.content = content;
        self.state = FRESH;
    }
}

type Slot = Option<Box<Cell>>;

/// How rows or columns are being inserted or deleted.
#[derive(Clone, Copy)]
enum Shift {
    InsRows(usize, usize),
    DelRows(usize, usize),
    InsCols(usize, usize),
    DelCols(usize, usize),
}

fn ins1(x: usize, at: usize, n: usize, max: usize) -> Option<usize> {
    if x >= at {
        let y = x + n;
        if y >= max {
            None
        } else {
            Some(y)
        }
    } else {
        Some(x)
    }
}

fn del1(x: usize, at: usize, n: usize) -> Option<usize> {
    if x < at {
        Some(x)
    } else if x < at + n {
        None
    } else {
        Some(x - n)
    }
}

fn ins_span(lo: usize, hi: usize, at: usize, n: usize, max: usize) -> Option<(usize, usize)> {
    let l = ins1(lo, at, n, max)?;
    let h = ins1(hi, at, n, max).unwrap_or(max - 1);
    Some((l, h))
}

fn del_span(lo: usize, hi: usize, at: usize, n: usize) -> Option<(usize, usize)> {
    if lo >= at && hi < at + n {
        return None;
    }
    let l = if lo < at {
        lo
    } else if lo < at + n {
        at
    } else {
        lo - n
    };
    let h = if hi < at {
        hi
    } else if hi < at + n {
        at - 1
    } else {
        hi - n
    };
    Some((l, h))
}

impl Shift {
    fn cell(self, r: usize, c: usize) -> Option<(usize, usize)> {
        match self {
            Shift::InsRows(at, n) => Some((ins1(r, at, n, MAX_ROWS)?, c)),
            Shift::DelRows(at, n) => Some((del1(r, at, n)?, c)),
            Shift::InsCols(at, n) => Some((r, ins1(c, at, n, MAX_COLS)?)),
            Shift::DelCols(at, n) => Some((r, del1(c, at, n)?)),
        }
    }

    fn range(self, rg: Range) -> Option<Range> {
        let (mut r1, mut r2, mut c1, mut c2) = (rg.r1, rg.r2, rg.c1, rg.c2);
        match self {
            Shift::InsRows(at, n) => (r1, r2) = ins_span(r1, r2, at, n, MAX_ROWS)?,
            Shift::DelRows(at, n) => (r1, r2) = del_span(r1, r2, at, n)?,
            Shift::InsCols(at, n) => (c1, c2) = ins_span(c1, c2, at, n, MAX_COLS)?,
            Shift::DelCols(at, n) => (c1, c2) = del_span(c1, c2, at, n)?,
        }
        Some(Range { r1, c1, r2, c2 })
    }
}

/// A worksheet of up to 4096 rows by 256 columns.
#[derive(Clone, Debug)]
pub struct Sheet {
    rows: Vec<Vec<Slot>>,
    widths: Vec<u8>,
    default_width: u8,
    names: Vec<(String, Range)>,
    /// When set, formulas are only recalculated by `recalc`.
    pub manual_calc: bool,
    /// When set, `display` shows formula text instead of results.
    pub show_formulas: bool,
    /// "Protect data": locked cells should not be changed (see `can_edit`).
    pub protect: bool,
    /// Opaque lines the user interface wants stored in the file.
    pub extras: Vec<String>,
    /// Set while loading, to postpone recalculation.
    batch: bool,
}

impl Default for Sheet {
    fn default() -> Sheet {
        Sheet::new()
    }
}

struct SheetCtx<'a> {
    sh: &'a Sheet,
    /// Formula cells that were needed but are not calculated yet.
    missing: Vec<(u16, u16)>,
    /// Cells in progress that were referred to again: circular references.
    hits: Vec<(u16, u16)>,
    /// False when every stored value is taken as it is.
    ordered: bool,
}

impl<'a> SheetCtx<'a> {
    /// Checks whether the stored value of a cell may be used. Returns a
    /// stand-in value when it may not.
    fn gate(&mut self, r: usize, c: usize, cell: &Cell) -> Option<Value> {
        if !self.ordered || !matches!(cell.content, Content::Formula(_)) {
            return None;
        }
        match cell.state {
            DONE => None,
            ACTIVE | CYCLIC => {
                self.hits.push((r as u16, c as u16));
                Some(Value::Err)
            }
            _ => {
                self.missing.push((r as u16, c as u16));
                Some(Value::Number(0.0))
            }
        }
    }
}

impl<'a> Ctx for SheetCtx<'a> {
    fn cell(&mut self, r: usize, c: usize) -> Value {
        let sh = self.sh;
        match sh.get(r, c) {
            None => Value::Empty,
            Some(cell) => match self.gate(r, c, cell) {
                Some(v) => v,
                None => cell.value.clone(),
            },
        }
    }

    fn scan(&mut self, rg: Range, f: &mut dyn FnMut(&Value)) {
        let sh = self.sh;
        if sh.rows.is_empty() {
            return;
        }
        let last_row = rg.r2.min(sh.rows.len() - 1);
        for r in rg.r1..=last_row {
            let row = &sh.rows[r];
            if row.is_empty() || rg.c1 >= row.len() {
                continue;
            }
            let last_col = rg.c2.min(row.len() - 1);
            for c in rg.c1..=last_col {
                if let Some(cell) = &row[c] {
                    if cell.content == Content::Empty {
                        continue;
                    }
                    match self.gate(r, c, cell) {
                        Some(v) => f(&v),
                        None => f(&cell.value),
                    }
                }
            }
        }
    }

    fn name(&mut self, name: &str) -> NameVal {
        match self.sh.name_range(name) {
            Some(rg) => NameVal::Range(rg),
            None => NameVal::Unknown,
        }
    }

    fn pending(&self) -> usize {
        self.missing.len()
    }
}

fn finish(v: Value) -> Value {
    match v {
        Value::Empty => Value::Number(0.0),
        Value::Number(n) if !n.is_finite() => Value::Err,
        other => other,
    }
}

/// Which format a cell ends up with when an entry implies one.
fn auto_format(current: Format, implied: Format) -> Format {
    match (current, implied) {
        (Format::General, f) => f,
        (Format::DateTime(a), Format::DateTime(b)) => {
            if a.is_time() == b.is_time() {
                current
            } else {
                Format::DateTime(b)
            }
        }
        (_, Format::DateTime(b)) => Format::DateTime(b),
        (cur, _) => cur,
    }
}

#[derive(PartialEq)]
enum SortKey {
    Num(f64),
    Error,
    Text(String),
    Blank,
}

impl SortKey {
    fn of(v: &Value) -> SortKey {
        match v {
            Value::Number(n) => SortKey::Num(*n),
            Value::Err | Value::NA => SortKey::Error,
            Value::Text(s) => SortKey::Text(s.to_lowercase()),
            Value::Empty => SortKey::Blank,
        }
    }

    fn class(&self) -> u8 {
        match self {
            SortKey::Num(_) => 0,
            SortKey::Error => 1,
            SortKey::Text(_) => 2,
            SortKey::Blank => 3,
        }
    }

    /// Numbers before text, blanks always last; descending reverses
    /// everything except the position of the blanks.
    fn compare(&self, other: &SortKey, ascending: bool) -> Ordering {
        match (self, other) {
            (SortKey::Blank, SortKey::Blank) => return Ordering::Equal,
            (SortKey::Blank, _) => return Ordering::Greater,
            (_, SortKey::Blank) => return Ordering::Less,
            _ => {}
        }
        let ord = match (self, other) {
            (SortKey::Num(a), SortKey::Num(b)) => a.partial_cmp(b).unwrap_or(Ordering::Equal),
            (SortKey::Text(a), SortKey::Text(b)) => a.cmp(b),
            _ => self.class().cmp(&other.class()),
        };
        if ascending {
            ord
        } else {
            ord.reverse()
        }
    }
}

impl Sheet {
    pub fn new() -> Sheet {
        Sheet {
            rows: Vec::new(),
            widths: vec![DEFAULT_COL_WIDTH as u8; MAX_COLS],
            default_width: DEFAULT_COL_WIDTH as u8,
            names: Vec::new(),
            manual_calc: false,
            show_formulas: false,
            protect: false,
            extras: Vec::new(),
            batch: false,
        }
    }

    // ----- storage -------------------------------------------------------

    pub(crate) fn get(&self, r: usize, c: usize) -> Option<&Cell> {
        self.rows.get(r)?.get(c)?.as_deref()
    }

    fn get_mut(&mut self, r: usize, c: usize) -> Option<&mut Cell> {
        self.rows.get_mut(r)?.get_mut(c)?.as_deref_mut()
    }

    /// The cell at a position, created if needed. `None` off the grid.
    pub(crate) fn ensure(&mut self, r: usize, c: usize) -> Option<&mut Cell> {
        if r >= MAX_ROWS || c >= MAX_COLS {
            return None;
        }
        if self.rows.len() <= r {
            self.rows.resize_with(r + 1, Vec::new);
        }
        let row = &mut self.rows[r];
        if row.len() <= c {
            row.resize_with(c + 1, || None);
        }
        Some(row[c].get_or_insert_with(|| Box::new(Cell::new())))
    }

    fn take(&mut self, r: usize, c: usize) -> Slot {
        self.rows.get_mut(r)?.get_mut(c)?.take()
    }

    fn put(&mut self, r: usize, c: usize, slot: Slot) {
        if r >= MAX_ROWS || c >= MAX_COLS {
            return;
        }
        match slot {
            Some(cell) => {
                if cell.is_default() {
                    self.take(r, c);
                } else if self.ensure(r, c).is_some() {
                    self.rows[r][c] = Some(cell);
                }
            }
            None => {
                self.take(r, c);
            }
        }
    }

    pub(crate) fn prune(&mut self, r: usize, c: usize) {
        if self.get(r, c).map_or(false, |cell| cell.is_default()) {
            self.take(r, c);
        }
    }

    /// Positions of all stored cells, row by row.
    pub(crate) fn stored(&self) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for (r, row) in self.rows.iter().enumerate() {
            for (c, slot) in row.iter().enumerate() {
                if slot.is_some() {
                    out.push((r, c));
                }
            }
        }
        out
    }

    fn for_each_formula(&mut self, f: &mut dyn FnMut(usize, usize, &mut Expr)) {
        for (r, row) in self.rows.iter_mut().enumerate() {
            for (c, slot) in row.iter_mut().enumerate() {
                if let Some(cell) = slot {
                    if let Content::Formula(e) = &mut cell.content {
                        f(r, c, e);
                    }
                }
            }
        }
    }

    fn update_attrs(&mut self, range: Range, f: &dyn Fn(&mut Cell)) {
        let rg = match range.clamped() {
            Some(rg) => rg,
            None => return,
        };
        for r in rg.r1..=rg.r2 {
            for c in rg.c1..=rg.c2 {
                if let Some(cell) = self.get_mut(r, c) {
                    f(cell);
                    self.prune(r, c);
                } else {
                    let mut cell = Cell::new();
                    f(&mut cell);
                    if !cell.is_default() {
                        self.put(r, c, Some(Box::new(cell)));
                    }
                }
            }
        }
    }

    // ----- entering and reading ------------------------------------------

    fn name_list(&self) -> Vec<String> {
        self.names.iter().map(|(n, _)| n.clone()).collect()
    }

    pub(crate) fn parse_input(&self, text: &str) -> Result<Parsed, String> {
        let names = self.name_list();
        let env = ParseEnv { names: &names, free_names: false };
        classify(text, &env)
    }

    /// Stores already classified input without recalculating.
    pub(crate) fn store(&mut self, r: usize, c: usize, parsed: Parsed) {
        match parsed {
            Parsed::Empty => {
                if let Some(cell) = self.get_mut(r, c) {
                    cell.set_content(Content::Empty);
                }
                self.prune(r, c);
            }
            Parsed::Number(v, implied) => {
                if let Some(cell) = self.ensure(r, c) {
                    cell.set_content(Content::Number(v));
                    if let Some(f) = implied {
                        cell.fmt = auto_format(cell.fmt, f);
                    }
                }
            }
            Parsed::Text(s) => {
                if let Some(cell) = self.ensure(r, c) {
                    cell.set_content(Content::Text(s));
                }
            }
            Parsed::Formula(e) => {
                if let Some(cell) = self.ensure(r, c) {
                    cell.set_content(Content::Formula(Box::new(e)));
                }
            }
        }
    }

    /// Parses typed text and stores it in a cell. A formula that cannot be
    /// parsed gives an error message and leaves the cell alone. Empty text
    /// clears the contents but keeps the cell's format.
    pub fn set_input(&mut self, r: usize, c: usize, text: &str) -> Result<(), String> {
        if r >= MAX_ROWS || c >= MAX_COLS {
            return Err(E_REF.to_string());
        }
        let parsed = self.parse_input(text)?;
        let is_formula = matches!(parsed, Parsed::Formula(_));
        self.store(r, c, parsed);
        if is_formula && self.manual_calc && !self.batch {
            self.calc_one(r, c);
        }
        self.changed();
        Ok(())
    }

    /// What the formula bar shows: formula text with `=`, a number in a
    /// form that can be typed back in, text with a leading `"`.
    pub fn input_text(&self, r: usize, c: usize) -> String {
        let cell = match self.get(r, c) {
            Some(cell) => cell,
            None => return String::new(),
        };
        match &cell.content {
            Content::Empty => String::new(),
            Content::Text(s) => format!("\"{}", s),
            Content::Formula(e) => format!("={}", to_text(e)),
            Content::Number(v) => {
                let v = *v;
                match cell.fmt {
                    Format::DateTime(d) if d.is_time() => {
                        if (0.0..1.0).contains(&v) {
                            let full = match d {
                                DateFmt::HMS12 | DateFmt::HM12 => DateFmt::HMS12,
                                _ => DateFmt::HMS24,
                            };
                            if let Some(s) = format_serial(v, full) {
                                return s;
                            }
                        }
                        edit_number(v)
                    }
                    Format::DateTime(d) => {
                        if v.fract() == 0.0 {
                            let full = match d {
                                DateFmt::MDYShort | DateFmt::MYShort | DateFmt::MDShort => {
                                    DateFmt::MDYShort
                                }
                                _ => DateFmt::MDYLong,
                            };
                            if let Some(s) = format_serial(v, full) {
                                return s;
                            }
                        }
                        edit_number(v)
                    }
                    Format::Percent(_) => format!("{}%", edit_number(v * 100.0)),
                    _ => edit_number(v),
                }
            }
        }
    }

    pub fn value(&self, r: usize, c: usize) -> Value {
        self.get(r, c).map_or(Value::Empty, |cell| cell.value.clone())
    }

    pub fn is_formula(&self, r: usize, c: usize) -> bool {
        matches!(self.get(r, c), Some(cell) if matches!(cell.content, Content::Formula(_)))
    }

    pub fn is_empty(&self, r: usize, c: usize) -> bool {
        self.get(r, c).map_or(true, |cell| cell.content == Content::Empty)
    }

    /// The cell as it appears in its column: formatted, not padded, numbers
    /// that do not fit shown as `#`s, text returned whole.
    pub fn display(&self, r: usize, c: usize) -> String {
        match self.get(r, c) {
            None => String::new(),
            Some(cell) => {
                if self.show_formulas {
                    if let Content::Formula(e) = &cell.content {
                        return format!("={}", to_text(e));
                    }
                }
                format_value(&cell.value, cell.fmt, self.col_width(c))
            }
        }
    }

    /// The cell's text without the column width limit (for searching and
    /// exporting).
    pub fn display_full(&self, r: usize, c: usize) -> String {
        match self.get(r, c) {
            None => String::new(),
            Some(cell) => format_value(&cell.value, cell.fmt, 255),
        }
    }

    /// The alignment actually used: `General` resolves to left for text and
    /// right for numbers and errors.
    pub fn effective_align(&self, r: usize, c: usize) -> Align {
        let cell = match self.get(r, c) {
            Some(cell) => cell,
            None => return Align::Left,
        };
        if cell.align != Align::General {
            return cell.align;
        }
        if self.show_formulas && matches!(cell.content, Content::Formula(_)) {
            return Align::Left;
        }
        match cell.value {
            Value::Number(_) | Value::Err | Value::NA => Align::Right,
            _ => Align::Left,
        }
    }

    pub fn format(&self, r: usize, c: usize) -> Format {
        self.get(r, c).map_or(Format::General, |cell| cell.fmt)
    }

    pub fn set_format(&mut self, range: Range, f: Format) {
        self.update_attrs(range, &|cell| cell.fmt = f);
    }

    pub fn align(&self, r: usize, c: usize) -> Align {
        self.get(r, c).map_or(Align::General, |cell| cell.align)
    }

    pub fn set_align(&mut self, range: Range, a: Align) {
        self.update_attrs(range, &|cell| cell.align = a);
    }

    pub fn style(&self, r: usize, c: usize) -> Style {
        self.get(r, c).map_or(Style::default(), |cell| cell.style)
    }

    pub fn set_style(&mut self, range: Range, s: Style) {
        self.update_attrs(range, &|cell| cell.style = s);
    }

    pub fn locked(&self, r: usize, c: usize) -> bool {
        self.get(r, c).map_or(true, |cell| cell.locked)
    }

    pub fn set_locked(&mut self, range: Range, locked: bool) {
        self.update_attrs(range, &|cell| cell.locked = locked);
    }

    /// False when "protect data" is on and the cell is locked.
    pub fn can_edit(&self, r: usize, c: usize) -> bool {
        !(self.protect && self.locked(r, c))
    }

    pub fn col_width(&self, c: usize) -> usize {
        self.widths.get(c).map_or(self.default_width as usize, |w| *w as usize)
    }

    pub fn set_col_width(&mut self, c: usize, w: usize) {
        if let Some(slot) = self.widths.get_mut(c) {
            *slot = w.min(MAX_COL_WIDTH) as u8;
        }
    }

    /// The width of columns that were never given one.
    pub fn default_col_width(&self) -> usize {
        self.default_width as usize
    }

    /// Changes the default width; columns still at the old default follow.
    pub fn set_default_col_width(&mut self, w: usize) {
        let new = w.min(MAX_COL_WIDTH) as u8;
        let old = self.default_width;
        for slot in self.widths.iter_mut() {
            if *slot == old {
                *slot = new;
            }
        }
        self.default_width = new;
    }

    // ----- recalculation -------------------------------------------------

    fn changed(&mut self) {
        if !self.batch && !self.manual_calc {
            self.recalc();
        }
    }

    pub(crate) fn begin_batch(&mut self) {
        self.batch = true;
    }

    pub(crate) fn end_batch(&mut self) {
        self.batch = false;
        self.recalc();
    }

    /// Calculates one formula from the values currently stored elsewhere.
    fn calc_one(&mut self, r: usize, c: usize) {
        let v = match self.get(r, c) {
            Some(Cell { content: Content::Formula(e), .. }) => {
                let mut ctx = SheetCtx { sh: &*self, missing: Vec::new(), hits: Vec::new(), ordered: false };
                finish(eval(e, &mut ctx))
            }
            _ => return,
        };
        if let Some(cell) = self.get_mut(r, c) {
            cell.value = v;
        }
    }

    /// Recalculates every formula now, dependencies first. Formulas that
    /// take part in a circular reference become ERR.
    pub fn recalc(&mut self) {
        let mut formulas: Vec<(u16, u16)> = Vec::new();
        for (r, row) in self.rows.iter_mut().enumerate() {
            for (c, slot) in row.iter_mut().enumerate() {
                if let Some(cell) = slot {
                    if matches!(cell.content, Content::Formula(_)) {
                        cell.state = FRESH;
                        formulas.push((r as u16, c as u16));
                    }
                }
            }
        }
        // Depth-first over the dependencies with an explicit stack, so long
        // chains of formulas cannot overflow the call stack. A formula is
        // evaluated; if it needed cells that are not calculated yet, those
        // are done first and the formula is tried again. The cells marked
        // as in progress are exactly the chain of formulas that led to the
        // one on top of the stack, so meeting one of them means a cycle.
        let mut stack: Vec<(u16, u16)> = Vec::new();
        for &start in &formulas {
            stack.push(start);
            while let Some(&(r16, c16)) = stack.last() {
                let (r, c) = (r16 as usize, c16 as usize);
                match self.get_mut(r, c) {
                    Some(cell) if cell.state != DONE && matches!(cell.content, Content::Formula(_)) => {
                        if cell.state == FRESH {
                            cell.state = ACTIVE;
                        }
                    }
                    _ => {
                        stack.pop();
                        continue;
                    }
                }
                let (value, missing, mut hits) = {
                    let mut ctx = SheetCtx { sh: &*self, missing: Vec::new(), hits: Vec::new(), ordered: true };
                    let v = match self.get(r, c).map(|cell| &cell.content) {
                        Some(Content::Formula(e)) => eval(e, &mut ctx),
                        _ => Value::Err,
                    };
                    (v, ctx.missing, ctx.hits)
                };
                if !hits.is_empty() {
                    // Everything in progress between the cell that was met
                    // and the top of the stack is part of the cycle.
                    hits.sort_unstable();
                    hits.dedup();
                    let mut seen = vec![false; hits.len()];
                    let mut left = hits.len();
                    for i in (0..stack.len()).rev() {
                        let (sr, sc) = stack[i];
                        if let Some(cell) = self.get_mut(sr as usize, sc as usize) {
                            if cell.state == ACTIVE || cell.state == CYCLIC {
                                cell.state = CYCLIC;
                                if let Ok(k) = hits.binary_search(&(sr, sc)) {
                                    if !seen[k] {
                                        seen[k] = true;
                                        left -= 1;
                                        if left == 0 {
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if missing.is_empty() {
                    if let Some(cell) = self.get_mut(r, c) {
                        cell.value = if cell.state == CYCLIC { Value::Err } else { finish(value) };
                        cell.state = DONE;
                    }
                    stack.pop();
                } else {
                    // Reversed, so that cells are taken in sheet order.
                    stack.extend(missing.into_iter().rev());
                }
            }
        }
    }

    // ----- inspection ----------------------------------------------------

    /// The bounding box of all cells that have contents.
    pub fn used_range(&self) -> Option<Range> {
        let mut out: Option<Range> = None;
        for (r, row) in self.rows.iter().enumerate() {
            for (c, slot) in row.iter().enumerate() {
                if let Some(cell) = slot {
                    if cell.content != Content::Empty {
                        out = Some(match out {
                            None => Range::cell(r, c),
                            Some(b) => Range {
                                r1: b.r1.min(r),
                                c1: b.c1.min(c),
                                r2: b.r2.max(r),
                                c2: b.c2.max(c),
                            },
                        });
                    }
                }
            }
        }
        out
    }

    /// Case-insensitive search in the displayed text and in formula text,
    /// starting after `from` and wrapping around. `by_rows` searches across
    /// each row before moving down; otherwise down each column.
    pub fn find(&self, needle: &str, from: (usize, usize), by_rows: bool) -> Option<(usize, usize)> {
        let needle = needle.to_lowercase();
        if needle.is_empty() {
            return None;
        }
        let key = |r: usize, c: usize| if by_rows { (r, c) } else { (c, r) };
        let from_key = key(from.0, from.1);
        let mut after: Option<((usize, usize), (usize, usize))> = None;
        let mut wrapped: Option<((usize, usize), (usize, usize))> = None;
        for (r, row) in self.rows.iter().enumerate() {
            for (c, slot) in row.iter().enumerate() {
                let cell = match slot {
                    Some(cell) if cell.content != Content::Empty => cell,
                    _ => continue,
                };
                let k = key(r, c);
                let best = if k > from_key { &mut after } else { &mut wrapped };
                if best.map_or(false, |(bk, _)| bk <= k) {
                    continue;
                }
                let mut hit = format_value(&cell.value, cell.fmt, 255)
                    .to_lowercase()
                    .contains(&needle);
                if !hit {
                    if let Content::Formula(e) = &cell.content {
                        hit = format!("={}", to_text(e)).to_lowercase().contains(&needle);
                    }
                }
                if hit {
                    *best = Some((k, (r, c)));
                }
            }
        }
        after.or(wrapped).map(|(_, pos)| pos)
    }

    // ----- names ---------------------------------------------------------

    pub(crate) fn name_range(&self, name: &str) -> Option<Range> {
        let low = name.trim().to_lowercase();
        self.names
            .iter()
            .find(|(n, _)| n.to_lowercase() == low)
            .map(|(_, rg)| *rg)
    }

    /// Defines (or redefines) a range name.
    pub fn set_name(&mut self, name: &str, range: Range) {
        let name = name.trim();
        let rg = match range.clamped() {
            Some(rg) => rg,
            None => return,
        };
        if name.is_empty() || name.contains('\n') || name.contains('\r') {
            return;
        }
        let low = name.to_lowercase();
        match self.names.iter_mut().find(|(n, _)| n.to_lowercase() == low) {
            Some(entry) => entry.1 = rg,
            None => self.names.push((name.to_string(), rg)),
        }
        self.changed();
    }

    /// Removes a range name. Formulas that used it keep working: the name
    /// is replaced by the cells it stood for.
    pub fn delete_name(&mut self, name: &str) {
        let low = name.trim().to_lowercase();
        let rg = match self.name_range(&low) {
            Some(rg) => rg,
            None => return,
        };
        self.names.retain(|(n, _)| n.to_lowercase() != low);
        let plain = if rg.r1 == rg.r2 && rg.c1 == rg.c2 {
            Expr::Ref(CRef::rel(rg.r1, rg.c1))
        } else {
            Expr::Range(CRef::rel(rg.r1, rg.c1), CRef::rel(rg.r2, rg.c2))
        };
        self.for_each_formula(&mut |_, _, e| {
            walk_mut(e, &mut |node| {
                if matches!(node, Expr::Name(n) if n.to_lowercase() == low) {
                    *node = plain.clone();
                }
            });
        });
        self.changed();
    }

    /// All range names in the order they were defined.
    pub fn names(&self) -> Vec<(String, Range)> {
        self.names.clone()
    }

    /// Resolves a cell (`B3`), a range (`A1:C5`) or a range name.
    pub fn resolve_range(&self, s: &str) -> Option<Range> {
        parse_range(s).or_else(|| self.name_range(s))
    }

    // ----- editing commands ----------------------------------------------

    /// Clears the contents of a range; formats stay.
    pub fn clear(&mut self, range: Range) {
        let rg = match range.clamped() {
            Some(rg) => rg,
            None => return,
        };
        for r in rg.r1..=rg.r2.min(self.rows.len().saturating_sub(1)) {
            for c in rg.c1..=rg.c2 {
                if let Some(cell) = self.get_mut(r, c) {
                    cell.set_content(Content::Empty);
                    self.prune(r, c);
                }
            }
        }
        self.changed();
    }

    /// Rewrites every reference and name after rows or columns were
    /// inserted or deleted.
    fn apply_shift(&mut self, shift: Shift) {
        let mut dead: Vec<String> = Vec::new();
        self.names.retain_mut(|(name, rg)| match shift.range(*rg) {
            Some(new) => {
                *rg = new;
                true
            }
            None => {
                dead.push(name.to_lowercase());
                false
            }
        });
        self.for_each_formula(&mut |_, _, e| {
            walk_mut(e, &mut |node| {
                let new = match node {
                    Expr::Ref(r) => Some(match shift.cell(r.r as usize, r.c as usize) {
                        Some((nr, nc)) => Expr::Ref(CRef { r: nr as u16, c: nc as u16, ..*r }),
                        None => Expr::RefErr,
                    }),
                    Expr::Range(a, b) => Some(match shift.range(range_of(a, b)) {
                        Some(rg) => Expr::Range(
                            CRef { r: rg.r1 as u16, c: rg.c1 as u16, ..*a },
                            CRef { r: rg.r2 as u16, c: rg.c2 as u16, ..*b },
                        ),
                        None => Expr::RefErr,
                    }),
                    Expr::Name(n) if dead.contains(&n.to_lowercase()) => Some(Expr::RefErr),
                    _ => None,
                };
                if let Some(n) = new {
                    *node = n;
                }
            });
        });
    }

    pub fn insert_rows(&mut self, at: usize, n: usize) {
        if at >= MAX_ROWS || n == 0 {
            return;
        }
        let n = n.min(MAX_ROWS - at);
        if at < self.rows.len() {
            self.rows.splice(at..at, (0..n).map(|_| Vec::new()));
            self.rows.truncate(MAX_ROWS);
        }
        self.apply_shift(Shift::InsRows(at, n));
        self.changed();
    }

    pub fn delete_rows(&mut self, at: usize, n: usize) {
        if at >= MAX_ROWS || n == 0 {
            return;
        }
        let n = n.min(MAX_ROWS - at);
        if at < self.rows.len() {
            let end = (at + n).min(self.rows.len());
            self.rows.drain(at..end);
        }
        self.apply_shift(Shift::DelRows(at, n));
        self.changed();
    }

    pub fn insert_cols(&mut self, at: usize, n: usize) {
        if at >= MAX_COLS || n == 0 {
            return;
        }
        let n = n.min(MAX_COLS - at);
        for row in self.rows.iter_mut() {
            if at < row.len() {
                row.splice(at..at, (0..n).map(|_| None));
                row.truncate(MAX_COLS);
            }
        }
        let width = self.default_width;
        self.widths.splice(at..at, (0..n).map(|_| width));
        self.widths.truncate(MAX_COLS);
        self.apply_shift(Shift::InsCols(at, n));
        self.changed();
    }

    pub fn delete_cols(&mut self, at: usize, n: usize) {
        if at >= MAX_COLS || n == 0 {
            return;
        }
        let n = n.min(MAX_COLS - at);
        for row in self.rows.iter_mut() {
            if at < row.len() {
                let end = (at + n).min(row.len());
                row.drain(at..end);
            }
        }
        self.widths.drain(at..at + n);
        self.widths.resize(MAX_COLS, self.default_width);
        self.apply_shift(Shift::DelCols(at, n));
        self.changed();
    }

    /// A copy of a cell as it would look after being copied by (dr, dc).
    fn copied(cell: &Cell, dr: i64, dc: i64) -> Box<Cell> {
        let mut new = Box::new(cell.clone());
        if let Content::Formula(e) = &mut new.content {
            shift_relative(e, dr, dc);
        }
        new.state = FRESH;
        new
    }

    fn copy_block(&mut self, src: Range, dest_r: usize, dest_c: usize, values_only: bool) {
        let src = match src.clamped() {
            Some(rg) => rg,
            None => return,
        };
        if dest_r >= MAX_ROWS || dest_c >= MAX_COLS {
            return;
        }
        let dr = dest_r as i64 - src.r1 as i64;
        let dc = dest_c as i64 - src.c1 as i64;
        let mut block: Vec<Slot> = Vec::with_capacity(src.rows() * src.cols());
        for r in src.r1..=src.r2 {
            for c in src.c1..=src.c2 {
                block.push(self.get(r, c).map(|cell| {
                    if values_only {
                        let mut new = Box::new(cell.clone());
                        let content = match &cell.value {
                            Value::Empty => Content::Empty,
                            Value::Number(n) => Content::Number(*n),
                            Value::Text(s) => Content::Text(s.clone()),
                            Value::Err => Content::Formula(Box::new(Expr::Func(Func::ErrF, Vec::new()))),
                            Value::NA => Content::Formula(Box::new(Expr::Func(Func::Na, Vec::new()))),
                        };
                        let value = cell.value.clone();
                        new.set_content(content);
                        new.value = value;
                        new
                    } else {
                        Sheet::copied(cell, dr, dc)
                    }
                }));
            }
        }
        let mut it = block.into_iter();
        for r in src.r1..=src.r2 {
            for c in src.c1..=src.c2 {
                let slot = it.next().unwrap_or(None);
                let (tr, tc) = (r as i64 + dr, c as i64 + dc);
                if tr >= 0 && tc >= 0 {
                    self.put(tr as usize, tc as usize, slot);
                }
            }
        }
        self.changed();
    }

    /// Copies a block. Relative references adjust, `$` parts do not;
    /// formats and styles are copied too.
    pub fn copy_range(&mut self, src: Range, dest_r: usize, dest_c: usize) {
        self.copy_block(src, dest_r, dest_c, false);
    }

    /// Copies a block as plain values (results instead of formulas),
    /// together with the cells' formats.
    pub fn copy_values(&mut self, src: Range, dest_r: usize, dest_c: usize) {
        self.copy_block(src, dest_r, dest_c, true);
    }

    /// Moves a block. Moved formulas are kept as they are, and every
    /// formula that pointed at a moved cell follows it. References to
    /// cells that the block lands on become ERR.
    pub fn move_range(&mut self, src: Range, dest_r: usize, dest_c: usize) {
        let src = match src.clamped() {
            Some(rg) => rg,
            None => return,
        };
        if dest_r >= MAX_ROWS || dest_c >= MAX_COLS {
            return;
        }
        let dr = dest_r as i64 - src.r1 as i64;
        let dc = dest_c as i64 - src.c1 as i64;
        if dr == 0 && dc == 0 {
            return;
        }
        let mut block: Vec<Slot> = Vec::with_capacity(src.rows() * src.cols());
        for r in src.r1..=src.r2 {
            for c in src.c1..=src.c2 {
                block.push(self.take(r, c));
            }
        }
        let mut it = block.into_iter();
        for r in src.r1..=src.r2 {
            for c in src.c1..=src.c2 {
                let slot = it.next().unwrap_or(None);
                self.put((r as i64 + dr) as usize, (c as i64 + dc) as usize, slot);
            }
        }
        let dest = Range {
            r1: dest_r,
            c1: dest_c,
            r2: (dest_r + src.rows() - 1).min(MAX_ROWS - 1),
            c2: (dest_c + src.cols() - 1).min(MAX_COLS - 1),
        };
        let moved = |r: usize, c: usize| -> Option<(usize, usize)> {
            let (nr, nc) = (r as i64 + dr, c as i64 + dc);
            if nr < MAX_ROWS as i64 && nc < MAX_COLS as i64 {
                Some((nr as usize, nc as usize))
            } else {
                None
            }
        };
        for (_, rg) in self.names.iter_mut() {
            if src.contains(rg.r1, rg.c1) && src.contains(rg.r2, rg.c2) {
                if let (Some(a), Some(b)) = (moved(rg.r1, rg.c1), moved(rg.r2, rg.c2)) {
                    *rg = Range::new(a.0, a.1, b.0, b.1);
                }
            }
        }
        self.for_each_formula(&mut |_, _, e| {
            walk_mut(e, &mut |node| {
                let new = match node {
                    Expr::Ref(r) => {
                        let (rr, cc) = (r.r as usize, r.c as usize);
                        if src.contains(rr, cc) {
                            Some(match moved(rr, cc) {
                                Some((nr, nc)) => Expr::Ref(CRef { r: nr as u16, c: nc as u16, ..*r }),
                                None => Expr::RefErr,
                            })
                        } else if dest.contains(rr, cc) {
                            Some(Expr::RefErr)
                        } else {
                            None
                        }
                    }
                    Expr::Range(a, b) => {
                        let rg = range_of(a, b);
                        if src.contains(rg.r1, rg.c1) && src.contains(rg.r2, rg.c2) {
                            Some(match (moved(rg.r1, rg.c1), moved(rg.r2, rg.c2)) {
                                (Some(x), Some(y)) => Expr::Range(
                                    CRef { r: x.0 as u16, c: x.1 as u16, ..*a },
                                    CRef { r: y.0 as u16, c: y.1 as u16, ..*b },
                                ),
                                _ => Expr::RefErr,
                            })
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                if let Some(n) = new {
                    *node = n;
                }
            });
        });
        self.changed();
    }

    /// Copies the first column of the range into its other columns.
    pub fn fill_right(&mut self, range: Range) {
        let rg = match range.clamped() {
            Some(rg) => rg,
            None => return,
        };
        for r in rg.r1..=rg.r2 {
            let first = self.get(r, rg.c1).cloned();
            for c in rg.c1 + 1..=rg.c2 {
                let slot = first.as_ref().map(|cell| Sheet::copied(cell, 0, (c - rg.c1) as i64));
                self.put(r, c, slot);
            }
        }
        self.changed();
    }

    /// Copies the first row of the range into its other rows.
    pub fn fill_down(&mut self, range: Range) {
        let rg = match range.clamped() {
            Some(rg) => rg,
            None => return,
        };
        for c in rg.c1..=rg.c2 {
            let first = self.get(rg.r1, c).cloned();
            for r in rg.r1 + 1..=rg.r2 {
                let slot = first.as_ref().map(|cell| Sheet::copied(cell, (r - rg.r1) as i64, 0));
                self.put(r, c, slot);
            }
        }
        self.changed();
    }

    /// Fills the range with a series that starts at the value of its first
    /// cell. A range of one row is filled across; otherwise each column is
    /// filled downwards from its own first cell. Nothing happens for a
    /// column or row whose first cell is not a number.
    pub fn fill_series(&mut self, range: Range, unit: SeriesUnit, step: f64) {
        let rg = match range.clamped() {
            Some(rg) => rg,
            None => return,
        };
        if !step.is_finite() {
            return;
        }
        let mut lines: Vec<Vec<(usize, usize)>> = Vec::new();
        if rg.r1 == rg.r2 {
            lines.push((rg.c1..=rg.c2).map(|c| (rg.r1, c)).collect());
        } else {
            for c in rg.c1..=rg.c2 {
                lines.push((rg.r1..=rg.r2).map(|r| (r, c)).collect());
            }
        }
        for line in lines {
            let (r0, c0) = line[0];
            let first = match self.get(r0, c0) {
                Some(cell) => cell.clone(),
                None => continue,
            };
            let start = match first.value {
                Value::Number(n) => n,
                _ => continue,
            };
            let mut weekday_cur = start;
            for (i, &(r, c)) in line.iter().enumerate().skip(1) {
                let next = match unit {
                    SeriesUnit::Number | SeriesUnit::Day => Some(start + step * i as f64),
                    SeriesUnit::Weekday => {
                        let mut left = step.trunc().clamp(-100_000.0, 100_000.0) as i64;
                        let dir = if left < 0 { -1.0 } else { 1.0 };
                        left = left.abs();
                        while left > 0 {
                            weekday_cur += dir;
                            if !is_weekend(weekday_cur) {
                                left -= 1;
                            }
                        }
                        serial_to_date(weekday_cur).map(|_| weekday_cur)
                    }
                    SeriesUnit::Month | SeriesUnit::Year => serial_to_date(start).and_then(|(y, m, d)| {
                        let mut months = (step.trunc() as i64).saturating_mul(i as i64);
                        if unit == SeriesUnit::Year {
                            months = months.saturating_mul(12);
                        }
                        let total = (y as i64 * 12 + m as i64 - 1).checked_add(months)?;
                        let ny = total.div_euclid(12);
                        if !(1900..=2079).contains(&ny) {
                            return None;
                        }
                        let nm = total.rem_euclid(12) as u32 + 1;
                        let nd = d.min(days_in_month(ny as i32, nm));
                        date_to_serial(ny as i32, nm, nd).map(|s| s + start.fract())
                    }),
                };
                let v = match next {
                    Some(v) if v.is_finite() => v,
                    _ => break,
                };
                let mut cell = Box::new(first.clone());
                cell.set_content(Content::Number(v));
                self.put(r, c, Some(cell));
            }
        }
        self.changed();
    }

    /// Sorts whole rows of the sheet within the row span of `range`, by up
    /// to three (column, ascending) keys. Numbers come before text, blanks
    /// last; text is compared without regard to case. In the rows that
    /// move, relative references to rows inside the sorted span move along.
    pub fn sort_rows(&mut self, range: Range, keys: &[(usize, bool)]) {
        let rg = match range.clamped() {
            Some(rg) => rg,
            None => return,
        };
        if self.rows.len() <= rg.r1 || keys.is_empty() {
            return;
        }
        let r1 = rg.r1;
        let last = rg.r2.min(self.rows.len() - 1);
        let keys = &keys[..keys.len().min(3)];
        let count = last - r1 + 1;
        let sort_keys: Vec<Vec<SortKey>> = (0..count)
            .map(|i| {
                keys.iter()
                    .map(|&(col, _)| {
                        self.get(r1 + i, col).map_or(SortKey::Blank, |cell| SortKey::of(&cell.value))
                    })
                    .collect()
            })
            .collect();
        let mut order: Vec<usize> = (0..count).collect();
        order.sort_by(|&a, &b| {
            for (k, &(_, asc)) in keys.iter().enumerate() {
                let ord = sort_keys[a][k].compare(&sort_keys[b][k], asc);
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            Ordering::Equal
        });
        let mut old: Vec<Vec<Slot>> = self.rows[r1..=last].iter_mut().map(std::mem::take).collect();
        let span = (rg.r1, rg.r2);
        for (new_i, &old_i) in order.iter().enumerate() {
            let mut row = std::mem::take(&mut old[old_i]);
            let delta = new_i as i64 - old_i as i64;
            if delta != 0 {
                for cell in row.iter_mut().flatten() {
                    if let Content::Formula(e) = &mut cell.content {
                        shift_rows_within(e, delta, span);
                    }
                }
            }
            self.rows[r1 + new_i] = row;
        }
        self.changed();
    }
}

/// Moves relative row references that point into `span` by `delta` rows.
fn shift_rows_within(e: &mut Expr, delta: i64, span: (usize, usize)) {
    let inside = |r: &CRef| !r.abs_r && (r.r as usize) >= span.0 && (r.r as usize) <= span.1;
    walk_mut(e, &mut |node| {
        let new = match node {
            Expr::Ref(r) if inside(r) => Some(match shift_ref(*r, delta, 0) {
                Some(n) => Expr::Ref(n),
                None => Expr::RefErr,
            }),
            Expr::Range(a, b) if inside(a) || inside(b) => {
                let na = if inside(a) { shift_ref(*a, delta, 0) } else { Some(*a) };
                let nb = if inside(b) { shift_ref(*b, delta, 0) } else { Some(*b) };
                Some(match (na, nb) {
                    (Some(x), Some(y)) => make_range(x, y),
                    _ => Expr::RefErr,
                })
            }
            _ => None,
        };
        if let Some(n) = new {
            *node = n;
        }
    });
}
