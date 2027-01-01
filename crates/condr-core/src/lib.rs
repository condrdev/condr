// Without `runtime`, the code the PTY, hook and Git paths share with the protocol has no
// caller left in this crate.
#![cfg_attr(not(feature = "runtime"), allow(dead_code))]

mod agent;
pub mod chat;
mod clone;
#[cfg(feature = "runtime")]
mod config;
mod files;
mod git;
#[cfg(feature = "runtime")]
mod machine;
mod network;
#[cfg(feature = "runtime")]
mod paths;
#[cfg(feature = "runtime")]
mod process_tree;
pub mod protocol;
#[cfg(feature = "runtime")]
mod repository_commands;
mod session;
mod task;
mod team;
mod terminal;
#[cfg(feature = "runtime")]
pub mod update;
pub mod uri;

pub use agent::{
    AcpChild, AcpExtensions, AcpSpec, AcpSuggests, AgentAlert, AgentDetector, AgentDisplayState,
    AgentEvent, AgentEventKind, AgentKind, AgentPublish, AgentResume, AgentSnapshot, AgentSpec,
    AgentState, AgentSupport, BlockedKind, ChatInterface, ChatProtocol, ChatSpec, InitialPrompt,
    ProcessProbeResult, ProgramState, ProgramStatus, TrustedFolders, bound_detail,
    discovery as agent_discovery, hook as agent_hook, hooks as agent_hooks, skill as agent_skill,
};
#[cfg(feature = "runtime")]
pub use agent::{
    ProcessIdentity, ProcessInfo, end_left_behind, identify_agent_among, identify_agent_process,
    parse_version, shared_server_runs,
};
pub use clone::{
    DirectoryNameError, MAX_CLONE_URL_BYTES, clone_directory_name, is_absolute_path,
    validate_clone_url, validate_directory_name,
};
#[cfg(feature = "runtime")]
pub use condr_ghostty_vt::codepoint_width;
#[cfg(feature = "runtime")]
pub use config::{config_path, read_config_text, read_config_value, update_config_values};
pub use files::{
    BrowsedDirectory, DirectoryEntry, DirectoryListing, FileContent, FileKind, FileMutation,
    FileMutationResult, MAX_DIFF_BYTES, MAX_DIRECTORY_ENTRIES, MAX_FILE_BYTES, absolute_path,
    create_transfer_temp, file_version, is_image, is_transfer_temp, local_name, place_transfer,
    valid_directory_path, valid_local_name,
};
#[cfg(feature = "runtime")]
pub use files::{
    DROPS_DIRECTORY, TransferRefusal, Upload, begin_drop, begin_upload, browse_directory,
    list_directory, mutate_file, open_download, read_file,
};
pub use git::{
    CommitDetails, CommitPerson, CommitSummary, DiffHunk, DiffLine, DiffLineKind, FileDiff,
    FileDiffContent, GIT_LOG_PAGE, GitBranches, GitChangeEntry, GitChangeStatus, GitChanges,
    GitDiffStat, GitLog, GitRef, GitUpstream, LinkedWorktree, LogFilter, LogStart, MAX_GIT_CHANGES,
    OldFile, WorktreeFolder, WorktreeSetup, clean_branch_name,
};
#[cfg(feature = "runtime")]
pub use git::{
    GitBase, GitError, GitFingerprint, GitRepository, RemovalBlockers, branch_is_checked_out,
    create_worktree, create_worktree_at, delete_branch_at, discover_repository, list_files,
    open_worktree, real_path, remove_worktree, text_hunks, validate_worktree_removal,
    workspace_repositories, worktree_destination, worktree_folder_name,
};
#[cfg(feature = "runtime")]
pub use git::{INCLUDE_FILE, IncludeReport, read_include_file, write_include_file};
#[cfg(feature = "runtime")]
pub use machine::machine_status;
pub use network::{ProxyMode, ProxySetting, check_proxy_url};
#[cfg(feature = "runtime")]
pub use paths::{
    config_directory, data_directory, log_directory, runtime_directory, state_directory,
};
#[cfg(feature = "runtime")]
pub use process_tree::ProcessTree;
#[cfg(all(unix, feature = "runtime"))]
pub use process_tree::without_terminal;
pub use protocol::RunConfiguration;
#[cfg(feature = "runtime")]
pub use repository_commands::{COMMANDS_FILE, RepositoryCommands, commands_root};
pub use session::{
    ChatContent, CloseOutcome, ForkPoint, Pane, PaneContent, PaneDirection, PaneId, PaneLayout,
    PaneRect, Session, SessionSnapshot, SnapshotError, SplitDirection, Tab, TabId, Viewer,
    ViewerKind, Workspace, WorkspaceId, WorktreeAssociation, valid_diff_path,
};
#[cfg(feature = "runtime")]
pub use task::default_task_branch;
pub use task::{
    LastPlace, MAX_TASK_DESCRIPTION_BYTES, MAX_TASK_TITLE_BYTES, StartPlace, Task, TaskId,
    TaskStatus,
};
pub use team::{
    DEFAULT_TEAM_MEMBERS, Delivery, DeliveryState, MAX_ROLE_NAME_BYTES, MAX_ROLE_PROMPT_BYTES,
    MAX_TEAM_DESCRIPTION_BYTES, MAX_TEAM_MEMBERS, MAX_TEAM_MESSAGE_BYTES, MAX_TEAM_NAME_BYTES,
    MAX_TEAM_ROLES, MemberRecord, MemberStatus, Role, RunAction, RunTarget, Team, TeamId,
    TeamLogEntry, TeamLogEvent, TeamLogUpdate, TeamMessage, TeamRunId, TeamRunRecord,
    TeamRunStatus, can_join_team, valid_role_name,
};
pub use terminal::{
    CELL_BLINK, CELL_BOLD, CELL_FAINT, CELL_INVERSE, CELL_INVISIBLE, CELL_ITALIC, CELL_OVERLINE,
    CELL_SPACER_HEAD, CELL_SPACER_TAIL, CELL_STRIKETHROUGH, CELL_UNDERLINE, CELL_UNDERLINE_CURLY,
    CELL_UNDERLINE_DASHED, CELL_UNDERLINE_DOTTED, CELL_UNDERLINE_DOUBLE, CELL_UNDERLINE_SINGLE,
    CELL_WIDE, CELL_WIDTH, CELL_WRAPPED, DEFAULT_ANSI_COLORS, DEFAULT_BACKGROUND_COLOR,
    DEFAULT_CURSOR_COLOR, DEFAULT_FOREGROUND_COLOR, DETECTED_LINK_FLAG, TerminalCell,
    TerminalCellRun, TerminalColor, TerminalColors, TerminalCommand, TerminalCursor,
    TerminalCursorShape, TerminalFrameError, TerminalHyperlinkBudget, TerminalImageKey,
    TerminalImageLayer, TerminalImagePlacement, TerminalKey, TerminalKeyEventKind,
    TerminalModifiers, TerminalMouseButton, TerminalMouseEvent, TerminalMousePosition,
    TerminalMouseTracking, TerminalMouseWheel, TerminalPosition, TerminalProgress,
    TerminalProgressState, TerminalScroll, TerminalSearch, TerminalSearchStep, TerminalSelection,
    TerminalSelectionUnit, TerminalSide, TerminalSize, TerminalUpdate, TerminalView,
    TerminalViewDelta, TerminalViewFrame, default_indexed_color,
};
#[cfg(feature = "runtime")]
pub use terminal::{
    CURSOR_POSITION_SETTLE, CommandBuilder, FinishedCommand, LONG_COMMAND, PaneEnvironment,
    ShellError, ShellReadiness, ShellRuns, TERMINAL_IDLE_CHECK, TerminalAgentProbe,
    TerminalCwdProbe, TerminalImage, TerminalLaunchProbe, TerminalNoticeBatch, TerminalNoticeProbe,
    TerminalNotification, TerminalRuntime, TerminalViewSource, clone_command,
    default_shell_program, install_shell_integration, join_command, parse_command, parse_shell,
    script_command, script_program,
};

pub const APP_NAME: &str = "Condr";

/// What this binary is: the crate version, and the commit CI built it from when it did
/// (`CONDR_BUILD_COMMIT` at compile time, shortened to twelve characters; a local
/// `cargo build` has none). Every Condr crate shares the workspace version, so one value
/// names the whole build, as `<semver>[+<commit>]` (ADR 0027).
pub fn build_identity() -> &'static str {
    static IDENTITY: std::sync::LazyLock<String> =
        std::sync::LazyLock::new(|| match option_env!("CONDR_BUILD_COMMIT") {
            Some(commit) if !commit.is_empty() => {
                let short = commit.get(..12).unwrap_or(commit);
                format!("{}+{short}", env!("CARGO_PKG_VERSION"))
            }
            _ => env!("CARGO_PKG_VERSION").to_string(),
        });
    &IDENTITY
}

/// Whether CI published this build as a nightly: it sets `CONDR_RELEASE` to `0` for a
/// nightly and `1` for a `v*` release; a local build has neither and counts as stable.
pub fn is_nightly() -> bool {
    option_env!("CONDR_RELEASE") == Some("0")
}

/// What `--version` prints after the program name: the [`build_identity`], and
/// `(nightly)` after a nightly's. Only for people; the handshake carries the identity.
pub fn version_text() -> &'static str {
    static TEXT: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        if is_nightly() {
            format!("{} (nightly)", build_identity())
        } else {
            build_identity().to_owned()
        }
    });
    &TEXT
}

/// How another Condr's [`build_identity`] relates to this one's.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BuildComparison {
    Same,
    /// The other build's version is lower.
    OtherOlder,
    /// The other build's version is higher.
    OtherNewer,
    /// Same version, different commit: two nightlies, or a release beside a dev build.
    /// Commits have no order, so neither side is called old.
    DifferentCommit,
}

pub fn compare_builds(this: &str, other: &str) -> BuildComparison {
    if this == other {
        return BuildComparison::Same;
    }
    let version = |identity: &str| -> Option<(u64, u64, u64)> {
        let mut parts = identity.split('+').next()?.split('.');
        let mut next = || parts.next()?.parse().ok();
        Some((next()?, next()?, next()?))
    };
    match (version(this), version(other)) {
        (Some(this), Some(other)) if other < this => BuildComparison::OtherOlder,
        (Some(this), Some(other)) if other > this => BuildComparison::OtherNewer,
        _ => BuildComparison::DifferentCommit,
    }
}

#[cfg(test)]
mod build_identity_tests {
    use super::*;

    #[test]
    fn builds_compare_by_version_then_commit() {
        assert_eq!(compare_builds("0.2.0", "0.2.0"), BuildComparison::Same);
        assert_eq!(
            compare_builds("0.2.0", "0.1.9"),
            BuildComparison::OtherOlder
        );
        assert_eq!(
            compare_builds("0.2.0", "0.10.0"),
            BuildComparison::OtherNewer
        );
        assert_eq!(
            compare_builds("0.2.0+aaaaaaaaaaaa", "0.2.0+bbbbbbbbbbbb"),
            BuildComparison::DifferentCommit
        );
        assert_eq!(
            compare_builds("0.2.0", "0.2.0+abc"),
            BuildComparison::DifferentCommit
        );
        assert_eq!(
            compare_builds("0.2.0", "garbage"),
            BuildComparison::DifferentCommit
        );
    }
}
