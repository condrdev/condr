//! What `@` finds in a message (ADR 0115): the Workspace's files and folders that Git does
//! not ignore, alike for every Agent and before one runs.

use super::super::*;
use condr_core::protocol::{ChatFile, ChatFileQuery, ChatFiles, Failure};
use condr_core::{FileKind, list_files};
use relative_path::RelativePathBuf;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::PoisonError;

const RESULTS: usize = 50;
/// What a tree is read to at most, nearest first.
const LISTED: usize = 50_000;
/// Long enough for the letters of one name, and short enough to miss no new file.
const FRESH: Duration = Duration::from_secs(5);

type Files = Arc<Vec<(RelativePathBuf, FileKind)>>;
type Listing = Arc<Mutex<Option<(Instant, Files)>>>;

/// The trees read a moment ago, by Root Directory. Each has a lock of its own, held while it
/// is read, so that typing on reads it once and a hung mount holds up only its own.
#[derive(Default)]
pub(super) struct Listings(HashMap<PathBuf, Listing>);

impl Listings {
    pub(super) fn forget_stale(&mut self) {
        self.0.retain(|_, listing| match listing.try_lock() {
            Ok(listing) => (listing.as_ref()).is_some_and(|(read, _)| read.elapsed() < FRESH),
            Err(_) => true,
        });
    }
}

pub(super) fn search(
    state: &Mutex<RuntimeState>,
    ChatFileQuery { pane, query }: &ChatFileQuery,
) -> Result<ChatFiles, Failure> {
    let (root, repositories, listing) = {
        let mut state = state.lock().or_abort();
        // A group chat's message names files too, and is written in no Chat (ADR 0120).
        if state
            .session
            .pane(*pane)
            .is_none_or(|pane| pane.group().is_none())
        {
            state.chat_in(*pane)?;
        }
        let workspace = state.session.workspace_for_pane(*pane);
        let workspace = workspace.expect("the Pane is in a Workspace");
        let (id, root) = (workspace.id(), workspace.root_directory().to_owned());
        let repositories = state.workspace_git.get(&id).into_iter().flatten();
        let repositories: Vec<_> = repositories.map(|git| git.repository.clone()).collect();
        let listing = state.chats.files.0.entry(root.clone()).or_default();
        let listing = Arc::clone(listing);
        (root, repositories, listing)
    };
    let files = {
        // One whose reading panicked is only read again.
        let mut listing = listing.lock().unwrap_or_else(PoisonError::into_inner);
        match &*listing {
            Some((read, files)) if read.elapsed() < FRESH => Arc::clone(files),
            _ => {
                let files = Arc::new(list_files(&root, &repositories, LISTED));
                *listing = Some((Instant::now(), Arc::clone(&files)));
                files
            }
        }
    };
    Ok(best(&files, query))
}

/// Those whose path fits `query`: a name that begins with it, one that holds it, then a path
/// that does, then its letters in order; the nearest and shortest first within each.
fn best(files: &[(RelativePathBuf, FileKind)], query: &str) -> ChatFiles {
    let query = query.to_lowercase();
    let mut found: Vec<_> = files
        .iter()
        .filter_map(|(path, kind)| {
            let text = path.as_str().to_lowercase();
            let name = text.rsplit('/').next().unwrap_or_default();
            let mut rest = text.chars();
            let fits = if name.starts_with(&query) {
                4
            } else if name.contains(&query) {
                3
            } else if text.contains(&query) {
                2
            } else if query
                .chars()
                .all(|letter| rest.any(|other| other == letter))
            {
                1
            } else {
                return None;
            };
            let depth = text.matches('/').count();
            Some(((Reverse(fits), depth, text.len(), text), path, kind))
        })
        .collect();
    found.sort_unstable_by(|(a, ..), (b, ..)| a.cmp(b));
    let found = found.into_iter().take(RESULTS);
    let found = found.map(|(_, path, kind)| ChatFile {
        path: path.clone(),
        folder: *kind == FileKind::Directory,
    });
    found.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_that_begins_with_the_query_comes_first_and_letters_in_order_last() {
        let files: Vec<_> = [
            ("src/domain.rs", FileKind::File),
            ("deep/er/main.rs", FileKind::File),
            ("Main.md", FileKind::File),
            ("main", FileKind::Directory),
            ("main/a.rs", FileKind::File),
            ("m/a/i/n.rs", FileKind::File),
            ("other.rs", FileKind::File),
        ]
        .map(|(path, kind)| (RelativePathBuf::from(path), kind))
        .to_vec();
        let found = best(&files, "main");
        let paths: Vec<&str> = found.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "main",
                "Main.md",
                "deep/er/main.rs",
                "src/domain.rs",
                "main/a.rs",
                "m/a/i/n.rs"
            ]
        );
        assert!(found[0].folder && !found[1].folder);

        let many = vec![(RelativePathBuf::from("a"), FileKind::File); 500];
        assert_eq!(best(&many, "").len(), RESULTS);
    }
}
