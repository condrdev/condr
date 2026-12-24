//! This machine's Server as a Client finds it: the files named after its socket, and
//! starting it detached through its Supervisor (ADR 0058) when nothing answers there.

use crate::{ClientConnection, Endpoint, EndpointStream, default_socket_path};
use condr_core::protocol::{AdminRequest, Answer, ServerMessage};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
#[cfg(not(windows))]
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};
#[cfg(windows)]
use windows_spawn::{Command, CreationFlags, SpawnOptions, Stdio};

/// How long starting a Server waits for one that is shutting down: it ends its Panes'
/// programs and writes its Snapshot first.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(10);

/// What starting this machine's Server passes it: the socket it answers on, the TCP
/// address and Peer-to-peer it also takes, and where it keeps its Snapshot.
#[derive(Clone, Debug)]
pub struct ServerLaunch {
    pub socket_path: PathBuf,
    pub listen: Option<SocketAddr>,
    pub p2p: bool,
    pub snapshot_path: Option<PathBuf>,
}

impl Default for ServerLaunch {
    /// The host's Server: default socket, and the TCP address and Peer-to-peer
    /// `config.toml` names, if any.
    fn default() -> Self {
        let config_path = condr_core::config_path();
        let socket_path = default_socket_path();
        Self {
            listen: load_listen(config_path.as_deref()),
            p2p: load_p2p(config_path.as_deref()),
            snapshot_path: default_snapshot_path(&socket_path),
            socket_path,
        }
    }
}

impl ServerLaunch {
    pub fn endpoint(&self) -> Endpoint {
        Endpoint::local(&self.socket_path)
    }
}

/// `[server] listen` from `config.toml`: the TCP address the Server also answers on.
/// Absent, blank or malformed means no TCP listener.
fn load_listen(path: Option<&Path>) -> Option<SocketAddr> {
    condr_core::read_config_value(path?, &["server"], "listen")
        .ok()??
        .as_str()?
        .trim()
        .parse()
        .ok()
}

/// `[server.p2p] enabled` from `config.toml`; absent or malformed means off.
fn load_p2p(path: Option<&Path>) -> bool {
    path.and_then(|path| {
        condr_core::read_config_value(path, &["server", "p2p"], "enabled")
            .ok()
            .flatten()
            .and_then(|value| value.as_bool())
    })
    .unwrap_or(false)
}

/// Where this machine's Server on `socket_path` keeps its Snapshot: `CONDR_SNAPSHOT_PATH`
/// when set, else a file named after the socket in the state directory.
pub fn default_snapshot_path(socket_path: &Path) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("CONDR_SNAPSHOT_PATH")
        && !path.is_empty()
    {
        return Some(PathBuf::from(path));
    }
    snapshot_path_for_endpoint(socket_path)
}

fn snapshot_path_for_endpoint(socket_path: &Path) -> Option<PathBuf> {
    endpoint_file(condr_core::state_directory(), socket_path, "snapshot")
}

fn endpoint_file(
    directory: Option<PathBuf>,
    socket_path: &Path,
    extension: &str,
) -> Option<PathBuf> {
    directory
        .map(|directory| directory.join(format!("{}.{extension}", server_log_stem(socket_path))))
}

/// The file stem a Server on `socket_path` gives its stderr redirect, its rolling log
/// files and the other files it keeps per endpoint.
pub fn server_log_stem(socket_path: &Path) -> String {
    format!("condr-server-{:016x}", stable_endpoint_id(socket_path))
}

/// The identity of the Server on `socket_path`: its local socket path; the TCP listener is
/// an extra door to the same Server and does not change it.
pub fn stable_endpoint_id(socket_path: &Path) -> u64 {
    #[cfg(unix)]
    let path = std::path::absolute(socket_path).unwrap_or_else(|_| socket_path.to_path_buf());
    #[cfg(not(unix))]
    let path = socket_path.to_path_buf();
    let text = format!("local:{}", path.to_string_lossy());
    text.bytes().fold(0xcbf29ce484222325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
    })
}

pub fn ensure_local_server() -> io::Result<Endpoint> {
    ensure_server(&ServerLaunch::default())
}

/// Connects to the host's Server, starting it detached through its Supervisor (ADR 0058)
/// first if nothing answers on its socket. Returns the local endpoint to talk to it on.
pub fn ensure_server(launch: &ServerLaunch) -> io::Result<Endpoint> {
    if let Some(endpoint) = running_endpoint(launch)? {
        return Ok(endpoint);
    }
    let executable = resolve_server_executable()?;
    spawn_server(launch, &executable)
}

/// [`ensure_server`] with an explicit Server binary instead of the lookup rules.
pub fn ensure_server_from(launch: &ServerLaunch, executable: &Path) -> io::Result<Endpoint> {
    if let Some(endpoint) = running_endpoint(launch)? {
        return Ok(endpoint);
    }
    spawn_server(launch, executable)
}

/// The local endpoint when a compatible Server already answers there. One that was asked to
/// stop, as a quitting GUI asks it (ADR 0111), answers nothing and still holds its bind
/// lock, which a Server started now would lose to it, so its end is waited for.
fn running_endpoint(launch: &ServerLaunch) -> io::Result<Option<Endpoint>> {
    let endpoint = launch.endpoint();
    let deadline = Instant::now() + SHUTDOWN_WAIT;
    loop {
        if let Ok(stream) = endpoint.connect() {
            match probe_protocol(stream) {
                Ok(()) => return Ok(Some(endpoint)),
                Err(error) if error.kind() == io::ErrorKind::InvalidData => return Err(error),
                Err(_) => {}
            }
        }
        let held = acquire_local_bind_lock(&launch.socket_path)
            .is_err_and(|error| error.kind() == io::ErrorKind::AddrInUse);
        if !held || Instant::now() >= deadline {
            return Ok(None);
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// Asks the Server at `endpoint` to stop and returns once it agreed; it then ends its
/// Panes and writes its Snapshot on its own.
pub fn stop_server(endpoint: &Endpoint) -> io::Result<()> {
    let (mut stream, welcome) = ClientConnection::welcome(endpoint.connect()?, "condr-stop")?;
    match ClientConnection::call_welcomed(&mut stream, &welcome, AdminRequest::StopServer(()))? {
        Answer::StopServer {
            outcome: Ok(()), ..
        } => Ok(()),
        // As a refusal read before Calls.
        Answer::StopServer {
            outcome: Err(failure),
            ..
        } => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "unexpected stop response: {:?}",
                ServerMessage::Error {
                    message: failure.message
                }
            ),
        )),
        _ => unreachable!("a Call is answered as its own method"),
    }
}

/// Takes the lock a Server holds from before it binds `path` until it has shut down, or
/// fails with `AddrInUse` while one does.
pub fn acquire_local_bind_lock(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let lock = options.open(local_bind_lock_path(path))?;
    match lock.try_lock() {
        Ok(()) => Ok(lock),
        Err(std::fs::TryLockError::WouldBlock) => Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            format!(
                "Condr server is already starting or running at {}",
                path.display()
            ),
        )),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

fn local_bind_lock_path(path: &Path) -> PathBuf {
    let mut lock_path = path.as_os_str().to_os_string();
    lock_path.push(".bind.lock");
    PathBuf::from(lock_path)
}

fn spawn_server(launch: &ServerLaunch, server_executable: &Path) -> io::Result<Endpoint> {
    let endpoint = launch.endpoint();
    let log_path = server_log_path(&launch.socket_path)?;
    if let Some(parent) = log_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut log_options = OpenOptions::new();
    log_options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        log_options.mode(0o600);
    }
    let log = log_options.open(&log_path).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!(
                "failed to open condr-server log at {}: {error}",
                log_path.display()
            ),
        )
    })?;
    let stderr = log.try_clone()?;
    let mut command = Command::new(server_executable);
    command.args(["server", "supervise"]);
    command.arg("--endpoint").arg(&launch.socket_path);
    if let Some(address) = launch.listen {
        command.arg("--listen").arg(address.to_string());
    }
    if launch.p2p {
        command.arg("--p2p");
    }
    if let Some(path) = &launch.snapshot_path {
        command.arg("--snapshot").arg(path);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(stderr));
    // Whoever starts it, launchd and systemd included, the Server and its Panes get what
    // the user's login shell sets up, PATH above all (ADR 0057).
    #[cfg(unix)]
    match crate::login_environment::captured() {
        Ok(environment) => {
            // `CONDR_*` stay the caller's: test endpoints and directories, the log filter.
            command.envs(
                environment
                    .iter()
                    .filter(|(key, _)| !key.starts_with("CONDR_"))
                    .map(|(key, value)| (key, value)),
            );
        }
        Err(error) => {
            tracing::warn!(
                "the Server keeps its launcher's environment, not the login shell's: {error}"
            );
        }
    }
    #[cfg(windows)]
    let spawn_result = spawn_detached(&mut command);
    #[cfg(not(windows))]
    let spawn_result = command.spawn();
    spawn_result.map_err(|error| {
        io::Error::new(
            error.kind(),
            format!(
                "failed to start the Server with {}: {error}",
                server_executable.display()
            ),
        )
    })?;

    for _ in 0..150 {
        if let Ok(stream) = endpoint.connect()
            && probe_protocol(stream).is_ok()
        {
            return Ok(endpoint);
        }
        thread::sleep(Duration::from_millis(10));
    }
    // The child reports why it gave up in its log; a person reading the failure should
    // not have to go and find it.
    let mut message = format!(
        "condr-server did not become ready; see {}",
        log_path.display()
    );
    if let Ok(log) = fs::read_to_string(&log_path) {
        let tail = log
            .lines()
            .rev()
            .take_while(|line| !line.contains("detached process"))
            .filter(|line| !line.trim().is_empty())
            .collect::<Vec<_>>();
        for line in tail.into_iter().rev() {
            message.push('\n');
            message.push_str(line.trim());
        }
    }
    Err(io::Error::new(io::ErrorKind::TimedOut, message))
}

/// Starts the detached Supervisor with this session's desktop shell as its parent (ADR
/// 0031): its Server then runs, and so does every Pane, as a program started from the
/// Start menu would, whoever launched it. Windows hands a child its parent's process mitigations, and an
/// installer or an agent's shell tool that enforces redirection trust would otherwise stop
/// every Pane from following the junctions users make (pnpm's store, linked skills).
#[cfg(windows)]
fn spawn_detached(command: &mut Command) -> io::Result<windows_spawn::Child> {
    let options = SpawnOptions::new().creation_flags(CreationFlags::DETACHED_PROCESS);
    match desktop_shell() {
        Some(shell) => command.spawn_with(options.parent_process(&shell)),
        None => {
            tracing::debug!("no desktop shell; the Server starts as its launcher's child");
            command.spawn_with(options)
        }
    }
}

/// The desktop shell of this session, `None` without a desktop (over SSH, in a service).
#[cfg(windows)]
#[allow(unsafe_code)] // Finding the shell's process has no safe wrapper.
fn desktop_shell() -> Option<windows_spawn::ParentProcess> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};
    // SAFETY: takes nothing; returns the shell's window or null.
    let window = unsafe { GetShellWindow() };
    if window.is_null() {
        return None;
    }
    let mut pid = 0;
    // SAFETY: `window` is a window handle and `pid` outlives the call.
    unsafe { GetWindowThreadProcessId(window, &mut pid) };
    if pid == 0 {
        return None;
    }
    windows_spawn::ParentProcess::open(pid)
        .inspect_err(|error| {
            tracing::debug!("cannot start the Server from the desktop shell: {error}")
        })
        .ok()
}

/// Where a detached Server's stderr goes. Not `.log`: the rolling appender prunes every
/// `<stem>*log` in the directory as an old day's file, and this one must stay.
fn server_log_path(socket_path: &Path) -> io::Result<PathBuf> {
    endpoint_file(condr_core::log_directory(), socket_path, "stderr").ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "no platform log directory is available",
        )
    })
}

static SERVER_EXECUTABLE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Names the binary this process starts the Server from, after `CONDR_SERVER_EXECUTABLE`
/// and before the sibling lookup. The macOS bundle's GUI sets it to the copy that
/// `condr server install` just placed (ADR 0016), so the Server outlives the bundle.
pub fn set_server_executable(path: PathBuf) {
    let _ = SERVER_EXECUTABLE.set(path);
}

/// The `condr` this process starts a Server from: `CONDR_SERVER_EXECUTABLE`, then what
/// [`set_server_executable`] named, then the `condr` beside this executable.
pub fn resolve_server_executable() -> io::Result<PathBuf> {
    if let Some(path) = std::env::var_os("CONDR_SERVER_EXECUTABLE") {
        let path = PathBuf::from(path);
        return path.is_file().then_some(path).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "CONDR_SERVER_EXECUTABLE does not name a file",
            )
        });
    }
    if let Some(path) = SERVER_EXECUTABLE.get() {
        return Ok(path.clone());
    }

    let current_executable = std::env::current_exe()?;
    // The Server and the CLI share the `condr` binary, which the GUI ships beside itself.
    let server_name = if cfg!(windows) { "condr.exe" } else { "condr" };
    let sibling = current_executable
        .parent()
        .map(|parent| parent.join(server_name))
        .unwrap_or_else(|| PathBuf::from(server_name));
    sibling.is_file().then_some(sibling).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "condr is not installed beside condr-gui; build or install the `condr` binary",
        )
    })
}

fn probe_protocol(stream: EndpointStream) -> io::Result<()> {
    ClientConnection::welcome(stream, "condr-probe").map(drop)
}

/// Checks whether a protocol-compatible server is reachable at the endpoint.
pub fn probe_server(endpoint: &Endpoint) -> io::Result<()> {
    probe_protocol(endpoint.connect()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_paths_use_platform_state_and_endpoint_identity() {
        let socket = snapshot_path_for_endpoint(Path::new("condr.sock")).unwrap();
        let pipe = snapshot_path_for_endpoint(Path::new("condr.pipe")).unwrap();
        let state_directory = condr_core::state_directory().unwrap();

        assert_eq!(socket.parent(), Some(state_directory.as_path()));
        assert_eq!(pipe.parent(), Some(state_directory.as_path()));
        assert_eq!(
            socket.extension().and_then(|value| value.to_str()),
            Some("snapshot")
        );
        assert_ne!(socket, pipe);
    }

    #[cfg(unix)]
    #[test]
    fn local_endpoint_identity_normalizes_relative_paths() {
        let relative = Path::new("condr.sock");
        let absolute = std::path::absolute(relative).unwrap();

        assert_eq!(stable_endpoint_id(relative), stable_endpoint_id(&absolute));
    }
}

#[cfg(all(test, windows))]
mod windows_tests;
