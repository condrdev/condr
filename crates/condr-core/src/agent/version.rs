//! Which version of an agent CLI is installed, asked only where a start depends on it
//! (ADR 0115).

use std::path::Path;
use std::time::Duration;

use super::discovery::AgentInstallation;

/// A CLI behind a Node wrapper takes a few hundred milliseconds; one that hangs is
/// started without its flag.
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);

impl AgentInstallation {
    /// Its [`StartFlag`](super::StartFlag), when the installed version knows it. Runs the
    /// CLI's `--version`, and nothing for an Agent without one.
    pub fn start_flag(&self) -> Option<&'static str> {
        let start = self.kind.spec().start_flag?;
        let installed = installed(&self.executable)?;
        (installed >= start.since).then_some(start.flag)
    }
}

fn installed(executable: &Path) -> Option<[u32; 3]> {
    let printed =
        crate::process_tree::output(executable.as_os_str(), &["--version"], VERSION_TIMEOUT)?;
    parse(&printed)
}

/// The first `x.y.z` in what `--version` prints; what follows it, as in `-alpha.1`, is
/// left out.
pub fn parse(printed: &str) -> Option<[u32; 3]> {
    printed.split_whitespace().find_map(|word| {
        let mut numbers = word.trim_start_matches('v').splitn(3, '.').map(|part| {
            let digits = part.find(|c: char| !c.is_ascii_digit());
            part[..digits.unwrap_or(part.len())].parse().ok()
        });
        Some([numbers.next()??, numbers.next()??, numbers.next()??])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_is_read_out_of_what_a_cli_prints() {
        assert_eq!(parse("codex-cli 0.177.4\n"), Some([0, 177, 4]));
        assert_eq!(parse("2.1.358 (Claude Code)"), Some([2, 1, 358]));
        assert_eq!(parse("tool v0.165.0-alpha.2"), Some([0, 165, 0]));
        assert_eq!(parse("codex 0.165"), None);
        assert_eq!(parse(""), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_flag_goes_only_to_a_version_that_knows_it() {
        use crate::AgentKind;
        use std::os::unix::fs::PermissionsExt as _;
        let root = std::env::temp_dir().join(format!("condr-start-flag-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let flag = |kind, script: &str| {
            let executable = root.join("agent");
            // Never written over: a file just written and still open cannot be run.
            let _ = std::fs::remove_file(&executable);
            std::fs::write(&executable, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
            AgentInstallation { kind, executable }.start_flag()
        };
        assert_eq!(
            flag(AgentKind::Codex, "echo codex-cli 0.165.0"),
            Some("--no-daemon")
        );
        assert_eq!(flag(AgentKind::Codex, "echo codex-cli 0.164.9"), None);
        assert_eq!(flag(AgentKind::Codex, "exit 1"), None);
        assert_eq!(flag(AgentKind::Claude, "echo 2.1.358"), None);
        std::fs::remove_dir_all(root).unwrap();
    }
}
