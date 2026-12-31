use super::*;
use condr_host::ServerLaunch;

/// One Server per host: it always answers on a private local socket, and on a TCP
/// address as well when `[server] listen` is configured. Both reach the same Session.
#[derive(Clone, Debug)]
pub struct ServerConfig {
    pub socket_path: PathBuf,
    pub listen: Option<std::net::SocketAddr>,
    /// `[server.p2p] enabled`: accept Peer-to-peer connections (ADR 0026).
    pub p2p: bool,
    pub(super) snapshot_path: Option<PathBuf>,
    /// The Server's own `config.toml`; `None` keeps settings in memory only.
    pub(super) config_path: Option<PathBuf>,
    /// The key the TCP listener answers with; `None` loads the host identity at bind time.
    pub(super) identity: Option<Arc<ServerIdentity>>,
    /// The device key `ephemeral_tcp` authorized, so tests can connect over TCP.
    pub(super) test_device: Option<DeviceKey>,
    /// Condr Cloud's base URL, where pushes to the Companion go (ADR 0047); `None` sends
    /// none. Only `condr server run` sets it, so no Server a test starts pushes by chance.
    pub(super) cloud_url: Option<String>,
    /// Where the task store and the task files live (ADR 0068); `None` keeps Tasks in
    /// memory only.
    pub(super) data_directory: Option<PathBuf>,
}

impl ServerConfig {
    /// The stem of this Server's log files, derived from its local socket like its
    /// stderr redirect, so helper Servers in tests do not share a file.
    pub fn log_file_stem(&self) -> String {
        condr_host::server_log_stem(&self.socket_path)
    }

    /// What starting this Server detached passes it.
    pub fn launch(&self) -> ServerLaunch {
        ServerLaunch {
            socket_path: self.socket_path.clone(),
            listen: self.listen,
            p2p: self.p2p,
            snapshot_path: self.snapshot_path.clone(),
        }
    }
}

impl Default for ServerConfig {
    /// The host's Server: default socket, and the TCP address `config.toml` names, if any.
    fn default() -> Self {
        let ServerLaunch {
            socket_path,
            listen,
            p2p,
            snapshot_path,
        } = ServerLaunch::default();
        Self {
            listen,
            p2p,
            snapshot_path,
            data_directory: default_data_directory(&socket_path),
            socket_path,
            config_path: condr_core::config_path(),
            identity: None,
            test_device: None,
            cloud_url: None,
        }
    }
}

/// Persists `[server.p2p] enabled`, leaving every other key, comment and line as written.
pub fn save_p2p(path: &std::path::Path, enabled: bool) -> io::Result<()> {
    condr_core::update_config_values(
        path,
        &["server", "p2p"],
        [("enabled", Some(toml_edit::value(enabled)))],
    )
}

/// Persists `[server] listen`, or removes it for `None`, leaving every other key,
/// comment and line as written.
pub fn save_listen(path: &std::path::Path, listen: Option<std::net::SocketAddr>) -> io::Result<()> {
    condr_core::update_config_values(
        path,
        &["server"],
        [(
            "listen",
            listen.map(|address| toml_edit::value(address.to_string())),
        )],
    )
}

/// `[server.terminal] shell`, a command line (ADR 0109), from the Server's `config.toml`,
/// blank when unset or the file is missing or malformed. Read once at startup; hand edits
/// need a restart.
pub(super) fn load_shell(path: Option<&std::path::Path>) -> String {
    path.and_then(|path| {
        condr_core::read_config_value(path, &["server", "terminal"], "shell")
            .ok()?
            .as_ref()?
            .as_str()
            .map(|shell| shell.trim().to_owned())
    })
    .unwrap_or_default()
}

/// `[server.terminal] shell_integration` (ADR 0055), on unless the file says `false`.
pub(super) fn load_shell_integration(path: Option<&std::path::Path>) -> bool {
    path.and_then(|path| {
        condr_core::read_config_value(path, &["server", "terminal"], "shell_integration")
            .ok()??
            .as_bool()
    })
    .unwrap_or(true)
}

/// Writes `[server.terminal] shell_integration` back, keeping the rest of the file.
pub(super) fn save_shell_integration(path: &std::path::Path, on: bool) -> io::Result<()> {
    condr_core::update_config_values(
        path,
        &["server", "terminal"],
        [("shell_integration", Some(toml_edit::value(on)))],
    )
}

/// `[server.chat] idle_minutes` (ADR 0115): 0 never ends an idle Agent.
pub(super) fn load_chat_idle_minutes(path: Option<&std::path::Path>) -> u32 {
    path.and_then(|path| {
        let value = condr_core::read_config_value(path, &["server", "chat"], "idle_minutes");
        value.ok()??.as_integer()?.try_into().ok()
    })
    .unwrap_or(DEFAULT_CHAT_IDLE_MINUTES)
}

/// Writes `[server.chat] idle_minutes` back, keeping the rest of the file.
pub(super) fn save_chat_idle_minutes(path: &std::path::Path, minutes: u32) -> io::Result<()> {
    condr_core::update_config_values(
        path,
        &["server", "chat"],
        [("idle_minutes", Some(toml_edit::value(i64::from(minutes))))],
    )
}

/// `[server] worktree_root` from the Server's `config.toml`, as written: `condr_core::worktree_destination`
/// expands a leading `~` and resolves a relative path against each repository. `None`
/// (unset, blank, missing or malformed file) puts each checkout in `<repo>.worktrees/<branch>`
/// beside its repository.
pub(super) fn load_worktree_root(path: Option<&std::path::Path>) -> Option<PathBuf> {
    let value = condr_core::read_config_value(path?, &["server"], "worktree_root").ok()??;
    let root = value.as_str()?.trim();
    (!root.is_empty()).then(|| PathBuf::from(root))
}

/// Writes `[server.terminal] shell` back, keeping the rest of the hand-editable file
/// (other keys, comments, formatting) as it was.
pub(super) fn save_shell(path: &std::path::Path, shell: &str) -> io::Result<()> {
    condr_core::update_config_values(
        path,
        &["server", "terminal"],
        [("shell", Some(toml_edit::value(shell)))],
    )
}

/// Writes one `[network.proxy]` key (ADR 0038), keeping the rest of the file as it was.
pub(super) fn save_proxy(path: &std::path::Path, key: &str, value: &str) -> io::Result<()> {
    condr_core::update_config_values(
        path,
        &["network", "proxy"],
        [(key, Some(toml_edit::value(value)))],
    )
}

impl ServerConfig {
    /// The host's Server on a specific socket, with the default snapshot for that socket.
    /// Its Tasks go in a data directory of its own unless it is the host's socket.
    pub fn at_socket(socket_path: impl Into<PathBuf>) -> Self {
        let socket_path = socket_path.into();
        Self {
            listen: None,
            p2p: false,
            snapshot_path: default_snapshot_path(&socket_path),
            data_directory: default_data_directory(&socket_path),
            socket_path,
            config_path: condr_core::config_path(),
            identity: None,
            test_device: None,
            cloud_url: None,
        }
    }

    /// A Server on `socket_path` with no persistence and no TCP listener.
    pub fn ephemeral(socket_path: impl Into<PathBuf>) -> Self {
        Self {
            socket_path: socket_path.into(),
            listen: None,
            p2p: false,
            snapshot_path: None,
            config_path: None,
            identity: None,
            test_device: None,
            cloud_url: None,
            data_directory: None,
        }
    }

    /// An ephemeral Server that also listens on `address` with a fresh identity accepting
    /// exactly one fresh device key. [`BoundServer::endpoint`] then connects as that device.
    pub fn ephemeral_tcp(address: std::net::SocketAddr) -> io::Result<Self> {
        let client_key = DeviceKey::generate()?;
        let identity = ServerIdentity::ephemeral()?.with_authorized(client_key.public());
        // The low 64 bits carry the clock; the full epoch would push the path past the
        // 104-byte `sun_path` limit under the macOS temporary directory. The clock ticks
        // in microseconds there, so Servers started at once in one process also count.
        static STARTED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let socket_path = std::env::temp_dir().join(format!(
            "condr-tcp-{}-{:x}-{}.sock",
            std::process::id(),
            runtime_epoch() as u64,
            STARTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        Ok(Self {
            socket_path,
            listen: Some(address),
            p2p: false,
            snapshot_path: None,
            config_path: None,
            identity: Some(Arc::new(identity)),
            test_device: Some(client_key),
            cloud_url: None,
            data_directory: None,
        })
    }

    pub fn with_listen(mut self, address: std::net::SocketAddr) -> Self {
        self.listen = Some(address);
        self
    }

    pub fn with_identity(mut self, identity: ServerIdentity) -> Self {
        self.identity = Some(Arc::new(identity));
        self
    }

    pub fn with_cloud_url(mut self, url: impl Into<String>) -> Self {
        self.cloud_url = Some(url.into());
        self
    }

    pub fn local_endpoint(&self) -> Endpoint {
        Endpoint::local(&self.socket_path)
    }

    pub fn with_snapshot_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.snapshot_path = Some(path.into());
        self
    }

    /// Keeps the task store and the task files under `path` (ADR 0068).
    pub fn with_data_directory(mut self, path: impl Into<PathBuf>) -> Self {
        self.data_directory = Some(path.into());
        self
    }

    pub fn with_config_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.config_path = Some(path.into());
        self
    }

    pub fn snapshot_path(&self) -> Option<&std::path::Path> {
        self.snapshot_path.as_deref()
    }
}
