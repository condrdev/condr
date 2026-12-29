//! The folders a person trusts, where a CLI keeps them that asks only in a terminal: over ACP
//! it runs a folder's hooks and MCP servers without a word (ADR 0115).

use crate::server::chats::json_file;
use condr_core::real_path;
use serde_json::{Value, json};
use std::io;
use std::path::{Path, PathBuf};

/// Of [`condr_core::AcpSpec::trusted_folders`].
pub(super) fn file((file, _): (&str, &str)) -> io::Result<PathBuf> {
    let home = std::env::home_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home folder"))?;
    Ok(home.join(file))
}

/// Whether `list` in `file` has the folder itself, or as `folder/**` one it is in: the CLI asks
/// again for one below it otherwise.
pub(super) fn is_trusted(file: &Path, list: &str, directory: &Path) -> io::Result<bool> {
    let folder = real_path(directory).map_err(io::Error::other)?;
    let settings = json_file::read(file)?;
    let folders = settings.get(list).and_then(Value::as_array);
    let is_it = |trusted: &Value| match trusted.as_str() {
        Some(path) => match path.strip_suffix("/**") {
            Some(above) => folder.starts_with(above),
            None => folder == Path::new(path),
        },
        None => false,
    };
    Ok(folders.is_some_and(|folders| folders.iter().any(is_it)))
}

// shortcut: a setting the CLI writes in the same moment is lost, as it knows no lock; take one
// once it does.
pub(super) fn trust(file: &Path, list: &str, directory: &Path) -> io::Result<()> {
    let folder = real_path(directory).map_err(io::Error::other)?;
    let mut settings = json_file::read(file)?;
    let folders = settings.entry(list).or_insert_with(|| json!([]));
    let Some(folders) = folders.as_array_mut() else {
        return Err(json_file::invalid(file, "not as expected"));
    };
    folders.push(folder.to_string_lossy().into());
    json_file::write(file, &settings)
}
