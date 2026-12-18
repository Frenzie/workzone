//! Spelling check against the system word list, with a personal word list.

use crate::model::*;
use crate::WordDoc;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use tui::{alert, Dialog, DlgEvent, Ui, CANCEL};

pub const DICT_PATH: &str = "/usr/share/dict/words";

pub(crate) struct Dict {
    words: HashSet<String>,
}

fn personal_path() -> Option<PathBuf> {
    let base = match std::env::var("XDG_CONFIG_HOME") {
        Ok(x) if !x.is_empty() => PathBuf::from(x),
        _ => PathBuf::from(std::env::var("HOME").ok().filter(|h| !h.is_empty())?).join(".config"),
    };
    Some(base.join("workshop").join("personal.dic"))
}

fn add_personal(word: &str) {
    use std::io::Write;
    if let Some(path) = personal_path() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let _ = writeln!(f, "{}", word);
        }
    }
}

impl Dict {
    pub fn load(path: &Path) -> Option<Dict> {
        let bytes = std::fs::read(path).ok()?;
        let text = String::from_utf8_lossy(&bytes);
        let mut words: HashSet<String> = text.lines().map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty()).collect();
        if words.is_empty() {
            return None;
        }
        if let Some(pp) = personal_path() {
            if let Ok(s) = std::fs::read_to_string(pp) {
                words.extend(s.lines().map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty()));
            }
        }
        Some(Dict { words })
    }

    pub fn knows(&self, word: &str) -> bool {
        let w = word.to_lowercase();
        if w.chars().count() < 2 || self.words.contains(&w) {
            return true;
        }
        match w.strip_suffix("'s") {
            Some(base) => self.words.contains(base),
            None => false,
        }
    }

    /// Known words one edit away from `word`.
    pub fn suggest(&self, word: &str) -> Vec<String> {
        let w: Vec<char> = word.to_lowercase().chars().collect();
        let alphabet: Vec<char> = ('a'..='z').chain(std::iter::once('\'')).collect();
        let mut out: Vec<String> = Vec::new();
        let mut consider = |cand: Vec<char>| {
            let s: String = cand.into_iter().collect();
            if self.words.contains(&s) && !out.contains(&s) {
                out.push(s);
            }
        };
        for i in 0..w.len() {
            // transposition
            if i + 1 < w.len() {
                let mut c = w.clone();
                c.swap(i, i + 1);
                consider(c);
            }
        }
        for i in 0..w.len() {
            // replacement
            for &a in &alphabet {
                if a != w[i] {
                    let mut c = w.clone();
                    c[i] = a;
                    consider(c);
                }
            }
        }
        for i in 0..=w.len() {
            // insertion
            for &a in &alphabet {
                let mut c = w.clone();
                c.insert(i, a);
                consider(c);
            }
        }
        for i in 0..w.len() {
            // deletion
            let mut c = w.clone();
            c.remove(i);
            if c.len() >= 2 {
                consider(c);
            }
        }
        out.truncate(12);
        // keep the capital of the original word
        if word.chars().next().map(|c| c.is_uppercase()).unwrap_or(false) {
            for s in &mut out {
                let mut cs = s.chars();
                if let Some(f) = cs.next() {
                    *s = f.to_uppercase().collect::<String>() + cs.as_str();
                }
            }
        }
        out
    }
}

/// The next word at or after `from`: (start, end, text). Tokens with digits are skipped.
pub(crate) fn next_word(t: &[Ch], from: usize) -> Option<(usize, usize, String)> {
    let mut i = from;
    loop {
        while i < t.len() && !t[i].c.is_alphanumeric() {
            i += 1;
        }
        if i >= t.len() {
            return None;
        }
        let a = i;
        let mut digit = false;
        while i < t.len() && (t[i].c.is_alphanumeric() || (t[i].c == '\'' && i + 1 < t.len() && t[i + 1].c.is_alphabetic())) {
            digit |= t[i].c.is_numeric();
            i += 1;
        }
        if !digit {
            return Some((a, i, t[a..i].iter().map(|c| c.c).collect()));
        }
    }
}

impl WordDoc {
    pub(crate) fn check_spelling(&mut self, ui: &mut Ui, dict_path: &Path) {
        let mut dict = match Dict::load(dict_path) {
            Some(d) => d,
            None => {
                alert(ui, "No spelling dictionary is installed.");
                return;
            }
        };
        let mut ignore: HashSet<String> = HashSet::new();
        let mut p = 0usize;
        let mut o = 0usize;
        let mut cancelled = false;
        while p < self.paras.len() {
            let (a, b, word) = match next_word(&self.paras[p].text, o) {
                Some(x) => x,
                None => {
                    p += 1;
                    o = 0;
                    continue;
                }
            };
            o = b;
            if dict.knows(&word) || ignore.contains(&word.to_lowercase()) {
                continue;
            }
            self.select_range(Pos::new(p, a), Pos::new(p, b));
            self.update();
            self.show_near_top(Pos::new(p, a));
            self.redraw(ui);
            let mut d = Dialog::new("Check Spelling", 60, 16);
            d.label(2, 1, &format!("Not in dictionary: {}", word));
            let t = d.text(2, 3, "Replace ~with:", 34, &word);
            let l = d.list(2, 5, 40, 7, "Su~ggestions:", dict.suggest(&word), 0);
            d.button_row(&[("~Replace", 10), ("~Skip", 11), ("~Add", 12), ("Cancel", CANCEL)]);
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
            match res {
                Some(10) => {
                    let mut new = d.text_value(t);
                    if d.focus == l {
                        if let Some(s) = d.selected_item(l) {
                            new = s;
                        }
                    }
                    if !new.is_empty() && new != word {
                        let end = self.replace_range(Pos::new(p, a), Pos::new(p, b), &new);
                        self.update();
                        o = end.o;
                    } else {
                        ignore.insert(word.to_lowercase());
                    }
                }
                Some(11) => {
                    ignore.insert(word.to_lowercase());
                }
                Some(12) => {
                    add_personal(&word);
                    dict.words.insert(word.to_lowercase());
                }
                _ => {
                    cancelled = true;
                    break;
                }
            }
        }
        self.anchor = None;
        self.follow = true;
        if !cancelled {
            alert(ui, "Spelling check finished.");
        }
    }
}
