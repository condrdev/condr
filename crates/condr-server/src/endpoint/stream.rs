//! Transport-independent stream operations and connection cancellation.

use super::*;
use crate::noise::PublicKey;

pub enum EndpointStream {
    Local(LocalStream),
    Tcp(NoiseStream),
    Ssh(SshStream),
    /// The Client side of a Peer-to-peer connection: a local socket the machine's own
    /// Server splices onto the remote Device after a `Tunnel` frame (ADR 0025).
    Tunnel(LocalStream),
    /// The Server side of an accepted Peer-to-peer connection: one QUIC stream (ADR 0026).
    P2p(condr_client::P2pStream),
}

/// Cancels a pending or established remote connection without waiting for its
/// reader/writer queue. Local connections still use protocol Detach.
pub type ConnectionCancellation = condr_client::Cancellation<EndpointStream>;

impl std::io::Read for EndpointStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Local(stream) | Self::Tunnel(stream) => stream.read(buffer),
            Self::Tcp(stream) => stream.read(buffer),
            Self::Ssh(stream) => stream.read(buffer),
            Self::P2p(stream) => stream.read(buffer),
        }
    }
}

impl std::io::Write for EndpointStream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        match self {
            Self::Local(stream) | Self::Tunnel(stream) => stream.write(buffer),
            Self::Tcp(stream) => stream.write(buffer),
            Self::Ssh(stream) => stream.write(buffer),
            Self::P2p(stream) => stream.write(buffer),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Local(stream) | Self::Tunnel(stream) => stream.flush(),
            Self::Tcp(stream) => stream.flush(),
            Self::Ssh(stream) => stream.flush(),
            Self::P2p(stream) => stream.flush(),
        }
    }
}

impl EndpointStream {
    pub fn try_clone(&self) -> io::Result<Self> {
        match self {
            Self::Local(stream) => {
                use interprocess::TryClone as _;
                stream.try_clone().map(Self::Local)
            }
            Self::Tunnel(stream) => {
                use interprocess::TryClone as _;
                stream.try_clone().map(Self::Tunnel)
            }
            Self::Tcp(stream) => stream.try_clone().map(Self::Tcp),
            Self::Ssh(stream) => stream.try_clone().map(Self::Ssh),
            Self::P2p(stream) => stream.try_clone().map(Self::P2p),
        }
    }

    /// Records a TCP peer that connected with an invite as an authorized device; a no-op
    /// for local and already-paired peers. Call after its first message was read.
    pub fn complete_pairing(&self, client_name: &str) -> io::Result<()> {
        match self {
            Self::Local(_) | Self::Ssh(_) | Self::Tunnel(_) => Ok(()),
            Self::Tcp(stream) => stream.complete_pairing(client_name),
            Self::P2p(stream) => stream.complete_pairing(client_name),
        }
    }

    /// The Device key of a TCP peer; `None` for local connections.
    pub fn peer_key(&self) -> Option<PublicKey> {
        match self {
            Self::Local(_) | Self::Ssh(_) | Self::Tunnel(_) => None,
            Self::Tcp(stream) => stream.remote_public_key(),
            Self::P2p(stream) => stream.remote_public_key(),
        }
    }

    /// Whether the store still authorizes a TCP peer; local peers always are. Checked
    /// again after the handshake so a device revoked meanwhile never gets served.
    pub fn peer_authorized(&self) -> io::Result<bool> {
        match self {
            Self::Local(_) | Self::Ssh(_) | Self::Tunnel(_) => Ok(true),
            Self::Tcp(stream) => stream.peer_authorized(),
            Self::P2p(stream) => stream.peer_authorized(),
        }
    }

    /// Records that a TCP peer connected now under `client_name`, for `condr server
    /// clients` and the Pair device page, and whether it takes pushes (ADR 0047).
    pub fn record_peer_seen(&self, client_name: &str, push: bool) -> io::Result<()> {
        match self {
            Self::Local(_) | Self::Ssh(_) | Self::Tunnel(_) => Ok(()),
            Self::Tcp(stream) => stream.record_seen(client_name, push),
            Self::P2p(stream) => stream.record_seen(client_name, push),
        }
    }

    /// Whether the peer may change how other devices reach the Server. Local and SSH bridge
    /// connections execute on the Server host; a TCP or Peer-to-peer change could cut the
    /// very connection that made it (ADR 0038).
    pub fn may_administer(&self) -> bool {
        matches!(self, Self::Local(_) | Self::Ssh(_))
    }

    /// The transport's name for log spans.
    pub fn transport(&self) -> &'static str {
        match self {
            Self::Local(_) => "local",
            Self::Tcp(_) => "tcp",
            Self::Ssh(_) => "ssh",
            Self::Tunnel(_) => "tunnel",
            Self::P2p(_) => "p2p",
        }
    }

    /// Closes TCP/SSH for all clones; local streams close on drop.
    pub fn shutdown(&self) -> io::Result<()> {
        match self {
            Self::Local(_) | Self::Tunnel(_) => Ok(()),
            Self::Tcp(stream) => stream.shutdown(),
            Self::Ssh(stream) => stream.shutdown(),
            Self::P2p(stream) => stream.shutdown(),
        }
    }

    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        match self {
            Self::Local(stream) | Self::Tunnel(stream) => {
                use interprocess::local_socket::traits::Stream as _;
                match stream.set_recv_timeout(timeout) {
                    Ok(()) => Ok(()),
                    Err(error) if error.kind() == io::ErrorKind::Unsupported => Ok(()),
                    Err(error) => Err(error),
                }
            }
            Self::Tcp(stream) => stream.socket().set_read_timeout(timeout),
            Self::Ssh(stream) => stream.set_read_timeout(timeout),
            Self::P2p(stream) => {
                stream.set_read_timeout(timeout);
                Ok(())
            }
        }
    }
}

impl condr_client::ServerStream for EndpointStream {
    fn try_clone(&self) -> io::Result<Self> {
        EndpointStream::try_clone(self)
    }

    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        EndpointStream::set_read_timeout(self, timeout)
    }

    fn shutdown(&self) -> io::Result<()> {
        EndpointStream::shutdown(self)
    }

    /// SSH establishes its encrypted session before the first protocol byte, and a
    /// tunnelled Peer-to-peer dial looks the Device up, reaches the relay and punches
    /// through before the remote answers.
    fn welcome_timeout(&self) -> Duration {
        match self {
            Self::Ssh(_) | Self::Tunnel(_) => condr_client::SLOW_HANDSHAKE_TIMEOUT,
            Self::Local(_) | Self::Tcp(_) | Self::P2p(_) => condr_client::HANDSHAKE_TIMEOUT,
        }
    }

    fn cancel_by_shutdown(&self) -> bool {
        !matches!(self, Self::Local(_) | Self::Tunnel(_))
    }
}
