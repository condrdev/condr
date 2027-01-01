//! `condr team` (ADR 0082, ADR 0120) from its JSON to what each Member's CLI is told, and what
//! only processes and files show of a group chat: a crash, folder trust, an image, and an
//! Agent in a terminal that hears its answer.

use super::*;
use condr_core::group::read_wake;

fn pair() -> Value {
    json!({
        "name": "pair",
        "description": "a lead and its hands",
        "max_members": 3,
        "roles": [
            {
                "name": "lead",
                "agent": "claude",
                "description": "splits the work",
                "prompt": "Lead the work.",
                "leader": true
            },
            {
                "name": "dev",
                "agent": "claude",
                "description": "writes one part",
                "prompt": "Write your part only.",
                "mode": "plan",
                "ultracode": false
            }
        ]
    })
}

impl Server {
    fn team(&self, team: &Value) -> Value {
        let file = self.root.join("team.json");
        std::fs::write(&file, team.to_string()).unwrap();
        self.run(&["team", "set", "--file", file.to_str().unwrap()])
    }

    /// The group chat of `pair` in a Workspace whose folder is trusted: its Pane, and its
    /// Members'.
    fn group(&self, client: &mut ClientConnection) -> (String, PaneId, PaneId) {
        self.shell(client);
        self.team(&pair());
        let workspace = client.session().unwrap().workspaces()[0].id().as_u64();
        let workspace = workspace.to_string();
        let started = self.run(&["team", "start", "pair", "--workspace", &workspace]);
        let member = |at: usize| {
            let pane = started["members"][at]["pane"].as_u64().unwrap();
            PaneId::from_u64(pane)
        };
        let group = started["group"].as_u64().unwrap().to_string();
        (group, member(0), member(1))
    }

    fn code(&self, pane: Option<PaneId>, args: &[&str]) -> String {
        printed(self.condr(pane, args).output().unwrap()).unwrap_err()
    }

    /// The group's entries but those of who joined, as JSON.
    fn said(&self, group: &str) -> Vec<Value> {
        let mut log = self.run(&["team", "log", "--group", group]);
        let entries = log["entries"].take();
        let entries = entries.as_array().unwrap().iter();
        let entries = entries.filter(|entry| entry["event"] != "joined");
        entries.cloned().collect()
    }

    fn until_said(&self, group: &str, count: usize) -> Vec<Value> {
        until("it is said in the group", || {
            let said = self.said(group);
            (said.len() >= count).then_some(said)
        })
    }

    fn until_group(&self, group: &str, what: &str, ready: impl Fn(&Value) -> bool) -> Value {
        until(what, || {
            let status = self.run(&["team", "status", "--group", group]);
            ready(&status).then_some(status)
        })
    }
}

/// From the JSON of a Team to what two Members of its group chat say, by the command alone.
#[test]
fn a_team_works_by_the_command_alone() {
    let server = Server::new();
    let mut client = server.connect();
    let kept = server.team(&pair());
    assert!(kept["team"].is_string());
    let got = server.run(&["team", "get", "pair"]);
    assert_eq!(got, kept, "it is what was set");
    assert_eq!(got["roles"][1]["prompt"], "Write your part only.");
    assert_eq!(got["roles"][1]["mode"], "plan");
    assert_eq!(got["roles"][1]["ultracode"], false);
    assert_eq!(got["roles"][0]["model"], Value::Null);
    let listed = server.run(&["team", "list"]);
    assert_eq!(listed["teams"][0]["roles"][0]["prompt"], "");
    assert_eq!(
        server.code(None, &["team", "start", "pair"]),
        "workspace_not_found"
    );
    let mut wrong = pair();
    wrong["roles"][1]["agent"] = "copilot".into();
    let file = server.root.join("wrong.json");
    std::fs::write(&file, wrong.to_string()).unwrap();
    let set = ["team", "set", "--file", file.to_str().unwrap()];
    assert_eq!(server.code(None, &set), "invalid_team");

    server.run(&["team", "delete", "pair"]);
    let (group, lead, dev) = server.group(&mut client);
    let panes = server.run(&["pane", "list"]);
    let panes = panes["panes"].as_array().unwrap();
    let pane = panes
        .iter()
        .find(|pane| pane["pane_id"].as_u64() == group.parse().ok());
    let pane = pane.expect("it is in the layout");
    assert_eq!(
        (&pane["kind"], &pane["title"]),
        (&json!("group"), &json!("pair"))
    );
    assert!(
        server.starts().is_empty(),
        "nobody starts before someone speaks"
    );

    let sent = server.run(&["team", "send", "scenario short", "--group", &group]);
    assert_eq!(
        sent,
        json!({ "group": group.parse::<u64>().unwrap(), "to": ["lead"], "queued": false })
    );
    let said = server.until_said(&group, 2);
    assert_eq!(said[0]["from"]["kind"], "user");
    assert_eq!(said[0]["text"], "scenario short");
    assert_eq!(
        said[1]["from"],
        json!({ "kind": "team_member", "name": "lead", "origin": "server" })
    );
    assert_eq!(said[1]["reply"], said[0]["id"]);

    // A Member names nothing: its own group is meant, and what it says is from it.
    let to_dev = ["team", "send", "@dev scenario answer"];
    let sent = printed(server.condr(Some(lead), &to_dev).output().unwrap()).unwrap();
    assert_eq!(sent["to"], json!(["dev"]));
    let said = server.until_said(&group, 5);
    assert_eq!(said[2]["from"]["name"], "lead");
    assert_eq!(said[3]["from"]["name"], "dev");
    assert_eq!(
        said[3]["to"],
        json!(["lead"]),
        "its answer is for who asked"
    );
    assert_eq!(said[4]["from"]["name"], "lead");
    assert_eq!(said[4]["to"], json!([]), "what it makes of it wakes nobody");
    let starts = server.starts();
    assert_eq!(starts.len(), 2);
    let plan = |frame: &Value| frame["request"]["mode"] == "plan";
    assert!(server.told().iter().any(plan), "as its Role says");

    // Each was told how it works, and by whom it was asked.
    let given = server.given();
    let text = |given: &Value| given[0]["text"].as_str().unwrap().to_owned();
    assert!(text(&given[0]).contains("Lead the work."));
    assert!(text(&given[1]).contains("Write your part only."));
    let parts = [MessagePart::Text(text(&given[1]))];
    let asked = read_wake(&parts).expect("the group wrote it");
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].from, "lead");
    assert_eq!(plain_text(&asked[0].parts), "@dev scenario answer");

    let added = [
        "team",
        "member",
        "add",
        "dev",
        "scenario short",
        "--group",
        &group,
    ];
    let added = server.run(&added);
    assert_eq!(added["name"], "dev-2");
    server.until_said(&group, 7);
    let add = ["team", "member", "add", "dev", "--group", &group];
    assert_eq!(server.code(None, &add), "team_full");
    let status = server.run(&["team", "status", "--group", &group]);
    assert_eq!(status["members"].as_array().unwrap().len(), 3);
    assert_eq!(status["members"][1]["pane"], dev.as_u64());
    server.run(&["team", "member", "remove", "dev-2", "--group", &group]);
    let leave = ["team", "member", "remove", "lead", "--group", &group];
    assert_eq!(server.code(None, &leave), "not_allowed");
    let last = server.run(&["team", "log", "--last", "1", "--group", &group]);
    assert_eq!(last["entries"][0]["event"], "left");
    assert_eq!(last["earlier"], true);
    server.run(&["team", "stop", "--group", &group]);
    assert_eq!(
        server.code(None, &["team", "continue", "--group", &group]),
        "nothing_to_continue"
    );
    assert_eq!(
        server.code(None, &["team", "status", "--group", "999"]),
        "group_not_found"
    );
    server.run(&["team", "delete", "pair"]);
    assert_eq!(
        server.code(None, &["team", "get", "pair"]),
        "team_not_found"
    );
    server.run(&["team", "send", "@dev scenario short", "--group", &group]);
    server.until_said(&group, 10);
}

/// A crash between what a Member was given and its answer: nothing goes on by itself, and then
/// the answer is who asked's. The Member's own Request is gone with its process.
#[test]
fn a_group_comes_back_from_a_crash() {
    let mut server = Server::new();
    let mut client = server.connect();
    let (group, _, dev) = server.group(&mut client);
    server.run(&["team", "send", "scenario short", "--group", &group]);
    server.until_said(&group, 2);
    server.run(&[
        "team",
        "send",
        "@dev scenario permission-allow",
        "--group",
        &group,
    ]);
    let blocked = |status: &Value| status["members"][1]["agent_status"] == "blocked";
    server.until_group(&group, "it asks", blocked);
    server.run(&["team", "send", "@dev scenario short", "--group", &group]);
    let before = server.said(&group);
    assert_eq!(before.len(), 3, "the last one waits");
    // The Snapshot is written a moment after.
    thread::sleep(Duration::from_secs(2));
    drop(client);
    server.crash();

    server.start();
    let status = server.run(&["team", "status", "--group", &group]);
    assert_eq!(status["paused"], "restarted");
    assert_eq!(status["queue"][0]["text"], "@dev scenario short");
    assert_eq!(server.said(&group), before);
    let starts = server.starts().len();
    assert_eq!(starts, 2, "nothing starts by itself");
    let client = server.connect();
    let agents = client.overview().agents.iter();
    let agents: Vec<_> = agents
        .map(|agent| (agent.pane_id.as_u64().to_string(), agent.agent.state))
        .collect();
    assert_eq!(agents, [(group.clone(), AgentState::Blocked)]);

    server.run(&["team", "continue", "--group", &group]);
    let said = server.until_said(&group, 6);
    let from = |at: usize| said[at]["from"]["name"].clone();
    assert_eq!(
        (from(3), from(5)),
        (json!("dev"), json!("dev")),
        "{said:#?}"
    );
    assert_eq!(
        said[3]["reply"], said[2]["id"],
        "what it was asked before the crash"
    );
    assert_eq!(said[4]["text"], "@dev scenario short");
    drop(client);
    // And it is the same conversation.
    let mut view = View::open(&server, dev);
    view.until("it is at rest", |model| model.turns().len() >= 3);
}

/// Both Members ask about the folder, and one answer counts for both.
#[test]
fn a_folder_is_trusted_once_for_all_of_a_group() {
    let server = Server::new();
    let mut client = server.connect();
    let workspace = server.workspace(&mut client, &server.work);
    server.team(&pair());
    let workspace = workspace.as_u64().to_string();
    let start = [
        "team",
        "start",
        "pair",
        "@all scenario short",
        "--workspace",
        &workspace,
    ];
    let started = server.run(&start);
    let group = started["group"].to_string();
    let status = server.until_group(&group, "both ask", |status| {
        let members = status["members"].as_array().unwrap().iter();
        members
            .into_iter()
            .all(|member| member["agent_status"] == "blocked")
    });
    assert!(server.starts().is_empty());
    let dev = PaneId::from_u64(status["members"][1]["pane"].as_u64().unwrap());
    call!(
        client,
        TrustChatFolder(ChatActor {
            pane: dev,
            by: me()
        })
    )
    .unwrap();
    let said = server.until_said(&group, 3);
    assert!(
        said.iter().all(|entry| entry["event"] == "message"),
        "{said:#?}"
    );
}

/// What failed says why, and goes on from the Member's own Chat as from the group.
#[test]
fn a_failed_member_is_tried_again_with_its_own_message() {
    let server = Server::new();
    let mut client = server.connect();
    let (group, _, dev) = server.group(&mut client);
    server.run(&[
        "team",
        "send",
        "@dev scenario failed-overloaded",
        "--group",
        &group,
    ]);
    let said = server.until_said(&group, 2);
    assert_eq!(
        (&said[1]["event"], &said[1]["member"]),
        (&json!("failed"), &json!("dev"))
    );
    assert!(!said[1]["detail"].as_str().unwrap().is_empty());
    let pane = dev.as_u64().to_string();
    server.run(&["agent", "continue", &pane]);
    let said = server.until_said(&group, 3);
    assert_eq!(said[2]["from"]["name"], "dev");
    assert_eq!(said[2]["reply"], said[0]["id"]);
}

/// An image the person adds to the group is the Member's to see, and is shown in its Chat.
#[test]
fn a_members_cli_is_given_the_groups_image() {
    let server = Server::new();
    let mut client = server.connect();
    let (group, lead, _) = server.group(&mut client);
    let pane = PaneId::from_u64(group.parse().unwrap());
    let image = server.upload(pane, PNG).unwrap();
    let MessagePart::Image(named) = &image else {
        panic!("an image");
    };
    let send = GroupSend {
        target: GroupTarget::of(pane, me()),
        id: MessageId::from_uuid(uuid::Uuid::now_v7()),
        parts: vec![image.clone(), MessagePart::Text("scenario image".into())],
        to: Vec::new(),
        reply_to: None,
        steer: false,
    };
    client
        .group(GroupRequest::SendGroupMessage(send))
        .unwrap()
        .unwrap();
    server.until_said(&group, 2);
    let given = server.given();
    let parts = given[0].as_array().unwrap();
    assert!(
        parts.iter().any(|part| part["type"] == "image"),
        "{parts:#?}"
    );
    let mut missing = named.clone();
    missing.id = "none".into();
    for pane in [pane, lead] {
        let read = |image: &ChatImage| {
            let id = image.id.clone();
            let target = StreamTarget::ChatImage { pane, id };
            let streams = server.streams();
            let stream = streams.open(target)?;
            stream.opened()?;
            let mut bytes = Vec::new();
            while let Some(chunk) = stream.read()? {
                bytes.extend_from_slice(&chunk);
            }
            Ok::<_, StreamFailure>(bytes)
        };
        assert_eq!(read(named).unwrap(), PNG);
        assert!(read(&missing).is_err());
    }
}

/// An Agent in a terminal opens a group chat and hears in its prompt what is said to it.
#[cfg(unix)]
#[test]
fn an_agent_in_a_terminal_hears_its_answer() {
    let server = Server::new();
    let mut client = server.connect();
    let pane = server.terminal(&mut client, "outside");
    server.team(&pair());
    let start = ["team", "start", "pair", "scenario short"];
    let started = printed(server.condr(Some(pane), &start).output().unwrap()).unwrap();
    assert_eq!(started["requester"], pane.as_u64());
    let group = started["group"].to_string();
    let said = server.until_said(&group, 2);
    assert_eq!(said[0]["pane"], pane.as_u64());
    assert_eq!(said[1]["to"], json!(["outside"]));
    server.shows(pane, "[pair");
}

/// Codex asks for every folder it was not told of, and nobody has to trust the one that is only
/// there to ask it what it offers.
#[test]
fn codex_says_what_it_offers_without_a_chat() {
    let server = Server::with(AgentKind::Codex, |_| {});
    let mut client = server.connect();
    let query = condr_core::protocol::ChatOfferQuery {
        agent: AgentKind::Codex,
    };
    let offer = call!(client, GetChatOffer(query)).unwrap();
    assert!(!offer.models.is_empty());
}
