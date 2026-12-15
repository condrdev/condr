//! The Server itself on the wire: its settings (ADR 0038) and administration (ADR 0011).

use super::*;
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
    }
}

pub(super) fn decode_settings(settings: super::ServerSettings) -> WireResult<ServerSettings> {
    Ok(ServerSettings {
        shell: settings.shell,
        default_shell: settings.default_shell,
        proxy: decode_proxy(settings.proxy)?,
        shell_integration: settings.shell_integration,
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
                ServerAdminResponse::Status {
                    listen,
                    p2p,
                    connected,
                    version,
                    uptime_secs,
                    workspaces,
                    tabs,
                    panes,
                    agents,
                    clients,
                    streams,
                    recent_errors,
                    running_listen,
                    running_p2p,
                    proxy,
                    running_proxy,
                } => Response::Status(ServerStatus {
                    listen: listen.clone(),
                    p2p: *p2p,
                    running_listen: running_listen.clone(),
                    running_p2p: *running_p2p,
                    proxy: Some(encode_proxy(proxy)),
                    running_proxy: Some(encode_proxy(running_proxy)),
                    connected: connected.clone(),
                    version: version.clone(),
                    uptime_secs: *uptime_secs,
                    workspaces: *workspaces,
                    tabs: *tabs,
                    panes: *panes,
                    agents: *agents,
                    clients: *clients,
                    streams: *streams,
                    recent_errors: recent_errors
                        .iter()
                        .map(|record| super::ServerLogRecord {
                            at: record.at,
                            level: record.level.clone(),
                            message: record.message.clone(),
                        })
                        .collect(),
                }),
                ServerAdminResponse::ListenSaved { listen } => Response::ListenSaved(SaveListen {
                    address: listen.clone(),
                }),
                ServerAdminResponse::P2pSaved { enabled } => Response::P2pSaved(*enabled),
                ServerAdminResponse::Clients { clients, connected } => {
                    Response::Clients(ServerClients {
                        clients: clients
                            .iter()
                            .map(|client| super::ServerClientInfo {
                                name: client.name.clone(),
                                fingerprint: client.fingerprint.clone(),
                                last_seen: client.last_seen,
                            })
                            .collect(),
                        connected: connected.clone(),
                    })
                }
                ServerAdminResponse::Invite {
                    tcp,
                    p2p,
                    expires_in_secs,
                    hosts,
                    code,
                    code_registered,
                } => Response::Invite(ServerInvite {
                    tcp: tcp.clone(),
                    p2p: p2p.clone(),
                    expires_in_secs: *expires_in_secs,
                    hosts: hosts.clone(),
                    code: code.clone().unwrap_or_default(),
                    code_registered: *code_registered,
                }),
                ServerAdminResponse::Revoked { disconnected } => Response::Revoked(*disconnected),
            }),
        }
    }
}

impl TryFrom<super::ServerAdminResponse> for ServerAdminResponse {
    type Error = WireError;

    fn try_from(response: super::ServerAdminResponse) -> WireResult<Self> {
        use server_admin_response::Response;
        Ok(match member(response.response)? {
            Response::Status(status) => Self::Status {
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
            },
            Response::ListenSaved(saved) => Self::ListenSaved {
                listen: saved.address,
            },
            Response::P2pSaved(enabled) => Self::P2pSaved { enabled },
            Response::Clients(clients) => Self::Clients {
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
            },
            Response::Invite(invite) => Self::Invite {
                tcp: invite.tcp,
                p2p: invite.p2p,
                expires_in_secs: invite.expires_in_secs,
                hosts: invite.hosts,
                code: Some(invite.code).filter(|code| !code.is_empty()),
                code_registered: invite.code_registered,
            },
            Response::Revoked(disconnected) => Self::Revoked { disconnected },
        })
    }
}
