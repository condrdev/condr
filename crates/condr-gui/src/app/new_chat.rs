//! How a Chat is started (ADR 0115): what a new Tab opens as, whether a Device can have a
//! Chat and which Agent a new one gets, and the Calls that open one. The Chat itself is
//! `chat`'s, and one that goes on with a past conversation `past_conversations`'.

use super::*;
use condr_core::chat::Origin;
use condr_core::protocol::{
    Caller, ChatOpen, ChatOpened, ChatPlace, ChatRequest, Failure, LayoutApplied,
};
use gpui_kit::component::radio::Radio;
use rust_i18n::t;
use std::borrow::Cow;

/// The user, in the desktop app, whom the Server records as the sender.
pub(in crate::app) const BY: Caller = Caller::app(Origin::Desktop);

/// The method a Server names in its `Welcome` when it has Chats.
pub(in crate::app) const OPEN_CHAT: &str = "/condr.v1.ChatService/OpenChat";

/// What a new Tab, a new worktree or a Task's Start opens as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::app) enum OpensAs {
    #[default]
    Terminal,
    Chat,
}

impl OpensAs {
    pub(in crate::app) const ALL: [Self; 2] = [Self::Terminal, Self::Chat];

    /// As `[client] new_tab_opens` writes it.
    pub(in crate::app) fn as_str(self) -> &'static str {
        match self {
            Self::Terminal => "terminal",
            Self::Chat => "chat",
        }
    }

    pub(in crate::app) fn from_str(value: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|opens| opens.as_str() == value)
            .unwrap_or_default()
    }

    pub(in crate::app) fn label(self) -> Cow<'static, str> {
        match self {
            Self::Terminal => t!("new_chat.terminal"),
            Self::Chat => t!("new_chat.chat"),
        }
    }

    fn icon(self) -> Glyph {
        match self {
            Self::Terminal => Glyph::SquareTerminal,
            Self::Chat => Glyph::MessageSquare,
        }
    }
}

/// Why a Device can have no Chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum NoChat {
    /// Its Server predates Chats.
    OldServer,
    /// None of the Agents that can have one is installed there.
    NoAgent,
}

#[derive(Default)]
pub(in crate::app) struct DeviceNewChats {
    /// The Server's `Welcome` named `ChatService`'s methods.
    pub(in crate::app) supported: bool,
    /// The new Workspaces on their way whose first Pane is to be a Chat, by request, with
    /// the ones open then: a worktree that is one of them is only shown.
    workspaces: HashMap<u64, Vec<WorkspaceId>>,
}

impl DeviceNewChats {
    pub(in crate::app) fn connection_closed(&mut self) {
        *self = Self::default();
    }

    /// The Agent a new Chat gets, the one `last` used or else the first installed. One
    /// is taken for installed until the Device has said which are.
    fn agent(
        &self,
        on_path: Option<&[AgentKind]>,
        last: Option<AgentKind>,
    ) -> Result<AgentKind, NoChat> {
        if !self.supported {
            return Err(NoChat::OldServer);
        }
        let has = |agent: &AgentKind| {
            agent.chat().is_some() && on_path.is_none_or(|known| known.contains(agent))
        };
        last.filter(has)
            .or_else(|| AgentKind::ALL.into_iter().find(has))
            .ok_or(NoChat::NoAgent)
    }
}

impl Condr {
    /// The Agent a new Chat on `key` gets, or why it can have none. A Chat whose Agent is
    /// picked remembers it as `GuiState::chat_agent`.
    pub(in crate::app) fn new_chat_agent(&self, key: ConnectionKey) -> Result<AgentKind, NoChat> {
        let connection = self.connection(key).ok_or(NoChat::OldServer)?;
        connection.new_chats.agent(
            connection.agents.on_path.as_deref(),
            self.remembered.chat_agent,
        )
    }

    /// Why `key`'s Device can have no Chat, as a greyed item says it.
    pub(in crate::app) fn no_chat_reason(&self, key: ConnectionKey) -> Option<SharedString> {
        let reason = match self.new_chat_agent(key).err()? {
            NoChat::OldServer => t!(
                "new_chat.old_server",
                device = self
                    .connection(key)
                    .map_or("", |connection| &connection.label)
            ),
            NoChat::NoAgent => t!("new_chat.no_agent"),
        };
        Some(reason.into())
    }

    /// Whether what follows "New tab opens" opens as a Chat on `key`: a terminal where the
    /// Device can have none.
    pub(in crate::app) fn opens_chat(&self, key: ConnectionKey) -> bool {
        self.new_tab_opens == OpensAs::Chat && self.new_chat_agent(key).is_ok()
    }

    pub(in crate::app) fn set_new_tab_opens(&mut self, opens: OpensAs, cx: &mut Context<Self>) {
        self.new_tab_opens = opens;
        self.save_new_tab_opens(cx);
        cx.notify();
    }

    /// `+` and its shortcut: a Tab of `workspace_id`, a terminal or a Chat as the setting
    /// says.
    pub(in crate::app) fn new_tab_on(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.opens_chat(key) {
            self.open_chat(key, ChatPlace::NewTab(workspace_id));
        } else {
            self.new_terminal_tab(key, workspace_id, window, cx);
        }
    }

    /// The New Chat action.
    pub(in crate::app) fn new_chat(&mut self) {
        if let Some((key, _, workspace_id, _)) = self.presented() {
            self.open_chat(key, ChatPlace::NewTab(workspace_id));
        }
    }

    /// Opens a Chat at `place`, which starts in the directory the Server finds there.
    fn open_chat(&mut self, key: ConnectionKey, place: ChatPlace) {
        let Ok(agent) = self.new_chat_agent(key) else {
            return;
        };
        if let Some(connection) = self.connection_mut(key)
            && connection.can_mutate()
        {
            connection.outbox.call(ChatRequest::OpenChat(ChatOpen {
                place,
                agent,
                directory: None,
                conversation: None,
                here: false,
                trust_folder: false,
                name: None,
                by: BY,
            }));
        }
    }

    pub(in crate::app) fn chat_opened(
        &mut self,
        key: ConnectionKey,
        place: ChatPlace,
        outcome: Result<ChatOpened, Failure>,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            // A new Workspace was shown when it was made, and the user may be elsewhere.
            Ok(_) if matches!(place, ChatPlace::InsteadOf(_)) => {}
            Ok(opened) => self.show_opened(key, opened, cx),
            Err(failure) => self.report_error(failure.message, cx),
        }
    }

    /// Shows the Pane a Chat or a past conversation has opened in, or was open in already.
    pub(in crate::app) fn show_opened(
        &mut self,
        key: ConnectionKey,
        opened: ChatOpened,
        cx: &mut Context<Self>,
    ) {
        self.in_window(self.main_window(), cx, move |this, window, cx| {
            this.select_pane(key, opened.pane, window, cx);
        });
    }

    /// The new Workspace `request` asked `key` for gets a Chat for its first Pane when that
    /// is what a new Tab opens as; the command has no field for it.
    pub(in crate::app) fn new_workspace_asked(&mut self, key: ConnectionKey, request: u64) {
        if self.opens_chat(key)
            && let Some(connection) = self.connection_mut(key)
        {
            let open = connection.session().map_or_else(Vec::new, |session| {
                session.workspaces().iter().map(Workspace::id).collect()
            });
            connection.new_chats.workspaces.insert(request, open);
        }
    }

    pub(in crate::app) fn new_workspace_answered(
        &mut self,
        key: ConnectionKey,
        request: u64,
        outcome: &Result<LayoutApplied, Failure>,
    ) {
        let open = self
            .connection_mut(key)
            .and_then(|connection| connection.new_chats.workspaces.remove(&request));
        if let Some(open) = open
            && let Ok(LayoutApplied {
                result:
                    LayoutResult::WorkspaceCreated {
                        workspace_id,
                        pane_id,
                        ..
                    },
                ..
            }) = outcome
            && !open.contains(workspace_id)
        {
            self.open_chat(key, ChatPlace::InsteadOf(*pane_id));
        }
    }
}

/// The `⌄` beside `+`: a terminal or a Chat whatever the setting says, and the past
/// conversations.
pub(in crate::app) fn new_tab_menu(
    owner: &WeakEntity<Condr>,
    key: ConnectionKey,
    workspace_id: WorkspaceId,
    can_mutate: bool,
) -> impl IntoElement + use<> {
    let owner = owner.clone();
    Button::new("new-tab-menu")
        .debug_selector(|| "new-tab-menu".into())
        .ghost()
        .small()
        .icon(IconName::ChevronDown)
        .tooltip(t!("new_chat.menu"))
        .accessibility_label(t!("new_chat.menu"))
        .disabled(!can_mutate)
        .dropdown_menu(move |menu, _, cx| {
            let (reason, plus_opens_chat) = owner
                .update(cx, |this, _| {
                    // The next time it opens it knows what was installed since.
                    this.ask_chat_agents(key);
                    (this.no_chat_reason(key), this.opens_chat(key))
                })
                .unwrap_or_default();
            let (terminal_owner, chat_owner, past_owner) =
                (owner.clone(), owner.clone(), owner.clone());
            menu.item(
                PopupMenuItem::new(OpensAs::Terminal.label())
                    .icon(menu_icon(OpensAs::Terminal.icon()))
                    .when(!plus_opens_chat, |item| item.action(Box::new(NewTab)))
                    .on_click(move |_, window, cx| {
                        let _ = terminal_owner.update(cx, |this, cx| {
                            this.new_terminal_tab(key, workspace_id, window, cx)
                        });
                    }),
            )
            .item(
                chat_menu_item(OpensAs::Chat.label(), reason.clone())
                    .icon(menu_icon(OpensAs::Chat.icon()))
                    .when(reason.is_none(), |item| item.action(Box::new(NewChat)))
                    .on_click(move |_, _, cx| {
                        let _ = chat_owner.update(cx, |this, _| {
                            this.open_chat(key, ChatPlace::NewTab(workspace_id))
                        });
                    }),
            )
            .separator()
            .item(
                chat_menu_item(t!("past_conversations.title"), reason)
                    .icon(menu_icon(Glyph::Clock))
                    .on_click(move |_, window, cx| {
                        let _ = past_owner.update(cx, |this, cx| {
                            this.open_past_conversations(key, Some(workspace_id), window, cx)
                        });
                    }),
            )
        })
}

/// A Pane menu's Open Chat to the Right, in that Pane's directory.
pub(in crate::app) fn open_beside_item(
    owner: &WeakEntity<Condr>,
    key: ConnectionKey,
    pane_id: PaneId,
    reason: Option<SharedString>,
    can_mutate: bool,
) -> PopupMenuItem {
    let owner = owner.clone();
    chat_menu_item(t!("new_chat.beside"), reason)
        .map(|item| {
            if can_mutate {
                item
            } else {
                item.disabled(true)
            }
        })
        .on_click(move |_, _, cx| {
            let _ = owner.update(cx, |this, _| {
                this.open_chat(
                    key,
                    ChatPlace::Beside {
                        pane: pane_id,
                        direction: SplitDirection::Horizontal,
                    },
                )
            });
        })
}

/// Terminal or Chat, for a Start and a new worktree: Chat greyed with `reason` where none
/// can be had.
pub(in crate::app) fn opens_as_choice(
    id: &'static str,
    chosen: OpensAs,
    reason: Option<SharedString>,
    choose: impl Fn(OpensAs, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let (choose, greyed) = (Rc::new(choose), reason.is_some());
    h_flex()
        .flex_wrap()
        .gap_x_4()
        .gap_y_1()
        .children(OpensAs::ALL.map(|opens| {
            let choose = choose.clone();
            let id = format!("{id}-{}", opens.as_str());
            let selector = id.clone();
            div().debug_selector(move || selector.clone()).child(
                Radio::new(SharedString::from(id))
                    .small()
                    .label(SharedString::from(opens.label()))
                    .checked(opens == chosen)
                    .disabled(opens == OpensAs::Chat && greyed)
                    .on_click(move |_, window, cx| choose(opens, window, cx)),
            )
        }))
        .children(reason.map(|reason| {
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(reason)
        }))
        .into_any_element()
}

/// A menu item that opens a Chat, greyed with `reason` at its end where none can be had.
fn chat_menu_item(label: impl Into<SharedString>, reason: Option<SharedString>) -> PopupMenuItem {
    let label = label.into();
    let Some(reason) = reason else {
        return PopupMenuItem::new(label);
    };
    let name = format!("{label}: {reason}");
    PopupMenuItem::element(move |_, cx| {
        h_flex()
            .flex_1()
            .gap_4()
            .justify_between()
            .child(label.clone())
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(reason.clone()),
            )
    })
    .accessibility_label(name)
    .disabled(true)
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the app module's glob brings in GPUI's `#[test]` macro.
    use super::{DeviceNewChats, NoChat};
    use condr_core::AgentKind::{Claude, Codex, OpenCode};

    #[test]
    fn a_new_chat_gets_the_agent_used_last_else_the_first_installed_that_can_have_one() {
        let mut chats = DeviceNewChats::default();
        assert_eq!(chats.agent(None, None), Err(NoChat::OldServer));

        chats.supported = true;
        assert_eq!(chats.agent(None, Some(Codex)), Ok(Codex), "not known yet");
        assert_eq!(chats.agent(Some(&[Claude, Codex]), Some(Codex)), Ok(Codex));
        assert_eq!(chats.agent(Some(&[Codex]), Some(Claude)), Ok(Codex));
        assert_eq!(
            chats.agent(Some(&[OpenCode]), Some(OpenCode)),
            Err(NoChat::NoAgent)
        );
    }
}
