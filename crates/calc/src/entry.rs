//! Deciding what a piece of typed text is: number, date, formula or text.

use crate::date::parse_date_time;
use crate::parse::{parse_formula, to_text, Expr, ParseEnv};
use crate::value::{Entry, Format};

pub(crate) enum Parsed {
    Empty,
    Number(f64, Option<Format>),
    Text(String),
    Formula(Expr),
}

/// Plain numbers, with the extras people type: a sign, `$`, thousands
/// separators, a trailing `%`, an exponent.
pub(crate) fn parse_number(s: &str) -> Option<(f64, Option<Format>)> {
    let b = s.trim().as_bytes();
    if b.is_empty() || b.len() > 60 {
        return None;
    }
    let mut i = 0;
    let mut neg = false;
    let mut dollar = false;
    // Sign and dollar in either order.
    for _ in 0..2 {
        match b.get(i) {
            Some(b'-') if !neg && (i == 0 || dollar) => {
                neg = true;
                i += 1;
            }
            Some(b'+') if i == 0 => i += 1,
            Some(b'$') if !dollar => {
                dollar = true;
                i += 1;
            }
            _ => {}
        }
    }
    let mut clean = String::new();
    let mut commas = false;
    let mut group_len = 0usize;
    let mut first_group = true;
    while let Some(&c) = b.get(i) {
        if c.is_ascii_digit() {
            clean.push(c as char);
            group_len += 1;
        } else if c == b',' {
            // The first group has 1 to 3 digits, the others exactly 3.
            if group_len == 0 || group_len > 3 || (!first_group && group_len != 3) {
                return None;
            }
            commas = true;
            first_group = false;
            group_len = 0;
        } else {
            break;
        }
        i += 1;
    }
    if commas && group_len != 3 {
        return None;
    }
    let int_digits = clean.len();
    let mut decimals = 0usize;
    if b.get(i) == Some(&b'.') {
        i += 1;
        clean.push('.');
        while let Some(&c) = b.get(i) {
            if !c.is_ascii_digit() {
                break;
            }
            clean.push(c as char);
            decimals += 1;
            i += 1;
        }
    }
    if int_digits + decimals == 0 {
        return None;
    }
    let mut exponent = false;
    if matches!(b.get(i), Some(b'e') | Some(b'E')) {
        let mut j = i + 1;
        if matches!(b.get(j), Some(b'+') | Some(b'-')) {
            j += 1;
        }
        let digits_from = j;
        while b.get(j).map_or(false, |c| c.is_ascii_digit()) {
            j += 1;
        }
        if j == digits_from || j - digits_from > 4 {
            return None;
        }
        clean.push_str(std::str::from_utf8(&b[i..j]).ok()?);
        exponent = true;
        i = j;
    }
    let mut percent = false;
    if b.get(i) == Some(&b'%') {
        percent = true;
        i += 1;
    }
    if i != b.len() || (percent && dollar) {
        return None;
    }
    let mut v: f64 = clean.parse().ok()?;
    if percent {
        v /= 100.0;
    }
    if neg {
        v = -v;
    }
    if !v.is_finite() {
        return None;
    }
    let dec = decimals.min(7) as u8;
    let fmt = if percent {
        Some(Format::Percent(dec))
    } else if dollar {
        Some(Format::Currency(if decimals == 0 { 2 } else { dec }))
    } else if commas && !exponent {
        Some(Format::Comma(dec))
    } else {
        None
    };
    Some((v, fmt))
}

/// Classifies typed text. A formula introduced by `=` must parse; other
/// entries that fail to parse as an expression are simply text.
pub(crate) fn classify(text: &str, env: &ParseEnv) -> Result<Parsed, String> {
    if text.is_empty() {
        return Ok(Parsed::Empty);
    }
    if let Some(rest) = text.strip_prefix('"') {
        return Ok(Parsed::Text(rest.to_string()));
    }
    let t = text.trim();
    if t.is_empty() {
        return Ok(Parsed::Text(text.to_string()));
    }
    if let Some(rest) = t.strip_prefix('=') {
        return parse_formula(rest, env).map(Parsed::Formula);
    }
    if let Some((v, f)) = parse_number(t) {
        return Ok(Parsed::Number(v, f));
    }
    if let Some((v, f)) = parse_date_time(t) {
        return Ok(Parsed::Number(v, Some(Format::DateTime(f))));
    }
    let first = t.chars().next().unwrap_or(' ');
    if matches!(first, '+' | '-' | '@' | '.' | '(') || first.is_ascii_digit() {
        let body = t.strip_prefix('+').unwrap_or(t);
        if let Ok(e) = parse_formula(body, env) {
            return Ok(Parsed::Formula(e));
        }
    }
    Ok(Parsed::Text(text.to_string()))
}

/// Classifies typed text without a sheet: number (with the format implied
/// by how it was typed), text, formula or nothing.
///
/// A formula comes back in canonical form with a leading `=`. In an entry
/// that starts with `=`, identifiers that are neither functions nor cell
/// references are accepted as names; if such an entry cannot be parsed at
/// all its text is returned unchanged (evaluating it gives ERR).
pub fn parse_entry(text: &str) -> Entry {
    let t = text.trim();
    if t.starts_with('=') {
        let strict = ParseEnv { names: &[], free_names: false };
        if let Ok(e) = parse_formula(t, &strict) {
            return Entry::Formula(format!("={}", to_text(&e)));
        }
        let free = ParseEnv { names: &[], free_names: true };
        return match parse_formula(t, &free) {
            Ok(e) => Entry::Formula(format!("={}", to_text(&e))),
            Err(_) => Entry::Formula(t.to_string()),
        };
    }
    let env = ParseEnv { names: &[], free_names: false };
    match classify(text, &env) {
        Ok(Parsed::Empty) => Entry::Empty,
        Ok(Parsed::Number(v, f)) => Entry::Number(v, f),
        Ok(Parsed::Text(s)) => Entry::Text(s),
        Ok(Parsed::Formula(e)) => Entry::Formula(format!("={}", to_text(&e))),
        Err(_) => Entry::Text(text.to_string()),
    }
}
