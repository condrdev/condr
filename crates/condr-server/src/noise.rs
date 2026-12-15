//! This machine's identity on disk (ADR 0011, ADR 0025, ADR 0033): the Devices it has
//! paired and the pending invite, beside the `device-key` `condr-host` keeps. The key
//! types and the Noise transport are `condr-client`'s; this crate keeps the files and
//! answers for them as an [`Authority`].

mod identity;

use condr_client::{Authority, DeviceKey, PairingCode, PublicKey, Secret};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(crate) use identity::LazyIdentity;
pub use identity::{
    AuthorizedClient, CODE_TRIES, CodeStatus, CodeTry, INVITE_TTL, Invite, ServerIdentity,
    identity_directory, invite_hosts, read_authorized, revoke,
};

fn rejected(reason: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, reason.into())
}
