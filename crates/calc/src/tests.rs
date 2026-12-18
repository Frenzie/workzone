use crate::funcs::Func;
use crate::*;

fn sheet(cells: &[(&str, &str)]) -> Sheet {
    let mut s = Sheet::new();
    for (at, text) in cells {
        let (r, c) = parse_cell_ref(at).expect("cell name");
        s.set_input(r, c, text).unwrap_or_else(|e| panic!("{} <- {}: {}", at, text, e));
    }
    s
}

fn val(s: &Sheet, at: &str) -> Value {
    let (r, c) = parse_cell_ref(at).expect("cell name");
    s.value(r, c)
}

fn num(s: &Sheet, at: &str) -> f64 {
    match val(s, at) {
        Value::Number(n) => n,
        other => panic!("{} is {:?}, not a number", at, other),
    }
}

fn text(s: &Sheet, at: &str) -> String {
    let (r, c) = parse_cell_ref(at).expect("cell name");
    s.input_text(r, c)
}

/// The value of a single formula on an empty sheet.
fn calc(formula: &str) -> Value {
    let s = sheet(&[("A1", formula)]);
    val(&s, "A1")
}

fn calc_num(formula: &str) -> f64 {
    match calc(formula) {
        Value::Number(n) => n,
        other => panic!("{} gave {:?}", formula, other),
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * (1.0 + a.abs().max(b.abs()))
}

fn assert_calc(formula: &str, expected: f64) {
    let got = calc_num(formula);
    assert!(close(got, expected), "{} gave {}, expected {}", formula, got, expected);
}

fn rg(s: &str) -> Range {
    parse_range(s).expect("range")
}

// ----- names of cells ------------------------------------------------------

#[test]
fn cell_and_column_names() {
    assert_eq!(col_name(0), "A");
    assert_eq!(col_name(25), "Z");
    assert_eq!(col_name(26), "AA");
    assert_eq!(col_name(255), "IV");
    assert_eq!(parse_col("A"), Some(0));
    assert_eq!(parse_col("iv"), Some(255));
    assert_eq!(parse_col("IW"), None);
    assert_eq!(parse_col(""), None);
    assert_eq!(parse_col("A1"), None);
    for c in 0..MAX_COLS {
        assert_eq!(parse_col(&col_name(c)), Some(c));
    }
    assert_eq!(cell_name(0, 0), "A1");
    assert_eq!(cell_name(4095, 255), "IV4096");
    assert_eq!(parse_cell_ref("B3"), Some((2, 1)));
    assert_eq!(parse_cell_ref("$B$3"), Some((2, 1)));
    assert_eq!(parse_cell_ref("b$3"), Some((2, 1)));
    assert_eq!(parse_cell_ref("IV4096"), Some((4095, 255)));
    assert_eq!(parse_cell_ref("A0"), None);
    assert_eq!(parse_cell_ref("A4097"), None);
    assert_eq!(parse_cell_ref("IW1"), None);
    assert_eq!(parse_cell_ref("3B"), None);
    assert_eq!(parse_cell_ref("B3x"), None);
    assert_eq!(parse_range("A1:C5"), Some(Range { r1: 0, c1: 0, r2: 4, c2: 2 }));
    assert_eq!(parse_range("C5:A1"), Some(Range { r1: 0, c1: 0, r2: 4, c2: 2 }));
    assert_eq!(parse_range("$A$1..B2"), Some(Range { r1: 0, c1: 0, r2: 1, c2: 1 }));
    assert_eq!(parse_range("B2"), Some(Range { r1: 1, c1: 1, r2: 1, c2: 1 }));
    assert_eq!(parse_range("B2:"), None);
    assert_eq!(parse_range("nonsense"), None);
    assert_eq!(rg("A1:C5").name(), "A1:C5");
    assert_eq!(rg("B2").name(), "B2");
}

// ----- randomized checks ---------------------------------------------------

/// A tiny deterministic generator for the randomized tests.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        (self.next() >> 20) % n
    }
}

fn random_expr(rng: &mut Rng, depth: u32) -> crate::parse::Expr {
    use crate::parse::{make_range, BinOp, CRef, Expr, UnOp};
    let leaf = depth == 0 || rng.below(4) == 0;
    if leaf {
        return match rng.below(5) {
            0 => Expr::Ref(CRef {
                r: rng.below(50) as u16,
                c: rng.below(30) as u16,
                abs_r: rng.below(2) == 0,
                abs_c: rng.below(2) == 0,
            }),
            1 => Expr::Func(Func::Sum, vec![make_range(CRef::rel(0, 0), CRef::rel(rng.below(9) as usize, 2))]),
            2 => Expr::Str("a \"b\"".to_string()),
            _ => {
                let v = rng.below(1000) as f64 / 8.0;
                Expr::Num(v, format!("{}", v))
            }
        };
    }
    const OPS: [BinOp; 13] = [
        BinOp::Add,
        BinOp::Sub,
        BinOp::Mul,
        BinOp::Div,
        BinOp::Pow,
        BinOp::Eq,
        BinOp::Ne,
        BinOp::Lt,
        BinOp::Gt,
        BinOp::Le,
        BinOp::Ge,
        BinOp::And,
        BinOp::Or,
    ];
    match rng.below(10) {
        0 => Expr::Unary(UnOp::Neg, Box::new(random_expr(rng, depth - 1))),
        1 => Expr::Unary(UnOp::Not, Box::new(random_expr(rng, depth - 1))),
        2 => Expr::Unary(UnOp::Pos, Box::new(random_expr(rng, depth - 1))),
        3 => Expr::Func(Func::If, (0..3).map(|_| random_expr(rng, depth - 1)).collect()),
        _ => Expr::Binary(
            OPS[rng.below(13) as usize],
            Box::new(random_expr(rng, depth - 1)),
            Box::new(random_expr(rng, depth - 1)),
        ),
    }
}

fn strip_parens(e: &mut crate::parse::Expr) {
    use crate::parse::Expr;
    crate::parse::walk_mut(e, &mut |node| {
        if let Expr::Paren(inner) = node {
            let taken = std::mem::replace(&mut **inner, Expr::RefErr);
            *node = taken;
        }
    });
}

#[test]
fn printed_formulas_parse_back_to_the_same_tree() {
    use crate::parse::{parse_formula, to_text, BinOp, Expr, ParseEnv, UnOp};
    let env = ParseEnv { names: &[], free_names: false };
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..20000 {
        let tree = random_expr(&mut rng, 5);
        let printed = to_text(&tree);
        let mut parsed = parse_formula(&printed, &env).unwrap_or_else(|e| panic!("{}: {}", printed, e));
        // Printing what was parsed gives the same text again.
        assert_eq!(to_text(&parsed), printed);
        strip_parens(&mut parsed);
        assert_eq!(parsed, tree, "{}", printed);
    }
    // Parentheses appear only where the shape of the tree needs them.
    let n = |v: f64| Box::new(Expr::Num(v, format!("{}", v)));
    let bin = |op, a, b| Box::new(Expr::Binary(op, a, b));
    let neg = |a| Box::new(Expr::Unary(UnOp::Neg, a));
    assert_eq!(to_text(&bin(BinOp::Mul, bin(BinOp::Add, n(1.0), n(2.0)), n(3.0))), "(1+2)*3");
    assert_eq!(to_text(&bin(BinOp::Add, bin(BinOp::Mul, n(1.0), n(2.0)), n(3.0))), "1*2+3");
    assert_eq!(to_text(&bin(BinOp::Sub, n(1.0), bin(BinOp::Sub, n(2.0), n(3.0)))), "1-(2-3)");
    assert_eq!(to_text(&bin(BinOp::Sub, bin(BinOp::Sub, n(1.0), n(2.0)), n(3.0))), "1-2-3");
    assert_eq!(to_text(&bin(BinOp::Pow, neg(n(2.0)), n(2.0))), "(-2)^2");
    assert_eq!(to_text(&neg(bin(BinOp::Pow, n(2.0), n(2.0)))), "-2^2");
    assert_eq!(to_text(&bin(BinOp::Pow, n(2.0), neg(n(2.0)))), "2^-2");
    assert_eq!(to_text(&neg(bin(BinOp::Add, n(1.0), n(2.0)))), "-(1+2)");
    assert_eq!(to_text(&bin(BinOp::Pow, bin(BinOp::Pow, n(2.0), neg(n(3.0))), n(2.0))), "2^(-3)^2");
}

#[test]
fn random_input_never_panics_and_is_stable() {
    let pieces = [
        "1", "2.5", ".5", "1E3", "50%", "A1", "$B$2", "IV4096", "A1:B2", "..", ":", "+", "-", "*", "/", "^", "=",
        "<>", "<=", ">=", "<", ">", "&", "|", "~", "(", ")", ",", ";", "@", "SUM", "IF", "PI", "ERR", "NA", "NOW",
        "RAND", "DATE", "VLOOKUP", "INDEX", "CHOOSE", "\"x\"", "\"", "#AND#", "#OR#", "#NOT#", "#", " ", "Sales",
        "Total Income", "total", "$", "%", "é", "6/14/89", "3:05 PM", "June", "ZZ99", "1,234",
    ];
    let mut rng = Rng(0xDEAD_BEEF_CAFE_F00D);
    let mut s = Sheet::new();
    s.manual_calc = true;
    s.set_name("Sales", rg("A1:A3"));
    s.set_name("Total Income", rg("B1"));
    let mut accepted = 0;
    for i in 0..30000 {
        let mut entry = String::new();
        if rng.below(3) > 0 {
            entry.push('=');
        }
        for _ in 0..1 + rng.below(8) {
            entry.push_str(pieces[rng.below(pieces.len() as u64) as usize]);
        }
        let (r, c) = (5 + (i % 40) as usize, (i % 7) as usize);
        let _ = parse_entry(&entry);
        if s.set_input(r, c, &entry).is_ok() && s.is_formula(r, c) {
            accepted += 1;
            // The canonical text is accepted again and does not change.
            let shown = s.input_text(r, c);
            s.set_input(r, c, &shown).unwrap_or_else(|e| panic!("{} -> {}: {}", entry, shown, e));
            assert_eq!(s.input_text(r, c), shown, "from {}", entry);
        } else if !s.is_formula(r, c) {
            // Numbers and text come back unchanged from the formula bar.
            let shown = s.input_text(r, c);
            let before = s.value(r, c);
            if s.set_input(r, c, &shown).is_ok() {
                assert_eq!(s.value(r, c), before, "{} -> {}", entry, shown);
            }
        }
        let _ = s.display(r, c);
    }
    assert!(accepted > 1000, "only {} formulas accepted", accepted);
    s.recalc();
    let again = Sheet::load_text(&s.save_text()).expect("reload");
    assert_eq!(again.save_text(), s.save_text());
    let _ = s.to_csv();
}

// ----- operators -----------------------------------------------------------

#[test]
fn precedence() {
    assert_calc("=2+3*4^2", 50.0);
    assert_calc("=-2^2", -4.0);
    assert_calc("=1+2=3", 1.0);
    assert_calc("=(2+3)*4", 20.0);
    assert_calc("=2^3^2", 64.0);
    assert_calc("=2^-1", 0.5);
    assert_calc("=2*-3+4", -2.0);
    assert_calc("=10-4-3", 3.0);
    assert_calc("=100/10/5", 2.0);
    assert_calc("=--5", 5.0);
    assert_calc("=+5", 5.0);
    assert_calc("=2*3=6&1+1=2", 1.0);
    assert_calc("=1>2|3>2", 1.0);
    assert_calc("=~1=2", 1.0);
    assert_calc("=~0&0", 0.0);
    assert_calc("=1<>1", 0.0);
    assert_calc("=2<=2", 1.0);
    assert_calc("=2>=3", 0.0);
    assert_calc("=1<2", 1.0);
    assert_calc("=1#AND#0", 0.0);
    assert_calc("=1#or#0", 1.0);
    assert_calc("=#NOT#0", 1.0);
    assert_calc("=50%*200", 100.0);
    assert_calc("=1.5E2+.5", 150.5);
}

#[test]
fn errors_propagate() {
    assert_eq!(calc("=1/0"), Value::Err);
    assert_eq!(calc("=1+ERR()"), Value::Err);
    assert_eq!(calc("=1+NA()"), Value::NA);
    assert_eq!(calc("=NA()+ERR()"), Value::Err);
    assert_eq!(calc("=-NA()"), Value::NA);
    assert_eq!(calc("=ABS(NA())"), Value::NA);
    assert_eq!(calc("=SUM(1,NA())"), Value::NA);
    assert_eq!(calc("=(-8)^0.5"), Value::Err);
    assert_eq!(calc("=1E300*1E300"), Value::Err);
    assert_calc("=ISERR(1/0)", 1.0);
    assert_calc("=ISERR(NA())", 0.0);
    assert_calc("=ISNA(NA())", 1.0);
    assert_calc("=ISNA(1/0)", 0.0);
    assert_calc("=ISERR(5)", 0.0);
    assert_eq!(calc("=IF(1/0,1,2)"), Value::Err);
}

#[test]
fn text_counts_as_zero() {
    let s = sheet(&[
        ("A1", "hello"),
        ("A2", "5"),
        ("B1", "=A1+A2"),
        ("B2", "=A1*10"),
        ("B3", "=A1"),
        ("B4", "=Z99"),
        ("B5", "=\"abc\"=\"ABC\""),
        ("B6", "=\"a\"<\"b\""),
        ("B7", "=A1=0"),
    ]);
    assert_eq!(num(&s, "B1"), 5.0);
    assert_eq!(num(&s, "B2"), 0.0);
    assert_eq!(val(&s, "B3"), Value::Text("hello".into()));
    assert_eq!(num(&s, "B4"), 0.0);
    assert_eq!(num(&s, "B5"), 1.0);
    assert_eq!(num(&s, "B6"), 1.0);
    assert_eq!(num(&s, "B7"), 1.0);
}

// ----- parsing and canonical text ------------------------------------------

#[test]
fn canonical_formula_text() {
    let s = sheet(&[
        ("A1", "=sum(a1:b5)+$c$3*c$4-$d5"),
        ("A2", "= 1.50 + 2 "),
        ("A3", "+b1+b2"),
        ("A4", "-b1"),
        ("A5", "@sum(b1..b3)"),
        ("A6", "=@pi*2"),
        ("A7", "(1+2)*3"),
        ("A8", "=if(b1>0,\"yes\",\"no \"\"x\"\"\")"),
        ("A9", "=sum(b5:a1)"),
        ("A10", "=1#and#0#or#~1"),
        ("A11", "=pi()"),
        ("A12", "=2^-3"),
        ("A13", "=((1))"),
        ("A14", ".5+1"),
        ("A15", "3*4"),
    ]);
    assert_eq!(text(&s, "A1"), "=SUM(A1:B5)+$C$3*C$4-$D5");
    assert_eq!(text(&s, "A2"), "=1.50+2");
    assert_eq!(text(&s, "A3"), "=B1+B2");
    assert_eq!(text(&s, "A4"), "=-B1");
    assert_eq!(text(&s, "A5"), "=SUM(B1:B3)");
    assert_eq!(text(&s, "A6"), "=PI()*2");
    assert_eq!(text(&s, "A7"), "=(1+2)*3");
    assert_eq!(text(&s, "A8"), "=IF(B1>0,\"yes\",\"no \"\"x\"\"\")");
    assert_eq!(text(&s, "A9"), "=SUM(A1:B5)");
    assert_eq!(text(&s, "A10"), "=1&0|~1");
    assert_eq!(text(&s, "A11"), "=PI()");
    assert_eq!(text(&s, "A12"), "=2^-3");
    assert_eq!(text(&s, "A13"), "=((1))");
    assert_eq!(text(&s, "A14"), "=.5+1");
    assert_eq!(text(&s, "A15"), "=3*4");
    assert_eq!(num(&s, "A7"), 9.0);
    assert_eq!(num(&s, "A12"), 0.125);
    assert!(s.is_formula(2, 0));
    assert!(s.is_formula(14, 0));
}

#[test]
fn formula_errors() {
    let mut s = Sheet::new();
    let mut err = |t: &str| s.set_input(0, 0, t).expect_err(t);
    assert_eq!(err("=1+"), "Missing operand.");
    assert_eq!(err("="), "Missing operand.");
    assert_eq!(err("=*2"), "Missing operand.");
    assert_eq!(err("=()"), "Missing operand.");
    assert_eq!(err("=(1+2"), "Missing parenthesis.");
    assert_eq!(err("=1+2)"), "Missing parenthesis.");
    assert_eq!(err("=SUM(1,2"), "Missing parenthesis.");
    assert_eq!(err("=PMT(1,2)"), "Wrong number of arguments.");
    assert_eq!(err("=PI(1)"), "Wrong number of arguments.");
    assert_eq!(err("=SUM()"), "Wrong number of arguments.");
    assert_eq!(err("=FOO(1)"), "Function not valid.");
    assert_eq!(err("=@(1)"), "Function not valid.");
    assert_eq!(err("=ZZ1+1"), "Reference not valid.");
    assert_eq!(err("=A5000"), "Reference not valid.");
    assert_eq!(err("=nosuchname"), "Reference not valid.");
    assert_eq!(err("=A1:"), "Reference not valid.");
    assert_eq!(err("=1 2"), "Missing operator.");
    assert_eq!(err("=1E999"), "Number not valid.");
    // Nothing was stored by the failed attempts.
    assert!(s.is_empty(0, 0));
    assert!(s.set_input(MAX_ROWS, 0, "1").is_err());
    assert!(s.set_input(0, MAX_COLS, "1").is_err());
}

#[test]
fn hostile_formulas_do_not_overflow() {
    let mut s = Sheet::new();
    let deep = format!("={}1{}", "(".repeat(5000), ")".repeat(5000));
    assert!(s.set_input(0, 0, &deep).is_err());
    let minus = format!("={}1", "-".repeat(5000));
    assert!(s.set_input(0, 0, &minus).is_err());
    let long = format!("=1{}", "+1".repeat(5000));
    assert!(s.set_input(0, 0, &long).is_err());
    let ok = format!("=1{}", "+1".repeat(200));
    s.set_input(0, 0, &ok).unwrap();
    assert_eq!(s.value(0, 0), Value::Number(201.0));
    let nested = format!("={}1{}", "(".repeat(40), ")".repeat(40));
    s.set_input(0, 1, &nested).unwrap();
    assert_eq!(s.value(0, 1), Value::Number(1.0));
    for junk in ["=\"", "=#", "=#AND", "=$", "=$$A1", "=A1:B", "=@", "=,", "=1..2", "=\u{1F600}", "=é+1"] {
        let _ = s.set_input(1, 0, junk);
        let _ = parse_entry(junk);
    }
}

#[test]
fn entries() {
    assert_eq!(parse_entry(""), Entry::Empty);
    assert_eq!(parse_entry("42"), Entry::Number(42.0, None));
    assert_eq!(parse_entry(" -3.5 "), Entry::Number(-3.5, None));
    assert_eq!(parse_entry("+7"), Entry::Number(7.0, None));
    assert_eq!(parse_entry(".5"), Entry::Number(0.5, None));
    assert_eq!(parse_entry("1E3"), Entry::Number(1000.0, None));
    assert_eq!(parse_entry("12%"), Entry::Number(0.12, Some(Format::Percent(0))));
    assert_eq!(parse_entry("12.5%"), Entry::Number(0.125, Some(Format::Percent(1))));
    assert_eq!(parse_entry("$1,234.50"), Entry::Number(1234.5, Some(Format::Currency(2))));
    assert_eq!(parse_entry("-$5"), Entry::Number(-5.0, Some(Format::Currency(2))));
    assert_eq!(parse_entry("1,234,567"), Entry::Number(1234567.0, Some(Format::Comma(0))));
    assert_eq!(parse_entry("\"123"), Entry::Text("123".into()));
    assert_eq!(parse_entry("hello"), Entry::Text("hello".into()));
    assert_eq!(parse_entry("A1+B1"), Entry::Text("A1+B1".into()));
    assert_eq!(parse_entry("12,34"), Entry::Text("12,34".into()));
    assert_eq!(parse_entry("1,2345"), Entry::Text("1,2345".into()));
    assert_eq!(parse_entry("2nd quarter"), Entry::Text("2nd quarter".into()));
    assert_eq!(parse_entry("-----"), Entry::Text("-----".into()));
    assert_eq!(parse_entry("(none)"), Entry::Text("(none)".into()));
    assert_eq!(parse_entry("@home"), Entry::Text("@home".into()));
    assert_eq!(parse_entry("=a1+b1"), Entry::Formula("=A1+B1".into()));
    assert_eq!(parse_entry("+a1+b1"), Entry::Formula("=A1+B1".into()));
    assert_eq!(parse_entry("-a1"), Entry::Formula("=-A1".into()));
    assert_eq!(parse_entry("@sum(a1:a3)"), Entry::Formula("=SUM(A1:A3)".into()));
    assert_eq!(parse_entry("(1+2)"), Entry::Formula("=(1+2)".into()));
    assert_eq!(parse_entry("2*3"), Entry::Formula("=2*3".into()));
    assert_eq!(parse_entry("=price*qty"), Entry::Formula("=price*qty".into()));
    assert_eq!(parse_entry("=1+"), Entry::Formula("=1+".into()));
    assert_eq!(parse_entry("6/14/89"), Entry::Number(32673.0, Some(Format::DateTime(DateFmt::MDYShort))));
    assert_eq!(parse_entry("6/14/1989"), Entry::Number(32673.0, Some(Format::DateTime(DateFmt::MDYShort))));
    assert_eq!(parse_entry("June 14, 1989"), Entry::Number(32673.0, Some(Format::DateTime(DateFmt::MDYLong))));
    assert_eq!(parse_entry("jun 14, 1989"), Entry::Number(32673.0, Some(Format::DateTime(DateFmt::MDYLong))));
    assert_eq!(parse_entry("6/89"), Entry::Number(32660.0, Some(Format::DateTime(DateFmt::MYShort))));
    assert_eq!(parse_entry("June 1989"), Entry::Number(32660.0, Some(Format::DateTime(DateFmt::MYLong))));
    assert_eq!(parse_entry("June"), Entry::Text("June".into()));
    assert_eq!(parse_entry("13/45"), Entry::Formula("=13/45".into()));
    assert_eq!(parse_entry("2/30/89"), Entry::Formula("=2/30/89".into()));
    match parse_entry("6/14") {
        Entry::Number(v, Some(Format::DateTime(DateFmt::MDShort))) => {
            let (_, m, d) = serial_to_date(v).unwrap();
            assert_eq!((m, d), (6, 14));
        }
        other => panic!("{:?}", other),
    }
    match parse_entry("June 14") {
        Entry::Number(_, Some(Format::DateTime(DateFmt::MDLong))) => {}
        other => panic!("{:?}", other),
    }
    assert_eq!(parse_entry("3:05 PM"), Entry::Number(54300.0 / 86400.0, Some(Format::DateTime(DateFmt::HM12))));
    assert_eq!(parse_entry("3:05:09 pm"), Entry::Number(54309.0 / 86400.0, Some(Format::DateTime(DateFmt::HMS12))));
    assert_eq!(parse_entry("15:05"), Entry::Number(54300.0 / 86400.0, Some(Format::DateTime(DateFmt::HM24))));
    assert_eq!(parse_entry("15:05:09"), Entry::Number(54309.0 / 86400.0, Some(Format::DateTime(DateFmt::HMS24))));
    assert_eq!(parse_entry("12:00 AM"), Entry::Number(0.0, Some(Format::DateTime(DateFmt::HM12))));
    assert_eq!(parse_entry("25:00"), Entry::Text("25:00".into()));
}

#[test]
fn typed_values_set_formats() {
    let mut s = sheet(&[("A1", "$1,234.50"), ("A2", "12.5%"), ("A3", "6/14/89"), ("A4", "\"007"), ("A5", "3:05 PM")]);
    assert_eq!(s.format(0, 0), Format::Currency(2));
    assert_eq!(s.display(0, 0), "$1,234.50");
    assert_eq!(s.format(1, 0), Format::Percent(1));
    assert_eq!(s.display(1, 0), "12.5%");
    assert_eq!(text(&s, "A2"), "12.5%");
    assert_eq!(s.format(2, 0), Format::DateTime(DateFmt::MDYShort));
    assert_eq!(s.display(2, 0), "6/14/89");
    assert_eq!(text(&s, "A3"), "6/14/89");
    assert_eq!(val(&s, "A4"), Value::Text("007".into()));
    assert_eq!(text(&s, "A4"), "\"007");
    assert_eq!(s.display(3, 0), "007");
    assert_eq!(s.display(4, 0), "3:05 PM");
    assert_eq!(text(&s, "A5"), "3:05:00 PM");
    // An explicit format is kept when a plain number or currency is typed...
    s.set_format(rg("B1"), Format::Fixed(1));
    s.set_input(0, 1, "$5").unwrap();
    assert_eq!(s.format(0, 1), Format::Fixed(1));
    // ...but a date always shows as a date.
    s.set_input(0, 1, "6/14/89").unwrap();
    assert_eq!(s.format(0, 1), Format::DateTime(DateFmt::MDYShort));
    // A cell with a date form keeps it when another date is typed.
    s.set_format(rg("B1"), Format::DateTime(DateFmt::MYLong));
    s.set_input(0, 1, "7/4/90").unwrap();
    assert_eq!(s.display(0, 1), "July 1990");
    assert_eq!(text(&s, "B1"), "July 4, 1990");
    // What the formula bar shows can be typed back in unchanged.
    for at in ["A1", "A2", "A3", "A5", "B1"] {
        let (r, c) = parse_cell_ref(at).unwrap();
        let before = s.value(r, c);
        let shown = s.input_text(r, c);
        s.set_input(r, c, &shown).unwrap();
        assert_eq!(s.value(r, c), before, "{} via {}", at, shown);
    }
    // Clearing keeps the format.
    s.set_input(0, 0, "").unwrap();
    assert!(s.is_empty(0, 0));
    assert_eq!(s.format(0, 0), Format::Currency(2));
    assert_eq!(text(&s, "A1"), "");
}

// ----- functions -----------------------------------------------------------

#[test]
fn exactly_the_57_functions() {
    assert_eq!(Func::ALL.len(), 57);
    let expected = "ABS ACOS ASIN ATAN ATAN2 AVG CHOOSE COLS COS COUNT CTERM DATE DAY DDB ERR EXP \
                    FALSE FV HLOOKUP HOUR IF INDEX INT IRR ISERR ISNA LN LOG MAX MIN MINUTE MOD MONTH \
                    NA NOW NPV PI PMT PV RAND RATE ROUND ROWS SECOND SIN SLN SQRT STD SUM SYD TAN TERM \
                    TIME TRUE VAR VLOOKUP YEAR";
    let names: Vec<&str> = Func::ALL.iter().map(|f| f.name()).collect();
    assert_eq!(names, expected.split_whitespace().collect::<Vec<_>>());
    for f in Func::ALL {
        assert_eq!(Func::from_name(&f.name().to_lowercase()), Some(*f));
    }
    assert_eq!(Func::from_name("SUMIF"), None);
}

#[test]
fn math_functions() {
    assert_calc("=ABS(-3.5)", 3.5);
    assert_calc("=INT(2.9)", 2.0);
    assert_calc("=INT(-2.9)", -2.0);
    assert_calc("=SQRT(16)", 4.0);
    assert_eq!(calc("=SQRT(-1)"), Value::Err);
    assert_calc("=EXP(1)", std::f64::consts::E);
    assert_calc("=LN(EXP(2))", 2.0);
    assert_eq!(calc("=LN(0)"), Value::Err);
    assert_calc("=LOG(1000)", 3.0);
    assert_eq!(calc("=LOG(-1)"), Value::Err);
    assert_calc("=PI()", std::f64::consts::PI);
    assert_calc("=PI", std::f64::consts::PI);
    assert_calc("=SIN(PI()/2)", 1.0);
    assert_calc("=COS(0)", 1.0);
    assert_calc("=TAN(PI()/4)", 1.0);
    assert_calc("=ASIN(1)", std::f64::consts::FRAC_PI_2);
    assert_calc("=ACOS(1)", 0.0);
    assert_eq!(calc("=ACOS(2)"), Value::Err);
    assert_calc("=ATAN(1)", std::f64::consts::FRAC_PI_4);
    assert_calc("=ATAN2(1,1)", std::f64::consts::FRAC_PI_4);
    assert_calc("=ATAN2(0,1)", std::f64::consts::FRAC_PI_2);
    assert_calc("=ATAN2(-1,0)", std::f64::consts::PI);
    assert_eq!(calc("=ATAN2(0,0)"), Value::Err);
    assert_calc("=MOD(7,3)", 1.0);
    assert_calc("=MOD(-7,3)", -1.0);
    assert_eq!(calc("=MOD(7,0)"), Value::Err);
    assert_calc("=ROUND(2.675,2)", 2.68);
    assert_calc("=ROUND(-2.5,0)", -3.0);
    assert_calc("=ROUND(1234.567,-2)", 1200.0);
    assert_calc("=ROUND(1250,-2)", 1300.0);
    assert_calc("=ROUND(0.000123456,6)", 0.000123);
    assert_calc("=ROUND(5,14)", 5.0);
    assert_eq!(calc("=ROUND(5,15)"), Value::Err);
    assert_eq!(calc("=ROUND(5,-15)"), Value::Err);
    assert_calc("=TRUE()", 1.0);
    assert_calc("=FALSE()", 0.0);
    assert_calc("=TRUE+TRUE", 2.0);
    assert_eq!(calc("=ERR()"), Value::Err);
    assert_eq!(calc("=NA()"), Value::NA);
    let r = calc_num("=RAND()");
    assert!((0.0..1.0).contains(&r));
    assert!(calc_num("=RAND()<>RAND()") == 1.0);
}

#[test]
fn logic_functions() {
    assert_calc("=IF(1,10,20)", 10.0);
    assert_calc("=IF(0,10,20)", 20.0);
    assert_calc("=IF(2>1,10,1/0)", 10.0);
    assert_eq!(calc("=IF(2<1,10,1/0)"), Value::Err);
    assert_eq!(calc("=IF(1,\"yes\",\"no\")"), Value::Text("yes".into()));
    assert_calc("=CHOOSE(0,10,20,30)", 10.0);
    assert_calc("=CHOOSE(2,10,20,30)", 30.0);
    assert_calc("=CHOOSE(1.9,10,20,30)", 20.0);
    assert_eq!(calc("=CHOOSE(3,10,20,30)"), Value::Err);
    assert_eq!(calc("=CHOOSE(-1,10,20,30)"), Value::Err);
    assert_calc("=CHOOSE(0,10,1/0)", 10.0);
}

#[test]
fn statistics_functions() {
    let s = sheet(&[
        ("A1", "2"),
        ("A2", "4"),
        ("A3", "4"),
        ("A4", "4"),
        ("A5", "5"),
        ("A6", "5"),
        ("A7", "7"),
        ("A8", "9"),
        ("B1", "10"),
        ("B2", "label"),
        ("B4", "20"),
        ("C1", "=SUM(A1:A8)"),
        ("C2", "=AVG(A1:A8)"),
        ("C3", "=COUNT(A1:A8)"),
        ("C4", "=MIN(A1:A8)"),
        ("C5", "=MAX(A1:A8)"),
        ("C6", "=STD(A1:A8)"),
        ("C7", "=VAR(A1:A8)"),
        ("C8", "=SUM(B1:B4)"),
        ("C9", "=AVG(B1:B4)"),
        ("C10", "=COUNT(B1:B4)"),
        ("C11", "=MIN(B1:B4)"),
        ("C12", "=SUM(A1:A2,B1,100)"),
        ("C13", "=COUNT(D1:D9)"),
        ("C14", "=SUM(D1:D9)"),
        ("C15", "=AVG(D1:D9)"),
        ("C16", "=MAX(A1:B8,50)"),
        ("C17", "=COUNT(A1:B8,D1)"),
        ("C18", "=AVG(1,2,3,6)"),
        ("E1", "=1/0"),
        ("E2", "=SUM(E1:E1)"),
        ("E3", "=COUNT(E1:E1)"),
    ]);
    assert_eq!(num(&s, "C1"), 40.0);
    assert_eq!(num(&s, "C2"), 5.0);
    assert_eq!(num(&s, "C3"), 8.0);
    assert_eq!(num(&s, "C4"), 2.0);
    assert_eq!(num(&s, "C5"), 9.0);
    assert!(close(num(&s, "C6"), 2.0));
    assert!(close(num(&s, "C7"), 4.0));
    assert_eq!(num(&s, "C8"), 30.0);
    assert_eq!(num(&s, "C9"), 10.0);
    assert_eq!(num(&s, "C10"), 3.0);
    assert_eq!(num(&s, "C11"), 0.0);
    assert_eq!(num(&s, "C12"), 116.0);
    assert_eq!(num(&s, "C13"), 0.0);
    assert_eq!(num(&s, "C14"), 0.0);
    assert_eq!(val(&s, "C15"), Value::Err);
    assert_eq!(num(&s, "C16"), 50.0);
    assert_eq!(num(&s, "C17"), 11.0);
    assert_eq!(num(&s, "C18"), 3.0);
    assert_eq!(val(&s, "E2"), Value::Err);
    assert_eq!(num(&s, "E3"), 1.0);
}

#[test]
fn lookup_functions() {
    let s = sheet(&[
        ("A1", "0"),
        ("B1", "none"),
        ("C1", "0"),
        ("A2", "100"),
        ("B2", "low"),
        ("C2", "0.05"),
        ("A3", "500"),
        ("B3", "mid"),
        ("C3", "0.1"),
        ("A4", "1000"),
        ("B4", "high"),
        ("C4", "0.15"),
        ("E1", "=VLOOKUP(250,A1:C4,1)"),
        ("E2", "=VLOOKUP(500,A1:C4,2)"),
        ("E3", "=VLOOKUP(99999,A1:C4,2)"),
        ("E4", "=VLOOKUP(-1,A1:C4,1)"),
        ("E5", "=VLOOKUP(250,A1:C4,3)"),
        ("E6", "=VLOOKUP(250,A1:C4,0)"),
        ("E7", "=INDEX(A1:C4,1,2)"),
        ("E8", "=INDEX(A1:C4,0,0)"),
        ("E9", "=INDEX(A1:C4,3,0)"),
        ("E10", "=INDEX(A1:C4,0,4)"),
        ("E11", "=COLS(A1:C4)"),
        ("E12", "=ROWS(A1:C4)"),
        ("E13", "=ROWS(5)"),
        ("E14", "=VLOOKUP(\"MID\",B1:C4,1)"),
        // A table lying on its side.
        ("G1", "1"),
        ("H1", "2"),
        ("I1", "3"),
        ("G2", "10"),
        ("H2", "20"),
        ("I2", "30"),
        ("G4", "=HLOOKUP(2.5,G1:I2,1)"),
        ("G5", "=HLOOKUP(3,G1:I2,0)"),
        ("G6", "=HLOOKUP(0,G1:I2,1)"),
        ("G7", "=HLOOKUP(2,G1:I2,2)"),
    ]);
    assert_eq!(val(&s, "E1"), Value::Text("low".into()));
    assert_eq!(num(&s, "E2"), 0.1);
    assert_eq!(num(&s, "E3"), 0.15);
    assert_eq!(val(&s, "E4"), Value::Err);
    assert_eq!(val(&s, "E5"), Value::Err);
    assert_eq!(num(&s, "E6"), 100.0);
    assert_eq!(val(&s, "E7"), Value::Text("mid".into()));
    assert_eq!(num(&s, "E8"), 0.0);
    assert_eq!(val(&s, "E9"), Value::Err);
    assert_eq!(val(&s, "E10"), Value::Err);
    assert_eq!(num(&s, "E11"), 3.0);
    assert_eq!(num(&s, "E12"), 4.0);
    assert_eq!(val(&s, "E13"), Value::Err);
    assert_eq!(num(&s, "E14"), 0.1);
    assert_eq!(num(&s, "G4"), 20.0);
    assert_eq!(num(&s, "G5"), 3.0);
    assert_eq!(val(&s, "G6"), Value::Err);
    assert_eq!(val(&s, "G7"), Value::Err);
}

#[test]
fn financial_functions() {
    // PMT(principal, rate, term)
    assert_calc("=PMT(10000,0.14/12,60)", 232.68250849387644);
    assert_calc("=PMT(1200,0,12)", 100.0);
    assert_eq!(calc("=PMT(1200,0.1,0)"), Value::Err);
    // PV(payment, rate, term)
    assert_calc("=PV(232.68250849387644,0.14/12,60)", 10000.0);
    assert_calc("=PV(100,0,12)", 1200.0);
    // FV(payment, rate, term)
    assert_calc("=FV(100,0.1,3)", 331.0);
    assert_calc("=FV(100,0,3)", 300.0);
    // NPV(rate, range)
    let s = sheet(&[
        ("A1", "-1000"),
        ("A2", "500"),
        ("A3", "600"),
        ("A4", "=NPV(0.1,A2:A3)"),
        ("A5", "=IRR(0.1,A1:A3)"),
        ("A6", "=NPV(A5,A1:A3)"),
        ("A7", "=IRR(0.1,A2:A3)"),
    ]);
    assert!(close(num(&s, "A4"), 500.0 / 1.1 + 600.0 / 1.21));
    assert!((num(&s, "A5") - 0.0639).abs() < 1e-4);
    assert!(num(&s, "A6").abs() < 1e-6);
    assert_eq!(val(&s, "A7"), Value::Err);
    // RATE(fv, pv, term)
    assert_calc("=RATE(121,100,2)", 0.1);
    assert_eq!(calc("=RATE(121,0,2)"), Value::Err);
    // TERM(payment, rate, fv)
    assert_calc("=TERM(100,0.1,331)", 3.0);
    // CTERM(rate, fv, pv)
    assert_calc("=CTERM(0.1,121,100)", 2.0);
    // Depreciation
    assert_calc("=SLN(10000,1000,5)", 1800.0);
    assert_eq!(calc("=SLN(10000,1000,0)"), Value::Err);
    assert_calc("=SYD(10000,1000,5,1)", 3000.0);
    assert_calc("=SYD(10000,1000,5,5)", 600.0);
    assert_eq!(calc("=SYD(10000,1000,5,6)"), Value::Err);
    assert_calc("=DDB(10000,1000,5,1)", 4000.0);
    assert_calc("=DDB(10000,1000,5,2)", 2400.0);
    assert_calc("=DDB(10000,1000,5,3)", 1440.0);
    assert_calc("=DDB(10000,1000,5,4)", 864.0);
    assert_calc("=DDB(10000,1000,5,5)", 296.0);
    assert_calc(
        "=DDB(10000,1000,5,1)+DDB(10000,1000,5,2)+DDB(10000,1000,5,3)+DDB(10000,1000,5,4)+DDB(10000,1000,5,5)",
        9000.0,
    );
    assert_eq!(calc("=DDB(10000,1000,5,6)"), Value::Err);
}

#[test]
fn date_functions() {
    assert_calc("=DATE(89,6,14)", 32673.0);
    assert_calc("=DATE(1989,6,14)", 32673.0);
    assert_calc("=DATE(0,1,1)", 1.0);
    assert_calc("=DATE(0,2,29)", 60.0);
    assert_calc("=DATE(0,3,1)", 61.0);
    assert_calc("=DATE(179,6,3)", 65534.0);
    assert_eq!(calc("=DATE(179,6,4)"), Value::Err);
    assert_eq!(calc("=DATE(180,1,1)"), Value::Err);
    assert_eq!(calc("=DATE(89,2,29)"), Value::Err);
    assert_eq!(calc("=DATE(89,6,31)"), Value::Err);
    assert_eq!(calc("=DATE(-1,6,1)"), Value::Err);
    // Month 13 rolls into the next year (the loan schedule template steps
    // through months with DATE(YEAR(x),MONTH(x)+1,1)).
    assert_calc("=DATE(89,13,1)-DATE(90,1,1)", 0.0);
    assert_calc("=DAY(32673)", 14.0);
    assert_calc("=MONTH(32673)", 6.0);
    assert_calc("=YEAR(32673)", 89.0);
    assert_calc("=YEAR(DATE(2001,1,1))", 101.0);
    assert_calc("=DAY(60)", 29.0);
    assert_calc("=MONTH(60)", 2.0);
    assert_calc("=MONTH(61)", 3.0);
    assert_eq!(calc("=DAY(0)"), Value::Err);
    assert_eq!(calc("=DAY(65535)"), Value::Err);
    assert_calc("=TIME(12,0,0)", 0.5);
    assert_calc("=TIME(15,5,9)", 54309.0 / 86400.0);
    assert_eq!(calc("=TIME(24,0,0)"), Value::Err);
    assert_calc("=HOUR(TIME(15,5,9))", 15.0);
    assert_calc("=MINUTE(TIME(15,5,9))", 5.0);
    assert_calc("=SECOND(TIME(15,5,9))", 9.0);
    assert_calc("=HOUR(32673.75)", 18.0);
    let now = calc_num("=NOW()");
    assert!(now > 46000.0 && now < 65535.0, "NOW() = {}", now);
    assert!((today_serial() - now).abs() < 1.0);
}

#[test]
fn the_1900_leap_day() {
    assert_eq!(date_to_serial(1900, 1, 1), Some(1.0));
    assert_eq!(date_to_serial(1900, 2, 28), Some(59.0));
    assert_eq!(date_to_serial(1900, 2, 29), Some(60.0));
    assert_eq!(date_to_serial(1900, 3, 1), Some(61.0));
    assert_eq!(date_to_serial(1989, 6, 14), Some(32673.0));
    assert_eq!(date_to_serial(89, 6, 14), Some(32673.0));
    assert_eq!(date_to_serial(2000, 2, 29), Some(36585.0));
    assert_eq!(date_to_serial(2079, 6, 3), Some(65534.0));
    assert_eq!(date_to_serial(2079, 6, 4), None);
    assert_eq!(date_to_serial(1899, 12, 31), None);
    assert_eq!(date_to_serial(1989, 2, 29), None);
    assert_eq!(date_to_serial(1989, 13, 1), None);
    assert_eq!(date_to_serial(1989, 0, 1), None);
    assert_eq!(date_to_serial(1989, 1, 0), None);
    assert_eq!(serial_to_date(1.0), Some((1900, 1, 1)));
    assert_eq!(serial_to_date(59.0), Some((1900, 2, 28)));
    assert_eq!(serial_to_date(60.0), Some((1900, 2, 29)));
    assert_eq!(serial_to_date(61.0), Some((1900, 3, 1)));
    assert_eq!(serial_to_date(366.0), Some((1900, 12, 31)));
    assert_eq!(serial_to_date(367.0), Some((1901, 1, 1)));
    assert_eq!(serial_to_date(32673.9), Some((1989, 6, 14)));
    assert_eq!(serial_to_date(65534.0), Some((2079, 6, 3)));
    assert_eq!(serial_to_date(65535.0), None);
    assert_eq!(serial_to_date(0.0), None);
    assert_eq!(serial_to_date(-5.0), None);
    assert_eq!(serial_to_date(f64::NAN), None);
    assert_eq!(serial_to_date(f64::INFINITY), None);
    // Every serial survives a round trip.
    for n in 1..=65534 {
        let (y, m, d) = serial_to_date(n as f64).unwrap();
        assert_eq!(date_to_serial(y, m, d), Some(n as f64), "serial {}", n);
    }
}

// ----- formats -------------------------------------------------------------

fn fmt(x: f64, f: Format, w: usize) -> String {
    format_value(&Value::Number(x), f, w)
}

#[test]
fn number_formats() {
    assert_eq!(fmt(-1234.5, Format::Currency(2), 20), "($1,234.50)");
    assert_eq!(fmt(1234.5, Format::Currency(2), 20), "$1,234.50");
    assert_eq!(fmt(1234567.891, Format::Currency(0), 20), "$1,234,568");
    assert_eq!(fmt(0.5, Format::Currency(2), 20), "$0.50");
    assert_eq!(fmt(0.125, Format::Percent(1), 20), "12.5%");
    assert_eq!(fmt(0.07, Format::Percent(0), 20), "7%");
    assert_eq!(fmt(-0.5, Format::Percent(2), 20), "-50.00%");
    assert_eq!(fmt(1234.5, Format::Exponential(2), 20), "1.23E+03");
    assert_eq!(fmt(-0.00012345, Format::Exponential(3), 20), "-1.234E-04");
    assert_eq!(fmt(0.0, Format::Exponential(1), 20), "0.0E+00");
    assert_eq!(fmt(1e100, Format::Exponential(0), 20), "1E+100");
    assert_eq!(fmt(1234.567, Format::Fixed(2), 20), "1234.57");
    assert_eq!(fmt(2.675, Format::Fixed(2), 20), "2.68");
    assert_eq!(fmt(-1234.567, Format::Fixed(0), 20), "-1235");
    assert_eq!(fmt(-0.001, Format::Fixed(2), 20), "0.00");
    assert_eq!(fmt(0.999, Format::Fixed(2), 20), "1.00");
    assert_eq!(fmt(5.0, Format::Fixed(7), 20), "5.0000000");
    assert_eq!(fmt(1234567.0, Format::Comma(2), 20), "1,234,567.00");
    assert_eq!(fmt(-1234.5, Format::Comma(1), 20), "(1,234.5)");
    assert_eq!(fmt(999.0, Format::Comma(0), 20), "999");
    assert_eq!(fmt(1000.0, Format::Comma(0), 20), "1,000");
    assert_eq!(fmt(0.0, Format::TrueFalse, 20), "FALSE");
    assert_eq!(fmt(-3.0, Format::TrueFalse, 20), "TRUE");
    // A number that does not fit shows as a full column of #.
    assert_eq!(fmt(1234567.0, Format::Fixed(2), 4), "####");
    assert_eq!(fmt(-1234.5, Format::Currency(2), 10), "##########");
    assert_eq!(fmt(-1234.5, Format::Currency(2), 11), "($1,234.50)");
    assert_eq!(fmt(5.0, Format::Fixed(2), 0), "");
    // Text is never cut, errors show as they are.
    assert_eq!(format_value(&Value::Text("a long label".into()), Format::Fixed(2), 3), "a long label");
    assert_eq!(format_value(&Value::Err, Format::General, 10), "ERR");
    assert_eq!(format_value(&Value::NA, Format::Currency(2), 10), "N/A");
    assert_eq!(format_value(&Value::Empty, Format::Currency(2), 10), "");
}

#[test]
fn general_format() {
    let g = Format::General;
    assert_eq!(fmt(0.0, g, 10), "0");
    assert_eq!(fmt(42.0, g, 10), "42");
    assert_eq!(fmt(-42.5, g, 10), "-42.5");
    assert_eq!(fmt(0.1 + 0.2, g, 20), "0.3");
    assert_eq!(fmt(1.0 / 3.0, g, 10), "0.33333333");
    assert_eq!(fmt(2.0 / 3.0, g, 10), "0.66666667");
    assert_eq!(fmt(-1.0 / 3.0, g, 10), "-0.3333333");
    assert_eq!(fmt(1234.5678, g, 6), "1234.6");
    assert_eq!(fmt(1234.5678, g, 4), "1235");
    assert_eq!(fmt(99999.99, g, 6), "100000");
    assert_eq!(fmt(123456789012.0, g, 12), "123456789012");
    assert_eq!(fmt(123456789012.0, g, 10), "1.2346E+11");
    assert_eq!(fmt(123456789012.0, g, 6), "1E+11");
    assert_eq!(fmt(123456789012.0, g, 4), "####");
    assert_eq!(fmt(1e20, g, 10), "1E+20");
    assert_eq!(fmt(0.00001234, g, 10), "0.00001234");
    assert_eq!(fmt(0.0000000001234, g, 10), "1.234E-10");
    assert_eq!(fmt(265.90999999999985, g, 10), "265.91");
    assert_eq!(fmt(12345.0, g, 3), "###");
}

#[test]
fn date_formats() {
    let d = |f| Format::DateTime(f);
    let x = 32673.0 + 54309.0 / 86400.0; // June 14 1989, 3:05:09 PM
    assert_eq!(fmt(x, d(DateFmt::MDYShort), 20), "6/14/89");
    assert_eq!(fmt(x, d(DateFmt::MDYLong), 20), "June 14, 1989");
    assert_eq!(fmt(x, d(DateFmt::MYShort), 20), "6/89");
    assert_eq!(fmt(x, d(DateFmt::MYLong), 20), "June 1989");
    assert_eq!(fmt(x, d(DateFmt::MDShort), 20), "6/14");
    assert_eq!(fmt(x, d(DateFmt::MDLong), 20), "June 14");
    assert_eq!(fmt(x, d(DateFmt::MonthOnly), 20), "June");
    assert_eq!(fmt(x, d(DateFmt::HMS12), 20), "3:05:09 PM");
    assert_eq!(fmt(x, d(DateFmt::HM12), 20), "3:05 PM");
    assert_eq!(fmt(x, d(DateFmt::HMS24), 20), "15:05:09");
    assert_eq!(fmt(x, d(DateFmt::HM24), 20), "15:05");
    assert_eq!(fmt(0.0, d(DateFmt::HM12), 20), "12:00 AM");
    assert_eq!(fmt(0.5, d(DateFmt::HM12), 20), "12:00 PM");
    assert_eq!(fmt(60.0, d(DateFmt::MDYLong), 20), "February 29, 1900");
    assert_eq!(fmt(61.0, d(DateFmt::MDYShort), 20), "3/1/00");
    assert_eq!(fmt(36526.0, d(DateFmt::MDYShort), 20), "1/1/2000");
    // Too narrow, or not a date at all.
    assert_eq!(fmt(x, d(DateFmt::MDYLong), 10), "##########");
    assert_eq!(fmt(-1.0, d(DateFmt::MDYShort), 8), "########");
    assert_eq!(fmt(70000.0, d(DateFmt::MDYShort), 8), "########");
}

#[test]
fn display_and_alignment() {
    let mut s = sheet(&[("A1", "1234567.891"), ("A2", "a rather long label"), ("A3", "=1/0"), ("A4", "=A1*2")]);
    assert_eq!(s.col_width(0), 10);
    assert_eq!(s.display(0, 0), "1234567.89");
    assert_eq!(s.display(1, 0), "a rather long label");
    assert_eq!(s.display(2, 0), "ERR");
    assert_eq!(s.display(9, 9), "");
    assert_eq!(s.effective_align(0, 0), Align::Right);
    assert_eq!(s.effective_align(1, 0), Align::Left);
    assert_eq!(s.effective_align(2, 0), Align::Right);
    assert_eq!(s.effective_align(9, 9), Align::Left);
    s.set_align(rg("A1:A2"), Align::Center);
    assert_eq!(s.effective_align(0, 0), Align::Center);
    assert_eq!(s.align(1, 0), Align::Center);
    s.set_format(rg("A1"), Format::Currency(2));
    assert_eq!(s.display(0, 0), "##########");
    s.set_col_width(0, 14);
    assert_eq!(s.display(0, 0), "$1,234,567.89");
    s.set_col_width(0, 500);
    assert_eq!(s.col_width(0), 79);
    s.set_col_width(0, 0);
    assert_eq!(s.display(0, 0), "");
    s.set_col_width(0, 12);
    s.show_formulas = true;
    assert_eq!(s.display(3, 0), "=A1*2");
    assert_eq!(s.effective_align(3, 0), Align::Left);
    assert_eq!(s.display(1, 0), "a rather long label");
    s.show_formulas = false;
    assert_eq!(s.display(3, 0), "2469135.782");
    // Styles and locks.
    assert!(s.locked(0, 0));
    assert!(s.locked(50, 50));
    s.set_locked(rg("A1:B2"), false);
    assert!(!s.locked(1, 1));
    assert!(s.can_edit(0, 0));
    s.protect = true;
    assert!(s.can_edit(0, 0));
    assert!(!s.can_edit(5, 5));
    let bold = Style { bold: true, underline: false, italic: true };
    s.set_style(rg("B1:C3"), bold);
    assert_eq!(s.style(2, 2), bold);
    assert_eq!(s.style(3, 3), Style::default());
    // Formatting empty cells does not make them "used".
    assert_eq!(s.used_range(), Some(rg("A1:A4")));
    assert!(s.is_empty(2, 2));
}

// ----- recalculation -------------------------------------------------------

#[test]
fn natural_order_recalculation() {
    // Formulas entered before the cells they depend on.
    let mut s = sheet(&[("A1", "=B1+1"), ("B1", "=C1+1"), ("C1", "=D1+1"), ("D1", "10")]);
    assert_eq!(num(&s, "A1"), 13.0);
    s.set_input(0, 3, "20").unwrap();
    assert_eq!(num(&s, "A1"), 23.0);
    assert_eq!(num(&s, "B1"), 22.0);
}

#[test]
fn circular_references() {
    let s = sheet(&[("A1", "=A1+1")]);
    assert_eq!(val(&s, "A1"), Value::Err);
    let s = sheet(&[("A1", "=B1+1"), ("B1", "=C1+1"), ("C1", "=A1+1"), ("D1", "=A1"), ("E1", "5"), ("F1", "=E1*2")]);
    assert_eq!(val(&s, "A1"), Value::Err);
    assert_eq!(val(&s, "B1"), Value::Err);
    assert_eq!(val(&s, "C1"), Value::Err);
    assert_eq!(val(&s, "D1"), Value::Err);
    assert_eq!(num(&s, "F1"), 10.0);
    // A cycle cannot be hidden behind an error test.
    let s = sheet(&[("A1", "=IF(ISERR(B1),1,2)"), ("B1", "=A1")]);
    assert_eq!(val(&s, "A1"), Value::Err);
    assert_eq!(val(&s, "B1"), Value::Err);
    // A range that contains the formula itself.
    let s = sheet(&[("A1", "1"), ("A2", "2"), ("A3", "=SUM(A1:A3)")]);
    assert_eq!(val(&s, "A3"), Value::Err);
    // Breaking the cycle heals everything.
    let mut s = sheet(&[("A1", "=B1"), ("B1", "=A1")]);
    assert_eq!(val(&s, "A1"), Value::Err);
    s.set_input(1 - 1, 1, "7").unwrap();
    assert_eq!(num(&s, "A1"), 7.0);
    // Only the branch that is taken counts.
    let s = sheet(&[("A1", "=IF(B1=0,C1,0)"), ("B1", "=2+3"), ("C1", "=IF(B1=0,0,A1)")]);
    assert_eq!(num(&s, "A1"), 0.0);
    assert_eq!(num(&s, "C1"), 0.0);
}

#[test]
fn manual_calculation() {
    let mut s = sheet(&[("A1", "1"), ("B1", "=A1+1")]);
    s.manual_calc = true;
    s.set_input(0, 0, "10").unwrap();
    assert_eq!(num(&s, "B1"), 2.0);
    // A newly entered formula is worked out once, from what is there.
    s.set_input(0, 2, "=A1*2").unwrap();
    assert_eq!(num(&s, "C1"), 20.0);
    s.recalc();
    assert_eq!(num(&s, "B1"), 11.0);
}

#[test]
fn thousands_of_formulas_are_quick() {
    let mut csv = String::new();
    // A chain that points downwards (worst order for a naive recalculation),
    // running totals over a growing range, and a lookup per row.
    for r in 1..=4000 {
        csv.push_str(&format!(
            "{},=B{}+1,\"=SUM(A$1:A{})\",\"=IF(A{}>2000,VLOOKUP(A{},A$1:B$4000,1),0)\"\n",
            r,
            r + 1,
            r,
            r,
            r
        ));
    }
    let started = std::time::Instant::now();
    let mut s = Sheet::from_csv(&csv);
    assert_eq!(s.value(0, 1), Value::Number(4000.0));
    assert_eq!(s.value(3999, 2), Value::Number(4000.0 * 4001.0 / 2.0));
    assert_eq!(s.value(2999, 3), Value::Number(1001.0));
    s.set_input(0, 0, "2").unwrap();
    assert_eq!(s.value(3999, 2), Value::Number(4000.0 * 4001.0 / 2.0 + 1.0));
    assert!(started.elapsed().as_secs() < 20, "took {:?}", started.elapsed());
    // One enormous cycle.
    let mut s = Sheet::new();
    s.manual_calc = true;
    for r in 0..MAX_ROWS {
        s.set_input(r, 0, &format!("=A{}+1", (r + 1) % MAX_ROWS + 1)).unwrap();
    }
    s.recalc();
    assert_eq!(s.value(0, 0), Value::Err);
    assert_eq!(s.value(MAX_ROWS - 1, 0), Value::Err);
}

// ----- structural edits ----------------------------------------------------

#[test]
fn insert_and_delete_rows() {
    let mut s = sheet(&[
        ("A1", "1"),
        ("A2", "2"),
        ("A3", "3"),
        ("A4", "4"),
        ("B1", "=A3"),
        ("B2", "=SUM(A1:A4)"),
        ("B3", "=$A$4+A1"),
        ("B4", "=A2*2"),
    ]);
    s.set_name("data", rg("A1:A4"));
    s.set_name("three", rg("A3"));
    s.insert_rows(2, 2);
    assert_eq!(text(&s, "B1"), "=A5");
    assert_eq!(text(&s, "B2"), "=SUM(A1:A6)");
    assert_eq!(text(&s, "B5"), "=$A$6+A1");
    assert_eq!(text(&s, "B6"), "=A2*2");
    assert_eq!(num(&s, "A5"), 3.0);
    assert!(s.is_empty(2, 0) && s.is_empty(3, 0));
    assert_eq!(num(&s, "B2"), 10.0);
    assert_eq!(s.resolve_range("DATA"), Some(rg("A1:A6")));
    assert_eq!(s.resolve_range("three"), Some(rg("A5")));
    s.delete_rows(2, 2);
    assert_eq!(text(&s, "B1"), "=A3");
    assert_eq!(text(&s, "B2"), "=SUM(A1:A4)");
    assert_eq!(text(&s, "B3"), "=$A$4+A1");
    assert_eq!(s.resolve_range("data"), Some(rg("A1:A4")));
    // Deleting the row a formula points at.
    s.delete_rows(2, 1);
    assert_eq!(text(&s, "B1"), "=ERR");
    assert_eq!(val(&s, "B1"), Value::Err);
    assert_eq!(text(&s, "B2"), "=SUM(A1:A3)");
    assert_eq!(num(&s, "B2"), 7.0);
    assert_eq!(text(&s, "B3"), "=A2*2");
    assert_eq!(s.resolve_range("three"), None);
    assert_eq!(s.resolve_range("data"), Some(rg("A1:A3")));
    // "=ERR" can be typed back in and stays an error.
    s.set_input(0, 1, "=ERR+1").unwrap();
    assert_eq!(val(&s, "B1"), Value::Err);
    // Deleting everything a range covers.
    s.delete_rows(0, 3);
    assert_eq!(s.names(), vec![]);
    // Rows pushed off the bottom are lost; references to them become ERR.
    let mut s = sheet(&[("A4096", "5"), ("B1", "=A4096"), ("B2", "=SUM(A4000:A4096)"), ("A4000", "1")]);
    s.insert_rows(10, 1);
    assert_eq!(text(&s, "B1"), "=ERR");
    assert_eq!(text(&s, "B2"), "=SUM(A4001:A4096)");
    assert_eq!(num(&s, "B2"), 1.0);
    // Silly arguments are ignored.
    s.insert_rows(5000, 3);
    s.delete_rows(5000, 3);
    s.insert_rows(0, 0);
    s.delete_rows(4090, 100000);
}

#[test]
fn insert_and_delete_columns() {
    let mut s = sheet(&[("A1", "1"), ("B1", "2"), ("C1", "3"), ("D1", "=SUM(A1:C1)"), ("A2", "=C1"), ("B2", "=$B$1")]);
    s.set_col_width(2, 20);
    s.set_name("row", rg("A1:C1"));
    s.insert_cols(1, 1);
    assert_eq!(text(&s, "E1"), "=SUM(A1:D1)");
    assert_eq!(text(&s, "A2"), "=D1");
    assert_eq!(text(&s, "C2"), "=$C$1");
    assert_eq!(s.col_width(3), 20);
    assert_eq!(s.col_width(2), 10);
    assert_eq!(s.resolve_range("row"), Some(rg("A1:D1")));
    assert_eq!(num(&s, "E1"), 6.0);
    s.delete_cols(1, 1);
    assert_eq!(text(&s, "D1"), "=SUM(A1:C1)");
    assert_eq!(s.col_width(2), 20);
    s.delete_cols(1, 1);
    assert_eq!(text(&s, "C1"), "=SUM(A1:B1)");
    assert_eq!(num(&s, "C1"), 4.0);
    assert_eq!(text(&s, "A2"), "=B1");
    assert_eq!(s.col_width(1), 20);
    s.delete_cols(1, 1);
    assert_eq!(text(&s, "A2"), "=ERR");
    assert_eq!(text(&s, "B1"), "=SUM(A1:A1)");
    s.insert_cols(300, 1);
    s.delete_cols(250, 1000);
    assert_eq!(s.col_width(255), 10);
}

#[test]
fn copy_adjusts_relative_references() {
    let mut s = sheet(&[("A1", "1"), ("A2", "2"), ("B1", "=A1*2"), ("C1", "=$A$1+A$1+$A1+A1"), ("D1", "=SUM(A1:A2)")]);
    s.set_format(rg("B1"), Format::Currency(2));
    s.set_style(rg("B1"), Style { bold: true, underline: false, italic: false });
    s.copy_range(rg("B1:D1"), 1, 1);
    assert_eq!(text(&s, "B2"), "=A2*2");
    assert_eq!(text(&s, "C2"), "=$A$1+A$1+$A2+A2");
    assert_eq!(text(&s, "D2"), "=SUM(A2:A3)");
    assert_eq!(num(&s, "B2"), 4.0);
    assert_eq!(s.format(1, 1), Format::Currency(2));
    assert!(s.style(1, 1).bold);
    // Sideways, and off the edge of the sheet.
    s.copy_range(rg("B1"), 0, 5);
    assert_eq!(text(&s, "F1"), "=E1*2");
    s.copy_range(rg("B2"), 0, 0);
    assert_eq!(text(&s, "A1"), "=ERR*2");
    assert_eq!(val(&s, "A1"), Value::Err);
    // Copying empty cells clears the target.
    s.copy_range(rg("H1:H2"), 0, 0);
    assert!(s.is_empty(0, 0) && s.is_empty(1, 0));
    // Overlapping copy uses the original contents.
    let mut s = sheet(&[("A1", "1"), ("A2", "=A1+1"), ("A3", "=A2+1")]);
    s.copy_range(rg("A1:A3"), 1, 0);
    assert_eq!(text(&s, "A2"), "1");
    assert_eq!(text(&s, "A3"), "=A2+1");
    assert_eq!(text(&s, "A4"), "=A3+1");
    assert_eq!(num(&s, "A4"), 3.0);
    s.copy_range(rg("A4000:B4096"), 4090, 250);
}

#[test]
fn copy_values_only() {
    let mut s = sheet(&[("A1", "2"), ("A2", "=A1*10"), ("A3", "=1/0"), ("A4", "note"), ("A5", "=NA()")]);
    s.set_format(rg("A2"), Format::Fixed(1));
    s.copy_values(rg("A1:A5"), 0, 2);
    assert_eq!(text(&s, "C1"), "2");
    assert_eq!(text(&s, "C2"), "20");
    assert!(!s.is_formula(1, 2));
    assert_eq!(s.format(1, 2), Format::Fixed(1));
    assert_eq!(val(&s, "C3"), Value::Err);
    assert_eq!(val(&s, "C4"), Value::Text("note".into()));
    assert_eq!(val(&s, "C5"), Value::NA);
    s.set_input(0, 0, "3").unwrap();
    assert_eq!(num(&s, "A2"), 30.0);
    assert_eq!(num(&s, "C2"), 20.0);
}

#[test]
fn move_keeps_formulas_pointing_at_the_same_data() {
    let mut s = sheet(&[
        ("A1", "1"),
        ("A2", "2"),
        ("B1", "=A1+A2"),
        ("C1", "=B1*2"),
        ("C2", "=SUM(A1:A2)"),
        ("C3", "=SUM(A1:A3)"),
        ("E5", "9"),
        ("C4", "=E5"),
    ]);
    s.set_name("pair", rg("A1:A2"));
    s.move_range(rg("A1:B2"), 4, 4);
    // The moved formula still adds the (moved) cells.
    assert_eq!(text(&s, "F5"), "=E5+E6");
    assert_eq!(num(&s, "F5"), 3.0);
    // Formulas elsewhere follow the moved cells.
    assert_eq!(text(&s, "C1"), "=F5*2");
    assert_eq!(num(&s, "C1"), 6.0);
    assert_eq!(text(&s, "C2"), "=SUM(E5:E6)");
    // A range only partly inside the block stays where it is.
    assert_eq!(text(&s, "C3"), "=SUM(A1:A3)");
    // What the block landed on is gone.
    assert_eq!(text(&s, "C4"), "=ERR");
    assert!(s.is_empty(0, 0) && s.is_empty(0, 1));
    assert_eq!(s.resolve_range("pair"), Some(rg("E5:E6")));
    // A moved formula keeps pointing at cells outside the block.
    let mut s = sheet(&[("A1", "5"), ("B1", "=A1+1")]);
    s.move_range(rg("B1"), 3, 3);
    assert_eq!(text(&s, "D4"), "=A1+1");
    assert_eq!(num(&s, "D4"), 6.0);
    // Overlapping move.
    let mut s = sheet(&[("A1", "1"), ("A2", "2"), ("A3", "3"), ("B1", "=A3")]);
    s.move_range(rg("A1:A3"), 1, 0);
    assert_eq!(num(&s, "A2"), 1.0);
    assert_eq!(num(&s, "A4"), 3.0);
    assert!(s.is_empty(0, 0));
    assert_eq!(text(&s, "B1"), "=A4");
    s.move_range(rg("A1:B4"), 4095, 255);
    s.move_range(rg("A1:B4"), 9999, 9999);
}

#[test]
fn fill_right_and_down() {
    let mut s = sheet(&[("A1", "1"), ("A2", "=A1+1"), ("B1", "=A1*2"), ("B2", "x")]);
    s.fill_down(rg("A2:A5"));
    assert_eq!(text(&s, "A5"), "=A4+1");
    assert_eq!(num(&s, "A5"), 5.0);
    s.fill_right(rg("B1:D1"));
    assert_eq!(text(&s, "C1"), "=B1*2");
    assert_eq!(text(&s, "D1"), "=C1*2");
    assert_eq!(num(&s, "D1"), 8.0);
    s.fill_down(rg("B1:D3"));
    assert_eq!(text(&s, "B2"), "=A2*2");
    assert_eq!(text(&s, "D3"), "=C3*2");
    s.fill_right(rg("A1:A1"));
    s.fill_down(rg("IV4096"));
}

#[test]
fn fill_series_units() {
    let mut s = sheet(&[("A1", "5")]);
    s.fill_series(rg("A1:A5"), SeriesUnit::Number, 2.5);
    assert_eq!(num(&s, "A5"), 15.0);
    assert_eq!(num(&s, "A2"), 7.5);
    // Across a row.
    s.set_input(0, 2, "10").unwrap();
    s.fill_series(rg("C1:F1"), SeriesUnit::Number, -10.0);
    assert_eq!(num(&s, "F1"), -20.0);
    // Days, keeping the date format of the first cell.
    let mut s = sheet(&[("A1", "6/14/89")]);
    s.fill_series(rg("A1:A4"), SeriesUnit::Day, 7.0);
    assert_eq!(s.display(3, 0), "7/5/89");
    // Weekdays: June 14 1989 was a Wednesday.
    let mut s = sheet(&[("A1", "6/14/89")]);
    s.fill_series(rg("A1:A6"), SeriesUnit::Weekday, 1.0);
    let shown: Vec<String> = (0..6).map(|r| s.display(r, 0)).collect();
    assert_eq!(shown, ["6/14/89", "6/15/89", "6/16/89", "6/19/89", "6/20/89", "6/21/89"]);
    // Months, clipping to the end of shorter months.
    let mut s = sheet(&[("A1", "1/31/89")]);
    s.fill_series(rg("A1:A14"), SeriesUnit::Month, 1.0);
    assert_eq!(s.display(1, 0), "2/28/89");
    assert_eq!(s.display(2, 0), "3/31/89");
    assert_eq!(s.display(12, 0), "1/31/90");
    assert_eq!(s.display(13, 0), "2/28/90");
    // Years, and stopping at the end of the calendar.
    let mut s = sheet(&[("A1", "2/29/2076")]);
    s.fill_series(rg("A1:A6"), SeriesUnit::Year, 1.0);
    assert_eq!(s.display(1, 0), "2/28/2077");
    assert_eq!(s.display(3, 0), "2/28/2079");
    assert!(s.is_empty(4, 0));
    // Nothing happens without a starting number.
    let mut s = sheet(&[("A1", "text")]);
    s.fill_series(rg("A1:A5"), SeriesUnit::Number, 1.0);
    assert!(s.is_empty(1, 0));
    s.fill_series(rg("A1:A5"), SeriesUnit::Month, f64::NAN);
    s.fill_series(rg("A1:A5"), SeriesUnit::Weekday, 1e300);
}

#[test]
fn sorting() {
    let mut s = sheet(&[
        ("A1", "pear"),
        ("B1", "3"),
        ("C1", "=B1*10"),
        ("A2", "Apple"),
        ("B2", "1"),
        ("C2", "=B2*10"),
        ("A3", "12"),
        ("B3", "2"),
        ("C3", "=B3*10"),
        ("B4", "2"),
        ("C4", "=B4*10"),
        ("A5", "banana"),
        ("B5", "1"),
        ("C5", "=B5*10+$B$1"),
        ("E7", "=C1"),
    ]);
    s.sort_rows(rg("A1:A5"), &[(0, true)]);
    let col = |s: &Sheet, c: usize| -> Vec<String> { (0..5).map(|r| s.display(r, c)).collect() };
    // Numbers, then text without regard to case, blanks last.
    assert_eq!(col(&s, 0), ["12", "Apple", "banana", "pear", ""]);
    assert_eq!(col(&s, 1), ["2", "1", "1", "3", "2"]);
    // Formulas moved with their rows and still read their own row.
    assert_eq!(text(&s, "C1"), "=B1*10");
    assert_eq!(text(&s, "C3"), "=B3*10+$B$1");
    assert_eq!(num(&s, "C4"), 30.0);
    // A formula outside the sorted rows still points at the same place.
    assert_eq!(text(&s, "E7"), "=C1");
    // Descending: text first, blanks still last.
    s.sort_rows(rg("A1:A5"), &[(0, false)]);
    assert_eq!(col(&s, 0), ["pear", "banana", "Apple", "12", ""]);
    // Two keys: column B ascending, then column A descending.
    s.sort_rows(rg("A1:C5"), &[(1, true), (0, false)]);
    assert_eq!(col(&s, 1), ["1", "1", "2", "2", "3"]);
    assert_eq!(col(&s, 0), ["banana", "Apple", "12", "", "pear"]);
    // Sorting is stable and tolerant of odd arguments.
    s.sort_rows(rg("A1:C5"), &[]);
    s.sort_rows(rg("A3000:C4096"), &[(0, true)]);
    s.sort_rows(rg("A1:C5"), &[(999, true), (1, true), (0, true), (2, true)]);
}

// ----- names ---------------------------------------------------------------

#[test]
fn range_names() {
    let mut s = sheet(&[("A1", "1"), ("A2", "2"), ("A3", "3"), ("B1", "100")]);
    s.set_name("Sales", rg("A1:A3"));
    s.set_name("Total Income", rg("B1"));
    s.set_name("  ", rg("B1"));
    s.set_input(2, 2, "=sum(sales)+total income*2").unwrap();
    assert_eq!(text(&s, "C3"), "=SUM(Sales)+Total Income*2");
    assert_eq!(num(&s, "C3"), 206.0);
    s.set_input(3, 2, "=Total Income").unwrap();
    assert_eq!(num(&s, "C4"), 100.0);
    assert_eq!(s.names(), vec![("Sales".to_string(), rg("A1:A3")), ("Total Income".to_string(), rg("B1"))]);
    assert_eq!(s.resolve_range("sales"), Some(rg("A1:A3")));
    assert_eq!(s.resolve_range(" TOTAL INCOME "), Some(rg("B1")));
    assert_eq!(s.resolve_range("B2:C3"), Some(rg("B2:C3")));
    assert_eq!(s.resolve_range("d4"), Some(rg("D4")));
    assert_eq!(s.resolve_range("nothing"), None);
    // Redefining a name changes what formulas see.
    s.set_name("SALES", rg("A1:A2"));
    assert_eq!(num(&s, "C3"), 203.0);
    assert_eq!(s.names().len(), 2);
    // Deleting a name leaves working formulas behind.
    s.delete_name("sales");
    s.delete_name("Total Income");
    assert_eq!(text(&s, "C3"), "=SUM(A1:A2)+B1*2");
    assert_eq!(num(&s, "C3"), 203.0);
    assert_eq!(s.names(), vec![]);
    s.delete_name("never existed");
    assert!(s.set_input(0, 3, "=Sales").is_err());
}

#[test]
fn names_through_a_resolver() {
    struct Fields;
    impl NameResolver for Fields {
        fn lookup(&self, name: &str) -> Option<Value> {
            match name.to_lowercase().as_str() {
                "price" => Some(Value::Number(2.5)),
                "qty" => Some(Value::Number(4.0)),
                "state" => Some(Value::Text("WA".into())),
                "q1" => Some(Value::Number(7.0)),
                "blank" => Some(Value::Empty),
                "bad" => Some(Value::Err),
                "date_due" => Some(Value::Number(32673.0)),
                _ => None,
            }
        }
    }
    let f = Fields;
    assert_eq!(eval_with_names("=Price*Qty", &f), Value::Number(10.0));
    assert_eq!(eval_with_names("price*qty+1", &f), Value::Number(11.0));
    assert_eq!(eval_with_names("=State=\"wa\"", &f), Value::Number(1.0));
    assert_eq!(eval_with_names("=State", &f), Value::Text("WA".into()));
    assert_eq!(eval_with_names("=IF(Qty>3,\"bulk\",\"single\")", &f), Value::Text("bulk".into()));
    assert_eq!(eval_with_names("=Q1+1", &f), Value::Number(8.0));
    assert_eq!(eval_with_names("=SUM(Price,Qty,Q1)", &f), Value::Number(13.5));
    assert_eq!(eval_with_names("=MONTH(Date_Due)", &f), Value::Number(6.0));
    assert_eq!(eval_with_names("=blank", &f), Value::Empty);
    assert_eq!(eval_with_names("=blank+1", &f), Value::Number(1.0));
    assert_eq!(eval_with_names("=blank=\"\"", &f), Value::Number(1.0));
    assert_eq!(eval_with_names("=bad+1", &f), Value::Err);
    assert_eq!(eval_with_names("=unknown+1", &f), Value::Err);
    assert_eq!(eval_with_names("=A1", &f), Value::Err);
    assert_eq!(eval_with_names("=PI*2", &f), Value::Number(std::f64::consts::PI * 2.0));
    assert_eq!(eval_with_names("=Price*", &f), Value::Err);
    assert_eq!(eval_with_names("", &f), Value::Err);
    assert_eq!(eval_with_names("=2+3*4^2", &f), Value::Number(50.0));
}

// ----- searching -----------------------------------------------------------

#[test]
fn finding_text() {
    let mut s = sheet(&[("A1", "Apple"), ("C1", "apple pie"), ("B2", "=SUM(A5:A9)"), ("A3", "1234.5"), ("C3", "APPLE")]);
    s.set_format(rg("A3"), Format::Currency(2));
    assert_eq!(s.find("apple", (0, 0), true), Some((0, 2)));
    assert_eq!(s.find("apple", (0, 2), true), Some((2, 2)));
    assert_eq!(s.find("apple", (2, 2), true), Some((0, 0)));
    assert_eq!(s.find("apple", (0, 0), false), Some((0, 2)));
    assert_eq!(s.find("apple", (0, 2), false), Some((2, 2)));
    assert_eq!(s.find("APPLE", (9, 9), false), Some((0, 0)));
    // The only match is where the search started.
    assert_eq!(s.find("pie", (0, 2), true), Some((0, 2)));
    // Formula text and formatted numbers.
    assert_eq!(s.find("sum(", (0, 0), true), Some((1, 1)));
    assert_eq!(s.find("$1,234", (0, 0), true), Some((2, 0)));
    assert_eq!(s.find("zebra", (0, 0), true), None);
    assert_eq!(s.find("", (0, 0), true), None);
}

// ----- files ---------------------------------------------------------------

#[test]
fn native_format_round_trip() {
    let mut s = sheet(&[
        ("A1", "Title with \\ backslash"),
        ("A2", "1234.5"),
        ("A3", "=SUM(A2:A2)*2"),
        ("A4", "6/14/89"),
        ("A5", "12.5%"),
        ("B1", "\"  padded  "),
        ("B2", "0.1"),
        ("B3", "=IF(A2>0,\"yes\",\"no\")"),
        ("B4", "1E-20"),
        ("B5", "123456789012345678"),
        ("IV4096", "corner"),
    ]);
    s.set_input(0, 2, "\"two\nlines").unwrap();
    s.set_name("Total Income", rg("A2:A3"));
    s.set_name("x", rg("B2"));
    s.set_input(5, 0, "=Total Income+x").unwrap();
    s.set_format(rg("A2"), Format::Currency(2));
    s.set_format(rg("C5:C6"), Format::Exponential(3));
    s.set_format(rg("D1"), Format::TrueFalse);
    s.set_format(rg("D2"), Format::Comma(0));
    s.set_format(rg("D3"), Format::Fixed(7));
    s.set_format(rg("D4"), Format::DateTime(DateFmt::HM24));
    s.set_align(rg("A1:B1"), Align::Center);
    s.set_align(rg("A2"), Align::Left);
    s.set_align(rg("A3"), Align::Right);
    s.set_style(rg("A1"), Style { bold: true, underline: true, italic: false });
    s.set_style(rg("B2"), Style { bold: false, underline: false, italic: true });
    s.set_locked(rg("A2:B2"), false);
    s.set_col_width(0, 25);
    s.set_col_width(3, 0);
    s.set_col_width(255, 79);
    s.manual_calc = true;
    s.show_formulas = true;
    s.protect = true;
    s.extras = vec!["chart 1 bar A1:B5".to_string(), "freeze 2 1".to_string(), " odd \\ line ".to_string(), String::new()];
    s.recalc();

    let saved = s.save_text();
    assert!(saved.starts_with("WORKSHOP-SHEET 1\n"));
    let t = Sheet::load_text(&saved).expect("load");
    assert_eq!(t.save_text(), saved);
    assert_eq!(t.manual_calc, true);
    assert_eq!(t.show_formulas, true);
    assert_eq!(t.protect, true);
    assert_eq!(t.extras, s.extras);
    assert_eq!(t.names(), s.names());
    assert_eq!(t.used_range(), s.used_range());
    for c in 0..MAX_COLS {
        assert_eq!(t.col_width(c), s.col_width(c));
    }
    for r in [0usize, 1, 2, 3, 4, 5, 4095] {
        for c in [0usize, 1, 2, 3, 255] {
            assert_eq!(t.input_text(r, c), s.input_text(r, c), "input {} {}", r, c);
            assert_eq!(t.value(r, c), s.value(r, c), "value {} {}", r, c);
            assert_eq!(t.format(r, c), s.format(r, c), "format {} {}", r, c);
            assert_eq!(t.align(r, c), s.align(r, c));
            assert_eq!(t.style(r, c), s.style(r, c));
            assert_eq!(t.locked(r, c), s.locked(r, c));
            assert_eq!(t.is_formula(r, c), s.is_formula(r, c));
        }
    }
    assert_eq!(t.value(0, 2), Value::Text("two\nlines".into()));
    // A name for several cells stands for its first cell outside a function.
    assert_eq!(t.value(5, 0), Value::Number(1234.5 + 0.1));
    assert_eq!(t.value(4, 1), Value::Number(123456789012345678.0));

    // Windows line ends, unknown lines and damaged lines are tolerated.
    let dos = saved.replace('\n', "\r\n") + "Z future feature\r\nC nonsense\r\nC A1\r\nW ZZZ 5\r\nN bad name\r\n\r\n";
    let u = Sheet::load_text(&dos).expect("load dos");
    assert_eq!(u.save_text(), saved);
    assert!(Sheet::load_text("").is_err());
    assert!(Sheet::load_text("something else\nC A1 G G --- L n 1\n").is_err());
    let empty = Sheet::load_text("WORKSHOP-SHEET 1\n").expect("empty");
    assert_eq!(empty.used_range(), None);
    assert_eq!(Sheet::new().save_text(), "WORKSHOP-SHEET 1\nO manual=0 formulas=0 protect=0 width=10\n");
}

#[test]
fn csv_round_trip() {
    let mut s = sheet(&[("A1", "Name"), ("B1", "Amount, net"), ("A2", "say \"hi\""), ("B2", "1234.5"), ("A3", "=B2*2"), ("C3", " padded")]);
    s.set_format(rg("B2"), Format::Currency(2));
    let csv = s.to_csv();
    assert_eq!(csv, "Name,\"Amount, net\",\n\"say \"\"hi\"\"\",\"$1,234.50\",\n2469,,\" padded\"\n");
    let t = Sheet::from_csv(&csv);
    assert_eq!(t.value(0, 1), Value::Text("Amount, net".into()));
    assert_eq!(t.value(1, 0), Value::Text("say \"hi\"".into()));
    assert_eq!(t.value(1, 1), Value::Number(1234.5));
    assert_eq!(t.format(1, 1), Format::Currency(2));
    assert_eq!(t.value(2, 0), Value::Number(2469.0));
    assert_eq!(t.value(2, 2), Value::Text(" padded".into()));
    let t = Sheet::from_csv("a,b\r\n1,=A2+1,\"multi\nline\"\r\n=1+,x");
    assert_eq!(t.value(1, 1), Value::Number(2.0));
    assert_eq!(t.value(1, 2), Value::Text("multi\nline".into()));
    assert_eq!(t.value(2, 0), Value::Text("=1+".into()));
    assert_eq!(t.value(2, 1), Value::Text("x".into()));
    assert_eq!(Sheet::new().to_csv(), "");
    assert_eq!(Sheet::from_csv("").used_range(), None);
    // More columns and rows than the sheet has are dropped, not a panic.
    let wide = vec!["1"; 300].join(",");
    let t = Sheet::from_csv(&wide);
    assert_eq!(t.used_range(), Some(Range { r1: 0, c1: 0, r2: 0, c2: 255 }));
    let tall = "1\n".repeat(5000);
    let t = Sheet::from_csv(&tall);
    assert_eq!(t.used_range(), Some(Range { r1: 0, c1: 0, r2: 4095, c2: 0 }));
}

#[test]
fn clearing_and_used_range() {
    let mut s = sheet(&[("B2", "1"), ("D5", "x"), ("C3", "=B2")]);
    assert_eq!(s.used_range(), Some(rg("B2:D5")));
    s.set_format(rg("B2"), Format::Fixed(2));
    s.clear(rg("B2:C3"));
    assert_eq!(s.used_range(), Some(rg("D5")));
    assert_eq!(s.format(1, 1), Format::Fixed(2));
    assert!(s.is_empty(1, 1));
    s.clear(rg("A1:IV4096"));
    assert_eq!(s.used_range(), None);
    assert_eq!(Sheet::new().used_range(), None);
    s.clear(Range { r1: 9000, c1: 9000, r2: 9999, c2: 9999 });
    s.set_format(Range { r1: 4000, c1: 250, r2: 9999, c2: 9999 }, Format::Fixed(1));
    assert_eq!(s.format(4095, 255), Format::Fixed(1));
}

// ----- Lotus import --------------------------------------------------------

fn record(kind: u16, payload: &[u8]) -> Vec<u8> {
    let mut out = kind.to_le_bytes().to_vec();
    out.extend((payload.len() as u16).to_le_bytes());
    out.extend(payload);
    out
}

fn cell_payload(fmt: u8, col: u16, row: u16, rest: &[u8]) -> Vec<u8> {
    let mut out = vec![fmt];
    out.extend(col.to_le_bytes());
    out.extend(row.to_le_bytes());
    out.extend(rest);
    out
}

fn formula_payload(fmt: u8, col: u16, row: u16, cached: f64, code: &[u8]) -> Vec<u8> {
    let mut rest = cached.to_le_bytes().to_vec();
    rest.extend((code.len() as u16).to_le_bytes());
    rest.extend(code);
    cell_payload(fmt, col, row, &rest)
}

#[test]
fn wks_synthetic_file() {
    let mut f = record(0x00, &[0x04, 0x04]);
    let mut window = vec![0u8; 31];
    window[6] = 12;
    f.extend(record(0x07, &window));
    f.extend(record(0x08, &[1, 0, 20]));
    let mut name = b"rate\0garbage....".to_vec();
    name.extend([2u8, 0, 0, 0, 2, 0, 0, 0]);
    f.extend(record(0x0b, &name));
    f.extend(record(0x0d, &cell_payload(0xa2, 0, 0, &(-7i16).to_le_bytes())));
    f.extend(record(0x0e, &cell_payload(0x32, 2, 0, &0.25f64.to_le_bytes())));
    f.extend(record(0x0f, &cell_payload(0xf1, 0, 1, b"^Centred \x82\0")));
    f.extend(record(0x0f, &cell_payload(0xf1, 1, 1, b"\"Right\0")));
    f.extend(record(0x0f, &cell_payload(0x71, 2, 1, b"\\-\0")));
    f.extend(record(0x0c, &cell_payload(0x02, 3, 1, &[])));
    f.extend(record(0x5400, &[1, 2, 3]));
    // =A1*$C$1+SUM(A1:C1)-(2^-3) at D1, with every reference form.
    let code: Vec<u8> = [
        &[0x01, 0xfd, 0xbf, 0x00, 0x80][..], // A1, relative
        &[0x01, 0x02, 0x00, 0x00, 0x00],     // $C$1
        &[0x0b],
        &[0x02, 0xfd, 0xbf, 0x00, 0x80, 0xff, 0xbf, 0x00, 0x80], // A1:C1
        &[0x50, 0x01],
        &[0x09],
        &[0x05, 0x02, 0x00],
        &[0x05, 0x03, 0x00, 0x08],
        &[0x0d, 0x04],
        &[0x0a, 0x03],
    ]
    .concat();
    f.extend(record(0x10, &formula_payload(0xf1, 3, 0, -8.625, &code)));
    // A string, a comparison and logic: IF("a"="a"#AND#~0,1,ERR)
    let code2: Vec<u8> = [
        &[0x06, b'a', 0, 0x06, b'a', 0, 0x0e][..],
        &[0x05, 0, 0, 0x16, 0x14],
        &[0x05, 1, 0, 0x20, 0x3b, 0x03],
    ]
    .concat();
    f.extend(record(0x10, &formula_payload(0xf1, 4, 0, 1.0, &code2)));
    // Byte-code that cannot be decompiled keeps the stored result.
    f.extend(record(0x10, &formula_payload(0xf1, 5, 0, 42.0, &[0x7f, 0x03])));
    f.extend(record(0x10, &formula_payload(0xf1, 6, 0, 43.0, &[0x09, 0x03])));
    f.extend(record(0x10, &formula_payload(0xf1, 7, 0, f64::NAN, &[0x01])));
    // References that fall off the sheet.
    f.extend(record(0x10, &formula_payload(0xf1, 0, 2, f64::NAN, &[0x01, 0xff, 0xbf, 0x00, 0x80, 0x03])));
    f.extend(record(0x01, &[]));
    f.extend(record(0x0d, &cell_payload(0xf1, 9, 9, &[1, 0]))); // after the end: ignored

    let s = Sheet::load_wks(&f).expect("import");
    assert_eq!(s.default_col_width(), 12);
    assert_eq!(s.col_width(0), 12);
    assert_eq!(s.col_width(1), 20);
    assert_eq!(s.names(), vec![("rate".to_string(), rg("C1"))]);
    assert_eq!(s.value(0, 0), Value::Number(-7.0));
    assert_eq!(s.format(0, 0), Format::Currency(2));
    assert!(s.locked(0, 0));
    assert_eq!(s.format(0, 2), Format::Percent(2));
    assert!(!s.locked(0, 2));
    assert_eq!(s.value(1, 0), Value::Text("Centred é".into()));
    assert_eq!(s.align(1, 0), Align::Center);
    assert_eq!(s.align(1, 1), Align::Right);
    assert_eq!(s.value(1, 2), Value::Text("------------".into()));
    assert_eq!(s.format(1, 3), Format::Fixed(2));
    assert!(!s.locked(1, 3));
    assert!(s.is_empty(1, 3));
    assert_eq!(s.input_text(0, 3), "=A1*$C$1+SUM(A1:C1)-(2^-3)");
    assert_eq!(s.value(0, 3), Value::Number(-7.0 * 0.25 + -6.75 - 0.125));
    assert_eq!(s.input_text(0, 4), "=IF(\"a\"=\"a\"&~0,1,ERR())");
    assert_eq!(s.value(0, 4), Value::Number(1.0));
    assert_eq!(s.value(0, 5), Value::Number(42.0));
    assert!(!s.is_formula(0, 5));
    assert_eq!(s.value(0, 6), Value::Number(43.0));
    assert_eq!(s.value(0, 7), Value::Err);
    assert_eq!(s.input_text(2, 0), "=ERR");
    assert!(s.is_empty(9, 9));
    let listed = wks_formulas(&f);
    assert_eq!(listed.len(), 6);
    assert_eq!(listed[0].text.as_deref(), Some("=A1*$C$1+SUM(A1:C1)-(2^-3)"));
    assert_eq!(listed[2].text, None);
}

#[test]
fn wks_garbage_is_rejected_or_survived() {
    assert!(Sheet::load_wks(&[]).is_err());
    assert!(Sheet::load_wks(b"hello world").is_err());
    assert!(Sheet::load_wks(&[0, 0]).is_err());
    assert!(Sheet::load_wks(&record(0x06, &[0; 8])).is_err());
    // Truncated in every possible place, and with every byte damaged.
    let mut f = record(0x00, &[0x04, 0x04]);
    f.extend(record(0x0b, &[b'n'; 24]));
    f.extend(record(0x0f, &cell_payload(0xf1, 0, 0, b"'label\0")));
    f.extend(record(0x0e, &cell_payload(0xf4, 1, 0, &1.5f64.to_le_bytes())));
    f.extend(record(0x5402, &[0xc1, 0x0c]));
    f.extend(record(0x10, &formula_payload(0xf1, 2, 0, 3.0, &[0x02, 0, 0x80, 0, 0x80, 1, 0x80, 1, 0x80, 0x50, 1, 0x03])));
    f.extend(record(0x10, &formula_payload(0xf1, 2, 1, 3.0, &[0x06, b'x'])));
    f.extend(record(0x01, &[]));
    assert!(Sheet::load_wks(&f).is_ok());
    for cut in 0..f.len() {
        let _ = Sheet::load_wks(&f[..cut]);
        let _ = wks_formulas(&f[..cut]);
    }
    for i in 0..f.len() {
        for bit in [0x01u8, 0x80, 0xff] {
            let mut g = f.clone();
            g[i] ^= bit;
            let _ = Sheet::load_wks(&g);
            let _ = wks_formulas(&g);
        }
    }
    // Deeply nested byte-code must not blow the stack.
    let mut code = vec![0x05, 1, 0];
    code.extend(std::iter::repeat(0x08).take(60000));
    code.push(0x03);
    let mut f = record(0x00, &[0x04, 0x04]);
    f.extend(record(0x10, &formula_payload(0xf1, 0, 0, 1.0, &code)));
    let s = Sheet::load_wks(&f).expect("deep");
    assert_eq!(s.value(0, 0), Value::Number(1.0));
    // A pseudo-random soup of records.
    let mut seed = 0x1234_5678_9abc_def0u64;
    let mut soup = record(0x00, &[0x04, 0x04]);
    for _ in 0..3000 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let kind = [0x0c, 0x0d, 0x0e, 0x0f, 0x10, 0x0b, 0x07, 0x08, 0x5402][(seed % 9) as usize];
        let len = (seed >> 8) % 40;
        let payload: Vec<u8> = (0..len).map(|i| (seed >> (i % 56)) as u8).collect();
        soup.extend(record(kind, &payload));
    }
    let s = Sheet::load_wks(&soup).expect("soup");
    let _ = s.save_text();
    let _ = s.to_csv();
}

/// Imports a sample file and checks every formula: it must decompile, be
/// accepted again by `set_input`, and recalculate to the result stored in
/// the file. Returns (formula count, mismatch descriptions).
fn check_sample(path: &str) -> Option<(usize, Vec<String>)> {
    let bytes = std::fs::read(path).ok()?;
    let sheet = Sheet::load_wks(&bytes).expect("sample imports");
    let formulas = wks_formulas(&bytes);
    let mut problems = Vec::new();
    // Re-enter every decompiled formula into a second copy of the sheet.
    let mut again = sheet.clone();
    for f in &formulas {
        let at = cell_name(f.row, f.col);
        let text = match &f.text {
            Some(t) => t,
            None => {
                problems.push(format!("{}: could not decompile", at));
                continue;
            }
        };
        if let Err(e) = again.set_input(f.row, f.col, text) {
            problems.push(format!("{}: {} rejected: {}", at, text, e));
            continue;
        }
        if again.input_text(f.row, f.col) != *text {
            problems.push(format!("{}: {} became {}", at, text, again.input_text(f.row, f.col)));
        }
        if !sheet.is_formula(f.row, f.col) || sheet.input_text(f.row, f.col) != *text {
            problems.push(format!("{}: imported as {}", at, sheet.input_text(f.row, f.col)));
        }
    }
    again.recalc();
    for f in &formulas {
        let at = cell_name(f.row, f.col);
        for (which, s) in [("import", &sheet), ("re-entered", &again)] {
            let ok = match s.value(f.row, f.col) {
                Value::Number(v) => {
                    f.cached.is_finite() && (v - f.cached).abs() <= 1e-6 * f.cached.abs().max(1e-300)
                        || v == f.cached
                }
                Value::Err | Value::NA => f.cached.is_nan(),
                _ => false,
            };
            if !ok {
                problems.push(format!(
                    "{} ({}): {} = {:?}, file says {}",
                    at,
                    which,
                    f.text.clone().unwrap_or_default(),
                    s.value(f.row, f.col),
                    f.cached
                ));
            }
        }
    }
    // The import survives a trip through the native format.
    let reloaded = Sheet::load_text(&sheet.save_text()).expect("reload");
    assert_eq!(reloaded.save_text(), sheet.save_text());
    for f in &formulas {
        assert_eq!(reloaded.value(f.row, f.col), sheet.value(f.row, f.col));
    }
    Some((formulas.len(), problems))
}

#[test]
fn wks_sample_budget() {
    let path = "/tmp/mswx/d1/BUDGET.WKS";
    let (count, problems) = match check_sample(path) {
        Some(r) => r,
        None => {
            eprintln!("skipped: {} not found", path);
            return;
        }
    };
    println!("BUDGET.WKS: {} formulas, {} problems", count, problems.len());
    assert!(problems.is_empty(), "{:#?}", problems);
    assert_eq!(count, 33);
    let bytes = std::fs::read(path).unwrap();
    let s = Sheet::load_wks(&bytes).unwrap();
    assert_eq!(s.input_text(4, 1), "=SUM(B13:B14)");
    assert_eq!(s.value(4, 1), Value::Number(3140.43));
    assert_eq!(s.value(0, 0), Value::Text("PERSONAL FINANCES".into()));
    assert_eq!(s.col_width(0), 25);
    assert_eq!(s.col_width(1), 12);
    assert_eq!(s.col_width(2), 10);
    assert_eq!(s.resolve_range("Total Income"), Some(rg("B5")));
    assert_eq!(s.resolve_range("budget expense"), Some(rg("C6")));
    assert_eq!(s.names().len(), 5);
    assert_eq!(s.display(4, 1), "3140.43");
    assert_eq!(s.display(22, 3), "(20.01)");
    assert_eq!(s.display(23, 1), "9.02%");
    assert_eq!(s.display(0, 1), "May 1989");
    assert_eq!(s.align(3, 1), Align::Center);
    assert!(s.style(0, 0).bold);
    assert!(s.locked(4, 1));
    // A range name with a space in it works in a formula.
    let mut s = s;
    s.set_input(60, 0, "=Total Income-Total Expenses").unwrap();
    assert_eq!(s.input_text(60, 0), "=Total Income-Total Expenses");
    assert_eq!(s.value(60, 0), s.value(6, 1));
}

#[test]
fn wks_sample_amortize() {
    let path = "/tmp/mswx/d1/AMORTIZE.WKS";
    let (count, problems) = match check_sample(path) {
        Some(r) => r,
        None => {
            eprintln!("skipped: {} not found", path);
            return;
        }
    };
    println!("AMORTIZE.WKS: {} formulas, {} problems", count, problems.len());
    assert!(problems.is_empty(), "{:#?}", problems);
    assert_eq!(count, 23);
    let bytes = std::fs::read(path).unwrap();
    let mut s = Sheet::load_wks(&bytes).unwrap();
    assert_eq!(s.input_text(8, 4), "=PMT(E3,E4/E6,E10)");
    assert_eq!(s.input_text(15, 4), "=IF(C16>0.1,$E$9-D16,NA())");
    assert_eq!(s.input_text(16, 1), "=DATE(YEAR(B16),MONTH(B16)+1,1)");
    assert_eq!(s.display(8, 4), "$232.68");
    assert_eq!(s.display(6, 4), "5/89");
    assert_eq!(s.display(16, 1), "6/89");
    assert_eq!(s.align(13, 0), Align::Right);
    assert!(!s.locked(2, 4));
    assert_eq!(s.resolve_range("pmt"), Some(rg("E9")));
    // Use the sheet the way its instructions say: fill the second payment
    // row down to row 75 and watch the loan get paid off.
    s.fill_down(rg("A17:G75"));
    assert_eq!(s.value(74, 0), Value::Number(60.0));
    match s.value(74, 5) {
        Value::Number(balance) => assert!(balance.abs() < 1e-6, "final balance {}", balance),
        other => panic!("final balance {:?}", other),
    }
    assert_eq!(s.display(74, 1), "4/94");
    // A different loan recalculates everything.
    s.set_input(2, 4, "20000").unwrap();
    match s.value(8, 4) {
        Value::Number(p) => assert!((p - 465.3650169877529).abs() < 1e-6),
        other => panic!("{:?}", other),
    }
}
