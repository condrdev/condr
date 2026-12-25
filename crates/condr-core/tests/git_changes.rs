//! The working-tree change list and per-file diffs, against `HEAD` (ADR 0017) and against a
//! base (ADR 0034), in repositories the `git` CLI builds, since that is what every user's
//! repository was built with.

use std::fs;
use std::path::{Path, PathBuf};

use relative_path::RelativePath;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use condr_core::{
    DiffLineKind, FileDiffContent, GitChangeStatus, GitDiffStat, LogFilter, LogStart,
    MAX_DIFF_BYTES, OldFile, discover_repository, workspace_repositories,
};

static NEXT_REPO: AtomicU64 = AtomicU64::new(0);

/// A test's directory under the system's temp directory, removed when dropped, a failed
/// test's too. Made first in a test, it goes last, after every repository handle on it.
struct Scratch(PathBuf);

impl std::ops::Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Scratch {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        remove_test_directory(&self.0);
    }
}

/// Removes a test's directory, a repository's included. Windows refuses to delete a file
/// that is open or read-only, as Git makes every object, where the file system cannot
/// delete the POSIX way, so it clears read-only and tries again before saying what stays.
fn remove_test_directory(path: &Path) {
    for attempt in 1..=5 {
        match fs::remove_dir_all(path) {
            Ok(()) => return,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(error) if attempt == 5 => {
                eprintln!("could not remove {}: {error}", path.display());
            }
            Err(_) => {
                clear_read_only(path);
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }
}

#[cfg(windows)]
fn clear_read_only(directory: &Path) {
    for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
        let path = entry.path();
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.is_dir() {
            clear_read_only(&path);
        } else if metadata.is_file() && metadata.permissions().readonly() {
            let mut permissions = metadata.permissions();
            // Windows clears the attribute; Unix, where this would open the file to all, never runs it.
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            let _ = fs::set_permissions(&path, permissions);
        }
    }
}

#[cfg(not(windows))]
fn clear_read_only(_: &Path) {}

fn scratch_repository(name: &str) -> Scratch {
    let root = std::env::temp_dir().join(format!(
        "condr-git-changes-{name}-{}-{}",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    remove_test_directory(&root);
    init_repository(&root);
    Scratch(root)
}

fn init_repository(root: &Path) {
    fs::create_dir_all(root).unwrap();
    let root = root.to_path_buf();
    git(&root, ["init", "-q", "-b", "main"]);
    git(&root, ["config", "user.email", "condr@example.com"]);
    git(&root, ["config", "user.name", "Condr"]);
    git(&root, ["config", "commit.gpgsign", "false"]);
    // Git for Windows turns this on system-wide; a checkout's line breaks are the test's.
    git(&root, ["config", "core.autocrlf", "false"]);
}

fn git<const N: usize>(cwd: &Path, args: [&str; N]) {
    let output = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn commit_file(root: &Path, path: &str, content: &str) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, content).unwrap();
    git(root, ["add", path]);
    git(root, ["commit", "-q", "-m", &format!("add {path}")]);
}

#[test]
fn changes_fold_index_and_worktree_into_one_status_per_path() {
    let root = scratch_repository("status");
    commit_file(&root, "kept.txt", "same\n");
    commit_file(&root, "edited.txt", "one\ntwo\nthree\n");
    commit_file(&root, "gone.txt", "bye\n");
    commit_file(&root, "moved/old.txt", "moving\ncontent\n");
    commit_file(&root, "staged-then-edited.txt", "a\n");
    fs::write(root.join("edited.txt"), "one\n2\nthree\nfour\n").unwrap();
    fs::remove_file(root.join("gone.txt")).unwrap();
    git(&root, ["mv", "moved/old.txt", "moved/new.txt"]);
    fs::write(root.join("brand-new.txt"), "fresh\nfile\n").unwrap();
    fs::write(root.join("staged.txt"), "staged\n").unwrap();
    git(&root, ["add", "staged.txt"]);
    fs::write(root.join("staged-then-edited.txt"), "a\nb\n").unwrap();
    git(&root, ["add", "staged-then-edited.txt"]);
    fs::write(root.join("staged-then-edited.txt"), "a\nb\nc\n").unwrap();
    fs::write(root.join("ignored.log"), "noise\n").unwrap();
    fs::write(root.join(".gitignore"), "*.log\n").unwrap();

    let repository = discover_repository(&root).unwrap().unwrap();
    let changes = repository.changes(None).unwrap().0;

    assert!(!changes.truncated);
    let summary: Vec<(String, Option<String>, GitChangeStatus)> = changes
        .entries
        .iter()
        .map(|entry| {
            (
                entry.path.to_string(),
                entry.old_path.as_ref().map(|old| old.to_string()),
                entry.status,
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            (".gitignore".to_string(), None, GitChangeStatus::Untracked),
            (
                "brand-new.txt".to_string(),
                None,
                GitChangeStatus::Untracked
            ),
            ("edited.txt".to_string(), None, GitChangeStatus::Modified),
            ("gone.txt".to_string(), None, GitChangeStatus::Deleted),
            (
                "moved/new.txt".to_string(),
                Some("moved/old.txt".to_string()),
                GitChangeStatus::Renamed
            ),
            (
                "staged-then-edited.txt".to_string(),
                None,
                GitChangeStatus::Modified
            ),
            ("staged.txt".to_string(), None, GitChangeStatus::Added),
        ],
        "sorted by path, the ignored file absent, and the kept file absent"
    );
    let stat = |path: &str| {
        changes
            .entries
            .iter()
            .find(|entry| entry.path == path)
            .unwrap()
            .stat
    };
    assert_eq!(
        stat("edited.txt"),
        Some(GitDiffStat {
            added: 2,
            deleted: 1
        })
    );
    assert_eq!(
        stat("gone.txt"),
        Some(GitDiffStat {
            added: 0,
            deleted: 1
        })
    );
    assert_eq!(
        stat("brand-new.txt"),
        Some(GitDiffStat {
            added: 2,
            deleted: 0
        }),
        "an untracked file counts as wholly added"
    );
    assert_eq!(
        stat("staged.txt"),
        Some(GitDiffStat {
            added: 1,
            deleted: 0
        })
    );
    assert_eq!(
        stat("staged-then-edited.txt"),
        Some(GitDiffStat {
            added: 2,
            deleted: 0
        }),
        "the working tree is compared to HEAD, not to the index"
    );
    assert_eq!(
        stat("moved/new.txt"),
        Some(GitDiffStat {
            added: 0,
            deleted: 0
        }),
        "a pure rename changes no lines"
    );

    assert!(
        repository.ignores_all([Path::new("ignored.log"), Path::new("build.log")]),
        "paths the ignore rules cover cannot change the status"
    );
    assert!(!repository.ignores_all([Path::new("ignored.log"), Path::new("edited.txt")]));
    assert!(!repository.ignores_all(Vec::<PathBuf>::new()));
}

#[test]
fn file_diff_numbers_every_line_and_flags_binary_and_oversized_files() {
    let root = scratch_repository("diff");
    commit_file(&root, "notes.txt", "alpha\nbeta\ngamma\ndelta\n");
    commit_file(&root, "image.bin", "\0\u{1}\u{2}binary\0");
    fs::write(
        root.join("notes.txt"),
        "alpha\nBETA\ngamma\ndelta\nepsilon\n",
    )
    .unwrap();
    fs::write(root.join("image.bin"), b"\0\x01\x02changed\0").unwrap();
    fs::write(root.join("huge.txt"), "x\n".repeat(600_000)).unwrap();
    fs::write(root.join("fresh.txt"), "new\n").unwrap();

    let repository = discover_repository(&root).unwrap().unwrap();

    let notes = repository
        .file_diff(RelativePath::new("notes.txt"), None, None, false)
        .unwrap();
    let FileDiffContent::Text { hunks } = &notes.content else {
        panic!("a text file diffs as text: {notes:?}");
    };
    assert_eq!(hunks.len(), 1);
    let hunk = &hunks[0];
    assert_eq!(
        (
            hunk.old_start,
            hunk.old_lines,
            hunk.new_start,
            hunk.new_lines
        ),
        (1, 4, 1, 5)
    );
    let lines: Vec<(DiffLineKind, Option<u32>, Option<u32>, &str)> = hunk
        .lines
        .iter()
        .map(|line| {
            (
                line.kind,
                line.old_number,
                line.new_number,
                line.text.as_str(),
            )
        })
        .collect();
    assert_eq!(
        lines,
        [
            (DiffLineKind::Context, Some(1), Some(1), "alpha"),
            (DiffLineKind::Removed, Some(2), None, "beta"),
            (DiffLineKind::Added, None, Some(2), "BETA"),
            (DiffLineKind::Context, Some(3), Some(3), "gamma"),
            (DiffLineKind::Context, Some(4), Some(4), "delta"),
            (DiffLineKind::Added, None, Some(5), "epsilon"),
        ]
    );

    let fresh = repository
        .file_diff(RelativePath::new("fresh.txt"), None, None, false)
        .unwrap();
    let FileDiffContent::Text { hunks } = &fresh.content else {
        panic!("an untracked file diffs against nothing: {fresh:?}");
    };
    assert_eq!(hunks.len(), 1);
    assert_eq!(hunks[0].lines[0].kind, DiffLineKind::Added);
    assert_eq!(hunks[0].lines[0].new_number, Some(1));

    assert_eq!(
        repository
            .file_diff(RelativePath::new("image.bin"), None, None, false)
            .unwrap()
            .content,
        FileDiffContent::Binary
    );
    assert!(matches!(
        repository
            .file_diff(RelativePath::new("huge.txt"), None, None, false)
            .unwrap()
            .content,
        FileDiffContent::TooLarge { .. }
    ));
    assert!(
        repository
            .file_diff(RelativePath::new("missing.txt"), None, None, false)
            .is_err(),
        "a path in neither HEAD nor the work tree has no diff"
    );
    assert!(
        repository
            .file_diff(RelativePath::new("../outside.txt"), None, None, false)
            .is_err()
    );
    assert!(
        repository
            .file_diff(
                RelativePath::new("notes.txt"),
                Some(RelativePath::new("../outside.txt")),
                None,
                false
            )
            .is_err()
    );
}

#[test]
fn full_context_returns_the_whole_file_as_one_hunk_unless_that_is_too_large() {
    let root = scratch_repository("full-context");
    let lines: Vec<String> = (1..=20).map(|line| format!("line {line}\n")).collect();
    commit_file(&root, "long.txt", &lines.concat());
    let mut edited = lines.clone();
    edited[1] = "second\n".into();
    edited[17] = "eighteenth\n".into();
    fs::write(root.join("long.txt"), edited.concat()).unwrap();
    // Small enough to read, but every one-byte line costs more on the wire than on disk.
    commit_file(&root, "dense.txt", &"x\n".repeat(50_000));
    fs::write(
        root.join("dense.txt"),
        format!("y\n{}", "x\n".repeat(49_999)),
    )
    .unwrap();
    let repository = discover_repository(&root).unwrap().unwrap();
    let hunks = |path: &str, full_context| match repository
        .file_diff(RelativePath::new(path), None, None, full_context)
        .unwrap()
        .content
    {
        FileDiffContent::Text { hunks } => hunks,
        other => panic!("{path} diffs as text: {other:?}"),
    };

    assert_eq!(hunks("long.txt", false).len(), 2);
    let whole = hunks("long.txt", true);
    assert_eq!(whole.len(), 1);
    assert_eq!((whole[0].old_lines, whole[0].new_lines), (20, 20));
    assert_eq!(whole[0].lines.len(), 22);

    let dense = hunks("dense.txt", true);
    assert_eq!(dense.len(), 1);
    assert_eq!(
        dense[0].lines.len(),
        5,
        "falls back to three lines of context"
    );
}

#[test]
fn file_diff_of_a_rename_compares_against_the_old_path() {
    let root = scratch_repository("rename");
    commit_file(&root, "old.txt", "one\ntwo\n");
    git(&root, ["mv", "old.txt", "new.txt"]);
    fs::write(root.join("new.txt"), "one\n2\n").unwrap();

    let repository = discover_repository(&root).unwrap().unwrap();
    let entry = repository.changes(None).unwrap().0.entries.remove(0);
    assert_eq!(entry.status, GitChangeStatus::Renamed);
    assert_eq!(
        entry.old_path.as_deref(),
        Some(RelativePath::new("old.txt"))
    );

    let diff = repository
        .file_diff(&entry.path, entry.old_path.as_deref(), None, false)
        .unwrap();
    let FileDiffContent::Text { hunks } = &diff.content else {
        panic!("a renamed text file diffs as text: {diff:?}");
    };
    let kinds: Vec<DiffLineKind> = hunks
        .iter()
        .flat_map(|hunk| &hunk.lines)
        .map(|line| line.kind)
        .collect();
    assert_eq!(
        kinds,
        [
            DiffLineKind::Context,
            DiffLineKind::Removed,
            DiffLineKind::Added
        ],
        "only the edited line differs, not the whole file"
    );

    let FileDiffContent::Text { hunks } = repository
        .file_diff(&entry.path, None, None, false)
        .unwrap()
        .content
    else {
        panic!("without the old path the file is new");
    };
    assert!(
        hunks
            .iter()
            .flat_map(|hunk| &hunk.lines)
            .all(|line| line.kind == DiffLineKind::Added)
    );
}

/// Each repository's own rules hold in it, and the nearest come first when not all fit.
#[test]
fn list_files_leaves_out_what_git_ignores() {
    let root = scratch_repository("list-files");
    commit_file(&root, ".gitignore", "target/\n*.log\n");
    for directory in ["target/debug", "src/app", "web"] {
        fs::create_dir_all(root.join(directory)).unwrap();
    }
    for file in ["target/debug/out", "src/app/main.rs", "src/build.log"] {
        fs::write(root.join(file), "").unwrap();
    }
    git(&root.join("web"), ["init", "-q"]);
    fs::write(root.join("web/.gitignore"), "dist\n").unwrap();
    fs::write(root.join("web/dist"), "").unwrap();
    fs::write(root.join("web/a.log"), "").unwrap();
    let repositories = workspace_repositories(&root).unwrap();
    assert_eq!(repositories.len(), 2);

    let names = |limit| {
        condr_core::list_files(&root, &repositories, limit)
            .into_iter()
            .map(|(path, _)| path.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(100),
        [
            ".gitignore",
            "src",
            "web",
            "src/app",
            "web/.gitignore",
            "web/a.log",
            "src/app/main.rs",
        ]
    );
    let mut nearest = names(3);
    nearest.sort();
    assert_eq!(nearest, [".gitignore", "src", "web"]);
}

#[test]
fn mark_ignored_flags_the_listing_entries_the_ignore_rules_exclude() {
    let root = scratch_repository("ignored");
    commit_file(&root, ".gitignore", "target/\n*.log\n");
    fs::create_dir_all(root.join("target/debug")).unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
    fs::write(root.join("src/build.log"), "noise\n").unwrap();
    let repository = discover_repository(&root).unwrap().unwrap();

    let mut listing = condr_core::list_directory(&root, RelativePath::new("")).unwrap();
    repository.mark_ignored(RelativePath::new(""), &mut listing);
    let flags: Vec<(&str, bool)> = listing
        .entries
        .iter()
        .map(|entry| (entry.name.as_str(), entry.ignored))
        .collect();
    assert_eq!(
        flags,
        [("src", false), ("target", true), (".gitignore", false)]
    );

    let mut src = condr_core::list_directory(&root, RelativePath::new("src")).unwrap();
    repository.mark_ignored(RelativePath::new("src"), &mut src);
    assert_eq!(
        src.entries
            .iter()
            .map(|entry| (entry.name.as_str(), entry.ignored))
            .collect::<Vec<_>>(),
        [("build.log", true), ("main.rs", false)]
    );
}

#[test]
fn a_root_in_no_repository_shows_each_one_right_under_it_with_its_paths() {
    // Its parent is no repository: a scratch repository's name, without `git init`.
    let parent = scratch_repository("several");
    fs::remove_dir_all(parent.join(".git")).unwrap();
    let api = parent.join("api");
    init_repository(&api);
    commit_file(&api, ".gitignore", "target/\n");
    commit_file(&api, "src/lib.rs", "one\n");
    let web = parent.join("web");
    init_repository(&web);
    commit_file(&web, "app.ts", "app\n");
    git(&web, ["checkout", "-q", "-b", "login"]);
    git(&api, ["worktree", "add", "-q", "-b", "wt", "../linked"]);
    git(&parent, ["init", "-q", "--bare", "bare.git"]);
    fs::create_dir_all(parent.join("plain/.hidden")).unwrap();
    fs::write(parent.join("notes.txt"), "notes\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&web, parent.join("link")).unwrap();

    let repositories = workspace_repositories(&parent).unwrap();
    let found: Vec<(&str, Option<&str>)> = repositories
        .iter()
        .map(|repository| (repository.directory().as_str(), repository.branch()))
        .collect();
    let mut expected = vec![
        ("api", Some("main")),
        ("link", Some("login")),
        ("linked", Some("wt")),
        ("web", Some("login")),
    ];
    if cfg!(not(unix)) {
        expected.remove(1);
    }
    assert_eq!(found, expected);
    let api_repository = &repositories[0];

    fs::write(api.join("src/lib.rs"), "one\ntwo\n").unwrap();
    fs::write(api.join("src/new.rs"), "new\n").unwrap();
    let changes = api_repository.changes(None).unwrap().0;
    assert_eq!(
        summary(&changes),
        [
            ("api/src/lib.rs", GitChangeStatus::Modified),
            ("api/src/new.rs", GitChangeStatus::Untracked),
        ]
    );
    let diff = api_repository
        .file_diff(RelativePath::new("api/src/lib.rs"), None, None, false)
        .unwrap();
    assert_eq!(diff.path.as_str(), "api/src/lib.rs");
    assert!(matches!(diff.content, FileDiffContent::Text { ref hunks } if !hunks.is_empty()));
    assert_eq!(
        api_repository
            .old_file(RelativePath::new("api/src/lib.rs"), None, None)
            .unwrap(),
        OldFile::Text("one\n".into())
    );
    assert!(
        api_repository
            .file_diff(RelativePath::new("web/app.ts"), None, None, false)
            .is_err(),
        "a path in another repository is not this one's"
    );

    fs::create_dir_all(api.join("target")).unwrap();
    let mut listing = condr_core::list_directory(&parent, RelativePath::new("api")).unwrap();
    api_repository.mark_ignored(RelativePath::new("api"), &mut listing);
    assert!(
        listing
            .entries
            .iter()
            .any(|entry| entry.name == "target" && entry.ignored)
    );
    assert!(api_repository.ignores_all([Path::new("api/target/out.o")]));
    assert!(!api_repository.ignores_all([Path::new("api/src/lib.rs")]));
    assert!(!api_repository.ignores_all([Path::new("web/app.ts")]));

    let head = api_repository.head().unwrap().to_owned();
    let commit = api_repository.commit(&head).unwrap();
    assert_eq!(
        summary(&commit.changes),
        [("api/src/lib.rs", GitChangeStatus::Added)]
    );
    assert!(
        api_repository
            .commit_file_diff(&head, RelativePath::new("api/src/lib.rs"), false)
            .is_ok()
    );

    // A Root inside one of them shows that one alone, its paths its own.
    let inside = workspace_repositories(&api).unwrap();
    assert_eq!(inside.len(), 1);
    assert_eq!(inside[0].directory().as_str(), "");

    git(&api, ["worktree", "remove", "--force", "../linked"]);
}

#[test]
fn a_root_in_a_repository_also_shows_each_one_right_under_it() {
    let root = scratch_repository("nested");
    commit_file(&root, "README.md", "root\n");
    let sub = root.join("sub");
    init_repository(&sub);
    commit_file(&sub, "lib.rs", "one\n");
    git(&sub, ["checkout", "-q", "-b", "feature"]);
    // The Root's repository records it as a gitlink, which a change inside it modifies.
    git(&root, ["add", "sub"]);
    git(&root, ["commit", "-q", "-m", "add sub"]);
    fs::write(root.join("README.md"), "root\nmore\n").unwrap();
    fs::write(sub.join("lib.rs"), "one\ntwo\n").unwrap();

    let repositories = workspace_repositories(&root).unwrap();
    let found: Vec<(&str, Option<&str>)> = repositories
        .iter()
        .map(|repository| (repository.directory().as_str(), repository.branch()))
        .collect();
    assert_eq!(found, [("", Some("main")), ("sub", Some("feature"))]);
    let (own, nested) = (&repositories[0], &repositories[1]);
    assert_eq!(
        summary(&own.changes(None).unwrap().0),
        [("README.md", GitChangeStatus::Modified)],
        "what lies in the nested one is its own"
    );
    assert_eq!(
        summary(&nested.changes(None).unwrap().0),
        [("sub/lib.rs", GitChangeStatus::Modified)]
    );
    let lib = RelativePath::new("sub/lib.rs");
    assert_eq!(own.to_repository(lib), None);
    assert_eq!(nested.to_repository(lib).unwrap().as_str(), "lib.rs");
    assert!(nested.file_diff(lib, None, None, false).is_ok());
}

#[test]
fn a_root_below_its_work_trees_top_sees_only_what_is_under_it() {
    let root = scratch_repository("scoped");
    commit_file(&root, ".gitignore", "*.log\n");
    commit_file(&root, "packages/web/src/app.ts", "app\n");
    commit_file(&root, "other/kept.txt", "kept\n");
    commit_file(&root, "other/moved.txt", "moving\ncontent\n");
    fs::write(root.join("packages/web/src/app.ts"), "app\nmore\n").unwrap();
    fs::write(root.join("other/kept.txt"), "changed\n").unwrap();
    fs::write(root.join("packages/web/new.ts"), "new\n").unwrap();
    git(&root, ["mv", "other/moved.txt", "packages/web/moved.txt"]);
    let web = root.join("packages/web");

    let repositories = workspace_repositories(&web).unwrap();
    assert_eq!(repositories.len(), 1);
    let repository = &repositories[0];
    assert_eq!(repository.directory().as_str(), "");
    let changes = repository.changes(None).unwrap().0;
    assert_eq!(
        summary(&changes),
        [
            ("moved.txt", GitChangeStatus::Renamed),
            ("new.ts", GitChangeStatus::Untracked),
            ("src/app.ts", GitChangeStatus::Modified),
        ]
    );
    assert_eq!(
        changes.entries[0].old_path, None,
        "where it came from lies outside the Root"
    );
    assert!(
        repository
            .file_diff(RelativePath::new("src/app.ts"), None, None, false)
            .is_ok()
    );

    fs::write(web.join("build.log"), "noise\n").unwrap();
    let mut listing = condr_core::list_directory(&web, RelativePath::new("")).unwrap();
    repository.mark_ignored(RelativePath::new(""), &mut listing);
    assert!(
        listing
            .entries
            .iter()
            .any(|entry| entry.name == "build.log" && entry.ignored)
    );

    git(&root, ["add", "-A"]);
    git(&root, ["commit", "-q", "-m", "both"]);
    let head = discover_repository(&web).unwrap().unwrap();
    let commit = head.commit(head.head().unwrap()).unwrap();
    assert_eq!(
        summary(&commit.changes),
        [
            ("moved.txt", GitChangeStatus::Renamed),
            ("new.ts", GitChangeStatus::Added),
            ("src/app.ts", GitChangeStatus::Modified),
        ],
        "a commit's files outside the Root are not listed"
    );
}

/// Path and status of every entry, the way the assertions below read a list.
fn summary(changes: &condr_core::GitChanges) -> Vec<(&str, GitChangeStatus)> {
    changes
        .entries
        .iter()
        .map(|entry| (entry.path.as_str(), entry.status))
        .collect()
}

#[test]
fn the_base_list_keeps_what_the_branch_committed_and_nothing_the_base_gained() {
    let root = scratch_repository("base-list");
    commit_file(&root, "edited.txt", "one\n");
    commit_file(&root, "old.txt", "x\ny\n");
    git(&root, ["switch", "-q", "-c", "feature"]);
    commit_file(&root, "committed.txt", "agent work\n");
    git(&root, ["mv", "old.txt", "new.txt"]);
    fs::write(root.join("new.txt"), "x\nY\n").unwrap();
    git(&root, ["commit", "-q", "-am", "rename"]);
    // The base branch moves on; its commit is not the branch's change.
    git(&root, ["switch", "-q", "main"]);
    commit_file(&root, "main-only.txt", "elsewhere\n");
    git(&root, ["switch", "-q", "feature"]);
    fs::write(root.join("edited.txt"), "one\ntwo\n").unwrap();
    fs::write(root.join("fresh.txt"), "new\n").unwrap();

    let repository = discover_repository(&root).unwrap().unwrap();
    let base = repository.base(Some("main")).unwrap().unwrap();
    assert_eq!(base.name(), "main");
    let (head, against_base) = repository.changes(Some(&base)).unwrap();
    assert_eq!(
        summary(&head),
        [
            ("edited.txt", GitChangeStatus::Modified),
            ("fresh.txt", GitChangeStatus::Untracked),
        ],
        "a commit drops its files off the HEAD list"
    );
    let against_base = against_base.unwrap();
    assert_eq!(
        summary(&against_base),
        [
            ("committed.txt", GitChangeStatus::Added),
            ("edited.txt", GitChangeStatus::Modified),
            ("fresh.txt", GitChangeStatus::Untracked),
            ("new.txt", GitChangeStatus::Renamed),
        ]
    );
    let renamed = &against_base.entries[3];
    assert_eq!(
        renamed.old_path.as_deref(),
        Some(RelativePath::new("old.txt"))
    );
    assert_eq!(
        renamed.stat,
        Some(GitDiffStat {
            added: 1,
            deleted: 1
        })
    );

    // A rename committed on the branch diffs against where the base has the file.
    let FileDiffContent::Text { hunks } = repository
        .file_diff(
            &renamed.path,
            renamed.old_path.as_deref(),
            Some(&base),
            false,
        )
        .unwrap()
        .content
    else {
        panic!("a renamed text file diffs as text");
    };
    let lines: Vec<(DiffLineKind, &str)> = hunks
        .iter()
        .flat_map(|hunk| &hunk.lines)
        .map(|line| (line.kind, line.text.as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            (DiffLineKind::Context, "x"),
            (DiffLineKind::Removed, "y"),
            (DiffLineKind::Added, "Y"),
        ]
    );
    // A committed file is new against the base and unchanged against HEAD.
    let path = RelativePath::new("committed.txt");
    assert!(matches!(
        repository.file_diff(path, None, Some(&base), false).unwrap().content,
        FileDiffContent::Text { hunks } if hunks.len() == 1
    ));
    assert_eq!(
        repository
            .file_diff(path, None, None, false)
            .unwrap()
            .content,
        FileDiffContent::Text { hunks: Vec::new() }
    );
}

#[test]
fn the_base_follows_a_rebase_and_empties_once_the_branch_is_merged() {
    let root = scratch_repository("base-rebase");
    commit_file(&root, "README.md", "condr\n");
    git(&root, ["switch", "-q", "-c", "feature"]);
    commit_file(&root, "committed.txt", "agent work\n");
    git(&root, ["switch", "-q", "main"]);
    commit_file(&root, "main-only.txt", "elsewhere\n");
    git(&root, ["switch", "-q", "feature"]);
    git(&root, ["rebase", "-q", "main"]);

    let repository = discover_repository(&root).unwrap().unwrap();
    let base = repository.base(Some("main")).unwrap().unwrap();
    let (_, against_base) = repository.changes(Some(&base)).unwrap();
    assert_eq!(
        summary(&against_base.unwrap()),
        [("committed.txt", GitChangeStatus::Added)],
        "the recorded name is followed to the new fork point"
    );

    // Merged: main now holds the branch, so only what is uncommitted is left.
    git(&root, ["branch", "-f", "main", "feature"]);
    fs::write(root.join("fresh.txt"), "new\n").unwrap();
    let base = repository.base(Some("main")).unwrap().unwrap();
    let (_, against_base) = repository.changes(Some(&base)).unwrap();
    assert_eq!(
        summary(&against_base.unwrap()),
        [("fresh.txt", GitChangeStatus::Untracked)]
    );
}

#[test]
fn the_base_is_the_recorded_branch_else_the_default_branch() {
    let origin = scratch_repository("base-origin");
    commit_file(&origin, "README.md", "condr\n");
    let clone = Scratch(origin.with_extension("clone"));
    remove_test_directory(&clone);
    let url = origin.to_string_lossy().replace('\\', "/");
    git(
        origin.parent().unwrap(),
        ["clone", "-q", &url, clone.to_str().unwrap()],
    );
    git(&clone, ["config", "user.email", "condr@example.com"]);
    git(&clone, ["config", "user.name", "Condr"]);
    git(&clone, ["config", "commit.gpgsign", "false"]);

    // On the default branch itself there is nothing to compare against: the remote's
    // default is its upstream, and a recorded `main` is the branch.
    let on_main = discover_repository(&clone).unwrap().unwrap();
    assert_eq!(on_main.base(None).unwrap(), None);
    assert_eq!(on_main.base(Some("main")).unwrap(), None);

    git(&clone, ["branch", "trunk"]);
    git(&clone, ["switch", "-q", "-c", "feature"]);
    commit_file(&clone, "feature.txt", "work\n");
    let feature = discover_repository(&clone).unwrap().unwrap();
    let name = |recorded: Option<&str>| {
        feature
            .base(recorded)
            .unwrap()
            .map(|base| base.name().to_owned())
    };
    assert_eq!(name(Some("trunk")).as_deref(), Some("trunk"));
    assert_eq!(name(None).as_deref(), Some("origin/main"));
    assert_eq!(
        name(Some("deleted")).as_deref(),
        Some("origin/main"),
        "a recorded branch that is gone falls back"
    );

    // Without a remote: a local `main`, else `master`, else nothing.
    for (default, expected) in [
        ("main", Some("main")),
        ("master", Some("master")),
        ("trunk", None),
    ] {
        let root = scratch_repository("base-local");
        commit_file(&root, "README.md", "condr\n");
        git(&root, ["branch", "-M", default]);
        git(&root, ["switch", "-q", "-c", "feature"]);
        let repository = discover_repository(&root).unwrap().unwrap();
        assert_eq!(
            repository
                .base(None)
                .unwrap()
                .as_ref()
                .map(|base| base.name()),
            expected,
            "default branch {default}"
        );
        // Histories that share no commit have no fork point.
        git(&root, ["switch", "-q", "--orphan", "unrelated"]);
        commit_file(&root, "other.txt", "other\n");
        let unrelated = discover_repository(&root).unwrap().unwrap();
        assert_eq!(unrelated.base(Some("feature")).unwrap(), None);
    }

    let unborn = scratch_repository("base-unborn");
    let repository = discover_repository(&unborn).unwrap().unwrap();
    assert_eq!(repository.base(Some("main")).unwrap(), None);
}

#[test]
fn the_fingerprint_moves_with_the_base_ref() {
    let root = scratch_repository("base-fingerprint");
    commit_file(&root, "README.md", "condr\n");
    git(&root, ["switch", "-q", "-c", "feature"]);
    commit_file(&root, "feature.txt", "work\n");
    let repository = discover_repository(&root).unwrap().unwrap();
    let base = repository.base(None).unwrap().unwrap();
    let without = repository.fingerprint(None).unwrap();
    let with = repository.fingerprint(Some(&base)).unwrap();

    // Another checkout moving `main` touches nothing of this branch but the base ref.
    std::thread::sleep(std::time::Duration::from_millis(20));
    git(&root, ["update-ref", "refs/heads/main", "feature"]);
    assert_eq!(repository.fingerprint(None).unwrap(), without);
    assert_ne!(repository.fingerprint(Some(&base)).unwrap(), with);
}

/// Commits `message` with every file staged, at `time` seconds, so commit-time order is
/// what the test says.
fn commit_all_at(root: &Path, message: &str, time: u64) {
    git(root, ["add", "-A"]);
    let date = format!("@{time} +0000");
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["commit", "-q", "--allow-empty", "-m", message])
        .env("GIT_AUTHOR_DATE", &date)
        .env("GIT_COMMITTER_DATE", &date)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn git_log_pages_from_a_fixed_commit_while_head_moves() {
    let root = scratch_repository("git-log");
    let repository = discover_repository(&root).unwrap().unwrap();
    assert_eq!(repository.head(), None, "an unborn HEAD names no commit");
    assert_eq!(
        repository
            .log(&[], &LogStart::Head, &LogFilter::default(), 0, 10)
            .unwrap(),
        condr_core::GitLog::default()
    );

    for (index, subject) in ["first", "second", "third", "fourth", "fifth"]
        .iter()
        .enumerate()
    {
        fs::write(root.join("log.txt"), format!("{index}\n")).unwrap();
        commit_all_at(
            &root,
            &format!("{subject}\n\nbody of {subject}"),
            1_000 + index as u64,
        );
    }
    let repository = discover_repository(&root).unwrap().unwrap();
    let head = repository.head().unwrap().to_owned();
    let subjects = |log: &condr_core::GitLog| {
        log.commits
            .iter()
            .map(|commit| commit.subject.clone())
            .collect::<Vec<_>>()
    };

    let first = repository
        .log(&[], &LogStart::Head, &LogFilter::default(), 0, 2)
        .unwrap();
    assert_eq!(first.from, std::slice::from_ref(&head));
    assert_eq!(subjects(&first), ["fifth", "fourth"]);
    assert!(first.more);
    assert_eq!(first.commits[0].author, "Condr");
    assert_eq!(first.commits[0].time, 1_004);

    // A new commit moves HEAD; the next page still walks from where the first began.
    fs::write(root.join("log.txt"), "sixth\n").unwrap();
    commit_all_at(&root, "sixth", 1_010);
    let second = repository
        .log(&first.from, &LogStart::Head, &LogFilter::default(), 2, 2)
        .unwrap();
    assert_eq!(subjects(&second), ["third", "second"]);
    let last = repository
        .log(&first.from, &LogStart::Head, &LogFilter::default(), 4, 2)
        .unwrap();
    assert_eq!(subjects(&last), ["first"]);
    assert!(!last.more);
    assert_eq!(
        subjects(
            &discover_repository(&root)
                .unwrap()
                .unwrap()
                .log(&[], &LogStart::Head, &LogFilter::default(), 0, 1)
                .unwrap()
        ),
        ["sixth"]
    );
}

/// Commits `message` as Grace at `time`, so the committer is not the author.
fn commit_as_grace_at(root: &Path, message: &str, time: u64) {
    let date = format!("@{time} +0000");
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["commit", "-q", "--allow-empty", "-m", message])
        .env("GIT_AUTHOR_DATE", &date)
        .env("GIT_COMMITTER_DATE", &date)
        .env("GIT_COMMITTER_NAME", "Grace")
        .env("GIT_COMMITTER_EMAIL", "grace@example.com")
        .output()
        .unwrap();
    assert!(output.status.success());
}

#[test]
fn git_graph_walks_every_ref_in_date_order_and_marks_what_head_reaches() {
    let root = scratch_repository("git-graph");
    commit_all_at(&root, "root", 1_000);
    git(&root, ["checkout", "-q", "-b", "feature"]);
    // A clock running behind: the child is older than its parent, and still comes first.
    commit_all_at(&root, "feature work", 900);
    git(&root, ["checkout", "-q", "main"]);
    commit_as_grace_at(&root, "main work\n\nTouches the Parser.", 1_100);
    git(&root, ["tag", "-a", "v1", "-m", "release"]);
    git(
        &root,
        ["update-ref", "refs/remotes/origin/feature", "feature"],
    );
    git(
        &root,
        [
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/feature",
        ],
    );
    let repository = discover_repository(&root).unwrap().unwrap();
    let subjects = |log: &condr_core::GitLog| {
        log.commits
            .iter()
            .map(|commit| commit.subject.clone())
            .collect::<Vec<_>>()
    };
    let text = |text: &str| LogFilter {
        text: Some(text.into()),
        ..LogFilter::default()
    };

    let all = repository
        .log(&[], &LogStart::All, &LogFilter::default(), 0, 10)
        .unwrap();
    assert_eq!(subjects(&all), ["main work", "feature work", "root"]);
    assert_eq!(all.commits[0].parents, [all.commits[2].id.clone()]);
    assert!(all.commits[0].committer_differs);
    assert!(!all.commits[1].committer_differs);
    assert_eq!(all.commits[0].author_email, "condr@example.com");
    assert_eq!(all.user_email.as_deref(), Some("condr@example.com"));
    let mut names: Vec<&str> = all
        .refs
        .iter()
        .map(|reference| reference.name.as_str())
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "HEAD",
            "refs/heads/feature",
            "refs/heads/main",
            "refs/remotes/origin/feature",
            "refs/tags/v1"
        ],
        "a remote's symbolic HEAD is left out"
    );
    let tag = all
        .refs
        .iter()
        .find(|reference| reference.name == "refs/tags/v1");
    assert_eq!(
        tag.unwrap().commit,
        all.commits[0].id,
        "an annotated tag peels to its commit"
    );

    let head = repository
        .log(
            &[],
            &LogStart::Ref("HEAD".into()),
            &LogFilter::default(),
            0,
            10,
        )
        .unwrap();
    assert_eq!(subjects(&head), ["main work", "root"]);
    assert!(
        !head.refs.is_empty(),
        "Git Graph's HEAD filter still lists the refs"
    );
    let feature = repository
        .log(
            &[],
            &LogStart::Ref("refs/heads/feature".into()),
            &LogFilter::default(),
            0,
            10,
        )
        .unwrap();
    assert_eq!(subjects(&feature), ["feature work", "root"]);
    assert_eq!(feature.from, [all.commits[1].id.clone()]);

    // The text matches the whole message, ignoring case, or an id by its prefix.
    let parser = repository
        .log(&[], &LogStart::All, &text("parser"), 0, 10)
        .unwrap();
    assert_eq!(subjects(&parser), ["main work"]);
    let prefix = all.commits[2].id[..7].to_owned();
    let by_id = repository
        .log(&[], &LogStart::All, &text(&prefix), 0, 10)
        .unwrap();
    assert_eq!(subjects(&by_id), ["root"]);
    let short = repository
        .log(&[], &LogStart::All, &text(&all.commits[2].id[..6]), 0, 10)
        .unwrap();
    assert!(short.commits.is_empty(), "six digits are not an id");

    // The author by email, ignoring case; the committer does not count. Times are the
    // author's, both ends kept.
    let by =
        |filter: LogFilter| subjects(&repository.log(&[], &LogStart::All, &filter, 0, 10).unwrap());
    let author = |email: &str| LogFilter {
        author: Some(email.into()),
        ..LogFilter::default()
    };
    assert_eq!(by(author("CONDR@example.com")).len(), 3);
    assert!(by(author("grace@example.com")).is_empty());
    assert_eq!(
        by(LogFilter {
            since: Some(1_000),
            ..LogFilter::default()
        }),
        ["main work", "root"]
    );
    assert_eq!(
        by(LogFilter {
            since: Some(900),
            until: Some(1_000),
            ..LogFilter::default()
        }),
        ["feature work", "root"]
    );

    let mut branches = repository.commit_branches(&all.commits[2].id).unwrap();
    branches.sort_unstable();
    assert_eq!(
        branches,
        [
            "refs/heads/feature",
            "refs/heads/main",
            "refs/remotes/origin/feature"
        ]
    );
    assert_eq!(
        repository
            .commit_branches(&all.commits[1].id)
            .unwrap()
            .len(),
        2,
        "feature and its remote"
    );
    let details = repository.commit(&all.commits[0].id).unwrap();
    assert_eq!(details.author_email, "condr@example.com");
    assert_eq!(details.committer.unwrap().name, "Grace");
    assert!(
        repository
            .commit(&all.commits[2].id)
            .unwrap()
            .committer
            .is_none()
    );
}

#[test]
fn a_commit_lists_its_files_against_its_first_parent() {
    let root = scratch_repository("commit");
    fs::write(root.join("kept.txt"), "one\ntwo\n").unwrap();
    fs::write(root.join("moved.txt"), "a\nb\nc\nd\ne\n").unwrap();
    commit_all_at(&root, "root", 1_000);
    let repository = discover_repository(&root).unwrap().unwrap();
    let root_commit = repository.head().unwrap().to_owned();
    let details = repository.commit(&root_commit).unwrap();
    assert!(details.parents.is_empty());
    assert_eq!(
        summary(&details.changes),
        [
            ("kept.txt", GitChangeStatus::Added),
            ("moved.txt", GitChangeStatus::Added)
        ]
    );
    assert_eq!(details.message, "root\n");

    // A rename beside an edit, then a merge that brings in a side branch's file.
    git(&root, ["mv", "moved.txt", "renamed.txt"]);
    fs::write(root.join("kept.txt"), "one\nTWO\n").unwrap();
    commit_all_at(&root, "rename", 1_001);
    let repository = discover_repository(&root).unwrap().unwrap();
    let rename = repository.head().unwrap().to_owned();
    let details = repository.commit(&rename).unwrap();
    assert_eq!(
        summary(&details.changes),
        [
            ("kept.txt", GitChangeStatus::Modified),
            ("renamed.txt", GitChangeStatus::Renamed)
        ]
    );
    let renamed = &details.changes.entries[1];
    assert_eq!(
        renamed.old_path.as_deref(),
        Some(RelativePath::new("moved.txt"))
    );
    assert_eq!(
        details.changes.entries[0].stat,
        Some(GitDiffStat {
            added: 1,
            deleted: 1
        })
    );
    let diff = repository
        .commit_file_diff(&rename, &renamed.path, true)
        .unwrap();
    assert_eq!(
        diff.content,
        FileDiffContent::Text { hunks: Vec::new() },
        "renamed unchanged"
    );
    let FileDiffContent::Text { hunks } = repository
        .commit_file_diff(&rename, RelativePath::new("kept.txt"), true)
        .unwrap()
        .content
    else {
        panic!("kept.txt diffs as text");
    };
    assert_eq!(hunks.len(), 1);
    assert_eq!(
        hunks[0].lines.len(),
        3,
        "one context line, one removed, one added"
    );

    git(&root, ["checkout", "-q", "-b", "side", &root_commit]);
    fs::write(root.join("side.txt"), "side\n").unwrap();
    commit_all_at(&root, "side", 1_002);
    git(&root, ["checkout", "-q", "main"]);
    let output = Command::new("git")
        .arg("-C")
        .arg(root.as_os_str())
        .args(["merge", "-q", "--no-ff", "-m", "merge side", "side"])
        .env("GIT_AUTHOR_DATE", "@1003 +0000")
        .env("GIT_COMMITTER_DATE", "@1003 +0000")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let repository = discover_repository(&root).unwrap().unwrap();
    let merge = repository.commit(repository.head().unwrap()).unwrap();
    assert_eq!(merge.parents.len(), 2);
    assert_eq!(merge.parents[0], rename);
    assert_eq!(
        summary(&merge.changes),
        [("side.txt", GitChangeStatus::Added)]
    );

    assert!(repository.commit("not a commit").is_err());
}

#[test]
fn a_commit_past_the_change_cap_is_truncated_without_line_counts() {
    let root = scratch_repository("commit-cap");
    for index in 0..=condr_core::MAX_GIT_CHANGES {
        fs::write(root.join(format!("{index:04}.txt")), "x\n").unwrap();
    }
    commit_all_at(&root, "many", 1_000);
    let repository = discover_repository(&root).unwrap().unwrap();
    let details = repository.commit(repository.head().unwrap()).unwrap();
    assert!(details.changes.truncated);
    assert_eq!(details.changes.entries.len(), condr_core::MAX_GIT_CHANGES);
    assert!(
        details
            .changes
            .entries
            .iter()
            .all(|entry| entry.stat.is_none())
    );
}

/// ADR 0050: the Preview Pane's marks compare the editor with the side `file_diff` uses.
#[test]
fn old_file_is_the_compared_blob_added_or_nothing() {
    let root = scratch_repository("old-file");
    commit_file(&root, ".gitignore", "*.log\ntarget/\n");
    commit_file(&root, "notes.txt", "alpha\nbeta\n");
    commit_file(&root, "image.bin", "\0\u{1}\u{2}binary\0");
    commit_file(&root, "huge.txt", &"x\n".repeat(600_000));
    fs::write(root.join("notes.txt"), "alpha\nBETA\n").unwrap();
    fs::write(root.join("fresh.txt"), "new\n").unwrap();
    fs::write(root.join("staged.txt"), "staged\n").unwrap();
    git(&root, ["add", "staged.txt"]);
    fs::write(root.join("noise.log"), "noise\n").unwrap();
    fs::create_dir_all(root.join("target/debug")).unwrap();
    fs::write(root.join("target/debug/out.rs"), "built\n").unwrap();
    fs::write(root.join("forced.log"), "forced\n").unwrap();
    git(&root, ["add", "-f", "forced.log"]);
    let repository = discover_repository(&root).unwrap().unwrap();
    let old = |path: &str| repository.old_file(RelativePath::new(path), None, None);

    assert_eq!(
        old("notes.txt").unwrap(),
        OldFile::Text("alpha\nbeta\n".into())
    );
    assert_eq!(old("fresh.txt").unwrap(), OldFile::Added, "untracked");
    assert_eq!(
        old("staged.txt").unwrap(),
        OldFile::Added,
        "staged, not in HEAD"
    );
    assert_eq!(old("noise.log").unwrap(), OldFile::None, "ignored");
    assert_eq!(
        old("target/debug/out.rs").unwrap(),
        OldFile::None,
        "inside an ignored directory"
    );
    // Changes lists it as added: the index tracks it whatever the ignore rules say.
    assert_eq!(old("forced.log").unwrap(), OldFile::Added, "force-added");
    assert_eq!(old("image.bin").unwrap(), OldFile::None, "binary");
    assert!("x\n".repeat(600_000).len() as u64 > MAX_DIFF_BYTES);
    assert_eq!(old("huge.txt").unwrap(), OldFile::None, "too large");
    assert!(old("../outside.txt").is_err());
}

#[test]
fn old_file_follows_a_rename_and_the_base() {
    let root = scratch_repository("old-file-base");
    commit_file(&root, "shared.txt", "base\n");
    commit_file(&root, "old.txt", "one\ntwo\n");
    git(&root, ["switch", "-q", "-c", "feature"]);
    commit_file(&root, "shared.txt", "feature\n");
    git(&root, ["mv", "old.txt", "new.txt"]);
    fs::write(root.join("new.txt"), "one\n2\n").unwrap();
    fs::write(root.join("shared.txt"), "edited\n").unwrap();
    let repository = discover_repository(&root).unwrap().unwrap();
    let base = repository.base(Some("main")).unwrap().unwrap();
    let shared = RelativePath::new("shared.txt");
    let new = RelativePath::new("new.txt");

    assert_eq!(
        repository.old_file(shared, None, None).unwrap(),
        OldFile::Text("feature\n".into())
    );
    assert_eq!(
        repository.old_file(shared, None, Some(&base)).unwrap(),
        OldFile::Text("base\n".into())
    );
    assert_eq!(
        repository
            .old_file(new, Some(RelativePath::new("old.txt")), None)
            .unwrap(),
        OldFile::Text("one\ntwo\n".into())
    );
    assert_eq!(
        repository.old_file(new, None, None).unwrap(),
        OldFile::Added
    );
}

/// The editor holds the file as a checkout wrote it, so the old side is converted the same
/// way.
#[test]
fn old_file_is_converted_as_a_checkout_writes_it() {
    let root = scratch_repository("old-file-eol");
    commit_file(&root, ".gitattributes", "crlf.txt eol=crlf\n");
    commit_file(&root, "crlf.txt", "one\ntwo\n");
    commit_file(&root, "auto.txt", "one\ntwo\n");
    let repository = discover_repository(&root).unwrap().unwrap();
    let old = |path: &str| {
        repository
            .old_file(RelativePath::new(path), None, None)
            .unwrap()
    };

    assert_eq!(old("crlf.txt"), OldFile::Text("one\r\ntwo\r\n".into()));
    assert_eq!(old("auto.txt"), OldFile::Text("one\ntwo\n".into()));
    git(&root, ["config", "core.autocrlf", "true"]);
    assert_eq!(old("auto.txt"), OldFile::Text("one\r\ntwo\r\n".into()));
}

#[cfg(unix)]
#[test]
fn old_file_has_nothing_for_a_symlink_on_either_side() {
    let root = scratch_repository("old-file-symlink");
    commit_file(&root, "target.txt", "target\n");
    commit_file(&root, "now-a-link.txt", "file\n");
    std::os::unix::fs::symlink("target.txt", root.join("was-a-link.txt")).unwrap();
    git(&root, ["add", "was-a-link.txt"]);
    git(&root, ["commit", "-q", "-m", "link"]);
    fs::remove_file(root.join("was-a-link.txt")).unwrap();
    fs::write(root.join("was-a-link.txt"), "file\n").unwrap();
    fs::remove_file(root.join("now-a-link.txt")).unwrap();
    std::os::unix::fs::symlink("target.txt", root.join("now-a-link.txt")).unwrap();
    let repository = discover_repository(&root).unwrap().unwrap();

    for path in ["was-a-link.txt", "now-a-link.txt"] {
        assert_eq!(
            repository
                .old_file(RelativePath::new(path), None, None)
                .unwrap(),
            OldFile::None,
            "{path}"
        );
    }
}
