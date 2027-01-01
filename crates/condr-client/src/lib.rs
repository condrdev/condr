//! What a Client does with a Server short of drawing it (ADR 0039): the Device key, both
//! ends of the TCP and Peer-to-peer transports, and the connection the GUI, the CLI and the
//! Companion share. `condr-host` adds the desktop's local socket, SSH and `Tunnel`.

mod calls;
pub mod chat;
pub mod cloud;
mod connection;
mod forward;
mod frames;
pub mod group;
mod io;
mod key;
mod model;
mod noise;
pub mod p2p;
pub mod pairing;
mod remote;
mod streams;
mod tcp;
mod transfer;

pub use connection::{
    Cancellation, ClientConnection, Connector, HANDSHAKE_TIMEOUT, Refused, SLOW_HANDSHAKE_TIMEOUT,
    ServerStream,
};
pub use forward::{
    Forward, ForwardEvent, LinkStatus, LocalPort, StreamLink, StreamOpener, bind_loopback,
    describe as describe_stream_error, isolated, splice,
};
pub use frames::{ClientTerminal, TerminalVisualSlot, read_bootstrap_batches};
pub use io::{ConnectionIo, Incoming, disconnect_reason};
pub use key::{DeviceKey, PublicKey, Secret};
pub use model::{
    AgentChange, AppliedEvent, BootstrapChange, EventOrder, NextEvent, SessionModel,
    UNKNOWN_MESSAGE_WINDOW, UNREADABLE,
};
pub use noise::{Authority, NoiseStream};
pub use p2p::{P2pEndpoint, P2pNode, P2pStream};
pub use pairing::{PairingCode, PairingError};
pub use remote::{RemoteEndpoint, RemoteStream};
pub use streams::{Stream, StreamConnection, StreamFailure};
pub use tcp::{DIRECT_PORT, TcpEndpoint, configure_tcp, direct_address};
pub use transfer::{
    TransferCancel, download, drop_file, fetch_chat_image, fetch_image, upload, upload_chat_image,
};
