//! Linking: object file + runtime library -> executable.
//!
//! The object file from `object.rs` has holes: calls to `minifn_rt_print`
//! with no address, and no program entry point. The runtime library
//! (`runtime/minifn_rt.rs`, compiled by `build.rs`) provides both. The
//! system linker reads the two, matches symbols up, fills in the holes and
//! writes the `.exe`.

use std::path::Path;
use std::process::Command;

use crate::common::error::LinkError;

/// The runtime library `build.rs` compiled (`minifn_rt.lib` on Windows).
///
/// The path points into Cargo's `target` folder, so the compiler has to be
/// run from the build that made it (`cargo run`, `cargo test`). Embedding the
/// library in the binary would remove that limit.
pub const RUNTIME_LIB: &str = env!("MINIFN_RT_LIB");

/// System libraries the runtime needs (it's Rust, so it uses Rust's standard
/// library, which uses e.g. `kernel32` on Windows). `rustc` printed this list
/// when `build.rs` compiled the runtime.
const RUNTIME_NATIVE_LIBS: &str = env!("MINIFN_RT_NATIVE_LIBS");

/// The target the compiler was built for, e.g. `x86_64-pc-windows-msvc`.
const TARGET: &str = env!("MINIFN_TARGET");

fn is_msvc() -> bool {
    TARGET.contains("msvc")
}

/// Link `object` with the runtime into the executable `exe`.
pub fn link_executable(object: &Path, exe: &Path) -> Result<(), LinkError> {
    let mut cmd = linker_command()?;
    if is_msvc() {
        // link.exe /OUT:fact.exe fact.obj minifn_rt.lib kernel32.lib ...
        cmd.arg("/NOLOGO")
            .arg(format!("/OUT:{}", exe.display()))
            .arg(object)
            .arg(RUNTIME_LIB)
            .args(RUNTIME_NATIVE_LIBS.split_whitespace())
            .arg("/SUBSYSTEM:CONSOLE");
    } else {
        // cc fact.o libminifn_rt.a -lc ... -o fact
        cmd.arg(object)
            .arg(RUNTIME_LIB)
            .args(RUNTIME_NATIVE_LIBS.split_whitespace())
            .arg("-o")
            .arg(exe);
    }

    let output = cmd.output().map_err(LinkError::Spawn)?;
    if !output.status.success() {
        // link.exe reports errors on stdout, cc on stderr: keep both.
        let mut message = String::from_utf8_lossy(&output.stdout).into_owned();
        message.push_str(&String::from_utf8_lossy(&output.stderr));
        return Err(LinkError::Failed(message.trim().to_string()));
    }
    Ok(())
}

/// Find the system linker.
///
/// MSVC's `link.exe` isn't on the normal `PATH` (only in a "Developer
/// PowerShell for VS"). The `cc` crate knows how to find it through the
/// Visual Studio installation, and sets up the environment (library paths
/// for the Windows SDK and C runtime) so it can find `kernel32.lib` & co.
fn linker_command() -> Result<Command, LinkError> {
    if is_msvc() {
        cc::windows_registry::find_tool(TARGET, "link.exe")
            .map(|tool| tool.to_command())
            .ok_or(LinkError::LinkerNotFound)
    } else {
        // On Linux/macOS the C compiler driver runs the linker for us and
        // already knows where the C runtime is.
        Ok(Command::new("cc"))
    }
}
