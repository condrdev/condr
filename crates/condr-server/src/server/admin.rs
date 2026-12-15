//! The Server's own administration over a connection (ADR 0038, ADR 0098): its settings,
//! who may reach it and how, and its paired Devices. Stopping and restarting it end the
//! connection's own life, so the connection keeps those.

use super::*;

/// `ServerAdmin`, but `Restart`. Says whether the connection must close.
pub(super) fn request(
    requester: &Requester,
    server_id: ServerId,
    command: ServerAdminCommand,
) -> bool {
    let state = &requester.state;
    if matches!(command, ServerAdminCommand::Invite)
        && state.lock().or_abort().server_id == server_id
    {
        // Registering the code with Condr Cloud may take seconds (ADR 0098), which neither
        // this loop nor stopping waits for.
        let state = Arc::clone(state);
        return requester.off_loop(
            Shutdown::Abandons,
            move || admin_answer(server_admin(&state, command)),
            |message| ServerMessage::Error { message },
        );
    }
    // A paired Device could otherwise cut its own connection (ADR 0038).
    let reachability = matches!(
        command,
        ServerAdminCommand::SaveListen { .. }
            | ServerAdminCommand::SaveP2p { .. }
            | ServerAdminCommand::Restart
    );
    let response = if reachability && !requester.may_administer {
        ServerMessage::Error {
            message: "only a local or SSH connection may change how other devices reach this one"
                .into(),
        }
    } else if let ServerAdminCommand::Revoke { key } = &command
        && requester
            .peer_key
            .is_some_and(|own| own.matches_prefix(key))
    {
        ServerMessage::Error {
            message: "a device cannot revoke itself".into(),
        }
    } else if state.lock().or_abort().server_id != server_id {
        ServerMessage::Error {
            message: "unknown Server".into(),
        }
    } else {
        admin_answer(server_admin(state, command))
    };
    requester.answer(response)
}

/// A `ServerAdmin` request's answer, or why it failed.
fn admin_answer(result: io::Result<condr_core::protocol::ServerAdminResponse>) -> ServerMessage {
    match result {
        Ok(response) => ServerMessage::ServerAdmin(response),
        Err(error) => ServerMessage::Error {
            message: error.to_string(),
        },
    }
}

fn server_admin(
    state: &Arc<Mutex<RuntimeState>>,
    command: condr_core::protocol::ServerAdminCommand,
) -> io::Result<condr_core::protocol::ServerAdminResponse> {
    use condr_core::protocol::{ServerAdminCommand, ServerAdminResponse, ServerClientInfo};
    let config_path = state
        .lock()
        .or_abort()
        .config_path
        .clone()
        .or_else(|| condr_core::config_directory().map(|root| root.join("config.toml")));
    // The identity this Server's handshakes use, loaded off the state lock.
    let identity = || {
        let identity = Arc::clone(&state.lock().or_abort().identity);
        identity.get()
    };
    let connected = || {
        let state = state.lock().or_abort();
        let mut keys = state
            .tcp_peers
            .values()
            .map(|(key, _)| key.to_string())
            .collect::<Vec<_>>();
        keys.sort();
        keys.dedup();
        keys
    };
    match command {
        ServerAdminCommand::Status => {
            let connected = connected();
            let state = state.lock().or_abort();
            let workspaces = state.session.workspaces();
            let tabs = workspaces.iter().flat_map(|workspace| workspace.tabs());
            Ok(ServerAdminResponse::Status {
                listen: ServerConfig::default()
                    .listen
                    .map(|address| address.to_string()),
                p2p: ServerConfig::default().p2p,
                connected,
                version: condr_core::build_identity().to_owned(),
                uptime_secs: state.started_at.elapsed().as_secs(),
                workspaces: workspaces.len() as u32,
                tabs: tabs.clone().count() as u32,
                panes: tabs.map(|tab| tab.panes().len() as u32).sum(),
                agents: state.agents.len() as u32,
                clients: state.subscribers.len() as u32,
                streams: super::streams::open_streams(),
                recent_errors: crate::logging::recent_errors(),
                running_listen: state.running_listen.clone(),
                running_p2p: state.p2p.as_ref().is_some_and(|p2p| p2p.enabled()),
                proxy: state.settings.proxy.clone(),
                running_proxy: state
                    .p2p
                    .as_ref()
                    .map(|p2p| p2p.proxy().clone())
                    .unwrap_or_default(),
            })
        }
        ServerAdminCommand::SaveListen { address } => {
            let listen = address
                .as_deref()
                .map(str::parse)
                .transpose()
                .map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidInput, "invalid listen address")
                })?;
            let path = config_path.ok_or_else(|| io::Error::other("no Server config path"))?;
            crate::server::save_listen(&path, listen)?;
            Ok(ServerAdminResponse::ListenSaved {
                listen: listen.map(|address| address.to_string()),
            })
        }
        ServerAdminCommand::SaveP2p { enabled } => {
            let path = config_path.ok_or_else(|| io::Error::other("no Server config path"))?;
            crate::server::save_p2p(&path, enabled)?;
            Ok(ServerAdminResponse::P2pSaved { enabled })
        }
        ServerAdminCommand::Restart => {
            Err(io::Error::other("restart is handled by the Server runtime"))
        }
        ServerAdminCommand::Clients => {
            let clients = identity()?
                .paired()?
                .into_iter()
                .map(|client| ServerClientInfo {
                    name: client.name,
                    fingerprint: client.key.to_string(),
                    last_seen: client.last_seen,
                })
                .collect();
            Ok(ServerAdminResponse::Clients {
                clients,
                connected: connected(),
            })
        }
        ServerAdminCommand::Invite => {
            let identity = identity()?;
            let config = ServerConfig::default();
            if config.listen.is_none() && !config.p2p {
                return Err(io::Error::other(
                    "neither Direct nor Peer-to-peer is enabled",
                ));
            }
            let invite = identity.create_invite()?;
            let (id, secret) = (identity.public_key(), invite.secret.encode());
            // Only an endpoint that accepts Peer-to-peer can be found by its code alone.
            let slots = {
                let state = state.lock().or_abort();
                state
                    .p2p
                    .as_ref()
                    .is_some_and(|node| node.enabled())
                    .then(|| state.slots.clone())
                    .flatten()
            };
            let (code, code_registered) = match slots {
                Some(slots) => super::pairing::register_code(&identity, &slots, &invite),
                None => (invite.code.clone(), false),
            };
            Ok(ServerAdminResponse::Invite {
                code: code.map(|code| code.to_string()),
                code_registered,
                tcp: config
                    .listen
                    .map(|address| format!("tcp://{id}.{secret}@<host>:{}", address.port())),
                p2p: config.p2p.then(|| format!("p2p://{id}.{secret}")),
                expires_in_secs: crate::noise::INVITE_TTL.as_secs(),
                hosts: config
                    .listen
                    .map(crate::noise::invite_hosts)
                    .unwrap_or_default(),
            })
        }
        ServerAdminCommand::Revoke { key } => {
            let Some(key) = identity()?.revoke(&key)? else {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "no paired device matches that fingerprint",
                ));
            };
            let state = state.lock().or_abort();
            let mut disconnected = 0;
            for (peer_key, peer) in state.tcp_peers.values() {
                if *peer_key == key {
                    let _ = peer.shutdown();
                    disconnected += 1;
                }
            }
            Ok(ServerAdminResponse::Revoked { disconnected })
        }
    }
}

/// Stores one setting and publishes the result. A setting that decides how other devices
/// reach this one only a local or SSH connection may change (ADR 0038).
pub(super) fn set_setting(
    requester: &Requester,
    server_id: ServerId,
    setting: ServerSetting,
) -> bool {
    let Requester {
        state, outbound, ..
    } = requester;
    let (may_administer, client_id) = (requester.may_administer, requester.client_id);
    let refuse = |message: String| queue_message(outbound, ServerMessage::Error { message });
    let setting = match setting {
        ServerSetting::Shell(shell) => ServerSetting::Shell(shell.trim().to_owned()),
        ServerSetting::ProxyUrl(url) => ServerSetting::ProxyUrl(url.trim().to_owned()),
        setting => setting,
    };
    // The proxy carries Peer-to-peer's relay connection, so it decides reachability too.
    let reachability = matches!(
        setting,
        ServerSetting::ProxyMode(_) | ServerSetting::ProxyUrl(_)
    );
    if reachability && !may_administer {
        return refuse("only a local or SSH connection may change the proxy".into());
    }
    let (value, what) = match &setting {
        ServerSetting::Shell(shell) => (shell.as_str(), "shell preference"),
        ServerSetting::ProxyMode(mode) => (mode.as_str(), "proxy"),
        ServerSetting::ProxyUrl(url) => (url.as_str(), "proxy"),
        ServerSetting::ShellIntegration(_) => ("", "shell integration"),
    };
    if value.len() > MAX_SETTING_BYTES {
        return refuse(format!("{what} setting exceeds {MAX_SETTING_BYTES} bytes"));
    }
    if let ServerSetting::ProxyUrl(url) = &setting
        && let Err(error) = condr_core::check_proxy_url(url)
    {
        return refuse(error);
    }
    let settings_write = Arc::clone(&state.lock().or_abort().settings_write);
    // Keep disk completion and the published value in the same order across clients,
    // without holding the Session lock during file or lock I/O.
    let _write = settings_write.lock().or_abort();
    let (path, settings) = {
        let state = state.lock().or_abort();
        if server_id != state.server_id {
            return refuse("unknown Server".into());
        }
        let mut settings = state.settings.clone();
        match &setting {
            ServerSetting::Shell(shell) => settings.shell.clone_from(shell),
            ServerSetting::ProxyMode(mode) => settings.proxy.mode = *mode,
            ServerSetting::ProxyUrl(url) => settings.proxy.url.clone_from(url),
            ServerSetting::ShellIntegration(on) => settings.shell_integration = *on,
        }
        if settings == state.settings {
            return false;
        }
        (state.config_path.clone(), settings)
    };
    if let Some(path) = path {
        let saved = match &setting {
            ServerSetting::Shell(shell) => save_shell(&path, shell),
            ServerSetting::ProxyMode(mode) => save_proxy(&path, "mode", mode.as_str()),
            ServerSetting::ProxyUrl(url) => save_proxy(&path, "url", url),
            ServerSetting::ShellIntegration(on) => save_shell_integration(&path, *on),
        };
        if let Err(error) = saved {
            return refuse(format!(
                "failed to save the {what} to {}: {error}",
                path.display()
            ));
        }
    }
    state
        .lock()
        .or_abort()
        .set_settings(settings, Some((client_id, outbound)))
}
