//! A Chat's Pane (ADR 0115) in each of its states: the Agent's side is made up, and put
//! straight into the Client's view; no Server and no CLI has any of it.

use super::chat_start::PANE_MENU;
use super::*;
use crate::app::chat::sample::{Sample, permission};
use condr_client::chat::Received;
use condr_core::chat::{
    AllowRule, ChatHistory, ChatImage, ChatModel, ChatPhase, ChatProblem, ChatProblemKind,
    ChatQueue, EntryContent, EntryStatus, FAST_SPEED, Marker, MarkerKind, MessageId, MessagePart,
    OptionMeaning, Origin, PauseReason, Question, QuestionFormat, QuestionOption, QueuedMessage,
    RequestContent, RequestKind, RequestOption, RequestOutcome, RequestState, RuleReach,
    RunningStep, Sender, SenderKind, TodoItem, TodoStatus, ToolCategory, ToolDiff, Turn,
    TurnOutcome, diff_stat, parse_unified_diff,
};
use condr_core::protocol::{ChatFile, Failure, kind};
use condr_core::{AgentState, ChatContent, GitChangeStatus};

struct Stage<'a> {
    window: AnyWindowHandle,
    view: &'a Entity<Condr>,
    pane: PaneId,
    root: PathBuf,
    directory: &'a std::path::Path,
}

impl Stage<'_> {
    /// Shows `sample` as the Pane's Chat, new each time.
    fn show(&self, cx: &mut VisualTestAppContext, sample: &Sample) {
        self.show_in(cx, sample, self.root.clone());
    }

    fn show_in(&self, cx: &mut VisualTestAppContext, sample: &Sample, directory: PathBuf) {
        let mut chat = ChatContent::new(AgentKind::Claude, directory);
        if !sample.state.empty {
            chat.session_id = Some("0f3a9c1e".into());
            chat.title = Some("Preview Pane flashes on reconnect".into());
        }
        let title = chat.title.clone();
        // The Agent as the Server tells it to every Client, watching or not.
        let first = sample
            .state
            .requests
            .first()
            .and_then(|id| sample.entries.iter().find(|entry| entry.id == *id));
        let (state, detail) = match (&sample.state.phase, first) {
            (ChatPhase::Problem(problem), _) => {
                let waits = problem.kind == ChatProblemKind::FolderNotTrusted;
                let state = [AgentState::Error, AgentState::Blocked][usize::from(waits)];
                (state, Some(problem.message.clone()))
            }
            (_, Some(request)) => match &request.content {
                EntryContent::Request(RequestContent {
                    kind: RequestKind::Permission { title, .. },
                    ..
                }) => (AgentState::Blocked, Some(title.clone())),
                _ => (AgentState::Blocked, None),
            },
            _ if sample.state.turn.is_some() => (AgentState::Working, None),
            _ => (AgentState::Idle, None),
        };
        let agent = AgentSnapshot {
            session_id: chat.session_id.clone(),
            kind: chat.agent,
            state,
            detail: detail.filter(|detail| !detail.is_empty()),
        };
        self.tell(cx, title, Some(agent));
        let (pane, sample) = (self.pane, sample.update());
        update(cx, self.window, self.view, move |this, window, cx| {
            this.put_chat(1, pane, chat, window, cx);
            let chat = this.chat_view(1, pane).unwrap().clone();
            chat.update(cx, |chat, cx| {
                for (id, width, height) in SHOTS {
                    chat.put_image(id, drawn(width, height), cx);
                }
                assert!(matches!(
                    chat.received(Ok(sample), cx).0,
                    Received::Applied(_)
                ));
            });
        });
        // The form of a question is made as it is drawn, and takes the keyboard then.
        update(cx, self.window, self.view, move |this, window, cx| {
            let focus = this.chat_view(1, pane).unwrap().focus_handle(cx);
            focus.focus(window, cx);
        });
        // Markdown past a few lines is read off the UI thread.
        settle(cx, self.window);
    }

    /// The Pane's title and Agent, as the Server's events have them.
    fn tell(
        &self,
        cx: &mut VisualTestAppContext,
        title: Option<String>,
        agent: Option<AgentSnapshot>,
    ) {
        let pane_id = self.pane;
        update(cx, self.window, self.view, move |this, _, cx| {
            let connection = this.connection_mut(1).unwrap();
            for event in [
                SessionEvent::TerminalTitleChanged { pane_id, title },
                SessionEvent::AgentChanged { pane_id, agent },
            ] {
                connection.put_event(event).unwrap();
            }
            cx.notify();
        });
    }

    fn chat(
        &self,
        cx: &mut VisualTestAppContext,
        change: impl FnOnce(
            &mut super::super::chat::ChatView,
            &mut Context<super::super::chat::ChatView>,
        ),
    ) {
        let pane = self.pane;
        update(cx, self.window, self.view, move |this, _, cx| {
            this.chat_view(1, pane).unwrap().update(cx, change);
        });
    }

    fn shot(&self, cx: &mut VisualTestAppContext, name: &str) {
        shot(cx, self.window, self.directory, name);
    }

    /// The same state on the light theme.
    fn light(&self, cx: &mut VisualTestAppContext, name: &str) {
        let appearance = cx.read(|app| self.view.read(app).appearance);
        cx.update(|cx| apply_appearance(Appearance::Light, None, cx));
        settle(cx, self.window);
        self.shot(cx, name);
        cx.update(|cx| apply_appearance(appearance, None, cx));
        settle(cx, self.window);
    }
}

/// The images there are, by id, and how large each is. Any other is gone.
const SHOTS: [(&str, u32, u32); 7] = [
    ("flash", 640, 400),
    ("window", 1440, 900),
    ("phone", 590, 1278),
    ("sidebar", 300, 900),
    ("icon", 64, 64),
    ("wide", 1600, 420),
    ("dialog", 900, 700),
];

fn drawn(width: u32, height: u32) -> Vec<u8> {
    let mut file = std::io::Cursor::new(Vec::new());
    RgbaImage::from_fn(width, height, |x, y| {
        image::Rgba([
            (x * 200 / width) as u8 + 40,
            (y * 160 / height) as u8 + 60,
            220,
            255,
        ])
    })
    .write_to(&mut file, image::ImageFormat::Png)
    .unwrap();
    file.into_inner()
}

fn edited(path: &str, patch: &str) -> ToolDiff {
    let hunks = parse_unified_diff(patch);
    ToolDiff {
        path: path.into(),
        old_path: None,
        status: GitChangeStatus::Modified,
        stat: diff_stat(&hunks),
        hunks,
    }
}

const PREVIEW: &str = "@@ -41,7 +41,8 @@ impl Preview {\n     fn settle_bootstrap(&mut self, \
key: ConnectionKey) {\n         let path = self.path.clone();\n-        self.content.clear();\n\
-        self.request(key, path);\n+        // The old content stays until the new one is \
here.\n+        self.stale = true;\n+        self.request(key, path);\n     }\n \n     fn \
arrived(&mut self, content: Content) {\n";
const DIFF: &str = "@@ -210,4 +210,5 @@ impl DiffPane {\n     fn bootstrapped(&mut self) \
{\n-        self.hunks.clear();\n+        self.stale = true;\n+        self.request();\n     \
}\n }\n";

const FOUND: &str = "It is cleared too early. After a reconnect `settle_bootstrap` empties the \
Pane first and asks afterwards, and a round trip lies between the two:\n\n```rust\nfn \
settle_bootstrap(&mut self, key: ConnectionKey) {\n    self.preview.clear();          // the \
old content goes here\n    self.request_preview(key, cx); // the new one takes a round \
trip\n}\n```\n\nThere are two ways:\n\n- **Keep the old content**, marked as stale, until the \
new one is here. A small change, and the scroll position stays.\n- Clear it and show a \
placeholder. Simpler, but it flashes at every reconnect.\n\nI suggest the first.";
const FOUND_ZH: &str = "原因是清得太早。重连后 `settle_bootstrap` 先清空，再去请求，中间隔着一次往返：\
\n\n```rust\nfn settle_bootstrap(&mut self, key: ConnectionKey) {\n    self.preview.clear();\
          // 旧内容在这里清掉\n    self.request_preview(key, cx); // 新内容要等一次往返\n}\n```\
\n\n有两种改法：\n\n- **留着旧内容**，标成过期，等新内容到了再换。改动小，滚动位置也不丢。\n- \
清空后显示占位。更简单，但每次重连都会闪一下。\n\n我建议第一种。";

fn picture() -> MessagePart {
    MessagePart::Image(shot_named("flash"))
}

fn shot_named(id: &str) -> ChatImage {
    ChatImage {
        id: id.into(),
        mime: "image/png".into(),
        name: Some(format!("{id}.png")),
        bytes: 48_000,
    }
}

/// A Turn that looks at `shots` in one row and at one in a row of its own.
fn looking(shots: &[&str]) -> Sample {
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Completed, 64);
    let asked = sample.user("Does the new dialog look right in each of these?");
    if let EntryContent::User(message) = &mut asked.content {
        message.parts.insert(0, picture());
        message
            .parts
            .insert(1, MessagePart::Image(shot_named("sidebar")));
    }
    sample.tool(ToolCategory::Run, "script/screenshots.sh", |tool| {
        tool.exit_code = Some(0);
    });
    for id in shots {
        sample.tool(ToolCategory::Read, &format!("shots/{id}.png"), |tool| {
            tool.images = vec![ChatImage {
                name: None,
                ..shot_named(id)
            }];
        });
    }
    sample.answer("Four of them do. The dialog is cut off at the bottom of the last one.");
    sample.tool(ToolCategory::Read, "shots/dialog.png", |tool| {
        tool.images = vec![shot_named("dialog")];
    });
    sample.answer("With the fix it fits.");
    sample
}

/// The first Turn, done, and the second message.
fn begun(chinese: bool) -> Sample {
    let say =
        |english: &str, chinese_text: &str| if chinese { chinese_text } else { english }.to_owned();
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Completed, 74);
    sample.user(&say(
        "After a reconnect the Preview Pane flashes the old content, then jumps to the new \
         one. Find out why first, do not change anything yet.",
        "重连之后 Preview Pane 会先闪一下旧内容，再跳到新的。先找原因，别急着改。",
    ));
    sample.thought("The Bootstrap handler is the first place to look.");
    for path in ["preview_pane.rs", "presentation.rs", "server_management.rs"] {
        sample.tool(
            ToolCategory::Read,
            &format!("crates/condr-gui/src/app/{path}"),
            |_| {},
        );
    }
    sample.tool(ToolCategory::Search, "settle_bootstrap", |_| {});
    sample.answer(if chinese { FOUND_ZH } else { FOUND });
    sample
}

fn second(sample: &mut Sample, chinese: bool, outcome: TurnOutcome, seconds: u64) {
    sample.turn(outcome, seconds);
    let text = if chinese {
        "按第一种改，顺便补一个测试。"
    } else {
        "Do the first, and add a test."
    };
    let entry = sample.user(text);
    if let EntryContent::User(user) = &mut entry.content {
        user.parts.insert(0, picture());
    }
    let thought = sample.thought("Marking it stale keeps the scroll position as well.");
    let at = thought.at.unwrap();
    thought.ended_at = Some(at + 4_000);
    sample.tool(
        ToolCategory::Edit,
        "crates/condr-gui/src/app/preview_pane.rs",
        |tool| {
            tool.diffs = vec![edited("crates/condr-gui/src/app/preview_pane.rs", PREVIEW)];
        },
    );
    sample.answer(if chinese {
        "旧内容现在会留到新的到达为止。接着补测试，同时让子 Agent 看看其他 viewer 有没有同样的写法。"
    } else {
        "The old content now stays until the new one arrives. The test is next; a subagent \
         looks for the same in the other viewers meanwhile."
    });
}

const TESTS: &str = "   Compiling condr-gui v0.3.6 (/Users/you/condr/crates/condr-gui)\n    \
Finished `test` profile [optimized] target(s) in 18.42s\n     Running unittests src/main.rs\n\n\
running 12 tests\ntest app::preview_pane::tests::keeps_the_scroll_position ... ok\ntest \
app::preview_pane::tests::marks_stale_on_reconnect ... ok";

fn working(chinese: bool) -> Sample {
    let mut sample = begun(chinese);
    second(&mut sample, chinese, TurnOutcome::Running, 48);
    let subagent = sample.tool(
        ToolCategory::Subagent,
        if chinese {
            "看看其他 viewer 的写法"
        } else {
            "Check the other viewers"
        },
        |_| {},
    );
    subagent.status = EntryStatus::Running;
    let id = subagent.id.clone();
    sample
        .tool(ToolCategory::Search, "fn bootstrapped", |_| {})
        .parent = Some(id.clone());
    let started = sample.turns.last().unwrap().started_at;
    let test = sample.tool(
        ToolCategory::Run,
        "cargo test -p condr-gui preview_pane",
        |tool| tool.output = TESTS.into(),
    );
    test.status = EntryStatus::Running;
    test.at = started.map(|at| at + 27_000);
    let say =
        |english: &str, chinese_text: &str| if chinese { chinese_text } else { english }.to_owned();
    let title = say("Check the other viewers", "看看其他 viewer 的写法");
    sample.state.subagents = vec![RunningStep::new(id, title)];
    let item = |text: String, status| TodoItem { text, status };
    sample.state.todo = vec![
        item(say("Find the cause", "找原因"), TodoStatus::Completed),
        item(
            say(
                "Keep the old content until the new one is here",
                "留着旧内容，等新内容到了再换",
            ),
            TodoStatus::Completed,
        ),
        item(say("Add a test", "补测试"), TodoStatus::Running),
        item(
            say("Check the Diff Pane", "看看 Diff Pane"),
            TodoStatus::Pending,
        ),
        item(say("Run clippy", "跑 clippy"), TodoStatus::Pending),
    ];
    sample
}

const SERVER: &str = " astro  v5.16.0 ready in 420 ms\n\n┃ Local    http://localhost:4321/\n┃ \
Network  use --host to expose\n\n12:04:11 watching for file changes...\n12:04:26 [200] / 38ms\n\
12:04:31 [200] /docs/chats/ 21ms";

/// A Turn that is over, with two commands left running, of which someone stops the second.
fn left_running(chinese: bool) -> Sample {
    let say = |english: &'static str, chinese_text| if chinese { chinese_text } else { english };
    let mut sample = begun(chinese);
    sample.turn(TurnOutcome::Completed, 190);
    sample.user(say(
        "Start the website, and keep checking the crates while I edit.",
        "把网站跑起来，我改代码的时候也一直检查",
    ));
    let mut left = Vec::new();
    for (command, title, output) in [
        ("pnpm dev", say("Run the website", "启动网站"), SERVER),
        (
            "cargo watch -x check",
            say("Check on every change", "改动后自动检查"),
            "",
        ),
    ] {
        let step = sample.tool(ToolCategory::Run, command, |tool| {
            tool.output = output.into()
        });
        step.status = EntryStatus::Running;
        left.push(RunningStep::new(step.id.clone(), title));
    }
    sample.answer(say(
        "The website is at http://localhost:4321, and every change is checked.",
        "网站在 http://localhost:4321，改动后会自动检查。",
    ));
    left[1].stopping = true;
    sample.state.background = left;
    sample
}

/// Commands one after another, with something said between them. The last is at work while
/// `at_work`, else the Turn is done.
fn commands(chinese: bool, at_work: bool) -> Sample {
    let say = |english: &'static str, chinese_text| if chinese { chinese_text } else { english };
    let mut sample = Sample::new();
    let outcome = if at_work {
        TurnOutcome::Running
    } else {
        TurnOutcome::Completed
    };
    sample.turn(outcome, 20);
    sample.user(say(
        "Which version of Swagger does the project use?",
        "项目用的什么版本的 swagger",
    ));
    let run = |sample: &mut Sample, command: &str, output: &str, exit| {
        let entry = sample.tool(ToolCategory::Run, command, |tool| {
            (tool.output, tool.exit_code) = (output.into(), Some(exit));
        });
        entry.ended_at = entry.at.map(|at| at + 3_000);
        if exit != 0 {
            entry.status = EntryStatus::Failed;
        }
    };
    let grep = "grep -rniE 'springdoc|swagger|openapi|knife4j' --include=pom.xml --include=*.yml";
    run(
        &mut sample,
        grep,
        "zsh: no matches found: --include=*.yml",
        1,
    );
    sample.thought("The glob has to be quoted.");
    sample.answer(say(
        "zsh expanded the glob, so grep did not run. Once more, with quotes.",
        "zsh 把没加引号的 glob 展开了，grep 没跑成，加引号重跑。",
    ));
    let git = "git grep -niE 'springdoc|swagger|openapi|knife4j' -- '*pom.xml' '*.yml' '*.yaml'";
    let found = "framework/pom.xml:27: <springdoc.version>3.3.0</springdoc.version>";
    run(&mut sample, git, found, 0);
    sample.thought("The version is a property.");
    let sed = "sed -n 90,105p framework/src/main/resources/defaults.yml; echo ---; sed -n 10,30p \
               service/src/main/resources/application.yml; echo ---; git log --oneline -5 -- \
               framework/pom.xml service/src/main/resources/application.yml | cut -c1-120";
    run(
        &mut sample,
        sed,
        "springdoc:\n  api-docs:\n    enabled: true",
        0,
    );
    if at_work {
        sample.entries.last_mut().unwrap().status = EntryStatus::Running;
    } else {
        sample.answer(say(
            "It uses **springdoc-openapi 3.3.0**, set in `framework/pom.xml:27`.",
            "项目用的是 **springdoc-openapi 3.3.0**，版本定义在 `framework/pom.xml:27`。",
        ));
    }
    sample
}

fn queued(sample: &mut Sample, messages: &[(&str, Sender)], paused: Option<PauseReason>) {
    sample.queue = ChatQueue {
        messages: messages
            .iter()
            .enumerate()
            .map(|(ix, (text, sender))| QueuedMessage {
                id: MessageId::from_u128(900 + ix as u128),
                sender: sender.clone(),
                parts: vec![MessagePart::Text((*text).into())],
                cut: false,
                queued_at: 0,
                command: false,
                replaces: None,
            })
            .collect(),
        paused,
    };
}

fn sender(kind: SenderKind, name: &str) -> Sender {
    Sender {
        kind,
        name: Some(name.into()),
        origin: Origin::Server,
    }
}

const DESKTOP: Sender = Sender::user(Origin::Desktop);

fn done(chinese: bool) -> Sample {
    let mut sample = begun(chinese);
    second(&mut sample, chinese, TurnOutcome::Completed, 192);
    sample.tool(
        ToolCategory::Run,
        "cargo test -p condr-gui preview_pane",
        |tool| {
            tool.output = TESTS.into();
            tool.exit_code = Some(0);
        },
    );
    sample.tool(
        ToolCategory::Edit,
        "crates/condr-gui/src/app/diff_pane.rs",
        |tool| {
            tool.diffs = vec![edited("crates/condr-gui/src/app/diff_pane.rs", DIFF)];
        },
    );
    sample.tool(ToolCategory::Run, "cargo clippy --workspace", |tool| {
        tool.exit_code = Some(0);
    });
    sample.answer(if chinese {
        "改好了，重连时不再闪。\n\n- Preview Pane 把旧内容标成过期，新内容到了才替换，滚动位置不变。\n\
         - Diff Pane 有同样的写法，一起改了。\n- 新测试 `marks_stale_on_reconnect` 覆盖断开和重连。\
         \n\n全部测试和 clippy 都通过。Windows 上没有跑。"
    } else {
        "Done, it no longer flashes on a reconnect.\n\n- The Preview Pane marks its content as \
         stale and replaces it once the new one is here; the scroll position stays.\n- The Diff \
         Pane did the same, so it is changed too.\n- The new test `marks_stale_on_reconnect` \
         covers a disconnect and a reconnect.\n\nAll tests and clippy pass. It was not run on \
         Windows."
    });
    sample
}

fn pushing() -> Sample {
    let mut sample = begun(false);
    second(&mut sample, false, TurnOutcome::Running, 60);
    let call = sample.tool(
        ToolCategory::Run,
        "git push origin preview-reconnect",
        |_| {},
    );
    call.status = EntryStatus::Running;
    let call = call.id.clone();
    let mut kind = permission(
        "git push origin preview-reconnect",
        "git push origin preview-reconnect",
        Some(call),
    );
    if let RequestKind::Permission { reason, .. } = &mut kind {
        *reason = Some("It changes the remote repository".into());
    }
    let entry = sample.request(kind);
    if let EntryContent::Request(request) = &mut entry.content {
        request.options.insert(
            1,
            RequestOption {
                id: "always".into(),
                meaning: OptionMeaning::AllowAlways,
                label: None,
                rule: Some(AllowRule {
                    text: "git push origin *".into(),
                    reach: RuleReach::Folder,
                    in_terminal: true,
                }),
            },
        );
        // Codex names one by the whole command.
        let command = "git push origin preview-reconnect --follow-tags --force-with-lease";
        request.options.insert(
            2,
            RequestOption {
                id: "prefix".into(),
                meaning: OptionMeaning::AllowAlways,
                label: Some(format!(
                    "Yes, and don't ask again for commands that start with `{command}`"
                )),
                rule: Some(AllowRule {
                    text: command.into(),
                    reach: RuleReach::Everywhere,
                    in_terminal: true,
                }),
            },
        );
    }
    sample.state.todo = working(false).state.todo;
    sample
}

fn editing() -> Sample {
    let mut sample = begun(false);
    second(&mut sample, false, TurnOutcome::Running, 61);
    let path = "crates/condr-gui/src/app/diff_pane.rs";
    let call = sample.tool(ToolCategory::Edit, path, |_| {});
    call.status = EntryStatus::Running;
    let call = call.id.clone();
    sample.request(RequestKind::Permission {
        category: ToolCategory::Edit,
        tool: "Edit".into(),
        title: path.into(),
        reason: None,
        input: String::new(),
        diffs: vec![edited(path, DIFF)],
        call: Some(call),
    });
    sample
}

fn planning(chinese: bool) -> Sample {
    let mut sample = begun(chinese);
    second(&mut sample, chinese, TurnOutcome::Running, 80);
    sample.request(RequestKind::PlanReview {
        plan: if chinese {
            "## 重连时不闪\n\n- `preview_pane.rs`：收到 Bootstrap 后标成过期，不清空。\n- \
             `diff_pane.rs`：同样处理。\n- 测试：断开、重连，确认旧内容一直在，直到新内容到达。\n\n\
             ## 不做\n\n- 不改协议，不加新的请求。"
        } else {
            "## No flash on a reconnect\n\n- `preview_pane.rs`: a Bootstrap marks it stale \
             rather than clearing it.\n- `diff_pane.rs`: the same.\n- Test: disconnect, \
             reconnect, and the old content is there until the new one arrives.\n\n## Not \
             done\n\n- No change to the protocol and no new request."
        }
        .into(),
    });
    sample
}

fn option(id: &str, label: &str, description: &str) -> QuestionOption {
    QuestionOption {
        id: id.into(),
        label: label.into(),
        description: Some(description.into()).filter(|text: &String| !text.is_empty()),
        preview: None,
    }
}

fn question(id: &str, text: &str, options: Vec<QuestionOption>) -> Question {
    Question {
        id: id.into(),
        header: None,
        text: text.into(),
        own_words: true,
        options,
        multiple: false,
        format: QuestionFormat::Text,
        secret: false,
        required: false,
    }
}

fn asking(chinese: bool) -> Sample {
    let mut sample = begun(chinese);
    second(&mut sample, chinese, TurnOutcome::Running, 66);
    let first = if chinese {
        question(
            "stale",
            "过期内容怎么显示",
            vec![
                option(
                    "as-is",
                    "照常显示",
                    "重连通常不到一秒，用户察觉不到（推荐）",
                ),
                option("dim", "调淡", "和断线时的 Pane 一致"),
                option("spinner", "标题栏加一个转圈", "多一个状态要画"),
            ],
        )
    } else {
        question(
            "stale",
            "How should stale content look?",
            vec![
                option(
                    "as-is",
                    "As it is",
                    "A reconnect takes less than a second, so no one notices (recommended)",
                ),
                option("dim", "Dimmed", "As a Pane is while the Device is lost"),
                option(
                    "spinner",
                    "A spinner in the header",
                    "One more state to draw",
                ),
            ],
        )
    };
    let mut second = question(
        "where",
        if chinese {
            "还要改哪些 viewer"
        } else {
            "Which other viewers should change?"
        },
        vec![
            option("diff", "Diff Pane", ""),
            option("graph", "Git Graph", ""),
            option("files", "Files", ""),
        ],
    );
    second.multiple = true;
    sample.request(RequestKind::Question {
        message: None,
        questions: vec![first, second],
    });
    sample
}

/// A question with a masked answer and one that takes a number, as MCP servers ask.
fn filling() -> Sample {
    let mut sample = begun(false);
    second(&mut sample, false, TurnOutcome::Running, 66);
    let mut token = question("token", "The API token of the staging registry", Vec::new());
    token.secret = true;
    token.required = true;
    let mut port = question("port", "The port to listen on", Vec::new());
    port.format = QuestionFormat::Integer;
    sample.request(RequestKind::Question {
        message: Some("registry needs two values".into()),
        questions: vec![token, port],
    });
    sample
}

fn senders() -> Sample {
    let mut sample = begun(false);
    let marker = |kind, text: &str, by| {
        EntryContent::Marker(Marker {
            kind,
            text: text.into(),
            by,
        })
    };
    sample
        .push(marker(MarkerKind::Compacted, "168k → 22k", None))
        .turn = None;
    sample.turn(TurnOutcome::Completed, 32);
    let entry = sample.user(
        "You changed preview_pane.rs; line 212 of diff_pane.rs does the same, change it too.",
    );
    if let EntryContent::User(user) = &mut entry.content {
        user.sender = Some(sender(SenderKind::TeamMember, "Reviewer"));
    }
    sample.tool(
        ToolCategory::Edit,
        "crates/condr-gui/src/app/diff_pane.rs",
        |tool| {
            tool.diffs = vec![edited("crates/condr-gui/src/app/diff_pane.rs", DIFF)];
        },
    );
    sample.answer("Changed, the two are the same now.");
    sample.push(marker(MarkerKind::ProcessLost, "", None)).turn = None;
    sample
        .push(marker(MarkerKind::ModelChanged, "opus", None))
        .turn = None;
    let by = Some(sender(SenderKind::Agent, "dev-1"));
    sample
        .push(marker(MarkerKind::ModeChanged, "acceptEdits", by))
        .turn = None;
    sample.turn(TurnOutcome::Running, 5);
    let entry = sample.user("Sum up today's CI results.");
    if let EntryContent::User(user) = &mut entry.content {
        user.sender = Some(Sender {
            kind: SenderKind::User,
            name: None,
            origin: Origin::Cli,
        });
    }
    let run = sample.tool(ToolCategory::Run, "gh run list --limit 20", |_| {});
    run.status = EntryStatus::Running;
    sample
}

fn unknown() -> Sample {
    let mut sample = begun(false);
    second(&mut sample, false, TurnOutcome::Running, 48);
    sample
        .push(EntryContent::Unknown {
            kind: "canvas_preview".into(),
        })
        .summary = "canvas_preview".into();
    let entry = sample.push(EntryContent::Request(RequestContent {
        kind: RequestKind::Unknown,
        options: Vec::new(),
        blocking: true,
        state: RequestState::Unsupported,
    }));
    entry.summary = "browser_handoff: opens https://localhost:4321 and waits for a sign-in".into();
    let run = sample.tool(ToolCategory::Run, "cargo xtask licenses", |tool| {
        tool.exit_code = Some(0)
    });
    run.ended_at = run.at.map(|at| at + 3_400);
    // Steps that share a row, which says that one of them failed.
    sample.tool(ToolCategory::Read, "crates/xtask/src/main.rs", |_| {});
    sample
        .tool(ToolCategory::Read, "crates/xtask/licences.md", |_| {})
        .status = EntryStatus::Failed;
    sample.answer("The licences are up to date.");
    sample
}

/// A Turn that ended badly, `cut` by the Server's restart or with the CLI's own words.
fn ended(outcome: TurnOutcome, detail: &str, cut: bool) -> Sample {
    let mut sample = begun(false);
    second(&mut sample, false, outcome, 40);
    sample
        .tool(
            ToolCategory::Run,
            "cargo test -p condr-gui preview_pane",
            |tool| tool.output = TESTS.into(),
        )
        .status = EntryStatus::Interrupted;
    let turn: &mut Turn = sample.turns.last_mut().unwrap();
    turn.detail = Some(detail.into()).filter(|detail: &String| !detail.is_empty());
    turn.cut_by_restart = cut;
    sample
}

fn problem(sample: &mut Sample, kind: ChatProblemKind, message: &str) {
    sample.state.phase = ChatPhase::Problem(ChatProblem::new(kind, message));
}

/// The Requests of the last Turn as they are shown once answered.
fn answered() -> Sample {
    let mut sample = begun(false);
    second(&mut sample, false, TurnOutcome::Running, 90);
    let answers = [
        (
            pushing(),
            RequestOutcome::AlwaysAllowed,
            Some(DESKTOP),
            "git push origin *",
        ),
        (
            editing(),
            RequestOutcome::Denied,
            Some(sender(SenderKind::Agent, "Codex")),
            "Leave the Diff Pane for another change",
        ),
        (planning(false), RequestOutcome::Allowed, Some(DESKTOP), ""),
        (
            asking(false),
            RequestOutcome::Answered,
            Some(Sender::user(Origin::Phone)),
            "As it is · Diff Pane, Git Graph",
        ),
    ];
    for (asked, outcome, by, text) in answers {
        let EntryContent::Request(mut request) = asked.entries.last().unwrap().content.clone()
        else {
            panic!("a Request ends that Chat");
        };
        request.state = RequestState::Answered {
            outcome,
            by,
            text: text.into(),
        };
        sample.push(EntryContent::Request(request));
    }
    sample.answer("Pushed.");
    sample
}

/// Every state of a Chat's Pane: over the whole window, beside the sidebar and narrow, dark
/// and light, and a few in Chinese.
pub(super) fn chats(
    cx: &mut VisualTestAppContext,
    window: AnyWindowHandle,
    view: &Entity<Condr>,
    admin: &mut ClientConnection,
    pane: PaneId,
    root: &std::path::Path,
    directory: &std::path::Path,
) {
    let stage = Stage {
        window,
        view,
        pane,
        root: root.to_path_buf(),
        directory,
    };

    // The Files the scene before left open would keep the Chat narrow.
    update(cx, window, view, |this, _, cx| {
        this.toggle_right_sidebar(cx)
    });

    // Nothing written yet; in a folder of the Workspace, the folder is named.
    let empty = Sample::new();
    stage.show(cx, &empty);
    stage.shot(cx, "40-chat-empty");
    stage.light(cx, "40-chat-empty-light");
    stage.show_in(cx, &empty, root.join("src"));
    in_chinese(cx, window, view, |cx| {
        stage.shot(cx, "40b-chat-empty-folder-zh")
    });

    for (kind, message, name) in [
        (ChatProblemKind::FolderNotTrusted, "", "41-chat-trust"),
        (
            ChatProblemKind::NotSignedIn,
            "Not logged in · Please run /login",
            "41b-chat-not-signed-in",
        ),
        (ChatProblemKind::NotInstalled, "", "41c-chat-not-installed"),
        (ChatProblemKind::TooOld, "", "41d-chat-too-old"),
    ] {
        let mut sample = Sample::new();
        problem(&mut sample, kind, message);
        if let ChatPhase::Problem(problem) = &mut sample.state.phase
            && kind == ChatProblemKind::TooOld
        {
            problem.needed = Some("2.1.0".into());
            problem.found = Some("1.0.88".into());
        }
        stage.show(cx, &sample);
        stage.shot(cx, name);
        if kind == ChatProblemKind::FolderNotTrusted {
            in_chinese(cx, window, view, |cx| stage.shot(cx, "41-chat-trust-zh"));
        }
        if kind == ChatProblemKind::NotSignedIn {
            stage.light(cx, "41b-chat-not-signed-in-light");
        }
    }

    // Beside the sidebar there is no room for the card of to-dos; over the whole window
    // there is.
    let mut sample = working(false);
    let codex = sender(SenderKind::Agent, "Codex");
    queued(
        &mut sample,
        &[
            (
                "Commit once the tests pass; say what the user sees.",
                DESKTOP,
            ),
            ("The Diff Pane does the same on line 212.", codex),
        ],
        None,
    );
    stage.show(cx, &sample);
    stage.shot(cx, "42-chat-working");
    stage.light(cx, "42-chat-working-light");
    update(cx, window, view, |this, window, cx| {
        this.toggle_sidebar(window, cx)
    });
    settle(cx, window);
    stage.shot(cx, "42b-chat-working-wide");
    stage.light(cx, "42b-chat-working-wide-light");
    stage.show(cx, &working(true));
    in_chinese(cx, window, view, |cx| {
        stage.shot(cx, "42c-chat-working-wide-zh")
    });
    // What an Agent left running, and where a click on it leads.
    let sample = left_running(false);
    stage.show(cx, &sample);
    stage.shot(cx, "42g-chat-background-wide");
    stage.light(cx, "42g-chat-background-wide-light");
    stage.chat(cx, |chat, cx| {
        chat.reveal(&sample.state.background[0].entry, cx)
    });
    settle(cx, window);
    stage.shot(cx, "42h-chat-background-shown");
    stage.show(cx, &left_running(true));
    in_chinese(cx, window, view, |cx| {
        stage.shot(cx, "42g-chat-background-wide-zh")
    });
    update(cx, window, view, |this, window, cx| {
        this.toggle_sidebar(window, cx)
    });

    // Commands at work, and what they open on once they are done.
    stage.show(cx, &commands(false, true));
    stage.shot(cx, "42d-chat-commands");
    stage.light(cx, "42d-chat-commands-light");
    stage.show(cx, &commands(true, true));
    in_chinese(cx, window, view, |cx| {
        stage.shot(cx, "42d-chat-commands-zh")
    });
    stage.show(cx, &commands(true, false));
    in_chinese(cx, window, view, |cx| {
        stage.shot(cx, "42e-chat-commands-done-zh");
        stage.chat(cx, |chat, cx| chat.open_for_picture(&["e5"], &["e5"], cx));
        settle(cx, window);
        stage.shot(cx, "42f-chat-commands-open-zh");
    });

    // A finished Turn.
    stage.show(cx, &done(false));
    stage.shot(cx, "43-chat-done");
    stage.light(cx, "43-chat-done-light");
    stage.show(cx, &done(true));
    in_chinese(cx, window, view, |cx| stage.shot(cx, "43c-chat-done-zh"));
    // What its CLI expects next, and one too long for its line.
    let suggested = |text: &str| {
        let mut sample = done(false);
        sample.state.suggestion = vec![MessagePart::Text(text.into())];
        sample
    };
    stage.show(cx, &suggested("Commit this and open a pull request"));
    stage.shot(cx, "43o-chat-suggestion");
    stage.light(cx, "43o-chat-suggestion-light");
    stage.show(
        cx,
        &suggested(
            "Run the same tests on Windows, where the Preview Pane may still flash on a \
             reconnect, and write down in the pull request what you saw there before and after \
             the change",
        ),
    );
    stage.shot(cx, "43p-chat-suggestion-long");
    // The keyboard is elsewhere: the key that leads here, alone and beside the suggestion's.
    let leave = |cx: &mut VisualTestAppContext| {
        update(cx, window, view, |_, window, cx| window.blur(cx));
        settle(cx, window);
    };
    stage.show(cx, &done(false));
    leave(cx);
    stage.shot(cx, "43q-chat-focus-key");
    stage.light(cx, "43q-chat-focus-key-light");
    stage.show(cx, &suggested("Commit this and open a pull request"));
    leave(cx);
    stage.shot(cx, "43r-chat-focus-key-suggestion");

    // What it looked at: a line of it, all of it, one of them large, and in a light theme.
    let shots = [
        "window", "phone", "sidebar", "gone", "icon", "wide", "dialog",
    ];
    stage.show(cx, &looking(&shots));
    stage.shot(cx, "43k-chat-images");
    stage.light(cx, "43k-chat-images-light");
    let click = |cx: &mut VisualTestAppContext, x: f32, y: f32| {
        cx.simulate_click(window, point(px(x), px(y)), Modifiers::default());
        settle(cx, window);
    };
    click(cx, 737., 350.);
    stage.shot(cx, "43l-chat-images-all");
    click(cx, 475., 350.);
    stage.shot(cx, "43m-chat-image-large");
    stage.light(cx, "43m-chat-image-large-light");
    for _ in 0..3 {
        cx.simulate_keystrokes(window, "right");
        settle(cx, window);
    }
    stage.shot(cx, "43n-chat-image-gone");
    cx.simulate_keystrokes(window, "escape");
    settle(cx, window);

    // Each font larger (ADR 0116), and a menu in the interface's.
    let font = |size| FontSetting {
        size,
        ..FontSetting::default()
    };
    for (interface, code, name) in [
        (18., 14., "43h-chat-larger-zh"),
        (24., 14., "43h-chat-largest-zh"),
        (14., 20., "43h-chat-larger-code-zh"),
        (10., 14., "43h-chat-smallest-zh"),
    ] {
        update(cx, window, view, |this, _, cx| {
            this.set_font(FontUse::Interface, font(interface), cx);
            this.set_font(FontUse::Code, font(code), cx);
        });
        in_chinese(cx, window, view, |cx| stage.shot(cx, name));
    }
    stage.show(cx, &commands(true, false));
    update(cx, window, view, |this, _, cx| {
        this.set_font(FontUse::Interface, font(18.), cx)
    });
    cx.simulate_input(window, "/effort");
    cx.simulate_keystrokes(window, "enter");
    settle(cx, window);
    in_chinese(cx, window, view, |cx| {
        stage.shot(cx, "43i-chat-larger-menu-zh")
    });
    cx.simulate_keystrokes(window, "escape");
    update(cx, window, view, |this, _, cx| {
        this.set_font(FontUse::Interface, font(14.), cx)
    });

    // A message under the pointer, and written anew.
    stage.show(cx, &done(false));
    let on_message = point(px(1014.), px(164.));
    cx.simulate_mouse_move(window, on_message, None, Modifiers::default());
    settle(cx, window);
    stage.shot(cx, "43d-chat-message-actions");
    cx.simulate_keystrokes(window, "escape escape");
    settle(cx, window);
    stage.shot(cx, "43e-chat-editing");
    stage.light(cx, "43e-chat-editing-light");
    stage.show(cx, &done(true));
    cx.simulate_keystrokes(window, "escape escape");
    in_chinese(cx, window, view, |cx| stage.shot(cx, "43e-chat-editing-zh"));
    let edited = MessageId::from_u128(77);
    let mut failure = Failure::new(kind::OTHER_PROCESSES, "");
    let processes = ("processes".to_owned(), "pnpm dev, cargo watch".to_owned());
    failure.details.extend([processes]);
    in_chinese(cx, window, view, |cx| {
        stage.chat(cx, |chat, cx| {
            chat.refuse_for_picture(edited, &failure, cx);
        });
        settle(cx, window);
        stage.shot(cx, "43f-chat-edit-ends-zh");
    });
    cx.simulate_keystrokes(window, "escape");
    settle(cx, window);
    // One that something keeps from its place.
    let mut kept = done(false);
    let reason = Some(PauseReason::Interrupted);
    queued(
        &mut kept,
        &[("Do the second instead.", DESKTOP), ("Commit it", DESKTOP)],
        reason,
    );
    kept.queue.messages[0].replaces = Some(kept.entries[0].id.clone());
    stage.show(cx, &kept);
    stage.shot(cx, "43g-chat-edit-kept");

    // Requests: a command, an edit, a plan and questions.
    stage.show(cx, &pushing());
    stage.shot(cx, "44-chat-permission");
    stage.light(cx, "44-chat-permission-light");
    in_chinese(cx, window, view, |cx| {
        stage.shot(cx, "44-chat-permission-zh")
    });
    stage.show(cx, &editing());
    stage.shot(cx, "44b-chat-permission-edit");
    stage.light(cx, "44b-chat-permission-edit-light");
    cx.simulate_input(window, "Only the Preview Pane, please");
    stage.shot(cx, "44c-chat-refusal-typed");
    let mut cut = pushing();
    let request = cut.entries.last_mut().unwrap();
    request.cut = Some(90_000);
    stage.show(cx, &cut);
    stage.shot(cx, "44d-chat-permission-cut");
    stage.show(cx, &planning(false));
    stage.shot(cx, "45-chat-plan");
    stage.show(cx, &planning(true));
    in_chinese(cx, window, view, |cx| stage.shot(cx, "45-chat-plan-zh"));
    stage.show(cx, &asking(false));
    stage.shot(cx, "46-chat-question");
    stage.light(cx, "46-chat-question-light");
    stage.show(cx, &filling());
    cx.simulate_input(window, "s3cret");
    stage.shot(cx, "46b-chat-question-secret");
    stage.show(cx, &answered());
    stage.shot(cx, "46c-chat-answered");

    // What an Agent does that this build does not know, who else writes, and markers.
    stage.show(cx, &senders());
    stage.shot(cx, "47-chat-senders");
    stage.light(cx, "47-chat-senders-light");
    stage.show(cx, &unknown());
    stage.shot(cx, "47b-chat-unknown");
    stage.light(cx, "47b-chat-unknown-light");

    // Turns that ended badly, and a message no one knows arrived.
    let mut sample = ended(TurnOutcome::Lost, "", true);
    queued(
        &mut sample,
        &[("Commit once the tests pass.", DESKTOP)],
        Some(PauseReason::ServerRestarted),
    );
    stage.show(cx, &sample);
    stage.shot(cx, "48-chat-cut-by-restart");
    stage.light(cx, "48-chat-cut-by-restart-light");
    stage.show(
        cx,
        &ended(
            TurnOutcome::Failed,
            "API Error: 529 Overloaded. This is a server-side issue, usually temporary.",
            false,
        ),
    );
    stage.shot(cx, "48b-chat-turn-failed");
    let mut sample = ended(TurnOutcome::Interrupted, "", false);
    queued(
        &mut sample,
        &[("Commit once the tests pass.", DESKTOP)],
        Some(PauseReason::Interrupted),
    );
    stage.show(cx, &sample);
    stage.shot(cx, "48c-chat-interrupted");
    let mut sample = begun(false);
    let entry = sample.user("Do the first, and add a test.");
    entry.turn = None;
    if let EntryContent::User(user) = &mut entry.content {
        user.unconfirmed = true;
    }
    stage.show(cx, &sample);
    stage.shot(cx, "48d-chat-unconfirmed");
    stage.light(cx, "48d-chat-unconfirmed-light");

    // Problems of the whole Chat, at the composer.
    for (kind, message, name) in [
        (
            ChatProblemKind::StartFailed,
            "No answer within 30 seconds",
            "49-chat-start-failed",
        ),
        (
            ChatProblemKind::HandoverFailed,
            "No answer within 30 seconds",
            "49f-chat-handover-failed",
        ),
        (
            ChatProblemKind::HeldElsewhere,
            "claude, PID 48213",
            "49b-chat-held-elsewhere",
        ),
        (
            ChatProblemKind::ConversationGone,
            "No conversation found with session ID 7c1e0f52",
            "49c-chat-gone",
        ),
    ] {
        let mut sample = begun(false);
        problem(&mut sample, kind, message);
        if kind == ChatProblemKind::HeldElsewhere {
            queued(
                &mut sample,
                &[("Commit once the tests pass.", DESKTOP)],
                None,
            );
        }
        stage.show(cx, &sample);
        stage.shot(cx, name);
        if kind == ChatProblemKind::HeldElsewhere {
            stage.light(cx, "49b-chat-held-elsewhere-light");
        }
    }
    let mut sample = Sample::new();
    sample.state.empty = false;
    sample.state.history = ChatHistory::Loading;
    stage.show(cx, &sample);
    let pane = stage.pane;
    wait(cx, "the Chat says it is restored", |app| {
        let chat = view.read(app).chat_view(1, pane);
        chat.is_some_and(|chat| chat.read(app).says_restoring)
    });
    settle(cx, window);
    stage.shot(cx, "49d-chat-restoring");
    stage.light(cx, "49d-chat-restoring-light");
    let mut sample = done(false);
    sample.state.history = ChatHistory::Dropped;
    sample.entries.drain(..7);
    sample.turns.remove(0);
    stage.show(cx, &sample);
    stage.shot(cx, "49e-chat-earlier-dropped");
    sample.state.history = ChatHistory::Unreadable("line 214 is no JSON".into());
    stage.show(cx, &sample);
    stage.shot(cx, "49g-chat-record-unreadable");
    sample.state.history = ChatHistory::Whole;
    // The Server behind the window has no such Chat, and says so when the page is asked for.
    sample.earlier = true;
    stage.show(cx, &sample);
    wait(cx, "the earlier page is refused", |app| {
        let chat = view.read(app).chat_view(1, pane);
        chat.is_some_and(|chat| chat.read(app).earlier_failed.is_some())
    });
    settle(cx, window);
    stage.shot(cx, "49h-chat-earlier-failed");
    stage.light(cx, "49h-chat-earlier-failed-light");

    // The composer: what `/` and `@` list, its menus, and what is written with an image and
    // a file.
    stage.show(cx, &begun(false));
    cx.simulate_input(window, "/");
    stage.shot(cx, "50-chat-commands");
    stage.light(cx, "50-chat-commands-light");
    stage.show(cx, &begun(false));
    cx.simulate_input(window, "Look at @pre");
    stage.chat(cx, |chat, cx| {
        let file = |path: &str, folder| ChatFile {
            path: RelativePathBuf::from(path),
            folder,
        };
        chat.files_found(
            "pre",
            vec![
                file("crates/condr-gui/src/app/preview_pane.rs", false),
                file("crates/condr-gui/src/app/preview_pane", true),
                file("crates/condr-gui/src/app/presentation.rs", false),
            ],
            cx,
        );
    });
    stage.shot(cx, "50b-chat-files");
    cx.simulate_keystrokes(window, "enter");
    cx.simulate_input(window, "and compare it\nwith the Diff Pane");
    stage.chat(cx, |chat, cx| {
        chat.taken_back(MessageId::from_u128(900), vec![picture()], cx);
        chat.insert_files(&["/Users/you/Desktop/reconnect log.txt".to_owned()], cx);
    });
    settle(cx, window);
    stage.shot(cx, "50c-chat-written");
    stage.light(cx, "50c-chat-written-light");
    stage.show(cx, &begun(false));
    cx.simulate_input(window, "/effort");
    cx.simulate_keystrokes(window, "enter");
    settle(cx, window);
    stage.shot(cx, "50d-chat-model-menu");
    stage.light(cx, "50d-chat-model-menu-light");
    cx.simulate_keystrokes(window, "escape");
    let mut fast = begun(false);
    fast.state.speed = Some(FAST_SPEED.into());
    fast.state.ultracode = true;
    stage.show(cx, &fast);
    cx.simulate_input(window, "/fast");
    cx.simulate_keystrokes(window, "enter");
    settle(cx, window);
    stage.shot(cx, "50d-chat-model-menu-on");
    stage.light(cx, "50d-chat-model-menu-on-light");
    cx.simulate_keystrokes(window, "escape");
    let mut many = begun(false);
    let first = many.offer.models[0].clone();
    many.offer.models.extend((1..=40).map(|at| ChatModel {
        id: format!("model-{at}"),
        label: format!("provider/model-{at}"),
        ..first.clone()
    }));
    stage.show(cx, &many);
    cx.simulate_input(window, "/effort");
    cx.simulate_keystrokes(window, "enter");
    settle(cx, window);
    cx.simulate_mouse_move(
        window,
        point(px(563.), px(571.)),
        None,
        Modifiers::default(),
    );
    settle(cx, window);
    stage.shot(cx, "50e-chat-many-models");
    cx.simulate_keystrokes(window, "escape escape");

    // Narrow, beside a terminal and the right sidebar.
    let LayoutResult::PaneCreated { pane_id: split } = admin
        .layout(LayoutCommand::SplitPane {
            pane_id: pane,
            direction: SplitDirection::Horizontal,
            focus: false,
        })
        .unwrap()
        .unwrap()
    else {
        panic!("expected a split");
    };
    let arrived = split;
    wait(cx, "the split arrived", move |app| {
        view.read(app)
            .connection(1)
            .and_then(ServerConnection::session)
            .is_some_and(|session| session.pane(arrived).is_some())
    });
    let mut sample = pushing();
    stage.show(cx, &sample);
    stage.shot(cx, "51-chat-narrow-permission");
    stage.light(cx, "51-chat-narrow-permission-light");
    sample = working(false);
    queued(
        &mut sample,
        &[(
            "Commit once the tests pass; say what the user sees.",
            DESKTOP,
        )],
        None,
    );
    stage.show(cx, &sample);
    stage.shot(cx, "51b-chat-narrow-working");
    stage.show(cx, &left_running(false));
    stage.shot(cx, "51e-chat-narrow-background");
    stage.show(cx, &asking(false));
    stage.shot(cx, "51c-chat-narrow-question");
    stage.show(cx, &done(true));
    in_chinese(cx, window, view, |cx| {
        stage.shot(cx, "51d-chat-narrow-done-zh")
    });
    update(cx, window, view, |this, _, cx| {
        this.toggle_right_sidebar(cx)
    });

    // The Server's next layout says the Pane is the terminal it has been there all along.
    admin
        .layout(LayoutCommand::ClosePane { pane_id: split })
        .unwrap()
        .unwrap();
    wait(cx, "the terminal is back", |app| {
        view.read(app)
            .connection(1)
            .and_then(ServerConnection::session)
            .and_then(|session| session.pane(pane))
            .is_some_and(condr_core::Pane::is_terminal)
    });
    handovers(&stage, cx);
    stage.tell(cx, None, None);
    settle(cx, window);
}

/// A new terminal, which can be switched to a Chat; then the terminal side of a handover: the
/// menu's item, the wait for a CLI that holds the conversation, and an Agent that did not
/// start.
fn handovers(stage: &Stage<'_>, cx: &mut VisualTestAppContext) {
    let (window, view, pane) = (stage.window, stage.view, stage.pane);
    let agent = |kind| AgentSnapshot {
        session_id: Some("0f3a9c1e".into()),
        kind,
        state: AgentState::Idle,
        detail: None,
    };
    let menu = |cx: &mut VisualTestAppContext| {
        cx.simulate_click(window, PANE_MENU, Modifiers::default());
        settle(cx, window);
    };
    let codex = AgentKind::Codex;
    stage.tell(cx, None, None);
    update(cx, window, view, move |this, _, cx| {
        let connection = this.connection_mut(1).unwrap();
        connection.chats.supported = true;
        connection.agents.on_path = Some(vec![codex]);
        connection.switches.begins(pane);
        connection.switches.over(pane);
        cx.notify();
    });
    settle(cx, window);
    stage.shot(cx, "52-new-terminal");
    stage.light(cx, "52-new-terminal-light");
    menu(cx);
    stage.shot(cx, "52a-switch-to-chat");
    cx.simulate_keystrokes(window, "escape");
    // Afresh: a menu keeps the words it opened with.
    in_chinese(cx, window, view, |cx| {
        menu(cx);
        stage.shot(cx, "52a-switch-to-chat-zh");
        cx.simulate_keystrokes(window, "escape");
    });
    stage.tell(cx, Some("Preview Pane flashes".into()), Some(agent(codex)));
    settle(cx, window);
    menu(cx);
    stage.shot(cx, "52a-continue-in-chat");
    stage.light(cx, "52a-continue-in-chat-light");
    cx.simulate_keystrokes(window, "escape");
    update(cx, window, view, move |this, _, cx| {
        let handovers = &mut this.connection_mut(1).unwrap().handovers;
        handovers.put_waiting(pane, codex);
        cx.notify();
    });
    settle(cx, window);
    stage.shot(cx, "52b-handover-waiting");
    stage.light(cx, "52b-handover-waiting-light");
    in_chinese(cx, window, view, |cx| {
        stage.shot(cx, "52b-handover-waiting-zh")
    });
    stage.tell(cx, None, None);
    update(cx, window, view, move |this, _, cx| {
        let handovers = &mut this.connection_mut(1).unwrap().handovers;
        handovers.put_failed(pane, codex, "codex did not start within 30 seconds");
        cx.notify();
    });
    settle(cx, window);
    stage.shot(cx, "52c-handover-failed");
    stage.light(cx, "52c-handover-failed-light");
    update(cx, window, view, |this, _, cx| {
        this.connection_mut(1).unwrap().handovers = Default::default();
        cx.notify();
    });
}
