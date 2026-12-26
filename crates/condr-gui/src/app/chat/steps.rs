//! What an Agent did (ADR 0115): an edit and a subagent have a row each, what else stands
//! side by side shares one. While the Agent is at it a row says so and, on two lines at
//! most, what the present step works on; then it is one line. It opens on its steps, and a
//! step on what it was given and what came of it, a diff for an edit.

use super::entries::{INDENT, chevron, cut_note, duration_text, now_ms, path_text, running_mark};
use super::folds::Fold;
use super::reveal::Reveal;
use super::rows::shares_row;
use super::texts::{Places, TextKey, Texts, markdown_view};
use super::view::ChatView;
use crate::app::diff_pane::patch_text;
use crate::widgets::git_marks::diff_stat;
use condr_core::GitDiffStat;
use condr_core::chat::{
    Entry, EntryContent, EntryId, EntryStatus, TodoItem, TodoStatus, ToolCall, ToolCategory,
    ToolDiff,
};
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::base::{SelectableText, spring};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use std::borrow::Cow;

/// How much of what the present step works on is looked at, more than its lines hold.
const NOW_LENGTH: usize = 400;
/// The most of an output that is shown before it scrolls by itself, in rems.
const OUTPUT_MAX_HEIGHT: f32 = 12.;

/// What a step is about, beside its icon.
struct StepLine {
    icon: Glyph,
    verb: Cow<'static, str>,
    /// What it reads, runs or looks for, in the code font.
    target: String,
    path: bool,
    stat: Option<GitDiffStat>,
}

impl ChatView {
    /// `at_work` and `told` are `Row::Step`'s.
    #[expect(clippy::too_many_arguments, reason = "they are the row's")]
    pub(super) fn render_step(
        &mut self,
        ids: &[EntryId],
        depth: u8,
        open: bool,
        at_work: bool,
        told: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entries: Vec<&Entry> = ids.iter().filter_map(|id| self.model.entry(id)).collect();
        let Some(first) = entries.first() else {
            return div().into_any_element();
        };
        let key = SharedString::from(format!("chat-step-{}", first.id));
        let fold = Fold::Step(first.id.clone());
        // One more may come to share the row, where this one is open as it is here.
        let alone = (ids.len() == 1).then(|| Fold::Part(first.id.clone()));
        let hover = cx.theme().foreground;
        let row = self
            .row_line(&entries, at_work, cx)
            .id(key.clone())
            .debug_selector(|| "chat-step".into())
            .role(Role::Button)
            .aria_expanded(open)
            .w_full()
            .cursor_pointer()
            .hover(move |style| style.text_color(hover))
            .child(chevron(open));
        // What it works on goes with a move once it does no longer.
        let motion = cx.theme().motion_tokens().spring_control;
        let to = if at_work && !open { 1. } else { 0. };
        let now = spring((key.clone(), "at-work"), to, motion, window, cx);
        let now = (now > 0.)
            .then(|| self.now_text(&entries))
            .flatten()
            .map(|text| Reveal::new((key.clone(), "now"), now, now_box(text, cx)));
        let shown = self.folds.shown(&fold, open);
        let detail = match ids {
            _ if shown <= 0. => Vec::new(),
            [id] => self.step_detail(id, told, window, cx),
            ids => self.group_detail(ids, window, cx),
        };
        let row = row.on_click(cx.listener(move |this, _, _, cx| {
            if let Some(part) = alone.clone() {
                this.folds.set(part, !open);
            }
            this.toggle(fold.clone(), !open, cx)
        }));
        v_flex()
            .w_full()
            .min_w_0()
            .pl(rems(INDENT * f32::from(depth)))
            .child(row)
            .children(now)
            .when(!detail.is_empty(), |this| {
                let detail = detail_box(detail).debug_selector(|| "chat-step-detail".into());
                this.child(Reveal::new((key, "detail"), shown, detail))
            })
            .into_any_element()
    }

    /// The line of a row: its only step, thoughts aside, or how many there were of each sort.
    fn row_line(&self, entries: &[&Entry], at_work: bool, cx: &App) -> Div {
        let mut telling = entries.to_vec();
        telling.retain(|entry| !matches!(entry.content, EntryContent::Thought { .. }));
        if telling.is_empty() {
            telling = entries.to_vec();
        }
        match telling.as_slice() {
            [entry] if !(at_work && shares_row(entry) && as_tool(entry).is_some()) => {
                self.step_line(entry, cx)
            }
            telling => self.group_line(telling, group_status(entries), at_work, cx),
        }
    }

    /// What the step at work in a row works on, or worked on last.
    fn now_text(&self, entries: &[&Entry]) -> Option<String> {
        let running = |entry: &&&Entry| entry.status == EntryStatus::Running;
        let tools = || {
            entries
                .iter()
                .rev()
                .filter(|entry| as_tool(entry).is_some())
        };
        let entry = tools().find(running).or_else(|| tools().next())?;
        match as_tool(entry)?.category {
            // Its own line has the file.
            ToolCategory::Edit => None,
            ToolCategory::Subagent => {
                let mut own = self.model.entries().iter().rev();
                let last = own
                    .find(|own| own.parent.as_ref() == Some(&entry.id) && as_tool(own).is_some())?;
                Some(work_text(last))
            }
            _ => Some(work_text(entry)),
        }
    }

    /// The line a step takes, without what opens it.
    fn step_line(&self, entry: &Entry, cx: &App) -> Div {
        let theme = cx.theme();
        let line = step_text(entry);
        let waits = self.waits(entry);
        let failed = entry.status == EntryStatus::Failed;
        let took = self.step_time(entry);
        let exit = match &entry.content {
            EntryContent::Tool(tool) => tool.exit_code.filter(|code| *code != 0),
            _ => None,
        };
        h_flex()
            .min_w_0()
            .gap_2()
            .text_size(rems(0.8125))
            .text_color(theme.muted_foreground)
            .child(self.step_icon(entry.status, line.icon, waits, cx))
            .child(div().flex_none().child(line.verb))
            .when(!line.target.is_empty(), |this| {
                this.child(if line.path {
                    path_text(&line.target, cx)
                } else {
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(theme.mono_font_family.clone())
                        .text_size(rems(0.75))
                        .child(line.target)
                })
            })
            .children(line.stat.map(|stat| diff_stat(stat, cx)))
            .when_some(exit, |this, code| {
                this.child(
                    div()
                        .flex_none()
                        .text_color(theme.danger)
                        .child(t!("chat.step.exit", code = code)),
                )
            })
            .when(failed && exit.is_none(), |this| {
                this.child(
                    div()
                        .flex_none()
                        .text_color(theme.danger)
                        .child(t!("chat.step.failed")),
                )
            })
            .children(took.map(|took| div().flex_none().child(duration_text(took))))
    }

    /// How long a step ran, or has run, when that says something.
    fn step_time(&self, entry: &Entry) -> Option<u64> {
        let timed = match &entry.content {
            EntryContent::Thought { .. } => true,
            EntryContent::Tool(tool) => matches!(
                tool.category,
                ToolCategory::Run
                    | ToolCategory::Subagent
                    | ToolCategory::Fetch
                    | ToolCategory::Other
            ),
            _ => false,
        };
        let running = entry.status == EntryStatus::Running;
        let end = entry.ended_at.or_else(|| running.then(now_ms))?;
        Some(end.saturating_sub(entry.at?)).filter(|took| timed && *took >= 1000)
    }

    /// Whether the Agent waits for an answer about this step.
    fn waits(&self, entry: &Entry) -> bool {
        self.model.state().requests.iter().any(|id| {
            self.model
                .entry(id)
                .and_then(Entry::request)
                .is_some_and(|request| {
                    matches!(
                        &request.kind,
                        condr_core::chat::RequestKind::Permission { call: Some(call), .. }
                            if *call == entry.id
                    )
                })
        })
    }

    fn step_icon(&self, status: EntryStatus, icon: Glyph, waits: bool, cx: &App) -> AnyElement {
        let theme = cx.theme();
        if waits {
            return Icon::new(Glyph::CircleAlert)
                .size_3p5()
                .flex_none()
                .text_color(theme.danger)
                .into_any_element();
        }
        let icon = match status {
            EntryStatus::Running => return running_mark(cx),
            EntryStatus::Completed | EntryStatus::Failed => icon,
            EntryStatus::Interrupted => Glyph::Square,
            // Never taken for success.
            EntryStatus::Unknown => Glyph::CircleQuestionMark,
        };
        Icon::new(icon).size_3p5().flex_none().into_any_element()
    }

    /// `Ran 3 commands · Read 2 files`, and how many of them failed. The row's own `status`
    /// has its thoughts as well.
    fn group_line(&self, entries: &[&Entry], status: EntryStatus, at_work: bool, cx: &App) -> Div {
        let waits = entries.iter().any(|entry| self.waits(entry));
        let failed = entries
            .iter()
            .filter(|entry| entry.status == EntryStatus::Failed)
            .count();
        let icon = step_text(entries[0]).icon;
        let theme = cx.theme();
        h_flex()
            .min_w_0()
            .gap_2()
            .text_size(rems(0.8125))
            .text_color(if at_work {
                theme.foreground
            } else {
                theme.muted_foreground
            })
            .child(self.step_icon(status, icon, waits, cx))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(group_text(entries, at_work)),
            )
            .when(failed > 0, |this| {
                this.child(
                    div()
                        .debug_selector(|| "chat-group-failed".into())
                        .flex_none()
                        .text_color(theme.danger)
                        .child(if failed == 1 {
                            t!("chat.group.failed.one", count = 1)
                        } else {
                            t!("chat.group.failed.other", count = failed)
                        }),
                )
            })
    }

    /// Each step of a shared row on a line of its own, which opens as a row does; a file that
    /// was read opens itself.
    fn group_detail(
        &mut self,
        ids: &[EntryId],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let entries: Vec<&Entry> = ids.iter().filter_map(|id| self.model.entry(id)).collect();
        // Thoughts alone are what the row was opened for.
        let thoughts = entries
            .iter()
            .all(|entry| matches!(entry.content, EntryContent::Thought { .. }));
        let mut detail = Vec::new();
        for id in ids {
            let Some(entry) = self.model.entry(id) else {
                continue;
            };
            let file = as_tool(entry)
                .filter(|tool| tool.category == ToolCategory::Read)
                .filter(|_| entry.status != EntryStatus::Failed)
                .and_then(|tool| self.facts.places.file(&tool.title));
            let key = SharedString::from(format!("chat-part-{id}"));
            let fold = Fold::Part(id.clone());
            let open = self.folds.open(&fold, thoughts);
            let shown = self.folds.shown(&fold, open);
            let hover = cx.theme().foreground;
            let line = self
                .step_line(entry, cx)
                .id(key.clone())
                .debug_selector(|| "chat-part".into())
                .role(Role::Button)
                .w_full()
                .cursor_pointer()
                .hover(move |style| style.text_color(hover));
            let Some(file) = file else {
                let line = line.aria_expanded(open).child(chevron(open)).on_click(
                    cx.listener(move |this, _, _, cx| this.toggle(fold.clone(), !open, cx)),
                );
                let own = if shown > 0. {
                    self.step_detail(id, false, window, cx)
                } else {
                    Vec::new()
                };
                let part = v_flex()
                    .w_full()
                    .min_w_0()
                    .child(line)
                    .when(!own.is_empty(), |this| {
                        this.child(Reveal::new((key, "detail"), shown, detail_box(own)))
                    });
                detail.push(part.into_any_element());
                continue;
            };
            let line = line.on_click(
                cx.listener(move |this, _, window, cx| this.show_file(file.clone(), window, cx)),
            );
            detail.push(line.into_any_element());
        }
        detail
    }

    /// What a step was given and what came of it, unless that is `told` below it.
    fn step_detail(
        &mut self,
        id: &EntryId,
        told: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(entry) = self.model.entry(id) else {
            return Vec::new();
        };
        let (places, cut) = (&self.facts.places, entry.cut);
        let mut detail = Vec::new();
        let mut images = Vec::new();
        match &entry.content {
            EntryContent::Thought { text } => {
                if !text.trim().is_empty() {
                    let state = self.texts.markdown(TextKey::of(id), text, cx);
                    let view = markdown_view(&state, places, self.facts.code_font_size, cx);
                    detail.push(
                        div()
                            .w_full()
                            .text_size(rems(0.8125))
                            .opacity(0.75)
                            .child(view)
                            .into_any_element(),
                    );
                }
            }
            EntryContent::Todo(items) => detail.push(todo_list(items, cx)),
            EntryContent::Tool(tool) => {
                for (part, diff) in tool.diffs.iter().enumerate() {
                    let key = TextKey {
                        entry: id.clone(),
                        part,
                    };
                    detail.push(diff_box(&mut self.texts, places, key, diff, window, cx));
                }
                let input = tool.input.trim();
                if tool.diffs.is_empty() && shows_input(tool) {
                    let id = format!("chat-input-{id}");
                    detail.push(output_box(id, input, false, window, cx));
                }
                let output = tool.output.trim_end();
                let said = tool.diffs.is_empty() || entry.status == EntryStatus::Failed;
                if said && !told && !output.trim().is_empty() {
                    let id = format!("chat-output-{id}");
                    let grows = entry.status == EntryStatus::Running;
                    detail.push(output_box(id, output, grows, window, cx));
                }
                images.clone_from(&tool.images);
            }
            _ => {}
        }
        if !images.is_empty() {
            let images: Vec<AnyElement> = images
                .iter()
                .map(|image| self.image_chip(image, cx))
                .collect();
            detail.push(
                h_flex()
                    .flex_wrap()
                    .gap_1p5()
                    .children(images)
                    .into_any_element(),
            );
        }
        if let Some(cut) = cut {
            detail.push(cut_note(cut, cx));
        }
        detail
    }
}

fn as_tool(entry: &Entry) -> Option<&ToolCall> {
    match &entry.content {
        EntryContent::Tool(tool) => Some(tool),
        _ => None,
    }
}

/// What a row or a step in one opens on, under its line.
fn detail_box(detail: Vec<AnyElement>) -> Div {
    v_flex()
        .w_full()
        .min_w_0()
        .pt_1p5()
        .pl(rems(INDENT))
        .gap_1p5()
        .children(detail)
}

/// What the present step works on, under the row's line.
fn now_box(text: String, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .debug_selector(|| "chat-step-now".into())
        .w_full()
        .min_w_0()
        .pt_0p5()
        .pl(rems(INDENT))
        .font_family(theme.mono_font_family.clone())
        .text_size(rems(0.75))
        .text_color(theme.muted_foreground)
        .child(div().w_full().line_clamp(2).text_ellipsis().child(text))
}

/// A file's change under its path, which opens the Diff Pane.
pub(super) fn diff_box(
    texts: &mut Texts,
    places: &Places,
    key: TextKey,
    diff: &ToolDiff,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let body = (!diff.hunks.is_empty()).then(|| {
        texts
            .diff(key.clone(), diff, window, cx)
            .unwrap_or_else(|| {
                let patch = patch_text(Some(diff.status), &diff.hunks);
                output_box(format!("chat-patch-{key}"), &patch, false, window, cx)
            })
    });
    let theme = cx.theme();
    let target = places.file(&diff.path);
    let link = theme.link;
    let path = match &diff.old_path {
        Some(old) if *old != diff.path => format!("{old} → {}", diff.path),
        _ => diff.path.clone(),
    };
    v_flex()
        .debug_selector(|| "chat-diff".into())
        .w_full()
        .min_w_0()
        .border_1()
        .border_color(theme.border)
        .rounded(theme.radius)
        .child(
            h_flex()
                .id(SharedString::from(format!("chat-diff-{key}")))
                .w_full()
                .h(rems(1.75))
                .px_2p5()
                .gap_2()
                .when(body.is_some(), |this| {
                    this.border_b_1().border_color(theme.border)
                })
                .child(path_text(&path, cx).flex_1())
                .child(diff_stat(diff.stat, cx))
                .when_some(target, |this, target| {
                    this.role(Role::Button)
                        .cursor_pointer()
                        .hover(move |style| style.text_color(link))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.show_diff(target.clone(), window, cx)
                        }))
                }),
        )
        .children(body)
        .into_any_element()
}

/// Text a tool was given or gave back, in the code font and as it came. One that grows
/// stays on its end unless the person scrolled it.
pub(super) fn output_box(
    id: String,
    text: &str,
    grows: bool,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let id = SharedString::from(id);
    let scroll = window
        .use_keyed_state(id.clone(), cx, |_, _| ScrollHandle::new())
        .read(cx)
        .clone();
    if grows && scroll.offset().y <= px(1.) - scroll.max_offset().y {
        scroll.scroll_to_bottom();
    }
    let theme = cx.theme();
    div()
        .debug_selector(|| "chat-output".into())
        .relative()
        .w_full()
        .min_w_0()
        .border_1()
        .border_color(theme.border)
        .rounded(theme.radius)
        .bg(theme.muted.opacity(0.5))
        .font_family(theme.mono_font_family.clone())
        .text_size(rems(0.75))
        .child(
            div()
                .id(SharedString::from(format!("{id}-scroll")))
                .w_full()
                .max_h(rems(OUTPUT_MAX_HEIGHT))
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .pl_2p5()
                // Clear of the Kit's scrollbar.
                .pr_4()
                .py_2()
                .child(SelectableText::new(id, without_escapes(text).into_owned())),
        )
        // The Kit's track is the window's colour, which the box is not.
        .child(
            div().absolute().inset_0().child(
                Scrollbar::vertical(&scroll)
                    .styles(|styles| styles.track(|track| track.bg(transparent_black()))),
            ),
        )
        .into_any_element()
}

/// Whether what a tool was given says more than its row does.
fn shows_input(tool: &ToolCall) -> bool {
    let input = tool.input.trim();
    match tool.category {
        // The row has the first line of the command.
        ToolCategory::Run => input.lines().count() > 1 || input.chars().count() > 80,
        ToolCategory::Other => !input.is_empty() && input != tool.title.trim(),
        _ => false,
    }
}

fn step_text(entry: &Entry) -> StepLine {
    let running = entry.status == EntryStatus::Running;
    let line = |icon, verb, target: &str| StepLine {
        icon,
        verb,
        target: target.trim().lines().next().unwrap_or_default().to_owned(),
        path: false,
        stat: None,
    };
    match &entry.content {
        EntryContent::Thought { .. } if running => line(Glyph::Brain, t!("chat.step.thinking"), ""),
        EntryContent::Thought { .. } => line(Glyph::Brain, t!("chat.step.thought"), ""),
        EntryContent::Todo(items) => {
            line(Glyph::ListTodo, t!("chat.step.todo"), &todo_count(items))
        }
        EntryContent::Tool(tool) => match tool.category {
            ToolCategory::Read => StepLine {
                path: true,
                ..line(Glyph::FileText, t!("chat.step.read"), &tool.title)
            },
            ToolCategory::Edit => {
                let stat = tool.diffs.iter().map(|diff| diff.stat).sum();
                match tool.diffs.as_slice() {
                    [] => StepLine {
                        path: true,
                        ..line(Glyph::Pencil, t!("chat.step.edit"), &tool.title)
                    },
                    [diff] => StepLine {
                        path: true,
                        stat: Some(stat),
                        ..line(Glyph::Pencil, t!("chat.step.edit"), &diff.path)
                    },
                    diffs => StepLine {
                        stat: Some(stat),
                        ..line(
                            Glyph::Pencil,
                            t!("chat.step.edit_files", count = diffs.len()),
                            "",
                        )
                    },
                }
            }
            ToolCategory::Run => line(Glyph::Terminal, t!("chat.step.run"), command(tool)),
            ToolCategory::Search => line(Glyph::Search, t!("chat.step.search"), &tool.title),
            ToolCategory::Fetch => line(Glyph::Globe, t!("chat.step.fetch"), &tool.title),
            ToolCategory::Subagent => line(Glyph::Bot, t!("chat.step.subagent"), &tool.title),
            ToolCategory::Other => line(Glyph::Wrench, Cow::Owned(tool.name.clone()), &tool.title),
        },
        _ => line(Glyph::Puzzle, Cow::Owned(entry.summary.clone()), ""),
    }
}

fn command(tool: &ToolCall) -> &str {
    if tool.input.trim().is_empty() {
        &tool.title
    } else {
        &tool.input
    }
}

/// `$ cargo test`, or `Read src/lib.rs`, on one line however many it has.
fn work_text(entry: &Entry) -> String {
    let text = match as_tool(entry) {
        Some(tool) if tool.category == ToolCategory::Run => format!("$ {}", command(tool).trim()),
        _ => {
            let line = step_text(entry);
            format!("{} {}", line.verb, line.target)
        }
    };
    let text = text.chars().take(NOW_LENGTH);
    text.map(|char| if char == '\n' { ' ' } else { char })
        .collect()
}

/// What the Agent says a command is for, when it said more than the command.
fn purpose(entry: &Entry) -> Option<&str> {
    let tool = as_tool(entry).filter(|tool| tool.category == ToolCategory::Run)?;
    let title = tool.title.trim();
    let told = title.trim_end_matches('…');
    (!told.is_empty() && !tool.input.contains(told)).then_some(title)
}

/// What the icon of a shared row says: what most wants a look among its steps. A failed one
/// is counted beside it, since the Agent went on.
fn group_status(entries: &[&Entry]) -> EntryStatus {
    [
        EntryStatus::Running,
        EntryStatus::Unknown,
        EntryStatus::Interrupted,
    ]
    .into_iter()
    .find(|status| entries.iter().any(|entry| entry.status == *status))
    .unwrap_or(EntryStatus::Completed)
}

/// What the steps of a shared row were, or are while the Agent is `at_work` on them, each
/// sort once, in the order they came.
fn group_text(entries: &[&Entry], at_work: bool) -> String {
    #[derive(PartialEq)]
    enum Sort<'a> {
        Thought,
        Todo,
        Run,
        Read,
        Search,
        Fetch,
        Call(&'a str),
    }
    if let [entry] = entries
        && at_work
        && let Some(purpose) = purpose(entry)
    {
        return purpose.to_owned();
    }
    let mut sorts: Vec<(Sort, usize)> = Vec::new();
    for entry in entries {
        let sort = match &entry.content {
            EntryContent::Thought { .. } => Sort::Thought,
            EntryContent::Todo(_) => Sort::Todo,
            EntryContent::Tool(tool) => match tool.category {
                ToolCategory::Run => Sort::Run,
                ToolCategory::Read => Sort::Read,
                ToolCategory::Search => Sort::Search,
                ToolCategory::Fetch => Sort::Fetch,
                _ => Sort::Call(&tool.name),
            },
            _ => continue,
        };
        match sorts.iter_mut().find(|(known, _)| *known == sort) {
            Some((_, count)) => *count += 1,
            None => sorts.push((sort, 1)),
        }
    }
    let texts = sorts.into_iter().map(|(sort, count)| match (sort, count) {
        (Sort::Thought, _) => t!("chat.group.thought"),
        (Sort::Todo, _) => t!("chat.group.todo"),
        (Sort::Run, 1) if at_work => t!("chat.group.now.run.one", count = 1),
        (Sort::Run, count) if at_work => t!("chat.group.now.run.other", count = count),
        (Sort::Run, 1) => t!("chat.group.run.one", count = 1),
        (Sort::Run, count) => t!("chat.group.run.other", count = count),
        (Sort::Read, 1) if at_work => t!("chat.group.now.read.one", count = 1),
        (Sort::Read, count) if at_work => t!("chat.group.now.read.other", count = count),
        (Sort::Read, 1) => t!("chat.group.read.one", count = 1),
        (Sort::Read, count) => t!("chat.group.read.other", count = count),
        (Sort::Search, _) if at_work => t!("chat.group.now.search"),
        (Sort::Search, 1) => t!("chat.group.search.one"),
        (Sort::Search, count) => t!("chat.group.search.other", count = count),
        (Sort::Fetch, 1) if at_work => t!("chat.group.now.fetch.one", count = 1),
        (Sort::Fetch, count) if at_work => t!("chat.group.now.fetch.other", count = count),
        (Sort::Fetch, 1) => t!("chat.group.fetch.one", count = 1),
        (Sort::Fetch, count) => t!("chat.group.fetch.other", count = count),
        (Sort::Call(name), _) if at_work => t!("chat.group.now.call", name = name),
        (Sort::Call(name), 1) => t!("chat.group.call.one", name = name),
        (Sort::Call(name), count) => t!("chat.group.call.other", name = name, count = count),
    });
    texts.collect::<Vec<_>>().join(" · ")
}

/// `2 / 5`.
pub(super) fn todo_count(items: &[TodoItem]) -> String {
    let done = items
        .iter()
        .filter(|item| item.status == TodoStatus::Completed)
        .count();
    format!("{done} / {}", items.len())
}

pub(super) fn todo_list(items: &[TodoItem], cx: &App) -> AnyElement {
    let theme = cx.theme();
    v_flex()
        .debug_selector(|| "chat-todo".into())
        .w_full()
        .gap_1()
        .text_size(rems(0.8125))
        .children(items.iter().map(|item| {
            let icon = match item.status {
                TodoStatus::Pending => Icon::new(Glyph::Circle)
                    .size_3p5()
                    .text_color(theme.muted_foreground)
                    .into_any_element(),
                TodoStatus::Running => running_mark(cx),
                TodoStatus::Completed => Icon::new(Glyph::Check)
                    .size_3p5()
                    .text_color(theme.success)
                    .into_any_element(),
            };
            h_flex()
                .items_start()
                .gap_2()
                .child(div().flex_none().pt(rems(0.1875)).child(icon))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .when(item.status == TodoStatus::Completed, |this| {
                            this.text_color(theme.muted_foreground)
                        })
                        .child(item.text.clone()),
                )
        }))
        .into_any_element()
}

/// `text` without a terminal's escape sequences, which some CLIs leave in an output.
fn without_escapes(text: &str) -> Cow<'_, str> {
    if !text.contains('\x1b') {
        return Cow::Borrowed(text);
    }
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(char) = chars.next() {
        if char != '\x1b' {
            plain.push(char);
            continue;
        }
        match chars.next() {
            // CSI: up to its final byte.
            Some('[') => {
                for char in chars.by_ref() {
                    if ('\x40'..='\x7e').contains(&char) {
                        break;
                    }
                }
            }
            // OSC: up to BEL or ST.
            Some(']') => {
                while let Some(char) = chars.next() {
                    if char == '\x07' || (char == '\x1b' && chars.next_if_eq(&'\\').is_some()) {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    Cow::Owned(plain)
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI's own `test` attribute would shadow the standard one.
    use super::{group_status, group_text, without_escapes, work_text};
    use condr_core::chat::{Entry, EntryContent, EntryId, EntryStatus, ToolCall, ToolCategory};

    fn entry(content: EntryContent) -> Entry {
        Entry {
            id: EntryId::new("e"),
            order: 1,
            turn: None,
            parent: None,
            at: None,
            ended_at: None,
            status: EntryStatus::Completed,
            summary: String::new(),
            cut: None,
            content,
        }
    }

    fn tool(category: ToolCategory) -> Entry {
        entry(EntryContent::Tool(ToolCall {
            category,
            name: String::new(),
            title: String::new(),
            input: String::new(),
            output: String::new(),
            diffs: Vec::new(),
            images: Vec::new(),
            exit_code: None,
        }))
    }

    #[test]
    fn a_shared_row_counts_each_sort_of_step_once() {
        let of = |category, name: &str| {
            let mut entry = tool(category);
            if let EntryContent::Tool(tool) = &mut entry.content {
                tool.name = name.into();
            }
            entry
        };
        let run = of(ToolCategory::Run, "Bash");
        let read = of(ToolCategory::Read, "Read");
        let search = of(ToolCategory::Search, "Grep");
        let call = of(ToolCategory::Other, "Skill");
        let entries = [&run, &read, &run, &search, &read, &call];
        assert_eq!(
            group_text(&entries, false),
            "Ran 2 commands · Read 2 files · Searched once · Called Skill"
        );
        assert_eq!(
            group_text(&entries, true),
            "Running 2 commands · Reading 2 files · Searching · Calling Skill"
        );
    }

    /// The Agent's words for a command, while it runs alone, unless they are the command's.
    #[test]
    fn a_command_at_work_is_told_by_what_it_is_for() {
        let run = |title: &str| {
            let mut entry = tool(ToolCategory::Run);
            if let EntryContent::Tool(tool) = &mut entry.content {
                (tool.title, tool.input) = (title.into(), "cargo test \\\n  -p condr".into());
            }
            entry
        };
        let told = run("Run the tests");
        assert_eq!(group_text(&[&told], true), "Run the tests");
        assert_eq!(group_text(&[&told, &told], true), "Running 2 commands");
        for title in ["cargo test…", ""] {
            assert_eq!(group_text(&[&run(title)], true), "Running 1 command");
        }
        assert_eq!(work_text(&told), "$ cargo test \\   -p condr");
    }

    #[test]
    fn a_shared_row_says_of_its_steps_what_most_wants_a_look() {
        let of = |statuses: [EntryStatus; 2]| {
            let [one, two] = statuses.map(|status| Entry {
                status,
                ..tool(ToolCategory::Read)
            });
            group_status(&[&one, &two])
        };
        use EntryStatus::{Completed, Failed, Interrupted, Running, Unknown};
        assert_eq!(of([Completed, Failed]), Completed);
        assert_eq!(of([Completed, Interrupted]), Interrupted);
        assert_eq!(of([Interrupted, Unknown]), Unknown);
        assert_eq!(of([Unknown, Running]), Running);
    }

    #[test]
    fn an_outputs_escape_sequences_are_left_out() {
        assert_eq!(
            without_escapes("\x1b[1;31merror\x1b[0m: \x1b]8;;http://a\x07link\x1b]8;;\x1b\\ end"),
            "error: link end"
        );
    }
}
