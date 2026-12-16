use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use condr_core::{
    GitUpstream, Session, create_worktree, discover_repository, open_worktree, remove_worktree,
    validate_worktree_removal, worktree_destination,
};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);

struct TempDirectory(PathBuf);

impl TempDirectory {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "condr-{label}-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        // `discover_repository` reports one canonical spelling per directory; on macOS the
        // temp dir is reached through the `/var` -> `/private/var` symlink. Resolve it the
        // way discovery does: `fs::canonicalize` would give Windows a `\\?\` verbatim path.
        Self(gix::path::realpath(&path).unwrap())
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn git_worktree_lifecycle_preserves_branches_and_refuses_dirty_removal() {
    let temp = TempDirectory::new("git-worktrees");
    let repository = temp.path().join("repository");
    fs::create_dir_all(&repository).unwrap();
    git(&repository, ["init"]);
    git(&repository, ["config", "user.name", "Condr Tests"]);
    git(
        &repository,
        ["config", "user.email", "condr@example.invalid"],
    );
    fs::write(repository.join("README.md"), "condr\n").unwrap();
    git(&repository, ["add", "README.md"]);
    git(&repository, ["commit", "-m", "initial"]);
    git(&repository, ["branch", "-M", "main"]);
    git(&repository, ["branch", "existing"]);

    assert!(discover_repository(temp.path()).unwrap().is_none());
    let parent = discover_repository(&repository).unwrap().unwrap();
    assert_eq!(parent.branch(), Some("main"));
    assert!(!parent.is_linked_worktree());

    // Without a configured root the checkout lands beside the repository, on the same volume.
    let (beside, forked_from, created) =
        create_worktree(&parent, "feature/beside", None, None).unwrap();
    // A branch Condr made remembers where it forked (ADR 0034).
    assert_eq!(forked_from.as_deref(), Some("main"));
    assert!(created, "it made the branch");
    assert_eq!(
        beside.root(),
        temp.path()
            .join("repository.worktrees")
            .join("feature-beside")
    );
    remove_worktree(&parent, &beside, false).unwrap();

    let worktree_root = temp.path().join("worktrees");
    let (existing, forked_from, created_existing) =
        create_worktree(&parent, "existing", None, Some(&worktree_root)).unwrap();
    assert_eq!(
        forked_from, None,
        "a branch that existed says nothing about its fork"
    );
    assert!(!created_existing, "it made no branch");
    assert_eq!(
        existing.root(),
        worktree_root.join("repository").join("existing")
    );
    assert_eq!(existing.branch(), Some("existing"));
    assert!(existing.is_linked_worktree());
    assert_eq!(open_worktree(&parent, existing.root()).unwrap(), existing);
    // gix wrote the worktree; git must read it back as its own: listed, clean, on the branch.
    let listed = git_stdout(&repository, ["worktree", "list", "--porcelain"]);
    assert!(
        listed.contains("branch refs/heads/existing"),
        "git should list the worktree: {listed}"
    );
    assert!(git_stdout(existing.root(), ["status", "--porcelain"]).is_empty());
    assert!(existing.root().join("README.md").is_file());
    let duplicate = create_worktree(&parent, "existing", None, None);
    assert!(
        duplicate
            .unwrap_err()
            .to_string()
            .contains("already checked out")
    );
    remove_worktree(&parent, &existing, false).unwrap();
    assert!(!existing.root().exists());
    assert!(!git_stdout(&repository, ["worktree", "list", "--porcelain"]).contains("existing"));
    assert!(git_status(
        &repository,
        ["show-ref", "--verify", "refs/heads/existing"]
    ));

    let (dirty, _, _) =
        create_worktree(&parent, "feature/dirty", None, Some(&worktree_root)).unwrap();
    fs::write(dirty.root().join("untracked.txt"), "keep me\n").unwrap();
    let error = remove_worktree(&parent, &dirty, false).unwrap_err();
    assert!(
        error.to_string().contains("modified or untracked"),
        "{error}"
    );
    assert!(dirty.root().exists());
    fs::remove_file(dirty.root().join("untracked.txt")).unwrap();
    remove_worktree(&parent, &dirty, false).unwrap();
    assert!(git_status(
        &repository,
        ["show-ref", "--verify", "refs/heads/feature/dirty"]
    ));
}

/// ADR 0083: a start point, a branch only a remote has, the base they record, and the one
/// fetch Condr runs, against a remote that is a local repository.
#[test]
fn worktree_start_points_track_remote_branches_and_fetch_moves_the_base() {
    let temp = TempDirectory::new("git-worktree-starts");
    let origin = temp.path().join("origin");
    fs::create_dir_all(&origin).unwrap();
    git(&origin, ["init", "--initial-branch", "main"]);
    git(&origin, ["config", "user.name", "Condr Tests"]);
    git(&origin, ["config", "user.email", "condr@example.invalid"]);
    fs::write(origin.join("README.md"), "condr\n").unwrap();
    git(&origin, ["add", "README.md"]);
    git(&origin, ["commit", "-m", "initial"]);
    git(&origin, ["branch", "feat/remote-only"]);
    git(temp.path(), ["clone", "--quiet", "origin", "repository"]);
    let repository = temp.path().join("repository");
    git(&repository, ["config", "user.name", "Condr Tests"]);
    git(
        &repository,
        ["config", "user.email", "condr@example.invalid"],
    );
    let parent = discover_repository(&repository).unwrap().unwrap();
    let worktree_root = temp.path().join("worktrees");

    // Only `origin/feat/remote-only` exists: the local branch is made from it and tracks it.
    let (tracked, base, created) =
        create_worktree(&parent, "feat/remote-only", None, Some(&worktree_root)).unwrap();
    assert_eq!(
        base, None,
        "a branch someone pushed says nothing about its fork"
    );
    assert!(created);
    assert_eq!(
        git_stdout(tracked.root(), ["rev-parse", "--abbrev-ref", "@{upstream}"]).trim(),
        "origin/feat/remote-only"
    );

    // From a remote start point: a new branch without an upstream, based on the start.
    let (fresh, base, created) = create_worktree(
        &parent,
        "feat/fresh",
        Some("origin/main"),
        Some(&worktree_root),
    )
    .unwrap();
    assert_eq!(base.as_deref(), Some("origin/main"));
    assert!(created);
    assert!(!git_status(
        &repository,
        ["config", "--get", "branch.feat/fresh.remote"]
    ));

    // A branch that exists is checked out as it is, so it takes no start point.
    git(&repository, ["branch", "existing"]);
    let error = create_worktree(&parent, "existing", Some("main"), Some(&worktree_root));
    assert!(error.unwrap_err().to_string().contains("already exists"));
    let error = create_worktree(&parent, "other", Some("nowhere"), Some(&worktree_root));
    assert!(error.unwrap_err().to_string().contains("not found"));

    // One commit on each side; the fetch brings the remote's, and the base counts both.
    fs::write(fresh.root().join("fresh.txt"), "fresh\n").unwrap();
    git(fresh.root(), ["add", "fresh.txt"]);
    git(fresh.root(), ["commit", "-m", "fresh"]);
    fs::write(origin.join("upstream.txt"), "upstream\n").unwrap();
    git(&origin, ["add", "upstream.txt"]);
    git(&origin, ["commit", "-m", "upstream"]);
    parent.fetch(Some("origin/main")).unwrap();
    let fresh = discover_repository(fresh.root()).unwrap().unwrap();
    let base = fresh.base(Some("origin/main")).unwrap().unwrap();
    assert_eq!(base.name(), "origin/main");
    assert_eq!((base.ahead(), base.behind()), (1, 1));

    let branches = parent.branches().unwrap();
    assert_eq!(
        branches.local,
        ["existing", "feat/fresh", "feat/remote-only", "main"]
    );
    assert_eq!(branches.remote, ["origin/feat/remote-only", "origin/main"]);
    let listed: Vec<_> = branches
        .worktrees
        .iter()
        .map(|worktree| (worktree.root.clone(), worktree.branch.clone()))
        .collect();
    assert_eq!(
        listed,
        [
            (fresh.root().to_path_buf(), Some("feat/fresh".into())),
            (
                tracked.root().to_path_buf(),
                Some("feat/remote-only".into())
            ),
        ]
    );

    // A remote that cannot be reached is a failure to report, not a hang.
    git(
        &repository,
        ["remote", "set-url", "origin", "/nonexistent/condr"],
    );
    let error = parent.fetch(None).unwrap_err().to_string();
    assert!(error.starts_with("git fetch origin failed"), "{error}");
}

/// ADR 0084: a new worktree copies what git ignores and `.worktreeinclude` names, and
/// leaves what is already there. ADR 0086: the file is the repository's own on disk.
#[test]
fn a_new_worktree_copies_the_ignored_files_its_include_file_names() {
    let temp = TempDirectory::new("git-worktree-include");
    let repository = temp.path().join("repository");
    fs::create_dir_all(&repository).unwrap();
    git(&repository, ["init", "--initial-branch", "main"]);
    git(&repository, ["config", "user.name", "Condr Tests"]);
    git(
        &repository,
        ["config", "user.email", "condr@example.invalid"],
    );
    let write = |path: &str, text: &str| {
        let path = repository.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        ".gitignore",
        ".env*\n!.env.example\nnode_modules/\nbuild/\n",
    );
    write(".worktreeinclude", ".env*\nnode_modules/\nbuild/keep.txt\n");
    write(".env.example", "EXAMPLE=1\n");
    git(&repository, ["add", "."]);
    git(&repository, ["commit", "-m", "initial"]);
    write(".env", "SECRET=1\n");
    write(".env.local", "LOCAL=1\n");
    write("apps/web/.env.local", "WEB=1\n");
    write("node_modules/pkg/index.js", "module.exports = 1\n");
    write("build/keep.txt", "built\n");
    write("notes.txt", "untracked but not ignored\n");

    let parent = discover_repository(&repository).unwrap().unwrap();
    let (child, _, _) =
        create_worktree(&parent, "feat/include", None, Some(&temp.path().join("w"))).unwrap();
    fs::write(child.root().join(".env.local"), "MINE=1\n").unwrap();
    let report = parent.copy_included(child.root());
    assert!(report.failures.is_empty(), "{:?}", report.failures);
    let copied: Vec<String> = report
        .copied
        .iter()
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .collect();
    assert_eq!(copied, [".env", "apps/web/.env.local", "node_modules"]);
    let read = |path: &str| fs::read_to_string(child.root().join(path)).unwrap();
    assert_eq!(read(".env"), "SECRET=1\n");
    assert_eq!(read(".env.local"), "MINE=1\n", "what is there stays");
    assert_eq!(read("node_modules/pkg/index.js"), "module.exports = 1\n");
    assert!(
        !child.root().join("notes.txt").exists(),
        "only ignored files are copied"
    );
    assert!(
        !child.root().join("build/keep.txt").exists(),
        "an ignored directory nothing matches is not searched"
    );
    // A folder the worktree's checkout made a link is not followed out of it, and a pipe
    // is refused rather than read.
    #[cfg(unix)]
    {
        let outside = temp.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::remove_dir_all(child.root().join("apps")).unwrap();
        std::os::unix::fs::symlink(&outside, child.root().join("apps")).unwrap();
        let pipe = repository.join(".env.pipe");
        let made = std::process::Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap();
        assert!(made.success());
        let report = parent.copy_included(child.root());
        fs::remove_file(pipe).unwrap();
        assert!(report.copied.is_empty(), "{:?}", report.copied);
        assert_eq!(report.failures.len(), 2, "{:?}", report.failures);
        assert!(!outside.join("web").exists(), "nothing lands outside");
    }
    // Without the repository's file, nothing is copied, whatever the worktree has.
    fs::remove_file(repository.join(".worktreeinclude")).unwrap();
    fs::remove_file(child.root().join(".env")).unwrap();
    assert!(parent.copy_included(child.root()).copied.is_empty());
}

/// ADR 0085: a branch counts the commits only it has until its base takes them, and a
/// worktree with uncommitted files goes only when forced.
#[test]
fn a_branch_counts_what_only_it_has_and_a_dirty_worktree_goes_when_forced() {
    let temp = TempDirectory::new("git-worktree-removal");
    let repository = temp.path().join("repository");
    fs::create_dir_all(&repository).unwrap();
    git(&repository, ["init", "--initial-branch", "main"]);
    git(&repository, ["config", "user.name", "Condr Tests"]);
    git(
        &repository,
        ["config", "user.email", "condr@example.invalid"],
    );
    fs::write(repository.join("README.md"), "condr\n").unwrap();
    git(&repository, ["add", "README.md"]);
    git(&repository, ["commit", "-m", "initial"]);
    let parent = discover_repository(&repository).unwrap().unwrap();
    let (child, base, _) =
        create_worktree(&parent, "feat/x", None, Some(&temp.path().join("w"))).unwrap();
    assert_eq!(base.as_deref(), Some("main"));
    let unmerged = |child: &condr_core::GitRepository| {
        discover_repository(child.root())
            .unwrap()
            .unwrap()
            .unmerged_commits(base.as_deref())
            .unwrap()
    };
    assert_eq!(unmerged(&child), Some(0));
    fs::write(child.root().join("x.txt"), "x\n").unwrap();
    git(child.root(), ["add", "x.txt"]);
    git(child.root(), ["commit", "-m", "x"]);
    assert_eq!(unmerged(&child), Some(1));
    git(&repository, ["merge", "--ff-only", "feat/x"]);
    assert_eq!(unmerged(&child), Some(0), "merged into its base");

    fs::write(child.root().join("scratch.txt"), "unsaved\n").unwrap();
    assert!(remove_worktree(&parent, &child, false).is_err());
    remove_worktree(&parent, &child, true).unwrap();
    assert!(!child.root().exists());
    assert!(!git_stdout(&repository, ["worktree", "list", "--porcelain"]).contains("feat/x"));

    // A worktree on `main` itself, with no remote: the default base is the branch it
    // would delete, so nothing says it is merged (and Remove keeps it by default).
    git(&repository, ["switch", "-c", "dev"]);
    let parent = discover_repository(&repository).unwrap().unwrap();
    let (main, base, _) =
        create_worktree(&parent, "main", None, Some(&temp.path().join("m"))).unwrap();
    assert_eq!(base, None);
    let main = discover_repository(main.root()).unwrap().unwrap();
    assert_eq!(main.unmerged_commits(None).unwrap(), None);
}

/// ADR 0099: a clean worktree with an initialized submodule, which gix's plain removal
/// refuses, is refused before the teardown would run, and goes when forced.
#[test]
fn a_worktree_with_an_initialized_submodule_goes_only_when_forced() {
    let temp = TempDirectory::new("git-worktree-submodule");
    let committed = |path: &Path| {
        fs::create_dir_all(path).unwrap();
        git(path, ["init", "--initial-branch", "main"]);
        git(path, ["config", "user.name", "Condr Tests"]);
        git(path, ["config", "user.email", "condr@example.invalid"]);
        fs::write(path.join("README.md"), "condr\n").unwrap();
        git(path, ["add", "README.md"]);
        git(path, ["commit", "-m", "initial"]);
    };
    let (repository, library) = (temp.path().join("repository"), temp.path().join("library"));
    committed(&library);
    committed(&repository);
    let library = library.to_str().unwrap();
    git(
        &repository,
        [
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            library,
            "lib",
        ],
    );
    git(&repository, ["commit", "-m", "lib"]);
    let parent = discover_repository(&repository).unwrap().unwrap();
    let (child, _, _) =
        create_worktree(&parent, "feat/sub", None, Some(&temp.path().join("w"))).unwrap();
    assert!(child.initialized_submodules().unwrap().is_empty());
    git(
        child.root(),
        [
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "update",
            "--init",
        ],
    );

    assert_eq!(child.initialized_submodules().unwrap(), ["lib"]);
    let error = validate_worktree_removal(&parent, &child, false).unwrap_err();
    assert!(error.to_string().contains("submodule"), "{error}");
    assert!(remove_worktree(&parent, &child, false).is_err());
    validate_worktree_removal(&parent, &child, true).unwrap();
    remove_worktree(&parent, &child, true).unwrap();
    assert!(!child.root().exists());
}

#[test]
fn worktree_association_survives_parent_workspace_close() {
    let mut session = Session::new();
    let parent_root = PathBuf::from("/tmp/condr-parent");
    let parent = session
        .create_workspace(parent_root.clone())
        .expect("Workspace capacity");
    let child = session
        .create_workspace(PathBuf::from("/tmp/condr-child"))
        .expect("Workspace capacity");
    assert!(session.associate_worktree(
        child,
        parent,
        parent_root.clone(),
        true,
        Some("main".into())
    ));

    let restored = Session::restore(session.snapshot()).unwrap();
    let association = restored.workspace(child).unwrap().worktree().unwrap();
    assert_eq!(association.parent_workspace_id(), parent);
    assert_eq!(association.parent_root_directory(), parent_root);
    assert!(association.is_managed());
    assert_eq!(association.base_branch(), Some("main"));

    session.close_workspace(parent).unwrap();
    assert!(session.workspace(child).unwrap().worktree().is_some());
}

fn empty_repository(path: &Path, tree: Option<gix::ObjectId>) -> condr_core::GitRepository {
    // No `[user]`: a worktree's reflog takes gix's fallback committer, as it does for a
    // person who never set one (CI has no global identity either).
    let repo = gix::init(path).unwrap();
    let tree = tree.unwrap_or_else(|| {
        repo.write_object(gix::objs::Tree::empty())
            .unwrap()
            .detach()
    });
    let author = gix::actor::SignatureRef {
        name: "Condr Tests".into(),
        email: "condr@example.invalid".into(),
        time: "0 +0000",
    };
    repo.commit_as(
        author,
        author,
        "HEAD",
        "initial",
        tree,
        std::iter::empty::<gix::ObjectId>(),
    )
    .unwrap();
    discover_repository(path).unwrap().unwrap()
}

/// A repository opened through a link names itself, its new worktrees and its worktree
/// list through that link, as a shell `cd`'d through it does; Git keeps their real paths.
#[cfg(unix)]
#[test]
fn a_repository_reached_through_a_link_names_its_worktrees_through_it() {
    let temp = TempDirectory::new("worktree-link");
    let real = temp.path().join("real");
    empty_repository(&real.join("repository"), None);
    fs::create_dir(real.join("repository").join("src")).unwrap();
    let link = temp.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let repository = link.join("repository");

    let parent = discover_repository(&repository).unwrap().unwrap();
    assert_eq!(parent.root(), repository);
    let from_inside = discover_repository(repository.join("src"))
        .unwrap()
        .unwrap();
    assert_eq!(from_inside.root(), repository);

    let (child, _, _) = create_worktree(&parent, "feature", None, None).unwrap();
    let folder = link.join("repository.worktrees").join("feature");
    assert_eq!(child.root(), folder);
    assert_eq!(parent.branches().unwrap().worktrees[0].root, folder);
    assert_eq!(open_worktree(&parent, &folder).unwrap().root(), folder);
    // Reached by its real path, it is named so.
    let real_parent = discover_repository(real.join("repository"))
        .unwrap()
        .unwrap();
    assert_eq!(
        real_parent.branches().unwrap().worktrees[0].root,
        real.join("repository.worktrees").join("feature")
    );
    remove_worktree(&parent, &child, false).unwrap();
}

/// A worktree whose folder name is not UTF-8, which only Linux allows, is left out of the
/// list: the protocol names paths in UTF-8, so no Client could open it.
#[cfg(target_os = "linux")]
#[test]
fn a_worktree_whose_folder_name_is_not_utf8_is_left_out_of_the_list() {
    use std::os::unix::ffi::OsStrExt as _;
    let temp = TempDirectory::new("worktree-not-utf8");
    let parent = empty_repository(&temp.path().join("repository"), None);
    let folder = temp.path().join(std::ffi::OsStr::from_bytes(b"odd-\xff"));
    let output = Command::new("git")
        .arg("-C")
        .arg(parent.root())
        .args([
            "-c",
            "user.name=Condr Tests",
            "-c",
            "user.email=condr@example.invalid",
        ])
        .args(["worktree", "add", "-b", "odd"])
        .arg(&folder)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "Git failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    create_worktree(&parent, "plain", None, None).unwrap();

    let worktrees = parent.branches().unwrap().worktrees;
    assert_eq!(worktrees.len(), 1, "{worktrees:?}");
    assert_eq!(worktrees[0].branch.as_deref(), Some("plain"));
}

/// A worktree folder deleted by hand frees its branch for the next one, as `git worktree
/// prune` would; a locked one keeps it.
#[test]
fn a_worktree_deleted_by_hand_is_pruned_unless_locked() {
    let temp = TempDirectory::new("worktree-prune");
    let parent = empty_repository(&temp.path().join("repository"), None);
    let root = temp.path().join("worktrees");
    let (gone, _, _) = create_worktree(&parent, "gone", None, Some(&root)).unwrap();
    let (locked, _, _) = create_worktree(&parent, "locked", None, Some(&root)).unwrap();
    assert!(
        !locked.git_directory().join("locked").exists(),
        "unlocked once made"
    );
    fs::write(
        locked.git_directory().join("locked"),
        "on a removable drive\n",
    )
    .unwrap();
    fs::remove_dir_all(gone.root()).unwrap();
    fs::remove_dir_all(locked.root()).unwrap();

    assert!(parent.branches().unwrap().worktrees.is_empty());
    assert!(!gone.git_directory().exists(), "pruned");
    assert!(locked.git_directory().exists(), "a locked one stays");
    let (again, _, created) = create_worktree(&parent, "gone", None, Some(&root)).unwrap();
    assert!(!created, "the branch it held is checked out again");
    assert_eq!(again.branch(), Some("gone"));
    assert!(
        create_worktree(&parent, "locked", None, Some(&root))
            .unwrap_err()
            .to_string()
            .contains("already checked out")
    );
}

/// Two Clients creating a worktree of one branch at once: one gets it, the other is told
/// it is checked out, rather than both checking it out.
#[test]
fn concurrent_creations_check_a_branch_out_once() {
    let temp = TempDirectory::new("worktree-concurrent");
    let parent = empty_repository(&temp.path().join("repository"), None);
    let start = std::sync::Barrier::new(2);
    let made: Vec<bool> = std::thread::scope(|scope| {
        let creations: Vec<_> = ["a", "b"]
            .map(|folder| {
                let (parent, start, temp) = (&parent, &start, &temp);
                scope.spawn(move || {
                    start.wait();
                    condr_core::create_worktree_at(parent, "same", None, &temp.path().join(folder))
                        .is_ok()
                })
            })
            .into();
        creations
            .into_iter()
            .map(|creation| creation.join().unwrap())
            .collect()
    });
    assert_eq!(made.iter().filter(|made| **made).count(), 1, "{made:?}");
}

/// A removal stopped half way, by a file another program holds, still takes the
/// registration (ADR 0099): the branch is free and what is left is an ordinary folder.
#[cfg(unix)]
#[test]
fn a_removal_stopped_half_way_frees_the_branch() {
    use std::os::unix::fs::PermissionsExt as _;
    let temp = TempDirectory::new("worktree-partial-removal");
    let parent = empty_repository(&temp.path().join("repository"), None);
    let (child, _, _) =
        create_worktree(&parent, "stuck", None, Some(&temp.path().join("worktrees"))).unwrap();
    let held = child.root().join("held");
    fs::create_dir(&held).unwrap();
    fs::write(held.join("file"), "in use\n").unwrap();
    fs::set_permissions(&held, fs::Permissions::from_mode(0o555)).unwrap();

    let error = remove_worktree(&parent, &child, true).unwrap_err();
    assert!(
        error.to_string().contains("failed to remove worktree"),
        "{error}"
    );
    assert!(held.join("file").exists(), "what was held stays");
    assert!(!child.git_directory().exists(), "the registration goes");
    assert!(!condr_core::branch_is_checked_out(&parent, "stuck").unwrap());
    fs::set_permissions(&held, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn failed_worktree_registration_removes_only_its_own_directories() {
    let temp = TempDirectory::new("worktree-registration-failure");
    let parent = empty_repository(&temp.path().join("repository"), None);
    let (previous, _, _) = create_worktree(&parent, "existing", None, None).unwrap();
    let root = temp.path().join("blocked");
    fs::write(&root, "existing file").unwrap();
    let registrations = parent.git_directory().join("worktrees");
    let existing = previous.git_directory().to_path_buf();
    fs::write(existing.join("keep"), "existing registration").unwrap();

    // Repeating the failure must not accumulate partially registered worktrees.
    for _ in 0..2 {
        let error = create_worktree(&parent, "new-branch", None, Some(&root)).unwrap_err();
        assert!(
            error.to_string().contains("failed to create the worktree"),
            "{error}"
        );
        assert_eq!(fs::read_to_string(&root).unwrap(), "existing file");
        let entries = fs::read_dir(&registrations)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect::<Vec<_>>();
        assert_eq!(entries, vec![existing.clone()]);
        assert!(
            gix::open(parent.root())
                .unwrap()
                .try_find_reference("refs/heads/new-branch")
                .unwrap()
                .is_none(),
            "the branch made for it goes with it"
        );
        assert!(previous.root().exists());
        assert_eq!(
            fs::read_to_string(existing.join("keep")).unwrap(),
            "existing registration"
        );
    }
}

#[test]
fn failed_worktree_checkout_removes_its_registration_and_destination() {
    let temp = TempDirectory::new("worktree-checkout-failure");
    // A readable commit whose tree object is missing fails after registration succeeded.
    let missing_tree =
        gix::ObjectId::from_hex(b"1111111111111111111111111111111111111111").unwrap();
    let parent = empty_repository(&temp.path().join("repository"), Some(missing_tree));
    let root = temp.path().join("worktrees");
    let error = create_worktree(&parent, "new-branch", None, Some(&root)).unwrap_err();
    assert!(
        error.to_string().contains(&missing_tree.to_string()),
        "{error}"
    );
    assert!(!worktree_destination(parent.root(), "new-branch", Some(&root)).exists());
    assert_eq!(
        fs::read_dir(parent.git_directory().join("worktrees"))
            .unwrap()
            .count(),
        0
    );
    assert!(
        gix::open(parent.root())
            .unwrap()
            .try_find_reference("refs/heads/new-branch")
            .unwrap()
            .is_none(),
        "the branch made for it goes with it"
    );
}

#[test]
fn discovery_reports_detached_heads_and_fingerprints_branch_switches() {
    let temp = TempDirectory::new("git-head");
    let repository = temp.path().join("repository");
    fs::create_dir_all(&repository).unwrap();
    git(&repository, ["init"]);
    git(&repository, ["config", "user.name", "Condr Tests"]);
    git(
        &repository,
        ["config", "user.email", "condr@example.invalid"],
    );
    git(&repository, ["branch", "-M", "main"]);
    // Unborn branch: no commits yet, but HEAD already names it.
    assert_eq!(
        discover_repository(&repository).unwrap().unwrap().branch(),
        Some("main")
    );
    fs::write(repository.join("README.md"), "condr\n").unwrap();
    git(&repository, ["add", "README.md"]);
    git(&repository, ["commit", "-m", "initial"]);

    let on_main = discover_repository(&repository).unwrap().unwrap();
    let initial = on_main.fingerprint(None).unwrap();
    assert_eq!(on_main.fingerprint(None).unwrap(), initial);
    std::thread::sleep(std::time::Duration::from_millis(20));
    // Committing on the same branch does not rewrite HEAD, but it moves the head.
    fs::write(repository.join("README.md"), "again\n").unwrap();
    git(&repository, ["commit", "-am", "second"]);
    let before = on_main.fingerprint(None).unwrap();
    assert_ne!(before, initial);

    std::thread::sleep(std::time::Duration::from_millis(20));
    git(&repository, ["checkout", "-b", "feature/nested"]);
    assert_eq!(
        discover_repository(&repository).unwrap().unwrap().branch(),
        Some("feature/nested")
    );
    git(&repository, ["checkout", "--detach"]);
    let detached = discover_repository(&repository).unwrap().unwrap();
    assert_eq!(detached.branch(), None);
    assert_ne!(detached.fingerprint(None).unwrap(), before);
    assert!(
        discover_repository(repository.join(".git"))
            .unwrap()
            .is_none()
    );
}

#[test]
fn discovery_counts_divergence_from_the_local_upstream_ref() {
    let temp = TempDirectory::new("git-upstream");
    let remote = temp.path().join("remote.git");
    let repository = temp.path().join("repository");
    fs::create_dir_all(&remote).unwrap();
    fs::create_dir_all(&repository).unwrap();
    git(&remote, ["init", "--bare", "-b", "main"]);
    git(&repository, ["init", "-b", "main"]);
    git(&repository, ["config", "user.name", "Condr Tests"]);
    git(
        &repository,
        ["config", "user.email", "condr@example.invalid"],
    );
    fs::write(repository.join("README.md"), "condr\n").unwrap();
    git(&repository, ["add", "README.md"]);
    git(&repository, ["commit", "-m", "initial"]);
    // No upstream yet: the branch exists but has nothing to diverge from.
    assert_eq!(
        discover_repository(&repository)
            .unwrap()
            .unwrap()
            .upstream(),
        None
    );

    let remote_url = remote.to_string_lossy().replace('\\', "/");
    git(&repository, ["remote", "add", "origin", &remote_url]);
    git(&repository, ["push", "-u", "origin", "main"]);
    let in_sync = discover_repository(&repository).unwrap().unwrap();
    assert_eq!(
        in_sync.upstream(),
        Some(GitUpstream {
            ahead: 0,
            behind: 0
        })
    );
    let synced = in_sync.fingerprint(None).unwrap();

    // Two local commits, one of them also pushed elsewhere and fetched back as remote work.
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(repository.join("README.md"), "ahead\n").unwrap();
    git(&repository, ["commit", "-am", "ahead"]);
    assert_eq!(
        discover_repository(&repository)
            .unwrap()
            .unwrap()
            .upstream(),
        Some(GitUpstream {
            ahead: 1,
            behind: 0
        })
    );

    let other = temp.path().join("other");
    git(temp.path(), ["clone", "-q", &remote_url, "other"]);
    git(&other, ["config", "user.name", "Condr Tests"]);
    git(&other, ["config", "user.email", "condr@example.invalid"]);
    fs::write(other.join("OTHER.md"), "behind\n").unwrap();
    git(&other, ["add", "OTHER.md"]);
    git(&other, ["commit", "-m", "behind"]);
    git(&other, ["push", "-q", "origin", "main"]);
    // Fetching rewrites the remote-tracking ref, so the fingerprint moves without a checkout.
    std::thread::sleep(std::time::Duration::from_millis(20));
    git(&repository, ["fetch", "-q", "origin"]);
    assert_ne!(in_sync.fingerprint(None).unwrap(), synced);
    assert_eq!(
        discover_repository(&repository)
            .unwrap()
            .unwrap()
            .upstream(),
        Some(GitUpstream {
            ahead: 1,
            behind: 1
        })
    );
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
        "Git failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn git_stdout<const N: usize>(cwd: &Path, args: [&str; N]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "Git failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn git_status<const N: usize>(cwd: &Path, args: [&str; N]) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .status()
        .unwrap()
        .success()
}

#[test]
fn worktree_destination_follows_the_configured_root_kind() {
    let repo = Path::new("/srv/code/condr");
    assert_eq!(
        worktree_destination(repo, "feature/x", None),
        PathBuf::from("/srv/code/condr.worktrees/feature-x")
    );
    let shared = if cfg!(windows) {
        "C:/data/worktrees"
    } else {
        "/data/worktrees"
    };
    assert_eq!(
        worktree_destination(repo, "feature/x", Some(Path::new(shared))),
        Path::new(shared).join("condr").join("feature-x")
    );
    assert_eq!(
        worktree_destination(repo, "feature/x", Some(Path::new(".."))),
        PathBuf::from("/srv/code/condr/../feature-x")
    );
    assert_eq!(
        worktree_destination(repo, "feature/x", Some(Path::new(".worktrees"))),
        PathBuf::from("/srv/code/condr/.worktrees/feature-x")
    );
    let home = dirs::home_dir().unwrap();
    assert_eq!(
        worktree_destination(repo, "feature/x", Some(Path::new("~/worktrees"))),
        home.join("worktrees").join("condr").join("feature-x")
    );
    // `~user` is a literal directory name, not a home shorthand.
    assert_eq!(
        worktree_destination(repo, "feature/x", Some(Path::new("~other"))),
        PathBuf::from("/srv/code/condr/~other/feature-x")
    );
}
