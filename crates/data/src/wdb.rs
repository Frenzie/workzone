//! Import of the original binary database files.
//!
//! The file is a stream of records: little-endian u16 type, u16 length, payload.
//! What is read here (everything else is skipped):
//!
//! * 0x000B  field: 16-byte NUL-terminated name, u16 column at offset 16
//! * 0x0008  list column width: u16 column, u8 width
//! * 0x000C..0x0010  cells (blank, integer, number, label, formula with cached value);
//!   column = field, row = record
//! * 0x5409 / 0x540A  form items (12 bytes each) and the label text pool;
//!   0x541B carries 6 style bytes per form item
//! * 0x540F  the formula of a calculated field (see `expand_field_formula`)
//! * 0x5410..0x5411  brackets a template cell that is not record data
//! * 0x5417..0x5418  brackets a report definition (name, column widths, row
//!   types in 0x5419, and the report's own cells)
//! * 0x5423  page size and margins in 1/1440 inch
//!
//! Every read is bounds-checked; damaged files give a partial database or an
//! error, never a panic.

use crate::cx::*;
use crate::model::*;
use crate::report::{Report, ReportRow, RowKind, REPORT_COLS, REPORT_ROWS};
use std::collections::HashMap;

const CP437_HIGH: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";

fn cp437(bytes: &[u8]) -> String {
    let high: Vec<char> = CP437_HIGH.chars().collect();
    bytes
        .iter()
        .map(|&b| {
            if b < 0x20 {
                ' '
            } else if b < 0x80 {
                b as char
            } else {
                high.get((b - 0x80) as usize).copied().unwrap_or('?')
            }
        })
        .collect()
}

fn u16_at(b: &[u8], off: usize) -> Option<usize> {
    let s = b.get(off..off + 2)?;
    Some(u16::from_le_bytes([s[0], s[1]]) as usize)
}

fn f64_at(b: &[u8], off: usize) -> Option<f64> {
    let s = b.get(off..off + 8)?;
    let mut a = [0u8; 8];
    a.copy_from_slice(s);
    Some(f64::from_le_bytes(a))
}

/// NUL-terminated text starting at `off`.
fn zstr(b: &[u8], off: usize) -> String {
    let s = b.get(off..).unwrap_or(&[]);
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    cp437(&s[..end])
}

/// The number format held in a cell's format byte.
pub fn format_from_byte(b: u8) -> Format {
    let d = (b & 0x0f).min(7);
    match (b >> 4) & 7 {
        0 => Format::Fixed(d),
        1 => Format::Exponential(d),
        2 => Format::Currency(d),
        3 => Format::Percent(d),
        4 => Format::Comma(d),
        7 => match b & 0x0f {
            2 | 9 => Format::DateTime(DateFmt::MDYShort),
            3 | 10 => Format::DateTime(DateFmt::MDShort),
            4 => Format::DateTime(DateFmt::MYShort),
            7 => Format::DateTime(DateFmt::HMS12),
            8 => Format::DateTime(DateFmt::HM12),
            11 => Format::DateTime(DateFmt::HMS24),
            12 => Format::DateTime(DateFmt::HM24),
            _ => Format::General,
        },
        _ => Format::General,
    }
}

/// Turn the byte-code of a report formula back into text. Only what reports
/// use is understood: field references, constants, arithmetic and the
/// summary functions. Returns None for anything else.
fn decode_formula(code: &[u8], names: &dyn Fn(usize) -> Option<String>) -> Option<String> {
    let mut stack: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < code.len() {
        let op = code[i];
        i += 1;
        match op {
            0x00 => {
                let v = f64_at(code, i)?;
                i += 8;
                stack.push(num_text(v));
            }
            0x01 => {
                let col = u16_at(code, i)?;
                i += 4;
                stack.push(names(col)?);
            }
            0x02 => {
                let col = u16_at(code, i)?;
                i += 8;
                if i > code.len() {
                    return None;
                }
                stack.push(names(col)?);
            }
            0x03 => break,
            0x04 => {
                let a = stack.pop()?;
                stack.push(format!("({})", a));
            }
            0x05 => {
                let s = code.get(i..i + 2)?;
                i += 2;
                stack.push(i16::from_le_bytes([s[0], s[1]]).to_string());
            }
            0x06 => {
                let s = zstr(code, i);
                i += code.get(i..)?.iter().position(|&c| c == 0)? + 1;
                stack.push(format!("\"{}\"", s));
            }
            0x08 | 0x17 | 0x16 => {
                let a = stack.pop()?;
                stack.push(format!("{}{}", if op == 0x08 { "-" } else if op == 0x16 { "~" } else { "+" }, a));
            }
            0x09..=0x15 => {
                let b = stack.pop()?;
                let a = stack.pop()?;
                let sym = ["+", "-", "*", "/", "^", "=", "<>", "<=", ">=", "<", ">", "&", "|"][(op - 0x09) as usize];
                stack.push(format!("{}{}{}", a, sym, b));
            }
            0x50..=0x54 | 0x62 | 0x63 => {
                let argc = *code.get(i)? as usize;
                i += 1;
                if argc != 1 {
                    return None;
                }
                let a = stack.pop()?;
                let name = match op {
                    0x50 => "SUM",
                    0x51 => "AVG",
                    0x52 => "COUNT",
                    0x53 => "MIN",
                    0x54 => "MAX",
                    0x62 => "STD",
                    _ => "VAR",
                };
                stack.push(format!("{}({})", name, a));
            }
            _ => return None,
        }
    }
    if stack.len() == 1 {
        stack.pop().map(|s| format!("={}", s))
    } else {
        None
    }
}

/// A field formula (record 0x540F): u8 field, u16 kind (7 = formula), u16,
/// u16 length of the operand table, the table (4 bytes per operand: flags,
/// column distance, u16 row distance in 12 bits), then byte-code in which
/// every 0x01 takes the next operand from the table. Returns the field, the
/// byte-code rewritten with the operands in line (absolute column, row
/// distance) and whether it only looks at its own record.
fn expand_field_formula(p: &[u8]) -> Option<(usize, Vec<u8>, bool)> {
    let field = *p.first()? as usize;
    if u16_at(p, 1)? != 7 {
        return None;
    }
    let tlen = u16_at(p, 5)?;
    let table = p.get(7..7 + tlen)?;
    let code = p.get(7 + tlen..)?;
    let mut out = Vec::new();
    let mut same = true;
    let mut var = 0usize;
    let mut i = 0usize;
    while i < code.len() {
        let op = code[i];
        match op {
            0x00 => {
                out.extend_from_slice(code.get(i..i + 9)?);
                i += 9;
            }
            0x05 => {
                out.extend_from_slice(code.get(i..i + 3)?);
                i += 3;
            }
            0x01 => {
                let e = table.get(var * 4..var * 4 + 4)?;
                var += 1;
                let dist = e[1] as i64;
                // flag bit 3: the column lies to the left
                let col = if e[0] & 0x08 != 0 { field as i64 - dist } else { field as i64 + dist };
                if !(0..MAX_FIELDS as i64).contains(&col) {
                    return None;
                }
                let row = u16::from_le_bytes([e[2], e[3]]) & 0x0fff;
                if row != 0 {
                    same = false;
                }
                out.push(0x01);
                out.extend_from_slice(&(col as u16).to_le_bytes());
                out.extend_from_slice(&row.to_le_bytes());
                i += 1;
            }
            0x03 => {
                out.push(op);
                return Some((field, out, same));
            }
            0x04 | 0x08..=0x17 => {
                out.push(op);
                i += 1;
            }
            _ => return None,
        }
    }
    None
}

/// Calculates expanded byte-code. `look(column, row distance)` supplies the operands.
fn eval_code(code: &[u8], look: &dyn Fn(usize, i64) -> f64) -> Option<f64> {
    let mut st: Vec<f64> = Vec::new();
    let mut i = 0usize;
    let truth = |b: bool| if b { 1.0 } else { 0.0 };
    while i < code.len() {
        let op = code[i];
        i += 1;
        match op {
            0x00 => {
                st.push(f64_at(code, i)?);
                i += 8;
            }
            0x01 => {
                let col = u16_at(code, i)?;
                let row = u16_at(code, i + 2)? as i64;
                i += 4;
                st.push(look(col, if row >= 0x800 { row - 0x1000 } else { row }));
            }
            0x03 => break,
            0x04 | 0x17 => {}
            0x05 => {
                let s = code.get(i..i + 2)?;
                i += 2;
                st.push(i16::from_le_bytes([s[0], s[1]]) as f64);
            }
            0x08 => {
                let a = st.pop()?;
                st.push(-a);
            }
            0x16 => {
                let a = st.pop()?;
                st.push(truth(a == 0.0));
            }
            0x09..=0x15 => {
                let b = st.pop()?;
                let a = st.pop()?;
                st.push(match op {
                    0x09 => a + b,
                    0x0A => a - b,
                    0x0B => a * b,
                    0x0C => a / b,
                    0x0D => a.powf(b),
                    0x0E => truth(a == b),
                    0x0F => truth(a != b),
                    0x10 => truth(a <= b),
                    0x11 => truth(a >= b),
                    0x12 => truth(a < b),
                    0x13 => truth(a > b),
                    0x14 => truth(a != 0.0 && b != 0.0),
                    _ => truth(a != 0.0 || b != 0.0),
                });
            }
            _ => return None,
        }
    }
    if st.len() == 1 {
        st.pop()
    } else {
        None
    }
}

#[derive(Default)]
struct ColInfo {
    fmt: Option<u8>,
    locked: Option<bool>,
    labels: usize,
    centered: usize,
}

struct RepBuild {
    name: String,
    widths: Vec<(usize, usize)>,
    kinds: HashMap<usize, usize>,
    /// (row, col, format byte, kind of cell, payload)
    cells: Vec<(usize, usize, CellData)>,
}

enum CellData {
    Text(String),
    Num(f64, u8),
    Code(Vec<u8>, f64, u8),
}

enum Section {
    Main,
    Skip,
    Report,
}

pub fn load_wdb(data: &[u8]) -> Result<Database, String> {
    let mut names: HashMap<usize, String> = HashMap::new();
    let mut widths: HashMap<usize, usize> = HashMap::new();
    let mut cols: HashMap<usize, ColInfo> = HashMap::new();
    let mut cells: Vec<(usize, usize, String)> = Vec::new(); // (row, col, raw entry)
    let mut items: Vec<u8> = Vec::new();
    let mut item_styles: Vec<u8> = Vec::new();
    let mut pool: Vec<u8> = Vec::new();
    let mut page: Option<Vec<usize>> = None;
    let mut reports: Vec<RepBuild> = Vec::new();
    let mut formulas: Vec<(usize, Vec<u8>, bool)> = Vec::new();
    let mut cur_rep: Option<RepBuild> = None;
    let mut section = Section::Main;
    let mut records_seen = 0usize;

    let mut pos = 0usize;
    while pos + 4 <= data.len() {
        let typ = u16_at(data, pos).unwrap_or(0);
        let len = u16_at(data, pos + 2).unwrap_or(0);
        let p = match data.get(pos + 4..pos + 4 + len) {
            Some(p) => p,
            None => break, // cut-off file: keep what we have
        };
        pos += 4 + len;
        records_seen += 1;
        match typ {
            0x0001 => break,
            0x5410 => {
                if matches!(section, Section::Main) {
                    section = Section::Skip;
                }
                continue;
            }
            0x5411 => {
                if matches!(section, Section::Skip) {
                    section = Section::Main;
                }
                continue;
            }
            0x5417 => {
                if let Some(r) = cur_rep.take() {
                    reports.push(r);
                }
                let name_bytes = p.get(..16.min(p.len())).unwrap_or(&[]);
                cur_rep = Some(RepBuild { name: zstr(name_bytes, 0), widths: Vec::new(), kinds: HashMap::new(), cells: Vec::new() });
                section = Section::Report;
                continue;
            }
            0x5418 => {
                if let Some(r) = cur_rep.take() {
                    reports.push(r);
                }
                section = Section::Main;
                continue;
            }
            _ => {}
        }
        match section {
            Section::Skip => {}
            Section::Main => match typ {
                0x000B => {
                    if let Some(col) = u16_at(p, 16) {
                        if col < MAX_FIELDS {
                            names.insert(col, zstr(&p[..16], 0));
                        }
                    }
                }
                0x0008 => {
                    if let (Some(col), Some(&w)) = (u16_at(p, 0), p.get(2)) {
                        if col < MAX_FIELDS && w > 0 {
                            widths.insert(col, (w as usize).min(MAX_WIDTH));
                        }
                    }
                }
                0x000C..=0x0010 => {
                    let (fmt, col, row) = match (p.first(), u16_at(p, 1), u16_at(p, 3)) {
                        (Some(&f), Some(c), Some(r)) => (f, c, r),
                        _ => continue,
                    };
                    if col >= MAX_FIELDS || row >= MAX_RECORDS {
                        continue;
                    }
                    let info = cols.entry(col).or_default();
                    if info.locked.is_none() {
                        info.locked = Some(fmt & 0x80 != 0);
                    }
                    let numeric = |info: &mut ColInfo, x: f64| -> Option<String> {
                        if !x.is_finite() {
                            return None;
                        }
                        if info.fmt.is_none() && !matches!(format_from_byte(fmt), Format::General) {
                            info.fmt = Some(fmt);
                        }
                        Some(number_entry(x, format_from_byte(fmt)))
                    };
                    let raw = match typ {
                        0x000D => p.get(5..7).and_then(|s| numeric(info, i16::from_le_bytes([s[0], s[1]]) as f64)),
                        0x000E | 0x0010 => f64_at(p, 5).and_then(|x| numeric(info, x)),
                        0x000F => {
                            info.labels += 1;
                            if p.get(5) == Some(&b'^') {
                                info.centered += 1;
                            }
                            let t = zstr(p, 6);
                            let t = t.trim_end();
                            if t.is_empty() {
                                None
                            } else if matches!(calc::parse_entry(t), Entry::Text(_)) && !t.starts_with('"') {
                                Some(t.to_string())
                            } else {
                                // digits stored as text (zip codes, phone numbers) stay text
                                Some(format!("\"{}", t))
                            }
                        }
                        _ => None,
                    };
                    if let Some(raw) = raw {
                        cells.push((row, col, raw));
                    }
                }
                0x5409 => items.extend_from_slice(p),
                0x541B => item_styles.extend_from_slice(p),
                0x540A => pool.extend_from_slice(p),
                0x540F => {
                    if let Some(f) = expand_field_formula(p) {
                        formulas.push(f);
                    }
                }
                0x5423 => {
                    if page.is_none() {
                        page = Some((0..p.len() / 2).filter_map(|i| u16_at(p, i * 2)).collect());
                    }
                }
                _ => {}
            },
            Section::Report => {
                let rep = match cur_rep.as_mut() {
                    Some(r) => r,
                    None => continue,
                };
                match typ {
                    0x0008 => {
                        if let (Some(col), Some(&w)) = (u16_at(p, 0), p.get(2)) {
                            if col < REPORT_COLS && w > 0 {
                                rep.widths.push((col, (w as usize).min(MAX_WIDTH)));
                            }
                        }
                    }
                    0x5419 => {
                        if let (Some(row), Some(kind)) = (u16_at(p, 0), u16_at(p, 2)) {
                            rep.kinds.insert(row, kind);
                        }
                    }
                    0x000D..=0x0010 => {
                        let (fmt, col, row) = match (p.first(), u16_at(p, 1), u16_at(p, 3)) {
                            (Some(&f), Some(c), Some(r)) => (f, c, r),
                            _ => continue,
                        };
                        if col >= REPORT_COLS || row >= REPORT_ROWS {
                            continue;
                        }
                        let cell = match typ {
                            0x000D => p.get(5..7).map(|s| CellData::Num(i16::from_le_bytes([s[0], s[1]]) as f64, fmt)),
                            0x000E => f64_at(p, 5).map(|x| CellData::Num(x, fmt)),
                            0x000F => Some(CellData::Text(zstr(p, 6))),
                            _ => {
                                let n = u16_at(p, 13).unwrap_or(0);
                                let code = p.get(15..15 + n).or_else(|| p.get(15..)).unwrap_or(&[]).to_vec();
                                f64_at(p, 5).map(|x| CellData::Code(code, x, fmt))
                            }
                        };
                        if let Some(c) = cell {
                            rep.cells.push((row, col, c));
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    if let Some(r) = cur_rep.take() {
        reports.push(r);
    }

    let mut nfields = names.keys().copied().max().map_or(0, |m| m + 1);
    if let Some(m) = cells.iter().map(|c| c.1).max() {
        nfields = nfields.max(m + 1);
    }
    if nfields == 0 || records_seen < 2 {
        return Err("Not a database file.".to_string());
    }
    let nfields = nfields.min(MAX_FIELDS);

    let mut db = Database::new();
    let mut raw_len: Vec<usize> = Vec::new(); // name length as stored (with trailing blanks)
    for c in 0..nfields {
        let stored = names.get(&c).cloned().unwrap_or_default();
        raw_len.push(stored.chars().count());
        let name = db.unique_name(&stored);
        let mut f = Field::new(&name);
        f.width = widths.get(&c).copied().unwrap_or(DEFAULT_WIDTH).clamp(1, MAX_WIDTH);
        if let Some(info) = cols.get(&c) {
            if let Some(b) = info.fmt {
                f.format = format_from_byte(b);
            }
            f.locked = info.locked.unwrap_or(true);
            if info.labels > 0 && info.centered * 2 > info.labels {
                f.align = Align::Center;
            }
        }
        db.fields.push(f);
    }
    let nrec = cells.iter().map(|c| c.0 + 1).max().unwrap_or(0).min(MAX_RECORDS);
    db.records = vec![Record::default(); nrec];
    for (row, col, raw) in cells {
        if row < nrec && col < nfields {
            let r = &mut db.records[row];
            if r.cells.len() <= col {
                r.cells.resize(col + 1, String::new());
            }
            r.cells[col] = raw;
        }
    }

    // calculated fields
    for (field, code, same_record) in formulas {
        if field >= nfields {
            continue;
        }
        if same_record {
            // a formula over the fields of the same record becomes a calculated
            // field, provided it agrees with every value the file holds for it
            let field_name = |c: usize| db.fields.get(c).map(|f| f.name.clone());
            let text = match decode_formula(&code, &field_name) {
                Some(t) => t,
                None => continue,
            };
            let agrees = (0..nrec).all(|r| match db.value(r, field) {
                Value::Number(stored) => matches!(db.eval_for_record(&text, r), Value::Number(x) if (x - stored).abs() <= 1e-6 * stored.abs().max(1.0)),
                _ => true,
            });
            if agrees {
                db.set_formula(field, Some(text));
            }
        } else {
            // a formula that looks at the record before (a running balance):
            // work the values out once, keeping what the file already holds
            for r in 0..nrec {
                if !db.raw(r, field).is_empty() {
                    continue;
                }
                let look = |col: usize, off: i64| -> f64 {
                    let rr = r as i64 + off;
                    if rr < 0 || rr >= nrec as i64 {
                        return 0.0;
                    }
                    match db.value(rr as usize, col) {
                        Value::Number(x) => x,
                        _ => 0.0,
                    }
                };
                let v = match eval_code(&code, &look) {
                    Some(v) if v.is_finite() => v,
                    _ => break,
                };
                let v = (v * 1e8).round() / 1e8;
                db.set_raw(r, field, &num_text(v));
            }
        }
    }

    // form layout
    let mut n = 0usize;
    while (n + 1) * 12 <= items.len() {
        let it = &items[n * 12..(n + 1) * 12];
        let style = item_styles.get(n * 6 + 3).copied().unwrap_or(0);
        n += 1;
        let kind = u16_at(it, 0).unwrap_or(0xffff);
        let row = u16_at(it, 2).unwrap_or(0);
        let col = u16_at(it, 4).unwrap_or(0);
        if row >= FORM_ROWS || col >= FORM_COLS {
            continue;
        }
        match kind {
            0 => {
                let off = u16_at(it, 6).unwrap_or(usize::MAX);
                if off < pool.len() {
                    let text = zstr(&pool, off);
                    if !text.trim().is_empty() {
                        let st = Style { bold: style & 0x20 != 0, underline: style & 0x40 != 0, italic: false };
                        db.form.push(FormItem::Label { row, col, text, style: st });
                    }
                }
            }
            1 => {
                let field = u16_at(it, 6).unwrap_or(usize::MAX);
                let width = u16_at(it, 8).unwrap_or(0);
                let flags = u16_at(it, 10).unwrap_or(0);
                if field >= nfields {
                    continue;
                }
                let show_name = flags & 1 != 0;
                if show_name {
                    // the stored width covers "Name: " as well; keep the entry area where it was
                    let entry_col = col + raw_len[field] + 2;
                    let name_len = db.fields[field].name.chars().count();
                    let w = width.saturating_sub(raw_len[field] + 2).clamp(1, MAX_WIDTH);
                    db.form.push(FormItem::Field { row, col: entry_col.saturating_sub(name_len + 2), field, width: w, show_name });
                } else {
                    db.form.push(FormItem::Field { row, col, field, width: width.clamp(1, MAX_WIDTH), show_name });
                }
            }
            _ => {}
        }
    }
    if db.form.iter().all(|it| it.field().is_none()) {
        let labels = std::mem::take(&mut db.form);
        db.make_default_form();
        if !labels.is_empty() && db.form.is_empty() {
            db.form = labels;
        }
    }

    // page setup: top, bottom, left, right, length, width, first page number
    if let Some(v) = page {
        if v.len() >= 7 {
            let inch = |x: usize| x as f64 / 1440.0;
            let (top, bottom, left, right, length, width) = (inch(v[0]), inch(v[1]), inch(v[2]), inch(v[3]), inch(v[4]), inch(v[5]));
            if (1.0..=30.0).contains(&length) && (1.0..=30.0).contains(&width) && length - top - bottom >= 0.5 && width - left - right >= 1.0 {
                db.setup.top = top;
                db.setup.bottom = bottom;
                db.setup.left = left;
                db.setup.right = right;
                db.setup.length = length;
                db.setup.width = width;
                db.setup.first_page = (v[6] as u32).max(1);
                if v.len() >= 11 && v[9] > 0 && v[10] > 0 {
                    db.setup.header_margin = inch(v[9]).min(top);
                    db.setup.footer_margin = inch(v[10]).min(bottom);
                }
            }
        }
    }

    // reports
    for rb in reports.into_iter().take(MAX_REPORTS) {
        let mut name = rb.name.trim().to_string();
        if name.is_empty() {
            name = format!("Report{}", db.reports.len() + 1);
        }
        let mut rep = Report::new(&name);
        for (c, w) in rb.widths {
            rep.set_width(c, w);
        }
        let mut nrows = rb.kinds.keys().copied().max().map_or(0, |m| m + 1);
        if let Some(m) = rb.cells.iter().map(|c| c.0 + 1).max() {
            nrows = nrows.max(m);
        }
        let nrows = nrows.min(REPORT_ROWS);
        for r in 0..nrows {
            let kind = match rb.kinds.get(&r).copied() {
                Some(8) => RowKind::IntrReport,
                Some(6) | Some(7) => RowKind::IntrPage,
                Some(5) | None => RowKind::Record,
                Some(_) => RowKind::SummReport,
            };
            rep.rows.push(ReportRow::new(kind));
        }
        let field_name = |c: usize| db.fields.get(c).map(|f| f.name.clone());
        for (row, col, cell) in rb.cells {
            if row >= nrows {
                continue;
            }
            let text = match cell {
                CellData::Text(t) => {
                    if t.starts_with('=') {
                        format!("\"{}", t)
                    } else {
                        t
                    }
                }
                CellData::Num(x, fmt) => {
                    if x.is_finite() {
                        styled_number_entry(x, format_from_byte(fmt))
                    } else {
                        String::new()
                    }
                }
                CellData::Code(code, cached, fmt) => match decode_formula(&code, &field_name) {
                    Some(f) => f,
                    None if cached.is_finite() => styled_number_entry(cached, format_from_byte(fmt)),
                    None => String::new(),
                },
            };
            rep.rows[row].set(col, &text);
        }
        // rows must run from introductions to summaries
        rep.rows.sort_by_key(|r| r.kind.rank());
        db.reports.push(rep);
    }
    Ok(db)
}
