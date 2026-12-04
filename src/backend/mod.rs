//! Backends turn the tree into something that runs.
//!
//! - `codegen`: tree -> Cranelift IR. Shared by both backends below.
//! - `jit`: compiles into memory and runs right away (`minifn run`).
//! - `object`: compiles into a `.obj` file (`minifn build`).
//! - `link`: turns that `.obj` plus the runtime library into an `.exe`.
//!
//! A Wasm backend could sit next to these later, reading the same tree.

pub(crate) mod codegen;
pub mod jit;
pub mod link;
pub mod object;
