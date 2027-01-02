//! One `ChatService` Call each (ADR 0115). What reads the disk or starts something runs off
//! the connection's loop.

use super::super::*;
use super::adapter::Settings;
use super::chat::{Chat, REQUESTS_BYTES};
use super::watch::READ_WAIT;
use super::{conversations, files, handover, images, offer, open, requests, stopping};
use condr_core::PaneId;
use condr_core::chat::{EntryId, RequestAnswer, Sender};
use condr_core::protocol::{
    ChatAnswer, ChatCall, ChatChange, ChatDraft, ChatMessageRef, ChatPage, ChatPageRequest,
    ChatRequestPart, ChatRequestPartQuery, ChatRequests, Failure, encode_chat_request, kind,
};
use std::sync::MutexGuard;

const READ_POLL: Duration = Duration::from_millis(20);
/// A part of a Request too large for one answer.
const PART_BYTES: usize = 512 * 1024;

/// Says whether the connection must close.
pub(in crate::server) fn serve(requester: &Requester, call: ChatCall) -> bool {
    let state = &requester.state;
    let client = requester.client_id;
    let locked = || state.lock().or_abort();
    match call {
        ChatCall::OpenChat(request, respond) => {
            let (state, lifecycle) = (Arc::clone(state), Arc::clone(&requester.lifecycle));
            requester.off_loop_call(Shutdown::Abandons, respond, move || {
                open::chat(&state, &lifecycle, request)
            })
        }
        ChatCall::OpenConversation(request, respond) => {
            let (state, lifecycle) = (Arc::clone(state), Arc::clone(&requester.lifecycle));
            requester.off_loop_call(Shutdown::Abandons, respond, move || {
                open::conversation(&state, &lifecycle, request)
            })
        }
        ChatCall::ListConversations(request, respond) => {
            let state = Arc::clone(state);
            requester.off_loop_call(Shutdown::Abandons, respond, move || {
                conversations::list(&state, &request)
            })
        }
        ChatCall::WatchChat(request, watch) => locked().watch_chat(state, client, request, watch),
        ChatCall::GetChatEntries(request, respond) => respond.answer(locked().chat_page(request)),
        ChatCall::SendChatMessage(request, respond) if request.replaces.is_some() => {
            let state = Arc::clone(state);
            requester.off_loop_respond(Shutdown::Waits, respond, move |respond| {
                match once_read(&state, request.pane) {
                    Ok(mut state) => {
                        let sender = state.chat_sender(request.by);
                        let _ = state.send_to_chat(request, sender, Some(respond));
                    }
                    Err(failure) => _ = respond.fail(failure),
                }
            })
        }
        ChatCall::SendChatMessage(request, respond) => {
            let mut state = locked();
            let sender = state.chat_sender(request.by);
            let _ = state.send_to_chat(request, sender, Some(respond));
            false
        }
        ChatCall::ForkChat(request, respond) => {
            let (state, lifecycle) = (Arc::clone(state), Arc::clone(&requester.lifecycle));
            requester.off_loop_call(Shutdown::Abandons, respond, move || {
                open::fork(&state, &lifecycle, request)
            })
        }
        ChatCall::TakeBackChatMessage(request, respond) => {
            let state = Arc::clone(state);
            requester.off_loop_call(Shutdown::Waits, respond, move || take_back(&state, request))
        }
        ChatCall::SteerChatMessage(ChatMessageRef { pane, id, .. }, respond) => {
            respond.answer(locked().in_chat(pane, |chat| chat.steer(id)))
        }
        ChatCall::ResendChatMessage(ChatMessageRef { pane, id, .. }, respond) => {
            let mut state = locked();
            match state.in_chat(pane, |chat| chat.resend(id)) {
                Ok(id) => state.answer_sent(pane, id, respond),
                Err(failure) => return respond.fail(failure),
            }
            false
        }
        ChatCall::WaitForChatMessage(request, respond) => {
            locked().wait_for_chat_message(client, request, respond)
        }
        ChatCall::GetChatTurns(request, respond) => {
            locked().read_chat_turns(client, request, respond)
        }
        ChatCall::ListChatRequests(request, respond) => {
            respond.answer(locked().chat_requests(request.pane))
        }
        ChatCall::GetChatRequest(request, respond) => {
            respond.answer(locked().chat_request_part(&request))
        }
        ChatCall::AnswerChatRequest(request, respond) => {
            let ChatAnswer {
                pane,
                request,
                answer,
                by,
            } = request;
            let mut state = locked();
            let sender = state.chat_sender(by);
            respond.answer(state.answer_request(pane, &request, answer, sender))
        }
        ChatCall::InterruptChat(actor, respond) => {
            let mut state = locked();
            let sender = state.chat_sender(actor.by);
            state.person_acts_on(actor.pane, &sender);
            respond.answer(state.in_chat(actor.pane, |chat| {
                chat.interrupt(sender);
                Ok(())
            }))
        }
        ChatCall::StopChatStep(request, respond) => {
            locked().stop_chat_step(client, request, respond)
        }
        ChatCall::ContinueChat(actor, respond) => {
            let mut state = locked();
            let sender = state.chat_sender(actor.by);
            state.person_acts_on(actor.pane, &sender);
            let went_on = state.go_on_in_chat(actor.pane, actor.by.origin);
            respond.answer(went_on.map(|id| state.group_member_went_on(actor.pane, id)))
        }
        ChatCall::TrustChatFolder(actor, respond) => {
            let mut state = locked();
            let sender = state.chat_sender(actor.by);
            state.person_acts_on(actor.pane, &sender);
            let trusted = state.in_chat(actor.pane, |chat| chat.trust(sender.clone()));
            if trusted.is_ok() {
                // Who works beside it asks about the same folder.
                for other in state.groups.beside(actor.pane) {
                    let _ = state.in_chat(other, |chat| chat.trust(sender.clone()));
                }
            }
            respond.answer(trusted)
        }
        ChatCall::SetChat(request, respond) => respond.answer(locked().set_chat(request)),
        ChatCall::HandOver(request, watch) => handover::serve(requester, request, watch),
        ChatCall::GetChatOffer(request, respond) => {
            let state = Arc::clone(state);
            requester.off_loop_call(Shutdown::Abandons, respond, move || {
                offer::get(&state, request.agent)
            })
        }
        ChatCall::SearchChatFiles(request, respond) => {
            let state = Arc::clone(state);
            requester.off_loop_call(Shutdown::Abandons, respond, move || {
                files::search(&state, &request)
            })
        }
    }
}

/// Waits for the conversation of the Chat in `pane` to be here, which nobody may have looked
/// at lately, and gives the state while it is.
pub(super) fn once_read(
    state: &Mutex<RuntimeState>,
    pane: PaneId,
) -> Result<MutexGuard<'_, RuntimeState>, Failure> {
    let deadline = Instant::now() + READ_WAIT;
    loop {
        let mut state = state.lock().or_abort();
        let chat = state.chat_in(pane)?;
        if chat.is_loaded() {
            return Ok(state);
        }
        // Nothing starts any more that would tell it, and the stop waits for this.
        if state.chats.is_stopping() {
            return Err(stopping());
        }
        let why = match chat.problem() {
            Some(problem) if !chat.has_process() => {
                format!("the conversation cannot be read: {}", problem.message)
            }
            _ if Instant::now() >= deadline => "the conversation is still being read".into(),
            _ => {
                state.with_chat(pane, Chat::load);
                drop(state);
                thread::sleep(READ_POLL);
                continue;
            }
        };
        return Err(Failure::new(kind::UNAVAILABLE, why));
    }
}

fn take_back(state: &Mutex<RuntimeState>, request: ChatMessageRef) -> Result<ChatDraft, Failure> {
    let ChatMessageRef { pane, id, .. } = request;
    // Before it leaves the queue, which is what keeps its images from being swept.
    let images = {
        let state = state.lock().or_abort();
        let ids = state.chat_in(pane)?.needed_images();
        let files = ids.filter_map(|id| images::file(&state.chats.images, pane, id));
        files.collect::<Vec<_>>()
    };
    images::back_in_draft(&images);
    let mut state = state.lock().or_abort();
    let parts = state.in_chat(pane, |chat| chat.take_back(id))?;
    Ok(ChatDraft { parts })
}

impl RuntimeState {
    /// [`Self::with_chat`] for a Call, which hears when there is no Chat.
    pub(super) fn in_chat<T>(
        &mut self,
        pane: PaneId,
        act: impl FnOnce(&mut Chat) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        self.chat_that_stays(pane)?;
        self.with_chat(pane, act).unwrap_or_else(|| Err(stopping()))
    }

    fn answer_request(
        &mut self,
        pane: PaneId,
        request: &EntryId,
        answer: RequestAnswer,
        by: Sender,
    ) -> Result<(), Failure> {
        self.person_acts_on(pane, &by);
        let (line, outcome) = self.in_chat(pane, |chat| {
            chat.answer(request, answer, by.clone())?;
            Ok(chat.answered(request))
        })?;
        if let Some(outcome) = outcome {
            self.group_request_answered(pane, line, outcome, by);
        }
        Ok(())
    }

    fn chat_page(&self, request: ChatPageRequest) -> Result<ChatPage, Failure> {
        let conversation = &self.chat_in(request.pane)?.talk.conversation;
        if conversation.epoch() != request.epoch {
            return Ok(ChatPage {
                void: true,
                ..ChatPage::default()
            });
        }
        let (entries, turns, earlier) = conversation.page(request.before);
        Ok(ChatPage {
            entries,
            turns,
            earlier,
            void: false,
        })
    }

    /// The Requests that wait, one Chat's or every one's, in the order of their Panes.
    fn chat_requests(&self, pane: Option<PaneId>) -> Result<ChatRequests, Failure> {
        let mut panes = match pane {
            Some(pane) => {
                self.chat_in(pane)?;
                vec![pane]
            }
            None => self.chats.slots.keys().copied().collect(),
        };
        panes.sort_unstable();
        let mut room = REQUESTS_BYTES;
        let waiting = panes.into_iter().flat_map(|pane| {
            let chat = self.chats.chat(pane);
            let entries = chat.map(|chat| chat.waiting_requests(&mut room));
            let entries = entries.into_iter().flatten();
            entries.map(|entry| (pane, entry)).collect::<Vec<_>>()
        });
        Ok(waiting.collect())
    }

    fn chat_request_part(&self, query: &ChatRequestPartQuery) -> Result<ChatRequestPart, Failure> {
        let request = self.chat_in(query.pane)?.request(&query.request);
        let data = encode_chat_request(request.ok_or_else(requests::unknown)?);
        let start = usize::try_from(query.offset).unwrap_or(usize::MAX);
        let start = start.min(data.len());
        let end = data.len().min(start + PART_BYTES);
        Ok(ChatRequestPart {
            total: data.len() as u64,
            data: data[start..end].to_vec(),
        })
    }

    fn set_chat(&mut self, change: ChatChange) -> Result<(), Failure> {
        let ChatChange {
            pane,
            agent,
            mode,
            model,
            effort,
            speed,
            ultracode,
            by,
        } = change;
        if let Some(agent) = agent {
            self.is_no_member(pane)?;
            if self.chats.protocol(agent).is_none() {
                return Err(open::no_chat(agent));
            }
            self.in_chat(pane, |chat| chat.set_agent(agent))?;
            self.agent_in_chat(pane, agent, None);
        }
        let settings = Settings {
            mode,
            model,
            effort,
            speed,
            ultracode,
        };
        if settings == Settings::default() {
            return Ok(());
        }
        let sender = self.chat_sender(by);
        self.in_chat(pane, |chat| chat.set(settings, sender))
    }
}
