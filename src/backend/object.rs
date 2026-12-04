//! Object-file backend: tree -> native code in a `.obj` (Windows) / `.o`
//! file, ready for a linker.
//!
//! Same code generation as the JIT (`codegen.rs`); only the Cranelift module
//! is different. Calls to `print` are left as an *undefined symbol*
//! (`minifn_rt_print`) plus a relocation at each call site: "write the
//! address of `minifn_rt_print` here". The linker fills those in from the
//! runtime library (see `link.rs`).

use cranelift_codegen::settings;
use cranelift_module::default_libcall_names;
use cranelift_object::{ObjectBuilder, ObjectModule};

use super::codegen::Codegen;
use crate::common::error::CodegenError;
use crate::compiler::parser::Item;

/// Compile the whole program into the bytes of an object file for the
/// machine we're running on.
pub fn compile_object(items: &[Item]) -> Result<Vec<u8>, CodegenError> {
    // Target = this machine (CPU + OS), the same thing the JIT targets.
    // An "ISA" (instruction set architecture) is Cranelift's description of
    // the target: which instructions exist, calling convention, etc.
    let isa_builder =
        cranelift_native::builder().map_err(|e| CodegenError::Target(e.to_string()))?;
    let flags = settings::Flags::new(settings::builder());
    let isa = isa_builder
        .finish(flags)
        .map_err(|e| CodegenError::Target(e.to_string()))?;

    let builder = ObjectBuilder::new(isa, "minifn", default_libcall_names())?;
    let mut codegen = Codegen::new(ObjectModule::new(builder));
    codegen.compile(items)?;
    // An executable needs an entry point: the runtime's C `main` calls
    // `minifn_fn_main`, so it must exist and take no arguments.
    codegen.main()?;

    // `finish` collects every function into an in-memory object file;
    // `emit` serializes it (COFF on Windows, ELF on Linux, Mach-O on macOS).
    let product = codegen.module.finish();
    product
        .emit()
        .map_err(|e| CodegenError::Emit(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::parser::{Expr, Function, Scalar};
    use crate::compiler::token::{Token, TokenType};

    fn function<'a>(name: &'a str, body: Expr<'a>) -> Item<'a> {
        Item::Function(Function {
            name: Token::new(name, TokenType::Ident, 1, 1),
            params: vec![],
            body,
        })
    }

    fn contains(haystack: &[u8], needle: &str) -> bool {
        haystack
            .windows(needle.len())
            .any(|w| w == needle.as_bytes())
    }

    #[test]
    fn object_file_has_the_symbols_the_linker_needs() {
        // fn main = print 42
        let bytes = compile_object(&[function(
            "main",
            Expr::Call {
                func: "print",
                args: vec![Expr::Atom(Scalar::Int(42))],
            },
        )])
        .unwrap();
        // Defined here, called by the runtime's C `main`:
        assert!(contains(&bytes, "minifn_fn_main"));
        // Undefined here, provided by the runtime library:
        assert!(contains(&bytes, "minifn_rt_print"));
    }

    #[test]
    fn object_file_needs_main() {
        let result = compile_object(&[function("helper", Expr::Atom(Scalar::Int(1)))]);
        assert!(matches!(result, Err(CodegenError::MissingMain)));
    }
}
