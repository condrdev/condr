//! Working-tree changes and per-file diffs (ADR 0017): `git status` folded into one status per
//! path, and one file's working tree as structured hunks, both against `HEAD` or against a
//! base's merge base (ADR 0034). Everything runs
//! through gix's attribute-aware diff pipeline, so text conversion, binary detection and
//! `diff.algorithm` behave as they do for `git`.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry as MapEntry;
use std::fs;
use std::path::{Path, PathBuf};

use gix::bstr::{BStr, BString};
use gix::diff::blob::unified_diff::{
    ConsumeHunk, ContextSize, DiffLineKind as GixLineKind, HunkHeader,
};
use gix::diff::blob::{Algorithm, Diff, InternedInput, ResourceKind, UnifiedDiff};
use gix::object::tree::EntryKind;
use relative_path::{RelativePath, RelativePathBuf};

use super::changes::*;
use super::repository::{GitBase, GitError, GitRepository, git_error};
use crate::MAX_DIFF_BYTES;

pub(super) const DIFF_CONTEXT_LINES: u32 = 3;

impl GitRepository {
    /// The working tree against `HEAD`, and against `base`'s merge base when there is one
    /// (ADR 0034): `git status` with index and worktree folded into one status per path,
    /// untracked files listed one by one, renames tracked, and per-file line counts unless
    /// a list is truncated. Both lists share one walk of the working tree; only the
    /// tree-to-index comparison runs again for the base.
    pub fn changes(
        &self,
        base: Option<&GitBase>,
    ) -> Result<(GitChanges, Option<GitChanges>), GitError> {
        let repo = self.open()?;
        let index = repo.index_or_empty().map_err(git_error)?;
        let mut head_index = Vec::new();
        let mut worktree = Vec::new();
        let iter = repo
            .status(gix::progress::Discard)
            .map_err(git_error)?
            .index(gix::worktree::IndexPersistedOrInMemory::Persisted(
                index.clone(),
            ))
            .untracked_files(gix::status::UntrackedFiles::Files)
            .into_iter(Vec::<BString>::new())
            .map_err(git_error)?;
        for item in iter {
            let item = item.map_err(git_error)?;
            let side = if matches!(item, gix::status::Item::TreeIndex(_)) {
                &mut head_index
            } else {
                &mut worktree
            };
            side.extend(fold_status_item(item).filter(|item| self.sees(item.0.as_ref())));
        }
        let head = self.workspace_changes(listed(
            &repo,
            None,
            head_index.into_iter().chain(worktree.iter().cloned()),
        )?);
        let Some(base) = base else {
            return Ok((head, None));
        };
        let tree = base_tree(&repo, base)?;
        let mut base_index = Vec::new();
        repo.tree_index_status(
            &tree,
            &index,
            None,
            gix::status::tree_index::TrackRenames::AsConfigured,
            |change, _, _| {
                base_index.extend(
                    fold_status_item(gix::status::Item::TreeIndex(change.into_owned()))
                        .filter(|item| self.sees(item.0.as_ref())),
                );
                Ok(std::ops::ControlFlow::Continue(()))
            },
        )
        .map_err(git_error)?;
        let base = listed(&repo, Some(base), base_index.into_iter().chain(worktree))?;
        Ok((head, Some(self.workspace_changes(base))))
    }

    /// Whether a work-tree path lies under the Root, which alone the Workspace sees.
    fn sees(&self, path: &BStr) -> bool {
        self.to_workspace(&git_path(path)).is_some()
    }

    /// `path` and `old_path`, relative to the Root, as the work tree names them.
    pub(super) fn diff_paths(
        &self,
        path: &RelativePath,
        old_path: Option<&RelativePath>,
    ) -> Result<(RelativePathBuf, Option<RelativePathBuf>), GitError> {
        let invalid = || GitError("invalid path for a diff".into());
        if !crate::valid_diff_path(path) || old_path.is_some_and(|old| !crate::valid_diff_path(old))
        {
            return Err(invalid());
        }
        let path = self.to_repository(path).ok_or_else(invalid)?;
        let old_path = old_path
            .map(|old| self.to_repository(old).ok_or_else(invalid))
            .transpose()?;
        Ok((path, old_path))
    }

    /// `path`'s working-tree content against `HEAD`, or against `base`'s merge base, as
    /// structured hunks. `old_path` is where that side has a renamed file, as
    /// [`GitChangeEntry::old_path`] reports it; without it a rename diffs as wholly added.
    /// A path in neither side is an error; a path in both with identical content yields no
    /// hunks.
    ///
    /// With `full_context` the file comes back as one hunk holding every line, so a viewer can
    /// fold and unfold the unchanged runs itself (ADR 0046); when that passes the size limit,
    /// the usual three lines of context are returned instead.
    pub fn file_diff(
        &self,
        path: &RelativePath,
        old_path: Option<&RelativePath>,
        base: Option<&GitBase>,
        full_context: bool,
    ) -> Result<FileDiff, GitError> {
        let (repository_path, old_path) = self.diff_paths(path, old_path)?;
        let repo = self.open()?;
        let mut differ = Differ::new(&repo, base)?;
        let content = differ.diff(&repository_path, old_path.as_deref(), |diff, input| {
            if full_context {
                let lines = input.before.len().max(input.after.len());
                let content = hunks_content(diff, input, u32::try_from(lines).unwrap_or(u32::MAX))?;
                if !matches!(content, FileDiffContent::TooLarge { .. }) {
                    return Ok(content);
                }
            }
            hunks_content(diff, input, DIFF_CONTEXT_LINES)
        })?;
        Ok(FileDiff {
            path: path.to_relative_path_buf(),
            content,
        })
    }

    /// The side [`Self::file_diff`] compares `path` with, as a checkout would write it
    /// (ADR 0050): `HEAD`'s blob, or `base`'s merge base's, at `old_path` when renamed.
    /// The filters run toward the worktree, with `path`'s attributes, because the editor
    /// holds the file in that form and only the Server can run them.
    pub fn old_file(
        &self,
        path: &RelativePath,
        old_path: Option<&RelativePath>,
        base: Option<&GitBase>,
    ) -> Result<OldFile, GitError> {
        use std::io::Read;
        let (path, old_path) = self.diff_paths(path, old_path)?;
        let (path, old_path) = (path.as_relative_path(), old_path.as_deref());
        if fs::symlink_metadata(path.to_path(&self.root)).is_ok_and(|meta| meta.is_symlink()) {
            return Ok(OldFile::None);
        }
        let repo = self.open()?;
        let tree = compared_tree(&repo, base)?;
        let Some((id, kind)) = Differ::tree_entry(tree.as_ref(), old_path.unwrap_or(path))? else {
            // A path the index tracks is added whatever the ignore rules say (`git add -f`),
            // as Changes lists it.
            let tracked = repo
                .index_or_empty()
                .map_err(git_error)?
                .entry_by_path(path.as_str().into())
                .is_some();
            let ignored = !tracked
                && self
                    .with_excludes(|_, excludes| is_excluded(excludes, &path.to_path(""), false))
                    == Some(true);
            return Ok(if ignored {
                OldFile::None
            } else {
                OldFile::Added
            });
        };
        // Checked before the blob is read, so a huge one is never loaded.
        if kind == EntryKind::Link
            || repo.find_header(id).map_err(git_error)?.size() > MAX_DIFF_BYTES
        {
            return Ok(OldFile::None);
        }
        let blob = repo.find_blob(id).map_err(git_error)?;
        let (mut pipeline, _) = repo.filter_pipeline(None).map_err(git_error)?;
        let options = gix::filter::plumbing::pipeline::convert::to_worktree::Options {
            can_delay: gix::filter::plumbing::driver::apply::Delay::Forbid,
            ..Default::default()
        };
        let mut text = Vec::new();
        // A smudge filter (git-lfs) can turn a small pointer into any size: read one byte
        // past the limit, enough to tell it is too large.
        pipeline
            .convert_to_worktree(&blob.data, repository_path(path).as_ref(), options)
            .map_err(git_error)?
            .take(MAX_DIFF_BYTES + 1)
            .read_to_end(&mut text)
            .map_err(git_error)?;
        // gix's diff pipeline calls a NUL in the first 8000 bytes binary; so does the Diff Pane.
        if text.len() as u64 > MAX_DIFF_BYTES || text[..text.len().min(8000)].contains(&0) {
            return Ok(OldFile::None);
        }
        Ok(OldFile::Text(String::from_utf8_lossy(&text).into_owned()))
    }

    /// Whether every one of `paths`, relative to the Root, is excluded by the ignore rules,
    /// so a change to them cannot change the status. `false` on any doubt.
    pub fn ignores_all<P: AsRef<Path>>(&self, paths: impl IntoIterator<Item = P>) -> bool {
        self.with_excludes(|root, excludes| {
            let mut any = false;
            for path in paths {
                let Some(path) = RelativePathBuf::from_path(path.as_ref())
                    .ok()
                    .and_then(|path| self.to_repository(&path))
                else {
                    return false;
                };
                let path = path.to_path("");
                let path = path.as_path();
                any = true;
                // A deleted path has no metadata; treating it as a file only matters for a
                // directory-only ignore pattern, where a wrong answer costs one
                // recomputation.
                let is_dir = fs::metadata(root.join(path)).is_ok_and(|meta| meta.is_dir());
                if !is_excluded(excludes, path, is_dir) {
                    return false;
                }
            }
            any
        })
        .unwrap_or(false)
    }

    /// Flags the entries of `listing`, a directory `directory` relative to the Root, that
    /// the ignore rules exclude (ADR 0018). On any doubt nothing is flagged.
    pub fn mark_ignored(&self, directory: &RelativePath, listing: &mut crate::DirectoryListing) {
        let Some(directory) = self.to_repository(directory) else {
            return;
        };
        self.with_excludes(|_, excludes| {
            for entry in &mut listing.entries {
                let path = directory.join(&entry.name).to_path("");
                entry.ignored =
                    is_excluded(excludes, &path, entry.kind == crate::FileKind::Directory);
            }
        });
    }

    /// Runs `f` with the repository's ignore stack, or `None` when it cannot be built.
    pub(super) fn with_excludes<R>(
        &self,
        f: impl FnOnce(&Path, &mut gix::AttributeStack<'_>) -> R,
    ) -> Option<R> {
        let repo = self.open().ok()?;
        let index = repo.index_or_load_from_head_or_empty().ok()?;
        let mut excludes = repo
            .excludes(
                &index,
                None,
                gix::worktree::stack::state::ignore::Source::WorktreeThenIdMappingIfNotSkipped,
            )
            .ok()?;
        Some(f(&self.root, &mut excludes))
    }
}

pub(super) fn is_excluded(
    excludes: &mut gix::AttributeStack<'_>,
    path: &Path,
    is_dir: bool,
) -> bool {
    let mode = if is_dir {
        gix::index::entry::Mode::DIR
    } else {
        gix::index::entry::Mode::FILE
    };
    matches!(excludes.at_path(path, Some(mode)), Ok(platform) if platform.is_excluded())
}

/// The wire cost of a [`DiffLine`] beyond its text.
const DIFF_LINE_OVERHEAD: u64 = 24;

/// Later statuses win when index and worktree disagree about one path.
fn status_rank(status: GitChangeStatus) -> u8 {
    match status {
        GitChangeStatus::Modified => 0,
        GitChangeStatus::Untracked => 1,
        GitChangeStatus::Deleted => 2,
        GitChangeStatus::Added => 3,
        GitChangeStatus::Renamed => 4,
        GitChangeStatus::Conflicted => 5,
    }
}

/// `git` spells repository paths with `/`, exactly as a [`RelativePathBuf`] does.
pub(super) fn git_path(path: &BStr) -> RelativePathBuf {
    RelativePathBuf::from(String::from_utf8_lossy(path).into_owned())
}

type FoldedStatus = (BString, Option<BString>, GitChangeStatus);

/// Folds status items into one entry per path: the working tree against `base`'s merge
/// base, or against `HEAD` without one. Line counts follow unless the list is truncated.
fn listed(
    repo: &gix::Repository,
    base: Option<&GitBase>,
    items: impl IntoIterator<Item = FoldedStatus>,
) -> Result<GitChanges, GitError> {
    let mut folded = BTreeMap::<RelativePathBuf, GitChangeEntry>::new();
    for (path, old_path, status) in items {
        let path = git_path(path.as_ref());
        let old_path = old_path.map(|old| git_path(old.as_ref()));
        match folded.entry(path.clone()) {
            MapEntry::Vacant(slot) => {
                slot.insert(GitChangeEntry {
                    path,
                    old_path,
                    status,
                    stat: None,
                });
            }
            MapEntry::Occupied(mut slot) => {
                let entry = slot.get_mut();
                match (entry.status, status) {
                    // Staged as new, then deleted again: nothing left against the tree.
                    (GitChangeStatus::Added, GitChangeStatus::Deleted)
                    | (GitChangeStatus::Deleted, GitChangeStatus::Added) => {
                        slot.remove();
                    }
                    (current, next) if status_rank(next) > status_rank(current) => {
                        entry.status = next;
                        if old_path.is_some() {
                            entry.old_path = old_path;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    let truncated = folded.len() > MAX_GIT_CHANGES;
    let mut entries: Vec<GitChangeEntry> = folded.into_values().take(MAX_GIT_CHANGES).collect();
    if !truncated {
        let mut differ = Differ::new(repo, base)?;
        for entry in &mut entries {
            entry.stat = differ.stat(entry).ok().flatten();
        }
    }
    Ok(GitChanges { entries, truncated })
}

/// The tree a base view compares against: the merge base's.
fn base_tree(repo: &gix::Repository, base: &GitBase) -> Result<gix::ObjectId, GitError> {
    repo.find_commit(base.merge_base)
        .map_err(git_error)?
        .tree_id()
        .map(gix::Id::detach)
        .map_err(git_error)
}

/// What the working tree is compared with: the merge base's tree, else `HEAD`'s, which an
/// unborn branch lacks.
fn compared_tree<'repo>(
    repo: &'repo gix::Repository,
    base: Option<&GitBase>,
) -> Result<Option<gix::Tree<'repo>>, GitError> {
    Ok(match base {
        Some(base) => Some(repo.find_tree(base_tree(repo, base)?).map_err(git_error)?),
        None => repo.head_tree().ok(),
    })
}

fn fold_status_item(item: gix::status::Item) -> Option<FoldedStatus> {
    use gix::diff::index::Change as IndexChange;
    use gix::dir::entry::{Kind, Status};
    use gix::status::index_worktree::{Item as WorktreeItem, RewriteSource};
    use gix::status::plumbing::index_as_worktree::{Change, EntryStatus};

    Some(match item {
        gix::status::Item::TreeIndex(change) => match change {
            IndexChange::Addition { location, .. } => {
                (location.into_owned(), None, GitChangeStatus::Added)
            }
            IndexChange::Deletion { location, .. } => {
                (location.into_owned(), None, GitChangeStatus::Deleted)
            }
            IndexChange::Modification { location, .. } => {
                (location.into_owned(), None, GitChangeStatus::Modified)
            }
            IndexChange::Rewrite {
                source_location,
                location,
                ..
            } => (
                location.into_owned(),
                Some(source_location.into_owned()),
                GitChangeStatus::Renamed,
            ),
        },
        gix::status::Item::IndexWorktree(item) => match item {
            WorktreeItem::Modification {
                rela_path, status, ..
            } => {
                let status = match status {
                    EntryStatus::Conflict { .. } => GitChangeStatus::Conflicted,
                    EntryStatus::Change(Change::Removed) => GitChangeStatus::Deleted,
                    EntryStatus::Change(_) => GitChangeStatus::Modified,
                    EntryStatus::IntentToAdd => GitChangeStatus::Added,
                    EntryStatus::NeedsUpdate(_) => return None,
                };
                (rela_path, None, status)
            }
            WorktreeItem::DirectoryContents { entry, .. } => {
                if entry.status != Status::Untracked
                    || !matches!(entry.disk_kind, Some(Kind::File | Kind::Symlink))
                {
                    return None;
                }
                (entry.rela_path, None, GitChangeStatus::Untracked)
            }
            WorktreeItem::Rewrite {
                source,
                dirwalk_entry,
                ..
            } => {
                let old = match source {
                    RewriteSource::RewriteFromIndex {
                        source_rela_path, ..
                    } => source_rela_path,
                    RewriteSource::CopyFromDirectoryEntry {
                        source_dirwalk_entry,
                        ..
                    } => source_dirwalk_entry.rela_path,
                };
                (dirwalk_entry.rela_path, Some(old), GitChangeStatus::Renamed)
            }
        },
    })
}

/// The change from `old` to `new` as a diff's hunks, for the two texts an agent CLI gives in
/// place of one (ADR 0115). Empty past the size limit, as when nothing changed.
pub fn text_hunks(old: &str, new: &str) -> Vec<DiffHunk> {
    let input = InternedInput::new(old.as_bytes(), new.as_bytes());
    let diff = Diff::compute(Algorithm::Histogram, &input);
    match hunks_content(&diff, &input, DIFF_CONTEXT_LINES) {
        Ok(FileDiffContent::Text { hunks }) => hunks,
        _ => Vec::new(),
    }
}

/// The diff as hunks with `context` lines around each change, or the placeholder for hunks
/// past the size limit.
pub(super) fn hunks_content(
    diff: &Diff,
    input: &InternedInput<&[u8]>,
    context: u32,
) -> Result<FileDiffContent, GitError> {
    let hunks = UnifiedDiff::new(
        diff,
        input,
        HunkCollector::default(),
        ContextSize::symmetrical(context),
    )
    .consume()
    .map_err(git_error)?;
    // Two small sides can still produce more hunk text than a protocol frame holds (a file
    // of one-byte lines); the same cap applies to the output.
    let bytes = hunks
        .iter()
        .flat_map(|hunk| &hunk.lines)
        .map(|line| line.text.len() as u64 + DIFF_LINE_OVERHEAD)
        .sum::<u64>();
    if bytes > MAX_DIFF_BYTES {
        return Ok(FileDiffContent::TooLarge { bytes });
    }
    Ok(FileDiffContent::Text { hunks })
}

/// Diffs the blobs of `HEAD`, or of a base's merge base, against worktree files; or a
/// commit's blobs against its first parent's (ADR 0046).
pub(super) struct Differ<'repo> {
    repo: &'repo gix::Repository,
    /// `None` on an unborn branch or for a root commit: everything is new.
    head_tree: Option<gix::Tree<'repo>>,
    /// The commit's tree; `None` compares against the worktree.
    new_tree: Option<gix::Tree<'repo>>,
    cache: gix::diff::blob::Platform,
    workdir: PathBuf,
}

impl<'repo> Differ<'repo> {
    /// `commit` against its first parent, both from the object database.
    pub(super) fn commit(
        repo: &'repo gix::Repository,
        commit: &gix::Commit<'repo>,
    ) -> Result<Self, GitError> {
        let head_tree = match commit.parent_ids().next() {
            Some(parent) => Some(
                parent
                    .object()
                    .map_err(git_error)?
                    .peel_to_tree()
                    .map_err(git_error)?,
            ),
            None => None,
        };
        Ok(Self {
            repo,
            head_tree,
            new_tree: Some(commit.tree().map_err(git_error)?),
            cache: repo
                .diff_resource_cache_for_tree_diff()
                .map_err(git_error)?,
            workdir: PathBuf::new(),
        })
    }

    pub(super) fn new(
        repo: &'repo gix::Repository,
        base: Option<&GitBase>,
    ) -> Result<Self, GitError> {
        let workdir = repo
            .workdir()
            .ok_or_else(|| GitError("repository has no work tree".into()))?
            .to_path_buf();
        let head_tree = compared_tree(repo, base)?;
        let cache = repo
            .diff_resource_cache(
                gix::diff::blob::pipeline::Mode::ToGit,
                gix::diff::blob::pipeline::WorktreeRoots {
                    old_root: None,
                    new_root: Some(workdir.clone()),
                },
            )
            .map_err(git_error)?;
        Ok(Self {
            repo,
            head_tree,
            new_tree: None,
            cache,
            workdir,
        })
    }

    /// `path` in `tree`: its blob and mode, or `None` when the tree lacks the path.
    fn tree_entry(
        tree: Option<&gix::Tree<'repo>>,
        path: &RelativePath,
    ) -> Result<Option<(gix::ObjectId, EntryKind)>, GitError> {
        let Some(tree) = tree else {
            return Ok(None);
        };
        let Some(entry) = tree
            .lookup_entry_by_path(path.as_str())
            .map_err(git_error)?
        else {
            return Ok(None);
        };
        let kind = entry.mode().kind();
        if !matches!(
            kind,
            EntryKind::Blob | EntryKind::BlobExecutable | EntryKind::Link
        ) {
            return Ok(None);
        }
        Ok(Some((entry.object_id(), kind)))
    }

    /// The worktree side of `path`: its mode, or `None` when the file is gone.
    fn worktree_kind(&self, path: &RelativePath) -> Option<EntryKind> {
        let metadata = fs::symlink_metadata(path.to_path(&self.workdir)).ok()?;
        if metadata.file_type().is_symlink() {
            Some(EntryKind::Link)
        } else if metadata.is_file() {
            Some(EntryKind::Blob)
        } else {
            None
        }
    }

    /// Runs `render` over the internal diff of `path`, or returns the placeholder that says
    /// why there is none. `old_path` is where `HEAD` has the file when it was renamed.
    pub(super) fn diff<T>(
        &mut self,
        path: &RelativePath,
        old_path: Option<&RelativePath>,
        render: impl FnOnce(&Diff, &InternedInput<&[u8]>) -> Result<T, GitError>,
    ) -> Result<T, GitError>
    where
        T: From<FileDiffContent>,
    {
        use gix::diff::blob::platform::prepare_diff::Operation;
        use gix::diff::blob::platform::resource::Data;

        let head = Self::tree_entry(self.head_tree.as_ref(), old_path.unwrap_or(path))?;
        let new = match &self.new_tree {
            Some(tree) => Self::tree_entry(Some(tree), path)?,
            None => self
                .worktree_kind(path)
                .map(|kind| (gix::ObjectId::null(self.repo.object_hash()), kind)),
        };
        if head.is_none() && new.is_none() {
            return Err(GitError(format!(
                "{} is on neither side of the diff",
                path.as_str()
            )));
        }
        let rela_path = repository_path(path);
        let old_rela_path = old_path.map_or_else(|| rela_path.clone(), repository_path);
        let null = gix::ObjectId::null(self.repo.object_hash());
        let (old_id, old_kind) = head.unwrap_or((null, EntryKind::Blob));
        self.cache
            .set_resource(
                Some(old_id),
                old_kind,
                old_rela_path.as_ref(),
                ResourceKind::OldOrSource,
                &self.repo.objects,
            )
            .map_err(|error| git_error(gix::Error::from(error)))?;
        // A null id with a worktree root reads the file from disk; without one, from a
        // commit's tree, it is a missing side.
        let (new_id, new_kind) = new.unwrap_or((null, EntryKind::Blob));
        self.cache
            .set_resource(
                Some(new_id),
                new_kind,
                rela_path.as_ref(),
                ResourceKind::NewOrDestination,
                &self.repo.objects,
            )
            .map_err(|error| git_error(gix::Error::from(error)))?;
        let outcome = self
            .cache
            .prepare_diff()
            .map_err(|error| git_error(gix::Error::from(error)))?;
        for side in [&outcome.old.data, &outcome.new.data] {
            if let Data::Binary { size } = side
                && *size > MAX_DIFF_BYTES
            {
                return Ok(FileDiffContent::TooLarge { bytes: *size }.into());
            }
        }
        match outcome.operation {
            Operation::InternalDiff { algorithm, change } => {
                let input = change.patch_input();
                let diff = Diff::compute(algorithm, &input);
                render(&diff, &input)
            }
            // The work-tree file went away after the listing named it.
            Operation::NeitherExists => Err(GitError(format!(
                "{} is on neither side of the diff",
                path.as_str()
            ))),
            Operation::ExternalCommand { .. } | Operation::SourceOrDestinationIsBinary => {
                Ok(FileDiffContent::Binary.into())
            }
        }
    }

    pub(super) fn stat(&mut self, entry: &GitChangeEntry) -> Result<Option<GitDiffStat>, GitError> {
        if entry.status == GitChangeStatus::Conflicted {
            return Ok(None);
        }
        let counted: StatOutcome =
            self.diff(&entry.path, entry.old_path.as_deref(), |diff, _| {
                Ok(StatOutcome(Some(GitDiffStat {
                    added: diff.count_additions(),
                    deleted: diff.count_removals(),
                })))
            })?;
        Ok(counted.0)
    }
}

/// gix wants repository paths `/`-separated whatever the platform, as they already are.
fn repository_path(path: &RelativePath) -> BString {
    BString::from(path.as_str())
}

/// `stat` wants counts where `file_diff` wants hunks; both get the same placeholders back.
struct StatOutcome(Option<GitDiffStat>);

impl From<FileDiffContent> for StatOutcome {
    fn from(_: FileDiffContent) -> Self {
        Self(None)
    }
}

/// Collects unified-diff hunks, numbering each line by walking the hunk: gix gives the hunk
/// header and every line's kind, not per-line numbers.
#[derive(Default)]
struct HunkCollector {
    hunks: Vec<DiffHunk>,
}

impl ConsumeHunk for HunkCollector {
    type Out = Vec<DiffHunk>;

    fn consume_hunk(
        &mut self,
        header: HunkHeader,
        lines: &[(GixLineKind, &[u8])],
    ) -> std::io::Result<()> {
        let mut old_number = header.before_hunk_start;
        let mut new_number = header.after_hunk_start;
        let lines = lines
            .iter()
            .map(|(kind, text)| {
                let text = String::from_utf8_lossy(text)
                    .trim_end_matches(['\n', '\r'])
                    .to_owned();
                let (kind, old, new) = match kind {
                    GixLineKind::Context => {
                        let numbers = (Some(old_number), Some(new_number));
                        old_number += 1;
                        new_number += 1;
                        (DiffLineKind::Context, numbers.0, numbers.1)
                    }
                    GixLineKind::Add => {
                        let number = new_number;
                        new_number += 1;
                        (DiffLineKind::Added, None, Some(number))
                    }
                    GixLineKind::Remove => {
                        let number = old_number;
                        old_number += 1;
                        (DiffLineKind::Removed, Some(number), None)
                    }
                };
                DiffLine {
                    kind,
                    old_number: old,
                    new_number: new,
                    text,
                }
            })
            .collect();
        self.hunks.push(DiffHunk {
            old_start: header.before_hunk_start,
            old_lines: header.before_hunk_len,
            new_start: header.after_hunk_start,
            new_lines: header.after_hunk_len,
            lines,
        });
        Ok(())
    }

    fn finish(self) -> Self::Out {
        self.hunks
    }
}
