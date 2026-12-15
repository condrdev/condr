use super::*;

use condr_host::{server_log_stem, stable_endpoint_id};
use std::path::Path;

/// Where a Server keeps its Tasks (ADR 0068): the data directory for the host's Server,
/// and a directory of its own under it for any other endpoint, as each endpoint has its
/// own Snapshot, so no two Servers share a task store.
pub(super) fn default_data_directory(socket_path: &Path) -> Option<PathBuf> {
    let root = condr_core::data_directory()?;
    Some(
        if stable_endpoint_id(socket_path) == stable_endpoint_id(&default_socket_path()) {
            root
        } else {
            root.join(server_log_stem(socket_path))
        },
    )
}

/// Where a Server with no data directory, as tests start, writes its task files: under
/// the per-user runtime directory, which only the person can read.
pub(super) fn temporary_task_files(socket_path: &Path) -> PathBuf {
    condr_core::runtime_directory()
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("{}-tasks", server_log_stem(socket_path)))
}

/// Where a Server with no data directory writes its Team runs' Briefs and long messages.
pub(super) fn temporary_team_files(socket_path: &Path) -> PathBuf {
    condr_core::runtime_directory()
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("{}-team-runs", server_log_stem(socket_path)))
}

pub(super) fn runtime_epoch() -> u128 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    (u128::from(std::process::id()) << 96) ^ nanos
}

/// Stops the host's Server and waits for its listener ownership to be released before
/// starting a replacement. An absent Server is started normally.
pub fn restart_server(config: ServerConfig) -> io::Result<Endpoint> {
    let executable = condr_host::resolve_server_executable()?;
    restart_server_from(config, &executable)
}

/// [`restart_server`], but the replacement is `executable` rather than whatever the
/// lookup rules would pick; `condr server install` runs from a temporary copy.
pub fn restart_server_from(config: ServerConfig, executable: &Path) -> io::Result<Endpoint> {
    // Read now: the shell's profile would otherwise lengthen the time without a Server.
    #[cfg(unix)]
    let _ = condr_host::login_environment::captured();
    let endpoint = config.local_endpoint();
    match stop_server(&endpoint) {
        Ok(()) => {}
        // Nothing answers, but a Server that just stopped may still hold its bind lock.
        Err(error) if not_running(&error) => {}
        Err(error) => return Err(error),
    }
    wait_for_shutdown(&config.socket_path)?;
    condr_host::ensure_server_from(&config.launch(), executable)
}

/// Waits until a stopped Server has released its listener and its Supervisor has
/// exited, for up to 30 seconds.
pub fn wait_for_shutdown(socket_path: &Path) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(30);
    // Whether the listener was free while a Supervisor lived: it was between restarts.
    let mut between_restarts = false;
    loop {
        // The bind lock outlives PTY shutdown and the final Snapshot flush. Polling
        // it also avoids filling a socket backlog after the accept loop has stopped.
        let released = match crate::endpoint::acquire_local_bind_lock(socket_path) {
            Ok(lock) => {
                drop(lock);
                true
            }
            Err(error) if error.kind() == io::ErrorKind::AddrInUse => false,
            // No Server ever bound here: the socket directory does not exist yet.
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        // The Supervisor exits just after its Server; until then `condr.exe` is in use,
        // and an upgrade or uninstall that waited on this could not replace it.
        if released && !crate::supervisor::is_running(socket_path)? {
            return Ok(());
        }
        if released {
            between_restarts = true;
        } else if between_restarts {
            // The Server had crashed when this was asked to stop it, and its Supervisor
            // has started it again; that one is stopped too, which ends the Supervisor.
            between_restarts = stop_server(&Endpoint::local(socket_path)).is_err();
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the Server did not finish shutting down within 30 seconds",
            ));
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// Sends one `ServerAdmin` command to the running Server, as Settings does (ADR 0038), and
/// returns its answer; the Server's refusal is the error.
pub fn server_admin(
    endpoint: &Endpoint,
    command: ServerAdminCommand,
) -> io::Result<ServerAdminResponse> {
    let (mut stream, welcome) = ClientConnection::welcome(endpoint.connect()?, "condr-admin")?;
    // Invite waits on Condr Cloud before it answers (ADR 0098); the handshake's timeout
    // would end the wait first.
    condr_client::ServerStream::set_read_timeout(
        &stream,
        Some(super::pairing::REGISTER_BUDGET + HANDSHAKE_TIMEOUT),
    )?;
    condr_core::protocol::write_message(
        &mut stream,
        &ClientMessage::ServerAdmin {
            server_id: welcome.server_id,
            command,
        },
    )
    .map_err(|error| io::Error::other(error.to_string()))?;
    match condr_core::protocol::read_message(&mut stream)
        .map_err(|error| io::Error::other(error.to_string()))?
    {
        ServerMessage::ServerAdmin(response) => Ok(response),
        ServerMessage::Error { message } => Err(io::Error::other(message)),
        other => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unexpected admin response: {other:?}"),
        )),
    }
}

/// Asks the running Server for its `Status` admin report.
pub fn server_status(endpoint: &Endpoint) -> io::Result<ServerAdminResponse> {
    match server_admin(endpoint, ServerAdminCommand::Status)? {
        response @ ServerAdminResponse::Status { .. } => Ok(response),
        other => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unexpected status response: {other:?}"),
        )),
    }
}

/// Whether a [`stop_server`] error means there was no Server left to stop: nothing
/// listens, or the one there went away mid-handshake, as a crashing Server does.
pub fn not_running(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound
            | io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::BrokenPipe
            | io::ErrorKind::UnexpectedEof
    )
}

pub fn stop_server(endpoint: &Endpoint) -> io::Result<()> {
    let (mut stream, welcome) = ClientConnection::welcome(endpoint.connect()?, "condr-stop")?;
    condr_core::protocol::write_message(
        &mut stream,
        &ClientMessage::StopServer {
            server_id: welcome.server_id,
        },
    )
    .map_err(|error| io::Error::other(error.to_string()))?;
    match condr_core::protocol::read_message(&mut stream)
        .map_err(|error| io::Error::other(error.to_string()))?
    {
        ServerMessage::ServerStopping => Ok(()),
        other => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unexpected stop response: {other:?}"),
        )),
    }
}
