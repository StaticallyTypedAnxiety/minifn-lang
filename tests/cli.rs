//! End-to-end tests: run the actual `minifn` binary like a user would
//! (`minifn build <file>`, `run`, `parse`), from reading the file to running
//! the result.

use std::path::PathBuf;
use std::process::{Command, Output};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn minifn(args: &[&str]) -> Output {
    // Cargo builds the binary before integration tests and tells us its path.
    Command::new(env!("CARGO_BIN_EXE_minifn"))
        .args(args)
        .output()
        .expect("failed to run minifn")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n")
}

/// A fresh folder for one test's output files, inside Cargo's `target`.
fn out_dir(test: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(test);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn build_makes_an_executable_that_runs() {
    let path = fixture("fact.mfn");
    let exe = out_dir("build_valid_file")
        .join("fact")
        .with_extension(std::env::consts::EXE_EXTENSION);
    let _ = std::fs::remove_file(&exe);

    let output = minifn(&["build", path.to_str().unwrap(), "-o", exe.to_str().unwrap()]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).contains("wrote "),
        "stdout: {}",
        stdout(&output)
    );
    assert!(exe.exists(), "no executable at {}", exe.display());
    // The object file is kept next to it.
    assert!(
        exe.with_extension(if cfg!(windows) { "obj" } else { "o" })
            .exists()
    );

    // Run the program minifn made. Same output as `minifn run`: `print`
    // writes 121, then the runtime's `main` prints main's result, 121.
    let program = Command::new(&exe)
        .output()
        .expect("failed to run the built program");
    assert!(program.status.success());
    assert_eq!(stdout(&program), "121\n121\n");
}

#[test]
fn build_without_main() {
    let path = fixture("no_main.mfn");
    let exe = out_dir("build_without_main").join("no_main.exe");
    let output = minifn(&["build", path.to_str().unwrap(), "-o", exe.to_str().unwrap()]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stderr(&output).trim(), "error: no `main` function found");
}

#[test]
fn parse_valid_file() {
    let path = fixture("fact.mfn");
    let output = minifn(&["parse", path.to_str().unwrap()]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let out = stdout(&output);
    assert!(out.contains("fn fact(n) = "), "stdout: {}", out);
    assert!(out.contains("fn add(a, b) = "), "stdout: {}", out);
    assert!(out.contains("fn main() = "), "stdout: {}", out);
}

#[test]
fn build_reports_parse_error_with_position() {
    let path = fixture("missing_equals.mfn");
    let output = minifn(&["build", path.to_str().unwrap()]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stderr(&output).trim(),
        "error: 4:7: expected `=`, found `+`"
    );
}

#[test]
fn build_reports_lex_error_with_position() {
    let path = fixture("bad_char.mfn");
    let output = minifn(&["build", path.to_str().unwrap()]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stderr(&output).trim(),
        "error: 2:7: unexpected character `@`"
    );
}

#[test]
fn build_missing_file() {
    let output = minifn(&["build", "does_not_exist.mfn"]);

    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).starts_with("error: could not read source file"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn run_valid_file() {
    let path = fixture("fact.mfn");
    let output = minifn(&["run", path.to_str().unwrap()]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    // main = let x = fact 5 in print (add x 1)
    // `print` writes 121, then `run` prints main's return value: also 121.
    // Only the last two lines are checked, so parser debug output (TRACE,
    // println!) printed before them doesn't break the test.
    let out = stdout(&output);
    let lines: Vec<&str> = out.trim().lines().collect();
    assert_eq!(lines[lines.len().saturating_sub(2)..], ["121", "121"]);
}

#[test]
fn run_without_main() {
    let path = fixture("no_main.mfn");
    let output = minifn(&["run", path.to_str().unwrap()]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stderr(&output).trim(), "error: no `main` function found");
}

#[test]
fn build_without_path() {
    let output = minifn(&["build"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("missing file path"));
}
