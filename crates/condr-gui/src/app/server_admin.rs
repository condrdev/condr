//! A Device's own Condr as Settings shows it: what it listens on and started with, its
//! health, the Devices paired with it and the invite that pairs another (ADR 0026,
//! ADR 0040). `DeviceAdmin` holds what the Server said and sends through the Outbox; the
//! `impl Condr` below is the glue for what needs GPUI.

use super::outbox::Outbox;
use super::{Condr, ConnectionKey, IncomingEffect};
use condr_core::ProxySetting;
use condr_core::protocol::{
    AdminRequest, AdminResponse, Failure, SaveListen, SaveP2p, ServerClientInfo, ServerClients,
    ServerLogRecord, ServerStatus,
};
use gpui_kit::Context;
use std::time::Instant;

#[derive(Default)]
pub(in crate::app) struct DeviceAdmin {
    /// `[server] listen` as saved, from the last `Status` or `ListenSaved`.
    pub(in crate::app) listen: Option<String>,
    /// `[server.p2p] enabled` on the Server, as its last `Status` or `P2pSaved` said.
    pub(in crate::app) p2p: bool,
    /// What the Server process actually bound, from `Status`; `listen` and `p2p` are
    /// saved values that only a restart applies.
    pub(in crate::app) running_listen: Option<String>,
    pub(in crate::app) running_p2p: bool,
    /// The `[network.proxy]` Peer-to-peer started with, from `Status`; `None` until one
    /// arrives, so a saved proxy is not taken for a pending one.
    pub(in crate::app) running_proxy: Option<ProxySetting>,
    /// The Server's last `Status` report; `None` until the first one arrives.
    pub(in crate::app) health: Option<ServerHealth>,
    pub(in crate::app) clients: Vec<ServerClientInfo>,
    pub(in crate::app) connected_devices: Vec<String>,
    /// The last invite this Server issued, for the Pair device page to show and copy.
    pub(in crate::app) invite: Option<ServerInvite>,
    /// An invite was asked for and has not come: registering its code with Condr Cloud
    /// can take seconds (ADR 0098), and the button that asked spins until it does.
    pub(in crate::app) invite_requested: bool,
    /// The device that paired with that invite while it showed, by the name it gave: the
    /// pairing card says so until the next invite or Settings window.
    pub(in crate::app) just_paired: Option<String>,
}

impl DeviceAdmin {
    /// Sends `request` while the connection is up; says whether it went. An invite asked
    /// for spins its button until the answer, a refusal or the connection's end.
    pub(in crate::app) fn send(&mut self, outbox: &mut Outbox, request: AdminRequest) -> bool {
        let invite = matches!(request, AdminRequest::CreateInvite(()));
        let sent = outbox.call(request).is_some();
        self.invite_requested |= sent && invite;
        sent
    }

    /// Takes one `AdminService` answer that arrived at `now`, fetching the paired list
    /// again when the answer says it is stale.
    pub(in crate::app) fn receive(
        &mut self,
        response: AdminResponse,
        outbox: &mut Outbox,
        now: Instant,
    ) {
        match response {
            AdminResponse::GetServerStatus(ServerStatus {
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
                // The Ports page shows this Client's own; the count is for the CLI.
                streams: _,
                recent_errors,
                running_listen,
                running_p2p,
                // The saved proxy arrives with every change as `ServerSettingsChanged`.
                proxy: _,
                running_proxy,
            }) => {
                self.listen = listen;
                self.p2p = p2p;
                self.running_listen = running_listen;
                self.running_p2p = running_p2p;
                self.running_proxy = Some(running_proxy);
                // A connected device the list does not know has just paired: fetch the
                // list for its name.
                if connected.iter().any(|fingerprint| !self.knows(fingerprint)) {
                    self.send(outbox, AdminRequest::ListClients(()));
                }
                self.connected_devices = connected;
                self.health = Some(ServerHealth {
                    version,
                    uptime_secs,
                    workspaces,
                    tabs,
                    panes,
                    agents,
                    clients,
                    recent_errors,
                });
            }
            AdminResponse::ListClients(ServerClients { clients, connected }) => {
                // A device that was not listed while an invite showed paired with it: the
                // card says so, and the invite is spent (ADR 0040).
                if self.invite.is_some()
                    && let Some(paired) = clients
                        .iter()
                        .find(|client| !self.knows(&client.fingerprint))
                {
                    self.just_paired = Some(paired.name.clone());
                    self.invite = None;
                }
                self.clients = clients;
                self.connected_devices = connected;
            }
            AdminResponse::CreateInvite(condr_core::protocol::ServerInvite {
                tcp,
                p2p,
                expires_in_secs,
                hosts,
                code,
                code_registered,
            }) => {
                self.invite = Some(ServerInvite::new(
                    tcp,
                    p2p,
                    expires_in_secs,
                    hosts,
                    code,
                    code_registered,
                    now,
                ));
                self.invite_requested = false;
                self.just_paired = None;
            }
            // The stored listen address changed: a pending invite still points at the old
            // port, and none can be issued without a listener.
            AdminResponse::SaveListen(SaveListen { address }) => {
                self.listen = address;
                self.invite = None;
            }
            // Likewise: an invite's p2p link is only good while p2p is enabled.
            AdminResponse::SaveP2p(SaveP2p { enabled }) => {
                self.p2p = enabled;
                self.invite = None;
            }
            AdminResponse::RevokeDevice(_) => {
                self.send(outbox, AdminRequest::ListClients(()));
            }
            // `ServerStopping` follows a restart or a stop, a stored setting comes back as
            // `ServerSettingsChanged`, and `device_details` takes the other two.
            AdminResponse::GetPeerPath(_)
            | AdminResponse::GetMachineStatus(_)
            | AdminResponse::RestartServer(())
            | AdminResponse::SetServerSetting(())
            | AdminResponse::StopServer(()) => {}
        }
    }

    fn knows(&self, fingerprint: &str) -> bool {
        self.clients
            .iter()
            .any(|client| client.fingerprint == fingerprint)
    }

    /// An admin command failed, or the connection ended: an invite asked for is not
    /// coming.
    pub(in crate::app) fn abandon_requests(&mut self) {
        self.invite_requested = false;
    }

    /// The host picked or typed for the TCP invite's link (ADR 0040); whether it changed.
    pub(in crate::app) fn set_invite_host(&mut self, host: String) -> bool {
        match &mut self.invite {
            Some(invite) if invite.host != host => {
                invite.host = host;
                true
            }
            _ => false,
        }
    }
}

impl Condr {
    pub(in crate::app) fn server_admin(
        &mut self,
        key: ConnectionKey,
        request: AdminRequest,
    ) -> bool {
        self.connection_mut(key)
            .is_some_and(|connection| connection.admin.send(&mut connection.outbox, request))
    }

    pub(in crate::app) fn request_server_admin(&mut self, key: ConnectionKey) {
        self.server_admin(key, AdminRequest::GetServerStatus(()));
        self.server_admin(key, AdminRequest::ListClients(()));
    }

    /// The host picked or typed for the TCP invite's link (ADR 0040); whether it changed.
    pub(in crate::app) fn set_invite_host(&mut self, key: ConnectionKey, host: String) -> bool {
        self.connection_mut(key)
            .is_some_and(|connection| connection.admin.set_invite_host(host))
    }

    /// An `AdminService` answer from the Device at `index`; the Settings window shows it.
    /// After a failure, a restart or an invite asked for is not happening, and the person
    /// is told why.
    pub(super) fn admin_answered(
        &mut self,
        index: usize,
        outcome: Result<AdminResponse, Failure>,
        cx: &mut Context<Self>,
    ) -> IncomingEffect {
        match outcome {
            Ok(response) => {
                let connection = &mut self.connections[index];
                connection
                    .admin
                    .receive(response, &mut connection.outbox, Instant::now());
                if let Some(settings) = &self.settings {
                    settings.update(cx, |_, cx| cx.notify());
                }
            }
            Err(failure) => {
                let connection = &mut self.connections[index];
                connection.reconnect_deadline = None;
                connection.admin.abandon_requests();
                self.report_error(failure.message, cx);
            }
        }
        IncomingEffect {
            notify: true,
            ..IncomingEffect::default()
        }
    }
}

/// One invite as the Server printed it: a link per enabled transport (ADR 0026).
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct ServerInvite {
    /// `tcp://<id>.<invite>@<host>:<port>`, its host left for the GUI to fill in.
    pub(in crate::app) tcp: Option<String>,
    pub(in crate::app) p2p: Option<String>,
    pub(in crate::app) expires_in_secs: u64,
    /// What the Server offers for the TCP link's host, most likely first (ADR 0040).
    pub(in crate::app) hosts: Vec<String>,
    /// The Invite's pairing code, `K7QF-2M9X` (ADR 0098); none from a Server that
    /// predates it or once wrong tries retired it.
    pub(in crate::app) code: Option<String>,
    /// Whether Condr Cloud holds the code's slot, so the code works without an address.
    pub(in crate::app) code_registered: bool,
    /// The host picked or typed for the TCP link; the likeliest one to begin with.
    pub(in crate::app) host: String,
    /// When the reply arrived, which `expires_in_secs` counts from.
    pub(in crate::app) issued: Instant,
}

impl ServerInvite {
    pub(in crate::app) fn new(
        tcp: Option<String>,
        p2p: Option<String>,
        expires_in_secs: u64,
        hosts: Vec<String>,
        code: Option<String>,
        code_registered: bool,
        issued: Instant,
    ) -> Self {
        Self {
            host: hosts.first().cloned().unwrap_or_default(),
            tcp,
            p2p,
            expires_in_secs,
            hosts,
            code,
            code_registered,
            issued,
        }
    }

    /// The pairing code the card shows for the route it shows: entered beside this
    /// computer's address over Direct, and over Peer-to-peer only once Condr Cloud took
    /// it, since that is how another Device finds this one.
    pub(in crate::app) fn code_for(&self, tcp: bool) -> Option<&str> {
        self.code
            .as_deref()
            .filter(|_| self.shows_tcp(tcp) || self.code_registered)
    }

    /// The Direct port another Device enters beside the host, from the TCP link.
    pub(in crate::app) fn port(&self) -> Option<&str> {
        Some(self.tcp.as_deref()?.rsplit_once(':')?.1)
    }

    /// Whole seconds until the Server stops taking the invite.
    pub(in crate::app) fn remaining_secs(&self) -> u64 {
        self.expires_in_secs
            .saturating_sub(self.issued.elapsed().as_secs())
    }

    /// The TCP link with its host filled in, an IPv6 address in brackets; none while
    /// the host is empty or could not be one.
    pub(in crate::app) fn tcp_link(&self) -> Option<String> {
        self.tcp_link_at(&self.host)
    }

    /// The TCP link at `host`, as [`Self::tcp_link`] fills it in.
    pub(in crate::app) fn tcp_link_at(&self, host: &str) -> Option<String> {
        let host = host.trim();
        if host.is_empty() || host.contains(|c: char| c.is_whitespace() || "/@[]".contains(c)) {
            return None;
        }
        let host = if host.contains(':') {
            format!("[{host}]")
        } else {
            host.to_owned()
        };
        Some(self.tcp.as_ref()?.replace("<host>", &host))
    }

    /// The link the pairing card shows and copies: Peer-to-peer, which works from any
    /// network, unless the person picked TCP or TCP is all there is. A TCP link waits for
    /// its host.
    pub(in crate::app) fn link(&self, tcp: bool) -> Option<String> {
        match &self.p2p {
            Some(p2p) if !tcp || self.tcp.is_none() => Some(p2p.clone()),
            _ => self.tcp_link(),
        }
    }

    /// Whether the card shows the TCP link, and so its host and port.
    pub(in crate::app) fn shows_tcp(&self, tcp: bool) -> bool {
        self.tcp.is_some() && (tcp || self.p2p.is_none())
    }
}

/// Runtime figures from the Server's `Status` reply, shown on the General settings page.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct ServerHealth {
    pub(in crate::app) version: String,
    pub(in crate::app) uptime_secs: u64,
    pub(in crate::app) workspaces: u32,
    pub(in crate::app) tabs: u32,
    pub(in crate::app) panes: u32,
    pub(in crate::app) agents: u32,
    pub(in crate::app) clients: u32,
    pub(in crate::app) recent_errors: Vec<ServerLogRecord>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use condr_core::protocol::{
        Call, ClientMessage, DeviceRevoked, Request, ServerId, ServerInvite as Invite,
    };
    use std::sync::mpsc::Receiver;

    fn client(name: &str, fingerprint: &str) -> ServerClientInfo {
        ServerClientInfo {
            name: name.into(),
            fingerprint: fingerprint.into(),
            last_seen: 0,
        }
    }

    fn status(connected: &[&str]) -> AdminResponse {
        AdminResponse::GetServerStatus(ServerStatus {
            listen: Some("0.0.0.0:2637".into()),
            p2p: true,
            connected: connected.iter().map(|&f| f.into()).collect(),
            version: "0.2.0".into(),
            uptime_secs: 5,
            workspaces: 1,
            tabs: 1,
            panes: 1,
            agents: 0,
            clients: 1,
            streams: 0,
            recent_errors: Vec::new(),
            running_listen: None,
            running_p2p: false,
            proxy: ProxySetting::default(),
            running_proxy: ProxySetting::default(),
        })
    }

    fn invite() -> AdminResponse {
        AdminResponse::CreateInvite(Invite {
            tcp: Some("tcp://id.inv@<host>:2637".into()),
            p2p: None,
            expires_in_secs: 600,
            hosts: vec!["192.168.1.5".into()],
            code: Some("K7QF-2M9X".into()),
            code_registered: false,
        })
    }

    fn asked_for_clients(sent: &Receiver<ClientMessage>) -> usize {
        sent.try_iter()
            .filter(|message| {
                matches!(
                    message,
                    ClientMessage::Call(Call {
                        server_id: ServerId(7),
                        request: Request::Admin(AdminRequest::ListClients(())),
                        ..
                    })
                )
            })
            .count()
    }

    #[test]
    fn a_connected_device_the_list_does_not_know_fetches_the_list() {
        let (mut outbox, sent) = Outbox::connected();
        let mut admin = DeviceAdmin {
            clients: vec![client("Mac", "aa")],
            ..DeviceAdmin::default()
        };
        admin.receive(status(&["aa"]), &mut outbox, Instant::now());
        assert_eq!(asked_for_clients(&sent), 0);
        assert_eq!(admin.health.as_ref().map(|h| h.panes), Some(1));
        assert_eq!(admin.running_proxy, Some(ProxySetting::default()));

        admin.receive(status(&["aa", "bb"]), &mut outbox, Instant::now());
        assert_eq!(asked_for_clients(&sent), 1);
        assert_eq!(admin.connected_devices, ["aa", "bb"]);

        admin.receive(
            AdminResponse::RevokeDevice(DeviceRevoked { disconnected: 1 }),
            &mut outbox,
            Instant::now(),
        );
        assert_eq!(asked_for_clients(&sent), 1, "a revoke fetches the list too");
    }

    #[test]
    fn a_device_that_pairs_while_an_invite_shows_spends_it() {
        let (mut outbox, _sent) = Outbox::connected();
        let mut admin = DeviceAdmin {
            clients: vec![client("Mac", "aa")],
            ..DeviceAdmin::default()
        };
        let clients = |list: Vec<ServerClientInfo>| {
            AdminResponse::ListClients(ServerClients {
                clients: list,
                connected: Vec::new(),
            })
        };
        // No invite showing: a new device is only listed.
        admin.receive(
            clients(vec![client("Mac", "aa"), client("Pad", "cc")]),
            &mut outbox,
            Instant::now(),
        );
        assert_eq!(admin.just_paired, None);

        admin.receive(invite(), &mut outbox, Instant::now());
        admin.receive(
            clients(vec![
                client("Mac", "aa"),
                client("Pad", "cc"),
                client("Phone", "bb"),
            ]),
            &mut outbox,
            Instant::now(),
        );
        assert_eq!(admin.just_paired.as_deref(), Some("Phone"));
        assert_eq!(admin.invite, None);
        assert_eq!(admin.clients.len(), 3);

        admin.receive(invite(), &mut outbox, Instant::now());
        assert_eq!(admin.just_paired, None, "a new invite is a new pairing");
    }

    #[test]
    fn an_invite_spins_until_it_comes_is_refused_or_the_connection_ends() {
        let (mut outbox, sent) = Outbox::connected();
        let mut admin = DeviceAdmin::default();
        assert!(admin.send(&mut outbox, AdminRequest::GetServerStatus(())));
        assert!(!admin.invite_requested);

        assert!(admin.send(&mut outbox, AdminRequest::CreateInvite(())));
        assert!(admin.invite_requested);
        let issued = Instant::now();
        admin.receive(invite(), &mut outbox, issued);
        assert!(!admin.invite_requested);
        let shown = admin.invite.as_ref().unwrap();
        assert_eq!((shown.host.as_str(), shown.issued), ("192.168.1.5", issued));

        admin.send(&mut outbox, AdminRequest::CreateInvite(()));
        admin.abandon_requests();
        assert!(!admin.invite_requested);
        assert_eq!(sent.try_iter().count(), 3);

        let mut detached = Outbox::default();
        detached.address(ServerId(7), condr_core::protocol::SessionId(3));
        assert!(!admin.send(&mut detached, AdminRequest::CreateInvite(())));
        assert!(!admin.invite_requested, "nothing went, so nothing spins");
    }

    #[test]
    fn a_new_listen_address_or_p2p_setting_voids_the_invite() {
        let (mut outbox, _sent) = Outbox::connected();
        let mut admin = DeviceAdmin::default();
        admin.receive(invite(), &mut outbox, Instant::now());
        assert!(admin.set_invite_host("fd00::5".into()));
        assert!(!admin.set_invite_host("fd00::5".into()));
        admin.receive(
            AdminResponse::SaveListen(SaveListen {
                address: Some("127.0.0.1:2638".into()),
            }),
            &mut outbox,
            Instant::now(),
        );
        assert_eq!(admin.listen.as_deref(), Some("127.0.0.1:2638"));
        assert_eq!(admin.invite, None);

        admin.receive(invite(), &mut outbox, Instant::now());
        admin.receive(
            AdminResponse::SaveP2p(SaveP2p { enabled: true }),
            &mut outbox,
            Instant::now(),
        );
        assert!(admin.p2p);
        assert_eq!(admin.invite, None);
        assert!(!admin.set_invite_host("host".into()), "no invite, no host");
    }
}
