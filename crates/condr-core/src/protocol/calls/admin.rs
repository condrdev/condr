//! `AdminService`'s requests and responses (ADR 0038, ADR 0098): the Server's settings, who
//! may reach it and how, and its paired Devices.

use crate::ProxySetting;
use crate::protocol::{ServerClientInfo, ServerLogRecord, ServerSetting};

/// `[server] listen`, asked and as saved; `None` turns Direct off.
#[derive(Clone, Debug, PartialEq)]
pub struct SaveListen {
    pub address: Option<String>,
}

/// `[server.p2p] enabled` (ADR 0026), asked and as saved.
#[derive(Clone, Debug, PartialEq)]
pub struct SaveP2p {
    pub enabled: bool,
}

/// Forgets the paired Device whose fingerprint `key` is, or begins with.
#[derive(Clone, Debug, PartialEq)]
pub struct RevokeDevice {
    pub key: String,
}

/// The live connections of the revoked Device the Server closed.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceRevoked {
    pub disconnected: u32,
}

/// Asks which way the Server's connection to the Peer-to-peer Device with this key goes
/// (ADR 0113).
#[derive(Clone, Debug, PartialEq)]
pub struct PeerPathRequest {
    pub device: [u8; 32],
}

/// The way a Peer-to-peer connection goes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PeerRoute {
    /// Straight to the other Device, at this address.
    Direct(String),
    /// Through the Relay with this host name.
    Relay(String),
}

/// What the Server's machine is and how busy it is (ADR 0113).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MachineStatus {
    /// The system and its version, `macOS 27.2`; empty when unknown, as is `arch`.
    pub os: String,
    pub arch: String,
    pub cpu_percent: u32,
    pub memory: UsedOf,
    /// Empty when the machine has none the Server can read.
    pub gpus: Vec<GpuStatus>,
    /// The disks that hold a Workspace, the one with the least room first.
    pub disks: Vec<DiskStatus>,
}

/// How many bytes of a memory or a disk are taken.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct UsedOf {
    pub used: u64,
    pub total: u64,
}

impl UsedOf {
    pub fn free(self) -> u64 {
        self.total.saturating_sub(self.used)
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GpuStatus {
    /// Empty when the system does not name it.
    pub name: String,
    pub percent: u32,
    /// `None` when it shares the machine's memory, or does not say.
    pub memory: Option<UsedOf>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DiskStatus {
    /// Where it is mounted: `/`, `/Volumes/Ext`, `C:\`.
    pub mount: String,
    pub space: UsedOf,
}

/// One setting to store (ADR 0038).
#[derive(Clone, Debug, PartialEq)]
pub struct SetServerSettings {
    pub setting: ServerSetting,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ServerStatus {
    pub listen: Option<String>,
    /// `[server.p2p] enabled` as saved, like `listen`; a bind that failed is one of
    /// `recent_errors`.
    pub p2p: bool,
    pub connected: Vec<String>,
    /// The Server's [`crate::build_identity`].
    pub version: String,
    pub uptime_secs: u64,
    pub workspaces: u32,
    pub tabs: u32,
    pub panes: u32,
    pub agents: u32,
    /// Subscribed clients (GUIs and CLIs holding a live subscription).
    pub clients: u32,
    /// Streams open now (ADR 0061); Stream connections are not clients.
    pub streams: u32,
    /// Newest last; `warn` and `error` records the Server kept in memory.
    pub recent_errors: Vec<ServerLogRecord>,
    /// What this Server process bound at startup; differs from `listen` and `p2p` until a
    /// restart applies the saved values.
    pub running_listen: Option<String>,
    pub running_p2p: bool,
    /// Saved and running `[network.proxy]`, like `listen`.
    pub proxy: ProxySetting,
    pub running_proxy: ProxySetting,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ServerClients {
    pub clients: Vec<ServerClientInfo>,
    pub connected: Vec<String>,
}

/// One invite, printed for every enabled transport (ADR 0026).
#[derive(Clone, Debug, PartialEq)]
pub struct ServerInvite {
    /// `tcp://<id>.<invite>@<host>:<port>` when a TCP listener is configured.
    pub tcp: Option<String>,
    /// `p2p://<id>.<invite>` when Peer-to-peer is enabled.
    pub p2p: Option<String>,
    pub expires_in_secs: u64,
    /// What a new device might dial for the TCP link's `<host>`, most likely first (ADR
    /// 0040): this machine's addresses, since a Server listening on `0.0.0.0` cannot know
    /// which one another device reaches. Empty without a TCP link.
    pub hosts: Vec<String>,
    /// The Invite's pairing code (ADR 0098), `K7QF-2M9X`; `None` from a Server that
    /// predates it, or once five wrong tries retired it.
    pub code: Option<String>,
    /// Whether Condr Cloud holds the code's slot, so a code without an address is found.
    pub code_registered: bool,
}
