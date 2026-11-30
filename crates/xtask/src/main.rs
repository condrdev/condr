//! Condr's generators, run as `cargo xtask <command>`. Each rewrites files that are
//! committed, so a normal build needs none of their tools or downloads.

mod agent_marks;
mod code_themes;
mod fetch;
mod file_icons;
mod icons;
mod licenses;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

const USAGE: &str = "usage: cargo xtask <command>

  icons         the platform icons, from assets/brand/condr.svg
  licenses      crates/condr-gui/assets/licenses.md, with cargo-about
  agent-marks   the Android app's agent drawables, from assets/agents/
  code-themes   the code themes two-face lacks, from their upstreams
  file-icons    the JetBrains file icons and their associations, from upstream";

fn main() -> ExitCode {
    let run = match std::env::args().nth(1).as_deref() {
        Some("icons") => icons::run,
        Some("licenses") => licenses::run,
        Some("agent-marks") => agent_marks::run,
        Some("code-themes") => code_themes::run,
        Some("file-icons") => file_icons::run,
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    match run(&repository()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The repository's root, two directories above this crate.
fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("crates/xtask sits two levels below the repository")
        .to_path_buf()
}
