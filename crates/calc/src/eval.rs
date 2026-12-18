//! Expression evaluation.

use crate::funcs::{self, Func};
use crate::parse::{parse_formula, BinOp, Expr, ParseEnv, UnOp};
use crate::value::{Range, Value};
use std::cmp::Ordering;

/// What a name stands for.
pub(crate) enum NameVal {
    Range(Range),
    Value(Value),
    Unknown,
}

/// Where an expression gets its cells and names from.
pub(crate) trait Ctx {
    /// The value of one cell.
    fn cell(&mut self, r: usize, c: usize) -> Value;
    /// Calls `f` for every non-blank cell of the range, row by row.
    fn scan(&mut self, rg: Range, f: &mut dyn FnMut(&Value));
    fn name(&mut self, name: &str) -> NameVal;
    /// How many cells were found not yet calculated so far. While this
    /// grows, results are provisional and lazy branches are not taken.
    fn pending(&self) -> usize {
        0
    }
}

/// Text and blanks count as zero in arithmetic.
pub(crate) fn num(v: &Value) -> f64 {
    match v {
        Value::Number(n) => *n,
        _ => 0.0,
    }
}

pub(crate) fn finite(x: f64) -> Value {
    if x.is_finite() {
        Value::Number(x)
    } else {
        Value::Err
    }
}

pub(crate) fn bool_val(b: bool) -> Value {
    Value::Number(if b { 1.0 } else { 0.0 })
}

pub(crate) fn cmp_text(a: &str, b: &str) -> Ordering {
    a.to_lowercase().cmp(&b.to_lowercase())
}

fn binary(op: BinOp, a: Value, b: Value) -> Value {
    if matches!(a, Value::Err) || matches!(b, Value::Err) {
        return Value::Err;
    }
    if matches!(a, Value::NA) || matches!(b, Value::NA) {
        return Value::NA;
    }
    if op.is_comparison() {
        let ord = match (&a, &b) {
            (Value::Text(x), Value::Text(y)) => Some(cmp_text(x, y)),
            (Value::Text(x), Value::Empty) => Some(cmp_text(x, "")),
            (Value::Empty, Value::Text(y)) => Some(cmp_text("", y)),
            _ => num(&a).partial_cmp(&num(&b)),
        };
        let ord = match ord {
            Some(o) => o,
            None => return Value::Err,
        };
        return bool_val(match op {
            BinOp::Eq => ord == Ordering::Equal,
            BinOp::Ne => ord != Ordering::Equal,
            BinOp::Lt => ord == Ordering::Less,
            BinOp::Gt => ord == Ordering::Greater,
            BinOp::Le => ord != Ordering::Greater,
            _ => ord != Ordering::Less,
        });
    }
    let (x, y) = (num(&a), num(&b));
    match op {
        BinOp::Add => finite(x + y),
        BinOp::Sub => finite(x - y),
        BinOp::Mul => finite(x * y),
        BinOp::Div => {
            if y == 0.0 {
                Value::Err
            } else {
                finite(x / y)
            }
        }
        BinOp::Pow => finite(x.powf(y)),
        BinOp::And => bool_val(x != 0.0 && y != 0.0),
        _ => bool_val(x != 0.0 || y != 0.0),
    }
}

/// Evaluates an expression to a single value.
pub(crate) fn eval(e: &Expr, ctx: &mut dyn Ctx) -> Value {
    match e {
        Expr::Num(v, _) => Value::Number(*v),
        Expr::Str(s) => Value::Text(s.clone()),
        Expr::Ref(r) => ctx.cell(r.r as usize, r.c as usize),
        Expr::Range(a, _) => ctx.cell(a.r as usize, a.c as usize),
        Expr::RefErr => Value::Err,
        Expr::Name(n) => match ctx.name(n) {
            NameVal::Range(rg) => ctx.cell(rg.r1, rg.c1),
            NameVal::Value(v) => v,
            NameVal::Unknown => match Func::from_name(n) {
                Some(f) if f.arity().0 == 0 => funcs::call(f, &[], ctx),
                _ => Value::Err,
            },
        },
        Expr::Paren(x) => eval(x, ctx),
        Expr::Unary(op, x) => match eval(x, ctx) {
            Value::Err => Value::Err,
            Value::NA => Value::NA,
            v => {
                let n = num(&v);
                match op {
                    UnOp::Neg => Value::Number(-n),
                    UnOp::Pos => Value::Number(n),
                    UnOp::Not => bool_val(n == 0.0),
                }
            }
        },
        Expr::Binary(op, a, b) => {
            let x = eval(a, ctx);
            let y = eval(b, ctx);
            binary(*op, x, y)
        }
        Expr::Func(f, args) => funcs::call(*f, args, ctx),
    }
}

/// A source of named values (for example the fields of a database record).
pub trait NameResolver {
    fn lookup(&self, name: &str) -> Option<Value>;
}

struct NamesCtx<'a> {
    names: &'a dyn NameResolver,
}

impl<'a> Ctx for NamesCtx<'a> {
    fn cell(&mut self, _r: usize, _c: usize) -> Value {
        Value::Err
    }

    fn scan(&mut self, _rg: Range, _f: &mut dyn FnMut(&Value)) {}

    fn name(&mut self, name: &str) -> NameVal {
        match self.names.lookup(name) {
            Some(v) => NameVal::Value(v),
            None => NameVal::Unknown,
        }
    }
}

/// Evaluates a formula (with or without the leading `=`) in which every
/// identifier that is not a function is looked up through `names`. Unknown
/// names and malformed formulas give `Value::Err`.
pub fn eval_with_names(formula: &str, names: &dyn NameResolver) -> Value {
    let env = ParseEnv { names: &[], free_names: true };
    match parse_formula(formula, &env) {
        Ok(e) => eval(&e, &mut NamesCtx { names }),
        Err(_) => Value::Err,
    }
}
