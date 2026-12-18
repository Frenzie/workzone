//! Local time zone offset without any dependency: reads the system zone
//! file (TZif) and understands POSIX `TZ` rule strings. Anything unexpected
//! falls back to UTC.

use std::sync::Mutex;

/// Seconds to add to UTC to get local time at the given UNIX time.
pub(crate) fn local_offset(unix: i64) -> i64 {
    static CACHE: Mutex<Option<(i64, i64)>> = Mutex::new(None);
    let bucket = unix.div_euclid(300);
    if let Ok(g) = CACHE.lock() {
        if let Some((b, off)) = *g {
            if b == bucket {
                return off;
            }
        }
    }
    let off = compute(unix).filter(|o| o.abs() <= 26 * 3600).unwrap_or(0);
    if let Ok(mut g) = CACHE.lock() {
        *g = Some((bucket, off));
    }
    off
}

fn read_small(path: &std::path::Path) -> Option<Vec<u8>> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 1 << 20 {
        return None;
    }
    std::fs::read(path).ok()
}

fn compute(unix: i64) -> Option<i64> {
    match std::env::var("TZ") {
        Ok(tz) => {
            let tz = tz.trim_start_matches(':').trim();
            if tz.is_empty() {
                return Some(0);
            }
            let path = if tz.starts_with('/') {
                Some(std::path::PathBuf::from(tz))
            } else if tz.split('/').all(|p| !p.is_empty() && p != "." && p != "..") {
                Some(std::path::Path::new("/usr/share/zoneinfo").join(tz))
            } else {
                None
            };
            if let Some(bytes) = path.and_then(|p| read_small(&p)) {
                if let Some(o) = tzif_offset(&bytes, unix) {
                    return Some(o);
                }
            }
            posix_offset(tz, unix)
        }
        Err(_) => {
            let bytes = read_small(std::path::Path::new("/etc/localtime"))?;
            tzif_offset(&bytes, unix)
        }
    }
}

fn be32(b: &[u8], p: usize) -> Option<u32> {
    let s = b.get(p..p.checked_add(4)?)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn be64(b: &[u8], p: usize) -> Option<i64> {
    let s = b.get(p..p.checked_add(8)?)?;
    let mut a = [0u8; 8];
    a.copy_from_slice(s);
    Some(i64::from_be_bytes(a))
}

/// The six counts of a TZif header at `p`:
/// isut, isstd, leap, time, type, char.
fn counts(b: &[u8], p: usize) -> Option<[usize; 6]> {
    if b.get(p..p + 4)? != b"TZif" {
        return None;
    }
    let mut out = [0usize; 6];
    for (i, slot) in out.iter_mut().enumerate() {
        let v = be32(b, p + 20 + i * 4)? as usize;
        if v > 100_000 {
            return None;
        }
        *slot = v;
    }
    Some(out)
}

fn tzif_offset(b: &[u8], t: i64) -> Option<i64> {
    let version = *b.get(4)?;
    let mut c = counts(b, 0)?;
    let mut tsz = 4usize;
    let mut base = 44usize;
    if version >= b'2' {
        let skip = c[3] * 5 + c[4] * 6 + c[5] + c[2] * 8 + c[1] + c[0];
        let hdr = 44 + skip;
        c = counts(b, hdr)?;
        tsz = 8;
        base = hdr + 44;
    }
    let [isut, isstd, leap, timecnt, typecnt, charcnt] = c;
    let idxs = base + timecnt * tsz;
    let types = idxs + timecnt;
    let end = types + typecnt * 6 + charcnt + leap * (tsz + 4) + isstd + isut;
    if end > b.len() || typecnt == 0 {
        return None;
    }
    let utoff = |i: usize| -> Option<i64> {
        if i >= typecnt {
            None
        } else {
            Some(be32(b, types + i * 6)? as i32 as i64)
        }
    };
    let mut last: Option<usize> = None;
    for i in 0..timecnt {
        let tt = if tsz == 8 {
            be64(b, base + i * 8)?
        } else {
            be32(b, base + i * 4)? as i32 as i64
        };
        if tt <= t {
            last = Some(i);
        } else {
            break;
        }
    }
    let past_table = match last {
        Some(i) => i + 1 == timecnt,
        None => timecnt == 0,
    };
    if past_table && tsz == 8 {
        if let Some(foot) = b.get(end..) {
            if let Ok(text) = std::str::from_utf8(foot) {
                let rule = text.trim_matches(|c| c == '\n' || c == '\0').trim();
                if !rule.is_empty() {
                    if let Some(o) = posix_offset(rule, t) {
                        return Some(o);
                    }
                }
            }
        }
    }
    match last {
        Some(i) => utoff(*b.get(idxs + i)? as usize),
        None => {
            for i in 0..typecnt {
                if b.get(types + i * 6 + 4) == Some(&0) {
                    return utoff(i);
                }
            }
            utoff(0)
        }
    }
}

struct Scan<'a> {
    s: &'a [u8],
    p: usize,
}

impl<'a> Scan<'a> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.p).copied()
    }

    fn eat(&mut self, c: u8) -> bool {
        if self.peek() == Some(c) {
            self.p += 1;
            true
        } else {
            false
        }
    }

    fn name(&mut self) -> Option<()> {
        if self.eat(b'<') {
            while let Some(c) = self.peek() {
                self.p += 1;
                if c == b'>' {
                    return Some(());
                }
            }
            return None;
        }
        let start = self.p;
        while self.peek().map_or(false, |c| c.is_ascii_alphabetic()) {
            self.p += 1;
        }
        if self.p - start >= 3 {
            Some(())
        } else {
            None
        }
    }

    fn int(&mut self) -> Option<i64> {
        let start = self.p;
        let mut v = 0i64;
        while let Some(c) = self.peek() {
            if !c.is_ascii_digit() || self.p - start >= 4 {
                break;
            }
            v = v * 10 + (c - b'0') as i64;
            self.p += 1;
        }
        if self.p == start {
            None
        } else {
            Some(v)
        }
    }

    /// `[+-]hh[:mm[:ss]]` in seconds.
    fn hms(&mut self) -> Option<i64> {
        let neg = if self.eat(b'-') {
            true
        } else {
            self.eat(b'+');
            false
        };
        let mut secs = self.int()? * 3600;
        if self.eat(b':') {
            secs += self.int()? * 60;
            if self.eat(b':') {
                secs += self.int()?;
            }
        }
        Some(if neg { -secs } else { secs })
    }

    fn rule(&mut self) -> Option<(Rule, i64)> {
        let rule = if self.eat(b'M') {
            let m = self.int()?;
            if !self.eat(b'.') {
                return None;
            }
            let w = self.int()?;
            if !self.eat(b'.') {
                return None;
            }
            let d = self.int()?;
            if !(1..=12).contains(&m) || !(1..=5).contains(&w) || !(0..=6).contains(&d) {
                return None;
            }
            Rule::Month(m, w, d)
        } else if self.eat(b'J') {
            let n = self.int()?;
            if !(1..=365).contains(&n) {
                return None;
            }
            Rule::Julian(n)
        } else {
            let n = self.int()?;
            if n > 365 {
                return None;
            }
            Rule::Day(n)
        };
        let time = if self.eat(b'/') { self.hms()? } else { 7200 };
        Some((rule, time))
    }
}

enum Rule {
    Month(i64, i64, i64),
    Julian(i64),
    Day(i64),
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn year_of_days(days: i64) -> i64 {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let y = yoe + era * 400;
    if mp >= 10 {
        y + 1
    } else {
        y
    }
}

fn gregorian_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn rule_day(year: i64, rule: &Rule) -> i64 {
    match *rule {
        Rule::Month(m, w, d) => {
            let first = days_from_civil(year, m, 1);
            let next = if m == 12 {
                days_from_civil(year + 1, 1, 1)
            } else {
                days_from_civil(year, m + 1, 1)
            };
            let weekday = (first + 4).rem_euclid(7);
            let mut day = first + (d - weekday).rem_euclid(7) + (w - 1) * 7;
            while day >= next {
                day -= 7;
            }
            day
        }
        Rule::Julian(n) => {
            let extra = if gregorian_leap(year) && n >= 60 { 1 } else { 0 };
            days_from_civil(year, 1, 1) + n - 1 + extra
        }
        Rule::Day(n) => days_from_civil(year, 1, 1) + n,
    }
}

/// Evaluates a POSIX `TZ` string such as `CET-1CEST,M3.5.0,M10.5.0/3`.
fn posix_offset(s: &str, t: i64) -> Option<i64> {
    let mut sc = Scan { s: s.as_bytes(), p: 0 };
    sc.name()?;
    let std_off = -sc.hms()?;
    if sc.peek().is_none() {
        return Some(std_off);
    }
    sc.name()?;
    let dst_off = match sc.peek() {
        Some(b',') | None => std_off + 3600,
        _ => -sc.hms()?,
    };
    let (start, end) = if sc.eat(b',') {
        let a = sc.rule()?;
        if !sc.eat(b',') {
            return None;
        }
        let b = sc.rule()?;
        (a, b)
    } else {
        ((Rule::Month(3, 2, 0), 7200), (Rule::Month(11, 1, 0), 7200))
    };
    let year = year_of_days((t + std_off).div_euclid(86400));
    let start_utc = rule_day(year, &start.0) * 86400 + start.1 - std_off;
    let end_utc = rule_day(year, &end.0) * 86400 + end.1 - dst_off;
    let dst = if start_utc < end_utc {
        t >= start_utc && t < end_utc
    } else {
        !(t >= end_utc && t < start_utc)
    };
    Some(if dst { dst_off } else { std_off })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posix_rules() {
        let rule = "CET-1CEST,M3.5.0,M10.5.0/3";
        // 2026-01-15 12:00 UTC: winter time.
        let jan = days_from_civil(2026, 1, 15) * 86400 + 43200;
        assert_eq!(posix_offset(rule, jan), Some(3600));
        // 2026-07-15 12:00 UTC: summer time.
        let jul = days_from_civil(2026, 7, 15) * 86400 + 43200;
        assert_eq!(posix_offset(rule, jul), Some(7200));
        assert_eq!(posix_offset("EST5EDT,M3.2.0,M11.1.0", jul), Some(-4 * 3600));
        assert_eq!(posix_offset("EST5EDT,M3.2.0,M11.1.0", jan), Some(-5 * 3600));
        assert_eq!(posix_offset("UTC0", jan), Some(0));
        assert_eq!(posix_offset("<+0530>-5:30", jan), Some(19800));
        // Southern hemisphere: summer time in January.
        assert_eq!(posix_offset("AEST-10AEDT,M10.1.0,M4.1.0/3", jan), Some(11 * 3600));
        assert_eq!(posix_offset("AEST-10AEDT,M10.1.0,M4.1.0/3", jul), Some(10 * 3600));
        assert_eq!(posix_offset("garbage", jan), None);
        assert_eq!(year_of_days(days_from_civil(2026, 12, 31)), 2026);
        assert_eq!(year_of_days(days_from_civil(2027, 1, 1)), 2027);
        assert_eq!(days_from_civil(1970, 1, 1), 0);
    }

    #[test]
    fn tzif_garbage_is_harmless() {
        assert_eq!(tzif_offset(b"", 0), None);
        assert_eq!(tzif_offset(b"TZif2", 0), None);
        let mut junk = b"TZif2".to_vec();
        junk.extend(std::iter::repeat(0xff).take(200));
        assert_eq!(tzif_offset(&junk, 0), None);
    }
}
