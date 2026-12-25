//! Past conversations (ADR 0115): what the agent CLIs have recorded, read each time with no
//! index of Condr's own.

use super::super::*;
use super::adapter::Past;
use condr_core::AgentKind;
use condr_core::protocol::{ConversationQuery, Conversations, Failure, PastConversation, kind};
use std::path::Path;

/// What a Client that names no number gets at once.
const PAGE: usize = 50;
/// The most of one title a list carries: a page is one frame.
const TITLE_BYTES: usize = 300;

pub(super) fn list(
    state: &Arc<Mutex<RuntimeState>>,
    query: &ConversationQuery,
) -> Result<Conversations, Failure> {
    let folder = (query.workspace)
        .map(|workspace| {
            request::workspace_root(state, workspace).map_err(request::unknown_workspace)
        })
        .transpose()?;
    let agents = match query.agent {
        Some(agent) => vec![agent],
        // One that is not installed has no list to fail.
        None => (launch::installed(state).iter())
            .map(|installation| installation.kind)
            .collect(),
    };
    let search = query.search.as_deref().unwrap_or_default().to_lowercase();
    let mut answer = Conversations::default();
    for agent in agents {
        let protocol = state.lock().or_abort().chats.protocol(agent);
        let Some(protocol) = protocol else {
            continue;
        };
        // One CLI's failure leaves the others' lists alone.
        match answer_or_fail(|| protocol.conversations(folder.as_deref()), Err) {
            Ok(list) => {
                let list = list.into_iter().filter(|past| fits(past, &search));
                answer.conversations.extend(list.map(|(past, _)| past));
            }
            Err(error) => answer.failures.push((agent, error)),
        }
    }
    let key = |past: &PastConversation| {
        let last = std::cmp::Reverse(past.updated_at);
        (last, past.agent as u32, past.session_id.clone())
    };
    answer.conversations.sort_by_cached_key(key);
    if let Some(after) = &query.after {
        // One that moved to the top meanwhile was on the page before: what is older follows.
        let after = position(after)
            .ok_or_else(|| Failure::new(kind::INVALID, "not a page of this list"))?;
        answer.conversations.retain(|past| key(past) > after);
    }
    let limit = match query.limit as usize {
        0 => PAGE,
        limit => limit.min(200),
    };
    if answer.conversations.len() > limit {
        answer.conversations.truncate(limit);
        let last = &answer.conversations[limit - 1];
        answer.next = Some(format!(
            "{}:{}:{}",
            last.updated_at, last.agent as u32, last.session_id
        ));
    }
    for past in &mut answer.conversations {
        past.folder_missing = !past.folder.is_dir();
        past.title
            .truncate(past.title.floor_char_boundary(TITLE_BYTES));
    }
    let state = state.lock().or_abort();
    for past in &mut answer.conversations {
        past.pane = state.conversation_pane(past.agent, &past.session_id, None);
    }
    Ok(answer)
}

fn position(after: &str) -> Option<(std::cmp::Reverse<u64>, u32, String)> {
    let mut parts = after.splitn(3, ':');
    let updated_at = parts.next()?.parse().ok()?;
    let agent = parts.next()?.parse().ok()?;
    Some((std::cmp::Reverse(updated_at), agent, parts.next()?.into()))
}

/// Every word of `search` is in the title, the first message, the folder or the branch.
fn fits((past, opening): &Past, search: &str) -> bool {
    let folder = past.folder.to_string_lossy();
    let branch = past.branch.as_deref().unwrap_or_default();
    let text = format!("{}\n{opening}\n{folder}\n{branch}", past.title).to_lowercase();
    search.split_whitespace().all(|word| text.contains(word))
}

/// The one of `agent`'s conversations with this id.
pub(super) fn find(
    state: &Mutex<RuntimeState>,
    agent: AgentKind,
    session_id: &str,
) -> Result<PastConversation, Failure> {
    let protocol = state.lock().or_abort().chats.protocol(agent);
    let protocol = protocol.ok_or_else(|| super::open::no_chat(agent))?;
    let conversations = protocol.conversations(None);
    let conversations = conversations.map_err(|error| Failure::new(kind::IO, error))?;
    let mut conversations = conversations.into_iter();
    let found = conversations.find(|(past, _)| past.session_id == session_id);
    found.map(|(past, _)| past).ok_or_else(|| {
        let message = format!("{} has no conversation {session_id}", agent.label());
        Failure::new(kind::CONVERSATION_NOT_FOUND, message)
    })
}

/// Whether `inner` is `folder` or below it, however either is spelled.
pub(super) fn holds(folder: &Path, inner: &Path) -> bool {
    let real = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    inner.starts_with(folder) || real(inner).starts_with(real(folder))
}
