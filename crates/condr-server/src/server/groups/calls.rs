//! One `GroupService` Call each (ADR 0120).

use super::super::*;
use super::watch::last;
use super::{Group, Open, Saying, unix_millis};
use condr_core::chat::{Sender, SenderKind};
use condr_core::group::GroupMemberState;
use condr_core::protocol::{
    ChatDraft, Failure, GroupCall, GroupMemberAdd, GroupMemberRemove, GroupMessageRef, GroupPage,
    GroupPageRequest, GroupSend, GroupSent, GroupStart, GroupStarted, GroupStatus, GroupTarget,
    Respond, kind,
};
use condr_core::{ChatContent, GroupContent, PaneContent, Role, Team};
use std::path::Path;

/// How many entries one page has at most.
const MAX_PAGE: usize = 1000;

/// Says whether the connection must close.
pub(in crate::server) fn serve(requester: &Requester, call: GroupCall) -> bool {
    let state = &requester.state;
    let locked = || state.lock().or_abort();
    match call {
        GroupCall::StartGroup(request, respond) => {
            let (state, lifecycle) = (Arc::clone(state), Arc::clone(&requester.lifecycle));
            requester.off_loop_call(Shutdown::Abandons, respond, move || {
                start(&state, &lifecycle, request)
            })
        }
        GroupCall::WatchGroup(target, watch) => {
            let mut runtime = locked();
            match runtime.group_named(target) {
                Ok(group) => runtime.watch_group(state, requester.client_id, group, watch),
                Err(failure) => watch.fail(failure),
            }
        }
        GroupCall::GetGroupEntries(request, respond) => {
            respond.answer(locked().group_page(request))
        }
        GroupCall::GetGroup(target, respond) => respond.answer(locked().group_status(target)),
        GroupCall::SendGroupMessage(request, respond) => {
            locked().send_to_group(request, respond);
            false
        }
        GroupCall::TakeBackGroupMessage(request, respond) => {
            let state = Arc::clone(state);
            requester.off_loop_call(Shutdown::Waits, respond, move || take_back(&state, request))
        }
        GroupCall::AddGroupMember(request, respond) => {
            let (state, lifecycle) = (Arc::clone(state), Arc::clone(&requester.lifecycle));
            requester.off_loop_call(Shutdown::Abandons, respond, move || {
                add_member(&state, &lifecycle, request)
            })
        }
        GroupCall::RemoveGroupMember(request, respond) => {
            let (state, lifecycle) = (Arc::clone(state), Arc::clone(&requester.lifecycle));
            requester.off_loop_call(Shutdown::Abandons, respond, move || {
                remove_member(&state, &lifecycle, request)
            })
        }
        GroupCall::StopGroup(target, respond) => {
            let mut state = locked();
            let stopped = state.group_named(target).map(|group| {
                let (by, _) = state.group_sender(group, target.by);
                state.in_group(group, |group| group.stop(by));
            });
            respond.answer(stopped)
        }
        GroupCall::ContinueGroup(target, respond) => {
            let mut state = locked();
            let went_on = state.group_named(target).and_then(|group| {
                let (by, _) = state.group_sender(group, target.by);
                state.in_group(group, |group| group.go_on(&by))
            });
            respond.answer(went_on)
        }
    }
}

/// Every Agent a Team's Roles name has to have a Chat and be installed.
fn can_work(state: &Mutex<RuntimeState>, roles: &[Role]) -> Result<(), Failure> {
    let installed = launch::installed(state);
    for role in roles {
        state.lock().or_abort().chat_with(role.agent)?;
        if installed.iter().all(|found| found.kind != role.agent) {
            let why = format!("{} is not installed", role.agent.label());
            return Err(Failure::new(kind::AGENT_UNAVAILABLE, why));
        }
    }
    Ok(())
}

fn chat_of(role: &Role, directory: &Path) -> ChatContent {
    let settings = role.settings.clone();
    ChatContent {
        mode: settings.mode,
        model: settings.model,
        effort: settings.effort,
        speed: settings.speed,
        ultracode: settings.ultracode,
        ..ChatContent::new(role.agent, directory.to_owned())
    }
}

/// Commits a change to the layout, whose refusal says why.
fn commit(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    change: impl FnOnce(&mut RuntimeState) -> Result<LayoutEffect, Failure>,
) -> Result<(), Failure> {
    let mut refused = None;
    let committed = Layouts::own(state, lifecycle).commit(|state| {
        change(state).map_err(|failure| {
            let reason = failure.message.clone();
            refused = Some(failure);
            reason
        })
    });
    match (committed, refused) {
        (Ok(_), _) => Ok(()),
        (Err(_), Some(failure)) => Err(failure),
        (Err(reason), None) if lifecycle.is_stopping() => {
            Err(Failure::new(kind::SERVER_STOPPING, reason))
        }
        (Err(reason), None) => Err(rejected(reason)),
    }
}

fn rejected(reason: impl Into<String>) -> Failure {
    Failure::new(kind::REJECTED, reason)
}

fn start(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    request: GroupStart,
) -> Result<GroupStarted, Failure> {
    let GroupStart {
        team,
        workspace,
        message,
        by,
    } = request;
    let (team, workspace) = {
        let state = state.lock().or_abort();
        let team = state.get_team(&team)?;
        let caller = by
            .pane
            .and_then(|pane| state.session.workspace_for_pane(pane));
        let workspace = workspace.or_else(|| caller.map(|workspace| workspace.id()));
        let workspace = workspace.ok_or_else(|| {
            let why = "no Workspace was named, and no Pane of one asks";
            Failure::new(kind::WORKSPACE_NOT_FOUND, why)
        })?;
        request::checked_workspace(&state, workspace).map_err(request::unknown_workspace)?;
        (team, workspace)
    };
    can_work(state, &team.roles)?;
    let mut opened = None;
    commit(state, lifecycle, |state| {
        let (pane, effect) = state.open_group(team, workspace, message, by)?;
        opened = Some(pane);
        Ok(effect)
    })?;
    let group = opened.expect("it was committed");
    let mut state = state.lock().or_abort();
    // After the layout's event, so that no Client hears of an Agent in a Pane it lacks.
    state.group_changed(group);
    let gone = || Failure::new(kind::GROUP_NOT_FOUND, "the group chat closed");
    let tab = state.session.tab_for_pane(group).ok_or_else(gone)?.id();
    Ok(GroupStarted {
        workspace,
        tab,
        group,
    })
}

fn add_member(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    request: GroupMemberAdd,
) -> Result<GroupMemberState, Failure> {
    let GroupMemberAdd { target, role } = request;
    let (group, settings) = {
        let state = state.lock().or_abort();
        let group = state.group_named(target)?;
        let open = &state.groups.open[&group].group;
        open.next_name(&role)?;
        (group, open.role(&role).cloned())
    };
    can_work(state, settings.as_slice())?;
    let mut added = None;
    commit(state, lifecycle, |state| {
        let open = state.groups.open.get(&group).ok_or_else(no_group)?;
        let name = open.group.next_name(&role)?;
        let settings = open.group.role(&role).expect("it has a name for it");
        let root = state
            .session
            .workspace_for_pane(group)
            .ok_or_else(no_group)?;
        let chat = chat_of(settings, root.root_directory());
        let mut candidate = state.session.clone();
        let full = || rejected("the Session has no room for another Pane");
        let pane = candidate
            .add_group_member(group, name, role.clone(), chat)
            .ok_or_else(full)?;
        let effect = commit_layout_candidate(state, candidate, None, None).map_err(rejected)?;
        state.install_member(group, pane);
        added = Some(pane);
        Ok(effect)
    })?;
    let mut state = state.lock().or_abort();
    state.group_changed(group);
    let open = state.groups.open.get(&group).ok_or_else(no_group)?;
    let member = added.and_then(|pane| open.group.member(pane));
    member.ok_or_else(no_group)
}

fn remove_member(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    request: GroupMemberRemove,
) -> Result<(), Failure> {
    let GroupMemberRemove { target, member } = request;
    commit(state, lifecycle, |state| {
        let group = state.group_named(target)?;
        let found = state.groups.open[&group].group.named_state(&member);
        let found = found.ok_or_else(|| {
            let why = format!("the group has no {member}");
            Failure::new(kind::MEMBER_NOT_FOUND, why)
        })?;
        let mut candidate = state.session.clone();
        if !candidate.remove_group_member(found.pane) {
            let why = "the Leader stays as long as the group chat does";
            return Err(Failure::new(kind::NOT_ALLOWED, why));
        }
        let effect = commit_layout_candidate(state, candidate, None, None).map_err(rejected)?;
        state.agent_pane_closed(found.pane);
        state.chat_pane_closed(found.pane);
        state.group_pane_closed(found.pane);
        Ok(effect)
    })
}

fn no_group() -> Failure {
    Failure::new(kind::GROUP_NOT_FOUND, "the group chat closed")
}

fn take_back(state: &Mutex<RuntimeState>, request: GroupMessageRef) -> Result<ChatDraft, Failure> {
    let GroupMessageRef { target, id } = request;
    // Before it leaves the queue, which is what keeps its images from being swept.
    let (group, images) = {
        let state = state.lock().or_abort();
        let group = state.group_named(target)?;
        let ids: Vec<String> = state.groups.open[&group]
            .group
            .images()
            .map(str::to_owned)
            .collect();
        (group, state.chats.images_of_group(group, &ids))
    };
    chats::images::back_in_draft(&images);
    let mut state = state.lock().or_abort();
    let parts = state.in_group(group, |group| group.take_back(id))?;
    Ok(ChatDraft { parts })
}

impl RuntimeState {
    /// Changes a group chat [`Self::group_named`] found, in the same step.
    fn in_group<T>(&mut self, pane: PaneId, act: impl FnOnce(&mut Group) -> T) -> T {
        let open = self.groups.open.get_mut(&pane).expect("it was just found");
        open.group.now = unix_millis();
        let result = act(&mut open.group);
        self.group_changed(pane);
        result
    }

    /// The group chat a Call is about.
    fn group_named(&self, target: GroupTarget) -> Result<PaneId, Failure> {
        let none = |why: String| Err(Failure::new(kind::GROUP_NOT_FOUND, why));
        if let Some(group) = target.group {
            if self.groups.contains(group) {
                return Ok(group);
            }
            return none(format!("Pane {} holds no group chat", group.as_u64()));
        }
        let Some(caller) = target.by.pane else {
            return none("name a group chat with --group; no Pane asks".into());
        };
        if let Some(group) = self.groups.of(caller) {
            return Ok(group);
        }
        let mut groups = self.groups_with(|group| group.requester() == Some(caller));
        if groups.is_empty() {
            let workspace = |pane| Some(self.session.workspace_for_pane(pane)?.id());
            let here = workspace(caller);
            groups = self.groups_with(|_| true);
            groups.retain(|group| here.is_some() && workspace(*group) == here);
        }
        match groups.as_slice() {
            [] => none("no group chat here; name one with --group".into()),
            [group] => Ok(*group),
            several => {
                let ids: Vec<String> = several.iter().map(|it| it.as_u64().to_string()).collect();
                let ids = ids.join(", ");
                let why = format!("name one of the group chats here with --group: {ids}");
                Err(Failure::new(kind::GROUP_REQUIRED, why).with_detail("groups", ids))
            }
        }
    }

    fn group_page(&self, request: GroupPageRequest) -> Result<GroupPage, Failure> {
        let group = self.group_named(request.target)?;
        let entries = self.groups.open[&group].group.entries();
        let before = request.before.unwrap_or(u64::MAX);
        let limit = (request.limit as usize).clamp(1, MAX_PAGE);
        let (entries, earlier) = last(entries.filter(|entry| entry.id < before), limit);
        Ok(GroupPage { entries, earlier })
    }

    fn group_status(&self, target: GroupTarget) -> Result<GroupStatus, Failure> {
        let group = self.group_named(target)?;
        let workspace = self
            .session
            .workspace_for_pane(group)
            .ok_or_else(no_group)?;
        Ok(GroupStatus {
            group,
            workspace: workspace.id(),
            state: self.groups.open[&group].group.state(),
        })
    }

    /// The message is taken once `respond` hears so.
    fn send_to_group(&mut self, request: GroupSend, respond: Respond<GroupSent>) {
        let said = self.group_named(request.target).and_then(|group| {
            self.chats.has_images(group, &request.parts)?;
            let (from, pane) = self.group_sender(group, request.target.by);
            let said = self.in_group(group, |group| group.say(saying(request, from, pane)))?;
            let (to, queued) = (said.to, said.queued);
            Ok(GroupSent { group, to, queued })
        });
        match said {
            Ok(sent) => {
                let group = sent.group;
                self.keep_group(group, Some(Box::new(move || _ = respond.answer(Ok(sent)))));
            }
            Err(failure) => _ = respond.fail(failure),
        }
    }

    /// Puts the group chat in a Tab of its own, with what is said first.
    fn open_group(
        &mut self,
        team: Team,
        workspace: WorkspaceId,
        message: Option<GroupSend>,
        by: condr_core::protocol::Caller,
    ) -> Result<(PaneId, LayoutEffect), Failure> {
        let root = request::checked_root(self, workspace).map_err(request::unknown_workspace)?;
        let members = team.roles.iter().map(|role| {
            let chat = chat_of(role, &root);
            (role.name.clone(), role.name.clone(), role.leader, chat)
        });
        let full = || rejected("the Session has no room for another Pane");
        let content = GroupContent::new(team.name.clone(), members.collect()).ok_or_else(full)?;
        let mut candidate = self.session.clone();
        let tab = candidate.create_tab(workspace, None).ok_or_else(full)?;
        let pane = candidate.tab(tab).and_then(|tab| tab.focused_pane());
        let pane = pane.expect("just made").id();

        // No group is there yet, so its Members are no others'.
        let (from, outside) = self.group_sender(pane, by);
        let mut group = Group::open(team, outside, &content.members, unix_millis());
        if let Some(message) = message {
            group.say(saying(message, from, outside))?;
        }
        let members: Vec<PaneId> = group.panes().collect();
        if !candidate.set_pane_content(pane, PaneContent::Group(content)) {
            return Err(full());
        }
        let effect = commit_layout_candidate(self, candidate, None, None).map_err(rejected)?;
        self.groups.open.insert(pane, Open::new(group));
        for member in &members {
            self.install_chat(*member, None);
        }
        self.chats.keep_group(pane, members);
        Ok((pane, effect))
    }

    /// The Session has the Member's Pane already.
    fn install_member(&mut self, group: PaneId, pane: PaneId) {
        self.install_chat(pane, None);
        self.chats.keep_group(group, [pane]);
        let member = self
            .session
            .group_of(pane)
            .map(|(_, member)| member.clone());
        if let (Some(member), Some(open)) = (member, self.groups.open.get_mut(&group)) {
            open.group.now = unix_millis();
            open.group.joined(&member);
        }
    }
}

/// Only who is no Member says that it joins a Turn: what Members ask each other waits.
fn saying(request: GroupSend, from: Sender, pane: Option<PaneId>) -> Saying {
    Saying {
        id: request.id,
        steer: request.steer && from.kind != SenderKind::TeamMember,
        forwarded: false,
        from,
        pane,
        parts: request.parts,
        to: request.to,
        reply_to: request.reply_to,
    }
}
