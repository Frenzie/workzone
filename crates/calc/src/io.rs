//! The native text file format and CSV.
//!
//! The native format is line based:
//!
//! ```text
//! WORKSHOP-SHEET 1
//! O manual=0 formulas=0 protect=0 width=10
//! W B 14                      column width
//! N A1:B5 Sales totals        range name (the name runs to the end of the line)
//! C A1 $2 R b-- L n 1234.5    cell: format, alignment, style, lock, kind, content
//! X anything                  opaque line kept for the user interface
//! ```
//!
//! Formats: `G`, `F2` fixed, `$2` currency, `,2` comma, `%2` percent, `E2`
//! exponential, `TF` true/false, `D0`..`D10` date/time forms. Alignment:
//! `G L R C`. Style: three characters `b`, `u`, `i` or `-`. Lock: `L` or
//! `U`. Kinds: `n` number, `t` text, `f` formula, `e` empty.

use crate::entry::Parsed;
use crate::parse::{parse_formula, to_text, ParseEnv};
use crate::sheet::{Content, Sheet};
use crate::value::{Align, DateFmt, Format, Style};
use crate::{cell_name, col_name, parse_cell_ref, parse_col, parse_range, MAX_COLS, MAX_ROWS};

const MAGIC: &str = "WORKSHOP-SHEET";

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(ch),
        }
    }
    out
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(ch) = it.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

fn format_code(f: Format) -> String {
    match f {
        Format::General => "G".to_string(),
        Format::Fixed(n) => format!("F{}", n),
        Format::Currency(n) => format!("${}", n),
        Format::Comma(n) => format!(",{}", n),
        Format::Percent(n) => format!("%{}", n),
        Format::Exponential(n) => format!("E{}", n),
        Format::TrueFalse => "TF".to_string(),
        Format::DateTime(d) => {
            format!("D{}", DateFmt::ALL.iter().position(|x| *x == d).unwrap_or(0))
        }
    }
}

fn parse_format_code(s: &str) -> Option<Format> {
    if s == "G" {
        return Some(Format::General);
    }
    if s == "TF" {
        return Some(Format::TrueFalse);
    }
    let mut chars = s.chars();
    let kind = chars.next()?;
    let n: u8 = chars.as_str().parse().ok()?;
    Some(match kind {
        'F' => Format::Fixed(n),
        '$' => Format::Currency(n),
        ',' => Format::Comma(n),
        '%' => Format::Percent(n),
        'E' => Format::Exponential(n),
        'D' => Format::DateTime(*DateFmt::ALL.get(n as usize)?),
        _ => return None,
    })
}

fn flag(s: &str) -> bool {
    s == "1"
}

impl Sheet {
    /// Writes the sheet in the native text format. Everything that can be
    /// set through this API is saved; formula results are not (they are
    /// recalculated on loading).
    pub fn save_text(&self) -> String {
        let mut out = String::new();
        out.push_str(MAGIC);
        out.push_str(" 1\n");
        out.push_str(&format!(
            "O manual={} formulas={} protect={} width={}\n",
            self.manual_calc as u8,
            self.show_formulas as u8,
            self.protect as u8,
            self.default_col_width()
        ));
        for c in 0..MAX_COLS {
            if self.col_width(c) != self.default_col_width() {
                out.push_str(&format!("W {} {}\n", col_name(c), self.col_width(c)));
            }
        }
        for (name, rg) in self.names() {
            out.push_str(&format!("N {} {}\n", rg.name(), escape(&name)));
        }
        for (r, c) in self.stored() {
            let cell = match self.get(r, c) {
                Some(cell) => cell,
                None => continue,
            };
            let style = format!(
                "{}{}{}",
                if cell.style.bold { 'b' } else { '-' },
                if cell.style.underline { 'u' } else { '-' },
                if cell.style.italic { 'i' } else { '-' }
            );
            let align = match cell.align {
                Align::General => 'G',
                Align::Left => 'L',
                Align::Right => 'R',
                Align::Center => 'C',
            };
            let (kind, payload) = match &cell.content {
                Content::Empty => ('e', String::new()),
                Content::Number(n) => ('n', format!("{}", n)),
                Content::Text(s) => ('t', escape(s)),
                Content::Formula(e) => ('f', escape(&format!("={}", to_text(e)))),
            };
            out.push_str(&format!(
                "C {} {} {} {} {} {}",
                cell_name(r, c),
                format_code(cell.fmt),
                align,
                style,
                if cell.locked { 'L' } else { 'U' },
                kind
            ));
            if kind != 'e' {
                out.push(' ');
                out.push_str(&payload);
            }
            out.push('\n');
        }
        for line in &self.extras {
            out.push_str("X ");
            out.push_str(&escape(line));
            out.push('\n');
        }
        out
    }

    /// Reads a sheet written by `save_text`. Lines of unknown kinds are
    /// skipped, so newer files still load.
    pub fn load_text(s: &str) -> Result<Sheet, String> {
        let s = s.strip_prefix('\u{feff}').unwrap_or(s);
        let mut lines = s.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l));
        let head = lines.next().unwrap_or("");
        if head.split_whitespace().next() != Some(MAGIC) {
            return Err("Not a Workshop sheet file.".to_string());
        }
        let mut sheet = Sheet::new();
        sheet.begin_batch();
        let mut manual = false;
        let mut cells: Vec<&str> = Vec::new();
        for line in lines {
            let (kind, rest) = match line.split_once(' ') {
                Some(parts) => parts,
                None => continue,
            };
            match kind {
                "O" => {
                    for item in rest.split_whitespace() {
                        if let Some((key, val)) = item.split_once('=') {
                            match key {
                                "manual" => manual = flag(val),
                                "formulas" => sheet.show_formulas = flag(val),
                                "protect" => sheet.protect = flag(val),
                                "width" => {
                                    if let Ok(w) = val.parse::<usize>() {
                                        sheet.set_default_col_width(w);
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
                "W" => {
                    let mut it = rest.split_whitespace();
                    if let (Some(col), Some(w)) = (it.next(), it.next()) {
                        if let (Some(c), Ok(w)) = (parse_col(col), w.parse::<usize>()) {
                            sheet.set_col_width(c, w);
                        }
                    }
                }
                "N" => {
                    if let Some((rg, name)) = rest.split_once(' ') {
                        if let Some(rg) = parse_range(rg) {
                            sheet.set_name(&unescape(name), rg);
                        }
                    }
                }
                "C" => cells.push(rest),
                "X" => sheet.extras.push(unescape(rest)),
                _ => {}
            }
        }
        // Cells come after the names so that formulas can refer to them.
        let names: Vec<String> = sheet.names().into_iter().map(|(n, _)| n).collect();
        let env = ParseEnv { names: &names, free_names: false };
        for rest in cells {
            let mut it = rest.splitn(7, ' ');
            let (pos, fmt, align, style, lock, kind) =
                match (it.next(), it.next(), it.next(), it.next(), it.next(), it.next()) {
                    (Some(a), Some(b), Some(c), Some(d), Some(e), Some(f)) => (a, b, c, d, e, f),
                    _ => continue,
                };
            let payload = it.next().unwrap_or("");
            let (r, c) = match parse_cell_ref(pos) {
                Some(p) => p,
                None => continue,
            };
            let parsed = match kind {
                "n" => match payload.trim().parse::<f64>() {
                    Ok(v) if v.is_finite() => Parsed::Number(v, None),
                    _ => Parsed::Text(payload.to_string()),
                },
                "t" => Parsed::Text(unescape(payload)),
                "f" => {
                    let text = unescape(payload);
                    match parse_formula(&text, &env) {
                        Ok(e) => Parsed::Formula(e),
                        Err(_) => Parsed::Text(text),
                    }
                }
                _ => Parsed::Empty,
            };
            let style_bytes = style.as_bytes();
            if let Some(cell) = sheet.ensure(r, c) {
                cell.fmt = parse_format_code(fmt).unwrap_or(Format::General);
                cell.align = match align {
                    "L" => Align::Left,
                    "R" => Align::Right,
                    "C" => Align::Center,
                    _ => Align::General,
                };
                cell.style = Style {
                    bold: style_bytes.first() == Some(&b'b'),
                    underline: style_bytes.get(1) == Some(&b'u'),
                    italic: style_bytes.get(2) == Some(&b'i'),
                };
                cell.locked = lock != "U";
            }
            // Stored without the automatic format of typed entries: the
            // saved format is the one that counts.
            match parsed {
                Parsed::Number(v, _) => sheet.store(r, c, Parsed::Number(v, None)),
                other => sheet.store(r, c, other),
            }
        }
        sheet.end_batch();
        sheet.manual_calc = manual;
        Ok(sheet)
    }

    /// The sheet as comma-separated values, each cell as it is displayed
    /// (formatted, at full width).
    pub fn to_csv(&self) -> String {
        let used = match self.used_range() {
            Some(rg) => rg,
            None => return String::new(),
        };
        let mut out = String::new();
        for r in 0..=used.r2 {
            for c in 0..=used.c2 {
                if c > 0 {
                    out.push(',');
                }
                let text = self.display_full(r, c);
                let quote = text.contains(|ch| ch == ',' || ch == '"' || ch == '\n' || ch == '\r')
                    || text.starts_with(' ')
                    || text.ends_with(' ');
                if quote {
                    out.push('"');
                    out.push_str(&text.replace('"', "\"\""));
                    out.push('"');
                } else {
                    out.push_str(&text);
                }
            }
            out.push('\n');
        }
        out
    }

    /// Builds a sheet from comma-separated values. Every field is entered
    /// as if it had been typed; a field that is not a valid formula is kept
    /// as text.
    pub fn from_csv(s: &str) -> Sheet {
        let mut sheet = Sheet::new();
        sheet.begin_batch();
        let s = s.strip_prefix('\u{feff}').unwrap_or(s);
        let mut field = String::new();
        let (mut r, mut c) = (0usize, 0usize);
        let mut quoted = false;
        let mut was_quoted = false;
        let mut chars = s.chars().peekable();
        let put = |sheet: &mut Sheet, r: usize, c: usize, field: &mut String| {
            if r < MAX_ROWS && c < MAX_COLS && !field.is_empty() {
                let parsed = match sheet.parse_input(field) {
                    Ok(p) => p,
                    Err(_) => Parsed::Text(field.clone()),
                };
                sheet.store(r, c, parsed);
            }
            field.clear();
        };
        while let Some(ch) = chars.next() {
            if quoted {
                if ch == '"' {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        field.push('"');
                    } else {
                        quoted = false;
                    }
                } else {
                    field.push(ch);
                }
                continue;
            }
            match ch {
                '"' if field.is_empty() && !was_quoted => {
                    quoted = true;
                    was_quoted = true;
                }
                ',' => {
                    put(&mut sheet, r, c, &mut field);
                    was_quoted = false;
                    c += 1;
                }
                '\r' => {}
                '\n' => {
                    put(&mut sheet, r, c, &mut field);
                    was_quoted = false;
                    r += 1;
                    c = 0;
                }
                _ => field.push(ch),
            }
        }
        put(&mut sheet, r, c, &mut field);
        sheet.end_batch();
        sheet
    }
}
