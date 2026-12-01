//! The commands a repository declares in `condr.toml` at its root (ADR 0084): its
//! worktrees' setup and teardown, and the named commands it runs. Condr runs them only
//! once the person approved exactly these commands for this repository.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// The file at a repository's root that declares its commands.
pub const COMMANDS_FILE: &str = "condr.toml";

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct RepositoryCommands {
    /// `[worktree] setup`: run in a new worktree's first Pane before any Agent.
    pub setup: Option<String>,
    /// `[worktree] teardown`: run before a worktree is removed.
    pub teardown: Option<String>,
    /// `[run]`, by name.
    pub run: BTreeMap<String, String>,
}

impl RepositoryCommands {
    /// What `root`'s `condr.toml` declares, `[windows.worktree]` and `[windows.run]`
    /// standing in for their namesakes on Windows; nothing without the file.
    pub fn read(root: &Path) -> Result<Self, String> {
        match std::fs::read_to_string(root.join(COMMANDS_FILE)) {
            Ok(text) => Self::parse(&text, cfg!(windows)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(format!("cannot read {COMMANDS_FILE}: {error}")),
        }
    }

    pub fn parse(text: &str, windows: bool) -> Result<Self, String> {
        let table: toml::Table = text
            .parse()
            .map_err(|error| format!("{COMMANDS_FILE}: {error}"))?;
        let mut commands = Self::default();
        commands.apply(&table, "")?;
        if windows && let Some(overrides) = table.get("windows") {
            let overrides = overrides
                .as_table()
                .ok_or_else(|| format!("{COMMANDS_FILE}: windows must be a table"))?;
            commands.apply(overrides, "windows.")?;
        }
        Ok(commands)
    }

    fn apply(&mut self, table: &toml::Table, prefix: &str) -> Result<(), String> {
        let section = |name: &str| -> Result<Option<&toml::Table>, String> {
            table
                .get(name)
                .map(|value| {
                    value
                        .as_table()
                        .ok_or_else(|| format!("{COMMANDS_FILE}: {prefix}{name} must be a table"))
                })
                .transpose()
        };
        let text = |table: &toml::Table, key: &str, name: &str| -> Result<Option<String>, String> {
            table
                .get(key)
                .map(|value| {
                    value.as_str().map(str::to_owned).ok_or_else(|| {
                        format!("{COMMANDS_FILE}: {prefix}{name}.{key} must be a string")
                    })
                })
                .transpose()
        };
        if let Some(worktree) = section("worktree")? {
            if let Some(setup) = text(worktree, "setup", "worktree")? {
                self.setup = Some(setup);
            }
            if let Some(teardown) = text(worktree, "teardown", "worktree")? {
                self.teardown = Some(teardown);
            }
        }
        if let Some(run) = section("run")? {
            for name in run.keys() {
                let command = text(run, name, "run")?.unwrap_or_default();
                self.run.insert(name.clone(), command);
            }
        }
        Ok(())
    }

    /// What approving the worktree commands means: this repository running exactly this
    /// setup and teardown; `None` when it declares neither.
    pub fn worktree_approval(&self, repository: &Path) -> Option<String> {
        if self.setup.is_none() && self.teardown.is_none() {
            return None;
        }
        Some(approval_key(
            repository,
            &[
                ("setup", self.setup.as_deref().unwrap_or_default()),
                ("teardown", self.teardown.as_deref().unwrap_or_default()),
            ],
        ))
    }

    /// What approving `[run] name` means: this repository running exactly that command.
    pub fn run_approval(&self, repository: &Path, name: &str) -> Option<String> {
        let command = self.run.get(name)?;
        Some(approval_key(
            repository,
            &[("run", name), ("command", command)],
        ))
    }
}

/// The SHA-256 of a repository's path and the commands approved there, as hex: the key an
/// approval is kept under, so a changed command asks again.
fn approval_key(repository: &Path, parts: &[(&str, &str)]) -> String {
    use sha2::Digest as _;
    let mut hash = sha2::Sha256::new();
    hash.update(repository.to_string_lossy().as_bytes());
    for (name, value) in parts {
        hash.update([0]);
        hash.update(name.as_bytes());
        hash.update([0]);
        hash.update(value.as_bytes());
    }
    format!("{:x}", hash.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_overrides_its_namesakes_and_keys_follow_the_commands() {
        let text = r#"
[worktree]
setup = "pnpm install"
teardown = "docker compose down"

[run]
dev = "pnpm dev"
test = "pnpm test --watch"

[windows.worktree]
setup = "pnpm install --frozen-lockfile"

[windows.run]
dev = "pnpm run dev:win"
"#;
        let unix = RepositoryCommands::parse(text, false).unwrap();
        assert_eq!(unix.setup.as_deref(), Some("pnpm install"));
        assert_eq!(unix.teardown.as_deref(), Some("docker compose down"));
        assert_eq!(unix.run["dev"], "pnpm dev");
        let windows = RepositoryCommands::parse(text, true).unwrap();
        assert_eq!(
            windows.setup.as_deref(),
            Some("pnpm install --frozen-lockfile")
        );
        assert_eq!(windows.teardown.as_deref(), Some("docker compose down"));
        assert_eq!(windows.run["dev"], "pnpm run dev:win");
        assert_eq!(windows.run["test"], "pnpm test --watch");

        let repository = Path::new("/src/api");
        let key = unix.worktree_approval(repository).unwrap();
        assert_eq!(key.len(), 64);
        assert_ne!(Some(key.clone()), windows.worktree_approval(repository));
        assert_ne!(
            Some(key),
            unix.worktree_approval(Path::new("/src/web")),
            "another repository asks again"
        );
        assert_ne!(
            unix.run_approval(repository, "dev"),
            windows.run_approval(repository, "dev")
        );
        assert_eq!(
            RepositoryCommands::default().worktree_approval(repository),
            None
        );

        let error = RepositoryCommands::parse("[worktree]\nsetup = 1\n", false).unwrap_err();
        assert!(error.contains("worktree.setup must be a string"), "{error}");
    }
}
