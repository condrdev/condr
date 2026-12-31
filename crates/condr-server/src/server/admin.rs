//! The Server's own administration (ADR 0038, ADR 0098), `AdminService`'s Calls (ADR
//! 0104): its settings, who may reach it and how, its paired Devices, and stopping or
//! restarting it, which ends the connection that asked once the answer is on its way.

use super::*;
use condr_core::ShellError;
use condr_core::protocol::{
    AdminCall, DeviceRevoked, Failure, PeerPath, PeerPathRequest, Respond, RevokeDevice,
    SaveListen, SaveP2p, ServerClientInfo, ServerClients, ServerInvite, ServerStatus, kind,
};

/// A paired Device could otherwise cut its own connection (ADR 0038).
const CHANGES_REACH: &str =
    "only a local or SSH connection may change how other devices reach this one";

pub(super) fn serve(requester: &Requester, call: AdminCall) -> bool {
    let state = &requester.state;
    match call {
        AdminCall::GetServerStatus((), respond) => respond.ok(status(state)),
        AdminCall::SaveListen(request, respond) => respond.answer(
            administers(requester, CHANGES_REACH).and_then(|()| save_listen(state, request)),
        ),
        AdminCall::SaveP2p(request, respond) => respond
            .answer(administers(requester, CHANGES_REACH).and_then(|()| save_p2p(state, request))),
        AdminCall::RestartServer((), respond) => restart(requester, respond),
        AdminCall::ListClients((), respond) => respond.answer(clients(state)),
        // Registering the code with Condr Cloud may take seconds (ADR 0098), which neither
        // this loop nor stopping waits for.
        AdminCall::CreateInvite((), respond) => {
            let state = Arc::clone(state);
            requester.off_loop_call(Shutdown::Abandons, respond, move || invite(&state))
        }
        AdminCall::RevokeDevice(request, respond) => {
            if requester
                .peer_key
                .is_some_and(|own| own.matches_prefix(&request.key))
            {
                return respond.fail(Failure::new(kind::DENIED, "a device cannot revoke itself"));
            }
            respond.answer(revoke(state, request))
        }
        AdminCall::SetServerSetting(request, respond) => {
            set_setting(requester, request.setting, respond)
        }
        AdminCall::StopServer((), respond) => stop(requester, respond),
        // Like `Tunnel`, this host's own: it says whom this machine is connected to, and at
        // which address (ADR 0113).
        AdminCall::GetPeerPath(request, respond) => respond.answer(
            administers(
                requester,
                "only a local or SSH connection may ask how this device reaches others",
            )
            .map(|()| peer_path(state, &request)),
        ),
        // It watches the CPU for a moment, and a disk or a GPU may be slow to answer.
        AdminCall::GetMachineStatus((), respond) => {
            let roots: Vec<PathBuf> = state
                .lock()
                .or_abort()
                .session
                .workspaces()
                .iter()
                .map(|workspace| workspace.root_directory().to_path_buf())
                .collect();
            requester.off_loop_call(Shutdown::Abandons, respond, move || {
                Ok(condr_core::machine_status(&roots))
            })
        }
    }
}

/// Only a local or SSH connection runs on the Server's host (ADR 0038).
fn administers(requester: &Requester, refusal: &str) -> Result<(), Failure> {
    if requester.may_administer {
        Ok(())
    } else {
        Err(Failure::new(kind::DENIED, refusal))
    }
}

fn io_failure(error: io::Error) -> Failure {
    Failure::new(kind::IO, error.to_string())
}

fn config_path(state: &Mutex<RuntimeState>) -> Result<PathBuf, Failure> {
    state
        .lock()
        .or_abort()
        .config_path
        .clone()
        .or_else(|| condr_core::config_directory().map(|root| root.join("config.toml")))
        .ok_or_else(|| Failure::new(kind::IO, "no Server config path"))
}

/// The identity this Server's handshakes use, loaded off the state lock.
fn identity(state: &Mutex<RuntimeState>) -> Result<Arc<ServerIdentity>, Failure> {
    let identity = Arc::clone(&state.lock().or_abort().identity);
    identity.get().map_err(io_failure)
}

fn connected(state: &Mutex<RuntimeState>) -> Vec<String> {
    let state = state.lock().or_abort();
    let mut keys = state
        .tcp_peers
        .values()
        .map(|(key, _)| key.to_string())
        .collect::<Vec<_>>();
    keys.sort();
    keys.dedup();
    keys
}

fn status(state: &Mutex<RuntimeState>) -> ServerStatus {
    let connected = connected(state);
    let state = state.lock().or_abort();
    let workspaces = state.session.workspaces();
    let tabs = workspaces.iter().flat_map(|workspace| workspace.tabs());
    ServerStatus {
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
        recent_errors: condr_host::logging::recent_errors(),
        running_listen: state.running_listen.clone(),
        running_p2p: state.p2p.as_ref().is_some_and(|p2p| p2p.enabled()),
        proxy: state.settings.proxy.clone(),
        running_proxy: state
            .p2p
            .as_ref()
            .map(|p2p| p2p.proxy().clone())
            .unwrap_or_default(),
    }
}

fn save_listen(state: &Mutex<RuntimeState>, request: SaveListen) -> Result<SaveListen, Failure> {
    let listen = request
        .address
        .as_deref()
        .map(str::parse)
        .transpose()
        .map_err(|_| Failure::new(kind::INVALID, "invalid listen address"))?;
    crate::server::save_listen(&config_path(state)?, listen).map_err(io_failure)?;
    Ok(SaveListen {
        address: listen.map(|address| address.to_string()),
    })
}

fn save_p2p(state: &Mutex<RuntimeState>, request: SaveP2p) -> Result<SaveP2p, Failure> {
    crate::server::save_p2p(&config_path(state)?, request.enabled).map_err(io_failure)?;
    Ok(request)
}

fn clients(state: &Mutex<RuntimeState>) -> Result<ServerClients, Failure> {
    let clients = identity(state)?
        .paired()
        .map_err(io_failure)?
        .into_iter()
        .map(|client| ServerClientInfo {
            name: client.name,
            fingerprint: client.key.to_string(),
            last_seen: client.last_seen,
        })
        .collect();
    Ok(ServerClients {
        clients,
        connected: connected(state),
    })
}

fn invite(state: &Mutex<RuntimeState>) -> Result<ServerInvite, Failure> {
    let identity = identity(state)?;
    let config = ServerConfig::default();
    if config.listen.is_none() && !config.p2p {
        return Err(Failure::new(
            kind::UNAVAILABLE,
            "neither Direct nor Peer-to-peer is enabled",
        ));
    }
    let invite = identity.create_invite().map_err(io_failure)?;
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
    Ok(ServerInvite {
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

fn revoke(state: &Mutex<RuntimeState>, request: RevokeDevice) -> Result<DeviceRevoked, Failure> {
    let Some(key) = identity(state)?.revoke(&request.key).map_err(io_failure)? else {
        return Err(Failure::new(
            kind::NOT_FOUND,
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
    Ok(DeviceRevoked { disconnected })
}

fn peer_path(state: &Mutex<RuntimeState>, request: &PeerPathRequest) -> PeerPath {
    let node = state.lock().or_abort().p2p.clone()?;
    node.route(&condr_client::PublicKey::from_bytes(request.device))
}

fn set_setting(requester: &Requester, setting: ServerSetting, respond: Respond<()>) -> bool {
    match store_setting(requester, setting) {
        Ok(close) => respond.ok(()) || close,
        Err(failure) => respond.fail(failure),
    }
}

/// Stores one setting and publishes the result; says whether the connection must close. A
/// setting that decides how other devices reach this one only a local or SSH connection
/// may change (ADR 0038).
fn store_setting(requester: &Requester, setting: ServerSetting) -> Result<bool, Failure> {
    let Requester {
        state, outbound, ..
    } = requester;
    let refuse = |kind: &str, message: String| Err(Failure::new(kind, message));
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
    if reachability && !requester.may_administer {
        return refuse(
            kind::DENIED,
            "only a local or SSH connection may change the proxy".into(),
        );
    }
    let (value, what) = match &setting {
        ServerSetting::Shell(shell) => (shell.as_str(), "shell preference"),
        ServerSetting::ProxyMode(mode) => (mode.as_str(), "proxy"),
        ServerSetting::ProxyUrl(url) => (url.as_str(), "proxy"),
        ServerSetting::ShellIntegration(_) => ("", "shell integration"),
        ServerSetting::ChatIdleMinutes(_) => ("", "idle Agents"),
    };
    if value.len() > MAX_SETTING_BYTES {
        return refuse(
            kind::INVALID,
            format!("{what} setting exceeds {MAX_SETTING_BYTES} bytes"),
        );
    }
    if let ServerSetting::ProxyUrl(url) = &setting
        && let Err(error) = condr_core::check_proxy_url(url)
    {
        return refuse(kind::INVALID, error);
    }
    if let ServerSetting::Shell(shell) = &setting
        && !shell.is_empty()
        && let Err(error) = condr_core::parse_shell(shell)
    {
        let message = error.to_string();
        return Err(match error {
            ShellError::UnclosedQuote => Failure::new(kind::UNCLOSED_QUOTE, message),
            ShellError::NotFound(program) => {
                Failure::new(kind::NOT_FOUND, message).with_detail("program", program)
            }
        });
    }
    let settings_write = Arc::clone(&state.lock().or_abort().settings_write);
    // Keep disk completion and the published value in the same order across clients,
    // without holding the Session lock during file or lock I/O.
    let _write = settings_write.lock().or_abort();
    let (path, settings) = {
        let state = state.lock().or_abort();
        let mut settings = state.settings.clone();
        match &setting {
            ServerSetting::Shell(shell) => settings.shell.clone_from(shell),
            ServerSetting::ProxyMode(mode) => settings.proxy.mode = *mode,
            ServerSetting::ProxyUrl(url) => settings.proxy.url.clone_from(url),
            ServerSetting::ShellIntegration(on) => settings.shell_integration = *on,
            ServerSetting::ChatIdleMinutes(minutes) => settings.chat_idle_minutes = Some(*minutes),
        }
        if settings == state.settings {
            return Ok(false);
        }
        (state.config_path.clone(), settings)
    };
    if let Some(path) = path {
        let saved = match &setting {
            ServerSetting::Shell(shell) => save_shell(&path, shell),
            ServerSetting::ProxyMode(mode) => save_proxy(&path, "mode", mode.as_str()),
            ServerSetting::ProxyUrl(url) => save_proxy(&path, "url", url),
            ServerSetting::ShellIntegration(on) => save_shell_integration(&path, *on),
            ServerSetting::ChatIdleMinutes(minutes) => save_chat_idle_minutes(&path, *minutes),
        };
        if let Err(error) = saved {
            return refuse(
                kind::IO,
                format!("failed to save the {what} to {}: {error}", path.display()),
            );
        }
    }
    Ok(state
        .lock()
        .or_abort()
        .set_settings(settings, Some((requester.client_id, outbound))))
}

/// `StopServer`: only a local or SSH connection may stop the Server, since a paired Device
/// could not start it again. The answer goes first, then `ServerStopping`; the connection
/// closes once the Client has it, and the Server stops after it.
fn stop(requester: &Requester, respond: Respond<()>) -> bool {
    if let Err(failure) = administers(
        requester,
        "only a local or SSH connection may stop the Server",
    ) {
        return respond.fail(failure);
    }
    requester.lifecycle.begin_stop();
    respond.ok(());
    if let Ok(data) = frame_message(&ServerMessage::ServerStopping)
        && let Ok(receipt) = requester.outbound.send_closing_reliable(data)
    {
        let _ = receipt.wait(STOP_ACK_TIMEOUT);
    }
    requester.stops_server.store(true, Ordering::Release);
    true
}

/// `RestartServer`: a new Server process takes over and this one stops, which only a local
/// or SSH connection may ask, as it could cut a paired Device's (ADR 0038). The answer
/// goes first, then `ServerStopping`.
fn restart(requester: &Requester, respond: Respond<()>) -> bool {
    if let Err(failure) = administers(requester, CHANGES_REACH) {
        return respond.fail(failure);
    }
    // Not `current_exe()`: after an update replaced the binary, Linux reports it as
    // `condr (deleted)`; the lookup finds the replacement.
    let spawned = condr_host::resolve_server_executable().and_then(|exe| {
        let mut command = std::process::Command::new(exe);
        command
            .args(["server", "restart"])
            .stdin(std::process::Stdio::null());
        // The Server runs without a console; a console child would otherwise pop up a
        // terminal window on the user's desktop.
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        command.spawn().map(|_| ())
    });
    if let Err(error) = spawned {
        return respond.fail(Failure::new(
            kind::IO,
            format!("failed to start Server restart: {error}"),
        ));
    }
    requester.lifecycle.begin_stop();
    requester.stops_server.store(true, Ordering::Release);
    let close = respond.ok(());
    requester.answer(ServerMessage::ServerStopping) || close
}
