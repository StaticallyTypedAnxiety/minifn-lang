use minifn::{
    build_executable, common::error::MiniFnError, compile, compiler::parser::Item, run,
    system::code_loader,
};
use std::{
    env,
    fs::File,
    path::{Path, PathBuf},
    process,
};

fn main() {
    let args: Vec<String> = env::args().collect();
    let mut args_iter = args.iter();
    args_iter.next();
    let command = args_iter
        .next()
        .map(|s| s.to_uppercase())
        .unwrap_or_default();

    let result = match &*command {
        "--VERSION" | "-V" => {
            println!("Minifn Version 1");
            Ok(())
        }
        "--BUILD" | "BUILD" | "-B" => {
            let path = require_path(args_iter.next());
            // Optional `-o <exe>`; otherwise `<file name>.exe` in the
            // current folder (like `rustc` does).
            let output = match args_iter.next().map(String::as_str) {
                Some("-o") => Some(require_path(args_iter.next())),
                _ => None,
            };
            build(path, output)
        }
        "--PARSE" | "PARSE" | "-P" => parse(require_path(args_iter.next())),
        "--RUN" | "RUN" | "-R" => run_file(require_path(args_iter.next())),
        s => {
            println!("Minifn command {:?} cannot be recognized", s);
            println!(
                "usage: minifn build <file> [-o <exe>] | minifn run <file> | minifn parse <file>"
            );
            Ok(())
        }
    };

    // Print errors nicely and exit with a failure code, instead of panicking
    // with a Debug dump.
    if let Err(error) = result {
        eprintln!("error: {}", error);
        process::exit(1);
    }
}

fn require_path(path: Option<&String>) -> &str {
    match path {
        Some(path) => path,
        None => {
            eprintln!("error: missing file path (usage: minifn build|run|parse <file>)");
            process::exit(2);
        }
    }
}

fn read_source(path: &str, buffer: &mut Vec<u8>) -> Result<String, MiniFnError> {
    let file = File::open(path)?;
    Ok(code_loader::load(file, buffer)?.to_string())
}

/// `minifn build <file> [-o <exe>]`: compile to a native executable.
fn build(path: &str, output: Option<&str>) -> Result<(), MiniFnError> {
    let mut buffer = Vec::new();
    let source = read_source(path, &mut buffer)?;

    let exe = match output {
        Some(output) => PathBuf::from(output),
        None => {
            let stem = Path::new(path).file_stem().unwrap_or_default();
            PathBuf::from(stem).with_extension(env::consts::EXE_EXTENSION)
        }
    };
    build_executable(&source, &exe)?;
    println!("wrote {}", exe.display());
    Ok(())
}

/// `minifn parse <file>`: run the front end and show what was parsed.
fn parse(path: &str) -> Result<(), MiniFnError> {
    let mut buffer = Vec::new();
    let source = read_source(path, &mut buffer)?;
    let items = compile(&source)?;

    for item in &items {
        match item {
            Item::Function(f) => {
                let params: Vec<&str> = f.params.iter().map(|p| p.symbol).collect();
                println!("fn {}({}) = {:?}", f.name.symbol, params.join(", "), f.body);
            }
        }
    }
    Ok(())
}

/// `minifn run <file>`: compile with Cranelift and run `main`.
fn run_file(path: &str) -> Result<(), MiniFnError> {
    let mut buffer = Vec::new();
    let source = read_source(path, &mut buffer)?;
    let result = run(&source)?;
    println!("{}", result);
    Ok(())
}
