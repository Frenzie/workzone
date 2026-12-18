//! Menu bar and pull-down menus.

use crate::screen::{hot_char, hot_len, Rect};
use crate::term::{Event, Key, MouseKind, Ui};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct MenuItem {
    /// Label with `~` before the hot letter; empty for a separator.
    pub label: String,
    pub cmd: u32,
    pub enabled: bool,
    pub checked: bool,
    pub sep: bool,
    /// One-line description shown on the message line while highlighted.
    pub hint: String,
}

impl MenuItem {
    pub fn new(label: &str, cmd: u32, hint: &str) -> MenuItem {
        MenuItem { label: label.to_string(), cmd, enabled: true, checked: false, sep: false, hint: hint.to_string() }
    }
    pub fn sep() -> MenuItem {
        MenuItem { label: String::new(), cmd: 0, enabled: false, checked: false, sep: true, hint: String::new() }
    }
    pub fn enabled(mut self, on: bool) -> MenuItem {
        self.enabled = on;
        self
    }
    pub fn checked(mut self, on: bool) -> MenuItem {
        self.checked = on;
        self
    }
}

#[derive(Clone, Debug)]
pub struct Menu {
    pub title: String,
    pub items: Vec<MenuItem>,
}

impl Menu {
    pub fn new(title: &str, items: Vec<MenuItem>) -> Menu {
        Menu { title: title.to_string(), items }
    }
}

/// X position of each menu title on the bar (titles start at column 3, two spaces apart).
pub fn title_positions(menus: &[Menu]) -> Vec<i32> {
    let mut x = 3;
    let mut v = Vec::new();
    for m in menus {
        v.push(x);
        x += hot_len(&m.title) + 2;
    }
    v
}

/// Which menu title is at column `x` of the bar.
pub fn menu_at(menus: &[Menu], x: i32) -> Option<usize> {
    let pos = title_positions(menus);
    for (i, m) in menus.iter().enumerate() {
        if x >= pos[i] - 1 && x <= pos[i] + hot_len(&m.title) {
            return Some(i);
        }
    }
    None
}

/// Draw the menu bar on row 0. `active` highlights one title; `show_hot` shows the hot letters.
pub fn draw_bar(ui: &mut Ui, menus: &[Menu], active: Option<usize>, show_hot: bool) {
    let t = ui.theme.clone();
    let w = ui.screen.w;
    ui.screen.fill(Rect::new(0, 0, w, 1), ' ', t.menubar);
    let pos = title_positions(menus);
    for (i, m) in menus.iter().enumerate() {
        if active == Some(i) {
            ui.screen.fill(Rect::new(pos[i] - 1, 0, hot_len(&m.title) + 2, 1), ' ', t.menubar_sel);
            ui.screen.print_hot(pos[i], 0, &m.title, t.menubar_sel, t.menubar_sel);
        } else {
            ui.screen.print_hot(pos[i], 0, &m.title, t.menubar, if show_hot { t.menubar_hot } else { t.menubar });
        }
    }
}

fn first_enabled(m: &Menu) -> usize {
    m.items.iter().position(|i| !i.sep && i.enabled).unwrap_or(0)
}

fn step(m: &Menu, from: usize, dir: i32) -> usize {
    let n = m.items.len() as i32;
    if n == 0 {
        return 0;
    }
    let mut i = from as i32;
    for _ in 0..n {
        i = (i + dir + n) % n;
        if !m.items[i as usize].sep {
            return i as usize;
        }
    }
    from
}

fn menu_rect(menus: &[Menu], mi: usize, screen_w: i32) -> Rect {
    let pos = title_positions(menus);
    let m = &menus[mi];
    let w = m.items.iter().map(|i| hot_len(&i.label)).max().unwrap_or(4) + 4;
    let mut x = pos[mi] - 2;
    if x + w > screen_w {
        x = screen_w - w;
    }
    if x < 0 {
        x = 0;
    }
    Rect::new(x, 1, w, m.items.len() as i32 + 2)
}

fn draw_menu(ui: &mut Ui, menus: &[Menu], mi: usize, sel: usize) {
    let t = ui.theme.clone();
    let r = menu_rect(menus, mi, ui.screen.w);
    ui.screen.fill(r, ' ', t.menu);
    ui.screen.frame(r, t.menu, false);
    for (i, it) in menus[mi].items.iter().enumerate() {
        let y = r.y + 1 + i as i32;
        if it.sep {
            ui.screen.put(r.x, y, '├', t.menu);
            ui.screen.hline(r.x + 1, y, r.w - 2, '─', t.menu);
            ui.screen.put(r.right() - 1, y, '┤', t.menu);
            continue;
        }
        let (st, hot) = if i == sel {
            (t.menu_sel, t.menu_sel_hot)
        } else if !it.enabled {
            (t.menu_disabled, t.menu_disabled)
        } else {
            (t.menu, t.menu_hot)
        };
        ui.screen.fill(Rect::new(r.x + 1, y, r.w - 2, 1), ' ', st);
        if it.checked {
            ui.screen.put(r.x + 1, y, '•', st);
        }
        ui.screen.print_hot(r.x + 2, y, &it.label, st, hot);
    }
    ui.screen.shadow(r);
}

/// Run the menu system modally. `start` is the menu to highlight; `open` pulls it down at once.
/// Returns the chosen command, or None if the user backed out.
pub fn run_menu(ui: &mut Ui, menus: &[Menu], start: usize, open: bool) -> Option<u32> {
    if menus.is_empty() {
        return None;
    }
    let mut mi = start.min(menus.len() - 1);
    let mut is_open = open;
    let mut sel = first_enabled(&menus[mi]);
    let full = ui.screen.area();
    let saved = ui.screen.save(full);
    let saved_cursor = ui.screen.cursor.take();
    let result;
    // Unlike the original, menus follow the pointer: moving over another title
    // switches to it and moving over an item highlights it, without a button held.
    ui.want_moves = true;
    loop {
        if ui.screen.w == full.w && ui.screen.h == full.h {
            ui.screen.restore(full, &saved);
        }
        draw_bar(ui, menus, Some(mi), !is_open);
        let t = ui.theme.clone();
        let (w, h) = (ui.screen.w, ui.screen.h);
        if is_open {
            draw_menu(ui, menus, mi, sel);
            let hint = menus[mi].items.get(sel).map(|i| i.hint.clone()).unwrap_or_default();
            ui.screen.fill(Rect::new(0, h - 1, w, 1), ' ', t.message);
            ui.screen.print_pad(0, h - 1, &hint, w, t.message);
        }
        match ui.read_event(Duration::from_millis(250)) {
            Event::Tick => {
                if ui.is_headless() {
                    continue;
                }
            }
            Event::Resize => {
                result = None;
                break;
            }
            Event::Key(k) => {
                // Alt+letter jumps to another menu at any time.
                if k.alt {
                    if let Key::Char(c) = k.key {
                        let c = c.to_ascii_lowercase();
                        if let Some(i) = menus.iter().position(|m| hot_char(&m.title) == Some(c)) {
                            mi = i;
                            is_open = true;
                            sel = first_enabled(&menus[mi]);
                        }
                    }
                    continue;
                }
                match k.key {
                    Key::Esc => {
                        if is_open {
                            is_open = false;
                        } else {
                            result = None;
                            break;
                        }
                    }
                    Key::F(10) => {
                        result = None;
                        break;
                    }
                    Key::Left => {
                        mi = (mi + menus.len() - 1) % menus.len();
                        sel = first_enabled(&menus[mi]);
                    }
                    Key::Right => {
                        mi = (mi + 1) % menus.len();
                        sel = first_enabled(&menus[mi]);
                    }
                    Key::Down => {
                        if is_open {
                            sel = step(&menus[mi], sel, 1);
                        } else {
                            is_open = true;
                            sel = first_enabled(&menus[mi]);
                        }
                    }
                    Key::Up => {
                        if is_open {
                            sel = step(&menus[mi], sel, -1);
                        } else {
                            is_open = true;
                            sel = step(&menus[mi], 0, -1);
                        }
                    }
                    Key::Home if is_open => sel = step(&menus[mi], menus[mi].items.len().saturating_sub(1), 1),
                    Key::End if is_open => sel = step(&menus[mi], 0, -1),
                    Key::Enter => {
                        if !is_open {
                            is_open = true;
                            sel = first_enabled(&menus[mi]);
                        } else if let Some(it) = menus[mi].items.get(sel) {
                            if it.enabled && !it.sep {
                                result = Some(it.cmd);
                                break;
                            } else {
                                ui.beep();
                            }
                        }
                    }
                    Key::Char(c) => {
                        let c = c.to_ascii_lowercase();
                        if is_open {
                            if let Some(i) = menus[mi].items.iter().position(|it| !it.sep && hot_char(&it.label) == Some(c)) {
                                sel = i;
                                if menus[mi].items[i].enabled {
                                    result = Some(menus[mi].items[i].cmd);
                                    break;
                                } else {
                                    ui.beep();
                                }
                            }
                        } else if let Some(i) = menus.iter().position(|m| hot_char(&m.title) == Some(c)) {
                            mi = i;
                            is_open = true;
                            sel = first_enabled(&menus[mi]);
                        }
                    }
                    _ => {}
                }
            }
            Event::Mouse(m) => {
                let r = menu_rect(menus, mi, w);
                match m.kind {
                    MouseKind::Move if !is_open => {}
                    MouseKind::Down | MouseKind::Drag | MouseKind::Move => {
                        if m.y == 0 {
                            if let Some(i) = menu_at(menus, m.x) {
                                if i != mi || !is_open {
                                    mi = i;
                                    is_open = true;
                                    sel = first_enabled(&menus[mi]);
                                } else if m.kind == MouseKind::Down {
                                    // a click on the title of the open menu puts it away
                                    is_open = false;
                                }
                            } else if m.kind == MouseKind::Down {
                                result = None;
                                break;
                            }
                        } else if is_open && r.inset(1).contains(m.x, m.y) {
                            let i = (m.y - r.y - 1) as usize;
                            if !menus[mi].items[i].sep {
                                sel = i;
                            }
                        } else if m.kind == MouseKind::Down {
                            result = None;
                            break;
                        }
                    }
                    MouseKind::Up => {
                        if is_open && r.inset(1).contains(m.x, m.y) {
                            let i = (m.y - r.y - 1) as usize;
                            let it = &menus[mi].items[i];
                            if !it.sep && it.enabled {
                                result = Some(it.cmd);
                                break;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    ui.want_moves = false;
    if ui.screen.w == full.w && ui.screen.h == full.h {
        ui.screen.restore(full, &saved);
    }
    ui.screen.cursor = saved_cursor;
    result
}
