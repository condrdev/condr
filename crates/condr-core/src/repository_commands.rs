//! The commands a repository declares in `condr.toml` at its root (ADR 0084): its
//! worktrees' setup and teardown, and its run configurations (ADR 0088). Condr runs them
//! only once the person approved exactly these commands for this repository.

use std::path::Path;

use crate::RunConfiguration;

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
    /// `[run]`, in the file's order.
    pub run: Vec<RunConfiguration>,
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
        let _editing = editing();
        let (mut document, existed) = load_document(root)?;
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
        save_document(root, &document, existed)
    }

    /// Writes `[run]` as `configurations` in their order, a configuration that only runs
    /// alone as a string and one that may run beside itself as an inline table, so the
    /// order holds (ADR 0088). A kept or `renamed` (old, new) one keeps its comments, a
    /// `[windows.run]` namesake follows its rename or removal, and the rest of the file
    /// stays as written; a file left with nothing in it goes.
    pub fn write_run(
        root: &Path,
        configurations: &[RunConfiguration],
        renamed: &[(String, String)],
    ) -> Result<(), String> {
        let _editing = editing();
        let (mut document, existed) = load_document(root)?;
        let mut run = match document.remove("run") {
            None => toml_edit::Table::new(),
            Some(item) => item
                .into_table()
                .map_err(|_| format!("{COMMANDS_FILE}: run must be a table"))?,
        };
        let previous_name = |name: &str| -> String {
            renamed
                .iter()
                .find(|(_, new)| new == name)
                .map_or(name, |(old, _)| old.as_str())
                .to_owned()
        };
        let mut old = Vec::new();
        let old_names: Vec<String> = run.iter().map(|(name, _)| name.to_owned()).collect();
        for name in old_names.clone() {
            if let Some(entry) = run.remove_entry(&name) {
                old.push(entry);
            }
        }
        for configuration in configurations {
            let previous = previous_name(&configuration.name);
            let kept = old
                .iter()
                .position(|(key, _)| key.get() == previous)
                .map(|index| old.remove(index));
            let mut key = toml_edit::Key::new(configuration.name.as_str());
            let mut value = if configuration.parallel {
                let mut entry = toml_edit::InlineTable::new();
                entry.insert("command", configuration.command.as_str().into());
                entry.insert("parallel", true.into());
                toml_edit::Value::InlineTable(entry)
            } else {
                configuration.command.as_str().into()
            };
            if let Some((old_key, old_item)) = kept {
                *key.leaf_decor_mut() = old_key.leaf_decor().clone();
                if let Some(old_value) = old_item.as_value() {
                    *value.decor_mut() = old_value.decor().clone();
                }
            }
            run.insert_formatted(&key, toml_edit::Item::Value(value));
        }
        if !run.is_empty() {
            document.insert("run", toml_edit::Item::Table(run));
        }
        // What runs on Windows in place of a renamed or removed one follows it; one only
        // Windows has stays.
        let kept: Vec<String> = configurations
            .iter()
            .map(|configuration| previous_name(&configuration.name))
            .collect();
        if let Some(windows_run) = document
            .get_mut("windows")
            .and_then(|windows| windows.get_mut("run"))
            .and_then(toml_edit::Item::as_table_like_mut)
        {
            let names: Vec<String> = windows_run
                .iter()
                .map(|(name, _)| name.to_owned())
                .collect();
            for name in names {
                let Some(item) = windows_run.remove(&name) else {
                    continue;
                };
                if old_names.contains(&name) && !kept.contains(&name) {
                    continue;
                }
                let new = renamed
                    .iter()
                    .find(|(old, _)| *old == name)
                    .map_or(name.as_str(), |(_, new)| new.as_str());
                windows_run.insert(new, item);
            }
        }
        let windows_left = document.get_mut("windows").and_then(|windows| {
            if windows
                .get("run")
                .and_then(toml_edit::Item::as_table_like)
                .is_some_and(|run| run.is_empty())
            {
                windows.as_table_like_mut()?.remove("run");
            }
            Some(windows.as_table_like()?.is_empty())
        });
        if windows_left == Some(true) {
            document.remove("windows");
        }
        save_document(root, &document, existed)
    }

    pub fn parse(text: &str, windows: bool) -> Result<Self, String> {
        let document: toml_edit::DocumentMut = text
            .parse()
            .map_err(|error| format!("{COMMANDS_FILE}: {error}"))?;
        let mut commands = Self::default();
        commands.apply(document.as_table(), "")?;
        if windows && let Some(overrides) = document.get("windows") {
            let overrides = overrides
                .as_table_like()
                .ok_or_else(|| format!("{COMMANDS_FILE}: windows must be a table"))?;
            commands.apply(overrides, "windows.")?;
        }
        Ok(commands)
    }

    fn apply(&mut self, table: &dyn toml_edit::TableLike, prefix: &str) -> Result<(), String> {
        let section = |name: &str| -> Result<Option<&dyn toml_edit::TableLike>, String> {
            table
                .get(name)
                .map(|item| {
                    item.as_table_like()
                        .ok_or_else(|| format!("{COMMANDS_FILE}: {prefix}{name} must be a table"))
                })
                .transpose()
        };
        let text = |table: &dyn toml_edit::TableLike,
                    key: &str,
                    name: &str|
         -> Result<Option<String>, String> {
            table
                .get(key)
                .map(|item| {
                    item.as_str().map(str::to_owned).ok_or_else(|| {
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
            for (name, item) in run.iter() {
                let (command, parallel) = match item.as_table_like() {
                    None => (text(run, name, "run")?.unwrap_or_default(), None),
                    Some(entry) => {
                        let parallel = entry
                            .get("parallel")
                            .map(|item| {
                                item.as_bool().ok_or_else(|| {
                                    format!(
                                        "{COMMANDS_FILE}: {prefix}run.{name}.parallel must be true or false"
                                    )
                                })
                            })
                            .transpose()?;
                        let command =
                            text(entry, "command", &format!("run.{name}"))?.ok_or_else(|| {
                                format!("{COMMANDS_FILE}: {prefix}run.{name} needs a command")
                            })?;
                        (command, parallel)
                    }
                };
                // A Windows override stands in for its namesake's command, in its place.
                match self.run.iter_mut().find(|run| run.name == name) {
                    Some(run) => {
                        run.command = command;
                        run.parallel = parallel.unwrap_or(run.parallel);
                    }
                    None => self.run.push(RunConfiguration {
                        name: name.to_owned(),
                        command,
                        parallel: parallel.unwrap_or_default(),
                    }),
                }
            }
        }
        Ok(())
    }

    /// The run configuration named `name`.
    pub fn run_configuration(&self, name: &str) -> Option<&RunConfiguration> {
        self.run.iter().find(|run| run.name == name)
    }

    /// What approving the setup means: this repository running exactly this setup when
    /// it makes a worktree; `None` when it declares none. The teardown is approved on its
    /// own, where it is shown (ADR 0084, ADR 0085).
    pub fn setup_approval(&self, repository: &Path) -> Option<String> {
        let setup = self.setup.as_deref()?;
        Some(approval_key(repository, &[("setup", setup)]))
    }

    /// What approving the teardown means: this repository running exactly this teardown
    /// before it removes a worktree; `None` when it declares none.
    pub fn teardown_approval(&self, repository: &Path) -> Option<String> {
        let teardown = self.teardown.as_deref()?;
        Some(approval_key(repository, &[("teardown", teardown)]))
    }

    /// What approving `[run] name` means: this repository running exactly that command.
    pub fn run_approval(&self, repository: &Path, name: &str) -> Option<String> {
        let command = &self.run_configuration(name)?.command;
        Some(approval_key(
            repository,
            &[("run", name), ("command", command)],
        ))
    }
}

/// One edit of a `condr.toml` at a time: Settings saves its worktree commands and its run
/// configurations at once, each reading the file before writing it back.
fn editing() -> std::sync::MutexGuard<'static, ()> {
    static EDITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    EDITING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// `root`'s `condr.toml` to edit, empty when there is none, and whether there is one.
fn load_document(root: &Path) -> Result<(toml_edit::DocumentMut, bool), String> {
    let text = match std::fs::read_to_string(root.join(COMMANDS_FILE)) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("cannot read {COMMANDS_FILE}: {error}")),
    };
    let document = text
        .as_deref()
        .unwrap_or_default()
        .parse()
        .map_err(|error| format!("{COMMANDS_FILE}: {error}"))?;
    Ok((document, text.is_some()))
}

/// Writes `document` back; one left with nothing in it removes the file, and none is made
/// for nothing.
fn save_document(
    root: &Path,
    document: &toml_edit::DocumentMut,
    existed: bool,
) -> Result<(), String> {
    let path = root.join(COMMANDS_FILE);
    let written = document.to_string();
    if written.trim().is_empty() {
        return if existed {
            std::fs::remove_file(&path)
                .map_err(|error| format!("cannot remove {COMMANDS_FILE}: {error}"))
        } else {
            Ok(())
        };
    }
    std::fs::write(&path, written).map_err(|error| format!("cannot write {COMMANDS_FILE}: {error}"))
}

/// The SHA-256 of a repository's path and the commands approved there, as hex: the key an
/// approval is kept under, so a changed command asks again.
fn approval_key(repository: &Path, parts: &[(&str, &str)]) -> String {
    use sha2::Digest as _;
    // One repository however it was reached: through a link or not.
    let repository = crate::real_path(repository).unwrap_or_else(|_| repository.to_path_buf());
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
        assert_eq!(unix.run_configuration("dev").unwrap().command, "pnpm dev");
        let windows = RepositoryCommands::parse(text, true).unwrap();
        assert_eq!(
            windows.setup.as_deref(),
            Some("pnpm install --frozen-lockfile")
        );
        assert_eq!(windows.teardown.as_deref(), Some("docker compose down"));
        assert_eq!(
            windows.run_configuration("dev").unwrap().command,
            "pnpm run dev:win"
        );
        assert_eq!(
            windows.run_configuration("test").unwrap().command,
            "pnpm test --watch"
        );

        let repository = Path::new("/src/api");
        let key = unix.setup_approval(repository).unwrap();
        assert_eq!(key.len(), 64);
        assert_ne!(Some(key.clone()), windows.setup_approval(repository));
        assert_ne!(
            Some(key.clone()),
            unix.setup_approval(Path::new("/src/web")),
            "another repository asks again"
        );
        assert_ne!(
            Some(key),
            unix.teardown_approval(repository),
            "the setup and the teardown are approved apart"
        );
        assert_eq!(
            unix.teardown_approval(repository),
            windows.teardown_approval(repository),
            "a teardown without an override is the same everywhere"
        );
        assert_ne!(
            unix.run_approval(repository, "dev"),
            windows.run_approval(repository, "dev")
        );
        assert_eq!(
            RepositoryCommands::default().setup_approval(repository),
            None
        );
        assert_eq!(
            RepositoryCommands::default().teardown_approval(repository),
            None
        );

        let error = RepositoryCommands::parse("[worktree]\nsetup = 1\n", false).unwrap_err();
        assert!(error.contains("worktree.setup must be a string"), "{error}");
    }

    /// A repository reached through a link is the one its approvals were given for.
    #[cfg(unix)]
    #[test]
    fn an_approval_holds_for_a_repository_reached_through_a_link() {
        let root = std::env::temp_dir().join(format!(
            "condr-approval-link-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let repository = root.join("repository");
        let link = root.join("link");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&repository).unwrap();
        std::os::unix::fs::symlink(&repository, &link).unwrap();
        let commands = RepositoryCommands::parse("[worktree]\nsetup = \"make\"\n", false).unwrap();
        assert_eq!(
            commands.setup_approval(&link),
            commands.setup_approval(&repository)
        );
        std::fs::remove_dir_all(&root).unwrap();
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
        assert_eq!(
            declared.run_configuration("dev").unwrap().command,
            "pnpm dev"
        );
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

    /// ADR 0088: `[run]` reads both forms in the file's order, and writing it keeps that
    /// order, each kept one's comments and the Windows namesakes of renamed ones.
    #[test]
    fn run_configurations_keep_their_order_comments_and_windows_namesakes() {
        let root = std::env::temp_dir().join(format!(
            "condr-run-configurations-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join(COMMANDS_FILE);
        std::fs::write(
            &file,
            "# Ours.\n[run]\n# The web server.\nweb = \"pnpm dev\"\nstorybook = { command = \"pnpm sb\", parallel = true }\n\n\
             [run.test]\ncommand = \"pnpm test\"\n\n[windows.run]\nweb = \"pnpm dev:win\"\nlint = \"pnpm lint\"\n",
        )
        .unwrap();
        let commands =
            RepositoryCommands::parse(&std::fs::read_to_string(&file).unwrap(), false).unwrap();
        let run = |name: &str, command: &str, parallel| RunConfiguration {
            name: name.into(),
            command: command.into(),
            parallel,
        };
        assert_eq!(
            commands.run,
            [
                run("web", "pnpm dev", false),
                run("storybook", "pnpm sb", true),
                run("test", "pnpm test", false),
            ]
        );
        let windows =
            RepositoryCommands::parse(&std::fs::read_to_string(&file).unwrap(), true).unwrap();
        assert_eq!(windows.run[0], run("web", "pnpm dev:win", false));
        assert_eq!(windows.run[3], run("lint", "pnpm lint", false));

        // Reordered, one renamed and made parallel, one removed, one added.
        RepositoryCommands::write_run(
            &root,
            &[
                run("test", "pnpm test --watch", false),
                run("app", "pnpm dev\npnpm open", true),
                run("docs", "pnpm docs", false),
            ],
            &[("web".into(), "app".into())],
        )
        .unwrap();
        let written = std::fs::read_to_string(&file).unwrap();
        assert!(written.starts_with("# Ours.\n[run]\n"), "{written}");
        assert!(written.contains("# The web server.\napp = "), "{written}");
        let (declared, _) = RepositoryCommands::read_declared(&root).unwrap();
        assert_eq!(
            declared.run,
            [
                run("test", "pnpm test --watch", false),
                run("app", "pnpm dev\npnpm open", true),
                run("docs", "pnpm docs", false),
            ]
        );
        let windows = RepositoryCommands::parse(&written, true).unwrap();
        assert_eq!(
            windows.run_configuration("app").unwrap().command,
            "pnpm dev:win",
            "the Windows override follows its rename"
        );
        assert_eq!(
            windows.run_configuration("lint").unwrap().command,
            "pnpm lint",
            "one only Windows has stays"
        );
        assert!(!written.contains("pnpm sb"), "a removed one goes");

        std::fs::write(
            &file,
            "[run]\nweb = \"pnpm dev\"\n\n[windows.run]\nweb = \"x\"\n",
        )
        .unwrap();
        RepositoryCommands::write_run(&root, &[], &[]).unwrap();
        assert!(!file.exists(), "a file left with nothing goes");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
