//! The Files sidebar's data (ADR 0018): one directory level of a Workspace root and one
//! file's content, text or an image's bytes (ADR 0037), read by the Server and answered
//! over the protocol. Plain filesystem reads: browsing a Workspace does not need it to be
//! a repository. Also the subdirectories of any absolute path, for choosing a Root
//! Directory on another Device. And the edits ADR 0045 lets a Client make: writing a
//! file, creating, renaming and deleting entries.

use std::path::{Path, PathBuf};

use relative_path::{RelativePath, RelativePathBuf};
use serde::{Deserialize, Serialize};

use crate::valid_diff_path;

#[cfg(feature = "runtime")]
mod read;
mod transfer;
#[cfg(feature = "runtime")]
mod write;

#[cfg(feature = "runtime")]
pub use read::{browse_directory, list_directory, read_file};
pub use transfer::{
    create_transfer_temp, is_transfer_temp, local_name, place_transfer, valid_local_name,
};
#[cfg(feature = "runtime")]
pub use write::{
    DROPS_DIRECTORY, TransferRefusal, Upload, begin_drop, begin_upload, mutate_file, open_download,
};

/// A side of a diff larger than this is not diffed; the file shows as too large.
pub const MAX_DIFF_BYTES: u64 = 1024 * 1024;
/// The largest file the Preview Pane shows; larger ones yield a placeholder like a diff.
pub const MAX_FILE_BYTES: u64 = MAX_DIFF_BYTES;
/// The extensions, lower case, whose files are sent as image bytes rather than probed for
/// text (ADR 0037). SVG is text and reaches the Client as such.
pub const IMAGE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "tif", "tiff",
];
/// The most entries one directory listing carries; the rest are dropped and said so.
pub const MAX_DIRECTORY_ENTRIES: usize = 2000;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub enum FileKind {
    Directory,
    File,
}

/// One row of a directory listing. Symlinks report what they point at.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DirectoryEntry {
    pub name: String,
    pub kind: FileKind,
    /// Excluded by the repository's ignore rules, so the GUI dims it; always `false`
    /// outside a repository. Set by [`crate::GitRepository::mark_ignored`], not here.
    pub ignored: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DirectoryListing {
    /// Directories first, then files, each group by name ignoring case.
    pub entries: Vec<DirectoryEntry>,
    /// The listing stopped at [`MAX_DIRECTORY_ENTRIES`].
    pub truncated: bool,
}

/// A directory on the Server's machine and its subdirectories, for choosing a Root
/// Directory from a Client that cannot open a native picker there.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct BrowsedDirectory {
    /// As asked with a leading `~` expanded, or the home directory for an empty request.
    pub path: PathBuf,
    /// Named by the Server, since a Client cannot split a path of another platform.
    pub parent: Option<PathBuf>,
    /// Directories only.
    pub listing: DirectoryListing,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum FileContent {
    /// A Server with ADR 0045 sets exactly one of `version` and `lossy`; neither is a
    /// Server older than that.
    Text {
        text: String,
        /// What a write must start from: present only when `text` is exactly the file's
        /// bytes, so it can be saved back.
        version: Option<u64>,
        /// The bytes were not valid UTF-8 and were decoded with replacements.
        lossy: bool,
    },
    /// A file [`is_image`] names, undecoded: the Client decodes it.
    Image {
        bytes: Vec<u8>,
    },
    Binary,
    TooLarge {
        bytes: u64,
    },
}

/// A change to a Workspace's files (ADR 0045), answered with a [`FileMutationResult`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FileMutation {
    /// Replaces the file's bytes with `text`, creating it when its directory exists. With
    /// `base`, only while the file still has that version; without, unconditionally.
    Write {
        path: RelativePathBuf,
        text: String,
        base: Option<u64>,
    },
    /// Never replaces an existing entry.
    Create {
        path: RelativePathBuf,
        kind: FileKind,
    },
    /// Within one directory, never onto another entry.
    Rename {
        from: RelativePathBuf,
        to: RelativePathBuf,
    },
    /// Permanently, a directory with everything in it.
    Delete { path: RelativePathBuf },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FileMutationResult {
    /// For a write, the version of the bytes written.
    Done {
        version: Option<u64>,
    },
    /// A write whose file no longer has the version it started from, or no longer exists.
    Conflict,
    /// A problem with the name, which a dialog shows under its field (ADR 0020).
    Invalid(String),
    Failed(String),
}

/// The version [`FileContent::Text`] reports for `bytes`: a fixed hash, the same for the
/// life of a Server.
pub fn file_version(bytes: &[u8]) -> u64 {
    use std::hash::Hasher;
    let mut hasher = std::hash::DefaultHasher::new();
    hasher.write(bytes);
    hasher.finish()
}

/// The Workspace root itself, or a directory inside it.
pub fn valid_directory_path(path: &RelativePath) -> bool {
    path.as_str().is_empty() || valid_diff_path(path)
}

/// Whether the Server sends `path`'s bytes as an image, by its extension.
pub fn is_image(path: &RelativePath) -> bool {
    path.extension().is_some_and(|extension| {
        IMAGE_EXTENSIONS
            .iter()
            .any(|image| extension.eq_ignore_ascii_case(image))
    })
}

/// No `:`, which names an alternate data stream, no trailing dot or space, which Windows
/// strips, and no reserved device name, with or without an extension.
pub(crate) fn valid_windows_name(name: &str) -> bool {
    const RESERVED: &[&str] = &[
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    !name.contains([':', '<', '>', '"', '|', '?', '*'])
        && !name.chars().any(|c| c < ' ')
        && !name.ends_with(['.', ' '])
        && !RESERVED
            .iter()
            .any(|reserved| stem.eq_ignore_ascii_case(reserved))
}

/// `relative` under `root`, spelled the way the root is: the root is the Server's path, so
/// a POSIX root stays `/`-separated when this Client is Windows and a Windows root
/// `\`-separated when it is not.
pub fn absolute_path(root: &Path, relative: &RelativePath) -> PathBuf {
    let root = root.to_string_lossy();
    PathBuf::from(if root.starts_with('/') {
        format!("{}/{relative}", root.trim_end_matches('/'))
    } else {
        format!(
            "{}\\{}",
            root.trim_end_matches(['\\', '/']),
            relative.as_str().replace('/', "\\")
        )
    })
}

#[cfg(test)]
mod tests {
    use super::absolute_path;
    use relative_path::RelativePath;
    use std::path::Path;
    #[test]
    fn absolute_paths_follow_the_roots_own_separator() {
        assert_eq!(
            absolute_path(
                Path::new("/home/me/condr"),
                RelativePath::new("crates/core")
            )
            .to_string_lossy(),
            "/home/me/condr/crates/core"
        );
        assert_eq!(
            absolute_path(Path::new("/"), RelativePath::new("home")).to_string_lossy(),
            "/home"
        );
        assert_eq!(
            absolute_path(Path::new(r"C:\me\condr"), RelativePath::new("crates/core"))
                .to_string_lossy(),
            r"C:\me\condr\crates\core"
        );
        assert_eq!(
            absolute_path(Path::new(r"C:\"), RelativePath::new("Users")).to_string_lossy(),
            r"C:\Users"
        );
    }
}
