//! Form view (data entry and form design in one) and Query view, which is
//! the same form showing criteria instead of a record.

use crate::cx::*;
use crate::model::*;
use crate::{DataDoc, Moving, Target, View};
use tui::{Key, KeyEvent, MouseEvent, MouseKind, Rect, Ui};

impl DataDoc {
    fn form_cursor_to_item(&mut self, item: usize) {
        if let Some((r, c, _, _)) = self.db.entry_area(item) {
            self.frow = r.min(FORM_ROWS - 1);
            self.fcol = c.min(FORM_COLS - 1);
        } else if let Some(it) = self.db.form.get(item) {
            self.frow = it.row();
            self.fcol = it.col();
        }
    }

    /// Put the cursor on the first field of the form (top-left if there is none).
    pub(crate) fn form_home(&mut self) {
        match self.db.field_items().first() {
            Some(&i) => self.form_cursor_to_item(i),
            None => {
                self.frow = 0;
                self.fcol = 0;
            }
        }
    }

    pub(crate) fn form_goto_field(&mut self, field: usize) {
        if let Some(i) = self.db.item_of_field(field) {
            self.form_cursor_to_item(i);
        }
    }

    /// The field whose form item is under the cursor.
    pub(crate) fn form_field_under(&self) -> Option<usize> {
        let i = self.db.item_at(self.frow, self.fcol)?;
        self.db.form.get(i)?.field().filter(|f| *f < self.db.fields.len())
    }

    // ---------- records ----------

    pub(crate) fn next_record(&mut self) {
        let n = self.db.records.len();
        if self.cur_rec >= n {
            return;
        }
        self.cur_rec = (self.cur_rec + 1..n).find(|&r| !self.db.records[r].hidden).unwrap_or(n).min(MAX_RECORDS - 1);
    }

    pub(crate) fn prev_record(&mut self) {
        let n = self.db.records.len();
        if let Some(r) = (0..self.cur_rec.min(n)).rev().find(|&r| !self.db.records[r].hidden) {
            self.cur_rec = r;
        }
    }

    pub(crate) fn first_record(&mut self) {
        let n = self.db.records.len();
        self.cur_rec = (0..n).find(|&r| !self.db.records[r].hidden).unwrap_or(n).min(MAX_RECORDS - 1);
    }

    pub(crate) fn new_record(&mut self) {
        self.cur_rec = self.db.records.len().min(MAX_RECORDS - 1);
    }

    // ---------- keys ----------

    fn form_tab(&mut self, forward: bool) {
        let items = self.db.field_items();
        if items.is_empty() {
            return;
        }
        let pos = |d: &DataDoc, i: usize| d.db.entry_area(i).map(|(r, c, _, _)| (r, c)).unwrap_or((0, 0));
        let here = (self.frow, self.fcol);
        // standing inside a field counts as standing on its start
        let here = match self.db.item_at(self.frow, self.fcol) {
            Some(i) if self.db.form[i].field().is_some() => pos(self, i),
            _ => here,
        };
        if forward {
            match items.iter().find(|&&i| pos(self, i) > here) {
                Some(&i) => self.form_cursor_to_item(i),
                None => {
                    if self.view == View::Form && self.cur_rec < self.db.records.len() {
                        self.next_record();
                    }
                    self.form_cursor_to_item(items[0]);
                }
            }
        } else {
            match items.iter().rev().find(|&&i| pos(self, i) < here) {
                Some(&i) => self.form_cursor_to_item(i),
                None => {
                    if self.view == View::Form {
                        self.prev_record();
                    }
                    self.form_cursor_to_item(items[items.len() - 1]);
                }
            }
        }
    }

    /// Start typing at the cursor: an entry (or criterion) when it is on a
    /// field, otherwise new form text.
    pub(crate) fn form_begin(&mut self, ui: &mut Ui, first: Option<char>, f2: bool) {
        let query = self.view == View::Query;
        let under = self.db.item_at(self.frow, self.fcol);
        let item = under.and_then(|i| self.db.form.get(i).cloned().map(|it| (i, it)));
        match item {
            Some((_, FormItem::Field { field, .. })) => {
                if field >= self.db.fields.len() {
                    return;
                }
                if !query && self.db.protect_data && self.db.fields[field].locked {
                    tui::alert(ui, "Cannot change a locked field while the data is protected.");
                    return;
                }
                let init = if f2 { self.field_entry_text(self.cur_rec, field) } else { String::new() };
                let target = if query { Target::Criteria(field) } else { Target::FormField(field) };
                self.begin_edit(target, &init, f2);
            }
            Some((i, FormItem::Label { row, col, text, .. })) => {
                if query || !self.design_ok(ui) {
                    return;
                }
                let init = if !f2 {
                    String::new()
                } else if text.ends_with(':') || text.starts_with('"') {
                    format!("\"{}", text)
                } else {
                    text
                };
                self.begin_edit(Target::FormText { row, col, replace: Some(i) }, &init, f2);
            }
            None => {
                if query || f2 || !self.design_ok(ui) {
                    return;
                }
                self.begin_edit(Target::FormText { row: self.frow, col: self.fcol, replace: None }, "", false);
            }
        }
        if let (Some(c), Some(ed)) = (first, self.editor.as_mut()) {
            ed.buf.push(c);
            ed.pos = ed.buf.len();
        }
    }

    /// Text typed on an empty part of the form: `Name:` makes a new field,
    /// anything else (or text starting with `"`) a label.
    pub(crate) fn commit_form_text(&mut self, ui: &mut Ui, row: usize, col: usize, replace: Option<usize>, text: &str) -> bool {
        let t = text.trim_end();
        let old_style = match replace.and_then(|i| self.db.form.get(i)) {
            Some(FormItem::Label { style, .. }) => *style,
            _ => Style::default(),
        };
        let remove = |d: &mut DataDoc| {
            if let Some(i) = replace {
                if matches!(d.db.form.get(i), Some(FormItem::Label { .. })) {
                    d.db.form.remove(i);
                    d.touch();
                }
            }
        };
        if t.trim().is_empty() {
            remove(self);
            return true;
        }
        let is_field = t.ends_with(':') && !t.starts_with('"') && t.trim().chars().count() > 1;
        if is_field {
            let name = match self.db.validate_name(t, None) {
                Ok(n) => n,
                Err(e) => {
                    tui::alert(ui, &e);
                    return false;
                }
            };
            if self.db.fields.len() >= MAX_FIELDS {
                tui::alert(ui, &format!("A database can have {} fields at most.", MAX_FIELDS));
                return false;
            }
            let lead = t.chars().take_while(|c| *c == ' ').count();
            let col = (col + lead).min(FORM_COLS - 1);
            let width = match tui::prompt(ui, "Field Size", "~Width:", "20", 4) {
                Some(s) => s.parse::<usize>().unwrap_or(20).clamp(1, MAX_WIDTH),
                None => return true,
            };
            remove(self);
            match self.db.add_field(&name) {
                Ok(f) => {
                    self.db.form.push(FormItem::Field { row, col, field: f, width, show_name: true });
                    // like the original, go on to the start of the next line,
                    // ready for the next field name
                    self.frow = (row + 1).min(FORM_ROWS - 1);
                    self.fcol = col;
                    self.touch();
                }
                Err(e) => {
                    tui::alert(ui, &e);
                    return false;
                }
            }
        } else {
            let body = t.strip_prefix('"').unwrap_or(t);
            let lead = body.chars().take_while(|c| *c == ' ').count();
            let label: String = body.trim_start().chars().take(FORM_COLS).collect();
            remove(self);
            if !label.is_empty() {
                self.db.form.push(FormItem::Label { row, col: (col + lead).min(FORM_COLS - 1), text: label, style: old_style });
                self.touch();
            }
        }
        true
    }

    pub(crate) fn form_key(&mut self, ui: &mut Ui, k: KeyEvent) -> bool {
        let query = self.view == View::Query;
        if let Some(mv) = &self.moving {
            let (item, orig) = (mv.item, mv.orig);
            let (r, c) = match self.db.form.get(item) {
                Some(it) => (it.row(), it.col()),
                None => {
                    self.moving = None;
                    return true;
                }
            };
            match k.key {
                Key::Up => self.db.form[item].set_pos(r.saturating_sub(1), c),
                Key::Down => self.db.form[item].set_pos(r + 1, c),
                Key::Left => self.db.form[item].set_pos(r, c.saturating_sub(1)),
                Key::Right => self.db.form[item].set_pos(r, c + 1),
                Key::Enter => {
                    self.moving = None;
                    self.touch();
                }
                Key::Esc => {
                    self.db.form[item].set_pos(orig.0, orig.1);
                    self.moving = None;
                }
                _ => return !matches!(k.key, Key::F(_)),
            }
            if let Some(it) = self.db.form.get(item) {
                self.frow = it.row();
                self.fcol = it.col();
            }
            return true;
        }
        let page = (self.inner.h.max(2) - 1) as usize;
        if k.ctrl {
            match k.key {
                Key::PgDn if !query => self.next_record(),
                Key::PgUp if !query => self.prev_record(),
                Key::Home if !query => self.first_record(),
                Key::End if !query => self.new_record(),
                Key::PgDn | Key::PgUp | Key::Home | Key::End => {}
                _ => return false,
            }
            return true;
        }
        match k.key {
            Key::Up => self.frow = self.frow.saturating_sub(1),
            Key::Down => self.frow = (self.frow + 1).min(FORM_ROWS - 1),
            Key::Left => self.fcol = self.fcol.saturating_sub(1),
            Key::Right => self.fcol = (self.fcol + 1).min(FORM_COLS - 1),
            Key::Home => self.fcol = 0,
            Key::End => {
                let end = (0..self.db.form.len())
                    .filter_map(|i| self.db.item_span(i))
                    .filter(|s| s.0 == self.frow)
                    .map(|s| s.1 + s.2)
                    .max()
                    .unwrap_or(0);
                self.fcol = end.min(FORM_COLS - 1);
            }
            Key::PgUp => self.frow = self.frow.saturating_sub(page),
            Key::PgDn => self.frow = (self.frow + page).min(FORM_ROWS - 1),
            Key::Tab if k.shift => self.form_tab(false),
            Key::Tab | Key::Enter => self.form_tab(true),
            Key::BackTab => self.form_tab(false),
            Key::Delete => self.form_clear(ui),
            Key::F(2) => self.form_begin(ui, None, true),
            Key::F(3) if !query => self.form_start_move(ui),
            Key::F(10) if query => {
                let back = self.prev_view;
                self.set_view(ui, back);
            }
            Key::Char(c) if !k.ctrl => self.form_begin(ui, Some(c), false),
            Key::Backspace => {}
            _ => return false,
        }
        true
    }

    /// Delete key / Edit > Clear: remove the label under the cursor, or empty the field's entry.
    pub(crate) fn form_clear(&mut self, ui: &mut Ui) {
        let under = match self.db.item_at(self.frow, self.fcol) {
            Some(i) => i,
            None => return,
        };
        match self.db.form[under].field() {
            Some(f) => {
                if self.view == View::Query {
                    if let Some(c) = self.db.criteria.get_mut(f) {
                        c.clear();
                        self.touch();
                    }
                } else {
                    self.enter_value(ui, self.cur_rec, f, "");
                }
            }
            None => {
                if self.view == View::Form && self.design_ok(ui) {
                    self.db.form.remove(under);
                    self.touch();
                }
            }
        }
    }

    // ---------- design commands ----------

    pub(crate) fn form_start_move(&mut self, ui: &mut Ui) {
        if self.view != View::Form {
            return;
        }
        match self.db.item_at(self.frow, self.fcol) {
            Some(i) => {
                if self.design_ok(ui) {
                    let it = &self.db.form[i];
                    self.moving = Some(Moving { item: i, orig: (it.row(), it.col()) });
                    self.frow = it.row();
                    self.fcol = it.col();
                }
            }
            None => tui::alert(ui, "Move the cursor to a field or label first."),
        }
    }

    pub(crate) fn form_delete_field(&mut self, ui: &mut Ui) {
        let f = match self.form_field_under() {
            Some(f) => f,
            None => {
                tui::alert(ui, "Move the cursor to a field first.");
                return;
            }
        };
        if !self.design_ok(ui) {
            return;
        }
        if tui::confirm(ui, &format!("OK to delete the field {} and all its data?", self.db.fields[f].name)) {
            self.db.delete_field(f);
            self.touch();
        }
    }

    pub(crate) fn form_insert_line(&mut self, ui: &mut Ui) {
        if !self.design_ok(ui) {
            return;
        }
        let at = self.frow;
        if self.db.form.iter().any(|it| it.row() >= FORM_ROWS - 1) {
            tui::alert(ui, "The form is full.");
            return;
        }
        for it in &mut self.db.form {
            if it.row() >= at {
                let (r, c) = (it.row(), it.col());
                it.set_pos(r + 1, c);
            }
        }
        for b in &mut self.db.form_breaks {
            if *b >= at {
                *b += 1;
            }
        }
        self.touch();
    }

    pub(crate) fn form_delete_line(&mut self, ui: &mut Ui) {
        if !self.design_ok(ui) {
            return;
        }
        let at = self.frow;
        if self.db.form.iter().any(|it| it.row() == at && it.field().is_some()) {
            tui::alert(ui, "Cannot delete a line that holds a field. Delete or move the field first.");
            return;
        }
        self.db.form.retain(|it| it.row() != at);
        for it in &mut self.db.form {
            if it.row() > at {
                let (r, c) = (it.row(), it.col());
                it.set_pos(r - 1, c);
            }
        }
        self.db.form_breaks.retain(|b| *b != at);
        for b in &mut self.db.form_breaks {
            if *b > at {
                *b -= 1;
            }
        }
        self.touch();
    }

    pub(crate) fn form_toggle_name(&mut self, ui: &mut Ui) {
        let i = match self.db.item_at(self.frow, self.fcol) {
            Some(i) if self.db.form[i].field().is_some() => i,
            _ => {
                tui::alert(ui, "Move the cursor to a field first.");
                return;
            }
        };
        if !self.design_ok(ui) {
            return;
        }
        // keep the entry area where it is while the name comes and goes
        let entry = self.db.entry_area(i).map(|e| e.1).unwrap_or(0);
        let name_len = self.form_field_under().map(|f| self.db.fields[f].name.chars().count() + 2).unwrap_or(0);
        if let FormItem::Field { col, show_name, .. } = &mut self.db.form[i] {
            *show_name = !*show_name;
            *col = if *show_name { entry.saturating_sub(name_len) } else { entry };
        }
        self.touch();
    }

    pub(crate) fn form_field_width(&mut self, ui: &mut Ui) {
        let i = match self.db.item_at(self.frow, self.fcol) {
            Some(i) if self.db.form[i].field().is_some() => i,
            _ => {
                tui::alert(ui, "Move the cursor to a field first.");
                return;
            }
        };
        if !self.design_ok(ui) {
            return;
        }
        let cur = match &self.db.form[i] {
            FormItem::Field { width, .. } => *width,
            _ => 20,
        };
        if let Some(s) = tui::prompt(ui, "Field Width", "~Width:", &cur.to_string(), 4) {
            match s.parse::<usize>() {
                Ok(w) if (1..=MAX_WIDTH).contains(&w) => {
                    if let FormItem::Field { width, .. } = &mut self.db.form[i] {
                        *width = w;
                    }
                    self.touch();
                }
                _ => tui::alert(ui, &format!("Width must be between 1 and {}.", MAX_WIDTH)),
            }
        }
    }

    // ---------- mouse ----------

    pub(crate) fn form_mouse(&mut self, ui: &mut Ui, m: MouseEvent, frame: Rect, inner: Rect) {
        let h = inner.h.max(1) as usize;
        let w = inner.w.max(1) as usize;
        let max_top = FORM_ROWS.saturating_sub(h);
        let max_left = FORM_COLS.saturating_sub(w);
        match m.kind {
            MouseKind::Down => {
                if inner.contains(m.x, m.y) {
                    self.finish_edit(ui);
                    if self.moving.is_some() {
                        return;
                    }
                    self.frow = (self.ftop + (m.y - inner.y) as usize).min(FORM_ROWS - 1);
                    self.fcol = (self.fleft + (m.x - inner.x) as usize).min(FORM_COLS - 1);
                    if m.double {
                        self.form_begin(ui, None, true);
                    }
                } else if m.x == frame.right() - 1 && m.y > frame.y && m.y < frame.bottom() - 1 {
                    let track = frame.h - 4;
                    if m.y == frame.y + 1 {
                        self.ftop = self.ftop.saturating_sub(1);
                    } else if m.y == frame.bottom() - 2 {
                        self.ftop = (self.ftop + 1).min(max_top);
                    } else if track > 0 {
                        self.ftop = ((m.y - frame.y - 2) as usize * max_top / track.max(1) as usize).min(max_top);
                    }
                } else if m.y == frame.bottom() - 1 && m.x > frame.x && m.x < frame.right() - 1 {
                    let track = frame.w - 4;
                    if m.x == frame.x + 1 {
                        self.fleft = self.fleft.saturating_sub(1);
                    } else if m.x == frame.right() - 2 {
                        self.fleft = (self.fleft + 1).min(max_left);
                    } else if track > 0 {
                        self.fleft = ((m.x - frame.x - 2) as usize * max_left / track.max(1) as usize).min(max_left);
                    }
                }
            }
            MouseKind::ScrollUp => self.ftop = self.ftop.saturating_sub(3),
            MouseKind::ScrollDown => self.ftop = (self.ftop + 3).min(max_top),
            _ => {}
        }
    }

    // ---------- drawing ----------

    pub(crate) fn draw_form(&mut self, ui: &mut Ui, frame: Rect, inner: Rect, active: bool) {
        let t = ui.theme.clone();
        let w = inner.w.max(1) as usize;
        let h = inner.h.max(1) as usize;
        if self.follow {
            if self.frow < self.ftop {
                self.ftop = self.frow;
            }
            if self.frow >= self.ftop + h {
                self.ftop = self.frow + 1 - h;
            }
            if self.fcol < self.fleft {
                self.fleft = self.fcol;
            }
            if self.fcol >= self.fleft + w {
                self.fleft = self.fcol + 1 - w;
            }
        }
        self.ftop = self.ftop.min(FORM_ROWS.saturating_sub(h));
        self.fleft = self.fleft.min(FORM_COLS.saturating_sub(w));
        let query = self.view == View::Query;
        let under = match &self.moving {
            Some(m) => Some(m.item),
            None => self.db.item_at(self.frow, self.fcol),
        };
        let old = ui.screen.set_clip(inner);
        for (i, it) in self.db.form.iter().enumerate() {
            let row = it.row();
            if row < self.ftop || row >= self.ftop + h {
                continue;
            }
            let y = inner.y + (row - self.ftop) as i32;
            let x = inner.x + it.col() as i32 - self.fleft as i32;
            let hot = active && under == Some(i);
            match it {
                FormItem::Label { text, style, .. } => {
                    let st = if hot { t.cell_cursor } else { t.text };
                    ui.screen.print(x, y, text, st.with(style_attr(*style)));
                }
                FormItem::Field { field, show_name, .. } => {
                    let fld = match self.db.fields.get(*field) {
                        Some(f) => f,
                        None => continue,
                    };
                    if *show_name {
                        ui.screen.print(x, y, &format!("{}:", fld.name), t.text);
                    }
                    if let Some((_, ec, wd, _)) = self.db.entry_area(i) {
                        let content = if query {
                            place(self.db.criteria.get(*field).map(|s| s.as_str()).unwrap_or(""), wd, Align::Left)
                        } else {
                            self.db.cell_padded(self.cur_rec, *field, wd)
                        };
                        let st = if hot { t.cell_cursor } else { t.text };
                        ui.screen.print(inner.x + ec as i32 - self.fleft as i32, y, &content, st.with(style_attr(fld.style)));
                    }
                }
            }
        }
        ui.screen.set_clip(old);
        // page-break marks on the left border
        if !query {
            for &b in &self.db.form_breaks {
                if b >= self.ftop && b < self.ftop + h {
                    ui.screen.put(frame.x, inner.y + (b - self.ftop) as i32, '»', t.win_frame);
                }
            }
        }
        common::draw_vscroll(ui, frame.right() - 1, frame.y + 1, frame.h - 2, self.ftop, FORM_ROWS.saturating_sub(h) + 1);
        common::draw_hscroll(ui, frame.x + 1, frame.bottom() - 1, frame.w - 2, self.fleft, FORM_COLS.saturating_sub(w) + 1);
        if active && self.editor.is_none() {
            let (cy, cx) = (self.frow as i64 - self.ftop as i64, self.fcol as i64 - self.fleft as i64);
            if cy >= 0 && cx >= 0 && cy < h as i64 && cx < w as i64 {
                ui.screen.cursor = Some((inner.x + cx as i32, inner.y + cy as i32));
            }
        }
    }
}
