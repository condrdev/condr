//! A Team's group chat (ADR 0120) in each of its states: what its Members say and do is made
//! up, and put straight into the Client's view; no Server and no CLI has any of it.

use super::*;
use crate::app::chat::group::sample::GroupSample;
use crate::app::chat::sample::{Sample, permission};
use condr_client::chat::Received;
use condr_core::chat::{
    EntryContent, MessagePart, Origin, Question, QuestionFormat, QuestionOption, RequestKind,
    RequestOutcome, Sender, ToolCategory, TurnOutcome,
};
use condr_core::group::{GroupChange, GroupEntryContent, GroupPause, Wake, write_wake};
use condr_core::{AgentState, GitDiffStat};

struct Stage<'a> {
    window: AnyWindowHandle,
    view: &'a Entity<Condr>,
    pane: PaneId,
    directory: &'a std::path::Path,
}

impl Stage<'_> {
    /// Shows `sample` as the Pane's group chat, new each time.
    fn show(&self, cx: &mut VisualTestAppContext, sample: &GroupSample) {
        let (pane, sample) = (self.pane, sample.clone());
        // The group as the Server tells it to every Client, watching or not.
        let members = &sample.state.members;
        let first = |state| members.iter().find(|member| member.state == state);
        let named = |member: &condr_core::group::GroupMemberState| {
            let detail = member.detail.clone().unwrap_or_default();
            format!("{}: {detail}", member.name)
        };
        let (state, detail) = match (first(AgentState::Blocked), first(AgentState::Error)) {
            (Some(member), _) => (AgentState::Blocked, Some(named(member))),
            (_, Some(member)) => (AgentState::Error, Some(named(member))),
            _ if sample.state.paused.is_some() => (AgentState::Blocked, None),
            _ if first(AgentState::Working).is_some() => {
                let at_work = |member: &&condr_core::group::GroupMemberState| {
                    member.state == AgentState::Working
                };
                let names = members.iter().filter(at_work);
                let names: Vec<_> = names.map(|member| member.name.as_str()).collect();
                let names = names.join(condr_core::group::NAMES_APART);
                (AgentState::Working, Some(names))
            }
            _ => (AgentState::Idle, None),
        };
        let agent = AgentSnapshot {
            session_id: None,
            kind: AgentKind::Claude,
            state,
            detail,
        };
        update(cx, self.window, self.view, move |this, window, cx| {
            let connection = this.connection_mut(1).unwrap();
            for event in [
                SessionEvent::TerminalTitleChanged {
                    pane_id: pane,
                    title: None,
                },
                SessionEvent::AgentChanged {
                    pane_id: pane,
                    agent: Some(agent),
                },
            ] {
                connection.put_event(event).unwrap();
            }
            let group = this.put_group(1, pane, &sample, window, cx);
            let focus = group.focus_handle(cx);
            focus.focus(window, cx);
        });
        settle(cx, self.window);
    }

    /// Gives the Member `name` its own Chat, which the group chat needs by now.
    fn give(
        &self,
        cx: &mut VisualTestAppContext,
        sample: &mut GroupSample,
        name: &str,
        chat: Sample,
    ) {
        let member = sample.member(name).pane;
        update(cx, self.window, self.view, move |this, _, cx| {
            let view = this.chat_view(1, member).expect("the group needs it");
            view.clone().update(cx, |view, cx| {
                let (received, _) = view.received(Ok(chat.update()), cx);
                assert!(matches!(received, Received::Applied(_)));
            });
        });
        settle(cx, self.window);
    }

    fn open(&self, cx: &mut VisualTestAppContext, member: PaneId) {
        let pane = self.pane;
        update(cx, self.window, self.view, move |this, window, cx| {
            let group = this.group_view(1, pane).unwrap().clone();
            group.update(cx, |group, cx| group.open_member(Some(member), window, cx));
        });
        settle(cx, self.window);
    }

    fn shot(&self, cx: &mut VisualTestAppContext, name: &str) {
        shot(cx, self.window, self.directory, name);
    }

    /// The same state on the light theme.
    fn light(&self, cx: &mut VisualTestAppContext, name: &str) {
        let appearance = cx.read(|app| self.view.read(app).appearance);
        cx.update(|cx| apply_appearance(Appearance::Light, None, cx));
        update(cx, self.window, self.view, |_, window, _| window.refresh());
        settle(cx, self.window);
        self.shot(cx, name);
        cx.update(|cx| apply_appearance(appearance, None, cx));
        update(cx, self.window, self.view, |_, window, _| window.refresh());
        settle(cx, self.window);
    }
}

fn opened(sample: &mut GroupSample) {
    sample.says(
        "you",
        "登录后总是跳回首页，应该回到用户原来要去的页面。找原因并修好。",
        &["lead"],
    );
    sample.says(
        "lead",
        "原因在 `auth/session.rs`：登录成功后丢了 `return_to`。\n\n@dev 把它随会话存下来，登录后跳\
         回去，只接受本站路径。\n\n@test 先写一个会失败的用例，覆盖带参数的地址。",
        &["dev", "test"],
    );
    sample.says(
        "you",
        "@review 昨天合并的限流改动有没有漏掉的地方？",
        &["review"],
    );
    sample.answers(
        "test",
        "用例写好了，3 条，现在都是失败的：普通地址、带参数的地址、外站地址。",
        "lead",
    );
    sample.answers(
        "review",
        "看过了，有一处：`/api/export` 没走限流，可以被反复调用。其他路由都覆盖到了。",
        "you",
    );
}

fn finished(sample: &mut GroupSample) {
    sample.push(GroupEntryContent::Answered {
        member: "dev".into(),
        request: "sqlx migrate run".into(),
        outcome: RequestOutcome::Allowed,
        by: Sender::user(Origin::Desktop),
    });
    sample.answers(
        "dev",
        "改好了。`return_to` 存进会话表，登录后跳回原地址，外站地址一律回首页。3 条用例都过了。",
        "lead",
    );
    sample.says(
        "lead",
        "@review 看一下 dev 的改动，重点看跳转地址的校验。",
        &["review"],
    );
    sample.answers(
        "review",
        "有一处要改：`//evil.com` 会被当成本站路径。",
        "lead",
    );
    let last = sample.answers(
        "lead",
        "修好了。登录后会回到原来的页面，带参数的地址也能回去，外站地址一律回首页。\n\n- review 找到的 \
         `//evil.com` 漏洞已经堵上\n- 4 条用例全部通过",
        "you",
    );
    last.changed = Some(GroupChange {
        files: 4,
        stat: GitDiffStat {
            added: 86,
            deleted: 12,
        },
    });
}

/// What `dev` was given and does, and what it asks at the end.
fn devs_chat(asks: bool) -> Sample {
    let mut chat = Sample::new();
    chat.turn(TurnOutcome::Running, 130);
    let asked = "把 return_to 随会话存下来，登录后跳回去，只接受本站路径。";
    let entry = chat.user(asked);
    let EntryContent::User(message) = &mut entry.content else {
        unreachable!();
    };
    message.parts = write_wake(&Wake {
        team: "全栈小队",
        member: "dev",
        about: None,
        background: &[],
        left_out: 0,
        messages: &[("lead".into(), vec![MessagePart::Text(asked.into())])],
    });
    chat.tool(ToolCategory::Read, "auth/session.rs", |_| {});
    chat.tool(ToolCategory::Edit, "auth/session.rs", |_| {});
    if asks {
        chat.request(permission(
            "Apply the new migration",
            "sqlx migrate run --database-url postgres://localhost/app_dev",
            None,
        ));
    }
    chat
}

fn leads_question() -> Sample {
    let mut chat = Sample::new();
    chat.turn(TurnOutcome::Running, 20);
    let option = |label: &str, description: &str| QuestionOption {
        id: label.into(),
        label: label.into(),
        description: Some(description.into()),
        preview: None,
    };
    chat.request(RequestKind::Question {
        message: None,
        questions: vec![Question {
            id: "q1".into(),
            header: None,
            text: "旧的 ?next= 参数还要支持吗？".into(),
            options: vec![
                option("支持，转成新的字段", "老链接继续有效"),
                option("不支持", "老链接登录后回首页"),
            ],
            multiple: false,
            own_words: true,
            format: QuestionFormat::Text,
            secret: false,
            required: true,
        }],
    });
    chat
}

pub(super) fn groups(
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
        directory,
    };
    let new =
        |members: &[(&str, AgentKind)]| GroupSample::new("全栈小队", root.to_path_buf(), members);
    let crew = [
        ("lead", AgentKind::Claude),
        ("dev", AgentKind::Codex),
        ("review", AgentKind::Claude),
        ("test", AgentKind::Codex),
    ];
    gpui_kit::component::set_locale("zh-CN");
    // Without the files there is room for the Members' column.
    update(cx, window, view, |this, _, cx| {
        this.toggle_right_sidebar(cx)
    });
    settle(cx, window);
    let team = || new(&crew);
    let working = |sample: &mut GroupSample| {
        sample.works("dev", ToolCategory::Edit, "auth/session.rs", 130);
        sample.works("test", ToolCategory::Run, "cargo test -p auth", 40);
    };

    let empty = team();
    stage.show(cx, &empty);
    stage.shot(cx, "14a-group-empty");
    stage.light(cx, "14b-group-empty-light");

    let mut busy = team();
    opened(&mut busy);
    working(&mut busy);
    stage.show(cx, &busy);
    stage.shot(cx, "14c-group-working");
    stage.light(cx, "14d-group-working-light");
    for (name, at) in [
        ("14w-group-goes-menu", point(px(358.), px(758.))),
        ("14x-group-add-menu", point(px(1208.), px(94.))),
    ] {
        cx.simulate_click(window, at, Modifiers::default());
        settle(cx, window);
        stage.shot(cx, name);
        cx.simulate_keystrokes(window, "escape");
        settle(cx, window);
    }
    // The person waits for one, while two work for another.
    let mut awaited = busy.clone();
    awaited.entries.pop();
    awaited.works("review", ToolCategory::Read, "auth/limits.rs", 12);
    awaited.member("review").awaited = true;
    stage.show(cx, &awaited);
    stage.shot(cx, "14y-group-awaited");
    stage.light(cx, "14y-group-awaited-light");
    update(cx, window, view, move |this, _, cx| {
        let group = this.group_view(1, pane).unwrap().clone();
        group.update(cx, |group, cx| group.open_others(cx));
    });
    settle(cx, window);
    stage.shot(cx, "14z-group-others-open");

    stage.show(cx, &busy);
    let dev = busy.member("dev").pane;
    stage.open(cx, dev);
    stage.give(cx, &mut busy, "dev", devs_chat(false));
    stage.shot(cx, "14e-group-member-open");
    stage.light(cx, "14f-group-member-open-light");

    // Two ask: the one that has waited longest first.
    let mut asked = busy.clone();
    for (name, detail) in [
        ("dev", "sqlx migrate run"),
        ("lead", "旧的 ?next= 参数还要支持吗？"),
    ] {
        let member = asked.member(name);
        member.state = AgentState::Blocked;
        member.detail = Some(detail.into());
        member.activity = None;
        member.awaited = name == "lead";
    }
    stage.show(cx, &asked);
    stage.give(cx, &mut asked, "dev", devs_chat(true));
    stage.give(cx, &mut asked, "lead", leads_question());
    stage.shot(cx, "14g-group-asked");
    stage.light(cx, "14h-group-asked-light");
    let mut question = asked.clone();
    question.member("dev").state = AgentState::Idle;
    stage.show(cx, &question);
    stage.give(cx, &mut question, "lead", leads_question());
    stage.shot(cx, "14i-group-question");

    let mut done = team();
    opened(&mut done);
    finished(&mut done);
    done.says("you", "先这样，明天再看。", &["lead"]);
    done.push(GroupEntryContent::Silent {
        member: "lead".into(),
    });
    stage.show(cx, &done);
    stage.shot(cx, "14j-group-done");
    stage.light(cx, "14k-group-done-light");

    let mut queued = team();
    opened(&mut queued);
    queued.works("review", ToolCategory::Read, "auth/limits.rs", 65);
    queued.queues("看完限流，顺便看下登录的错误提示。", "review");
    stage.show(cx, &queued);
    update(cx, window, view, move |this, window, cx| {
        let group = this.group_view(1, pane).unwrap().clone();
        group.update(cx, |group, cx| group.reply_to(5, window, cx));
    });
    settle(cx, window);
    stage.shot(cx, "14l-group-queued-and-reply");

    let mut halted = team();
    opened(&mut halted);
    halted.pause(GroupPause::Wakes);
    stage.show(cx, &halted);
    stage.shot(cx, "14m-group-halted");

    let mut failed = team();
    opened(&mut failed);
    failed.works("test", ToolCategory::Run, "cargo test -p auth", 40);
    let dev = failed.member("dev");
    dev.state = AgentState::Error;
    dev.detail = Some("API Error: 529 Overloaded".into());
    failed.push(GroupEntryContent::Failed {
        member: "dev".into(),
        detail: "API Error: 529 Overloaded".into(),
    });
    stage.show(cx, &failed);
    stage.shot(cx, "14n-group-failed");
    stage.light(cx, "14o-group-failed-light");

    let mut stopped = team();
    opened(&mut stopped);
    let dropped = stopped.says(
        "lead",
        "@review 看一下 dev 的改动，重点看跳转地址的校验。",
        &["review"],
    );
    dropped.undelivered = vec!["review".into()];
    stopped.push(GroupEntryContent::Stopped {
        member: None,
        by: Some(Sender::user(Origin::Desktop)),
    });
    stopped.queues("改完顺便更新一下文档。", "dev");
    stopped.pause(GroupPause::Stopped);
    stage.show(cx, &stopped);
    stage.shot(cx, "14p-group-stopped");

    let mut outside = team();
    outside.says(
        "Claude Code",
        "用户登录后总是跳回首页，请你们修好，改完告诉我改了哪些文件。",
        &["lead"],
    );
    outside.answers(
        "lead",
        "原因在 `auth/session.rs`。@dev 把 `return_to` 随会话存下来。",
        "Claude Code",
    );
    working(&mut outside);
    stage.show(cx, &outside);
    stage.shot(cx, "14q-group-outsider");

    let mut crowd = new(&[
        crew[0],
        crew[1],
        crew[2],
        crew[3],
        ("dev-2", AgentKind::Codex),
        ("dev-3", AgentKind::Codex),
        ("review-2", AgentKind::Claude),
        ("test-2", AgentKind::Codex),
    ]);
    opened(&mut crowd);
    working(&mut crowd);
    crowd.works("dev-2", ToolCategory::Edit, "web/login.tsx", 60);
    crowd.works("dev-3", ToolCategory::Read, "docs/auth.md", 12);
    stage.show(cx, &crowd);
    stage.shot(cx, "14r-group-crowd");

    gpui_kit::component::set_locale("en");
    stage.show(cx, &busy);
    stage.shot(cx, "14s-group-working-en");
    update(cx, window, view, |_, window, cx| window.blur(cx));
    settle(cx, window);
    stage.shot(cx, "14w-group-focus-key");
    gpui_kit::component::set_locale("zh-CN");

    // Beside another Pane the Members are a strip, and an open one takes the whole.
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
    wait(cx, "the split arrived", move |app| {
        let session = view.read(app).connection(1).unwrap().session();
        session.is_some_and(|session| session.pane(split).is_some())
    });
    stage.show(cx, &crowd);
    stage.shot(cx, "14t-group-narrow");
    let dev = crowd.member("dev").pane;
    stage.open(cx, dev);
    stage.give(cx, &mut crowd, "dev", devs_chat(false));
    stage.shot(cx, "14u-group-narrow-member");
    stage.show(cx, &asked);
    stage.give(cx, &mut asked, "dev", devs_chat(true));
    stage.shot(cx, "14v-group-narrow-asked");
    stage.light(cx, "14v-group-narrow-asked-light");
    admin
        .layout(LayoutCommand::ClosePane { pane_id: split })
        .unwrap()
        .unwrap();
    gpui_kit::component::set_locale("en");
    update(cx, window, view, |this, _, cx| {
        this.toggle_right_sidebar(cx)
    });
    // The Server's layout has its terminal in the Pane.
    wait(cx, "the split is gone", move |app| {
        let session = view.read(app).connection(1).unwrap().session();
        session.is_some_and(|session| session.pane(split).is_none())
    });
}
