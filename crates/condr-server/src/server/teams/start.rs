//! Starting a Team run's Leader and bringing in a Member (ADR 0082), off the lock as a
//! Task's Start runs: plan under the lock, open the Pane, write the Brief, wait for the
//! shell and type the Agent's command. Typing is the commit point: a failure before it
//! closes what this request opened, and nothing after it is undone.

use super::super::launch::{self, Placed};
use super::*;
use condr_core::agent_discovery::AgentInstallation;
use condr_core::{Role, SplitDirection, TabId};

/// A Tab of a run holds at most this many terminal Panes; another Member opens a new one.
const TAB_TERMINALS: usize = 6;

pub(in crate::server) fn run(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    command: TeamCommand,
) -> Result<TeamResponse, TeamError> {
    let Some(_operation) = lifecycle.begin_operation() else {
        return Err(stopping());
    };
    answer_or_fail(
        || match command {
            TeamCommand::Start {
                team,
                workspace,
                message,
                caller,
            } => start(state, lifecycle, &team, workspace, message, caller),
            TeamCommand::Run {
                target,
                caller,
                action: RunAction::AddMember { role, message },
            } => add_member(state, lifecycle, target, caller, &role, message),
            _ => unreachable!("only a Start and an AddMember run here"),
        },
        |reason| Err(error(team_error::INTERNAL_ERROR, reason)),
    )
}

/// What a Brief says besides the reader's own part.
struct Context {
    team: Team,
    run: TeamRunId,
    /// The Task the Workspace holds, its title and the path of its file.
    task: Option<(condr_core::TaskId, String, PathBuf)>,
    /// How the requester reads: its Pane and Agent.
    requester: Option<String>,
    leader: String,
}

/// What a request holds before its commit point: what its plan reserved, the place it
/// opened and the files it wrote. Dropped before the commit, by a failure or a panic, it
/// gives them all back.
struct Held<'a> {
    state: &'a Arc<Mutex<RuntimeState>>,
    placed: Placed<'a>,
    /// What it wrote that no run records: a Start's run directory with its Brief, or an
    /// added Member's Brief in its run's directory.
    files: Option<PathBuf>,
    committed: bool,
    /// Gives back what the plan reserved.
    release: Box<dyn FnMut(&mut RuntimeState) + 'a>,
}

impl<'a> Held<'a> {
    fn new(
        state: &'a Arc<Mutex<RuntimeState>>,
        release: impl FnMut(&mut RuntimeState) + 'a,
    ) -> Self {
        Self {
            state,
            placed: Placed::new(state),
            files: None,
            committed: false,
            release: Box::new(release),
        }
    }

    /// The commit point: nothing is given back.
    fn commit(&mut self) {
        self.committed = true;
        self.placed.keep();
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        (self.release)(&mut self.state.lock().or_abort());
        if let Some(files) = &self.files
            && let Err(io) = if files.is_dir() {
                std::fs::remove_dir_all(files)
            } else {
                std::fs::remove_file(files)
            }
            && io.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!("a failed Team request left {}: {io}", files.display());
        }
        // `placed` closes what was opened as it drops, after this.
    }
}

fn start(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    name: &str,
    workspace: Option<WorkspaceId>,
    message: Option<String>,
    caller: Option<PaneId>,
) -> Result<TeamResponse, TeamError> {
    if let Some(message) = &message {
        check_message(message)?;
    }
    let (team, workspace_id, context) = {
        let mut state = state.lock().or_abort();
        let teams = state.teams()?;
        let team = teams
            .by_name(name)
            .cloned()
            .ok_or_else(|| not_found(name))?;
        let workspace_id = workspace
            .or_else(|| {
                caller.and_then(|pane| state.session.workspace_for_pane(pane).map(|w| w.id()))
            })
            .ok_or_else(|| {
                error(
                    team_error::WORKSPACE_NOT_FOUND,
                    "name the Workspace with --workspace outside a Pane",
                )
            })?;
        if state.session.workspace(workspace_id).is_none() {
            return Err(error(
                team_error::WORKSPACE_NOT_FOUND,
                format!("no Workspace has the id {}", workspace_id.as_u64()),
            ));
        }
        if teams.going(workspace_id).is_some() || teams.starting.contains(&workspace_id) {
            return Err(error(
                team_error::TEAM_RUN_GOING,
                "this Workspace has a Team run going; stop it first",
            ));
        }
        if caller.is_some_and(|pane| teams.member_run(pane).is_some()) {
            return Err(error(
                team_error::NOT_ALLOWED,
                "a Member cannot start a Team run",
            ));
        }
        let run = TeamRunId::from_uuid(uuid::Uuid::now_v7());
        let leader = team.leader().expect("a kept Team has a Leader");
        let context = Context {
            run,
            task: task_of(&state, workspace_id),
            requester: caller.map(|pane| pane_label(&state, pane)),
            leader: format!("{}-1", leader.name),
            team: team.clone(),
        };
        state.teams_mut()?.starting.insert(workspace_id);
        (team, workspace_id, context)
    };
    let mut held = Held::new(state, move |state: &mut RuntimeState| {
        if let Some(teams) = state.teams.as_mut() {
            teams.starting.remove(&workspace_id);
        }
    });
    let leader = team.leader().expect("a kept Team has a Leader").clone();
    let installation = launch::installation(state, leader.agent)?;
    let (tab, pane) = held
        .placed
        .open_tab(lifecycle, workspace_id, team.name.clone())
        .map_err(|reason| error(team_error::AGENT_START_FAILED, reason))?;
    show_team_log(state, lifecycle, workspace_id, pane);
    held.files = Some(state.lock().or_abort().teams()?.run_directory(context.run));
    let mut events = vec![
        TeamLogEvent::Started {
            team: team.name.clone(),
        },
        TeamLogEvent::Joined {
            member: context.leader.clone(),
            role: leader.name.clone(),
            pane,
        },
    ];
    if let Some(message) = &message {
        let from = if context.requester.is_some() {
            "requester"
        } else {
            USER
        };
        events.push(briefed(from, &context.leader, message));
    }
    let record = TeamRunRecord {
        id: context.run,
        team: team.clone(),
        workspace: workspace_id,
        task: context.task.as_ref().map(|(id, ..)| *id),
        requester: caller,
        members: vec![MemberRecord {
            name: context.leader.clone(),
            role: leader.name.clone(),
            pane,
            queue: Vec::new(),
        }],
        log: events
            .into_iter()
            .enumerate()
            .map(|(index, event)| TeamLogEntry {
                id: index as u64 + 1,
                at: now_ms(),
                event,
            })
            .collect(),
        ended: false,
        numbers: [(leader.name.clone(), 1)].into(),
        requester_queue: Vec::new(),
        tabs: vec![tab],
    };
    brief_and_start(
        state,
        lifecycle,
        held,
        &installation,
        (context.run, tab),
        (workspace_id, pane),
        (
            &context.leader,
            leader_brief(&context, &leader, message.as_deref()),
        ),
        |state| state.begin_team_run(record),
    )
}

/// Where the next Member goes: beside the largest terminal of the run's last Tab with room,
/// or in a Tab of its own.
enum Place {
    Split {
        pane: PaneId,
        direction: SplitDirection,
        tab: TabId,
    },
    NewTab {
        name: String,
    },
}

fn place(state: &RuntimeState, record: &TeamRunRecord) -> Place {
    for tab_id in record.tabs.iter().rev() {
        let Some(tab) = state.session.tab(*tab_id) else {
            continue;
        };
        let terminals = tab
            .panes()
            .iter()
            .filter(|pane| pane.is_terminal())
            .map(|pane| pane.id())
            .collect::<Vec<_>>();
        if terminals.is_empty() || terminals.len() >= TAB_TERMINALS {
            continue;
        }
        let largest = tab
            .pane_rects()
            .into_iter()
            .filter(|rect| terminals.contains(&rect.id))
            .max_by(|a, b| {
                let area = |rect: &condr_core::PaneRect| {
                    (rect.right - rect.left) * (rect.bottom - rect.top)
                };
                area(a).total_cmp(&area(b))
            });
        let Some(largest) = largest else {
            continue;
        };
        // Split along the longer side, as the terminal measures it on screen.
        let wide = state.terminals.get(largest.id).is_none_or(|terminal| {
            let size = terminal.size();
            u32::from(size.columns) * u32::from(size.cell_width.max(1))
                >= u32::from(size.rows) * u32::from(size.cell_height.max(1))
        });
        return Place::Split {
            pane: largest.id,
            direction: if wide {
                SplitDirection::Horizontal
            } else {
                SplitDirection::Vertical
            },
            tab: *tab_id,
        };
    }
    Place::NewTab {
        name: format!("{} · {}", record.team.name, record.tabs.len() + 1),
    }
}

fn add_member(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    target: RunTarget,
    caller: Option<PaneId>,
    role_name: &str,
    message: Option<String>,
) -> Result<TeamResponse, TeamError> {
    if let Some(message) = &message {
        check_message(message)?;
    }
    let (run, role, name, place, context, from) = {
        let mut state = state.lock().or_abort();
        let run = state.resolve_run(target, caller)?;
        let record = state.going_run(run)?;
        state.check_may_lead(run, caller)?;
        let role = record.team.role(role_name).cloned().ok_or_else(|| {
            error(
                team_error::ROLE_NOT_FOUND,
                format!("{} has no Role {role_name}", record.team.name),
            )
        })?;
        if role.leader {
            return Err(error(
                team_error::NOT_ALLOWED,
                "a run has one Leader; bring in another Role",
            ));
        }
        let teams = state.teams()?;
        let adding = teams.adding.get(&run).copied().unwrap_or_default();
        if record.members.len() as u32 + adding >= record.team.max_members {
            return Err(error(
                team_error::TEAM_FULL,
                format!(
                    "{} runs at most {} Members at once",
                    record.team.name, record.team.max_members
                ),
            ));
        }
        let number = record.numbers.get(&role.name).copied().unwrap_or_default() + 1;
        let name = format!("{}-{number}", role.name);
        let place = place(&state, record);
        let context = Context {
            team: record.team.clone(),
            run,
            task: task_of(&state, record.workspace),
            requester: record.requester.map(|pane| pane_label(&state, pane)),
            leader: leader_of(record).map_or_else(|| "leader".to_owned(), |l| l.name.clone()),
        };
        let from = state.sender(record, caller);
        let workspace = record.workspace;
        let teams = state.teams_mut()?;
        *teams.adding.entry(run).or_default() += 1;
        // Taken now, so a Member that fails to start leaves its number unused.
        let record = teams.runs.get_mut(&run).expect("resolved");
        record.numbers.insert(role.name.clone(), number);
        teams.persist_run(run);
        (run, role, name, (place, workspace), context, from)
    };
    let (place, workspace_id) = place;
    let mut held = Held::new(state, move |state: &mut RuntimeState| {
        if let Some(adding) = state
            .teams
            .as_mut()
            .and_then(|teams| teams.adding.get_mut(&run))
        {
            *adding = adding.saturating_sub(1);
        }
    });
    let installation = launch::installation(state, role.agent)?;
    let failed = |reason| error(team_error::AGENT_START_FAILED, reason);
    let (tab, pane) = match place {
        Place::Split {
            pane,
            direction,
            tab,
        } => (
            tab,
            held.placed
                .split(lifecycle, pane, direction)
                .map_err(failed)?,
        ),
        Place::NewTab { name } => held
            .placed
            .open_tab(lifecycle, workspace_id, name)
            .map_err(failed)?,
    };
    let mut events = vec![TeamLogEvent::Joined {
        member: name.clone(),
        role: role.name.clone(),
        pane,
    }];
    if let Some(message) = &message {
        events.push(briefed(&from, &name, message));
    }
    let member = MemberRecord {
        name: name.clone(),
        role: role.name.clone(),
        pane,
        queue: Vec::new(),
    };
    brief_and_start(
        state,
        lifecycle,
        held,
        &installation,
        (run, tab),
        (workspace_id, pane),
        (
            &name,
            member_brief(&context, &name, &role, message.as_deref()),
        ),
        |state| state.join_team_run(run, tab, member, events),
    )
}

/// Writes `name`'s Brief into the run's directory and starts its Agent in `pane` on it,
/// running `commit` at the commit point. The Member, as the run lists it then.
#[allow(clippy::too_many_arguments)]
fn brief_and_start(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &ServerLifecycle,
    mut held: Held<'_>,
    installation: &AgentInstallation,
    (run, tab): (TeamRunId, TabId),
    place: (WorkspaceId, PaneId),
    (name, brief): (&str, String),
    commit: impl FnOnce(&mut RuntimeState),
) -> Result<TeamResponse, TeamError> {
    let file = state
        .lock()
        .or_abort()
        .teams()?
        .run_directory(run)
        .join(format!("{name}.md"));
    // A Start holds its whole run directory already; a Member, only its own Brief.
    if held.files.is_none() {
        held.files = Some(file.clone());
    }
    crate::persistence::write_private_file(&file, &brief).map_err(|io| {
        error(
            team_error::BRIEF_FAILED,
            format!("cannot write {}: {io}", file.display()),
        )
    })?;
    let prompt = format!(
        "Read {} first: it says your task, your team and your role.",
        file.display()
    );
    launch::start_agent(
        state,
        lifecycle,
        installation,
        (&file, &prompt),
        place,
        |state| {
            held.commit();
            commit(state);
        },
    )?;
    let member = state
        .lock()
        .or_abort()
        .run_status(run)
        .members
        .into_iter()
        .find(|member| member.name == name)
        .ok_or_else(|| {
            error(
                team_error::TEAM_RUN_ENDED,
                "the run ended as the Member started",
            )
        })?;
    Ok(TeamResponse::Member {
        run,
        tab,
        member,
        warnings: hooks_warning(installation.kind).into_iter().collect(),
    })
}

/// Puts the Workspace's Team log beside the Leader; a failure only leaves it elsewhere.
fn show_team_log(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    workspace_id: WorkspaceId,
    leader: PaneId,
) {
    let layouts = Layouts::own(state, lifecycle);
    let shown = layouts.apply(LayoutCommand::ShowViewer {
        workspace_id,
        viewer: condr_core::Viewer::TeamLog,
    });
    let Ok(LayoutResult::ViewerShown { tab_id, pane_id }) = shown else {
        tracing::warn!("the Team log was not shown: {shown:?}");
        return;
    };
    let alone = state
        .lock()
        .or_abort()
        .session
        .tab(tab_id)
        .is_some_and(|tab| tab.panes().len() == 1);
    let tab = if alone {
        Ok(tab_id)
    } else {
        match layouts.apply(LayoutCommand::MovePaneToNewTab { pane_id }) {
            Ok(LayoutResult::TabCreated { tab_id, .. }) => Ok(tab_id),
            Ok(other) => Err(format!("moving the Team log answered {other:?}")),
            Err(reason) => Err(reason),
        }
    };
    let moved = tab.and_then(|tab_id| {
        layouts.apply(LayoutCommand::MoveTabInto {
            tab_id,
            target_pane_id: leader,
            side: condr_core::PaneDirection::Right,
        })
    });
    if let Err(reason) = moved {
        tracing::warn!("the Team log stays in its own Tab: {reason}");
    }
}

/// The Task the Workspace holds: its id, its title and the file its Start wrote.
fn task_of(
    state: &RuntimeState,
    workspace: WorkspaceId,
) -> Option<(condr_core::TaskId, String, PathBuf)> {
    let tasks = state.tasks.as_ref()?;
    let id = tasks.holder(workspace)?;
    Some((id, tasks.get(id)?.title.clone(), tasks.file(id)))
}

/// "Pane 7 (Claude Code)", or "Pane 7" without an Agent.
fn pane_label(state: &RuntimeState, pane: PaneId) -> String {
    match state.agent_info(pane) {
        Some(info) => format!("Pane {} ({})", pane.as_u64(), info.agent.kind.label()),
        None => format!("Pane {}", pane.as_u64()),
    }
}

/// A message a Brief carried, logged as delivered with it.
fn briefed(from: &str, to: &str, text: &str) -> TeamLogEvent {
    TeamLogEvent::Message(TeamMessage {
        from: from.to_owned(),
        to: to.to_owned(),
        text: inline_prefix(text).to_owned(),
        file: None,
        deliveries: vec![Delivery {
            recipient: to.to_owned(),
            state: DeliveryState::Delivered { at: now_ms() },
        }],
    })
}

/// A warning when the Agent's hooks are not installed: unless it reports its own state,
/// messages wait for it forever.
fn hooks_warning(agent: condr_core::AgentKind) -> Option<String> {
    #[cfg(test)]
    {
        let _ = agent;
        None
    }
    #[cfg(not(test))]
    {
        use condr_core::agent_hooks::{HookTarget, HooksAction, HooksState};
        let target = HookTarget::local()?;
        let installed = condr_core::agent_hooks::run(&target, agent, HooksAction::Status)
            .ok()
            .map(|report| report.state);
        (installed != Some(HooksState::Installed)).then(|| {
            format!(
                "{}'s hooks are not installed: unless it reports its own state, messages wait \
                 for it; run `condr agent hooks install {}`",
                agent.label(),
                agent.id()
            )
        })
    }
}

fn section(text: &mut String, title: &str, body: &str) {
    text.push_str(&format!("\n## {title}\n\n{}\n", body.trim_end()));
}

fn common_sections(text: &mut String, context: &Context) {
    section(
        text,
        "Task",
        &match &context.task {
            Some((_, title, file)) => {
                format!("{title}\n\nIts whole description is in {}.", file.display())
            }
            None => "This Workspace holds no Task: the request and the assignments say what \
                     to do."
                .into(),
        },
    );
}

/// The commands every Brief lists, naming `requester` only in a run that has one.
fn team_commands(context: &Context) -> String {
    let to = if context.requester.is_some() {
        "`leader` or `requester`"
    } else {
        "or `leader`"
    };
    format!(
        "- `condr team send <to> \"<text>\"` (or `--message-file -`): to a Member's name, a \
         Role's name (every Member of it), {to}. It returns at once; an answer comes back as a \
         message.\n\
         - `condr team status`: who is in the run, what each is doing, how many messages wait.\n\
         - Messages reach you as lines starting with `[team · from …]` when you are at your \
         prompt."
    )
}

fn leader_brief(context: &Context, role: &Role, message: Option<&str>) -> String {
    let mut text = format!(
        "# Team {}\n\nYou are {}, the Leader of a Team run ({}) in Condr. You bring in \
         Members by Role, hand out the work and put the results together.\n",
        context.team.name, context.leader, context.run
    );
    common_sections(&mut text, context);
    if let Some(requester) = &context.requester {
        section(
            &mut text,
            "Request",
            &format!(
                "{requester} started this run; it is `requester`.\n\n{}",
                message.unwrap_or("It sent no message.")
            ),
        );
    } else {
        section(
            &mut text,
            "Request",
            &format!(
                "The user started this run and talks to you in your Pane: answer them there. \
                 This run has no `requester`.\n\n{}",
                message.unwrap_or("They sent no message yet.")
            ),
        );
    }
    let roles = context
        .team
        .roles
        .iter()
        .filter(|other| !other.leader)
        .map(|other| {
            format!(
                "- `{}` · {} — {}",
                other.name,
                other.agent.label(),
                other.description
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    section(
        &mut text,
        "Roles you can bring in",
        &format!(
            "{}\n\nAt most {} Members at once, you included.",
            if roles.is_empty() {
                "(none)".into()
            } else {
                roles
            },
            context.team.max_members
        ),
    );
    section(
        &mut text,
        "Commands",
        &format!(
            "- `condr team member add <role> \"<assignment>\"` (or `--message-file -`): brings \
             in a Member, named `<role>-<n>`, in a Pane of its own, with that assignment.\n\
             - `condr team member remove <member>`: closes a Member's Pane.\n\
             - `condr team stop [--close-members]`: ends the run.\n{}\n\n\
             Members share this Workspace's files: give each its own part.",
            team_commands(context)
        ),
    );
    section(&mut text, "Your role", &role.prompt);
    text
}

fn member_brief(context: &Context, name: &str, role: &Role, assignment: Option<&str>) -> String {
    let mut text = format!(
        "# Team {}\n\nYou are {name}, a `{}` Member of a Team run in Condr. {} leads it.\n",
        context.team.name, role.name, context.leader
    );
    common_sections(&mut text, context);
    section(
        &mut text,
        "Your assignment",
        assignment.unwrap_or("None yet: wait for a message from the Leader."),
    );
    section(&mut text, "Your role", &role.prompt);
    section(
        &mut text,
        "Reporting",
        &format!(
            "Send your results to the Leader with `condr team send leader \"<text>\"`.\n\
             {}\n\nOther Members share these files: change only what your assignment covers.",
            team_commands(context)
        ),
    );
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use condr_core::AgentKind;

    fn context(requester: Option<&str>) -> Context {
        let role = |name: &str, leader| Role {
            name: name.into(),
            agent: AgentKind::Claude,
            description: String::new(),
            prompt: String::new(),
            leader,
        };
        Context {
            team: Team {
                id: None,
                name: "pair".into(),
                description: String::new(),
                max_members: 4,
                roles: vec![role("lead", true), role("dev", false)],
            },
            run: TeamRunId::from_u128(7),
            task: None,
            requester: requester.map(str::to_owned),
            leader: "lead-1".into(),
        }
    }

    /// ADR 0082: a run started from outside any Pane has the user, not a `requester`, and
    /// its Briefs say so; one started from a Pane names it.
    #[test]
    fn briefs_name_the_requester_only_in_a_run_that_has_one() {
        let lead = &context(None).team.roles[0];
        let dev = &context(None).team.roles[1];
        let leader = leader_brief(&context(None), lead, Some("build it"));
        assert!(
            leader.contains("The user started this run and talks to you in your Pane"),
            "{leader}"
        );
        assert!(leader.contains("build it"), "{leader}");
        assert!(!leader.contains("or `requester`"), "{leader}");
        let member = member_brief(&context(None), "dev-1", dev, None);
        assert!(!member.contains("`requester`"), "{member}");

        let started = context(Some("Pane 3 (Claude Code)"));
        let leader = leader_brief(&started, lead, None);
        assert!(
            leader.contains("Pane 3 (Claude Code) started this run; it is `requester`"),
            "{leader}"
        );
        assert!(leader.contains("`leader` or `requester`"), "{leader}");
        let member = member_brief(&started, "dev-1", dev, None);
        assert!(member.contains("`leader` or `requester`"), "{member}");
    }

    #[test]
    fn the_user_reads_as_the_user_in_a_prompt() {
        let run = TeamRunRecord {
            id: TeamRunId::from_u128(7),
            team: context(None).team,
            workspace: WorkspaceId::from_u64(1),
            task: None,
            requester: None,
            members: Vec::new(),
            log: Vec::new(),
            ended: false,
            numbers: BTreeMap::new(),
            requester_queue: Vec::new(),
            tabs: Vec::new(),
        };
        let message = TeamMessage {
            from: USER.into(),
            to: "lead-1".into(),
            text: "carry on".into(),
            file: None,
            deliveries: Vec::new(),
        };
        assert_eq!(
            prompt_line(&run, &message),
            "[team · from the user] carry on"
        );
    }
}
