//! The reliable Session stream: cursor, subscription and the one Bootstrap asked for.

use super::super::stream::Subscription;
use super::*;
use condr_core::protocol::{ClientMessage, PaneTerminalSnapshot, SessionEvent, UnknownMessage};
use std::time::Duration;

fn bootstrap(session: u64, sequence: u64) -> SessionBootstrap {
    SessionBootstrap {
        server_id: ServerId(1),
        runtime_epoch: RuntimeEpoch(2),
        session_id: SessionId(session),
        sequence,
        snapshot: Session::new().snapshot(),
        settings: ServerSettings::default(),
        terminals: Vec::new(),
        agents: Vec::new(),
        workspace_git: Vec::new(),
        zoomed_panes: Vec::new(),
        tasks: None,
    }
}

/// Sends into `sent`.
fn to(sent: &mut Vec<ClientMessage>) -> impl FnMut(ClientMessage) -> bool + '_ {
    |message| {
        sent.push(message);
        true
    }
}

/// Server 1's Session 3 at `sequence`, subscribed.
fn subscribed(sequence: u64) -> SessionModel {
    let mut model = SessionModel::default();
    model.apply_bootstrap(bootstrap(3, sequence)).unwrap();
    model.subscribe(|_| true);
    assert!(model.subscribed(ServerId(1), SessionId(3), sequence, |_| true));
    assert!(model.synchronized());
    model
}

fn snapshot_request(session: u64) -> ClientMessage {
    ClientMessage::SnapshotRequest {
        session_id: SessionId(session),
    }
}

/// The next event, ordered and applied.
fn apply(model: &mut SessionModel, event: SessionEvent, in_front: Option<PaneId>) -> AppliedEvent {
    let sequence = model.sequence() + 1;
    let EventOrder::Next(next) =
        model.order_event(ServerId(1), SessionId(3), sequence, event, |_| true)
    else {
        panic!("the next event");
    };
    model.apply_event(next, in_front, |_| true).unwrap()
}

#[test]
fn typed_subscription_rejection_requests_one_authoritative_bootstrap_then_resubscribes() {
    let mut sent = Vec::new();
    let mut model = SessionModel::default();
    model.apply_bootstrap(bootstrap(3, 7)).unwrap();
    model.subscribe(to(&mut sent));
    assert_eq!(
        sent.pop(),
        Some(ClientMessage::Subscribe {
            session_id: SessionId(3),
            after_sequence: 7,
        })
    );
    assert!(model.request_snapshot(to(&mut sent)));
    assert_eq!(sent.pop(), Some(snapshot_request(3)));
    assert!(model.subscription_rejected(
        ServerId(1),
        SessionId(30),
        "unknown Session",
        to(&mut sent)
    ));
    assert_eq!(sent.pop(), Some(snapshot_request(30)));
    // A repeated rejection is still accepted but does not request a second snapshot.
    assert!(model.subscription_rejected(
        ServerId(1),
        SessionId(30),
        "unknown Session",
        to(&mut sent)
    ));
    assert!(sent.is_empty());
    assert!(!model.subscription_rejected(
        ServerId(9),
        SessionId(30),
        "unknown Session",
        to(&mut sent)
    ));

    // Same authority: a rejection-recovery Bootstrap is a recovery and subscribes again, and
    // a plain visual resync Bootstrap is neither.
    {
        let mut same_authority = subscribed(7);
        assert!(same_authority.request_snapshot(|_| true));
        assert!(same_authority.subscription_rejected(ServerId(1), SessionId(3), "lag", |_| true));
        let recovered = same_authority.apply_bootstrap(bootstrap(3, 8)).unwrap();
        assert!(recovered.recovery);
        assert!(!recovered.authority_changed);
        let mut resubscribed = Vec::new();
        same_authority.subscribe(to(&mut resubscribed));
        assert_eq!(resubscribed.len(), 1, "it subscribes again");

        assert!(same_authority.subscribed(ServerId(1), SessionId(3), 8, |_| true));
        assert!(same_authority.request_snapshot(|_| true));
        let resynced = same_authority.apply_bootstrap(bootstrap(3, 9)).unwrap();
        assert!(!resynced.recovery);
        assert!(!resynced.authority_changed);
        same_authority.subscribe(to(&mut resubscribed));
        assert_eq!(resubscribed.len(), 1, "it is still subscribed");
    }

    let change = model.apply_bootstrap(bootstrap(30, 11)).unwrap();
    assert!(change.recovery);
    assert!(model.resync.is_none());
    model.subscribe(to(&mut sent));
    assert_eq!(
        sent.pop(),
        Some(ClientMessage::Subscribe {
            session_id: SessionId(30),
            after_sequence: 11,
        })
    );
}

#[test]
fn typed_snapshot_rejection_retargets_the_in_flight_resync() {
    let mut sent = Vec::new();
    let mut model = subscribed(7);
    assert!(model.request_snapshot(|_| true));

    assert!(model.snapshot_rejected(ServerId(1), SessionId(30), "unknown Session", to(&mut sent)));
    assert_eq!(sent, [snapshot_request(30)]);
    assert_eq!(model.resync, Some(SessionId(30)));
    assert_eq!(model.subscription, Subscription::None);
    assert!(!model.synchronized());
}

#[test]
fn session_events_apply_in_order_and_a_gap_asks_for_a_bootstrap() {
    let mut sent = Vec::new();
    let mut model = subscribed(7);
    let order = |model: &mut SessionModel, session, sequence, sent: &mut Vec<_>| {
        model.order_event(
            ServerId(1),
            SessionId(session),
            sequence,
            SessionEvent::Omitted,
            to(sent),
        )
    };

    assert!(matches!(
        order(&mut model, 4, 8, &mut sent),
        EventOrder::Stale
    ));
    assert!(matches!(
        order(&mut model, 3, 7, &mut sent),
        EventOrder::Stale
    ));
    let EventOrder::Next(next) = order(&mut model, 3, 8, &mut sent) else {
        panic!("the next event");
    };
    assert!(matches!(
        model.apply_event(next, None, to(&mut sent)),
        Ok(AppliedEvent::Omitted)
    ));
    assert_eq!(model.sequence(), 8);
    assert!(sent.is_empty());

    assert!(matches!(
        order(&mut model, 3, 10, &mut sent),
        EventOrder::Gap
    ));
    assert_eq!(model.sequence(), 8);
    assert_eq!(model.subscription, Subscription::None);
    assert_eq!(sent, [snapshot_request(3)]);
}

#[test]
fn a_dropped_active_subscription_requests_an_authoritative_bootstrap() {
    let mut sent = Vec::new();
    let mut model = subscribed(7);

    assert!(model.subscription_rejected(
        ServerId(1),
        SessionId(3),
        "client fell behind the reliable event stream",
        to(&mut sent)
    ));
    assert_eq!(sent, [snapshot_request(3)]);
    assert_eq!(model.subscription, Subscription::None);
}

#[test]
fn ordinary_runtime_bootstrap_keeps_subscription_baseline_and_attention() {
    let pane_id = PaneId::from_u64(1);
    let mut model = subscribed(7);
    assert!(model.request_snapshot(|_| true));

    let mut resync = bootstrap(3, 8);
    resync.terminals = vec![PaneTerminalSnapshot {
        pane_id,
        view: None,
        exited: false,
        title: None,
        attention: true,
        progress: None,
        command_running: false,
    }];
    let change = model.apply_bootstrap(resync).unwrap();

    assert!(!change.recovery);
    assert!(!change.authority_changed);
    assert_eq!(model.subscription, Subscription::Active);
    assert!(model.synchronized());
    assert!(model.attention().contains(&pane_id));
}

#[test]
fn lag_notice_during_a_visual_gap_resync_still_recovers() {
    let mut model = subscribed(7);
    // A revision gap already dropped the subscription and requested a snapshot.
    model.subscription = Subscription::None;
    assert!(model.request_snapshot(|_| true));
    assert!(model.subscription_rejected(ServerId(1), SessionId(3), "lag", |_| true));
    let change = model.apply_bootstrap(bootstrap(3, 8)).unwrap();
    assert!(change.recovery);
    assert!(!change.authority_changed);
    let mut sent = Vec::new();
    model.subscribe(to(&mut sent));
    assert_eq!(sent.len(), 1, "it subscribes again");
}

#[test]
fn a_message_from_a_newer_protocol_resynchronizes_once_then_disconnects() {
    let mut sent = Vec::new();
    let mut model = subscribed(7);
    let start = Instant::now();

    // An unknown event: one Bootstrap, and the subscription is renewed after it.
    assert_eq!(
        model.receive_unknown(UnknownMessage::Event { sequence: 8 }, start, to(&mut sent)),
        Some(true)
    );
    assert_eq!(sent.pop(), Some(snapshot_request(3)));
    assert_eq!(model.subscription, Subscription::None);

    // A second within the window ends the connection instead of looping.
    assert_eq!(
        model.receive_unknown(
            UnknownMessage::TerminalFrame,
            start + Duration::from_secs(1),
            to(&mut sent)
        ),
        None
    );

    // After the window, an unknown reply takes the stronger recovery.
    model.resync = None;
    let later = start + UNKNOWN_MESSAGE_WINDOW + Duration::from_secs(1);
    assert_eq!(
        model.receive_unknown(UnknownMessage::Reply, later, to(&mut sent)),
        Some(true)
    );
    assert!(model.recover_after_bootstrap);
    assert_eq!(sent.pop(), Some(snapshot_request(3)));
}

/// What the Server confirms must be where the replayed events left the cursor; anything
/// else was lost on the way.
#[test]
fn a_subscription_confirmed_at_another_cursor_asks_for_one_bootstrap() {
    let mut sent = Vec::new();
    let mut model = SessionModel::default();
    model.apply_bootstrap(bootstrap(3, 7)).unwrap();
    model.subscribe(|_| true);

    assert!(model.subscribed(ServerId(1), SessionId(3), 9, to(&mut sent)));
    assert_eq!(sent, [snapshot_request(3)]);
    assert_eq!(model.subscription, Subscription::None);
    assert!(
        !model.subscribed(ServerId(1), SessionId(3), 9, to(&mut sent)),
        "a confirmation nothing waits on changes nothing"
    );
    assert_eq!(sent.len(), 1);
}

#[test]
fn nothing_counts_as_asked_until_it_went() {
    let mut model = SessionModel::default();
    model.apply_bootstrap(bootstrap(3, 7)).unwrap();
    model.subscribe(|_| false);
    assert_eq!(model.subscription, Subscription::None);
    assert!(!model.request_snapshot(|_| false));
    assert!(model.resync.is_none());
}

/// A malformed structure leaves the cursor before it; the Pane in front takes no bell mark;
/// a Client that watches every Pane and has no view of one that exited missed it.
#[test]
fn events_apply_once_and_what_cannot_apply_stays_unapplied() {
    let mut sent = Vec::new();
    let mut model = subscribed(7);
    let duplicate = {
        let mut session = Session::new();
        session.create_workspace(std::env::temp_dir()).unwrap();
        let bytes = session.snapshot().to_bytes().unwrap();
        condr_core::SessionSnapshot::from_bytes(&[bytes.as_slice(), bytes.as_slice()].concat())
            .unwrap()
    };
    let EventOrder::Next(next) = model.order_event(
        ServerId(1),
        SessionId(3),
        8,
        SessionEvent::LayoutChanged {
            snapshot: duplicate,
            zoomed_panes: Vec::new(),
        },
        |_| true,
    ) else {
        panic!("the next event");
    };
    assert!(model.apply_event(next, None, |_| true).is_err());
    assert_eq!(model.sequence(), 7);

    let (front, other) = (PaneId::from_u64(1), PaneId::from_u64(2));
    for pane_id in [front, other] {
        let bell = SessionEvent::TerminalAttentionChanged {
            pane_id,
            attention: true,
        };
        let AppliedEvent::Attention { changed, .. } = apply(&mut model, bell, Some(front)) else {
            panic!("a bell");
        };
        assert_eq!(changed, pane_id == other);
    }
    assert_eq!(model.attention(), &[other].into());

    let EventOrder::Next(next) = model.order_event(
        ServerId(1),
        SessionId(3),
        10,
        SessionEvent::TerminalExited { pane_id: other },
        |_| true,
    ) else {
        panic!("the next event");
    };
    model.apply_event(next, None, to(&mut sent)).unwrap();
    assert_eq!(sent, [snapshot_request(3)]);
    assert!(model.exited().is_empty());
    assert_eq!(model.sequence(), 10);
}
