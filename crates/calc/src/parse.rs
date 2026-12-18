//! Formula text to expression tree and back.

use crate::funcs::Func;
use crate::value::Range;
use crate::{col_name, split_cell_ref, MAX_COLS, MAX_ROWS};

/// A reference to one cell. Coordinates are always stored as real grid
/// positions; the flags say which parts stay put when the formula is copied.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct CRef {
    pub r: u16,
    pub c: u16,
    pub abs_r: bool,
    pub abs_c: bool,
}

impl CRef {
    pub(crate) fn rel(r: usize, c: usize) -> CRef {
        CRef { r: r as u16, c: c as u16, abs_r: false, abs_c: false }
    }

    pub(crate) fn text(&self) -> String {
        format!(
            "{}{}{}{}",
            if self.abs_c { "$" } else { "" },
            col_name(self.c as usize),
            if self.abs_r { "$" } else { "" },
            self.r as usize + 1
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    And,
    Or,
}

impl BinOp {
    pub(crate) fn prec(self) -> u8 {
        match self {
            BinOp::Pow => 7,
            BinOp::Mul | BinOp::Div => 5,
            BinOp::Add | BinOp::Sub => 4,
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge => 3,
            BinOp::And | BinOp::Or => 1,
        }
    }

    fn text(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Pow => "^",
            BinOp::Eq => "=",
            BinOp::Ne => "<>",
            BinOp::Lt => "<",
            BinOp::Gt => ">",
            BinOp::Le => "<=",
            BinOp::Ge => ">=",
            BinOp::And => "&",
            BinOp::Or => "|",
        }
    }

    pub(crate) fn is_comparison(self) -> bool {
        self.prec() == 3
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum UnOp {
    Neg,
    Pos,
    Not,
}

impl UnOp {
    /// How tightly the operator binds its operand.
    fn level(self) -> u8 {
        match self {
            UnOp::Neg | UnOp::Pos => 6,
            UnOp::Not => 2,
        }
    }

    fn text(self) -> &'static str {
        match self {
            UnOp::Neg => "-",
            UnOp::Pos => "+",
            UnOp::Not => "~",
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Expr {
    /// A number and the way it was typed.
    Num(f64, String),
    Str(String),
    Ref(CRef),
    /// Top-left and bottom-right corners.
    Range(CRef, CRef),
    /// A reference that was destroyed (deleted row, moved off the sheet).
    RefErr,
    Name(String),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Paren(Box<Expr>),
    Func(Func, Vec<Expr>),
}

/// Builds a range node with normalized corners; each corner keeps the `$`
/// flags of the coordinate it received.
pub(crate) fn make_range(a: CRef, b: CRef) -> Expr {
    let (top, bottom) = if a.r <= b.r {
        ((a.r, a.abs_r), (b.r, b.abs_r))
    } else {
        ((b.r, b.abs_r), (a.r, a.abs_r))
    };
    let (left, right) = if a.c <= b.c {
        ((a.c, a.abs_c), (b.c, b.abs_c))
    } else {
        ((b.c, b.abs_c), (a.c, a.abs_c))
    };
    Expr::Range(
        CRef { r: top.0, abs_r: top.1, c: left.0, abs_c: left.1 },
        CRef { r: bottom.0, abs_r: bottom.1, c: right.0, abs_c: right.1 },
    )
}

pub(crate) fn range_of(a: &CRef, b: &CRef) -> Range {
    Range::new(a.r as usize, a.c as usize, b.r as usize, b.c as usize)
}

/// What the parser knows about names.
pub(crate) struct ParseEnv<'a> {
    /// Defined range names.
    pub names: &'a [String],
    /// When set, every identifier that is not a function call becomes a
    /// name to be looked up later (database field formulas).
    pub free_names: bool,
}

const MAX_TOKENS: usize = 512;
const MAX_DEPTH: usize = 64;

pub(crate) const E_OPERAND: &str = "Missing operand.";
pub(crate) const E_OPERATOR: &str = "Missing operator.";
pub(crate) const E_PAREN: &str = "Missing parenthesis.";
pub(crate) const E_ARGS: &str = "Wrong number of arguments.";
pub(crate) const E_FUNC: &str = "Function not valid.";
pub(crate) const E_REF: &str = "Reference not valid.";
pub(crate) const E_LONG: &str = "Formula too long.";
pub(crate) const E_NUMBER: &str = "Number not valid.";

#[derive(Clone, PartialEq, Debug)]
enum Tok {
    Num(f64, String),
    Str(String),
    Ident(String),
    /// A defined name that contains spaces or punctuation.
    Name(String),
    Op(BinOp),
    Plus,
    Minus,
    Not,
    LParen,
    RParen,
    Comma,
    Colon,
    At,
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '$'
}

fn starts_with_ci(hay: &[char], at: usize, needle: &str) -> Option<usize> {
    let mut i = at;
    for nc in needle.chars() {
        let hc = *hay.get(i)?;
        if hc != nc && !hc.to_lowercase().eq(nc.to_lowercase()) {
            return None;
        }
        i += 1;
    }
    Some(i)
}

fn tokenize(src: &str, env: &ParseEnv) -> Result<Vec<Tok>, String> {
    let chars: Vec<char> = src.chars().collect();
    let mut toks = Vec::new();
    // Names that cannot be read as one plain identifier (they contain
    // spaces or full stops), longest first. Names with other punctuation
    // cannot be used in formulas at all: they would be ambiguous.
    let mut odd_names: Vec<&String> = env
        .names
        .iter()
        .filter(|n| {
            n.chars().next().map_or(false, |c| c.is_alphabetic() || c == '_')
                && n.chars().all(|c| c.is_alphanumeric() || c == '_' || c == ' ' || c == '.')
                && n.chars().any(|c| c == ' ' || c == '.')
        })
        .collect();
    odd_names.sort_by(|a, b| b.chars().count().cmp(&a.chars().count()));
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if toks.len() >= MAX_TOKENS {
            return Err(E_LONG.to_string());
        }
        let next = chars.get(i + 1).copied();
        if c.is_ascii_digit() || (c == '.' && next.map_or(false, |n| n.is_ascii_digit())) {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            if i < chars.len() && chars[i] == '.' && chars.get(i + 1) != Some(&'.') {
                i += 1;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                let mut j = i + 1;
                if j < chars.len() && (chars[j] == '+' || chars[j] == '-') {
                    j += 1;
                }
                if j < chars.len() && chars[j].is_ascii_digit() {
                    while j < chars.len() && chars[j].is_ascii_digit() {
                        j += 1;
                    }
                    i = j;
                }
            }
            let mut text: String = chars[start..i].iter().collect();
            let mut v: f64 = text.parse().map_err(|_| E_NUMBER.to_string())?;
            if i < chars.len() && chars[i] == '%' {
                i += 1;
                text.push('%');
                v /= 100.0;
            }
            if !v.is_finite() {
                return Err(E_NUMBER.to_string());
            }
            toks.push(Tok::Num(v, text.to_ascii_uppercase()));
            continue;
        }
        if c == '"' {
            let mut s = String::new();
            i += 1;
            loop {
                match chars.get(i) {
                    None => break,
                    Some('"') => {
                        if chars.get(i + 1) == Some(&'"') {
                            s.push('"');
                            i += 2;
                        } else {
                            i += 1;
                            break;
                        }
                    }
                    Some(&ch) => {
                        s.push(ch);
                        i += 1;
                    }
                }
            }
            toks.push(Tok::Str(s));
            continue;
        }
        if is_ident_start(c) {
            let mut matched = false;
            for name in &odd_names {
                if let Some(end) = starts_with_ci(&chars, i, name) {
                    if chars.get(end).map_or(true, |&n| !is_ident_char(n)) {
                        toks.push(Tok::Name((*name).clone()));
                        i = end;
                        matched = true;
                        break;
                    }
                }
            }
            if matched {
                continue;
            }
            let start = i;
            while i < chars.len() && is_ident_char(chars[i]) {
                i += 1;
            }
            toks.push(Tok::Ident(chars[start..i].iter().collect()));
            continue;
        }
        let tok = match c {
            '+' => Tok::Plus,
            '-' => Tok::Minus,
            '*' => Tok::Op(BinOp::Mul),
            '/' => Tok::Op(BinOp::Div),
            '^' => Tok::Op(BinOp::Pow),
            '=' => Tok::Op(BinOp::Eq),
            '&' => Tok::Op(BinOp::And),
            '|' => Tok::Op(BinOp::Or),
            '~' => Tok::Not,
            '(' => Tok::LParen,
            ')' => Tok::RParen,
            ',' | ';' => Tok::Comma,
            ':' => Tok::Colon,
            '@' => Tok::At,
            '.' if next == Some('.') => {
                i += 1;
                Tok::Colon
            }
            '<' if next == Some('>') => {
                i += 1;
                Tok::Op(BinOp::Ne)
            }
            '<' if next == Some('=') => {
                i += 1;
                Tok::Op(BinOp::Le)
            }
            '>' if next == Some('=') => {
                i += 1;
                Tok::Op(BinOp::Ge)
            }
            '<' => Tok::Op(BinOp::Lt),
            '>' => Tok::Op(BinOp::Gt),
            '#' => {
                let mut found = None;
                for (word, tok) in [
                    ("#AND#", Tok::Op(BinOp::And)),
                    ("#OR#", Tok::Op(BinOp::Or)),
                    ("#NOT#", Tok::Not),
                ] {
                    if let Some(end) = starts_with_ci(&chars, i, word) {
                        found = Some((end, tok));
                        break;
                    }
                }
                match found {
                    Some((end, tok)) => {
                        i = end - 1;
                        tok
                    }
                    None => return Err(E_OPERAND.to_string()),
                }
            }
            _ => return Err(E_OPERAND.to_string()),
        };
        toks.push(tok);
        i += 1;
    }
    Ok(toks)
}

struct Parser<'a> {
    toks: Vec<Tok>,
    pos: usize,
    depth: usize,
    env: &'a ParseEnv<'a>,
}

fn cref_from_ident(s: &str) -> Option<CRef> {
    let (r, c, abs_r, abs_c) = split_cell_ref(s)?;
    Some(CRef { r: r as u16, c: c as u16, abs_r, abs_c })
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn expr(&mut self, min: u8) -> Result<Expr, String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(E_LONG.to_string());
        }
        let mut lhs = self.prefix()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Plus) => BinOp::Add,
                Some(Tok::Minus) => BinOp::Sub,
                Some(Tok::Op(o)) => *o,
                _ => break,
            };
            let prec = op.prec();
            if prec < min {
                break;
            }
            self.pos += 1;
            let rhs = self.expr(prec + 1)?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        self.depth -= 1;
        Ok(lhs)
    }

    fn prefix(&mut self) -> Result<Expr, String> {
        let op = match self.peek() {
            Some(Tok::Minus) => UnOp::Neg,
            Some(Tok::Plus) => UnOp::Pos,
            Some(Tok::Not) => UnOp::Not,
            _ => return self.primary(),
        };
        self.pos += 1;
        let operand = self.expr(op.level())?;
        Ok(Expr::Unary(op, Box::new(operand)))
    }

    fn known_name(&self, s: &str) -> Option<String> {
        self.env
            .names
            .iter()
            .find(|n| n.to_lowercase() == s.to_lowercase())
            .cloned()
    }

    fn call(&mut self, name: &str, need_parens: bool) -> Result<Expr, String> {
        let f = Func::from_name(name).ok_or_else(|| E_FUNC.to_string())?;
        let mut args = Vec::new();
        if self.peek() == Some(&Tok::LParen) {
            self.pos += 1;
            if self.peek() == Some(&Tok::RParen) {
                self.pos += 1;
            } else {
                loop {
                    args.push(self.expr(0)?);
                    match self.peek() {
                        Some(Tok::Comma) => self.pos += 1,
                        Some(Tok::RParen) => {
                            self.pos += 1;
                            break;
                        }
                        _ => return Err(E_PAREN.to_string()),
                    }
                }
            }
        } else if need_parens {
            return Err(E_FUNC.to_string());
        }
        let (min, max) = f.arity();
        if args.len() < min || args.len() > max {
            return Err(E_ARGS.to_string());
        }
        Ok(Expr::Func(f, args))
    }

    fn primary(&mut self) -> Result<Expr, String> {
        let tok = match self.toks.get(self.pos) {
            Some(t) => t.clone(),
            None => return Err(E_OPERAND.to_string()),
        };
        self.pos += 1;
        match tok {
            Tok::Num(v, text) => Ok(Expr::Num(v, text)),
            Tok::Str(s) => Ok(Expr::Str(s)),
            Tok::Name(n) => Ok(Expr::Name(n)),
            Tok::LParen => {
                let inner = self.expr(0)?;
                if self.peek() != Some(&Tok::RParen) {
                    return Err(E_PAREN.to_string());
                }
                self.pos += 1;
                Ok(Expr::Paren(Box::new(inner)))
            }
            Tok::At => match self.peek().cloned() {
                Some(Tok::Ident(name)) => {
                    self.pos += 1;
                    self.call(&name, false)
                }
                _ => Err(E_FUNC.to_string()),
            },
            Tok::Ident(name) => {
                if self.peek() == Some(&Tok::LParen) {
                    return self.call(&name, true);
                }
                if self.env.free_names {
                    if name.contains('$') {
                        return Err(E_REF.to_string());
                    }
                    return Ok(Expr::Name(name));
                }
                if let Some(a) = cref_from_ident(&name) {
                    if self.peek() == Some(&Tok::Colon) {
                        self.pos += 1;
                        let b = match self.peek() {
                            Some(Tok::Ident(s)) => cref_from_ident(s),
                            _ => None,
                        };
                        let b = b.ok_or_else(|| E_REF.to_string())?;
                        self.pos += 1;
                        return Ok(make_range(a, b));
                    }
                    return Ok(Expr::Ref(a));
                }
                if let Some(n) = self.known_name(&name) {
                    return Ok(Expr::Name(n));
                }
                if let Some(f) = Func::from_name(&name) {
                    if f.arity().0 == 0 {
                        // ERR written bare is how a destroyed reference prints.
                        if f == Func::ErrF {
                            return Ok(Expr::RefErr);
                        }
                        return Ok(Expr::Func(f, Vec::new()));
                    }
                    return Err(E_ARGS.to_string());
                }
                Err(E_REF.to_string())
            }
            _ => Err(E_OPERAND.to_string()),
        }
    }
}

/// Parses formula text (with or without the leading `=`).
pub(crate) fn parse_formula(src: &str, env: &ParseEnv) -> Result<Expr, String> {
    let src = src.trim();
    let src = src.strip_prefix('=').unwrap_or(src);
    let toks = tokenize(src, env)?;
    let mut p = Parser { toks, pos: 0, depth: 0, env };
    let e = p.expr(0)?;
    match p.peek() {
        None => Ok(e),
        Some(Tok::RParen) => Err(E_PAREN.to_string()),
        Some(Tok::Colon) => Err(E_REF.to_string()),
        Some(_) => Err(E_OPERATOR.to_string()),
    }
}

fn write(e: &Expr, min: u8, follow: u8, out: &mut String) {
    match e {
        Expr::Num(_, t) => out.push_str(t),
        Expr::Str(s) => {
            out.push('"');
            out.push_str(&s.replace('"', "\"\""));
            out.push('"');
        }
        Expr::Ref(r) => out.push_str(&r.text()),
        Expr::Range(a, b) => {
            out.push_str(&a.text());
            out.push(':');
            out.push_str(&b.text());
        }
        Expr::RefErr => out.push_str("ERR"),
        Expr::Name(n) => out.push_str(n),
        Expr::Paren(inner) => {
            out.push('(');
            write(inner, 0, 0, out);
            out.push(')');
        }
        Expr::Func(f, args) => {
            out.push_str(f.name());
            out.push('(');
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write(a, 0, 0, out);
            }
            out.push(')');
        }
        Expr::Unary(op, x) => {
            // A prefix operator swallows every following operator that binds
            // at least as tightly as its own level, so it needs parentheses
            // whenever such an operator comes right after it.
            let level = op.level();
            if follow >= level {
                out.push('(');
                out.push_str(op.text());
                write(x, level, 0, out);
                out.push(')');
            } else {
                out.push_str(op.text());
                write(x, level, follow, out);
            }
        }
        Expr::Binary(op, a, b) => {
            let p = op.prec();
            if p < min {
                out.push('(');
                write(a, p, p, out);
                out.push_str(op.text());
                write(b, p + 1, 0, out);
                out.push(')');
            } else {
                write(a, p, p, out);
                out.push_str(op.text());
                write(b, p + 1, follow, out);
            }
        }
    }
}

/// Canonical text of an expression, without the leading `=`. Parentheses
/// the user typed are kept; extra ones are added only where the tree shape
/// requires them.
pub(crate) fn to_text(e: &Expr) -> String {
    let mut s = String::new();
    write(e, 0, 0, &mut s);
    s
}

/// Visits every node, children first, letting the callback rewrite it.
pub(crate) fn walk_mut(e: &mut Expr, f: &mut dyn FnMut(&mut Expr)) {
    match e {
        Expr::Unary(_, x) | Expr::Paren(x) => walk_mut(x, f),
        Expr::Binary(_, a, b) => {
            walk_mut(a, f);
            walk_mut(b, f);
        }
        Expr::Func(_, args) => {
            for a in args.iter_mut() {
                walk_mut(a, f);
            }
        }
        _ => {}
    }
    f(e);
}

/// Moves the relative parts of a reference; `None` when it leaves the grid.
pub(crate) fn shift_ref(r: CRef, dr: i64, dc: i64) -> Option<CRef> {
    let nr = if r.abs_r { r.r as i64 } else { r.r as i64 + dr };
    let nc = if r.abs_c { r.c as i64 } else { r.c as i64 + dc };
    if nr < 0 || nr >= MAX_ROWS as i64 || nc < 0 || nc >= MAX_COLS as i64 {
        return None;
    }
    Some(CRef { r: nr as u16, c: nc as u16, ..r })
}

/// Adjusts all relative references as if the formula had been copied by
/// (dr, dc). References that leave the grid become ERR.
pub(crate) fn shift_relative(e: &mut Expr, dr: i64, dc: i64) {
    if dr == 0 && dc == 0 {
        return;
    }
    walk_mut(e, &mut |node| {
        let new = match node {
            Expr::Ref(r) => Some(match shift_ref(*r, dr, dc) {
                Some(n) => Expr::Ref(n),
                None => Expr::RefErr,
            }),
            Expr::Range(a, b) => Some(match (shift_ref(*a, dr, dc), shift_ref(*b, dr, dc)) {
                (Some(x), Some(y)) => make_range(x, y),
                _ => Expr::RefErr,
            }),
            _ => None,
        };
        if let Some(n) = new {
            *node = n;
        }
    });
}
