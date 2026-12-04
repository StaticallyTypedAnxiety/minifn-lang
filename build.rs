//! Build script: compiles the minifn runtime library
//! (`runtime/minifn_rt.rs`) before the compiler itself is built.
//!
//! The runtime is linked into the programs minifn produces, not into the
//! compiler, so it's built as a separate static library with `rustc`
//! directly. Three things are passed on to the compiler's code as
//! compile-time environment variables (read with `env!` in
//! `src/backend/link.rs`):
//!   - `MINIFN_RT_LIB`: where the library ended up;
//!   - `MINIFN_RT_NATIVE_LIBS`: the system libraries it needs;
//!   - `MINIFN_TARGET`: the target triple, to pick the right linker.

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    let source = "runtime/minifn_rt.rs";
    println!("cargo:rerun-if-changed={}", source);
    println!("cargo:rerun-if-changed=build.rs");

    let rustc = env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    let target = env::var("TARGET").expect("cargo sets TARGET");
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("cargo sets OUT_DIR"));

    let lib_name = if target.contains("msvc") {
        "minifn_rt.lib"
    } else {
        "libminifn_rt.a"
    };
    let lib = out_dir.join(lib_name);

    let output = Command::new(&rustc)
        .args([
            "--crate-type=staticlib",
            "--crate-name=minifn_rt",
            "--edition=2024",
            "-C",
            "opt-level=2",
            "--target",
            &target,
            // Makes rustc list the system libraries a program linking this
            // static library needs (kernel32.lib etc. on Windows).
            "--print",
            "native-static-libs",
            "-o",
        ])
        .arg(&lib)
        .arg(source)
        .output()
        .expect("failed to run rustc to build the runtime");

    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        panic!("building the minifn runtime failed:\n{}", stderr);
    }

    // rustc prints: "note: native-static-libs: kernel32.lib ntdll.lib ..."
    let native_libs = stderr
        .lines()
        .find_map(|line| line.split_once("native-static-libs:"))
        .map(|(_, libs)| libs.trim().to_string())
        .unwrap_or_default();

    println!("cargo:rustc-env=MINIFN_RT_LIB={}", lib.display());
    println!("cargo:rustc-env=MINIFN_RT_NATIVE_LIBS={}", native_libs);
    println!("cargo:rustc-env=MINIFN_TARGET={}", target);
}
