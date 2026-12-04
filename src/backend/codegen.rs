//! Code generation shared by every backend: tree -> Cranelift IR.
//!
//! Every minifn value is an `i64`, so a function with N parameters gets the
//! Cranelift signature `(i64, i64, ...) -> i64`.
//!
//! [`Codegen`] is generic over Cranelift's `Module` trait, so the SAME code
//! builds functions for:
//!   - the JIT (`JITModule`, in `jit.rs`): code goes into memory and runs now;
//!   - object files (`ObjectModule`, in `object.rs`): code goes into a `.obj`
//!     that a linker turns into an `.exe`.
//!
//! Compiling happens in two passes over the functions:
//!   1. **declare** every function (name + signature), so any function can
//!      call any other, including ones defined later in the file;
//!   2. **define** every function: build its body from the tree.

use std::collections::HashMap;

use cranelift_codegen::Context;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{AbiParam, BlockArg, InstBuilder, Signature, Value, types};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_module::{FuncId, Linkage, Module};

use crate::common::error::CodegenError;
use crate::compiler::parser::{BinOp, Expr, Function, Item, Scalar, UnOp};

/// The type of every minifn value, as Cranelift sees it.
pub(crate) const VALUE: types::Type = types::I64;

/// Symbol name of the runtime's `print`. Calls to `print` in minifn become
/// calls to this symbol; something outside the generated code provides it:
///   - JIT: the Rust function registered with `JITBuilder::symbol`;
///   - executables: the runtime library (`runtime/minifn_rt.rs`), found by
///     the linker.
pub(crate) const PRINT_SYMBOL: &str = "minifn_rt_print";

/// Symbol name for a minifn function (name mangling).
///
/// `fn fact n = ...` is emitted as `minifn_fn_fact`, so user functions can
/// never clash with symbols from the C runtime or the system (`exit`,
/// `malloc`, `main`, ...). The runtime's real C `main` calls
/// `minifn_fn_main`.
pub(crate) fn function_symbol(name: &str) -> String {
    format!("minifn_fn_{}", name)
}

/// A function the program can call: Cranelift's id for it, how many
/// parameters it has, and whether it's provided from outside (a "host"
/// function like `print`) rather than compiled from minifn.
#[derive(Clone, Copy)]
pub(crate) struct FunctionInfo {
    pub(crate) id: FuncId,
    pub(crate) param_count: usize,
    pub(crate) is_host: bool,
}

/// Builds every function of a program into a Cranelift module `M`.
pub(crate) struct Codegen<M: Module> {
    pub(crate) module: M,
    /// Reused for every function we build (cleared in between).
    ctx: Context,
    builder_ctx: FunctionBuilderContext,
    /// minifn name (`"fact"`, `"print"`) -> what we know about it.
    pub(crate) functions: HashMap<String, FunctionInfo>,
}

impl<M: Module> Codegen<M> {
    pub(crate) fn new(module: M) -> Self {
        Self {
            ctx: module.make_context(),
            module,
            builder_ctx: FunctionBuilderContext::new(),
            functions: HashMap::new(),
        }
    }

    /// Declare and define every function in the program.
    pub(crate) fn compile(&mut self, items: &[Item]) -> Result<(), CodegenError> {
        // Pass 0: host functions. `Linkage::Import` = "defined elsewhere":
        // only a name and a signature, no body.
        let print_id = self.module.declare_function(
            PRINT_SYMBOL,
            Linkage::Import,
            &signature(&self.module, 1),
        )?;
        self.functions.insert(
            "print".to_string(),
            FunctionInfo {
                id: print_id,
                param_count: 1,
                is_host: true,
            },
        );

        // Pass 1: declare.
        for item in items {
            match item {
                Item::Function(f) => self.declare(f)?,
            }
        }
        // Pass 2: define.
        for item in items {
            match item {
                Item::Function(f) => self.define(f)?,
            }
        }
        Ok(())
    }

    /// `main` must exist and take no arguments. Returns its info.
    pub(crate) fn main(&self) -> Result<FunctionInfo, CodegenError> {
        let info = *self
            .functions
            .get("main")
            .filter(|info| !info.is_host)
            .ok_or(CodegenError::MissingMain)?;
        if info.param_count != 0 {
            return Err(CodegenError::WrongArgCount {
                name: "main".to_string(),
                expected: info.param_count,
                given: 0,
            });
        }
        Ok(info)
    }

    /// Tell Cranelift a function exists: its name and signature, no body yet.
    fn declare(&mut self, f: &Function) -> Result<(), CodegenError> {
        let param_count = f.params.len();
        let sig = signature(&self.module, param_count);
        let id =
            self.module
                .declare_function(&function_symbol(f.name.symbol), Linkage::Export, &sig)?;
        self.functions.insert(
            f.name.symbol.to_string(),
            FunctionInfo {
                id,
                param_count,
                is_host: false,
            },
        );
        Ok(())
    }

    /// Build the body of a function that was already declared.
    fn define(&mut self, f: &Function) -> Result<(), CodegenError> {
        let info = self.functions[f.name.symbol];
        self.ctx.func.signature = signature(&self.module, info.param_count);

        let mut builder = FunctionBuilder::new(&mut self.ctx.func, &mut self.builder_ctx);

        // Every function body needs at least one block. The entry block gets
        // one block parameter per function parameter: that's where the
        // arguments arrive.
        let entry = builder.create_block();
        builder.append_block_params_for_function_params(entry);
        builder.switch_to_block(entry);
        builder.seal_block(entry); // nothing else jumps into the entry block

        // Make each parameter a Cranelift `Variable`, so the body can read it
        // by name with `use_var`.
        let mut vars = HashMap::new();
        for (i, param) in f.params.iter().enumerate() {
            let arg = builder.block_params(entry)[i];
            let var = builder.declare_var(VALUE);
            builder.def_var(var, arg);
            vars.insert(param.symbol, var);
        }

        let mut codegen = FunctionCodegen {
            builder,
            vars,
            module: &mut self.module,
            functions: &self.functions,
        };
        let result = codegen.gen_expr(&f.body)?;

        // Every block must end in a terminator. The body's value is the
        // function's return value.
        codegen.builder.ins().return_(&[result]);
        // `finalize` checks every block is sealed and filled. This version of
        // Cranelift wants the target's frontend config (pointer size etc.).
        let target_config = codegen.module.isa().frontend_config();
        codegen.builder.finalize(target_config);

        // Uncomment to see the Cranelift IR for each function:
        // println!("{}", self.ctx.func.display());

        self.module.define_function(info.id, &mut self.ctx)?;
        self.module.clear_context(&mut self.ctx);
        Ok(())
    }
}

/// `(i64, i64, ...) -> i64` with `param_count` parameters.
fn signature<M: Module>(module: &M, param_count: usize) -> Signature {
    let mut sig = module.make_signature();
    for _ in 0..param_count {
        sig.params.push(AbiParam::new(VALUE));
    }
    sig.returns.push(AbiParam::new(VALUE));
    sig
}

/// Everything needed while generating code for ONE function body.
struct FunctionCodegen<'f, 'a, M: Module> {
    builder: FunctionBuilder<'f>,
    /// Names in scope (parameters and `let`s) -> Cranelift variables.
    vars: HashMap<&'a str, Variable>,
    /// Needed for calls: to reference other functions from this one.
    module: &'f mut M,
    functions: &'f HashMap<String, FunctionInfo>,
}

impl<'f, 'a, M: Module> FunctionCodegen<'f, 'a, M> {
    /// Emit the instructions that compute `expr`, and return the Cranelift
    /// `Value` holding the result.
    ///
    /// Same shape as an interpreter's `eval`: one `match` arm per node, and
    /// children are generated first (recursively).
    fn gen_expr(&mut self, expr: &Expr<'a>) -> Result<Value, CodegenError> {
        match expr {
            Expr::Atom(Scalar::Int(n)) => Ok(self.builder.ins().iconst(VALUE, *n)),
            Expr::Atom(Scalar::Float(n)) => Ok(self.builder.ins().f32const(*n)),
            Expr::Var(name) => {
                if let Some(var) = self.vars.get(name) {
                    return Ok(self.builder.use_var(*var));
                }
                // Not a local: maybe it's a zero-argument function, like
                // `five` in `fn five = 5`. Mentioning it calls it.
                match self.functions.get(*name) {
                    Some(info) if info.param_count == 0 => self.gen_call(name, &[]),
                    _ => Err(CodegenError::UnknownVariable(name.to_string())),
                }
            }

            // TEMPORARY: raw tokens compile to 0. Delete this arm together
            // with `Expr::Unparsed`.
            Expr::Unparsed(_) => Ok(self.builder.ins().iconst(VALUE, 0)),

            Expr::Unary { op, operand } => {
                let v = self.gen_expr(operand)?;
                Ok(match op {
                    UnOp::Neg => self.builder.ins().ineg(v),
                    // !x is 1 when x is 0, else 0.
                    UnOp::Not => self.compare_imm(IntCC::Equal, v, 0),
                })
            }

            Expr::Binary { op, left, right } => {
                // Children first: both operands, then the operator.
                let l = self.gen_expr(left)?;
                let r = self.gen_expr(right)?;
                Ok(self.gen_binary(*op, l, r))
            }

            Expr::Let { bindings, body } => {
                // Remember what was in scope, so the new names disappear
                // again after the `let`.
                let saved = self.vars.clone();
                for (name, value) in bindings {
                    // Generated in order, and the name is added right after
                    // its value, so later bindings can see earlier ones.
                    let v = self.gen_expr(value)?;
                    let var = self.builder.declare_var(VALUE);
                    self.builder.def_var(var, v);
                    self.vars.insert(*name, var);
                }
                let result = self.gen_expr(body);
                self.vars = saved;
                result
            }

            Expr::Call { func, args } => self.gen_call(func, args),

            Expr::If {
                cond,
                then_branch,
                else_branch,
            } => {
                // An `if` can't be straight-line code: it needs separate
                // blocks for each branch, which both jump to a merge block.
                //
                //            [current block] -- brif cond --+
                //               |                           |
                //          then_block                  else_block
                //               |                           |
                //               +---- jump merge(value) ----+
                //                             |
                //                 merge_block(result)  <- carries on here
                let c = self.gen_expr(cond)?;

                let then_block = self.builder.create_block();
                let else_block = self.builder.create_block();
                let merge_block = self.builder.create_block();
                // The merge block takes one parameter: whichever branch ran
                // passes its value in. That's how the `if` produces a value.
                let result = self.builder.append_block_param(merge_block, VALUE);

                // Any non-zero condition counts as true.
                self.builder.ins().brif(c, then_block, &[], else_block, &[]);

                // Seal a block once every jump INTO it has been emitted.
                // then/else are only reached from the `brif` above.
                self.builder.switch_to_block(then_block);
                self.builder.seal_block(then_block);
                let then_value = self.gen_expr(then_branch)?;
                self.builder
                    .ins()
                    .jump(merge_block, &[BlockArg::Value(then_value)]);

                self.builder.switch_to_block(else_block);
                self.builder.seal_block(else_block);
                let else_value = self.gen_expr(else_branch)?;
                self.builder
                    .ins()
                    .jump(merge_block, &[BlockArg::Value(else_value)]);

                // Both jumps into merge_block exist now, so it can be sealed.
                self.builder.switch_to_block(merge_block);
                self.builder.seal_block(merge_block);
                Ok(result)
            }
        }
    }

    fn gen_binary(&mut self, op: BinOp, l: Value, r: Value) -> Value {
        match op {
            BinOp::Add => self.builder.ins().iadd(l, r),
            BinOp::Sub => self.builder.ins().isub(l, r),
            BinOp::Mul => self.builder.ins().imul(l, r),
            // Note: dividing by zero (or i64::MIN / -1) traps, which crashes
            // the program. A check pass or a runtime check could catch it.
            BinOp::Div => self.builder.ins().sdiv(l, r),
            BinOp::Rem => self.builder.ins().srem(l, r),

            BinOp::Eq => self.compare(IntCC::Equal, l, r),
            BinOp::Ne => self.compare(IntCC::NotEqual, l, r),
            BinOp::Lt => self.compare(IntCC::SignedLessThan, l, r),
            BinOp::Gt => self.compare(IntCC::SignedGreaterThan, l, r),
            BinOp::Le => self.compare(IntCC::SignedLessThanOrEqual, l, r),
            BinOp::Ge => self.compare(IntCC::SignedGreaterThanOrEqual, l, r),

            // Simple version: both sides are always evaluated (no
            // short-circuit). Each side counts as true if non-zero.
            BinOp::And | BinOp::Or => {
                let l_true = self.builder.ins().icmp_imm_s(IntCC::NotEqual, l, 0);
                let r_true = self.builder.ins().icmp_imm_s(IntCC::NotEqual, r, 0);
                let both = if op == BinOp::And {
                    self.builder.ins().band(l_true, r_true)
                } else {
                    self.builder.ins().bor(l_true, r_true)
                };
                self.builder.ins().uextend(VALUE, both)
            }
        }
    }

    /// Comparisons produce a 0/1 `i8` in Cranelift. Widen it back to `i64`,
    /// since every minifn value is an `i64`.
    fn compare(&mut self, cc: IntCC, l: Value, r: Value) -> Value {
        let flag = self.builder.ins().icmp(cc, l, r);
        self.builder.ins().uextend(VALUE, flag)
    }

    /// Same as `compare`, against a constant.
    fn compare_imm(&mut self, cc: IntCC, v: Value, imm: i64) -> Value {
        let flag = self.builder.ins().icmp_imm_s(cc, v, imm);
        self.builder.ins().uextend(VALUE, flag)
    }

    fn gen_call(&mut self, func: &str, args: &[Expr<'a>]) -> Result<Value, CodegenError> {
        let info = *self
            .functions
            .get(func)
            .ok_or_else(|| CodegenError::UnknownFunction(func.to_string()))?;
        if args.len() != info.param_count {
            return Err(CodegenError::WrongArgCount {
                name: func.to_string(),
                expected: info.param_count,
                given: args.len(),
            });
        }

        // Arguments first (children first, as always).
        let mut values = Vec::with_capacity(args.len());
        for arg in args {
            values.push(self.gen_expr(arg)?);
        }

        // Make the callee visible inside this function, then call it.
        let callee = self.module.declare_func_in_func(info.id, self.builder.func);
        let call = self.builder.ins().call(callee, &values);
        Ok(self.builder.inst_results(call)[0])
    }
}
