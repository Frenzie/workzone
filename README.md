# Workshop

A word processor, a spreadsheet with charts and a database behind one pull-down menu bar, for the terminal.
It looks and works like the integrated office packages for DOS of 1989: overlapping windows, ALT+letter menus, a status line and a message line, in the same sixteen colours.

![Three files open in overlapping windows, with the Window menu pulled down](docs/windows.png)

| | |
|---|---|
| ![Spreadsheet with the Format menu open](docs/spreadsheet.png) | ![Stacked bar chart drawn from the spreadsheet](docs/chart.png) |
| ![Word processor with a selected paragraph](docs/words.png) | ![Database in list view](docs/database.png) |

## What is in it

* **Word processor**: bold, underline and italic, alignment, indents, tabs, borders, headers and footers, footnotes, bookmarks, search and replace, spelling check, page preview.
* **Spreadsheet**: 256 columns by 4096 rows, 57 functions, number and date formats, sorting, fill, range names, frozen titles, cell protection, and eight kinds of chart.
* **Database**: design a form by typing on it, then work in form or list view; queries, sorting, calculated fields and reports with totals.
* **Shell**: up to eight files in windows you can move, size, maximize and arrange; a calculator, an alarm clock, file management and built-in help.
* Opens the `.WPS`, `.WKS` and `.WDB` files of the package it is modelled on, Lotus-style worksheets, comma-separated and plain text files. It saves in its own plain-text formats, or as text.
* Prints to a text file, to the `lpr` command, or to a preview on screen.

## Download

Ready-made programs for Linux, macOS and Windows are attached to each [release](../../releases/latest):

| System | File |
|---|---|
| Linux, Intel/AMD | `workshop-<version>-x86_64-unknown-linux-musl.tar.gz` |
| Linux, ARM | `workshop-<version>-aarch64-unknown-linux-musl.tar.gz` |
| macOS, Apple silicon | `workshop-<version>-aarch64-apple-darwin.tar.gz` |
| macOS, Intel | `workshop-<version>-x86_64-apple-darwin.tar.gz` |
| Windows | `workshop-<version>-x86_64-pc-windows-msvc.zip` |

Unpack the file and run `workshop` from a terminal. It is developed and tested on Linux; the macOS and Windows programs have had little testing.

### E-readers

![Three files open on an e-reader, with the keyboard below](docs/ereader.png)

On an e-reader Workshop draws on the e-ink screen itself, turned on its side, with a keyboard to tap below it. Touch works as the mouse does.

| Reader | File | Install |
|---|---|---|
| Kobo | `workshop-<version>-kobo.zip` | Unpack at the top of the reader's storage. With [NickelMenu](https://pgaskin.net/NickelMenu/) installed, Workshop appears in the main menu. The reader restarts when Workshop ends. |
| Kindle | `workshop-<version>-kindle.zip` | Needs a jailbreak and [KUAL](https://www.mobileread.com/forums/showthread.php?t=203326). Unpack at the top of the reader's storage; Workshop appears in KUAL. |

So far this has only run in an emulated Kobo-type reader (`packaging/kobo/dev.sh` drives one), not on a real one. The Kindle version has never been run at all.

## Use

```sh
workshop                      # start with the File menu open
workshop examples/HOUSE.WKS   # open one or more files
```

* ALT+letter or F10 opens the menus; F1 is help; File, Exit leaves.
* The mouse works on menus, windows, scroll bars and dialogs.
* The screen is laid out for 80 columns by 25 rows and follows the terminal when it is larger.

The `examples` folder has a budget with a chart, a letter and a reading list to try.

## Build from source

With [Rust](https://www.rust-lang.org/tools/install) installed:

```sh
cargo build --release
./target/release/workshop
```

## Different from the original

* A terminal cannot report the ALT key on its own, so menus open with ALT+letter, F10 or the mouse.
* Charts and the print preview are drawn with characters.
* Menus follow the mouse once one is open, and windows keep to the edge of the terminal when it changes size.
* Not included: the communications tool, form letters and mailing labels, the thesaurus, printer set-up and split windows.

`MECHANICS.md` lists the rules and values that were measured from the original.
