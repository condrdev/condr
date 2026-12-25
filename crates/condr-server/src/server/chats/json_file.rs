//! A JSON file in the home folder that an agent CLI keeps for itself (ADR 0115).

use crate::persistence::resolve_write_target;
use atomicwrites::{AllowOverwrite, AtomicFile};
use serde_json::{Map, Value};
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::Path;

/// What is in it; nothing in one that is not there.
pub(super) fn read(file: &Path) -> io::Result<Map<String, Value>> {
    let text = match fs::read(file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(error) => return Err(error),
    };
    serde_json::from_slice(&text).map_err(|error| invalid(file, &error.to_string()))
}

pub(super) fn write(file: &Path, content: &Map<String, Value>) -> io::Result<()> {
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_vec_pretty(content)?;
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        // It may hold keys, and the CLIs keep it so.
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    AtomicFile::new(resolve_write_target(file), AllowOverwrite)
        .write_with_options(|file| file.write_all(&text), options)
        .map_err(io::Error::from)
}

pub(super) fn invalid(file: &Path, why: &str) -> io::Error {
    let message = format!("{}: {why}", file.display());
    io::Error::new(io::ErrorKind::InvalidData, message)
}
