//! This machine's Device key on disk (ADR 0011, ADR 0025, ADR 0033) and the name it
//! introduces itself by. The key type is `condr-client`'s; this keeps its file.

use condr_client::DeviceKey;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The file in [`identity_directory`] holding this machine's key; `condr-server` checks
/// for it to tell a key created now from one it already had.
pub const DEVICE_KEY_FILE: &str = "device-key";

/// Where this host keeps `device-key`, the authorized list and the invite: the data
/// directory, which no dotfiles repository or roaming profile carries off (ADR 0033).
pub fn identity_directory() -> io::Result<PathBuf> {
    condr_core::data_directory().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "no data directory is available; set CONDR_DATA_DIR",
        )
    })
}

/// How a GUI introduces itself in `Hello`, and so how a paired device is listed: the
/// host name, or `condr` when the system does not report one.
pub fn device_name() -> String {
    #[cfg(windows)]
    let host = std::env::var("COMPUTERNAME").ok();
    #[cfg(unix)]
    let host = nix::unistd::gethostname()
        .ok()
        .map(|name| name.to_string_lossy().into_owned());
    host.map(|host| host.trim().to_owned())
        .filter(|host| !host.is_empty())
        .unwrap_or_else(|| "condr".to_owned())
}

/// This machine's one key, which its GUI and CLI present to TCP Servers and its own
/// Server answers with; `ServerIdentity::load_or_create` reads the same file.
pub fn load_device_key(directory: &Path) -> io::Result<DeviceKey> {
    load_or_create_key(&directory.join(DEVICE_KEY_FILE))
}

/// Reads the hex seed at `path`, or generates one and stores it owner-only.
/// Two processes creating the same key at once both end up with the one that won.
fn load_or_create_key(path: &Path) -> io::Result<DeviceKey> {
    if let Some(text) = read_secret_file(path)? {
        return DeviceKey::from_seed_hex(&text);
    }
    let key = DeviceKey::generate()?;
    match write_secret_file(path, &key.seed_hex()) {
        Ok(()) => Ok(key),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            let text = read_secret_file(path)?.ok_or(error)?;
            DeviceKey::from_seed_hex(&text)
        }
        Err(error) => Err(error),
    }
}

/// Reads a secret file, `None` when absent. On Unix a file readable by others is refused
/// rather than trusted, since a leaked key must be replaced, not reused.
fn read_secret_file(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let mode = fs::metadata(path)?.permissions().mode() & 0o077;
                if mode != 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!(
                            "{} is readable by other users (mode {:o}); make it 0600 or delete it",
                            path.display(),
                            fs::metadata(path)?.permissions().mode() & 0o777
                        ),
                    ));
                }
            }
            Ok(Some(text))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Creates `path` owner-only and refuses to overwrite an existing file. The permissions
/// are set at creation, so no one can open the file before they apply.
fn write_secret_file(path: &Path, text: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    #[cfg(unix)]
    let mut file: File = {
        use std::os::unix::fs::OpenOptionsExt as _;
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?
    };
    #[cfg(windows)]
    let mut file: File = windows::create_owner_only(path)?;
    file.write_all(text.as_bytes())?;
    file.write_all(b"\n")?;
    file.sync_all()
}

/// The DACL of the secret files on Windows: the one the local endpoint uses, generic all
/// for the owner and LocalSystem, protected so the directory's entries are not inherited.
/// A directory under the profile hands down more than the user (an installer's sandbox
/// group, for instance), and a key readable by another account is a key to every paired
/// Server.
#[cfg(windows)]
#[allow(unsafe_code)] // Setting a file's DACL has no safe wrapper.
mod windows {
    use super::*;
    use interprocess::os::windows::security_descriptor::{
        AsSecurityDescriptor as _, SecurityDescriptor,
    };
    use std::os::windows::io::FromRawHandle as _;
    use windows_sys::Win32::Foundation::{GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::Storage::FileSystem::{CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL};

    fn owner_only() -> io::Result<SecurityDescriptor> {
        let sddl = widestring::U16CString::from_str("D:P(A;;GA;;;OW)(A;;GA;;;SY)")
            .map_err(io::Error::other)?;
        SecurityDescriptor::deserialize(&sddl)
    }

    fn wide(path: &Path) -> io::Result<widestring::U16CString> {
        widestring::U16CString::from_os_str(path.as_os_str()).map_err(io::Error::other)
    }

    /// Creates `path` for writing with the owner-only DACL, failing with `AlreadyExists`
    /// when it is there, as `OpenOptions::create_new` does. `std` cannot pass security
    /// attributes to `CreateFileW`, and setting them after creation would leave a moment
    /// in which another account can open the file.
    pub(super) fn create_owner_only(path: &Path) -> io::Result<File> {
        let descriptor = owner_only()?;
        let mut attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.as_sd().cast_mut(),
            bInheritHandle: 0,
        };
        let name = wide(path)?;
        // SAFETY: `name` is NUL-terminated and `attributes` points at `descriptor`; all
        // three outlive the call, which copies what it needs.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_WRITE,
                0,
                &raw mut attributes,
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a fresh handle this process owns and nothing else closes.
        Ok(unsafe { File::from_raw_handle(handle) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!("condr-{label}-{}-{nanos}", std::process::id()))
    }

    #[test]
    fn the_device_key_file_is_created_once_and_read_back() {
        let path = temp_path("noise-key");
        let stored = load_or_create_key(&path).unwrap();
        assert_eq!(load_or_create_key(&path).unwrap(), stored);
        let _ = fs::remove_file(path);
    }

    /// `icacls` on `path`: one `account:(flags)` entry per line, `(I)` marking inherited ones.
    #[cfg(windows)]
    fn icacls(path: &Path) -> String {
        let output = std::process::Command::new("icacls")
            .arg(path)
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    #[cfg(windows)]
    #[test]
    fn secret_files_admit_only_their_owner_on_windows() {
        let directory = temp_path("noise-dacl");
        write_secret_file(&directory.join("fresh"), "secret").unwrap();
        let acl = icacls(&directory.join("fresh"));
        let entries: Vec<&str> = acl.lines().filter(|line| line.contains(":(")).collect();
        assert_eq!(entries.len(), 2, "{acl}");
        assert!(entries.iter().all(|entry| !entry.contains("(I)")), "{acl}");
        assert!(entries.iter().all(|entry| entry.ends_with(":(F)")), "{acl}");
        fs::remove_dir_all(directory).unwrap();
    }
}
