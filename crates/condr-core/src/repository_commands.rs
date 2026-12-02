//! The commands a repository declares in `condr.toml` at its root (ADR 0084): its
//! worktrees' setup and teardown, and the named commands it runs. Condr runs them only
//! once the person approved exactly these commands for this repository.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// The file at a repository's root that declares its commands.
pub const COMMANDS_FILE: &str = "condr.toml";

/// Where the `condr.toml` and `.worktreeinclude` a Workspace on `root` follows are, and
/// the path approvals are kept under: the root of the repository `root` is in, else `root`
/// itself (ADR 0086).
pub fn commands_root(root: &Path) -> std::path::PathBuf {
    crate::discover_repository(root).ok().flatten().map_or_else(
        || root.to_path_buf(),
        |repository| repository.root().to_path_buf(),
    )
}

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

    /// What `root`'s `condr.toml` says as written, without its Windows overrides, and
    /// whether it has any: what Repository Settings edits (ADR 0086).
    pub fn read_declared(root: &Path) -> Result<(Self, bool), String> {
        let text = match std::fs::read_to_string(root.join(COMMANDS_FILE)) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok((Self::default(), false));
            }
            Err(error) => return Err(format!("cannot read {COMMANDS_FILE}: {error}")),
        };
        let overrides = text
            .parse::<toml::Table>()
            .is_ok_and(|table| table.contains_key("windows"));
        Ok((Self::parse(&text, false)?, overrides))
    }

    /// Writes `[worktree] setup` and `teardown` into `root`'s `condr.toml`, an empty one
    /// removing its key, and keeps everything else as written: comments, order, `[run]` and
    /// the Windows overrides (ADR 0086). A file left with nothing in it is removed, and none
    /// is made for nothing.
    pub fn write_worktree(
        root: &Path,
        setup: Option<&str>,
        teardown: Option<&str>,
    ) -> Result<(), String> {
        let path = root.join(COMMANDS_FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(format!("cannot read {COMMANDS_FILE}: {error}")),
        };
        let mut document: toml_edit::DocumentMut = text
            .as_deref()
            .unwrap_or_default()
            .parse()
            .map_err(|error| format!("{COMMANDS_FILE}: {error}"))?;
        let worktree = document
            .entry("worktree")
            .or_insert(toml_edit::table())
            .as_table_like_mut()
            .ok_or_else(|| format!("{COMMANDS_FILE}: worktree must be a table"))?;
        for (key, command) in [("setup", setup), ("teardown", teardown)] {
            match command.filter(|command| !command.trim().is_empty()) {
                Some(command) => {
                    worktree.insert(key, toml_edit::value(command));
                }
                None => {
                    worktree.remove(key);
                }
            }
        }
        if worktree.is_empty() {
            document.remove("worktree");
        }
        let written = document.to_string();
        if written.trim().is_empty() {
            return match text {
                Some(_) => std::fs::remove_file(&path)
                    .map_err(|error| format!("cannot remove {COMMANDS_FILE}: {error}")),
                None => Ok(()),
            };
        }
        std::fs::write(&path, written)
            .map_err(|error| format!("cannot write {COMMANDS_FILE}: {error}"))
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

    /// ADR 0086: Repository Settings writes the worktree's commands and leaves the rest of
    /// the file as written; a file with nothing left goes, and nothing makes no file.
    #[test]
    fn writing_the_worktree_commands_keeps_the_rest_of_the_file() {
        let root = std::env::temp_dir().join(format!(
            "condr-repository-commands-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join(COMMANDS_FILE);
        let _ = std::fs::remove_file(&file);

        RepositoryCommands::write_worktree(&root, Some("  "), None).unwrap();
        assert!(!file.exists(), "nothing makes no file");

        std::fs::write(
            &file,
            "# Shared with the team.\n[run]\ndev = \"pnpm dev\" # the server\n\n[windows.worktree]\nsetup = \"pnpm i\"\n",
        )
        .unwrap();
        RepositoryCommands::write_worktree(
            &root,
            Some("pnpm install\ncp \"$CONDR_REPOSITORY_ROOT/.env\" ."),
            Some("docker compose down"),
        )
        .unwrap();
        let written = std::fs::read_to_string(&file).unwrap();
        assert!(
            written
                .starts_with("# Shared with the team.\n[run]\ndev = \"pnpm dev\" # the server\n"),
            "{written}"
        );
        let (declared, overrides) = RepositoryCommands::read_declared(&root).unwrap();
        assert!(overrides);
        assert_eq!(
            declared.setup.as_deref(),
            Some("pnpm install\ncp \"$CONDR_REPOSITORY_ROOT/.env\" .")
        );
        assert_eq!(declared.teardown.as_deref(), Some("docker compose down"));
        assert_eq!(declared.run["dev"], "pnpm dev");
        assert_eq!(
            RepositoryCommands::parse(&written, true)
                .unwrap()
                .setup
                .as_deref(),
            Some("pnpm i"),
            "the Windows override stays"
        );

        RepositoryCommands::write_worktree(&root, None, Some("make stop")).unwrap();
        let (declared, _) = RepositoryCommands::read_declared(&root).unwrap();
        assert_eq!(declared.setup, None);
        assert_eq!(declared.teardown.as_deref(), Some("make stop"));

        std::fs::write(&file, "[worktree]\nsetup = \"x\"\n").unwrap();
        RepositoryCommands::write_worktree(&root, None, None).unwrap();
        assert!(!file.exists(), "a file left with nothing goes");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
