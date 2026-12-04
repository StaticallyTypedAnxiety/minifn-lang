use crate::common::error::{LexError, MiniFnError};

/// A single token. `symbol` borrows straight from the source text (no copying),
/// and `line`/`col` (both 1-based) say where it started, for error messages.
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Token<'a> {
    pub symbol: &'a str,
    pub token_type: TokenType,
    pub line: usize,
    pub col: usize,
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub enum TokenType {
    /// fn let in if then else
    Keyword,
    /// names: foo, n, sum_to
    Ident,
    /// 42
    Int,
    /// 3.14
    Float,
    /// + - * / % == != < > <= >= && || !
    Operator,
    /// = (binding, as in `fn f x = ...` and `let x = ...`)
    Assign,
    LParen,
    RParen,
    /// , (separates bindings: `let x = 1, y = 2 in ...`)
    Comma,
}

impl TokenType {
    /// How to name this kind of token in an error message ("expected ...").
    pub fn describe(self) -> &'static str {
        match self {
            TokenType::Keyword => "a keyword",
            TokenType::Ident => "a name",
            TokenType::Int => "an integer",
            TokenType::Float => "a float",
            TokenType::Operator => "an operator",
            TokenType::Assign => "`=`",
            TokenType::LParen => "`(`",
            TokenType::RParen => "`)`",
            TokenType::Comma => "`,`",
        }
    }
}

/// `format!("{}", TokenType::Float)` prints `a float`: the same words
/// `describe` uses, so token types can go straight into error messages.
impl std::fmt::Display for TokenType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.describe())
    }
}

const KEYWORDS: [&str; 6] = ["fn", "let", "in", "if", "then", "else"];

/// Two-character operators. These are checked before single characters so that
/// `<=` becomes one token instead of `<` followed by `=` ("maximal munch").
const TWO_CHAR_OPERATORS: [&str; 6] = ["==", "!=", "<=", ">=", "&&", "||"];

impl<'a> Token<'a> {
    pub fn new(symbol: &'a str, token_type: TokenType, line: usize, col: usize) -> Self {
        Self {
            symbol,
            token_type,
            line,
            col,
        }
    }
}

/// The flat list of tokens plus a cursor, for the parser to walk forward.
///
/// `peek` looks at the next token without moving; `next` takes it and moves on.
/// Both return a copy of the token (`Token` is `Copy`), so you can hold on to
/// the result while still calling `next` again — no borrow checker fights.
#[derive(Debug)]
pub struct TokenStream<'a> {
    tokens: Vec<Token<'a>>,
    pos: usize,
}

/// `TokenStream` is an `Iterator` over tokens, so `stream.next()` is the
/// standard iterator method, and loops like `for token in stream` or
/// `.filter(...)` work too.
impl<'a> Iterator for TokenStream<'a> {
    type Item = Token<'a>;

    /// Consume and return the next token.
    fn next(&mut self) -> Option<Token<'a>> {
        let token = self.peek();
        if token.is_some() {
            self.pos += 1;
        }
        token
    }
}

impl<'a> TokenStream<'a> {
    pub fn new(tokens: Vec<Token<'a>>) -> Self {
        Self { tokens, pos: 0 }
    }

    /// The next token, without consuming it. `None` at the end of the file.
    pub fn peek(&self) -> Option<Token<'a>> {
        self.peek_nth(0)
    }

    /// Look further ahead: `peek_nth(0)` is the same as `peek()`,
    /// `peek_nth(1)` is the token after that, and so on.
    pub fn peek_nth(&self, n: usize) -> Option<Token<'a>> {
        self.tokens.get(self.pos + n).copied()
    }

    /// Step past the next token without looking at it. Use it when you've
    /// already `peek`ed and know what's there (`let`, `if`, `(`):
    /// `stream.advance();` instead of `let _ = stream.next();`.
    /// Does nothing at the end of the file.
    pub fn advance(&mut self) {
        self.next();
    }

    /// Consume the next token only if `test` says yes; otherwise leave it.
    /// Handy for loops like "while the next token is `+` or `-`".
    pub fn next_if(&mut self, test: impl FnOnce(&Token<'a>) -> bool) -> Option<Token<'a>> {
        match self.peek() {
            Some(token) if test(&token) => self.next(),
            _ => None,
        }
    }

    pub fn is_at_end(&self) -> bool {
        self.pos >= self.tokens.len()
    }

    /// All tokens, ignoring the cursor (for printing/debugging).
    pub fn as_slice(&self) -> &[Token<'a>] {
        &self.tokens
    }
}

/// Turns the whole source file into one flat stream of tokens.
///
/// The scanner walks the text one byte at a time. The first character of a
/// token decides what kind of token it is; then it keeps reading for as long as
/// the following characters still belong to that token.
pub fn tokenize(src: &str) -> Result<TokenStream<'_>, MiniFnError> {
    let bytes = src.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    let mut line = 1;
    let mut line_start = 0; // byte index where the current line begins

    while i < bytes.len() {
        let c = bytes[i];
        let start = i;
        let col = start - line_start + 1;

        // Whitespace: skip it, but keep track of lines for error positions.
        if c.is_ascii_whitespace() {
            if c == b'\n' {
                line += 1;
                line_start = i + 1;
            }
            i += 1;
            continue;
        }

        // Comments: `//` to the end of the line.
        if src[i..].starts_with("//") {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }

        let token_type = if c.is_ascii_digit() {
            // Number: digits, optionally followed by `.` and more digits.
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let is_float = i + 1 < bytes.len() && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit();
            if is_float {
                i += 1; // the `.`
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                TokenType::Float
            } else {
                TokenType::Int
            }
        } else if c.is_ascii_alphabetic() || c == b'_' {
            // Word: read the whole thing, then decide keyword vs identifier.
            // Reading the whole word first is what stops `letter` from being
            // lexed as `let` + `ter`.
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            if KEYWORDS.contains(&&src[start..i]) {
                TokenType::Keyword
            } else {
                TokenType::Ident
            }
        } else if src
            .get(i..i + 2)
            .is_some_and(|two| TWO_CHAR_OPERATORS.contains(&two))
        {
            i += 2;
            TokenType::Operator
        } else {
            i += 1;
            match c {
                b'(' => TokenType::LParen,
                b')' => TokenType::RParen,
                b',' => TokenType::Comma,
                b'=' => TokenType::Assign,
                b'+' | b'-' | b'*' | b'/' | b'%' | b'<' | b'>' | b'!' => TokenType::Operator,
                _ => {
                    // Not a character the language knows. Grab the full char
                    // (it may be multi-byte, like `é`) for the error message.
                    let ch = src[start..].chars().next().unwrap_or('?');
                    return Err(LexError::UnexpectedChar { ch, line, col }.into());
                }
            }
        };

        tokens.push(Token::new(&src[start..i], token_type, line, col));
    }

    Ok(TokenStream::new(tokens))
}

#[cfg(test)]
mod tests {
    use super::*;
    use TokenType::*;

    /// Shorthand: just the (symbol, type) pairs, ignoring positions.
    fn lex(src: &str) -> Vec<(&str, TokenType)> {
        tokenize(src)
            .expect("lexing failed")
            .as_slice()
            .iter()
            .map(|t| (t.symbol, t.token_type))
            .collect()
    }

    #[test]
    fn stream_peek_and_next() {
        let mut stream = tokenize("a + b").unwrap();
        assert_eq!(stream.peek().unwrap().symbol, "a");
        assert_eq!(stream.peek_nth(1).unwrap().symbol, "+");
        assert_eq!(stream.next().unwrap().symbol, "a"); // consumes `a`
        assert!(stream.next_if(|t| t.symbol == "-").is_none()); // `+` stays
        assert_eq!(stream.next_if(|t| t.symbol == "+").unwrap().symbol, "+");
        assert_eq!(stream.next().unwrap().symbol, "b");
        assert!(stream.is_at_end());
        assert!(stream.next().is_none());
    }

    #[test]
    fn call_without_spaces() {
        assert_eq!(
            lex("foo(a)"),
            vec![("foo", Ident), ("(", LParen), ("a", Ident), (")", RParen)]
        );
    }

    #[test]
    fn juxtaposition_call() {
        assert_eq!(
            lex("sum_to (n-1) (acc+n)"),
            vec![
                ("sum_to", Ident),
                ("(", LParen),
                ("n", Ident),
                ("-", Operator),
                ("1", Int),
                (")", RParen),
                ("(", LParen),
                ("acc", Ident),
                ("+", Operator),
                ("n", Ident),
                (")", RParen),
            ]
        );
    }

    #[test]
    fn two_char_operators_win() {
        assert_eq!(
            lex("a<=b==c"),
            vec![
                ("a", Ident),
                ("<=", Operator),
                ("b", Ident),
                ("==", Operator),
                ("c", Ident),
            ]
        );
    }

    #[test]
    fn assign_vs_equals() {
        assert_eq!(
            lex("x=y==1"),
            vec![
                ("x", Ident),
                ("=", Assign),
                ("y", Ident),
                ("==", Operator),
                ("1", Int),
            ]
        );
    }

    #[test]
    fn keywords_vs_identifiers() {
        assert_eq!(
            lex("let letter in inner"),
            vec![
                ("let", Keyword),
                ("letter", Ident),
                ("in", Keyword),
                ("inner", Ident),
            ]
        );
    }

    #[test]
    fn let_with_several_bindings() {
        assert_eq!(
            lex("let x=5,y=x+2 in y"),
            vec![
                ("let", Keyword),
                ("x", Ident),
                ("=", Assign),
                ("5", Int),
                (",", Comma),
                ("y", Ident),
                ("=", Assign),
                ("x", Ident),
                ("+", Operator),
                ("2", Int),
                ("in", Keyword),
                ("y", Ident),
            ]
        );
    }

    #[test]
    fn numbers() {
        assert_eq!(lex("42 3.14"), vec![("42", Int), ("3.14", Float)]);
    }

    #[test]
    fn comments_are_skipped() {
        assert_eq!(
            lex("fn main = 1 // the answer\n// whole line\n"),
            vec![("fn", Keyword), ("main", Ident), ("=", Assign), ("1", Int)]
        );
    }

    #[test]
    fn positions() {
        let tokens = tokenize("fn f =\n  42").unwrap();
        let answer = tokens.as_slice().last().unwrap();
        assert_eq!((answer.symbol, answer.line, answer.col), ("42", 2, 3));
    }

    #[test]
    fn unknown_character_is_an_error() {
        match tokenize("x @ y") {
            Err(MiniFnError::Lex(error)) => assert_eq!(
                error,
                LexError::UnexpectedChar {
                    ch: '@',
                    line: 1,
                    col: 3
                }
            ),
            other => panic!("expected a lex error, got {:?}", other),
        }
    }

    // -----------------------------------------------------------------------
    // Floats
    // -----------------------------------------------------------------------

    /// Lex and return the character error it must fail with: (ch, col).
    fn lex_error(src: &str) -> (char, usize) {
        match tokenize(src) {
            Err(MiniFnError::Lex(LexError::UnexpectedChar { ch, col, .. })) => (ch, col),
            other => panic!("expected a lex error for {:?}, got {:?}", src, other),
        }
    }

    #[test]
    fn float_forms() {
        assert_eq!(
            lex("0.5 10.25 3.0 123.456"),
            vec![
                ("0.5", Float),
                ("10.25", Float),
                ("3.0", Float),
                ("123.456", Float)
            ]
        );
    }

    #[test]
    fn floats_next_to_operators() {
        // No spaces: the float must stop where the digits stop.
        assert_eq!(
            lex("1.5+2.25*x"),
            vec![
                ("1.5", Float),
                ("+", Operator),
                ("2.25", Float),
                ("*", Operator),
                ("x", Ident)
            ]
        );
    }

    #[test]
    fn floats_inside_parens_and_calls() {
        assert_eq!(
            lex("f (0.5) 2.5"),
            vec![
                ("f", Ident),
                ("(", LParen),
                ("0.5", Float),
                (")", RParen),
                ("2.5", Float)
            ]
        );
    }

    #[test]
    fn int_with_trailing_dot_is_not_a_float() {
        // `3.` : the `.` needs a digit after it to start a fraction.
        assert_eq!(lex_error("3."), ('.', 2));
    }

    #[test]
    fn leading_dot_is_not_a_float() {
        // `.5` : a number has to start with a digit.
        assert_eq!(lex_error(".5"), ('.', 1));
    }

    #[test]
    fn two_dots_is_an_error() {
        // `1.2` is a float; the second `.` is left over.
        assert_eq!(lex_error("1.2.3"), ('.', 4));
    }

    #[test]
    fn float_positions() {
        let stream = tokenize("fn f =\n  2.5").unwrap();
        let float = stream.as_slice()[3];
        assert_eq!(
            (float.symbol, float.token_type, float.line, float.col),
            ("2.5", Float, 2, 3)
        );
    }
}
