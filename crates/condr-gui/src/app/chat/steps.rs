//! What an Agent did, a row for each step (ADR 0115): thoughts, reads and searches beside
//! one another share one. A row opens on what the step was given and what came of it, a
//! diff for an edit, and the step at work is open on its output as it grows.

use super::entries::{INDENT, chevron, cut_note, duration_text, now_ms, path_text};
use super::rows::Fold;
use super::texts::markdown_view;
use super::view::ChatView;
use crate::app::diff_pane::patch_text;
use crate::widgets::git_marks::diff_stat;
use crate::widgets::spinner::spinner;
use condr_core::GitDiffStat;
use condr_core::chat::{
    Entry, EntryContent, EntryId, EntryStatus, TodoItem, TodoStatus, ToolCall, ToolCategory,
    ToolDiff,
};
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::base::SelectableText;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use std::borrow::Cow;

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
    pub(super) fn render_step(
        &mut self,
        ids: &[EntryId],
        depth: u8,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entries: Vec<Entry> = ids
            .iter()
            .filter_map(|id| self.model.entry(id).cloned())
            .collect();
        let Some(first) = entries.first() else {
            return div().into_any_element();
        };
        let fold = Fold::Step(first.id.clone());
        let theme = cx.theme();
        let hover = theme.foreground;
        let line = if entries.len() == 1 {
            self.step_line(first, cx)
        } else {
            self.group_line(&entries, cx)
        };
        let row = line
            .id(SharedString::from(format!("chat-step-{}", first.id)))
            .debug_selector(|| "chat-step".into())
            .role(Role::Button)
            .aria_expanded(open)
            .w_full()
            .cursor_pointer()
            .hover(move |style| style.text_color(hover))
            .child(chevron(open))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(fold.clone(), !open, cx)));
        let detail = open.then(|| {
            if entries.len() == 1 {
                self.step_detail(&entries[0], window, cx)
            } else {
                self.group_detail(&entries, window, cx)
            }
        });
        v_flex()
            .w_full()
            .min_w_0()
            .pl(rems(INDENT * f32::from(depth)))
            .child(row)
            .children(detail.filter(|detail| !detail.is_empty()).map(|detail| {
                v_flex()
                    .debug_selector(|| "chat-step-detail".into())
                    .w_full()
                    .min_w_0()
                    .pt_1p5()
                    .pl(rems(INDENT))
                    .gap_1p5()
                    .children(detail)
            }))
            .into_any_element()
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
            EntryStatus::Running => return spinner(theme.warning).size_3p5().into_any_element(),
            EntryStatus::Completed | EntryStatus::Failed => icon,
            EntryStatus::Interrupted => Glyph::Square,
            // Never taken for success.
            EntryStatus::Unknown => Glyph::CircleQuestionMark,
        };
        Icon::new(icon).size_3p5().flex_none().into_any_element()
    }

    /// `Thought · Read 2 files · Searched once`, and how many of them failed.
    fn group_line(&self, entries: &[Entry], cx: &App) -> Div {
        let waits = entries.iter().any(|entry| self.waits(entry));
        let failed = entries
            .iter()
            .filter(|entry| entry.status == EntryStatus::Failed)
            .count();
        let icon = step_text(&entries[0]).icon;
        let theme = cx.theme();
        h_flex()
            .min_w_0()
            .gap_2()
            .text_size(rems(0.8125))
            .text_color(theme.muted_foreground)
            .child(self.step_icon(group_status(entries), icon, waits, cx))
            .child(div().min_w_0().truncate().child(group_text(entries)))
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

    /// Each step of a shared row on a line of its own, a thought in full.
    fn group_detail(
        &mut self,
        entries: &[Entry],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut detail = Vec::new();
        for entry in entries {
            let file = match &entry.content {
                EntryContent::Tool(tool) if tool.category == ToolCategory::Read => {
                    self.facts.places.file(&tool.title)
                }
                _ => None,
            };
            let hover = cx.theme().foreground;
            detail.push(
                self.step_line(entry, cx)
                    .id(SharedString::from(format!("chat-part-{}", entry.id)))
                    .when_some(file, |this, file| {
                        this.role(Role::Button)
                            .cursor_pointer()
                            .hover(move |style| style.text_color(hover))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.show_file(file.clone(), window, cx)
                            }))
                    })
                    .into_any_element(),
            );
            if matches!(entry.content, EntryContent::Thought { .. })
                || entry.status == EntryStatus::Failed
            {
                detail.extend(self.step_detail(entry, window, cx));
            }
        }
        detail
    }

    /// What a step was given and what came of it.
    fn step_detail(
        &mut self,
        entry: &Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut detail = Vec::new();
        match &entry.content {
            EntryContent::Thought { text } => {
                if !text.trim().is_empty() {
                    let state = self
                        .texts
                        .markdown(entry.id.as_str().to_owned().into(), text, cx);
                    let view =
                        markdown_view(&state, &self.facts.places, self.facts.code_font_size, cx);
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
                for (ix, diff) in tool.diffs.iter().enumerate() {
                    let key = format!("{}\n{ix}", entry.id);
                    detail.push(self.diff_box(key.into(), diff, window, cx));
                }
                let input = tool.input.trim();
                if tool.diffs.is_empty() && shows_input(tool) {
                    detail.push(self.output_box(
                        format!("chat-input-{}", entry.id),
                        input,
                        false,
                        window,
                        cx,
                    ));
                }
                // A subagent's own Entries stand below and end with it.
                let output = tool.output.trim_end();
                let told = tool.category == ToolCategory::Subagent
                    && self
                        .model
                        .entries()
                        .iter()
                        .any(|child| child.parent.as_ref() == Some(&entry.id));
                let said = tool.diffs.is_empty() || entry.status == EntryStatus::Failed;
                if said && !told && !output.trim().is_empty() {
                    detail.push(self.output_box(
                        format!("chat-output-{}", entry.id),
                        output,
                        entry.status == EntryStatus::Running,
                        window,
                        cx,
                    ));
                }
                if !tool.images.is_empty() {
                    let images: Vec<AnyElement> = tool
                        .images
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
            }
            _ => {}
        }
        if let Some(cut) = entry.cut {
            detail.push(cut_note(cut, cx));
        }
        detail
    }

    /// A file's change under its path, which opens the Diff Pane.
    pub(super) fn diff_box(
        &mut self,
        key: SharedString,
        diff: &ToolDiff,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let body = (!diff.hunks.is_empty()).then(|| {
            self.texts
                .diff(key.clone(), diff, window, cx)
                .unwrap_or_else(|| {
                    let patch = patch_text(Some(diff.status), &diff.hunks);
                    self.output_box(format!("{key}-patch"), &patch, false, window, cx)
                })
        });
        let theme = cx.theme();
        let target = self.facts.places.file(&diff.path);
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
        &mut self,
        id: String,
        text: &str,
        grows: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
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
                let stat =
                    tool.diffs
                        .iter()
                        .fold(GitDiffStat::default(), |sum, diff| GitDiffStat {
                            added: sum.added.saturating_add(diff.stat.added),
                            deleted: sum.deleted.saturating_add(diff.stat.deleted),
                        });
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
            ToolCategory::Run => {
                let command = if tool.input.trim().is_empty() {
                    &tool.title
                } else {
                    &tool.input
                };
                line(Glyph::Terminal, t!("chat.step.run"), command)
            }
            ToolCategory::Search => line(Glyph::Search, t!("chat.step.search"), &tool.title),
            ToolCategory::Fetch => line(Glyph::Globe, t!("chat.step.fetch"), &tool.title),
            ToolCategory::Subagent => line(Glyph::Bot, t!("chat.step.subagent"), &tool.title),
            ToolCategory::Other => line(Glyph::Wrench, Cow::Owned(tool.name.clone()), &tool.title),
        },
        _ => line(Glyph::Puzzle, Cow::Owned(entry.summary.clone()), ""),
    }
}

/// What the icon of a shared row says: what most wants a look among its steps. A failed one
/// is counted beside it, since the Agent went on.
fn group_status(entries: &[Entry]) -> EntryStatus {
    [
        EntryStatus::Running,
        EntryStatus::Unknown,
        EntryStatus::Interrupted,
    ]
    .into_iter()
    .find(|status| entries.iter().any(|entry| entry.status == *status))
    .unwrap_or(EntryStatus::Completed)
}

/// What the steps of a shared row were, each sort once, in the order they came.
fn group_text(entries: &[Entry]) -> String {
    #[derive(PartialEq)]
    enum Sort {
        Thought,
        Read,
        Search,
        Fetch,
        Todo,
    }
    let mut sorts: Vec<(Sort, usize)> = Vec::new();
    for entry in entries {
        let sort = match &entry.content {
            EntryContent::Thought { .. } => Sort::Thought,
            EntryContent::Todo(_) => Sort::Todo,
            EntryContent::Tool(tool) => match tool.category {
                ToolCategory::Search => Sort::Search,
                ToolCategory::Fetch => Sort::Fetch,
                _ => Sort::Read,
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
        (Sort::Read, 1) => t!("chat.group.read.one", count = 1),
        (Sort::Read, count) => t!("chat.group.read.other", count = count),
        (Sort::Search, 1) => t!("chat.group.search.one"),
        (Sort::Search, count) => t!("chat.group.search.other", count = count),
        (Sort::Fetch, 1) => t!("chat.group.fetch.one", count = 1),
        (Sort::Fetch, count) => t!("chat.group.fetch.other", count = count),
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
                TodoStatus::Running => spinner(theme.warning).size_3p5().into_any_element(),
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
    use super::{group_status, group_text, without_escapes};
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
        let thought = entry(EntryContent::Thought {
            text: String::new(),
        });
        assert_eq!(
            group_text(&[
                thought.clone(),
                tool(ToolCategory::Read),
                thought,
                tool(ToolCategory::Read),
                tool(ToolCategory::Search),
            ]),
            "Thought · Read 2 files · Searched once"
        );
    }

    #[test]
    fn a_shared_row_says_of_its_steps_what_most_wants_a_look() {
        let steps = |statuses: &[EntryStatus]| -> Vec<Entry> {
            let step = |status: &EntryStatus| Entry {
                status: *status,
                ..tool(ToolCategory::Read)
            };
            statuses.iter().map(step).collect()
        };
        use EntryStatus::{Completed, Failed, Interrupted, Running, Unknown};
        assert_eq!(group_status(&steps(&[Completed, Failed])), Completed);
        assert_eq!(group_status(&steps(&[Completed, Interrupted])), Interrupted);
        assert_eq!(group_status(&steps(&[Interrupted, Unknown])), Unknown);
        assert_eq!(group_status(&steps(&[Unknown, Running])), Running);
    }

    #[test]
    fn an_outputs_escape_sequences_are_left_out() {
        assert_eq!(
            without_escapes("\x1b[1;31merror\x1b[0m: \x1b]8;;http://a\x07link\x1b]8;;\x1b\\ end"),
            "error: link end"
        );
    }
}
