//! The Device's Teams (ADR 0082), kept in the Server's state under its lock and written to the
//! store off it. What a Team does at work is its group chat's (`groups`).

use super::*;
use condr_core::protocol::{Failure, TeamCall, kind};
use condr_core::{Team, TeamId};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Teams {
    items: BTreeMap<TeamId, Team>,
    #[cfg(feature = "store")]
    store: Option<Arc<crate::store_writer::StoreWriter>>,
}

impl Teams {
    /// The Device's Teams as the Server's database keeps them, or in memory for a Server
    /// without one.
    pub(super) fn open(stored: &mut super::stored::Stored) -> Self {
        let teams = std::mem::take(&mut stored.teams).into_iter();
        Self {
            items: teams.filter_map(|team| Some((team.id?, team))).collect(),
            #[cfg(feature = "store")]
            store: stored.store.clone(),
        }
    }

    fn persist(&self, id: TeamId) {
        #[cfg(feature = "store")]
        if let Some(store) = &self.store {
            store.schedule_team(id, self.items.get(&id).cloned());
        }
        #[cfg(not(feature = "store"))]
        let _ = id;
    }

    fn by_name(&self, name: &str) -> Option<&Team> {
        self.items.values().find(|team| team.name == name)
    }
}

fn no_teams() -> Failure {
    Failure::new(kind::INTERNAL_ERROR, "this Server was built without Teams")
}

fn not_found(team: &str) -> Failure {
    Failure::new(kind::TEAM_NOT_FOUND, format!("no Team is named {team}"))
}

impl RuntimeState {
    fn teams(&self) -> Result<&Teams, Failure> {
        self.teams.as_ref().ok_or_else(no_teams)
    }

    fn teams_mut(&mut self) -> Result<&mut Teams, Failure> {
        self.teams.as_mut().ok_or_else(no_teams)
    }

    /// Every Team, without its Roles' prompts, by name.
    pub(super) fn list_teams(&self) -> Result<Vec<Team>, Failure> {
        let teams = self.teams()?.items.values();
        let mut teams = teams.map(Team::summary).collect::<Vec<_>>();
        teams.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(teams)
    }

    pub(super) fn get_team(&self, name: &str) -> Result<Team, Failure> {
        let team = self.teams()?.by_name(name);
        team.cloned().ok_or_else(|| not_found(name))
    }

    pub(super) fn delete_team(&mut self, name: &str) -> Result<(), Failure> {
        let teams = self.teams_mut()?;
        let id = teams.by_name(name).and_then(|team| team.id);
        let id = id.ok_or_else(|| not_found(name))?;
        teams.items.remove(&id);
        teams.persist(id);
        Ok(())
    }

    pub(super) fn set_team(&mut self, mut team: Team) -> Result<Team, Failure> {
        let invalid = |message| Failure::new(kind::INVALID_TEAM, message);
        team.validate().map_err(invalid)?;
        let teams = self.teams_mut()?;
        if let Some(id) = team.id
            && !teams.items.contains_key(&id)
        {
            let why = format!("no Team has the id {id}");
            return Err(Failure::new(kind::TEAM_NOT_FOUND, why));
        }
        let mut others = teams.items.values();
        if others.any(|other| other.name == team.name && other.id != team.id) {
            let why = format!("another Team is named {}", team.name);
            return Err(Failure::new(kind::NAME_TAKEN, why));
        }
        let id = *team
            .id
            .get_or_insert_with(|| TeamId::from_uuid(uuid::Uuid::now_v7()));
        teams.items.insert(id, team.clone());
        teams.persist(id);
        Ok(team)
    }
}

/// One `TeamService` Call (ADR 0104), to a Server that keeps Teams: `calls` answers the
/// others. Says whether the connection must close.
pub(super) fn serve(requester: &Requester, call: TeamCall) -> bool {
    let mut state = requester.state.lock().or_abort();
    match call {
        TeamCall::ListTeams((), respond) => respond.answer(state.list_teams()),
        TeamCall::GetTeam(name, respond) => respond.answer(state.get_team(&name)),
        TeamCall::SetTeam(team, respond) => respond.answer(state.set_team(team)),
        TeamCall::DeleteTeam(name, respond) => respond.answer(state.delete_team(&name)),
    }
}
