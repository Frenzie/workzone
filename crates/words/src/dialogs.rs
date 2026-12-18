//! The word processor's dialog boxes and the commands that are driven by them.

use crate::edit::SearchSpec;
use crate::model::*;
use crate::WordDoc;
use common::{Ctx, Settings};
use tui::dialog::Kind;
use tui::{alert, message_box, Dialog, DlgAction, DlgEvent, Ui, CANCEL, OK};

/// A text box's value exactly as typed (not trimmed).
fn raw_text(d: &Dialog, id: usize) -> String {
    match d.ctls.get(id).map(|c| &c.kind) {
        Some(Kind::Text { value, .. }) => value.iter().collect(),
        _ => String::new(),
    }
}

fn parse_signed(settings: &Settings, s: &str) -> Option<f64> {
    let s = s.trim();
    match s.strip_prefix('-') {
        Some(r) => settings.parse_len(r).map(|v| -v),
        None => settings.parse_len(s),
    }
}

fn show_signed(settings: &Settings, v: f64) -> String {
    if v < -0.0001 {
        format!("-{}", settings.show_len(-v))
    } else {
        settings.show_len(v.max(0.0))
    }
}

/// A count of lines such as `1`, `1.5` or `2 li` (`auto` = single).
fn parse_lines(s: &str) -> Option<f64> {
    let s = s.trim().to_ascii_lowercase();
    if s == "auto" {
        return Some(1.0);
    }
    let s = s.trim_end_matches("lines").trim_end_matches("line").trim_end_matches("li").trim();
    let v: f64 = s.parse().ok()?;
    if v.is_finite() && (0.0..=20.0).contains(&v) {
        Some(v)
    } else {
        None
    }
}

fn show_num(v: f64) -> String {
    let s = format!("{:.2}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() {
        "0".to_string()
    } else {
        s.to_string()
    }
}

/// Local date and time as short strings (`6/14/89`, `3:05 PM`).
pub(crate) fn now_strings() -> (String, String) {
    if let Ok(out) = std::process::Command::new("date").arg("+%-m/%-d/%y%n%-I:%M %p").output() {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).to_string();
            let mut it = s.lines();
            if let (Some(d), Some(t)) = (it.next(), it.next()) {
                if d.contains('/') && t.contains(':') {
                    return (d.trim().to_string(), t.trim().to_string());
                }
            }
        }
    }
    common::print::today_strings()
}

fn tab_label(settings: &Settings, t: &TabStop) -> String {
    format!("{:<8}{} {}", settings.show_len(t.pos), t.align.code(), t.leader)
}

impl WordDoc {
    /// Repaint the document window (while a sequence of dialogs is running).
    pub(crate) fn redraw(&mut self, ui: &mut Ui) {
        let a = self.last_area;
        if a.w >= 5 && a.h >= 4 {
            let keep = self.follow;
            self.follow = false;
            self.draw_window(ui, a, true);
            self.follow = keep;
        }
    }

    // ---- Edit menu ----

    pub(crate) fn insert_special_dialog(&mut self, ui: &mut Ui) {
        let mut d = Dialog::new("Insert Special", 40, 16);
        let r = d.radio(
            3,
            1,
            "",
            &["~End-of-line mark", "~Manual page break", "~Non-breaking space", "Print ~page", "Print ~file", "Print ~date", "Print ~time", "~Current date", "C~urrent time"],
            0,
        );
        d.ok_cancel();
        if d.run(ui).is_none() {
            return;
        }
        self.insert_special(d.selected(r));
    }

    /// Insert the n-th entry of the Insert Special list.
    pub(crate) fn insert_special(&mut self, which: usize) {
        match which {
            0 => self.insert_char_special(LINE_BREAK),
            1 => self.insert_char_special(PAGE_BREAK),
            2 => self.insert_char_special(NBSP),
            3 => self.insert_char_special(CODE_PAGE),
            4 => self.insert_char_special(CODE_FILE),
            5 => self.insert_char_special(CODE_DATE),
            6 => self.insert_char_special(CODE_TIME),
            7 | 8 => {
                let (date, time) = now_strings();
                let st = self.cur_style();
                let s = if which == 7 { date } else { time };
                let chars: Vec<Ch> = s.chars().map(|c| Ch { c, st }).collect();
                self.insert_text_chars(&chars);
            }
            _ => {}
        }
    }

    /// The footnote mark at (or just before) the cursor: (offset, index into notes).
    fn note_at_cursor(&self) -> Option<(usize, usize)> {
        let c = clamp_pos(&self.paras, self.cur);
        let para = &self.paras[c.p];
        let at = if para.text.get(c.o).map(|x| x.c) == Some(NOTE_MARK) {
            c.o
        } else if c.o > 0 && para.text[c.o - 1].c == NOTE_MARK {
            c.o - 1
        } else {
            return None;
        };
        Some((at, para.note_count(0, at)))
    }

    pub(crate) fn footnote_dialog(&mut self, ui: &mut Ui) {
        let existing = self.note_at_cursor();
        let initial = match existing {
            Some((_, ni)) => self.paras.get(self.cur.p).and_then(|p| p.notes.get(ni)).cloned().unwrap_or_default(),
            None => String::new(),
        };
        if let Some(text) = tui::prompt(ui, "Footnote", "Footnote ~text:", &initial, 44) {
            self.set_footnote(&text);
        }
    }

    /// Insert a footnote at the cursor, or change the one the cursor is on.
    pub(crate) fn set_footnote(&mut self, text: &str) {
        let text: String = text.chars().filter(|&c| (c as u32) >= 32).collect();
        match self.note_at_cursor() {
            Some((_, ni)) => {
                let p = self.cur.p.min(self.paras.len() - 1);
                self.begin(p, p + 1);
                if let Some(n) = self.paras[p].notes.get_mut(ni) {
                    *n = text;
                }
                self.commit();
            }
            None => {
                if text.is_empty() {
                    return;
                }
                let mut frag = Para::new(ParaFmt::default());
                frag.text.push(Ch { c: NOTE_MARK, st: self.cur_style() });
                frag.notes.push(text);
                self.insert_fragment(vec![frag], false);
            }
        }
    }

    pub(crate) fn bookmark_dialog(&mut self, ui: &mut Ui) {
        let names: Vec<String> = self.bookmarks().into_iter().map(|b| b.0).collect();
        let mut d = Dialog::new("Bookmark Name", 46, 15);
        let t = d.text(2, 1, "~Name:", 30, "");
        let l = d.list(2, 3, 40, 8, "~Bookmarks:", names, 0);
        d.button_row(&[("  OK  ", OK), ("~Delete", 10), ("Cancel", CANCEL)]);
        let res = d.run_with(ui, &mut |d, ev| {
            if let DlgEvent::Changed(i) = ev {
                if *i == l {
                    if let Some(s) = d.selected_item(l) {
                        d.set_text(t, &s);
                    }
                }
            }
            None
        });
        let mut name = d.text_value(t);
        if name.is_empty() && d.focus == l {
            name = d.selected_item(l).unwrap_or_default();
        }
        match res {
            Some(OK) if !name.is_empty() => self.set_bookmark(&name),
            Some(10) if !name.is_empty() && !self.delete_bookmark(&name) => alert(ui, "Bookmark not found."),
            _ => {}
        }
    }

    pub(crate) fn delete_bookmark(&mut self, name: &str) -> bool {
        let key = name.trim().to_lowercase();
        let mut found = false;
        for p in &mut self.paras {
            let n = p.marks.len();
            p.marks.retain(|m| m.0.to_lowercase() != key);
            found |= p.marks.len() != n;
        }
        if found {
            self.dirty = true;
        }
        found
    }

    /// Name the cursor position (a name can mark only one place).
    pub(crate) fn set_bookmark(&mut self, name: &str) {
        let name = name.trim().replace(['\t', '\n', '\r'], " ");
        if name.is_empty() {
            return;
        }
        self.delete_bookmark(&name);
        let c = clamp_pos(&self.paras, self.cur);
        self.paras[c.p].marks.push((name, c.o));
        self.dirty = true;
    }

    // ---- Select menu ----

    pub(crate) fn goto_dialog(&mut self, ui: &mut Ui) {
        let names: Vec<String> = self.bookmarks().into_iter().map(|b| b.0).collect();
        let mut d = Dialog::new("Go To", 46, 15);
        let t = d.text(2, 1, "~Go to:", 30, "");
        let l = d.list(2, 3, 40, 8, "~Names:", names, 0);
        d.ok_cancel();
        let res = d.run_with(ui, &mut |d, ev| {
            if let DlgEvent::Changed(i) = ev {
                if *i == l {
                    if let Some(s) = d.selected_item(l) {
                        d.set_text(t, &s);
                    }
                }
            }
            None
        });
        if res.is_none() {
            return;
        }
        let mut target = d.text_value(t);
        if target.is_empty() && d.focus == l {
            target = d.selected_item(l).unwrap_or_default();
        }
        if target.is_empty() {
            return;
        }
        if !self.goto_target(&target) {
            alert(ui, "Page or bookmark not found.");
        }
    }

    /// Go to a page number or a bookmark name.
    pub(crate) fn goto_target(&mut self, target: &str) -> bool {
        self.update();
        let target = target.trim();
        let key = target.to_lowercase();
        if let Some((_, pos)) = self.bookmarks().into_iter().find(|b| b.0.to_lowercase() == key) {
            self.move_to(pos, false);
            return true;
        }
        if let Ok(n) = target.parse::<usize>() {
            if let Some(pos) = self.page_pos(n) {
                self.move_to(pos, false);
                let (row, _) = self.row_of(pos);
                self.top = row.min(self.max_top());
                return true;
            }
        }
        false
    }

    fn search_seed(&self) -> String {
        // a short selection inside one paragraph is offered as the text to find
        if let Some((a, b)) = self.sel() {
            if a.p == b.p && b.o - a.o <= 40 {
                return self.paras[a.p].slice(a.o, b.o).plain().replace('\n', " ");
            }
        }
        self.last_search.as_ref().map(|s| s.raw.clone()).unwrap_or_default()
    }

    pub(crate) fn search_dialog(&mut self, ui: &mut Ui) {
        let (ww, mc) = self.last_search.as_ref().map(|s| (s.whole_word, s.match_case)).unwrap_or((false, false));
        let mut d = Dialog::new("Search", 60, 10);
        let t = d.text(2, 1, "~Search for:", 38, &self.search_seed());
        let w = d.check(2, 3, "Match ~whole word", ww);
        let c = d.check(2, 4, "Match ~upper/lower case", mc);
        d.ok_cancel();
        if d.run(ui).is_none() {
            return;
        }
        let raw = raw_text(&d, t);
        if raw.is_empty() {
            return;
        }
        let spec = SearchSpec::new(&raw, d.checked(w), d.checked(c));
        let found = self.search_next(&spec);
        self.last_search = Some(spec);
        if !found {
            alert(ui, "No match found.");
        }
    }

    /// F7: repeat the last search.
    pub(crate) fn search_again(&mut self, ui: &mut Ui) {
        match self.last_search.clone() {
            Some(spec) => {
                if !self.search_next(&spec) {
                    alert(ui, "No match found.");
                }
            }
            None => self.search_dialog(ui),
        }
    }

    pub(crate) fn replace_dialog(&mut self, ui: &mut Ui) {
        let (ww, mc) = self.last_search.as_ref().map(|s| (s.whole_word, s.match_case)).unwrap_or((false, false));
        let mut d = Dialog::new("Replace", 62, 11);
        let t = d.text(2, 1, "~Search for:  ", 38, &self.search_seed());
        let r = d.text(2, 2, "Replace ~with:", 38, &self.last_replace);
        let w = d.check(2, 4, "Match w~hole word", ww);
        let c = d.check(2, 5, "Match ~upper/lower case", mc);
        d.button_row(&[("~Replace", 10), ("Replace ~All", 11), ("Cancel", CANCEL)]);
        let res = d.run(ui);
        let raw = raw_text(&d, t);
        let with = raw_text(&d, r);
        if res.is_none() || raw.is_empty() {
            return;
        }
        let spec = SearchSpec::new(&raw, d.checked(w), d.checked(c));
        self.last_search = Some(spec.clone());
        self.last_replace = with.clone();
        if res == Some(11) {
            let n = self.replace_all(&spec, &with);
            self.update();
            if n == 0 {
                alert(ui, "No match found.");
            } else {
                alert(ui, &format!("{} occurrence{} replaced.", n, if n == 1 { "" } else { "s" }));
            }
        } else {
            self.replace_interactive(ui, &spec, &with);
        }
    }

    /// Replace with a Yes/No/Cancel question at each match, from the cursor
    /// to the end and then from the top back to where it started.
    fn replace_interactive(&mut self, ui: &mut Ui, spec: &SearchSpec, with: &str) {
        let start = self.sel().map(|s| s.0).unwrap_or(self.cur);
        let mut limit = start;
        let mut from = start;
        let mut wrapped = false;
        let mut any = false;
        loop {
            let (a, b) = match self.find_forward(from, spec) {
                Some((a, b)) if !wrapped || a < limit => (a, b),
                _ => {
                    if wrapped {
                        break;
                    }
                    wrapped = true;
                    from = Pos::new(0, 0);
                    continue;
                }
            };
            any = true;
            self.select_range(a, b);
            self.update();
            self.show_near_top(a);
            self.redraw(ui);
            match message_box(ui, "Replace", "Replace this occurrence?", &[(" ~Yes ", 1), (" ~No ", 2), ("Cancel", CANCEL)]) {
                Some(1) => {
                    let end = self.replace_range(a, b, with);
                    self.update();
                    if a.p == limit.p && a < limit {
                        limit.o = (limit.o + end.o).saturating_sub(b.o);
                    }
                    from = end;
                }
                Some(2) => from = b,
                _ => break,
            }
        }
        self.anchor = None;
        self.follow = true;
        if !any {
            alert(ui, "No match found.");
        }
    }

    /// Asks what Copy Special should copy. Some(true) = paragraph format, Some(false) = character format.
    pub(crate) fn copy_special_dialog(&mut self, ui: &mut Ui) -> Option<bool> {
        let mut d = Dialog::new("Copy Special", 40, 9);
        let r = d.radio(3, 1, "", &["~Character format", "~Paragraph format"], 0);
        d.ok_cancel();
        d.run(ui)?;
        Some(d.selected(r) == 1)
    }

    // ---- Format menu ----

    pub(crate) fn font_dialog(&mut self, ui: &mut Ui) {
        let st = self.cur_style();
        let mut d = Dialog::new("Font & Style", 54, 14);
        d.list(2, 0, 18, 6, "~Fonts:", vec!["Terminal".to_string()], 0);
        d.label(23, 0, "Styles:");
        let b = d.check(23, 1, "~Bold", st & ST_BOLD != 0);
        let i = d.check(23, 2, "~Italic", st & ST_ITALIC != 0);
        let u = d.check(23, 3, "~Underline", st & ST_UNDER != 0);
        let s = d.check(23, 4, "~Strikethrough", st & ST_STRIKE != 0);
        let pos = d.radio(23, 6, "Position:", &["~Normal", "Su~perscript", "Subs~cript"], if st & ST_SUPER != 0 { 1 } else if st & ST_SUB != 0 { 2 } else { 0 });
        d.set_focus(b);
        d.ok_cancel();
        if d.run(ui).is_none() {
            return;
        }
        let mut n = 0;
        if d.checked(b) {
            n |= ST_BOLD;
        }
        if d.checked(i) {
            n |= ST_ITALIC;
        }
        if d.checked(u) {
            n |= ST_UNDER;
        }
        if d.checked(s) {
            n |= ST_STRIKE;
        }
        match d.selected(pos) {
            1 => n |= ST_SUPER,
            2 => n |= ST_SUB,
            _ => {}
        }
        self.set_style(n);
    }

    pub(crate) fn indents_dialog(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        let settings: &Settings = ctx.settings;
        let f = self.paras[self.para_range().0].fmt.clone();
        let init = [
            settings.show_len(f.left),
            show_signed(settings, f.first),
            settings.show_len(f.right),
            show_num(f.spacing),
            show_num(f.before),
            show_num(f.after),
        ];
        let mut d = Dialog::new("Indents & Spacing", 66, 15);
        let ids = [
            d.text(2, 1, "~Left indent:           ", 8, &init[0]),
            d.text(2, 2, "~1st line indent:       ", 8, &init[1]),
            d.text(2, 3, "~Right indent:          ", 8, &init[2]),
            d.text(2, 5, "Line ~spacing:          ", 8, &init[3]),
            d.text(2, 6, "Space ~before paragraph:", 8, &init[4]),
            d.text(2, 7, "Space ~after paragraph: ", 8, &init[5]),
        ];
        let al = d.radio(42, 1, "Alignment:", &["Le~ft", "~Center", "Ri~ght", "~Justified"], f.align.index());
        let kt = d.check(2, 9, "~Don't break this paragraph", f.keep_together);
        let kn = d.check(2, 10, "~Keep this paragraph with next", f.keep_next);
        d.ok_cancel();
        loop {
            if d.run(ui).is_none() {
                return;
            }
            let txt: Vec<String> = ids.iter().map(|&id| d.text_value(id)).collect();
            let vals = [
                settings.parse_len(&txt[0]),
                parse_signed(settings, &txt[1]),
                settings.parse_len(&txt[2]),
                parse_lines(&txt[3]),
                parse_lines(&txt[4]),
                parse_lines(&txt[5]),
            ];
            if vals.iter().any(|v| v.is_none()) {
                alert(ui, "Measurement not valid.");
                continue;
            }
            let v: Vec<f64> = vals.iter().map(|x| x.unwrap_or(0.0)).collect();
            let page = self.setup.text_cols() as f64 / CPI;
            if v[0] + v[1] < -0.0001 || v[0] + v[2] > page - 1.0 || v[3] < 0.5 {
                alert(ui, if v[3] < 0.5 { "Line spacing not valid." } else { "Indents are too large for the page." });
                continue;
            }
            // only the settings that were changed are applied, so a selection of
            // differently formatted paragraphs keeps its other formats
            let changed: Vec<bool> = (0..6).map(|k| txt[k] != init[k]).collect();
            let align = if d.selected(al) != f.align.index() { Some(Align::from_index(d.selected(al))) } else { None };
            let keep_t = if d.checked(kt) != f.keep_together { Some(d.checked(kt)) } else { None };
            let keep_n = if d.checked(kn) != f.keep_next { Some(d.checked(kn)) } else { None };
            if changed.iter().any(|&c| c) || align.is_some() || keep_t.is_some() || keep_n.is_some() {
                self.apply_para(|pf| {
                    if changed[0] {
                        pf.left = v[0];
                    }
                    if changed[1] {
                        pf.first = v[1];
                    }
                    if changed[2] {
                        pf.right = v[2];
                    }
                    if changed[3] {
                        pf.spacing = v[3];
                    }
                    if changed[4] {
                        pf.before = v[4];
                    }
                    if changed[5] {
                        pf.after = v[5];
                    }
                    if let Some(a) = align {
                        pf.align = a;
                    }
                    if let Some(k) = keep_t {
                        pf.keep_together = k;
                    }
                    if let Some(k) = keep_n {
                        pf.keep_next = k;
                    }
                });
            }
            return;
        }
    }

    pub(crate) fn tabs_dialog(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        let settings: &Settings = ctx.settings;
        let mut fmt = self.paras[self.para_range().0].fmt.clone();
        let original = fmt.tabs.clone();
        let mut default_tab = self.default_tab;
        loop {
            let labels = |f: &ParaFmt| -> Vec<String> { f.tabs.iter().map(|t| tab_label(settings, t)).collect() };
            let mut d = Dialog::new("Tabs", 64, 16);
            let pos = d.text(2, 1, "~Position:", 10, "");
            let al = d.radio(2, 3, "Alignment:", &["~Left", "~Center", "~Right", "~Decimal"], 0);
            let ld = d.radio(20, 3, "Leader:", &["~None", "~1 ....", "~2 ----", "~3 ____", "~4 ===="], 0);
            let list = d.list(40, 1, 20, 10, "Tab ~stops:", labels(&fmt), 0);
            let msg = d.label(2, 10, &format!("Default tab spacing: {}", settings.show_len(default_tab)));
            d.button_row(&[("~Insert", 10), ("D~elete", 11), ("Delete ~All", 12), ("De~fault...", 13), ("D~one", OK)]);
            let res = d.run_with(ui, &mut |d, ev| match ev {
                DlgEvent::Changed(i) if *i == list => {
                    if let Some(t) = fmt.tabs.get(d.selected(list)) {
                        d.set_text(pos, &settings.show_len(t.pos));
                        d.set_selected(al, t.align.index());
                        d.set_selected(ld, LEADERS.iter().position(|&c| c == t.leader).unwrap_or(0));
                    }
                    None
                }
                DlgEvent::Button(10) => {
                    match settings.parse_len(&d.text_value(pos)) {
                        Some(p) if p <= 22.0 => {
                            fmt.set_tab(TabStop { pos: p, align: TabAlign::from_index(d.selected(al)), leader: LEADERS[d.selected(ld).min(4)] });
                            d.set_items(list, fmt.tabs.iter().map(|t| tab_label(settings, t)).collect());
                            if let Some(k) = fmt.tabs.iter().position(|t| (t.pos - p).abs() < 0.05) {
                                d.set_selected(list, k);
                            }
                            d.set_text(pos, "");
                            d.set_label(msg, "Tab stop set.");
                        }
                        _ => d.set_label(msg, "Position not valid."),
                    }
                    d.set_focus(pos);
                    Some(DlgAction::Continue)
                }
                DlgEvent::Button(11) => {
                    let target = settings.parse_len(&d.text_value(pos)).or_else(|| fmt.tabs.get(d.selected(list)).map(|t| t.pos));
                    let done = target.map(|p| fmt.clear_tab(p)).unwrap_or(false);
                    d.set_items(list, fmt.tabs.iter().map(|t| tab_label(settings, t)).collect());
                    d.set_text(pos, "");
                    d.set_label(msg, if done { "Tab stop deleted." } else { "No tab stop at that position." });
                    Some(DlgAction::Continue)
                }
                DlgEvent::Button(12) => {
                    fmt.tabs.clear();
                    d.set_items(list, Vec::new());
                    d.set_label(msg, "All tab stops deleted.");
                    Some(DlgAction::Continue)
                }
                _ => None,
            });
            match res {
                Some(13) => {
                    if let Some(s) = tui::prompt(ui, "Default Tabs", "Default tab ~spacing:", &settings.show_len(default_tab), 10) {
                        match settings.parse_len(&s) {
                            Some(v) if (0.1..=10.0).contains(&v) => default_tab = v,
                            _ => alert(ui, "Measurement not valid."),
                        }
                    }
                }
                Some(_) => break,
                None => return,
            }
        }
        if fmt.tabs != original {
            let tabs = fmt.tabs.clone();
            self.apply_para(move |pf| pf.tabs = tabs.clone());
        }
        if (default_tab - self.default_tab).abs() > 1e-9 {
            self.default_tab = default_tab;
            self.dirty = true;
            self.relayout_all();
        }
    }

    pub(crate) fn borders_dialog(&mut self, ui: &mut Ui) {
        let cur = self.paras[self.para_range().0].fmt.borders;
        let mut d = Dialog::new("Borders", 34, 12);
        let o = d.check(3, 1, "~Outline", cur & B_OUTLINE == B_OUTLINE);
        let ids = [d.check(3, 3, "~Top", cur & B_TOP != 0), d.check(3, 4, "~Bottom", cur & B_BOTTOM != 0), d.check(3, 5, "~Left", cur & B_LEFT != 0), d.check(3, 6, "~Right", cur & B_RIGHT != 0)];
        d.ok_cancel();
        if d.run(ui).is_none() {
            return;
        }
        let was_outline = cur & B_OUTLINE == B_OUTLINE;
        let mut n = 0u8;
        for (k, bit) in [B_TOP, B_BOTTOM, B_LEFT, B_RIGHT].iter().enumerate() {
            if d.checked(ids[k]) {
                n |= bit;
            }
        }
        if d.checked(o) && !was_outline {
            n = B_OUTLINE;
        } else if !d.checked(o) && was_outline && n == B_OUTLINE {
            n = 0;
        }
        if n != cur {
            self.apply_para(move |pf| pf.borders = n);
        }
    }
}
