//! Serial dates. Serial 1 is January 1 1900, and 1900 is deliberately
//! counted as a leap year, so serial 60 is February 29 1900.

use crate::tz;
use crate::value::DateFmt;

/// The last valid date serial: June 3 2079.
pub(crate) const MAX_SERIAL: i64 = 65534;

pub(crate) const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

const CUM: [i64; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];

/// Every fourth year counting from 1900 is a leap year here, 1900 included.
fn is_leap(y: i32) -> bool {
    y.rem_euclid(4) == 0
}

pub(crate) fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap(y) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// The serial for a calendar date. Years 0..=179 mean 1900..=2079.
pub fn date_to_serial(y: i32, m: u32, d: u32) -> Option<f64> {
    let y = if (0..=179).contains(&y) { y + 1900 } else { y };
    if !(1900..=2079).contains(&y) || !(1..=12).contains(&m) {
        return None;
    }
    if d < 1 || d > days_in_month(y, m) {
        return None;
    }
    let yy = (y - 1900) as i64;
    let mut days = yy * 365 + (yy + 3) / 4 + CUM[(m - 1) as usize] + d as i64;
    if m > 2 && is_leap(y) {
        days += 1;
    }
    if days > MAX_SERIAL {
        None
    } else {
        Some(days as f64)
    }
}

/// The calendar date (year, month, day) of a serial. The time-of-day
/// fraction is ignored.
pub fn serial_to_date(serial: f64) -> Option<(i32, u32, u32)> {
    if !serial.is_finite() || serial < 1.0 || serial >= (MAX_SERIAL + 1) as f64 {
        return None;
    }
    let n = serial.floor() as i64 - 1;
    let cycle = n / 1461;
    let rem = n % 1461;
    let (year_in_cycle, mut doy) = if rem < 366 {
        (0, rem)
    } else {
        (1 + (rem - 366) / 365, (rem - 366) % 365)
    };
    let year = 1900 + (cycle * 4 + year_in_cycle) as i32;
    let mut month = 1u32;
    loop {
        let len = days_in_month(year, month) as i64;
        if doy < len || month == 12 {
            break;
        }
        doy -= len;
        month += 1;
    }
    Some((year, month, doy as u32 + 1))
}

/// True when the serial falls on a Saturday or Sunday.
pub(crate) fn is_weekend(serial: f64) -> bool {
    let n = (serial.floor() as i64).rem_euclid(7);
    n == 0 || n == 1
}

/// The local date and time as a serial (falls back to UTC when the local
/// time zone cannot be worked out).
pub fn today_serial() -> f64 {
    let unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let off = tz::local_offset(unix as i64) as f64;
    (unix + off) / 86400.0 + 25569.0
}

pub(crate) fn current_year() -> i32 {
    serial_to_date(today_serial()).map(|d| d.0).unwrap_or(1989)
}

/// Seconds since midnight for the fraction of a serial.
pub(crate) fn seconds_of_day(serial: f64) -> i64 {
    let frac = serial - serial.floor();
    let secs = (frac * 86400.0).round() as i64;
    secs.rem_euclid(86400)
}

fn short_year(y: i32) -> String {
    if y < 2000 {
        format!("{:02}", y - 1900)
    } else {
        y.to_string()
    }
}

/// Renders a serial in one of the date/time forms. `None` when the serial
/// is not a valid date (or is negative, for the time forms).
pub(crate) fn format_serial(x: f64, f: DateFmt) -> Option<String> {
    if f.is_time() {
        if !x.is_finite() || x < 0.0 {
            return None;
        }
        let secs = seconds_of_day(x);
        let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
        let h12 = if h % 12 == 0 { 12 } else { h % 12 };
        let ampm = if h < 12 { "AM" } else { "PM" };
        return Some(match f {
            DateFmt::HMS12 => format!("{}:{:02}:{:02} {}", h12, m, s, ampm),
            DateFmt::HM12 => format!("{}:{:02} {}", h12, m, ampm),
            DateFmt::HMS24 => format!("{}:{:02}:{:02}", h, m, s),
            _ => format!("{}:{:02}", h, m),
        });
    }
    let (y, m, d) = serial_to_date(x)?;
    let name = MONTHS[(m - 1) as usize];
    Some(match f {
        DateFmt::MDYShort => format!("{}/{}/{}", m, d, short_year(y)),
        DateFmt::MDYLong => format!("{} {}, {}", name, d, y),
        DateFmt::MYShort => format!("{}/{}", m, short_year(y)),
        DateFmt::MYLong => format!("{} {}", name, y),
        DateFmt::MDShort => format!("{}/{}", m, d),
        DateFmt::MDLong => format!("{} {}", name, d),
        _ => name.to_string(),
    })
}

fn all_digits(s: &str) -> bool {
    !s.is_empty() && s.len() <= 4 && s.bytes().all(|b| b.is_ascii_digit())
}

fn typed_year(s: &str) -> Option<i32> {
    let v: i32 = s.parse().ok()?;
    match s.len() {
        1 | 2 => Some(1900 + v),
        3 if (100..=179).contains(&v) => Some(1900 + v),
        4 if (1900..=2079).contains(&v) => Some(v),
        _ => None,
    }
}

fn month_by_name(s: &str) -> Option<u32> {
    let s = s.strip_suffix('.').unwrap_or(s);
    if s.len() < 3 || !s.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let low = s.to_ascii_lowercase();
    MONTHS
        .iter()
        .position(|m| m.to_ascii_lowercase().starts_with(&low))
        .map(|i| i as u32 + 1)
}

fn parse_date(s: &str) -> Option<(f64, DateFmt)> {
    // Numeric forms: m/d/y, m/d, m/y.
    if s.contains('/') {
        let parts: Vec<&str> = s.split('/').map(|p| p.trim()).collect();
        if !parts.iter().all(|p| all_digits(p)) {
            return None;
        }
        let m: u32 = parts[0].parse().ok()?;
        return match parts.len() {
            3 => {
                let d: u32 = parts[1].parse().ok()?;
                let y = typed_year(parts[2])?;
                Some((date_to_serial(y, m, d)?, DateFmt::MDYShort))
            }
            2 => {
                let b: u32 = parts[1].parse().ok()?;
                if !(1..=12).contains(&m) {
                    return None;
                }
                if parts[1].len() <= 2 && b >= 1 && b <= days_in_month(1904, m) {
                    let y = current_year();
                    return Some((date_to_serial(y, m, b)?, DateFmt::MDShort));
                }
                let y = typed_year(parts[1])?;
                Some((date_to_serial(y, m, 1)?, DateFmt::MYShort))
            }
            _ => None,
        };
    }
    // Long forms: "June 14, 1989", "June 1989", "June 14".
    let words: Vec<&str> = s
        .split(|c: char| c == ' ' || c == ',')
        .filter(|w| !w.is_empty())
        .collect();
    if words.len() < 2 || words.len() > 3 {
        return None;
    }
    let m = month_by_name(words[0])?;
    if !words[1..].iter().all(|w| all_digits(w)) {
        return None;
    }
    if words.len() == 3 {
        let d: u32 = words[1].parse().ok()?;
        let y = typed_year(words[2])?;
        return Some((date_to_serial(y, m, d)?, DateFmt::MDYLong));
    }
    if s.contains(',') {
        return None;
    }
    let b: u32 = words[1].parse().ok()?;
    if words[1].len() <= 2 && b >= 1 && b <= days_in_month(1904, m) {
        let y = current_year();
        return Some((date_to_serial(y, m, b)?, DateFmt::MDLong));
    }
    let y = typed_year(words[1])?;
    Some((date_to_serial(y, m, 1)?, DateFmt::MYLong))
}

fn parse_time(s: &str) -> Option<(f64, DateFmt)> {
    let up = s.to_ascii_uppercase();
    let (body, ampm) = if let Some(b) = up.strip_suffix("AM") {
        (b.trim_end(), Some(false))
    } else if let Some(b) = up.strip_suffix("PM") {
        (b.trim_end(), Some(true))
    } else {
        (up.as_str(), None)
    };
    let parts: Vec<&str> = body.split(':').collect();
    if parts.len() > 3 || (parts.len() == 1 && ampm.is_none()) {
        return None;
    }
    if !parts.iter().all(|p| !p.is_empty() && p.len() <= 2 && p.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    let mut h: u32 = parts[0].parse().ok()?;
    let m: u32 = match parts.get(1) {
        Some(p) => p.parse().ok()?,
        None => 0,
    };
    let sec: u32 = match parts.get(2) {
        Some(p) => p.parse().ok()?,
        None => 0,
    };
    if m > 59 || sec > 59 {
        return None;
    }
    match ampm {
        Some(pm) => {
            if !(1..=12).contains(&h) {
                return None;
            }
            h %= 12;
            if pm {
                h += 12;
            }
        }
        None => {
            if h > 23 {
                return None;
            }
        }
    }
    let frac = (h * 3600 + m * 60 + sec) as f64 / 86400.0;
    let with_secs = parts.len() == 3;
    let f = match (ampm.is_some(), with_secs) {
        (true, true) => DateFmt::HMS12,
        (true, false) => DateFmt::HM12,
        (false, true) => DateFmt::HMS24,
        (false, false) => DateFmt::HM24,
    };
    Some((frac, f))
}

/// Recognizes typed dates (`6/14/89`, `June 14, 1989`, `6/89`, `June 14` ...)
/// and times (`3:05 PM`, `15:05:09`).
pub(crate) fn parse_date_time(s: &str) -> Option<(f64, DateFmt)> {
    let s = s.trim();
    if s.is_empty() || s.len() > 40 {
        return None;
    }
    parse_time(s).or_else(|| parse_date(s))
}
