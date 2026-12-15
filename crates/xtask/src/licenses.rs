//! `cargo xtask licenses`: crates/condr-gui/assets/licenses.md, the text Settings > Licenses
//! shows: Condr's own license, the notices for bundled assets, and every Rust crate's
//! license as cargo-about collects it. Needs cargo-about 0.8 (`cargo install cargo-about`),
//! or `CARGO_ABOUT` naming it. Run after adding assets or dependencies.

use crate::Result;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

const OUTPUT: &str = "crates/condr-gui/assets/licenses.md";

/// Text, or the contents of a file under the repository, in the order they appear.
enum Part {
    Line(&'static str),
    File(&'static str),
}
use Part::{File, Line};

const PARTS: &[Part] = &[
    Line("# Licenses"),
    Line(""),
    Line("Condr is licensed under the Apache License 2.0. The notices below cover"),
    Line("the assets and Rust crates it ships with."),
    Line(""),
    Line("## Condr"),
    Line(""),
    File("LICENSE"),
    Line(""),
    Line("## Terminal color schemes"),
    Line(""),
    Line("Copied from iTerm2-Color-Schemes, https://github.com/mbadolato/iTerm2-Color-Schemes."),
    Line("See crates/condr-gui/assets/color_schemes/README.md for the exact upstream commit."),
    Line(""),
    File("crates/condr-gui/assets/color_schemes/LICENSE"),
    Line(""),
    Line("## Terminal font"),
    Line(""),
    Line("JetBrains Mono NL 2.304, https://github.com/JetBrains/JetBrainsMono."),
    Line(""),
    File("crates/condr-gui/assets/fonts/OFL.txt"),
    Line(""),
    Line("## Icons"),
    Line(""),
    Line("Lucide icons, https://lucide.dev."),
    Line(""),
    File("crates/condr-gui/assets/icons/LICENSE-LUCIDE"),
    Line(""),
    Line("Agent marks:"),
    Line(""),
    File("assets/agents/NOTICE"),
    Line(""),
    Line("File and folder icons:"),
    Line(""),
    File("crates/condr-gui/assets/icons/NOTICE-FILE-ICONS"),
    Line(""),
    Line("## Syntax definitions and themes"),
    Line(""),
    File("crates/condr-gui/assets/NOTICE-HIGHLIGHTING"),
    Line(""),
    File("crates/condr-gui/assets/code_themes/NOTICE"),
    Line(""),
    Line("## Terminal core"),
    Line(""),
    File("crates/condr-ghostty-vt/NOTICE"),
    Line(""),
    Line("## Windows console host"),
    Line(""),
    File("crates/condr-server/NOTICE"),
    Line(""),
    Line("## Rust crates"),
    Line(""),
];

pub(crate) fn run(repository: &Path) -> Result {
    let mut text = String::new();
    for part in PARTS {
        match part {
            Line(line) => {
                text.push_str(line);
                text.push('\n');
            }
            File(path) => text.push_str(&fs::read_to_string(repository.join(path))?),
        }
    }
    text.push_str(&crate_licenses(repository)?);
    // Written only once cargo-about succeeded, so a failure leaves the committed file.
    fs::write(repository.join(OUTPUT), text)?;
    println!("wrote {OUTPUT}");
    Ok(())
}

/// The desktop binaries, whose dependency graphs differ: `condr-gui`, and `condr`, the
/// Server and the CLI, with its task store. The Companion's library (condr-mobile) ships
/// in the phone apps, not here.
const BINARIES: [&str; 2] = [
    "crates/condr-gui/Cargo.toml",
    "crates/condr-server/Cargo.toml",
];

/// A license text and the crates of either binary that carry it.
#[derive(Default)]
struct License {
    name: String,
    /// Name, version and link.
    crates: BTreeSet<(String, String, String)>,
}

/// Every crate's license in both binaries, each text once, in cargo-about's order: an
/// overview by how many crates use each license, then the texts by license.
fn crate_licenses(repository: &Path) -> Result<String> {
    let mut texts = BTreeMap::<(String, String), License>::new();
    for manifest in BINARIES {
        let about = cargo_about(repository, manifest)?;
        let field = |value: &Value, key: &str| value[key].as_str().unwrap_or_default().to_owned();
        for license in about["licenses"]
            .as_array()
            .ok_or("cargo-about listed no licenses")?
        {
            let entry = texts
                .entry((field(license, "id"), field(license, "text")))
                .or_default();
            entry.name = field(license, "name");
            for user in license["used_by"].as_array().into_iter().flatten() {
                let krate = &user["crate"];
                let name = field(krate, "name");
                let link = Some(field(krate, "repository"))
                    .filter(|link| !link.is_empty())
                    .unwrap_or_else(|| format!("https://crates.io/crates/{name}"));
                entry.crates.insert((name, field(krate, "version"), link));
            }
        }
    }
    let mut overview = BTreeMap::<&str, (&str, usize)>::new();
    for ((id, _), license) in &texts {
        overview.entry(id).or_insert((&license.name, 0)).1 += license.crates.len();
    }
    let mut overview: Vec<_> = overview.into_iter().collect();
    overview.sort_by_key(|(_, (_, count))| std::cmp::Reverse(*count));

    let mut text = String::from("## Overview of licenses\n\n");
    for (_, (name, count)) in overview {
        writeln!(text, "* {name} ({count})")?;
    }
    text.push_str("\n## License texts\n");
    for ((_, body), license) in &texts {
        write!(text, "\n### {}\n\nUsed by:\n\n", license.name)?;
        for (name, version, link) in &license.crates {
            writeln!(text, "* [{name} {version}]({link})")?;
        }
        write!(text, "\n{body}\n\n{}\n", "-".repeat(80))?;
    }
    Ok(text)
}

/// What cargo-about collects for the binary built by `manifest`.
fn cargo_about(repository: &Path, manifest: &str) -> Result<Value> {
    let cargo_about = std::env::var("CARGO_ABOUT").unwrap_or_else(|_| "cargo-about".into());
    let output = Command::new(&cargo_about)
        .current_dir(repository)
        .args(["generate", "--format", "json", "-m", manifest])
        .args(["-c", "crates/xtask/licenses/about.toml"])
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| format!("{cargo_about}: {error}"))?;
    if !output.status.success() {
        return Err(format!("{cargo_about} failed for {manifest}").into());
    }
    Ok(serde_json::from_slice(&output.stdout)?)
}
