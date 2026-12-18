//! Modal dialog boxes built from simple controls: labels, text boxes, list boxes,
//! option (radio) groups, check boxes and buttons.

use crate::screen::{hot_char, hot_len, Rect};
use crate::term::{Event, Key, KeyEvent, MouseKind, Ui};
use std::time::Duration;

pub const OK: u32 = 1;
pub const CANCEL: u32 = 0;

#[derive(Clone, Debug)]
pub enum Kind {
    Label { text: String },
    Text { label: String, value: Vec<char>, cursor: usize, scroll: usize, width: i32, fresh: bool },
    List { label: String, items: Vec<String>, sel: usize, top: usize, w: i32, h: i32 },
    Radio { label: String, options: Vec<String>, sel: usize },
    Check { label: String, on: bool },
    Button { label: String, code: u32, default: bool },
}

#[derive(Clone, Debug)]
pub struct Control {
    pub x: i32,
    pub y: i32,
    pub kind: Kind,
}

pub enum DlgEvent {
    /// A control's value changed (list selection, radio, check, text).
    Changed(usize),
    /// Enter or double-click on a list item.
    Activate(usize),
    /// A button was pressed (its code).
    Button(u32),
}

pub enum DlgAction {
    Continue,
    Close(Option<u32>),
}

pub struct Dialog {
    pub title: String,
    pub w: i32,
    pub h: i32,
    pub ctls: Vec<Control>,
    pub focus: usize,
}

impl Dialog {
    /// `w` and `h` are the outer size including the frame. Control coordinates are
    /// relative to the inside of the frame.
    pub fn new(title: &str, w: i32, h: i32) -> Dialog {
        Dialog { title: title.to_string(), w, h, ctls: Vec::new(), focus: usize::MAX }
    }

    fn add(&mut self, x: i32, y: i32, kind: Kind) -> usize {
        self.ctls.push(Control { x, y, kind });
        self.ctls.len() - 1
    }
    pub fn label(&mut self, x: i32, y: i32, text: &str) -> usize {
        self.add(x, y, Kind::Label { text: text.to_string() })
    }
    /// A text box: `label` then the field `[....]` of `width` characters.
    pub fn text(&mut self, x: i32, y: i32, label: &str, width: i32, initial: &str) -> usize {
        let value: Vec<char> = initial.chars().collect();
        let cursor = value.len();
        self.add(x, y, Kind::Text { label: label.to_string(), value, cursor, scroll: 0, width, fresh: true })
    }
    /// A list box with its label on the line above; `w`/`h` include the border.
    pub fn list(&mut self, x: i32, y: i32, w: i32, h: i32, label: &str, items: Vec<String>, sel: usize) -> usize {
        self.add(x, y, Kind::List { label: label.to_string(), items, sel, top: 0, w, h })
    }
    /// A vertical group of options; `label` (may be empty) is drawn on the first line.
    pub fn radio(&mut self, x: i32, y: i32, label: &str, options: &[&str], sel: usize) -> usize {
        self.add(x, y, Kind::Radio { label: label.to_string(), options: options.iter().map(|s| s.to_string()).collect(), sel })
    }
    pub fn check(&mut self, x: i32, y: i32, label: &str, on: bool) -> usize {
        self.add(x, y, Kind::Check { label: label.to_string(), on })
    }
    pub fn button(&mut self, x: i32, y: i32, label: &str, code: u32, default: bool) -> usize {
        self.add(x, y, Kind::Button { label: label.to_string(), code, default })
    }
    /// Standard `< OK >` and `<Cancel>` on the bottom line, right-aligned.
    pub fn ok_cancel(&mut self) {
        let y = self.h - 3;
        let x = self.w - 2 - 20;
        self.button(x, y, "  OK  ", OK, true);
        self.button(x + 10, y, "Cancel", CANCEL, false);
    }
    /// A row of buttons on the bottom line, spread evenly. The first is the default.
    pub fn button_row(&mut self, labels: &[(&str, u32)]) {
        let y = self.h - 3;
        let total: i32 = labels.iter().map(|(l, _)| hot_len(l) + 2).sum::<i32>() + 2 * (labels.len() as i32 - 1);
        let mut x = ((self.w - 2 - total) / 2).max(0);
        for (i, (l, c)) in labels.iter().enumerate() {
            self.button(x, y, l, *c, i == 0);
            x += hot_len(l) + 4;
        }
    }

    pub fn text_value(&self, id: usize) -> String {
        match &self.ctls[id].kind {
            Kind::Text { value, .. } => value.iter().collect::<String>().trim().to_string(),
            _ => String::new(),
        }
    }
    pub fn set_text(&mut self, id: usize, s: &str) {
        if let Kind::Text { value, cursor, scroll, fresh, .. } = &mut self.ctls[id].kind {
            *value = s.chars().collect();
            *cursor = value.len();
            *scroll = 0;
            *fresh = true;
        }
    }
    pub fn selected(&self, id: usize) -> usize {
        match &self.ctls[id].kind {
            Kind::List { sel, .. } | Kind::Radio { sel, .. } => *sel,
            _ => 0,
        }
    }
    pub fn selected_item(&self, id: usize) -> Option<String> {
        match &self.ctls[id].kind {
            Kind::List { sel, items, .. } => items.get(*sel).cloned(),
            Kind::Radio { sel, options, .. } => options.get(*sel).cloned(),
            _ => None,
        }
    }
    pub fn set_selected(&mut self, id: usize, s: usize) {
        match &mut self.ctls[id].kind {
            Kind::List { sel, items, .. } => *sel = s.min(items.len().saturating_sub(1)),
            Kind::Radio { sel, options, .. } => *sel = s.min(options.len().saturating_sub(1)),
            _ => {}
        }
    }
    pub fn set_items(&mut self, id: usize, new_items: Vec<String>) {
        if let Kind::List { items, sel, top, .. } = &mut self.ctls[id].kind {
            *items = new_items;
            *sel = 0;
            *top = 0;
        }
    }
    pub fn checked(&self, id: usize) -> bool {
        matches!(&self.ctls[id].kind, Kind::Check { on: true, .. })
    }
    pub fn set_label(&mut self, id: usize, s: &str) {
        if let Kind::Label { text } = &mut self.ctls[id].kind {
            *text = s.to_string();
        }
    }
    pub fn set_focus(&mut self, id: usize) {
        self.focus = id;
        if let Kind::Text { fresh, .. } = &mut self.ctls[id].kind {
            *fresh = true;
        }
    }

    fn focusable(&self, i: usize) -> bool {
        !matches!(self.ctls[i].kind, Kind::Label { .. })
    }

    fn move_focus(&mut self, dir: i32) {
        let n = self.ctls.len() as i32;
        if n == 0 {
            return;
        }
        let mut i = if self.focus == usize::MAX { if dir > 0 { -1 } else { 0 } } else { self.focus as i32 };
        for _ in 0..n {
            i = (i + dir + n) % n;
            if self.focusable(i as usize) {
                self.set_focus(i as usize);
                return;
            }
        }
    }

    fn rect(&self, ui: &Ui) -> Rect {
        let x = ((ui.screen.w - self.w) / 2).max(0);
        let y = ((ui.screen.h - self.h) / 2).max(0);
        Rect::new(x, y, self.w, self.h)
    }

    fn draw(&mut self, ui: &mut Ui) {
        let t = ui.theme.clone();
        let r = self.rect(ui);
        ui.screen.fill(r, ' ', t.dialog);
        ui.screen.frame(r, t.dialog, false);
        // a rule above the button row, as the original draws it
        let has_buttons = self.ctls.iter().any(|c| matches!(c.kind, Kind::Button { .. }) && c.y == self.h - 3);
        if has_buttons && self.h >= 5 {
            let y = r.y + self.h - 3;
            ui.screen.put(r.x, y, '├', t.dialog);
            ui.screen.hline(r.x + 1, y, r.w - 2, '─', t.dialog);
            ui.screen.put(r.right() - 1, y, '┤', t.dialog);
        }
        ui.screen.shadow(r);
        ui.screen.cursor = None;
        let (ox, oy) = (r.x + 1, r.y + 1);
        let focus = self.focus;
        let focus_is_button = match self.ctls.get(focus) {
            Some(c) if matches!(c.kind, Kind::Button { .. }) => Some(focus),
            _ => None,
        };
        for (i, c) in self.ctls.iter_mut().enumerate() {
            let (x, y) = (ox + c.x, oy + c.y);
            let focused = i == focus;
            match &mut c.kind {
                Kind::Label { text } => {
                    ui.screen.print(x, y, text, t.dialog);
                }
                Kind::Text { label, value, cursor, scroll, width, fresh } => {
                    let fx = ui.screen.print_hot(x, y, label, t.dialog, t.dialog_hot) + if label.is_empty() { 0 } else { 1 };
                    let wd = *width as usize;
                    if *cursor < *scroll {
                        *scroll = *cursor;
                    }
                    if *cursor >= *scroll + wd {
                        *scroll = *cursor + 1 - wd;
                    }
                    ui.screen.put(fx, y, '[', t.dialog);
                    let st = if focused && *fresh && !value.is_empty() { t.field_focus } else { t.field };
                    for k in 0..wd {
                        let ch = value.get(*scroll + k).copied();
                        match ch {
                            Some(ch) => ui.screen.put(fx + 1 + k as i32, y, ch, st),
                            None => ui.screen.put(fx + 1 + k as i32, y, '·', t.field),
                        }
                    }
                    ui.screen.put(fx + 1 + wd as i32, y, ']', t.dialog);
                    if focused {
                        ui.screen.cursor = Some((fx + 1 + (*cursor - *scroll) as i32, y));
                    }
                }
                Kind::List { label, items, sel, top, w, h } => {
                    let mut by = y;
                    if !label.is_empty() {
                        ui.screen.print_hot(x, y, label, t.dialog, t.dialog_hot);
                        by += 1;
                    }
                    let bh = *h - if label.is_empty() { 0 } else { 1 };
                    let br = Rect::new(x, by, *w, bh);
                    ui.screen.frame(br, t.dialog, false);
                    let rows = (bh - 2).max(0) as usize;
                    if *sel < *top {
                        *top = *sel;
                    }
                    if rows > 0 && *sel >= *top + rows {
                        *top = *sel + 1 - rows;
                    }
                    for k in 0..rows {
                        let idx = *top + k;
                        let ry = by + 1 + k as i32;
                        let st = if idx == *sel && idx < items.len() {
                            if focused { t.list_sel_focus } else { t.list_sel }
                        } else {
                            t.dialog
                        };
                        let s = items.get(idx).map(|s| s.as_str()).unwrap_or("");
                        ui.screen.print_pad(x + 1, ry, &format!(" {}", s), *w - 2, st);
                    }
                    if items.len() > rows && rows >= 2 {
                        // scroll indicator on the right border
                        ui.screen.put(x + *w - 1, by + 1, '↑', t.dialog);
                        ui.screen.put(x + *w - 1, by + bh - 2, '↓', t.dialog);
                        let track = rows.saturating_sub(2);
                        if track > 0 {
                            let p = (*sel * (track - 1).max(1)) / items.len().saturating_sub(1).max(1);
                            for k in 0..track {
                                ui.screen.put(x + *w - 1, by + 2 + k as i32, if k == p.min(track - 1) { '█' } else { '░' }, t.dialog);
                            }
                        }
                    }
                    if focused {
                        ui.screen.cursor = Some((x + 1, by + 1 + (*sel - *top) as i32));
                    }
                }
                Kind::Radio { label, options, sel } => {
                    let mut oy2 = y;
                    if !label.is_empty() {
                        ui.screen.print_hot(x, y, label, t.dialog, t.dialog_hot);
                        oy2 += 1;
                    }
                    for (k, o) in options.iter().enumerate() {
                        let ry = oy2 + k as i32;
                        ui.screen.print(x, ry, if k == *sel { "(•) " } else { "( ) " }, t.dialog);
                        ui.screen.print_hot(x + 4, ry, o, t.dialog, t.dialog_hot);
                        if focused && k == *sel {
                            ui.screen.cursor = Some((x + 1, ry));
                        }
                    }
                }
                Kind::Check { label, on } => {
                    ui.screen.print(x, y, if *on { "[X] " } else { "[ ] " }, t.dialog);
                    ui.screen.print_hot(x + 4, y, label, t.dialog, t.dialog_hot);
                    if focused {
                        ui.screen.cursor = Some((x + 1, y));
                    }
                }
                Kind::Button { label, default, .. } => {
                    let other_button_focused = matches!(focus_is_button, Some(f) if f != i);
                    let st = t.button;
                    let br = if focused || (*default && !other_button_focused) { t.button_focus } else { t.button };
                    ui.screen.put(x, y, '<', br);
                    let ex = ui.screen.print_hot(x + 1, y, label, st, t.dialog_hot);
                    ui.screen.put(ex, y, '>', br);
                    if focused {
                        ui.screen.cursor = Some((x + 1, y));
                    }
                }
            }
        }
    }

    /// Where a control sits on screen, for mouse hit-testing: (rect, sub-index).
    fn hit(&self, ui: &Ui, mx: i32, my: i32) -> Option<(usize, usize)> {
        let r = self.rect(ui);
        let (ox, oy) = (r.x + 1, r.y + 1);
        for (i, c) in self.ctls.iter().enumerate() {
            let (x, y) = (ox + c.x, oy + c.y);
            match &c.kind {
                Kind::Label { .. } => {}
                Kind::Text { label, width, .. } => {
                    let fx = x + hot_len(label) + if label.is_empty() { 0 } else { 1 };
                    if my == y && mx >= x && mx <= fx + *width + 1 {
                        return Some((i, (mx - fx - 1).max(0) as usize));
                    }
                }
                Kind::List { label, w, h, top, items, .. } => {
                    let by = if label.is_empty() { y } else { y + 1 };
                    let bh = *h - if label.is_empty() { 0 } else { 1 };
                    if mx >= x && mx < x + *w && my > by && my < by + bh - 1 {
                        let idx = *top + (my - by - 1) as usize;
                        return Some((i, idx.min(items.len().saturating_sub(1))));
                    }
                }
                Kind::Radio { label, options, .. } => {
                    let oy2 = if label.is_empty() { y } else { y + 1 };
                    for (k, o) in options.iter().enumerate() {
                        if my == oy2 + k as i32 && mx >= x && mx < x + 4 + hot_len(o) {
                            return Some((i, k));
                        }
                    }
                }
                Kind::Check { label, .. } => {
                    if my == y && mx >= x && mx < x + 4 + hot_len(label) {
                        return Some((i, 0));
                    }
                }
                Kind::Button { label, .. } => {
                    if my == y && mx >= x && mx < x + hot_len(label) + 2 {
                        return Some((i, 0));
                    }
                }
            }
        }
        None
    }

    fn default_button(&self) -> Option<u32> {
        if let Some(c) = self.ctls.get(self.focus) {
            if let Kind::Button { code, .. } = c.kind {
                return Some(code);
            }
        }
        self.ctls.iter().find_map(|c| match c.kind {
            Kind::Button { code, default: true, .. } => Some(code),
            _ => None,
        })
    }

    /// Handle a hot letter: returns an event to dispatch, if any.
    fn hot(&mut self, ch: char) -> Option<DlgEvent> {
        let ch = ch.to_ascii_lowercase();
        for i in 0..self.ctls.len() {
            let mut ev = None;
            let mut hitit = false;
            match &mut self.ctls[i].kind {
                Kind::Text { label, .. } | Kind::List { label, .. } => {
                    if hot_char(label) == Some(ch) {
                        hitit = true;
                    }
                }
                Kind::Radio { label, options, sel } => {
                    if hot_char(label) == Some(ch) {
                        hitit = true;
                    } else if let Some(k) = options.iter().position(|o| hot_char(o) == Some(ch)) {
                        *sel = k;
                        hitit = true;
                        ev = Some(DlgEvent::Changed(i));
                    }
                }
                Kind::Check { label, on } => {
                    if hot_char(label) == Some(ch) {
                        *on = !*on;
                        hitit = true;
                        ev = Some(DlgEvent::Changed(i));
                    }
                }
                Kind::Button { label, code, .. } => {
                    if hot_char(label) == Some(ch) {
                        hitit = true;
                        ev = Some(DlgEvent::Button(*code));
                    }
                }
                Kind::Label { .. } => {}
            }
            if hitit {
                self.set_focus(i);
                return ev.or(Some(DlgEvent::Changed(usize::MAX)));
            }
        }
        None
    }

    fn key(&mut self, k: KeyEvent) -> Option<DlgEvent> {
        if k.alt {
            if let Key::Char(c) = k.key {
                return self.hot(c);
            }
            return None;
        }
        match k.key {
            Key::Tab => {
                self.move_focus(if k.shift { -1 } else { 1 });
                return None;
            }
            Key::BackTab => {
                self.move_focus(-1);
                return None;
            }
            Key::Esc => return Some(DlgEvent::Button(CANCEL)),
            Key::Enter => {
                if let Some(c) = self.ctls.get(self.focus) {
                    if matches!(c.kind, Kind::List { .. }) {
                        return Some(DlgEvent::Activate(self.focus));
                    }
                }
                return self.default_button().map(DlgEvent::Button);
            }
            _ => {}
        }
        let f = self.focus;
        if f >= self.ctls.len() {
            if let Key::Char(c) = k.key {
                return self.hot(c);
            }
            return None;
        }
        let mut hot_fallback: Option<char> = None;
        let mut ev = None;
        match &mut self.ctls[f].kind {
            Kind::Text { value, cursor, fresh, .. } => {
                match k.key {
                    Key::Char(c) if !k.ctrl => {
                        if *fresh {
                            value.clear();
                            *cursor = 0;
                        }
                        value.insert(*cursor, c);
                        *cursor += 1;
                        ev = Some(DlgEvent::Changed(f));
                    }
                    Key::Backspace => {
                        if *fresh {
                            value.clear();
                            *cursor = 0;
                        } else if *cursor > 0 {
                            *cursor -= 1;
                            value.remove(*cursor);
                        }
                        ev = Some(DlgEvent::Changed(f));
                    }
                    Key::Delete => {
                        if *fresh {
                            value.clear();
                            *cursor = 0;
                        } else if *cursor < value.len() {
                            value.remove(*cursor);
                        }
                        ev = Some(DlgEvent::Changed(f));
                    }
                    Key::Left => *cursor = cursor.saturating_sub(1),
                    Key::Right => *cursor = (*cursor + 1).min(value.len()),
                    Key::Home => *cursor = 0,
                    Key::End => *cursor = value.len(),
                    Key::Up => {
                        self.move_focus(-1);
                        return None;
                    }
                    Key::Down => {
                        self.move_focus(1);
                        return None;
                    }
                    _ => {}
                }
                *fresh = false;
            }
            Kind::List { items, sel, h, label, .. } => {
                let rows = (*h - 2 - if label.is_empty() { 0 } else { 1 }).max(1) as usize;
                let old = *sel;
                let last = items.len().saturating_sub(1);
                match k.key {
                    Key::Up => *sel = sel.saturating_sub(1),
                    Key::Down => *sel = (*sel + 1).min(last),
                    Key::PgUp => *sel = sel.saturating_sub(rows),
                    Key::PgDn => *sel = (*sel + rows).min(last),
                    Key::Home => *sel = 0,
                    Key::End => *sel = last,
                    Key::Char(c) => {
                        let lc = c.to_ascii_lowercase();
                        let n = items.len();
                        let mut found = false;
                        for step in 1..=n {
                            let idx = (*sel + step) % n.max(1);
                            if items[idx].trim_start_matches('[').chars().next().map(|x| x.to_ascii_lowercase()) == Some(lc) {
                                *sel = idx;
                                found = true;
                                break;
                            }
                        }
                        if !found {
                            hot_fallback = Some(c);
                        }
                    }
                    _ => {}
                }
                if *sel != old {
                    ev = Some(DlgEvent::Changed(f));
                }
            }
            Kind::Radio { options, sel, .. } => {
                let old = *sel;
                match k.key {
                    Key::Up | Key::Left => *sel = sel.saturating_sub(1),
                    Key::Down | Key::Right => *sel = (*sel + 1).min(options.len().saturating_sub(1)),
                    Key::Char(c) => hot_fallback = Some(c),
                    _ => {}
                }
                if *sel != old {
                    ev = Some(DlgEvent::Changed(f));
                }
            }
            Kind::Check { on, .. } => match k.key {
                Key::Char(' ') => {
                    *on = !*on;
                    ev = Some(DlgEvent::Changed(f));
                }
                Key::Char(c) => hot_fallback = Some(c),
                Key::Up | Key::Left => {
                    self.move_focus(-1);
                    return None;
                }
                Key::Down | Key::Right => {
                    self.move_focus(1);
                    return None;
                }
                _ => {}
            },
            Kind::Button { code, .. } => match k.key {
                Key::Char(' ') => ev = Some(DlgEvent::Button(*code)),
                Key::Char(c) => hot_fallback = Some(c),
                Key::Left | Key::Up => {
                    self.move_focus(-1);
                    return None;
                }
                Key::Right | Key::Down => {
                    self.move_focus(1);
                    return None;
                }
                _ => {}
            },
            Kind::Label { .. } => {}
        }
        if let Some(c) = hot_fallback {
            return self.hot(c);
        }
        ev
    }

    /// Run until a button closes the dialog. Returns the button code, or None for Cancel/Esc.
    pub fn run(&mut self, ui: &mut Ui) -> Option<u32> {
        self.run_with(ui, &mut |_d, _ev| None)
    }

    /// Like `run`, but `handler` sees every event first. It returns Some(action) to
    /// override the default behaviour (buttons close; activating a list presses the default button).
    pub fn run_with(&mut self, ui: &mut Ui, handler: &mut dyn FnMut(&mut Dialog, &DlgEvent) -> Option<DlgAction>) -> Option<u32> {
        if self.focus == usize::MAX {
            self.move_focus(1);
        }
        let full = ui.screen.area();
        let saved = ui.screen.save(full);
        let saved_cursor = ui.screen.cursor;
        let result;
        'outer: loop {
            if ui.screen.w == full.w && ui.screen.h == full.h {
                ui.screen.restore(full, &saved);
            }
            self.draw(ui);
            let ev = match ui.read_event(Duration::from_millis(250)) {
                Event::Tick | Event::Resize => continue,
                Event::Key(k) => self.key(k),
                Event::Mouse(m) => {
                    let mut out = None;
                    match m.kind {
                        MouseKind::Down => {
                            if let Some((i, sub)) = self.hit(ui, m.x, m.y) {
                                self.set_focus(i);
                                match &mut self.ctls[i].kind {
                                    Kind::Text { cursor, scroll, value, fresh, .. } => {
                                        *cursor = (*scroll + sub).min(value.len());
                                        *fresh = false;
                                    }
                                    Kind::List { sel, .. } => {
                                        *sel = sub;
                                        out = Some(if m.double { DlgEvent::Activate(i) } else { DlgEvent::Changed(i) });
                                    }
                                    Kind::Radio { sel, .. } => {
                                        *sel = sub;
                                        out = Some(DlgEvent::Changed(i));
                                    }
                                    Kind::Check { on, .. } => {
                                        *on = !*on;
                                        out = Some(DlgEvent::Changed(i));
                                    }
                                    Kind::Button { code, .. } => out = Some(DlgEvent::Button(*code)),
                                    Kind::Label { .. } => {}
                                }
                            }
                        }
                        MouseKind::ScrollUp | MouseKind::ScrollDown => {
                            let f = self.focus;
                            if let Some(c) = self.ctls.get_mut(f) {
                                if let Kind::List { sel, items, .. } = &mut c.kind {
                                    if m.kind == MouseKind::ScrollUp {
                                        *sel = sel.saturating_sub(1);
                                    } else {
                                        *sel = (*sel + 1).min(items.len().saturating_sub(1));
                                    }
                                    out = Some(DlgEvent::Changed(f));
                                }
                            }
                        }
                        _ => {}
                    }
                    out
                }
            };
            if let Some(ev) = ev {
                if let DlgEvent::Changed(usize::MAX) = ev {
                    continue;
                }
                let action = handler(self, &ev).unwrap_or(match ev {
                    DlgEvent::Button(CANCEL) => DlgAction::Close(None),
                    DlgEvent::Button(c) => DlgAction::Close(Some(c)),
                    DlgEvent::Activate(_) => match self.default_button() {
                        Some(CANCEL) | None => DlgAction::Continue,
                        Some(c) => DlgAction::Close(Some(c)),
                    },
                    DlgEvent::Changed(_) => DlgAction::Continue,
                });
                if let DlgAction::Close(r) = action {
                    result = r;
                    break 'outer;
                }
            }
        }
        if ui.screen.w == full.w && ui.screen.h == full.h {
            ui.screen.restore(full, &saved);
        }
        ui.screen.cursor = saved_cursor;
        result
    }
}

/// Break text into lines no longer than `width`.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split_whitespace() {
            if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        lines.push(line);
    }
    lines
}

/// A message box with the given buttons (label, code). Returns the code, or None on Esc.
pub fn message_box(ui: &mut Ui, title: &str, text: &str, buttons: &[(&str, u32)]) -> Option<u32> {
    let maxw = (ui.screen.w - 12).clamp(20, 56) as usize;
    let lines = wrap(text, maxw);
    let tw = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as i32;
    let bw: i32 = buttons.iter().map(|(l, _)| hot_len(l) + 4).sum();
    let w = tw.max(bw).max(title.chars().count() as i32 + 4) + 6;
    let h = lines.len() as i32 + 6;
    let mut d = Dialog::new(title, w, h);
    for (i, l) in lines.iter().enumerate() {
        d.label(2, 1 + i as i32, l);
    }
    d.button_row(buttons);
    d.run(ui)
}

/// Show a plain message with an OK button.
pub fn alert(ui: &mut Ui, text: &str) {
    message_box(ui, "", text, &[("  OK  ", OK)]);
}

/// Ask a yes/no/cancel question. Returns Some(true) for Yes, Some(false) for No, None for Cancel.
pub fn ask_yes_no(ui: &mut Ui, text: &str) -> Option<bool> {
    match message_box(ui, "", text, &[(" ~Yes ", 1), (" ~No ", 2), ("Cancel", CANCEL)]) {
        Some(1) => Some(true),
        Some(2) => Some(false),
        _ => None,
    }
}

/// Ask an OK/Cancel question.
pub fn confirm(ui: &mut Ui, text: &str) -> bool {
    message_box(ui, "", text, &[("  OK  ", OK), ("Cancel", CANCEL)]) == Some(OK)
}

/// Ask for one line of text.
pub fn prompt(ui: &mut Ui, title: &str, label: &str, initial: &str, width: i32) -> Option<String> {
    let w = (hot_len(label) + width + 9).max(30);
    let mut d = Dialog::new(title, w, 7);
    let t = d.text(2, 1, label, width, initial);
    d.ok_cancel();
    d.run(ui).map(|_| d.text_value(t))
}
