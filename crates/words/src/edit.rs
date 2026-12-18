//! Editing: typing and deleting, character and paragraph formats, undo and redo,
//! the clipboard, move/copy, and search and replace.

use crate::model::{self, *};
use crate::{OpenEdit, PendKind, Pending, UndoRec, WordDoc};
use common::Ctx;
use tui::Ui;

const UNDO_LIMIT: usize = 300;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PatCh {
    Any,
    Lit(char),
}

#[derive(Clone, Debug)]
pub(crate) struct SearchSpec {
    pub raw: String,
    pub pat: Vec<PatCh>,
    pub whole_word: bool,
    pub match_case: bool,
}

impl SearchSpec {
    /// `?` matches any one character; `^?` a real question mark, `^t` a tab,
    /// `^n` an end-of-line mark, `^^` a caret.
    pub fn new(raw: &str, whole_word: bool, match_case: bool) -> SearchSpec {
        let mut pat = Vec::new();
        let mut it = raw.chars();
        while let Some(c) = it.next() {
            match c {
                '?' => pat.push(PatCh::Any),
                '^' => match it.next() {
                    Some('t') | Some('T') => pat.push(PatCh::Lit(TAB)),
                    Some('n') | Some('N') => pat.push(PatCh::Lit(LINE_BREAK)),
                    Some(o) => pat.push(PatCh::Lit(o)),
                    None => pat.push(PatCh::Lit('^')),
                },
                c => pat.push(PatCh::Lit(c)),
            }
        }
        SearchSpec { raw: raw.to_string(), pat, whole_word, match_case }
    }

    fn matches_at(&self, t: &[Ch], i: usize) -> bool {
        let n = self.pat.len();
        if n == 0 || i + n > t.len() {
            return false;
        }
        for (k, pc) in self.pat.iter().enumerate() {
            let c = t[i + k].c;
            match *pc {
                PatCh::Any => {}
                PatCh::Lit(l) => {
                    let same = if self.match_case { c == l } else { c == l || fold(c) == fold(l) };
                    if !same {
                        return false;
                    }
                }
            }
        }
        if self.whole_word {
            if i > 0 && t[i - 1].c.is_alphanumeric() {
                return false;
            }
            if i + n < t.len() && t[i + n].c.is_alphanumeric() {
                return false;
            }
        }
        true
    }
}

fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

impl WordDoc {
    // ---- undo ----

    /// Remember paragraphs `a..b` before they are changed.
    pub(crate) fn begin(&mut self, a: usize, b: usize) {
        let b = b.min(self.paras.len());
        let a = a.min(b);
        self.open = Some(OpenEdit { start: a, old: self.paras[a..b].to_vec(), total_before: self.paras.len(), cur: self.cur, anchor: self.anchor });
    }

    /// Finish the change started with `begin` and make it undoable.
    pub(crate) fn commit(&mut self) {
        if let Some(o) = self.open.take() {
            let new_len = (o.old.len() + self.paras.len()).saturating_sub(o.total_before);
            let end = (o.start + new_len).min(self.paras.len());
            for p in &mut self.paras[o.start.min(end)..end] {
                p.lay = None;
            }
            self.undo.push(UndoRec { start: o.start, old: o.old, new_len, cur: o.cur, anchor: o.anchor });
            if self.undo.len() > UNDO_LIMIT {
                let extra = self.undo.len() - UNDO_LIMIT;
                self.undo.drain(..extra);
            }
            self.redo.clear();
        }
        if self.paras.is_empty() {
            self.paras.push(Para::new(ParaFmt::default()));
        }
        self.dirty = true;
        self.stale = true;
        self.follow = true;
        self.ext = false;
        self.ext_level = 0;
    }

    fn swap_rec(&mut self, r: UndoRec) -> UndoRec {
        let start = r.start.min(self.paras.len());
        let end = (start + r.new_len).min(self.paras.len());
        let old_len = r.old.len();
        let removed: Vec<Para> = self.paras.splice(start..end, r.old).collect();
        let back = UndoRec { start, old: removed, new_len: old_len, cur: self.cur, anchor: self.anchor };
        if self.paras.is_empty() {
            self.paras.push(Para::new(ParaFmt::default()));
        }
        self.cur = clamp_pos(&self.paras, r.cur);
        self.anchor = r.anchor.map(|a| clamp_pos(&self.paras, a));
        self.ins_style = None;
        self.want_x = None;
        self.pending = None;
        self.ext = false;
        self.dirty = true;
        self.stale = true;
        self.follow = true;
        back
    }

    pub(crate) fn undo_once(&mut self) -> bool {
        self.typing_run = None;
        match self.undo.pop() {
            Some(r) => {
                let back = self.swap_rec(r);
                self.redo.push(back);
                true
            }
            None => false,
        }
    }

    pub(crate) fn redo_once(&mut self) -> bool {
        self.typing_run = None;
        match self.redo.pop() {
            Some(r) => {
                let back = self.swap_rec(r);
                self.undo.push(back);
                true
            }
            None => false,
        }
    }

    // ---- typing and deleting ----

    /// Type one character. `run` is the paragraph of an unbroken run of typing, if any,
    /// so a whole word is undone in one step.
    pub(crate) fn type_char(&mut self, c: char, run: Option<usize>) {
        if (c as u32) < 32 && c != TAB {
            return;
        }
        if self.ext {
            // in extend mode a character extends the selection up to its next occurrence
            let cur = clamp_pos(&self.paras, self.cur);
            let t = &self.paras[cur.p].text;
            if let Some(k) = t.iter().skip(cur.o).position(|x| x.c == c || fold(x.c) == fold(c)) {
                self.move_to(Pos::new(cur.p, cur.o + k + 1), true);
            }
            return;
        }
        let st = self.cur_style();
        let mut fresh = true;
        if let Some((a, b)) = self.sel() {
            if self.typing_replaces {
                self.begin(a.p, b.p + 1);
                model::delete(&mut self.paras, a, b);
                self.cur = a;
                fresh = false;
            }
            self.anchor = None;
        }
        let cur = clamp_pos(&self.paras, self.cur);
        if fresh {
            let cont = run == Some(cur.p) && c != ' ' && !self.undo.is_empty() && self.redo.is_empty();
            if !cont {
                self.begin(cur.p, cur.p + 1);
            }
        }
        let para = &mut self.paras[cur.p];
        let over = self.overtype && cur.o < para.len() && !matches!(para.text[cur.o].c, LINE_BREAK | PAGE_BREAK | NOTE_MARK);
        if over {
            para.text[cur.o] = Ch { c, st };
            para.lay = None;
        } else {
            para.insert(cur.o, &[Ch { c, st }]);
        }
        self.cur = Pos::new(cur.p, cur.o + 1);
        self.commit();
        self.ins_style = Some(st);
        self.want_x = None;
        self.typing_run = Some(cur.p);
    }

    /// Insert one special character (line break, page break, print code ...) at the cursor.
    pub(crate) fn insert_char_special(&mut self, c: char) {
        let st = self.cur_style();
        self.insert_text_chars(&[Ch { c, st }]);
        self.ins_style = Some(st);
    }

    /// Insert characters at the cursor, replacing the selection if there is one.
    pub(crate) fn insert_text_chars(&mut self, chars: &[Ch]) {
        let mut p = Para::new(ParaFmt::default());
        p.text = chars.iter().copied().filter(|c| c.c != NOTE_MARK).collect();
        let replace = self.typing_replaces;
        self.insert_fragment(vec![p], replace);
    }

    /// Insert a fragment at the cursor as one undoable step. With `replace_sel`
    /// the selection (if any) is deleted first.
    pub(crate) fn insert_fragment(&mut self, frag: Vec<Para>, replace_sel: bool) {
        let sel = if replace_sel { self.sel() } else { None };
        match sel {
            Some((a, b)) => {
                self.begin(a.p, b.p + 1);
                model::delete(&mut self.paras, a, b);
                self.cur = a;
            }
            None => {
                let c = clamp_pos(&self.paras, self.cur);
                self.cur = c;
                self.begin(c.p, c.p + 1);
            }
        }
        self.anchor = None;
        let end = model::insert(&mut self.paras, self.cur, frag);
        self.cur = end;
        self.commit();
        self.want_x = None;
        self.ins_style = None;
    }

    /// Enter: start a new paragraph that inherits the format.
    pub(crate) fn new_paragraph(&mut self) {
        let st = self.cur_style();
        if let Some((a, b)) = self.sel() {
            if self.typing_replaces {
                self.begin(a.p, b.p + 1);
                model::delete(&mut self.paras, a, b);
                self.cur = a;
            }
        }
        self.anchor = None;
        let c = clamp_pos(&self.paras, self.cur);
        if self.open.is_none() {
            self.begin(c.p, c.p + 1);
        }
        let tail = self.paras[c.p].split_off(c.o);
        self.paras.insert(c.p + 1, tail);
        self.cur = Pos::new(c.p + 1, 0);
        self.commit();
        self.want_x = None;
        self.ins_style = Some(st);
    }

    /// Delete a range as one undoable step and leave the cursor at its start.
    pub(crate) fn delete_range(&mut self, a: Pos, b: Pos) {
        let a = clamp_pos(&self.paras, a);
        let b = clamp_pos(&self.paras, b);
        if b <= a {
            return;
        }
        self.begin(a.p, b.p + 1);
        model::delete(&mut self.paras, a, b);
        self.cur = a;
        self.anchor = None;
        self.commit();
        self.want_x = None;
        self.ins_style = None;
    }

    pub(crate) fn backspace(&mut self) {
        if let Some((a, b)) = self.sel() {
            self.delete_range(a, b);
            return;
        }
        self.anchor = None;
        let c = clamp_pos(&self.paras, self.cur);
        let a = self.prev_pos(c);
        if a != c {
            self.delete_range(a, c);
        }
    }

    pub(crate) fn delete_key(&mut self) {
        if let Some((a, b)) = self.sel() {
            self.delete_range(a, b);
            return;
        }
        self.anchor = None;
        let c = clamp_pos(&self.paras, self.cur);
        let b = self.next_pos(c);
        if b != c {
            self.delete_range(c, b);
        }
    }

    // ---- formats ----

    /// Change the style of every selected character. Returns false without a selection.
    pub(crate) fn apply_char(&mut self, f: impl Fn(u8) -> u8) -> bool {
        let (a, b) = match self.sel() {
            Some(s) => s,
            None => return false,
        };
        self.begin(a.p, b.p + 1);
        for p in a.p..=b.p.min(self.paras.len() - 1) {
            let len = self.paras[p].len();
            let from = if p == a.p { a.o.min(len) } else { 0 };
            let to = if p == b.p { b.o.min(len) } else { len };
            for ch in &mut self.paras[p].text[from..to.max(from)] {
                ch.st = f(ch.st);
            }
        }
        self.commit();
        true
    }

    /// Bold / underline / italic: on unless the whole selection already has it.
    pub(crate) fn toggle_style(&mut self, bit: u8) {
        if let Some((a, b)) = self.sel() {
            let mut all = true;
            'outer: for (p, para) in self.paras.iter().enumerate().take(b.p + 1).skip(a.p) {
                let len = para.len();
                let from = if p == a.p { a.o.min(len) } else { 0 };
                let to = if p == b.p { b.o.min(len) } else { len };
                for ch in &para.text[from..to.max(from)] {
                    if ch.st & bit == 0 {
                        all = false;
                        break 'outer;
                    }
                }
            }
            if all {
                self.apply_char(|s| s & !bit);
            } else {
                self.apply_char(|s| s | bit);
            }
        } else {
            let s = self.cur_style();
            self.ins_style = Some(s ^ bit);
        }
    }

    pub(crate) fn set_plain(&mut self) {
        if !self.apply_char(|_| 0) {
            self.ins_style = Some(0);
        }
    }

    /// Set an exact style on the selection, or for the text typed next.
    pub(crate) fn set_style(&mut self, st: u8) {
        if !self.apply_char(|_| st) {
            self.ins_style = Some(st);
        }
    }

    /// The paragraphs a paragraph format command applies to.
    pub(crate) fn para_range(&self) -> (usize, usize) {
        match self.sel() {
            Some((a, b)) => {
                let last = if b.o == 0 && b.p > a.p { b.p - 1 } else { b.p };
                (a.p, last.min(self.paras.len() - 1))
            }
            None => {
                let p = self.cur.p.min(self.paras.len() - 1);
                (p, p)
            }
        }
    }

    pub(crate) fn apply_para(&mut self, f: impl Fn(&mut ParaFmt)) {
        let (a, b) = self.para_range();
        self.begin(a, b + 1);
        for p in &mut self.paras[a..=b] {
            f(&mut p.fmt);
            p.lay = None;
        }
        self.commit();
    }

    // ---- clipboard ----

    pub(crate) fn copy_to_clipboard(&mut self, ctx: &mut Ctx) {
        if let Some((a, b)) = self.sel() {
            let frag = model::slice(&self.paras, a, b);
            let text = text_of(&frag);
            *ctx.clipboard = text.clone();
            self.rich_clip = Some((text, frag));
        }
    }

    pub(crate) fn paste_clipboard(&mut self, ctx: &mut Ctx) {
        if ctx.clipboard.is_empty() {
            return;
        }
        let frag = match &self.rich_clip {
            // our own copy: keep the character styles and paragraph formats
            Some((text, frag)) if *text == *ctx.clipboard => frag.clone(),
            _ => {
                let st = self.cur_style();
                let fmt = self.paras[self.cur.p.min(self.paras.len() - 1)].fmt.clone();
                paras_from_text(ctx.clipboard, st, &fmt)
            }
        };
        self.insert_fragment(frag, true);
    }

    // ---- move / copy ----

    pub(crate) fn start_pending(&mut self, ui: &mut Ui, kind: PendKind) {
        match self.sel() {
            Some((a, b)) => {
                self.pending = Some(Pending { kind, a, b });
                self.anchor = None;
                self.ext = false;
                self.ext_level = 0;
            }
            None => ui.beep(),
        }
    }

    pub(crate) fn finish_pending(&mut self, ui: &mut Ui) {
        let pend = match self.pending.take() {
            Some(p) => p,
            None => return,
        };
        match pend.kind {
            PendKind::Move => {
                if !self.move_text(pend.a, pend.b, self.cur) {
                    ui.beep();
                }
            }
            PendKind::Copy => self.copy_text(pend.a, pend.b, self.cur),
            PendKind::CopySpecial => {
                if let Some(para_fmt) = self.copy_special_dialog(ui) {
                    self.copy_format(pend.a, para_fmt);
                }
            }
        }
        self.follow = true;
    }

    /// Move the text `a..b` to `dest`. Fails if the destination lies inside the text.
    pub(crate) fn move_text(&mut self, a: Pos, b: Pos, dest: Pos) -> bool {
        let a = clamp_pos(&self.paras, a);
        let b = clamp_pos(&self.paras, b);
        let dest = clamp_pos(&self.paras, dest);
        if b <= a || (dest > a && dest < b) {
            return false;
        }
        self.anchor = None;
        if dest == a || dest == b {
            return true;
        }
        let frag = model::slice(&self.paras, a, b);
        let lo = a.p.min(dest.p);
        let hi = b.p.max(dest.p);
        self.begin(lo, hi + 1);
        model::delete(&mut self.paras, a, b);
        let dest = adjust_after_delete(dest, a, b);
        let end = model::insert(&mut self.paras, dest, frag);
        self.cur = end;
        self.commit();
        self.anchor = Some(dest);
        true
    }

    /// Copy the text `a..b` to `dest`.
    pub(crate) fn copy_text(&mut self, a: Pos, b: Pos, dest: Pos) {
        let frag = model::slice(&self.paras, a, b);
        if frag.is_empty() {
            return;
        }
        let dest = clamp_pos(&self.paras, dest);
        self.anchor = None;
        self.cur = dest;
        self.begin(dest.p, dest.p + 1);
        let end = model::insert(&mut self.paras, dest, frag);
        self.cur = end;
        self.commit();
        self.anchor = Some(dest);
    }

    /// Copy Special: give the destination the character style (or the paragraph
    /// format) found at `src`.
    pub(crate) fn copy_format(&mut self, src: Pos, para_fmt: bool) {
        let src = clamp_pos(&self.paras, src);
        if para_fmt {
            let fmt = self.paras[src.p].fmt.clone();
            self.apply_para(move |f| *f = fmt.clone());
        } else {
            let st = self.paras[src.p].text.get(src.o).map(|c| c.st).unwrap_or(0);
            self.set_style(st);
        }
    }

    // ---- search and replace ----

    /// First match at or after `from` (in document order, without wrapping).
    pub(crate) fn find_forward(&self, from: Pos, spec: &SearchSpec) -> Option<(Pos, Pos)> {
        let n = spec.pat.len();
        if n == 0 {
            return None;
        }
        let from = clamp_pos(&self.paras, from);
        for (p, para) in self.paras.iter().enumerate().skip(from.p) {
            let t = &para.text;
            if t.len() < n {
                continue;
            }
            let start = if p == from.p { from.o } else { 0 };
            for i in start..=t.len() - n {
                if spec.matches_at(t, i) {
                    return Some((Pos::new(p, i), Pos::new(p, i + n)));
                }
            }
        }
        None
    }

    /// Search forward from `from`, wrapping around the end of the document once.
    pub(crate) fn find_wrap(&self, from: Pos, spec: &SearchSpec) -> Option<(Pos, Pos)> {
        self.find_forward(from, spec).or_else(|| self.find_forward(Pos::new(0, 0), spec))
    }

    /// Find the next match after the cursor and select it.
    pub(crate) fn search_next(&mut self, spec: &SearchSpec) -> bool {
        let from = self.sel().map(|s| s.1).unwrap_or(self.cur);
        match self.find_wrap(from, spec) {
            Some((a, b)) => {
                self.ext = false;
                self.select_range(a, b);
                true
            }
            None => false,
        }
    }

    /// Replace the text `a..b` (inside one paragraph) with `with`; returns the end of the new text.
    pub(crate) fn replace_range(&mut self, a: Pos, b: Pos, with: &str) -> Pos {
        self.begin(a.p, a.p + 1);
        let end = self.replace_raw(a, b, with);
        self.cur = end;
        self.anchor = None;
        self.commit();
        end
    }

    fn replace_raw(&mut self, a: Pos, b: Pos, with: &str) -> Pos {
        let para = &mut self.paras[a.p];
        let st = para.text.get(a.o).map(|c| c.st).unwrap_or(0);
        para.remove(a.o, b.o);
        let chars: Vec<Ch> = with.chars().filter(|&c| (c as u32) >= 32 && c != NOTE_MARK).map(|c| Ch { c, st }).collect();
        para.insert(a.o, &chars);
        Pos::new(a.p, a.o + chars.len())
    }

    /// Replace every match in the document; one undo step. Returns the number replaced.
    pub(crate) fn replace_all(&mut self, spec: &SearchSpec, with: &str) -> usize {
        let mut found: Vec<(Pos, Pos)> = Vec::new();
        let mut from = Pos::new(0, 0);
        while let Some((a, b)) = self.find_forward(from, spec) {
            found.push((a, b));
            from = b;
        }
        if found.is_empty() {
            return 0;
        }
        let lo = found[0].0.p;
        let hi = found[found.len() - 1].0.p;
        self.begin(lo, hi + 1);
        for &(a, b) in found.iter().rev() {
            self.replace_raw(a, b, with);
        }
        self.anchor = None;
        self.cur = clamp_pos(&self.paras, self.cur);
        self.commit();
        found.len()
    }
}
