//! The Server itself on the wire: its settings (ADR 0038) and administration (ADR 0011),
//! `AdminService`'s messages (ADR 0104).

use super::*;
use crate::protocol::calls::{self as domain, CallPayload, PeerRoute};
use crate::protocol::{
    ServerAdminCommand, ServerAdminResponse, ServerClientInfo, ServerLogRecord, ServerSetting,
    ServerSettings,
};
use crate::{ProxyMode, ProxySetting};

pub(super) fn encode_settings(settings: &ServerSettings) -> super::ServerSettings {
    super::ServerSettings {
        shell: settings.shell.clone(),
        default_shell: settings.default_shell.clone(),
        proxy: Some(encode_proxy(&settings.proxy)),
        shell_integration: settings.shell_integration,
        chat_idle_minutes: settings.chat_idle_minutes,
    }
}

pub(super) fn decode_settings(settings: super::ServerSettings) -> WireResult<ServerSettings> {
    Ok(ServerSettings {
        shell: settings.shell,
        default_shell: settings.default_shell,
        proxy: decode_proxy(settings.proxy)?,
        shell_integration: settings.shell_integration,
        chat_idle_minutes: settings.chat_idle_minutes,
    })
}

fn encode_proxy_mode(mode: ProxyMode) -> i32 {
    match mode {
        ProxyMode::System => super::ProxyMode::System,
        ProxyMode::None => super::ProxyMode::None,
        ProxyMode::Manual => super::ProxyMode::Manual,
    }
    .into()
}

fn proxy_mode(mode: super::ProxyMode) -> ProxyMode {
    match mode {
        super::ProxyMode::Unspecified => unreachable!("enum_value rejects 0"),
        super::ProxyMode::System => ProxyMode::System,
        super::ProxyMode::None => ProxyMode::None,
        super::ProxyMode::Manual => ProxyMode::Manual,
    }
}

fn encode_proxy(proxy: &ProxySetting) -> super::ProxySetting {
    super::ProxySetting {
        mode: encode_proxy_mode(proxy.mode),
        url: proxy.url.clone(),
    }
}

/// Absent from a Server older than ADR 0038: the default.
fn decode_proxy(proxy: Option<super::ProxySetting>) -> WireResult<ProxySetting> {
    let Some(proxy) = proxy else {
        return Ok(ProxySetting::default());
    };
    Ok(ProxySetting {
        mode: proxy_mode(enum_or(proxy.mode, "proxy mode", super::ProxyMode::System)?),
        url: proxy.url,
    })
}

pub(super) fn encode_server_setting(setting: &ServerSetting) -> set_server_settings::Setting {
    use set_server_settings::Setting;
    match setting {
        ServerSetting::Shell(shell) => Setting::Shell(shell.clone()),
        ServerSetting::ProxyMode(mode) => Setting::ProxyMode(encode_proxy_mode(*mode)),
        ServerSetting::ProxyUrl(url) => Setting::ProxyUrl(url.clone()),
        ServerSetting::ShellIntegration(on) => Setting::ShellIntegration(*on),
        ServerSetting::ChatIdleMinutes(minutes) => Setting::ChatIdleMinutes(*minutes),
    }
}

pub(super) fn decode_server_setting(
    setting: set_server_settings::Setting,
) -> WireResult<ServerSetting> {
    use set_server_settings::Setting;
    Ok(match setting {
        Setting::Shell(shell) => ServerSetting::Shell(shell),
        // Setting a mode this build does not know is not setting System.
        Setting::ProxyMode(mode) => {
            ServerSetting::ProxyMode(proxy_mode(enum_value(mode, "proxy mode")?))
        }
        Setting::ProxyUrl(url) => ServerSetting::ProxyUrl(url),
        Setting::ShellIntegration(on) => ServerSetting::ShellIntegration(on),
        Setting::ChatIdleMinutes(minutes) => ServerSetting::ChatIdleMinutes(minutes),
    })
}

impl From<&ServerAdminCommand> for super::ServerAdminCommand {
    fn from(command: &ServerAdminCommand) -> Self {
        use server_admin_command::Command;
        Self {
            command: Some(match command {
                ServerAdminCommand::Status => Command::Status(Empty {}),
                ServerAdminCommand::SaveListen { address } => Command::SaveListen(SaveListen {
                    address: address.clone(),
                }),
                ServerAdminCommand::SaveP2p { enabled } => Command::SaveP2p(*enabled),
                ServerAdminCommand::Restart => Command::Restart(Empty {}),
                ServerAdminCommand::Clients => Command::Clients(Empty {}),
                ServerAdminCommand::Invite => Command::Invite(Empty {}),
                ServerAdminCommand::Revoke { key } => Command::Revoke(key.clone()),
            }),
        }
    }
}

impl TryFrom<super::ServerAdminCommand> for ServerAdminCommand {
    type Error = WireError;

    fn try_from(command: super::ServerAdminCommand) -> WireResult<Self> {
        use server_admin_command::Command;
        Ok(match member(command.command)? {
            Command::Status(_) => Self::Status,
            Command::SaveListen(save) => Self::SaveListen {
                address: save.address,
            },
            Command::SaveP2p(enabled) => Self::SaveP2p { enabled },
            Command::Restart(_) => Self::Restart,
            Command::Clients(_) => Self::Clients,
            Command::Invite(_) => Self::Invite,
            Command::Revoke(key) => Self::Revoke { key },
        })
    }
}

impl From<&ServerAdminResponse> for super::ServerAdminResponse {
    fn from(response: &ServerAdminResponse) -> Self {
        use server_admin_response::Response;
        Self {
            response: Some(match response {
                ServerAdminResponse::Status(status) => Response::Status(status.into()),
                ServerAdminResponse::ListenSaved(saved) => Response::ListenSaved(SaveListen {
                    address: saved.address.clone(),
                }),
                ServerAdminResponse::P2pSaved(saved) => Response::P2pSaved(saved.enabled),
                ServerAdminResponse::Clients(clients) => Response::Clients(clients.into()),
                ServerAdminResponse::Invite(invite) => Response::Invite(invite.into()),
                ServerAdminResponse::Revoked(revoked) => Response::Revoked(revoked.disconnected),
            }),
        }
    }
}

impl TryFrom<super::ServerAdminResponse> for ServerAdminResponse {
    type Error = WireError;

    fn try_from(response: super::ServerAdminResponse) -> WireResult<Self> {
        use server_admin_response::Response;
        Ok(match member(response.response)? {
            Response::Status(status) => Self::Status(status.try_into()?),
            Response::ListenSaved(saved) => Self::ListenSaved(domain::SaveListen {
                address: saved.address,
            }),
            Response::P2pSaved(enabled) => Self::P2pSaved(domain::SaveP2p { enabled }),
            Response::Clients(clients) => Self::Clients(clients.into()),
            Response::Invite(invite) => Self::Invite(invite.into()),
            Response::Revoked(disconnected) => {
                Self::Revoked(domain::DeviceRevoked { disconnected })
            }
        })
    }
}

impl From<&domain::ServerStatus> for ServerStatus {
    fn from(status: &domain::ServerStatus) -> Self {
        Self {
            listen: status.listen.clone(),
            p2p: status.p2p,
            running_listen: status.running_listen.clone(),
            running_p2p: status.running_p2p,
            proxy: Some(encode_proxy(&status.proxy)),
            running_proxy: Some(encode_proxy(&status.running_proxy)),
            connected: status.connected.clone(),
            version: status.version.clone(),
            uptime_secs: status.uptime_secs,
            workspaces: status.workspaces,
            tabs: status.tabs,
            panes: status.panes,
            agents: status.agents,
            clients: status.clients,
            streams: status.streams,
            recent_errors: status
                .recent_errors
                .iter()
                .map(|record| super::ServerLogRecord {
                    at: record.at,
                    level: record.level.clone(),
                    message: record.message.clone(),
                })
                .collect(),
        }
    }
}

impl TryFrom<ServerStatus> for domain::ServerStatus {
    type Error = WireError;

    fn try_from(status: ServerStatus) -> WireResult<Self> {
        Ok(Self {
            listen: status.listen,
            p2p: status.p2p,
            running_listen: status.running_listen,
            running_p2p: status.running_p2p,
            proxy: decode_proxy(status.proxy)?,
            running_proxy: decode_proxy(status.running_proxy)?,
            connected: status.connected,
            version: status.version,
            uptime_secs: status.uptime_secs,
            workspaces: status.workspaces,
            tabs: status.tabs,
            panes: status.panes,
            agents: status.agents,
            clients: status.clients,
            streams: status.streams,
            recent_errors: status
                .recent_errors
                .into_iter()
                .map(|record| ServerLogRecord {
                    at: record.at,
                    level: record.level,
                    message: record.message,
                })
                .collect(),
        })
    }
}

impl From<&domain::ServerClients> for ServerClients {
    fn from(clients: &domain::ServerClients) -> Self {
        Self {
            clients: clients
                .clients
                .iter()
                .map(|client| super::ServerClientInfo {
                    name: client.name.clone(),
                    fingerprint: client.fingerprint.clone(),
                    last_seen: client.last_seen,
                })
                .collect(),
            connected: clients.connected.clone(),
        }
    }
}

impl From<ServerClients> for domain::ServerClients {
    fn from(clients: ServerClients) -> Self {
        Self {
            clients: clients
                .clients
                .into_iter()
                .map(|client| ServerClientInfo {
                    name: client.name,
                    fingerprint: client.fingerprint,
                    last_seen: client.last_seen,
                })
                .collect(),
            connected: clients.connected,
        }
    }
}

impl From<&domain::ServerInvite> for ServerInvite {
    fn from(invite: &domain::ServerInvite) -> Self {
        Self {
            tcp: invite.tcp.clone(),
            p2p: invite.p2p.clone(),
            expires_in_secs: invite.expires_in_secs,
            hosts: invite.hosts.clone(),
            code: invite.code.clone().unwrap_or_default(),
            code_registered: invite.code_registered,
        }
    }
}

impl From<ServerInvite> for domain::ServerInvite {
    fn from(invite: ServerInvite) -> Self {
        Self {
            tcp: invite.tcp,
            p2p: invite.p2p,
            expires_in_secs: invite.expires_in_secs,
            hosts: invite.hosts,
            code: Some(invite.code).filter(|code| !code.is_empty()),
            code_registered: invite.code_registered,
        }
    }
}

// `AdminService`'s messages (ADR 0104). `SetServerSettings.server_id` belongs to its flat
// member, compat(0.3.3): a Call carries its own.

impl CallPayload for domain::SaveListen {
    type Wire = SaveListen;

    fn to_wire(&self) -> Result<SaveListen, String> {
        Ok(SaveListen {
            address: self.address.clone(),
        })
    }

    fn from_wire(wire: SaveListen) -> WireResult<Self> {
        Ok(Self {
            address: wire.address,
        })
    }
}

impl CallPayload for domain::SaveP2p {
    type Wire = SaveP2p;

    fn to_wire(&self) -> Result<SaveP2p, String> {
        Ok(SaveP2p {
            enabled: self.enabled,
        })
    }

    fn from_wire(wire: SaveP2p) -> WireResult<Self> {
        Ok(Self {
            enabled: wire.enabled,
        })
    }
}

impl CallPayload for domain::RevokeDevice {
    type Wire = RevokeDevice;

    fn to_wire(&self) -> Result<RevokeDevice, String> {
        Ok(RevokeDevice {
            key: self.key.clone(),
        })
    }

    fn from_wire(wire: RevokeDevice) -> WireResult<Self> {
        Ok(Self { key: wire.key })
    }
}

impl CallPayload for domain::DeviceRevoked {
    type Wire = DeviceRevoked;

    fn to_wire(&self) -> Result<DeviceRevoked, String> {
        Ok(DeviceRevoked {
            disconnected: self.disconnected,
        })
    }

    fn from_wire(wire: DeviceRevoked) -> WireResult<Self> {
        Ok(Self {
            disconnected: wire.disconnected,
        })
    }
}

impl CallPayload for domain::PeerPathRequest {
    type Wire = PeerPathRequest;

    fn to_wire(&self) -> Result<PeerPathRequest, String> {
        Ok(PeerPathRequest {
            device: self.device.to_vec(),
        })
    }

    fn from_wire(wire: PeerPathRequest) -> WireResult<Self> {
        Ok(Self {
            device: handshake::key(wire.device, "device")?,
        })
    }
}

impl CallPayload for domain::PeerPath {
    type Wire = PeerPath;

    fn to_wire(&self) -> Result<PeerPath, String> {
        use peer_path::Route;
        Ok(PeerPath {
            route: self.as_ref().map(|route| match route {
                PeerRoute::Direct(address) => Route::Direct(address.clone()),
                PeerRoute::Relay(host) => Route::Relay(host.clone()),
            }),
        })
    }

    fn from_wire(wire: PeerPath) -> WireResult<Self> {
        use peer_path::Route;
        Ok(wire.route.map(|route| match route {
            Route::Direct(address) => PeerRoute::Direct(address),
            Route::Relay(host) => PeerRoute::Relay(host),
        }))
    }
}

impl From<domain::UsedOf> for UsedOf {
    fn from(domain::UsedOf { used, total }: domain::UsedOf) -> Self {
        Self { used, total }
    }
}

impl From<UsedOf> for domain::UsedOf {
    fn from(UsedOf { used, total }: UsedOf) -> Self {
        Self { used, total }
    }
}

impl CallPayload for domain::MachineStatus {
    type Wire = MachineStatus;

    fn to_wire(&self) -> Result<MachineStatus, String> {
        Ok(MachineStatus {
            os: self.os.clone(),
            arch: self.arch.clone(),
            cpu_percent: self.cpu_percent,
            memory: Some(self.memory.into()),
            gpus: self
                .gpus
                .iter()
                .map(|gpu| GpuStatus {
                    name: gpu.name.clone(),
                    percent: gpu.percent,
                    memory: gpu.memory.map(Into::into),
                })
                .collect(),
            disks: self
                .disks
                .iter()
                .map(|disk| DiskStatus {
                    mount: disk.mount.clone(),
                    space: Some(disk.space.into()),
                })
                .collect(),
        })
    }

    fn from_wire(wire: MachineStatus) -> WireResult<Self> {
        Ok(Self {
            os: wire.os,
            arch: wire.arch,
            cpu_percent: wire.cpu_percent,
            memory: wire.memory.unwrap_or_default().into(),
            gpus: wire
                .gpus
                .into_iter()
                .map(|gpu| domain::GpuStatus {
                    name: gpu.name,
                    percent: gpu.percent,
                    memory: gpu.memory.map(Into::into),
                })
                .collect(),
            disks: wire
                .disks
                .into_iter()
                .map(|disk| domain::DiskStatus {
                    mount: disk.mount,
                    space: disk.space.unwrap_or_default().into(),
                })
                .collect(),
        })
    }
}

impl CallPayload for domain::SetServerSettings {
    type Wire = SetServerSettings;

    fn to_wire(&self) -> Result<SetServerSettings, String> {
        Ok(SetServerSettings {
            setting: Some(encode_server_setting(&self.setting)),
            ..Default::default()
        })
    }

    fn from_wire(wire: SetServerSettings) -> WireResult<Self> {
        Ok(Self {
            setting: decode_server_setting(member(wire.setting)?)?,
        })
    }
}

impl CallPayload for domain::ServerStatus {
    type Wire = ServerStatus;

    fn to_wire(&self) -> Result<ServerStatus, String> {
        Ok(self.into())
    }

    fn from_wire(wire: ServerStatus) -> WireResult<Self> {
        wire.try_into()
    }
}

impl CallPayload for domain::ServerClients {
    type Wire = ServerClients;

    fn to_wire(&self) -> Result<ServerClients, String> {
        Ok(self.into())
    }

    fn from_wire(wire: ServerClients) -> WireResult<Self> {
        Ok(wire.into())
    }
}

impl CallPayload for domain::ServerInvite {
    type Wire = ServerInvite;

    fn to_wire(&self) -> Result<ServerInvite, String> {
        Ok(self.into())
    }

    fn from_wire(wire: ServerInvite) -> WireResult<Self> {
        Ok(wire.into())
    }
}
