//! How this Client reaches a remote Device and how long it takes to answer.

use super::{UNKNOWN, fresh, joined};
use crate::app::outbox::Outbox;
use condr_core::protocol::{ClientMessage, PeerRoute};
use condr_host::Endpoint;
use rust_i18n::t;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(in crate::app) struct DeviceLink {
    /// The Ping on its way: its nonce, and when it left.
    sent: Option<(u64, Instant)>,
    pub(in crate::app) latency: Option<(Duration, Instant)>,
    /// The way a Peer-to-peer connection goes, as this machine's Server last said.
    route: Option<(PeerRoute, Instant)>,
}

impl DeviceLink {
    /// Sends a Ping unless one is still on its way, whose Pong then counts all of its wait.
    pub(super) fn measure(&mut self, outbox: &mut Outbox, now: Instant) {
        if self.sent.is_some() {
            return;
        }
        let Some((server_id, _)) = outbox.ids() else {
            return;
        };
        // Never 0, which the heartbeat's and the wake probe's Pings carry.
        let nonce = outbox.next_request_id();
        if outbox.send(ClientMessage::Ping { server_id, nonce }) {
            self.sent = Some((nonce, now));
        }
    }

    /// The Pong for `nonce` arrived `at`. Says whether it measured anything.
    pub(in crate::app) fn answered(&mut self, nonce: u64, at: Instant) -> bool {
        let Some((_, sent)) = self.sent.take_if(|(sent, _)| *sent == nonce) else {
            return false;
        };
        self.latency = Some((at.saturating_duration_since(sent), at));
        true
    }

    pub(super) fn routed(&mut self, route: Option<PeerRoute>, now: Instant) {
        self.route = route.map(|route| (route, now));
    }

    fn latency(&self, now: Instant) -> Option<Duration> {
        fresh(&self.latency, now).copied()
    }

    fn route(&self, now: Instant) -> Option<&PeerRoute> {
        fresh(&self.route, now)
    }
}

/// How a latency feels to someone typing: at once under 100 ms, late from there, and from
/// 300 ms in the way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::app) enum Pace {
    Good,
    Fair,
    Poor,
}

impl Pace {
    fn of(latency: Duration) -> Self {
        match latency.as_millis() {
            ..100 => Self::Good,
            100..300 => Self::Fair,
            300.. => Self::Poor,
        }
    }
}

/// A remote Device's link in words.
#[derive(Clone)]
pub(in crate::app) struct LinkText {
    pub(in crate::app) method: &'static str,
    /// What Direct and SSH connect to; Peer-to-peer has no address of its own.
    pub(in crate::app) address: Option<String>,
    /// Whether a Peer-to-peer connection goes direct or over a Relay, once known.
    pub(in crate::app) way: Option<String>,
    /// The address or the Relay it goes over. Settings alone shows it: the sidebar is on
    /// every screenshot.
    pub(in crate::app) via: Option<String>,
    pub(in crate::app) latency: String,
    /// `None` while the latency is not known.
    pub(in crate::app) pace: Option<Pace>,
}

impl LinkText {
    /// `None` for this machine's own Server, which has no link to speak of.
    pub(in crate::app) fn of(endpoint: &Endpoint, link: &DeviceLink, now: Instant) -> Option<Self> {
        let (method, address) = match endpoint {
            Endpoint::Local(_) => return None,
            Endpoint::Tcp(tcp) => ("Direct", Some(tcp.authority())),
            Endpoint::Ssh(ssh) => (
                "SSH",
                Some(match ssh.port() {
                    Some(port) => format!("{}:{port}", ssh.destination()),
                    None => ssh.destination().to_owned(),
                }),
            ),
            Endpoint::P2p(_) => ("Peer-to-peer", None),
        };
        let (way, via) = match link.route(now) {
            Some(PeerRoute::Direct(address)) => {
                (Some(t!("connection.link.direct")), Some(address.clone()))
            }
            Some(PeerRoute::Relay(host)) => (Some(t!("connection.link.relay")), Some(host.clone())),
            None => (None, None),
        };
        Some(Self {
            method,
            address,
            way: way.map(Into::into),
            via,
            pace: link.latency(now).map(Pace::of),
            latency: link.latency(now).map_or(UNKNOWN.into(), |latency| {
                format!("{} ms", latency.as_millis().max(1))
            }),
        })
    }

    /// `Peer-to-peer · Direct path`, or the method alone.
    pub(in crate::app) fn method_and_way(&self) -> String {
        joined([self.method, self.way.as_deref().unwrap_or_default()])
    }

    /// `Direct path · 203.0.113.5:41641`.
    pub(in crate::app) fn path(&self) -> String {
        match &self.way {
            Some(way) => joined([way, self.via.as_deref().unwrap_or_default()]),
            None => UNKNOWN.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::FRESH;
    use super::*;

    fn ping(message: ClientMessage) -> u64 {
        match message {
            ClientMessage::Ping { nonce, .. } => nonce,
            other => panic!("expected a Ping, got {other:?}"),
        }
    }

    #[test]
    fn latency_is_one_pings_round_trip_and_goes_stale() {
        let (mut outbox, sent) = Outbox::connected();
        let mut link = DeviceLink::default();
        let start = Instant::now();
        let after = |millis| start + Duration::from_millis(millis);

        link.measure(&mut outbox, start);
        let nonce = ping(sent.try_recv().unwrap());
        assert_ne!(nonce, 0, "the heartbeat's Pong would answer it");
        // One at a time, and another Ping's Pong is not this one's.
        link.measure(&mut outbox, after(10));
        assert!(sent.try_recv().is_err());
        assert!(!link.answered(0, after(20)));
        assert_eq!(link.latency(after(20)), None);

        assert!(link.answered(nonce, after(38)));
        assert_eq!(link.latency(after(40)), Some(Duration::from_millis(38)));
        assert_eq!(
            link.latency(after(38) + FRESH + Duration::from_millis(1)),
            None
        );
        // Answered, so the next measurement sends again.
        link.measure(&mut outbox, after(2_000));
        assert_ne!(ping(sent.try_recv().unwrap()), nonce);
    }

    #[test]
    fn a_link_reads_as_its_method_its_way_and_its_latency() {
        let now = Instant::now();
        let mut link = DeviceLink::default();
        let text = |address: &str, link: &DeviceLink| {
            LinkText::of(&Endpoint::parse(address, None).unwrap(), link, now).unwrap()
        };

        let ssh = text("ssh://me@build:2222", &link);
        assert_eq!(ssh.method_and_way(), "SSH");
        assert_eq!(ssh.address.as_deref(), Some("me@build:2222"));
        assert_eq!((ssh.latency.as_str(), ssh.pace), ("—", None));
        assert!(LinkText::of(&Endpoint::local("/tmp/condr.sock"), &link, now).is_none());

        let device = format!(
            "p2p://{}",
            condr_client::DeviceKey::generate().unwrap().public()
        );
        // An older Server on this machine answers nothing: the method alone.
        assert_eq!(text(&device, &link).method_and_way(), "Peer-to-peer");
        assert_eq!(text(&device, &link).path(), "—");

        link.latency = Some((Duration::from_micros(300), now));
        link.routed(Some(PeerRoute::Relay("la.relay.condr.dev".into())), now);
        let relayed = text(&device, &link);
        assert_eq!(relayed.method_and_way(), "Peer-to-peer · Relay");
        assert_eq!(relayed.path(), "Relay · la.relay.condr.dev");
        assert_eq!(relayed.latency, "1 ms");
        for (millis, pace) in [
            (0, Pace::Good),
            (99, Pace::Good),
            (100, Pace::Fair),
            (299, Pace::Fair),
            (300, Pace::Poor),
        ] {
            link.latency = Some((Duration::from_millis(millis), now));
            assert_eq!(text(&device, &link).pace, Some(pace), "{millis} ms");
        }

        link.routed(Some(PeerRoute::Direct("203.0.113.5:41641".into())), now);
        let direct = text(&device, &link);
        assert_eq!(direct.method_and_way(), "Peer-to-peer · Direct path");
        assert_eq!(direct.path(), "Direct path · 203.0.113.5:41641");
    }
}
