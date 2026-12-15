//! The private local socket every Server answers on, from a Client's side.

use super::*;

pub type LocalStream = interprocess::local_socket::Stream;

pub fn default_socket_path() -> PathBuf {
    if let Some(path) = std::env::var_os("CONDR_SOCKET_PATH") {
        return PathBuf::from(path);
    }

    platform_socket_path()
        .expect("no platform runtime directory is available; set CONDR_SOCKET_PATH")
}

fn platform_socket_path() -> Option<PathBuf> {
    condr_core::runtime_directory().map(|root| root.join("condr.sock"))
}

/// Connects to the local socket or pipe at `path`; `condr-server` also probes a stale one
/// with it before binding.
pub fn connect_local(path: &Path) -> io::Result<LocalStream> {
    #[cfg(unix)]
    {
        use interprocess::local_socket::{GenericFilePath, prelude::*};
        let name = path.to_fs_name::<GenericFilePath>()?;
        LocalStream::connect(name)
    }

    #[cfg(windows)]
    {
        use interprocess::local_socket::{GenericNamespaced, prelude::*};
        let name = path.to_string_lossy().to_string();
        let name = name.to_ns_name::<GenericNamespaced>()?;
        LocalStream::connect(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socket_is_in_the_platform_runtime_directory() {
        assert_eq!(
            platform_socket_path(),
            condr_core::runtime_directory().map(|root| root.join("condr.sock"))
        );
    }
}
