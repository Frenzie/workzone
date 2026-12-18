//! Turning values into display text.

use crate::date::format_serial;
use crate::value::{Format, Value};

/// The digits of `|x| * 10^d`, rounded half away from zero, as an integer
/// string. The rounding is done on the 15 significant decimal digits of the
/// number, so 2.675 rounds to 2.68 the way a person expects.
pub(crate) fn round_digits(x: f64, d: i32) -> String {
    let x = x.abs();
    if x == 0.0 || !x.is_finite() {
        return "0".to_string();
    }
    let s = format!("{:.14e}", x);
    let (mant, exp) = s.split_once('e').unwrap_or((s.as_str(), "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let n: u64 = mant
        .bytes()
        .filter(|b| b.is_ascii_digit())
        .fold(0u64, |a, b| a.wrapping_mul(10).wrapping_add((b - b'0') as u64));
    let shift = exp - 14 + d;
    if shift >= 0 {
        let mut m = n.to_string();
        m.extend(std::iter::repeat('0').take(shift.min(400) as usize));
        m
    } else {
        let k = -shift;
        if k > 15 {
            "0".to_string()
        } else {
            let p = 10u64.pow(k as u32);
            ((n + p / 2) / p).to_string()
        }
    }
}

/// Integer and fraction digits of `|x|` with `d` decimals, plus whether the
/// rounded result is zero.
fn fixed_parts(x: f64, d: usize) -> (String, String, bool) {
    let m = round_digits(x, d as i32);
    let zero = m.bytes().all(|b| b == b'0');
    let m = if m.len() <= d {
        format!("{:0>width$}", m, width = d + 1)
    } else {
        m
    };
    let (i, f) = m.split_at(m.len() - d);
    (i.to_string(), f.to_string(), zero)
}

fn join(i: &str, f: &str) -> String {
    if f.is_empty() {
        i.to_string()
    } else {
        format!("{}.{}", i, f)
    }
}

/// `-1234.50` style.
pub(crate) fn fixed(x: f64, d: usize) -> String {
    let (i, f, zero) = fixed_parts(x, d);
    let body = join(&i, &f);
    if x < 0.0 && !zero {
        format!("-{}", body)
    } else {
        body
    }
}

fn group(i: &str) -> String {
    let n = i.len();
    let mut out = String::with_capacity(n + n / 3);
    for (k, ch) in i.chars().enumerate() {
        if k > 0 && (n - k) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Thousands separators, negatives in parentheses, optional prefix.
fn comma(x: f64, d: usize, prefix: &str) -> String {
    let (i, f, zero) = fixed_parts(x, d);
    let body = format!("{}{}", prefix, join(&group(&i), &f));
    if x < 0.0 && !zero {
        format!("({})", body)
    } else {
        body
    }
}

/// `1.23E+03` style.
fn sci(x: f64, d: usize, trim: bool) -> String {
    let s = format!("{:.*e}", d, x);
    let (m, e) = s.split_once('e').unwrap_or((s.as_str(), "0"));
    let e: i32 = e.parse().unwrap_or(0);
    let m = if trim { trim_zeros(m.to_string()) } else { m.to_string() };
    format!("{}E{}{:02}", m, if e < 0 { '-' } else { '+' }, e.abs())
}

fn trim_zeros(mut s: String) -> String {
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    s
}

/// The number rounded to 15 significant digits.
fn round15(x: f64) -> f64 {
    format!("{:.14e}", x).parse().unwrap_or(x)
}

/// Plain positional text of a number at full (15 digit) precision.
pub(crate) fn plain_number(x: f64) -> String {
    if x == 0.0 || !x.is_finite() {
        return "0".to_string();
    }
    format!("{}", round15(x))
}

/// Text for the formula bar: full precision, re-enterable.
pub(crate) fn edit_number(x: f64) -> String {
    let ax = x.abs();
    if ax != 0.0 && (ax >= 1e15 || ax < 1e-7) {
        return sci(round15(x), 14, true);
    }
    plain_number(x)
}

/// Rounds to a number of decimal places (negative places round to tens,
/// hundreds ...), half away from zero.
pub(crate) fn round_to(x: f64, places: i32) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    let text = if places >= 0 {
        let (i, f, _) = fixed_parts(x, places as usize);
        join(&i, &f)
    } else {
        let mut m = round_digits(x, places);
        m.extend(std::iter::repeat('0').take((-places) as usize));
        m
    };
    let v: f64 = text.parse().unwrap_or(0.0);
    if x < 0.0 {
        -v
    } else {
        v
    }
}

/// General format: as many digits as fit, exponential when the integer part
/// does not fit (or the number is too small to show otherwise).
fn general(x: f64, width: usize) -> String {
    if x == 0.0 {
        return "0".to_string();
    }
    let full = plain_number(x);
    if full.len() <= width {
        return full;
    }
    let ax = x.abs();
    let sign = if x < 0.0 { 1 } else { 0 };
    let int_len = if ax < 1.0 { 1 } else { round_digits(ax.trunc(), 0).len() } + sign;
    if int_len <= width && ax >= 1e-4 {
        let max_d = width.saturating_sub(int_len + 1).min(14);
        for d in (0..=max_d).rev() {
            let t = trim_zeros(fixed(x, d));
            if t.len() <= width {
                if t != "0" {
                    return t;
                }
                break;
            }
        }
    }
    for d in (0..=14usize).rev() {
        let t = sci(x, d, true);
        if t.len() <= width {
            return t;
        }
    }
    "#".repeat(width)
}

pub(crate) fn format_number(x: f64, fmt: Format, width: usize) -> String {
    if !x.is_finite() {
        return "ERR".to_string();
    }
    match fmt {
        Format::General => general(x, width),
        Format::Fixed(n) => fixed(x, n.min(15) as usize),
        Format::Currency(n) => comma(x, n.min(15) as usize, "$"),
        Format::Comma(n) => comma(x, n.min(15) as usize, ""),
        Format::Percent(n) => format!("{}%", fixed(x * 100.0, n.min(15) as usize)),
        Format::Exponential(n) => sci(x, n.min(15) as usize, false),
        Format::TrueFalse => if x == 0.0 { "FALSE" } else { "TRUE" }.to_string(),
        Format::DateTime(d) => match format_serial(x, d) {
            Some(s) => s,
            None => "#".repeat(width.max(1)),
        },
    }
}

/// Formats a value for a column of the given width. The result is not
/// padded. A number that does not fit becomes a row of `#`; text is returned
/// whole (the caller clips or spills it).
pub fn format_value(v: &Value, fmt: Format, width: usize) -> String {
    match v {
        Value::Empty => String::new(),
        Value::Text(s) => s.clone(),
        Value::Err => "ERR".to_string(),
        Value::NA => "N/A".to_string(),
        Value::Number(x) => {
            let s = format_number(*x, fmt, width);
            if s.chars().count() > width {
                "#".repeat(width)
            } else {
                s
            }
        }
    }
}
