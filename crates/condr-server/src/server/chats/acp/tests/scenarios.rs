//! Every recording, played live and read again.

use super::*;
use condr_core::chat::{ChatChoice, ContextUse, Entry};
use condr_core::{DiffLineKind, text_hunks};

/// What a second message during a Turn does, which a Chat never sends: that one Agent refuses
/// it, one queues it and one drops the first for it is why.
const NOT_SENT: &str = "busy";
/// One with paths, which are the platform's.
const LINKS: &str = "file";

fn scenarios(agent: AgentKind) -> Vec<String> {
    let files = std::fs::read_dir(recordings(agent)).unwrap();
    let names = files.filter_map(|file| {
        let name = file.unwrap().file_name().into_string().unwrap();
        name.strip_suffix(".jsonl").map(str::to_owned)
    });
    let mut names: Vec<_> = names
        .filter(|name| ![NOT_SENT, LINKS].contains(&&**name))
        .collect();
    names.sort_unstable();
    names
}

/// How a conversation read again differs from what the Chat saw. Its ids are others, and so
/// is who began a Turn, which no Agent tells again.
fn differences(live: &Kept, loaded: &Kept) -> String {
    let [live, loaded] = [live, loaded].map(|kept| kept.shown().replace(" by itself", ""));
    let mut found = String::new();
    for line in text_hunks(&live, &loaded)
        .iter()
        .flat_map(|hunk| &hunk.lines)
    {
        let mark = match line.kind {
            DiffLineKind::Added => "+",
            DiffLineKind::Removed => "-",
            _ => continue,
        };
        found += &format!("{mark} {}\n", line.text);
    }
    found
}

/// Every recording of an Agent as a Chat shows it, and what differs once it is read again,
/// against `shown/`. `CONDR_UPDATE_SNAPSHOTS=1` writes those anew, to be read line by line.
#[track_caller]
fn check(agent: AgentKind) {
    let mut shown = String::new();
    for scenario in scenarios(agent) {
        shown += &format!("# {scenario}\n\n");
        let mut chats = replay(agent, &scenario);
        for chat in &chats {
            if let Some(problem) = &chat.problem {
                shown += &format!("{:?}: {}\n", problem.kind, line(&problem.message));
            }
            shown += &format!("{}\n", chat.shown());
            // The Agent was never told of a message twice, nor lost one.
            assert!(chat.undelivered.is_empty());
            assert!(chat.ready || chat.problem.is_some());
        }
        let last = chats.pop().unwrap();
        if last.session.is_some() && last.ready {
            let differs = differences(&last, &load(agent, &scenario));
            if !differs.is_empty() {
                shown += &format!("Read again:\n{differs}\n");
            }
        }
    }
    let name = format!("{}.txt", agent.spec().executable);
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/server/chats/acp/tests/shown")
        .join(name);
    if std::env::var_os("CONDR_UPDATE_SNAPSHOTS").is_some() {
        std::fs::write(&path, &shown).unwrap();
    }
    let before = std::fs::read_to_string(&path).unwrap_or_default();
    // A checkout on Windows may have other ends of lines.
    let before = before.replace("\r\n", "\n");
    let changed = text_hunks(&before, &shown);
    assert!(changed.is_empty(), "{path:?} differs: {changed:#?}");
}

#[test]
fn opencode() {
    check(AgentKind::OpenCode);
}

#[test]
fn grok() {
    check(AgentKind::Grok);
}

#[test]
fn oh_my_pi() {
    check(AgentKind::Omp);
}

#[test]
fn antigravity() {
    check(AgentKind::Antigravity);
}

#[test]
fn qwen() {
    check(AgentKind::Qwen);
}

#[test]
fn kimi() {
    check(AgentKind::Kimi);
}

#[test]
fn codebuddy() {
    check(AgentKind::CodeBuddy);
}

#[test]
fn mimo() {
    check(AgentKind::MiMo);
}

#[test]
fn minimax() {
    check(AgentKind::MiniMax);
}

/// Windows has no such path as the recordings do.
#[cfg(unix)]
#[test]
fn files_go_as_links_and_come_back() {
    let live = "user says: [a note.txt] [notes] scenario short\n";
    let again = [
        (
            AgentKind::OpenCode,
            "user says: scenario short [a note.txt] [notes]\n",
        ),
        (AgentKind::Grok, live),
        (AgentKind::Antigravity, live),
        (
            AgentKind::Qwen,
            "user says: scenario short [a note.txt] [notes]\n",
        ),
        // It keeps the text it made of them.
        (
            AgentKind::Omp,
            "user says: a note.txt//notes//scenario short\n",
        ),
        (
            AgentKind::Kimi,
            "user says: /condr-chat/work/a note.txt//condr-chat/work/notes/scenario short\n",
        ),
        (AgentKind::CodeBuddy, live),
        (AgentKind::MiMo, live),
        (
            AgentKind::MiniMax,
            "user says: Referenced resource: a note.txt (file:///condr-chat/work/a%20note.txt)//Referenced resource: notes (file:///condr-chat/work/notes)//scenario short\n",
        ),
    ];
    for (agent, again) in again {
        assert!(played(agent, LINKS).shown().contains(live));
        let shown = load(agent, LINKS).shown();
        assert!(shown.contains(again), "{shown}");
    }
}

/// What an Agent offers, one line each: its modes, its models with their efforts, and its
/// commands; then what is in use once all of that was changed.
#[test]
fn what_an_agent_offers_and_uses() {
    let offered = |agent| {
        let Kept {
            offer,
            settings,
            context,
            ..
        } = played(agent, "settings").kept;
        // Qwen Code's command has another name, and is one among the others.
        assert_eq!(offer.abilities.compact, agent != AgentKind::Qwen);
        assert!(!offer.abilities.steer);
        assert!(offer.models.iter().all(|model| model.takes_images));
        let ids = |choices: &[ChatChoice]| {
            let ids = choices.iter().map(|choice| choice.id.as_str());
            ids.collect::<Vec<_>>().join(" ")
        };
        let models = offer.models.iter().map(|model| match &*model.efforts {
            [] => model.id.clone(),
            efforts => format!("{} [{}]", model.id, ids(efforts)),
        });
        let models = models.collect::<Vec<_>>().join(", ");
        let commands = offer.commands.iter().map(|command| command.name.as_str());
        let commands = commands.collect::<Vec<_>>().join(" ");
        let uses = [settings.mode, settings.model, settings.effort];
        let uses = uses.map(|setting| setting.unwrap_or("-".into())).join(" ");
        let ContextUse { used, total } = context.unwrap();
        let modes = ids(&offer.modes);
        format!("{modes}\n{models}\n{commands}\n{uses} {used}/{total}")
    };
    // The recordings keep a few of each.
    assert_eq!(
        offered(AgentKind::OpenCode),
        "build plan\n\
         fake/fake-model, fake/other-model [low medium high default], opencode/big-pickle\n\
         init review goal compact\n\
         plan fake/other-model max 1750/200000"
    );
    assert_eq!(
        offered(AgentKind::Grok),
        "\n\
         grok-4.6, grok-4.5, fake-model, other-model [minimal low medium]\n\
         compact always-approve context\n\
         - other-model xhigh 1750/200000"
    );
    assert_eq!(
        offered(AgentKind::Omp),
        "default plan\n\
         fake/fake-model, fake/other-model [off auto minimal]\n\
         security plan compact\n\
         plan fake/other-model max 1700/128000"
    );
    assert_eq!(
        offered(AgentKind::Antigravity),
        "default accept-edits plan\n\
         gemini-4-neon, gemini-4-carbon, gemini-4-hydrogen, gemini-3.1-pro [low high]\n\
         goal compact schedule\n\
         plan gemini-3.1-pro low 1050/1048576"
    );
    assert_eq!(
        offered(AgentKind::Qwen),
        "plan default auto-edit\n\
         fake-model(openai), other-model(openai) [none default low]\n\
         status advisor tasks\n\
         yolo other-model(openai) max 1000/200000"
    );
    assert_eq!(
        offered(AgentKind::Kimi),
        "default plan auto yolo\n\
         fake, other\n\
         compact status usage\n\
         yolo other - 1750/200000"
    );
    assert_eq!(
        offered(AgentKind::CodeBuddy),
        "default acceptEdits plan\n\
         custom-local:fake-model, custom-local:other-model [disabled minimal low]\n\
         background bg branch compact\n\
         fullAccess custom-local:other-model max 1000/200000"
    );
    assert_eq!(
        offered(AgentKind::MiMo),
        "build plan\n\
         fake/other-model, fake/fake-model, xiaomi/mimo-v2.6-pro-ultraspeed\n\
         init review dream compact\n\
         plan fake/other-model - 1500/200000"
    );
    assert_eq!(
        offered(AgentKind::MiniMax),
        "default plan\n\
         minimax/MiniMax-M4, minimax/MiniMax-M3#none-thinking, minimax/MiniMax-M3#thinking, \
         minimax/MiniMax-M3.1-Flash, custom_provider:fake/fake-model, \
         custom_provider:fake/other-model\n\
         help new compact\n\
         plan custom_provider:fake/other-model - 1710/200000"
    );
}

/// Their order is the Agent's, and so are their words.
#[test]
fn a_permission_has_the_options_of_its_agent() {
    let options = |agent| {
        let chat = played(agent, "permission-allow");
        let request = chat.conversation.entries().find_map(Entry::request);
        let options = request.unwrap().options.iter();
        let options = options.map(|option| {
            let label = option.label.as_deref().unwrap();
            format!("{:?}: {label}", option.meaning)
        });
        options.collect::<Vec<_>>()
    };
    assert_eq!(
        options(AgentKind::OpenCode),
        [
            "AllowOnce: Allow once",
            "AllowAlways: Always allow",
            "DenyOnce: Reject"
        ]
    );
    assert_eq!(
        options(AgentKind::Grok),
        [
            "AllowAlways: Yes, and don't ask again for bash commands",
            "AllowOnce: Yes, proceed",
            "DenyOnce: No, and tell Grok what to do differently",
            "DenyAlways: No, and don't ask again for this command"
        ]
    );
    assert_eq!(
        options(AgentKind::Omp),
        [
            "AllowOnce: Allow once",
            "AllowAlways: Always allow",
            "DenyOnce: Reject",
            "DenyAlways: Always reject"
        ]
    );
    assert_eq!(
        options(AgentKind::Antigravity),
        ["AllowOnce: Allow", "DenyOnce: Deny"]
    );
    assert_eq!(
        options(AgentKind::Qwen),
        [
            "AllowAlways: Always Allow in project: git init *",
            "AllowAlways: Always Allow for user: git init *",
            "AllowOnce: Allow",
            "DenyOnce: Reject"
        ]
    );
    assert_eq!(
        options(AgentKind::Kimi),
        [
            "AllowOnce: Approve once",
            "AllowAlways: Approve for this session",
            "DenyOnce: Reject"
        ]
    );
    assert_eq!(
        options(AgentKind::CodeBuddy),
        [
            "AllowAlways: Always Allow",
            "AllowOnce: Allow",
            "DenyOnce: Reject"
        ]
    );
    assert_eq!(
        options(AgentKind::MiMo),
        [
            "AllowOnce: Allow once",
            "AllowAlways: Always allow",
            "DenyOnce: Reject"
        ]
    );
    assert_eq!(
        options(AgentKind::MiniMax),
        [
            "AllowOnce: Allow once",
            "AllowAlways: Always allow",
            "DenyOnce: Deny"
        ]
    );
}

/// An answer is put once at its beginning and once at its end, whatever its length.
#[test]
fn an_answer_grows_by_what_is_new() {
    for (agent, chunks) in [
        (AgentKind::OpenCode, 4),
        (AgentKind::Grok, 16),
        (AgentKind::Omp, 27),
        (AgentKind::Antigravity, 16),
        (AgentKind::Qwen, 8),
        (AgentKind::Kimi, 16),
        (AgentKind::CodeBuddy, 16),
        (AgentKind::MiMo, 16),
        (AgentKind::MiniMax, 16),
    ] {
        let chat = played(agent, "answer");
        let count = |which: fn(&Event) -> bool| chat.events.iter().filter(|e| which(e)).count();
        assert_eq!(count(|event| matches!(event, Event::Put(_))), 2);
        let grown = count(|event| matches!(event, Event::Append { .. }));
        assert_eq!(grown, chunks - 1, "{agent:?}");
    }
}
