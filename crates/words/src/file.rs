//! The native file format (readable, line based) and plain-text loading.
//!
//! ```text
//! WORKSHOP-WORD 1
//! page <page setup line>
//! options ruler=1 all=0 notes=0 wrapscreen=0 replace=0 deftab=0.5
//! cursor <paragraph> <offset>
//! P align=L left=0 first=0 right=0 spacing=1 before=0 after=0 keep=0 next=0 borders=0
//! tab <inches> <L|C|R|D> [leader]        (any number, optional)
//! mark <offset> <bookmark name>          (any number, optional)
//! note <footnote text>                   (one for each \* in the text)
//! S <count>:<style bits> ...             (style runs; omitted for plain text)
//! T <text>                               (ends the paragraph record)
//! ```
//! In text, `\\` is a backslash and `\t \n \f \_ \p \F \d \T \*` stand for tab,
//! end-of-line mark, page break, non-breaking space, the page / file / date / time
//! print codes and a footnote reference.

use crate::model::*;
use crate::WordDoc;
use common::print::PageSetup;

pub const MAGIC: &str = "WORKSHOP-WORD";

fn esc_text(text: &[Ch]) -> String {
    let mut s = String::with_capacity(text.len() + 8);
    for ch in text {
        match ch.c {
            '\\' => s.push_str("\\\\"),
            TAB => s.push_str("\\t"),
            LINE_BREAK => s.push_str("\\n"),
            PAGE_BREAK => s.push_str("\\f"),
            NBSP => s.push_str("\\_"),
            CODE_PAGE => s.push_str("\\p"),
            CODE_FILE => s.push_str("\\F"),
            CODE_DATE => s.push_str("\\d"),
            CODE_TIME => s.push_str("\\T"),
            NOTE_MARK => s.push_str("\\*"),
            c if (c as u32) < 32 || c == '\u{7f}' => {}
            c => s.push(c),
        }
    }
    s
}

fn unesc_text(s: &str) -> Vec<char> {
    let mut out = Vec::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            if (c as u32) >= 32 {
                out.push(c);
            }
            continue;
        }
        match it.next() {
            Some('\\') | None => out.push('\\'),
            Some('t') => out.push(TAB),
            Some('n') => out.push(LINE_BREAK),
            Some('f') => out.push(PAGE_BREAK),
            Some('_') => out.push(NBSP),
            Some('p') => out.push(CODE_PAGE),
            Some('F') => out.push(CODE_FILE),
            Some('d') => out.push(CODE_DATE),
            Some('T') => out.push(CODE_TIME),
            Some('*') => out.push(NOTE_MARK),
            Some(o) => out.push(o),
        }
    }
    out
}

fn esc_plain(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "")
}

fn unesc_plain(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') => out.push(' '),
                Some(o) => out.push(o),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn save_native(doc: &WordDoc) -> String {
    let mut s = String::new();
    s.push_str(MAGIC);
    s.push_str(" 1\n");
    s.push_str(&format!("page {}\n", doc.setup.to_line().replace(['\n', '\r'], " ")));
    s.push_str(&format!(
        "options ruler={} all={} notes={} wrapscreen={} replace={} deftab={}\n",
        doc.show_ruler as u8, doc.show_all as u8, doc.show_notes as u8, doc.wrap_screen as u8, doc.typing_replaces as u8, doc.default_tab
    ));
    s.push_str(&format!("cursor {} {}\n", doc.cur.p, doc.cur.o));
    for p in &doc.paras {
        let f = &p.fmt;
        s.push_str(&format!(
            "P align={} left={} first={} right={} spacing={} before={} after={} keep={} next={} borders={}\n",
            f.align.code(),
            f.left,
            f.first,
            f.right,
            f.spacing,
            f.before,
            f.after,
            f.keep_together as u8,
            f.keep_next as u8,
            f.borders
        ));
        for t in &f.tabs {
            if t.leader == ' ' {
                s.push_str(&format!("tab {} {}\n", t.pos, t.align.code()));
            } else {
                s.push_str(&format!("tab {} {} {}\n", t.pos, t.align.code(), t.leader));
            }
        }
        for (name, o) in &p.marks {
            s.push_str(&format!("mark {} {}\n", o, name.replace(['\n', '\r'], " ")));
        }
        for n in &p.notes {
            s.push_str(&format!("note {}\n", esc_plain(n)));
        }
        if p.text.iter().any(|c| c.st != 0) {
            s.push('S');
            let mut i = 0;
            while i < p.text.len() {
                let st = p.text[i].st;
                let mut j = i;
                while j < p.text.len() && p.text[j].st == st {
                    j += 1;
                }
                s.push_str(&format!(" {}:{}", j - i, st));
                i = j;
            }
            s.push('\n');
        }
        s.push_str("T ");
        s.push_str(&esc_text(&p.text));
        s.push('\n');
    }
    s
}

fn num(v: &str, default: f64, lo: f64, hi: f64) -> f64 {
    match v.parse::<f64>() {
        Ok(x) if x.is_finite() => x.clamp(lo, hi),
        _ => default,
    }
}

fn parse_para_fmt(rest: &str) -> ParaFmt {
    let mut f = ParaFmt::default();
    for kv in rest.split_whitespace() {
        let (k, v) = match kv.split_once('=') {
            Some(x) => x,
            None => continue,
        };
        match k {
            "align" => f.align = Align::from_code(v.chars().next().unwrap_or('L')),
            "left" => f.left = num(v, 0.0, 0.0, 50.0),
            "first" => f.first = num(v, 0.0, -50.0, 50.0),
            "right" => f.right = num(v, 0.0, 0.0, 50.0),
            "spacing" => f.spacing = num(v, 1.0, 0.5, 20.0),
            "before" => f.before = num(v, 0.0, 0.0, 60.0),
            "after" => f.after = num(v, 0.0, 0.0, 60.0),
            "keep" => f.keep_together = v == "1",
            "next" => f.keep_next = v == "1",
            "borders" => f.borders = v.parse::<u8>().unwrap_or(0) & B_OUTLINE,
            _ => {}
        }
    }
    f
}

pub fn load_native(doc: &mut WordDoc, src: &str) {
    let mut paras: Vec<Para> = Vec::new();
    let mut cur = Para::new(ParaFmt::default());
    let mut runs: Vec<(usize, u8)> = Vec::new();
    let mut cursor = Pos::new(0, 0);
    for (ln, line) in src.split('\n').enumerate() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if ln == 0 && line.starts_with(MAGIC) {
            continue;
        }
        let (tag, rest) = match line.split_once(' ') {
            Some(x) => x,
            None => (line, ""),
        };
        match tag {
            "page" => doc.setup = PageSetup::from_line(rest),
            "options" => {
                for kv in rest.split_whitespace() {
                    if let Some((k, v)) = kv.split_once('=') {
                        let on = v == "1";
                        match k {
                            "ruler" => doc.show_ruler = on,
                            "all" => doc.show_all = on,
                            "notes" => doc.show_notes = on,
                            "wrapscreen" => doc.wrap_screen = on,
                            "replace" => doc.typing_replaces = on,
                            "deftab" => doc.default_tab = num(v, 0.5, 0.1, 10.0),
                            _ => {}
                        }
                    }
                }
            }
            "cursor" => {
                let mut it = rest.split_whitespace().filter_map(|x| x.parse::<usize>().ok());
                if let (Some(p), Some(o)) = (it.next(), it.next()) {
                    cursor = Pos::new(p, o);
                }
            }
            "P" => {
                cur = Para::new(parse_para_fmt(rest));
                runs.clear();
            }
            "tab" => {
                let mut it = rest.split(' ').filter(|x| !x.is_empty());
                if let Some(pos) = it.next().and_then(|x| x.parse::<f64>().ok()) {
                    if pos.is_finite() && (0.0..=50.0).contains(&pos) {
                        let align = TabAlign::from_code(it.next().and_then(|x| x.chars().next()).unwrap_or('L'));
                        let leader = it.next().and_then(|x| x.chars().next()).filter(|c| LEADERS.contains(c)).unwrap_or(' ');
                        cur.fmt.set_tab(TabStop { pos, align, leader });
                    }
                }
            }
            "mark" => {
                if let Some((o, name)) = rest.split_once(' ') {
                    if let Ok(o) = o.parse::<usize>() {
                        if !name.trim().is_empty() {
                            cur.marks.push((name.trim().to_string(), o));
                        }
                    }
                }
            }
            "note" => cur.notes.push(unesc_plain(rest)),
            "S" => {
                runs.clear();
                for r in rest.split_whitespace() {
                    if let Some((n, st)) = r.split_once(':') {
                        if let (Ok(n), Ok(st)) = (n.parse::<usize>(), st.parse::<u8>()) {
                            runs.push((n, st & 63));
                        }
                    }
                }
            }
            "T" => {
                let chars = unesc_text(rest);
                let mut text: Vec<Ch> = chars.into_iter().map(|c| Ch { c, st: 0 }).collect();
                let mut i = 0;
                for &(n, st) in &runs {
                    for ch in text.iter_mut().skip(i).take(n) {
                        ch.st = st;
                    }
                    i = i.saturating_add(n);
                    if i >= text.len() {
                        break;
                    }
                }
                cur.text = text;
                cur.fix_notes();
                paras.push(std::mem::replace(&mut cur, Para::new(ParaFmt::default())));
                runs.clear();
            }
            _ => {}
        }
    }
    if paras.is_empty() {
        paras.push(Para::new(ParaFmt::default()));
    }
    doc.paras = paras;
    doc.cur = clamp_pos(&doc.paras, cursor);
}

/// Plain text: one paragraph per line. Falls back to the DOS character set
/// when the bytes are not valid UTF-8.
pub fn load_text(bytes: &[u8]) -> Vec<Para> {
    let text: String = match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|&b| crate::wps::cp437(b)).collect(),
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    // a DOS end-of-file mark and the final line end are not part of the text
    let text = text.trim_end_matches('\u{1a}');
    let text = text.strip_suffix('\n').unwrap_or(text);
    paras_from_text(text, 0, &ParaFmt::default())
}
