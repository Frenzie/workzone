//! Best-effort import of the original binary .WPS word processor files.
//!
//! Layout as found in the sample files (all values little-endian):
//!
//! ```text
//! 0x00  01 FE              signature
//! 0x1A  u32  start of the header paragraph   (FFFFFFFF = none)
//! 0x1E  u32  start of the footer paragraph   (FFFFFFFF = none)
//! 0x22  u32  start of the body text
//! 0x26  u32  end of the body text
//! 0x2A  u32  end of file
//! 0x2E  u32  offset of the character-format page table, 0x32 u16 its size
//! 0x34  u32  offset of the paragraph-format page table, 0x38 u16 its size
//! 0x64  u16  top, bottom, left, right margin, page length, page width (twips)
//! 0x70  u16  first page number
//! 0x100      text, code page 437, paragraphs end with CR LF
//! ```
//! A page table is `u32 first, u32 limit × n, u16 page × n`; each page is 128 bytes at
//! `page × 128`: `u32 first, u32 limit × count, u8 offset × count, ..., u8 count` with the
//! format descriptions (`u8 length, bytes`) stored at the given offsets (0 = default).

use crate::model::*;
use common::print::PageSetup;

const HIGH: [char; 128] = [
    'Ç', 'ü', 'é', 'â', 'ä', 'à', 'å', 'ç', 'ê', 'ë', 'è', 'ï', 'î', 'ì', 'Ä', 'Å', 'É', 'æ', 'Æ', 'ô', 'ö', 'ò', 'û', 'ù', 'ÿ', 'Ö', 'Ü', '¢', '£', '¥',
    '₧', 'ƒ', 'á', 'í', 'ó', 'ú', 'ñ', 'Ñ', 'ª', 'º', '¿', '⌐', '¬', '½', '¼', '¡', '«', '»', '░', '▒', '▓', '│', '┤', '╡', '╢', '╖', '╕', '╣', '║', '╗',
    '╝', '╜', '╛', '┐', '└', '┴', '┬', '├', '─', '┼', '╞', '╟', '╚', '╔', '╩', '╦', '╠', '═', '╬', '╧', '╨', '╤', '╥', '╙', '╘', '╒', '╓', '╫', '╪', '┘',
    '┌', '█', '▄', '▌', '▐', '▀', 'α', 'ß', 'Γ', 'π', 'Σ', 'σ', 'µ', 'τ', 'Φ', 'Θ', 'Ω', 'δ', '∞', 'φ', 'ε', '∩', '≡', '±', '≥', '≤', '⌠', '⌡', '÷', '≈',
    '°', '∙', '·', '√', 'ⁿ', '²', '■', '\u{00A0}',
];

/// One byte of the DOS character set (code page 437) as a Unicode character.
pub fn cp437(b: u8) -> char {
    if b < 0x80 {
        b as char
    } else {
        HIGH[(b - 0x80) as usize]
    }
}

pub struct Imported {
    pub paras: Vec<Para>,
    pub setup: PageSetup,
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(o)?, *b.get(o + 1)?]))
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes([*b.get(o)?, *b.get(o + 1)?, *b.get(o + 2)?, *b.get(o + 3)?]))
}

/// A run of file positions `..limit` that share one format description.
struct Run {
    limit: usize,
    prop: Vec<u8>,
}

/// Read every format run reachable from a page table.
fn read_runs(b: &[u8], table: usize, size: usize) -> Vec<Run> {
    let mut runs = Vec::new();
    if size < 10 || table == 0 || table.saturating_add(size) > b.len() {
        return runs;
    }
    let n = (size - 4) / 6;
    for k in 0..n.min(4096) {
        let page = match u16_at(b, table + 4 + 4 * n + 2 * k) {
            Some(p) => p as usize * 128,
            None => break,
        };
        if page < 0x80 || page + 128 > b.len() {
            continue;
        }
        let count = b[page + 127] as usize;
        if count == 0 || 4 + 5 * count > 127 {
            continue;
        }
        for i in 0..count {
            let limit = match u32_at(b, page + 4 + 4 * i) {
                Some(l) => l as usize,
                None => break,
            };
            let off = b[page + 4 + 4 * count + i] as usize;
            let mut prop = Vec::new();
            if off != 0 && off < 127 {
                let len = b[page + off] as usize;
                if off + 1 + len <= 127 {
                    prop = b[page + off + 1..page + off + 1 + len].to_vec();
                }
            }
            runs.push(Run { limit, prop });
        }
    }
    runs.sort_by_key(|r| r.limit);
    runs
}

fn prop_for(runs: &[Run], pos: usize) -> &[u8] {
    let i = runs.partition_point(|r| r.limit <= pos);
    runs.get(i).map(|r| r.prop.as_slice()).unwrap_or(&[])
}

/// Character format: only bold and italic (bits 0 and 1 of the first byte) are understood.
fn char_style(prop: &[u8]) -> u8 {
    let mut st = 0;
    if let Some(&f) = prop.first() {
        if f & 1 != 0 {
            st |= ST_BOLD;
        }
        if f & 2 != 0 {
            st |= ST_ITALIC;
        }
    }
    st
}

fn twips(v: i16) -> f64 {
    // snap to the character grid so indents survive a round trip through the dialogs
    ((v as f64 / 1440.0) * 100.0).round() / 100.0
}

/// Paragraph format: three leading bytes, then (code, value) entries. Parsing stops
/// at the first code that is not understood.
fn para_fmt(prop: &[u8]) -> ParaFmt {
    let mut f = ParaFmt::default();
    let mut i = 3;
    while i < prop.len() {
        let code = prop[i];
        match code {
            0x05 => {
                if let Some(&v) = prop.get(i + 1) {
                    f.align = Align::from_index(v as usize & 3);
                }
                i += 2;
            }
            0x0F => {
                let size = match prop.get(i + 1) {
                    Some(&s) => s as usize,
                    None => break,
                };
                let data = match prop.get(i + 2..i + 2 + size) {
                    Some(d) => d,
                    None => break,
                };
                if size >= 2 {
                    let n = data[1] as usize;
                    if 2 + 3 * n <= size {
                        for k in 0..n {
                            let pos = u16::from_le_bytes([data[2 + 2 * k], data[3 + 2 * k]]) as f64 / 1440.0;
                            let kind = data[2 + 2 * n + k];
                            if pos > 0.0 && pos < 22.0 {
                                f.set_tab(TabStop { pos: (pos * 100.0).round() / 100.0, align: TabAlign::from_index(kind as usize & 3), leader: ' ' });
                            }
                        }
                    }
                }
                i += 2 + size;
            }
            0x11 | 0x12 | 0x14 | 0x15 | 0x16 | 0x17 => {
                let v = match (prop.get(i + 1), prop.get(i + 2)) {
                    (Some(&a), Some(&b)) => i16::from_le_bytes([a, b]),
                    _ => break,
                };
                match code {
                    0x11 => f.right = twips(v).clamp(0.0, 10.0),
                    0x12 => f.left = twips(v).clamp(0.0, 10.0),
                    0x14 => f.first = twips(v).clamp(-10.0, 10.0),
                    0x15 => {
                        if v >= 120 {
                            f.spacing = ((v as f64 / 240.0) * 2.0).round() / 2.0;
                        }
                    }
                    0x16 => f.before = (v as f64 / 240.0).round().clamp(0.0, 20.0),
                    _ => f.after = (v as f64 / 240.0).round().clamp(0.0, 20.0),
                }
                i += 3;
            }
            _ => break,
        }
    }
    if f.left + f.first < 0.0 {
        f.first = -f.left;
    }
    f
}

/// Header or footer paragraph text as a header/footer definition: tabs separate the
/// left, centred and right parts; byte 2 is the page number.
fn header_def(bytes: &[u8]) -> String {
    let mut parts: Vec<String> = vec![String::new()];
    for &b in bytes {
        match b {
            0x0D | 0x0A => break,
            0x09 => parts.push(String::new()),
            0x02 => parts.last_mut().unwrap().push_str("&p"),
            b'&' => parts.last_mut().unwrap().push_str("&&"),
            b if b < 0x20 => {}
            b => parts.last_mut().unwrap().push(cp437(b)),
        }
    }
    let mut out = String::new();
    for (i, p) in parts.iter().enumerate().take(3) {
        if !p.trim().is_empty() {
            out.push_str(["&l", "&c", "&r"][i]);
            out.push_str(p.trim());
        }
    }
    out
}

pub fn import(b: &[u8]) -> Result<Imported, String> {
    if b.len() < 0x100 || b[0] != 0x01 || b[1] != 0xFE {
        return Err("Not a word processor file.".to_string());
    }
    let len = b.len();
    let valid = |v: Option<u32>| -> Option<usize> {
        match v {
            Some(x) if x != 0xFFFF_FFFF && (x as usize) >= 0x100 && (x as usize) <= len => Some(x as usize),
            _ => None,
        }
    };
    let head = valid(u32_at(b, 0x1A));
    let foot = valid(u32_at(b, 0x1E));
    let body0 = valid(u32_at(b, 0x22)).unwrap_or(0x100);
    let body1 = match valid(u32_at(b, 0x26)) {
        Some(e) if e >= body0 => e,
        // no usable end: stop at the first NUL byte after the text start
        _ => body0 + b[body0..].iter().position(|&c| c == 0).unwrap_or(len - body0),
    };

    let mut setup = PageSetup { header: String::new(), footer: String::new(), ..PageSetup::default() };
    if let Some(h) = head {
        let end = foot.unwrap_or(body0).clamp(h, len);
        setup.header = header_def(&b[h..end]);
    }
    if let Some(f) = foot {
        let end = body0.clamp(f, len);
        setup.footer = header_def(&b[f..end]);
    }
    // page size and margins in twips
    let dims: Vec<f64> = (0..6).map(|k| u16_at(b, 0x64 + 2 * k).unwrap_or(0) as f64 / 1440.0).collect();
    let (top, bottom, left, right, length, width) = (dims[0], dims[1], dims[2], dims[3], dims[4], dims[5]);
    if (1.0..=22.0).contains(&length) && (1.0..=22.0).contains(&width) && length - top - bottom >= 1.0 && width - left - right >= 1.0 {
        setup.top = top;
        setup.bottom = bottom;
        setup.left = left;
        setup.right = right;
        setup.length = length;
        setup.width = width;
    }
    if let Some(fp) = u16_at(b, 0x70) {
        if (1..10000).contains(&fp) {
            setup.first_page = fp as u32;
        }
    }

    let char_runs = read_runs(b, u32_at(b, 0x2E).unwrap_or(0) as usize, u16_at(b, 0x32).unwrap_or(0) as usize);
    let para_runs = read_runs(b, u32_at(b, 0x34).unwrap_or(0) as usize, u16_at(b, 0x38).unwrap_or(0) as usize);

    let mut paras: Vec<Para> = Vec::new();
    let mut cur = Para::new(ParaFmt::default());
    let mut start = body0;
    let mut i = body0;
    while i < body1 {
        let c = b[i];
        match c {
            0x0D | 0x0A => {
                // CR LF (or a lone CR or LF) ends the paragraph
                if c == 0x0D && i + 1 < body1 && b[i + 1] == 0x0A {
                    i += 1;
                }
                cur.fmt = para_fmt(prop_for(&para_runs, start));
                paras.push(std::mem::replace(&mut cur, Para::new(ParaFmt::default())));
                start = i + 1;
            }
            0x09 => cur.text.push(Ch { c: TAB, st: char_style(prop_for(&char_runs, i)) }),
            0x02 => cur.text.push(Ch { c: CODE_PAGE, st: char_style(prop_for(&char_runs, i)) }),
            c if c < 0x20 => {}
            c => cur.text.push(Ch { c: cp437(c), st: char_style(prop_for(&char_runs, i)) }),
        }
        i += 1;
    }
    if !cur.text.is_empty() || paras.is_empty() {
        cur.fmt = para_fmt(prop_for(&para_runs, start));
        paras.push(cur);
    }
    Ok(Imported { paras, setup })
}
