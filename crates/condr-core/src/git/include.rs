//! `.worktreeinclude` (ADR 0084): the ignored files a new worktree copies from its
//! repository, `.env` and its like, which a checkout of committed files lacks. The file is
//! the repository's own, as it is on disk, which Repository Settings edits (ADR 0086).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::repository::GitRepository;
use gix::bstr::ByteSlice as _;

/// The file at a repository's root that names what to copy, in `.gitignore`'s syntax.
pub const INCLUDE_FILE: &str = ".worktreeinclude";

/// The text of `root`'s include file; `None` without one.
pub fn read_include_file(root: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(root.join(INCLUDE_FILE)) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Writes `root`'s include file; text with nothing in it removes the file, or makes none.
pub fn write_include_file(root: &Path, text: &str) -> io::Result<()> {
    let path = root.join(INCLUDE_FILE);
    if !text.trim().is_empty() {
        let mut text = text.to_owned();
        if !text.ends_with('\n') {
            text.push('\n');
        }
        return fs::write(path, text);
    }
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// What a copy did: the paths it copied, a directory counting once, and those it could not.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct IncludeReport {
    pub copied: Vec<PathBuf>,
    pub failures: Vec<String>,
}

impl GitRepository {
    /// Copies into `worktree` every path of this work tree that git ignores and that the
    /// patterns in this work tree's `.worktreeinclude` match, a directory whole; a path
    /// already there is left alone. A failure is reported and the rest still copied.
    pub fn copy_included(&self, worktree: &Path) -> IncludeReport {
        let mut report = IncludeReport::default();
        let source = self.root().join(INCLUDE_FILE);
        let Ok(patterns) = fs::read(&source) else {
            return report;
        };
        let mut include = gix::ignore::Search::default();
        if let Err(error) = include.add_patterns_buffer(
            &patterns,
            &source,
            None,
            gix::ignore::search::Ignore::default(),
        ) {
            report.failures.push(format!("{INCLUDE_FILE}: {error}"));
            return report;
        }
        let walked = self.with_excludes(|root, excludes| {
            walk(
                root,
                Path::new(""),
                &include,
                excludes,
                worktree,
                &mut report,
            );
        });
        if walked.is_none() {
            report
                .failures
                .push("cannot read the repository's ignore rules".into());
        }
        report
    }
}

fn walk(
    root: &Path,
    directory: &Path,
    include: &gix::ignore::Search,
    excludes: &mut gix::AttributeStack<'_>,
    worktree: &Path,
    report: &mut IncludeReport,
) {
    let Ok(entries) = fs::read_dir(root.join(directory)) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let name = entry.file_name();
        if directory.as_os_str().is_empty() && name == ".git" {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = directory.join(&name);
        let is_dir = kind.is_dir();
        // A name git cannot spell, ill-formed UTF-16 on Windows, matches no pattern.
        let Ok(name) = gix::path::into_bstr(path.as_path()) else {
            continue;
        };
        let unix = gix::path::to_unix_separators_on_windows(name);
        let included = include
            .pattern_matching_relative_path(
                unix.as_bstr(),
                Some(is_dir),
                gix::glob::pattern::Case::Sensitive,
            )
            .is_some_and(|found| !found.pattern.is_negative());
        let ignored = super::status::is_excluded(excludes, &path, is_dir);
        if included && ignored {
            let target = worktree.join(&path);
            if fs::symlink_metadata(&target).is_ok() {
                continue;
            }
            let copied = if through_link(worktree, &path) {
                Err(io::Error::other("a link in the worktree leads out of it"))
            } else {
                copy(&root.join(&path), &target)
            };
            match copied {
                Ok(()) => report.copied.push(path),
                Err(error) => report.failures.push(format!("{}: {error}", path.display())),
            }
            continue;
        }
        // shortcut: an ignored directory nothing matches is not searched, so a pattern for a
        // path inside one (`build/keep.txt` under an ignored `build/`) copies nothing, and
        // `node_modules` is never walked; search it once someone needs that.
        if is_dir && !ignored && !root.join(&path).join(".git").exists() {
            walk(root, &path, include, excludes, worktree, report);
        }
    }
}

/// Whether a folder on the way to `path` in `worktree` is a link, which the checkout of
/// another branch can make: a copy through it would land outside the worktree.
fn through_link(worktree: &Path, path: &Path) -> bool {
    path.ancestors()
        .skip(1)
        .filter(|folder| !folder.as_os_str().is_empty())
        .any(|folder| {
            fs::symlink_metadata(worktree.join(folder)).is_ok_and(|found| !found.is_dir())
        })
}

/// `source` to `target`, a directory with everything in it, links as links; a pipe, socket
/// or device is refused, as reading one could wait forever.
fn copy(source: &Path, target: &Path) -> io::Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let kind = fs::symlink_metadata(source)?.file_type();
    if kind.is_symlink() {
        let link = fs::read_link(source)?;
        #[cfg(unix)]
        return std::os::unix::fs::symlink(link, target);
        #[cfg(windows)]
        return if source.is_dir() {
            std::os::windows::fs::symlink_dir(link, target)
        } else {
            std::os::windows::fs::symlink_file(link, target)
        };
    }
    if kind.is_dir() {
        fs::create_dir(target)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            copy(&entry.path(), &target.join(entry.file_name()))?;
        }
        return Ok(());
    }
    if !kind.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    fs::copy(source, target).map(|_| ())
}
