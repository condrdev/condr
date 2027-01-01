//! A group chat's Pane, which holds its Members' Panes (ADR 0120).

use super::*;

/// A Team at work: its name, and its Members in the order they joined.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupContent {
    pub team: String,
    pub members: Vec<GroupMember>,
}

/// One Agent's place in a group chat. Its Pane holds a Chat and is in no Tab's layout.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupMember {
    pub name: String,
    pub role: String,
    pub leader: bool,
    pub(crate) pane: Pane,
}

impl GroupMember {
    pub(crate) fn new(
        name: String,
        role: String,
        leader: bool,
        pane: PaneId,
        chat: ChatContent,
    ) -> Self {
        let pane = Pane::new(pane, PaneContent::Chat(chat));
        Self {
            name,
            role,
            leader,
            pane,
        }
    }

    pub fn pane(&self) -> PaneId {
        self.pane.id
    }

    pub fn chat(&self) -> &ChatContent {
        self.pane.chat().expect("a Member's Pane holds a Chat")
    }
}

impl GroupContent {
    /// A group chat of `members`, each by its name, its Role, whether it leads and its Chat;
    /// `None` unless just one leads and no two share a name.
    pub fn new(team: String, members: Vec<(String, String, bool, ChatContent)>) -> Option<Self> {
        let first = reserve_ids(members.len().max(1) as u64)?;
        let members = members.into_iter().zip(first..);
        let members = members.map(|((name, role, leader, chat), id)| {
            GroupMember::new(name, role, leader, PaneId(id), chat)
        });
        let group = Self {
            team,
            members: members.collect(),
        };
        group.valid().then_some(group)
    }

    pub fn member(&self, name: &str) -> Option<&GroupMember> {
        self.members.iter().find(|member| member.name == name)
    }

    pub(super) fn valid(&self) -> bool {
        self.members.iter().filter(|member| member.leader).count() == 1
            && self.members.iter().all(|member| member.chat().valid())
            && (self.members.iter().enumerate())
                .all(|(at, member)| self.members[..at].iter().all(|m| m.name != member.name))
    }
}

impl Session {
    /// The group chat whose Member has the Pane.
    pub fn group_of(&self, member: PaneId) -> Option<(&Pane, &GroupMember)> {
        let panes = self.workspaces.iter().flat_map(Workspace::tabs);
        panes.flat_map(Tab::panes).find_map(|pane| {
            let members = &pane.group()?.members;
            Some((pane, members.iter().find(|m| m.pane.id == member)?))
        })
    }

    /// Puts a Member with a Chat of its own in the group chat in `group`.
    pub fn add_group_member(
        &mut self,
        group: PaneId,
        name: String,
        role: String,
        chat: ChatContent,
    ) -> Option<PaneId> {
        if self.pane_count() >= MAX_SNAPSHOT_PANES {
            return None;
        }
        let (workspace, tab, pane) = self.find_pane(group)?;
        let PaneContent::Group(content) =
            &mut self.tab_layout_mut(workspace, tab).panes[pane].content
        else {
            return None;
        };
        let mut members = content.clone();
        let id = PaneId(reserve_ids(1)?);
        members
            .members
            .push(GroupMember::new(name, role, false, id, chat));
        if !members.valid() {
            return None;
        }
        *content = members;
        Some(id)
    }

    /// Takes a Member, never the Leader, out of its group chat.
    pub fn remove_group_member(&mut self, member: PaneId) -> bool {
        let Some(group) = self.group_of(member).map(|(pane, _)| pane.id) else {
            return false;
        };
        let (workspace, tab, pane) = self.find_pane(group).expect("just found");
        let PaneContent::Group(content) =
            &mut self.tab_layout_mut(workspace, tab).panes[pane].content
        else {
            return false;
        };
        let before = content.members.len();
        content
            .members
            .retain(|other| other.pane.id != member || other.leader);
        content.members.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AgentKind;

    fn chat() -> ChatContent {
        ChatContent::new(AgentKind::Claude, PathBuf::from("/repo"))
    }

    fn with_group() -> (Session, WorkspaceId, PaneId) {
        let mut session = Session::new();
        let workspace = session.create_workspace(PathBuf::from("/repo")).unwrap();
        let pane = session.workspaces()[0].tabs()[0].panes()[0].id();
        let member = |name: &str, leader| (name.to_owned(), name.to_owned(), leader, chat());
        let group = vec![member("lead", true), member("dev", false)];
        let group = GroupContent::new("full stack".into(), group).unwrap();
        assert!(session.set_pane_content(pane, PaneContent::Group(group)));
        (session, workspace, pane)
    }

    #[test]
    fn a_member_is_found_by_its_pane_and_has_no_place_in_the_layout() {
        let (mut session, workspace, group) = with_group();
        let dev = session.pane(group).unwrap().group().unwrap().members[1].pane();
        assert!(session.pane(dev).unwrap().chat().is_some());
        assert_eq!(session.workspace_for_pane(dev).unwrap().id(), workspace);
        assert_eq!(session.group_of(dev).unwrap().0.id(), group);
        assert_eq!(session.tab_for_pane(dev).unwrap().panes().len(), 1);
        assert!(!session.focus_pane(dev));
        assert!(session.close_pane(dev).is_none());
        assert!(
            session
                .split_pane(dev, SplitDirection::Horizontal, 0.5)
                .is_none()
        );

        // Its Chat changes as any other's, and becomes nothing else.
        let told = ChatContent {
            session_id: Some("3f1".into()),
            ..chat()
        };
        assert!(session.set_pane_content(dev, PaneContent::Chat(told.clone())));
        assert_eq!(session.pane(dev).unwrap().chat(), Some(&told));
        let shell = PaneContent::Terminal {
            cwd: None,
            agent_resume: None,
        };
        assert!(!session.set_pane_content(dev, shell));
    }

    #[test]
    fn members_join_and_leave_and_the_leader_stays() {
        let (mut session, _, group) = with_group();
        let second = |session: &mut Session, name: &str| {
            session.add_group_member(group, name.into(), "dev".into(), chat())
        };
        let dev_2 = second(&mut session, "dev-2").unwrap();
        assert!(second(&mut session, "dev-2").is_none());
        let leader = session.pane(group).unwrap().group().unwrap().members[0].pane();
        assert!(!session.remove_group_member(leader));
        assert!(session.remove_group_member(dev_2));
        assert!(session.pane(dev_2).is_none());
    }

    #[test]
    fn a_group_survives_its_snapshot_and_closes_with_its_members() {
        let (session, _, group) = with_group();
        let bytes = session.snapshot().to_bytes().unwrap();
        let snapshot = SessionSnapshot::from_bytes(&bytes).unwrap();
        let mut restored = Session::restore(snapshot).unwrap();
        assert_eq!(restored.pane(group), session.pane(group));
        let closed = restored.close_pane(group).unwrap();
        assert_eq!(closed.panes().len(), 3);
    }
}
