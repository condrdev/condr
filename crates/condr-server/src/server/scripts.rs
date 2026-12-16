//! The commands a repository's `condr.toml` declares (ADR 0084, ADR 0088), each run from a
//! file of its own: a worktree's setup and teardown, a run configuration's command.

use super::*;
use std::path::Path;

/// A declared command in a file of its own under the Server's data directory, named by its
/// text, so neither its lines nor its quotes meet the person's shell.
pub(super) fn write_script(directory: &Path, kind: &str, script: &str) -> io::Result<PathBuf> {
    use sha2::Digest as _;
    let hash = format!("{:x}", sha2::Sha256::digest(script.as_bytes()));
    let extension = if cfg!(windows) { "ps1" } else { "sh" };
    let file = directory.join(format!("{kind}-{}.{extension}", &hash[..16]));
    crate::persistence::create_private_directory(directory)?;
    std::fs::write(&file, script_text(script, cfg!(windows)))?;
    Ok(file)
}

/// The file's text: a PowerShell script starts with a BOM, without which Windows PowerShell
/// reads it in the ANSI code page, and ends as `sh` does, with its last command's failure,
/// where `-File` would exit 0.
fn script_text(script: &str, powershell: bool) -> String {
    if powershell {
        format!(
            "\u{feff}{script}\nif (-not $?) {{ exit $(if ($LASTEXITCODE) {{ $LASTEXITCODE }} else {{ 1 }}) }}\n"
        )
    } else {
        script.to_owned()
    }
}

/// The command as a person would type it, for a Pane Condr could not type into.
pub(super) fn plain_command(file: &Path) -> String {
    let (program, args) = condr_core::script_program(file.to_string_lossy().into_owned());
    std::iter::once(program)
        .chain(args.into_iter().map(|arg| {
            if arg.contains(' ') {
                format!("\"{arg}\"")
            } else {
                arg
            }
        }))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_powershell_script_has_a_bom_and_ends_with_its_last_failure() {
        let text = script_text("npm ci", true);
        assert!(text.starts_with("\u{feff}npm ci\n"));
        assert!(text.ends_with("exit $(if ($LASTEXITCODE) { $LASTEXITCODE } else { 1 }) }\n"));
        assert_eq!(script_text("npm ci", false), "npm ci");
    }
}
