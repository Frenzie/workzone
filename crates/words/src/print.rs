//! Renders the document to plain page lines for printing and preview.

use crate::layout::{layout_para, Cfg, Layout, Line, RowKind};
use crate::model::*;
use crate::WordDoc;

fn put(buf: &mut Vec<char>, x: i64, c: char) {
    if !(0..4000).contains(&x) {
        return;
    }
    let x = x as usize;
    if buf.len() <= x {
        buf.resize(x + 1, ' ');
    }
    buf[x] = c;
}

/// One layout row as a line of printed text.
fn render_line(text: &[Ch], lay: &Layout, line: &Line) -> String {
    let mut buf: Vec<char> = Vec::new();
    match line.kind {
        RowKind::Blank | RowKind::PageBreak => {}
        RowKind::BorderTop | RowKind::BorderBottom => {
            let top = line.kind == RowKind::BorderTop;
            for c in lay.left..lay.right {
                put(&mut buf, c as i64, '─');
            }
            if let Some(l) = lay.box_l {
                put(&mut buf, l as i64, if top { '┌' } else { '└' });
            }
            if let Some(r) = lay.box_r {
                put(&mut buf, r as i64, if top { '┐' } else { '┘' });
            }
        }
        RowKind::Text => {
            for k in 0..line.end.saturating_sub(line.start) {
                let idx = line.start + k;
                let (ch, x0) = match (text.get(idx), line.xs.get(k)) {
                    (Some(c), Some(x)) => (c.c, *x as i64),
                    _ => break,
                };
                let w = line.xs.get(k + 1).map(|&n| n as i64 - x0).unwrap_or(1);
                match ch {
                    TAB => {
                        if let Some(l) = line.leaders.iter().find(|l| l.0 == idx) {
                            for j in 0..w {
                                put(&mut buf, x0 + j, l.1);
                            }
                        }
                    }
                    LINE_BREAK | PAGE_BREAK => {}
                    NBSP | ' ' => {}
                    c => put(&mut buf, x0, c),
                }
            }
        }
    }
    if line.boxed && !matches!(line.kind, RowKind::BorderTop | RowKind::BorderBottom | RowKind::PageBreak) {
        if let Some(l) = lay.box_l {
            put(&mut buf, l as i64, '│');
        }
        if let Some(r) = lay.box_r {
            put(&mut buf, r as i64, '│');
        }
    }
    let s: String = buf.into_iter().collect();
    s.trim_end().to_string()
}

impl WordDoc {
    /// The document as plain lines laid out for the page: indents, alignment and
    /// spacing applied, print codes expanded, a line holding only a form feed at
    /// each page break, footnotes collected at the end.
    pub(crate) fn page_lines(&self) -> Vec<String> {
        let cfg = Cfg { width: self.setup.text_cols(), default_tab: self.default_tab, show_notes: false };
        let per = self.setup.text_rows().max(1);
        let (date, time) = crate::dialogs::now_strings();
        let mut out: Vec<String> = Vec::new();
        let mut used = 0usize;
        let mut page = self.setup.first_page as usize;
        let mut notes: Vec<String> = Vec::new();
        for para in &self.paras {
            let mut text: Vec<Ch> = Vec::with_capacity(para.len());
            let mut ni = 0;
            // the page a print code lands on: manual breaks before it are counted,
            // automatic ones inside the paragraph are not known yet
            let mut at_page = if used >= per { page + 1 } else { page };
            for ch in &para.text {
                if ch.c == PAGE_BREAK {
                    at_page += 1;
                }
                let sub: Option<String> = match ch.c {
                    CODE_PAGE => Some(at_page.to_string()),
                    CODE_FILE => Some(self.title.clone()),
                    CODE_DATE => Some(date.clone()),
                    CODE_TIME => Some(time.clone()),
                    NOTE_MARK => {
                        notes.push(para.notes.get(ni).cloned().unwrap_or_default());
                        ni += 1;
                        Some(format!("[{}]", notes.len()))
                    }
                    _ => None,
                };
                match sub {
                    Some(s) => text.extend(s.chars().map(|c| Ch { c, st: ch.st })),
                    None => text.push(*ch),
                }
            }
            let lay = layout_para(&text, &[], &para.fmt, &cfg);
            let n = lay.lines.len();
            if !lay.has_break && para.fmt.keep_together && n <= per && used > 0 && used + n > per {
                out.push("\x0c".to_string());
                used = 0;
                page += 1;
            }
            for line in &lay.lines {
                if line.kind == RowKind::PageBreak {
                    out.push("\x0c".to_string());
                    used = 0;
                    page += 1;
                    continue;
                }
                if used >= per {
                    used = 0;
                    page += 1;
                }
                used += 1;
                out.push(render_line(&text, &lay, line));
            }
        }
        if !notes.is_empty() {
            out.push(String::new());
            out.push("_".repeat(20));
            for (i, n) in notes.iter().enumerate() {
                let label = format!("[{}] ", i + 1);
                let hang = label.chars().count() as f64 / CPI;
                let fmt = ParaFmt { left: hang, first: -hang, ..ParaFmt::default() };
                let text: Vec<Ch> = format!("{}{}", label, n).chars().map(|c| Ch { c, st: 0 }).collect();
                let lay = layout_para(&text, &[], &fmt, &cfg);
                for line in &lay.lines {
                    out.push(render_line(&text, &lay, line));
                }
            }
        }
        out
    }
}
