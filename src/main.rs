//! Workshop: an integrated word processor, spreadsheet and database for the terminal.

mod app;
mod chart;
mod files;
mod help;
mod sheet;

use std::path::PathBuf;
use tui::{Event, Key, KeyEvent, MouseEvent, MouseKind, Ui};

fn usage() {
    println!("{} - word processor, spreadsheet and database for the terminal", app::APP_NAME);
    println!();
    println!("Usage: workshop [options] [file ...]");
    println!();
    println!("  --screenshot <file.png>  draw the screen off-screen, save it as a picture and exit");
    println!("  --keys \"<keys>\"          with --screenshot: press these keys first, for example");
    println!("                           \"alt+f enter 'hello world' f2 ctrl+home shift+down\"");
    println!("  --size <cols>x<rows>     size of the off-screen picture in characters (default 80x25)");
    println!("  --eink                   run on the screen and touch panel of a Kobo or Kindle e-reader");
    println!("  --help                   show this text");
}

/// Turn a key description such as `alt+f`, `shift+f3`, `enter` or `'some text'` into events.
fn parse_keys(spec: &str) -> Result<Vec<Event>, String> {
    let mut out = Vec::new();
    let chars: Vec<char> = spec.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_whitespace() {
            i += 1;
            continue;
        }
        if chars[i] == '\'' || chars[i] == '"' {
            let q = chars[i];
            i += 1;
            while i < chars.len() && chars[i] != q {
                out.push(Event::Key(KeyEvent::plain(Key::Char(chars[i]))));
                i += 1;
            }
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && !chars[i].is_whitespace() {
            i += 1;
        }
        let tok: String = chars[start..i].iter().collect();
        // mouse: click:X,Y  down:X,Y  drag:X,Y  up:X,Y  move:X,Y
        if let Some((what, at)) = tok.split_once(':') {
            let kinds: &[MouseKind] = match what {
                "click" => &[MouseKind::Down, MouseKind::Up],
                "down" => &[MouseKind::Down],
                "drag" => &[MouseKind::Drag],
                "up" => &[MouseKind::Up],
                "move" => &[MouseKind::Move],
                _ => &[],
            };
            let pos = at.split_once(',').and_then(|(x, y)| Some((x.parse::<i32>().ok()?, y.parse::<i32>().ok()?)));
            if let (false, Some((x, y))) = (kinds.is_empty(), pos) {
                for &kind in kinds {
                    out.push(Event::Mouse(MouseEvent { x, y, kind, double: false }));
                }
                continue;
            }
        }
        let mut ev = KeyEvent::plain(Key::Enter);
        let parts: Vec<&str> = if tok == "+" { vec!["+"] } else { tok.split('+').collect() };
        for (n, p) in parts.iter().enumerate() {
            let last = n == parts.len() - 1;
            let low = p.to_ascii_lowercase();
            if !last {
                match low.as_str() {
                    "ctrl" => ev.ctrl = true,
                    "alt" => ev.alt = true,
                    "shift" => ev.shift = true,
                    _ => return Err(format!("unknown modifier in '{}'", tok)),
                }
                continue;
            }
            ev.key = match low.as_str() {
                "enter" => Key::Enter,
                "esc" => Key::Esc,
                "tab" => {
                    if ev.shift {
                        Key::BackTab
                    } else {
                        Key::Tab
                    }
                }
                "backspace" => Key::Backspace,
                "space" => Key::Char(' '),
                "left" => Key::Left,
                "right" => Key::Right,
                "up" => Key::Up,
                "down" => Key::Down,
                "home" => Key::Home,
                "end" => Key::End,
                "pgup" => Key::PgUp,
                "pgdn" => Key::PgDn,
                "ins" => Key::Insert,
                "del" => Key::Delete,
                s if s.len() > 1 && s.starts_with('f') && s[1..].parse::<u8>().is_ok() => Key::F(s[1..].parse().unwrap()),
                _ if p.chars().count() == 1 => Key::Char(p.chars().next().unwrap()),
                _ => return Err(format!("unknown key '{}'", tok)),
            };
        }
        out.push(Event::Key(ev));
    }
    Ok(out)
}

fn main() {
    let mut shot: Option<String> = None;
    let mut keys: Option<String> = None;
    let mut size = (80, 25);
    let mut eink = false;
    let mut files: Vec<PathBuf> = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--screenshot" => match args.next() {
                Some(p) => shot = Some(p),
                None => {
                    eprintln!("--screenshot needs a file name");
                    std::process::exit(2);
                }
            },
            "--keys" => keys = args.next(),
            "--size" => {
                let v = args.next().unwrap_or_default();
                let parsed = v.split_once(['x', 'X']).and_then(|(w, h)| Some((w.parse::<i32>().ok()?, h.parse::<i32>().ok()?)));
                match parsed {
                    Some((w, h)) if (40..=400).contains(&w) && (12..=200).contains(&h) => size = (w, h),
                    _ => {
                        eprintln!("--size needs something like 80x25");
                        std::process::exit(2);
                    }
                }
            }
            "--eink" => eink = true,
            "--help" | "-h" => {
                usage();
                return;
            }
            _ => files.push(PathBuf::from(a)),
        }
    }

    let headless = shot.is_some();
    let mut ui = if headless {
        Ui::new_headless(size.0, size.1, shot)
    } else if eink {
        Ui::new_eink().unwrap_or_else(|e| {
            eprintln!("workshop: no e-reader screen: {e}");
            std::process::exit(1)
        })
    } else {
        match Ui::new_terminal() {
            Ok(ui) => ui,
            Err(e) => {
                eprintln!("This program needs a terminal to run in ({e}).");
                eprintln!("Use --screenshot <file.png> to draw a picture without one.");
                std::process::exit(1);
            }
        }
    };
    tui::install_panic_hook();
    if let Some(spec) = keys {
        match parse_keys(&spec) {
            Ok(evs) => {
                for e in evs {
                    ui.push_event(e);
                }
            }
            Err(e) => {
                drop(ui);
                eprintln!("{e}");
                std::process::exit(2);
            }
        }
    }
    let mut app = app::App::new(!headless);
    for f in &files {
        app.open_path(&mut ui, f);
    }
    app.run(&mut ui);
}
