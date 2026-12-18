//! Charts drawn with character cells. Every cell is treated as two square
//! "pixels" (upper and lower half), which is enough for bars, lines and pies.

use calc::{Format, Range, Sheet, Value};
use tui::{Rect, Screen, Style, Theme, BOLD};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ChartKind {
    Bar,
    StackedBar,
    Bar100,
    Line,
    StackedLine,
    AreaLine,
    HiLoClose,
    Pie,
    XY,
}

impl ChartKind {
    /// The kinds offered on the Format menu, in menu order.
    pub const MENU: [ChartKind; 8] = [
        ChartKind::Bar,
        ChartKind::StackedBar,
        ChartKind::Bar100,
        ChartKind::Line,
        ChartKind::AreaLine,
        ChartKind::HiLoClose,
        ChartKind::Pie,
        ChartKind::XY,
    ];

    /// All kinds, in the order used in files.
    pub const ALL: [ChartKind; 9] = [
        ChartKind::Bar,
        ChartKind::StackedBar,
        ChartKind::Bar100,
        ChartKind::Line,
        ChartKind::StackedLine,
        ChartKind::AreaLine,
        ChartKind::HiLoClose,
        ChartKind::Pie,
        ChartKind::XY,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ChartKind::Bar => "~Bar",
            ChartKind::StackedBar => "~Stacked Bar",
            ChartKind::Bar100 => "~100% Bar",
            ChartKind::Line => "~Line",
            ChartKind::StackedLine => "Stacked Line",
            ChartKind::AreaLine => "~Area Line",
            ChartKind::HiLoClose => "Hi-Lo-~Close",
            ChartKind::Pie => "~Pie",
            ChartKind::XY => "~X-Y",
        }
    }

    fn index(self) -> usize {
        ChartKind::ALL.iter().position(|k| *k == self).unwrap_or(0)
    }
}

#[derive(Clone, Debug)]
pub struct Chart {
    pub name: String,
    pub kind: ChartKind,
    pub y: [Option<Range>; 6],
    pub x: Option<Range>,
    pub title: String,
    pub subtitle: String,
    pub x_title: String,
    pub y_title: String,
    pub legends: [String; 6],
    pub show_legend: bool,
    pub show_border: bool,
    pub show_grid: bool,
    /// Y-axis limits and tick interval; `None` means automatic.
    pub y_min: Option<f64>,
    pub y_max: Option<f64>,
    pub y_step: Option<f64>,
    /// Show every n-th category label.
    pub label_freq: usize,
    /// Use patterns instead of colours on screen.
    pub bw: bool,
}

fn esc(s: &str) -> String {
    s.replace('%', "%25").replace('|', "%7C").replace('\n', " ")
}

fn unesc(s: &str) -> String {
    s.replace("%7C", "|").replace("%25", "%")
}

impl Chart {
    pub fn new(name: String) -> Chart {
        Chart {
            name,
            kind: ChartKind::Bar,
            y: [None; 6],
            x: None,
            title: String::new(),
            subtitle: String::new(),
            x_title: String::new(),
            y_title: String::new(),
            legends: Default::default(),
            show_legend: true,
            show_border: false,
            show_grid: false,
            y_min: None,
            y_max: None,
            y_step: None,
            label_freq: 1,
            bw: false,
        }
    }

    /// One line of text holding the whole chart definition.
    pub fn to_line(&self) -> String {
        let mut f: Vec<String> = vec![esc(&self.name), self.kind.index().to_string()];
        for r in self.y.iter().chain(std::iter::once(&self.x)) {
            f.push(r.map(|r| r.name()).unwrap_or_default());
        }
        for s in [&self.title, &self.subtitle, &self.x_title, &self.y_title] {
            f.push(esc(s));
        }
        for s in &self.legends {
            f.push(esc(s));
        }
        f.push(format!("{}{}{}{}", self.show_legend as u8, self.show_border as u8, self.show_grid as u8, self.bw as u8));
        for v in [self.y_min, self.y_max, self.y_step] {
            f.push(v.map(|v| v.to_string()).unwrap_or_default());
        }
        f.push(self.label_freq.to_string());
        f.join("|")
    }

    pub fn from_line(s: &str) -> Option<Chart> {
        let f: Vec<&str> = s.split('|').collect();
        if f.len() < 20 {
            return None;
        }
        let mut c = Chart::new(unesc(f[0]));
        c.kind = *ChartKind::ALL.get(f[1].parse::<usize>().ok()?)?;
        for i in 0..6 {
            c.y[i] = calc::parse_range(f[2 + i]);
        }
        c.x = calc::parse_range(f[8]);
        c.title = unesc(f[9]);
        c.subtitle = unesc(f[10]);
        c.x_title = unesc(f[11]);
        c.y_title = unesc(f[12]);
        for i in 0..6 {
            c.legends[i] = unesc(f[13 + i]);
        }
        let flags: Vec<bool> = f[19].chars().map(|ch| ch == '1').collect();
        if flags.len() >= 3 {
            c.show_legend = flags[0];
            c.show_border = flags[1];
            c.show_grid = flags[2];
        }
        c.bw = flags.get(3).copied().unwrap_or(false);
        if f.len() >= 24 {
            c.y_min = f[20].parse().ok();
            c.y_max = f[21].parse().ok();
            c.y_step = f[22].parse().ok();
            c.label_freq = f[23].parse().unwrap_or(1).max(1);
        }
        Some(c)
    }

    /// Build a chart from the selected cells. More columns than rows means each
    /// row is a series, otherwise each column is. A leading column (or row) of
    /// text becomes the category labels, a leading row (or column) of text the
    /// legends. At most six series are taken.
    pub fn from_selection(sheet: &Sheet, sel: Range, name: String) -> Option<Chart> {
        let used = sheet.used_range()?;
        if sel.r1 > used.r2 || sel.c1 > used.c2 {
            return None;
        }
        let sel = Range::new(sel.r1, sel.c1, sel.r2.min(used.r2), sel.c2.min(used.c2));
        let by_rows = sel.cols() > sel.rows();
        // work in "series x point" coordinates
        let (ns, np) = if by_rows { (sel.rows(), sel.cols()) } else { (sel.cols(), sel.rows()) };
        let at = |s: usize, p: usize| -> (usize, usize) {
            if by_rows {
                (sel.r1 + s, sel.c1 + p)
            } else {
                (sel.r1 + p, sel.c1 + s)
            }
        };
        let is_text = |s: usize, p: usize| matches!(sheet.value(at(s, p).0, at(s, p).1), Value::Text(_));
        let is_num = |s: usize, p: usize| matches!(sheet.value(at(s, p).0, at(s, p).1), Value::Number(_));
        // is the first "point" position a line of legends?
        let head = np > 1 && (0..ns).any(|s| is_text(s, 0)) && !(0..ns).any(|s| is_num(s, 0));
        let p0 = if head { 1 } else { 0 };
        // is the first series really the labels?
        let labels = ns > 1 && (p0..np).any(|p| is_text(0, p)) && !(p0..np).any(|p| is_num(0, p));
        let s0 = if labels { 1 } else { 0 };
        let span = |s: usize| -> Range {
            let (a, b) = (at(s, p0), at(s, np - 1));
            Range::new(a.0, a.1, b.0, b.1)
        };
        let mut c = Chart::new(name);
        let mut k = 0;
        for s in s0..ns {
            if k >= 6 {
                break;
            }
            if !(p0..np).any(|p| is_num(s, p)) {
                continue;
            }
            c.y[k] = Some(span(s));
            if head {
                let (r, col) = at(s, 0);
                c.legends[k] = sheet.display(r, col).trim().to_string();
            }
            k += 1;
        }
        if k == 0 {
            return None;
        }
        if labels {
            c.x = Some(span(0));
        }
        Some(c)
    }
}

// ---- drawing ----

const COLOURS: [u8; 6] = [14, 2, 15, 13, 4, 7];
const PATTERNS: [char; 6] = ['#', '%', '+', '=', 'o', '*'];

struct Grid {
    w: i32,
    h: i32,
    px: Vec<Option<u8>>,
}

impl Grid {
    fn new(w: i32, h: i32) -> Grid {
        Grid { w, h, px: vec![None; (w.max(0) * h.max(0)) as usize] }
    }

    fn set(&mut self, x: i32, y: i32, c: u8) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            self.px[(y * self.w + x) as usize] = Some(c);
        }
    }

    fn get(&self, x: i32, y: i32) -> Option<u8> {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            self.px[(y * self.w + x) as usize]
        } else {
            None
        }
    }

    fn rect(&mut self, x: i32, y0: i32, w: i32, y1: i32, c: u8) {
        for y in y0..y1 {
            for xx in x..x + w {
                self.set(xx, y, c);
            }
        }
    }

    fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: u8) {
        let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
        let (sx, sy) = (if x0 < x1 { 1 } else { -1 }, if y0 < y1 { 1 } else { -1 });
        let (mut x, mut y, mut err) = (x0, y0, dx + dy);
        loop {
            self.set(x, y, c);
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }

    /// Copy the pixels to the screen, two per character cell.
    fn blit(&self, scr: &mut Screen, x0: i32, y0: i32, base: Style, colour: bool) {
        for cy in 0..self.h / 2 {
            for cx in 0..self.w {
                let (t, b) = (self.get(cx, cy * 2), self.get(cx, cy * 2 + 1));
                let (x, y) = (x0 + cx, y0 + cy);
                if !colour {
                    if let Some(k) = b.or(t) {
                        scr.put(x, y, PATTERNS[k as usize % 6], base);
                    }
                    continue;
                }
                let col = |k: u8| COLOURS[k as usize % 6];
                match (t, b) {
                    (None, None) => {}
                    (Some(a), Some(c)) if a == c => scr.put(x, y, '█', Style::new(col(a), base.bg)),
                    (Some(a), Some(c)) => scr.put(x, y, '▀', Style::new(col(a), col(c))),
                    (Some(a), None) => scr.put(x, y, '▀', Style::new(col(a), base.bg)),
                    (None, Some(c)) => scr.put(x, y, '▄', Style::new(col(c), base.bg)),
                }
            }
        }
    }
}

struct Scale {
    min: f64,
    max: f64,
    step: f64,
}

fn nice_step(range: f64, target: f64) -> f64 {
    let raw = (range / target).max(1e-12);
    let mag = 10f64.powf(raw.log10().floor());
    let n = raw / mag;
    let s = if n <= 1.0 {
        1.0
    } else if n <= 2.0 {
        2.0
    } else if n <= 5.0 {
        5.0
    } else {
        10.0
    };
    s * mag
}

fn scale_for(lo: f64, hi: f64, include_zero: bool, ticks: f64) -> Scale {
    let (mut lo, mut hi) = if include_zero { (lo.min(0.0), hi.max(0.0)) } else { (lo, hi) };
    if !(hi > lo) {
        hi = lo + 1.0;
        if !include_zero {
            lo -= 1.0;
        }
    }
    let step = nice_step(hi - lo, ticks);
    Scale { min: (lo / step).floor() * step, max: (hi / step).ceil() * step, step }
}

fn num_label(v: f64) -> String {
    let v = if v.abs() < 1e-9 { 0.0 } else { v };
    calc::format_value(&Value::Number(v), Format::General, 9).trim().to_string()
}

fn values(sheet: &Sheet, r: Range) -> Vec<Option<f64>> {
    let mut v = Vec::new();
    for row in r.r1..=r.r2 {
        for col in r.c1..=r.c2 {
            v.push(sheet.value(row, col).as_number());
        }
    }
    v
}

/// A title or legend is either plain text or the name of a cell holding the text.
pub fn title_text(sheet: &Sheet, s: &str) -> String {
    match calc::parse_cell_ref(s.trim()) {
        Some((r, c)) => sheet.display(r, c).trim().to_string(),
        None => s.to_string(),
    }
}

fn centre(scr: &mut Screen, area: Rect, y: i32, s: &str, st: Style) {
    let s: String = s.chars().take(area.w.max(0) as usize).collect();
    let len = s.chars().count() as i32;
    scr.print(area.x + (area.w - len) / 2, y, &s, st);
}

/// Draw a chart into `r`. With `colour` off only plain characters are used,
/// which is what goes to the printer.
pub fn draw(scr: &mut Screen, r: Rect, chart: &Chart, sheet: &Sheet, theme: &Theme, colour: bool) {
    let base = theme.text;
    let colour = colour && !chart.bw;
    let (title, subtitle) = (title_text(sheet, &chart.title), title_text(sheet, &chart.subtitle));
    let (x_title, y_title) = (title_text(sheet, &chart.x_title), title_text(sheet, &chart.y_title));
    let mut area = r;
    if chart.show_border {
        scr.frame(r, base, false);
        area = r.inset(1);
    }
    if area.w < 24 || area.h < 8 {
        return;
    }
    let mut top = area.y;
    if !title.is_empty() {
        centre(scr, area, top, &title, base.with(BOLD));
        top += 1;
    }
    if !subtitle.is_empty() {
        centre(scr, area, top, &subtitle, base);
        top += 1;
    }
    let series: Vec<(usize, Vec<Option<f64>>)> = chart.y.iter().enumerate().filter_map(|(i, r)| r.map(|r| (i, values(sheet, r)))).collect();
    let n = series.iter().map(|(_, v)| v.len()).max().unwrap_or(0);
    if series.is_empty() || n == 0 {
        centre(scr, area, area.y + area.h / 2, "No series defined. Choose a Y-Series from the Data menu.", base);
        return;
    }
    let labels: Vec<String> = match chart.x {
        Some(xr) => {
            let mut v = Vec::new();
            for row in xr.r1..=xr.r2 {
                for col in xr.c1..=xr.c2 {
                    v.push(sheet.display(row, col).trim().to_string());
                }
            }
            v
        }
        None => (1..=n).map(|i| i.to_string()).collect(),
    };
    let mut bottom = area.bottom();
    if chart.kind == ChartKind::Pie {
        draw_pie(scr, Rect::new(area.x, top, area.w, bottom - top), &series[0].1, &labels, base, colour, chart.show_legend);
        return;
    }
    if chart.show_legend {
        bottom -= 1;
        let items: Vec<(usize, String)> = series
            .iter()
            .enumerate()
            .map(|(k, (i, _))| (k, if chart.legends[*i].is_empty() { format!("Series {}", i + 1) } else { title_text(sheet, &chart.legends[*i]) }))
            .collect();
        let total: i32 = items.iter().map(|(_, s)| s.chars().count() as i32 + 4).sum();
        let mut x = area.x + ((area.w - total) / 2).max(0);
        for (k, s) in items {
            if colour {
                scr.put(x, bottom, '■', Style::new(COLOURS[k % 6], base.bg));
            } else {
                scr.put(x, bottom, PATTERNS[k % 6], base);
            }
            x = scr.print(x + 2, bottom, &s, base) + 2;
        }
    }
    if !x_title.is_empty() {
        bottom -= 1;
        centre(scr, area, bottom, &x_title, base);
    }
    if !y_title.is_empty() {
        scr.print(area.x + 1, top, &y_title, base);
        top += 1;
    }
    let lab_w = 9;
    let plot = Rect::new(area.x + lab_w + 1, top, area.w - lab_w - 3, bottom - top - 2);
    if plot.w < 8 || plot.h < 3 {
        return;
    }
    let (gw, gh) = (plot.w, plot.h * 2);
    let mut grid = Grid::new(gw, gh);
    let num = |k: usize, i: usize| -> Option<f64> { series[k].1.get(i).copied().flatten() };
    let m = series.len();

    // value range
    let stacked = matches!(chart.kind, ChartKind::StackedBar | ChartKind::StackedLine | ChartKind::AreaLine);
    let (mut lo, mut hi) = (0.0f64, 0.0f64);
    if chart.kind == ChartKind::Bar100 {
        hi = 100.0;
    } else if stacked {
        for i in 0..n {
            let pos: f64 = (0..m).filter_map(|k| num(k, i)).filter(|v| *v > 0.0).sum();
            let neg: f64 = (0..m).filter_map(|k| num(k, i)).filter(|v| *v < 0.0).sum();
            hi = hi.max(pos);
            lo = lo.min(neg);
        }
    } else {
        for k in 0..m {
            for i in 0..n {
                if let Some(v) = num(k, i) {
                    hi = hi.max(v);
                    lo = lo.min(v);
                }
            }
        }
    }
    let mut sc = scale_for(lo, hi, true, (plot.h as f64 / 3.0).clamp(2.0, 6.0));
    if let Some(v) = chart.y_min {
        sc.min = v;
    }
    if let Some(v) = chart.y_max {
        sc.max = v;
    }
    if !(sc.max > sc.min) {
        sc.max = sc.min + 1.0;
    }
    if let Some(v) = chart.y_step.filter(|v| *v > 0.0 && (sc.max - sc.min) / *v <= plot.h as f64) {
        sc.step = v;
    } else if chart.y_min.is_some() || chart.y_max.is_some() {
        sc.step = nice_step(sc.max - sc.min, (plot.h as f64 / 3.0).clamp(2.0, 6.0));
    }
    let yb = |v: f64| -> i32 { (((sc.max - v) / (sc.max - sc.min)) * gh as f64).round() as i32 };
    let yp = |v: f64| -> i32 { yb(v).clamp(0, gh - 1) };

    // axes, tick labels and grid lines
    for y in plot.y..plot.y + plot.h {
        scr.put(plot.x - 1, y, '│', base);
    }
    scr.put(plot.x - 1, plot.y + plot.h, '└', base);
    for x in plot.x..plot.x + plot.w {
        scr.put(x, plot.y + plot.h, '─', base);
    }
    let mut v = sc.min;
    while v <= sc.max + sc.step * 0.001 {
        let row = plot.y + yb(v) / 2;
        let text = if chart.kind == ChartKind::Bar100 { format!("{}%", num_label(v)) } else { num_label(v) };
        let len = text.chars().count() as i32;
        scr.print(plot.x - 2 - len, row, &text, base);
        if row < plot.y + plot.h {
            scr.put(plot.x - 1, row, '┤', base);
            if chart.show_grid || (v.abs() < sc.step * 0.001 && sc.min < 0.0) {
                for x in plot.x..plot.x + plot.w {
                    scr.put(x, row, '·', base);
                }
            }
        }
        v += sc.step;
    }

    // where each category sits
    let group = |i: usize| -> (i32, i32) {
        let a = (i as f64 * gw as f64 / n as f64) as i32;
        let b = ((i + 1) as f64 * gw as f64 / n as f64) as i32;
        (a, (b - a).max(1))
    };
    let mid = |i: usize| -> i32 {
        let (a, w) = group(i);
        a + w / 2
    };
    let mut x_labels = true;

    match chart.kind {
        ChartKind::Bar => {
            for i in 0..n {
                let (gx, w) = group(i);
                let usable = if w > m as i32 { w - 1 } else { w };
                let bw = (usable / m as i32).max(1);
                let off = ((w - bw * m as i32) / 2).max(0);
                for k in 0..m {
                    if let Some(v) = num(k, i) {
                        let (mut a, mut b) = (yb(v.max(0.0)), yb(v.min(0.0)));
                        if a == b && v != 0.0 {
                            if v > 0.0 {
                                a -= 1;
                            } else {
                                b += 1;
                            }
                        }
                        grid.rect(gx + off + k as i32 * bw, a, bw, b, k as u8);
                    }
                }
            }
        }
        ChartKind::StackedBar | ChartKind::Bar100 => {
            for i in 0..n {
                let (gx, w) = group(i);
                let bw = (w - 1).clamp(1, 10);
                let off = (w - bw) / 2;
                let total: f64 = (0..m).filter_map(|k| num(k, i)).map(f64::abs).sum();
                let (mut up, mut down) = (0.0f64, 0.0f64);
                for k in 0..m {
                    let Some(mut v) = num(k, i) else { continue };
                    if chart.kind == ChartKind::Bar100 {
                        if total == 0.0 {
                            continue;
                        }
                        v = v.abs() / total * 100.0;
                    }
                    if v >= 0.0 {
                        grid.rect(gx + off, yb(up + v), bw, yb(up), k as u8);
                        up += v;
                    } else {
                        grid.rect(gx + off, yb(down), bw, yb(down + v), k as u8);
                        down += v;
                    }
                }
            }
        }
        ChartKind::Line | ChartKind::StackedLine => {
            let mut acc = vec![0.0f64; n];
            for k in 0..m {
                let mut prev: Option<(i32, i32)> = None;
                for i in 0..n {
                    let Some(mut v) = num(k, i) else {
                        prev = None;
                        continue;
                    };
                    if chart.kind == ChartKind::StackedLine {
                        acc[i] += v;
                        v = acc[i];
                    }
                    let p = (mid(i), yp(v));
                    match prev {
                        Some(q) => grid.line(q.0, q.1, p.0, p.1, k as u8),
                        None => grid.set(p.0, p.1, k as u8),
                    }
                    prev = Some(p);
                }
            }
        }
        ChartKind::AreaLine => {
            // paint from the top layer down so lower layers cover the rest
            let mut tops: Vec<Vec<f64>> = Vec::new();
            let mut acc = vec![0.0f64; n];
            for k in 0..m {
                for i in 0..n {
                    acc[i] += num(k, i).unwrap_or(0.0).max(0.0);
                }
                tops.push(acc.clone());
            }
            for k in (0..m).rev() {
                for x in 0..gw {
                    // interpolate between category centres
                    let v = if n == 1 {
                        tops[k][0]
                    } else {
                        let (x0, x1) = (mid(0), mid(n - 1));
                        let f = ((x - x0) as f64 / (x1 - x0).max(1) as f64).clamp(0.0, 1.0) * (n - 1) as f64;
                        let i = (f.floor() as usize).min(n - 2);
                        let t = f - i as f64;
                        tops[k][i] * (1.0 - t) + tops[k][i + 1] * t
                    };
                    grid.rect(x, yb(v), 1, yb(0.0), k as u8);
                }
            }
        }
        ChartKind::HiLoClose => {
            for i in 0..n {
                let x = mid(i);
                if let (Some(h), Some(l)) = (num(0, i), if m > 1 { num(1, i) } else { None }) {
                    grid.line(x, yp(h), x, yp(l), 0);
                } else if let Some(h) = num(0, i) {
                    grid.set(x, yp(h), 0);
                }
                for k in 2..m {
                    if let Some(c) = num(k, i) {
                        grid.set(x, yp(c), k as u8);
                        grid.set(x + 1, yp(c), k as u8);
                    }
                }
            }
        }
        ChartKind::XY => {
            x_labels = false;
            let xs: Vec<Option<f64>> = match chart.x {
                Some(xr) => values(sheet, xr),
                None => (1..=n).map(|i| Some(i as f64)).collect(),
            };
            let (mut xlo, mut xhi) = (f64::MAX, f64::MIN);
            for v in xs.iter().flatten() {
                xlo = xlo.min(*v);
                xhi = xhi.max(*v);
            }
            if xlo > xhi {
                xlo = 0.0;
                xhi = 1.0;
            }
            let xs_scale = scale_for(xlo, xhi, false, 4.0);
            let xp = |v: f64| -> i32 { (((v - xs_scale.min) / (xs_scale.max - xs_scale.min)) * (gw - 1) as f64).round() as i32 };
            for k in 0..m {
                let mut prev: Option<(i32, i32)> = None;
                for i in 0..n {
                    let (Some(x), Some(y)) = (xs.get(i).copied().flatten(), num(k, i)) else {
                        prev = None;
                        continue;
                    };
                    let p = (xp(x), yp(y));
                    match prev {
                        Some(q) => grid.line(q.0, q.1, p.0, p.1, k as u8),
                        None => grid.set(p.0, p.1, k as u8),
                    }
                    prev = Some(p);
                }
            }
            let mut v = xs_scale.min;
            let mut last_end = i32::MIN;
            while v <= xs_scale.max + xs_scale.step * 0.001 {
                let text = num_label(v);
                let len = text.chars().count() as i32;
                let x = (plot.x + xp(v) - len / 2).min(plot.x + plot.w - len);
                if x > last_end {
                    scr.print(x, plot.y + plot.h + 1, &text, base);
                    last_end = x + len;
                }
                v += xs_scale.step;
            }
        }
        ChartKind::Pie => {}
    }
    grid.blit(scr, plot.x, plot.y, base, colour);

    if x_labels {
        let mut last_end = i32::MIN;
        for i in (0..n).step_by(chart.label_freq.max(1)) {
            let Some(l) = labels.get(i) else { break };
            let (gx, w) = group(i);
            let maxlen = if w >= 4 { w - 1 } else { 6 };
            let text: String = l.chars().take(maxlen as usize).collect();
            let len = text.chars().count() as i32;
            let x = plot.x + gx + (w - len) / 2;
            if x > last_end && x + len <= plot.x + plot.w + 1 && x >= plot.x - 1 {
                scr.print(x, plot.y + plot.h + 1, &text, base);
                last_end = x + len;
            }
        }
    }
}

fn draw_pie(scr: &mut Screen, area: Rect, vals: &[Option<f64>], labels: &[String], base: Style, colour: bool, legend: bool) {
    let slices: Vec<(usize, f64)> = vals.iter().enumerate().filter_map(|(i, v)| v.filter(|v| *v > 0.0).map(|v| (i, v))).collect();
    let total: f64 = slices.iter().map(|s| s.1).sum();
    if slices.is_empty() || total <= 0.0 {
        centre(scr, area, area.y + area.h / 2, "A pie chart needs positive numbers in the 1st Y-Series.", base);
        return;
    }
    let legend_w = if legend { (area.w / 3).clamp(16, 30) } else { 0 };
    let pw = area.w - legend_w;
    let ph = area.h - 1;
    let d = pw.min(ph * 2).max(4);
    let (gw, gh) = (d, d);
    let mut grid = Grid::new(gw, gh + gh % 2);
    let (cx, cy, rad) = (d as f64 / 2.0, d as f64 / 2.0, d as f64 / 2.0);
    let ns = slices.len();
    let colour_of = |k: usize| -> u8 {
        if k == ns - 1 && k % 6 == 0 && ns > 1 {
            3
        } else {
            (k % 6) as u8
        }
    };
    for y in 0..gh {
        for x in 0..gw {
            let (dx, dy) = (x as f64 + 0.5 - cx, y as f64 + 0.5 - cy);
            if dx * dx + dy * dy > rad * rad {
                continue;
            }
            let mut a = dx.atan2(-dy);
            if a < 0.0 {
                a += std::f64::consts::TAU;
            }
            let frac = a / std::f64::consts::TAU * total;
            let mut acc = 0.0;
            let mut k = ns - 1;
            for (j, s) in slices.iter().enumerate() {
                acc += s.1;
                if frac < acc {
                    k = j;
                    break;
                }
            }
            grid.set(x, y, colour_of(k));
        }
    }
    let x0 = area.x + (pw - d) / 2;
    let y0 = area.y + ((ph - d / 2) / 2).max(0);
    grid.blit(scr, x0, y0, base, colour);
    if legend {
        let lx = area.x + pw + 1;
        let mut y = area.y + ((area.h - ns as i32) / 2).max(0);
        for (k, (i, v)) in slices.iter().enumerate() {
            if y >= area.bottom() {
                break;
            }
            let c = colour_of(k);
            if colour {
                scr.put(lx, y, '■', Style::new(COLOURS[c as usize % 6], base.bg));
            } else {
                scr.put(lx, y, PATTERNS[c as usize % 6], base);
            }
            let name = labels.get(*i).cloned().unwrap_or_else(|| (i + 1).to_string());
            let pct = format!("{:.1}%", v / total * 100.0);
            let room = (legend_w - 4 - pct.len() as i32 - 1).max(1) as usize;
            let name: String = name.chars().take(room).collect();
            scr.print(lx + 2, y, &format!("{:<room$} {}", name, pct, room = room), base);
            y += 1;
        }
    }
}

// ---- charts stored in worksheet files ----

fn le16(b: &[u8], at: usize) -> usize {
    b.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]]) as usize).unwrap_or(0xFFFF)
}

fn file_range(b: &[u8], at: usize) -> Option<Range> {
    let (c1, r1, c2, r2) = (le16(b, at), le16(b, at + 2), le16(b, at + 4), le16(b, at + 6));
    if c1 >= calc::MAX_COLS || c2 >= calc::MAX_COLS || r1 >= calc::MAX_ROWS || r2 >= calc::MAX_ROWS {
        return None;
    }
    Some(Range::new(r1, c1, r2, c2))
}

fn file_text(b: &[u8], at: usize, len: usize) -> String {
    let s = b.get(at..(at + len).min(b.len())).unwrap_or(&[]);
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    s[..end].iter().map(|&c| if (32..127).contains(&c) { c as char } else { '?' }).collect::<String>().trim().to_string()
}

fn chart_from_record(name: String, b: &[u8]) -> Chart {
    let mut c = Chart::new(name);
    c.x = file_range(b, 0);
    for i in 0..6 {
        c.y[i] = file_range(b, 8 + i * 8);
    }
    c.kind = match b.get(104).copied().unwrap_or(1) {
        0 => ChartKind::XY,
        2 => ChartKind::Pie,
        3 => ChartKind::AreaLine,
        4 => ChartKind::Line,
        5 => ChartKind::StackedBar,
        6 => ChartKind::Bar100,
        7 => ChartKind::HiLoClose,
        _ => ChartKind::Bar,
    };
    c.show_grid = matches!(b.get(105), Some(1) | Some(3));
    if b.get(136) == Some(&0xFF) && b.len() >= 153 {
        let f = |at: usize| f64::from_le_bytes(b[at..at + 8].try_into().unwrap_or([0; 8]));
        let (lo, hi) = (f(137), f(145));
        if hi > lo {
            c.y_min = Some(lo);
            c.y_max = Some(hi);
        }
    }
    c.title = file_text(b, 153, 40);
    c.subtitle = file_text(b, 193, 40);
    c.x_title = file_text(b, 233, 40);
    c.y_title = file_text(b, 273, 40);
    for i in 0..6 {
        c.legends[i] = file_text(b, 313 + i * 20, 20);
    }
    c
}

/// Read the chart definitions out of a worksheet file: the standard graph
/// record, its name record, and the extension record that lets titles point
/// at cells.
pub fn charts_from_wks(bytes: &[u8]) -> Vec<Chart> {
    let mut out: Vec<Chart> = Vec::new();
    let mut name: Option<String> = None;
    let mut i = 0;
    while i + 4 <= bytes.len() {
        let t = le16(bytes, i);
        let n = le16(bytes, i + 2);
        let body = match bytes.get(i + 4..i + 4 + n) {
            Some(b) => b,
            None => break,
        };
        match t {
            0x41 => name = Some(file_text(body, 0, 16)),
            0x2D if n >= 433 => {
                let c = chart_from_record(name.take().unwrap_or_default(), body);
                if c.y.iter().any(|y| y.is_some()) {
                    out.push(c);
                }
            }
            0x2E if n >= 16 + 433 => {
                let c = chart_from_record(file_text(body, 0, 16), &body[16..]);
                if c.y.iter().any(|y| y.is_some()) {
                    out.push(c);
                }
            }
            0x5414 if n >= 0x7B => {
                if let Some(c) = out.last_mut() {
                    let cell = |at: usize| -> Option<String> {
                        let (col, row) = (le16(body, at), le16(body, at + 2));
                        (col < calc::MAX_COLS && row < calc::MAX_ROWS).then(|| calc::cell_name(row, col))
                    };
                    for (k, at) in [0x6B, 0x6F, 0x73, 0x77].into_iter().enumerate() {
                        if let Some(s) = cell(at) {
                            match k {
                                0 => c.title = s,
                                1 => c.subtitle = s,
                                2 => c.x_title = s,
                                _ => c.y_title = s,
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        i += 4 + n;
    }
    for (k, c) in out.iter_mut().enumerate() {
        if c.name.is_empty() {
            c.name = format!("Chart{}", k + 1);
        }
    }
    out.truncate(8);
    out
}
