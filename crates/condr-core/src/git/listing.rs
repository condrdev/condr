//! The files a message in a Chat can name with `@` (ADR 0115).

use std::collections::VecDeque;
use std::fs;
use std::path::Path;

use relative_path::{RelativePath, RelativePathBuf};

use super::GitRepository;
use super::status::is_excluded;
use crate::FileKind;

/// The files and folders under `root` that Git does not ignore, the nearest first and at
/// most `limit`. `repositories` are those the Workspace has, whose own rules hold in each.
pub fn list_files(
    root: &Path,
    repositories: &[GitRepository],
    limit: usize,
) -> Vec<(RelativePathBuf, FileKind)> {
    let mut found = Vec::new();
    let mut starts = VecDeque::from([RelativePathBuf::new()]);
    while let Some(start) = starts.pop_front() {
        let nested = |path: &RelativePath| {
            repositories
                .iter()
                .any(|repository| !path.as_str().is_empty() && repository.directory() == path)
        };
        let repository = repositories
            .iter()
            .find(|repository| repository.directory() == start);
        let mut walk = Walk {
            root,
            nested: &nested,
            starts: &mut starts,
            found: &mut found,
            limit,
        };
        let walked = repository.is_some_and(|repository| {
            let ruled = repository.with_excludes(|_, excludes| {
                walk.run(&start, |path, folder| {
                    repository
                        .to_repository(path)
                        .is_some_and(|path| is_excluded(excludes, &path.to_path(""), folder))
                });
            });
            ruled.is_some()
        });
        if !walked {
            walk.run(&start, |_, _| false);
        }
    }
    found.sort_by_cached_key(|(path, _)| (path.components().count(), path.clone()));
    found
}

struct Walk<'a> {
    root: &'a Path,
    nested: &'a dyn Fn(&RelativePath) -> bool,
    starts: &'a mut VecDeque<RelativePathBuf>,
    found: &'a mut Vec<(RelativePathBuf, FileKind)>,
    limit: usize,
}

impl Walk<'_> {
    /// Breadth first, so a tree too large gives what is nearest.
    fn run(&mut self, start: &RelativePath, mut ignored: impl FnMut(&RelativePath, bool) -> bool) {
        let mut waiting = VecDeque::from([start.to_owned()]);
        while let Some(directory) = waiting.pop_front() {
            let Ok(entries) = fs::read_dir(directory.to_path(self.root)) else {
                continue;
            };
            for entry in entries.flatten() {
                if self.found.len() >= self.limit {
                    return;
                }
                let (Some(name), Ok(kind)) = (
                    entry.file_name().to_str().map(str::to_owned),
                    entry.file_type(),
                ) else {
                    continue;
                };
                if name == ".git" {
                    continue;
                }
                let path = directory.join(name);
                if (self.nested)(&path) {
                    self.found.push((path.clone(), FileKind::Directory));
                    self.starts.push_back(path);
                    continue;
                }
                // A link to a folder is listed and not entered: it may lead back up.
                let folder = kind.is_dir()
                    || kind.is_symlink()
                        && fs::metadata(entry.path()).is_ok_and(|target| target.is_dir());
                if ignored(&path, kind.is_dir()) {
                    continue;
                }
                if kind.is_dir() {
                    waiting.push_back(path.clone());
                }
                let kind = if folder {
                    FileKind::Directory
                } else {
                    FileKind::File
                };
                self.found.push((path, kind));
            }
        }
    }
}
