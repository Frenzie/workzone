//! Plain data types shared by the whole engine.

use crate::{cell_name, MAX_COLS, MAX_ROWS};

/// A rectangular block of cells, inclusive on all sides and always
/// normalized (`r1 <= r2`, `c1 <= c2`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Range {
    pub r1: usize,
    pub c1: usize,
    pub r2: usize,
    pub c2: usize,
}

impl Range {
    /// Build a range from two corners given in any order.
    pub fn new(r1: usize, c1: usize, r2: usize, c2: usize) -> Range {
        Range {
            r1: r1.min(r2),
            c1: c1.min(c2),
            r2: r1.max(r2),
            c2: c1.max(c2),
        }
    }

    /// A range covering exactly one cell.
    pub fn cell(r: usize, c: usize) -> Range {
        Range { r1: r, c1: c, r2: r, c2: c }
    }

    pub fn contains(&self, r: usize, c: usize) -> bool {
        r >= self.r1 && r <= self.r2 && c >= self.c1 && c <= self.c2
    }

    pub fn rows(&self) -> usize {
        self.r2 - self.r1 + 1
    }

    pub fn cols(&self) -> usize {
        self.c2 - self.c1 + 1
    }

    /// `"A1:C5"`, or `"A1"` for a single cell.
    pub fn name(&self) -> String {
        if self.r1 == self.r2 && self.c1 == self.c2 {
            cell_name(self.r1, self.c1)
        } else {
            format!("{}:{}", cell_name(self.r1, self.c1), cell_name(self.r2, self.c2))
        }
    }

    /// The part of the range that lies on the grid, if any.
    pub(crate) fn clamped(&self) -> Option<Range> {
        let n = Range::new(self.r1, self.c1, self.r2, self.c2);
        if n.r1 >= MAX_ROWS || n.c1 >= MAX_COLS {
            return None;
        }
        Some(Range {
            r1: n.r1,
            c1: n.c1,
            r2: n.r2.min(MAX_ROWS - 1),
            c2: n.c2.min(MAX_COLS - 1),
        })
    }
}

/// The result of a cell: nothing, a number, text, or one of the two error
/// values that propagate through calculations.
#[derive(Clone, PartialEq, Debug)]
pub enum Value {
    Empty,
    Number(f64),
    Text(String),
    Err,
    NA,
}

impl Value {
    pub fn is_empty(&self) -> bool {
        matches!(self, Value::Empty)
    }

    pub fn is_error(&self) -> bool {
        matches!(self, Value::Err | Value::NA)
    }

    /// The number held by the value, if it is a number.
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }
}

/// Date and time display forms.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum DateFmt {
    MDYShort,
    MDYLong,
    MYShort,
    MYLong,
    MDShort,
    MDLong,
    MonthOnly,
    HMS12,
    HM12,
    HMS24,
    HM24,
}

impl DateFmt {
    pub(crate) const ALL: [DateFmt; 11] = [
        DateFmt::MDYShort,
        DateFmt::MDYLong,
        DateFmt::MYShort,
        DateFmt::MYLong,
        DateFmt::MDShort,
        DateFmt::MDLong,
        DateFmt::MonthOnly,
        DateFmt::HMS12,
        DateFmt::HM12,
        DateFmt::HMS24,
        DateFmt::HM24,
    ];

    /// True for the hour/minute forms, false for the calendar forms.
    pub fn is_time(self) -> bool {
        matches!(self, DateFmt::HMS12 | DateFmt::HM12 | DateFmt::HMS24 | DateFmt::HM24)
    }
}

/// Number formats. The `u8` is the number of decimals (0..7).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Format {
    #[default]
    General,
    Fixed(u8),
    Currency(u8),
    Comma(u8),
    Percent(u8),
    Exponential(u8),
    TrueFalse,
    DateTime(DateFmt),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Align {
    #[default]
    General,
    Left,
    Right,
    Center,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Style {
    pub bold: bool,
    pub underline: bool,
    pub italic: bool,
}

/// What a piece of typed text turns out to be.
#[derive(Clone, PartialEq, Debug)]
pub enum Entry {
    Empty,
    /// A number, with the format implied by the way it was typed (if any).
    Number(f64, Option<Format>),
    Text(String),
    /// Canonical formula text, including the leading `=`.
    Formula(String),
}

/// The step unit for `Sheet::fill_series`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SeriesUnit {
    Number,
    Day,
    Weekday,
    Month,
    Year,
}
