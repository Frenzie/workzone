//! File dialogs (open, save as) and simple file management.

use std::path::{Path, PathBuf};
use tui::{alert, confirm, prompt, Dialog, DlgAction, DlgEvent, Ui, CANCEL, OK};

fn wildcard_match(pat: &str, name: &str) -> bool {
    fn go(p: &[char], n: &[char]) -> bool {
        match p.first() {
            None => n.is_empty(),
            Some('*') => (0..=n.len()).any(|i| go(&p[1..], &n[i..])),
            Some('?') => !n.is_empty() && go(&p[1..], &n[1..]),
            Some(c) => !n.is_empty() && n[0].to_ascii_lowercase() == c.to_ascii_lowercase() && go(&p[1..], &n[1..]),
        }
    }
    let p: Vec<char> = pat.chars().collect();
    let n: Vec<char> = name.chars().collect();
    // "*.*" traditionally means everything, with or without a dot
    if pat == "*.*" {
        return true;
    }
    go(&p, &n)
}

fn list_dir(dir: &Path, pattern: &str) -> (Vec<String>, Vec<String>) {
    let mut files = Vec::new();
    let mut dirs = vec!["..".to_string()];
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false) || e.path().is_dir();
            if is_dir {
                dirs.push(name);
            } else if wildcard_match(pattern, &name) {
                files.push(name);
            }
        }
    }
    files.sort_by_key(|s| s.to_lowercase());
    dirs[1..].sort_by_key(|s| s.to_lowercase());
    (files, dirs)
}

fn short_dir(dir: &Path, max: usize) -> String {
    let s = dir.display().to_string();
    let n = s.chars().count();
    if n <= max {
        s
    } else {
        format!("...{}", s.chars().skip(n - max + 3).collect::<String>())
    }
}

fn has_wild(s: &str) -> bool {
    s.contains('*') || s.contains('?')
}

/// The Open Existing File dialog. `dir` is updated as the user changes directory.
pub fn open_dialog(ui: &mut Ui, dir: &mut PathBuf, title: &str, pattern0: &str) -> Option<PathBuf> {
    let mut pattern = pattern0.to_string();
    let mut d = Dialog::new(title, 64, 20);
    let name = d.text(2, 1, "File to ~open:", 30, &pattern);
    let dir_label = d.label(2, 3, "");
    let (files, dirs) = list_dir(dir, &pattern);
    let flist = d.list(2, 5, 34, 11, "~Files:", files, 0);
    let dlist = d.list(38, 5, 22, 11, "~Directories:", dirs, 0);
    d.set_label(dir_label, &format!("Files in: {}", short_dir(dir, 48)));
    d.ok_cancel();
    let mut result: Option<PathBuf> = None;
    let cur_dir = std::cell::RefCell::new(dir.clone());
    let res_cell = std::cell::RefCell::new(None::<PathBuf>);
    let pat_cell = std::cell::RefCell::new(pattern.clone());
    let refresh = |d: &mut Dialog| {
        let dirp = cur_dir.borrow().clone();
        let (f, ds) = list_dir(&dirp, &pat_cell.borrow());
        d.set_items(flist, f);
        d.set_items(dlist, ds);
        d.set_label(dir_label, &format!("Files in: {}", short_dir(&dirp, 48)));
    };
    let out = d.run_with(ui, &mut |d, ev| match ev {
        DlgEvent::Changed(id) if *id == flist => {
            if let Some(s) = d.selected_item(flist) {
                d.set_text(name, &s);
            }
            Some(DlgAction::Continue)
        }
        DlgEvent::Activate(id) if *id == dlist => {
            if let Some(s) = d.selected_item(dlist) {
                let mut p = cur_dir.borrow().clone();
                if s == ".." {
                    p.pop();
                } else {
                    p.push(s);
                }
                *cur_dir.borrow_mut() = p;
                refresh(d);
            }
            Some(DlgAction::Continue)
        }
        DlgEvent::Activate(id) if *id == flist => {
            if let Some(s) = d.selected_item(flist) {
                *res_cell.borrow_mut() = Some(cur_dir.borrow().join(s));
                return Some(DlgAction::Close(Some(OK)));
            }
            Some(DlgAction::Continue)
        }
        DlgEvent::Button(OK) => {
            if d.focus == dlist {
                if let Some(s) = d.selected_item(dlist) {
                    let mut p = cur_dir.borrow().clone();
                    if s == ".." {
                        p.pop();
                    } else {
                        p.push(s);
                    }
                    *cur_dir.borrow_mut() = p;
                    refresh(d);
                }
                return Some(DlgAction::Continue);
            }
            let typed = d.text_value(name);
            if typed.is_empty() {
                return Some(DlgAction::Continue);
            }
            if has_wild(&typed) {
                *pat_cell.borrow_mut() = typed;
                refresh(d);
                return Some(DlgAction::Continue);
            }
            let p = if typed.starts_with('/') {
                PathBuf::from(&typed)
            } else if let Some(rest) = typed.strip_prefix("~/") {
                std::env::var("HOME").map(PathBuf::from).unwrap_or_default().join(rest)
            } else {
                cur_dir.borrow().join(&typed)
            };
            if p.is_dir() {
                *cur_dir.borrow_mut() = p.canonicalize().unwrap_or(p);
                d.set_text(name, &pat_cell.borrow());
                refresh(d);
                return Some(DlgAction::Continue);
            }
            *res_cell.borrow_mut() = Some(p);
            Some(DlgAction::Close(Some(OK)))
        }
        _ => None,
    });
    pattern = pat_cell.borrow().clone();
    let _ = pattern;
    *dir = cur_dir.borrow().clone();
    if out == Some(OK) {
        result = res_cell.borrow().clone();
    }
    let _ = CANCEL;
    result
}

/// The Save As dialog. `formats` lists the available formats (first = native); returns the
/// chosen path and format index.
pub fn save_dialog(ui: &mut Ui, dir: &mut PathBuf, current: &str, formats: &[&str]) -> Option<(PathBuf, usize)> {
    let mut d = Dialog::new("Save As", 60, 18);
    let name = d.text(2, 1, "Save file ~as:", 30, current);
    let dir_label = d.label(2, 3, &format!("Directory of: {}", short_dir(dir, 40)));
    let (_, dirs) = list_dir(dir, "*");
    let dlist = d.list(2, 5, 26, 9, "~Directories:", dirs, 0);
    let fmt = d.radio(32, 5, "Format:", formats, 0);
    d.ok_cancel();
    let cur_dir = std::cell::RefCell::new(dir.clone());
    let res: std::cell::RefCell<Option<(PathBuf, usize)>> = std::cell::RefCell::new(None);
    let change_dir = |d: &mut Dialog| {
        if let Some(s) = d.selected_item(dlist) {
            let mut p = cur_dir.borrow().clone();
            if s == ".." {
                p.pop();
            } else {
                p.push(s);
            }
            let (_, ds) = list_dir(&p, "*");
            d.set_items(dlist, ds);
            d.set_label(dir_label, &format!("Directory of: {}", short_dir(&p, 40)));
            *cur_dir.borrow_mut() = p;
        }
    };
    let out = d.run_with(ui, &mut |d, ev| match ev {
        DlgEvent::Activate(id) if *id == dlist => {
            change_dir(d);
            Some(DlgAction::Continue)
        }
        DlgEvent::Button(OK) => {
            if d.focus == dlist {
                change_dir(d);
                return Some(DlgAction::Continue);
            }
            let typed = d.text_value(name);
            if typed.is_empty() || has_wild(&typed) {
                return Some(DlgAction::Continue);
            }
            let p = if typed.starts_with('/') {
                PathBuf::from(&typed)
            } else if let Some(rest) = typed.strip_prefix("~/") {
                std::env::var("HOME").map(PathBuf::from).unwrap_or_default().join(rest)
            } else {
                cur_dir.borrow().join(&typed)
            };
            *res.borrow_mut() = Some((p, d.selected(fmt)));
            Some(DlgAction::Close(Some(OK)))
        }
        _ => None,
    });
    *dir = cur_dir.borrow().clone();
    if out != Some(OK) {
        return None;
    }
    let r = res.borrow().clone();
    if let Some((p, _)) = &r {
        if p.exists() && !confirm(ui, &format!("Replace existing file {}?", p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default())) {
            return None;
        }
    }
    r
}

/// File Management: copy, delete, rename files; create and remove directories.
pub fn file_management(ui: &mut Ui, dir: &mut PathBuf) {
    loop {
        let mut d = Dialog::new("File Management", 40, 13);
        let ops = d.list(2, 0, 34, 8, "", vec!["Copy File".into(), "Delete File".into(), "Rename File".into(), "Create Directory".into(), "Remove Directory".into()], 0);
        d.ok_cancel();
        if d.run(ui).is_none() {
            return;
        }
        match d.selected(ops) {
            0 => {
                if let Some(src) = open_dialog(ui, dir, "Copy File", "*.*") {
                    if let Some(to) = prompt(ui, "Copy File", "Copy ~to:", "", 30) {
                        if !to.is_empty() {
                            let dest = if to.starts_with('/') { PathBuf::from(&to) } else { dir.join(&to) };
                            let dest = if dest.is_dir() { dest.join(src.file_name().unwrap_or_default()) } else { dest };
                            match std::fs::copy(&src, &dest) {
                                Ok(_) => alert(ui, "File copied."),
                                Err(e) => alert(ui, &format!("Cannot copy file: {}", e)),
                            }
                        }
                    }
                }
            }
            1 => {
                if let Some(p) = open_dialog(ui, dir, "Delete File", "*.*") {
                    let n = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    if confirm(ui, &format!("OK to delete {}?", n)) {
                        if let Err(e) = std::fs::remove_file(&p) {
                            alert(ui, &format!("Cannot delete file: {}", e));
                        }
                    }
                }
            }
            2 => {
                if let Some(p) = open_dialog(ui, dir, "Rename File", "*.*") {
                    if let Some(to) = prompt(ui, "Rename File", "New fi~le name:", "", 30) {
                        if !to.is_empty() {
                            let dest = p.parent().map(|d| d.join(&to)).unwrap_or_else(|| PathBuf::from(&to));
                            if dest.exists() {
                                alert(ui, "File already exists.");
                            } else if let Err(e) = std::fs::rename(&p, &dest) {
                                alert(ui, &format!("Cannot rename file: {}", e));
                            }
                        }
                    }
                }
            }
            3 => {
                if let Some(n) = prompt(ui, "Create Directory", "Create ~directory:", "", 30) {
                    if !n.is_empty() {
                        if let Err(e) = std::fs::create_dir(dir.join(&n)) {
                            alert(ui, &format!("Cannot create directory: {}", e));
                        }
                    }
                }
            }
            _ => {
                if let Some(n) = prompt(ui, "Remove Directory", "Remove ~directory:", "", 30) {
                    if !n.is_empty() {
                        if let Err(e) = std::fs::remove_dir(dir.join(&n)) {
                            alert(ui, &format!("Cannot remove directory (it must be empty): {}", e));
                        }
                    }
                }
            }
        }
    }
}
