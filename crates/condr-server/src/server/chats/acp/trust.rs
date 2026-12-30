//! The folders a person trusts, where a CLI keeps them that asks only in a terminal: over ACP
//! it runs a folder's hooks and MCP servers without a word (ADR 0115).

use crate::server::chats::json_file;
use condr_core::{TrustedFolders, real_path};
use serde_json::{Value, json};
use std::io;
use std::path::{Path, PathBuf};

pub(super) fn file(kept: TrustedFolders) -> io::Result<PathBuf> {
    let home = std::env::home_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home folder"))?;
    Ok(home.join(kept.file))
}

/// Whether the list in `file` has the folder itself, or one it is in, as `folder/**` or for a CLI
/// that takes any for that: it asks again otherwise.
pub(super) fn is_trusted(file: &Path, kept: TrustedFolders, directory: &Path) -> io::Result<bool> {
    let folder = real_path(directory).map_err(io::Error::other)?;
    let settings = Value::Object(json_file::read(file)?);
    let mut list = kept.list.iter();
    let folders = list.try_fold(&settings, |at, name| at.get(name));
    let folders = folders.and_then(Value::as_array);
    let is_it = |trusted: &Value| match trusted.as_str() {
        Some(path) => match path.strip_suffix("/**") {
            Some(above) => folder.starts_with(above),
            None if kept.below => folder.starts_with(path),
            None => folder == Path::new(path),
        },
        None => false,
    };
    Ok(folders.is_some_and(|folders| folders.iter().any(is_it)))
}

// shortcut: a setting the CLI writes in the same moment is lost, as it knows no lock; take one
// once it does.
pub(super) fn trust(file: &Path, list: &[&str], directory: &Path) -> io::Result<()> {
    let folder = real_path(directory).map_err(io::Error::other)?;
    let mut settings = json_file::read(file)?;
    let odd = || json_file::invalid(file, "not as expected");
    let (list, above) = list.split_last().ok_or_else(odd)?;
    let mut at = &mut settings;
    for name in above {
        let inner = at.entry(*name).or_insert_with(|| json!({}));
        at = inner.as_object_mut().ok_or_else(odd)?;
    }
    let folders = at.entry(*list).or_insert_with(|| json!([]));
    let folders = folders.as_array_mut().ok_or_else(odd)?;
    folders.push(folder.to_string_lossy().into());
    json_file::write(file, &settings)
}
