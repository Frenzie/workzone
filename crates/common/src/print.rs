//! Printing shared by all tools: page setup, headers and footers, pagination,
//! on-screen preview and printing to a text file (or to a command such as `lpr`).
//!
//! A printed page is plain text at 10 characters per inch and 6 lines per inch.

use crate::doc::Settings;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tui::{alert, Dialog, Event, Key, MouseKind, Rect, Ui};

pub const CPI: f64 = 10.0;
pub const LPI: f64 = 6.0;

#[derive(Clone, Debug, PartialEq)]
pub struct PageSetup {
    // all lengths in inches
    pub top: f64,
    pub bottom: f64,
    pub left: f64,
    pub right: f64,
    pub length: f64,
    pub width: f64,
    pub first_page: u32,
    pub header: String,
    pub footer: String,
    pub header_margin: f64,
    pub footer_margin: f64,
    pub no_header_first: bool,
    pub no_footer_first: bool,
}

impl Default for PageSetup {
    fn default() -> Self {
        PageSetup {
            top: 1.0,
            bottom: 1.0,
            left: 1.3,
            right: 1.2,
            length: 11.0,
            width: 8.5,
            first_page: 1,
            header: String::new(),
            footer: "&cPage - &p".to_string(),
            header_margin: 0.5,
            footer_margin: 0.5,
            no_header_first: false,
            no_footer_first: false,
        }
    }
}

impl PageSetup {
    /// Characters that fit between the left and right margins.
    pub fn text_cols(&self) -> usize {
        (((self.width - self.left - self.right) * CPI).round() as i64).max(10) as usize
    }
    /// Lines that fit between the top and bottom margins.
    pub fn text_rows(&self) -> usize {
        (((self.length - self.top - self.bottom) * LPI).round() as i64).max(1) as usize
    }
    pub fn page_cols(&self) -> usize {
        ((self.width * CPI).round() as i64).max(20) as usize
    }
    pub fn page_rows(&self) -> usize {
        ((self.length * LPI).round() as i64).max(6) as usize
    }
    /// One line of text for the native file formats.
    pub fn to_line(&self) -> String {
        format!(
            "{} {} {} {} {} {} {} {} {} {} {}\t{}\t{}",
            self.top, self.bottom, self.left, self.right, self.length, self.width, self.first_page, self.header_margin,
            self.footer_margin, self.no_header_first as u8, self.no_footer_first as u8, self.header, self.footer
        )
    }
    pub fn from_line(s: &str) -> PageSetup {
        let mut p = PageSetup::default();
        let mut parts = s.splitn(3, '\t');
        let nums: Vec<f64> = parts.next().unwrap_or("").split_whitespace().filter_map(|x| x.parse().ok()).collect();
        if nums.len() >= 11 {
            p.top = nums[0];
            p.bottom = nums[1];
            p.left = nums[2];
            p.right = nums[3];
            p.length = nums[4].max(1.0);
            p.width = nums[5].max(1.0);
            p.first_page = nums[6] as u32;
            p.header_margin = nums[7];
            p.footer_margin = nums[8];
            p.no_header_first = nums[9] != 0.0;
            p.no_footer_first = nums[10] != 0.0;
        }
        if let Some(h) = parts.next() {
            p.header = h.to_string();
        }
        if let Some(f) = parts.next() {
            p.footer = f.to_string();
        }
        p
    }
}

/// The Page Setup & Margins dialog. Returns true if the setup changed.
pub fn page_setup_dialog(ui: &mut Ui, setup: &mut PageSetup, settings: &Settings) -> bool {
    let mut d = Dialog::new("Page Setup & Margins", 62, 12);
    let top = d.text(2, 1, "~Top margin:   ", 8, &settings.show_len(setup.top));
    let bottom = d.text(2, 2, "~Bottom margin:", 8, &settings.show_len(setup.bottom));
    let left = d.text(2, 3, "L~eft margin:  ", 8, &settings.show_len(setup.left));
    let right = d.text(2, 4, "~Right margin: ", 8, &settings.show_len(setup.right));
    let length = d.text(32, 1, "Page ~length:  ", 8, &settings.show_len(setup.length));
    let width = d.text(32, 2, "Page ~width:   ", 8, &settings.show_len(setup.width));
    let first = d.text(32, 4, "~1st page number:", 6, &setup.first_page.to_string());
    let hm = d.text(2, 6, "~Header margin:", 8, &settings.show_len(setup.header_margin));
    let fm = d.text(32, 6, "~Footer margin:", 8, &settings.show_len(setup.footer_margin));
    d.ok_cancel();
    loop {
        if d.run(ui).is_none() {
            return false;
        }
        let vals: Vec<Option<f64>> = [top, bottom, left, right, length, width, hm, fm].iter().map(|&id| settings.parse_len(&d.text_value(id))).collect();
        let fp = d.text_value(first).parse::<u32>().ok();
        if vals.iter().any(|v| v.is_none()) || fp.is_none() {
            alert(ui, "Measurement not valid.");
            continue;
        }
        let v: Vec<f64> = vals.into_iter().map(|x| x.unwrap()).collect();
        if v[4] - v[0] - v[1] < 0.2 || v[5] - v[2] - v[3] < 1.0 {
            alert(ui, "Margins too large for the page size.");
            continue;
        }
        let old = setup.clone();
        setup.top = v[0];
        setup.bottom = v[1];
        setup.left = v[2];
        setup.right = v[3];
        setup.length = v[4];
        setup.width = v[5];
        setup.header_margin = v[6];
        setup.footer_margin = v[7];
        setup.first_page = fp.unwrap();
        return *setup != old;
    }
}

/// The Headers & Footers dialog. Returns true if anything changed.
pub fn headers_footers_dialog(ui: &mut Ui, setup: &mut PageSetup) -> bool {
    let mut d = Dialog::new("Headers & Footers", 64, 11);
    let h = d.text(2, 1, "~Header:", 44, &setup.header);
    let f = d.text(2, 2, "~Footer:", 44, &setup.footer);
    d.label(2, 4, "Codes: &l &c &r align  &p page  &f file  &d date  &t time");
    let nh = d.check(2, 5, "~No header on 1st page", setup.no_header_first);
    let nf = d.check(32, 5, "N~o footer on 1st page", setup.no_footer_first);
    d.ok_cancel();
    if d.run(ui).is_none() {
        return false;
    }
    let old = setup.clone();
    setup.header = d.text_value(h);
    setup.footer = d.text_value(f);
    setup.no_header_first = d.checked(nh);
    setup.no_footer_first = d.checked(nf);
    *setup != old
}

/// Today's date and time as short strings (`6/14/89`, `3:05 PM`), in UTC.
pub fn today_strings() -> (String, String) {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    // civil date from days since 1970-01-01
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    let (h, mi) = (rem / 3600, (rem % 3600) / 60);
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    (format!("{}/{}/{:02}", m, d, y % 100), format!("{}:{:02} {}", h12, mi, if h < 12 { "AM" } else { "PM" }))
}

/// Expand a header/footer definition into one line of `cols` characters.
pub fn expand_hf(def: &str, cols: usize, page: u32, file: &str) -> String {
    let (date, time) = today_strings();
    let mut parts = [String::new(), String::new(), String::new()]; // left, centre, right
    let mut cur = 1; // headers and footers are centred unless told otherwise
    let mut it = def.chars().peekable();
    while let Some(c) = it.next() {
        if c == '&' {
            match it.next().map(|x| x.to_ascii_lowercase()) {
                Some('l') => cur = 0,
                Some('c') => cur = 1,
                Some('r') => cur = 2,
                Some('p') => parts[cur].push_str(&page.to_string()),
                Some('f') => parts[cur].push_str(file),
                Some('d') => parts[cur].push_str(&date),
                Some('t') => parts[cur].push_str(&time),
                Some('&') => parts[cur].push('&'),
                Some(o) => {
                    parts[cur].push('&');
                    parts[cur].push(o);
                }
                None => parts[cur].push('&'),
            }
        } else {
            parts[cur].push(c);
        }
    }
    let mut line: Vec<char> = vec![' '; cols];
    let put = |line: &mut Vec<char>, s: &str, start: usize| {
        for (i, ch) in s.chars().enumerate() {
            if start + i < line.len() {
                line[start + i] = ch;
            }
        }
    };
    put(&mut line, &parts[0], 0);
    let cl = parts[1].chars().count();
    put(&mut line, &parts[1], cols.saturating_sub(cl) / 2);
    let rl = parts[2].chars().count();
    put(&mut line, &parts[2], cols.saturating_sub(rl));
    line.into_iter().collect::<String>().trim_end().to_string()
}

/// Lay body lines out on pages. A line consisting of a single form-feed character (`\x0c`)
/// forces a new page. Returns whole pages, each `page_rows` lines long.
pub fn paginate(body: &[String], setup: &PageSetup, file: &str) -> Vec<Vec<String>> {
    let rows = setup.text_rows();
    let mut chunks: Vec<Vec<String>> = vec![Vec::new()];
    for l in body {
        if l == "\x0c" {
            chunks.push(Vec::new());
            continue;
        }
        if chunks.last().unwrap().len() >= rows {
            chunks.push(Vec::new());
        }
        chunks.last_mut().unwrap().push(l.clone());
    }
    let page_rows = setup.page_rows();
    let top_lines = (setup.top * LPI).round() as usize;
    let left_pad = " ".repeat((setup.left * CPI).round() as usize);
    let cols = setup.text_cols();
    let hrow = ((setup.header_margin * LPI).round() as usize).min(top_lines.saturating_sub(1));
    let frow = page_rows.saturating_sub(((setup.footer_margin * LPI).round() as usize).max(1));
    let mut pages = Vec::new();
    for (i, chunk) in chunks.iter().enumerate() {
        let num = setup.first_page + i as u32;
        let mut page = vec![String::new(); page_rows];
        if !setup.header.is_empty() && !(i == 0 && setup.no_header_first) && hrow < page_rows {
            let h = expand_hf(&setup.header, cols, num, file);
            if !h.is_empty() {
                page[hrow] = format!("{}{}", left_pad, h);
            }
        }
        for (k, l) in chunk.iter().enumerate() {
            if top_lines + k < page_rows && !l.is_empty() {
                page[top_lines + k] = format!("{}{}", left_pad, l);
            }
        }
        if !setup.footer.is_empty() && !(i == 0 && setup.no_footer_first) && frow < page_rows && frow >= top_lines + chunk.len() {
            let f = expand_hf(&setup.footer, cols, num, file);
            if !f.is_empty() {
                page[frow] = format!("{}{}", left_pad, f);
            }
        }
        pages.push(page);
    }
    pages
}

/// Full-screen preview of paginated output. PgUp/PgDn change page, arrows scroll, Esc leaves.
/// Returns true if the user pressed P to print.
pub fn preview(ui: &mut Ui, pages: &[Vec<String>], setup: &PageSetup) -> bool {
    let mut page = 0usize;
    let (mut sx, mut sy) = (0i32, 0i32);
    let cols = setup.page_cols() as i32;
    loop {
        let t = ui.theme.clone();
        let (w, h) = (ui.screen.w, ui.screen.h);
        ui.screen.fill(Rect::new(0, 0, w, h), '░', tui::Style::dos(0x08));
        ui.screen.cursor = None;
        let px = ((w - cols - 2) / 2).max(0) - sx;
        let paper = tui::Style::dos(if ui.is_eink() { 0x07 } else { 0x70 });
        let empty: Vec<String> = Vec::new();
        let lines = pages.get(page).unwrap_or(&empty);
        for row in 0..h - 2 {
            let li = (row + sy) as usize;
            if li < lines.len() {
                ui.screen.fill(Rect::new(px, row, cols + 2, 1), ' ', paper);
                ui.screen.print(px + 1, row, &lines[li], paper);
            }
        }
        ui.screen.fill(Rect::new(0, h - 2, w, 1), ' ', t.status);
        ui.screen.print(1, h - 2, &format!("Page {} of {}", page + 1, pages.len().max(1)), t.status);
        ui.screen.fill(Rect::new(0, h - 1, w, 1), ' ', t.message);
        ui.screen.print(0, h - 1, "PgUp/PgDn = previous/next page   Arrows = scroll   P = print   Esc = cancel", t.message);
        let max_sy = (lines.len() as i32 - (h - 2)).max(0);
        match ui.read_event(Duration::from_millis(250)) {
            Event::Key(k) => match k.key {
                Key::Esc => return false,
                Key::Char('p') | Key::Char('P') | Key::Enter => return true,
                Key::PgDn => {
                    if sy < max_sy {
                        sy = (sy + h - 3).min(max_sy);
                    } else if page + 1 < pages.len() {
                        page += 1;
                        sy = 0;
                    }
                }
                Key::PgUp => {
                    if sy > 0 {
                        sy = (sy - (h - 3)).max(0);
                    } else if page > 0 {
                        page -= 1;
                        sy = 0;
                    }
                }
                Key::Down => sy = (sy + 1).min(max_sy),
                Key::Up => sy = (sy - 1).max(0),
                Key::Right => sx = (sx + 4).min((cols + 2 - w).max(0)),
                Key::Left => sx = (sx - 4).max(0),
                Key::Home => {
                    page = 0;
                    sy = 0;
                }
                Key::End => {
                    page = pages.len().saturating_sub(1);
                    sy = 0;
                }
                _ => {}
            },
            Event::Mouse(m) => match m.kind {
                MouseKind::ScrollDown => sy = (sy + 3).min(max_sy),
                MouseKind::ScrollUp => sy = (sy - 3).max(0),
                _ => {}
            },
            _ => {}
        }
    }
}

/// The Print dialog: number of copies, optional page range, and where to send the output.
/// `body` is the document as plain lines (`\x0c` alone on a line = page break).
pub fn print_dialog(ui: &mut Ui, body: &[String], setup: &PageSetup, file: &str) {
    let default_out = {
        let stem = file.rsplit_once('.').map(|(a, _)| a).unwrap_or(file);
        format!("{}.txt", stem.to_lowercase())
    };
    let mut d = Dialog::new("Print", 64, 12);
    let copies = d.text(2, 1, "Number of ~copies:", 4, "1");
    let specific = d.check(2, 3, "Print ~specific pages", false);
    let range = d.text(30, 3, "~Pages:", 10, "");
    let to_file = d.check(2, 5, "Print to ~file", true);
    let fname = d.text(30, 5, "File ~name:", 12, &default_out);
    d.label(2, 7, "Clear \"Print to file\" to send pages to the lpr command.");
    d.button_row(&[(" ~Print ", 1), ("Cancel", 0)]);
    if d.run(ui).is_none() {
        return;
    }
    let pages = paginate(body, setup, file);
    let n = d.text_value(copies).parse::<usize>().unwrap_or(1).clamp(1, 99);
    let mut wanted: Vec<usize> = (0..pages.len()).collect();
    if d.checked(specific) {
        let mut sel = Vec::new();
        for part in d.text_value(range).split(',') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let (a, b) = match part.split_once(|c| c == '-' || c == ':') {
                Some((a, b)) => (a.trim().parse::<u32>().ok(), b.trim().parse::<u32>().ok()),
                None => (part.parse::<u32>().ok(), part.parse::<u32>().ok()),
            };
            if let (Some(a), Some(b)) = (a, b) {
                for p in a..=b {
                    if p >= setup.first_page {
                        let idx = (p - setup.first_page) as usize;
                        if idx < pages.len() {
                            sel.push(idx);
                        }
                    }
                }
            } else {
                alert(ui, "Page range not valid.");
                return;
            }
        }
        wanted = sel;
    }
    let mut out = String::new();
    for _ in 0..n {
        for &i in &wanted {
            for l in &pages[i] {
                out.push_str(l.trim_end());
                out.push('\n');
            }
            out.push('\x0c');
        }
    }
    if d.checked(to_file) {
        let name = d.text_value(fname);
        if name.is_empty() {
            alert(ui, "File name not valid.");
            return;
        }
        match std::fs::write(&name, out) {
            Ok(()) => alert(ui, &format!("Printed {} page(s) to {}.", wanted.len() * n, name)),
            Err(e) => alert(ui, &format!("Cannot write file: {}", e)),
        }
    } else {
        use std::io::Write;
        let res = std::process::Command::new("lpr").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
        match res {
            Ok(mut child) => {
                if let Some(mut si) = child.stdin.take() {
                    let _ = si.write_all(out.as_bytes());
                }
                let _ = child.wait();
                alert(ui, &format!("Sent {} page(s) to the printer.", wanted.len() * n));
            }
            Err(_) => alert(ui, "Printer not available (the lpr command was not found). Use Print to file."),
        }
    }
}

/// Preview, and print if the user asks for it from the preview screen.
pub fn preview_dialog(ui: &mut Ui, body: &[String], setup: &PageSetup, file: &str) {
    let pages = paginate(body, setup, file);
    if preview(ui, &pages, setup) {
        print_dialog(ui, body, setup, file);
    }
}
