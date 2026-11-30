//! `cargo xtask licenses`: crates/condr-gui/assets/licenses.md, the text Settings > Licenses
//! shows: Condr's own license, the notices for bundled assets, and every Rust crate's
//! license as cargo-about collects it. Needs cargo-about 0.8 (`cargo install cargo-about`),
//! or `CARGO_ABOUT` naming it. Run after adding assets or dependencies.

use crate::Result;
use std::fs;
use std::path::Path;
use std::process::Command;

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
    // The GUI's dependency graph holds every crate either desktop binary ships: condr-gui
    // depends on condr-server, which builds `condr`. The Companion's library (condr-mobile)
    // ships in the phone apps, not here.
    let cargo_about = std::env::var("CARGO_ABOUT").unwrap_or_else(|_| "cargo-about".into());
    // Into a file: on stdout cargo-about adds a newline the file does not end with.
    let about = std::env::temp_dir().join(format!("condr-licenses-{}.md", std::process::id()));
    let status = Command::new(&cargo_about)
        .current_dir(repository)
        .args(["generate", "-m", "crates/condr-gui/Cargo.toml"])
        .args(["-c", "crates/xtask/licenses/about.toml", "-o"])
        .arg(&about)
        .arg("crates/xtask/licenses/template.md.hbs")
        .status()
        .map_err(|error| format!("{cargo_about}: {error}"))?;
    let crates = fs::read_to_string(&about);
    let _ = fs::remove_file(&about);
    if !status.success() {
        return Err(format!("{cargo_about} failed").into());
    }
    text.push_str(&unescape(&crates?));
    // Written only once cargo-about succeeded, so a failure leaves the committed file.
    fs::write(repository.join(OUTPUT), text)?;
    println!("wrote {OUTPUT}");
    Ok(())
}

/// Undoes the HTML escaping cargo-about applies to the template's output; `&amp;` last,
/// so an escaped entity comes back as written.
fn unescape(text: &str) -> String {
    [
        ("&quot;", "\""),
        ("&#x27;", "'"),
        ("&#x3D;", "="),
        ("&#x60;", "`"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&amp;", "&"),
    ]
    .iter()
    .fold(text.to_owned(), |text, (from, to)| text.replace(from, to))
}

#[cfg(test)]
mod tests {
    #[test]
    fn escapes_come_back_as_written() {
        assert_eq!(
            super::unescape("&quot;a&#x27; &lt;b&gt; &amp;lt; &#x3D;&#x60;"),
            "\"a' <b> &lt; =`"
        );
    }
}
