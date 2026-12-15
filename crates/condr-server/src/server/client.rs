use super::*;

struct PeerRegistration {
    state: Arc<Mutex<RuntimeState>>,
    client_id: u64,
}

impl Drop for PeerRegistration {
    fn drop(&mut self) {
        self.state
            .lock()
            .or_abort()
            .tcp_peers
            .remove(&self.client_id);
    }
}

/// Dials the Peer-to-peer Device a local `Tunnel` names and splices the local socket onto
/// it, so the Client's next frame is the remote `Welcome` (ADR 0025). Any failure is one
/// `Error` to the local socket, which then closes.
fn tunnel(
    local: EndpointStream,
    state: &Arc<Mutex<RuntimeState>>,
    device: [u8; 32],
    invite: Option<[u8; 32]>,
) {
    let node = state.lock().or_abort().p2p.clone();
    let mut local = local;
    let Some(node) = node else {
        let _ = send_welcome(
            &mut local,
            state,
            Some(Refusal::TunnelFailed(
                "peer-to-peer is not available".into(),
            )),
        );
        return;
    };
    let device = crate::noise::PublicKey::from_bytes(device);
    let invite = invite.map(crate::noise::Secret::from_bytes);
    match node.dial(device, invite.as_ref()) {
        Ok(remote) => {
            if let Err(error) = crate::p2p::splice(local, remote) {
                tracing::debug!("tunnel ended: {error}");
            }
        }
        Err(error) => {
            tracing::warn!("tunnel dial failed: {error}");
            let _ = send_welcome(
                &mut local,
                state,
                Some(Refusal::TunnelFailed(error.to_string())),
            );
        }
    }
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

/// Dials the Device that Condr Cloud says holds a pairing code's `slot` (ADR 0098), as
/// [`tunnel`] does; a slot no Device holds is refused as such.
fn tunnel_slot(mut local: EndpointStream, state: &Arc<Mutex<RuntimeState>>, slot: &str) {
    let well_formed = slot.len() == 4
        && slot
            .bytes()
            .all(|symbol| condr_client::pairing::ALPHABET.contains(&symbol));
    let slots = state.lock().or_abort().slots.clone();
    let refusal = match slots {
        _ if !well_formed => Refusal::CodeUnknown,
        None => Refusal::TunnelFailed("Condr Cloud is not available".into()),
        Some(slots) => match slots.resolve(slot) {
            Ok(Some(device)) => return tunnel(local, state, *device.as_bytes(), None),
            Ok(None) => Refusal::CodeUnknown,
            Err(error) => {
                tracing::warn!("pairing code slot lookup failed: {error}");
                Refusal::TunnelFailed(format!("Condr Cloud could not be reached: {error}"))
            }
        },
    };
    let _ = send_welcome(&mut local, state, Some(refusal));
}

/// Logs when the connection's thread leaves `handle_client`, whichever way it leaves.
struct DisconnectLog;

impl Drop for DisconnectLog {
    fn drop(&mut self) {
        tracing::info!("disconnected");
    }
}

pub(super) fn handle_client(
    mut stream: EndpointStream,
    client_id: u64,
    state: Arc<Mutex<RuntimeState>>,
    stop: Arc<AtomicBool>,
    lifecycle: Arc<ServerLifecycle>,
) {
    // One of the two spans ADR 0019 allows: every line this connection logs carries it.
    let _client_span =
        tracing::info_span!("client", id = client_id, transport = stream.transport()).entered();
    if stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT)).is_err() {
        return;
    }
    // A pairing code's exchange over TCP opens with a zero-length record (ADR 0098).
    if let EndpointStream::Tcp(noise) = &stream
        && noise.opens_pairing().unwrap_or(false)
    {
        let mut socket = noise.socket();
        match condr_core::protocol::read_message::<_, ClientHandshake>(&mut socket) {
            Ok(ClientHandshake::Pairing(PairingStep::Spake(spake))) => {
                super::pairing::answer_code(&mut socket, &spake, &state);
            }
            Ok(_) | Err(_) => {
                tracing::warn!("refused: a zero-length record without a pairing code")
            }
        }
        return;
    }
    let (hello, streams) = loop {
        let message = match condr_core::protocol::read_message::<_, ClientHandshake>(&mut stream) {
            Ok(message) => message,
            Err(error) => {
                tracing::warn!("refused: invalid handshake frame: {error}");
                let _ = send_welcome(
                    &mut stream,
                    &state,
                    Some(Refusal::Malformed(error.to_string())),
                );
                return;
            }
        };
        // A Stream connection (ADR 0061) rather than a terminal one.
        let streams = matches!(message, ClientHandshake::Streams(_));
        match message {
            // A local Client asking its own Server to reach a Peer-to-peer Device (ADR 0025).
            // Only a local connection may tunnel, or any paired Device could hop through here.
            ClientHandshake::Tunnel { device, invite } => {
                if !matches!(stream, EndpointStream::Local(_)) {
                    tracing::warn!("refused: only a local connection may tunnel");
                    let _ = send_welcome(
                        &mut stream,
                        &state,
                        Some(Refusal::NotAuthorized(
                            "only a local connection may tunnel".into(),
                        )),
                    );
                    return;
                }
                tunnel(stream, &state, device, invite);
                return;
            }
            // The tunnel to the Device holding a pairing code's slot (ADR 0098), local only
            // for the same reason.
            ClientHandshake::TunnelSlot { slot } => {
                if !matches!(stream, EndpointStream::Local(_)) {
                    tracing::warn!("refused: only a local connection may tunnel");
                    let _ = send_welcome(
                        &mut stream,
                        &state,
                        Some(Refusal::NotAuthorized(
                            "only a local connection may tunnel".into(),
                        )),
                    );
                    return;
                }
                tunnel_slot(stream, &state, &slot);
                return;
            }
            // A pairing code's exchange over Peer-to-peer, in place of a Credential
            // (ADR 0098); it ends the connection whatever its outcome.
            ClientHandshake::Pairing(step) => {
                match step {
                    PairingStep::Spake(spake) if matches!(stream, EndpointStream::P2p(_)) => {
                        super::pairing::answer_code(&mut stream, &spake, &state);
                    }
                    _ => {
                        tracing::warn!("refused: unexpected pairing step");
                        let _ = send_welcome(
                            &mut stream,
                            &state,
                            Some(Refusal::Malformed("unexpected pairing step".into())),
                        );
                    }
                }
                return;
            }
            // An unknown Peer-to-peer Device redeems its invite before Hello (ADR 0026).
            ClientHandshake::Credential { invite } => {
                let outcome = match &stream {
                    // A Device paired already, over TCP or by an earlier attempt, needs no
                    // invite; the Client cannot know that, so the one it carries is ignored.
                    EndpointStream::P2p(peer) if peer.peer_authorized().unwrap_or(false) => Ok(()),
                    EndpointStream::P2p(peer) if peer.needs_credential().unwrap_or(false) => {
                        peer.present_invite(&crate::noise::Secret::from_bytes(invite))
                    }
                    _ => Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "unexpected credential",
                    )),
                };
                if let Err(error) = outcome {
                    tracing::warn!("refused: {error}");
                    let refusal = if error.kind() == io::ErrorKind::InvalidData {
                        Refusal::Malformed("unexpected credential".into())
                    } else {
                        Refusal::NotAuthorized("a valid invite is required".into())
                    };
                    let _ = send_welcome(&mut stream, &state, Some(refusal));
                    return;
                }
            }
            // A Stream connection (ADR 0061) is authorized exactly as a terminal one.
            ClientHandshake::Hello(hello) | ClientHandshake::Streams(hello) => {
                // An unknown Peer-to-peer Device that skipped the invite is refused here.
                let unproven = matches!(
                    &stream,
                    EndpointStream::P2p(peer) if peer.needs_credential().unwrap_or(true)
                );
                if unproven {
                    tracing::warn!("refused: not authorized");
                    let _ = send_welcome(
                        &mut stream,
                        &state,
                        Some(Refusal::NotAuthorized("a valid invite is required".into())),
                    );
                    return;
                }
                break (hello, streams);
            }
        }
    };

    // The protocol range (ADR 0028): each side names the oldest peer it works with, and
    // the Server refuses for both directions so it can log which side is behind.
    if hello.protocol < MIN_CLIENT_PROTOCOL || PROTOCOL_VERSION < hello.min_server_protocol {
        tracing::warn!(
            name = %hello.client_name,
            protocol = hello.protocol,
            min_server_protocol = hello.min_server_protocol,
            build = %hello.build,
            "refused: client protocol {} and server protocol {PROTOCOL_VERSION} are incompatible",
            hello.protocol
        );
        let _ = send_welcome(&mut stream, &state, Some(Refusal::IncompatibleProtocol));
        return;
    }

    // Reading Hello proved the peer held its invite, if it used one; record the device
    // before it learns anything about this Server.
    if let Err(error) = stream.complete_pairing(&hello.client_name) {
        tracing::warn!(name = %hello.client_name, "refused: pairing failed: {error}");
        let _ = send_welcome(
            &mut stream,
            &state,
            Some(Refusal::PairingFailed(error.to_string())),
        );
        return;
    }
    // A TCP peer stays addressable by its device key until it leaves, so revoking that
    // key can close the connection from another client's thread. The store is read again
    // under the same lock the revocation scan takes: a device revoked between its
    // handshake and this point is refused here, one revoked later is found in the table.
    let mut peer_registration = None;
    if let Some(peer_key) = stream.peer_key() {
        let Ok(peer) = stream.try_clone() else { return };
        let mut state_guard = state.lock().or_abort();
        match stream.peer_authorized() {
            Ok(true) => {
                state_guard.tcp_peers.insert(client_id, (peer_key, peer));
                peer_registration = Some(PeerRegistration {
                    state: Arc::clone(&state),
                    client_id,
                });
                drop(state_guard);
                // Best effort: a failed bookkeeping write must not cost the connection. A
                // Stream connection carries no push setting and records nothing.
                if !streams {
                    let _ = stream.record_peer_seen(&hello.client_name, hello.push);
                }
            }
            Ok(false) => {
                drop(state_guard);
                tracing::warn!(name = %hello.client_name, "refused: device revoked");
                let _ = send_welcome(&mut stream, &state, Some(Refusal::DeviceRevoked));
                return;
            }
            Err(error) => {
                drop(state_guard);
                tracing::warn!(name = %hello.client_name, "refused: authorization check failed: {error}");
                let _ = send_welcome(
                    &mut stream,
                    &state,
                    Some(Refusal::NotAuthorized(format!(
                        "authorization check failed: {error}"
                    ))),
                );
                return;
            }
        }
    }

    if send_welcome(&mut stream, &state, None).is_err() {
        return;
    }
    if streams {
        super::streams::serve(stream, &hello.client_name, Arc::clone(&state));
        return;
    }
    let (server_id, session_id) = {
        let mut state = state.lock().or_abort();
        if hello.tasks {
            state.task_clients.insert(client_id);
        }
        (state.server_id, state.session_id)
    };
    tracing::info!(name = %hello.client_name, build = %hello.build, "connected");
    if hello.build != condr_core::build_identity() {
        tracing::info!(
            name = %hello.client_name,
            client = %hello.build,
            server = condr_core::build_identity(),
            "client and server are different builds"
        );
    }
    // Declared after the span, so it drops (and logs) while the span is still entered.
    let _disconnect_log = DisconnectLog;
    let _ = stream.set_read_timeout(None);

    let mut writer_stream = match stream.try_clone() {
        Ok(stream) => stream,
        Err(_) => return,
    };
    let lag_notice = frame_message(&ServerMessage::SubscriptionRejected {
        server_id,
        session_id,
        reason: "client fell behind the reliable event stream".into(),
    })
    .expect("lag notice must fit a protocol frame");
    let (outbound, outbound_rx) = ClientWriter::channel_with_lag_notice(lag_notice);
    let writer_state = Arc::downgrade(&state);
    let writer = thread::spawn(move || {
        while let Some(item) = outbound_rx.recv() {
            let result = match item {
                ClientWriteItem::Reliable(data) => send_framed(&mut writer_stream, &data),
                ClientWriteItem::ReliableBatch(frames) => frames
                    .into_iter()
                    .try_for_each(|data| send_framed(&mut writer_stream, &data)),
                ClientWriteItem::ClosingReliable { data, delivered } => {
                    let result = send_framed(&mut writer_stream, &data);
                    let _ = delivered.send(result.is_ok());
                    break;
                }
                ClientWriteItem::Render { data, slot_drained } => {
                    if slot_drained && let Some(state) = writer_state.upgrade() {
                        flush_terminal_render(&state, client_id);
                    }
                    send_framed(&mut writer_stream, &data)
                }
            };
            if result.is_err() {
                break;
            }
        }
        outbound_rx.close();
    });

    // Buffered from here on: the handshake above read unbuffered so a Tunnel could take
    // the raw stream, and nothing hands it on after this point (ADR 0028).
    let mut stream = io::BufReader::new(stream);
    let layouts = ClientLayouts::new(
        client_id,
        Arc::clone(&state),
        Arc::clone(&lifecycle),
        outbound.clone(),
    );
    let mut stopping_server = false;
    loop {
        let message = match condr_core::protocol::read_message_with_limit::<_, ClientMessage>(
            &mut stream,
            condr_core::protocol::MAX_IMAGE_FRAME_SIZE,
        ) {
            // Only an image may use the large allowance; anything else that size is a fault.
            Ok((message, size)) if size <= message.frame_limit() => message,
            Ok((_, size)) => {
                let _ = queue_message(
                    &outbound,
                    ServerMessage::Error {
                        message: format!(
                            "invalid client frame: {size} bytes exceeds the {} byte limit",
                            condr_core::protocol::MAX_FRAME_SIZE
                        ),
                    },
                );
                break;
            }
            Err(error @ (FramingError::Oversized { .. } | FramingError::Codec(_))) => {
                let _ = queue_message(
                    &outbound,
                    ServerMessage::Error {
                        message: format!("invalid client frame: {error}"),
                    },
                );
                break;
            }
            Err(_) => break,
        };
        let should_close = match message {
            // A newer Client should not have sent it (ADR 0028); say so and go on.
            ClientMessage::Unknown => queue_message(
                &outbound,
                ServerMessage::Error {
                    message: condr_core::protocol::UNSUPPORTED_REQUEST.into(),
                },
            ),
            ClientMessage::SnapshotRequest { session_id } => layouts.snapshot(session_id),
            ClientMessage::OverviewRequest { session_id } => {
                let response = {
                    let state = state.lock().or_abort();
                    if session_id == state.session_id {
                        ServerMessage::Overview(SessionOverview {
                            server_id: state.server_id,
                            runtime_epoch: state.runtime_epoch,
                            session_id: state.session_id,
                            sequence: state.sequence,
                            snapshot: state.session.snapshot(),
                            terminals: state
                                .terminals
                                .keys()
                                .filter(|pane_id| !state.closing_terminals.contains(pane_id))
                                .map(|pane_id| PaneTerminalMetadata {
                                    pane_id: *pane_id,
                                    title: state.terminal_titles.get(pane_id).cloned(),
                                    exited: state.exited_terminals.contains(pane_id),
                                })
                                .collect(),
                            agents: state.pane_agent_snapshots(),
                            zoomed_panes: state.zoomed_panes(),
                        })
                    } else {
                        ServerMessage::Error {
                            message: "unknown Session".into(),
                        }
                    }
                };
                match response {
                    ServerMessage::Overview(overview) => match frame_overview_messages(overview) {
                        Ok(frames) => {
                            outbound.send_reliable_batch(frames)
                                == Err(ReliableSendError::Disconnected)
                        }
                        Err(error) => queue_message(
                            &outbound,
                            ServerMessage::Error {
                                message: format!("cannot encode Session overview: {error}"),
                            },
                        ),
                    },
                    response => queue_message(&outbound, response),
                }
            }
            ClientMessage::Subscribe {
                session_id,
                after_sequence,
            } => {
                // A subscriber is a window that stays: from now on it pings while idle,
                // and one that falls silent has gone without its transport noticing.
                let _ = stream
                    .get_ref()
                    .set_read_timeout(Some(SUBSCRIBER_READ_TIMEOUT));
                let shared_state = Arc::clone(&state);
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
                    .try_for_each(|response| queue_response(&outbound, response));
                if queued.is_err() {
                    // Lagged or dead: either way this subscription did not reach the client.
                    state.subscribers.remove(&client_id);
                }
                let should_flush = should_subscribe && queued.is_ok();
                drop(state);
                if should_flush {
                    flush_terminal_render(&shared_state, client_id);
                }
                queued == Err(ReliableSendError::Disconnected)
            }
            ClientMessage::Ping { server_id, nonce } => {
                let state = state.lock().or_abort();
                if server_id != state.server_id {
                    queue_message(
                        &outbound,
                        ServerMessage::Error {
                            message: "unknown Server".into(),
                        },
                    )
                } else {
                    queue_message(
                        &outbound,
                        ServerMessage::Pong {
                            server_id,
                            nonce,
                            sequence: state.sequence,
                        },
                    )
                }
            }
            ClientMessage::Layout {
                server_id,
                session_id,
                request_id,
                command,
            } => layouts.handle(server_id, session_id, request_id, command),
            ClientMessage::Terminal {
                server_id,
                session_id,
                pane_id,
                command,
            } => {
                let mut state = state.lock().or_abort();
                let is_copy = matches!(&command, TerminalCommand::Copy { .. });
                // Every Client may do everything: the last one to scroll or select sets it
                // for all, and sizes come from the window last focused (ADR 0036).
                let focus = match &command {
                    TerminalCommand::Focus(focused) => Some(*focused),
                    _ => None,
                };
                if server_id != state.server_id {
                    queue_message(
                        &outbound,
                        ServerMessage::Error {
                            message: "unknown Server".into(),
                        },
                    )
                } else if session_id != state.session_id {
                    queue_message(
                        &outbound,
                        ServerMessage::Error {
                            message: "unknown Session".into(),
                        },
                    )
                } else if lifecycle.is_stopping() {
                    queue_message(
                        &outbound,
                        ServerMessage::Error {
                            message: "Server is stopping".into(),
                        },
                    )
                } else if state.session.pane(pane_id).is_none() {
                    // A focus change for a Pane that is already gone is not a fault: the
                    // client tells us it stopped looking at a Tab it just closed, and the
                    // close event has simply not reached it yet.
                    if focus.is_some() {
                        false
                    } else {
                        queue_message(
                            &outbound,
                            ServerMessage::Error {
                                message: "unknown Pane".into(),
                            },
                        )
                    }
                } else if state.exited_terminals.contains(&pane_id) && focus.is_none() {
                    queue_message(
                        &outbound,
                        ServerMessage::Error {
                            message: "terminal has exited".into(),
                        },
                    )
                } else if state.closing_terminals.contains(&pane_id) && focus.is_none() {
                    queue_message(
                        &outbound,
                        ServerMessage::Error {
                            message: "terminal is closing".into(),
                        },
                    )
                } else {
                    let unavailable = state.exited_terminals.contains(&pane_id)
                        || state.closing_terminals.contains(&pane_id);
                    let result = if !unavailable && !state.terminals.contains_key(&pane_id) {
                        Err(io::Error::new(io::ErrorKind::NotFound, "unknown Pane"))
                    } else {
                        let heard = match &command {
                            TerminalCommand::Focus(focused) => {
                                state.record_terminal_focus(pane_id, client_id, *focused)
                            }
                            TerminalCommand::Resize(_) => {
                                state.sizing_client.is_none_or(|sizing| sizing == client_id)
                            }
                            _ => true,
                        };
                        if unavailable || !heard {
                            Ok(None)
                        } else {
                            if matches!(&command, TerminalCommand::Mouse(_)) {
                                state.mouse_client = Some(client_id);
                            }
                            state.terminals[&pane_id].execute(command)
                        }
                    };
                    match result {
                        Ok(text) if is_copy => queue_message(
                            &outbound,
                            ServerMessage::TerminalCopied { pane_id, text },
                        ),
                        Ok(_) => false,
                        Err(error) => queue_message(
                            &outbound,
                            ServerMessage::Error {
                                message: error.to_string(),
                            },
                        ),
                    }
                }
            }
            ClientMessage::PasteImage {
                server_id,
                session_id,
                pane_id,
                format,
                bytes,
            } => {
                let _operation = lifecycle.begin_operation();
                // Validate, write the file with the lock released, validate again: a Pane
                // can close while a 16 MiB image is being written, and the bytes must not
                // end up in whatever took its place.
                let target = |state: &RuntimeState| -> Result<(), &'static str> {
                    if server_id != state.server_id {
                        Err("unknown Server")
                    } else if session_id != state.session_id {
                        Err("unknown Session")
                    } else if lifecycle.is_stopping() {
                        Err("Server is stopping")
                    } else if state.session.pane(pane_id).is_none()
                        || !state.terminals.contains_key(&pane_id)
                    {
                        Err("unknown Pane")
                    } else if state.exited_terminals.contains(&pane_id) {
                        Err("terminal has exited")
                    } else if state.closing_terminals.contains(&pane_id) {
                        Err("terminal is closing")
                    } else {
                        Ok(())
                    }
                };
                let checked = {
                    let state = state.lock().or_abort();
                    target(&state)
                        .map(|()| state.terminal_instances.get(&pane_id).copied())
                        .map_err(str::to_owned)
                };
                let result = checked
                    .and_then(|instance_id| {
                        if bytes.len() > condr_core::protocol::MAX_CLIPBOARD_IMAGE_BYTES {
                            Err("image exceeds 16 MiB".to_owned())
                        } else {
                            Ok(instance_id)
                        }
                    })
                    .and_then(|instance_id| {
                        clipboard_image::stage(client_id, format, &bytes)
                            .map(|path| (path, instance_id))
                            .map_err(|error| format!("could not stage image: {error}"))
                    })
                    .and_then(|(path, instance_id)| {
                        let mut state = state.lock().or_abort();
                        let pasted = target(&state).map_err(str::to_owned).and_then(|()| {
                            if state.terminal_instances.get(&pane_id).copied() != instance_id {
                                return Err("terminal changed during image upload".to_owned());
                            }
                            state.terminals[&pane_id]
                                .execute(TerminalCommand::Paste(
                                    path.to_string_lossy().into_owned(),
                                ))
                                .map(|_| ())
                                .map_err(|error| error.to_string())
                        });
                        match pasted {
                            Ok(()) => {
                                state.staged_images.entry(client_id).or_default().push(path);
                                Ok(())
                            }
                            Err(message) => {
                                clipboard_image::remove([path]);
                                Err(message)
                            }
                        }
                    });
                match result {
                    Ok(()) => false,
                    Err(message) => queue_message(&outbound, ServerMessage::Error { message }),
                }
            }
            ClientMessage::ReadPane {
                server_id,
                session_id,
                pane_id,
                lines,
            } => {
                let state = state.lock().or_abort();
                let error = if server_id != state.server_id {
                    Some("unknown Server")
                } else if session_id != state.session_id {
                    Some("unknown Session")
                } else if !state.terminals.contains_key(&pane_id) {
                    Some("unknown Pane")
                } else {
                    None
                };
                match error {
                    Some(message) => queue_message(
                        &outbound,
                        ServerMessage::Error {
                            message: message.into(),
                        },
                    ),
                    None => {
                        let text = state.terminals[&pane_id].recent_text(lines as usize);
                        drop(state);
                        queue_message(&outbound, ServerMessage::PaneText { pane_id, text })
                    }
                }
            }
            ClientMessage::GitDiff {
                server_id,
                session_id,
                request_id,
                workspace_id,
                path,
                against,
                full_context,
                commit,
            } => {
                let repository = if commit.is_some() {
                    // A commit's own changes name a renamed file's old path.
                    workspace_root(&state, server_id, session_id, workspace_id)
                        .and_then(|_| {
                            repository_holding(&state, workspace_id, &path)
                                .ok_or_else(|| NOT_IN_REPOSITORY.to_string())
                        })
                        .map(|repository| (repository, None, None))
                } else {
                    compared_side(&state, server_id, session_id, workspace_id, &path, against)
                };
                // The diff reads blobs and files, never under the state lock, and a whole
                // large file takes a while: off this loop, which also carries the Client's
                // terminal input (ADR 0046).
                let outbound = outbound.clone();
                thread::spawn(move || {
                    let result = answer_or_fail(
                        || {
                            repository.and_then(|(repository, old_path, base)| {
                                match &commit {
                                    Some(commit) => {
                                        repository.commit_file_diff(commit, &path, full_context)
                                    }
                                    None => repository.file_diff(
                                        &path,
                                        old_path.as_deref(),
                                        base.as_ref(),
                                        full_context,
                                    ),
                                }
                                .map_err(|error| error.to_string())
                            })
                        },
                        Err,
                    );
                    queue_message(
                        &outbound,
                        ServerMessage::GitDiff {
                            request_id,
                            workspace_id,
                            path,
                            result,
                        },
                    )
                });
                false
            }
            ClientMessage::GitOldFile {
                server_id,
                session_id,
                request_id,
                workspace_id,
                path,
                against,
            } => {
                let repository =
                    compared_side(&state, server_id, session_id, workspace_id, &path, against);
                // A blob read and a checkout's filters: off this loop, as `GitDiff` (ADR 0050).
                let outbound = outbound.clone();
                thread::spawn(move || {
                    let result = answer_or_fail(
                        || {
                            repository.and_then(|(repository, old_path, base)| {
                                repository
                                    .old_file(&path, old_path.as_deref(), base.as_ref())
                                    .map_err(|error| error.to_string())
                            })
                        },
                        Err,
                    );
                    queue_message(
                        &outbound,
                        ServerMessage::GitOldFile {
                            request_id,
                            workspace_id,
                            path,
                            result,
                        },
                    )
                });
                false
            }
            ClientMessage::GitLog {
                server_id,
                session_id,
                request_id,
                workspace_id,
                from,
                start,
                filter,
                skip,
                limit,
                repository,
            } => {
                // A long history walks for a while: off this loop (ADR 0046).
                let repository =
                    workspace_repository(&state, server_id, session_id, workspace_id, &repository);
                let outbound = outbound.clone();
                #[cfg(test)]
                let state = Arc::clone(&state);
                thread::spawn(move || {
                    let limit = limit.min(MAX_LOG_PAGE);
                    let result = answer_or_fail(
                        || {
                            #[cfg(test)]
                            RuntimeState::panic_if_injected(
                                &state,
                                "git-log",
                                workspace_id.as_u64(),
                            );
                            repository.and_then(|repository| {
                                repository
                                    .log(&from, &start, &filter, skip, limit)
                                    .map_err(|error| error.to_string())
                            })
                        },
                        Err,
                    );
                    queue_message(
                        &outbound,
                        ServerMessage::GitLog {
                            request_id,
                            workspace_id,
                            result,
                        },
                    )
                });
                false
            }
            ClientMessage::GitCommit {
                server_id,
                session_id,
                request_id,
                workspace_id,
                commit,
                repository,
            } => {
                // Up to a thousand files to count: off this loop (ADR 0046).
                let repository =
                    workspace_repository(&state, server_id, session_id, workspace_id, &repository);
                let outbound = outbound.clone();
                thread::spawn(move || {
                    let result = answer_or_fail(
                        || {
                            repository.and_then(|repository| {
                                repository
                                    .commit(&commit)
                                    .map_err(|error| error.to_string())
                            })
                        },
                        Err,
                    );
                    queue_message(
                        &outbound,
                        ServerMessage::GitCommit {
                            request_id,
                            workspace_id,
                            commit,
                            result,
                        },
                    )
                });
                false
            }
            ClientMessage::WorktreeSetupStatus {
                server_id,
                session_id,
                request_id,
                workspace_id,
            } => {
                let status = {
                    let state = state.lock().or_abort();
                    (state.server_id == server_id && state.session_id == session_id)
                        .then(|| state.worktree_setup_status(workspace_id))
                        .flatten()
                };
                queue_message(
                    &outbound,
                    ServerMessage::WorktreeSetupStatus {
                        request_id,
                        workspace_id,
                        status,
                    },
                )
            }
            ClientMessage::WorktreeRemoval {
                server_id,
                session_id,
                request_id,
                workspace_id,
            } => {
                // Git status and a file read, off this loop (ADR 0085).
                let planned = {
                    let state = state.lock().or_abort();
                    checked_workspace(&state, server_id, session_id, workspace_id).and_then(
                        |workspace| {
                            let association = workspace
                                .worktree()
                                .filter(|association| association.is_managed())
                                .ok_or_else(|| {
                                    "Condr can only remove worktrees it created".to_string()
                                })?;
                            Ok((
                                workspace.root_directory().to_path_buf(),
                                association.parent_root_directory().to_path_buf(),
                                association.base_branch().map(str::to_owned),
                                state.approvals.clone(),
                            ))
                        },
                    )
                };
                let outbound = outbound.clone();
                thread::spawn(move || {
                    let result = answer_or_fail(
                        || {
                            let (root, parent_root, base, approvals) = planned?;
                            removal_preview(&root, &parent_root, base.as_deref(), &approvals)
                        },
                        Err,
                    );
                    queue_message(
                        &outbound,
                        ServerMessage::WorktreeRemoval {
                            request_id,
                            workspace_id,
                            result,
                        },
                    )
                });
                false
            }
            ClientMessage::RepositorySettings {
                server_id,
                session_id,
                request_id,
                workspace_id,
            } => {
                // The files are read off this loop, as a listing is (ADR 0084).
                let root = repository_root(&state, server_id, session_id, workspace_id);
                let (state, outbound) = (Arc::clone(&state), outbound.clone());
                thread::spawn(move || {
                    let _files = REPOSITORY_FILES.lock().or_abort();
                    let result = answer_or_fail(
                        || repository_settings(&state, &condr_core::commands_root(&root?)),
                        Err,
                    );
                    queue_message(
                        &outbound,
                        ServerMessage::RepositorySettings {
                            request_id,
                            workspace_id,
                            result,
                        },
                    )
                });
                false
            }
            ClientMessage::SaveRepositorySettings {
                server_id,
                session_id,
                request_id,
                workspace_id,
                setup,
                teardown,
                include,
            } => {
                // Shutdown waits for a save, so the approvals it records are kept (ADR 0053).
                let operation = lifecycle.begin_operation();
                let root = repository_root(&state, server_id, session_id, workspace_id);
                let (state, outbound) = (Arc::clone(&state), outbound.clone());
                thread::spawn(move || {
                    let _files = REPOSITORY_FILES.lock().or_abort();
                    let result = answer_or_fail(
                        || {
                            let _operation = operation.ok_or(SERVER_STOPPING)?;
                            let root = condr_core::commands_root(&root?);
                            save_repository_settings(
                                &state,
                                &root,
                                setup.as_deref(),
                                teardown.as_deref(),
                                include.as_deref().unwrap_or_default(),
                            )?;
                            repository_settings(&state, &root)
                        },
                        Err,
                    );
                    queue_message(
                        &outbound,
                        ServerMessage::RepositorySettings {
                            request_id,
                            workspace_id,
                            result,
                        },
                    )
                });
                false
            }
            ClientMessage::SaveRunConfigurations {
                server_id,
                session_id,
                request_id,
                workspace_id,
                configurations,
                renamed,
            } => {
                // As `SaveRepositorySettings`.
                let operation = lifecycle.begin_operation();
                let root = repository_root(&state, server_id, session_id, workspace_id);
                let (state, outbound) = (Arc::clone(&state), outbound.clone());
                thread::spawn(move || {
                    let _files = REPOSITORY_FILES.lock().or_abort();
                    let result = answer_or_fail(
                        || {
                            let _operation = operation.ok_or(SERVER_STOPPING)?;
                            let root = condr_core::commands_root(&root?);
                            save_run_configurations(&state, &root, &configurations, &renamed)?;
                            repository_settings(&state, &root)
                        },
                        Err,
                    );
                    queue_message(
                        &outbound,
                        ServerMessage::RepositorySettings {
                            request_id,
                            workspace_id,
                            result,
                        },
                    )
                });
                false
            }
            ClientMessage::GitBranches {
                server_id,
                session_id,
                request_id,
                workspace_id,
                fetch,
                start,
            } => {
                // A fetch waits on the network: off this loop (ADR 0083).
                let repository = workspace_repository(
                    &state,
                    server_id,
                    session_id,
                    workspace_id,
                    &RelativePathBuf::new(),
                );
                let outbound = outbound.clone();
                thread::spawn(move || {
                    let result = answer_or_fail(
                        || {
                            let repository = repository?;
                            let fetch_error = fetch
                                .then(|| repository.fetch(start.as_deref()).err())
                                .flatten()
                                .map(|error| error.to_string());
                            let mut branches =
                                repository.branches().map_err(|error| error.to_string())?;
                            branches.fetch_error = fetch_error;
                            Ok(branches)
                        },
                        Err,
                    );
                    queue_message(
                        &outbound,
                        ServerMessage::GitBranches {
                            request_id,
                            workspace_id,
                            result,
                        },
                    )
                });
                false
            }
            ClientMessage::GitCommitBranches {
                server_id,
                session_id,
                request_id,
                workspace_id,
                commit,
                repository,
            } => {
                // One merge base per branch: off this loop (ADR 0079).
                let repository =
                    workspace_repository(&state, server_id, session_id, workspace_id, &repository);
                let outbound = outbound.clone();
                thread::spawn(move || {
                    let result = answer_or_fail(
                        || {
                            repository.and_then(|repository| {
                                repository
                                    .commit_branches(&commit)
                                    .map_err(|error| error.to_string())
                            })
                        },
                        Err,
                    );
                    queue_message(
                        &outbound,
                        ServerMessage::GitCommitBranches {
                            request_id,
                            workspace_id,
                            commit,
                            result,
                        },
                    )
                });
                false
            }
            ClientMessage::ListDirectory {
                server_id,
                session_id,
                request_id,
                workspace_id,
                path,
            } => {
                // The listing reads the disk, which may be a slow mount: never under the state
                // lock, nor on this loop, which also carries the Client's terminal input. The
                // ignore rules are those of the repository the directory is in, if any (ADR
                // 0073).
                let repository = repository_holding(&state, workspace_id, &path);
                let root = workspace_root(&state, server_id, session_id, workspace_id);
                let outbound = outbound.clone();
                #[cfg(test)]
                let state = Arc::clone(&state);
                thread::spawn(move || {
                    let result = answer_or_fail(
                        || {
                            #[cfg(test)]
                            RuntimeState::panic_if_injected(
                                &state,
                                "list-directory",
                                workspace_id.as_u64(),
                            );
                            let mut listing = condr_core::list_directory(&root?, &path)?;
                            if let Some(repository) = repository {
                                repository.mark_ignored(&path, &mut listing);
                            }
                            Ok(listing)
                        },
                        Err,
                    );
                    queue_message(
                        &outbound,
                        ServerMessage::Directory {
                            request_id,
                            workspace_id,
                            path,
                            result,
                        },
                    )
                });
                false
            }
            ClientMessage::ReadFile {
                server_id,
                session_id,
                request_id,
                workspace_id,
                path,
            } => {
                // As a listing.
                let root = workspace_root(&state, server_id, session_id, workspace_id);
                let outbound = outbound.clone();
                #[cfg(test)]
                let state = Arc::clone(&state);
                thread::spawn(move || {
                    let result = answer_or_fail(
                        || {
                            #[cfg(test)]
                            RuntimeState::panic_if_injected(
                                &state,
                                "read-file",
                                workspace_id.as_u64(),
                            );
                            condr_core::read_file(&root?, &path)
                        },
                        Err,
                    );
                    queue_message(
                        &outbound,
                        ServerMessage::FileContent {
                            request_id,
                            workspace_id,
                            path,
                            result,
                        },
                    )
                });
                false
            }
            ClientMessage::MutateFile {
                server_id,
                session_id,
                request_id,
                workspace_id,
                mutation,
            } => {
                // A recursive delete or a slow mount can take long: off this loop, which
                // also carries the Client's terminal input (ADR 0045). Shutdown waits for it,
                // so a rename it records reaches the Snapshot (ADR 0053).
                let operation = lifecycle.begin_operation();
                let state = Arc::clone(&state);
                let outbound = outbound.clone();
                thread::spawn(move || {
                    let result = answer_or_fail(
                        || match (
                            &operation,
                            workspace_root(&state, server_id, session_id, workspace_id),
                        ) {
                            (None, _) => FileMutationResult::Failed(SERVER_STOPPING.into()),
                            (Some(_), Ok(root)) => {
                                let result = condr_core::mutate_file(&root, &mutation);
                                files_mutated(&state, workspace_id, &mutation, &result);
                                result
                            }
                            (Some(_), Err(error)) => FileMutationResult::Failed(error),
                        },
                        FileMutationResult::Failed,
                    );
                    queue_message(
                        &outbound,
                        ServerMessage::FileMutated {
                            request_id,
                            workspace_id,
                            result,
                        },
                    )
                });
                false
            }
            ClientMessage::RefreshWorkspace {
                server_id,
                session_id,
                workspace_id,
            } => match refresh_workspace(&state, server_id, session_id, workspace_id) {
                Ok(()) => false,
                Err(message) => queue_message(&outbound, ServerMessage::Error { message }),
            },
            ClientMessage::BrowseDirectory { request_id, path } => {
                // Any path may be a slow or hung mount, so it is read off this loop, which
                // also carries the Client's terminal input.
                let outbound = outbound.clone();
                thread::spawn(move || {
                    queue_message(
                        &outbound,
                        ServerMessage::BrowsedDirectory {
                            request_id,
                            result: answer_or_fail(|| condr_core::browse_directory(&path), Err),
                        },
                    )
                });
                false
            }
            ClientMessage::Agent {
                server_id,
                session_id,
                command: condr_core::protocol::AgentCommand::Hooks { agent, action },
            } => {
                agents::handle_hooks(
                    &state, &lifecycle, &outbound, server_id, session_id, agent, action,
                );
                false
            }
            ClientMessage::Agent {
                server_id,
                session_id,
                command,
            } => {
                let answer = outbound.clone();
                let (state, lifecycle, outbound) =
                    (Arc::clone(&state), Arc::clone(&lifecycle), outbound.clone());
                let start = matches!(command, condr_core::protocol::AgentCommand::Start { .. });
                let request = move || {
                    agent_request(
                        &state, &lifecycle, &outbound, client_id, server_id, session_id, command,
                    )
                };
                // A start may wait for a fresh shell's first prompt, which this loop must not
                // (ADR 0059).
                if start {
                    thread::spawn(move || {
                        answer_or_fail(request, |message| {
                            queue_message(
                                &answer,
                                ServerMessage::AgentResult {
                                    result: Err(condr_core::protocol::AgentError {
                                        code: "internal_error".into(),
                                        message,
                                    }),
                                },
                            );
                        });
                    });
                } else {
                    request();
                }
                false
            }
            ClientMessage::SetServerSettings { server_id, setting } => set_server_setting(
                &state,
                server_id,
                setting,
                stream.get_ref().may_administer(),
                client_id,
                &outbound,
            ),
            ClientMessage::StopServer { server_id } => {
                let known_server = state.lock().or_abort().server_id;
                // A paired Device that stopped the Server could not start it again.
                if !stream.get_ref().may_administer() {
                    queue_message(
                        &outbound,
                        ServerMessage::Error {
                            message: "only a local or SSH connection may stop the Server".into(),
                        },
                    )
                } else if server_id != known_server {
                    queue_message(
                        &outbound,
                        ServerMessage::Error {
                            message: "unknown Server".into(),
                        },
                    )
                } else {
                    lifecycle.begin_stop();
                    if let Ok(data) = frame_message(&ServerMessage::ServerStopping)
                        && let Ok(receipt) = outbound.send_closing_reliable(data)
                    {
                        let _ = receipt.wait(STOP_ACK_TIMEOUT);
                    }
                    stopping_server = true;
                    true
                }
            }
            ClientMessage::ServerAdmin { server_id, command } => {
                if matches!(command, ServerAdminCommand::Invite)
                    && state.lock().or_abort().server_id == server_id
                {
                    // Registering the code with Condr Cloud may take seconds (ADR 0098): off
                    // this loop, which also carries the Client's terminal input.
                    let (state, outbound) = (Arc::clone(&state), outbound.clone());
                    thread::spawn(move || {
                        let response = answer_or_fail(
                            || admin_answer(server_admin(&state, command)),
                            |message| ServerMessage::Error { message },
                        );
                        queue_message(&outbound, response);
                    });
                    false
                } else {
                    let restart = matches!(command, ServerAdminCommand::Restart);
                    // A paired Device could otherwise cut its own connection (ADR 0038).
                    let reachability = matches!(
                        command,
                        ServerAdminCommand::SaveListen { .. }
                            | ServerAdminCommand::SaveP2p { .. }
                            | ServerAdminCommand::Restart
                    );
                    let response = if reachability && !stream.get_ref().may_administer() {
                        ServerMessage::Error {
                            message: "only a local or SSH connection may change how other devices \
                                  reach this one"
                                .into(),
                        }
                    } else if let ServerAdminCommand::Revoke { key } = &command
                        && stream
                            .get_ref()
                            .peer_key()
                            .is_some_and(|own| own.matches_prefix(key))
                    {
                        ServerMessage::Error {
                            message: "a device cannot revoke itself".into(),
                        }
                    } else if state.lock().or_abort().server_id != server_id {
                        ServerMessage::Error {
                            message: "unknown Server".into(),
                        }
                    } else if restart {
                        // Not `current_exe()`: after an update replaced the binary, Linux
                        // reports it as `condr (deleted)`; the lookup finds the replacement.
                        match super::local::resolve_server_executable().and_then(|exe| {
                            let mut command = std::process::Command::new(exe);
                            command
                                .args(["server", "restart"])
                                .stdin(std::process::Stdio::null());
                            // The Server runs without a console; a console child would
                            // otherwise pop up a terminal window on the user's desktop.
                            #[cfg(windows)]
                            {
                                use std::os::windows::process::CommandExt as _;
                                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                                command.creation_flags(CREATE_NO_WINDOW);
                            }
                            command.spawn().map(|_| ())
                        }) {
                            Ok(()) => {
                                lifecycle.begin_stop();
                                stopping_server = true;
                                ServerMessage::ServerStopping
                            }
                            Err(error) => ServerMessage::Error {
                                message: format!("failed to start Server restart: {error}"),
                            },
                        }
                    } else {
                        admin_answer(server_admin(&state, command))
                    };
                    queue_message(&outbound, response)
                }
            }
            ClientMessage::WatchTerminals { panes } => {
                state.lock().or_abort().watch_terminals(client_id, panes);
                flush_terminal_render(&state, client_id);
                false
            }
            ClientMessage::TerminalColors(colors) => {
                state.lock().or_abort().set_terminal_colors(colors);
                false
            }
            ClientMessage::Task {
                server_id,
                request_id,
                command,
            } => tasks::handle_task_request(
                &state, &lifecycle, &layouts, &outbound, server_id, request_id, command,
            ),
            ClientMessage::Team {
                server_id,
                request_id,
                command,
            } => teams::handle_team_request(
                &state, &lifecycle, &outbound, server_id, request_id, command,
            ),
            ClientMessage::WatchTeamLog { workspaces } => {
                state
                    .lock()
                    .or_abort()
                    .watch_team_logs(client_id, workspaces.into_iter().collect());
                false
            }
            ClientMessage::Detach => true,
        };
        if should_close {
            break;
        }
    }

    let mut state = state.lock().or_abort();
    state.agent_control.waiters.remove(&client_id);
    state.subscribers.remove(&client_id);
    state.watched_terminals.remove(&client_id);
    state.task_clients.remove(&client_id);
    state.watched_team_logs.remove(&client_id);
    if let Some(staged) = state.staged_images.remove(&client_id) {
        clipboard_image::remove(staged);
    }
    state.release_client_terminal_state(client_id);
    drop(state);
    drop(peer_registration);
    if stopping_server {
        stop.store(true, Ordering::Release);
    }
    drop(layouts);
    drop(outbound);
    let _ = writer.join();
}

/// The Root Directory a Files request reads under, or why it cannot; takes and releases
/// the state lock so the disk is read outside it.
/// The largest Git History page a Client may ask for; the wire refuses more (ADR 0046).
const MAX_LOG_PAGE: u32 = 1000;

/// Answers one `AgentCommand`. A start first waits, up to its own timeout, for a fresh
/// Pane's shell to reach its first prompt (ADR 0059).
fn agent_request(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &ServerLifecycle,
    outbound: &ClientWriter,
    client_id: u64,
    server_id: ServerId,
    session_id: SessionId,
    command: condr_core::protocol::AgentCommand,
) {
    #[cfg(test)]
    if let condr_core::protocol::AgentCommand::Start { pane_id, .. } = &command {
        RuntimeState::panic_if_injected(state, "agent-start", pane_id.as_u64());
    }
    let installations = if matches!(
        command,
        condr_core::protocol::AgentCommand::Available
            | condr_core::protocol::AgentCommand::Start { .. }
    ) {
        condr_core::agent_discovery::discover()
    } else {
        Vec::new()
    };
    let launch = if let condr_core::protocol::AgentCommand::Start {
        pane_id,
        kind,
        ref args,
        timeout_ms,
        ..
    } = command
    {
        let waited_until = Instant::now() + Duration::from_millis(timeout_ms.min(300_000));
        let probe = loop {
            let probe = {
                let state = state.lock().or_abort();
                state.terminal_instances.get(&pane_id).copied().zip(
                    state
                        .terminals
                        .get(&pane_id)
                        .map(TerminalRuntime::launch_probe),
                )
            };
            match &probe {
                Some((_, launch))
                    if launch.readiness() == ShellReadiness::Starting
                        && Instant::now() < waited_until =>
                {
                    thread::sleep(PROMPT_POLL_INTERVAL);
                }
                _ => break probe,
            }
        };
        probe.and_then(|(instance, probe)| {
            installations
                .iter()
                .find(|installation| installation.kind == kind)
                .map(|installation| (instance, probe.command(installation, args)))
        })
    } else {
        None
    };
    let mut state = state.lock().or_abort();
    if server_id != state.server_id || session_id != state.session_id || lifecycle.is_stopping() {
        queue_message(
            outbound,
            ServerMessage::AgentResult {
                result: Err(condr_core::protocol::AgentError {
                    code: "invalid_agent_request".into(),
                    message: "unknown Server/Session or Server is stopping".into(),
                }),
            },
        );
    } else {
        state.handle_agent(client_id, outbound, command, installations, launch);
    }
}

const SERVER_STOPPING: &str = "the Server is stopping";

const NOT_IN_REPOSITORY: &str = "the path is not in a Git repository of the Workspace";

/// The repository of a Workspace that holds `path`, relative to the Root (ADR 0073).
fn repository_holding(
    state: &Arc<Mutex<RuntimeState>>,
    workspace_id: WorkspaceId,
    path: &relative_path::RelativePath,
) -> Option<GitRepository> {
    holding(&state.lock().or_abort(), workspace_id, path).map(|git| git.repository.clone())
}

fn holding<'a>(
    state: &'a RuntimeState,
    workspace_id: WorkspaceId,
    path: &relative_path::RelativePath,
) -> Option<&'a RepositoryGit> {
    state
        .workspace_git
        .get(&workspace_id)?
        .iter()
        .find(|git| git.repository.to_repository(path).is_some())
}

/// What a working-tree diff of `path` compares with: the repository, where `against`'s side
/// has a renamed file, and the base when `against` names one (ADR 0034).
fn compared_side(
    state: &Arc<Mutex<RuntimeState>>,
    server_id: ServerId,
    session_id: SessionId,
    workspace_id: WorkspaceId,
    path: &relative_path::RelativePath,
    against: DiffBase,
) -> Result<
    (
        GitRepository,
        Option<RelativePathBuf>,
        Option<condr_core::GitBase>,
    ),
    String,
> {
    // One lock: a Workspace closed in between is "unknown", not "not in a repository".
    let state = state.lock().or_abort();
    checked_root(&state, server_id, session_id, workspace_id)?;
    let git = holding(&state, workspace_id, path).ok_or_else(|| NOT_IN_REPOSITORY.to_string())?;
    let (changes, base) = match (against, &git.base) {
        (DiffBase::Head, _) => (&git.changes, None),
        (DiffBase::MergeBase, Some((base, changes))) => (changes, Some(base.clone())),
        (DiffBase::MergeBase, None) => {
            return Err("the Workspace has no base branch".to_string());
        }
    };
    // A renamed file compares with where that side has it.
    let old_path = changes
        .entries
        .iter()
        .find(|entry| entry.path == path)
        .and_then(|entry| entry.old_path.clone());
    Ok((git.repository.clone(), old_path, base))
}

/// The repository whose directory under the Root is `directory`, for Git History's requests.
fn workspace_repository(
    state: &Arc<Mutex<RuntimeState>>,
    server_id: ServerId,
    session_id: SessionId,
    workspace_id: WorkspaceId,
    directory: &relative_path::RelativePath,
) -> Result<condr_core::GitRepository, String> {
    workspace_root(state, server_id, session_id, workspace_id)?;
    state
        .lock()
        .or_abort()
        .workspace_git
        .get(&workspace_id)
        .into_iter()
        .flatten()
        .find(|git| git.repository.directory() == directory)
        .map(|git| git.repository.clone())
        .ok_or_else(|| "the Workspace has no such Git repository".to_string())
}

fn workspace_root(
    state: &Arc<Mutex<RuntimeState>>,
    server_id: ServerId,
    session_id: SessionId,
    workspace_id: WorkspaceId,
) -> Result<PathBuf, String> {
    checked_root(
        &state.lock().or_abort(),
        server_id,
        session_id,
        workspace_id,
    )
}

/// The root of the Workspace whose repository the Workspace follows (ADR 0086), which
/// [`condr_core::commands_root`] takes to the repository's.
fn repository_root(
    state: &Arc<Mutex<RuntimeState>>,
    server_id: ServerId,
    session_id: SessionId,
    workspace_id: WorkspaceId,
) -> Result<PathBuf, String> {
    checked_workspace(
        &state.lock().or_abort(),
        server_id,
        session_id,
        workspace_id,
    )
    .map(|workspace| workspace.repository_root().to_path_buf())
}

/// A repository's settings are read or written, and answered, one request at a time, so
/// the answer a Client gets last has read every write before it, whichever thread ran
/// first; two saves from one Save and a read a file change asked for race otherwise.
static REPOSITORY_FILES: Mutex<()> = Mutex::new(());

/// What Repository Settings shows for the repository at `root` (ADR 0086).
fn repository_settings(
    state: &Arc<Mutex<RuntimeState>>,
    root: &std::path::Path,
) -> Result<condr_core::protocol::RepositorySettings, String> {
    let (declared, windows_overrides) = condr_core::RepositoryCommands::read_declared(root)?;
    let effective = condr_core::RepositoryCommands::read(root)?;
    let include = condr_core::read_include_file(root)
        .map_err(|error| format!("cannot read {}: {error}", condr_core::INCLUDE_FILE))?;
    let state = state.lock().or_abort();
    let approved = |key: Option<String>| key.is_some_and(|key| state.approvals.contains(&key));
    Ok(condr_core::protocol::RepositorySettings {
        repository: root.to_path_buf(),
        run: declared
            .run
            .iter()
            .map(|run| {
                let runs = effective
                    .run_configuration(&run.name)
                    .map_or_else(|| run.command.clone(), |runs| runs.command.clone());
                condr_core::protocol::RunEntry {
                    name: run.name.clone(),
                    command: run.command.clone(),
                    parallel: run.parallel,
                    approved: approved(effective.run_approval(root, &run.name)),
                    runs,
                }
            })
            .collect(),
        setup: declared.setup,
        teardown: declared.teardown,
        include,
        windows_overrides,
        setup_approved: approved(effective.setup_approval(root)),
        // The folder the Server's rule picks for a branch, less the branch's own.
        worktree_location: condr_core::worktree_destination(
            root,
            "worktree",
            state.worktree_root.as_deref(),
        )
        .parent()
        .map_or_else(|| root.to_path_buf(), std::path::Path::to_path_buf),
        runs_setup: effective.setup,
    })
}

/// Writes Repository Settings' fields into the repository at `root` and approves the
/// setup and the teardown as written, each on its own; not one a Windows override runs
/// instead of here, which the person did not see (ADR 0086).
fn save_repository_settings(
    state: &Arc<Mutex<RuntimeState>>,
    root: &std::path::Path,
    setup: Option<&str>,
    teardown: Option<&str>,
    include: &str,
) -> Result<(), String> {
    condr_core::RepositoryCommands::write_worktree(root, setup, teardown)?;
    condr_core::write_include_file(root, include)
        .map_err(|error| format!("cannot write {}: {error}", condr_core::INCLUDE_FILE))?;
    let (declared, _) = condr_core::RepositoryCommands::read_declared(root)?;
    let effective = condr_core::RepositoryCommands::read(root)?;
    let mut state = state.lock().or_abort();
    if declared.setup == effective.setup
        && let Some(key) = effective.setup_approval(root)
    {
        state.approve(key);
    }
    if declared.teardown == effective.teardown
        && let Some(key) = effective.teardown_approval(root)
    {
        state.approve(key);
    }
    Ok(())
}

/// Writes the run configurations into the repository at `root` and approves each as
/// written; not one a Windows override runs instead of here, which the person did not
/// see (ADR 0088).
fn save_run_configurations(
    state: &Arc<Mutex<RuntimeState>>,
    root: &std::path::Path,
    configurations: &[condr_core::RunConfiguration],
    renamed: &[(String, String)],
) -> Result<(), String> {
    let mut names = std::collections::HashSet::new();
    for configuration in configurations {
        if configuration.name.trim().is_empty() || configuration.command.trim().is_empty() {
            return Err("a run configuration needs a name and a command".into());
        }
        if !names.insert(configuration.name.as_str()) {
            return Err(format!(
                "two run configurations are named {}",
                configuration.name
            ));
        }
    }
    condr_core::RepositoryCommands::write_run(root, configurations, renamed)?;
    let effective = condr_core::RepositoryCommands::read(root)?;
    let mut state = state.lock().or_abort();
    for configuration in configurations {
        if effective
            .run_configuration(&configuration.name)
            .is_some_and(|runs| runs.command == configuration.command)
            && let Some(key) = effective.run_approval(root, &configuration.name)
        {
            state.approve(key);
        }
    }
    Ok(())
}

fn checked_root(
    state: &RuntimeState,
    server_id: ServerId,
    session_id: SessionId,
    workspace_id: WorkspaceId,
) -> Result<PathBuf, String> {
    checked_workspace(state, server_id, session_id, workspace_id)
        .map(|workspace| workspace.root_directory().to_path_buf())
}

fn checked_workspace(
    state: &RuntimeState,
    server_id: ServerId,
    session_id: SessionId,
    workspace_id: WorkspaceId,
) -> Result<&condr_core::Workspace, String> {
    if server_id != state.server_id {
        Err("unknown Server".into())
    } else if session_id != state.session_id {
        Err("unknown Session".into())
    } else {
        state
            .session
            .workspace(workspace_id)
            .ok_or_else(|| "unknown Workspace".into())
    }
}

/// `RefreshWorkspace` (ADR 0046): the forced scan a file mutation asks for (ADR 0045), so
/// Files and Changes catch up with whatever the watcher missed.
pub(super) fn refresh_workspace(
    state: &Arc<Mutex<RuntimeState>>,
    server_id: ServerId,
    session_id: SessionId,
    workspace_id: WorkspaceId,
) -> Result<(), String> {
    workspace_root(state, server_id, session_id, workspace_id)?;
    if let Some(watcher) = &state.lock().or_abort().git_watcher {
        watcher.refresh(workspace_id);
    }
    Ok(())
}

/// What every Client learns after a file mutation that may have changed the disk, even
/// partway: a rename moves the Preview Pane with its file, and a forced scan publishes
/// `WorkspaceFilesChanged` and Git status, since the watcher skips ignored paths.
pub(super) fn files_mutated(
    state: &Arc<Mutex<RuntimeState>>,
    workspace_id: WorkspaceId,
    mutation: &FileMutation,
    result: &FileMutationResult,
) {
    if matches!(
        result,
        FileMutationResult::Conflict | FileMutationResult::Invalid(_)
    ) {
        return;
    }
    let mut state = state.lock().or_abort();
    if let (FileMutation::Rename { from, to }, FileMutationResult::Done { .. }) = (mutation, result)
    {
        let mut candidate = state.session.clone();
        // A layout change that asks no Client to show it.
        if candidate.follow_rename(workspace_id, from, to) {
            match commit_layout_candidate(&mut state, candidate, None, None) {
                Ok(effect) => state.publish_background(effect.event),
                Err(error) => tracing::warn!("the Preview Pane did not follow a rename: {error}"),
            }
        }
    }
    if let Some(watcher) = &state.git_watcher {
        watcher.refresh(workspace_id);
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
fn set_server_setting(
    state: &Arc<Mutex<RuntimeState>>,
    server_id: ServerId,
    setting: ServerSetting,
    may_administer: bool,
    client_id: u64,
    outbound: &ClientWriter,
) -> bool {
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

/// The paths a removal preview names before it counts the rest (ADR 0085).
const REMOVAL_PREVIEW_PATHS: usize = 10;

/// What removing the worktree at `root` would take with it and run first (ADR 0085).
fn removal_preview(
    root: &std::path::Path,
    parent_root: &std::path::Path,
    base: Option<&str>,
    approvals: &std::collections::HashSet<String>,
) -> Result<condr_core::protocol::RemovalPreview, String> {
    let child = condr_core::discover_repository(root)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "the Workspace is not a Git worktree".to_string())?;
    let (changes, _) = child.changes(None).map_err(|error| error.to_string())?;
    // Status shows an initialized submodule as nothing, yet only a forced removal takes it.
    let changes: Vec<String> = changes
        .entries
        .iter()
        .map(|entry| entry.path.to_string())
        .chain(
            child
                .initialized_submodules()
                .map_err(|error| error.to_string())?,
        )
        .collect();
    let parent_root = condr_core::commands_root(parent_root);
    let commands = condr_core::RepositoryCommands::read(&parent_root)?;
    let teardown_approved = commands
        .teardown_approval(&parent_root)
        .is_some_and(|key| approvals.contains(&key));
    Ok(condr_core::protocol::RemovalPreview {
        root_directory: root.to_path_buf(),
        branch: child.branch().map(str::to_owned),
        unmerged: child
            .unmerged_commits(base)
            .map_err(|error| error.to_string())?,
        change_count: changes.len() as u32,
        changes: changes.into_iter().take(REMOVAL_PREVIEW_PATHS).collect(),
        teardown: commands.teardown,
        teardown_approved,
    })
}
