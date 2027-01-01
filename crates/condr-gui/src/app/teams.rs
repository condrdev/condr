//! What this Client knows of a Device's Teams (ADR 0082): the Teams the Experts page lists
//! and the Team requests in flight. Teams travel only on request.

use super::experts::AgentOffers;
use super::*;
use crate::app::outbox::Outbox;
use condr_core::Team;
use condr_core::protocol::{Failure, TeamRequest, TeamResponse, kind};
use rust_i18n::t;

/// What a Team request was for, so its answer lands where it belongs.
pub(in crate::app) enum TeamPurpose {
    List,
    /// The Team the Experts page shows, by name.
    Get(String),
    Save,
    /// The Team deleted, by name.
    Delete(String),
}

#[derive(Default)]
pub(in crate::app) struct DeviceTeams {
    pub(in crate::app) pending: HashMap<u64, TeamPurpose>,
    /// The Device's Teams without prompts, by name, as last listed; `None` until asked.
    pub(in crate::app) listed: Option<Vec<Team>>,
    pub(in crate::app) offers: AgentOffers,
    /// The Device's Server failed a Team Call as `unsupported`: it predates Teams or was
    /// built without them.
    pub(in crate::app) unsupported: bool,
}

impl DeviceTeams {
    /// The stream is gone, and every answer it held with it.
    pub(in crate::app) fn connection_closed(&mut self) {
        self.pending.clear();
        self.offers.connection_closed();
    }

    /// Asks for the Teams, without their prompts.
    pub(in crate::app) fn list(&mut self, outbox: &mut Outbox) {
        self.send(outbox, TeamRequest::ListTeams(()), TeamPurpose::List);
    }

    /// Sends one Team Call (ADR 0082) and remembers what it was for.
    pub(in crate::app) fn send(
        &mut self,
        outbox: &mut Outbox,
        request: TeamRequest,
        purpose: TeamPurpose,
    ) -> Option<u64> {
        let id = outbox.call(request)?;
        self.pending.insert(id, purpose);
        Some(id)
    }

    /// Takes the answer to the Call `id`. The listed Teams keep their own, and an
    /// `unsupported` says the Server keeps no Teams; any other goes back with what it was
    /// for. An answer nothing waits on is dropped.
    pub(in crate::app) fn receive(
        &mut self,
        id: u64,
        result: Result<TeamResponse, Failure>,
    ) -> Option<(TeamPurpose, Result<TeamResponse, Failure>)> {
        match (self.pending.remove(&id)?, result) {
            (_, Err(failure)) if failure.is(kind::UNSUPPORTED) => {
                self.unsupported = true;
                None
            }
            (TeamPurpose::List, Ok(TeamResponse::ListTeams(teams))) => {
                self.listed = Some(teams);
                None
            }
            answer => Some(answer),
        }
    }
}

impl Condr {
    /// A Team Call's answer.
    pub(in crate::app) fn team_answered(
        &mut self,
        key: ConnectionKey,
        id: u64,
        result: Result<TeamResponse, Failure>,
        cx: &mut Context<Self>,
    ) {
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        let Some(answer) = connection.device_teams.receive(id, result) else {
            return;
        };
        match answer {
            (TeamPurpose::Get(name), Ok(TeamResponse::GetTeam(team))) => {
                self.team_fetched(key, &name, team, cx);
            }
            (TeamPurpose::Save, Ok(TeamResponse::SetTeam(team))) => {
                self.team_saved(key, team, cx);
            }
            (TeamPurpose::Delete(name), Ok(_)) => {
                self.team_deleted(key, &name, cx);
            }
            (TeamPurpose::Save, Err(error)) => {
                self.team_form_refused(key, error, cx);
            }
            (TeamPurpose::Get(name), Err(error)) => {
                self.team_missing(key, &name, error, cx);
            }
            (_, Err(error)) => {
                self.report_error(t!("experts.request_failed", error = error.message), cx);
            }
            (_, Ok(_)) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the app module's glob brings in GPUI's `#[test]` macro.
    use super::{DeviceTeams, TeamPurpose};
    use crate::app::outbox::Outbox;
    use condr_core::Team;
    use condr_core::protocol::{Failure, TeamRequest, TeamResponse};

    fn team(name: &str) -> Team {
        Team {
            id: None,
            name: name.into(),
            description: String::new(),
            max_members: 2,
            roles: Vec::new(),
        }
    }

    #[test]
    fn a_list_keeps_its_teams_and_other_answers_go_back_with_their_request() {
        let (mut outbox, _sent) = Outbox::connected();
        let mut teams = DeviceTeams::default();
        let list = teams
            .send(&mut outbox, TeamRequest::ListTeams(()), TeamPurpose::List)
            .unwrap();
        let get = teams
            .send(
                &mut outbox,
                TeamRequest::GetTeam("Review".into()),
                TeamPurpose::Get("Review".into()),
            )
            .unwrap();
        assert!(
            teams
                .receive(list, Ok(TeamResponse::ListTeams(vec![team("Review")])))
                .is_none()
        );
        assert_eq!(teams.listed.as_ref().map(Vec::len), Some(1));
        assert!(matches!(
            teams.receive(get, Ok(TeamResponse::GetTeam(team("Review")))),
            Some((TeamPurpose::Get(name), Ok(_))) if name == "Review"
        ));
        assert!(
            teams
                .receive(get, Ok(TeamResponse::DeleteTeam(())))
                .is_none()
        );

        // A Server that predates Teams refuses the next one.
        let list = teams
            .send(&mut outbox, TeamRequest::ListTeams(()), TeamPurpose::List)
            .unwrap();
        assert!(teams.receive(list, Err(Failure::unsupported())).is_none());
        assert!(teams.unsupported);
        assert!(teams.pending.is_empty(), "nothing in flight to refuse");
    }
}
