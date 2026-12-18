//! The standalone Condr runtime: the Server process and what only it and the CLI's
//! server-management commands need. What a Client on this machine needs is `condr-host`'s.

mod client_writer;
mod endpoint;
pub mod install;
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

pub use noise::ServerIdentity;
pub use server::{
    BoundServer, ServerConfig, ServerHandle, not_running, refresh_skill, restart_server,
    restart_server_from, save_listen, save_p2p, server_admin, server_status, stop_server,
    wait_for_shutdown,
};

/// Binds the configured server and runs until an explicit stop request.
pub fn run(config: ServerConfig) -> std::io::Result<()> {
    BoundServer::bind(config)?.run()
}
