//! Integration tests: run whole source files through every stage that exists
//! so far, using the public library API (`minifn::compile`), the same way
//! `main.rs` does.

use minifn::{
    common::error::{LexError, MiniFnError, ParseError},
    compile,
    compiler::parser::{BinOp, Expr, Function, Item, Scalar},
};

const FACT: &str = include_str!("fixtures/fact.mfn");
const MISSING_EQUALS: &str = include_str!("fixtures/missing_equals.mfn");
const BAD_CHAR: &str = include_str!("fixtures/bad_char.mfn");

fn functions<'a>(items: &'a [Item<'a>]) -> Vec<&'a Function<'a>> {
    items
        .iter()
        .map(|item| match item {
            Item::Function(f) => f,
        })
        .collect()
}

#[test]
fn full_program_parses_into_functions() {
    let items = compile(FACT).expect("fact.mfn should compile");
    let fns = functions(&items);

    let summary: Vec<(&str, Vec<&str>)> = fns
        .iter()
        .map(|f| (f.name.symbol, f.params.iter().map(|p| p.symbol).collect()))
        .collect();

    assert_eq!(
        summary,
        vec![
            ("fact", vec!["n"]),
            ("add", vec!["a", "b"]),
            ("main", vec![]),
        ]
    );
}

// Builders so expected trees stay readable.

fn int(n: i64) -> Expr<'static> {
    Expr::Atom(Scalar::Int(n))
}

fn var(name: &str) -> Expr<'_> {
    Expr::Var(name)
}

fn binary<'a>(op: BinOp, left: Expr<'a>, right: Expr<'a>) -> Expr<'a> {
    Expr::Binary {
        op,
        left: Box::new(left),
        right: Box::new(right),
    }
}

fn call<'a>(func: &'a str, args: Vec<Expr<'a>>) -> Expr<'a> {
    Expr::Call { func, args }
}

#[test]
fn bodies_stop_at_the_next_function() {
    let items = compile(FACT).unwrap();
    let fns = functions(&items);

    // fn add a b = a + b
    // Exactly `a + b`: it must not swallow the `fn main ...` after it.
    assert_eq!(fns[1].body, binary(BinOp::Add, var("a"), var("b")));

    // fn main =
    //     let x = fact 5 in
    //     print (add x 1) // 121
    // The trailing comment is not part of the body.
    assert_eq!(
        fns[2].body,
        Expr::Let {
            bindings: vec![("x", call("fact", vec![int(5)]))],
            body: Box::new(call("print", vec![call("add", vec![var("x"), int(1)])])),
        }
    );
}

#[test]
fn positions_survive_the_whole_pipeline() {
    let items = compile(FACT).unwrap();
    let fns = functions(&items);
    let main_name = fns[2].name;
    assert_eq!((main_name.line, main_name.col), (7, 4));
}

#[test]
fn parse_error_points_at_the_problem() {
    match compile(MISSING_EQUALS) {
        Err(MiniFnError::Parse(error)) => assert_eq!(
            error,
            ParseError::UnexpectedToken {
                expected: "`=`".into(),
                found: "+".into(),
                line: 4,
                col: 7,
            }
        ),
        other => panic!("expected a parse error, got {:?}", other),
    }
}

#[test]
fn lex_error_points_at_the_problem() {
    match compile(BAD_CHAR) {
        Err(MiniFnError::Lex(error)) => assert_eq!(
            error,
            LexError::UnexpectedChar {
                ch: '@',
                line: 2,
                col: 7,
            }
        ),
        other => panic!("expected a lex error, got {:?}", other),
    }
}

#[test]
fn error_messages_read_well() {
    let error = compile(MISSING_EQUALS).unwrap_err();
    assert_eq!(error.to_string(), "4:7: expected `=`, found `+`");

    let error = compile(BAD_CHAR).unwrap_err();
    assert_eq!(error.to_string(), "2:7: unexpected character `@`");
}
