//! Query criteria: what the user types into the blank query form and how a
//! record is tested against it.
//!
//! * plain text      - entries that start with it (`*` and `?` wildcards, any case)
//! * a number/date   - entries with that value
//! * `=` `<>` `<` `>` `<=` `>=` followed by a number, date or text
//! * terms joined with `&` (and), `|` (or), `~` (not): `>100&<500`
//! * formulas with field names: `=City="Paris"|City="Rome"`, `=Price*Qty>1000`

use crate::cx::*;
use crate::model::Database;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Op {
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
}

enum Operand {
    Num(f64, String),
    Text(String),
}

#[derive(Debug)]
enum Node {
    Or(Vec<Node>),
    And(Vec<Node>),
    Not(Box<Node>),
    Leaf(String),
}

/// Case-insensitive wildcard match. With `prefix`, the text only has to start with the pattern.
pub fn wild_match(pattern: &str, text: &str, prefix: bool) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    // iterative matcher with backtracking over the last `*`
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;
    loop {
        if pi == p.len() && (prefix || ti == t.len()) {
            return true;
        }
        if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ti));
            pi += 1;
            continue;
        }
        if pi < p.len() && ti < t.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
            continue;
        }
        match star {
            Some((sp, st)) if st < t.len() => {
                star = Some((sp, st + 1));
                pi = sp + 1;
                ti = st + 1;
            }
            _ => return false,
        }
    }
}

/// Split at a separator that is outside quotes and parentheses.
fn split_top(s: &str, sep: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    let mut in_str = false;
    for c in s.chars() {
        if c == '"' {
            in_str = !in_str;
        }
        if !in_str {
            if c == '(' {
                depth += 1;
            } else if c == ')' {
                depth -= 1;
            } else if c == sep && depth <= 0 {
                parts.push(std::mem::take(&mut cur));
                continue;
            }
        }
        cur.push(c);
    }
    parts.push(cur);
    parts
}

fn parse_logic(s: &str) -> Node {
    let ors = split_top(s, '|');
    if ors.len() > 1 {
        return Node::Or(ors.iter().map(|p| parse_logic(p)).collect());
    }
    let ands = split_top(s, '&');
    if ands.len() > 1 {
        return Node::And(ands.iter().map(|p| parse_logic(p)).collect());
    }
    let t = s.trim();
    if let Some(rest) = t.strip_prefix('~') {
        return Node::Not(Box::new(parse_logic(rest)));
    }
    // a fully parenthesised group
    if t.starts_with('(') && t.ends_with(')') && t.len() >= 2 {
        let inner = &t[1..t.len() - 1];
        let mut depth = 0i32;
        let mut ok = true;
        for c in inner.chars() {
            if c == '(' {
                depth += 1;
            } else if c == ')' {
                depth -= 1;
                if depth < 0 {
                    ok = false;
                    break;
                }
            }
        }
        if ok && depth == 0 && (inner.contains('&') || inner.contains('|') || inner.trim_start().starts_with('~')) {
            return parse_logic(inner);
        }
    }
    Node::Leaf(t.to_string())
}

fn strip_op(s: &str) -> Option<(Op, &str)> {
    let s = s.trim_start();
    for (text, op) in [("<>", Op::Ne), ("<=", Op::Le), (">=", Op::Ge), ("=", Op::Eq), ("<", Op::Lt), (">", Op::Gt)] {
        if let Some(rest) = s.strip_prefix(text) {
            return Some((op, rest));
        }
    }
    None
}

/// A number, date, time, quoted text or plain word(s) - anything that is not an expression.
fn simple_operand(s: &str) -> Option<Operand> {
    let t = s.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') && !t[1..t.len() - 1].contains('"') {
        return Some(Operand::Text(t[1..t.len() - 1].to_string()));
    }
    if t.chars().any(|c| matches!(c, '=' | '<' | '>' | '(' | ')' | '"')) {
        return None;
    }
    match calc::parse_entry(t) {
        Entry::Number(n, _) => Some(Operand::Num(n, t.to_string())),
        Entry::Text(x) => Some(Operand::Text(x)),
        Entry::Empty => Some(Operand::Text(String::new())),
        Entry::Formula(_) => None,
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0)
}

fn value_text(db: &Database, rec: usize, field: usize, v: &Value) -> String {
    match v {
        Value::Text(s) => s.clone(),
        Value::Empty => String::new(),
        _ => db.cell_plain(rec, field),
    }
}

fn compare(db: &Database, rec: usize, field: usize, op: Op, operand: &Operand) -> bool {
    let v = db.value(rec, field);
    match operand {
        Operand::Num(n, typed) => match &v {
            Value::Number(x) => match op {
                Op::Eq => close(*x, *n),
                Op::Ne => !close(*x, *n),
                Op::Lt => x < n && !close(*x, *n),
                Op::Gt => x > n && !close(*x, *n),
                Op::Le => x <= n || close(*x, *n),
                Op::Ge => x >= n || close(*x, *n),
            },
            Value::Text(s) => match op {
                // digits kept as text (a zip code) still equal what was typed
                Op::Eq => s.trim().eq_ignore_ascii_case(typed.trim()),
                Op::Ne => !s.trim().eq_ignore_ascii_case(typed.trim()),
                _ => false,
            },
            _ => op == Op::Ne,
        },
        Operand::Text(t) => {
            let blank = is_blank(&v);
            let s = value_text(db, rec, field, &v);
            match op {
                Op::Eq => wild_match(t, &s, false),
                Op::Ne => !wild_match(t, &s, false),
                _ if blank => false,
                Op::Lt => s.to_lowercase() < t.to_lowercase(),
                Op::Gt => s.to_lowercase() > t.to_lowercase(),
                Op::Le => s.to_lowercase() <= t.to_lowercase(),
                Op::Ge => s.to_lowercase() >= t.to_lowercase(),
            }
        }
    }
}

/// A criterion with no operator at all.
fn plain_match(db: &Database, rec: usize, field: usize, crit: &str) -> bool {
    let v = db.value(rec, field);
    let t = crit.trim();
    let quoted = t.strip_prefix('"').map(|x| x.strip_suffix('"').unwrap_or(x));
    if quoted.is_none() {
        if let Entry::Number(n, _) = calc::parse_entry(t) {
            return match &v {
                Value::Number(x) => close(*x, n),
                Value::Text(s) => wild_match(t, s, true),
                _ => false,
            };
        }
    }
    let pat = quoted.unwrap_or(t);
    if is_blank(&v) {
        return pat.is_empty();
    }
    wild_match(pat, &value_text(db, rec, field, &v), true)
}

/// `Field op literal` at the start of a leaf.
fn field_compare(db: &Database, leaf: &str) -> Option<(usize, Op, Operand)> {
    let low = leaf.to_lowercase();
    let mut best: Option<(usize, usize)> = None; // (name length in bytes, field)
    for (i, f) in db.fields.iter().enumerate() {
        let n = f.name.to_lowercase();
        if !n.is_empty() && low.starts_with(&n) && best.map_or(true, |b| n.len() > b.0) {
            best = Some((n.len(), i));
        }
    }
    let (len, field) = best?;
    let rest = leaf.get(len..)?;
    let (op, operand) = strip_op(rest)?;
    Some((field, op, simple_operand(operand)?))
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Number(n) => *n != 0.0,
        _ => false,
    }
}

fn eval_leaf(db: &Database, rec: usize, field: usize, leaf: &str) -> bool {
    let leaf = leaf.trim();
    if leaf.is_empty() {
        return true;
    }
    if let Some((op, rest)) = strip_op(leaf) {
        if let Some(operand) = simple_operand(rest) {
            return compare(db, rec, field, op, &operand);
        }
        if op == Op::Eq {
            // `=expression`
            return eval_leaf_expr(db, rec, rest);
        }
        // `>Price*2` : compare this field with an expression
        let v = db.value(rec, field);
        let rhs = db.eval_for_record(rest, rec);
        return match (v, rhs) {
            (Value::Number(x), Value::Number(n)) => match op {
                Op::Ne => !close(x, n),
                Op::Lt => x < n,
                Op::Gt => x > n,
                Op::Le => x <= n,
                Op::Ge => x >= n,
                Op::Eq => close(x, n),
            },
            _ => false,
        };
    }
    eval_leaf_expr(db, rec, leaf)
}

fn eval_leaf_expr(db: &Database, rec: usize, expr: &str) -> bool {
    let expr = expr.trim();
    if let Some((f, op, operand)) = field_compare(db, expr) {
        return compare(db, rec, f, op, &operand);
    }
    truthy(&db.eval_for_record(expr, rec))
}

fn eval_node(db: &Database, rec: usize, field: usize, n: &Node) -> bool {
    match n {
        Node::Or(v) => v.iter().any(|x| eval_node(db, rec, field, x)),
        Node::And(v) => v.iter().all(|x| eval_node(db, rec, field, x)),
        Node::Not(x) => !eval_node(db, rec, field, x),
        Node::Leaf(s) => eval_leaf(db, rec, field, s),
    }
}

fn has_operator(n: &Node) -> bool {
    match n {
        Node::Or(v) | Node::And(v) => v.iter().any(has_operator),
        Node::Not(_) => true,
        Node::Leaf(s) => strip_op(s).is_some(),
    }
}

/// Does one field's criterion accept this record?
pub fn criterion_matches(db: &Database, rec: usize, field: usize, crit: &str) -> bool {
    let c = crit.trim();
    if c.is_empty() || field >= db.fields.len() {
        return true;
    }
    let node = parse_logic(c);
    if !has_operator(&node) {
        return plain_match(db, rec, field, c);
    }
    eval_node(db, rec, field, &node)
}

/// Criteria in several fields must all hold.
pub fn record_matches(db: &Database, rec: usize) -> bool {
    db.criteria.iter().enumerate().all(|(f, c)| criterion_matches(db, rec, f, c))
}
