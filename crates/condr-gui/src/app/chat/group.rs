//! A group chat in its Pane (ADR 0120): the glue between a Device's group chats (`device`,
//! which sends and watches), the view of each on screen (`view`, with what was said in
//! `entries`, the Members in `members`, what is under the conversation in `foot` and what a
//! Member asks in `asked`) and the rest of the app.

mod asked;
mod at_work;
mod device;
mod entries;
mod foot;
mod members;
#[cfg(any(test, all(feature = "test-support", target_os = "macos")))]
pub(in crate::app) mod sample;
mod view;

pub(in crate::app) use self::device::{DeviceGroups, target};
use self::view::GroupFacts;
pub(in crate::app) use self::view::GroupView;
use super::*;
use condr_core::AgentState;
use condr_core::group::GroupUpdate;
use condr_core::protocol::{
    GroupMessageRef, GroupPage, GroupPageRequest, GroupRequest, GroupSend, GroupSent, GroupStarted,
    GroupTarget,
};
use rust_i18n::t;

/// A group chat that closing something ends.
pub(in crate::app) struct ClosedGroup {
    pub(in crate::app) team: String,
    /// Who works in it, as far as that is known.
    names: Vec<String>,
    works: bool,
}

/// What is lost with `groups`.
pub(in crate::app) fn lost_with(groups: &[ClosedGroup]) -> Option<String> {
    let names = match groups {
        [] => return None,
        [group] => group.names.as_slice(),
        _ => &[],
    };
    let lost = match names {
        [] if groups.iter().any(|group| group.works) => t!("group.close.busy"),
        [] => t!("group.close.idle"),
        [name] => t!("group.close.working.one", names = name),
        names => t!("group.close.working.other", names = entries::list(names)),
    };
    Some(lost.into_owned())
}

/// Who is at work, in a line beside a mark that says so: two by name, and how many they are.
pub(in crate::app) fn at_work(names: &[String]) -> Option<String> {
    Some(match names {
        [] => return None,
        [_] | [_, _] => entries::list(names),
        [first, second, ..] => {
            let first = entries::list(&[first.clone(), second.clone()]);
            t!("group.at_work", names = first, count = names.len()).into_owned()
        }
    })
}

impl Condr {
    pub(in crate::app) fn group_view(
        &self,
        key: ConnectionKey,
        pane: PaneId,
    ) -> Option<&Entity<GroupView>> {
        self.chats.groups.get(&(key, pane))
    }

    /// The group chat `pane` is in: itself, or the one whose Member it is.
    pub(in crate::app) fn group_around(&self, key: ConnectionKey, pane: PaneId) -> PaneId {
        let session = self.connection(key).and_then(ServerConnection::session);
        let group = session.and_then(|session| session.group_of(pane));
        group.map_or(pane, |(group, _)| group.id())
    }

    /// What a group chat's view knows of the Session; `None` once the Pane is none.
    fn group_facts(&self, key: ConnectionKey, pane: PaneId) -> Option<GroupFacts> {
        let connection = self.connection(key)?;
        let session = connection.session()?;
        let workspace = session.workspace_for_pane(pane)?;
        let members = &session.pane(pane)?.group()?.members;
        let leader = members.iter().find(|member| member.leader)?;
        let root = workspace.root_directory();
        Some(GroupFacts {
            workspace: workspace.id(),
            root: root.to_path_buf(),
            places: Places::new(root, &leader.chat().directory),
            connected: connection.status == ConnectionStatus::Connected,
            fonts: self.fonts.clone(),
            default_send: self.default_send,
            led_to: self.focus_chat_leads_to(key, pane),
        })
    }

    /// Has a view for the group chat in `pane`, if it is one, and for each Chat that needs.
    pub(super) fn present_group(
        &mut self,
        key: ConnectionKey,
        pane: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facts) = self.group_facts(key, pane) else {
            return;
        };
        let group = match self.group_view(key, pane).cloned() {
            Some(group) => {
                group.update(cx, |group, cx| group.present(window, cx));
                group
            }
            None => {
                let (owner, draft) = (cx.weak_entity(), self.chat_draft(key, pane));
                let group = cx.new(|cx| GroupView::new(owner, key, pane, facts, draft, window, cx));
                self.chats.groups.insert((key, pane), group.clone());
                group
            }
        };
        let wanted = group.read(cx).wanted();
        let chats = wanted.into_iter().filter_map(|member| {
            let chat = self.present_chat(key, member, window, cx)?;
            Some((member, chat))
        });
        let chats: Vec<_> = chats.collect();
        group.update(cx, |group, cx| group.has_chats(chats, window, cx));
    }

    /// The Chats the group chats among `panes` show something of.
    pub(super) fn chats_in_groups(
        &self,
        key: ConnectionKey,
        panes: &HashSet<PaneId>,
        cx: &App,
    ) -> HashSet<PaneId> {
        let groups = panes.iter().filter_map(|pane| self.group_view(key, *pane));
        groups.flat_map(|group| group.read(cx).wanted()).collect()
    }

    /// What closing `pane` ends of a group chat; `None` for a Pane that holds none, and for
    /// one nothing was said in.
    pub(in crate::app) fn group_closed(
        &self,
        key: ConnectionKey,
        pane: PaneId,
        cx: &App,
    ) -> Option<ClosedGroup> {
        let model = &self.connection(key)?.model;
        let content = model.session()?.pane(pane)?.group()?;
        let group = self.group_view(key, pane).map(|group| group.read(cx));
        let works = model.agents().get(&pane).is_some_and(|agent| {
            match agent.state {
                AgentState::Working => true,
                // Who asks is at work; without one the group is paused.
                AgentState::Blocked => agent.detail.is_some(),
                // The others may be.
                AgentState::Error => group.is_some_and(GroupView::is_busy),
                _ => false,
            }
        });
        let mut members = content.members.iter();
        let unused = group.is_some_and(GroupView::is_unused)
            && members.all(|member| model.chat_is_empty(member.pane()));
        (works || !unused).then(|| ClosedGroup {
            team: content.team.clone(),
            names: model.members_at_work(pane),
            works,
        })
    }

    /// Opens the Member in `pane` in its group chat's view.
    pub(in crate::app) fn show_member(
        &mut self,
        key: ConnectionKey,
        pane: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let group = self.group_around(key, pane);
        self.sync_chats(window, cx);
        if let Some(group) = self.group_view(key, group).cloned() {
            group.update(cx, |group, cx| group.open_member(Some(pane), window, cx));
        }
    }

    /// Starts `team` in `workspace`; the Call it went with.
    pub(in crate::app) fn start_group(
        &mut self,
        key: ConnectionKey,
        team: String,
        workspace: WorkspaceId,
    ) -> Option<u64> {
        let connection = self.connection_mut(key)?;
        connection
            .groups
            .start(&mut connection.outbox, team, workspace)
    }

    /// Interrupts every Member.
    pub(in crate::app) fn stop_group(&mut self, key: ConnectionKey, pane: PaneId) {
        self.ask_group(key, GroupRequest::StopGroup(target(pane)));
    }

    /// Sends a request about a group chat; whether it went.
    pub(super) fn ask_group(&mut self, key: ConnectionKey, request: GroupRequest) -> bool {
        self.connection_mut(key)
            .is_some_and(|connection| connection.outbox.call(request).is_some())
    }

    fn send_group_message(&mut self, key: ConnectionKey, message: GroupSend) {
        if let Some(connection) = self.connection_mut(key) {
            connection.groups.send(&mut connection.outbox, message);
        }
    }

    fn watch_group_again(&mut self, key: ConnectionKey, pane: PaneId) {
        if let Some(connection) = self.connection_mut(key) {
            connection.groups.watch_again(&mut connection.outbox, pane);
        }
    }

    // What the Server answers.

    /// A Start's answer; whether the window is to be drawn again for it.
    pub(in crate::app) fn group_started(
        &mut self,
        key: ConnectionKey,
        id: u64,
        outcome: Result<GroupStarted, Failure>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.start_answered(key, id, &outcome, cx) {
            return true;
        }
        if let Err(failure) = outcome {
            self.report_error(failure.message, cx);
        }
        false
    }

    /// An update of a group chat's watch, or its end.
    pub(in crate::app) fn group_updated(
        &mut self,
        key: ConnectionKey,
        id: u64,
        target: GroupTarget,
        outcome: Result<GroupUpdate, Failure>,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = target.group else {
            return;
        };
        let view = self.group_view(key, pane).cloned();
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        let Some(view) = view.filter(|_| connection.groups.is_watch(pane, id)) else {
            return;
        };
        match view.update(cx, |view, cx| view.received(outcome, cx)) {
            Received::Applied(()) => {}
            Received::Reopen => connection.groups.watch_again(&mut connection.outbox, pane),
            Received::Ended(_) => connection.groups.watch_ended(&connection.outbox, pane),
        }
    }

    /// The view of the group chat a request named.
    fn group_asked(&self, key: ConnectionKey, target: GroupTarget) -> Option<Entity<GroupView>> {
        self.group_view(key, target.group?).cloned()
    }

    pub(in crate::app) fn group_page_answered(
        &mut self,
        key: ConnectionKey,
        request: GroupPageRequest,
        outcome: Result<GroupPage, Failure>,
        cx: &mut Context<Self>,
    ) {
        if let Some(view) = self.group_asked(key, request.target) {
            let page = outcome.map_err(|failure| failure.message);
            view.update(cx, |view, cx| view.earlier_page(request, page, cx));
        }
    }

    pub(in crate::app) fn group_message_answered(
        &mut self,
        key: ConnectionKey,
        message: GroupSend,
        outcome: Result<GroupSent, Failure>,
        cx: &mut Context<Self>,
    ) {
        if let Some(connection) = self.connection_mut(key) {
            connection.groups.sent(message.id);
        }
        if let Some(view) = self.group_asked(key, message.target) {
            view.update(cx, |view, cx| match &outcome {
                Ok(_) => view.sent(message.id, cx),
                Err(_) => view.unsent(message.id, cx),
            });
        }
        self.chat_done(outcome.map(|_| ()), cx);
    }

    pub(in crate::app) fn group_message_taken_back(
        &mut self,
        key: ConnectionKey,
        GroupMessageRef { target, id }: GroupMessageRef,
        outcome: Result<ChatDraft, Failure>,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            Ok(draft) => {
                if let Some(view) = self.group_asked(key, target) {
                    view.update(cx, |view, cx| view.taken_back(id, draft.parts, cx));
                }
            }
            Err(failure) => self.report_error(failure.message, cx),
        }
    }
}
