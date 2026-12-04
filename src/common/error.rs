//! Error types for every stage of the compiler.
//!
//! `thiserror` writes the boilerplate: `#[error("...")]` becomes the
//! `Display` text (what the user sees), and `#[from]` writes the `From` impl so
//! `?` converts a stage's error into a `MiniFnError` automatically.
//!
//! Each stage gets its own enum (`LexError`, `ParseError`, ...) so a stage only
//! has to know about its own failures. `MiniFnError` is the umbrella type that
//! the whole pipeline returns.

use thiserror::Error;

use crate::compiler::token::TokenType;

#[derive(Debug, Error)]
pub enum MiniFnError {
    #[error("could not read source file: {0}")]
    Io(#[from] std::io::Error),

    #[error("source file is not valid UTF-8: {0}")]
    Utf8(#[from] std::str::Utf8Error),

    /// `transparent` means: show the inner error's message as-is.
    #[error(transparent)]
    Lex(#[from] LexError),

    #[error(transparent)]
    Parse(#[from] ParseError),

    #[error(transparent)]
    Codegen(#[from] CodegenError),

    #[error(transparent)]
    Link(#[from] LinkError),

    /// Writing an output file (`.obj`, `.exe`) failed.
    #[error("could not write `{path}`: {source}")]
    Write {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

/// Errors from turning text into tokens.
#[derive(Debug, Error, PartialEq)]
pub enum LexError {
    #[error("{line}:{col}: unexpected character `{ch}`")]
    UnexpectedChar { ch: char, line: usize, col: usize },
}

/// Errors from turning tokens into a tree.
#[derive(Debug, Error, PartialEq)]
pub enum ScalarErrorKind {
    #[error("too large")]
    TooLarge,
}
/// Errors from turning tokens into a tree.
#[derive(Debug, Error, PartialEq)]
pub enum ParseError {
    /// We needed one thing and found a different token.
    #[error("{line}:{col}: expected {expected}, found `{found}`")]
    UnexpectedToken {
        expected: String,
        found: String,
        line: usize,
        col: usize,
    },

    /// We needed one thing but the file ran out.
    #[error("expected {expected}, found end of file")]
    UnexpectedEof { expected: String },

    /// A number literal that doesn't fit in an `i64`.
    #[error("{line}:{col}: number `{text}` is {kind} for {token_type}")]
    InvalidScalar {
        text: String,
        line: usize,
        col: usize,
        token_type: TokenType,
        kind: ScalarErrorKind,
    },
    #[error("scalar type unsupported")]
    UnsupportedScalar,
}

/// Errors from turning the tree into machine code (and running it).
#[derive(Debug, Error)]
pub enum CodegenError {
    /// Something Cranelift itself rejected (bad IR, duplicate names, ...).
    ///
    /// Boxed because `ModuleError` is big (136+ bytes): every `Result` that
    /// carries this error would be that big too, even on success. A `Box` is
    /// one pointer. `?` still works thanks to the `From` impl below.
    #[error("cranelift: {0}")]
    Module(#[source] Box<cranelift_module::ModuleError>),

    #[error("no `main` function found")]
    MissingMain,

    #[error("unknown function `{0}`")]
    UnknownFunction(String),

    #[error("unknown variable `{0}`")]
    UnknownVariable(String),

    #[error("`{name}` takes {expected} argument(s), but was given {given}")]
    WrongArgCount {
        name: String,
        expected: usize,
        given: usize,
    },

    /// A part of the tree the code generator can't handle yet.
    #[error("not supported by the code generator yet: {0}")]
    Unsupported(String),

    /// Cranelift couldn't set itself up for this machine's CPU / OS.
    #[error("unsupported target: {0}")]
    Target(String),

    /// Writing the object file's bytes failed.
    #[error("could not produce the object file: {0}")]
    Emit(String),
}

/// Problems turning an object file into an executable.
#[derive(Debug, Error)]
pub enum LinkError {
    #[error(
        "could not find a linker: install the Visual Studio Build Tools \
         (\"Desktop development with C++\") for `link.exe`"
    )]
    LinkerNotFound,

    #[error("could not start the linker: {0}")]
    Spawn(#[source] std::io::Error),

    #[error("linking failed:\n{0}")]
    Failed(String),
}

/// Lets `?` turn a Cranelift `ModuleError` into `CodegenError::Module`,
/// boxing it on the way.
impl From<cranelift_module::ModuleError> for CodegenError {
    fn from(error: cranelift_module::ModuleError) -> Self {
        CodegenError::Module(Box::new(error))
    }
}
