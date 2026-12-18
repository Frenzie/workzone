//! Spreadsheet engine (formulas, formats, file import).
//!
//! The grid is 4096 rows by 256 columns. Dates are serial numbers where 1 is
//! January 1 1900 and 1900 counts as a leap year, exactly like the programs
//! this engine is compatible with.
//!
//! ```
//! use calc::{Sheet, Value};
//!
//! let mut sheet = Sheet::new();
//! sheet.set_input(0, 0, "$1,234.50").unwrap(); // A1, typed as currency
//! sheet.set_input(1, 0, "=A1*2").unwrap(); // A2
//! assert_eq!(sheet.value(1, 0), Value::Number(2469.0));
//! assert_eq!(sheet.display(0, 0), "$1,234.50");
//! assert_eq!(sheet.input_text(1, 0), "=A1*2");
//! assert_eq!(sheet.set_input(2, 0, "=A1+"), Err("Missing operand.".to_string()));
//! ```
//!
//! Where things live: `parse` turns formula text into a tree and back,
//! `eval` and `funcs` calculate it, `sheet` holds the cells and the editing
//! commands, `format` and `date` produce display text, `entry` decides what
//! typed text is, `io` reads and writes the native text format and CSV, and
//! `wks` imports Lotus 1-2-3 worksheets.

mod date;
mod entry;
mod eval;
mod format;
mod funcs;
mod io;
mod parse;
mod sheet;
mod tz;
mod value;
mod wks;

#[cfg(test)]
mod tests;

pub use date::{date_to_serial, serial_to_date, today_serial};
pub use entry::parse_entry;
pub use eval::{eval_with_names, NameResolver};
pub use format::format_value;
pub use sheet::Sheet;
pub use value::{Align, DateFmt, Entry, Format, Range, SeriesUnit, Style, Value};
pub use wks::{wks_formulas, WksFormula};

pub const MAX_ROWS: usize = 4096;
pub const MAX_COLS: usize = 256;

/// Default column width in characters.
pub const DEFAULT_COL_WIDTH: usize = 10;
/// Widest column allowed.
pub const MAX_COL_WIDTH: usize = 79;

/// Column letters for a zero-based column index: 0 is `A`, 255 is `IV`.
pub fn col_name(c: usize) -> String {
    let mut n = c + 1;
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push(b'A' + (n % 26) as u8);
        n /= 26;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// The zero-based column index for column letters (`"A"` to `"IV"`).
pub fn parse_col(s: &str) -> Option<usize> {
    if s.is_empty() || s.len() > 3 {
        return None;
    }
    let mut n = 0usize;
    for b in s.bytes() {
        if !b.is_ascii_alphabetic() {
            return None;
        }
        n = n * 26 + (b.to_ascii_uppercase() - b'A') as usize + 1;
    }
    if n > MAX_COLS {
        None
    } else {
        Some(n - 1)
    }
}

/// The name of a cell: `(0, 0)` is `A1`.
pub fn cell_name(r: usize, c: usize) -> String {
    format!("{}{}", col_name(c), r + 1)
}

/// Splits `B3`, `$B3`, `B$3` or `$B$3` into its parts:
/// (row, column, row is absolute, column is absolute).
pub(crate) fn split_cell_ref(s: &str) -> Option<(usize, usize, bool, bool)> {
    let b = s.as_bytes();
    let mut i = 0;
    let abs_c = b.first() == Some(&b'$');
    if abs_c {
        i += 1;
    }
    let start = i;
    while i < b.len() && b[i].is_ascii_alphabetic() {
        i += 1;
    }
    let col = parse_col(s.get(start..i)?)?;
    let abs_r = b.get(i) == Some(&b'$');
    if abs_r {
        i += 1;
    }
    let digits = s.get(i..)?;
    if digits.is_empty() || digits.len() > 4 || !digits.bytes().all(|d| d.is_ascii_digit()) {
        return None;
    }
    let row: usize = digits.parse().ok()?;
    if row < 1 || row > MAX_ROWS {
        return None;
    }
    Some((row - 1, col, abs_r, abs_c))
}

/// Parses a cell reference such as `B3` or `$B$3` into (row, column).
pub fn parse_cell_ref(s: &str) -> Option<(usize, usize)> {
    split_cell_ref(s.trim()).map(|(r, c, _, _)| (r, c))
}

/// Parses `A1:C5` (or a single cell `A1`) into a normalized range.
pub fn parse_range(s: &str) -> Option<Range> {
    let s = s.trim();
    let (a, b) = match s.split_once("..").or_else(|| s.split_once(':')) {
        Some((a, b)) => (a, Some(b)),
        None => (s, None),
    };
    let (r1, c1) = parse_cell_ref(a)?;
    match b {
        Some(b) => {
            let (r2, c2) = parse_cell_ref(b)?;
            Some(Range::new(r1, c1, r2, c2))
        }
        None => Some(Range::cell(r1, c1)),
    }
}
