use std::fmt;

use crate::{
    common::error::{ParseError, ScalarErrorKind},
    compiler::token::{Token, TokenStream, TokenType},
};

// ---------------------------------------------------------------------------
// The tree
// ---------------------------------------------------------------------------

/// Something that can appear at the top level of a file.
/// Only functions for now; later this could grow `Const`, `Import`, ...
#[derive(Debug, PartialEq)]
pub enum Item<'a> {
    Function(Function<'a>),
}

/// `fn name param1 param2 ... = body`
///
/// `name` and `params` are kept as full tokens (not just `&str`) so later
/// stages can still report a line/column for them.
#[derive(Debug, PartialEq)]
pub struct Function<'a> {
    pub name: Token<'a>,
    pub params: Vec<Token<'a>>,
    /// The function body: ONE expression. `let`/`if` nest inside it, so a
    /// body never needs to be a list.
    pub body: Expr<'a>,
}

/// Operators that take two operands: `left op right`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BinOp {
    Add, // +
    Sub, // -
    Mul, // *
    Div, // /
    Rem, // %
    Eq,  // ==
    Ne,  // !=
    Lt,  // <
    Gt,  // >
    Le,  // <=
    Ge,  // >=
    And, // &&
    Or,  // ||
}

impl BinOp {
    /// Every binary operator, for tests and anything that needs to loop over
    /// them all.
    pub const ALL: [BinOp; 13] = [
        BinOp::Add,
        BinOp::Sub,
        BinOp::Mul,
        BinOp::Div,
        BinOp::Rem,
        BinOp::Eq,
        BinOp::Ne,
        BinOp::Lt,
        BinOp::Gt,
        BinOp::Le,
        BinOp::Ge,
        BinOp::And,
        BinOp::Or,
    ];

    /// Source text -> operator: `"+"` -> `Some(BinOp::Add)`.
    /// `None` if the text isn't a binary operator (e.g. `"!"` or `"x"`).
    pub fn from_symbol(symbol: &str) -> Option<BinOp> {
        match symbol {
            "+" => Some(BinOp::Add),
            "-" => Some(BinOp::Sub),
            "*" => Some(BinOp::Mul),
            "/" => Some(BinOp::Div),
            "%" => Some(BinOp::Rem),
            "==" => Some(BinOp::Eq),
            "!=" => Some(BinOp::Ne),
            "<" => Some(BinOp::Lt),
            ">" => Some(BinOp::Gt),
            "<=" => Some(BinOp::Le),
            ">=" => Some(BinOp::Ge),
            "&&" => Some(BinOp::And),
            "||" => Some(BinOp::Or),
            _ => None,
        }
    }

    /// Operator -> source text: `BinOp::Add` -> `"+"`. Handy for printing
    /// trees and error messages.
    pub fn symbol(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Rem => "%",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Gt => ">",
            BinOp::Le => "<=",
            BinOp::Ge => ">=",
            BinOp::And => "&&",
            BinOp::Or => "||",
        }
    }

    /// How tightly the operator binds: higher = tighter. `*` (6) beats
    /// `+` (5), so `1 + 2 * 3` groups as `1 + (2 * 3)`.
    ///
    /// Matches the grammar's layers: or(1) < and(2) < equal(3) < compare(4)
    /// < add(5) < mul(6). Useful if you parse operators with one
    /// "precedence climbing" loop instead of one function per layer.
    pub fn precedence(self) -> u8 {
        match self {
            BinOp::Or => 1,
            BinOp::And => 2,
            BinOp::Eq | BinOp::Ne => 3,
            BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge => 4,
            BinOp::Add | BinOp::Sub => 5,
            BinOp::Mul | BinOp::Div | BinOp::Rem => 6,
        }
    }
}

/// `BinOp::try_from("+")` -> `Ok(BinOp::Add)`; `BinOp::try_from("!")` ->
/// `Err("!")` (the text it couldn't convert, handy for error messages).
impl<'a> TryFrom<&'a str> for BinOp {
    type Error = &'a str;

    fn try_from(symbol: &'a str) -> Result<Self, Self::Error> {
        BinOp::from_symbol(symbol).ok_or(symbol)
    }
}

impl fmt::Display for BinOp {
    /// `format!("{}", BinOp::Add)` prints `+`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.symbol())
    }
}

/// Operators that take one operand: `op operand`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UnOp {
    Neg, // -x
    Not, // !x
}

impl UnOp {
    pub const ALL: [UnOp; 2] = [UnOp::Neg, UnOp::Not];

    /// `"-"` -> `Some(UnOp::Neg)`, `"!"` -> `Some(UnOp::Not)`.
    ///
    /// Note `-` is BOTH `UnOp::Neg` and `BinOp::Sub`. The parser tells them
    /// apart by position: a `-` where an operand should start (`-x`, `3 * -x`)
    /// is unary; a `-` after an operand (`a - b`) is binary.
    pub fn from_symbol(symbol: &str) -> Option<UnOp> {
        match symbol {
            "-" => Some(UnOp::Neg),
            "!" => Some(UnOp::Not),
            _ => None,
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            UnOp::Neg => "-",
            UnOp::Not => "!",
        }
    }
}

/// `UnOp::try_from("-")` -> `Ok(UnOp::Neg)`; anything but `-`/`!` -> `Err(text)`.
impl<'a> TryFrom<&'a str> for UnOp {
    type Error = &'a str;

    fn try_from(symbol: &'a str) -> Result<Self, Self::Error> {
        UnOp::from_symbol(symbol).ok_or(symbol)
    }
}

impl fmt::Display for UnOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.symbol())
    }
}

/// The expression tree. Every value is an `i64` for now.
/// Parameter limit (e.g. 16) belongs in a check pass after parsing.
#[derive(Debug, PartialEq)]
pub enum Scalar {
    Int(i64),
    Float(f32),
}
/// The expression tree. Every value is an `i64` for now.
/// Parameter limit (e.g. 16) belongs in a check pass after parsing.
#[derive(Debug, PartialEq)]
pub enum Expr<'a> {
    /// `42`
    Atom(Scalar),
    /// `n`
    Var(&'a str),
    /// `-x`, `!x`
    Unary { op: UnOp, operand: Box<Expr<'a>> },
    /// `a + b`, `n <= 1`, ...
    Binary {
        op: BinOp,
        left: Box<Expr<'a>>,
        right: Box<Expr<'a>>,
    },
    /// `fact (n - 1)`, `add x 1`
    Call { func: &'a str, args: Vec<Expr<'a>> },
    /// `let x = 5, y = x + 2 in body`
    ///
    /// Bindings are SEQUENTIAL: each one can use the names bound before it
    /// (`y` sees `x`), and `body` sees all of them.
    Let {
        /// `(name, value)` pairs, in source order. A `Vec` already stores its
        /// items on the heap, so no `Box` is needed here.
        bindings: Vec<(&'a str, Expr<'a>)>,
        body: Box<Expr<'a>>,
    },
    /// `if cond then then_branch else else_branch`
    If {
        cond: Box<Expr<'a>>,
        then_branch: Box<Expr<'a>>,
        else_branch: Box<Expr<'a>>,
    },
    /// TEMPORARY: raw tokens that `parse_expr` doesn't understand yet.
    /// Delete this variant once `parse_expr` is real; the compiler will then
    /// point at every place that still uses it.
    Unparsed(Vec<Token<'a>>),
}

// ---------------------------------------------------------------------------
// Parsing
// ---------------------------------------------------------------------------

/// program := item*
///
/// The only top-level loop. Each pass peeks to decide which kind of item
/// starts here, then hands off to that item's parse function, which consumes
/// exactly that item's tokens.
pub fn parse_program<'a>(stream: &mut TokenStream<'a>) -> Result<Vec<Item<'a>>, ParseError> {
    let mut items = Vec::new();
    while let Some(token) = stream.peek() {
        let item = if is_keyword(&token, "fn") {
            Item::Function(parse_function(stream)?)
        } else {
            return Err(unexpected(Some(token), "`fn`"));
        };
        items.push(item);
    }
    Ok(items)
}

/// function := "fn" IDENT IDENT* "=" expr
///
/// Straight-line code: each step pulls the token(s) it needs. The position in
/// the code *is* the state, so no flags are needed.
fn parse_function<'a>(stream: &mut TokenStream<'a>) -> Result<Function<'a>, ParseError> {
    expect_keyword(stream, "fn")?; // required
    let name = expect(stream, TokenType::Ident)?; // required
    let mut params = Vec::new(); // optional, repeated -> next_if
    // fn add a b = a + b
    while let Some(param) = stream.next_if(|t| t.token_type == TokenType::Ident) {
        params.push(param);
    }

    expect(stream, TokenType::Assign)?; // required
    trace(stream, "function body");

    let body = parse_expr(stream)?;

    Ok(Function { name, params, body })
}

/// expr := "let" binding ("," binding)* "in" expr
///       | "if" expr "then" expr "else" expr
///       | or
/// binding := IDENT "=" expr
///
/// Returns ONE `Expr`: the root of that expression's subtree.
///
/// TODO(you): replace the placeholder with the real thing, roughly:
///
/// ```text
/// match stream.peek() {
///     Some(t) if is_keyword(&t, "let") => parse_let(stream),
///     Some(t) if is_keyword(&t, "if")  => parse_if(stream),
///     _ => parse_or(stream),   // -> parse_and -> ... -> parse_app -> parse_atom
/// }
/// ```
///
/// Then delete `parse_body_placeholder` and `Expr::Unparsed`.
pub fn parse_expr<'a>(stream: &mut TokenStream<'a>) -> Result<Expr<'a>, ParseError> {
    trace(stream, "parse_expr");
    let expr = match stream.peek() {
        // A body can't start with `fn` (that's the next function) or be
        // missing entirely (end of file).
        Some(token) if is_keyword(&token, "fn") => {
            return Err(unexpected(Some(token), "a function body"));
        }
        Some(token) if token.token_type == TokenType::Keyword && token.symbol == "let" => {
            // let x = 5, y = x + 2 in body
            stream.advance(); // `let`
            let mut bindings = Vec::new();
            loop {
                let let_binding = expect(stream, TokenType::Ident)?; // x
                expect(stream, TokenType::Assign)?; // =
                let expression = parse_expr(stream)?; // stops at `,` or `in`
                bindings.push((let_binding.symbol, expression));
                // A comma means another binding follows; anything else ends the list.
                if stream
                    .next_if(|t| t.token_type == TokenType::Comma)
                    .is_none()
                {
                    break;
                }
            }
            expect_keyword(stream, "in")?;
            let body_expr = parse_expr(stream)?;
            let body = Box::new(body_expr);
            Expr::Let { bindings, body }
        }
        Some(token) if token.token_type == TokenType::Keyword && token.symbol == "if" => {
            stream.advance(); // `if`
            let cond = parse_expr(stream)?;
            //if n <= 1 then 1 else n * fact (n - 1)
            expect_keyword(stream, "then")?;
            let then = parse_expr(stream)?;
            expect_keyword(stream, "else")?;
            let else_con = parse_expr(stream)?;
            Expr::If {
                cond: Box::new(cond),
                then_branch: Box::new(then),
                else_branch: Box::new(else_con),
            }
        }
        Some(token) if token.token_type == TokenType::Operator => {
            let operand = parse_unary_operator(stream)?;
            let value = Box::new(parse_var(stream)?);
            Expr::Unary {
                op: operand,
                operand: value,
            }
        }
        Some(token) if token.token_type == TokenType::LParen => {
            stream.advance(); // `(`
            let expr = parse_expr(stream)?;
            // A missing `)` is an error, whether the file ran out (`(a + 1`)
            // or something else is there instead (`(a + 1 fn`).
            expect(stream, TokenType::RParen)?;
            trace(stream, "after `)`");
            let possible_expr = match stream.peek() {
                Some(token) if token.token_type == TokenType::Operator => {
                    let operand = parse_binary_operand(stream)?;
                    let expression = parse_expr(stream)?;
                    Some((operand, expression))
                }
                _ => None,
            };
            if let Some((op, right_expr)) = possible_expr {
                Expr::Binary {
                    op,
                    left: Box::new(expr),
                    right: Box::new(right_expr),
                }
            } else {
                expr
            }
        }
        Some(_)
            if stream
                .peek_nth(1)
                .map(|s| s.token_type == TokenType::Operator)
                .unwrap_or_default() =>
        {
            println!("before left");
            let left = Box::new(parse_var(stream)?);
            println!("binary operand");
            let operand = parse_binary_operand(stream)?;
            println!("before right");
            let right = Box::new(parse_var(stream)?);
            Expr::Binary {
                op: operand,
                left,
                right,
            }
        }
        Some(token) if is_scalar(&token) => parse_atom(stream)?,
        Some(token) if token.token_type == TokenType::Ident => {
            if stream
                .peek_nth(1)
                .map(|s| is_argument(&s))
                .unwrap_or_default()
            {
                stream.advance(); // the function name
                let call = call_helper(token, stream)?;
                // Same "is there an operator after me?" check as the LParen
                // arm: `fact 5 + 1` is (fact 5) + 1.
                match stream.peek() {
                    Some(t) if t.token_type == TokenType::Operator => {
                        let op = parse_binary_operand(stream)?;
                        let right = parse_expr(stream)?;
                        Expr::Binary {
                            op,
                            left: Box::new(call),
                            right: Box::new(right),
                        }
                    }
                    _ => call,
                }
            } else {
                parse_var(stream)?
            }
        }
        Some(token) if token.token_type == TokenType::Ident => parse_var(stream)?,
        None => return Err(unexpected(None, "a function body")),
        // Anything else can't start an expression: `)`, `=`, `,`, or a
        // keyword this function doesn't handle yet (`if`, `then`, `in`, ...).
        other => return Err(unexpected(other, "an expression")),
    };
    Ok(expr)
}
pub fn parse_atom<'a>(stream: &mut TokenStream<'a>) -> Result<Expr<'a>, ParseError> {
    if let Some(token) = stream.next_if(|s| is_scalar(s)) {
        parse_scalar(token)
    } else {
        Err(unexpected(stream.peek(), "a number"))
    }
}

fn parse_binary_operand<'a>(stream: &mut TokenStream<'a>) -> Result<BinOp, ParseError> {
    // Every BinOp: + - * / % == != < > <= >= && ||
    let token = stream.next();
    match token.map(|s| BinOp::try_from(s.symbol)) {
        Some(Ok(op)) => Ok(op),
        _ => Err(unexpected(token, "a binary operator")),
    }
}

fn parse_unary_operator<'a>(stream: &mut TokenStream<'a>) -> Result<UnOp, ParseError> {
    let token = stream.next();
    match token.map(|s| UnOp::try_from(s.symbol)) {
        Some(Ok(op)) => Ok(op),
        _ => Err(unexpected(token, "`-` or `!`")),
    }
}

fn parse_var<'a>(stream: &mut TokenStream<'a>) -> Result<Expr<'a>, ParseError> {
    match stream.next() {
        Some(atom) if is_scalar(&atom) => {
            println!("parse var int");
            parse_scalar(atom)
        }
        Some(atom) if atom.token_type == TokenType::LParen => {
            println!("left");
            let has_expression = stream
                .peek_nth(1)
                .map(|s| s.token_type == TokenType::Operator)
                .unwrap_or_default();
            let is_argument = stream.peek().map(|s| is_argument(&s)).unwrap_or_default();
            let expr = if is_argument && has_expression {
                parse_expr(stream)?
            } else if is_argument {
                println!(" will the helper run for{:?}", stream.peek());
                call_helper(atom, stream)?
            } else {
                println!("parse expression");
                parse_expr(stream)?
            };
            expect(stream, TokenType::RParen)?;
            Ok(expr)
        }
        Some(atom) if atom.token_type == TokenType::RParen => {
            println!("parse var rparen");
            Err(unexpected(Some(atom), "an operand"))
        }
        Some(atom)
            if atom.token_type == TokenType::Ident
                && stream.peek().map(|s| is_argument(&s)).unwrap_or_default() =>
        {
            println!("parse var call");
            let expr = call_helper(atom, stream)?;
            Ok(expr)
        }
        Some(atom) => {
            println!("parse var single token");
            Ok(Expr::Var(atom.symbol))
        }
        None => Err(unexpected(None, "an operand")),
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn call_helper<'a>(token: Token<'a>, stream: &mut TokenStream<'a>) -> Result<Expr<'a>, ParseError> {
    println!("token call {:?}", &token);
    trace(stream, "call here");
    let mut args = Vec::default();
    while let Some(argument) = stream.peek() {
        println!("peek next {:?}", &argument);
        if argument.token_type == TokenType::LParen {
            println!("l paren");
            stream.advance(); // `(`
            println!("l paren argument {:?}", stream.peek());
            args.push(parse_expr(stream)?);
            expect(stream, TokenType::RParen)?;
        } else if is_argument(&argument) {
            println!("is argument");
            let token = argument; // already peeked, so just step past it
            stream.advance();
            println!("check here");
            if token.token_type == TokenType::Ident {
                args.push(Expr::Var(token.symbol))
            } else if is_scalar(&token) {
                args.push(parse_scalar(token)?)
            }
        } else {
            break;
        }
    }
    let expr = Expr::Call {
        func: token.symbol,
        args,
    };
    println!("exprt {:?}", expr);
    Ok(expr)
}
/// Consume one token, which must be of type `kind`.
fn expect<'a>(stream: &mut TokenStream<'a>, kind: TokenType) -> Result<Token<'a>, ParseError> {
    match stream.next() {
        Some(token) if token.token_type == kind => Ok(token),
        other => Err(unexpected(other, kind.describe())),
    }
}

/// Consume one token, which must be the keyword `word`.
fn expect_keyword<'a>(stream: &mut TokenStream<'a>, word: &str) -> Result<Token<'a>, ParseError> {
    match stream.next() {
        Some(token) if is_keyword(&token, word) => Ok(token),
        other => Err(unexpected(other, &format!("`{}`", word))),
    }
}

/// Flip to `true` to see every `trace(...)` call while the parser runs.
/// Run with `cargo test -- --nocapture` so test output isn't hidden.
const TRACE: bool = true;

/// Debug print: a label, plus the next few tokens with their positions, so
/// you can see where the cursor is. Example output:
///
/// ```text
/// [parse_expr] next: `(`@1:12  `a`@1:13  `+`@1:15
/// ```
///
/// Sprinkle `trace(stream, "some label");` anywhere; it does nothing while
/// `TRACE` is `false`.
fn trace(stream: &TokenStream, label: &str) {
    if !TRACE {
        return;
    }
    let upcoming: Vec<String> = (0..3)
        .filter_map(|n| stream.peek_nth(n))
        .map(|t| format!("`{}`@{}:{}", t.symbol, t.line, t.col))
        .collect();
    if upcoming.is_empty() {
        println!("[{}] next: <end of file>", label);
    } else {
        println!("[{}] next: {}", label, upcoming.join("  "));
    }
}

fn is_keyword(token: &Token, word: &str) -> bool {
    token.token_type == TokenType::Keyword && token.symbol == word
}

fn is_argument(token: &Token) -> bool {
    token.token_type == TokenType::Ident
        || token.token_type == TokenType::LParen
        || is_scalar(token)
}

/// Build the error for "wanted `expected`, got `found` instead".
/// `found` is `None` when the file ran out.
fn unexpected(found: Option<Token>, expected: &str) -> ParseError {
    match found {
        Some(token) => ParseError::UnexpectedToken {
            expected: expected.to_string(),
            found: token.symbol.to_string(),
            line: token.line,
            col: token.col,
        },
        None => ParseError::UnexpectedEof {
            expected: expected.to_string(),
        },
    }
}

/// Turn an `Int` token into `Expr::Int`, or an error if it doesn't fit in
/// an `i64` (e.g. `99999999999999999999`).
fn parse_scalar<'a>(token: Token<'a>) -> Result<Expr<'a>, ParseError> {
    match token.token_type {
        TokenType::Int => token
            .symbol
            .parse()
            .map(|a| Expr::Atom(Scalar::Int(a)))
            .map_err(|_| ParseError::InvalidScalar {
                text: token.symbol.to_string(),
                line: token.line,
                col: token.col,
                token_type: token.token_type,
                kind: ScalarErrorKind::TooLarge,
            }),

        TokenType::Float => token
            .symbol
            .parse::<f32>()
            .map_err(|_| ParseError::InvalidScalar {
                text: token.symbol.to_string(),
                line: token.line,
                col: token.col,
                token_type: token.token_type,
                kind: ScalarErrorKind::TooLarge,
            })
            .and_then(|s| {
                if s.is_finite() {
                    Ok(s)
                } else {
                    Err(ParseError::InvalidScalar {
                        text: token.symbol.to_string(),
                        line: token.line,
                        col: token.col,
                        token_type: token.token_type,
                        kind: ScalarErrorKind::TooLarge,
                    })
                }
            })
            .map(|a| Expr::Atom(Scalar::Float(a))),
        _ => Err(ParseError::UnsupportedScalar),
    }
}

fn is_scalar<'a>(token: &Token<'a>) -> bool {
    token.token_type == TokenType::Int || token.token_type == TokenType::Float
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::token::tokenize;

    fn parse(src: &str) -> Result<Vec<Item<'_>>, ParseError> {
        parse_program(&mut tokenize(src).expect("lexing failed"))
    }

    /// Parse, expect exactly one function, and return it.
    fn parse_one(src: &str) -> Function<'_> {
        let mut items = parse(src).expect("parsing failed");
        assert_eq!(items.len(), 1, "expected exactly one item");
        match items.remove(0) {
            Item::Function(function) => function,
        }
    }

    /// Parse and return the `ParseError` it must fail with.
    fn parse_error(src: &str) -> ParseError {
        match parse(src) {
            Err(error) => error,
            Ok(items) => panic!("expected a parse error, got {:?}", items),
        }
    }

    fn symbols<'a>(tokens: &[Token<'a>]) -> Vec<&'a str> {
        tokens.iter().map(|t| t.symbol).collect()
    }

    // Small builders so expected trees stay readable in tests:
    // `binary(BinOp::Add, var("a"), var("b"))` instead of the full
    // `Expr::Binary { op: ..., left: Box::new(...), right: Box::new(...) }`.

    fn int(n: i64) -> Expr<'static> {
        Expr::Atom(Scalar::Int(n))
    }

    fn var(name: &str) -> Expr<'_> {
        Expr::Var(name)
    }

    fn call<'a>(func: &'a str, args: Vec<Expr<'a>>) -> Expr<'a> {
        Expr::Call { func, args }
    }

    /// `if_(c, t, e)` is `if c then t else e`.
    fn if_<'a>(cond: Expr<'a>, then_branch: Expr<'a>, else_branch: Expr<'a>) -> Expr<'a> {
        Expr::If {
            cond: Box::new(cond),
            then_branch: Box::new(then_branch),
            else_branch: Box::new(else_branch),
        }
    }

    fn binary<'a>(op: BinOp, left: Expr<'a>, right: Expr<'a>) -> Expr<'a> {
        Expr::Binary {
            op,
            left: Box::new(left),
            right: Box::new(right),
        }
    }

    #[test]
    fn binop_symbol_round_trip() {
        // Every operator converts to text and back to itself, so the two
        // `match`es in `from_symbol` and `symbol` can't drift apart.
        for op in BinOp::ALL {
            assert_eq!(BinOp::from_symbol(op.symbol()), Some(op), "{:?}", op);
        }
    }

    #[test]
    fn unop_symbol_round_trip() {
        for op in UnOp::ALL {
            assert_eq!(UnOp::from_symbol(op.symbol()), Some(op), "{:?}", op);
        }
    }

    #[test]
    fn not_operators() {
        assert_eq!(BinOp::from_symbol("x"), None);
        assert_eq!(BinOp::from_symbol("!"), None); // unary only
        assert_eq!(BinOp::from_symbol("="), None); // that's Assign
        assert_eq!(UnOp::from_symbol("+"), None);
    }

    #[test]
    fn minus_is_both() {
        assert_eq!(BinOp::from_symbol("-"), Some(BinOp::Sub));
        assert_eq!(UnOp::from_symbol("-"), Some(UnOp::Neg));
    }

    #[test]
    fn precedence_order() {
        use BinOp::*;
        assert!(Mul.precedence() > Add.precedence());
        assert!(Add.precedence() > Lt.precedence());
        assert!(Lt.precedence() > Eq.precedence());
        assert!(Eq.precedence() > And.precedence());
        assert!(And.precedence() > Or.precedence());
        assert_eq!(Add.precedence(), Sub.precedence());
    }

    #[test]
    fn display_prints_the_symbol() {
        assert_eq!(BinOp::Le.to_string(), "<=");
        assert_eq!(UnOp::Not.to_string(), "!");
    }

    #[test]
    fn function_with_params() {
        let f = parse_one("fn add a b = a + b");
        assert_eq!(f.name.symbol, "add");
        assert_eq!(symbols(&f.params), vec!["a", "b"]);
        assert_eq!(f.body, binary(BinOp::Add, var("a"), var("b")));
    }

    #[test]
    fn function_without_params() {
        let f = parse_one("fn main = 42");
        assert_eq!(f.name.symbol, "main");
        assert!(f.params.is_empty());
        assert_eq!(f.body, int(42));
    }

    #[test]
    fn parenthesised_right_operand() {
        // fn f a b = 1 + (a + b)
        // The brackets group `a + b` into one operand of the outer `+`.
        let f = parse_one("fn f a b = 1 + (a + b)");
        assert_eq!(
            f.body,
            binary(BinOp::Add, int(1), binary(BinOp::Add, var("a"), var("b")))
        );
    }

    #[test]
    fn parenthesised_left_operand() {
        // (a + b) * 2: the bracket is the first token of the body.
        let f = parse_one("fn f a b = (a + b) * 2");
        assert_eq!(
            f.body,
            binary(BinOp::Mul, binary(BinOp::Add, var("a"), var("b")), int(2))
        );
    }

    #[test]
    fn redundant_parens() {
        // Brackets around a single atom just give back the atom.
        assert_eq!(parse_one("fn f = (42)").body, int(42));
        assert_eq!(parse_one("fn f = ((((42))))").body, int(42));
        assert_eq!(parse_one("fn f x = ((x))").body, var("x"));
    }

    #[test]
    fn nested_parens() {
        // 1 + (a * (b - (c + 2)))
        let f = parse_one("fn f a b c = 1 + (a * (b - (c + 2)))");
        assert_eq!(
            f.body,
            binary(
                BinOp::Add,
                int(1),
                binary(
                    BinOp::Mul,
                    var("a"),
                    binary(BinOp::Sub, var("b"), binary(BinOp::Add, var("c"), int(2)))
                )
            )
        );
    }

    #[test]
    fn parens_on_both_sides() {
        // ((a + b) * (c - d))
        let f = parse_one("fn f a b c d = ((a + b) * (c - d))");
        assert_eq!(
            f.body,
            binary(
                BinOp::Mul,
                binary(BinOp::Add, var("a"), var("b")),
                binary(BinOp::Sub, var("c"), var("d"))
            )
        );
    }

    #[test]
    fn unclosed_paren_is_an_error() {
        // Missing `)`: the input runs out while a group is still open.
        let error = parse_error("fn f a = (a + (1)");
        assert!(
            matches!(error, ParseError::UnexpectedEof { .. }),
            "got {:?}",
            error
        );
    }

    #[test]
    fn close_paren_is_not_an_operand() {
        // `)` where the right operand should be: there is no operand at all.
        assert_eq!(
            parse_error("fn f a = a + )"),
            ParseError::UnexpectedToken {
                expected: "an operand".into(),
                found: ")".into(),
                line: 1,
                col: 14,
            }
        );
    }

    #[test]
    fn stray_close_paren_is_an_error() {
        let error = parse_error("fn f a = a + 1)");
        assert!(
            matches!(error, ParseError::UnexpectedToken { .. }),
            "got {:?}",
            error
        );
    }

    #[test]
    fn several_functions() {
        let items = parse("fn one = 1\nfn two = 2\nfn three = 3").unwrap();
        let names: Vec<_> = items
            .iter()
            .map(|item| match item {
                Item::Function(f) => f.name.symbol,
            })
            .collect();
        assert_eq!(names, vec!["one", "two", "three"]);
    }

    #[test]
    fn empty_program() {
        assert_eq!(parse("").unwrap(), vec![]);
        assert_eq!(parse("// only a comment").unwrap(), vec![]);
    }

    #[test]
    fn name_keeps_its_position() {
        let f = parse_one("\n\nfn  fact n = n");
        assert_eq!((f.name.line, f.name.col), (3, 5));
    }

    #[test]
    fn missing_equals() {
        assert_eq!(
            parse_error("fn f x 1"),
            ParseError::UnexpectedToken {
                expected: "`=`".into(),
                found: "1".into(),
                line: 1,
                col: 8,
            }
        );
    }

    #[test]
    fn missing_name() {
        assert_eq!(
            parse_error("fn = 1"),
            ParseError::UnexpectedToken {
                expected: "a name".into(),
                found: "=".into(),
                line: 1,
                col: 4,
            }
        );
    }

    #[test]
    fn top_level_must_start_with_fn() {
        assert_eq!(
            parse_error("let x = 1"),
            ParseError::UnexpectedToken {
                expected: "`fn`".into(),
                found: "let".into(),
                line: 1,
                col: 1,
            }
        );
    }

    #[test]
    fn file_ends_too_early() {
        assert_eq!(
            parse_error("fn f"),
            ParseError::UnexpectedEof {
                expected: "`=`".into()
            }
        );
    }

    #[test]
    fn empty_body() {
        assert_eq!(
            parse_error("fn f =\nfn g = 1"),
            ParseError::UnexpectedToken {
                expected: "a function body".into(),
                found: "fn".into(),
                line: 2,
                col: 1,
            }
        );
    }

    // -----------------------------------------------------------------------
    // if / then / else
    // -----------------------------------------------------------------------

    #[test]
    fn if_simple() {
        assert_eq!(
            parse_one("fn f = if 1 then 2 else 3").body,
            if_(int(1), int(2), int(3))
        );
    }

    #[test]
    fn if_with_variables() {
        assert_eq!(
            parse_one("fn f c a b = if c then a else b").body,
            if_(var("c"), var("a"), var("b"))
        );
    }

    #[test]
    fn if_with_comparison_condition() {
        assert_eq!(
            parse_one("fn f n = if n <= 1 then 1 else n").body,
            if_(binary(BinOp::Le, var("n"), int(1)), int(1), var("n"))
        );
    }

    #[test]
    fn if_with_binary_branches() {
        assert_eq!(
            parse_one("fn f a b = if a then a + 1 else b - 1").body,
            if_(
                var("a"),
                binary(BinOp::Add, var("a"), int(1)),
                binary(BinOp::Sub, var("b"), int(1))
            )
        );
    }

    #[test]
    fn else_if_chain() {
        // if n <= 0 then 0 else (if n <= 9 then 1 else 2)
        assert_eq!(
            parse_one("fn f n = if n <= 0 then 0 else if n <= 9 then 1 else 2").body,
            if_(
                binary(BinOp::Le, var("n"), int(0)),
                int(0),
                if_(binary(BinOp::Le, var("n"), int(9)), int(1), int(2))
            )
        );
    }

    #[test]
    fn if_nested_in_then_branch() {
        // The inner `if` takes the first `else`; the outer one gets the second.
        assert_eq!(
            parse_one("fn f a b = if a then if b then 1 else 2 else 3").body,
            if_(var("a"), if_(var("b"), int(1), int(2)), int(3))
        );
    }

    #[test]
    fn if_in_parens_as_operand() {
        assert_eq!(
            parse_one("fn f a = 1 + (if a then 2 else 3)").body,
            binary(BinOp::Add, int(1), if_(var("a"), int(2), int(3)))
        );
    }

    #[test]
    fn if_body_stops_at_next_function() {
        let items = parse("fn f a = if a then 1 else 2\nfn g = 3").unwrap();
        assert_eq!(items.len(), 2);
        match &items[0] {
            Item::Function(f) => assert_eq!(f.body, if_(var("a"), int(1), int(2))),
        }
    }

    #[test]
    fn if_missing_then() {
        assert_eq!(
            parse_error("fn f = if 1 2 else 3"),
            ParseError::UnexpectedToken {
                expected: "`then`".into(),
                found: "2".into(),
                line: 1,
                col: 13,
            }
        );
    }

    #[test]
    fn if_with_else_instead_of_then() {
        assert_eq!(
            parse_error("fn f = if 1 else 2 then 3"),
            ParseError::UnexpectedToken {
                expected: "`then`".into(),
                found: "else".into(),
                line: 1,
                col: 13,
            }
        );
    }

    #[test]
    fn if_missing_else() {
        assert_eq!(
            parse_error("fn f = if 1 then 2"),
            ParseError::UnexpectedEof {
                expected: "`else`".into(),
            }
        );
    }

    // -----------------------------------------------------------------------
    // Function calls: `f a b` (juxtaposition)
    // -----------------------------------------------------------------------

    #[test]
    fn call_one_argument() {
        assert_eq!(parse_one("fn f = fact 5").body, call("fact", vec![int(5)]));
    }

    #[test]
    fn call_several_arguments() {
        assert_eq!(
            parse_one("fn f x = add x 1").body,
            call("add", vec![var("x"), int(1)])
        );
    }

    #[test]
    fn call_with_parenthesised_argument() {
        assert_eq!(
            parse_one("fn f n = fact (n - 1)").body,
            call("fact", vec![binary(BinOp::Sub, var("n"), int(1))])
        );
    }

    #[test]
    fn call_nested_in_parens() {
        // print (add 2 1): `add 2 1` is ONE argument to `print`.
        assert_eq!(
            parse_one("fn main = print (add 2 1)").body,
            call("print", vec![call("add", vec![int(2), int(1)])])
        );
    }

    #[test]
    fn call_arguments_are_separate() {
        // f a (g b) c: three arguments, the middle one a call.
        assert_eq!(
            parse_one("fn h a b c = f a (g b) c").body,
            call("f", vec![var("a"), call("g", vec![var("b")]), var("c")])
        );
    }

    #[test]
    fn call_binds_tighter_than_operators() {
        // fact 5 + 1 is (fact 5) + 1, not fact (5 + 1).
        assert_eq!(
            parse_one("fn f = fact 5 + 1").body,
            binary(BinOp::Add, call("fact", vec![int(5)]), int(1))
        );
    }

    #[test]
    fn call_as_right_operand() {
        assert_eq!(
            parse_one("fn f n = n * fact (n - 1)").body,
            binary(
                BinOp::Mul,
                var("n"),
                call("fact", vec![binary(BinOp::Sub, var("n"), int(1))])
            )
        );
    }

    #[test]
    fn name_alone_is_a_variable_not_a_call() {
        // No arguments: stays a `Var`. (The backend treats an unknown `Var`
        // as a call to a zero-parameter function.)
        assert_eq!(parse_one("fn f = answer").body, var("answer"));
    }

    #[test]
    fn call_arguments_stop_at_next_function() {
        let items = parse("fn a = f 1 2\nfn b = 3").unwrap();
        assert_eq!(items.len(), 2);
        match &items[0] {
            Item::Function(f) => assert_eq!(f.body, call("f", vec![int(1), int(2)])),
        }
    }

    #[test]
    fn call_arguments_stop_at_then() {
        assert_eq!(
            parse_one("fn g = if f 1 then 2 else 3").body,
            if_(call("f", vec![int(1)]), int(2), int(3))
        );
    }

    // -----------------------------------------------------------------------
    // Both together
    // -----------------------------------------------------------------------

    #[test]
    fn factorial() {
        // The `fact` function from tests/fixtures/fact.mfn.
        assert_eq!(
            parse_one("fn fact n =\n    if n <= 1 then 1 else n * fact (n - 1)").body,
            if_(
                binary(BinOp::Le, var("n"), int(1)),
                int(1),
                binary(
                    BinOp::Mul,
                    var("n"),
                    call("fact", vec![binary(BinOp::Sub, var("n"), int(1))])
                )
            )
        );
    }

    // -----------------------------------------------------------------------
    // let
    // -----------------------------------------------------------------------

    fn let_<'a>(bindings: Vec<(&'a str, Expr<'a>)>, body: Expr<'a>) -> Expr<'a> {
        Expr::Let {
            bindings,
            body: Box::new(body),
        }
    }

    #[test]
    fn let_single_binding() {
        assert_eq!(
            parse_one("fn f = let x = 5 in x").body,
            let_(vec![("x", int(5))], var("x"))
        );
    }

    #[test]
    fn let_several_bindings() {
        // Each value stops at the `,`; the last one stops at `in`.
        assert_eq!(
            parse_one("fn f = let x = 5, y = x + 2 in y").body,
            let_(
                vec![("x", int(5)), ("y", binary(BinOp::Add, var("x"), int(2)))],
                var("y")
            )
        );
    }

    #[test]
    fn let_with_call_value_and_call_body() {
        // The `main` from tests/fixtures/fact.mfn.
        assert_eq!(
            parse_one("fn main =\n    let x = fact 5 in\n    print (add x 1)").body,
            let_(
                vec![("x", call("fact", vec![int(5)]))],
                call("print", vec![call("add", vec![var("x"), int(1)])])
            )
        );
    }

    #[test]
    fn let_body_stops_at_next_function() {
        let items = parse("fn f = let x = 1 in x\nfn g = 2").unwrap();
        assert_eq!(items.len(), 2);
    }

    #[test]
    fn let_missing_in() {
        assert_eq!(
            parse_error("fn f = let x = 5 x"),
            ParseError::UnexpectedToken {
                expected: "`in`".into(),
                found: "x".into(),
                line: 1,
                col: 18,
            }
        );
    }

    #[test]
    fn let_missing_name() {
        assert_eq!(
            parse_error("fn f = let = 5 in 1"),
            ParseError::UnexpectedToken {
                expected: "a name".into(),
                found: "=".into(),
                line: 1,
                col: 12,
            }
        );
    }

    // -----------------------------------------------------------------------
    // Numbers
    // -----------------------------------------------------------------------

    #[test]
    fn number_too_big_is_an_error() {
        assert_eq!(
            parse_error("fn f = 99999999999999999999"),
            ParseError::InvalidScalar {
                text: "99999999999999999999".into(),
                line: 1,
                col: 8,
                token_type: TokenType::Int,
                kind: ScalarErrorKind::TooLarge,
            }
        );
    }

    #[test]
    fn float_too_big_is_an_error() {
        // Parses to infinity as an f32, which the parser rejects.
        let digits = format!("{}.0", "9".repeat(40));
        assert_eq!(
            parse_error(&format!("fn f = {}", digits)),
            ParseError::InvalidScalar {
                text: digits.clone(),
                line: 1,
                col: 8,
                token_type: TokenType::Float,
                kind: ScalarErrorKind::TooLarge,
            }
        );
    }

    #[test]
    fn scalar_error_messages() {
        let error = parse_error("fn f = 99999999999999999999");
        assert_eq!(
            error.to_string(),
            "1:8: number `99999999999999999999` is too large for an integer"
        );
        let error = parse_error(&format!("fn f = {}.0", "9".repeat(40)));
        assert!(
            error.to_string().ends_with("is too large for a float"),
            "{}",
            error
        );
    }

    // -----------------------------------------------------------------------
    // Operators: try_from and every operator through the parser
    // -----------------------------------------------------------------------

    #[test]
    fn try_from_converts_symbols() {
        assert_eq!(BinOp::try_from("+"), Ok(BinOp::Add));
        assert_eq!(BinOp::try_from("&&"), Ok(BinOp::And));
        assert_eq!(BinOp::try_from("!"), Err("!"));
        assert_eq!(UnOp::try_from("!"), Ok(UnOp::Not));
        assert_eq!(UnOp::try_from("+"), Err("+"));
    }

    #[test]
    fn try_from_agrees_with_symbol() {
        for op in BinOp::ALL {
            assert_eq!(BinOp::try_from(op.symbol()), Ok(op));
        }
        for op in UnOp::ALL {
            assert_eq!(UnOp::try_from(op.symbol()), Ok(op));
        }
    }

    #[test]
    fn every_binary_operator_parses() {
        // Lexer -> parser for each one: `fn f a b = a <op> b`.
        for op in BinOp::ALL {
            let src = format!("fn f a b = a {} b", op.symbol());
            let items = parse(&src).unwrap_or_else(|e| panic!("{}: {}", src, e));
            match &items[0] {
                Item::Function(f) => {
                    assert_eq!(f.body, binary(op, var("a"), var("b")), "{}", src)
                }
            }
        }
    }

    #[test]
    fn every_unary_operator_parses() {
        for op in UnOp::ALL {
            let src = format!("fn f a = {}a", op.symbol());
            let items = parse(&src).unwrap_or_else(|e| panic!("{}: {}", src, e));
            match &items[0] {
                Item::Function(f) => assert_eq!(
                    f.body,
                    Expr::Unary {
                        op,
                        operand: Box::new(var("a"))
                    },
                    "{}",
                    src
                ),
            }
        }
    }

    #[test]
    fn unknown_operator_position() {
        // `!` is an operator token but not a binary one.
        assert_eq!(
            parse_error("fn f a b = a ! b"),
            ParseError::UnexpectedToken {
                expected: "a binary operator".into(),
                found: "!".into(),
                line: 1,
                col: 14,
            }
        );
    }

    // -----------------------------------------------------------------------
    // Floats
    // -----------------------------------------------------------------------

    fn float(f: f32) -> Expr<'static> {
        Expr::Atom(Scalar::Float(f))
    }

    #[test]
    fn float_body() {
        assert_eq!(parse_one("fn f = 2.75").body, float(2.75));
    }

    #[test]
    fn float_and_int_stay_different() {
        assert_eq!(parse_one("fn f = 3").body, int(3));
        assert_eq!(parse_one("fn f = 3.0").body, float(3.0));
        assert_ne!(int(3), float(3.0));
    }

    #[test]
    fn float_on_the_right() {
        assert_eq!(
            parse_one("fn f a = a * 0.5").body,
            binary(BinOp::Mul, var("a"), float(0.5))
        );
    }

    #[test]
    fn float_on_the_left() {
        assert_eq!(
            parse_one("fn f a = 2.5 + a").body,
            binary(BinOp::Add, float(2.5), var("a"))
        );
    }

    #[test]
    fn float_with_float() {
        assert_eq!(
            parse_one("fn f = 1.5 + 2.25").body,
            binary(BinOp::Add, float(1.5), float(2.25))
        );
    }

    #[test]
    fn negative_float() {
        assert_eq!(
            parse_one("fn f = -2.5").body,
            Expr::Unary {
                op: UnOp::Neg,
                operand: Box::new(float(2.5))
            }
        );
    }

    #[test]
    fn float_in_parens() {
        assert_eq!(parse_one("fn f = (1.5)").body, float(1.5));
        assert_eq!(
            parse_one("fn f a = 1 + (a * 0.5)").body,
            binary(BinOp::Add, int(1), binary(BinOp::Mul, var("a"), float(0.5)))
        );
    }

    #[test]
    fn float_in_if_branches() {
        assert_eq!(
            parse_one("fn f a = if a then 1.5 else 2.5").body,
            if_(var("a"), float(1.5), float(2.5))
        );
    }

    #[test]
    fn float_let_binding() {
        assert_eq!(
            parse_one("fn f = let half = 0.5 in half").body,
            let_(vec![("half", float(0.5))], var("half"))
        );
    }

    #[test]
    fn float_as_only_call_argument() {
        assert_eq!(parse_one("fn f = g 1.5").body, call("g", vec![float(1.5)]));
    }

    #[test]
    fn float_call_arguments_mixed_with_ints() {
        assert_eq!(
            parse_one("fn f = g 1 2.5").body,
            call("g", vec![int(1), float(2.5)])
        );
    }

    #[test]
    fn float_call_argument_in_parens() {
        assert_eq!(
            parse_one("fn f = g (2.5)").body,
            call("g", vec![float(2.5)])
        );
    }

    #[test]
    fn float_body_stops_at_next_function() {
        let items = parse("fn a = 1.5\nfn b = 2.5").unwrap();
        assert_eq!(items.len(), 2);
    }
}
