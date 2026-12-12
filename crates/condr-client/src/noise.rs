//! Authentication and encryption for TCP connections, modelled on WireGuard (ADR 0011).
//!
//! Each Device holds one persistent Ed25519 key (ADR 0025); the X25519 static key Noise
//! speaks with is derived from it. A connection is one
//! `Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s` handshake: the Client already knows the Server's
//! key, sends its own static key encrypted in the first message together with the Ed25519
//! key it derives from, and the Server only answers peers it recognises by that Ed25519 key
//! after checking the two agree. An authorized peer uses the all-zero pre-shared key, as an
//! unconfigured WireGuard peer does. Pairing a new device uses a one-time, short-lived invite
//! secret as that pre-shared key instead; the Server records the device's public key once the
//! first transport message proves the Client held the secret.
//!
//! After the handshake every byte of the ordinary framed protocol travels inside Noise
//! transport records of at most 64 KiB (`u16` big-endian length, then ciphertext).

use crate::{DeviceKey, PublicKey, Secret};
use snow::{HandshakeState, TransportState};
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};

/// What the side that accepts a TCP or Peer-to-peer connection asks of the Server it runs
/// in (ADR 0039): its own key, and its store of paired Devices. `condr-server` keeps that
/// store in its identity directory; a Client, which only dials, answers with its key alone.
pub trait Authority: Send + Sync {
    /// The key this side answers with.
    fn device_key(&self) -> io::Result<DeviceKey>;
    /// Whether `device` is paired, as of the store right now.
    fn is_authorized(&self, device: &PublicKey) -> io::Result<bool>;
    /// The invite an unknown Device may redeem, while one is waiting.
    fn pending_invite(&self) -> io::Result<Option<Secret>>;
    /// Records `device` as paired under `name`, provided `invite` is still the pending
    /// one: the first device to finish wins, and a stale invite cannot consume a newer one.
    fn complete_pairing(&self, device: PublicKey, name: &str, invite: &Secret) -> io::Result<()>;
    /// Notes that `device` connected now, under the name its `Hello` gave: a device renamed
    /// since it paired is listed by its new name. `push` is what that `Hello` said (ADR 0047).
    fn record_seen(&self, device: &PublicKey, name: &str, push: bool) -> io::Result<()>;
}

/// A key alone authorizes no one: what a Client that only dials hands its endpoint.
impl Authority for DeviceKey {
    fn device_key(&self) -> io::Result<DeviceKey> {
        Ok(self.clone())
    }

    fn is_authorized(&self, _: &PublicKey) -> io::Result<bool> {
        Ok(false)
    }

    fn pending_invite(&self) -> io::Result<Option<Secret>> {
        Ok(None)
    }

    fn complete_pairing(&self, _: PublicKey, _: &str, _: &Secret) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "this device cannot pair devices",
        ))
    }

    fn record_seen(&self, _: &PublicKey, _: &str, _: bool) -> io::Result<()> {
        Ok(())
    }
}

/// The pre-shared key to answer `remote` with: the zero key for an authorized device, or
/// the pending invite for an unknown one, which it then redeems. `None` refuses the peer.
fn psk_for(
    authority: &dyn Authority,
    remote: &PublicKey,
) -> io::Result<Option<(Secret, Option<Secret>)>> {
    if authority.is_authorized(remote)? {
        return Ok(Some((Secret::from_bytes([0; 32]), None)));
    }
    Ok(authority
        .pending_invite()?
        .map(|invite| (invite.clone(), Some(invite))))
}

const NOISE_PATTERN: &str = "Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s";

/// `IKpsk2` mixes the pre-shared key into the second message.
const PSK_LOCATION: usize = 2;

const TAG_LEN: usize = 16;

const MAX_RECORD: usize = 65535;

const MAX_PLAINTEXT: usize = MAX_RECORD - TAG_LEN;

/// A TCP connection carrying Noise records. Clones share one transport state, so one
/// clone may read while another writes, as the framed protocol does.
pub struct NoiseStream {
    socket: TcpStream,
    noise: Arc<Mutex<Noise>>,
    /// Decrypted bytes not yet handed to the reader.
    plaintext: Vec<u8>,
    consumed: usize,
    /// Written bytes not yet encrypted; `flush` sends them as one record.
    pending: Vec<u8>,
    ciphertext: Vec<u8>,
}

enum Noise {
    Initiator {
        handshake: Box<HandshakeState>,
        server_key: PublicKey,
        /// This Device's Ed25519 key, sent in the first message so the Server can record
        /// it; the Server checks it is the key the static key derives from.
        claim: PublicKey,
    },
    Responder {
        handshake: Box<HandshakeState>,
        authority: Arc<dyn Authority>,
    },
    Transport {
        transport: Box<TransportState>,
        /// The peer's Device key: the Server's on the Client side, the device's on the
        /// Server side.
        remote: PublicKey,
        /// Set on the Server side, so a connection knows whether its peer is the host.
        authority: Option<Arc<dyn Authority>>,
        /// The invite the peer is redeeming, until the pairing is recorded.
        pairing: Option<Secret>,
        /// Whether a transport message from the peer has decrypted yet.
        verified: bool,
    },
    Failed,
}

impl NoiseStream {
    /// The Client side: `client_key` connects to the Server whose Device key is
    /// `server_key`, presenting `invite` when this device is not paired yet.
    pub fn initiator(
        socket: TcpStream,
        server_key: &PublicKey,
        client_key: &DeviceKey,
        invite: Option<&Secret>,
    ) -> io::Result<Self> {
        let psk = invite.map_or([0; 32], |invite| *invite.as_bytes());
        let server_static = server_key
            .montgomery()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid Server key"))?;
        let handshake = builder()?
            .local_private_key(client_key.noise_private())
            .and_then(|builder| builder.remote_public_key(&server_static))
            .and_then(|builder| builder.psk(PSK_LOCATION as u8, &psk))
            .and_then(|builder| builder.build_initiator())
            .map_err(noise_error)?;
        Ok(Self::new(
            socket,
            Noise::Initiator {
                handshake: Box::new(handshake),
                server_key: *server_key,
                claim: client_key.public(),
            },
        ))
    }

    /// The Server side; the handshake runs on first use, not on accept.
    pub fn responder(socket: TcpStream, authority: Arc<dyn Authority>) -> io::Result<Self> {
        let key = authority.device_key()?;
        let handshake = builder()?
            .local_private_key(key.noise_private())
            .and_then(|builder| builder.build_responder())
            .map_err(noise_error)?;
        Ok(Self::new(
            socket,
            Noise::Responder {
                handshake: Box::new(handshake),
                authority,
            },
        ))
    }

    fn new(socket: TcpStream, noise: Noise) -> Self {
        Self {
            socket,
            noise: Arc::new(Mutex::new(noise)),
            plaintext: Vec::new(),
            consumed: 0,
            pending: Vec::new(),
            ciphertext: Vec::new(),
        }
    }

    pub fn socket(&self) -> &TcpStream {
        &self.socket
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            socket: self.socket.try_clone()?,
            noise: Arc::clone(&self.noise),
            plaintext: Vec::new(),
            consumed: 0,
            pending: Vec::new(),
            ciphertext: Vec::new(),
        })
    }

    /// Records the peer as an authorized device if it connected with an invite. Call once
    /// the peer's first message has been read, which is what proves it held the invite.
    pub fn complete_pairing(&self, name: &str) -> io::Result<()> {
        let noise = Arc::clone(&self.noise);
        let mut noise = lock(&noise);
        let Noise::Transport {
            remote,
            authority,
            pairing,
            verified,
            ..
        } = &mut *noise
        else {
            return Err(rejected("handshake incomplete"));
        };
        match (pairing.as_ref(), *verified, authority.as_ref()) {
            (None, _, _) => Ok(()),
            (Some(_), false, _) => Err(rejected("invite not yet proven")),
            (Some(_), true, None) => Err(rejected("no Server identity to record the device")),
            (Some(invite), true, Some(authority)) => {
                authority.complete_pairing(*remote, name, invite)?;
                *pairing = None;
                Ok(())
            }
        }
    }

    /// Server side: whether the store still authorizes the peer. Read again after the
    /// handshake so a device revoked meanwhile is refused before it is served.
    pub fn peer_authorized(&self) -> io::Result<bool> {
        match &*lock(&self.noise) {
            Noise::Transport {
                remote,
                authority: Some(authority),
                ..
            } => authority.is_authorized(remote),
            Noise::Transport {
                authority: None, ..
            } => Ok(true),
            _ => Ok(false),
        }
    }

    /// Server side: records that the peer connected now, under the name and `push` its
    /// `Hello` gave.
    pub fn record_seen(&self, name: &str, push: bool) -> io::Result<()> {
        match &*lock(&self.noise) {
            Noise::Transport {
                remote,
                authority: Some(authority),
                ..
            } => authority.record_seen(remote, name, push),
            _ => Ok(()),
        }
    }

    /// Server side, before anything is read: whether the peer opened with a record of
    /// length zero, which no Noise handshake sends and a pairing code's exchange starts
    /// with (ADR 0098). That record is consumed; the exchange then runs on [`Self::socket`].
    pub fn opens_pairing(&self) -> io::Result<bool> {
        if !matches!(&*lock(&self.noise), Noise::Responder { .. }) {
            return Ok(false);
        }
        let mut prefix = [0; 2];
        // The read timeout only counts while nothing is buffered: a peer that stops after
        // one zero byte would be peeked at forever, even once it has gone.
        let deadline = std::time::Instant::now() + crate::HANDSHAKE_TIMEOUT;
        loop {
            match self.socket.peek(&mut prefix)? {
                0 => return Ok(false),
                1 if prefix[0] == 0 && std::time::Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                1 if prefix[0] == 0 => return Ok(false),
                _ => break,
            }
        }
        if prefix != [0, 0] {
            return Ok(false);
        }
        (&self.socket).read_exact(&mut prefix)?;
        Ok(true)
    }

    /// Runs the handshake now instead of on first use; tests use it to hold a
    /// handshaken connection without sending anything.
    #[doc(hidden)]
    pub fn handshake(&mut self) -> io::Result<()> {
        self.ensure_transport()
    }

    /// The peer's Device key once the handshake has run.
    pub fn remote_public_key(&self) -> Option<PublicKey> {
        match &*lock(&self.noise) {
            Noise::Transport { remote, .. } => Some(*remote),
            _ => None,
        }
    }

    /// Closes the connection for every clone; the reader sees end of stream.
    pub fn shutdown(&self) -> io::Result<()> {
        self.socket.shutdown(std::net::Shutdown::Both)
    }

    /// Runs the handshake if it has not happened yet.
    fn ensure_transport(&mut self) -> io::Result<()> {
        let noise = Arc::clone(&self.noise);
        let mut noise = lock(&noise);
        match &*noise {
            Noise::Transport { .. } => return Ok(()),
            Noise::Failed => return Err(rejected("handshake failed earlier")),
            Noise::Initiator { .. } | Noise::Responder { .. } => {}
        }
        let mut buffer = vec![0; MAX_RECORD];
        let result = match std::mem::replace(&mut *noise, Noise::Failed) {
            Noise::Initiator {
                mut handshake,
                server_key,
                claim,
            } => {
                write_handshake(
                    &mut self.socket,
                    &mut handshake,
                    claim.as_bytes(),
                    &mut buffer,
                )?;
                if read_handshake(&mut self.socket, &mut handshake, &mut buffer)?.is_none() {
                    return Err(rejected(
                        "the Server closed the handshake: this device is not authorized \
                         (pair it with `condr server invite`) or the Server key differs",
                    ));
                }
                handshake
                    .into_transport_mode()
                    .map(|transport| Noise::Transport {
                        transport: Box::new(transport),
                        remote: server_key,
                        authority: None,
                        pairing: None,
                        verified: true,
                    })
            }
            Noise::Responder {
                mut handshake,
                authority,
            } => {
                let Some(payload) = read_handshake(&mut self.socket, &mut handshake, &mut buffer)?
                else {
                    return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
                };
                let remote_static = handshake
                    .get_remote_static()
                    .and_then(|key| <[u8; 32]>::try_from(key).ok())
                    .ok_or_else(|| rejected("peer sent no static key"))?;
                // The peer names its Ed25519 key; the static key it just proved it holds
                // must be the one that key derives from, else it could pair a key it
                // does not own.
                let remote = <[u8; 32]>::try_from(payload)
                    .map(PublicKey::from_bytes)
                    .map_err(|_| rejected("peer sent no device key"))?;
                if remote.montgomery() != Some(remote_static) {
                    return Err(rejected(format!(
                        "device key {remote} does not match the static key the peer used"
                    )));
                }
                let Some((psk, pairing)) = psk_for(authority.as_ref(), &remote)? else {
                    return Err(rejected(format!("unknown device {remote}")));
                };
                handshake
                    .set_psk(PSK_LOCATION, psk.as_bytes())
                    .map_err(noise_error)?;
                write_handshake(&mut self.socket, &mut handshake, &[], &mut buffer)?;
                handshake
                    .into_transport_mode()
                    .map(|transport| Noise::Transport {
                        transport: Box::new(transport),
                        remote,
                        authority: Some(authority),
                        pairing,
                        verified: false,
                    })
            }
            Noise::Transport { .. } | Noise::Failed => unreachable!(),
        };
        *noise = result.map_err(noise_error)?;
        Ok(())
    }

    fn send_record(&mut self, plaintext: &[u8]) -> io::Result<()> {
        self.ensure_transport()?;
        self.ciphertext.resize(2 + plaintext.len() + TAG_LEN, 0);
        let written = {
            let noise = Arc::clone(&self.noise);
            let mut noise = lock(&noise);
            let Noise::Transport { transport, .. } = &mut *noise else {
                return Err(rejected("handshake incomplete"));
            };
            transport
                .write_message(plaintext, &mut self.ciphertext[2..])
                .map_err(noise_error)?
        };
        self.ciphertext[..2].copy_from_slice(&(written as u16).to_be_bytes());
        self.socket.write_all(&self.ciphertext[..2 + written])
    }

    fn send_pending(&mut self) -> io::Result<()> {
        let mut pending = std::mem::take(&mut self.pending);
        let result = self.send_record(&pending);
        pending.clear();
        self.pending = pending;
        result
    }
}

impl Read for NoiseStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.consumed == self.plaintext.len() {
            self.ensure_transport()?;
            let mut record = Vec::new();
            if !read_record(&mut self.socket, &mut record)? {
                return Ok(0);
            }
            self.plaintext.resize(record.len(), 0);
            let length = {
                let noise = Arc::clone(&self.noise);
                let mut noise = lock(&noise);
                let Noise::Transport {
                    transport,
                    verified,
                    ..
                } = &mut *noise
                else {
                    return Err(rejected("handshake incomplete"));
                };
                let length = transport
                    .read_message(&record, &mut self.plaintext)
                    .map_err(|error| {
                        io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!("undecryptable record: {error}"),
                        )
                    })?;
                *verified = true;
                length
            };
            self.plaintext.truncate(length);
            self.consumed = 0;
        }
        let available = &self.plaintext[self.consumed..];
        let length = available.len().min(buffer.len());
        buffer[..length].copy_from_slice(&available[..length]);
        self.consumed += length;
        Ok(length)
    }
}

impl Write for NoiseStream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let mut remaining = buffer;
        if !self.pending.is_empty() {
            let count = remaining.len().min(MAX_PLAINTEXT - self.pending.len());
            self.pending.extend_from_slice(&remaining[..count]);
            remaining = &remaining[count..];
            if self.pending.len() == MAX_PLAINTEXT {
                self.send_pending()?;
            }
        }
        let (records, remainder) = remaining.as_chunks::<MAX_PLAINTEXT>();
        for record in records {
            self.send_record(record)?;
        }
        self.pending.extend_from_slice(remainder);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if !self.pending.is_empty() {
            self.send_pending()?;
        }
        self.socket.flush()
    }
}

fn lock(noise: &Mutex<Noise>) -> std::sync::MutexGuard<'_, Noise> {
    noise
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn builder() -> io::Result<snow::Builder<'static>> {
    NOISE_PATTERN
        .parse()
        .map(snow::Builder::new)
        .map_err(noise_error)
}

fn write_handshake(
    socket: &mut TcpStream,
    handshake: &mut HandshakeState,
    payload: &[u8],
    buffer: &mut [u8],
) -> io::Result<()> {
    let length = handshake
        .write_message(payload, &mut buffer[2..])
        .map_err(noise_error)?;
    buffer[..2].copy_from_slice(&(length as u16).to_be_bytes());
    socket.write_all(&buffer[..2 + length])?;
    socket.flush()
}

/// The message's payload, or `None` when the peer closed the connection instead of
/// continuing the handshake.
fn read_handshake<'b>(
    socket: &mut TcpStream,
    handshake: &mut HandshakeState,
    buffer: &'b mut [u8],
) -> io::Result<Option<&'b [u8]>> {
    let mut record = Vec::new();
    if !read_record(socket, &mut record)? {
        return Ok(None);
    }
    let length = handshake
        .read_message(&record, buffer)
        .map_err(|error| rejected(format!("handshake rejected: {error}")))?;
    Ok(Some(&buffer[..length]))
}

/// Reads one record into `record`; false on a clean end of stream before any byte.
fn read_record(socket: &mut TcpStream, record: &mut Vec<u8>) -> io::Result<bool> {
    let mut prefix = [0; 2];
    match socket.read(&mut prefix[..1])? {
        0 => return Ok(false),
        _ => socket.read_exact(&mut prefix[1..])?,
    }
    let length = usize::from(u16::from_be_bytes(prefix));
    if length < TAG_LEN {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Noise record shorter than its authentication tag",
        ));
    }
    record.resize(length, 0);
    socket.read_exact(record)?;
    Ok(true)
}

fn noise_error(error: snow::Error) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, format!("Noise: {error}"))
}

fn rejected(reason: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, reason.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::TcpListener, thread};

    /// A Server that knows one paired Device and holds no invite.
    struct Paired {
        key: DeviceKey,
        device: PublicKey,
    }

    impl Authority for Paired {
        fn device_key(&self) -> io::Result<DeviceKey> {
            Ok(self.key.clone())
        }

        fn is_authorized(&self, device: &PublicKey) -> io::Result<bool> {
            Ok(*device == self.device)
        }

        fn pending_invite(&self) -> io::Result<Option<Secret>> {
            Ok(None)
        }

        fn complete_pairing(&self, _: PublicKey, _: &str, _: &Secret) -> io::Result<()> {
            Err(rejected("no invite"))
        }

        fn record_seen(&self, _: &PublicKey, _: &str, _: bool) -> io::Result<()> {
            Ok(())
        }
    }

    fn pair(
        identity: &Arc<Paired>,
        client: &DeviceKey,
        invite: Option<&Secret>,
    ) -> (NoiseStream, thread::JoinHandle<io::Result<NoiseStream>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let responder = Arc::clone(identity);
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept()?;
            NoiseStream::responder(socket, responder)
        });
        let socket = TcpStream::connect(address).unwrap();
        let client =
            NoiseStream::initiator(socket, &identity.key.public(), client, invite).unwrap();
        (client, server)
    }

    fn identity() -> (Arc<Paired>, DeviceKey) {
        let client = DeviceKey::generate().unwrap();
        let identity = Paired {
            key: DeviceKey::generate().unwrap(),
            device: client.public(),
        };
        (Arc::new(identity), client)
    }
    /// The static key proves what the peer holds; the Ed25519 key it names must derive
    /// to it, else an authorized Device's key could be claimed by anyone.
    #[test]
    fn a_peer_claiming_another_device_key_is_refused() {
        let (identity, authorized) = identity();
        let impostor = DeviceKey::generate().unwrap();
        let (mut client, server) = pair(&identity, &impostor, None);
        if let Noise::Initiator { claim, .. } = &mut *lock(&client.noise) {
            *claim = authorized.public();
        }
        let server = thread::spawn(move || server.join().unwrap()?.read(&mut [0; 16]));
        let error = client
            .write_all(b"hello")
            .and_then(|()| client.flush())
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        let error = server.join().unwrap().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(error.to_string().contains("does not match"), "{error}");
    }

    /// One zero byte stays buffered, so every peek finds it; the Server still gives up
    /// after the handshake's timeout instead of holding the connection's thread.
    #[test]
    fn a_peer_that_stops_after_one_zero_byte_is_not_waited_on_forever() {
        let (identity, _) = identity();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        peer.write_all(&[0]).unwrap();
        let (socket, _) = listener.accept().unwrap();
        let server = NoiseStream::responder(socket, identity).unwrap();
        let started = std::time::Instant::now();
        assert!(!server.opens_pairing().unwrap());
        assert!(started.elapsed() < 2 * crate::HANDSHAKE_TIMEOUT);
    }

    #[test]
    fn authorized_peer_round_trips_records_larger_than_one_noise_message() {
        let (identity, client) = identity();
        let (mut client, server) = pair(&identity, &client, None);
        let payload = (0..2_000_000_u32).map(|i| i as u8).collect::<Vec<_>>();
        let expected = payload.clone();
        let echo = thread::spawn(move || {
            let mut server = server.join().unwrap().unwrap();
            let mut received = vec![0; expected.len()];
            server.read_exact(&mut received).unwrap();
            assert_eq!(received, expected);
            server.write_all(b"ok").unwrap();
            server.flush().unwrap();
        });
        client.write_all(&payload[..7]).unwrap();
        client.write_all(&payload[7..1_500_000]).unwrap();
        for fragment in payload[1_500_000..].chunks(997) {
            client.write_all(fragment).unwrap();
        }
        assert!(client.pending.capacity() <= 2 * MAX_PLAINTEXT);
        client.flush().unwrap();
        let mut reply = [0; 2];
        client.read_exact(&mut reply).unwrap();
        assert_eq!(&reply, b"ok");
        echo.join().unwrap();
    }
}
