//! What an Agent's CLI offers without a Chat being open (ADR 0120), which a Role's menus show:
//! an open Chat's says it, else a process of its own shakes hands and ends.

use super::super::*;
use super::adapter::{Event, Output, Settings, Start, StartFrom};
use super::open::no_chat;
use super::process::ChatProcess;
use condr_core::AgentKind;
use condr_core::chat::ChatOffer;
use condr_core::protocol::{Failure, kind};
use std::process::Command;
use std::sync::mpsc;

/// How long a handshake may take.
const HANDSHAKE: Duration = Duration::from_secs(30);
/// How long what a CLI offered counts, which changes with its version and its sign-in.
const KEPT: Duration = Duration::from_secs(60 * 60);

pub(super) fn get(
    state: &Arc<Mutex<RuntimeState>>,
    agent: AgentKind,
) -> Result<ChatOffer, Failure> {
    let unavailable = |why: String| Failure::new(kind::UNAVAILABLE, why);
    let (protocol, folder) = {
        let state = state.lock().or_abort();
        if let Some(offer) = state.chats.offer(agent) {
            return Ok(offer);
        }
        let protocol = state.chats.protocol(agent);
        let protocol = protocol.ok_or_else(|| no_chat(agent))?;
        (protocol, state.chats.empty_folder())
    };
    let installation = launch::installation(state, agent)?;
    let spec = agent.chat().ok_or_else(|| no_chat(agent))?;
    // No project's settings or hooks count there.
    let directory = folder.map_err(|error| unavailable(error.to_string()))?;
    let start = Start {
        directory: directory.clone(),
        conversation: StartFrom::New(uuid::Uuid::new_v4().to_string()),
        until: None,
        load: false,
        settings: Settings::default(),
        trusted: true,
    };
    let adapter = protocol.adapter(spec, start);
    let mut adapter = adapter.map_err(|error| unavailable(error.to_string()))?;
    let (args, variables) = adapter.command();
    let mut command = Command::new(&installation.executable);
    command
        .current_dir(&directory)
        .args(spec.args)
        .args(args)
        .envs(variables);
    let process = ChatProcess::spawn(&mut command);
    let process = process.map_err(|error| unavailable(error.to_string()))?;
    let offer = shake_hands(&process, |lines, out| match lines {
        None => adapter.begin(out),
        Some(lines) => lines
            .into_iter()
            .for_each(|line| adapter.receive(line, out)),
    });
    let _ = process.end();
    let offer = offer.map_err(unavailable)?;
    let mut state = state.lock().or_abort();
    let now = state.chats.awake;
    state.chats.offers.insert(agent, (now, offer.clone()));
    Ok(offer)
}

/// `drive` begins, and then hears what the process wrote.
fn shake_hands(
    process: &Arc<ChatProcess>,
    mut drive: impl FnMut(Option<Vec<serde_json::Value>>, &mut Output),
) -> Result<ChatOffer, String> {
    let (heard, steps) = mpsc::channel();
    let ended = heard.clone();
    let listening = process.listen(
        move |lines| _ = heard.send(Ok(lines)),
        move |errors| _ = ended.send(Err(errors.to_owned())),
    );
    listening.map_err(|error| error.to_string())?;
    let deadline = Instant::now() + HANDSHAKE;
    let (mut offer, mut ready) = (None, false);
    let mut lines = None;
    loop {
        let mut out = Output::default();
        drive(lines, &mut out);
        process.write(out.lines);
        for event in out.events {
            match event {
                Event::Offer(offered) => offer = Some(offered),
                Event::Ready => ready = true,
                Event::Problem(problem) => return Err(problem.message),
                _ => {}
            }
        }
        if ready && let Some(offer) = offer.take() {
            return Ok(offer);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        let step = steps.recv_timeout(left);
        lines = Some(step.map_err(|_| "it did not answer in time".to_owned())??);
    }
}

impl super::Chats {
    /// What the Agent offers, as far as that is known just now.
    fn offer(&self, agent: AgentKind) -> Option<ChatOffer> {
        let open = self.slots.values().map(|slot| &slot.chat);
        let mut open = open.filter(|chat| chat.agent() == agent);
        let offer = open.find_map(|chat| {
            let offer = chat.talk.conversation.offer();
            (!offer.models.is_empty() || !offer.modes.is_empty()).then(|| offer.clone())
        });
        offer.or_else(|| {
            let (at, offer) = self.offers.get(&agent)?;
            (self.awake - *at < KEPT).then(|| offer.clone())
        })
    }
}
