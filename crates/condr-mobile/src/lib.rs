//! The Companion's one library (ADR 0039): every paired Device's connection, Session model
//! and Agents, behind a uniffi interface Swift and Kotlin share. The app implements
//! [`Listener`]; on `changed` it hops to its main thread, calls
//! [`Companion::take_changes`] and reads what it shows from the getters.

uniffi::setup_scaffolding!();

mod companion;
mod images;
mod input;
mod views;

pub use companion::chats::*;
pub use companion::groups::*;
pub use companion::{
    AgentChoice, Companion, Folder, FolderListing, NewWorkspace, WorktreeOptions, WorktreeRemoval,
};
pub use views::{
    AgentStatus, AgentView, Change, DeviceStatus, DeviceView, Event, Key, NeedsYouItem, PaneView,
    SavedDevice, ScreenCell, ScreenCursor, ScreenImage, ScreenImageLayer, TerminalScreen,
    WorkspaceView,
};

use condr_client::DeviceKey;
use std::fmt;

/// What the app implements to hear that something changed. It is called from one
/// background thread, once per [`Companion::take_changes`], and never while the library
/// holds its state; the app hops to its main thread before reading.
#[uniffi::export(foreign)]
pub trait Listener: Send + Sync {
    fn changed(&self);
}

#[derive(Debug, uniffi::Error)]
#[uniffi(flat_error)]
pub enum MobileError {
    /// An address, link, key or pairing code that does not parse.
    Invalid(String),
    Connection(String),
    /// A pairing code's refusals (ADR 0098), each for the app to word: no Device holds
    /// its slot, it is wrong, wrong too many times, or its Invite expired or was used.
    CodeUnknown(String),
    CodeWrong(String),
    CodeRetired(String),
    CodeGone(String),
    /// The Device's Condr predates pairing codes; its link still pairs.
    CodeOutdated(String),
    /// The Server did not do what was asked, and says why.
    Refused(String),
    /// A worktree's teardown failed, so its removal may go on without it (ADR 0085).
    TeardownFailed(String),
    /// The connection ended before the answer: the Server may have done it.
    Interrupted(String),
    /// The Device's Condr has no Chats (ADR 0115).
    ChatsUnsupported(String),
    /// Its message is what else runs in the Pane, as the Server lists it, which a handover would
    /// end.
    OtherProcesses(String),
    /// A past conversation's folder is gone: it can go on in another.
    FolderMissing(String),
    /// Someone else answered the Request, or it no longer waits.
    RequestClosed(String),
    /// The message has left the queue.
    MessageGone(String),
}

impl From<condr_core::protocol::Failure> for MobileError {
    fn from(failure: condr_core::protocol::Failure) -> Self {
        use condr_core::protocol::kind;
        let message = failure.message;
        match failure.kind.as_str() {
            kind::TEARDOWN_FAILED => Self::TeardownFailed(message),
            kind::OTHER_PROCESSES => {
                let mut details = failure.details;
                Self::OtherProcesses(details.remove("processes").unwrap_or(message))
            }
            kind::FOLDER_MISSING => Self::FolderMissing(message),
            kind::REQUEST_CLOSED | kind::REQUEST_NOT_FOUND => Self::RequestClosed(message),
            kind::MESSAGE_NOT_FOUND => Self::MessageGone(message),
            _ => Self::Refused(message),
        }
    }
}

impl From<condr_client::StreamFailure> for MobileError {
    fn from(failure: condr_client::StreamFailure) -> Self {
        let reason = failure.to_string();
        if failure.disconnected {
            Self::Connection(reason)
        } else {
            Self::Refused(reason)
        }
    }
}

impl From<condr_client::PairingError> for MobileError {
    fn from(error: condr_client::PairingError) -> Self {
        use condr_client::PairingError;
        use condr_core::protocol::Refusal;
        let message = error.to_string();
        match error {
            PairingError::Refused(Refusal::CodeUnknown) => Self::CodeUnknown(message),
            PairingError::Refused(Refusal::CodeWrong) => Self::CodeWrong(message),
            PairingError::Refused(Refusal::CodeRetired) => Self::CodeRetired(message),
            PairingError::Refused(Refusal::CodeGone) => Self::CodeGone(message),
            PairingError::Outdated => Self::CodeOutdated(message),
            PairingError::Refused(_) | PairingError::Unconfirmed | PairingError::Io(_) => {
                Self::Connection(message)
            }
        }
    }
}

impl MobileError {
    fn invalid(error: std::io::Error) -> Self {
        Self::Invalid(error.to_string())
    }
}

impl fmt::Display for MobileError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(reason)
            | Self::Connection(reason)
            | Self::CodeUnknown(reason)
            | Self::CodeWrong(reason)
            | Self::CodeRetired(reason)
            | Self::CodeGone(reason)
            | Self::CodeOutdated(reason)
            | Self::Refused(reason)
            | Self::TeardownFailed(reason)
            | Self::Interrupted(reason)
            | Self::ChatsUnsupported(reason)
            | Self::OtherProcesses(reason)
            | Self::FolderMissing(reason)
            | Self::RequestClosed(reason)
            | Self::MessageGone(reason) => formatter.write_str(reason),
        }
    }
}

impl std::error::Error for MobileError {}

/// A fresh Device key's seed, which the app keeps in the Keychain or behind the Keystore
/// and hands back to [`Companion::new`] at every start (ADR 0040).
#[uniffi::export]
pub fn generate_seed() -> Result<Vec<u8>, MobileError> {
    DeviceKey::generate()
        .map(|key| key.seed().to_vec())
        .map_err(|error| MobileError::Connection(error.to_string()))
}

/// The fingerprint of the key `seed` holds, as a Device's Pair device page shows it.
#[uniffi::export]
pub fn fingerprint(seed: Vec<u8>) -> Result<String, MobileError> {
    device_key(&seed).map(|key| key.public().to_string())
}

/// A pairing code's slot (ADR 0098), which the app looks up with Condr Cloud's
/// `GET /api/pairing/<slot>`, unsigned, before [`Companion::redeem_code`]; refuses text
/// that is not a code.
#[uniffi::export]
pub fn pairing_slot(code: String) -> Result<String, MobileError> {
    condr_client::PairingCode::parse(&code)
        .map(|code| code.slot().to_owned())
        .map_err(MobileError::invalid)
}

/// Condr Cloud's base URL, which every [`Companion::cloud_token`] names (ADR 0047). The
/// phone always takes the default; only a desktop reads `CONDR_CLOUD_URL`.
#[uniffi::export]
pub fn cloud_url() -> String {
    condr_client::cloud::DEFAULT_URL.to_owned()
}

/// A branch name as it is typed, without what git refuses in one.
#[uniffi::export]
pub fn clean_branch_name(text: String) -> String {
    condr_core::clean_branch_name(&text)
}

/// The directory `git clone` would make for `url`, which a clone's name starts as (ADR 0059).
#[uniffi::export]
pub fn clone_directory_name(url: String) -> Option<String> {
    condr_core::clone_directory_name(&url)
}

fn device_key(seed: &[u8]) -> Result<DeviceKey, MobileError> {
    let seed: [u8; 32] = seed
        .try_into()
        .map_err(|_| MobileError::Invalid("a Device key seed is 32 bytes".into()))?;
    Ok(DeviceKey::from_seed(seed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use condr_client::PublicKey;

    /// The seed the app hands in as bytes is the key a desktop derives from it: the
    /// same fingerprint, and plain Ed25519, which iroh's identity also is (ADR 0040).
    #[test]
    fn a_seed_handed_in_as_bytes_is_the_key_a_desktop_derives() {
        let desktop = DeviceKey::generate().unwrap();
        assert_eq!(
            fingerprint(desktop.seed().to_vec()).unwrap(),
            desktop.public().to_string()
        );

        // RFC 8032, section 7.1, test 1.
        let byte = |pair: &[u8]| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16);
        let bytes = |text: &str| -> [u8; 32] {
            let bytes: Vec<u8> = text
                .as_bytes()
                .chunks(2)
                .map(|p| byte(p).unwrap())
                .collect();
            bytes.try_into().unwrap()
        };
        let seed = bytes("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60");
        let public = bytes("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
        assert_eq!(
            fingerprint(seed.to_vec()).unwrap(),
            PublicKey::from_bytes(public).to_string()
        );

        assert!(matches!(
            fingerprint(vec![0; 31]),
            Err(MobileError::Invalid(_))
        ));
    }
}
