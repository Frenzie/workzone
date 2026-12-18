//! Small bridge to the spreadsheet engine: the shared value/format types plus
//! text codes for formats, alignments and styles used by the native file format.

pub use calc::{Align, DateFmt, Entry, Format, NameResolver, Style, Value};

pub const DATE_FMTS: [DateFmt; 11] = [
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

/// A short text code for a format (`G`, `F2`, `C2`, `M0`, `P1`, `E2`, `TF`, `D0`..`D10`).
pub fn fmt_code(f: Format) -> String {
    match f {
        Format::General => "G".to_string(),
        Format::Fixed(n) => format!("F{}", n),
        Format::Currency(n) => format!("C{}", n),
        Format::Comma(n) => format!("M{}", n),
        Format::Percent(n) => format!("P{}", n),
        Format::Exponential(n) => format!("E{}", n),
        Format::TrueFalse => "TF".to_string(),
        Format::DateTime(d) => format!("D{}", DATE_FMTS.iter().position(|x| *x == d).unwrap_or(0)),
    }
}

pub fn fmt_from_code(s: &str) -> Format {
    let s = s.trim();
    if s == "TF" {
        return Format::TrueFalse;
    }
    let mut it = s.chars();
    let kind = it.next().unwrap_or('G');
    let n: usize = it.as_str().parse().unwrap_or(2);
    let d = n.min(7) as u8;
    match kind {
        'F' => Format::Fixed(d),
        'C' => Format::Currency(d),
        'M' => Format::Comma(d),
        'P' => Format::Percent(d),
        'E' => Format::Exponential(d),
        'D' => Format::DateTime(DATE_FMTS[n.min(DATE_FMTS.len() - 1)]),
        _ => Format::General,
    }
}

pub fn align_code(a: Align) -> char {
    match a {
        Align::General => 'G',
        Align::Left => 'L',
        Align::Right => 'R',
        Align::Center => 'C',
    }
}

pub fn align_from_code(s: &str) -> Align {
    match s.trim() {
        "L" => Align::Left,
        "R" => Align::Right,
        "C" => Align::Center,
        _ => Align::General,
    }
}

pub fn style_bits(s: Style) -> u8 {
    (s.bold as u8) | ((s.underline as u8) << 1) | ((s.italic as u8) << 2)
}

pub fn style_from_bits(b: u8) -> Style {
    Style { bold: b & 1 != 0, underline: b & 2 != 0, italic: b & 4 != 0 }
}

/// Screen attribute bits for a style.
pub fn style_attr(s: Style) -> u8 {
    let mut a = 0;
    if s.bold {
        a |= tui::BOLD;
    }
    if s.underline {
        a |= tui::UNDER;
    }
    if s.italic {
        a |= tui::ITALIC;
    }
    a
}

pub fn is_blank(v: &Value) -> bool {
    match v {
        Value::Empty => true,
        Value::Text(s) => s.is_empty(),
        _ => false,
    }
}

/// A number written so that it reads back exactly and compactly.
pub fn num_text(x: f64) -> String {
    if x == x.trunc() && x.abs() < 1e15 {
        format!("{}", x as i64)
    } else {
        format!("{}", x)
    }
}

/// How a number should be written as an entry so it reads back as the same
/// value: dates and times as dates and times when that round-trips.
pub fn number_entry(x: f64, fmt: Format) -> String {
    if let Format::DateTime(d) = fmt {
        let tries: &[DateFmt] = if d.is_time() { &[DateFmt::HMS24, DateFmt::HMS12] } else { &[DateFmt::MDYShort, DateFmt::MDYLong] };
        for t in tries {
            let s = calc::format_value(&Value::Number(x), Format::DateTime(*t), 40);
            if let Entry::Number(back, _) = calc::parse_entry(&s) {
                if (back - x).abs() < 1e-6 {
                    return s;
                }
            }
        }
    }
    num_text(x)
}

/// Like `number_entry`, but also keeps currency, comma and percent forms
/// when the formatted text reads back as the same number.
pub fn styled_number_entry(x: f64, fmt: Format) -> String {
    if matches!(fmt, Format::Currency(_) | Format::Comma(_) | Format::Percent(_)) {
        let s = calc::format_value(&Value::Number(x), fmt, 40);
        if let Entry::Number(back, _) = calc::parse_entry(&s) {
            if (back - x).abs() <= 1e-9 * x.abs().max(1.0) {
                return s;
            }
        }
    }
    number_entry(x, fmt)
}

/// Keep a piece of imported or pasted text from turning into a formula:
/// control characters become blanks and formula-like text gets the leading
/// quote that marks a text entry.
pub fn text_entry(s: &str) -> String {
    let s: String = s.chars().map(|c| if c == '\n' || c == '\r' || c == '\t' { ' ' } else { c }).collect();
    if s.starts_with('"') || matches!(calc::parse_entry(&s), Entry::Formula(_)) {
        return format!("\"{}", s);
    }
    s
}
