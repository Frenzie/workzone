//! Word processor tool: formatted paragraphs, rulers and tabs, search and replace,
//! automatic pagination and printing, in a text-mode window.

mod core;
mod dialogs;
mod edit;
mod file;
mod layout;
mod model;
mod print;
mod spell;
mod view;
mod wps;

#[cfg(test)]
mod tests;

use common::print::PageSetup;
use common::{Ctx, Doc, DocKind, CMD_DOC_BASE};
use model::*;
use std::path::{Path, PathBuf};
use tui::{Key, KeyEvent, Menu, MenuItem, MouseEvent, Rect, Ui};

/// Command numbers of the word processor's own menu items.
pub mod cmd {
    use common::CMD_DOC_BASE as B;
    // Edit
    pub const UNDO: u32 = B + 1;
    pub const MOVE: u32 = B + 2;
    pub const COPY: u32 = B + 3;
    pub const COPY_SPECIAL: u32 = B + 4;
    pub const DELETE: u32 = B + 5;
    pub const INSERT_SPECIAL: u32 = B + 6;
    pub const INSERT_FIELD: u32 = B + 7;
    pub const INSERT_CHART: u32 = B + 8;
    pub const FOOTNOTE: u32 = B + 9;
    pub const BOOKMARK: u32 = B + 10;
    pub const REDO: u32 = B + 11;
    // Print
    pub const PRINT: u32 = B + 20;
    pub const PAGE_SETUP: u32 = B + 21;
    pub const PREVIEW: u32 = B + 22;
    pub const FORM_LETTERS: u32 = B + 23;
    pub const LABELS: u32 = B + 24;
    pub const PAGE_BREAK: u32 = B + 25;
    pub const HEADERS: u32 = B + 26;
    pub const PRINTER_SETUP: u32 = B + 27;
    // Select
    pub const SELECT_TEXT: u32 = B + 40;
    pub const SELECT_ALL: u32 = B + 41;
    pub const GOTO: u32 = B + 42;
    pub const SEARCH: u32 = B + 43;
    pub const REPLACE: u32 = B + 44;
    pub const SEARCH_AGAIN: u32 = B + 45;
    // Format
    pub const PLAIN: u32 = B + 60;
    pub const BOLD: u32 = B + 61;
    pub const UNDERLINE: u32 = B + 62;
    pub const ITALIC: u32 = B + 63;
    pub const FONT: u32 = B + 64;
    pub const NORMAL_PARA: u32 = B + 65;
    pub const LEFT: u32 = B + 66;
    pub const CENTER: u32 = B + 67;
    pub const RIGHT: u32 = B + 68;
    pub const JUSTIFIED: u32 = B + 69;
    pub const SINGLE: u32 = B + 70;
    pub const DOUBLE: u32 = B + 71;
    pub const INDENTS: u32 = B + 72;
    pub const TABS: u32 = B + 73;
    pub const BORDERS: u32 = B + 74;
    pub const ONE_HALF: u32 = B + 75;
    // Options
    pub const SHOW_RULER: u32 = B + 80;
    pub const SHOW_ALL: u32 = B + 81;
    pub const SHOW_FOOTNOTES: u32 = B + 82;
    pub const WRAP_SCREEN: u32 = B + 83;
    pub const TYPING_REPLACES: u32 = B + 84;
    pub const SPELLING: u32 = B + 85;
    pub const THESAURUS: u32 = B + 86;
    pub const PAGINATE: u32 = B + 87;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PendKind {
    Move,
    Copy,
    CopySpecial,
}

/// A move or copy waiting for its destination.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pending {
    pub kind: PendKind,
    pub a: Pos,
    pub b: Pos,
}

pub(crate) struct UndoRec {
    pub start: usize,
    pub old: Vec<Para>,
    pub new_len: usize,
    pub cur: Pos,
    pub anchor: Option<Pos>,
}

pub(crate) struct OpenEdit {
    pub start: usize,
    pub old: Vec<Para>,
    pub total_before: usize,
    pub cur: Pos,
    pub anchor: Option<Pos>,
}

pub struct WordDoc {
    pub(crate) paras: Vec<Para>,
    pub(crate) setup: PageSetup,
    pub(crate) title: String,
    pub(crate) path: Option<PathBuf>,
    pub(crate) dirty: bool,
    // cursor and selection
    pub(crate) cur: Pos,
    pub(crate) anchor: Option<Pos>,
    pub(crate) want_x: Option<i64>,
    pub(crate) ins_style: Option<u8>,
    pub(crate) overtype: bool,
    pub(crate) ext: bool,
    pub(crate) ext_level: u8,
    pub(crate) ext_origin: Pos,
    pub(crate) pending: Option<Pending>,
    // option toggles
    pub(crate) show_ruler: bool,
    pub(crate) show_all: bool,
    pub(crate) show_notes: bool,
    pub(crate) wrap_screen: bool,
    pub(crate) typing_replaces: bool,
    pub(crate) default_tab: f64,
    // view
    pub(crate) top: usize,
    pub(crate) left: usize,
    pub(crate) win_rows: usize,
    pub(crate) win_cols: usize,
    pub(crate) follow: bool,
    pub(crate) last_area: Rect,
    pub(crate) dragging: bool,
    // layout caches
    pub(crate) stale: bool,
    pub(crate) layout_key: (usize, bool, i64),
    pub(crate) row_start: Vec<usize>,
    pub(crate) page_starts: Vec<usize>,
    pub(crate) empty_layout: layout::Layout,
    // undo
    pub(crate) undo: Vec<UndoRec>,
    pub(crate) redo: Vec<UndoRec>,
    pub(crate) open: Option<OpenEdit>,
    pub(crate) typing_run: Option<usize>,
    // search and clipboard
    pub(crate) last_search: Option<edit::SearchSpec>,
    pub(crate) last_replace: String,
    pub(crate) rich_clip: Option<(String, Vec<Para>)>,
}

impl WordDoc {
    /// An empty document.
    pub fn new(title: String) -> WordDoc {
        WordDoc {
            paras: vec![Para::new(ParaFmt::default())],
            setup: PageSetup::default(),
            title,
            path: None,
            dirty: false,
            cur: Pos::new(0, 0),
            anchor: None,
            want_x: None,
            ins_style: None,
            overtype: false,
            ext: false,
            ext_level: 0,
            ext_origin: Pos::new(0, 0),
            pending: None,
            show_ruler: true,
            show_all: false,
            show_notes: false,
            wrap_screen: false,
            typing_replaces: false,
            default_tab: 0.5,
            top: 0,
            left: 0,
            win_rows: 20,
            win_cols: 77,
            follow: true,
            last_area: Rect::new(0, 0, 0, 0),
            dragging: false,
            stale: true,
            layout_key: (0, false, 0),
            row_start: vec![0, 1],
            page_starts: vec![0],
            empty_layout: layout::Layout::empty(),
            undo: Vec::new(),
            redo: Vec::new(),
            open: None,
            typing_run: None,
            last_search: None,
            last_replace: String::new(),
            rich_clip: None,
        }
    }

    /// Open a file: the native format, an original binary .WPS file, or plain text.
    pub fn load(path: &Path) -> Result<WordDoc, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("Cannot read file: {}", e))?;
        let title = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "WORD1.WPS".to_string());
        let mut doc = WordDoc::new(title);
        if bytes.starts_with(file::MAGIC.as_bytes()) {
            file::load_native(&mut doc, &String::from_utf8_lossy(&bytes));
        } else if bytes.len() >= 2 && bytes[0] == 0x01 && bytes[1] == 0xFE {
            let imp = wps::import(&bytes)?;
            doc.paras = imp.paras;
            doc.setup = imp.setup;
        } else {
            doc.paras = file::load_text(&bytes);
        }
        if doc.paras.is_empty() {
            doc.paras.push(Para::new(ParaFmt::default()));
        }
        for p in &mut doc.paras {
            p.fix_notes();
        }
        doc.path = Some(path.to_path_buf());
        doc.cur = clamp_pos(&doc.paras, doc.cur);
        doc.dirty = false;
        doc.stale = true;
        doc.update();
        Ok(doc)
    }

    /// The whole document as plain text, one line per paragraph.
    pub fn plain_text(&self) -> String {
        text_of(&self.paras)
    }

    fn fmt_here(&self) -> &ParaFmt {
        &self.paras[self.cur.p.min(self.paras.len() - 1)].fmt
    }

    fn build_menus(&self) -> Vec<Menu> {
        use cmd::*;
        let it = MenuItem::new;
        let has_sel = self.sel().is_some();
        let st = self.cur_style();
        let f = self.fmt_here();
        let edit = Menu::new(
            "~Edit",
            vec![
                it("~Undo", UNDO, "Reverses last editing or formatting action").enabled(!self.undo.is_empty()),
                MenuItem::sep(),
                it("~Move", MOVE, "Moves selected text").enabled(has_sel),
                it("~Copy", COPY, "Copies selected text").enabled(has_sel),
                it("Copy ~Special...", COPY_SPECIAL, "Copies character or paragraph format of selected text").enabled(has_sel),
                it("~Delete", DELETE, "Deletes selected text"),
                it("Insert S~pecial...", INSERT_SPECIAL, "Inserts special character or print code"),
                it("Insert ~Field...", INSERT_FIELD, "Inserts database field placeholder for form letters").enabled(false),
                it("~Insert Chart...", INSERT_CHART, "Inserts spreadsheet chart").enabled(false),
                MenuItem::sep(),
                it("Foo~tnote...", FOOTNOTE, "Inserts or changes footnote"),
                MenuItem::sep(),
                it("Bookmark ~Name...", BOOKMARK, "Names cursor location as bookmark"),
            ],
        );
        let print = Menu::new(
            "~Print",
            vec![
                it("~Print...", PRINT, "Prints document"),
                it("Page Setup & ~Margins...", PAGE_SETUP, "Sets page size and margins"),
                it("Pre~view...", PREVIEW, "Shows document as it will be printed"),
                it("Print ~Form Letters...", FORM_LETTERS, "Prints one letter for each database record").enabled(false),
                it("Print ~Labels...", LABELS, "Prints mailing labels from database").enabled(false),
                MenuItem::sep(),
                it("~Insert Page Break", PAGE_BREAK, "Starts new page at cursor"),
                it("~Headers & Footers...", HEADERS, "Sets text printed at top and bottom of each page"),
                MenuItem::sep(),
                it("Printer ~Setup...", PRINTER_SETUP, "Selects printer and connection").enabled(false),
            ],
        );
        let select = Menu::new(
            "~Select",
            vec![
                it("T~ext", SELECT_TEXT, "Starts or extends text selection"),
                it("~All", SELECT_ALL, "Selects entire document"),
                it("~Go To...", GOTO, "Moves to page or bookmark"),
                MenuItem::sep(),
                it("~Search...", SEARCH, "Finds specified text"),
                it("~Replace...", REPLACE, "Finds and replaces specified text"),
            ],
        );
        // T, not F: the shell's File menu owns Alt+F, as in the original
        let format = Menu::new(
            "Forma~t",
            vec![
                it("~Plain Text", PLAIN, "Removes character styles").checked(st == 0),
                it("~Bold", BOLD, "Makes text bold").checked(st & ST_BOLD != 0),
                it("~Underline", UNDERLINE, "Underlines text").checked(st & ST_UNDER != 0),
                it("~Italic", ITALIC, "Makes text italic").checked(st & ST_ITALIC != 0),
                MenuItem::sep(),
                it("~Font & Style...", FONT, "Sets font, style and position of text"),
                MenuItem::sep(),
                it("~Normal Paragraph", NORMAL_PARA, "Removes paragraph formats").checked(*f == ParaFmt::default()),
                it("~Left", LEFT, "Aligns paragraph at left indent").checked(f.align == Align::Left),
                it("~Center", CENTER, "Centers paragraph between indents").checked(f.align == Align::Center),
                it("~Right", RIGHT, "Aligns paragraph at right indent").checked(f.align == Align::Right),
                it("~Justified", JUSTIFIED, "Aligns paragraph at both indents").checked(f.align == Align::Justified),
                it("~Single Space", SINGLE, "Sets single line spacing").checked((f.spacing - 1.0).abs() < 0.01),
                it("~Double Space", DOUBLE, "Sets double line spacing").checked((f.spacing - 2.0).abs() < 0.01),
                MenuItem::sep(),
                it("Indents & Sp~acing...", INDENTS, "Sets indents and line spacing"),
                it("~Tabs...", TABS, "Sets and clears tab stops"),
                it("B~orders...", BORDERS, "Draws lines around paragraph"),
            ],
        );
        let mut opt = common::common_options();
        opt.push(MenuItem::sep());
        opt.push(it("Show ~Ruler", SHOW_RULER, "Shows or hides ruler").checked(self.show_ruler));
        opt.push(it("Show A~ll Characters", SHOW_ALL, "Shows or hides spaces, tabs and paragraph marks").checked(self.show_all));
        opt.push(it("Show ~Footnotes", SHOW_FOOTNOTES, "Shows or hides footnote text").checked(self.show_notes));
        opt.push(it("Wra~p For Screen", WRAP_SCREEN, "Wraps lines to fit window instead of page").checked(self.wrap_screen));
        opt.push(it("T~yping Replaces Selection", TYPING_REPLACES, "Typing replaces selected text").checked(self.typing_replaces));
        opt.push(MenuItem::sep());
        opt.push(it("Check ~Spelling...", SPELLING, "Checks spelling of document"));
        opt.push(it("~Thesaurus...", THESAURUS, "Suggests synonyms for selected word").enabled(false));
        opt.push(MenuItem::sep());
        opt.push(it("Paginate ~Now", PAGINATE, "Recalculates page breaks"));
        vec![edit, print, select, format, Menu::new("~Options", opt)]
    }

    fn run_command(&mut self, ui: &mut Ui, c: u32, ctx: &mut Ctx) {
        use cmd::*;
        self.typing_run = None;
        // a command that changes the text gives up a move or copy that is still waiting
        let harmless = matches!(
            c,
            SELECT_TEXT | SELECT_ALL | GOTO | SEARCH | SEARCH_AGAIN | BOOKMARK | PRINT | PREVIEW | PAGE_SETUP | HEADERS | SHOW_RULER | SHOW_ALL | SHOW_FOOTNOTES | WRAP_SCREEN | TYPING_REPLACES | PAGINATE
        );
        if !harmless {
            self.pending = None;
        }
        match c {
            UNDO => {
                if !self.undo_once() {
                    ui.beep();
                }
            }
            REDO => {
                if !self.redo_once() {
                    ui.beep();
                }
            }
            MOVE => self.start_pending(ui, PendKind::Move),
            COPY => self.start_pending(ui, PendKind::Copy),
            COPY_SPECIAL => self.start_pending(ui, PendKind::CopySpecial),
            DELETE => self.delete_key(),
            INSERT_SPECIAL => self.insert_special_dialog(ui),
            FOOTNOTE => self.footnote_dialog(ui),
            BOOKMARK => self.bookmark_dialog(ui),
            PRINT => {
                let body = self.page_lines();
                common::print::print_dialog(ui, &body, &self.setup, &self.title);
            }
            PAGE_SETUP => {
                if common::print::page_setup_dialog(ui, &mut self.setup, ctx.settings) {
                    self.dirty = true;
                    self.relayout_all();
                }
            }
            PREVIEW => {
                let body = self.page_lines();
                common::print::preview_dialog(ui, &body, &self.setup, &self.title);
            }
            PAGE_BREAK => self.insert_char_special(model::PAGE_BREAK),
            HEADERS => {
                if common::print::headers_footers_dialog(ui, &mut self.setup) {
                    self.dirty = true;
                }
            }
            SELECT_TEXT => self.extend_key(false),
            SELECT_ALL => self.select_all(),
            GOTO => self.goto_dialog(ui),
            SEARCH => self.search_dialog(ui),
            REPLACE => self.replace_dialog(ui),
            SEARCH_AGAIN => self.search_again(ui),
            PLAIN => self.set_plain(),
            BOLD => self.toggle_style(ST_BOLD),
            UNDERLINE => self.toggle_style(ST_UNDER),
            ITALIC => self.toggle_style(ST_ITALIC),
            FONT => self.font_dialog(ui),
            NORMAL_PARA => self.apply_para(|f| *f = ParaFmt::default()),
            LEFT => self.apply_para(|f| f.align = Align::Left),
            CENTER => self.apply_para(|f| f.align = Align::Center),
            RIGHT => self.apply_para(|f| f.align = Align::Right),
            JUSTIFIED => self.apply_para(|f| f.align = Align::Justified),
            SINGLE => self.apply_para(|f| f.spacing = 1.0),
            DOUBLE => self.apply_para(|f| f.spacing = 2.0),
            ONE_HALF => self.apply_para(|f| f.spacing = 1.5),
            INDENTS => self.indents_dialog(ui, ctx),
            TABS => self.tabs_dialog(ui, ctx),
            BORDERS => self.borders_dialog(ui),
            SHOW_RULER => self.show_ruler = !self.show_ruler,
            SHOW_ALL => self.show_all = !self.show_all,
            SHOW_FOOTNOTES => {
                self.show_notes = !self.show_notes;
                self.relayout_all();
            }
            WRAP_SCREEN => {
                self.wrap_screen = !self.wrap_screen;
                self.left = 0;
                self.relayout_all();
            }
            TYPING_REPLACES => self.typing_replaces = !self.typing_replaces,
            SPELLING => self.check_spelling(ui, Path::new(spell::DICT_PATH)),
            PAGINATE => self.relayout_all(),
            _ => {}
        }
        self.follow = true;
        self.update();
    }

    fn handle_key(&mut self, ui: &mut Ui, k: KeyEvent, ctx: &mut Ctx) -> bool {
        let run = self.typing_run.take();
        let sh = k.shift;
        // a pending move/copy waits for ENTER or ESC
        if self.pending.is_some() {
            match k.key {
                Key::Enter if !k.ctrl && !k.alt => {
                    self.finish_pending(ui);
                    return true;
                }
                Key::Esc => {
                    self.pending = None;
                    self.anchor = None;
                    return true;
                }
                // nothing can be typed or deleted until the move or copy is finished
                Key::Char(_) | Key::Tab | Key::Backspace | Key::Delete | Key::Insert | Key::Enter if !k.alt => {
                    ui.beep();
                    return true;
                }
                Key::F(3) | Key::F(7) => {
                    ui.beep();
                    return true;
                }
                _ => {}
            }
        }
        if k.alt {
            if k.key == Key::Backspace {
                if !self.undo_once() {
                    ui.beep();
                }
                return true;
            }
            return false;
        }
        if k.ctrl {
            match k.key {
                Key::Left => self.move_to(self.word_left(self.cur), sh),
                Key::Right => self.move_to(self.word_right(self.cur), sh),
                Key::Up => self.para_up(sh),
                Key::Down => self.para_down(sh),
                Key::Home => self.move_to(Pos::new(0, 0), sh),
                Key::End => self.move_to(self.doc_end(), sh),
                Key::PgUp => self.window_edge(true, sh),
                Key::PgDn => self.window_edge(false, sh),
                Key::Enter => self.insert_char_special(model::PAGE_BREAK),
                Key::Insert => self.copy_to_clipboard(ctx),
                Key::Char(c) => match c.to_ascii_lowercase() {
                    'b' => self.toggle_style(ST_BOLD),
                    'u' => self.toggle_style(ST_UNDER),
                    'i' => self.toggle_style(ST_ITALIC),
                    ' ' => self.set_plain(),
                    'l' => self.apply_para(|f| f.align = Align::Left),
                    'e' => self.apply_para(|f| f.align = Align::Center),
                    'r' => self.apply_para(|f| f.align = Align::Right),
                    'j' => self.apply_para(|f| f.align = Align::Justified),
                    'x' => self.apply_para(|f| *f = ParaFmt::default()),
                    '1' => self.apply_para(|f| f.spacing = 1.0),
                    '2' => self.apply_para(|f| f.spacing = 2.0),
                    '5' => self.apply_para(|f| f.spacing = 1.5),
                    'n' => self.apply_para(|f| f.left += 0.5),
                    'm' => self.apply_para(|f| f.left = (f.left - 0.5).max(0.0)),
                    't' => self.apply_para(|f| {
                        f.left += 0.5;
                        f.first -= 0.5;
                    }),
                    'g' => self.apply_para(|f| {
                        if f.first < 0.0 {
                            f.left = (f.left - 0.5).max(0.0);
                            f.first = (f.first + 0.5).min(0.0);
                        }
                    }),
                    'o' => self.apply_para(|f| f.before = if f.before > 0.0 { 0.0 } else { 1.0 }),
                    'c' => self.copy_to_clipboard(ctx),
                    'v' => self.paste_clipboard(ctx),
                    'z' => {
                        if !self.undo_once() {
                            ui.beep();
                        }
                    }
                    'y' => {
                        if !self.redo_once() {
                            ui.beep();
                        }
                    }
                    _ => return false,
                },
                _ => return false,
            }
            self.follow = true;
            return true;
        }
        match k.key {
            Key::Char(c) => self.type_char(c, run),
            Key::Enter => {
                if sh {
                    self.insert_char_special(LINE_BREAK);
                } else {
                    self.new_paragraph();
                }
            }
            Key::Tab => self.type_char(TAB, run),
            Key::Backspace => self.backspace(),
            Key::Delete => {
                if sh && self.sel().is_some() {
                    self.copy_to_clipboard(ctx);
                }
                self.delete_key();
            }
            Key::Insert => {
                if sh {
                    self.paste_clipboard(ctx);
                } else {
                    self.overtype = !self.overtype;
                }
            }
            Key::Left => {
                let p = self.prev_pos(self.cur);
                self.move_to(p, sh);
            }
            Key::Right => {
                let p = self.next_pos(self.cur);
                self.move_to(p, sh);
            }
            Key::Up => self.move_vert(-1, sh),
            Key::Down => self.move_vert(1, sh),
            Key::Home => self.line_edge(true, sh),
            Key::End => self.line_edge(false, sh),
            Key::PgUp => self.page_move(-1, sh),
            Key::PgDn => self.page_move(1, sh),
            Key::Esc => {
                if self.ext {
                    self.ext = false;
                    self.ext_level = 0;
                } else if self.anchor.is_some() {
                    self.anchor = None;
                } else {
                    return false;
                }
            }
            Key::F(3) => self.start_pending(ui, if sh { PendKind::Copy } else { PendKind::Move }),
            Key::F(5) => self.goto_dialog(ui),
            Key::F(7) => self.search_again(ui),
            Key::F(8) => self.extend_key(sh),
            _ => return false,
        }
        self.follow = true;
        true
    }
}

impl Doc for WordDoc {
    fn kind(&self) -> DocKind {
        DocKind::Word
    }
    fn path(&self) -> Option<PathBuf> {
        self.path.clone()
    }
    fn set_path(&mut self, p: PathBuf) {
        self.path = Some(p);
    }
    fn title(&self) -> String {
        self.title.clone()
    }
    fn set_title(&mut self, t: String) {
        self.title = t;
    }
    fn dirty(&self) -> bool {
        self.dirty
    }
    fn menus(&self) -> Vec<Menu> {
        self.build_menus()
    }
    fn draw(&mut self, ui: &mut Ui, area: Rect, active: bool) {
        self.draw_window(ui, area, active);
    }
    fn status(&self) -> String {
        let (page, pages) = self.page_info();
        let pend = match self.pending.map(|p| p.kind) {
            Some(PendKind::Move) => "MOVE",
            Some(PendKind::Copy) | Some(PendKind::CopySpecial) => "COPY",
            None => "",
        };
        // style letters at column 16, as the original shows them
        let st = self.cur_style();
        let mut letters = String::new();
        for (bit, ch) in [(ST_BOLD, 'B'), (ST_UNDER, 'U'), (ST_ITALIC, 'I'), (ST_STRIKE, 'S')] {
            if st & bit != 0 {
                letters.push(ch);
            }
        }
        let s = format!("{:<16}{:<38}{:<6}{:<4}{}", format!("Pg {}/{}", page, pages), letters, pend, if self.ext { "EXT" } else { "" }, if self.overtype { "OVR" } else { "" });
        s.trim_end().to_string()
    }
    fn message(&self) -> String {
        if self.pending.is_some() {
            "Select new location and press ENTER or press ESC to cancel.".to_string()
        } else {
            String::new()
        }
    }
    fn on_key(&mut self, ui: &mut Ui, key: KeyEvent, ctx: &mut Ctx) -> bool {
        let used = self.handle_key(ui, key, ctx);
        if used {
            self.update();
        }
        used
    }
    fn on_mouse(&mut self, ui: &mut Ui, m: MouseEvent, area: Rect, ctx: &mut Ctx) {
        let _ = (ui, ctx);
        self.typing_run = None;
        self.handle_mouse(m, area);
        self.update();
    }
    fn command(&mut self, ui: &mut Ui, c: u32, ctx: &mut Ctx) {
        if c >= CMD_DOC_BASE {
            self.run_command(ui, c, ctx);
        }
    }
    fn save(&mut self, path: &Path) -> Result<(), String> {
        std::fs::write(path, file::save_native(self)).map_err(|e| format!("Cannot write file: {}", e))?;
        self.dirty = false;
        Ok(())
    }
}
