# minifn

A small functional language, written in Rust as a learning compiler. It compiles to native code with [Cranelift](https://cranelift.dev).

```
fn fact n =
    if n <= 1 then 1 else n * fact (n - 1)

fn main =
    let x = fact 5 in
    print (x + 1)
```

Every value is a 64-bit integer. A program is a list of `fn` definitions, and each body is one expression: `let … in`, `if … then … else`, operators, or a function call written `f a b`.

## How it works

The **lexer** turns source text into tokens. The **parser** turns tokens into a tree of `Expr` nodes, using recursive descent with one token of lookahead. **Codegen** walks that tree and emits Cranelift IR. From there there are two backends:

- `run` JIT-compiles into memory and calls `main` straight away.
- `build` writes an object file and links it with a small runtime library into a standalone executable. The runtime provides `print` and the program's entry point.

## Usage

```
cargo run -- run   program.mfn             # compile in memory and run
cargo run -- build program.mfn -o app.exe  # make an executable
cargo run -- parse program.mfn             # show the parsed tree
```

`build` on Windows needs the Visual Studio Build Tools, for `link.exe`.
