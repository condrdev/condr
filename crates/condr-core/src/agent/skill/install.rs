//! Writing, reading and removing the Skill's copies on this machine (ADR 0105).

use atomicwrites::{AllowOverwrite, AtomicFile};
use std::io::{self, Write as _};
use std::path::Path;

use super::*;

/// The Skill's folder under a skills folder, and its one file.
const DIRECTORY: &str = "condr";
const FILE: &str = "SKILL.md";

/// Performs `action` on `target`'s machine, where `on_path` are the Agents on its PATH,
/// and reports the state afterwards. The CLI runs it locally; the Server runs it for a
/// GUI, whose Agents read their skills where they run.
pub fn run(
    target: &HookTarget,
    on_path: &[AgentKind],
    action: SkillAction,
) -> io::Result<SkillReport> {
    match action {
        SkillAction::Install => {
            install(target, on_path)?;
        }
        SkillAction::Uninstall => {
            for folder in every_folder(target) {
                remove(&folder.join(DIRECTORY))?;
            }
        }
        SkillAction::Status => {}
    }
    Ok(status(target, on_path))
}

/// Brings every copy due to the embedded text while any copy exists, so the Skill
/// follows the `condr` it describes; after an uninstall it writes nothing. Says whether
/// it wrote.
pub fn refresh(target: &HookTarget, on_path: &[AgentKind]) -> io::Result<bool> {
    if !every_folder(target).iter().any(|folder| has_copy(folder)) {
        return Ok(false);
    }
    install(target, on_path)
}

fn install(target: &HookTarget, on_path: &[AgentKind]) -> io::Result<bool> {
    let mut wrote = false;
    for folder in due_folders(target, on_path) {
        wrote |= write_copy(&folder)?;
    }
    Ok(wrote)
}

fn status(target: &HookTarget, on_path: &[AgentKind]) -> SkillReport {
    let state = if !every_folder(target).iter().any(|folder| has_copy(folder)) {
        SkillState::Missing
    } else if due_folders(target, on_path)
        .iter()
        .all(|folder| current(folder))
    {
        SkillState::Installed
    } else {
        SkillState::Outdated
    };
    let agents = on_path
        .iter()
        .map(|&agent| {
            let folder = agent.spec().skills.path(target);
            AgentSkillState {
                agent,
                path: folder.join(DIRECTORY).join(FILE),
                state: if current(&folder) {
                    SkillState::Installed
                } else if has_copy(&folder) {
                    SkillState::Outdated
                } else {
                    SkillState::Missing
                },
            }
        })
        .collect();
    SkillReport { state, agents }
}

/// Where the Skill is due: the shared folder always, and the own folder of each Agent on
/// PATH.
fn due_folders(target: &HookTarget, on_path: &[AgentKind]) -> Vec<PathBuf> {
    let mut folders = vec![SkillsFolder::Shared.path(target)];
    for agent in on_path {
        let folder = agent.spec().skills.path(target);
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    folders
}

/// Every folder a copy may be in, its Agent on PATH or not.
fn every_folder(target: &HookTarget) -> Vec<PathBuf> {
    due_folders(target, &AgentKind::ALL)
}

/// A `SKILL.md` an Agent would read is there, through links too.
fn has_copy(folder: &Path) -> bool {
    folder.join(DIRECTORY).join(FILE).is_file()
}

/// The copy is a real folder and file holding the embedded text: a link `npx skills add`
/// left is replaced, never written through.
fn current(folder: &Path) -> bool {
    let directory = folder.join(DIRECTORY);
    let file = directory.join(FILE);
    is_real(&directory, std::fs::Metadata::is_dir)
        && is_real(&file, std::fs::Metadata::is_file)
        && std::fs::read(&file).is_ok_and(|bytes| bytes == SKILL.as_bytes())
}

/// Says whether `path` itself, not what a link there points to, is `kind`.
fn is_real(path: &Path, kind: fn(&std::fs::Metadata) -> bool) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|metadata| kind(&metadata))
}

/// Writes the embedded text into `folder`'s copy, replacing a link or anything else in
/// its way. Says whether it wrote.
fn write_copy(folder: &Path) -> io::Result<bool> {
    if current(folder) {
        return Ok(false);
    }
    let directory = folder.join(DIRECTORY);
    if !is_real(&directory, std::fs::Metadata::is_dir) {
        remove(&directory)?;
    }
    let file = directory.join(FILE);
    if !is_real(&file, std::fs::Metadata::is_file) {
        remove(&file)?;
    }
    std::fs::create_dir_all(&directory)?;
    AtomicFile::new(&file, AllowOverwrite)
        .write(|out| out.write_all(SKILL.as_bytes()))
        .map_err(io::Error::from)?;
    Ok(true)
}

/// Removes a file, a folder with what it holds, or a link without following it.
fn remove(path: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
        Ok(metadata) if metadata.is_dir() => std::fs::remove_dir_all(path),
        // A link to a folder is removed as a folder on Windows.
        Ok(metadata) if metadata.is_symlink() => {
            std::fs::remove_file(path).or_else(|_| std::fs::remove_dir(path))
        }
        Ok(_) => std::fs::remove_file(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AgentKind::{Claude, CodeBuddy, Codex};
    use SkillState::{Installed, Missing, Outdated};

    fn home() -> (HookTarget, PathBuf) {
        // The clock ticks in microseconds on macOS, so tests started at once also count.
        static STARTED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "condr-skill-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            STARTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        (HookTarget::in_home(&root, String::new()), root)
    }

    fn copy(root: &Path, folder: &str) -> PathBuf {
        root.join(folder).join("condr").join("SKILL.md")
    }

    const SHARED: &str = ".agents/skills";
    const CLAUDE: &str = ".claude/skills";
    const CODEBUDDY: &str = ".codebuddy/skills";

    fn states(report: &SkillReport) -> Vec<(AgentKind, SkillState)> {
        report
            .agents
            .iter()
            .map(|agent| (agent.agent, agent.state))
            .collect()
    }

    #[test]
    fn installs_into_the_shared_folder_and_the_own_folders_of_agents_on_path() {
        let (target, root) = home();
        let status = run(&target, &[Claude, Codex], SkillAction::Status).unwrap();
        assert_eq!(status.state, Missing);
        assert_eq!(states(&status), [(Claude, Missing), (Codex, Missing)]);
        assert!(!root.exists(), "a status wrote");

        // No Agent on PATH: the shared folder still gets it, for Agents installed later.
        let report = run(&target, &[], SkillAction::Install).unwrap();
        assert_eq!(report.state, Installed);
        assert!(report.agents.is_empty());
        assert_eq!(std::fs::read_to_string(copy(&root, SHARED)).unwrap(), SKILL);
        assert!(!root.join(".claude").exists() && !root.join(".codebuddy").exists());

        // Claude Code reads its own folder: due once it is on PATH.
        let report = run(&target, &[Claude, Codex], SkillAction::Status).unwrap();
        assert_eq!(report.state, Outdated);
        assert_eq!(states(&report), [(Claude, Missing), (Codex, Installed)]);
        let report = run(&target, &[Claude, Codex, CodeBuddy], SkillAction::Install).unwrap();
        assert_eq!(report.state, Installed);
        assert_eq!(
            states(&report),
            [
                (Claude, Installed),
                (Codex, Installed),
                (CodeBuddy, Installed)
            ]
        );
        assert_eq!(report.agents[0].path, copy(&root, CLAUDE));
        assert_eq!(report.agents[1].path, copy(&root, SHARED));
        assert_eq!(report.agents[2].path, copy(&root, CODEBUDDY));
        for folder in [CLAUDE, CODEBUDDY] {
            assert_eq!(std::fs::read_to_string(copy(&root, folder)).unwrap(), SKILL);
        }

        // A copy that differs is outdated, there and overall.
        std::fs::write(copy(&root, SHARED), "an older Skill").unwrap();
        let report = run(&target, &[Claude, Codex], SkillAction::Status).unwrap();
        assert_eq!(report.state, Outdated);
        assert_eq!(states(&report), [(Claude, Installed), (Codex, Outdated)]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn uninstall_removes_every_copy_and_refresh_then_writes_nothing() {
        let (target, root) = home();
        run(&target, &[Claude, CodeBuddy], SkillAction::Install).unwrap();
        // Uninstalled with neither on PATH, their copies go too.
        let report = run(&target, &[Codex], SkillAction::Uninstall).unwrap();
        assert_eq!(report.state, Missing);
        assert_eq!(states(&report), [(Codex, Missing)]);
        for folder in [SHARED, CLAUDE, CODEBUDDY] {
            assert!(!copy(&root, folder).parent().unwrap().exists(), "{folder}");
        }
        assert!(!refresh(&target, &[Claude, Codex]).unwrap());
        assert_eq!(
            run(&target, &[Claude], SkillAction::Status).unwrap().state,
            Missing
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn refresh_brings_every_due_copy_to_the_embedded_text_while_one_exists() {
        let (target, root) = home();
        std::fs::create_dir_all(copy(&root, SHARED).parent().unwrap()).unwrap();
        std::fs::write(copy(&root, SHARED), "an older Skill").unwrap();
        assert!(refresh(&target, &[Claude]).unwrap());
        assert_eq!(std::fs::read_to_string(copy(&root, SHARED)).unwrap(), SKILL);
        assert_eq!(std::fs::read_to_string(copy(&root, CLAUDE)).unwrap(), SKILL);
        assert!(!copy(&root, CODEBUDDY).exists(), "CodeBuddy is not on PATH");
        assert!(
            !refresh(&target, &[Claude]).unwrap(),
            "nothing left to write"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    /// What `npx skills add` leaves, a copy in the shared folder linked into Claude Code's,
    /// is replaced by real copies; nothing is written through a link.
    #[cfg(unix)]
    #[test]
    fn a_linked_copy_is_replaced_never_written_through() {
        let (target, root) = home();
        let elsewhere = root.join("elsewhere").join("condr");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("SKILL.md"), SKILL).unwrap();
        std::fs::create_dir_all(root.join(CLAUDE)).unwrap();
        std::os::unix::fs::symlink(&elsewhere, root.join(CLAUDE).join("condr")).unwrap();
        // And a file linked into the shared copy.
        let shared = copy(&root, SHARED);
        std::fs::create_dir_all(shared.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(elsewhere.join("SKILL.md"), &shared).unwrap();

        let report = run(&target, &[Claude], SkillAction::Status).unwrap();
        assert_eq!(report.state, Outdated, "a link is not a copy Condr wrote");
        assert_eq!(states(&report), [(Claude, Outdated)]);

        std::fs::write(elsewhere.join("SKILL.md"), "someone else's").unwrap();
        let report = run(&target, &[Claude], SkillAction::Install).unwrap();
        assert_eq!(report.state, Installed);
        for path in [copy(&root, CLAUDE), shared] {
            let metadata = std::fs::symlink_metadata(&path).unwrap();
            assert!(metadata.is_file(), "{path:?}");
            let directory = std::fs::symlink_metadata(path.parent().unwrap()).unwrap();
            assert!(directory.is_dir(), "{path:?}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), SKILL);
        }
        assert_eq!(
            std::fs::read_to_string(elsewhere.join("SKILL.md")).unwrap(),
            "someone else's"
        );

        // Uninstalling a link removes the link, not what it points to.
        std::fs::remove_dir_all(root.join(CLAUDE).join("condr")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, root.join(CLAUDE).join("condr")).unwrap();
        run(&target, &[], SkillAction::Uninstall).unwrap();
        assert!(std::fs::symlink_metadata(root.join(CLAUDE).join("condr")).is_err());
        assert!(elsewhere.join("SKILL.md").exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}
