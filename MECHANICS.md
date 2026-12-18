# Mechanics sheet

Values, formulas and rules read out of the original program, and where each one was found.
The rebuild is written from this sheet; no original code is copied.

## How the original was read

The main program file on disk 2 is a small loader followed by a compressed, segmented
program (174 segments, table at header offset 0x80, eight bytes per segment). The loader's
own decompressor was run in an emulator to unpack every segment; addresses below are
written as **segment number : offset inside the unpacked segment**. Screen facts come from
315 text-mode screen dumps (characters, colour attributes, cursor, palette) taken while the
original ran in an emulator.

"Estimated" means the value was looked for in the code and not found there; it was then
taken from observed behaviour or from the documentation of the file format.

## Spreadsheet

| What | Value | Where |
|---|---|---|
| Columns | 256 (A..IV) | reference adjuster, segment 158 : 0x4F0-0x80B (`compare with 0x100`) |
| Rows | 4096 | same routine (`compare with 0x1000`) |
| Reference pushed outside the sheet | becomes ERR (flag bit 0x40) | same routine |
| Default column width | 10 characters | Column Width dialog default, screen dump |
| Widest column | 79 characters | estimated (dialog message) |
| Default decimals offered | 2 | format dialogs, screen dump |
| Decimals allowed | 0 to 7 | message text "Type the decimal places (0-7)" |
| Formula starts with | `=` `+` `-` `@` | table at segment 011 : 0x120 |
| Charts per spreadsheet | 8 | estimated (documented limit) |
| Open files at once | 8 | estimated (documented limit) |

### Operator precedence (higher binds tighter)

Table of one byte per operator at segment 011 : 0x103.

| Operators | Level |
|---|---|
| `^` | 7 |
| unary `-` `+` | 6 (inferred from the gap in the table) |
| `*` `/` | 5 |
| `+` `-` | 4 |
| `=` `<>` `<` `>` `<=` `>=` | 3 |
| `~` (NOT) | 2 |
| `&` (AND) `\|` (OR) | 1 |

### Built-in functions

Length-prefixed name table at the end of segment 010 and the start of segment 011, in
worksheet-file opcode order (57 names):

NA, ERR, ABS, INT, SQRT, LOG, LN, PI, SIN, COS, TAN, ATAN2, ATAN, ASIN, ACOS, EXP, MOD,
CHOOSE, ISNA, ISERR, FALSE, TRUE, RAND, DATE, NOW, PMT, PV, FV, IF, DAY, MONTH, YEAR,
ROUND, TIME, HOUR, MINUTE, SECOND, SUM, AVG, COUNT, MIN, MAX, VLOOKUP, NPV, VAR, STD,
IRR, HLOOKUP, INDEX, COLS, ROWS, RATE, TERM, CTERM, SLN, SYD, DDB.

### Dates and times

| What | Rule | Where |
|---|---|---|
| Day number 1 | 1 January 1900 | serial-to-date routine, segment 100 : 0x2A1 |
| Leap rule | every 4th year counted from 1900, so 1900 itself has a 29 February | same routine (divide by 365, one extra day every 4th year including year 0) |
| Month lengths | 31,28,31,30,31,30,31,31,30,31,30,31 | word table, segment 010 : 0x202 |
| Time of day | fraction of a day (0.5 = noon) | same routine family |
| Last date | 3 June 2079 (day 65534) | estimated |

### Number formats

General, Fixed, Currency, Comma, Percent, Exponential, True/False, Time/Date
(names from the Format menu, segment 137). Time/Date offers: month-day-year, month-year,
month-day, month only (short or long month names); hour-minute-second, hour-minute
(12 or 24 hour) - from the Time/Date dialog screen dump.

### Dialog choices copied as rules

| Dialog | Choices | Where |
|---|---|---|
| Fill Series | Number, Day, Weekday, Month, Year; "Step by" default 1 | screen dump |
| Sort Rows | up to three columns, each ascending or descending | screen dump |
| Copy Special | Values only, Add values, Subtract values | screen dump |
| Style | General/Left/Right/Center; Bold, Underline, Italic; Locked | screen dump |
| Search | by Rows or by Columns | screen dump |
| Chart types | Bar, Stacked Bar, 100% Bar, Line, Stacked Line, Area Line, Hi-Lo-Close, Pie, X-Y | Format menu text, segment 076 |
| Y-series per chart | 6 (1st..6th) plus one X-series | Data menu text, segment 076 |

## Database

| What | Value | Where |
|---|---|---|
| Views | Form, List, Query, Report | View menu, segment 076 |
| Field created by | typing a name followed by a colon in the form | message line text |
| Report summary functions | AVG, COUNT, MAX, MIN, STD, SUM, VAR | message text "Only AVG, COUNT, MAX, MIN, STD, SUM, VAR" |
| Report row kinds | Intr (introductory), Record, Summ (summary) | row label strings "Intr " / "Summ " |
| Default field width in list view | 10 | screen dump |
| Fields per database | 256 | estimated (shares the 256-column grid) |
| Records per database | 4096 | estimated (shares the 4096-row grid) |

## Word processor

| What | Value | Where |
|---|---|---|
| Tab alignments | Left, Center, Right, Decimal | string "LCRD", segment 011 |
| Tab leaders | none, dots, dashes, underline, double | string " .-_=", segment 011 |
| Line spacing commands | single, double | Format menu, segment 095 |
| Paragraph alignments | left, center, right, justified | Format menu, segment 095 |
| Character styles | bold, underline, italic (plus strikethrough, super/subscript in Font & Style) | Format menu and dialog dump |
| Default tab stops | every 0.5" | estimated (dialog default) |
| Measurement units | 1440 units per inch (twips) | constants 1440 and 5040 in segment 011; file data |

## Page setup defaults (all tools)

From the Page Setup & Margins dialog dump and the same numbers stored in sample files
(in twips: 1440, 1440, 1872, 1728, 15840, 12240).

| Setting | Value |
|---|---|
| Top margin | 1" |
| Bottom margin | 1" |
| Left margin | 1.3" |
| Right margin | 1.2" |
| Page length | 11" |
| Page width | 8.5" |
| Header margin | 0.5" |
| Footer margin | 0.5" |
| 1st page number | 1 |
| Printed character grid | 10 per inch across, 6 lines per inch (estimated: the default printer font) |

## Files

| What | Value | Where |
|---|---|---|
| Extensions | .WPS (words), .WKS (sheet), .WDB (database) | strings, segment 083 |
| New file names | WORD1.WPS, SHEET1.WKS, DATA1.WDB (number counts up) | screen dumps |
| Chart / report names | Chart1, Report1 (number counts up) | screen dumps |
| Sheet and database files | stream of records: 16-bit type, 16-bit length, data; standard worksheet record types plus extension records numbered 0x54xx | sample files |
| Database field names | record type 0x000B: 16-byte name, column number at offset 16 | sample files |
| Database form layout | record 0x5409 (12-byte items: kind, row, column, text offset or field, width, flags) and text pool 0x540A | sample files |
| Word processor file | starts with bytes 01 FE; text begins at 0x100; 32-bit positions at 0x1A (header paragraph), 0x1E (footer paragraph), 0x22 (body start), 0x26 (body end), 0x2A (file end); margins in twips at 0x64; format tables pointed to from 0x2E-0x38 | sample files |
| Charts in sheet files | standard graph record 0x2D (ranges, type, titles, legends), name in record 0x41, title cell references in extension record 0x5414 | sample file BUDGET.WKS |
| Temporary file name pattern | WK000000.TMP | string, segment 011 |

## Screen layout (80 x 25)

All from the screen dumps.

| Row | Content | Colour attribute (hex) |
|---|---|---|
| 0 | menu bar, first title at column 3, titles two spaces apart | 70; open title 07; hot letters 7F |
| 1 | entry / formula line (blank desktop colour in the word processor) | 30 |
| 2 | window title: `■` at column 0, `═` fill, name centred, `↕` at column 79 | 20 |
| 3 | ruler or column letters | 57 |
| 4-21 | content; `│` at column 0; scroll bar at column 79 | 17; frame and scroll bar 50; thumb 07 |
| 22 | bottom frame with horizontal scroll bar | 50 |
| 23 | status line, `<F1=HELP>` at column 70 | 70 |
| 24 | message line | 30 |

| Element | Rule |
|---|---|
| Desktop | blank, attribute BC |
| Drop-down menu | single-line box starting two columns left of its title; width = longest item + 4; selection bar 07; disabled 78; check mark `•` |
| Shadow | attribute 08 over the cells beneath: two columns to the right, one row below |
| Dialog | single-line box, attribute 70, no title; buttons under a ruled line; default button brackets 7F |
| Spreadsheet | row numbers in columns 1-5, cells from column 6; active cell 30; selected range 70; numbers right-aligned leaving the cell's last column blank |
| Word processor | bold 1F, underline 1E, italic 19; end-of-text mark `♦`; selection 70 |
| Inactive window | attribute A0, single-line frame, no scroll bars |

### The 16 screen colours the original sets (red, green, blue)

0 `000000`, 1 `0000BE`, 2 `00C6C6`, 3 `00B2B2`, 4 `D60000`, 5 `2471BE`, 6 `2471E6`,
7 `B2B2B2`, 8 `6D6D6D`, 9 `8181FF`, 10 `597D7D`, 11 `4C595D`, 12 `4C595D`, 13 `CE89E6`,
14 `EAEA95`, 15 `FFFFFF`.

## Windows (several files open)

Read from the running original with two to eight files open (screen dumps after each
step of Window > Move, Size, Maximize and Arrange All).

| What | Value | Where |
|---|---|---|
| First window | column 0, row 2, reaching the right edge and row 22 | screen dump |
| Each further window | 3 columns right and 1 row down, still reaching the right edge and row 22 | screen dump (three files) |
| Which cascade step a new window takes | the first one where no window starts | estimated: fits every dump (after Arrange All the next file opens at column 3, row 3, the one after at column 6, row 4; after closing everything, at column 0, row 2) |
| Active window | on top; double-line title with `■` and `↕`, scroll bars, `╝` corner | screen dump |
| Other windows | attribute A0 throughout, single-line frame with the name centred, no scroll bars, content still shown | screen dump |
| Entry line (row 1) | shows the active spreadsheet or database entry; blank for the word processor | screen dump |
| Next window (CTRL+F6) | goes through the files in the order they were opened and brings that window to the top; nothing moves | screen dump |
| After closing the active file | the window that was under it becomes active | screen dump |
| Move | outline (single line, attribute 07) follows the arrow keys one cell at a time; ENTER moves, ESC cancels; status line shows `MOVE` at column 54 | screen dump |
| Move limits | top-left corner stays within columns 0-79 and rows 2-22; the size does not change, so the window may hang off the screen | screen dump |
| Size | arrow keys move the bottom-right corner; status line shows `SIZE` at column 54 | screen dump |
| Smallest window | 18 columns by 5 rows | screen dump (the outline itself shrinks further; the window does not) |
| Largest window | up to the right edge and row 22 from where it starts | screen dump |
| Maximize | applies to all files at once: only the active window shows; menu item gets a `•` | screen dump |
| Maximized window | rows 2-22 with an entry line; rows 1-22 for the word processor | screen dump |
| Arrange All, order | the active window first, then the others in the order they were opened | screen dump |
| Arrange All, 2 windows | side by side | screen dump |
| Arrange All, 3 or more | two rows, (n+1)/2 columns, filled row by row; with an odd number the active window takes the whole first column | screen dumps for 3, 4, 5, 6, 7 and 8 files |
| Arrange All, uneven division | the first column gets the spare columns (28+26+26), the top row the spare row (11 and 10) | screen dump |
| Arrange All, rows used | 2-22; 1-22 when only word processor files are open | screen dump |
| Split on a database form | refused: "Cannot split this database view." | screen dump |
| Mouse on windows | click a window to bring it forward; drag the title bar to move, the bottom-right corner to size; `■` closes, `↕` maximizes | estimated (the capture set-up cannot move the mouse; follows the on-screen boxes) |

## Deliberate differences in the rebuild

- A terminal cannot report the ALT key pressed alone, so menus open with ALT+letter, F10 or the mouse.
- Charts and print preview are drawn with characters instead of switching to a graphics screen.
- The Communications tool (modem dialing) is left out.
- Spelling and thesaurus word lists, the tutorial and the original help text are not copied; help is newly written.
- Menus follow the mouse: once a menu is open, moving the pointer over another title or item switches to it without holding a button (the original needs the button held).
- Double-clicking a window's title bar maximizes or restores it.
- When the terminal changes size, windows touching the right or bottom edge stay attached to it.
- Window > Split is not available (Freeze Titles covers the spreadsheet case).
