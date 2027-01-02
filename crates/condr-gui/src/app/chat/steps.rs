//! What an Agent did (ADR 0115): an edit and a subagent have a row each, what else stands
//! side by side shares one. While the Agent is at it a row says so and, on two lines at
//! most, what the present step works on; then it is one line. It opens on its steps, and a
//! step on what it was given and what came of it, in one frame with its line, or a diff for an
//! edit. The images it gave are below the row, open or not.

use super::entries::{
    INDENT, chevron, cut_note, cut_start_note, duration_text, now_ms, path_text, running_mark,
};
use super::folds::Fold;
use super::host::Host as _;
use super::reveal::Reveal;
use super::texts::{Places, TextKey, Texts, markdown_view};
use super::view::ChatView;
use crate::app::diff_pane::patch_text;
use crate::widgets::git_marks::diff_stat;
use condr_client::chat::{
    StepSort, StepsLine, as_tool, command, steps_images, steps_line, steps_status,
};
use condr_core::GitDiffStat;
use condr_core::chat::{
    Entry, EntryContent, EntryId, EntryStatus, TodoItem, TodoStatus, ToolCall, ToolCategory,
    ToolDiff,
};
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::base::{SelectableText, spring};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use relative_path::RelativePathBuf;
use rust_i18n::t;
use std::borrow::Cow;

/// How much of what the present step works on is looked at, more than its lines hold.
const NOW_LENGTH: usize = 400;
/// The most of a text that is shown before it scrolls by itself, in rems.
const TEXT_MAX_HEIGHT: f32 = 12.;
/// The same of a command with its output.
const STEP_MAX_HEIGHT: f32 = 16.;
/// How far a step's frame stands out from its line at the sides, and above and below it, so
/// that the line stays where it is when it opens, in rems.
const FRAME_SIDE: f32 = 0.625;
const FRAME_TOP: f32 = 0.25;

/// What a step is about, beside its icon.
struct StepLine {
    icon: Glyph,
    verb: Cow<'static, str>,
    /// What it reads, runs or looks for.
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
        let images = steps_images(&entries);
        // Its only step has nothing to say but the image below it.
        let bare = matches!(entries[..], [entry] if is_bare(entry));
        let file = bare.then(|| self.file_read(first)).flatten();
        let hover = cx.theme().foreground;
        let row = self
            .row_line(&entries, at_work, cx)
            .id(key.clone())
            .debug_selector(|| "chat-step".into())
            .w_full()
            .when(!bare || file.is_some(), |this| {
                this.role(Role::Button)
                    .cursor_pointer()
                    .hover(move |style| style.text_color(hover))
            })
            .when(!bare, |this| this.aria_expanded(open).child(chevron(open)));
        // What it works on goes with a move once it does no longer.
        let motion = cx.theme().motion_tokens().spring_control;
        let to = if at_work && !open { 1. } else { 0. };
        let now = spring((key.clone(), "at-work"), to, motion, window, cx);
        let now = (now > 0.)
            .then(|| self.model.present_step(&entries))
            .flatten()
            .map(work_text)
            .map(|text| Reveal::new((key.clone(), "now"), now, now_box(text, cx)));
        let shown = self.folds.shown(&fold, open);
        let detail = match ids {
            _ if shown <= 0. => None,
            [id] => self.step_detail(id, told, window, cx),
            ids => Some(Detail::Under(self.group_detail(ids, window, cx))),
        };
        let row = match file {
            Some(file) => row.on_click(
                cx.listener(move |this, _, window, cx| this.show_file(file.clone(), window, cx)),
            ),
            None if bare => row,
            None => row.on_click(cx.listener(move |this, _, _, cx| {
                if let Some(part) = alone.clone() {
                    this.folds.set(part, !open);
                }
                this.toggle(fold.clone(), !open, cx)
            })),
        };
        let indent = INDENT * f32::from(depth);
        let room = self.column_width(window) - indent - INDENT;
        let images = self.image_strip(ids[0].as_str(), images, room, false, cx);
        div()
            .w_full()
            .min_w_0()
            .pl(rems(indent))
            .child(opening(
                key,
                v_flex().child(row).children(now),
                detail,
                shown,
                cx,
            ))
            .children(images.map(|images| div().pt_1p5().pl(rems(INDENT)).child(images)))
            .into_any_element()
    }

    /// The file of the Workspace that a step read.
    fn file_read(&self, entry: &Entry) -> Option<RelativePathBuf> {
        as_tool(entry)
            .filter(|tool| tool.category == ToolCategory::Read)
            .filter(|_| entry.status != EntryStatus::Failed)
            .and_then(|tool| self.facts.places.file(&tool.title))
    }

    /// The line of a row: its only step, thoughts aside, or how many there were of each sort.
    fn row_line(&self, entries: &[&Entry], at_work: bool, cx: &App) -> Div {
        match steps_line(entries, at_work) {
            Some(StepsLine::Step(entry)) => self.step_line(entry, cx),
            Some(StepsLine::Group {
                first,
                purpose,
                counts,
                failed,
            }) => {
                let text = match purpose {
                    Some(purpose) => purpose.to_owned(),
                    None => counts_text(&counts, at_work),
                };
                let icon = step_text(first).icon;
                let waits = entries.iter().any(|entry| self.model.waits(entry));
                let icon = self.step_icon(steps_status(entries), icon, waits, cx);
                group_line(icon, text, failed, at_work, cx)
            }
            None => div(),
        }
    }

    /// The line a step takes, without what opens it.
    fn step_line(&self, entry: &Entry, cx: &App) -> Div {
        let theme = cx.theme();
        let line = step_text(entry);
        let waits = self.model.waits(entry);
        let failed = entry.status == EntryStatus::Failed;
        let took = self.step_time(entry);
        let exit = match &entry.content {
            EntryContent::Tool(tool) => tool.exit_code.filter(|code| *code != 0),
            _ => None,
        };
        h_flex()
            .min_w_0()
            .gap_2()
            .text_size(rems(0.875))
            .text_color(theme.muted_foreground)
            .child(self.step_icon(entry.status, line.icon, waits, cx))
            .child(div().flex_none().child(line.verb))
            .when(!line.target.is_empty(), |this| {
                this.child(if line.path {
                    path_text(&line.target)
                } else {
                    div().min_w_0().truncate().child(line.target)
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
            let (file, bare) = (self.file_read(entry), is_bare(entry));
            let key = SharedString::from(format!("chat-part-{id}"));
            let fold = Fold::Part(id.clone());
            let open = self.folds.open(&fold, thoughts);
            let shown = self.folds.shown(&fold, open);
            let hover = cx.theme().foreground;
            let line = self
                .step_line(entry, cx)
                .id(key.clone())
                .debug_selector(|| "chat-part".into())
                .w_full();
            if bare && file.is_none() {
                detail.push(line.into_any_element());
                continue;
            }
            let line = line
                .role(Role::Button)
                .cursor_pointer()
                .hover(move |style| style.text_color(hover));
            let Some(file) = file else {
                let line = line.aria_expanded(open).child(chevron(open)).on_click(
                    cx.listener(move |this, _, _, cx| this.toggle(fold.clone(), !open, cx)),
                );
                let own = (shown > 0.)
                    .then(|| self.step_detail(id, false, window, cx))
                    .flatten();
                detail.push(opening(key, line, own, shown, cx).into_any_element());
                continue;
            };
            let line = line.on_click(
                cx.listener(move |this, _, window, cx| this.show_file(file.clone(), window, cx)),
            );
            detail.push(line.into_any_element());
        }
        detail
    }

    /// What a step was given and what came of it, unless that is `told` below it; None when
    /// there is nothing of either.
    fn step_detail(
        &mut self,
        id: &EntryId,
        told: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Detail> {
        let entry = self.model.entry(id)?;
        let framed = as_tool(entry).is_some_and(|tool| tool.diffs.is_empty());
        let (places, cut) = (&self.facts.places, entry.cut);
        let ran = as_tool(entry).is_some_and(|tool| tool.category == ToolCategory::Run);
        let mut texts = None;
        let mut detail = Vec::new();
        match &entry.content {
            EntryContent::Thought { text } => {
                if !text.trim().is_empty() {
                    let state = self.texts.markdown(TextKey::of(id), text, cx);
                    let view = markdown_view(&state, places, cx);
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
                let output = Some(tool.output.trim_end())
                    .filter(|output| !told && !output.trim().is_empty());
                let output_id = format!("chat-output-{id}");
                if framed {
                    let given = given(tool).map(|given| {
                        let prompt = tool.category == ToolCategory::Run;
                        let prompt = prompt.then(|| {
                            let muted = cx.theme().muted_foreground;
                            div().flex_none().text_color(muted).child("$ ")
                        });
                        h_flex()
                            .debug_selector(|| "chat-given".into())
                            .items_start()
                            .children(prompt)
                            .child(code(format!("chat-input-{id}"), given))
                            .into_any_element()
                    });
                    let output = output.map(|output| code(output_id.clone(), output));
                    let parts: Vec<_> = given.into_iter().chain(output).collect();
                    let shape = CodeShape {
                        wraps: false,
                        max_height: STEP_MAX_HEIGHT,
                        grows: entry.status == EntryStatus::Running,
                    };
                    texts =
                        (!parts.is_empty()).then(|| code_area(output_id, parts, shape, window, cx));
                } else if let Some(output) = output.filter(|_| entry.status == EntryStatus::Failed)
                {
                    detail.push(output_box(output_id, output, false, window, cx));
                }
            }
            _ => {}
        }
        if let Some(cut) = cut {
            detail.push(match ran {
                true => cut_start_note(cut, cx),
                false => cut_note(cut, cx),
            });
        }
        if texts.is_none() && detail.is_empty() {
            return None;
        }
        Some(if framed {
            Detail::Framed(texts, detail)
        } else {
            Detail::Under(detail)
        })
    }
}

/// `Ran 3 commands · Read 2 files`, and how many of them failed.
fn group_line(icon: AnyElement, text: String, failed: usize, at_work: bool, cx: &App) -> Div {
    let theme = cx.theme();
    h_flex()
        .min_w_0()
        .gap_2()
        .text_size(rems(0.875))
        .text_color(if at_work {
            theme.foreground
        } else {
            theme.muted_foreground
        })
        .child(icon)
        .child(div().min_w_0().truncate().child(text))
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

/// What a row or a step in one opens on.
enum Detail {
    /// Set in under its line.
    Under(Vec<AnyElement>),
    /// In one frame with its line: what it was given and gave back, and the rest below that.
    Framed(Option<Div>, Vec<AnyElement>),
}

/// `line` and as much of what it opens on as is `shown`.
fn opening(
    key: SharedString,
    line: impl IntoElement,
    detail: Option<Detail>,
    shown: f32,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    // As much below a frame as it takes of what is above it, so two of them do not touch.
    let below = rems(FRAME_TOP * shown);
    let (frame, detail) = match detail {
        None => (None, None),
        Some(Detail::Under(parts)) => {
            let parts = v_flex().gap_1p5().children(parts);
            (None, Some(parts.pt_1p5().pl(rems(INDENT))))
        }
        Some(Detail::Framed(texts, rest)) => {
            // It takes no room above, so its line does not move for it.
            let frame = div()
                .debug_selector(|| "chat-step-frame".into())
                .absolute()
                .top(rems(-FRAME_TOP))
                .bottom(below)
                .left(rems(-FRAME_SIDE))
                .right(rems(-FRAME_SIDE))
                .border_1()
                .border_color(theme.border.opacity(shown))
                .rounded(theme.radius)
                .bg(theme.muted.opacity(0.5 * shown));
            let body = v_flex()
                .mx(rems(-FRAME_SIDE))
                // The frame's own line.
                .px(px(1.))
                .pb(px(1.))
                .border_t_1()
                .border_color(theme.border)
                .children(texts)
                .when(!rest.is_empty(), |this| {
                    let rest = v_flex().gap_1p5().children(rest);
                    this.child(rest.px(rems(FRAME_SIDE)).py_2())
                });
            (Some(frame), Some(div().pt(rems(FRAME_TOP)).child(body)))
        }
    };
    v_flex()
        .relative()
        .w_full()
        .min_w_0()
        .when(frame.is_some(), |this| this.pb(below))
        .children(frame)
        .child(line)
        .children(detail.map(|detail| {
            let detail = detail.w_full().debug_selector(|| "chat-step-detail".into());
            Reveal::new((key, "detail"), shown, detail)
        }))
}

/// What the present step works on, under the row's line.
fn now_box(text: String, cx: &App) -> Div {
    div()
        .debug_selector(|| "chat-step-now".into())
        .w_full()
        .min_w_0()
        .pt_0p5()
        .pl(rems(INDENT))
        .text_size(rems(0.875))
        .text_color(cx.theme().muted_foreground)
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
        texts.diff(key.clone(), diff, cx).unwrap_or_else(|| {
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
                .child(path_text(&path).flex_1())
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

/// Text a tool was given or gave back, in a box of its own; `wraps` for one the person has to
/// see all of.
pub(super) fn output_box(
    id: String,
    text: &str,
    wraps: bool,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let shape = CodeShape {
        wraps,
        max_height: TEXT_MAX_HEIGHT,
        grows: false,
    };
    let area = code_area(id.clone(), vec![code(id, text)], shape, window, cx);
    let theme = cx.theme();
    area.w_full()
        .border_1()
        .border_color(theme.border)
        .rounded(theme.radius)
        .bg(theme.muted.opacity(0.5))
        .into_any_element()
}

struct CodeShape {
    /// Long lines wrap; else they scroll sideways.
    wraps: bool,
    /// What it scrolls past, in rems.
    max_height: f32,
    /// It stays on its end unless the person scrolled it.
    grows: bool,
}

/// `texts` one under another as code (ADR 0116), scrolling together.
fn code_area(
    id: String,
    texts: Vec<AnyElement>,
    shape: CodeShape,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> Div {
    let id = SharedString::from(id);
    let scroll = window
        .use_keyed_state(id.clone(), cx, |_, _| ScrollHandle::new())
        .read(cx)
        .clone();
    if shape.grows && scroll.offset().y <= px(1.) - scroll.max_offset().y {
        scroll.scroll_to_bottom();
    }
    let theme = cx.theme();
    let texts = v_flex().gap(theme.mono_font_size).children(texts);
    // The Kit's track is the window's colour, which the box is not.
    let bar = Scrollbar::new(&scroll)
        .styles(|styles| styles.track(|track| track.bg(transparent_black())));
    let bar = if shape.wraps {
        bar
    } else {
        // A line cut off at the side does not tell that it goes on.
        bar.mode(ScrollbarMode::Always)
    };
    div()
        .debug_selector(|| "chat-output".into())
        .relative()
        .min_w_0()
        .font_family(theme.mono_font_family.clone())
        .text_size(theme.mono_font_size)
        .child(
            div()
                .id(SharedString::from(format!("{id}-scroll")))
                .w_full()
                .max_h(rems(shape.max_height))
                .track_scroll(&scroll)
                .pl_2p5()
                // Clear of the Kit's scrollbars.
                .pr_4()
                .pt_2()
                .map(|this| {
                    if shape.wraps {
                        return this.overflow_y_scroll().pb_2().child(texts.w_full());
                    }
                    this.overflow_scroll()
                        .pb_3()
                        .whitespace_nowrap()
                        // As wide and as high as its text, which is how far it scrolls.
                        .flex()
                        .items_start()
                        .child(texts.flex_none().min_w_full())
                }),
        )
        .child(div().absolute().inset_0().child(bar))
}

/// Text as it came, to select in.
fn code(id: String, text: &str) -> AnyElement {
    let text = without_escapes(text).into_owned();
    SelectableText::new(SharedString::from(id), text).into_any_element()
}

/// What a tool was given: a command always, whose line may be cut short; for the others, when
/// it says more than their line does.
fn given(tool: &ToolCall) -> Option<&str> {
    let given = match tool.category {
        ToolCategory::Run => command(tool).trim(),
        ToolCategory::Other => tool.input.trim(),
        _ => "",
    };
    let told = tool.category != ToolCategory::Run && given == tool.title.trim();
    (!given.is_empty() && !told).then_some(given)
}

/// Whether a step gave images and nothing else to open it for.
fn is_bare(entry: &Entry) -> bool {
    as_tool(entry).is_some_and(|tool| {
        !tool.images.is_empty()
            && tool.diffs.is_empty()
            && tool.output.trim().is_empty()
            && given(tool).is_none()
            && entry.cut.is_none()
    })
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

/// What the steps of a shared row were, or are while the Agent is `at_work` on them.
fn counts_text(counts: &[(StepSort, usize)], at_work: bool) -> String {
    let texts = counts.iter().map(|&(sort, count)| match (sort, count) {
        (StepSort::Thought, _) => t!("chat.group.thought"),
        (StepSort::Todo, _) => t!("chat.group.todo"),
        (StepSort::Run, 1) if at_work => t!("chat.group.now.run.one", count = 1),
        (StepSort::Run, _) if at_work => t!("chat.group.now.run.other", count = count),
        (StepSort::Run, 1) => t!("chat.group.run.one", count = 1),
        (StepSort::Run, _) => t!("chat.group.run.other", count = count),
        (StepSort::Read, 1) if at_work => t!("chat.group.now.read.one", count = 1),
        (StepSort::Read, _) if at_work => t!("chat.group.now.read.other", count = count),
        (StepSort::Read, 1) => t!("chat.group.read.one", count = 1),
        (StepSort::Read, _) => t!("chat.group.read.other", count = count),
        (StepSort::Search, _) if at_work => t!("chat.group.now.search"),
        (StepSort::Search, 1) => t!("chat.group.search.one"),
        (StepSort::Search, _) => t!("chat.group.search.other", count = count),
        (StepSort::Fetch, 1) if at_work => t!("chat.group.now.fetch.one", count = 1),
        (StepSort::Fetch, _) if at_work => t!("chat.group.now.fetch.other", count = count),
        (StepSort::Fetch, 1) => t!("chat.group.fetch.one", count = 1),
        (StepSort::Fetch, _) => t!("chat.group.fetch.other", count = count),
        (StepSort::Call(name), _) if at_work => t!("chat.group.now.call", name = name),
        (StepSort::Call(name), 1) => t!("chat.group.call.one", name = name),
        (StepSort::Call(name), _) => t!("chat.group.call.other", name = name, count = count),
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
    use super::{counts_text, without_escapes, work_text};
    use condr_client::chat::{StepsLine, steps_line};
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

    /// What a row of `entries` says after its mark.
    fn text(entries: &[&Entry], at_work: bool) -> String {
        match steps_line(entries, at_work) {
            Some(StepsLine::Group {
                purpose: Some(purpose),
                ..
            }) => purpose.to_owned(),
            Some(StepsLine::Group { counts, .. }) => counts_text(&counts, at_work),
            _ => panic!("it has a line of its own"),
        }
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
            text(&entries, false),
            "Ran 2 commands · Read 2 files · Searched once · Called Skill"
        );
        assert_eq!(
            text(&entries, true),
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
        assert_eq!(text(&[&told], true), "Run the tests");
        assert_eq!(text(&[&told, &told], true), "Running 2 commands");
        for title in ["cargo test…", ""] {
            assert_eq!(text(&[&run(title)], true), "Running 1 command");
        }
        assert_eq!(work_text(&told), "$ cargo test \\   -p condr");
    }

    #[test]
    fn an_outputs_escape_sequences_are_left_out() {
        assert_eq!(
            without_escapes("\x1b[1;31merror\x1b[0m: \x1b]8;;http://a\x07link\x1b]8;;\x1b\\ end"),
            "error: link end"
        );
    }
}
