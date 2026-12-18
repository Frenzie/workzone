use crate::edit::SearchSpec;
use crate::layout::{layout_para, Cfg, RowKind};
use crate::model::*;
use crate::{cmd, wps, WordDoc};
use common::{Ctx, Doc, Settings};
use std::path::Path;
use tui::{Event, Key, KeyEvent, MouseEvent, MouseKind, Rect, Ui};

const AREA: Rect = Rect::new(0, 1, 80, 23);
/// First text cell inside AREA: frame, then the margin strip; the ruler takes the first row.
const TX: i32 = 3;
const TY: i32 = 3;

struct Env {
    ui: Ui,
    settings: Settings,
    clip: String,
}

impl Env {
    fn new() -> Env {
        Env { ui: Ui::new_headless(80, 25, None), settings: Settings::default(), clip: String::new() }
    }
    fn key(&mut self, d: &mut WordDoc, k: KeyEvent) -> bool {
        let mut ctx = Ctx { settings: &mut self.settings, clipboard: &mut self.clip };
        d.on_key(&mut self.ui, k, &mut ctx)
    }
    fn press(&mut self, d: &mut WordDoc, key: Key) -> bool {
        self.key(d, KeyEvent::plain(key))
    }
    fn ctrl(&mut self, d: &mut WordDoc, key: Key) -> bool {
        self.key(d, KeyEvent { key, ctrl: true, alt: false, shift: false })
    }
    fn shift(&mut self, d: &mut WordDoc, key: Key) -> bool {
        self.key(d, KeyEvent { key, ctrl: false, alt: false, shift: true })
    }
    fn typ(&mut self, d: &mut WordDoc, s: &str) {
        for c in s.chars() {
            if c == '\n' {
                self.press(d, Key::Enter);
            } else {
                self.press(d, Key::Char(c));
            }
        }
    }
    fn cmd(&mut self, d: &mut WordDoc, c: u32) {
        let mut ctx = Ctx { settings: &mut self.settings, clipboard: &mut self.clip };
        d.command(&mut self.ui, c, &mut ctx);
    }
    fn mouse(&mut self, d: &mut WordDoc, x: i32, y: i32, kind: MouseKind) {
        let mut ctx = Ctx { settings: &mut self.settings, clipboard: &mut self.clip };
        d.on_mouse(&mut self.ui, MouseEvent { x, y, kind, double: false }, AREA, &mut ctx);
    }
    /// Queue keys for the next dialog.
    fn script(&mut self, keys: &[KeyEvent]) {
        for k in keys {
            self.ui.push_event(Event::Key(*k));
        }
    }
    fn script_text(&mut self, s: &str) {
        for c in s.chars() {
            self.ui.push_event(Event::Key(KeyEvent::plain(Key::Char(c))));
        }
    }
    fn draw(&mut self, d: &mut WordDoc) {
        d.draw(&mut self.ui, AREA, true);
    }
    fn row(&self, y: i32) -> String {
        (0..self.ui.screen.w).map(|x| self.ui.screen.get(x, y).ch).collect()
    }
}

fn k(key: Key) -> KeyEvent {
    KeyEvent::plain(key)
}

fn alt(c: char) -> KeyEvent {
    KeyEvent { key: Key::Char(c), ctrl: false, alt: true, shift: false }
}

fn chs(s: &str) -> Vec<Ch> {
    s.chars().map(|c| Ch { c, st: 0 }).collect()
}

fn cfg(width: usize) -> Cfg {
    Cfg { width, default_tab: 0.5, show_notes: false }
}

fn doc_with(text: &str) -> WordDoc {
    let mut d = WordDoc::new("TEST.WPS".to_string());
    d.paras = paras_from_text(text, 0, &ParaFmt::default());
    d.stale = true;
    d.update();
    d
}

const LONG: &str = "The quick brown fox jumps over the lazy dog and keeps running through the forest until night falls over the quiet hills.";

// ---------------------------------------------------------------- layout

#[test]
fn wraps_at_word_boundaries() {
    let text = chs(LONG);
    let lay = layout_para(&text, &[], &ParaFmt::default(), &cfg(30));
    assert!(lay.lines.len() >= 4);
    let mut expect = 0;
    for l in &lay.lines {
        assert_eq!(l.kind, RowKind::Text);
        assert_eq!(l.start, expect, "lines must cover the text without gaps");
        expect = l.end;
        // a line starts at the start of a word
        assert_ne!(text[l.start].c, ' ');
        if l.start > 0 {
            assert_eq!(text[l.start - 1].c, ' ');
        }
        // nothing but trailing spaces goes past the right edge
        let mut last = l.end;
        while last > l.start && text[last - 1].c == ' ' {
            last -= 1;
        }
        assert!(l.xs[last - l.start] <= 30);
    }
    assert_eq!(expect, text.len());
}

#[test]
fn trailing_spaces_stay_at_the_right_edge() {
    let text = chs(&format!("{}{}next", "x".repeat(28), " ".repeat(20)));
    let lay = layout_para(&text, &[], &ParaFmt::default(), &cfg(30));
    assert_eq!(lay.lines.len(), 2);
    assert_eq!(lay.lines[0].end, 48);
    assert!(lay.lines[0].xs.iter().all(|&x| x <= 30));
    assert_eq!(lay.lines[1].xs[0], 0);
    // right-aligned text ignores them as well
    let lay = layout_para(&chs("abc   "), &[], &ParaFmt { align: Align::Right, ..ParaFmt::default() }, &cfg(30));
    assert_eq!(lay.lines[0].xs, vec![27, 28, 29, 30, 30, 30, 30]);
}

#[test]
fn long_word_is_broken() {
    let text = chs(&"x".repeat(75));
    let lay = layout_para(&text, &[], &ParaFmt::default(), &cfg(30));
    assert_eq!(lay.lines.len(), 3);
    assert_eq!(lay.lines[0].end, 30);
}

#[test]
fn justification_fills_the_line() {
    let text = chs(LONG);
    let fmt = ParaFmt { align: Align::Justified, ..ParaFmt::default() };
    let lay = layout_para(&text, &[], &fmt, &cfg(30));
    let n = lay.lines.len();
    for (i, l) in lay.lines.iter().enumerate() {
        let mut last = l.end;
        while last > l.start && text[last - 1].c == ' ' {
            last -= 1;
        }
        assert_eq!(l.xs[0], 0);
        if i + 1 < n {
            assert_eq!(l.xs[last - l.start], 30, "line {} must reach the right edge", i);
        } else {
            assert!(l.xs[last - l.start] <= 30);
            // the last line keeps normal word spacing
            assert_eq!(l.xs[last - l.start] as usize, last - l.start);
        }
    }
}

#[test]
fn center_and_right_alignment() {
    let text = chs("abc");
    let c = layout_para(&text, &[], &ParaFmt { align: Align::Center, ..ParaFmt::default() }, &cfg(30));
    assert_eq!(c.lines[0].xs[0], 13);
    let r = layout_para(&text, &[], &ParaFmt { align: Align::Right, ..ParaFmt::default() }, &cfg(30));
    assert_eq!(r.lines[0].xs[0], 27);
    assert_eq!(r.lines[0].xs[3], 30);
}

#[test]
fn indents_shape_the_paragraph() {
    let text = chs(LONG);
    let fmt = ParaFmt { left: 1.0, first: 0.5, right: 1.0, ..ParaFmt::default() };
    let lay = layout_para(&text, &[], &fmt, &cfg(60));
    assert_eq!(lay.lines[0].xs[0], 15);
    assert_eq!(lay.lines[1].xs[0], 10);
    for l in &lay.lines {
        let mut last = l.end;
        while last > l.start && text[last - 1].c == ' ' {
            last -= 1;
        }
        assert!(l.xs[last - l.start] <= 50);
    }
    // hanging indent: the first line starts left of the rest
    let hang = ParaFmt { left: 0.5, first: -0.5, ..ParaFmt::default() };
    let lay = layout_para(&text, &[], &hang, &cfg(40));
    assert_eq!(lay.lines[0].xs[0], 0);
    assert_eq!(lay.lines[1].xs[0], 5);
}

#[test]
fn tabs_default_and_custom() {
    let lay = layout_para(&chs("a\tb"), &[], &ParaFmt::default(), &cfg(60));
    assert_eq!(lay.lines[0].xs, vec![0, 1, 5, 6]);
    // right-aligned stop at 2" with a dot leader
    let mut fmt = ParaFmt::default();
    fmt.set_tab(TabStop { pos: 2.0, align: TabAlign::Right, leader: '.' });
    let lay = layout_para(&chs("a\t12.5"), &[], &fmt, &cfg(60));
    assert_eq!(lay.lines[0].xs[2], 16);
    assert_eq!(*lay.lines[0].xs.last().unwrap(), 20);
    assert_eq!(lay.lines[0].leaders, vec![(1, '.')]);
    // decimal stop: the point sits on the stop
    let mut fmt = ParaFmt::default();
    fmt.set_tab(TabStop { pos: 2.0, align: TabAlign::Decimal, leader: ' ' });
    let lay = layout_para(&chs("\t12.5"), &[], &fmt, &cfg(60));
    assert_eq!(lay.lines[0].xs[3], 20);
    // centred stop
    let mut fmt = ParaFmt::default();
    fmt.set_tab(TabStop { pos: 2.0, align: TabAlign::Center, leader: ' ' });
    let lay = layout_para(&chs("\tabcd"), &[], &fmt, &cfg(60));
    assert_eq!(lay.lines[0].xs[1], 18);
}

#[test]
fn breaks_and_spacing_rows() {
    let lay = layout_para(&chs("ab\u{b}cd"), &[], &ParaFmt::default(), &cfg(60));
    assert_eq!(lay.lines.len(), 2);
    assert_eq!((lay.lines[1].start, lay.lines[1].end), (3, 5));
    let lay = layout_para(&chs("ab\u{c}cd"), &[], &ParaFmt::default(), &cfg(60));
    let kinds: Vec<RowKind> = lay.lines.iter().map(|l| l.kind).collect();
    assert_eq!(kinds, vec![RowKind::Text, RowKind::PageBreak, RowKind::Text]);
    assert!(lay.has_break);
    // the cursor before the break rests at the end of the line above it
    assert_eq!(lay.locate(2), (0, 2));
    assert_eq!(lay.locate(3), (2, 0));

    let text = chs(LONG);
    let single = layout_para(&text, &[], &ParaFmt::default(), &cfg(30)).lines.len();
    let double = layout_para(&text, &[], &ParaFmt { spacing: 2.0, ..ParaFmt::default() }, &cfg(30));
    assert_eq!(double.lines.len(), single * 2);
    assert_eq!(double.lines[1].kind, RowKind::Blank);
    let half = layout_para(&text, &[], &ParaFmt { spacing: 1.5, ..ParaFmt::default() }, &cfg(30));
    assert_eq!(half.lines.len(), single + single / 2);
    let spaced = layout_para(&chs("x"), &[], &ParaFmt { before: 1.0, after: 2.0, ..ParaFmt::default() }, &cfg(30));
    let kinds: Vec<RowKind> = spaced.lines.iter().map(|l| l.kind).collect();
    assert_eq!(kinds, vec![RowKind::Blank, RowKind::Text, RowKind::Blank, RowKind::Blank]);
    assert_eq!(spaced.locate(0).0, 1);
}

#[test]
fn borders_add_rows_and_bars() {
    let fmt = ParaFmt { borders: B_OUTLINE, ..ParaFmt::default() };
    let lay = layout_para(&chs("boxed"), &[], &fmt, &cfg(40));
    let kinds: Vec<RowKind> = lay.lines.iter().map(|l| l.kind).collect();
    assert_eq!(kinds, vec![RowKind::BorderTop, RowKind::Text, RowKind::BorderBottom]);
    assert_eq!(lay.box_l, Some(0));
    assert_eq!(lay.box_r, Some(39));
    assert_eq!(lay.lines[1].xs[0], 2);
}

// ---------------------------------------------------------------- pagination

#[test]
fn automatic_pagination() {
    let text: Vec<String> = (0..120).map(|i| format!("Line {}", i)).collect();
    let mut d = doc_with(&text.join("\n"));
    assert_eq!(d.setup.text_cols(), 60);
    assert_eq!(d.setup.text_rows(), 54);
    assert_eq!(d.page_starts, vec![0, 54, 108]);
    assert_eq!(d.status(), "Pg 1/3");
    d.cur = Pos::new(60, 0);
    assert_eq!(d.status(), "Pg 2/3");
    assert!(d.is_page_start(54) && !d.is_page_start(55));
    // a manual break near the top pushes everything after it to a new page
    let mut env = Env::new();
    d.cur = Pos::new(10, 0);
    env.ctrl(&mut d, Key::Enter);
    assert_eq!(d.page_starts[..2], [0, 11]);
    assert_eq!(d.page_info(), (2, 4));
    assert!(d.goto_target("3"));
    assert_eq!(d.page_info().0, 3);
    assert!(!d.goto_target("9"));
    // undo removes the break again
    assert!(d.undo_once());
    d.update();
    assert_eq!(d.page_starts, vec![0, 54, 108]);
}

#[test]
fn long_paragraphs_split_across_pages() {
    let para = "word ".repeat(700);
    let mut d = doc_with(&format!("{}\n{}", para, para));
    d.update();
    let rows = d.total_rows();
    assert!(rows > 108);
    assert_eq!(d.page_starts.len(), rows.div_ceil(54));
    assert_eq!(d.page_starts[1], 54);
}

#[test]
fn keep_together_moves_paragraph_to_next_page() {
    let mut lines: Vec<String> = (0..52).map(|i| format!("Line {}", i)).collect();
    lines.push("word ".repeat(60)); // five rows at 60 columns
    let mut d = doc_with(&lines.join("\n"));
    assert_eq!(d.page_starts, vec![0, 54]);
    d.paras[52].fmt.keep_together = true;
    d.relayout_all();
    d.update();
    assert_eq!(d.page_starts, vec![0, 52]);
}

// ---------------------------------------------------------------- editing

#[test]
fn typing_and_paragraphs() {
    let mut env = Env::new();
    let mut d = WordDoc::new("WORD1.WPS".to_string());
    assert!(!d.dirty());
    env.typ(&mut d, "Hello\nWorld");
    assert_eq!(d.plain_text(), "Hello\nWorld");
    assert!(d.dirty());
    env.press(&mut d, Key::Backspace);
    env.ctrl(&mut d, Key::Home);
    env.press(&mut d, Key::Delete);
    assert_eq!(d.plain_text(), "ello\nWorl");
    // joining paragraphs with Backspace and Delete
    env.press(&mut d, Key::Down);
    env.press(&mut d, Key::Home);
    env.press(&mut d, Key::Backspace);
    assert_eq!(d.plain_text(), "elloWorl");
    assert_eq!(d.cur, Pos::new(0, 4));
    // shift+enter and tab stay inside the paragraph
    env.shift(&mut d, Key::Enter);
    env.press(&mut d, Key::Tab);
    assert_eq!(d.paras.len(), 1);
    assert_eq!(d.paras[0].text[4].c, LINE_BREAK);
    assert_eq!(d.paras[0].text[5].c, TAB);
    // keys the word processor does not use are passed back
    assert!(!env.press(&mut d, Key::F(1)));
    assert!(!env.key(&mut d, alt('f')));
    assert!(!env.ctrl(&mut d, Key::F(6)));
}

#[test]
fn overtype_and_status() {
    let mut env = Env::new();
    let mut d = doc_with("abcdef");
    env.press(&mut d, Key::Insert);
    assert_eq!(d.status(), format!("{:<64}OVR", "Pg 1/1"));
    env.typ(&mut d, "XY");
    assert_eq!(d.plain_text(), "XYcdef");
    env.press(&mut d, Key::End);
    env.typ(&mut d, "Z");
    assert_eq!(d.plain_text(), "XYcdefZ");
    env.press(&mut d, Key::Insert);
    assert_eq!(d.status(), "Pg 1/1");
}

#[test]
fn cursor_movement() {
    let mut env = Env::new();
    let mut d = doc_with(&format!("{}\nsecond para\nthird", LONG));
    env.draw(&mut d);
    env.press(&mut d, Key::End);
    let first_end = d.cur.o;
    assert!(first_end > 40 && first_end < 60);
    env.press(&mut d, Key::Down);
    assert_eq!(d.cur.p, 0);
    assert!(d.cur.o > first_end);
    env.press(&mut d, Key::Home);
    assert_eq!(d.cur.o, first_end + 1);
    env.press(&mut d, Key::Up);
    assert_eq!(d.cur, Pos::new(0, 0));
    env.ctrl(&mut d, Key::Right);
    assert_eq!(d.cur, Pos::new(0, 4));
    env.ctrl(&mut d, Key::Right);
    assert_eq!(d.cur, Pos::new(0, 10));
    env.ctrl(&mut d, Key::Left);
    assert_eq!(d.cur, Pos::new(0, 4));
    env.ctrl(&mut d, Key::Down);
    assert_eq!(d.cur, Pos::new(1, 0));
    env.ctrl(&mut d, Key::Down);
    assert_eq!(d.cur, Pos::new(2, 0));
    env.press(&mut d, Key::Right);
    env.ctrl(&mut d, Key::Up);
    assert_eq!(d.cur, Pos::new(2, 0));
    env.ctrl(&mut d, Key::Up);
    assert_eq!(d.cur, Pos::new(1, 0));
    env.ctrl(&mut d, Key::End);
    assert_eq!(d.cur, Pos::new(2, 5));
    env.press(&mut d, Key::Right);
    assert_eq!(d.cur, Pos::new(2, 5));
    env.ctrl(&mut d, Key::Home);
    env.press(&mut d, Key::Left);
    assert_eq!(d.cur, Pos::new(0, 0));
    // top and bottom of the window
    env.ctrl(&mut d, Key::PgDn);
    assert_eq!(d.cur.p, 2);
    env.ctrl(&mut d, Key::PgUp);
    assert_eq!(d.cur, Pos::new(0, 0));
}

#[test]
fn page_keys_scroll_a_long_document() {
    let mut env = Env::new();
    let text: Vec<String> = (0..200).map(|i| format!("Line {}", i)).collect();
    let mut d = doc_with(&text.join("\n"));
    env.draw(&mut d);
    let rows = d.win_rows;
    assert_eq!(rows, 20);
    env.press(&mut d, Key::PgDn);
    env.draw(&mut d);
    assert_eq!(d.cur.p, rows - 1);
    assert_eq!(d.top, rows - 1);
    env.press(&mut d, Key::PgUp);
    env.draw(&mut d);
    assert_eq!((d.cur.p, d.top), (0, 0));
    env.ctrl(&mut d, Key::End);
    env.draw(&mut d);
    assert_eq!(d.cur.p, 199);
    // the end mark below the last line is in view as well
    assert!(env.row(TY + rows as i32 - 1).contains('♦'));
    assert!(env.row(TY + rows as i32 - 2).contains("Line 199"));
}

#[test]
fn selection_with_shift_and_extend_mode() {
    let mut env = Env::new();
    let mut d = doc_with("One two three. Four five! Six.\nNext paragraph here.");
    d.cur = Pos::new(0, 5);
    env.shift(&mut d, Key::Right);
    env.shift(&mut d, Key::Right);
    assert_eq!(d.sel(), Some((Pos::new(0, 5), Pos::new(0, 7))));
    env.press(&mut d, Key::Left);
    assert_eq!(d.sel(), None);
    d.cur = Pos::new(0, 5);
    // F8 turns extend mode on, then grows the selection step by step
    env.press(&mut d, Key::F(8));
    assert!(d.ext);
    assert_eq!(d.status(), format!("{:<60}EXT", "Pg 1/1"));
    env.press(&mut d, Key::F(8));
    assert_eq!(d.sel(), Some((Pos::new(0, 4), Pos::new(0, 7))));
    env.press(&mut d, Key::F(8));
    assert_eq!(d.sel(), Some((Pos::new(0, 0), Pos::new(0, 15))));
    env.press(&mut d, Key::F(8));
    assert_eq!(d.sel(), Some((Pos::new(0, 0), Pos::new(1, 0))));
    env.press(&mut d, Key::F(8));
    assert_eq!(d.sel(), Some((Pos::new(0, 0), Pos::new(1, 20))));
    env.shift(&mut d, Key::F(8));
    assert_eq!(d.sel(), Some((Pos::new(0, 0), Pos::new(1, 0))));
    env.shift(&mut d, Key::F(8));
    env.shift(&mut d, Key::F(8));
    assert_eq!(d.sel(), Some((Pos::new(0, 4), Pos::new(0, 7))));
    // arrows extend while EXT is on; a typed character extends to its next occurrence
    env.press(&mut d, Key::Right);
    assert_eq!(d.sel(), Some((Pos::new(0, 4), Pos::new(0, 8))));
    env.typ(&mut d, "!");
    assert_eq!(d.sel(), Some((Pos::new(0, 4), Pos::new(0, 25))));
    assert_eq!(d.plain_text().len(), 51);
    // ESC leaves extend mode but keeps the selection
    assert!(env.press(&mut d, Key::Esc));
    assert!(!d.ext);
    assert!(d.sel().is_some());
    // select all from the menu
    env.cmd(&mut d, cmd::SELECT_ALL);
    assert_eq!(d.sel(), Some((Pos::new(0, 0), Pos::new(1, 20))));
    env.press(&mut d, Key::Delete);
    assert_eq!(d.plain_text(), "");
    assert_eq!(d.paras.len(), 1);
}

#[test]
fn typing_replaces_selection_option() {
    let mut env = Env::new();
    let mut d = doc_with("alpha beta");
    d.select_range(Pos::new(0, 0), Pos::new(0, 5));
    env.typ(&mut d, "X");
    assert_eq!(d.plain_text(), "alphaX beta", "by default typing does not replace");
    env.cmd(&mut d, cmd::TYPING_REPLACES);
    assert!(d.typing_replaces);
    d.select_range(Pos::new(0, 0), Pos::new(0, 6));
    env.typ(&mut d, "Y");
    assert_eq!(d.plain_text(), "Y beta");
    assert!(d.undo_once());
    assert_eq!(d.plain_text(), "alphaX beta");
}

#[test]
fn move_and_copy_with_pending_state() {
    let mut env = Env::new();
    let mut d = doc_with("one two three");
    // F3 without a selection does nothing
    env.press(&mut d, Key::F(3));
    assert!(d.pending.is_none());
    env.press(&mut d, Key::F(8));
    env.press(&mut d, Key::F(8));
    assert_eq!(d.sel(), Some((Pos::new(0, 0), Pos::new(0, 3))));
    env.press(&mut d, Key::F(3));
    assert!(d.pending.is_some());
    assert_eq!(d.status(), format!("{:<54}MOVE", "Pg 1/1"));
    assert_eq!(d.message(), "Select new location and press ENTER or press ESC to cancel.");
    // typing is refused while the move is pending
    env.typ(&mut d, "x");
    assert_eq!(d.plain_text(), "one two three");
    env.press(&mut d, Key::End);
    env.press(&mut d, Key::Enter);
    assert!(d.pending.is_none());
    assert_eq!(d.message(), "");
    assert_eq!(d.plain_text(), " two threeone");
    assert_eq!(d.sel(), Some((Pos::new(0, 10), Pos::new(0, 13))));
    // Alt+Backspace undoes the move
    assert!(env.key(&mut d, KeyEvent { key: Key::Backspace, ctrl: false, alt: true, shift: false }));
    assert_eq!(d.plain_text(), "one two three");
    // Shift+F3 copies
    d.select_range(Pos::new(0, 0), Pos::new(0, 4));
    env.shift(&mut d, Key::F(3));
    assert_eq!(d.status(), format!("{:<54}COPY", "Pg 1/1"));
    env.press(&mut d, Key::End);
    env.press(&mut d, Key::Enter);
    assert_eq!(d.plain_text(), "one two threeone ");
    // ESC cancels
    d.select_range(Pos::new(0, 0), Pos::new(0, 4));
    env.cmd(&mut d, cmd::MOVE);
    assert!(d.pending.is_some());
    env.press(&mut d, Key::Esc);
    assert!(d.pending.is_none());
    assert_eq!(d.plain_text(), "one two threeone ");
}

#[test]
fn move_across_paragraphs_keeps_formats() {
    let mut d = doc_with("first\nsecond\nthird\nfourth");
    d.paras[1].fmt.align = Align::Center;
    d.paras[1].text[0].st = ST_BOLD;
    // move the whole second paragraph (with its mark) to the end of the document start
    assert!(d.move_text(Pos::new(1, 0), Pos::new(2, 0), Pos::new(0, 0)));
    assert_eq!(d.plain_text(), "second\nfirst\nthird\nfourth");
    assert_eq!(d.paras[0].fmt.align, Align::Center);
    assert_eq!(d.paras[0].text[0].st, ST_BOLD);
    assert_eq!(d.paras[1].fmt.align, Align::Left);
    // moving forward
    assert!(d.move_text(Pos::new(0, 0), Pos::new(1, 0), Pos::new(3, 0)));
    assert_eq!(d.plain_text(), "first\nthird\nsecond\nfourth");
    assert_eq!(d.paras[2].fmt.align, Align::Center);
    // a destination inside the text is refused
    assert!(!d.move_text(Pos::new(0, 0), Pos::new(1, 2), Pos::new(0, 3)));
    assert!(d.undo_once());
    assert!(d.undo_once());
    assert_eq!(d.plain_text(), "first\nsecond\nthird\nfourth");
    assert_eq!(d.paras[1].fmt.align, Align::Center);
    assert!(d.redo_once());
    assert_eq!(d.plain_text(), "second\nfirst\nthird\nfourth");
}

#[test]
fn undo_and_redo() {
    let mut env = Env::new();
    let mut d = WordDoc::new("WORD1.WPS".to_string());
    env.typ(&mut d, "hello world");
    assert!(env.ctrl(&mut d, Key::Char('z')));
    assert_eq!(d.plain_text(), "hello", "typing is undone a word at a time");
    env.ctrl(&mut d, Key::Char('z'));
    assert_eq!(d.plain_text(), "");
    env.ctrl(&mut d, Key::Char('y'));
    env.ctrl(&mut d, Key::Char('y'));
    assert_eq!(d.plain_text(), "hello world");
    assert_eq!(d.cur, Pos::new(0, 11));
    // deletion
    d.select_range(Pos::new(0, 0), Pos::new(0, 6));
    env.press(&mut d, Key::Delete);
    assert_eq!(d.plain_text(), "world");
    env.cmd(&mut d, cmd::UNDO);
    assert_eq!(d.plain_text(), "hello world");
    assert_eq!(d.sel(), Some((Pos::new(0, 0), Pos::new(0, 6))));
    // character format
    env.ctrl(&mut d, Key::Char('b'));
    assert!(d.paras[0].text[..6].iter().all(|c| c.st == ST_BOLD));
    assert_eq!(d.paras[0].text[6].st, 0);
    env.cmd(&mut d, cmd::UNDO);
    assert!(d.paras[0].text.iter().all(|c| c.st == 0));
    // paragraph format
    env.ctrl(&mut d, Key::Char('e'));
    assert_eq!(d.paras[0].fmt.align, Align::Center);
    env.cmd(&mut d, cmd::UNDO);
    assert_eq!(d.paras[0].fmt.align, Align::Left);
    // new paragraph
    d.move_to(Pos::new(0, 5), false);
    env.press(&mut d, Key::Enter);
    assert_eq!(d.plain_text(), "hello\n world");
    env.cmd(&mut d, cmd::UNDO);
    assert_eq!(d.plain_text(), "hello world");
    assert_eq!(d.paras.len(), 1);
    // replace
    let spec = SearchSpec::new("o", false, false);
    assert_eq!(d.replace_all(&spec, "0"), 2);
    assert_eq!(d.plain_text(), "hell0 w0rld");
    env.cmd(&mut d, cmd::UNDO);
    assert_eq!(d.plain_text(), "hello world");
    env.cmd(&mut d, cmd::REDO);
    assert_eq!(d.plain_text(), "hell0 w0rld");
    // nothing left to redo: the key is still used
    assert!(env.ctrl(&mut d, Key::Char('y')));
}

#[test]
fn character_and_paragraph_format_keys() {
    let mut env = Env::new();
    let mut d = WordDoc::new("WORD1.WPS".to_string());
    env.ctrl(&mut d, Key::Char('b'));
    env.typ(&mut d, "bold");
    env.ctrl(&mut d, Key::Char(' '));
    env.typ(&mut d, " plain ");
    env.ctrl(&mut d, Key::Char('u'));
    env.cmd(&mut d, cmd::ITALIC);
    env.typ(&mut d, "ui");
    let st: Vec<u8> = d.paras[0].text.iter().map(|c| c.st).collect();
    assert_eq!(&st[..4], &[ST_BOLD; 4]);
    assert_eq!(&st[4..11], &[0; 7]);
    assert_eq!(&st[11..], &[ST_UNDER | ST_ITALIC; 2]);
    // toggling a partly bold selection makes all of it bold, then plain
    env.cmd(&mut d, cmd::SELECT_ALL);
    env.cmd(&mut d, cmd::BOLD);
    assert!(d.paras[0].text.iter().all(|c| c.st & ST_BOLD != 0));
    env.cmd(&mut d, cmd::BOLD);
    assert!(d.paras[0].text.iter().all(|c| c.st & ST_BOLD == 0));
    env.cmd(&mut d, cmd::PLAIN);
    assert!(d.paras[0].text.iter().all(|c| c.st == 0));
    env.press(&mut d, Key::Esc);

    env.ctrl(&mut d, Key::Char('r'));
    assert_eq!(d.paras[0].fmt.align, Align::Right);
    env.ctrl(&mut d, Key::Char('j'));
    assert_eq!(d.paras[0].fmt.align, Align::Justified);
    env.ctrl(&mut d, Key::Char('l'));
    assert_eq!(d.paras[0].fmt.align, Align::Left);
    env.ctrl(&mut d, Key::Char('2'));
    assert_eq!(d.paras[0].fmt.spacing, 2.0);
    env.ctrl(&mut d, Key::Char('5'));
    assert_eq!(d.paras[0].fmt.spacing, 1.5);
    env.ctrl(&mut d, Key::Char('1'));
    assert_eq!(d.paras[0].fmt.spacing, 1.0);
    env.ctrl(&mut d, Key::Char('n'));
    env.ctrl(&mut d, Key::Char('n'));
    assert_eq!(d.paras[0].fmt.left, 1.0);
    env.ctrl(&mut d, Key::Char('m'));
    assert_eq!(d.paras[0].fmt.left, 0.5);
    env.ctrl(&mut d, Key::Char('t'));
    assert_eq!((d.paras[0].fmt.left, d.paras[0].fmt.first), (1.0, -0.5));
    env.ctrl(&mut d, Key::Char('g'));
    assert_eq!((d.paras[0].fmt.left, d.paras[0].fmt.first), (0.5, 0.0));
    env.ctrl(&mut d, Key::Char('o'));
    assert_eq!(d.paras[0].fmt.before, 1.0);
    env.ctrl(&mut d, Key::Char('o'));
    assert_eq!(d.paras[0].fmt.before, 0.0);
    env.cmd(&mut d, cmd::CENTER);
    env.ctrl(&mut d, Key::Char('x'));
    assert_eq!(d.paras[0].fmt, ParaFmt::default());
    // a new paragraph inherits the format and the style being typed
    env.cmd(&mut d, cmd::CENTER);
    env.ctrl(&mut d, Key::End);
    env.ctrl(&mut d, Key::Char('b'));
    env.typ(&mut d, "x\ny");
    assert_eq!(d.paras[1].fmt.align, Align::Center);
    assert_eq!(d.paras[1].text[0].st & ST_BOLD, ST_BOLD);
}

#[test]
fn paragraph_format_applies_to_selected_paragraphs() {
    let mut d = doc_with("a\nb\nc\nd");
    d.select_range(Pos::new(1, 0), Pos::new(3, 0));
    d.apply_para(|f| f.align = Align::Right);
    let al: Vec<Align> = d.paras.iter().map(|p| p.fmt.align).collect();
    assert_eq!(al, vec![Align::Left, Align::Right, Align::Right, Align::Left]);
}

#[test]
fn clipboard_copy_and_paste() {
    let mut env = Env::new();
    let mut d = doc_with("bold text\nsecond");
    d.paras[0].text[..4].iter_mut().for_each(|c| c.st = ST_BOLD);
    d.select_range(Pos::new(0, 0), Pos::new(0, 5));
    env.ctrl(&mut d, Key::Char('c'));
    assert_eq!(env.clip, "bold ");
    env.ctrl(&mut d, Key::End);
    env.ctrl(&mut d, Key::Char('v'));
    assert_eq!(d.plain_text(), "bold text\nsecondbold ");
    assert_eq!(d.paras[1].text[6].st, ST_BOLD, "our own copy keeps its styles");
    // text from another tool arrives as plain text, one paragraph per line
    env.clip = "x\ty\r\nz".to_string();
    env.ctrl(&mut d, Key::Char('v'));
    assert_eq!(d.plain_text(), "bold text\nsecondbold x\ty\nz");
    assert_eq!(d.paras.len(), 3);
    assert_eq!(d.cur, Pos::new(2, 1));
    // pasting over a selection replaces it; one undo brings it back
    d.select_range(Pos::new(0, 0), Pos::new(1, 6));
    env.ctrl(&mut d, Key::Char('v'));
    assert_eq!(d.plain_text(), "x\ty\nzbold x\ty\nz");
    assert!(d.undo_once());
    assert_eq!(d.plain_text(), "bold text\nsecondbold x\ty\nz");
    // shift+delete cuts
    d.select_range(Pos::new(0, 0), Pos::new(0, 5));
    env.shift(&mut d, Key::Delete);
    assert_eq!(env.clip, "bold ");
    assert!(d.plain_text().starts_with("text\n"));
}

#[test]
fn bookmarks_follow_edits() {
    let mut d = doc_with("alpha beta gamma\nsecond");
    d.cur = Pos::new(0, 6);
    d.set_bookmark("beta");
    d.cur = Pos::new(1, 3);
    d.set_bookmark("Mid Second");
    d.cur = Pos::new(0, 0);
    d.insert_text_chars(&chs(">> "));
    assert_eq!(d.bookmarks()[0], ("beta".to_string(), Pos::new(0, 9)));
    d.delete_range(Pos::new(0, 0), Pos::new(0, 3));
    assert_eq!(d.bookmarks()[0].1, Pos::new(0, 6));
    // splitting and joining paragraphs
    d.cur = Pos::new(0, 2);
    d.new_paragraph();
    assert_eq!(d.bookmarks()[0].1, Pos::new(1, 4));
    assert_eq!(d.bookmarks()[1].1, Pos::new(2, 3));
    d.cur = Pos::new(1, 0);
    d.backspace();
    assert_eq!(d.bookmarks()[0].1, Pos::new(0, 6));
    assert!(d.goto_target("MID SECOND"));
    assert_eq!(d.cur, Pos::new(1, 3));
    assert!(d.goto_target("beta"));
    assert_eq!(d.cur, Pos::new(0, 6));
    assert!(d.delete_bookmark("beta"));
    assert!(!d.goto_target("beta"));
}

// ---------------------------------------------------------------- search

#[test]
fn search_with_wildcard_and_options() {
    let mut d = doc_with("The cat sat on the mat.\nA cot, a cut and a Cat.");
    let spec = SearchSpec::new("c?t", false, false);
    assert!(d.search_next(&spec));
    assert_eq!(d.sel(), Some((Pos::new(0, 4), Pos::new(0, 7))));
    assert!(d.search_next(&spec));
    assert_eq!(d.sel(), Some((Pos::new(1, 2), Pos::new(1, 5))));
    assert!(d.search_next(&spec));
    assert!(d.search_next(&spec));
    assert_eq!(d.sel(), Some((Pos::new(1, 19), Pos::new(1, 22))));
    // wraps around once
    assert!(d.search_next(&spec));
    assert_eq!(d.sel(), Some((Pos::new(0, 4), Pos::new(0, 7))));
    // upper/lower case
    let spec = SearchSpec::new("Cat", false, true);
    d.move_to(Pos::new(0, 0), false);
    assert!(d.search_next(&spec));
    assert_eq!(d.sel().unwrap().0, Pos::new(1, 19));
    // whole word: "at" alone does not occur
    assert!(d.find_wrap(Pos::new(0, 0), &SearchSpec::new("at", false, false)).is_some());
    assert!(d.find_wrap(Pos::new(0, 0), &SearchSpec::new("at", true, false)).is_none());
    assert!(d.find_wrap(Pos::new(0, 0), &SearchSpec::new("the", true, true)).map(|m| m.0) == Some(Pos::new(0, 15)));
    // ^? is a real question mark
    let mut q = doc_with("why? because");
    assert!(q.search_next(&SearchSpec::new("y^?", false, false)));
    assert_eq!(q.sel(), Some((Pos::new(0, 2), Pos::new(0, 4))));
    assert!(!q.search_next(&SearchSpec::new("zzz", false, false)));
    assert!(!q.search_next(&SearchSpec::new("", false, false)));
}

#[test]
fn replace_all_with_wildcard() {
    let mut d = doc_with("The cat sat on the mat.\nA cot, a cut and a Cat.");
    d.paras[0].text[4].st = ST_BOLD;
    let n = d.replace_all(&SearchSpec::new("c?t", false, false), "horse");
    assert_eq!(n, 4);
    assert_eq!(d.plain_text(), "The horse sat on the mat.\nA horse, a horse and a horse.");
    // the replacement takes the style of the text it replaces
    assert!(d.paras[0].text[4..9].iter().all(|c| c.st == ST_BOLD));
    assert_eq!(d.paras[0].text[9].st, 0);
    assert!(d.undo_once());
    assert_eq!(d.plain_text(), "The cat sat on the mat.\nA cot, a cut and a Cat.");
    // a replacement that contains the search text does not loop
    assert_eq!(d.replace_all(&SearchSpec::new("a", false, true), "aa"), 7);
    assert_eq!(d.replace_all(&SearchSpec::new("nothing", false, true), "x"), 0);
}

#[test]
fn search_and_replace_dialogs() {
    let mut env = Env::new();
    let mut d = doc_with("The cat sat on the mat.\nA cot, a cut and a Cat.");
    env.draw(&mut d);
    // Search: type the text, Enter
    env.script_text("m?t");
    env.script(&[k(Key::Enter)]);
    env.cmd(&mut d, cmd::SEARCH);
    assert_eq!(d.sel(), Some((Pos::new(0, 19), Pos::new(0, 22))));
    // F7 repeats; nothing further, so it wraps to the same place
    env.press(&mut d, Key::F(7));
    assert_eq!(d.sel(), Some((Pos::new(0, 19), Pos::new(0, 22))));
    // not found shows a message
    env.script_text("zebra");
    env.script(&[k(Key::Enter), k(Key::Enter)]);
    env.cmd(&mut d, cmd::SEARCH);
    // Replace All: search text, TAB, replacement, Alt+A, then OK on the count
    d.move_to(Pos::new(0, 0), false);
    env.script_text("c?t");
    env.script(&[k(Key::Tab)]);
    env.script_text("dog");
    env.script(&[alt('a'), k(Key::Enter)]);
    env.cmd(&mut d, cmd::REPLACE);
    assert_eq!(d.plain_text(), "The dog sat on the mat.\nA dog, a dog and a dog.");
    env.cmd(&mut d, cmd::UNDO);
    // Replace one at a time: Yes, No, Yes, Cancel
    d.move_to(Pos::new(0, 0), false);
    env.script_text("c?t");
    env.script(&[k(Key::Tab)]);
    env.script_text("dog");
    env.script(&[alt('r'), k(Key::Char('y')), k(Key::Char('n')), k(Key::Char('y')), k(Key::Esc)]);
    env.cmd(&mut d, cmd::REPLACE);
    assert_eq!(d.plain_text(), "The dog sat on the mat.\nA cot, a dog and a Cat.");
}

// ---------------------------------------------------------------- files

fn temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("words-test-{}-{}", std::process::id(), name))
}

#[test]
fn native_round_trip() {
    let mut d = doc_with("Title line\nBody with \\ backslash and  two spaces \nthird\n\nlast");
    d.paras[0].fmt = ParaFmt { align: Align::Center, before: 1.0, after: 2.0, borders: B_TOP | B_BOTTOM, keep_next: true, ..ParaFmt::default() };
    d.paras[0].text[..5].iter_mut().for_each(|c| c.st = ST_BOLD | ST_UNDER);
    d.paras[0].text[6].st = ST_ITALIC | ST_STRIKE | ST_SUPER;
    d.paras[0].text[7].st = ST_SUB;
    d.paras[1].fmt = ParaFmt { align: Align::Justified, left: 0.5, first: -0.5, right: 1.25, spacing: 1.5, keep_together: true, ..ParaFmt::default() };
    d.paras[1].fmt.set_tab(TabStop { pos: 2.5, align: TabAlign::Decimal, leader: '.' });
    d.paras[1].fmt.set_tab(TabStop { pos: 1.0, align: TabAlign::Center, leader: ' ' });
    d.paras[1].fmt.set_tab(TabStop { pos: 4.0, align: TabAlign::Right, leader: '=' });
    d.paras[2].fmt.align = Align::Right;
    d.paras[2].fmt.borders = B_OUTLINE;
    d.cur = Pos::new(2, 5);
    for c in [TAB, LINE_BREAK, PAGE_BREAK, NBSP, CODE_PAGE, CODE_FILE, CODE_DATE, CODE_TIME, 'é', '«', '♦'] {
        d.insert_char_special(c);
    }
    d.set_footnote("A note with \\ and more");
    d.cur = Pos::new(1, 4);
    d.set_footnote("First note");
    d.set_bookmark("in body");
    d.cur = Pos::new(4, 2);
    d.set_bookmark("end");
    d.setup.left = 1.0;
    d.setup.right = 1.0;
    d.setup.top = 0.5;
    d.setup.first_page = 3;
    d.setup.header = "&lLeft&rRight".to_string();
    d.setup.footer = "- &p -".to_string();
    d.show_ruler = false;
    d.show_all = true;
    d.show_notes = true;
    d.wrap_screen = true;
    d.typing_replaces = true;
    d.default_tab = 0.75;
    d.update();
    assert!(d.dirty());

    let path = temp_path("roundtrip.wps");
    d.save(&path).unwrap();
    assert!(!d.dirty());
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.starts_with("WORKSHOP-WORD 1\n"));
    let l = WordDoc::load(&path).unwrap();
    std::fs::remove_file(&path).ok();
    assert_eq!(l.paras.len(), d.paras.len());
    for (a, b) in l.paras.iter().zip(d.paras.iter()) {
        assert_eq!(a, b);
    }
    assert_eq!(l.setup, d.setup);
    assert_eq!((l.show_ruler, l.show_all, l.show_notes, l.wrap_screen, l.typing_replaces), (false, true, true, true, true));
    assert_eq!(l.default_tab, 0.75);
    assert_eq!(l.cur, d.cur);
    assert_eq!(l.plain_text(), d.plain_text());
    assert_eq!(l.paras[1].notes, vec!["First note".to_string()]);
    assert_eq!(l.bookmarks().len(), 2);
    assert!(!l.dirty());
    assert_eq!(l.path(), Some(path.clone()));
    assert_eq!(l.kind(), common::DocKind::Word);
}

#[test]
fn native_loader_is_tolerant() {
    let mut d = WordDoc::new("X".to_string());
    crate::file::load_native(&mut d, "WORKSHOP-WORD 1\r\nnonsense line\r\nP align=Q left=abc spacing=-4 bogus\r\ntab x\r\ntab 99999 L\r\nS 2:1 99:2 zz\r\nT ab\\qcd\\\r\nT\r\nmark 99 far\r\nT tail");
    assert_eq!(d.plain_text(), "abqcd\\\n\ntail");
    assert_eq!(d.paras[0].fmt, ParaFmt { spacing: 0.5, ..ParaFmt::default() });
    assert_eq!(d.paras[0].text[0].st, 1);
    assert_eq!(d.paras[0].text[2].st, 2);
    assert_eq!(d.paras[2].marks, vec![("far".to_string(), 4)]);
    crate::file::load_native(&mut d, "");
    assert_eq!(d.paras.len(), 1);
}

#[test]
fn plain_text_files() {
    let path = temp_path("plain.txt");
    std::fs::write(&path, b"first line\r\nsecond\tline\r\n\r\nlast \x9c\r\n").unwrap();
    let d = WordDoc::load(&path).unwrap();
    std::fs::remove_file(&path).ok();
    assert_eq!(d.plain_text(), "first line\nsecond\tline\n\nlast £");
    assert_eq!(d.title(), path.file_name().unwrap().to_string_lossy());
    assert!(WordDoc::load(Path::new("/nonexistent/dir/file.wps")).is_err());
}

#[test]
fn wps_import_form_letter() {
    let p = Path::new("/tmp/mswx/d1/FORMLETR.WPS");
    if !p.exists() {
        return;
    }
    let bytes = std::fs::read(p).unwrap();
    // header fields as documented in wps.rs
    let u32_at = |o: usize| u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
    assert_eq!((u32_at(0x1A), u32_at(0x1E), u32_at(0x22), u32_at(0x26), u32_at(0x2A)), (0x100, 0x102, 0x10D, 0x53D, bytes.len() as u32));
    let d = WordDoc::load(p).unwrap();
    assert_eq!(d.title(), "FORMLETR.WPS");
    assert_eq!(d.paras[0].plain(), "Microsoft Corporation");
    assert!(d.paras[0].text.iter().all(|c| c.st == ST_BOLD), "the letterhead is bold");
    assert_eq!(d.paras[0].fmt.align, Align::Center);
    assert_eq!(d.paras[2].plain(), "Redmond, WA 98073-9717");
    let text = d.plain_text();
    assert!(text.contains("«Title» «First» «Last»"));
    assert!(text.contains("\n«City», «State»  «Zip»\n"));
    assert!(text.contains("Dear Customer:"));
    assert!(text.contains("sorted by last name, by state, by phone number, or by zip code."));
    assert!(text.trim_end().ends_with("Sincerely,"));
    assert!(!text.contains('\r') && !text.contains('\u{2}'));
    let body = d.paras.iter().find(|p| p.plain().starts_with("This template")).unwrap();
    assert!(body.text.iter().all(|c| c.st == 0));
    assert_eq!(body.fmt.align, Align::Left);
    // margins in twips: 720, 1440, 1872, 1728, 15840, 12240
    let s = &d.setup;
    assert_eq!((s.top, s.bottom, s.left, s.right, s.length, s.width), (0.5, 1.0, 1.3, 1.2, 11.0, 8.5));
    assert_eq!(s.text_cols(), 60);
    assert_eq!(s.header, "");
    assert_eq!(s.footer, "&cPage - &p");
    assert_eq!(s.first_page, 1);
    assert_eq!(d.page_info(), (1, 1));
}

#[test]
fn wps_import_labels_and_text_samples() {
    let p = Path::new("/tmp/mswx/d1/LABEL.WPS");
    if p.exists() {
        // no header or footer paragraphs: both starts are FFFFFFFF, the body follows at 0x100
        let b = std::fs::read(p).unwrap();
        let u32_at = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        assert_eq!((u32_at(0x1A), u32_at(0x1E), u32_at(0x22), u32_at(0x26), u32_at(0x2A)), (0xFFFF_FFFF, 0xFFFF_FFFF, 0x100, 0x132, b.len() as u32));
        let d = WordDoc::load(p).unwrap();
        assert_eq!(d.plain_text(), "«First» «Last»\n«Street»\n«City», «State»  «Zip»");
        assert_eq!((d.setup.left, d.setup.right), (0.25, 0.25));
        assert_eq!((d.setup.header.as_str(), d.setup.footer.as_str()), ("", ""));
        assert_eq!(d.paras[0].fmt.left, 0.25);
        assert_eq!(d.paras[0].fmt.before, 1.0);
        assert_eq!(d.paras[1].fmt.before, 0.0);
    }
    // these two carry the .WPS name but are plain DOS text
    let p = Path::new("/tmp/mswx/d1/COUNTRY.WPS");
    if p.exists() {
        let d = WordDoc::load(p).unwrap();
        assert!(d.paras[0].plain().starts_with("In addition to using the correct date"));
        assert!(d.plain_text().contains("DM        $     £"));
    }
    let p = Path::new("/tmp/mswx/d1/README.WPS");
    if p.exists() {
        let d = WordDoc::load(p).unwrap();
        assert!(d.paras[0].plain().starts_with("This document covers topics not included"));
        assert_eq!(d.paras.len(), 225);
        assert!(d.page_info().1 >= 4);
    }
}

#[test]
fn wps_import_never_panics() {
    assert!(wps::import(&[]).is_err());
    assert!(wps::import(&[1, 0xFE, 0, 0]).is_err());
    let mut junk = vec![0xFFu8; 0x400];
    junk[0] = 1;
    junk[1] = 0xFE;
    assert!(wps::import(&junk).is_ok());
    let p = Path::new("/tmp/mswx/d1/FORMLETR.WPS");
    if !p.exists() {
        return;
    }
    let bytes = std::fs::read(p).unwrap();
    for n in (0..bytes.len()).step_by(7) {
        let _ = wps::import(&bytes[..n]);
    }
    // corrupt every header byte and every format page byte in turn
    let mut seed = 12345u32;
    for i in (0..0x100).chain(0x580..bytes.len()) {
        let mut b = bytes.clone();
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        b[i] = (seed >> 24) as u8;
        if let Ok(imp) = wps::import(&b) {
            assert!(!imp.paras.is_empty());
        }
        b[i] = 0xFF;
        let _ = wps::import(&b);
    }
    let path = temp_path("bad.wps");
    std::fs::write(&path, [1u8, 0xFE, 3]).unwrap();
    assert!(WordDoc::load(&path).is_err());
    std::fs::remove_file(&path).ok();
}

// ---------------------------------------------------------------- screen

#[test]
fn ui_typing_shows_on_screen() {
    let mut env = Env::new();
    let mut d = WordDoc::new("WORD1.WPS".to_string());
    env.typ(&mut d, "Hello ");
    env.ctrl(&mut d, Key::Char('b'));
    env.typ(&mut d, "World");
    env.draw(&mut d);
    let t = env.ui.theme.clone();
    // window title on the frame, ruler below it
    assert!(env.row(1).contains(" WORD1.WPS "));
    let ruler = env.row(2);
    assert_eq!(ruler.chars().nth(TX as usize), Some('['));
    assert_eq!(ruler.chars().nth(TX as usize + 10), Some('1'));
    assert_eq!(ruler.chars().nth(TX as usize + 50), Some('5'));
    assert_eq!(ruler.chars().nth(TX as usize + 60), Some(']'));
    assert_eq!(ruler.chars().nth(TX as usize + 5), Some('·'));
    assert_eq!(env.ui.screen.get(TX, 2).st, t.ruler);
    // the text, with the page mark in the margin and the end mark below
    let row: String = env.row(TY).chars().skip(TX as usize).take(11).collect();
    assert_eq!(row, "Hello World");
    assert_eq!(env.ui.screen.get(TX - 2, TY).ch, ' ');
    assert_eq!(env.ui.screen.get(TX, TY + 1).ch, '♦');
    let plain = env.ui.screen.get(TX, TY);
    assert_eq!((plain.ch, plain.st), ('H', t.text));
    let bold = env.ui.screen.get(TX + 6, TY);
    let bold_text = common::styled(t.text, t.text, true, false, false);
    let bold_sel = common::styled(t.text_sel, t.text, true, false, false);
    assert_eq!((bold.ch, bold.st), ('W', bold_text));
    assert!(bold.st.attr & tui::BOLD != 0 && bold_sel.attr & tui::BOLD != 0);
    assert_eq!((bold_sel.fg != t.text.fg || bold_sel.bg != t.text.bg, bold_sel.bg), (true, t.text_sel.bg));
    assert_eq!(env.ui.screen.cursor, Some((TX + 11, TY)));
    // scroll bars on the frame
    assert_eq!(env.ui.screen.get(79, 3).ch, '↑');
    assert_eq!(env.ui.screen.get(79, 22).ch, '↓');
    assert_eq!(env.ui.screen.get(1, 23).ch, '←');
    assert_eq!(env.ui.screen.get(78, 23).ch, '→');
    // selection colours
    env.shift(&mut d, Key::Left);
    env.shift(&mut d, Key::Left);
    env.draw(&mut d);
    assert_eq!(env.ui.screen.get(TX + 10, TY).st, bold_sel);
    assert_eq!(env.ui.screen.get(TX + 9, TY).st, bold_sel);
    assert_eq!(env.ui.screen.get(TX + 8, TY).st, bold_text);
    // plain selected text uses the theme's selection colours as they are
    env.ctrl(&mut d, Key::Home);
    env.shift(&mut d, Key::Right);
    env.draw(&mut d);
    assert_eq!(env.ui.screen.get(TX, TY).st, t.text_sel);
    assert_eq!(env.ui.screen.get(TX + 1, TY).st, t.text);
    // an inactive window leaves the cursor alone
    env.ui.screen.cursor = None;
    d.draw(&mut env.ui, AREA, false);
    assert_eq!(env.ui.screen.cursor, None);
}

#[test]
fn ui_show_all_characters_and_marks() {
    let mut env = Env::new();
    let mut d = WordDoc::new("WORD1.WPS".to_string());
    env.typ(&mut d, "a b");
    env.press(&mut d, Key::Tab);
    env.typ(&mut d, "c");
    env.shift(&mut d, Key::Enter);
    env.typ(&mut d, "d\n");
    env.cmd(&mut d, cmd::INSERT_SPECIAL + 1000); // unknown commands are ignored
    d.insert_special(3);
    d.insert_special(2);
    env.ctrl(&mut d, Key::Enter);
    env.typ(&mut d, "e");
    env.draw(&mut d);
    let cell = |x: i32, y: i32| env.ui.screen.get(TX + x, TY + y).ch;
    assert_eq!((cell(0, 0), cell(1, 0), cell(2, 0), cell(3, 0), cell(5, 0)), ('a', ' ', 'b', ' ', 'c'));
    let line2: String = env.row(TY + 2).chars().skip(TX as usize).take(7).collect();
    assert_eq!(line2, "*page* ");
    // the manual page break is a dotted line across the window, and starts a page
    assert!(env.row(TY + 3).chars().skip(TX as usize).take(76).all(|c| c == '·'));
    assert_eq!(env.ui.screen.get(TX - 2, TY + 4).ch, '»');
    assert_eq!(cell(0, 4), 'e');
    assert_eq!(cell(0, 5), '♦');
    assert_eq!(d.status(), "Pg 2/2");
    env.cmd(&mut d, cmd::SHOW_ALL);
    env.draw(&mut d);
    let cell = |x: i32, y: i32| env.ui.screen.get(TX + x, TY + y).ch;
    assert_eq!((cell(1, 0), cell(3, 0), cell(6, 0)), ('·', '→', '↓'));
    assert_eq!((cell(0, 1), cell(1, 1)), ('d', '¶'));
    assert_eq!(cell(6, 2), '°');
    assert_eq!(cell(1, 4), '¶');
    // hiding the ruler moves the text up one row
    env.cmd(&mut d, cmd::SHOW_RULER);
    env.draw(&mut d);
    assert_eq!(env.ui.screen.get(TX, TY - 1).ch, 'a');
}

#[test]
fn ui_ruler_shows_indents_and_tabs() {
    let mut env = Env::new();
    let mut d = doc_with("text");
    d.paras[0].fmt = ParaFmt { left: 1.0, first: -0.5, right: 0.5, ..ParaFmt::default() };
    d.paras[0].fmt.set_tab(TabStop { pos: 2.0, align: TabAlign::Decimal, leader: ' ' });
    d.paras[0].fmt.set_tab(TabStop { pos: 3.2, align: TabAlign::Right, leader: ' ' });
    d.relayout_all();
    env.draw(&mut d);
    let ruler: Vec<char> = env.row(2).chars().skip(TX as usize).collect();
    assert_eq!(ruler[10], '[');
    assert_eq!(ruler[5], '|');
    assert_eq!(ruler[20], 'D');
    assert_eq!(ruler[32], 'R');
    assert_eq!(ruler[55], ']');
    assert_eq!(ruler[30], '3');
    assert_eq!(env.ui.screen.get(TX + 5, TY).ch, 't');
}

#[test]
fn ui_justified_and_bordered_text() {
    let mut env = Env::new();
    let mut d = doc_with(&format!("{}\nboxed", LONG));
    d.paras[0].fmt.align = Align::Justified;
    d.paras[1].fmt.borders = B_OUTLINE;
    d.relayout_all();
    env.draw(&mut d);
    let first: String = env.row(TY).chars().skip(TX as usize).take(60).collect();
    assert!(first.starts_with("The") && !first.ends_with(' '), "justified line reaches column 60: {:?}", first);
    let rows = d.lay(0).lines.len() as i32;
    assert_eq!(env.ui.screen.get(TX, TY + rows).ch, '┌');
    assert_eq!(env.ui.screen.get(TX + 59, TY + rows).ch, '┐');
    assert_eq!(env.ui.screen.get(TX, TY + rows + 1).ch, '│');
    assert_eq!(env.ui.screen.get(TX + 2, TY + rows + 1).ch, 'b');
    assert_eq!(env.ui.screen.get(TX + 59, TY + rows + 2).ch, '┘');
}

#[test]
fn ui_wrap_for_screen() {
    let mut env = Env::new();
    let mut d = doc_with(&"word ".repeat(40));
    env.draw(&mut d);
    assert_eq!(d.lay(0).lines.len(), 4);
    env.cmd(&mut d, cmd::WRAP_SCREEN);
    env.draw(&mut d);
    assert_eq!(d.wrap_width(), 75);
    assert_eq!(d.lay(0).lines.len(), 3);
    let first: String = env.row(TY).chars().skip(TX as usize).take(76).collect();
    assert_eq!(first.trim_end().len(), 74);
    // narrow window: the text follows it
    d.draw(&mut env.ui, Rect::new(0, 1, 40, 12), true);
    assert_eq!(d.wrap_width(), 35);
    assert_eq!(d.lay(0).lines.len(), 6);
}

#[test]
fn ui_mouse_click_drag_and_wheel() {
    let mut env = Env::new();
    let text: Vec<String> = (0..100).map(|i| format!("Line number {}", i)).collect();
    let mut d = doc_with(&text.join("\n"));
    env.draw(&mut d);
    env.mouse(&mut d, TX + 5, TY + 2, MouseKind::Down);
    assert_eq!(d.cur, Pos::new(2, 5));
    assert_eq!(d.sel(), None);
    env.mouse(&mut d, TX + 3, TY + 4, MouseKind::Drag);
    env.mouse(&mut d, TX + 3, TY + 4, MouseKind::Up);
    assert_eq!(d.sel(), Some((Pos::new(2, 5), Pos::new(4, 3))));
    // a click past the end of a line lands at its end
    env.mouse(&mut d, TX + 60, TY, MouseKind::Down);
    env.mouse(&mut d, TX + 60, TY, MouseKind::Up);
    assert_eq!(d.cur, Pos::new(0, 13));
    // the wheel scrolls the view but not the cursor
    env.mouse(&mut d, TX, TY, MouseKind::ScrollDown);
    env.draw(&mut d);
    assert_eq!(d.top, 3);
    assert_eq!(d.cur, Pos::new(0, 13));
    assert!(env.row(TY).contains("Line number 3"));
    assert_eq!(env.ui.screen.cursor, None);
    env.mouse(&mut d, TX, TY, MouseKind::ScrollUp);
    assert_eq!(d.top, 0);
    // scroll bar arrows
    env.mouse(&mut d, 79, 22, MouseKind::Down);
    assert_eq!(d.top, 1);
    env.mouse(&mut d, 79, 3, MouseKind::Down);
    assert_eq!(d.top, 0);
    // double click selects a word
    let mut ctx = Ctx { settings: &mut env.settings, clipboard: &mut env.clip };
    d.on_mouse(&mut env.ui, MouseEvent { x: TX + 6, y: TY + 1, kind: MouseKind::Down, double: true }, AREA, &mut ctx);
    assert_eq!(d.sel(), Some((Pos::new(1, 5), Pos::new(1, 11))));
}

#[test]
fn ui_small_and_odd_window_sizes() {
    let mut env = Env::new();
    let mut d = doc_with(LONG);
    for (w, h) in [(0, 0), (1, 1), (3, 3), (5, 4), (6, 5), (20, 6), (200, 60)] {
        d.draw(&mut env.ui, Rect::new(0, 0, w, h), true);
        env.press(&mut d, Key::PgDn);
        env.press(&mut d, Key::PgUp);
        env.ctrl(&mut d, Key::PgDn);
        env.mouse(&mut d, 2, 2, MouseKind::Down);
    }
    let mut big = Ui::new_headless(132, 50, None);
    d.draw(&mut big, Rect::new(0, 1, 132, 48), true);
    assert_eq!(d.win_rows, 45);
    assert_eq!(d.win_cols, 128);
}

// ---------------------------------------------------------------- dialogs

#[test]
fn menus_follow_the_original() {
    let d = doc_with("x");
    let menus = d.menus();
    let titles: Vec<String> = menus.iter().map(|m| tui::strip_hot(&m.title)).collect();
    assert_eq!(titles, ["Edit", "Print", "Select", "Format", "Options"]);
    // Alt+F, Alt+W and Alt+H belong to the shell's File, Window and Help menus
    let hot: Vec<char> = menus.iter().filter_map(|m| tui::hot_char(&m.title)).collect();
    assert_eq!(hot, ['e', 'p', 's', 't', 'o']);
    let names = |i: usize| -> Vec<String> { menus[i].items.iter().map(|it| if it.sep { "|".to_string() } else { tui::strip_hot(&it.label) }).collect() };
    assert_eq!(names(0), ["Undo", "|", "Move", "Copy", "Copy Special...", "Delete", "Insert Special...", "Insert Field...", "Insert Chart...", "|", "Footnote...", "|", "Bookmark Name..."]);
    assert_eq!(names(1), ["Print...", "Page Setup & Margins...", "Preview...", "Print Form Letters...", "Print Labels...", "|", "Insert Page Break", "Headers & Footers...", "|", "Printer Setup..."]);
    assert_eq!(names(2), ["Text", "All", "Go To...", "|", "Search...", "Replace..."]);
    assert_eq!(
        names(3),
        ["Plain Text", "Bold", "Underline", "Italic", "|", "Font & Style...", "|", "Normal Paragraph", "Left", "Center", "Right", "Justified", "Single Space", "Double Space", "|", "Indents & Spacing...", "Tabs...", "Borders..."]
    );
    let common = common::common_options();
    let opt = names(4);
    for (i, c) in common.iter().enumerate() {
        assert_eq!(opt[i], tui::strip_hot(&c.label));
        assert_eq!(menus[4].items[i].cmd, c.cmd);
    }
    assert_eq!(opt[common.len()..], ["|", "Show Ruler", "Show All Characters", "Show Footnotes", "Wrap For Screen", "Typing Replaces Selection", "|", "Check Spelling...", "Thesaurus...", "|", "Paginate Now"]);
    for m in &menus {
        let mut seen = Vec::new();
        for it in m.items.iter().filter(|it| !it.sep) {
            let h = tui::hot_char(&it.label).expect("every item has a hot letter");
            assert!(!seen.contains(&h), "hot letter {} used twice in {}", h, m.title);
            seen.push(h);
            assert!(!it.hint.is_empty());
            if !common.iter().any(|c| c.cmd == it.cmd) {
                assert!(it.cmd >= common::CMD_DOC_BASE);
            }
        }
    }
    let item = |label: &str| menus.iter().flat_map(|m| m.items.iter()).find(|it| tui::strip_hot(&it.label) == label).unwrap().clone();
    for off in ["Insert Field...", "Insert Chart...", "Print Form Letters...", "Print Labels...", "Printer Setup...", "Thesaurus..."] {
        assert!(!item(off).enabled, "{} must be disabled", off);
    }
    // check marks follow the state at the cursor
    assert!(item("Show Ruler").checked && !item("Show All Characters").checked);
    assert!(item("Plain Text").checked && item("Left").checked && item("Single Space").checked && item("Normal Paragraph").checked);
    assert!(!item("Move").enabled && !item("Undo").enabled);
    let mut d = d;
    d.paras[0].text[0].st = ST_BOLD | ST_ITALIC;
    d.paras[0].fmt.align = Align::Justified;
    d.paras[0].fmt.spacing = 2.0;
    d.select_range(Pos::new(0, 0), Pos::new(0, 1));
    let menus = d.menus();
    let item = |label: &str| menus.iter().flat_map(|m| m.items.iter()).find(|it| tui::strip_hot(&it.label) == label).unwrap().clone();
    assert!(item("Bold").checked && item("Italic").checked && !item("Underline").checked && !item("Plain Text").checked);
    assert!(item("Justified").checked && !item("Left").checked && item("Double Space").checked && !item("Normal Paragraph").checked);
    assert!(item("Move").enabled && item("Copy").enabled && item("Copy Special...").enabled);
}

#[test]
fn insert_special_dialog() {
    let mut env = Env::new();
    let mut d = doc_with("ab");
    d.cur = Pos::new(0, 1);
    env.script(&[k(Key::Down), k(Key::Down), k(Key::Down), k(Key::Enter)]);
    env.cmd(&mut d, cmd::INSERT_SPECIAL);
    assert_eq!(d.paras[0].text[1].c, CODE_PAGE);
    assert_eq!(d.plain_text(), "a*page*b");
    // hot letter picks an entry directly: Print file
    env.script(&[k(Key::Char('f')), k(Key::Enter)]);
    env.cmd(&mut d, cmd::INSERT_SPECIAL);
    assert_eq!(d.paras[0].text[2].c, CODE_FILE);
    // cancelled
    env.script(&[k(Key::Esc)]);
    env.cmd(&mut d, cmd::INSERT_SPECIAL);
    assert_eq!(d.paras[0].len(), 4);
    // current date is ordinary text
    d.insert_special(7);
    assert!(d.plain_text().contains('/'));
    // the Print menu's page break
    env.cmd(&mut d, cmd::PAGE_BREAK);
    assert!(d.paras[0].text.iter().any(|c| c.c == PAGE_BREAK));
}

#[test]
fn font_and_style_dialog() {
    let mut env = Env::new();
    let mut d = doc_with("word");
    d.select_range(Pos::new(0, 0), Pos::new(0, 4));
    // Bold has the focus: space checks it; Alt+S strikethrough; Alt+P superscript
    env.script(&[k(Key::Char(' ')), alt('s'), alt('p'), k(Key::Enter)]);
    env.cmd(&mut d, cmd::FONT);
    assert!(d.paras[0].text.iter().all(|c| c.st == ST_BOLD | ST_STRIKE | ST_SUPER));
    env.script(&[k(Key::Esc)]);
    env.cmd(&mut d, cmd::FONT);
    assert!(d.paras[0].text.iter().all(|c| c.st == ST_BOLD | ST_STRIKE | ST_SUPER));
    // without a selection the style applies to what is typed next
    d.move_to(Pos::new(0, 4), false);
    env.script(&[k(Key::Char(' ')), alt('s'), alt('n'), alt('u'), k(Key::Enter)]);
    env.cmd(&mut d, cmd::FONT);
    env.typ(&mut d, "x");
    assert_eq!(d.paras[0].text[4].st, ST_UNDER);
}

#[test]
fn indents_and_spacing_dialog() {
    let mut env = Env::new();
    let mut d = doc_with("one\ntwo\nthree");
    d.paras[1].fmt.right = 0.5;
    d.select_range(Pos::new(0, 0), Pos::new(1, 2));
    // left indent 1", first line -0.5", line spacing 2, justified, keep with next
    env.script_text("1");
    env.script(&[k(Key::Tab)]);
    env.script_text("-0.5\"");
    env.script(&[k(Key::Tab), k(Key::Tab)]);
    env.script_text("2");
    env.script(&[alt('j'), alt('k'), k(Key::Enter)]);
    env.cmd(&mut d, cmd::INDENTS);
    for p in 0..2 {
        let f = &d.paras[p].fmt;
        assert_eq!((f.left, f.first, f.spacing, f.align, f.keep_next), (1.0, -0.5, 2.0, Align::Justified, true));
    }
    assert_eq!(d.paras[1].fmt.right, 0.5, "settings that were not changed are left alone");
    assert_eq!(d.paras[2].fmt, ParaFmt::default());
    // an invalid measurement is refused with a message, then the dialog comes back
    env.script_text("abc");
    env.script(&[k(Key::Enter), k(Key::Enter), k(Key::Esc)]);
    env.cmd(&mut d, cmd::INDENTS);
    assert_eq!(d.paras[0].fmt.left, 1.0);
    // lengths use the unit chosen in the settings
    env.settings.units = common::Units::Centimeters;
    env.script_text("5.08");
    env.script(&[k(Key::Enter)]);
    env.cmd(&mut d, cmd::INDENTS);
    assert!((d.paras[0].fmt.left - 2.0).abs() < 1e-9);
    assert!(d.undo_once());
    assert_eq!(d.paras[0].fmt.left, 1.0);
}

#[test]
fn tabs_and_borders_dialogs() {
    let mut env = Env::new();
    let mut d = doc_with("a\tb");
    // insert a right-aligned stop at 2" with dot leader and a plain one at 3", then Done
    env.script_text("2");
    env.script(&[alt('r'), alt('1'), alt('i')]);
    env.script_text("3");
    env.script(&[alt('l'), alt('n'), alt('i'), alt('o')]);
    env.cmd(&mut d, cmd::TABS);
    assert_eq!(
        d.paras[0].fmt.tabs,
        vec![TabStop { pos: 2.0, align: TabAlign::Right, leader: '.' }, TabStop { pos: 3.0, align: TabAlign::Left, leader: ' ' }]
    );
    d.update();
    assert_eq!(d.lay(0).lines[0].xs[2], 19);
    // delete the stop at 3", change the default spacing
    env.script_text("3");
    env.script(&[alt('e'), alt('f')]);
    env.script_text("1");
    env.script(&[k(Key::Enter), alt('o')]);
    env.cmd(&mut d, cmd::TABS);
    assert_eq!(d.paras[0].fmt.tabs.len(), 1);
    assert_eq!(d.default_tab, 1.0);
    // delete all, but cancel: nothing changes
    env.script(&[alt('a'), k(Key::Esc)]);
    env.cmd(&mut d, cmd::TABS);
    assert_eq!(d.paras[0].fmt.tabs.len(), 1);
    env.script(&[alt('a'), alt('o')]);
    env.cmd(&mut d, cmd::TABS);
    assert!(d.paras[0].fmt.tabs.is_empty());
    d.update();
    assert_eq!(d.lay(0).lines[0].xs[2], 10);

    env.script(&[k(Key::Char(' ')), k(Key::Enter)]);
    env.cmd(&mut d, cmd::BORDERS);
    assert_eq!(d.paras[0].fmt.borders, B_OUTLINE);
    env.script(&[alt('t'), alt('l'), k(Key::Enter)]);
    env.cmd(&mut d, cmd::BORDERS);
    assert_eq!(d.paras[0].fmt.borders, B_BOTTOM | B_RIGHT);
}

#[test]
fn goto_and_bookmark_dialogs() {
    let mut env = Env::new();
    let text: Vec<String> = (0..120).map(|i| format!("Line {}", i)).collect();
    let mut d = doc_with(&text.join("\n"));
    d.cur = Pos::new(70, 2);
    env.script_text("spot");
    env.script(&[k(Key::Enter)]);
    env.cmd(&mut d, cmd::BOOKMARK);
    assert_eq!(d.bookmarks(), vec![("spot".to_string(), Pos::new(70, 2))]);
    d.move_to(Pos::new(0, 0), false);
    // F5, name, Enter
    env.script_text("spot");
    env.script(&[k(Key::Enter)]);
    env.press(&mut d, Key::F(5));
    assert_eq!(d.cur, Pos::new(70, 2));
    // pick from the list instead of typing
    d.move_to(Pos::new(0, 0), false);
    env.script(&[k(Key::Tab), k(Key::Enter)]);
    env.cmd(&mut d, cmd::GOTO);
    assert_eq!(d.cur, Pos::new(70, 2));
    // a page number
    env.script_text("3");
    env.script(&[k(Key::Enter)]);
    env.cmd(&mut d, cmd::GOTO);
    assert_eq!(d.cur, Pos::new(108, 0));
    // unknown target: message, then back
    env.script_text("nowhere");
    env.script(&[k(Key::Enter), k(Key::Enter)]);
    env.cmd(&mut d, cmd::GOTO);
    assert_eq!(d.cur, Pos::new(108, 0));
    // delete the bookmark from its dialog
    env.script_text("spot");
    env.script(&[alt('d')]);
    env.cmd(&mut d, cmd::BOOKMARK);
    assert!(d.bookmarks().is_empty());
}

#[test]
fn copy_special_copies_formats() {
    let mut env = Env::new();
    let mut d = doc_with("styled source\nplain target here");
    d.paras[0].text.iter_mut().for_each(|c| c.st = ST_BOLD | ST_ITALIC);
    d.paras[0].fmt = ParaFmt { align: Align::Center, left: 0.5, ..ParaFmt::default() };
    // character format onto a selected destination
    d.select_range(Pos::new(0, 0), Pos::new(0, 6));
    env.cmd(&mut d, cmd::COPY_SPECIAL);
    assert!(d.pending.is_some());
    d.move_to(Pos::new(1, 6), false);
    for _ in 0..6 {
        env.shift(&mut d, Key::Right);
    }
    env.script(&[k(Key::Enter)]);
    env.press(&mut d, Key::Enter);
    assert!(d.pending.is_none());
    let st: Vec<u8> = d.paras[1].text.iter().map(|c| c.st).collect();
    assert!(st[6..12].iter().all(|&s| s == ST_BOLD | ST_ITALIC));
    assert!(st[..6].iter().all(|&s| s == 0) && st[12..].iter().all(|&s| s == 0));
    assert_eq!(d.paras[1].fmt, ParaFmt::default());
    // paragraph format
    d.select_range(Pos::new(0, 0), Pos::new(0, 6));
    env.cmd(&mut d, cmd::COPY_SPECIAL);
    d.move_to(Pos::new(1, 0), false);
    env.script(&[k(Key::Down), k(Key::Enter)]);
    env.press(&mut d, Key::Enter);
    assert_eq!(d.paras[1].fmt, d.paras[0].fmt);
    assert_eq!(d.plain_text(), "styled source\nplain target here");
}

#[test]
fn footnotes() {
    let mut env = Env::new();
    let mut d = doc_with("Fact one. Fact two.\nMore text");
    d.cur = Pos::new(0, 9);
    env.script_text("See the first source");
    env.script(&[k(Key::Enter)]);
    env.cmd(&mut d, cmd::FOOTNOTE);
    d.cur = Pos::new(0, 20);
    d.set_footnote("Second source");
    assert_eq!(d.paras[0].notes, vec!["See the first source".to_string(), "Second source".to_string()]);
    assert_eq!(d.plain_text(), "Fact one. Fact two.\nMore text");
    // on screen: a mark, or the text in line when Show Footnotes is on
    env.draw(&mut d);
    assert_eq!(env.ui.screen.get(TX + 9, TY).ch, '*');
    env.cmd(&mut d, cmd::SHOW_FOOTNOTES);
    env.draw(&mut d);
    assert!(env.row(TY).contains("Fact one.[See the first source] Fact two.[Second source]"));
    // changing the note under the cursor
    d.cur = Pos::new(0, 10);
    env.script_text("Changed");
    env.script(&[k(Key::Enter)]);
    env.cmd(&mut d, cmd::FOOTNOTE);
    assert_eq!(d.paras[0].notes[0], "Changed");
    // deleting the mark removes its note; splitting keeps notes with their marks
    d.cur = Pos::new(0, 16);
    d.new_paragraph();
    assert_eq!((d.paras[0].notes.len(), d.paras[1].notes.len()), (1, 1));
    assert_eq!(d.paras[1].notes[0], "Second source");
    d.delete_range(Pos::new(0, 9), Pos::new(0, 10));
    assert!(d.paras[0].notes.is_empty());
    assert!(d.undo_once());
    assert_eq!(d.paras[0].notes, vec!["Changed".to_string()]);
    // printing numbers the references and lists the notes at the end
    let lines = d.page_lines();
    assert_eq!(lines[0], "Fact one.[1] Fact");
    assert_eq!(lines[1], "two.[2]");
    let tail: Vec<&str> = lines.iter().rev().take(2).map(|s| s.as_str()).collect();
    assert_eq!(tail, ["[2] Second source", "[1] Changed"]);
}

#[test]
fn spelling_check() {
    let mut env = Env::new();
    let dict = temp_path("dict.txt");
    std::fs::write(&dict, "the\ncat\nsat\non\nmat\nMonday\n").unwrap();
    let mut d = doc_with("Teh cat sat on the matt on Monday.\nThe cat's zzzq zzzq 36th.");
    env.draw(&mut d);
    // "Teh": type the correction; "matt": take the suggestion from the list; "zzzq": skip (asked once)
    env.script_text("The");
    env.script(&[k(Key::Enter)]);
    env.script(&[alt('g'), k(Key::Enter)]);
    env.script(&[alt('s')]);
    env.script(&[k(Key::Enter)]);
    d.check_spelling(&mut env.ui, &dict);
    assert_eq!(d.plain_text(), "The cat sat on the mat on Monday.\nThe cat's zzzq zzzq 36th.");
    // cancelling stops at once, without the closing message
    d.paras[0].text[0].c = 'Q';
    d.paras[0].lay = None;
    env.script(&[k(Key::Esc)]);
    d.check_spelling(&mut env.ui, &dict);
    std::fs::remove_file(&dict).ok();
    // no dictionary: just a message
    env.script(&[k(Key::Enter)]);
    d.check_spelling(&mut env.ui, Path::new("/nonexistent/dict/words"));
    assert!(d.plain_text().starts_with("Qhe cat"));
}

// ---------------------------------------------------------------- printing

#[test]
fn page_lines_for_printing() {
    let mut d = doc_with("Title\nLeft text\nRight\none\ttwo");
    d.title = "REPORT.WPS".to_string();
    d.paras[0].fmt = ParaFmt { align: Align::Center, after: 1.0, ..ParaFmt::default() };
    d.paras[1].fmt = ParaFmt { left: 0.5, spacing: 2.0, ..ParaFmt::default() };
    d.paras[2].fmt.align = Align::Right;
    d.paras[3].fmt.set_tab(TabStop { pos: 2.0, align: TabAlign::Left, leader: '.' });
    d.cur = d.doc_end();
    d.new_paragraph();
    d.insert_char_special(PAGE_BREAK);
    for c in "Page ".chars() {
        d.insert_text_chars(&[Ch { c, st: 0 }]);
    }
    d.insert_char_special(CODE_PAGE);
    d.insert_text_chars(&chs(" of "));
    d.insert_char_special(CODE_FILE);
    d.update();
    let lines = d.page_lines();
    assert_eq!(lines[0], format!("{}Title", " ".repeat(27)));
    assert_eq!(lines[1], "");
    assert_eq!(lines[2], "     Left text");
    assert_eq!(lines[3], "");
    assert_eq!(lines[4], format!("{}Right", " ".repeat(55)));
    assert_eq!(lines[5], "one.................two");
    assert_eq!(lines[6], "\x0c");
    assert_eq!(lines[7], "Page 2 of REPORT.WPS");
    assert_eq!(lines.len(), 8);
    let pages = common::print::paginate(&lines, &d.setup, &d.title);
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[0].len(), 66);
    assert_eq!(pages[0][6], format!("{}{}Title", " ".repeat(13), " ".repeat(27)));
    assert!(pages[1][6].ends_with("Page 2 of REPORT.WPS"));
    assert_eq!(d.page_info().1, 2);
    // automatic breaks need no form feed: the common paginator counts the lines
    let text: Vec<String> = (0..120).map(|i| format!("Line {}", i)).collect();
    let d = doc_with(&text.join("\n"));
    let lines = d.page_lines();
    assert_eq!(lines.len(), 120);
    assert_eq!(common::print::paginate(&lines, &d.setup, "X").len(), d.page_info().1);
}

#[test]
fn print_and_page_setup_commands() {
    let mut env = Env::new();
    let mut d = doc_with(LONG);
    env.draw(&mut d);
    assert_eq!(d.lay(0).lines.len(), 3);
    // Page Setup: left margin 2.3" leaves 50 columns
    env.script(&[alt('e')]);
    env.script_text("2.3");
    env.script(&[k(Key::Enter)]);
    env.cmd(&mut d, cmd::PAGE_SETUP);
    assert_eq!(d.setup.text_cols(), 50);
    assert!(d.dirty());
    env.draw(&mut d);
    assert_eq!(env.row(2).chars().nth(TX as usize + 50), Some(']'));
    assert!(d.lay(0).lines.iter().all(|l| l.end_x() <= 51));
    // Headers & Footers
    env.script_text("My header");
    env.script(&[k(Key::Enter)]);
    env.cmd(&mut d, cmd::HEADERS);
    assert_eq!(d.setup.header, "My header");
    // Preview and Print can be opened and left
    env.script(&[k(Key::Esc)]);
    env.cmd(&mut d, cmd::PREVIEW);
    env.script(&[k(Key::Esc)]);
    env.cmd(&mut d, cmd::PRINT);
    env.cmd(&mut d, cmd::PAGINATE);
    assert_eq!(d.page_info(), (1, 1));
}

// ---------------------------------------------------------------- robustness

#[test]
fn stays_fast_with_5000_paragraphs() {
    let para = "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua. ".repeat(2);
    let text: Vec<&str> = (0..5000).map(|_| para.as_str()).collect();
    let mut env = Env::new();
    let mut d = doc_with(&text.join("\n"));
    assert_eq!(d.paras.len(), 5000);
    env.draw(&mut d);
    let pages = d.page_info().1;
    assert!(pages > 300);
    d.move_to(Pos::new(2500, 10), false);
    let t0 = std::time::Instant::now();
    for i in 0..300 {
        env.press(&mut d, Key::Char((b'a' + (i % 26) as u8) as char));
        if i % 30 == 29 {
            env.press(&mut d, Key::Enter);
        }
        if i % 50 == 48 {
            env.press(&mut d, Key::Backspace);
            env.press(&mut d, Key::PgDn);
            env.press(&mut d, Key::Up);
        }
        env.draw(&mut d);
    }
    let dt = t0.elapsed();
    assert!(dt.as_secs_f64() < 3.0, "300 keystrokes with redraws took {:?}", dt);
    assert_eq!(d.paras.len(), 5010);
    // only the paragraphs that changed were laid out again
    assert!(d.paras.iter().all(|p| p.lay.is_some()));
    let t0 = std::time::Instant::now();
    env.ctrl(&mut d, Key::End);
    env.draw(&mut d);
    env.ctrl(&mut d, Key::Home);
    env.draw(&mut d);
    assert!(d.find_wrap(Pos::new(0, 0), &SearchSpec::new("no such text", false, false)).is_none());
    assert!(t0.elapsed().as_secs_f64() < 2.0);
}

#[test]
fn random_editing_never_panics() {
    let mut env = Env::new();
    let mut d = doc_with(&format!("{}\n\nsecond one\n{}", LONG, LONG));
    let mut seed = 0x2545F491u32;
    let mut rnd = move |n: u32| -> u32 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % n
    };
    let keys = [Key::Left, Key::Right, Key::Up, Key::Down, Key::Home, Key::End, Key::PgUp, Key::PgDn, Key::Backspace, Key::Delete, Key::Enter, Key::Tab, Key::F(8), Key::Esc, Key::Insert];
    let ctrl_chars = ['b', 'u', 'i', ' ', 'l', 'e', 'r', 'j', 'x', '1', '2', '5', 'n', 'm', 't', 'g', 'o', 'c', 'v', 'z', 'y'];
    for step in 0..6000 {
        match rnd(14) {
            0..=4 => {
                let c = [' ', 'a', 'e', 'x', '-', '.', 'W', 'é'][rnd(8) as usize];
                env.press(&mut d, Key::Char(c));
            }
            5..=8 => {
                let key = keys[rnd(keys.len() as u32) as usize];
                let ev = KeyEvent { key, ctrl: rnd(4) == 0, alt: false, shift: rnd(3) == 0 };
                env.key(&mut d, ev);
            }
            9 => {
                let c = ctrl_chars[rnd(ctrl_chars.len() as u32) as usize];
                env.ctrl(&mut d, Key::Char(c));
            }
            10 => {
                let which = rnd(7) as usize;
                d.insert_special(which);
            }
            11 => {
                if rnd(3) == 0 {
                    d.set_footnote("note");
                } else if rnd(2) == 0 {
                    d.set_bookmark(&format!("b{}", rnd(5)));
                } else {
                    let kind = [MouseKind::Down, MouseKind::Drag, MouseKind::Up, MouseKind::ScrollDown, MouseKind::ScrollUp][rnd(5) as usize];
                    env.mouse(&mut d, rnd(80) as i32, rnd(25) as i32, kind);
                }
            }
            12 => {
                // move or copy the selection somewhere
                env.key(&mut d, KeyEvent { key: Key::F(3), ctrl: false, alt: false, shift: rnd(2) == 0 });
                for _ in 0..rnd(6) {
                    env.press(&mut d, keys[rnd(8) as usize]);
                }
                env.press(&mut d, if rnd(5) == 0 { Key::Esc } else { Key::Enter });
            }
            _ => {
                let c = [cmd::SHOW_ALL, cmd::SHOW_FOOTNOTES, cmd::WRAP_SCREEN, cmd::SHOW_RULER, cmd::TYPING_REPLACES, cmd::SELECT_ALL, cmd::DELETE, cmd::UNDO, cmd::BOLD, cmd::JUSTIFIED, cmd::PAGINATE][rnd(11) as usize];
                if c != cmd::DELETE || rnd(4) == 0 {
                    env.cmd(&mut d, c);
                }
            }
        }
        if step % 7 == 0 {
            env.draw(&mut d);
            let _ = d.status();
            let _ = d.menus();
        }
        assert!(!d.paras.is_empty());
        assert!(d.cur.p < d.paras.len() && d.cur.o <= d.paras[d.cur.p].len(), "cursor out of range at step {}", step);
        if step % 97 == 0 {
            for p in &d.paras {
                assert_eq!(p.notes.len(), p.note_count(0, p.len()), "footnotes out of step at {}", step);
                assert!(p.marks.iter().all(|m| m.1 <= p.len()));
            }
            let _ = d.page_lines();
            let saved = crate::file::save_native(&d);
            let mut l = WordDoc::new("L".to_string());
            crate::file::load_native(&mut l, &saved);
            assert_eq!(l.plain_text(), d.plain_text());
        }
    }
    // everything can be undone without trouble
    while d.undo_once() {
        d.update();
    }
    env.draw(&mut d);
}

#[test]
fn ui_horizontal_scroll_in_a_narrow_window() {
    let mut env = Env::new();
    let mut d = doc_with(LONG);
    let area = Rect::new(0, 1, 40, 12);
    d.draw(&mut env.ui, area, true);
    assert_eq!((d.win_cols, d.left), (36, 0));
    env.press(&mut d, Key::End);
    d.draw(&mut env.ui, area, true);
    assert!(d.left > 0, "the view follows the cursor sideways");
    let (cx, cy) = env.ui.screen.cursor.expect("cursor is visible");
    assert!(cx >= 2 && cx < 39 && cy == 3);
    // the ruler scrolls with the text
    let ruler: String = (2..39).map(|x| env.ui.screen.get(x, 2).ch).collect();
    assert!(ruler.contains('5') && !ruler.contains('['));
    env.press(&mut d, Key::Home);
    d.draw(&mut env.ui, area, true);
    assert_eq!(d.left, 0);
    assert_eq!(env.ui.screen.get(3, 2).ch, '[');
    // nothing is drawn outside the window
    assert_eq!(env.ui.screen.get(41, 3).ch, ' ');
}

#[test]
fn editing_ends_extend_mode_and_respects_the_replace_option() {
    let mut env = Env::new();
    let mut d = doc_with("alpha beta gamma");
    d.cur = Pos::new(0, 6);
    env.press(&mut d, Key::F(8));
    env.press(&mut d, Key::F(8));
    assert_eq!(d.sel(), Some((Pos::new(0, 6), Pos::new(0, 10))));
    env.press(&mut d, Key::Delete);
    assert_eq!(d.plain_text(), "alpha  gamma");
    assert!(!d.ext);
    // a page break typed over a selection only replaces it when the option is on
    d.select_range(Pos::new(0, 0), Pos::new(0, 5));
    env.ctrl(&mut d, Key::Enter);
    assert_eq!(d.plain_text(), "alpha\u{c}  gamma");
    assert_eq!(d.sel(), None);
}
