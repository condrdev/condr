//! What a Chat's start does off the Server's lock (ADR 0115): read the conversation, look
//! for the Agent, its trust in the folder and anyone else who has the conversation, then run
//! its process. Each step's result counts only while the Chat still waits for that start.

use super::super::*;
use super::adapter::{Event, Protocol, RecordRead, StartFrom};
use super::chat::Job;
use super::process::ChatProcess;
use super::talk::Talk;
use condr_core::AgentKind;
use condr_core::chat::{ChatProblem, ChatProblemKind, EntryContent, MessageId};
use std::collections::HashSet;
use std::path::Path;

fn problem(kind: ChatProblemKind, message: impl Into<String>) -> ChatProblem {
    ChatProblem::new(kind, message)
}

pub(super) fn start(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    pane: PaneId,
    job: Job,
) {
    let generation = job.generation;
    let failed = |reason| Err(problem(ChatProblemKind::StartFailed, reason));
    if let Err(problem) = answer_or_fail(|| run(state, lifecycle, pane, job), failed) {
        tracing::info!(
            "the Chat in Pane {} did not start: {:?}",
            pane.as_u64(),
            problem.kind
        );
        let mut state = state.lock().or_abort();
        state.with_chat(pane, |chat| chat.start_failed(generation, problem));
    }
}

fn run(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    pane: PaneId,
    job: Job,
) -> Result<(), ChatProblem> {
    let Job {
        generation,
        agent,
        start,
        actors,
        epoch,
        run,
        consent,
    } = job;
    let no_chat = || problem(ChatProblemKind::StartFailed, "this Agent has no Chat");
    let chat_spec = agent.chat().ok_or_else(no_chat)?;
    let protocol = state.lock().or_abort().chats.protocol(agent);
    let protocol = protocol.ok_or_else(no_chat)?;

    let mut asks_process = false;
    if start.load
        && let Some(session) = start.conversation.recorded()
    {
        let mut talk = Talk::new(epoch);
        let branches_off = matches!(start.conversation, StartFrom::Fork { .. });
        let part = start.until.as_ref().filter(|_| branches_off);
        let read = protocol.record(&start.directory, session, part, &mut |event| {
            talk.apply(event, &actors, None);
        });
        if branches_off {
            talk.branch_off(part, epoch);
        }
        asks_process = read == RecordRead::AskProcess;
        let mut state = state.lock().or_abort();
        let goes_on = state.with_chat(pane, |chat| chat.read(generation, talk, read));
        if goes_on != Some(true) {
            return Ok(());
        }
    }
    if !run && !asks_process {
        let mut state = state.lock().or_abort();
        state.with_chat(pane, |chat| chat.read_only(generation));
        return Ok(());
    }

    let installation = launch::installation(state, agent)
        .map_err(|_| problem(ChatProblemKind::NotInstalled, ""))?;
    if !start.directory.is_dir() {
        let gone = format!("its folder is gone: {}", start.directory.display());
        return Err(problem(ChatProblemKind::StartFailed, gone));
    }
    if trust(protocol, &start.directory, consent)? {
        let mut state = state.lock().or_abort();
        state.with_chat(pane, |chat| chat.trusted(generation));
    }
    if let StartFrom::Resume(session) = &start.conversation {
        only_writer(state, protocol, pane, agent, session)?;
    }

    // From here the Server's stop waits, and then ends the process with the others.
    let Some(_operation) = lifecycle.begin_operation() else {
        return Ok(());
    };
    let environment = {
        let state = state.lock().or_abort();
        let roots = workspace_roots(state.session.workspace_for_pane(pane));
        state.shell_launch().pane_environment(pane, roots)
    };
    let directory = start.directory.clone();
    let adapter = protocol
        .adapter(chat_spec, start)
        .map_err(|error| problem(ChatProblemKind::StartFailed, error.to_string()))?;
    let (args, variables) = adapter.command();
    let mut command = environment.command(&installation.executable, &directory);
    command.args(chat_spec.args).args(args).envs(variables);
    let process = ChatProcess::spawn(&mut command)
        .map_err(|error| problem(ChatProblemKind::StartFailed, error.to_string()))?;
    let identity = process.identity();
    let wanted = {
        let mut state = state.lock().or_abort();
        state.chat_process_started(pane, generation, &process, identity, adapter)
    };
    if !wanted {
        let _ = process.end();
        return Ok(());
    }
    let (hearing, waiting) = (Arc::downgrade(state), Arc::downgrade(state));
    let listening = process.listen(
        move |lines| {
            if let Some(state) = hearing.upgrade() {
                let mut state = state.lock().or_abort();
                state.with_chat(pane, |chat| chat.receive(generation, lines));
            }
        },
        move |errors| {
            if let Some(state) = waiting.upgrade() {
                let mut state = state.lock().or_abort();
                state.chat_process_exited(pane, generation, errors);
            }
        },
    );
    // What cannot be heard is as good as gone.
    if let Err(error) = listening {
        let _ = process.end();
        let mut state = state.lock().or_abort();
        state.chat_process_exited(pane, generation, &error.to_string());
    }
    Ok(())
}

/// Nothing runs in a folder the CLI was never told to trust, before `consent`. Says whether
/// that is recorded now.
fn trust(protocol: &dyn Protocol, directory: &Path, consent: bool) -> Result<bool, ChatProblem> {
    match protocol.trusted(directory) {
        Ok(Some(true) | None) => Ok(false),
        // What cannot be read says no more than a folder never seen.
        Ok(Some(false)) | Err(_) if !consent => Err(problem(ChatProblemKind::FolderNotTrusted, "")),
        Ok(Some(false)) | Err(_) => match protocol.trust(directory) {
            Ok(()) => Ok(true),
            Err(error) => {
                let message = format!("cannot record that the folder is trusted: {error}");
                Err(problem(ChatProblemKind::StartFailed, message))
            }
        },
    }
}

/// Only one process may write to a conversation: another Pane's Agent, then one outside
/// Condr, comes first.
fn only_writer(
    state: &Mutex<RuntimeState>,
    protocol: &dyn Protocol,
    pane: PaneId,
    agent: AgentKind,
    session: &str,
) -> Result<(), ChatProblem> {
    let (other, leaving) = {
        let state = state.lock().or_abort();
        let other = state.conversation_pane(agent, session, Some(pane));
        (other, state.chats.writers(agent, session))
    };
    if other.is_some() {
        return Err(ChatProblem {
            pane: other,
            ..problem(ChatProblemKind::HeldElsewhere, "")
        });
    }
    // No Chat has it, so these are ending already, a closed one's for instance.
    for process in leaving {
        let _ = process.end();
    }
    match protocol.holder(session) {
        Some(pid) => Err(problem(
            ChatProblemKind::HeldElsewhere,
            format!("process {pid} has it"),
        )),
        None => Ok(()),
    }
}

/// Reads which messages the CLI's record has, for those a process may have died with.
pub(super) fn look_up(state: &Arc<Mutex<RuntimeState>>, pane: PaneId, session: &str) {
    let found = {
        let state = state.lock().or_abort();
        state.chats.chat(pane).map(|chat| {
            let protocol = state.chats.protocol(chat.agent());
            (protocol, chat.directory().to_owned())
        })
    };
    let Some((Some(protocol), directory)) = found else {
        return;
    };
    let mut ids: HashSet<MessageId> = HashSet::new();
    let read = answer_or_fail(
        || {
            protocol.record(&directory, session, None, &mut |event| match event {
                Event::TurnStarted { message, .. } => ids.extend(message),
                Event::Put(entry) => {
                    if let EntryContent::User(message) = &entry.content {
                        ids.extend(message.id);
                    }
                }
                _ => {}
            })
        },
        RecordRead::Unreadable,
    );
    let mut state = state.lock().or_abort();
    state.with_chat(pane, |chat| chat.looked_up(&read, &ids));
}
