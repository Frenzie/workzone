//! Render a screen buffer to a PNG using an embedded 8x16 bitmap font.
//! The font data is the "Terminus" console font (SIL Open Font License 1.1),
//! stored as repeated records of [u32 code point][16 row bytes].

use crate::screen::{Screen, BOLD, PALETTE, STRIKE, UNDER};
use std::collections::HashMap;
use std::sync::OnceLock;

static FONT: &[u8] = include_bytes!("../assets/font8x16.bin");

fn font() -> &'static HashMap<u32, [u8; 16]> {
    static MAP: OnceLock<HashMap<u32, [u8; 16]>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut m = HashMap::new();
        let mut i = 0;
        while i + 20 <= FONT.len() {
            let cp = u32::from_le_bytes([FONT[i], FONT[i + 1], FONT[i + 2], FONT[i + 3]]);
            let mut rows = [0u8; 16];
            rows.copy_from_slice(&FONT[i + 4..i + 20]);
            m.insert(cp, rows);
            i += 20;
        }
        m
    })
}

/// Shapes the font lacks, drawn procedurally.
fn synth(ch: char) -> Option<[u8; 16]> {
    let mut r = [0u8; 16];
    match ch {
        '▀' => r[..8].fill(0xff),
        '▄' => r[8..].fill(0xff),
        '▌' => r.fill(0xf0),
        '▐' => r.fill(0x0f),
        '█' => r.fill(0xff),
        '░' => {
            for (i, v) in r.iter_mut().enumerate() {
                *v = if i % 2 == 0 { 0x88 } else { 0x22 };
            }
        }
        '▒' => {
            for (i, v) in r.iter_mut().enumerate() {
                *v = if i % 2 == 0 { 0xaa } else { 0x55 };
            }
        }
        '▓' => {
            for (i, v) in r.iter_mut().enumerate() {
                *v = if i % 2 == 0 { 0xdd } else { 0x77 };
            }
        }
        '►' => {
            let rows = [0x80u8, 0xc0, 0xe0, 0xf0, 0xf8, 0xfc, 0xf8, 0xf0, 0xe0, 0xc0, 0x80];
            r[2..13].copy_from_slice(&rows);
        }
        '◄' => {
            let rows = [0x02u8, 0x06, 0x0e, 0x1e, 0x3e, 0x7e, 0x3e, 0x1e, 0x0e, 0x06, 0x02];
            r[2..13].copy_from_slice(&rows);
        }
        '○' => {
            let rows = [0x3cu8, 0x66, 0x42, 0x42, 0x66, 0x3c];
            r[5..11].copy_from_slice(&rows);
        }
        _ => return None,
    }
    Some(r)
}

/// Double-line box characters, which the embedded font draws as single lines.
fn double_line(ch: char) -> Option<[u8; 16]> {
    let mut g = [0u8; 16];
    // (is_horizontal, fixed coordinate, from, to)
    let strokes: &[(bool, usize, usize, usize)] = match ch {
        '═' => &[(true, 6, 0, 7), (true, 9, 0, 7)],
        '║' => &[(false, 2, 0, 15), (false, 5, 0, 15)],
        '╔' => &[(true, 6, 2, 7), (false, 2, 6, 15), (true, 9, 5, 7), (false, 5, 9, 15)],
        '╗' => &[(true, 6, 0, 5), (false, 5, 6, 15), (true, 9, 0, 2), (false, 2, 9, 15)],
        '╚' => &[(false, 2, 0, 9), (true, 9, 2, 7), (false, 5, 0, 6), (true, 6, 5, 7)],
        '╝' => &[(false, 5, 0, 9), (true, 9, 0, 5), (false, 2, 0, 6), (true, 6, 0, 2)],
        '╠' => &[(false, 2, 0, 15), (false, 5, 0, 6), (true, 6, 5, 7), (false, 5, 9, 15), (true, 9, 5, 7)],
        '╣' => &[(false, 5, 0, 15), (false, 2, 0, 6), (true, 6, 0, 2), (false, 2, 9, 15), (true, 9, 0, 2)],
        '╦' => &[(true, 6, 0, 7), (true, 9, 0, 2), (false, 2, 9, 15), (true, 9, 5, 7), (false, 5, 9, 15)],
        '╩' => &[(true, 9, 0, 7), (true, 6, 0, 2), (false, 2, 0, 6), (true, 6, 5, 7), (false, 5, 0, 6)],
        '╬' => &[
            (true, 6, 0, 2),
            (false, 2, 0, 6),
            (true, 6, 5, 7),
            (false, 5, 0, 6),
            (true, 9, 0, 2),
            (false, 2, 9, 15),
            (true, 9, 5, 7),
            (false, 5, 9, 15),
        ],
        _ => return None,
    };
    for &(horizontal, fixed, a, b) in strokes {
        for i in a..=b {
            if horizontal {
                g[fixed] |= 0x80 >> i;
            } else {
                g[i] |= 0x80 >> fixed;
            }
        }
    }
    Some(g)
}

fn glyph(ch: char) -> [u8; 16] {
    if let Some(g) = double_line(ch) {
        return g;
    }
    let f = font();
    if let Some(g) = f.get(&(ch as u32)) {
        return *g;
    }
    if let Some(g) = synth(ch) {
        return g;
    }
    *f.get(&('?' as u32)).unwrap_or(&[0u8; 16])
}

/// Save the screen as a PNG, each cell 8x16 pixels times `scale`.
pub fn save_png(scr: &Screen, path: &str, scale: usize) -> Result<(), String> {
    let cw = 8usize;
    let chh = 16usize;
    let w = scr.w.max(1) as usize * cw;
    let h = scr.h.max(1) as usize * chh;
    let mut px = vec![0u8; w * h * 3];
    for cy in 0..scr.h.max(0) as usize {
        for cx in 0..scr.w.max(0) as usize {
            let cell = scr.cells[cy * scr.w as usize + cx];
            let fg = PALETTE[(cell.st.fg & 15) as usize];
            let bg = PALETTE[(cell.st.bg & 15) as usize];
            let mut g = glyph(cell.ch);
            if cell.st.attr & BOLD != 0 {
                for v in g.iter_mut() {
                    *v |= *v >> 1;
                }
            }
            if cell.st.attr & UNDER != 0 {
                g[14] = 0xff;
            }
            if cell.st.attr & STRIKE != 0 {
                g[8] = 0xff;
            }
            let cursor_here = scr.cursor == Some((cx as i32, cy as i32));
            for (row, bits) in g.iter().enumerate() {
                for col in 0..8 {
                    let mut on = bits & (0x80 >> col) != 0;
                    if cursor_here && row >= 13 {
                        on = true;
                    }
                    let c = if on { fg } else { bg };
                    let o = ((cy * chh + row) * w + cx * cw + col) * 3;
                    px[o] = c.0;
                    px[o + 1] = c.1;
                    px[o + 2] = c.2;
                }
            }
        }
    }
    let scale = scale.max(1);
    let (ow, oh) = (w * scale, h * scale);
    let mut out = vec![0u8; ow * oh * 3];
    for y in 0..oh {
        for x in 0..ow {
            let s = ((y / scale) * w + x / scale) * 3;
            let d = (y * ow + x) * 3;
            out[d..d + 3].copy_from_slice(&px[s..s + 3]);
        }
    }
    if let Some(parent) = std::path::Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), ow as u32, oh as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header().map_err(|e| e.to_string())?;
    wr.write_image_data(&out).map_err(|e| e.to_string())?;
    Ok(())
}
