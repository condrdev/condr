//! What `/` and `@` list over the composer (ADR 0115): the commands that work in a Chat, the
//! Agent's own and Condr's, and the Workspace's files as the Server finds them.

use super::composer::{Composes as _, person_token, reference_token};
use super::host::Host;
use super::view::ChatView;
use crate::widgets::icons::agent_mark;
use condr_core::AgentKind;
use condr_core::chat::{CLEAR_COMMAND, ChatCommand, EFFORT_COMMAND, FAST_COMMAND, MODEL_COMMAND};
use condr_core::protocol::{ChatFile, ChatFileQuery, ChatRequest};
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use std::ops::Range;

/// The most rows seen at once, in rems.
const MAX_HEIGHT: f32 = 16.;

pub(super) struct Completion {
    /// Where the sign and what follows it stand in the text.
    range: Range<usize>,
    /// What follows the sign.
    query: String,
    items: Items,
    selected: usize,
    scroll: ScrollHandle,
}

enum Items {
    Commands(Vec<ChatCommand>),
    Named {
        people: Vec<Person>,
        /// Those of the last answer; the next one replaces them.
        files: Vec<ChatFile>,
    },
}

/// Someone `@` can name, in a group chat.
pub(super) struct Person {
    /// As it is written after the `@`.
    pub(super) name: String,
    pub(super) agent: Option<AgentKind>,
    pub(super) says: String,
}

impl Items {
    fn len(&self) -> usize {
        match self {
            Self::Commands(commands) => commands.len(),
            Self::Named { people, files } => people.len() + files.len(),
        }
    }
}

/// The sign and what follows it up to `cursor`: a `/` that begins the text, or an `@` that
/// begins a word. Chinese and Japanese put no space before it; an address has a Latin name.
fn trigger(text: &str, cursor: usize) -> Option<(char, Range<usize>)> {
    let before = text.get(..cursor)?;
    if before.starts_with('/') && !before.contains(char::is_whitespace) {
        return Some(('/', 0..cursor));
    }
    let start = before.rfind('@')?;
    let in_word = before[..start].chars().next_back().is_some_and(|last| {
        last.is_ascii_alphanumeric() || matches!(last, '.' | '_' | '-' | '+' | '@')
    });
    (!in_word && !before[start..].contains(char::is_whitespace)).then_some(('@', start..cursor))
}

impl ChatView {
    /// The commands of this Chat: what its Agent offers, and those Condr carries out itself.
    pub(super) fn own_commands(&self) -> Vec<ChatCommand> {
        let own = [
            (CLEAR_COMMAND, t!("chat.command.clear")),
            (MODEL_COMMAND, t!("chat.command.model")),
            (EFFORT_COMMAND, t!("chat.command.effort")),
        ];
        let fast = (self.takes_fast()).then(|| (FAST_COMMAND, t!("chat.command.fast")));
        let offered = &self.model.offer().commands;
        let own = own
            .into_iter()
            .chain(fast)
            .filter(|(name, _)| !offered.iter().any(|command| command.name == *name))
            .map(|(name, description)| ChatCommand {
                name: name.into(),
                description: Some(description.into_owned()),
                hint: None,
            });
        offered.iter().cloned().chain(own).collect()
    }

    /// Whether `text` is one of the commands, which queues and is never steered.
    pub(super) fn is_command(&self, text: &str) -> bool {
        text.strip_prefix('/')
            .and_then(|text| text.split_whitespace().next())
            .is_some_and(|name| {
                self.own_commands()
                    .iter()
                    .any(|command| command.name == name)
            })
    }
}

/// The list, over a Chat's composer or a group chat's.
pub(super) trait Completes: Host {
    /// Lists what the text before the cursor asks for, if anything.
    fn sync_completion(&mut self, cx: &mut Context<Self>) {
        let input = self.composer().input.read(cx);
        let (text, cursor) = (input.value(), input.cursor());
        let in_piece = |range: &Range<usize>| {
            input
                .tokens()
                .iter()
                .any(|span| span.range().start < range.end && range.start < span.range().end)
        };
        let Some((sign, range)) =
            trigger(&text, cursor).filter(|(_, range)| !input.is_composing() && !in_piece(range))
        else {
            self.composer_mut().completion = None;
            return;
        };
        let query = text[range.start + 1..range.end].to_owned();
        let items = if sign == '/' {
            let wanted = query.to_lowercase();
            let mut commands = self.commands();
            commands.retain(|command| command.name.to_lowercase().contains(&wanted));
            commands.sort_by_key(|command| !command.name.to_lowercase().starts_with(&wanted));
            Items::Commands(commands)
        } else {
            self.ask(
                ChatRequest::SearchChatFiles(ChatFileQuery {
                    pane: self.pane(),
                    query: query.clone(),
                }),
                cx,
            );
            let people = self.people(&query);
            // The last answer stands until the next one is here.
            let files = match self.composer_mut().completion.take() {
                Some(Completion {
                    items: Items::Named { files, .. },
                    ..
                }) => files,
                _ => Vec::new(),
            };
            Items::Named { people, files }
        };
        self.composer_mut().completion = Some(Completion {
            range,
            query,
            items,
            selected: 0,
            scroll: ScrollHandle::new(),
        });
    }

    /// The Server found `files` for `query`, if that is still what is typed.
    fn files_found(&mut self, query: &str, files: Vec<ChatFile>, cx: &mut Context<Self>) {
        if let Some(completion) = &mut self.composer_mut().completion
            && completion.query == query
            && let Items::Named {
                people,
                files: shown,
            } = &mut completion.items
        {
            *shown = files;
            if completion.selected >= people.len() {
                completion.selected = 0;
            }
            cx.notify();
        }
    }

    fn move_completion(&mut self, down: bool, cx: &mut Context<Self>) -> bool {
        let Some(completion) = &mut self.composer_mut().completion else {
            return false;
        };
        let count = completion.items.len();
        if count == 0 {
            return false;
        }
        completion.selected = if down {
            (completion.selected + 1) % count
        } else {
            (completion.selected + count - 1) % count
        };
        completion.scroll.scroll_to_item(completion.selected);
        cx.notify();
        true
    }

    /// Puts the selected one in the text; whether there was one.
    fn take_completion(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(completion) = self.composer_mut().completion.take() else {
            return false;
        };
        cx.notify();
        self.draft_changed(cx);
        let at = completion.selected;
        match &completion.items {
            Items::Commands(commands) => {
                let Some(command) = commands.get(at) else {
                    return false;
                };
                let name = format!("/{}", command.name);
                // Typed out already, Enter sends it.
                if completion.query == command.name {
                    return false;
                }
                let rest = {
                    let text = self.composer().input.read(cx).value();
                    text[completion.range.end..].trim_start().to_owned()
                };
                self.composer().input.update(cx, |input, cx| {
                    let text = format!("{name} {rest}");
                    let end = name.len() + 1;
                    input.set_value(text, window, cx);
                    input.set_selected_range(end..end, cx);
                });
                self.take_command(name, rest, window, cx);
            }
            Items::Named { people, files } => {
                let person = people.get(at).map(|person| person_token(&person.name));
                let file = at.checked_sub(people.len()).and_then(|at| files.get(at));
                let file = file.map(|file| reference_token(file.path.as_str(), file.folder));
                let Some(token) = person.or(file) else {
                    return false;
                };
                self.composer().input.update(cx, |input, cx| {
                    let text = token.text().clone();
                    if input
                        .replace_range_with_token(completion.range.clone(), token, window, cx)
                        .is_err()
                    {
                        input.set_selected_range(completion.range.clone(), cx);
                        input.replace(text, window, cx);
                    }
                    input.insert(" ", window, cx);
                });
                self.composer_mut().completion = None;
            }
        }
        true
    }

    /// The list, above the composer.
    fn render_completion(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let completion = self.composer().completion.as_ref()?;
        if completion.items.len() == 0 {
            return None;
        }
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let small = |text: String| {
            div()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(muted)
                .child(text)
        };
        let rows: Vec<Div> = match &completion.items {
            Items::Commands(commands) => commands
                .iter()
                .map(|command| {
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_none()
                                .text_size(rems(0.8125))
                                .child(format!("/{}", command.name)),
                        )
                        .children(command.hint.clone().map(|hint| small(hint).flex_none()))
                        .children(command.description.clone().map(small))
                })
                .collect(),
            Items::Named { people, files } => {
                let people = people.iter().map(|person| {
                    let mark = match person.agent {
                        Some(agent) => agent_mark(agent, muted),
                        None => Icon::new(Glyph::UserRoundGroup).text_color(muted),
                    };
                    h_flex()
                        .gap_2()
                        .child(mark.size_3p5().flex_none())
                        .child(
                            div()
                                .flex_none()
                                .text_size(rems(0.8125))
                                .child(person.name.clone()),
                        )
                        .child(small(person.says.clone()))
                });
                let files = files.iter().map(|file| {
                    let name = file.path.file_name().unwrap_or(file.path.as_str());
                    let folder = file.path.parent().map(|folder| folder.to_string());
                    h_flex()
                        .gap_2()
                        .child(
                            if file.folder {
                                Icon::new(IconName::Folder)
                            } else {
                                Icon::new(Glyph::FileText)
                            }
                            .size_3p5()
                            .flex_none()
                            .text_color(muted),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(rems(0.8125))
                                .child(name.to_owned()),
                        )
                        .children(folder.map(small))
                });
                people.chain(files).collect()
            }
        };
        let (selected, chosen) = (completion.selected, theme.list_active);
        let hover = theme.list_hover;
        let rows = rows.into_iter().enumerate().map(|(ix, row)| {
            row.id(("chat-completion", ix))
                .debug_selector(move || format!("chat-completion-{ix}"))
                .role(Role::ListBoxOption)
                .aria_selected(ix == selected)
                .w_full()
                .min_w_0()
                .px_2()
                .py_1()
                .rounded(theme.radius)
                .cursor_pointer()
                .map(|this| {
                    if ix == selected {
                        this.bg(chosen)
                    } else {
                        this.hover(move |style| style.bg(hover))
                    }
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        // The text keeps the keyboard.
                        window.prevent_default();
                        cx.stop_propagation();
                        if let Some(completion) = &mut this.composer_mut().completion {
                            completion.selected = ix;
                        }
                        this.take_completion(window, cx);
                    }),
                )
        });
        let list = v_flex()
            .id("chat-completion")
            .debug_selector(|| "chat-completion".into())
            .role(Role::ListBox)
            .occlude()
            .absolute()
            .bottom(relative(1.))
            .left_0()
            .right_0()
            .mb_1()
            .max_h(rems(MAX_HEIGHT))
            .overflow_y_scroll()
            .track_scroll(&completion.scroll)
            .p_1()
            .border_1()
            .border_color(theme.border)
            .rounded(theme.radius_lg)
            .bg(theme.popover)
            .shadow_md()
            .children(rows);
        Some(deferred(list).into_any_element())
    }
}

impl<H: Host> Completes for H {}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI's own `test` attribute would shadow the standard one.
    use super::trigger;

    #[test]
    fn a_slash_counts_only_first_and_an_at_sign_at_the_start_of_a_word() {
        let at = |text: &str| trigger(text, text.len());
        assert_eq!(at("/com"), Some(('/', 0..4)));
        assert_eq!(at("/"), Some(('/', 0..1)));
        assert_eq!(at("run /com"), None);
        assert_eq!(at("/review the"), None);
        assert_eq!(at("see @src/a"), Some(('@', 4..10)));
        assert_eq!(at("看@src"), Some(('@', 3..7)));
        assert_eq!(at("@src/a b"), None);
        assert_eq!(at("me@example"), None);
        assert_eq!(at(""), None);
        assert_eq!(trigger("see @src here", 6), Some(('@', 4..6)));
    }
}
