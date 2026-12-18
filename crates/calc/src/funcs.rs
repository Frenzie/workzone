//! The 57 built-in functions.

use crate::date::{date_to_serial, seconds_of_day, serial_to_date, today_serial};
use crate::eval::{bool_val, cmp_text, eval, finite, num, Ctx, NameVal};
use crate::format::round_to;
use crate::parse::{range_of, Expr};
use crate::value::{Range, Value};
use std::sync::atomic::{AtomicU64, Ordering};

const MANY: usize = 255;

macro_rules! functions {
    ($( $var:ident $name:literal $min:literal $max:expr ),* $(,)?) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub(crate) enum Func { $($var),* }

        impl Func {
            #[cfg(test)]
            pub(crate) const ALL: &'static [Func] = &[$(Func::$var),*];

            pub(crate) fn name(self) -> &'static str {
                match self { $(Func::$var => $name),* }
            }

            /// Smallest and largest number of arguments.
            pub(crate) fn arity(self) -> (usize, usize) {
                match self { $(Func::$var => ($min, $max)),* }
            }

            pub(crate) fn from_name(s: &str) -> Option<Func> {
                if s.len() > 8 {
                    return None;
                }
                let up = s.to_ascii_uppercase();
                match up.as_str() {
                    $($name => Some(Func::$var),)*
                    _ => None,
                }
            }
        }
    };
}

functions! {
    Abs "ABS" 1 1,
    Acos "ACOS" 1 1,
    Asin "ASIN" 1 1,
    Atan "ATAN" 1 1,
    Atan2 "ATAN2" 2 2,
    Avg "AVG" 1 MANY,
    Choose "CHOOSE" 2 MANY,
    Cols "COLS" 1 1,
    Cos "COS" 1 1,
    Count "COUNT" 1 MANY,
    Cterm "CTERM" 3 3,
    Date "DATE" 3 3,
    Day "DAY" 1 1,
    Ddb "DDB" 4 4,
    ErrF "ERR" 0 0,
    Exp "EXP" 1 1,
    False "FALSE" 0 0,
    Fv "FV" 3 3,
    Hlookup "HLOOKUP" 3 3,
    Hour "HOUR" 1 1,
    If "IF" 3 3,
    Index "INDEX" 3 3,
    Int "INT" 1 1,
    Irr "IRR" 2 2,
    Iserr "ISERR" 1 1,
    Isna "ISNA" 1 1,
    Ln "LN" 1 1,
    Log "LOG" 1 1,
    Max "MAX" 1 MANY,
    Min "MIN" 1 MANY,
    Minute "MINUTE" 1 1,
    Mod "MOD" 2 2,
    Month "MONTH" 1 1,
    Na "NA" 0 0,
    Now "NOW" 0 0,
    Npv "NPV" 2 MANY,
    Pi "PI" 0 0,
    Pmt "PMT" 3 3,
    Pv "PV" 3 3,
    Rand "RAND" 0 0,
    Rate "RATE" 3 3,
    Round "ROUND" 2 2,
    Rows "ROWS" 1 1,
    Second "SECOND" 1 1,
    Sin "SIN" 1 1,
    Sln "SLN" 3 3,
    Sqrt "SQRT" 1 1,
    Std "STD" 1 MANY,
    Sum "SUM" 1 MANY,
    Syd "SYD" 4 4,
    Tan "TAN" 1 1,
    Term "TERM" 3 3,
    Time "TIME" 3 3,
    True "TRUE" 0 0,
    Var "VAR" 1 MANY,
    Vlookup "VLOOKUP" 3 3,
    Year "YEAR" 1 1,
}

/// A function argument: either a block of cells or a single value.
enum Arg {
    Rng(Range),
    Val(Value),
}

fn arg(e: &Expr, ctx: &mut dyn Ctx) -> Arg {
    match e {
        Expr::Range(a, b) => Arg::Rng(range_of(a, b)),
        Expr::Ref(a) => Arg::Rng(Range::cell(a.r as usize, a.c as usize)),
        Expr::Paren(x) => arg(x, ctx),
        Expr::Name(n) => match ctx.name(n) {
            NameVal::Range(r) => Arg::Rng(r),
            _ => Arg::Val(eval(e, ctx)),
        },
        _ => Arg::Val(eval(e, ctx)),
    }
}

/// Evaluates the first `n` arguments as numbers. ERR wins over N/A.
fn nums(args: &[Expr], ctx: &mut dyn Ctx, n: usize) -> Result<[f64; 4], Value> {
    let mut out = [0.0; 4];
    let mut na = false;
    let mut err = args.len() < n;
    for (i, slot) in out.iter_mut().enumerate().take(n.min(4)) {
        match args.get(i).map(|a| eval(a, ctx)) {
            Some(Value::Err) | None => err = true,
            Some(Value::NA) => na = true,
            Some(v) => *slot = num(&v),
        }
    }
    if err {
        Err(Value::Err)
    } else if na {
        Err(Value::NA)
    } else {
        Ok(out)
    }
}

#[derive(Default)]
struct Stats {
    /// Cells that are not blank (errors included).
    nonblank: usize,
    /// Cells that take part in the arithmetic (numbers, and text as zero).
    n: usize,
    sum: f64,
    sumsq: f64,
    min: f64,
    max: f64,
    err: bool,
    na: bool,
}

impl Stats {
    fn add(&mut self, v: &Value) {
        let x = match v {
            Value::Empty => return,
            Value::Err => {
                self.nonblank += 1;
                self.err = true;
                return;
            }
            Value::NA => {
                self.nonblank += 1;
                self.na = true;
                return;
            }
            Value::Number(x) => *x,
            Value::Text(_) => 0.0,
        };
        self.nonblank += 1;
        if self.n == 0 {
            self.min = x;
            self.max = x;
        } else {
            self.min = self.min.min(x);
            self.max = self.max.max(x);
        }
        self.n += 1;
        self.sum += x;
        self.sumsq += x * x;
    }

    fn fault(&self) -> Option<Value> {
        if self.err {
            Some(Value::Err)
        } else if self.na {
            Some(Value::NA)
        } else {
            None
        }
    }
}

fn stats(args: &[Expr], ctx: &mut dyn Ctx) -> Stats {
    let mut st = Stats::default();
    for a in args {
        match arg(a, ctx) {
            Arg::Rng(rg) => ctx.scan(rg, &mut |v| st.add(v)),
            Arg::Val(v) => st.add(&v),
        }
    }
    st
}

/// The numbers of a list of arguments in order (blank cells skipped, text
/// as zero).
fn series(args: &[Expr], ctx: &mut dyn Ctx) -> Result<Vec<f64>, Value> {
    let mut out = Vec::new();
    let mut err = false;
    let mut na = false;
    let mut add = |v: &Value| match v {
        Value::Empty => {}
        Value::Err => err = true,
        Value::NA => na = true,
        other => out.push(num(other)),
    };
    for a in args {
        match arg(a, ctx) {
            Arg::Rng(rg) => ctx.scan(rg, &mut add),
            Arg::Val(v) => add(&v),
        }
    }
    if err {
        Err(Value::Err)
    } else if na {
        Err(Value::NA)
    } else {
        Ok(out)
    }
}

fn rand() -> f64 {
    static STATE: AtomicU64 = AtomicU64::new(0);
    let mut x = STATE.load(Ordering::Relaxed);
    if x == 0 {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        x = t ^ 0x9E37_79B9_7F4A_7C15;
        if x == 0 {
            x = 0x2545_F491_4F6C_DD1D;
        }
    }
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    STATE.store(x, Ordering::Relaxed);
    (x >> 11) as f64 / (1u64 << 53) as f64
}

fn lookup(args: &[Expr], ctx: &mut dyn Ctx, vertical: bool) -> Value {
    if args.len() < 3 {
        return Value::Err;
    }
    let before = ctx.pending();
    let key = eval(&args[0], ctx);
    let rg = match arg(&args[1], ctx) {
        Arg::Rng(rg) => rg,
        Arg::Val(_) => return Value::Err,
    };
    let off = match eval(&args[2], ctx) {
        Value::Err => return Value::Err,
        Value::NA => return Value::NA,
        v => num(&v).trunc(),
    };
    let (len, depth) = if vertical { (rg.rows(), rg.cols()) } else { (rg.cols(), rg.rows()) };
    if off < 0.0 || off >= depth as f64 {
        return Value::Err;
    }
    let off = off as usize;
    let at = |i: usize, k: usize| -> (usize, usize) {
        if vertical {
            (rg.r1 + i, rg.c1 + k)
        } else {
            (rg.r1 + k, rg.c1 + i)
        }
    };
    let mut best: Option<usize> = None;
    match key {
        Value::Err => return Value::Err,
        Value::NA => return Value::NA,
        Value::Text(t) => {
            for i in 0..len {
                let (r, c) = at(i, 0);
                if let Value::Text(s) = ctx.cell(r, c) {
                    if cmp_text(&s, &t) == std::cmp::Ordering::Equal {
                        best = Some(i);
                        break;
                    }
                }
            }
        }
        other => {
            let x = num(&other);
            for i in 0..len {
                let (r, c) = at(i, 0);
                match ctx.cell(r, c) {
                    Value::Number(n) => {
                        if n <= x {
                            best = Some(i);
                        } else if ctx.pending() == before {
                            break;
                        }
                    }
                    Value::Err => return Value::Err,
                    _ => {}
                }
            }
        }
    }
    if ctx.pending() != before {
        // Some of the table is not calculated yet; do not pick a cell.
        return Value::Number(0.0);
    }
    match best {
        Some(i) => {
            let (r, c) = at(i, off);
            ctx.cell(r, c)
        }
        None => Value::Err,
    }
}

/// Internal rate of return by Newton's method.
fn irr(guess: f64, flows: &[f64]) -> Value {
    if flows.len() < 2 || !flows.iter().any(|v| *v > 0.0) || !flows.iter().any(|v| *v < 0.0) {
        return Value::Err;
    }
    let mut r = guess;
    for _ in 0..100 {
        let base = 1.0 + r;
        if base <= 0.0 {
            return Value::Err;
        }
        let mut f = 0.0;
        let mut df = 0.0;
        let mut disc = 1.0;
        for (i, v) in flows.iter().enumerate() {
            f += v / disc;
            df -= i as f64 * v / (disc * base);
            disc *= base;
        }
        if !f.is_finite() || !df.is_finite() || df == 0.0 {
            return Value::Err;
        }
        let next = r - f / df;
        if !next.is_finite() {
            return Value::Err;
        }
        if (next - r).abs() < 1e-10 {
            return Value::Number(next);
        }
        r = next;
    }
    Value::Err
}

/// Calls a built-in function. Kept out of line so that the recursive
/// evaluator's own stack frame stays small.
#[inline(never)]
pub(crate) fn call(f: Func, args: &[Expr], ctx: &mut dyn Ctx) -> Value {
    macro_rules! n {
        ($count:expr) => {
            match nums(args, ctx, $count) {
                Ok(a) => a,
                Err(v) => return v,
            }
        };
    }
    match f {
        Func::Pi => Value::Number(std::f64::consts::PI),
        Func::True => Value::Number(1.0),
        Func::False => Value::Number(0.0),
        Func::ErrF => Value::Err,
        Func::Na => Value::NA,
        Func::Now => Value::Number(today_serial()),
        Func::Rand => Value::Number(rand()),

        Func::Abs => finite(n!(1)[0].abs()),
        Func::Int => finite(n!(1)[0].trunc()),
        Func::Sqrt => finite(n!(1)[0].sqrt()),
        Func::Exp => finite(n!(1)[0].exp()),
        Func::Ln => {
            let x = n!(1)[0];
            if x <= 0.0 {
                Value::Err
            } else {
                finite(x.ln())
            }
        }
        Func::Log => {
            let x = n!(1)[0];
            if x <= 0.0 {
                Value::Err
            } else {
                finite(x.log10())
            }
        }
        Func::Sin => finite(n!(1)[0].sin()),
        Func::Cos => finite(n!(1)[0].cos()),
        Func::Tan => finite(n!(1)[0].tan()),
        Func::Asin => finite(n!(1)[0].asin()),
        Func::Acos => finite(n!(1)[0].acos()),
        Func::Atan => finite(n!(1)[0].atan()),
        Func::Atan2 => {
            let a = n!(2);
            if a[0] == 0.0 && a[1] == 0.0 {
                Value::Err
            } else {
                finite(a[1].atan2(a[0]))
            }
        }
        Func::Mod => {
            let a = n!(2);
            if a[1] == 0.0 {
                Value::Err
            } else {
                finite(a[0] % a[1])
            }
        }
        Func::Round => {
            let a = n!(2);
            let places = a[1].trunc();
            if !(-14.0..=14.0).contains(&places) {
                Value::Err
            } else {
                finite(round_to(a[0], places as i32))
            }
        }

        Func::If => {
            if args.len() < 3 {
                return Value::Err;
            }
            let before = ctx.pending();
            let cond = eval(&args[0], ctx);
            if ctx.pending() != before {
                // The condition is not known yet; do not guess a branch.
                return Value::Number(0.0);
            }
            match cond {
                Value::Err => Value::Err,
                Value::NA => Value::NA,
                v => {
                    if num(&v) != 0.0 {
                        eval(&args[1], ctx)
                    } else {
                        eval(&args[2], ctx)
                    }
                }
            }
        }
        Func::Choose => {
            if args.len() < 2 {
                return Value::Err;
            }
            let before = ctx.pending();
            let pick = eval(&args[0], ctx);
            if ctx.pending() != before {
                return Value::Number(0.0);
            }
            match pick {
                Value::Err => Value::Err,
                Value::NA => Value::NA,
                v => {
                    let i = num(&v).trunc();
                    if i < 0.0 || i >= (args.len() - 1) as f64 {
                        Value::Err
                    } else {
                        eval(&args[1 + i as usize], ctx)
                    }
                }
            }
        }
        Func::Iserr => match args.first().map(|a| eval(a, ctx)) {
            Some(v) => bool_val(v == Value::Err),
            None => Value::Err,
        },
        Func::Isna => match args.first().map(|a| eval(a, ctx)) {
            Some(v) => bool_val(v == Value::NA),
            None => Value::Err,
        },

        Func::Sum | Func::Avg | Func::Count | Func::Min | Func::Max | Func::Std | Func::Var => {
            let st = stats(args, ctx);
            if f == Func::Count {
                return Value::Number(st.nonblank as f64);
            }
            if let Some(v) = st.fault() {
                return v;
            }
            if f == Func::Sum {
                return finite(st.sum);
            }
            if st.n == 0 {
                return Value::Err;
            }
            let n = st.n as f64;
            let mean = st.sum / n;
            match f {
                Func::Avg => finite(mean),
                Func::Min => Value::Number(st.min),
                Func::Max => Value::Number(st.max),
                _ => {
                    let var = (st.sumsq / n - mean * mean).max(0.0);
                    finite(if f == Func::Var { var } else { var.sqrt() })
                }
            }
        }

        Func::Cols | Func::Rows => match args.first().map(|a| arg(a, ctx)) {
            Some(Arg::Rng(rg)) => {
                let count = if f == Func::Cols { rg.cols() } else { rg.rows() };
                Value::Number(count as f64)
            }
            _ => Value::Err,
        },
        Func::Vlookup => lookup(args, ctx, true),
        Func::Hlookup => lookup(args, ctx, false),
        Func::Index => {
            if args.len() < 3 {
                return Value::Err;
            }
            let rg = match arg(&args[0], ctx) {
                Arg::Rng(rg) => rg,
                Arg::Val(_) => return Value::Err,
            };
            let before = ctx.pending();
            let a = match nums(&args[1..], ctx, 2) {
                Ok(a) => a,
                Err(v) => return v,
            };
            if ctx.pending() != before {
                return Value::Number(0.0);
            }
            let (col, row) = (a[0].trunc(), a[1].trunc());
            if col < 0.0 || row < 0.0 || col >= rg.cols() as f64 || row >= rg.rows() as f64 {
                Value::Err
            } else {
                ctx.cell(rg.r1 + row as usize, rg.c1 + col as usize)
            }
        }

        Func::Date => {
            let a = n!(3);
            let (y, m, d) = (a[0].trunc(), a[1].trunc(), a[2].trunc());
            let mut year = if (0.0..=179.0).contains(&y) {
                y as i64 + 1900
            } else if (1900.0..=2079.0).contains(&y) {
                y as i64
            } else {
                return Value::Err;
            };
            if !(-2400.0..=2400.0).contains(&m) || !(1.0..=31.0).contains(&d) {
                return Value::Err;
            }
            // Months past December roll into the following years, so that
            // DATE(YEAR(x),MONTH(x)+1,1) steps through a calendar.
            let m0 = m as i64 - 1;
            year += m0.div_euclid(12);
            let month = m0.rem_euclid(12) + 1;
            if !(1900..=2079).contains(&year) {
                return Value::Err;
            }
            match date_to_serial(year as i32, month as u32, d as u32) {
                Some(s) => Value::Number(s),
                None => Value::Err,
            }
        }
        Func::Day | Func::Month | Func::Year => {
            let x = n!(1)[0];
            match serial_to_date(x) {
                Some((y, m, d)) => Value::Number(match f {
                    Func::Day => d as f64,
                    Func::Month => m as f64,
                    _ => (y - 1900) as f64,
                }),
                None => Value::Err,
            }
        }
        Func::Time => {
            let a = n!(3);
            let (h, m, s) = (a[0].trunc(), a[1].trunc(), a[2].trunc());
            if !(0.0..24.0).contains(&h) || !(0.0..60.0).contains(&m) || !(0.0..60.0).contains(&s) {
                Value::Err
            } else {
                Value::Number((h * 3600.0 + m * 60.0 + s) / 86400.0)
            }
        }
        Func::Hour | Func::Minute | Func::Second => {
            let x = n!(1)[0];
            if x < 0.0 || x >= 65535.0 {
                return Value::Err;
            }
            let secs = seconds_of_day(x);
            Value::Number(match f {
                Func::Hour => secs / 3600,
                Func::Minute => secs / 60 % 60,
                _ => secs % 60,
            } as f64)
        }

        Func::Pmt => {
            let [principal, rate, term, _] = n!(3);
            if term == 0.0 || rate <= -1.0 {
                Value::Err
            } else if rate == 0.0 {
                finite(principal / term)
            } else {
                finite(principal * rate / (1.0 - (1.0 + rate).powf(-term)))
            }
        }
        Func::Pv => {
            let [payment, rate, term, _] = n!(3);
            if rate <= -1.0 {
                Value::Err
            } else if rate == 0.0 {
                finite(payment * term)
            } else {
                finite(payment * (1.0 - (1.0 + rate).powf(-term)) / rate)
            }
        }
        Func::Fv => {
            let [payment, rate, term, _] = n!(3);
            if rate <= -1.0 {
                Value::Err
            } else if rate == 0.0 {
                finite(payment * term)
            } else {
                finite(payment * ((1.0 + rate).powf(term) - 1.0) / rate)
            }
        }
        Func::Rate => {
            let [fv, pv, term, _] = n!(3);
            if pv == 0.0 || term == 0.0 || fv / pv < 0.0 {
                Value::Err
            } else {
                finite((fv / pv).powf(1.0 / term) - 1.0)
            }
        }
        Func::Term => {
            let [payment, rate, fv, _] = n!(3);
            if payment == 0.0 || rate <= -1.0 {
                Value::Err
            } else if rate == 0.0 {
                finite(fv / payment)
            } else {
                let x = 1.0 + fv * rate / payment;
                if x <= 0.0 {
                    Value::Err
                } else {
                    finite(x.ln() / (1.0 + rate).ln())
                }
            }
        }
        Func::Cterm => {
            let [rate, fv, pv, _] = n!(3);
            if rate <= -1.0 || rate == 0.0 || pv == 0.0 || fv / pv <= 0.0 {
                Value::Err
            } else {
                finite((fv / pv).ln() / (1.0 + rate).ln())
            }
        }
        Func::Sln => {
            let [cost, salvage, life, _] = n!(3);
            if life == 0.0 {
                Value::Err
            } else {
                finite((cost - salvage) / life)
            }
        }
        Func::Syd => {
            let [cost, salvage, life, period] = n!(4);
            if life <= 0.0 || period < 1.0 || period > life {
                Value::Err
            } else {
                finite((cost - salvage) * (life - period + 1.0) / (life * (life + 1.0) / 2.0))
            }
        }
        Func::Ddb => {
            let [cost, salvage, life, period] = n!(4);
            if life <= 0.0 || period < 1.0 || period > life || cost < 0.0 || salvage < 0.0 {
                return Value::Err;
            }
            // Book value at the start of the period, never below salvage.
            let factor = 1.0 - 2.0 / life;
            let before = if period == 1.0 {
                cost
            } else if factor <= 0.0 {
                salvage.min(cost)
            } else {
                (cost * factor.powf(period - 1.0)).max(salvage.min(cost))
            };
            let dep = (before * 2.0 / life).min(before - salvage).max(0.0);
            finite(dep)
        }
        Func::Npv => {
            if args.len() < 2 {
                return Value::Err;
            }
            let rate = match eval(&args[0], ctx) {
                Value::Err => return Value::Err,
                Value::NA => return Value::NA,
                v => num(&v),
            };
            let flows = match series(&args[1..], ctx) {
                Ok(v) => v,
                Err(v) => return v,
            };
            if rate <= -1.0 {
                return Value::Err;
            }
            let mut total = 0.0;
            let mut disc = 1.0;
            for v in flows {
                disc *= 1.0 + rate;
                total += v / disc;
            }
            finite(total)
        }
        Func::Irr => {
            if args.len() < 2 {
                return Value::Err;
            }
            let guess = match eval(&args[0], ctx) {
                Value::Err => return Value::Err,
                Value::NA => return Value::NA,
                v => num(&v),
            };
            match series(&args[1..], ctx) {
                Ok(flows) => irr(guess, &flows),
                Err(v) => v,
            }
        }
    }
}
