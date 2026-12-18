//! Lotus 1-2-3 `.WKS` import.
//!
//! The file is a stream of little-endian records: a 16-bit type, a 16-bit
//! payload length, then the payload. Formulas are stored as byte-code for a
//! stack machine and are decompiled back into formula text here.

use crate::entry::Parsed;
use crate::funcs::Func;
use crate::parse::{make_range, to_text, BinOp, CRef, Expr, UnOp};
use crate::sheet::Sheet;
use crate::value::{Align, DateFmt, Format, Range, Style};
use crate::{MAX_COLS, MAX_COL_WIDTH, MAX_ROWS};

/// A range that is known to be on the grid.
fn on_grid(r1: usize, c1: usize, r2: usize, c2: usize) -> Option<Range> {
    if r1 >= MAX_ROWS || r2 >= MAX_ROWS || c1 >= MAX_COLS || c2 >= MAX_COLS {
        None
    } else {
        Some(Range::new(r1, c1, r2, c2))
    }
}

/// One formula found in a `.WKS` file.
#[derive(Clone, Debug, PartialEq)]
pub struct WksFormula {
    pub row: usize,
    pub col: usize,
    /// The result stored in the file (NaN for ERR and N/A).
    pub cached: f64,
    /// The decompiled formula with a leading `=`, or `None` when the
    /// byte-code could not be understood.
    pub text: Option<String>,
}

const CP437_HIGH: [char; 128] = [
    'Ç', 'ü', 'é', 'â', 'ä', 'à', 'å', 'ç', 'ê', 'ë', 'è', 'ï', 'î', 'ì', 'Ä', 'Å', 'É', 'æ', 'Æ',
    'ô', 'ö', 'ò', 'û', 'ù', 'ÿ', 'Ö', 'Ü', '¢', '£', '¥', '₧', 'ƒ', 'á', 'í', 'ó', 'ú', 'ñ', 'Ñ',
    'ª', 'º', '¿', '⌐', '¬', '½', '¼', '¡', '«', '»', '░', '▒', '▓', '│', '┤', '╡', '╢', '╖', '╕',
    '╣', '║', '╗', '╝', '╜', '╛', '┐', '└', '┴', '┬', '├', '─', '┼', '╞', '╟', '╚', '╔', '╩', '╦',
    '╠', '═', '╬', '╧', '╨', '╤', '╥', '╙', '╘', '╒', '╓', '╫', '╪', '┘', '┌', '█', '▄', '▌', '▐',
    '▀', 'α', 'ß', 'Γ', 'π', 'Σ', 'σ', 'µ', 'τ', 'Φ', 'Θ', 'Ω', 'δ', '∞', 'φ', 'ε', '∩', '≡', '±',
    '≥', '≤', '⌠', '⌡', '÷', '≈', '°', '∙', '·', '√', 'ⁿ', '²', '■', '\u{a0}',
];

/// Text up to the first NUL, converted from code page 437.
fn cp437(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take_while(|b| **b != 0)
        .map(|&b| match b {
            0x20..=0x7e => b as char,
            0x80..=0xff => CP437_HIGH[(b - 0x80) as usize],
            _ => ' ',
        })
        .collect()
}

fn u16_at(b: &[u8], p: usize) -> Option<u16> {
    let s = b.get(p..p.checked_add(2)?)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

fn f64_at(b: &[u8], p: usize) -> Option<f64> {
    let s = b.get(p..p.checked_add(8)?)?;
    let mut a = [0u8; 8];
    a.copy_from_slice(s);
    Some(f64::from_le_bytes(a))
}

/// Splits the file into (type, payload) records. Stops quietly at the end
/// marker or at the first record that runs past the end of the data.
fn records(bytes: &[u8]) -> Vec<(u16, &[u8])> {
    let mut out = Vec::new();
    let mut p = 0usize;
    while let (Some(kind), Some(len)) = (u16_at(bytes, p), u16_at(bytes, p + 2)) {
        let start = p + 4;
        let end = start + len as usize;
        let payload = match bytes.get(start..end) {
            Some(pl) => pl,
            None => break,
        };
        out.push((kind, payload));
        if kind == 0x01 {
            break;
        }
        p = end;
    }
    out
}

/// One coordinate of a reference in byte-code. Bit 15 marks it as relative
/// to the formula's own cell (a signed 14-bit offset); otherwise it is an
/// absolute position. Returns the position and whether it is absolute.
fn coord(v: u16, own: usize, max: usize) -> Option<(usize, bool)> {
    if v & 0x8000 != 0 {
        let mut off = (v & 0x3fff) as i32;
        if off & 0x2000 != 0 {
            off -= 0x4000;
        }
        let x = own as i32 + off;
        if x < 0 || x >= max as i32 {
            None
        } else {
            Some((x as usize, false))
        }
    } else {
        let x = (v & 0x3fff) as usize;
        if x >= max {
            None
        } else {
            Some((x, true))
        }
    }
}

fn cell_operand(code: &[u8], p: usize, row: usize, col: usize) -> Option<Option<CRef>> {
    let c = u16_at(code, p)?;
    let r = u16_at(code, p + 2)?;
    Some(match (coord(r, row, MAX_ROWS), coord(c, col, MAX_COLS)) {
        (Some((r, abs_r)), Some((c, abs_c))) => {
            Some(CRef { r: r as u16, c: c as u16, abs_r, abs_c })
        }
        _ => None,
    })
}

fn number(v: f64) -> Expr {
    if !v.is_finite() {
        return Expr::Func(Func::ErrF, Vec::new());
    }
    let lit = Expr::Num(v.abs(), format!("{}", v.abs()));
    if v < 0.0 {
        Expr::Unary(UnOp::Neg, Box::new(lit))
    } else {
        lit
    }
}

/// Functions with a fixed number of arguments.
fn fixed_function(op: u8) -> Option<(Func, usize)> {
    Some(match op {
        0x1f => (Func::Na, 0),
        0x20 => (Func::ErrF, 0),
        0x21 => (Func::Abs, 1),
        0x22 => (Func::Int, 1),
        0x23 => (Func::Sqrt, 1),
        0x24 => (Func::Log, 1),
        0x25 => (Func::Ln, 1),
        0x26 => (Func::Pi, 0),
        0x27 => (Func::Sin, 1),
        0x28 => (Func::Cos, 1),
        0x29 => (Func::Tan, 1),
        0x2a => (Func::Atan2, 2),
        0x2b => (Func::Atan, 1),
        0x2c => (Func::Asin, 1),
        0x2d => (Func::Acos, 1),
        0x2e => (Func::Exp, 1),
        0x2f => (Func::Mod, 2),
        0x31 => (Func::Isna, 1),
        0x32 => (Func::Iserr, 1),
        0x33 => (Func::False, 0),
        0x34 => (Func::True, 0),
        0x35 => (Func::Rand, 0),
        0x36 => (Func::Date, 3),
        0x37 => (Func::Now, 0),
        0x38 => (Func::Pmt, 3),
        0x39 => (Func::Pv, 3),
        0x3a => (Func::Fv, 3),
        0x3b => (Func::If, 3),
        0x3c => (Func::Day, 1),
        0x3d => (Func::Month, 1),
        0x3e => (Func::Year, 1),
        0x3f => (Func::Round, 2),
        0x40 => (Func::Time, 3),
        0x41 => (Func::Hour, 1),
        0x42 => (Func::Minute, 1),
        0x43 => (Func::Second, 1),
        0x55 => (Func::Vlookup, 3),
        0x56 => (Func::Npv, 2),
        0x59 => (Func::Irr, 2),
        0x5a => (Func::Hlookup, 3),
        0x62 => (Func::Index, 3),
        0x63 => (Func::Cols, 1),
        0x64 => (Func::Rows, 1),
        0x74 => (Func::Rate, 3),
        0x75 => (Func::Term, 3),
        0x76 => (Func::Cterm, 3),
        0x77 => (Func::Sln, 3),
        0x78 => (Func::Syd, 4),
        0x79 => (Func::Ddb, 4),
        _ => return None,
    })
}

/// Functions followed by a byte that gives the number of arguments.
fn list_function(op: u8) -> Option<Func> {
    Some(match op {
        0x30 => Func::Choose,
        0x50 => Func::Sum,
        0x51 => Func::Avg,
        0x52 => Func::Count,
        0x53 => Func::Min,
        0x54 => Func::Max,
        0x57 => Func::Var,
        0x58 => Func::Std,
        _ => return None,
    })
}

fn binary_op(op: u8) -> Option<BinOp> {
    Some(match op {
        0x09 => BinOp::Add,
        0x0a => BinOp::Sub,
        0x0b => BinOp::Mul,
        0x0c => BinOp::Div,
        0x0d => BinOp::Pow,
        0x0e => BinOp::Eq,
        0x0f => BinOp::Ne,
        0x10 => BinOp::Le,
        0x11 => BinOp::Ge,
        0x12 => BinOp::Lt,
        0x13 => BinOp::Gt,
        0x14 => BinOp::And,
        0x15 => BinOp::Or,
        _ => return None,
    })
}

/// Formulas bigger than this are not decompiled (their stored result is
/// used instead); it keeps the expression trees shallow.
const MAX_NODES: usize = 400;

/// Turns formula byte-code into an expression tree. `None` for anything
/// malformed or unknown.
fn decompile(code: &[u8], row: usize, col: usize) -> Option<Expr> {
    let mut stack: Vec<Expr> = Vec::new();
    let mut p = 0usize;
    let mut nodes = 0usize;
    loop {
        let op = *code.get(p)?;
        p += 1;
        nodes += 1;
        if nodes > MAX_NODES {
            return None;
        }
        match op {
            0x00 => {
                stack.push(number(f64_at(code, p)?));
                p += 8;
            }
            0x01 => {
                stack.push(match cell_operand(code, p, row, col)? {
                    Some(r) => Expr::Ref(r),
                    None => Expr::RefErr,
                });
                p += 4;
            }
            0x02 => {
                let a = cell_operand(code, p, row, col)?;
                let b = cell_operand(code, p + 4, row, col)?;
                stack.push(match (a, b) {
                    (Some(a), Some(b)) => make_range(a, b),
                    _ => Expr::RefErr,
                });
                p += 8;
            }
            0x03 => break,
            0x04 => {
                let x = stack.pop()?;
                stack.push(Expr::Paren(Box::new(x)));
            }
            0x05 => {
                stack.push(number(u16_at(code, p)? as i16 as f64));
                p += 2;
            }
            0x06 => {
                let rest = code.get(p..)?;
                let len = rest.iter().position(|b| *b == 0)?;
                stack.push(Expr::Str(cp437(&rest[..len])));
                p += len + 1;
            }
            0x08 | 0x17 | 0x16 => {
                let x = stack.pop()?;
                let un = match op {
                    0x08 => UnOp::Neg,
                    0x17 => UnOp::Pos,
                    _ => UnOp::Not,
                };
                stack.push(Expr::Unary(un, Box::new(x)));
            }
            _ => {
                if let Some(bin) = binary_op(op) {
                    let b = stack.pop()?;
                    let a = stack.pop()?;
                    stack.push(Expr::Binary(bin, Box::new(a), Box::new(b)));
                } else if let Some((f, n)) = fixed_function(op) {
                    let at = stack.len().checked_sub(n)?;
                    let args = stack.split_off(at);
                    stack.push(Expr::Func(f, args));
                } else if let Some(f) = list_function(op) {
                    let n = *code.get(p)? as usize;
                    p += 1;
                    if n == 0 {
                        return None;
                    }
                    let at = stack.len().checked_sub(n)?;
                    let args = stack.split_off(at);
                    stack.push(Expr::Func(f, args));
                } else {
                    return None;
                }
            }
        }
    }
    if stack.len() == 1 {
        stack.pop()
    } else {
        None
    }
}

/// The cell header shared by all cell records: format byte, column, row.
fn cell_header(pl: &[u8]) -> Option<(u8, usize, usize)> {
    let fmt = *pl.first()?;
    let col = u16_at(pl, 1)? as usize;
    let row = u16_at(pl, 3)? as usize;
    if row >= MAX_ROWS || col >= MAX_COLS {
        return None;
    }
    Some((fmt, row, col))
}

fn formula_record(pl: &[u8]) -> Option<WksFormula> {
    let (_, row, col) = cell_header(pl)?;
    let cached = f64_at(pl, 5)?;
    let len = u16_at(pl, 13)? as usize;
    let text = pl
        .get(15..15 + len)
        .or_else(|| pl.get(15..))
        .and_then(|code| decompile(code, row, col))
        .map(|e| format!("={}", to_text(&e)));
    Some(WksFormula { row, col, cached, text })
}

/// Lists every formula of a `.WKS` file with its decompiled text and the
/// result stored in the file. Useful for checking an import.
pub fn wks_formulas(bytes: &[u8]) -> Vec<WksFormula> {
    records(bytes)
        .into_iter()
        .filter(|(kind, _)| *kind == 0x10)
        .filter_map(|(_, pl)| formula_record(pl))
        .collect()
}

/// Maps a Lotus format byte (without the protection bit) to a format.
fn lotus_format(b: u8) -> Format {
    let dec = (b & 0x0f).min(7);
    match (b >> 4) & 7 {
        0 => Format::Fixed(dec),
        1 => Format::Exponential(dec),
        2 => Format::Currency(dec),
        3 => Format::Percent(dec),
        4 => Format::Comma(dec),
        7 => match b & 0x0f {
            2 => Format::DateTime(DateFmt::MDYLong),
            3 => Format::DateTime(DateFmt::MDLong),
            4 => Format::DateTime(DateFmt::MYLong),
            7 => Format::DateTime(DateFmt::HMS12),
            8 => Format::DateTime(DateFmt::HM12),
            9 => Format::DateTime(DateFmt::MDYShort),
            10 => Format::DateTime(DateFmt::MDShort),
            11 => Format::DateTime(DateFmt::HMS24),
            12 => Format::DateTime(DateFmt::HM24),
            _ => Format::General,
        },
        _ => Format::General,
    }
}

/// The date forms as numbered in the suite's own per-cell extension record.
const EXT_DATE_FORMS: [DateFmt; 8] = [
    DateFmt::MDYShort,
    DateFmt::MDYLong,
    DateFmt::MYShort,
    DateFmt::MYLong,
    DateFmt::MDShort,
    DateFmt::MDLong,
    DateFmt::MonthOnly,
    DateFmt::MonthOnly,
];

impl Sheet {
    /// Imports a Lotus 1-2-3 `.WKS` worksheet: values, labels, formulas,
    /// number formats, protection, column widths and range names. Unknown
    /// records are skipped. A formula that cannot be decompiled is replaced
    /// by the result stored in the file.
    pub fn load_wks(bytes: &[u8]) -> Result<Sheet, String> {
        let recs = records(bytes);
        match recs.first() {
            Some((0x00, _)) => {}
            _ => return Err("Not a Lotus worksheet file.".to_string()),
        }
        let mut sheet = Sheet::new();
        sheet.begin_batch();
        let mut names: Vec<(String, Range)> = Vec::new();
        let mut formulas: Vec<WksFormula> = Vec::new();
        // The cell most recently defined, with its Lotus format byte, for
        // the extension record that may follow it.
        let mut last_cell: Option<(usize, usize, u8)> = None;
        for (kind, pl) in recs {
            let mut this_cell = None;
            match kind {
                0x07 => {
                    if let Some(w) = u16_at(pl, 6) {
                        if (1..=MAX_COL_WIDTH as u16).contains(&w) {
                            sheet.set_default_col_width(w as usize);
                        }
                    }
                }
                0x08 => {
                    if let (Some(col), Some(&w)) = (u16_at(pl, 0), pl.get(2)) {
                        sheet.set_col_width(col as usize, w as usize);
                    }
                }
                0x0b => {
                    if pl.len() >= 24 {
                        let name = cp437(&pl[..16]);
                        let v: Vec<usize> =
                            (0..4).filter_map(|i| u16_at(pl, 16 + i * 2)).map(|v| v as usize).collect();
                        if let [c1, r1, c2, r2] = v[..] {
                            if let Some(rg) = on_grid(r1, c1, r2, c2) {
                                if !name.trim().is_empty() {
                                    names.push((name.trim().to_string(), rg));
                                }
                            }
                        }
                    }
                }
                0x0c..=0x10 => {
                    if let Some((fmt, row, col)) = cell_header(pl) {
                        this_cell = Some((row, col, fmt));
                        let mut align = Align::General;
                        let parsed = match kind {
                            0x0d => u16_at(pl, 5).map(|v| Parsed::Number(v as i16 as f64, None)),
                            0x0e => f64_at(pl, 5).map(|v| {
                                if v.is_finite() {
                                    Parsed::Number(v, None)
                                } else {
                                    Parsed::Formula(Expr::Func(Func::ErrF, Vec::new()))
                                }
                            }),
                            0x0f => pl.get(5..).map(|label| {
                                let (prefix, body) = match label.first() {
                                    Some(&p) if matches!(p, b'\'' | b'"' | b'^' | b'\\') => {
                                        (p, &label[1..])
                                    }
                                    _ => (b'\'', label),
                                };
                                let mut text = cp437(body);
                                match prefix {
                                    b'"' => align = Align::Right,
                                    b'^' => align = Align::Center,
                                    b'\\' if !text.is_empty() => {
                                        // A repeating label fills its column.
                                        let width = sheet.col_width(col).max(1);
                                        text = text.chars().cycle().take(width).collect();
                                    }
                                    _ => {}
                                }
                                Parsed::Text(text)
                            }),
                            0x10 => formula_record(pl).map(|f| {
                                let cached = f.cached;
                                formulas.push(f);
                                // Placeholder until the names are known.
                                if cached.is_finite() {
                                    Parsed::Number(cached, None)
                                } else {
                                    Parsed::Formula(Expr::Func(Func::ErrF, Vec::new()))
                                }
                            }),
                            _ => Some(Parsed::Empty),
                        };
                        if let Some(parsed) = parsed {
                            if let Some(cell) = sheet.ensure(row, col) {
                                cell.fmt = lotus_format(fmt);
                                cell.locked = fmt & 0x80 != 0;
                                cell.align = align;
                            }
                            sheet.store(row, col, parsed);
                        }
                    }
                }
                0x5402 => {
                    // The suite's own extension to the preceding cell. Only
                    // the parts whose meaning is clear from sample files
                    // are used: alignment, style and the exact date form.
                    if let (Some((row, col, fmt)), Some(&b0), Some(&b1)) =
                        (last_cell, pl.first(), pl.get(1))
                    {
                        this_cell = last_cell;
                        let is_date = (fmt >> 4) & 7 == 7 && matches!(fmt & 0x0f, 2..=4);
                        if let Some(cell) = sheet.ensure(row, col) {
                            match b1 & 3 {
                                1 => cell.align = Align::Left,
                                2 => cell.align = Align::Center,
                                3 => cell.align = Align::Right,
                                _ => {}
                            }
                            cell.style = Style {
                                bold: b1 & 0x20 != 0,
                                underline: b1 & 0x40 != 0,
                                italic: b1 & 0x10 != 0,
                            };
                            if is_date && b0 >> 5 == 6 {
                                let form = EXT_DATE_FORMS[((b1 >> 2) & 7) as usize];
                                cell.fmt = Format::DateTime(form);
                            }
                        }
                        sheet.prune(row, col);
                    }
                }
                _ => {}
            }
            last_cell = this_cell;
        }
        for (name, rg) in names {
            sheet.set_name(&name, rg);
        }
        for f in formulas {
            if let Some(text) = &f.text {
                if let Ok(parsed @ Parsed::Formula(_)) = sheet.parse_input(text) {
                    sheet.store(f.row, f.col, parsed);
                }
            }
        }
        sheet.end_batch();
        Ok(sheet)
    }
}
