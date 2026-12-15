use super::*;

impl RuntimeState {
    /// What a leaving Client held: its focus is lost, its held mouse button released and
    /// terminal sizes open to the rest. Selection and scroll position are every Client's,
    /// so they stay (ADR 0036).
    pub(super) fn release_client_terminal_state(&mut self, client_id: u64) {
        if self.sizing_client == Some(client_id) {
            self.sizing_client = None;
        }
        if self.mouse_client == Some(client_id) {
            self.mouse_client = None;
            for runtime in self.terminals.values() {
                let _ = runtime.release_mouse();
            }
        }
        if self
            .focused_terminal
            .is_some_and(|(_, client)| client == client_id)
        {
            self.clear_terminal_focus();
        }
    }

    /// Every Pane answers colour queries with `colors` from now on, and so does each new
    /// one (ADR 0054).
    pub(super) fn set_terminal_colors(&mut self, colors: TerminalColors) {
        if self.terminal_colors == Some(colors) {
            return;
        }
        for runtime in self.terminals.values() {
            let _ = runtime.set_colors(&colors);
        }
        self.terminal_colors = Some(colors);
    }

    pub(super) fn clear_terminal_focus(&mut self) {
        if let Some((pane_id, _)) = self.focused_terminal.take()
            && let Some(runtime) = self.terminals.get(&pane_id)
        {
            let _ = runtime.execute(TerminalCommand::Focus(false));
        }
    }

    pub(super) fn install_terminal(
        &mut self,
        pane_id: PaneId,
        runtime: TerminalRuntime,
        updates: mpsc::Receiver<TerminalUpdate>,
    ) -> StartedTerminal {
        let instance_id = self.next_terminal_instance;
        self.next_terminal_instance = self.next_terminal_instance.wrapping_add(1).max(1);
        self.forget_agent_control(pane_id);
        if let Some(colors) = &self.terminal_colors {
            let _ = runtime.set_colors(colors);
        }
        let probe = runtime
            .agent_probe()
            .expect("new Terminal has an agent probe");
        let cwd_probe = runtime.cwd_probe();
        let notice_probe = runtime.notice_probe();
        let view_source = runtime.view_source();
        self.clear_terminal_reports(pane_id);
        self.clear_unseen(pane_id);
        let mut view = runtime.view();
        let hyperlinks = TerminalHyperlinkBudget::new(&mut view);
        self.terminal_views.insert(
            pane_id,
            LatestTerminalView {
                view: Arc::new(view),
                hyperlinks,
                producer_frame: None,
            },
        );
        for subscriber in self.subscribers.values_mut() {
            subscriber.terminal_baselines.remove(&pane_id);
            subscriber.pending_terminals.insert(pane_id);
            subscriber.render_generation = subscriber.render_generation.wrapping_add(1);
        }
        self.terminals.insert(pane_id, runtime);
        self.terminal_instances.insert(pane_id, instance_id);
        self.closing_terminals.remove(&pane_id);
        (
            pane_id,
            instance_id,
            updates,
            probe,
            cwd_probe,
            notice_probe,
            view_source,
        )
    }

    /// The Pane closed: its Terminal goes with all that was kept of it, the runtime coming
    /// back to end off the lock.
    pub(super) fn terminal_pane_closed(&mut self, pane_id: PaneId) -> Option<TerminalRuntime> {
        self.exited_terminals.remove(&pane_id);
        self.closing_terminals.remove(&pane_id);
        self.terminal_titles.remove(&pane_id);
        self.terminal_progress.remove(&pane_id);
        self.running_commands.remove(&pane_id);
        self.pending_terminal_bells.remove(&pane_id);
        self.terminal_views.remove(&pane_id);
        self.terminal_instances.remove(&pane_id);
        self.terminals.remove(&pane_id)
    }

    /// Forgets what the Pane's last Terminal reported of itself: its title and progress.
    pub(super) fn clear_terminal_reports(&mut self, pane_id: PaneId) {
        if self.terminal_titles.remove(&pane_id).is_some() {
            self.publish_background(SessionEvent::TerminalTitleChanged {
                pane_id,
                title: None,
            });
        }
        if self.terminal_progress.remove(&pane_id).is_some() {
            self.publish_background(SessionEvent::TerminalProgressChanged {
                pane_id,
                progress: None,
            });
        }
        if self.running_commands.remove(&pane_id) {
            self.publish_background(SessionEvent::CommandRunningChanged {
                pane_id,
                running: false,
            });
        }
    }

    /// Records a Client's focus report and says whether the Pane should hear it. Focus
    /// moves to whoever reports it last; a Client that no longer holds the Pane's focus
    /// cannot take it from the one that does. The Client holding the sizing gives it up
    /// by looking away (ADR 0041): until someone reports focus again, any Client's
    /// `Resize` applies, so a phone that went back to its list blocks no desktop window.
    pub(super) fn record_terminal_focus(
        &mut self,
        pane_id: PaneId,
        client_id: u64,
        focused: bool,
    ) -> bool {
        if focused {
            if self
                .focused_terminal
                .is_some_and(|(focused, _)| focused != pane_id)
            {
                self.clear_terminal_focus();
            }
            self.focused_terminal = Some((pane_id, client_id));
            self.sizing_client = Some(client_id);
            self.clear_unseen(pane_id);
            true
        } else {
            if self.sizing_client == Some(client_id) {
                self.sizing_client = None;
            }
            if self.focused_terminal == Some((pane_id, client_id)) {
                self.focused_terminal = None;
                true
            } else {
                false
            }
        }
    }

    pub(super) fn is_focused(&self, pane_id: PaneId) -> bool {
        self.focused_terminal
            .is_some_and(|(focused, _)| focused == pane_id)
    }

    /// What waits for someone to look at the Pane, its bell and its Agent's `Done`, stops
    /// waiting (ADR 0036, ADR 0052).
    pub(super) fn clear_unseen(&mut self, pane_id: PaneId) {
        if self.pending_terminal_bells.remove(&pane_id) {
            self.publish_background(SessionEvent::TerminalAttentionChanged {
                pane_id,
                attention: false,
            });
        }
        self.set_agent_unseen(pane_id, false);
    }

    /// The Pane's Terminal ended, and its Agent with it.
    pub(super) fn forget_agent(&mut self, pane_id: PaneId) {
        if self.agents.remove(&pane_id).is_some() {
            self.publish_background(SessionEvent::AgentChanged {
                pane_id,
                agent: None,
            });
            self.set_agent_unseen(pane_id, false);
        }
    }

    /// Records whether the Pane's `Done` waits to be looked at, and tells subscribers
    /// when that changed (ADR 0052).
    pub(super) fn set_agent_unseen(&mut self, pane_id: PaneId, unseen: bool) {
        let changed = if unseen {
            self.agent_unseen.insert(pane_id)
        } else {
            self.agent_unseen.remove(&pane_id)
        };
        if changed {
            self.publish_background(SessionEvent::AgentUnseenChanged { pane_id, unseen });
        }
    }

    pub(super) fn restore_exited_terminal(
        &mut self,
        pane_id: PaneId,
        runtime: TerminalRuntime,
    ) -> bool {
        if self.session.pane(pane_id).is_none() || self.terminals.contains_key(&pane_id) {
            return false;
        }
        let view = runtime.view();
        self.terminal_instances.remove(&pane_id);
        self.forget_agent_control(pane_id);
        self.closing_terminals.remove(&pane_id);
        self.terminals.insert(pane_id, runtime);
        self.publish_terminal(pane_id, TerminalViewFrame::Full(view));
        if self.exited_terminals.insert(pane_id) {
            self.publish_background(SessionEvent::TerminalExited { pane_id });
        }
        self.clear_terminal_reports(pane_id);
        self.forget_agent(pane_id);
        true
    }

    pub(super) fn terminal_is_current(&self, pane_id: PaneId, instance_id: u64) -> bool {
        self.terminal_instances.get(&pane_id) == Some(&instance_id)
    }

    pub(super) fn terminal_cwd_probes(&self) -> Vec<(PaneId, u64, TerminalCwdProbe)> {
        self.terminals
            .iter()
            .filter(|(pane_id, _)| !self.exited_terminals.contains(pane_id))
            .filter(|(pane_id, _)| !self.closing_terminals.contains(pane_id))
            .filter_map(|(&pane_id, runtime)| {
                self.terminal_instances
                    .get(&pane_id)
                    .copied()
                    .map(|instance_id| (pane_id, instance_id, runtime.cwd_probe()))
            })
            .collect()
    }

    pub(super) fn terminal_cwd_probe(
        &self,
        pane_id: PaneId,
    ) -> Option<(PaneId, u64, TerminalCwdProbe)> {
        if self.exited_terminals.contains(&pane_id) || self.closing_terminals.contains(&pane_id) {
            return None;
        }
        Some((
            pane_id,
            *self.terminal_instances.get(&pane_id)?,
            self.terminals.get(&pane_id)?.cwd_probe(),
        ))
    }

    pub(super) fn terminal_cwd_probes_for_layout(
        &self,
        command: &LayoutCommand,
    ) -> Vec<(PaneId, u64, TerminalCwdProbe)> {
        layout_cwd_source(command)
            .filter(|(pane_id, workspace_id)| {
                workspace_id.is_none_or(|workspace_id| {
                    self.session
                        .workspace_for_pane(*pane_id)
                        .is_some_and(|workspace| workspace.id() == workspace_id)
                })
            })
            .and_then(|(pane_id, _)| self.terminal_cwd_probe(pane_id))
            .into_iter()
            .collect()
    }

    pub(super) fn terminal_cwd_probes_for_workspace(
        &self,
        workspace_id: WorkspaceId,
    ) -> Vec<(PaneId, u64, TerminalCwdProbe)> {
        self.session
            .workspace(workspace_id)
            .into_iter()
            .flat_map(|workspace| workspace.tabs())
            .flat_map(|tab| tab.panes())
            .filter_map(|pane| self.terminal_cwd_probe(pane.id()))
            .collect()
    }
}

/// `Terminal`: input, focus, sizing, scrolling, selection or a copy for one Pane. Every
/// Client may do everything: the last one to scroll or select sets it for all, and sizes
/// come from the window last focused (ADR 0036). Says whether the connection must close.
pub(super) fn command(
    requester: &Requester,
    server_id: ServerId,
    session_id: SessionId,
    pane_id: PaneId,
    command: TerminalCommand,
) -> bool {
    let Requester {
        state,
        lifecycle,
        outbound,
        ..
    } = requester;
    let client_id = requester.client_id;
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
            outbound,
            ServerMessage::Error {
                message: "unknown Server".into(),
            },
        )
    } else if session_id != state.session_id {
        queue_message(
            outbound,
            ServerMessage::Error {
                message: "unknown Session".into(),
            },
        )
    } else if lifecycle.is_stopping() {
        queue_message(
            outbound,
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
                outbound,
                ServerMessage::Error {
                    message: "unknown Pane".into(),
                },
            )
        }
    } else if state.exited_terminals.contains(&pane_id) && focus.is_none() {
        queue_message(
            outbound,
            ServerMessage::Error {
                message: "terminal has exited".into(),
            },
        )
    } else if state.closing_terminals.contains(&pane_id) && focus.is_none() {
        queue_message(
            outbound,
            ServerMessage::Error {
                message: "terminal is closing".into(),
            },
        )
    } else {
        let unavailable =
            state.exited_terminals.contains(&pane_id) || state.closing_terminals.contains(&pane_id);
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
            Ok(text) if is_copy => {
                queue_message(outbound, ServerMessage::TerminalCopied { pane_id, text })
            }
            Ok(_) => false,
            Err(error) => queue_message(
                outbound,
                ServerMessage::Error {
                    message: error.to_string(),
                },
            ),
        }
    }
}

/// `ReadPane`: the last `lines` rows of a Pane as plain text, scrollback included.
pub(super) fn read_pane(
    requester: &Requester,
    server_id: ServerId,
    session_id: SessionId,
    pane_id: PaneId,
    lines: u32,
) -> bool {
    let outbound = &requester.outbound;
    let state = &requester.state;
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
            outbound,
            ServerMessage::Error {
                message: message.into(),
            },
        ),
        None => {
            let text = state.terminals[&pane_id].recent_text(lines as usize);
            drop(state);
            queue_message(outbound, ServerMessage::PaneText { pane_id, text })
        }
    }
}
