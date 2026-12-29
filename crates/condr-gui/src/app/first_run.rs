//! First-run setup (ADR 0105): five steps in a dialog over the main window, opened once on
//! a computer the first time its GUI finds the local Device with no Workspace, and again
//! from the Start Page, Search or the macOS app menu. Every step acts on the local Device;
//! closing it starts nothing. Each step draws what Settings or New Workspace already has,
//! without the sentences that explain it.

mod agents;
mod appearance;
mod phone;
mod skill;
mod workspaces;

pub(super) use agents::external_link;
pub(super) use skill::state_word as skill_state_word;

use super::settings::SettingsView;
use super::*;
use crate::widgets::dialogs::ModalDialogs as _;
use condr_core::agent_skill::SkillAction;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::stepper::{Stepper, StepperItem};
use rust_i18n::t;
use std::borrow::Cow;

/// The dialog's size; a smaller window shrinks it, and the step scrolls.
const FIRST_RUN_WIDTH: Rems = rems(55.);
const FIRST_RUN_HEIGHT: Rems = rems(40.);
/// The rail of steps on the dialog's left.
const FIRST_RUN_RAIL_WIDTH: Rems = rems(11.);
/// One step on the rail: Kit's vertical Stepper spaces its steps, and draws the line
/// between them, only in the height each one is given.
const FIRST_RUN_STEP_HEIGHT: Rems = rems(3.5);

/// Where the person's Agents are listed, for the ones First-run setup did not find.
const AGENTS_DOCS_URL: &str = "https://condr.dev/docs/using/agents";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Step {
    Appearance,
    Agents,
    Workspaces,
    Orchestration,
    Phone,
}

impl Step {
    pub(super) const ALL: [Self; 5] = [
        Self::Appearance,
        Self::Agents,
        Self::Workspaces,
        Self::Orchestration,
        Self::Phone,
    ];

    fn index(self) -> usize {
        Self::ALL.iter().position(|step| *step == self).unwrap_or(0)
    }

    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Appearance => "appearance",
            Self::Agents => "agents",
            Self::Workspaces => "workspaces",
            Self::Orchestration => "orchestration",
            Self::Phone => "phone",
        }
    }

    fn title(self) -> Cow<'static, str> {
        match self {
            Self::Appearance => t!("first_run.step.appearance"),
            Self::Agents => t!("first_run.step.agents"),
            Self::Workspaces => t!("first_run.step.workspaces"),
            Self::Orchestration => t!("first_run.step.orchestration"),
            Self::Phone => t!("first_run.step.phone"),
        }
    }

    /// The line under the title of a step whose installs would otherwise puzzle: what
    /// they give, as a noun phrase.
    fn summary(self) -> Option<Cow<'static, str>> {
        match self {
            Self::Agents => Some(t!("first_run.summary.agents")),
            Self::Orchestration => Some(t!("first_run.summary.orchestration")),
            Self::Appearance | Self::Workspaces | Self::Phone => None,
        }
    }
}

/// First-run setup while it is open.
pub(super) struct FirstRun {
    /// The local Device every step acts on.
    pub(super) key: ConnectionKey,
    pub(super) step: Step,
    /// Appearance's selects and Pair device's drafts, kept as Settings keeps them, on the
    /// local Device.
    pub(super) settings: Entity<SettingsView>,
    /// The Layout requests Workspaces sent, until the Workspace each made is listed.
    pub(super) creating: Vec<(ConnectionKey, u64)>,
    /// The Workspaces this opening added, in order; the last shows once it closes.
    pub(super) added: Vec<WorkspaceId>,
    /// Where focus waits in the dialog, so Enter reaches Continue rather than the first
    /// step, which Kit would otherwise focus.
    focus: FocusHandle,
}

impl FirstRun {
    /// Takes the answer to a Layout request Workspaces sent; says whether it was one, so the
    /// Workspace stays behind the dialog.
    pub(super) fn workspace_added(
        &mut self,
        key: ConnectionKey,
        request_id: u64,
        result: &LayoutResult,
    ) -> bool {
        let Some(position) = self
            .creating
            .iter()
            .position(|creating| *creating == (key, request_id))
        else {
            return false;
        };
        self.creating.remove(position);
        let (LayoutResult::WorkspaceCreated { workspace_id, .. }
        | LayoutResult::WorkspaceOpened { workspace_id }) = result
        else {
            return false;
        };
        self.added.retain(|added| added != workspace_id);
        self.added.push(*workspace_id);
        true
    }
}

/// Tests and the screenshots start past First-run setup; one that sets this sees it as a
/// person would.
#[cfg(feature = "test-support")]
pub(crate) struct FirstRunInTests;

#[cfg(feature = "test-support")]
impl Global for FirstRunInTests {}

impl Condr {
    /// This machine's Device while it is connected: the one First-run setup acts on.
    pub(super) fn local_device(&self) -> Option<ConnectionKey> {
        self.connections
            .iter()
            .find(|connection| {
                matches!(connection.endpoint, Endpoint::Local(_))
                    && connection.status == ConnectionStatus::Connected
            })
            .map(|connection| connection.key)
    }

    /// After the local Device's first Bootstrap of the run: opens First-run setup if this
    /// computer never showed it and the Session has no Workspace, and otherwise marks it
    /// shown when the Session has one, so a person upgrading never meets it.
    pub(super) fn decide_first_run(&mut self, key: ConnectionKey, cx: &mut Context<Self>) {
        if self.first_run_decided || self.local_device() != Some(key) {
            return;
        }
        self.first_run_decided = true;
        #[cfg(feature = "test-support")]
        if !cx.has_global::<FirstRunInTests>() {
            return;
        }
        if self.remembered.first_run_shown {
            return;
        }
        let empty = self
            .connection(key)
            .and_then(ServerConnection::session)
            .is_some_and(|session| session.workspaces().is_empty());
        if empty {
            self.open_first_run_on(key, cx);
        } else {
            self.remember(cx, |state| state.first_run_shown = true);
        }
    }

    /// The Start Page's link, the Search action and the app menu's item.
    pub(super) fn open_first_run(&mut self, cx: &mut Context<Self>) {
        if let Some(key) = self.local_device() {
            self.open_first_run_on(key, cx);
        }
    }

    /// Opens it on `key` over the main window, which comes forward, at the first step, and
    /// marks it shown however it is later closed.
    pub(super) fn open_first_run_on(&mut self, key: ConnectionKey, cx: &mut Context<Self>) {
        if self.first_run.is_some() {
            return;
        }
        self.remember(cx, |state| state.first_run_shown = true);
        // The Settings view reads `Condr` as it is made, so it is made with neither on the
        // stack, as Settings makes its own.
        let handle = self.main_window();
        let owner = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let settings = cx.new(|cx| SettingsView::new(owner.clone(), window, cx));
                let opened = owner
                    .update(cx, |this, cx| this.begin_first_run(key, settings, cx))
                    .unwrap_or(false);
                if opened {
                    window.activate_window();
                    open_first_run_dialog(owner.clone(), window, cx);
                    if let Some(focus) = owner
                        .upgrade()
                        .and_then(|this| this.read(cx).first_run.as_ref().map(|f| f.focus.clone()))
                    {
                        focus.focus(window, cx);
                    }
                }
            });
        });
    }

    fn begin_first_run(
        &mut self,
        key: ConnectionKey,
        settings: Entity<SettingsView>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.first_run.is_some() {
            return false;
        }
        self.first_run = Some(FirstRun {
            key,
            step: Step::Appearance,
            settings,
            creating: Vec::new(),
            added: Vec::new(),
            focus: cx.focus_handle(),
        });
        // Steps 2 to 5 open without waiting on the Server.
        if let Some(connection) = self.connection_mut(key) {
            connection.agents.ask_on_path(&mut connection.outbox);
            connection
                .agents
                .send_skill(&mut connection.outbox, SkillAction::Status);
        }
        cx.notify();
        true
    }

    pub(super) fn first_run_go(&mut self, step: Step, cx: &mut Context<Self>) {
        let Some(first_run) = self.first_run.as_mut() else {
            return;
        };
        if first_run.step == step {
            return;
        }
        first_run.step = step;
        let key = first_run.key;
        // A form left half filled goes with its step.
        self.new_workspace = None;
        // Agents and Orchestration ask again whenever they show, so a CLI installed
        // meanwhile appears.
        match step {
            Step::Agents => {
                self.request_agents_on_path(key);
                self.request_agent_hooks(key);
            }
            Step::Orchestration => self.request_agent_skill(key, SkillAction::Status),
            _ => {}
        }
        cx.notify();
    }

    /// Enter: an open form submits, anything else goes on, and Done closes. Says whether
    /// the dialog closes.
    fn confirm_first_run(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.new_workspace.is_some() {
            self.confirm_new_workspace(window, cx);
            return false;
        }
        let Some(step) = self.first_run.as_ref().map(|first_run| first_run.step) else {
            return true;
        };
        match Step::ALL.get(step.index() + 1) {
            Some(&next) => {
                self.first_run_go(next, cx);
                false
            }
            None => true,
        }
    }

    /// However it closes: the last Workspace it added shows, Settings giving way to it;
    /// without one the window stays as it was.
    fn first_run_closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(first_run) = self.first_run.take() else {
            return;
        };
        self.new_workspace = None;
        let key = first_run.key;
        let shown = first_run.added.iter().rev().copied().find(|workspace_id| {
            self.connection(key)
                .and_then(ServerConnection::session)
                .is_some_and(|session| session.workspace(*workspace_id).is_some())
        });
        if let Some(workspace_id) = shown {
            self.select_workspace(key, workspace_id, window, cx);
        }
        cx.notify();
    }
}

fn open_first_run_dialog(owner: WeakEntity<Condr>, window: &mut Window, cx: &mut App) {
    window.open_modal(cx, move |dialog, window, cx| {
        let Some(condr) = owner.upgrade() else {
            return dialog;
        };
        let Some((step, settings, focus)) = condr.read(cx).first_run.as_ref().map(|first_run| {
            (
                first_run.step,
                first_run.settings.clone(),
                first_run.focus.clone(),
            )
        }) else {
            return dialog;
        };
        // Keeps the local Device's hooks and listener asked for, as Settings does.
        settings.update(cx, |view, cx| view.follow_device_values(cx));
        let body = render_step(&owner, &condr, &settings, step, window, cx);
        let actions = step_actions(&owner, &condr, step, cx);
        let (ok, close) = (owner.clone(), owner.clone());
        dialog
            .title(t!("workspace.welcome.title", app = condr_core::APP_NAME).to_string())
            .w(FIRST_RUN_WIDTH.to_pixels(window.rem_size()))
            .h(FIRST_RUN_HEIGHT)
            .overlay_closable(false)
            .child(
                h_flex()
                    .debug_selector(|| "first-run".into())
                    .track_focus(&focus)
                    .size_full()
                    .items_start()
                    .child(rail(&owner, step, cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .pl_6()
                            .gap_4()
                            .child(
                                // Its actions end where the step's rows do, inside the
                                // scroll bar's room.
                                h_flex()
                                    .w_full()
                                    .pr_3()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .debug_selector(|| "first-run-title".into())
                                                    .truncate()
                                                    .text_lg()
                                                    .font_semibold()
                                                    .child(step.title()),
                                            )
                                            .children(step.summary().map(|summary| {
                                                div()
                                                    .debug_selector(|| "first-run-summary".into())
                                                    .text_sm()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(summary)
                                            })),
                                    )
                                    .children(actions.map(|actions| {
                                        h_flex().ml_auto().flex_none().gap_2().child(actions)
                                    })),
                            )
                            .child(
                                div()
                                    .id("first-run-step")
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .overflow_y_scrollbar()
                                    .child(div().w_full().pb_2().pr_3().child(body)),
                            ),
                    ),
            )
            .footer(footer(&owner, step, cx))
            .on_ok(move |_, window, cx| {
                ok.update(cx, |this, cx| this.confirm_first_run(window, cx))
                    .unwrap_or(true)
            })
            .on_cancel(|_, _, _| true)
            .on_close(move |_, window, cx| {
                let _ = close.update(cx, |this, cx| this.first_run_closed(window, cx));
            })
    });
}

/// The five steps down the left, any of them a click away.
fn rail(owner: &WeakEntity<Condr>, step: Step, cx: &App) -> impl IntoElement {
    let owner = owner.clone();
    div()
        .w(FIRST_RUN_RAIL_WIDTH)
        .flex_none()
        .h_full()
        .pr_4()
        .border_r_1()
        .border_color(cx.theme().border)
        .child(
            Stepper::new("first-run-steps")
                .vertical()
                .selected_index(step.index())
                .items(Step::ALL.map(|step| {
                    StepperItem::new().min_h(FIRST_RUN_STEP_HEIGHT).child(
                        div()
                            .debug_selector(move || format!("first-run-step-{}", step.id()))
                            .child(step.title()),
                    )
                }))
                .on_click(move |index, window, cx| {
                    if let Some(&step) = Step::ALL.get(*index) {
                        let _ = owner.update(cx, |this, cx| {
                            this.first_run_go(step, cx);
                            // Enter goes on from there rather than pressing the step again.
                            if let Some(first_run) = &this.first_run {
                                first_run.focus.focus(window, cx);
                            }
                        });
                    }
                }),
        )
}

/// Later on the left; Back and Continue, or Done on the last step, on the right.
fn footer(owner: &WeakEntity<Condr>, step: Step, _: &App) -> impl IntoElement {
    let next = Step::ALL.get(step.index() + 1).copied();
    let previous = step.index().checked_sub(1).map(|index| Step::ALL[index]);
    let (later_owner, back_owner, next_owner) = (owner.clone(), owner.clone(), owner.clone());
    h_flex()
        .w_full()
        .gap_2()
        .child(
            Button::new("first-run-later")
                .debug_selector(|| "first-run-later".into())
                .ghost()
                .label(t!("first_run.later"))
                .on_click(move |_, window, cx| close(&later_owner, window, cx)),
        )
        .child(div().flex_1())
        .children(previous.map(|previous| {
            Button::new("first-run-back")
                .debug_selector(|| "first-run-back".into())
                .label(t!("first_run.back"))
                .on_click(move |_, _, cx| {
                    let _ = back_owner.update(cx, |this, cx| this.first_run_go(previous, cx));
                })
        }))
        .child(
            Button::new("first-run-next")
                .debug_selector(|| "first-run-next".into())
                .primary()
                .label(match next {
                    Some(_) => t!("first_run.continue"),
                    None => t!("first_run.done"),
                })
                .on_click(move |_, window, cx| match next {
                    Some(next) => {
                        let _ = next_owner.update(cx, |this, cx| this.first_run_go(next, cx));
                    }
                    None => close(&next_owner, window, cx),
                }),
        )
}

/// Kit runs `on_close` only for the dialog's own ✕, Escape and Enter; a footer button
/// that closes it says it closed first.
fn close(owner: &WeakEntity<Condr>, window: &mut Window, cx: &mut App) {
    let _ = owner.update(cx, |this, cx| this.first_run_closed(window, cx));
    window.close_dialog(cx);
}

/// What a step does for all its rows at once, at the right of its title.
fn step_actions(
    owner: &WeakEntity<Condr>,
    condr: &Entity<Condr>,
    step: Step,
    cx: &App,
) -> Option<AnyElement> {
    match step {
        Step::Agents => agents::actions(owner, condr, cx),
        Step::Orchestration => skill::actions(owner, condr, cx),
        Step::Phone => Some(phone::downloads()),
        Step::Appearance | Step::Workspaces => None,
    }
}

fn render_step(
    owner: &WeakEntity<Condr>,
    condr: &Entity<Condr>,
    settings: &Entity<SettingsView>,
    step: Step,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    match step {
        Step::Appearance => appearance::render(owner, settings, cx),
        Step::Agents => agents::render(owner, condr, cx),
        Step::Workspaces => workspaces::render(owner, condr, window, cx),
        Step::Orchestration => skill::render(condr, cx),
        Step::Phone => phone::render(settings, cx),
    }
}
