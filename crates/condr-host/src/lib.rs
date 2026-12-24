//! What a Client on this desktop machine needs from it: the transports `condr-client` does
//! not carry (the local socket, SSH, the tunnel through this machine's Server), the saved
//! Devices, the Device key on disk, finding or starting this machine's Server, and Windows'
//! file manager. The GUI and the `condr` binary share it; the Server itself is
//! `condr-server`'s.

pub mod autostart;
mod client;
#[cfg(windows)]
pub mod desktop_shell;
mod device;
mod endpoint;
pub mod http;
mod local_server;
pub mod logging;
#[cfg(unix)]
pub mod login_environment;
pub mod ssh;

pub use client::ClientConnection;
pub use device::{DEVICE_KEY_FILE, device_name, identity_directory, load_device_key};
pub use endpoint::{
    CodeRoute, ConnectionCancellation, Endpoint, EndpointStream, SavedServer, connect_local,
    default_socket_path, load_saved_servers, redeem_code, save_saved_servers,
};
pub use local_server::{
    ServerLaunch, acquire_local_bind_lock, default_snapshot_path, ensure_local_server,
    ensure_server, ensure_server_from, probe_server, resolve_server_executable, server_log_stem,
    set_server_executable, stable_endpoint_id, stop_server,
};
pub use ssh::SshEndpoint;
