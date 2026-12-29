//! The Past conversations dialog (ADR 0115): what the agent CLIs have recorded, of one
//! Workspace or the whole Device, searched and read page by page by the Server, and opened
//! as a Chat or in a terminal.

use super::*;
use crate::widgets::icons::agent_mark;
use condr_core::protocol::{
    ChatOpened, ChatRequest, ConversationOpen, ConversationQuery, Conversations, Failure,
    PastConversation,
};
use gpui_kit::component::list::{List, ListDelegate, ListItem, ListState};
use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};
use rust_i18n::t;

actions!(
    past_conversations,
    [SelectPrevious, SelectNext, OpenAsChat, OpenInTerminal]
);

pub(super) const CONTEXT: &str = "PastConversations";
/// How many come at first, and how many more on scrolling.
const PAGE: u32 = 50;
/// How long typing pauses before the Server is asked.
const SEARCH_PAUSE: Duration = Duration::from_millis(150);

pub(super) fn key_bindings() -> [KeyBinding; 5] {
    // The list's own keys, while the search field has the keyboard.
    let context = Some("PastConversations > Input");
    let in_terminal = if cfg!(target_os = "macos") {
        "cmd-enter"
    } else {
        "ctrl-enter"
    };
    [
        KeyBinding::new("up", SelectPrevious, context),
        KeyBinding::new("down", SelectNext, context),
        KeyBinding::new("enter", OpenAsChat, context),
        KeyBinding::new(in_terminal, OpenInTerminal, context),
        // The button's tooltip finds it by the one element's context alone.
        KeyBinding::new(in_terminal, OpenInTerminal, Some(CONTEXT)),
    ]
}

/// The dialog open in a window, which the Server's answers are for.
pub(super) type OpenDialog = (AnyWindowHandle, WeakEntity<PastConversations>);

pub(super) struct PastConversations {
    owner: WeakEntity<Condr>,
    key: ConnectionKey,
    /// The Workspace on screen, by id, name and Root Directory.
    workspace: Option<(WorkspaceId, String, PathBuf)>,
    device: String,
    /// Lists the whole Device's rather than the Workspace's.
    of_device: bool,
    pub(super) input: Entity<InputState>,
    pub(super) list: Entity<ListState<Rows>>,
    rows: Vec<PastConversation>,
    /// Where each day's rows are, newest first.
    days: Vec<(SharedString, Range<usize>)>,
    next: Option<String>,
    /// What could not be read and why, by the Agent whose list it was or for all of them.
    failures: Vec<(Option<AgentKind>, String)>,
    /// The Call on its way: the first page while `stale`, else the next.
    call: Option<u64>,
    /// The rows are another search's or another scope's, until the first page is here.
    stale: bool,
    _search: Task<()>,
    _input_changed: Subscription,
}

impl PastConversations {
    fn new(
        owner: WeakEntity<Condr>,
        key: ConnectionKey,
        workspace: Option<(WorkspaceId, String, PathBuf)>,
        device: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("past_conversations.search")));
        let view = cx.weak_entity();
        let list = cx.new(|cx| {
            ListState::new(
                Rows {
                    view,
                    selected: None,
                },
                window,
                cx,
            )
        });
        let _input_changed = cx.subscribe(&input, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.refresh(SEARCH_PAUSE, cx);
            }
        });
        let mut this = Self {
            owner,
            key,
            of_device: workspace.is_none(),
            workspace,
            device,
            input,
            list,
            rows: Vec::new(),
            days: Vec::new(),
            next: None,
            failures: Vec::new(),
            call: None,
            stale: true,
            _search: Task::ready(()),
            _input_changed,
        };
        this.refresh(Duration::ZERO, cx);
        this
    }

    /// Asks for the first page of what the field and the scope say now, after `pause`. No
    /// answer to an older question is shown any more.
    fn refresh(&mut self, pause: Duration, cx: &mut Context<Self>) {
        self.call = None;
        self.stale = true;
        self._search = cx.spawn(async move |this, cx| {
            if !pause.is_zero() {
                cx.background_executor().timer(pause).await;
            }
            let _ = this.update(cx, |this, cx| this.ask(cx));
        });
        cx.notify();
    }

    /// Asks for the first page while `stale`, else the next one.
    fn ask(&mut self, cx: &mut Context<Self>) {
        let search = self.input.read(cx).value().trim().to_owned();
        let query = ConversationQuery {
            workspace: self
                .workspace
                .as_ref()
                .filter(|_| !self.of_device)
                .map(|(id, ..)| *id),
            agent: None,
            search: (!search.is_empty()).then_some(search),
            after: self.next.clone().filter(|_| !self.stale),
            limit: PAGE,
        };
        let key = self.key;
        self.call = self
            .owner
            .update(cx, |condr, _| {
                let outbox = &mut condr.connection_mut(key)?.outbox;
                outbox.call(ChatRequest::ListConversations(query))
            })
            .ok()
            .flatten();
    }

    /// The connection is back, and what the last one had not answered never comes.
    fn reconnected(&mut self, cx: &mut Context<Self>) {
        if self.stale || self.call.is_some() {
            self.ask(cx);
        }
    }

    fn listed(
        &mut self,
        id: u64,
        outcome: Result<Conversations, Failure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.call != Some(id) {
            return;
        }
        self.call = None;
        let first = std::mem::take(&mut self.stale);
        if first {
            self.rows.clear();
            self.failures.clear();
        }
        match outcome {
            Ok(page) => {
                for row in page.conversations {
                    // One written to since the last page comes again.
                    let same = |known: &PastConversation| {
                        (known.agent, &known.session_id) == (row.agent, &row.session_id)
                    };
                    if !self.rows.iter().any(same) {
                        self.rows.push(row);
                    }
                }
                for (agent, reason) in page.failures {
                    if !self.failures.iter().any(|(of, _)| *of == Some(agent)) {
                        self.failures.push((Some(agent), reason));
                    }
                }
                self.next = page.next;
            }
            // Retry begins again, so no more is asked for on scrolling.
            Err(failure) => {
                self.failures.push((None, failure.message));
                self.next = None;
            }
        }
        self.days = days(&self.rows, &ZonedDateTime::now());
        if first {
            let top = IndexPath::default();
            self.list.update(cx, |list, cx| {
                list.set_selected_index(Some(top), window, cx);
                list.scroll_to_item(top, ScrollStrategy::Top, window, cx);
            });
        }
        // A list nothing is in yet does not scroll.
        if self.rows.is_empty() && self.next.is_some() {
            self.ask(cx);
        }
        cx.notify();
    }

    fn row(&self, index: IndexPath) -> Option<&PastConversation> {
        let (_, rows) = self.days.get(index.section)?;
        self.rows
            .get(rows.clone())
            .and_then(|day| day.get(index.row))
    }

    fn can_open(&self, row: &PastConversation) -> bool {
        row.pane.is_some() || !row.folder_missing || self.workspace.is_some()
    }

    /// Moves the selection by a row, around both ends as Kit's own keys do.
    fn step(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self
            .days
            .iter()
            .enumerate()
            .flat_map(|(section, (_, rows))| {
                (0..rows.len()).map(move |row| IndexPath::new(row).section(section))
            })
            .collect::<Vec<_>>();
        self.list.update(cx, |list, cx| {
            let at = list
                .selected_index()
                .and_then(|selected| rows.iter().position(|row| *row == selected));
            let Some(at) = at else { return };
            let next = rows[(at as isize + step).rem_euclid(rows.len() as isize) as usize];
            list.set_selected_index(Some(next), window, cx);
            list.scroll_to_item(next, ScrollStrategy::Top, window, cx);
        });
    }

    fn open_selected(&mut self, in_terminal: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.list.read(cx).selected_index() {
            self.open(index, in_terminal, window, cx);
        }
    }

    /// Opens a row: the Pane that has it already, else a Chat or a terminal, asking first
    /// where its folder is gone.
    fn open(
        &mut self,
        index: IndexPath,
        in_terminal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self
            .row(index)
            .filter(|row| !self.stale && self.can_open(row))
        else {
            return;
        };
        let (key, owner, pane) = (self.key, self.owner.clone(), row.pane);
        let request = ConversationOpen {
            agent: row.agent,
            session_id: row.session_id.clone(),
            folder: row.folder.clone(),
            workspace: self.workspace.as_ref().map(|(id, ..)| *id),
            in_terminal,
            here: row.folder_missing,
        };
        if let (true, None, Some((_, workspace, root))) =
            (row.folder_missing, pane, &self.workspace)
        {
            let (workspace, root) = (workspace.clone(), root.display().to_string());
            let folder = row.folder.display().to_string();
            let buttons = AlertButtons {
                ok: t!("past_conversations.elsewhere.continue").into(),
                ok_variant: ButtonVariant::Primary,
                cancel: t!("dialogs.cancel").into(),
            };
            window.open_alert(cx, buttons, move |alert, _, _| {
                let (owner, request) = (owner.clone(), request.clone());
                alert
                    .title(t!(
                        "past_conversations.elsewhere.title",
                        workspace = workspace
                    ))
                    .description(t!(
                        "past_conversations.elsewhere.description",
                        folder = folder,
                        root = root
                    ))
                    .on_ok(move |_, window, cx| {
                        window.close_all_dialogs(cx);
                        let _ = owner.update(cx, |condr, _| {
                            condr.open_conversation(key, request.clone());
                        });
                        false
                    })
            });
            return;
        }
        window.close_dialog(cx);
        let _ = owner.update(cx, |condr, cx| {
            if !pane.is_some_and(|pane| condr.select_pane(key, pane, window, cx)) {
                condr.open_conversation(key, request);
            }
        });
    }

    /// Lists the whole Device's or the Workspace's, for the words in the field.
    pub(super) fn list_device(&mut self, of_device: bool, cx: &mut Context<Self>) {
        if self.of_device != of_device {
            self.of_device = of_device;
            self.refresh(Duration::ZERO, cx);
        }
    }

    fn render_scope(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (_, workspace, _) = self.workspace.clone()?;
        let device = t!("past_conversations.of_device", device = self.device).into_owned();
        let (this, of_device) = (cx.weak_entity(), self.of_device);
        Some(
            Button::new("past-conversations-scope")
                .debug_selector(|| "past-conversations-scope".into())
                .outline()
                .label(if of_device {
                    device.clone()
                } else {
                    workspace.clone()
                })
                .dropdown_caret(true)
                .dropdown_menu(move |menu, _, _| {
                    [(false, workspace.clone()), (true, device.clone())]
                        .into_iter()
                        .fold(menu, |menu, (choice, label)| {
                            let this = this.clone();
                            menu.item(
                                PopupMenuItem::new(label)
                                    .checked(choice == of_device)
                                    .on_click(move |_, _, cx| {
                                        let _ = this
                                            .update(cx, |this, cx| this.list_device(choice, cx));
                                    }),
                            )
                        })
                }),
        )
    }

    fn render_failures(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.failures.is_empty() || self.stale {
            return None;
        }
        let lines = self.failures.iter().map(|(agent, reason)| {
            let line = match agent {
                Some(agent) => t!(
                    "past_conversations.failed",
                    agent = agent.label(),
                    reason = reason
                )
                .into_owned(),
                None => reason.clone(),
            };
            div()
                .debug_selector(|| "past-conversations-failure".into())
                .child(line)
        });
        Some(
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .children(lines),
                )
                .child(
                    Button::new("past-conversations-retry")
                        .debug_selector(|| "past-conversations-retry".into())
                        .outline()
                        .label(t!("past_conversations.retry"))
                        .on_click(cx.listener(|this, _, _, cx| this.refresh(Duration::ZERO, cx))),
                ),
        )
    }
}

/// The rows of each day under its name, as of `now`.
fn days(rows: &[PastConversation], now: &ZonedDateTime) -> Vec<(SharedString, Range<usize>)> {
    let mut days: Vec<(jiff::civil::Date, Range<usize>)> = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let day = local_time(row.updated_at, now.time_zone().clone()).date();
        match days.last_mut() {
            Some((last, rows)) if *last == day => rows.end = index + 1,
            _ => days.push((day, index..index + 1)),
        }
    }
    let (today, yesterday) = (now.date(), now.date().yesterday().ok());
    days.into_iter()
        .map(|(day, rows)| {
            let name = if day == today {
                t!("past_conversations.today")
            } else if Some(day) == yesterday {
                t!("past_conversations.yesterday")
            } else {
                day.strftime("%Y/%m/%d").to_string().into()
            };
            (name.into(), rows)
        })
        .collect()
}

/// The time `milliseconds` since the Unix epoch, as `zone` has it.
fn local_time(milliseconds: u64, zone: TimeZone) -> ZonedDateTime {
    i64::try_from(milliseconds)
        .ok()
        .and_then(|at| Timestamp::from_millisecond(at).ok())
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned_datetime(zone)
}

/// Kit's List over the view's rows, by day.
pub(super) struct Rows {
    view: WeakEntity<PastConversations>,
    selected: Option<IndexPath>,
}

impl Rows {
    fn read<T>(&self, cx: &App, read: impl FnOnce(&PastConversations) -> T) -> Option<T> {
        self.view.upgrade().map(|view| read(view.read(cx)))
    }
}

impl ListDelegate for Rows {
    type Item = ListItem;

    fn sections_count(&self, cx: &App) -> usize {
        self.read(cx, |view| view.days.len()).unwrap_or_default()
    }

    fn items_count(&self, section: usize, cx: &App) -> usize {
        self.read(cx, |view| {
            view.days.get(section).map(|(_, rows)| rows.len())
        })
        .flatten()
        .unwrap_or_default()
    }

    fn render_section_header(
        &mut self,
        section: usize,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<impl IntoElement> {
        let name = self.read(cx, |view| {
            view.days.get(section).map(|(name, _)| name.clone())
        })??;
        Some(
            div()
                .px_2()
                .pt_2()
                .pb_1()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(name),
        )
    }

    fn item_accessibility_label(&self, index: IndexPath, cx: &App) -> Option<SharedString> {
        self.read(cx, |view| {
            let row = view.row(index)?;
            Some(format!("{}: {}", row.agent.label(), row.title).into())
        })?
    }

    fn render_item(
        &mut self,
        index: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let (row, can_open, of_device) = self.read(cx, |view| {
            let row = view.row(index)?;
            Some((row.clone(), view.can_open(row), view.of_device))
        })??;
        let theme = cx.theme();
        let muted = |text: SharedString| {
            div()
                .flex_none()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };
        let folder = if row.folder_missing {
            Some(muted(t!("past_conversations.folder_gone").into()))
        } else if of_device {
            let folder: SharedString = row.folder.display().to_string().into();
            // The end of a path tells more than its start.
            Some(
                muted(folder)
                    .max_w(rems(10.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis_start(),
            )
        } else {
            None
        };
        let selected = self.selected == Some(index);
        let view = self.view.clone();
        let terminal = div()
            .flex_none()
            .size_5()
            .when(can_open && row.pane.is_none(), |this| {
                this.when(!selected, |this| {
                    this.opacity(0.)
                        .group_hover("past-conversation", |style| style.opacity(1.))
                })
                .child(
                    Button::new((
                        "past-conversation-terminal",
                        index.section * 10_000 + index.row,
                    ))
                    .debug_selector(move || {
                        format!("past-conversation-terminal-{}-{}", index.section, index.row)
                    })
                    .xsmall()
                    .ghost()
                    .tab_stop(false)
                    .icon(Icon::new(Glyph::SquareTerminal))
                    .tooltip_with_action(
                        t!("past_conversations.in_terminal"),
                        &OpenInTerminal,
                        // Never a binding's predicate: GPUI's parser of contexts recurses for
                        // ever at a `>`.
                        Some(CONTEXT),
                    )
                    .accessibility_label(t!("past_conversations.in_terminal"))
                    .on_click(move |_, window, cx| {
                        // Not the row's own click, which opens a Chat.
                        cx.stop_propagation();
                        let _ = view.update(cx, |view, cx| view.open(index, true, window, cx));
                    }),
                )
            });
        Some(
            ListItem::new(index)
                .debug_selector(move || {
                    format!("past-conversation-{}-{}", index.section, index.row)
                })
                .group("past-conversation")
                .disabled(!can_open)
                .px_2()
                .text_sm()
                .rounded(theme.radius)
                .child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_2()
                                .items_center()
                                .child(agent_mark(row.agent, theme.foreground).size_4())
                                .child(div().min_w_0().truncate().child(row.title.clone())),
                        )
                        .children(folder)
                        .children(
                            row.branch
                                .map(|branch| muted(branch.into()).max_w(rems(9.)).truncate()),
                        )
                        .when(row.pane.is_some(), |this| {
                            this.child(
                                muted(t!("past_conversations.open").into())
                                    .debug_selector(|| "past-conversation-open".into()),
                            )
                        })
                        .child(muted(
                            local_time(row.updated_at, TimeZone::system())
                                .strftime("%H:%M")
                                .to_string()
                                .into(),
                        ))
                        .child(terminal),
                ),
        )
    }

    fn loading(&self, cx: &App) -> bool {
        self.read(cx, |view| {
            view.rows.is_empty() && (view.stale || view.call.is_some())
        })
        .unwrap_or_default()
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        let text = self
            .read(cx, |view| {
                let query = view.input.read(cx).value();
                match query.trim() {
                    // The line at the bottom says why nothing is here.
                    _ if !view.failures.is_empty() => None,
                    "" => Some(t!("past_conversations.none")),
                    query => Some(t!("search.empty.no_match", query = query)),
                }
            })
            .flatten();
        div()
            .debug_selector(|| "past-conversations-empty".into())
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .children(text)
    }

    fn has_more(&self, cx: &App) -> bool {
        self.read(cx, |view| {
            view.next.is_some() && !view.stale && view.call.is_none()
        })
        .unwrap_or_default()
    }

    fn load_more(&mut self, _: &mut Window, cx: &mut Context<ListState<Self>>) {
        if self.has_more(cx) {
            let _ = self.view.update(cx, |view, cx| view.ask(cx));
        }
    }

    fn set_selected_index(
        &mut self,
        index: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        self.selected = index;
    }

    fn confirm(&mut self, secondary: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        if let Some(index) = self.selected {
            let _ = self
                .view
                .update(cx, |view, cx| view.open(index, secondary, window, cx));
        }
    }
}

impl Render for PastConversations {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .debug_selector(|| "past-conversations".into())
            .key_context(CONTEXT)
            .on_action(
                cx.listener(|this, _: &SelectPrevious, window, cx| this.step(-1, window, cx)),
            )
            .on_action(cx.listener(|this, _: &SelectNext, window, cx| this.step(1, window, cx)))
            .on_action(
                cx.listener(|this, _: &OpenAsChat, window, cx| {
                    this.open_selected(false, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &OpenInTerminal, window, cx| {
                this.open_selected(true, window, cx)
            }))
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.input)
                                .prefix(
                                    Icon::new(IconName::Search)
                                        .text_color(cx.theme().muted_foreground),
                                )
                                .cleanable(true),
                        ),
                    )
                    .children(self.render_scope(cx)),
            )
            .child(List::new(&self.list).h(rems(24.)))
            .children(self.render_failures(cx))
    }
}

impl Condr {
    /// Opens the dialog on `key`'s Device, on `workspace`'s conversations when it has one.
    pub(super) fn open_past_conversations(
        &mut self,
        key: ConnectionKey,
        workspace: Option<WorkspaceId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.new_chat_agent(key).is_err() {
            return;
        }
        let Some(connection) = self.connection(key) else {
            return;
        };
        let workspace = workspace.and_then(|id| {
            let workspace = connection.session()?.workspace(id)?;
            let root = workspace.root_directory().to_path_buf();
            Some((id, workspace.name().to_owned(), root))
        });
        let (owner, device) = (cx.weak_entity(), connection.label.clone());
        let view = cx.new(|cx| PastConversations::new(owner, key, workspace, device, window, cx));
        self.past_conversations = Some((window.window_handle(), view.downgrade()));
        // After the menu it came from has closed, and given the keyboard back.
        window.defer(cx, move |window, cx| {
            let input = view.read(cx).input.clone();
            window.open_modal(cx, move |dialog, window, _| {
                let view = view.clone();
                dialog
                    .title(t!("past_conversations.title"))
                    .w(rems(44.).to_pixels(window.rem_size()))
                    // Enter opens the row chosen, and nothing is there to confirm.
                    .on_ok(|_, _, _| false)
                    .content(move |body, _, _| body.child(view.clone()))
            });
            input.update(cx, |input, cx| input.focus(window, cx));
        });
    }

    /// Runs `update` on the open dialog once Condr's own update is done, so it can ask
    /// Condr for more.
    pub(super) fn in_past_conversations(
        &self,
        cx: &mut Context<Self>,
        update: impl FnOnce(&mut PastConversations, &mut Window, &mut Context<PastConversations>)
        + 'static,
    ) {
        let Some((window, view)) = self.past_conversations.clone() else {
            return;
        };
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                let _ = view.update(cx, |view, cx| update(view, window, cx));
            });
        });
    }

    pub(super) fn conversations_listed(
        &mut self,
        key: ConnectionKey,
        id: u64,
        outcome: Result<Conversations, Failure>,
        cx: &mut Context<Self>,
    ) {
        self.in_past_conversations(cx, move |view, window, cx| {
            if view.key == key {
                view.listed(id, outcome, window, cx);
            }
        });
    }

    /// `key` has bootstrapped: a dialog that waited on it asks again.
    pub(super) fn conversations_reconnected(&mut self, key: ConnectionKey, cx: &mut Context<Self>) {
        self.in_past_conversations(cx, move |view, _, cx| {
            if view.key == key {
                view.reconnected(cx);
            }
        });
    }

    fn open_conversation(&mut self, key: ConnectionKey, request: ConversationOpen) {
        if let Some(connection) = self.connection_mut(key) {
            connection
                .outbox
                .call(ChatRequest::OpenConversation(request));
        }
    }

    pub(super) fn conversation_opened(
        &mut self,
        key: ConnectionKey,
        outcome: Result<ChatOpened, Failure>,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            Ok(opened) => self.show_opened(key, opened, cx),
            Err(failure) => self.report_error(failure.message, cx),
        }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the app module's glob brings in GPUI's `#[test]` macro.
    use super::days;
    use condr_core::AgentKind;
    use condr_core::protocol::PastConversation;
    use jiff::civil::date;
    use jiff::tz::TimeZone;

    #[test]
    fn rows_are_named_by_their_local_day() {
        let now = date(2026, 12, 26)
            .at(9, 0, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .unwrap();
        let ago = |hours: i64| PastConversation {
            agent: AgentKind::Claude,
            session_id: hours.to_string(),
            title: String::new(),
            folder: "/src".into(),
            folder_missing: false,
            branch: None,
            updated_at: (now.timestamp().as_millisecond() - hours * 3_600_000) as u64,
            pane: None,
        };
        let days = days(&[ago(0), ago(8), ago(10), ago(80)], &now);
        let days = days
            .iter()
            .map(|(name, rows)| (name.as_ref(), rows.clone()))
            .collect::<Vec<_>>();
        assert_eq!(
            days,
            [("Today", 0..2), ("Yesterday", 2..3), ("2026/12/23", 3..4)]
        );
    }
}
