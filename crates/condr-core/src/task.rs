//! Tasks (ADR 0068): work a person writes down before any Agent starts, which a Server
//! keeps and starts. A started Task holds one Workspace; nothing stores a state, since To
//! do, started and archived follow from the fields.

use crate::WorkspaceId;
use std::path::PathBuf;

/// The largest description a Task holds, in bytes.
pub const MAX_TASK_DESCRIPTION_BYTES: usize = 64 * 1024;
/// The longest title, in bytes.
pub const MAX_TASK_TITLE_BYTES: usize = 1024;

/// A Task's id: a UUIDv7 its Server gives it, unique across Devices and ordered by when
/// it was made (ADR 0068). It reads as the hyphenated lowercase form.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct TaskId(uuid::Uuid);

impl TaskId {
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(uuid::Uuid::from_bytes(bytes))
    }

    pub const fn as_bytes(&self) -> &[u8; 16] {
        self.0.as_bytes()
    }

    pub const fn from_uuid(id: uuid::Uuid) -> Self {
        Self(id)
    }

    /// The id whose 128 bits are `value`, for tests and fixtures.
    pub const fn from_u128(value: u128) -> Self {
        Self(uuid::Uuid::from_u128(value))
    }
}

impl std::fmt::Display for TaskId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.hyphenated().fmt(formatter)
    }
}

impl std::str::FromStr for TaskId {
    type Err = uuid::Error;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.parse().map(Self)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Task {
    pub id: TaskId,
    pub title: String,
    /// Plain text; `None` where only the summary travels: the Bootstrap, events and a list.
    pub description: Option<String>,
    /// The root directory of a repository Workspace on the Device.
    pub repository: Option<PathBuf>,
    /// Its place in To do, lowest first.
    pub order: i64,
    pub archived: bool,
    /// The Workspace a started Task holds.
    pub workspace: Option<WorkspaceId>,
    /// A Start of this Task made that Workspace, a new worktree or its folder opened
    /// again, rather than borrowing one already open; archiving it closes the Workspace
    /// by default (ADR 0068). False while it holds none.
    pub made_workspace: bool,
    /// A Start of it is under way. The Server's alone; not stored.
    pub starting: bool,
    /// Where it was last worked.
    pub last: Option<LastPlace>,
}

/// Where a Task was last worked: what Continue opens again.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LastPlace {
    pub path: PathBuf,
    pub branch: Option<String>,
    /// Its Base Branch (ADR 0034).
    pub base_branch: Option<String>,
    /// Condr made it as a Managed Worktree.
    pub managed: bool,
    /// The repository a worktree belongs to.
    pub repository: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskStatus {
    ToDo,
    Starting,
    Started,
    Archived,
}

impl TaskStatus {
    /// As the CLI writes it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ToDo => "todo",
            Self::Starting => "starting",
            Self::Started => "started",
            Self::Archived => "archived",
        }
    }
}

impl Task {
    pub fn status(&self) -> TaskStatus {
        if self.archived {
            TaskStatus::Archived
        } else if self.workspace.is_some() {
            TaskStatus::Started
        } else if self.starting {
            TaskStatus::Starting
        } else {
            TaskStatus::ToDo
        }
    }

    /// Without its description, as the Bootstrap, events and lists carry it.
    pub fn summary(&self) -> Self {
        Self {
            description: None,
            ..self.clone()
        }
    }
}

/// Where a Start runs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StartPlace {
    /// The Task's last place: a Workspace open on it, or the folder opened again.
    Continue,
    /// A new Tab, named after the Task, in this Workspace.
    Workspace(WorkspaceId),
    /// A new Managed Worktree of the Task's repository; `None` takes the default branch.
    /// `start` is where a new branch starts, else the repository's `HEAD` (ADR 0083);
    /// `folder` its folder, else the Server's rule, and `copy_include` copies what
    /// `.worktreeinclude` names (ADR 0087).
    NewWorktree {
        branch: Option<String>,
        start: Option<String>,
        folder: Option<crate::WorktreeFolder>,
        copy_include: bool,
    },
}

/// The branch a New worktree takes by default (ADR 0068): `worktree/<slug>` of the title,
/// as Create Worktree names one, or, for a title with any character outside ASCII,
/// `worktree/<repository slug>-<first 8 hex digits of SHA-256(title)>`.
#[cfg(feature = "runtime")]
pub fn default_task_branch(title: &str, repository: &std::path::Path) -> String {
    if title.is_ascii() {
        return format!(
            "worktree/{}",
            slug(title).unwrap_or_else(|| "change".into())
        );
    }
    use sha2::Digest as _;
    let hash = format!("{:x}", sha2::Sha256::digest(title.as_bytes()));
    let repository = repository
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(slug)
        .unwrap_or_else(|| "repository".into());
    format!("worktree/{repository}-{}", &hash[..8])
}

/// The longest slug a default branch takes, so a long title still names a worktree
/// folder well under a file system's 255-byte limit.
#[cfg(feature = "runtime")]
const MAX_SLUG_CHARACTERS: usize = 60;

#[cfg(feature = "runtime")]
fn slug(text: &str) -> Option<String> {
    let slug = text
        .chars()
        .take(MAX_SLUG_CHARACTERS)
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                character.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>();
    let slug = slug.trim_matches('-');
    (!slug.is_empty()).then(|| slug.to_owned())
}

#[cfg(all(test, feature = "runtime"))]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_default_branch_is_the_title_slug_or_a_hash_of_a_non_ascii_title() {
        let repository = Path::new("/src/API Server");
        assert_eq!(
            default_task_branch("Fix the login bug", repository),
            "worktree/fix-the-login-bug"
        );
        assert_eq!(default_task_branch("!!!", repository), "worktree/change");
        let long = default_task_branch(&"Make it faster ".repeat(40), repository);
        assert_eq!(long.len(), "worktree/".len() + 59, "{long}");
        assert!(!long.ends_with('-'));
        // SHA-256("abc") is ba7816bf…, so a non-ASCII title is checked against the rule
        // with the digest computed the same way.
        use sha2::Digest as _;
        assert_eq!(
            &format!("{:x}", sha2::Sha256::digest(b"abc"))[..8],
            "ba7816bf"
        );
        let branch = default_task_branch("修复输入法", repository);
        let hash = format!("{:x}", sha2::Sha256::digest("修复输入法".as_bytes()));
        assert_eq!(branch, format!("worktree/api-server-{}", &hash[..8]));
        assert_ne!(branch, default_task_branch("Fix 中文 IME bug", repository));
        assert_eq!(
            default_task_branch("中", Path::new("/")),
            default_task_branch("中", Path::new("/x/!!"))
        );
    }

    #[test]
    fn a_status_follows_from_the_fields() {
        let mut task = Task {
            id: TaskId::from_u128(1),
            title: "t".into(),
            description: Some("d".into()),
            repository: None,
            order: 0,
            archived: false,
            workspace: None,
            made_workspace: false,
            starting: false,
            last: None,
        };
        assert_eq!(task.status(), TaskStatus::ToDo);
        task.starting = true;
        assert_eq!(task.status(), TaskStatus::Starting);
        task.workspace = Some(WorkspaceId::from_u64(3));
        assert_eq!(task.status(), TaskStatus::Started);
        task.archived = true;
        assert_eq!(task.status(), TaskStatus::Archived);
        assert_eq!(task.summary().description, None);
    }
}
