use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::SystemTime;

use super::GitUpstream;
use super::changes::{GitChangeEntry, GitChanges};
use gix::bstr::ByteSlice as _;
use gix::refs::transaction::PreviousValue;
use relative_path::{RelativePath, RelativePathBuf};

/// Modification times of the files that move the branch, its head or its upstream. Equal
/// fingerprints mean a rediscovery would report the same branch and ahead/behind counts, so
/// the caller can skip opening the repository.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GitFingerprint(pub(super) Vec<Option<SystemTime>>);

/// What a Workspace's base view compares against (ADR 0034): the branch it forked from and
/// the merge base of `HEAD` with it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GitBase {
    /// As a person reads it: `main`, `origin/main`.
    name: String,
    /// The full ref name, also the loose ref file a commit or fetch rewrites under the
    /// common directory.
    reference: PathBuf,
    pub(super) merge_base: gix::ObjectId,
    /// Commits on `HEAD` the base lacks, and on the base `HEAD` lacks (ADR 0083).
    ahead: u32,
    behind: u32,
}

impl GitBase {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn ahead(&self) -> u32 {
        self.ahead
    }

    pub fn behind(&self) -> u32 {
        self.behind
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GitRepository {
    pub(super) root: PathBuf,
    git_directory: PathBuf,
    common_directory: PathBuf,
    linked_worktree: bool,
    branch: Option<String>,
    /// The upstream's full ref name (`refs/remotes/origin/main`), also the loose ref file a
    /// fetch or push rewrites under the common directory.
    upstream_ref: Option<PathBuf>,
    upstream: Option<GitUpstream>,
    /// The commit `HEAD` points at, as hex; `None` while `HEAD` is unborn (ADR 0046).
    head: Option<String>,
    /// Where the work tree sits under the Root it was found for, `api`; empty when that
    /// Root is inside it (ADR 0073).
    directory: RelativePathBuf,
    /// Where that Root sits in the work tree, `packages/web`; empty unless the Root is
    /// below the work tree's top. The Workspace sees only what is under it.
    scope: RelativePathBuf,
    /// The directories under the Root that hold repositories of their own, which this one
    /// leaves to them; only the Root's own repository has any.
    nested: Vec<RelativePathBuf>,
}

impl GitRepository {
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn branch(&self) -> Option<&str> {
        self.branch.as_deref()
    }

    pub fn is_linked_worktree(&self) -> bool {
        self.linked_worktree
    }

    /// Where this work tree's `HEAD` and index live: under the root for the main worktree,
    /// under the common directory for a linked one.
    pub fn git_directory(&self) -> &Path {
        &self.git_directory
    }

    pub fn upstream(&self) -> Option<GitUpstream> {
        self.upstream
    }

    pub fn head(&self) -> Option<&str> {
        self.head.as_deref()
    }

    /// The work tree's directory under the Root, `api`; empty when the Root is inside it.
    pub fn directory(&self) -> &RelativePath {
        &self.directory
    }

    /// A Root-relative path as the work tree names it; `None` outside what the Workspace
    /// sees of this repository.
    pub fn to_repository(&self, path: &RelativePath) -> Option<RelativePathBuf> {
        let inside = path.strip_prefix(&self.directory).ok()?;
        (!self.leaves(path)).then(|| joined(&self.scope, inside))
    }

    /// A work-tree path as the Root names it; `None` when it lies outside the Root or in a
    /// repository nested under it.
    pub fn to_workspace(&self, path: &RelativePath) -> Option<RelativePathBuf> {
        let inside = path.strip_prefix(&self.scope).ok()?;
        Some(joined(&self.directory, inside)).filter(|path| !self.leaves(path))
    }

    /// Whether a Root-relative path lies in a repository nested under this one.
    fn leaves(&self, path: &RelativePath) -> bool {
        self.nested.iter().any(|nested| path.starts_with(nested))
    }

    /// `changes` with work-tree paths, kept to what lies under the Root and named from it;
    /// an old path outside the Root is dropped.
    pub(super) fn workspace_changes(&self, changes: GitChanges) -> GitChanges {
        let entries = changes
            .entries
            .into_iter()
            .filter_map(|entry| {
                Some(GitChangeEntry {
                    path: self.to_workspace(&entry.path)?,
                    old_path: entry.old_path.and_then(|old| self.to_workspace(&old)),
                    ..entry
                })
            })
            .collect();
        GitChanges {
            entries,
            truncated: changes.truncated,
        }
    }

    /// `None` only when a HEAD file is unreadable; the other files are optional and their
    /// appearance or disappearance is itself a change. `base` adds the ref the base view
    /// follows, so a fetch or commit that moves it counts.
    pub fn fingerprint(&self, base: Option<&GitBase>) -> Option<GitFingerprint> {
        let modified = |path: PathBuf| fs::metadata(path).and_then(|meta| meta.modified()).ok();
        let mut times = vec![
            Some(modified(self.git_directory.join("HEAD"))?),
            Some(modified(self.common_directory.join("HEAD"))?),
            // Commits, resets and pulls move the head without rewriting HEAD: the reflog and
            // the branch's loose ref record them. Fetch and push rewrite the upstream's loose
            // ref; `pack-refs` folds either into packed-refs. Reftable keeps all of it in its
            // table lists.
            modified(self.git_directory.join("logs/HEAD")),
            modified(self.common_directory.join("packed-refs")),
            modified(self.common_directory.join("config")),
            modified(self.git_directory.join("reftable/tables.list")),
            modified(self.common_directory.join("reftable/tables.list")),
        ];
        if let Some(branch) = &self.branch {
            times.push(modified(
                self.common_directory.join("refs/heads").join(branch),
            ));
        }
        if let Some(upstream) = &self.upstream_ref {
            times.push(modified(self.common_directory.join(upstream)));
        }
        if let Some(base) = base {
            times.push(modified(self.common_directory.join(&base.reference)));
        }
        Some(GitFingerprint(times))
    }

    /// The Workspace's base (ADR 0034): `recorded`, the branch Condr forked a Managed
    /// Worktree from, else the branch the default remote's `HEAD` names, else a local
    /// `main`, else `master`. `None` on an unborn branch, when the base is the current
    /// branch or its upstream, or when the two histories share no commit.
    pub fn base(&self, recorded: Option<&str>) -> Result<Option<GitBase>, GitError> {
        let repo = self.open()?;
        let Ok(head) = repo.head_id() else {
            return Ok(None);
        };
        let Some(reference) = self.foreign_base(&repo, recorded)? else {
            return Ok(None);
        };
        let full_name = PathBuf::from(reference.name().as_bstr().to_str_lossy().as_ref());
        let name = reference.name().shorten().to_str_lossy().into_owned();
        let tip = reference.into_fully_peeled_id().map_err(git_error)?;
        let merge_base = match repo.merge_base(head, tip) {
            Ok(merge_base) => merge_base.detach(),
            Err(gix::repository::merge_base::Error::NotFound { .. }) => return Ok(None),
            Err(error) => return Err(git_error(error)),
        };
        let (head, tip) = (head.detach(), tip.detach());
        Ok(Some(GitBase {
            name,
            reference: full_name,
            merge_base,
            ahead: count_commits(&repo, head, tip)?,
            behind: count_commits(&repo, tip, head)?,
        }))
    }

    /// The base reference, unless it is the current branch or its upstream, which a
    /// branch cannot be measured against.
    fn foreign_base<'repo>(
        &self,
        repo: &'repo gix::Repository,
        recorded: Option<&str>,
    ) -> Result<Option<gix::Reference<'repo>>, GitError> {
        let Some(reference) = base_reference(repo, recorded)? else {
            return Ok(None);
        };
        let full_name = PathBuf::from(reference.name().as_bstr().to_str_lossy().as_ref());
        let current = self
            .branch
            .as_ref()
            .map(|branch| PathBuf::from(format!("refs/heads/{branch}")));
        if current.as_ref() == Some(&full_name) || self.upstream_ref.as_ref() == Some(&full_name) {
            return Ok(None);
        }
        Ok(Some(reference))
    }

    pub(super) fn open(&self) -> Result<gix::Repository, GitError> {
        gix::open(&self.git_directory).map_err(git_error)
    }

    /// The repository to write refs in. A reflog needs a committer, which gix does not make
    /// up as git does, so a person who never set `user.name` and `user.email` gets gix's
    /// generic one rather than a refused branch.
    fn open_for_writing(&self) -> Result<gix::Repository, GitError> {
        let mut repo = self.open()?;
        repo.committer_or_set_generic_fallback()
            .map_err(git_error)?;
        Ok(repo)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GitError(pub(super) String);

impl fmt::Display for GitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for GitError {}

pub(super) fn git_error(error: impl fmt::Display) -> GitError {
    GitError(error.to_string())
}

/// Absolute, symlink-free and without `..`, so two spellings of one directory compare equal.
fn real_path(path: &Path) -> Result<PathBuf, GitError> {
    gix::path::realpath(path).map_err(|error| GitError(format!("cannot resolve path: {error}")))
}

/// `prefix` and `path` as one path, without the trailing `/` joining an empty one leaves.
fn joined(prefix: &RelativePath, path: &RelativePath) -> RelativePathBuf {
    if prefix.as_str().is_empty() {
        path.to_relative_path_buf()
    } else if path.as_str().is_empty() {
        prefix.to_relative_path_buf()
    } else {
        prefix.join(path)
    }
}

/// The repositories a Workspace whose Root Directory is `root` shows (ADR 0073): the one
/// the Root is in, if any, first, then each one whose work tree's top is a directory right
/// under it, by name. A child that cannot be read is left out, so one broken repository
/// hides no other.
pub fn workspace_repositories(root: impl AsRef<Path>) -> Result<Vec<GitRepository>, GitError> {
    let root = root.as_ref();
    let own = discover_repository(root)?;
    let mut names: Vec<String> = fs::read_dir(root)
        .map_err(|error| GitError(format!("cannot list {}: {error}", root.display())))?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        // A `.git` directory or file; checked before gix opens anything, as most children
        // are not repositories.
        .filter(|name| root.join(name).join(".git").exists())
        .collect();
    names.sort();
    let mut repositories = Vec::new();
    for name in names {
        match discover_repository(root.join(&name)) {
            // A link into another repository's subdirectory is not a work tree's top.
            Ok(Some(mut repository)) if repository.scope.as_str().is_empty() => {
                repository.directory = RelativePathBuf::from(name);
                repositories.push(repository);
            }
            Ok(_) => {}
            Err(error) => tracing::warn!("cannot read the repository {name}: {error}"),
        }
    }
    if let Some(mut own) = own {
        own.nested = repositories
            .iter()
            .map(|nested| nested.directory.clone())
            .collect();
        repositories.insert(0, own);
    }
    Ok(repositories)
}

/// The repository whose work tree contains `path`; `None` outside any work tree, which
/// includes a path inside a `.git` directory. Paths its methods take and give are relative
/// to `path`.
pub fn discover_repository(path: impl AsRef<Path>) -> Result<Option<GitRepository>, GitError> {
    let path = real_path(path.as_ref())?;
    let repo = match gix::discover(&path) {
        Ok(repo) => repo,
        Err(gix::discover::Error::Discover(_)) => return Ok(None),
        Err(error) => return Err(git_error(error)),
    };
    let Some(root) = repo.workdir() else {
        return Ok(None);
    };
    // gix keeps paths as the `.git` and `commondir` files spell them; one spelling per
    // directory keeps `GitRepository` comparable and `..` out of the way.
    let root = real_path(root)?;
    let git_directory = real_path(repo.git_dir())?;
    let common_directory = real_path(repo.common_dir())?;
    if path.starts_with(&git_directory) {
        return Ok(None);
    }
    let scope = path
        .strip_prefix(&root)
        .ok()
        .and_then(|scope| RelativePathBuf::from_path(scope).ok())
        .ok_or_else(|| GitError(format!("{} is outside its work tree", path.display())))?;
    let linked_worktree = repo.kind() == gix::repository::Kind::LinkedWorkTree;

    // `ref: refs/heads/<name>` names the branch, an unborn one too; a detached HEAD has none.
    let head_name = repo.head_name().map_err(git_error)?;
    let branch = head_name
        .as_ref()
        .map(|name| name.shorten().to_str_lossy().into_owned());
    let (upstream_ref, upstream) = match &head_name {
        Some(name) => upstream_of(&repo, name.as_ref())?,
        None => (None, None),
    };

    let head = repo.head_id().ok().map(|id| id.to_string());

    Ok(Some(GitRepository {
        root,
        git_directory,
        common_directory,
        linked_worktree,
        branch,
        upstream_ref,
        upstream,
        head,
        directory: RelativePathBuf::new(),
        scope,
        nested: Vec::new(),
    }))
}

/// The branch's configured upstream and how far the two have diverged. A branch without an
/// upstream has neither; a `gone` upstream (configured, ref missing) names it but has no counts,
/// as does an unborn branch.
fn upstream_of(
    repo: &gix::Repository,
    branch: &gix::refs::FullNameRef,
) -> Result<(Option<PathBuf>, Option<GitUpstream>), GitError> {
    let Some(Ok(upstream_name)) =
        repo.branch_remote_tracking_ref_name(branch, gix::remote::Direction::Fetch)
    else {
        return Ok((None, None));
    };
    let upstream_ref = PathBuf::from(upstream_name.as_bstr().to_str_lossy().as_ref());
    let Some(upstream) = repo
        .try_find_reference(upstream_name.as_ref())
        .map_err(git_error)?
    else {
        return Ok((Some(upstream_ref), None));
    };
    let Ok(local) = repo.head_id() else {
        return Ok((Some(upstream_ref), None));
    };
    let local = local.detach();
    let upstream = upstream.into_fully_peeled_id().map_err(git_error)?.detach();
    let counts = GitUpstream {
        ahead: count_commits(repo, local, upstream)?,
        behind: count_commits(repo, upstream, local)?,
    };
    Ok((Some(upstream_ref), Some(counts)))
}

/// The first base candidate that exists, in [`GitRepository::base`]'s order. A remote's
/// `HEAD` is symbolic; the branch it names is the base. A recorded name is a local branch
/// or, for a worktree started from a remote one, a remote-tracking branch (ADR 0083).
fn base_reference<'repo>(
    repo: &'repo gix::Repository,
    recorded: Option<&str>,
) -> Result<Option<gix::Reference<'repo>>, GitError> {
    let mut candidates = Vec::new();
    if let Some(recorded) = recorded {
        candidates.push(format!("refs/heads/{recorded}"));
        candidates.push(format!("refs/remotes/{recorded}"));
    }
    if let Some(remote) = repo.remote_default_name(gix::remote::Direction::Fetch) {
        candidates.push(format!("refs/remotes/{remote}/HEAD"));
    }
    candidates.extend(["refs/heads/main".to_owned(), "refs/heads/master".to_owned()]);
    for candidate in candidates {
        let Some(reference) = repo
            .try_find_reference(candidate.as_str())
            .map_err(git_error)?
        else {
            continue;
        };
        let target = match reference.target() {
            gix::refs::TargetRef::Symbolic(target) => target.to_owned(),
            gix::refs::TargetRef::Object(_) => return Ok(Some(reference)),
        };
        if let Some(reference) = repo
            .try_find_reference(target.as_ref())
            .map_err(git_error)?
        {
            return Ok(Some(reference));
        }
    }
    Ok(None)
}

/// Commits reachable from `tip` but not from `hidden`: `git rev-list --count tip ^hidden`.
fn count_commits(
    repo: &gix::Repository,
    tip: gix::ObjectId,
    hidden: gix::ObjectId,
) -> Result<u32, GitError> {
    if tip == hidden {
        return Ok(0);
    }
    let mut count = 0;
    for commit in repo
        .rev_walk([tip])
        .with_hidden([hidden])
        .all()
        .map_err(git_error)?
    {
        commit.map_err(git_error)?;
        count += 1;
    }
    Ok(count)
}

/// Where a new checkout of `parent` for `branch` goes. Without a configured root it is
/// `<repo>.worktrees/<slug>` beside the repository, so it stays on the same volume and in
/// sight of the user. A configured root that is absolute, or starts with `~` (the home
/// directory), gathers every repository's checkouts as `<root>/<repo>/<slug>`; a relative
/// one is resolved against the repository itself and holds `<repo>/<root>/<slug>`, since
/// a per-repository place needs no repository grouping.
pub fn worktree_destination(parent: &Path, branch: &str, worktree_root: Option<&Path>) -> PathBuf {
    let repo_name = parent
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("repository");
    let slug = branch_slug(branch);
    match worktree_root {
        Some(root) => match root.strip_prefix("~") {
            // No home directory is a broken environment; the repository is the only anchor left.
            Ok(rest) => dirs::home_dir()
                .unwrap_or_else(|| parent.to_path_buf())
                .join(rest)
                .join(repo_name)
                .join(slug),
            Err(_) if root.is_absolute() => root.join(repo_name).join(slug),
            Err(_) => parent.join(root).join(slug),
        },
        None => parent
            .parent()
            .unwrap_or(parent)
            .join(format!("{repo_name}.worktrees"))
            .join(slug),
    }
}

/// `git worktree add`: registers the checkout under `<common>/worktrees/<id>` and checks
/// `branch` out into [`worktree_destination`] (ADR 0083). A local branch that exists is
/// checked out as it is, and `start` must be absent. Otherwise the branch is made: from
/// `start`, a local or remote-tracking branch, without an upstream; without `start`, from
/// the remote-tracking branch of that name, which it then tracks as `git worktree add`
/// does, else from the parent's `HEAD`. Alongside the checkout come the worktree's base
/// (ADR 0034): `start`, or the parent's branch for a branch made from `HEAD`, since a
/// branch that already existed says nothing about where it forked; and whether this call
/// made the branch, which a Task's Start undoes (ADR 0068).
pub fn create_worktree(
    parent: &GitRepository,
    branch: &str,
    start: Option<&str>,
    worktree_root: Option<&Path>,
) -> Result<(GitRepository, Option<String>, bool), GitError> {
    let destination = worktree_destination(&parent.root, branch.trim(), worktree_root);
    create_worktree_at(parent, branch, start, &destination)
}

/// [`create_worktree`] into `destination`, the folder the person chose (ADR 0087), which
/// must not exist yet.
pub fn create_worktree_at(
    parent: &GitRepository,
    branch: &str,
    start: Option<&str>,
    destination: &Path,
) -> Result<(GitRepository, Option<String>, bool), GitError> {
    if !destination.is_absolute() {
        return Err(GitError(format!(
            "worktree folder must be an absolute path: {}",
            destination.display()
        )));
    }
    if parent.is_linked_worktree() {
        return Err(GitError(
            "create a worktree from the main repository Workspace".into(),
        ));
    }
    let branch = branch.trim();
    if branch.is_empty() {
        return Err(GitError("branch name cannot be empty".into()));
    }
    let reference = branch_ref_name(branch)?;
    let start = start.map(str::trim).filter(|start| !start.is_empty());

    if destination.exists() {
        return Err(GitError(format!(
            "worktree destination already exists: {}",
            destination.display()
        )));
    }

    let changes = worktree_changes(&parent.common_directory);
    let _one_at_a_time = changes.lock().unwrap_or_else(PoisonError::into_inner);
    let repo = parent.open_for_writing()?;
    prune_worktrees(&repo);
    ensure_branch_not_checked_out(&repo, reference.as_ref())?;
    let exists = repo
        .try_find_reference(reference.as_ref())
        .map_err(git_error)?
        .is_some();
    let mut forked_from = None;
    let mut tracking = None;
    // The commit a branch this call makes starts at, so a failure can take it back.
    let mut made_at = None;
    if exists {
        if start.is_some() {
            return Err(GitError(format!(
                "branch {branch} already exists; check it out without a start point"
            )));
        }
    } else {
        let tip = match start {
            Some(start) => {
                let (tip, name) = resolve_start(&repo, start)?;
                forked_from = Some(name);
                tip
            }
            None => match remote_tracking_branch(&repo, branch)? {
                Some((remote, tip)) => {
                    tracking = Some(remote);
                    tip
                }
                None => {
                    forked_from = parent.branch.clone();
                    repo.head_id()
                        .map_err(|_| {
                            GitError("cannot create a worktree from an unborn branch".into())
                        })?
                        .detach()
                }
            },
        };
        repo.reference(
            reference.clone(),
            tip,
            PreviousValue::MustNotExist,
            format!("worktree add: created branch {branch}"),
        )
        .map_err(git_error)?;
        made_at = Some(tip);
    }
    let created_branch = !exists;

    let mut creation = WorktreeCreation::default();
    let result = (|| {
        if let Some(remote) = &tracking {
            set_upstream(&repo, branch, remote)?;
        }
        creation.register(&repo, destination, reference.as_ref())?;
        checkout_worktree(destination)?;
        let child = discover_repository(destination)?
            .ok_or_else(|| GitError("created worktree is not a Git checkout".into()))?;
        ensure_same_repository(parent, &child)?;
        creation.unlock()?;
        Ok((child, forked_from, created_branch))
    })();
    match result {
        Ok(created) => {
            creation.commit();
            Ok(created)
        }
        Err(error) => {
            let mut cleanup: Vec<String> = creation
                .rollback()
                .err()
                .map(|cleanup| cleanup.to_string())
                .into_iter()
                .collect();
            // A branch made for nothing goes too, unless something moved it since.
            if let Some(tip) = made_at
                && let Err(kept) = delete_branch_at(parent, branch, &tip.to_string())
            {
                cleanup.push(format!("cannot delete the branch {branch}: {kept}"));
            }
            if cleanup.is_empty() {
                Err(error)
            } else {
                Err(GitError(format!("{error}; {}", cleanup.join("; "))))
            }
        }
    }
}

/// Whether `branch` is checked out in `repository` or any of its worktrees, where Create
/// Worktree would refuse it.
pub fn branch_is_checked_out(repository: &GitRepository, branch: &str) -> Result<bool, GitError> {
    let reference = branch_ref_name(branch.trim())?;
    let repo = repository.open()?;
    prune_worktrees(&repo);
    Ok(ensure_branch_not_checked_out(&repo, reference.as_ref()).is_err())
}

/// The commit `branch` points at, as hex, or `None` when it does not exist.
fn branch_commit(repository: &GitRepository, branch: &str) -> Result<Option<String>, GitError> {
    let reference = branch_ref_name(branch.trim())?;
    let repo = repository.open()?;
    let Some(mut found) = repo
        .try_find_reference(reference.as_ref())
        .map_err(git_error)?
    else {
        return Ok(None);
    };
    Ok(Some(found.peel_to_id().map_err(git_error)?.to_string()))
}

/// Deletes `branch` only while it still points at `commit`: undoing a branch Condr made,
/// which keeps one anything has committed to since (ADR 0068). `Ok(false)` when it moved
/// or is gone.
pub fn delete_branch_at(
    repository: &GitRepository,
    branch: &str,
    commit: &str,
) -> Result<bool, GitError> {
    use gix::refs::transaction::{Change, RefEdit, RefLog};
    let reference = branch_ref_name(branch.trim())?;
    let commit = gix::ObjectId::from_hex(commit.as_bytes()).map_err(git_error)?;
    if branch_commit(repository, branch)? != Some(commit.to_string()) {
        return Ok(false);
    }
    repository
        .open_for_writing()?
        .edit_reference(RefEdit {
            change: Change::Delete {
                expected: PreviousValue::MustExistAndMatch(gix::refs::Target::Object(commit)),
                log: RefLog::AndReference,
            },
            name: reference,
            deref: false,
        })
        .map_err(git_error)?;
    Ok(true)
}

/// The `refs/heads/` name for a user-typed branch, rejected like `check-ref-format --branch`.
fn branch_ref_name(branch: &str) -> Result<gix::refs::FullName, GitError> {
    if branch.starts_with('-') {
        return Err(GitError(format!("invalid branch name: {branch}")));
    }
    gix::refs::FullName::try_from(format!("refs/heads/{branch}"))
        .map_err(|_| GitError(format!("invalid branch name: {branch}")))
}

/// A start point as Create Worktree names it, `main` or `origin/main`: a local branch, else
/// a remote-tracking one, as git resolves a short name. Its commit and its short name.
fn resolve_start(repo: &gix::Repository, start: &str) -> Result<(gix::ObjectId, String), GitError> {
    for candidate in [
        format!("refs/heads/{start}"),
        format!("refs/remotes/{start}"),
    ] {
        let Ok(name) = gix::refs::FullName::try_from(candidate) else {
            break;
        };
        if let Some(mut reference) = repo.try_find_reference(name.as_ref()).map_err(git_error)? {
            let tip = reference.peel_to_commit().map_err(git_error)?.id;
            return Ok((tip, start.to_owned()));
        }
    }
    Err(GitError(format!("start point {start} not found")))
}

/// The remote whose `refs/remotes/<remote>/<branch>` `git worktree add <path> <branch>` would
/// track, and its commit: the default remote's, else the only one that has it.
fn remote_tracking_branch(
    repo: &gix::Repository,
    branch: &str,
) -> Result<Option<(String, gix::ObjectId)>, GitError> {
    let default = repo
        .remote_default_name(gix::remote::Direction::Fetch)
        .map(|name| name.to_string());
    let mut found = Vec::new();
    for remote in repo.remote_names() {
        let remote = remote.to_string();
        let Ok(name) = gix::refs::FullName::try_from(format!("refs/remotes/{remote}/{branch}"))
        else {
            continue;
        };
        if let Some(mut reference) = repo.try_find_reference(name.as_ref()).map_err(git_error)? {
            let tip = reference.peel_to_commit().map_err(git_error)?.id;
            if default.as_deref() == Some(remote.as_str()) {
                return Ok(Some((remote, tip)));
            }
            found.push((remote, tip));
        }
    }
    Ok((found.len() == 1).then(|| found.remove(0)))
}

/// `branch.<branch>.remote` and `.merge` in the repository's own config, as `git branch
/// --track` writes them; under git's lock file, so a concurrent `git config` waits or fails.
fn set_upstream(repo: &gix::Repository, branch: &str, remote: &str) -> Result<(), GitError> {
    let path = repo.common_dir().join("config");
    let failed = |error: &dyn fmt::Display| {
        GitError(format!("cannot set the upstream of {branch}: {error}"))
    };
    let mut lock = gix::lock::File::acquire_to_update_resource(
        &path,
        gix::lock::acquire::Fail::AfterDurationWithBackoff(std::time::Duration::from_secs(1)),
        None,
    )
    .map_err(|error| failed(&error))?;
    let mut config = gix::config::File::from_path_no_includes(path, gix::config::Source::Local)
        .map_err(|error| failed(&error))?;
    let subsection = gix::bstr::BStr::new(branch.as_bytes());
    config
        .set_raw_value_by("branch", Some(subsection), "remote", remote)
        .map_err(|error| failed(&error))?;
    config
        .set_raw_value_by(
            "branch",
            Some(subsection),
            "merge",
            format!("refs/heads/{branch}").as_str(),
        )
        .map_err(|error| failed(&error))?;
    config.write_to(&mut lock).map_err(|error| failed(&error))?;
    lock.commit().map_err(|error| failed(&error.error))?;
    Ok(())
}

/// What `git worktree prune` drops: the registration of a linked worktree whose checkout
/// is gone, deleted without `git worktree remove`, so the branch it held is free again. A
/// locked one stays, as one on a drive not mounted, or one being made, does; so does one
/// whose `gitdir` cannot be read. What cannot go is logged.
pub(super) fn prune_worktrees(repo: &gix::Repository) {
    let Ok(worktrees) = repo.worktrees() else {
        return;
    };
    for proxy in worktrees {
        if proxy.is_locked() {
            continue;
        }
        let Ok(root) = proxy.base() else { continue };
        if root.join(".git").exists() {
            continue;
        }
        match fs::remove_dir_all(proxy.git_dir()) {
            Ok(()) => tracing::info!("pruned the worktree registration of {}", root.display()),
            Err(error) => tracing::warn!(
                "cannot prune the worktree registration {}: {error}",
                proxy.git_dir().display()
            ),
        }
    }
}

/// git refuses a second checkout of one branch; every worktree's HEAD is a symbolic ref file
/// that names it.
fn ensure_branch_not_checked_out(
    repo: &gix::Repository,
    reference: &gix::refs::FullNameRef,
) -> Result<(), GitError> {
    let checked_out =
        |head: Option<gix::refs::FullName>| head.is_some_and(|head| head.as_ref() == reference);
    if checked_out(repo.head_name().map_err(git_error)?) {
        return Err(GitError(format!(
            "branch {} is already checked out in the main worktree",
            reference.shorten()
        )));
    }
    for proxy in repo.worktrees().map_err(git_error)? {
        let worktree = proxy
            .into_repo_with_possibly_inaccessible_worktree()
            .map_err(git_error)?;
        if checked_out(worktree.head_name().map_err(git_error)?) {
            return Err(GitError(format!(
                "branch {} is already checked out in another worktree",
                reference.shorten()
            )));
        }
    }
    Ok(())
}

/// Owns only directories this creation reserved, until the checkout has been validated.
/// Shared parent directories and branches survive a failed creation.
#[derive(Default)]
struct WorktreeCreation {
    admin_directory: Option<PathBuf>,
    destination: Option<PathBuf>,
}

impl WorktreeCreation {
    /// Writes Git's linked-worktree registration: HEAD, commondir, gitdir and .git.
    fn register(
        &mut self,
        repo: &gix::Repository,
        destination: &Path,
        reference: &gix::refs::FullNameRef,
    ) -> Result<(), GitError> {
        let io = |error: std::io::Error| GitError(format!("failed to register worktree: {error}"));
        let worktrees = repo.common_dir().join("worktrees");
        let base_id = destination
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("worktree")
            .to_owned();
        let mut id = base_id.clone();
        let mut suffix = 1;
        fs::create_dir_all(&worktrees).map_err(io)?;
        let admin_directory = loop {
            let candidate = worktrees.join(&id);
            match fs::create_dir(&candidate) {
                Ok(()) => break candidate,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    id = format!("{base_id}{suffix}");
                    suffix += 1;
                }
                Err(error) => return Err(io(error)),
            }
        };
        self.admin_directory = Some(admin_directory.clone());
        // Locked until checked out, as `git worktree add` does, so a prune that runs
        // meanwhile keeps it.
        fs::write(admin_directory.join("locked"), "initializing\n").map_err(io)?;
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).map_err(io)?;
        }
        // Reserve the leaf exclusively so rollback can never delete a pre-existing checkout.
        fs::create_dir(destination).map_err(io)?;
        self.destination = Some(destination.to_path_buf());
        let dot_git = destination.join(".git");
        fs::write(
            admin_directory.join("HEAD"),
            format!("ref: {}\n", reference.as_bstr()),
        )
        .map_err(io)?;
        fs::write(admin_directory.join("commondir"), "../..\n").map_err(io)?;
        fs::write(
            admin_directory.join("gitdir"),
            format!("{}\n", git_path(&dot_git)),
        )
        .map_err(io)?;
        fs::write(dot_git, format!("gitdir: {}\n", git_path(&admin_directory))).map_err(io)?;
        Ok(())
    }

    /// The checkout is whole: the lock `register` took goes.
    fn unlock(&self) -> Result<(), GitError> {
        let Some(admin_directory) = &self.admin_directory else {
            return Ok(());
        };
        fs::remove_file(admin_directory.join("locked"))
            .map_err(|error| GitError(format!("failed to unlock the new worktree: {error}")))
    }

    fn commit(mut self) {
        self.destination = None;
        self.admin_directory = None;
    }

    fn rollback(&mut self) -> Result<(), GitError> {
        let mut failures = Vec::new();
        for path in [&mut self.destination, &mut self.admin_directory] {
            if let Some(path) = path.take()
                && let Err(error) = fs::remove_dir_all(&path)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                failures.push(format!("{}: {error}", path.display()));
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(GitError(format!(
                "failed to clean up worktree creation: {}",
                failures.join("; ")
            )))
        }
    }
}

impl Drop for WorktreeCreation {
    fn drop(&mut self) {
        if let Err(error) = self.rollback() {
            tracing::warn!("{error}");
        }
    }
}

/// git writes forward slashes on every platform and reads either.
fn git_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Fills the registered, still empty worktree with HEAD's tree and writes its index.
fn checkout_worktree(destination: &Path) -> Result<(), GitError> {
    let repo = gix::open(destination).map_err(git_error)?;
    let workdir = repo
        .workdir()
        .ok_or_else(|| GitError("registered worktree has no work tree".into()))?;
    let tree = repo.head_tree_id().map_err(git_error)?;
    let mut index = repo.index_from_tree(&tree).map_err(git_error)?;
    let mut options = repo
        .checkout_options(gix::worktree::stack::state::attributes::Source::IdMapping)
        .map_err(git_error)?;
    options.destination_is_initially_empty = true;
    gix::worktree::state::checkout(
        &mut index,
        workdir,
        repo.objects.clone().into_arc().map_err(git_error)?,
        &gix::progress::Discard,
        &gix::progress::Discard,
        &AtomicBool::new(false),
        options,
    )
    .map_err(git_error)?;
    index.write(Default::default()).map_err(git_error)?;
    Ok(())
}

pub fn open_worktree(
    parent: &GitRepository,
    path: impl AsRef<Path>,
) -> Result<GitRepository, GitError> {
    if parent.is_linked_worktree() {
        return Err(GitError(
            "open a worktree from the main repository Workspace".into(),
        ));
    }
    let child = discover_repository(path)?
        .ok_or_else(|| GitError("selected directory is not a Git worktree".into()))?;
    ensure_same_repository(parent, &child)?;
    if !child.is_linked_worktree() {
        return Err(GitError(
            "selected directory is not a linked Git worktree".into(),
        ));
    }
    Ok(child)
}

/// `git worktree remove`: the checkout and its registration go, the branch stays.
pub fn remove_worktree(parent: &GitRepository, child: &GitRepository) -> Result<(), GitError> {
    let changes = worktree_changes(&parent.common_directory);
    let _one_at_a_time = changes.lock().unwrap_or_else(PoisonError::into_inner);
    validate_worktree_removal(parent, child)?;
    delete_worktree(child)
}

/// `git worktree remove --force` (ADR 0085): the checkout goes with its uncommitted and
/// untracked files, which the person was shown first; a locked one still stays.
pub fn remove_worktree_forced(
    parent: &GitRepository,
    child: &GitRepository,
) -> Result<(), GitError> {
    let changes = worktree_changes(&parent.common_directory);
    let _one_at_a_time = changes.lock().unwrap_or_else(PoisonError::into_inner);
    validate_worktree(parent, child)?;
    delete_worktree(child)
}

/// One repository's worktrees change one at a time in this process, whichever Client asks:
/// two creations at once could check one branch out twice. The lock guards no data, so a
/// panic that poisoned it leaves nothing to distrust.
fn worktree_changes(common_directory: &Path) -> Arc<Mutex<()>> {
    static CHANGES: LazyLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> =
        LazyLock::new(Mutex::default);
    CHANGES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(common_directory.to_owned())
        .or_default()
        .clone()
}

/// The checkout's `.git` goes last, so a removal stopped half way, by a file in use,
/// leaves a worktree another removal finishes; a registration left behind is pruned.
fn delete_worktree(child: &GitRepository) -> Result<(), GitError> {
    let io = |error: std::io::Error| GitError(format!("failed to remove worktree: {error}"));
    for entry in fs::read_dir(&child.root).map_err(io)? {
        let entry = entry.map_err(io)?;
        if entry.file_name() == ".git" {
            continue;
        }
        let (path, kind) = (entry.path(), entry.file_type().map_err(io)?);
        if kind.is_dir() {
            fs::remove_dir_all(&path)
        } else {
            // A link to a directory is one on Windows.
            fs::remove_file(&path).or_else(|error| {
                if kind.is_symlink() {
                    fs::remove_dir(&path)
                } else {
                    Err(error)
                }
            })
        }
        .map_err(io)?;
    }
    fs::remove_dir_all(&child.root).map_err(io)?;
    fs::remove_dir_all(&child.git_directory).map_err(io)?;
    Ok(())
}

pub fn validate_worktree_removal(
    parent: &GitRepository,
    child: &GitRepository,
) -> Result<(), GitError> {
    validate_worktree(parent, child)?;
    if is_dirty(&child.open()?)? {
        return Err(GitError(
            "worktree has modified or untracked files; clean it before removal".into(),
        ));
    }
    Ok(())
}

fn validate_worktree(parent: &GitRepository, child: &GitRepository) -> Result<(), GitError> {
    ensure_same_repository(parent, child)?;
    if !child.is_linked_worktree() {
        return Err(GitError("only a linked Git worktree can be removed".into()));
    }
    if child.git_directory.join("locked").exists() {
        return Err(GitError(
            "worktree is locked; unlock it before removal".into(),
        ));
    }
    Ok(())
}

impl GitRepository {
    /// How many commits on `HEAD` neither its base (ADR 0034), `recorded` or the default
    /// one, nor that branch's upstream has (ADR 0085): 0 once merged into either; `None`
    /// without a base, when the base is the branch itself or its upstream, or on an
    /// unborn branch.
    pub fn unmerged_commits(&self, recorded: Option<&str>) -> Result<Option<u32>, GitError> {
        let repo = self.open()?;
        let Ok(head) = repo.head_id() else {
            return Ok(None);
        };
        let head = head.detach();
        let Some(base) = self.foreign_base(&repo, recorded)? else {
            return Ok(None);
        };
        let name = base.name().to_owned();
        let tip = base.into_fully_peeled_id().map_err(git_error)?.detach();
        let mut unmerged = count_commits(&repo, head, tip)?;
        if unmerged > 0
            && let Some(Ok(upstream)) =
                repo.branch_remote_tracking_ref_name(name.as_ref(), gix::remote::Direction::Fetch)
            && let Some(upstream) = repo
                .try_find_reference(upstream.as_ref())
                .map_err(git_error)?
        {
            let tip = upstream.into_fully_peeled_id().map_err(git_error)?.detach();
            unmerged = unmerged.min(count_commits(&repo, head, tip)?);
        }
        Ok(Some(unmerged))
    }
}

/// `git status --porcelain --untracked-files=all` is non-empty: staged changes against HEAD,
/// or any modified or untracked path in the work tree.
fn is_dirty(repo: &gix::Repository) -> Result<bool, GitError> {
    if repo.is_dirty().map_err(git_error)? {
        return Ok(true);
    }
    let mut changes = repo
        .status(gix::progress::Discard)
        .map_err(git_error)?
        .untracked_files(gix::status::UntrackedFiles::Files)
        .into_index_worktree_iter(Vec::<gix::bstr::BString>::new())
        .map_err(git_error)?;
    match changes.next() {
        None => Ok(false),
        Some(Ok(_)) => Ok(true),
        Some(Err(error)) => Err(git_error(error)),
    }
}

fn ensure_same_repository(parent: &GitRepository, child: &GitRepository) -> Result<(), GitError> {
    if parent.common_directory == child.common_directory {
        Ok(())
    } else {
        Err(GitError(format!(
            "worktree does not belong to this repository ({} vs {})",
            child.common_directory.display(),
            parent.common_directory.display()
        )))
    }
}

/// The folder a worktree of `branch` is named, as New Worktree suggests it (ADR 0087).
pub fn worktree_folder_name(branch: &str) -> String {
    branch_slug(branch)
}

fn branch_slug(branch: &str) -> String {
    let mut slug = String::new();
    for character in branch.chars() {
        if character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-') {
            slug.push(character);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-');
    // A branch made only of non-ASCII characters would otherwise land on the container itself.
    if slug.is_empty() {
        "worktree".to_owned()
    } else {
        slug.to_owned()
    }
}
