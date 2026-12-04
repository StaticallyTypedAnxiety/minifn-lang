//! The minifn compiler as a library.
//!
//! Living in a library (not only in `main.rs`) means integration tests in
//! `tests/` can call the compiler directly with `minifn::compile(...)`.

pub mod backend;
pub mod common;
pub mod compiler;
pub mod system;

use std::fs;
use std::path::{Path, PathBuf};

use backend::jit::Jit;
use common::error::MiniFnError;
use compiler::{
    parser::{Item, parse_program},
    token::tokenize,
};

/// Front end: source text -> tokens -> tree.
///
/// Add stages here as you build them (e.g. a check pass after parsing).
pub fn compile(src: &str) -> Result<Vec<Item<'_>>, MiniFnError> {
    let mut tokens = tokenize(src)?;
    let items = parse_program(&mut tokens)?;
    Ok(items)
}

/// The whole pipeline: compile, JIT to native code with Cranelift, and run
/// `main`. Returns whatever `main` returns.
pub fn run(src: &str) -> Result<i64, MiniFnError> {
    let items = compile(src)?;
    let mut jit = Jit::new()?;
    jit.compile(&items)?;
    Ok(jit.run_main()?)
}

/// The whole pipeline to a native executable: compile, generate an object
/// file with Cranelift, and link it with the runtime library into `exe`.
///
/// The object file is written next to `exe` (same name, `.obj` on Windows,
/// `.o` elsewhere) and kept, so you can look inside it, e.g. with
/// `dumpbin /symbols fact.obj`. Returns its path.
pub fn build_executable(src: &str, exe: &Path) -> Result<PathBuf, MiniFnError> {
    let items = compile(src)?;
    let bytes = backend::object::compile_object(&items)?;

    let object = exe.with_extension(if cfg!(windows) { "obj" } else { "o" });
    fs::write(&object, bytes).map_err(|source| MiniFnError::Write {
        path: object.display().to_string(),
        source,
    })?;

    backend::link::link_executable(&object, exe)?;
    Ok(object)
}
