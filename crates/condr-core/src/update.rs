//! What the GUI's update check and `condr server upgrade` share (ADR 0029, ADR 0097):
//! the channels Condr publishes on, whether a channel's newest build is newer than this
//! one, and which file of its release is this machine's package.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::BuildComparison;

const RELEASES_URL: &str = "https://github.com/condrdev/condr/releases";

/// Which published builds an update looks for: `[client.updates] channel`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateChannel {
    Stable,
    Nightly,
}

impl UpdateChannel {
    pub const ALL: [Self; 2] = [Self::Stable, Self::Nightly];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Nightly => "nightly",
        }
    }

    /// Unset or unrecognized values follow this build.
    pub fn parse(value: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|channel| channel.as_str() == value)
            .unwrap_or_else(Self::of_this_build)
    }

    /// The channel this build was published on ([`crate::is_nightly`]).
    pub fn of_this_build() -> Self {
        if crate::is_nightly() {
            Self::Nightly
        } else {
            Self::Stable
        }
    }

    /// Where this channel's newest build is named, and the JSON field that holds it: the
    /// stable version condr.dev serves as plain text to the install scripts, or the
    /// commit the `nightly` tag points at, from the GitHub API. Read the answer with
    /// [`read_latest`].
    pub fn latest_source(self) -> (&'static str, Option<&'static str>) {
        match self {
            Self::Stable => ("https://condr.dev/version.txt", None),
            Self::Nightly => (
                "https://api.github.com/repos/condrdev/condr/git/ref/tags/nightly",
                Some("/object/sha"),
            ),
        }
    }

    /// Where a person picks a package by hand: condr.dev's download page for stable,
    /// which always offers the latest release, or the nightly release page.
    pub fn release_page(self) -> String {
        match self {
            Self::Stable => "https://condr.dev/download/".into(),
            Self::Nightly => format!("{RELEASES_URL}/tag/nightly"),
        }
    }

    /// The URL of the file `name` in the release that published `latest`.
    pub fn download_url(self, latest: &str, name: &str) -> String {
        match self {
            Self::Stable => format!("{RELEASES_URL}/download/v{latest}/{name}"),
            Self::Nightly => format!("{RELEASES_URL}/download/nightly/{name}"),
        }
    }

    /// What a person calls `latest`: `Condr 0.2.0`, or `Nightly 1a2b3c4d5e6f`.
    pub fn build_name(self, latest: &str) -> String {
        match self {
            Self::Stable => format!("Condr {latest}"),
            Self::Nightly => format!("Nightly {}", latest.get(..12).unwrap_or(latest)),
        }
    }
}

/// The newest build named in the answer from [`UpdateChannel::latest_source`]: `field` of
/// its JSON, or without a field the plain-text version. Only `1.2.3` counts there: a
/// captive portal or a proxy's error page answers 200 too.
pub fn read_latest(body: &[u8], field: Option<&str>) -> Option<String> {
    let Some(field) = field else {
        let version = std::str::from_utf8(body).ok()?.trim();
        return (version.split('.').count() == 3
            && version.split('.').all(|part| part.parse::<u64>().is_ok()))
        .then(|| version.to_owned());
    };
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()?
        .pointer(field)?
        .as_str()
        .map(str::to_owned)
}

/// The commit CI built this binary from (`CONDR_BUILD_COMMIT`); a local build has none.
pub fn this_commit() -> Option<&'static str> {
    option_env!("CONDR_BUILD_COMMIT").filter(|commit| !commit.is_empty())
}

/// Whether `latest`, the channel's newest build (a version on stable, a commit on
/// nightly), is newer than this build: a higher version on stable, so a nightly of the
/// released version is not offered its own release; any other commit on nightly, so a
/// build without a commit always sees the nightly as newer.
pub fn is_newer(
    channel: UpdateChannel,
    latest: &str,
    this_build: &str,
    this_commit: Option<&str>,
) -> bool {
    match channel {
        UpdateChannel::Stable => {
            crate::compare_builds(this_build, latest) == BuildComparison::OtherNewer
        }
        UpdateChannel::Nightly => this_commit != Some(latest),
    }
}

/// Which of a release's packages: the desktop one, GUI and CLI with their installer, or
/// the headless archive of the CLI alone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Package {
    Desktop,
    Headless,
}

/// This machine's file of `package` among a release's `SHA256SUMS` lines, with its
/// SHA-256; none where Condr publishes no such package.
pub fn find_package(sums: &str, package: Package) -> Option<(String, String)> {
    find_package_for(sums, package, std::env::consts::OS, std::env::consts::ARCH)
}

fn find_package_for(
    sums: &str,
    package: Package,
    os: &str,
    arch: &str,
) -> Option<(String, String)> {
    let platform = match os {
        "linux" | "macos" | "windows" => os,
        _ => return None,
    };
    let arch = match arch {
        "x86_64" => "x86_64",
        "aarch64" => "arm64",
        _ => return None,
    };
    let suffix = match (package, platform) {
        (Package::Desktop, "macos") => "dmg",
        (Package::Desktop, "windows") => "exe",
        (Package::Desktop, _) => "AppImage",
        (Package::Headless, "windows") => "zip",
        (Package::Headless, _) => "tar.gz",
    };
    let ending = format!("-{platform}-{arch}.{suffix}");
    sums.lines().find_map(|line| {
        let (hash, name) = line.split_once(char::is_whitespace)?;
        // `sha256sum` marks a binary-mode entry with `*`.
        let name = name.trim_start().trim_start_matches('*');
        let headless = name.starts_with("condr-headless-");
        let ours = match package {
            Package::Desktop => name.starts_with("condr-") && !headless,
            Package::Headless => headless,
        };
        (ours && name.ends_with(&ending)).then(|| (name.to_owned(), hash.to_ascii_lowercase()))
    })
}

/// Fails unless the file at `path` has the SHA-256 `expected`, in hex.
pub fn verify_file(path: &Path, expected: &str) -> io::Result<()> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match file.read(&mut buffer)? {
            0 => break,
            read => hasher.update(&buffer[..read]),
        }
    }
    let actual = format!("{:x}", hasher.finalize());
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "{} does not match its SHA256SUMS entry",
                path.file_name().map_or_else(
                    || path.display().to_string(),
                    |name| name.to_string_lossy().into_owned()
                )
            ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NIGHTLY_SUMS: &str = "\
57695b8a  condr-0.3.1-3ac92e3945a6-linux-arm64.AppImage
4f12fdcf  condr-0.3.1-3ac92e3945a6-linux-x86_64.AppImage
011ade13  condr-0.3.1-3ac92e3945a6-macos-arm64.dmg
163130F0  condr-0.3.1-3ac92e3945a6-windows-x86_64.exe
77531dbb  condr-headless-0.3.1-3ac92e3945a6-linux-arm64.tar.gz
301618a7  condr-headless-0.3.1-3ac92e3945a6-linux-x86_64.tar.gz
e3438c9a *condr-headless-0.3.1-3ac92e3945a6-macos-arm64.tar.gz
f412e674  condr-headless-0.3.1-3ac92e3945a6-windows-x86_64.zip
";

    #[test]
    fn stable_reads_only_a_bare_version() {
        assert_eq!(read_latest(b"0.2.0\n", None).as_deref(), Some("0.2.0"));
        assert_eq!(read_latest(b"<html>Access denied</html>", None), None);
        assert_eq!(read_latest(b"0.2", None), None);
        assert_eq!(read_latest(b"v0.2.0", None), None);
        assert_eq!(
            read_latest(br#"{"object":{"sha":"1a2b"}}"#, Some("/object/sha")).as_deref(),
            Some("1a2b")
        );
        assert_eq!(read_latest(b"<html>", Some("/object/sha")), None);
    }

    #[test]
    fn stable_offers_only_a_higher_version() {
        let newer = |latest, this| is_newer(UpdateChannel::Stable, latest, this, None);
        assert!(newer("0.2.0", "0.1.0+1a2b3c4d5e6f"));
        assert!(!newer("0.1.0", "0.1.0"));
        // A nightly of the released version is not older than the release.
        assert!(!newer("0.1.0", "0.1.0+1a2b3c4d5e6f"));
        assert!(!newer("0.1.0", "0.2.0"));
    }

    #[test]
    fn nightly_offers_any_other_commit() {
        let sha = "1a2b3c4d5e6f7a8b9c0d1a2b3c4d5e6f7a8b9c0d";
        let newer = |this_commit| {
            is_newer(
                UpdateChannel::Nightly,
                sha,
                "0.1.0+1a2b3c4d5e6f",
                this_commit,
            )
        };
        assert!(!newer(Some(sha)));
        assert!(newer(Some("0000000000000000000000000000000000000000")));
        // A local build has no commit, so every nightly is news to it.
        assert!(newer(None));
        assert_eq!(
            UpdateChannel::Nightly.build_name(sha),
            "Nightly 1a2b3c4d5e6f"
        );
        assert_eq!(UpdateChannel::Stable.build_name("0.2.0"), "Condr 0.2.0");
    }

    #[test]
    fn unknown_channels_follow_the_build() {
        for channel in UpdateChannel::ALL {
            assert_eq!(UpdateChannel::parse(channel.as_str()), channel);
        }
        assert_eq!(UpdateChannel::parse("beta"), UpdateChannel::of_this_build());
    }

    #[test]
    fn a_release_names_each_machine_its_package() {
        let find = |package, os, arch| {
            find_package_for(NIGHTLY_SUMS, package, os, arch).map(|(name, _)| name)
        };
        assert_eq!(
            find(Package::Desktop, "macos", "aarch64").as_deref(),
            Some("condr-0.3.1-3ac92e3945a6-macos-arm64.dmg")
        );
        assert_eq!(
            find(Package::Headless, "macos", "aarch64").as_deref(),
            Some("condr-headless-0.3.1-3ac92e3945a6-macos-arm64.tar.gz"),
            "a `*` before the name marks binary mode"
        );
        assert_eq!(
            find(Package::Desktop, "windows", "x86_64").as_deref(),
            Some("condr-0.3.1-3ac92e3945a6-windows-x86_64.exe")
        );
        assert_eq!(
            find(Package::Headless, "windows", "x86_64").as_deref(),
            Some("condr-headless-0.3.1-3ac92e3945a6-windows-x86_64.zip")
        );
        assert_eq!(
            find(Package::Headless, "linux", "aarch64").as_deref(),
            Some("condr-headless-0.3.1-3ac92e3945a6-linux-arm64.tar.gz")
        );
        assert_eq!(
            find(Package::Desktop, "macos", "x86_64"),
            None,
            "no Intel Mac build"
        );
        assert_eq!(find(Package::Headless, "freebsd", "x86_64"), None);
        assert_eq!(
            find_package_for(NIGHTLY_SUMS, Package::Desktop, "windows", "x86_64")
                .map(|(_, hash)| hash)
                .as_deref(),
            Some("163130f0")
        );
    }

    #[test]
    fn urls_name_the_release_of_the_channel() {
        assert_eq!(
            UpdateChannel::Stable.download_url("0.4.0", "SHA256SUMS"),
            "https://github.com/condrdev/condr/releases/download/v0.4.0/SHA256SUMS"
        );
        assert_eq!(
            UpdateChannel::Nightly.download_url("1a2b", "SHA256SUMS"),
            "https://github.com/condrdev/condr/releases/download/nightly/SHA256SUMS"
        );
    }

    #[test]
    fn a_file_must_match_its_checksum() {
        let dir = std::env::temp_dir().join(format!("condr-verify-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("package");
        std::fs::write(&path, b"abc").unwrap();
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        verify_file(&path, abc).unwrap();
        verify_file(&path, &abc.to_ascii_uppercase()).unwrap();
        let error = verify_file(&path, &"0".repeat(64)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
