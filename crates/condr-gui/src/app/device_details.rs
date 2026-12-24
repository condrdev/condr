//! What the sidebar's card and Settings > General show of a Device beyond its Session
//! (ADR 0113): how this Client reaches it (`link`), and what its machine is and how busy
//! it is (`machine`). Asked only while one of them is on screen. The two hold no GPUI; the
//! `impl Condr` below is their glue.

mod link;
mod machine;

pub(in crate::app) use link::{LinkText, Pace};
pub(in crate::app) use machine::{MachineText, SpaceText};

use super::{Condr, ConnectionKey, ConnectionStatus};
use condr_core::protocol::{AdminRequest, MachineStatus, PeerPathRequest, PeerRoute};
use condr_host::Endpoint;
use gpui_kit::Context;
use std::time::{Duration, Instant};

/// How often whatever shows the details asks for them again.
pub(in crate::app) const DETAILS_REFRESH: Duration = Duration::from_secs(2);

/// How long an answer stands: a Device that stopped answering shows none after it.
const FRESH: Duration = Duration::from_secs(5);

/// What stands where a value is not known.
const UNKNOWN: &str = "—";

#[derive(Default)]
pub(in crate::app) struct DeviceDetails {
    pub(in crate::app) link: link::DeviceLink,
    pub(in crate::app) machine: machine::DeviceMachine,
}

fn fresh<T>(value: &Option<(T, Instant)>, now: Instant) -> Option<&T> {
    value
        .as_ref()
        .filter(|(_, at)| now.saturating_duration_since(*at) <= FRESH)
        .map(|(value, _)| value)
}

/// The parts that say something, ` · ` between them.
pub(in crate::app) fn joined<const N: usize>(parts: [&str; N]) -> String {
    let mut parts = parts.to_vec();
    parts.retain(|part| !part.is_empty());
    parts.join(" · ")
}

impl Condr {
    /// Asks a connected Device's details again, for whatever is showing them. This
    /// machine's own has no link.
    pub(in crate::app) fn refresh_details(&mut self, key: ConnectionKey, cx: &mut Context<Self>) {
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        if connection.status != ConnectionStatus::Connected {
            return;
        }
        connection.details.machine.ask(&mut connection.outbox);
        if connection.endpoint.as_local_path().is_none() {
            connection
                .details
                .link
                .measure(&mut connection.outbox, Instant::now());
        }
        // This machine's Server dialled the Device (ADR 0025), so it knows the way.
        if let Endpoint::P2p(p2p) = &connection.endpoint {
            let request = PeerPathRequest {
                device: *p2p.device.as_bytes(),
            };
            if let Some(local) = self
                .connections
                .iter_mut()
                .find(|connection| connection.endpoint.as_local_path().is_some())
            {
                local.outbox.call(AdminRequest::GetPeerPath(request));
            }
        }
        // An answer that never came goes stale on screen too.
        cx.notify();
    }

    /// This machine's Server said which way its connection to `device` goes.
    pub(in crate::app) fn peer_path_answered(
        &mut self,
        device: [u8; 32],
        route: Option<PeerRoute>,
    ) {
        for connection in &mut self.connections {
            if matches!(&connection.endpoint, Endpoint::P2p(p2p) if *p2p.device.as_bytes() == device)
            {
                connection
                    .details
                    .link
                    .routed(route.clone(), Instant::now());
            }
        }
    }

    pub(in crate::app) fn machine_answered(&mut self, index: usize, status: Option<MachineStatus>) {
        self.connections[index]
            .details
            .machine
            .answered(status, Instant::now());
    }
}
