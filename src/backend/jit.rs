//! Cranelift JIT backend: tree -> native code in memory, run right away.
//!
//! The actual code generation lives in `codegen.rs` and is shared with the
//! object-file backend. This file only adds what's JIT-specific: where
//! `print` lives (a Rust function in this process), turning the code into
//! executable memory, and calling it.

use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::default_libcall_names;

use super::codegen::{Codegen, PRINT_SYMBOL};
use crate::common::error::CodegenError;
use crate::compiler::parser::Item;

/// `print x`: prints `x` on its own line and returns it, so it can be used
/// in the middle of an expression (`print (1 + 2) * 10`).
///
/// `extern "C"` makes it use the same calling convention as the code
/// Cranelift generates, so compiled minifn code can call it directly.
/// (Executables get the same function from `runtime/minifn_rt.rs`.)
extern "C" fn print_i64(value: i64) -> i64 {
    println!("{}", value);
    value
}

/// Owns the Cranelift JIT and everything it has compiled.
pub struct Jit {
    codegen: Codegen<JITModule>,
    /// Set once `compile` finished successfully; only then is code callable.
    ready: bool,
}

impl Jit {
    pub fn new() -> Result<Self, CodegenError> {
        // `JITBuilder::new` targets the CPU we're running on.
        let mut builder = JITBuilder::new(default_libcall_names())?;
        // Host functions: tell the JIT where the Rust function lives, so the
        // symbol `minifn_rt_print` can be linked to it. This is the JIT's
        // version of what the linker does for executables.
        builder.symbol(PRINT_SYMBOL, print_i64 as *const u8);
        Ok(Self {
            codegen: Codegen::new(JITModule::new(builder)),
            ready: false,
        })
    }

    /// Compile every function in the program.
    pub fn compile(&mut self, items: &[Item]) -> Result<(), CodegenError> {
        self.codegen.compile(items)?;
        // Turn everything into actual executable memory.
        self.codegen.module.finalize_definitions()?;
        self.ready = true;
        Ok(())
    }

    /// Call `main` (which must take no arguments) and return its result.
    pub fn run_main(&self) -> Result<i64, CodegenError> {
        if !self.codegen.functions.contains_key("main") {
            return Err(CodegenError::MissingMain);
        }
        self.call("main", &[])
    }

    /// Call any compiled function by name. Handy for tests.
    pub fn call(&self, name: &str, args: &[i64]) -> Result<i64, CodegenError> {
        if !self.ready {
            return Err(CodegenError::Unsupported(
                "calling before `compile` succeeded".into(),
            ));
        }
        let info = *self
            .codegen
            .functions
            .get(name)
            .filter(|info| !info.is_host) // host functions have no compiled code
            .ok_or_else(|| CodegenError::UnknownFunction(name.to_string()))?;
        if args.len() != info.param_count {
            return Err(CodegenError::WrongArgCount {
                name: name.to_string(),
                expected: info.param_count,
                given: args.len(),
            });
        }

        let code = self.codegen.module.get_finalized_function(info.id);

        // SAFETY: `code` points at a finalized function that Cranelift
        // compiled with the signature `(i64 × param_count) -> i64` in the
        // platform's default calling convention, which is what `extern "C"`
        // uses. We checked `args.len() == param_count` above, so the pointer
        // type matches what was compiled. The JIT memory lives as long as
        // `self.codegen.module`, which outlives this call.
        let result = unsafe {
            use std::mem::transmute;
            match *args {
                [] => transmute::<*const u8, extern "C" fn() -> i64>(code)(),
                [a] => transmute::<*const u8, extern "C" fn(i64) -> i64>(code)(a),
                [a, b] => transmute::<*const u8, extern "C" fn(i64, i64) -> i64>(code)(a, b),
                [a, b, c] => {
                    transmute::<*const u8, extern "C" fn(i64, i64, i64) -> i64>(code)(a, b, c)
                }
                _ => {
                    return Err(CodegenError::Unsupported(
                        "calling a function with more than 3 arguments from Rust".into(),
                    ));
                }
            }
        };
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    //! These build trees by hand (no parser needed), so the backend can be
    //! tested before `parse_expr` exists.

    use super::*;
    use crate::compiler::parser::{BinOp, Expr, Function, Scalar, UnOp};
    use crate::compiler::token::{Token, TokenType};

    fn ident(name: &str) -> Token<'_> {
        Token::new(name, TokenType::Ident, 1, 1)
    }

    fn function<'a>(name: &'a str, params: &[&'a str], body: Expr<'a>) -> Item<'a> {
        Item::Function(Function {
            name: ident(name),
            params: params.iter().map(|p| ident(p)).collect(),
            body,
        })
    }

    fn compiled(items: &[Item]) -> Jit {
        let mut jit = Jit::new().expect("JIT setup failed");
        jit.compile(items).expect("compile failed");
        jit
    }

    #[test]
    fn main_returns_a_constant() {
        // fn main = 42
        let jit = compiled(&[function("main", &[], Expr::Atom(Scalar::Int(42)))]);
        assert_eq!(jit.run_main().unwrap(), 42);
    }

    #[test]
    fn negative_constant() {
        let jit = compiled(&[function("main", &[], Expr::Atom(Scalar::Int(-7)))]);
        assert_eq!(jit.run_main().unwrap(), -7);
    }

    #[test]
    fn parameters_arrive_as_variables() {
        // fn first a b = a      fn second a b = b
        let jit = compiled(&[
            function("first", &["a", "b"], Expr::Var("a")),
            function("second", &["a", "b"], Expr::Var("b")),
        ]);
        assert_eq!(jit.call("first", &[10, 20]).unwrap(), 10);
        assert_eq!(jit.call("second", &[10, 20]).unwrap(), 20);
    }

    #[test]
    fn unparsed_body_is_zero_for_now() {
        // TEMPORARY: delete with `Expr::Unparsed`.
        let jit = compiled(&[function("main", &[], Expr::Unparsed(vec![]))]);
        assert_eq!(jit.run_main().unwrap(), 0);
    }

    #[test]
    fn missing_main() {
        let jit = compiled(&[function("helper", &[], Expr::Atom(Scalar::Int(1)))]);
        assert!(matches!(jit.run_main(), Err(CodegenError::MissingMain)));
    }

    #[test]
    fn main_with_parameters_is_rejected() {
        let jit = compiled(&[function("main", &["x"], Expr::Var("x"))]);
        assert!(matches!(
            jit.run_main(),
            Err(CodegenError::WrongArgCount {
                expected: 1,
                given: 0,
                ..
            })
        ));
    }

    #[test]
    fn unknown_variable() {
        let mut jit = Jit::new().unwrap();
        let result = jit.compile(&[function("main", &[], Expr::Var("nope"))]);
        assert!(matches!(result, Err(CodegenError::UnknownVariable(name)) if name == "nope"));
    }

    // Tree builders, so the tests read close to minifn source.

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

    fn unary(op: UnOp, operand: Expr<'_>) -> Expr<'_> {
        Expr::Unary {
            op,
            operand: Box::new(operand),
        }
    }

    fn call<'a>(func: &'a str, args: Vec<Expr<'a>>) -> Expr<'a> {
        Expr::Call { func, args }
    }

    fn if_<'a>(cond: Expr<'a>, then_branch: Expr<'a>, else_branch: Expr<'a>) -> Expr<'a> {
        Expr::If {
            cond: Box::new(cond),
            then_branch: Box::new(then_branch),
            else_branch: Box::new(else_branch),
        }
    }

    fn let_<'a>(bindings: Vec<(&'a str, Expr<'a>)>, body: Expr<'a>) -> Expr<'a> {
        Expr::Let {
            bindings,
            body: Box::new(body),
        }
    }

    /// Compile `fn main = body` and run it.
    fn run_main(body: Expr) -> i64 {
        compiled(&[function("main", &[], body)]).run_main().unwrap()
    }

    #[test]
    fn arithmetic() {
        use BinOp::*;
        assert_eq!(run_main(binary(Add, int(1), int(2))), 3);
        assert_eq!(run_main(binary(Sub, int(10), int(4))), 6);
        assert_eq!(run_main(binary(Mul, int(6), int(7))), 42);
        assert_eq!(run_main(binary(Div, int(-7), int(2))), -3); // rounds toward zero
        assert_eq!(run_main(binary(Rem, int(7), int(3))), 1);
        // 1 + 2 * 3, as the parser should build it: 1 + (2 * 3)
        assert_eq!(
            run_main(binary(Add, int(1), binary(Mul, int(2), int(3)))),
            7
        );
    }

    #[test]
    fn comparisons_give_0_or_1() {
        use BinOp::*;
        assert_eq!(run_main(binary(Lt, int(1), int(2))), 1);
        assert_eq!(run_main(binary(Lt, int(2), int(1))), 0);
        assert_eq!(run_main(binary(Le, int(2), int(2))), 1);
        assert_eq!(run_main(binary(Gt, int(-1), int(-5))), 1); // signed
        assert_eq!(run_main(binary(Ge, int(1), int(2))), 0);
        assert_eq!(run_main(binary(Eq, int(3), int(3))), 1);
        assert_eq!(run_main(binary(Ne, int(3), int(3))), 0);
    }

    #[test]
    fn logic() {
        use BinOp::*;
        assert_eq!(run_main(binary(And, int(1), int(5))), 1); // any non-zero is true
        assert_eq!(run_main(binary(And, int(1), int(0))), 0);
        assert_eq!(run_main(binary(Or, int(0), int(0))), 0);
        assert_eq!(run_main(binary(Or, int(0), int(9))), 1);
        assert_eq!(run_main(unary(UnOp::Not, int(0))), 1);
        assert_eq!(run_main(unary(UnOp::Not, int(7))), 0);
        assert_eq!(run_main(unary(UnOp::Neg, int(7))), -7);
    }

    #[test]
    fn let_bindings_are_sequential() {
        // let x = 5, y = x + 2 in x * y   ->  5 * 7
        let body = let_(
            vec![("x", int(5)), ("y", binary(BinOp::Add, var("x"), int(2)))],
            binary(BinOp::Mul, var("x"), var("y")),
        );
        assert_eq!(run_main(body), 35);
    }

    #[test]
    fn let_names_disappear_after_the_let() {
        // (let x = 1 in x) + x   -> the second `x` is not in scope
        let body = binary(BinOp::Add, let_(vec![("x", int(1))], var("x")), var("x"));
        let mut jit = Jit::new().unwrap();
        let result = jit.compile(&[function("main", &[], body)]);
        assert!(matches!(result, Err(CodegenError::UnknownVariable(name)) if name == "x"));
    }

    #[test]
    fn let_shadows_a_parameter() {
        // fn f x = (let x = 100 in x) + x      f 1 -> 101
        let body = binary(BinOp::Add, let_(vec![("x", int(100))], var("x")), var("x"));
        let jit = compiled(&[function("f", &["x"], body)]);
        assert_eq!(jit.call("f", &[1]).unwrap(), 101);
    }

    #[test]
    fn if_picks_a_branch() {
        assert_eq!(run_main(if_(int(1), int(10), int(20))), 10);
        assert_eq!(run_main(if_(int(0), int(10), int(20))), 20);
        // if 3 < 2 then 1 else 2
        assert_eq!(
            run_main(if_(binary(BinOp::Lt, int(3), int(2)), int(1), int(2))),
            2
        );
    }

    #[test]
    fn calls_between_functions() {
        // fn add a b = a + b      fn main = add 2 3
        let jit = compiled(&[
            function("add", &["a", "b"], binary(BinOp::Add, var("a"), var("b"))),
            function("main", &[], call("add", vec![int(2), int(3)])),
        ]);
        assert_eq!(jit.run_main().unwrap(), 5);
    }

    #[test]
    fn functions_can_be_called_before_they_are_defined() {
        // fn main = later 1      fn later x = x + 41
        let jit = compiled(&[
            function("main", &[], call("later", vec![int(1)])),
            function("later", &["x"], binary(BinOp::Add, var("x"), int(41))),
        ]);
        assert_eq!(jit.run_main().unwrap(), 42);
    }

    #[test]
    fn recursion_factorial() {
        // fn fact n = if n <= 1 then 1 else n * fact (n - 1)
        let fact = if_(
            binary(BinOp::Le, var("n"), int(1)),
            int(1),
            binary(
                BinOp::Mul,
                var("n"),
                call("fact", vec![binary(BinOp::Sub, var("n"), int(1))]),
            ),
        );
        let jit = compiled(&[function("fact", &["n"], fact)]);
        assert_eq!(jit.call("fact", &[5]).unwrap(), 120);
        assert_eq!(jit.call("fact", &[10]).unwrap(), 3_628_800);
    }

    #[test]
    fn zero_argument_function_by_name() {
        // fn five = 5      fn main = five + 1
        let jit = compiled(&[
            function("five", &[], int(5)),
            function("main", &[], binary(BinOp::Add, var("five"), int(1))),
        ]);
        assert_eq!(jit.run_main().unwrap(), 6);
    }

    #[test]
    fn print_returns_its_argument() {
        // fn main = print 7 + 1    (prints 7, returns 8)
        let body = binary(BinOp::Add, call("print", vec![int(7)]), int(1));
        assert_eq!(run_main(body), 8);
    }

    #[test]
    fn calling_with_wrong_arg_count() {
        let mut jit = Jit::new().unwrap();
        let result = jit.compile(&[
            function("id", &["x"], var("x")),
            function("main", &[], call("id", vec![int(1), int(2)])),
        ]);
        assert!(matches!(
            result,
            Err(CodegenError::WrongArgCount {
                expected: 1,
                given: 2,
                ..
            })
        ));
    }

    #[test]
    fn calling_an_unknown_function() {
        let mut jit = Jit::new().unwrap();
        let result = jit.compile(&[function("main", &[], call("nope", vec![]))]);
        assert!(matches!(result, Err(CodegenError::UnknownFunction(name)) if name == "nope"));
    }

    #[test]
    fn duplicate_function_names_are_rejected() {
        let mut jit = Jit::new().unwrap();
        let result = jit.compile(&[
            function("main", &[], Expr::Atom(Scalar::Int(1))),
            function("main", &[], Expr::Atom(Scalar::Int(2))),
        ]);
        assert!(result.is_err());
    }
}
