//! The standalone Condr runtime and its local client endpoint.

pub mod autostart;
mod client;
mod client_writer;
mod endpoint;
pub mod http;
pub mod install;
pub mod logging;
#[cfg(unix)]
pub mod login_environment;
pub mod noise;
pub mod p2p;
pub(crate) mod persistence;
mod poison;
mod server;
pub mod ssh;
#[cfg(feature = "store")]
pub(crate) mod store;
#[cfg(feature = "store")]
pub(crate) mod store_writer;
pub mod supervisor;
#[cfg(test)]
pub(crate) mod test_support;
pub mod upgrade;

pub use client::{ClientConnection, Refused};
pub use condr_client::{DIRECT_PORT, direct_address};
pub use endpoint::{
    CodeRoute, ConnectionCancellation, Endpoint, EndpointStream, P2pEndpoint, PairingCode,
    PairingError, SavedServer, TcpEndpoint, default_socket_path, load_saved_servers, redeem_code,
    save_saved_servers,
};
pub use noise::{DeviceKey, PublicKey, Secret, ServerIdentity};
pub use server::{
    BoundServer, ServerConfig, ServerHandle, ensure_local_server, ensure_server,
    ensure_server_from, load_listen, load_p2p, not_running, probe_server,
    resolve_server_executable, restart_server, restart_server_from, save_listen, save_p2p,
    server_admin, server_status, set_server_executable, stop_server, wait_for_shutdown,
};
pub use ssh::SshEndpoint;

/// Binds the configured server and runs until an explicit stop request.
pub fn run(config: ServerConfig) -> std::io::Result<()> {
    BoundServer::bind(config)?.run()
}
