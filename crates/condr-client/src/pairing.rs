//! A pairing code (ADR 0098): eight characters that stand in for an Invite's link. The
//! first four are its slot, which finds the Device; all eight are the password of a SPAKE2
//! exchange, which hands the new Device the Device id and the Invite sealed under the key
//! it derives. The new Device then pairs with them as the link it would have pasted, so
//! the code adds nothing to how a Device is paired, only to how its link arrives.
//!
//! The exchange is four frames: the Client's SPAKE2 message in a `ClientHandshake`, the
//! Server's in a `Welcome`, the Client's confirmation, and the Server's sealed payload or a
//! refusal. The Client confirms first, so a Device that proves nothing learns nothing, and
//! each wrong guess costs a live exchange the Server counts. The identities are fixed
//! labels: a middleman who relays the frames gains nothing, since the payload names the
//! real Device and only the two ends hold the key that opens it.

use crate::{PublicKey, Secret};
use chacha20poly1305::aead::{Aead as _, KeyInit as _};
use condr_core::protocol::{
    ClientHandshake, FramingError, PairingStep, Refusal, Welcome, read_message, write_message,
};
use hmac::Mac as _;
use spake2::{Ed25519Group, Identity, Password, Spake2};
use std::fmt;
use std::io::{self, Read, Write};

/// The 32 symbols a code is written in: no 0, 1, I or O, which read alike.
pub const ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";

const LENGTH: usize = 8;

/// The characters that find the Device.
const SLOT_LENGTH: usize = 4;

const CLIENT: &[u8] = b"condr pairing client";
const SERVER: &[u8] = b"condr pairing server";
const CONFIRM: &[u8] = b"condr pairing confirm";
const SEAL: &[u8] = b"condr pairing seal";

/// An Invite's pairing code, in its normalized form: eight symbols of [`ALPHABET`].
#[derive(Clone, Eq, PartialEq)]
pub struct PairingCode([u8; LENGTH]);

impl PairingCode {
    /// A fresh code: each symbol is five bits of a random byte, so none is likelier.
    pub fn generate() -> io::Result<Self> {
        let mut bytes = [0; LENGTH];
        getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
        Ok(Self(bytes.map(|byte| ALPHABET[usize::from(byte & 31)])))
    }

    /// A typed code: case, spaces and hyphens are ignored; anything else, or a length other
    /// than eight, is refused.
    pub fn parse(text: &str) -> io::Result<Self> {
        let invalid = || {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "a pairing code has 8 letters and digits, like K7QF-2M9X",
            )
        };
        let mut code = [0; LENGTH];
        let mut length = 0;
        for character in text.chars().filter(|c| !c.is_whitespace() && *c != '-') {
            let symbol = u8::try_from(character.to_ascii_uppercase()).map_err(|_| invalid())?;
            if !ALPHABET.contains(&symbol) || length == LENGTH {
                return Err(invalid());
            }
            code[length] = symbol;
            length += 1;
        }
        if length == LENGTH {
            Ok(Self(code))
        } else {
            Err(invalid())
        }
    }

    /// The four characters Condr Cloud finds the Device by.
    pub fn slot(&self) -> &str {
        &self.as_str()[..SLOT_LENGTH]
    }

    /// All eight characters, unseparated: the exchange's password.
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).expect("the alphabet is ASCII")
    }
}

/// The form people read and type: `K7QF-2M9X`.
impl fmt::Display for PairingCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (slot, rest) = self.as_str().split_at(SLOT_LENGTH);
        write!(formatter, "{slot}-{rest}")
    }
}

/// Only the slot: the rest is a password and stays out of logs.
impl fmt::Debug for PairingCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "PairingCode({}-****)", self.slot())
    }
}

/// Why redeeming a code gave no link.
#[derive(Debug)]
pub enum PairingError {
    /// The Server, or the local one asked to find the Device, refused: the code is
    /// unknown, wrong, retired or spent, or the Device could not be reached.
    Refused(Refusal),
    /// The Device's Condr predates pairing codes: it closed the connection, or refused
    /// the exchange as a frame it does not know.
    Outdated,
    /// The Device answered with a payload the code's key does not open: it is not the
    /// Device showing the code.
    Unconfirmed,
    Io(io::Error),
}

impl fmt::Display for PairingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(refusal) => refusal.fmt(formatter),
            Self::Outdated => formatter
                .write_str("the device's Condr is too old for pairing codes; paste its link"),
            Self::Unconfirmed => formatter.write_str("the device could not confirm the code"),
            Self::Io(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for PairingError {}

impl From<io::Error> for PairingError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<FramingError> for PairingError {
    fn from(error: FramingError) -> Self {
        Self::Io(match error {
            FramingError::Io(error) => error,
            FramingError::UnexpectedEof => io::ErrorKind::UnexpectedEof.into(),
            other => io::Error::new(io::ErrorKind::InvalidData, other.to_string()),
        })
    }
}

/// The new Device's side, on a connection to the Device that holds the code: over TCP
/// after the zero-length record, over Peer-to-peer as its first frames. Returns the
/// Device id and Invite the code stands for.
pub fn redeem<S: Read + Write>(
    stream: &mut S,
    code: &PairingCode,
) -> Result<(PublicKey, Secret), PairingError> {
    let (spake, message) = Spake2::<Ed25519Group>::start_a(
        &Password::new(code.as_str()),
        &Identity::new(CLIENT),
        &Identity::new(SERVER),
    );
    write_message(
        stream,
        &ClientHandshake::Pairing(PairingStep::Spake(message)),
    )?;
    // The first answer tells an old Server from a new one: one that predates codes closes
    // a TCP connection on the zero-length record and refuses a Peer-to-peer frame it does
    // not know as malformed.
    let answer = match read_message::<_, Welcome>(stream) {
        Err(FramingError::UnexpectedEof) => return Err(PairingError::Outdated),
        answer => answer?,
    };
    let theirs = match step(answer)? {
        PairingStep::Spake(theirs) => theirs,
        _ => return Err(PairingError::Outdated),
    };
    let key = spake
        .finish(&theirs)
        .map_err(|_| PairingError::Unconfirmed)?;
    write_message(
        stream,
        &ClientHandshake::Pairing(PairingStep::Confirm(mac(&key, CONFIRM))),
    )?;
    let PairingStep::Sealed(sealed) = step(read_message::<_, Welcome>(stream)?)? else {
        return Err(PairingError::Unconfirmed);
    };
    open(&key, &sealed).ok_or(PairingError::Unconfirmed)
}

/// The step a Server's `Welcome` carries, or why it carries none.
fn step(welcome: Welcome) -> Result<PairingStep, PairingError> {
    match (welcome.refusal, welcome.pairing) {
        (Some(Refusal::Malformed(_)), _) => Err(PairingError::Outdated),
        (Some(refusal), _) => Err(PairingError::Refused(refusal)),
        (None, Some(step)) => Ok(step),
        (None, None) => Err(PairingError::Outdated),
    }
}

/// The Direct link a redeemed code stands for, as the pasted one reads.
pub fn direct_link(device: &PublicKey, invite: &Secret, host: &str, port: u16) -> String {
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    format!("tcp://{device}.{}@{host}:{port}", invite.encode())
}

/// The Peer-to-peer link a redeemed code stands for, as the pasted one reads.
pub fn p2p_link(device: &PublicKey, invite: &Secret) -> String {
    format!("p2p://{device}.{}", invite.encode())
}

/// The Server's side, from the Client's SPAKE2 message on: the key both sides derive,
/// whether the Client's confirmation proves it, and the payload sealed under it.
pub struct Responder {
    key: Vec<u8>,
}

impl Responder {
    /// Answers the Client's `message` with the Server's own, both computed from `code`.
    pub fn start(code: &PairingCode, message: &[u8]) -> io::Result<(Self, Vec<u8>)> {
        let (spake, ours) = Spake2::<Ed25519Group>::start_b(
            &Password::new(code.as_str()),
            &Identity::new(CLIENT),
            &Identity::new(SERVER),
        );
        let key = spake.finish(message).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid SPAKE2 message: {error:?}"),
            )
        })?;
        Ok((Self { key }, ours))
    }

    /// Whether the Client derived the same key, which it does only with the same code.
    pub fn confirmed(&self, confirmation: &[u8]) -> bool {
        keyed(&self.key, CONFIRM).verify_slice(confirmation).is_ok()
    }

    /// The Device id and Invite, for the confirmed Client alone to open.
    pub fn seal(&self, device: &PublicKey, invite: &Secret) -> Vec<u8> {
        let mut payload = [0; 64];
        payload[..32].copy_from_slice(device.as_bytes());
        payload[32..].copy_from_slice(invite.as_bytes());
        cipher(&self.key)
            .encrypt(&Default::default(), payload.as_slice())
            .expect("sealing a fixed-size payload cannot fail")
    }
}

fn keyed(key: &[u8], label: &[u8]) -> hmac::Hmac<sha2::Sha256> {
    let mut mac =
        <hmac::Hmac<sha2::Sha256> as hmac::Mac>::new_from_slice(key).expect("HMAC takes any key");
    mac.update(label);
    mac
}

fn mac(key: &[u8], label: &[u8]) -> Vec<u8> {
    keyed(key, label).finalize().into_bytes().to_vec()
}

/// The payload's cipher: its key is used once, so the nonce is zero.
fn cipher(key: &[u8]) -> chacha20poly1305::ChaCha20Poly1305 {
    chacha20poly1305::ChaCha20Poly1305::new_from_slice(&mac(key, SEAL)).expect("a 32-byte key")
}

fn open(key: &[u8], sealed: &[u8]) -> Option<(PublicKey, Secret)> {
    let payload = cipher(key).decrypt(&Default::default(), sealed).ok()?;
    let device: [u8; 32] = payload.get(..32)?.try_into().ok()?;
    let invite: [u8; 32] = payload.get(32..)?.try_into().ok()?;
    Some((PublicKey::from_bytes(device), Secret::from_bytes(invite)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_drawn_from_the_alphabet_and_read_back_from_typed_text() {
        for _ in 0..100 {
            let code = PairingCode::generate().unwrap();
            assert!(code.as_str().bytes().all(|byte| ALPHABET.contains(&byte)));
            assert_eq!(PairingCode::parse(&code.to_string()).unwrap(), code);
        }
        let code = PairingCode::parse(" k7qf 2m-9x ").unwrap();
        assert_eq!(code.to_string(), "K7QF-2M9X");
        assert_eq!(code.slot(), "K7QF");
        assert_eq!(format!("{code:?}"), "PairingCode(K7QF-****)");
        for typed in [
            "",
            "K7QF-2M9",
            "K7QF-2M9XY",
            "K7QF-2M90",
            "K7QF-2M9I",
            "K7QF_2M9X",
            "K7QF-2M9Ö",
        ] {
            assert!(PairingCode::parse(typed).is_err(), "{typed:?}");
        }
    }

    /// A Server that predates codes reads the zero-length record as a Noise record shorter
    /// than its tag and closes: the new Device says it is too old, not that it failed.
    #[test]
    fn an_old_server_closes_on_the_zero_length_record_and_the_device_says_so() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let authority = std::sync::Arc::new(crate::DeviceKey::generate().unwrap());
            let mut old = crate::NoiseStream::responder(socket, authority).unwrap();
            old.read(&mut [0; 16]).unwrap_err()
        });
        let code = PairingCode::generate().unwrap();
        let result = crate::TcpEndpoint::redeem(&address.ip().to_string(), address.port(), &code);
        assert!(matches!(result, Err(PairingError::Outdated)), "{result:?}");
        let error = server.join().unwrap();
        assert!(
            error
                .to_string()
                .contains("shorter than its authentication tag"),
            "{error}"
        );
    }

    #[test]
    fn the_same_code_opens_the_payload_and_another_is_refused_at_the_confirmation() {
        let code = PairingCode::parse("K7QF2M9X").unwrap();
        let device = PublicKey::from_bytes([3; 32]);
        let invite = Secret::from_bytes([9; 32]);
        for (typed, pairs) in [("K7QF2M9X", true), ("K7QF2M9Y", false)] {
            let (client, message) = Spake2::<Ed25519Group>::start_a(
                &Password::new(typed),
                &Identity::new(CLIENT),
                &Identity::new(SERVER),
            );
            let (server, answer) = Responder::start(&code, &message).unwrap();
            let key = client.finish(&answer).unwrap();
            assert_eq!(server.confirmed(&mac(&key, CONFIRM)), pairs, "{typed}");
            let opened = open(&key, &server.seal(&device, &invite));
            assert_eq!(opened.is_some(), pairs, "{typed}");
            if let Some((opened_device, opened_invite)) = opened {
                assert_eq!(opened_device, device);
                assert_eq!(opened_invite, invite);
            }
        }
    }
}
