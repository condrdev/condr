use super::*;

impl RuntimeState {
    pub(super) fn zoomed_panes(&self) -> Vec<PaneId> {
        self.session
            .workspaces()
            .iter()
            .flat_map(|workspace| workspace.tabs())
            .filter_map(|tab| tab.zoomed_pane_id())
            .collect()
    }

    /// The event every structural change publishes: the new Snapshot and zoom state, so
    /// clients apply it in place rather than re-fetching a Bootstrap.
    pub(super) fn layout_changed_event(&self) -> SessionEvent {
        SessionEvent::LayoutChanged {
            snapshot: self.session.snapshot(),
            zoomed_panes: self.zoomed_panes(),
        }
    }

    pub(super) fn publish_background(&mut self, event: SessionEvent) {
        self.publish_event(event, None);
    }

    pub(super) fn publish_event(
        &mut self,
        event: SessionEvent,
        origin: Option<(u64, &ClientWriter)>,
    ) -> bool {
        self.sequence = self.sequence.saturating_add(1);
        self.events.push_back(SequencedEvent {
            sequence: self.sequence,
            event: event.clone(),
        });
        while self.events.len() > EVENT_HISTORY_LIMIT {
            self.events.pop_front();
        }
        let frame = |event| {
            frame_message(&ServerMessage::Event {
                server_id: self.server_id,
                session_id: self.session_id,
                sequence: self.sequence,
                event,
            })
            .expect("Session event must fit a protocol frame")
        };
        // A Task event reaches only the Clients that said `tasks`; every other one gets
        // `Omitted` under its sequence (ADR 0068).
        let omitted = event.is_task().then(|| frame(SessionEvent::Omitted));
        let data = frame(event);
        let task_clients = &self.task_clients;
        let data_for = |client_id: u64| match &omitted {
            Some(omitted) if !task_clients.contains(&client_id) => omitted.clone(),
            _ => data.clone(),
        };
        // The event is already committed; a lagged origin merely leaves the subscriber set
        // and recovers through its Bootstrap. Only a dead writer closes the connection.
        let origin_result =
            origin.map(|(client_id, writer)| writer.send_reliable(data_for(client_id)));
        let origin_lost = origin_result.is_some_and(|result| result.is_err());
        self.subscribers.retain(|client_id, subscriber| {
            if origin.is_some_and(|(origin_client_id, _)| *client_id == origin_client_id) {
                !origin_lost
            } else if subscriber.bootstrap_pending {
                subscriber.deferred_reliable.push_back(data_for(*client_id));
                true
            } else {
                subscriber
                    .writer
                    .send_reliable(data_for(*client_id))
                    .is_ok()
            }
        });
        origin_result == Some(Err(ReliableSendError::Disconnected))
    }

    /// Fans out the latest non-replayed clipboard state to every attached client.
    pub(super) fn broadcast_clipboard(&mut self, pane_id: PaneId, text: String) {
        let Ok(data) = frame_message(&ServerMessage::TerminalClipboard { pane_id, text }) else {
            return;
        };
        self.subscribers.retain(|_, subscriber| {
            if subscriber.bootstrap_pending {
                subscriber.deferred_clipboard = Some(data.clone());
                true
            } else {
                subscriber.writer.send_clipboard(data.clone()).is_ok()
            }
        });
    }

    pub(super) fn begin_bootstrap(&mut self, client_id: u64) {
        let Some(subscriber) = self.subscribers.get_mut(&client_id) else {
            return;
        };
        subscriber.writer.clear_render();
        // Clipboard state is neither in the Bootstrap nor in event history, so a copy that is
        // still unsent must survive the fence (ADR 0007); newer copies keep replacing it and
        // go out after the Bootstrap. Only lag recovery drops it (`resume_after_lag`).
        subscriber.pending_terminals.clear();
        subscriber.terminal_baselines.clear();
        subscriber.bootstrap_pending = true;
        subscriber.deferred_reliable.clear();
        subscriber.render_generation = subscriber.render_generation.wrapping_add(1);
    }

    pub(super) fn ensure_subscriber(&mut self, client_id: u64, writer: ClientWriter) -> bool {
        match self.subscribers.entry(client_id) {
            std::collections::hash_map::Entry::Occupied(_) => false,
            std::collections::hash_map::Entry::Vacant(entry) => {
                let watched = self.watched_terminals.get(&client_id);
                let pending_terminals = self
                    .terminals
                    .keys()
                    .filter(|pane_id| watched.is_none_or(|watched| watched.contains(pane_id)))
                    .copied()
                    .collect();
                entry.insert(ClientSubscriber {
                    writer,
                    terminal_baselines: std::collections::HashMap::new(),
                    pending_terminals,
                    render_generation: 1,
                    bootstrap_pending: false,
                    deferred_reliable: std::collections::VecDeque::new(),
                    deferred_clipboard: None,
                });
                true
            }
        }
    }

    pub(super) fn finish_bootstrap(
        &mut self,
        client_id: u64,
        framed: FramedBootstrap,
    ) -> Result<(), ReliableSendError> {
        let Some(subscriber) = self.subscribers.get_mut(&client_id) else {
            return Err(ReliableSendError::Disconnected);
        };
        subscriber.writer.clear_render();
        subscriber.terminal_baselines = framed.baselines.into_iter().collect();
        // A set that changed while this Bootstrap was on its way applies now (ADR 0041).
        if let Some(watched) = self.watched_terminals.get(&client_id) {
            reconcile_watched_terminals(subscriber, watched, &self.terminal_views);
        }
        subscriber.writer.send_reliable_batch(framed.frames)?;
        while let Some(data) = subscriber.deferred_reliable.pop_front() {
            subscriber.writer.send_reliable(data)?;
        }
        if let Some(data) = subscriber.deferred_clipboard.take() {
            subscriber.writer.send_clipboard(data)?;
        }
        subscriber.bootstrap_pending = false;
        subscriber.render_generation = subscriber.render_generation.wrapping_add(1);
        Ok(())
    }

    /// Replaces the Panes `client_id` wants frames for (ADR 0041). A subscriber in the
    /// middle of a Bootstrap takes the new set when that Bootstrap finishes.
    pub(super) fn watch_terminals(
        &mut self,
        client_id: u64,
        panes: std::collections::HashSet<PaneId>,
    ) {
        let watched = self.watched_terminals.entry(client_id).or_default();
        *watched = panes;
        if let Some(subscriber) = self.subscribers.get_mut(&client_id)
            && !subscriber.bootstrap_pending
        {
            reconcile_watched_terminals(subscriber, watched, &self.terminal_views);
        }
    }

    pub(super) fn abort_bootstrap(&mut self, client_id: u64) {
        if let Some(subscriber) = self.subscribers.get_mut(&client_id) {
            subscriber.bootstrap_pending = false;
            subscriber.deferred_reliable.clear();
            if let Some(data) = subscriber.deferred_clipboard.take() {
                let _ = subscriber.writer.send_clipboard(data);
            }
            subscriber.pending_terminals.clear();
            subscriber.render_generation = subscriber.render_generation.wrapping_add(1);
        }
    }
}

/// Fits a subscriber to its watched set: a Pane outside it is no longer marked and loses
/// its baseline, and a watched Pane without one is marked, so the next render carries a
/// full frame for it. A Pane that stays keeps its baseline (ADR 0041).
fn reconcile_watched_terminals(
    subscriber: &mut ClientSubscriber,
    watched: &std::collections::HashSet<PaneId>,
    views: &std::collections::HashMap<PaneId, LatestTerminalView>,
) {
    subscriber
        .pending_terminals
        .retain(|pane_id| watched.contains(pane_id));
    subscriber
        .terminal_baselines
        .retain(|pane_id, _| watched.contains(pane_id));
    for pane_id in watched {
        if views.contains_key(pane_id) && !subscriber.terminal_baselines.contains_key(pane_id) {
            subscriber.pending_terminals.insert(*pane_id);
        }
    }
    subscriber.render_generation = subscriber.render_generation.wrapping_add(1);
}

/// `Subscribe`: the events after the Client's cursor, then live ones. A Client that does not
/// take Tasks hears each Task event as `Omitted`, as `publish_event` tells it live. Says
/// whether the connection must close.
pub(super) fn subscribe(requester: &Requester, session_id: SessionId, after_sequence: u64) -> bool {
    let Requester {
        state,
        outbound,
        client_id,
        ..
    } = requester;
    let client_id = *client_id;
    let shared_state = &requester.state;
    let mut state = state.lock().or_abort();
    let (responses, should_subscribe) = {
        if session_id != state.session_id {
            (
                vec![ServerMessage::SubscriptionRejected {
                    server_id: state.server_id,
                    session_id: state.session_id,
                    reason: "unknown Session".into(),
                }],
                false,
            )
        } else if after_sequence > state.sequence {
            (
                vec![ServerMessage::SubscriptionRejected {
                    server_id: state.server_id,
                    session_id: state.session_id,
                    reason: "event cursor is ahead of the server".into(),
                }],
                false,
            )
        } else if state
            .events
            .front()
            .is_some_and(|event| after_sequence.saturating_add(1) < event.sequence)
        {
            (
                vec![ServerMessage::SubscriptionRejected {
                    server_id: state.server_id,
                    session_id: state.session_id,
                    reason: "event cursor expired".into(),
                }],
                false,
            )
        } else {
            let takes_tasks = state.task_clients.contains(&client_id);
            let mut responses = state
                .events
                .iter()
                .filter(|event| event.sequence > after_sequence)
                .map(|event| ServerMessage::Event {
                    server_id: state.server_id,
                    session_id: state.session_id,
                    sequence: event.sequence,
                    event: if event.event.is_task() && !takes_tasks {
                        SessionEvent::Omitted
                    } else {
                        event.event.clone()
                    },
                })
                .collect::<Vec<_>>();
            responses.push(ServerMessage::Subscribed {
                server_id: state.server_id,
                session_id: state.session_id,
                sequence: state.sequence,
            });
            (responses, true)
        }
    };
    if should_subscribe {
        state.ensure_subscriber(client_id, outbound.clone());
    } else if let Some(subscriber) = state.subscribers.remove(&client_id) {
        subscriber.writer.clear_render();
    }
    let queued = responses
        .into_iter()
        .try_for_each(|response| queue_response(outbound, response));
    if queued.is_err() {
        // Lagged or dead: either way this subscription did not reach the client.
        state.subscribers.remove(&client_id);
    }
    let should_flush = should_subscribe && queued.is_ok();
    drop(state);
    if should_flush {
        flush_terminal_render(shared_state, client_id);
    }
    queued == Err(ReliableSendError::Disconnected)
}
