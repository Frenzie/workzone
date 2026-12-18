//! Built-in help: a category/topic index and a simple text viewer. All text is our own.

use std::time::Duration;
use tui::{wrap, Dialog, DlgAction, DlgEvent, Event, Key, MouseKind, Rect, Ui};

const CATEGORIES: [&str; 6] = ["~BASIC SKILLS", "~INTRODUCING THE TOOLS", "~KEYBOARD", "~MOUSE", "~COMMANDS", "~PROCEDURES"];

/// (category, title, text)
const TOPICS: &[(usize, &str, &str)] = &[
    (0, "Using Help", "Press F1 at any time for the Help Index. Pick a category with ALT and its first letter, pick a topic with the arrow keys, and press ENTER.\n\nIn a topic, use the arrow keys or PGUP and PGDN to scroll. Press ESC to go back."),
    (0, "Getting Started", "Everything is done through the menu bar at the top of the screen.\n\nTo start, choose Create New File from the File menu and pick a tool: the Word Processor for letters and reports, the Spreadsheet for calculations and charts, or the Database for lists of records.\n\nUp to eight files can be open at once. Each file has its own window. The Window menu switches between them, and Arrange All shows them side by side."),
    (0, "Choosing Commands", "Hold ALT and press the highlighted letter of a menu name (ALT+F opens File), or press F10 to activate the menu bar. Then press the highlighted letter of a command, or move with the arrow keys and press ENTER.\n\nA terminal cannot see the ALT key pressed on its own, so use ALT together with a letter, F10, or the mouse.\n\nPress ESC to back out of a menu or dialog box. Commands shown dimmed are not available right now. A command followed by three dots opens a dialog box."),
    (0, "Dialog Boxes", "Move between the parts of a dialog box with TAB and SHIFT+TAB, or hold ALT and press a highlighted letter.\n\nType into text boxes; the first key replaces what was there. In lists and option groups use the arrow keys. SPACE turns a check box on or off.\n\nENTER chooses the marked button (usually OK). ESC cancels."),
    (0, "Creating a New File", "Choose File, Create New File, then the tool you want. New files are named WORD1.WPS, SHEET1.WKS, DATA1.WDB and so on until you save them under a name of your own."),
    (0, "Opening a File", "Choose File, Open Existing File. Type a name, or pick one from the Files list; change directory in the Directories list.\n\nBesides its own files, the program opens plain text, comma-separated text, Lotus-style worksheets, and the document, worksheet and database files of the 1989 suite it is modelled on."),
    (0, "Saving a File", "File, Save writes the active file. File, Save As lets you give it a new name, put it in another directory, or write it as plain text.\n\nFiles are saved as readable text, so they can be kept under version control or inspected with any editor."),
    (0, "Closing and Exiting", "File, Close closes the active file. File, Exit closes everything and leaves the program. If a file has unsaved changes you are asked whether to save it first."),
    (0, "Printing", "Print, Print sends the file to a text file (or to the lpr command). Print, Preview shows the pages on screen first.\n\nPage Setup & Margins sets the page size and margins. Headers & Footers adds a line at the top or bottom of every page; in them, &p prints the page number, &f the file name, &d the date, &t the time, and &l &c &r align what follows left, centre or right."),
    (0, "Windows", "Every open file has its own window; new ones open a little to the right of and below the last. The active window is on top, with a double-line title bar and scroll bars.\n\nWindow, Move and Window, Size show an outline: shift it with the ARROW keys, then press ENTER (or ESC to leave the window alone). Window, Maximize makes the active window fill the screen, and gives every window back its own place when chosen again. Window, Arrange All lays all windows out next to each other, the active one first.\n\nCTRL+F6 moves to the next window; the numbered list in the Window menu jumps straight to one."),
    (0, "Running Other Programs", "File, Run Other Programs suspends the screen and starts a shell or the command you type. When it ends you come back exactly where you were."),
    (1, "Word Processor", "Type and the text wraps at the right margin; press ENTER only to end a paragraph.\n\nSelect text with SHIFT and the arrow keys, or press F8 and move (F8 again selects a word, sentence, paragraph, then everything). Then pick a command: Format for bold, underline, italic, alignment, spacing, indents and tabs; Edit for Move, Copy and Delete.\n\nTo move or copy: select, choose the command (F3 moves, SHIFT+F3 copies), put the cursor at the new place and press ENTER.\n\nSelect, Search and Replace find text. Options, Check Spelling checks the document against the system word list."),
    (1, "Spreadsheet", "A sheet has 4096 rows and 256 columns. Move with the arrow keys; type and press ENTER to fill a cell.\n\nText is a label, a number is a value, and an entry starting with = is a formula, for example =B2*C2 or =SUM(A1:A10). While typing a formula you can point at cells with the arrow keys instead of typing their names.\n\nF2 edits the current cell. F5 goes to a cell. F8 extends a selection; SHIFT+F8 selects the column, CTRL+F8 the row. F9 recalculates.\n\nFormat sets how numbers look (Fixed, Currency, Comma, Percent, Exponential, True/False, Time/Date) and the column width. Edit fills, inserts, deletes, moves and copies. Select, Sort Rows sorts."),
    (1, "Formulas and Functions", "Operators, strongest first: ^  then negative and positive signs  then * /  then + -  then = <> < > <= >=  then ~ (not)  then & (and) | (or).\n\nFunctions: ABS ACOS ASIN ATAN ATAN2 AVG CHOOSE COLS COS COUNT CTERM DATE DAY DDB ERR EXP FALSE FV HLOOKUP HOUR IF INDEX INT IRR ISERR ISNA LN LOG MAX MIN MINUTE MOD MONTH NA NOW NPV PI PMT PV RAND RATE ROUND ROWS SECOND SIN SLN SQRT STD SUM SYD TAN TERM TIME TRUE VAR VLOOKUP YEAR.\n\nReferences are relative (A1) or fixed with dollar signs ($A$1). A range is written A1:C5; ranges can be named with Edit, Range Name.\n\nDates are stored as day numbers counted from January 1, 1900, so they can be subtracted and added."),
    (1, "Charts", "Select the cells to chart, including a row or column of labels if you have one, and choose View, New Chart. The chart replaces the sheet in the window; View, Spreadsheet (or ESC) goes back.\n\nWhile a chart is shown, the Format menu changes its type (bar, stacked bar, 100% bar, line, area, pie, X-Y), the Data menu sets the series, titles and legends, and View, Charts renames, copies or deletes charts."),
    (1, "Database", "A database is a set of records, each with the same fields.\n\nIn Form view you design the form and fill in records: type a name ending in a colon (Name:) to make a field, other text to make a label. TAB moves from field to field; CTRL+PGDN and CTRL+PGUP move between records.\n\nF9 switches between Form view and List view, which shows the records as a table.\n\nView, Query shows an empty form: type what to look for in one or more fields (for example >100 or Sm*), then leave Query view to see only the matching records. Select, Show All Records brings the rest back. Select, Sort Records sorts on up to three fields. View, New Report builds a printed listing with totals."),
    (2, "Keys: Moving", "ARROWS move one step. HOME and END go to the start and end of the line or row. CTRL+HOME and CTRL+END go to the start and end of the file. PGUP and PGDN move a window at a time; CTRL+PGUP and CTRL+PGDN move a window sideways in the spreadsheet and between records in a database form. F5 is Go To."),
    (2, "Keys: Selecting", "SHIFT with any movement key selects. F8 starts extending a selection without holding SHIFT; ESC ends it. In the spreadsheet and database list, SHIFT+F8 selects the column, CTRL+F8 the row, and CTRL+SHIFT+F8 everything."),
    (2, "Keys: Editing", "F2 edits a cell or field. F3 moves the selection and SHIFT+F3 copies it: choose the command, move to the new place, press ENTER. DELETE removes the selection. ALT+BACKSPACE undoes in the word processor. CTRL+C and CTRL+V copy and paste plain text between files."),
    (2, "Keys: Formatting", "In the word processor: CTRL+B bold, CTRL+U underline, CTRL+I italic, CTRL+SPACE plain; CTRL+L left, CTRL+E centred, CTRL+R right, CTRL+J justified; CTRL+1 single and CTRL+2 double spacing; CTRL+X normal paragraph.\n\nSome terminals keep a few of these combinations for themselves. Every one of them is also in the Format menu."),
    (2, "Keys: Menus and Windows", "ALT+letter opens a menu. F10 activates the menu bar. ESC backs out. F1 is help. CTRL+F6 is the next window. F9 recalculates a spreadsheet or switches between form and list in a database."),
    (3, "Using the Mouse", "Click a menu name to open it and a command to choose it; while a menu is open it follows the pointer to the other menus. Click a window behind to bring it forward. Drag a title bar to move the window and its bottom-right corner to size it; the box at the left end of the title bar closes the file, and the arrow at the right end (or a double-click on the bar) maximizes. Click in a file to put the cursor there; drag to select. The wheel scrolls. In dialog boxes click a button, option or list entry; double-click a list entry to choose it. In the spreadsheet, click a column letter or row number to select the whole column or row."),
    (4, "File Menu", "Create New File, Open Existing File, Save, Save As, Close, File Management (copy, delete and rename files; create and remove directories), Run Other Programs, Convert, and Exit."),
    (4, "Options Menu", "Settings chooses the unit for measurements and the screen colours. Calculator pops up a calculator; its Insert button types the result into your file. Alarm Clock sets reminders that appear while the program is running. The rest of the menu belongs to the tool you are using."),
    (5, "Moving and Copying", "1. Select what you want to move or copy.\n2. Choose Edit, Move (F3) or Edit, Copy (SHIFT+F3).\n3. Move the cursor to where it should go.\n4. Press ENTER, or ESC to cancel."),
    (5, "Making a Chart", "1. In a spreadsheet, select the numbers and their labels.\n2. Choose View, New Chart.\n3. Use Format to change the chart type and Data, Titles to add titles.\n4. Press ESC or choose View, Spreadsheet to return."),
    (5, "Finding Records", "1. In a database choose View, Query.\n2. Type what to match in one or more fields.\n3. Press F10 or choose another view. Only matching records are shown.\n4. Choose Select, Show All Records to see everything again."),
];

/// Show one topic by title.
pub fn show_topic(ui: &mut Ui, title: &str) {
    if let Some((_, t, text)) = TOPICS.iter().find(|(_, t, _)| *t == title) {
        viewer(ui, t, text);
    }
}

/// Scrollable text window.
fn viewer(ui: &mut Ui, title: &str, text: &str) {
    let full = ui.screen.area();
    let saved = ui.screen.save(full);
    let saved_cursor = ui.screen.cursor.take();
    let mut top = 0usize;
    loop {
        if ui.screen.w == full.w && ui.screen.h == full.h {
            ui.screen.restore(full, &saved);
        }
        let t = ui.theme.clone();
        let w = (ui.screen.w - 6).min(72);
        let h = (ui.screen.h - 5).max(8);
        let r = Rect::new((ui.screen.w - w) / 2, 2, w, h);
        ui.screen.fill(r, ' ', t.dialog);
        ui.screen.frame(r, t.dialog, false);
        let head = format!(" {} ", title.to_uppercase());
        ui.screen.print(r.x + (w - head.chars().count() as i32) / 2, r.y, &head, t.dialog);
        ui.screen.shadow(r);
        let lines = wrap(text, (w - 6) as usize);
        let rows = (h - 4) as usize;
        top = top.min(lines.len().saturating_sub(rows));
        for i in 0..rows {
            if let Some(l) = lines.get(top + i) {
                ui.screen.print(r.x + 3, r.y + 1 + i as i32, l, t.dialog);
            }
        }
        let y = r.bottom() - 3;
        ui.screen.put(r.x, y, '├', t.dialog);
        ui.screen.hline(r.x + 1, y, w - 2, '─', t.dialog);
        ui.screen.put(r.right() - 1, y, '┤', t.dialog);
        let more = if lines.len() > rows { "PgUp/PgDn = scroll   " } else { "" };
        ui.screen.print(r.x + 3, y + 1, &format!("{}Esc = back", more), t.dialog);
        match ui.read_event(Duration::from_millis(250)) {
            Event::Key(k) => match k.key {
                Key::Esc | Key::Enter => break,
                Key::Down => top += 1,
                Key::Up => top = top.saturating_sub(1),
                Key::PgDn => top += rows,
                Key::PgUp => top = top.saturating_sub(rows),
                Key::Home => top = 0,
                _ => {}
            },
            Event::Mouse(m) => match m.kind {
                MouseKind::ScrollDown => top += 2,
                MouseKind::ScrollUp => top = top.saturating_sub(2),
                MouseKind::Down if !r.contains(m.x, m.y) => break,
                _ => {}
            },
            Event::Resize => break,
            Event::Tick => {}
        }
    }
    if ui.screen.w == full.w && ui.screen.h == full.h {
        ui.screen.restore(full, &saved);
    }
    ui.screen.cursor = saved_cursor;
}

fn topics_of(cat: usize) -> Vec<String> {
    TOPICS.iter().filter(|(c, _, _)| *c == cat).map(|(_, t, _)| t.to_string()).collect()
}

/// The Help Index: categories on the left, topics on the right.
pub fn help_index(ui: &mut Ui, start_cat: usize) {
    let mut cat = start_cat.min(CATEGORIES.len() - 1);
    let mut sel = 0usize;
    loop {
        let mut d = Dialog::new("", 72, 19);
        d.label(22, 0, "HELP INDEX");
        let cats = d.radio(2, 1, "Help categories:", &CATEGORIES, cat);
        d.label(2, 9, "1. Hold ALT and press the first");
        d.label(2, 10, "   letter of a category.");
        d.label(2, 11, "2. Pick a topic with the arrows.");
        d.label(2, 12, "3. Press ENTER.");
        let list = d.list(36, 1, 33, 14, "~Topics:", topics_of(cat), sel);
        d.button_row(&[(" ~Topic ", 1), ("Cancel", 0)]);
        d.set_focus(list);
        let out = d.run_with(ui, &mut |d, ev| match ev {
            DlgEvent::Changed(id) if *id == cats => {
                let c = d.selected(cats);
                d.set_items(list, topics_of(c));
                Some(DlgAction::Continue)
            }
            DlgEvent::Activate(id) if *id == list => Some(DlgAction::Close(Some(1))),
            _ => None,
        });
        if out.is_none() {
            return;
        }
        cat = d.selected(cats);
        sel = d.selected(list);
        if let Some(name) = d.selected_item(list) {
            show_topic(ui, &name);
        }
    }
}
