//! What a Member asks the person, drawn over the group chat's composer (ADR 0120): its own
//! Chat's card, form or question of trust, so it is answered alike in both places.

use super::super::device::actor;
use super::super::entries::dim_line;
use super::super::host::Host as _;
use super::super::questions::Questions;
use super::super::view::ChatView;
use crate::widgets::spinner::spinner;
use condr_core::chat::{ChatProblemKind, EntryId, RequestKind};
use condr_core::protocol::ChatRequest;
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::*;
use rust_i18n::t;

impl ChatView {
    fn asks_for_trust(&self) -> bool {
        let problem = self.model.problem_page();
        problem.is_some_and(|problem| problem.kind == ChatProblemKind::FolderNotTrusted)
    }

    /// Since when it waits for the person, in milliseconds since the Unix epoch, and for which
    /// Request, unless it is the question of trust; `None` while it does not.
    pub(super) fn asks_since(&self) -> Option<(u64, Option<EntryId>)> {
        if self.asks_for_trust() {
            return Some((0, None));
        }
        let first = self.model.state().requests.first()?;
        let at = self.model.entry(first)?.at.unwrap_or_default();
        Some((at, Some(first.clone())))
    }

    /// The form that is drawn, for who keeps the keyboard.
    pub(super) fn form_focus(&self, cx: &App) -> Option<FocusHandle> {
        let form: &Questions = self.questions.as_ref()?;
        Some(form.state.read(cx).focus_handle().clone())
    }

    /// The first thing it waits for.
    pub(super) fn render_asked(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.renew_questions(window, cx);
        if self.asks_for_trust() {
            return self.render_trust(cx);
        }
        let first = self.model.state().requests.first();
        let first = first.and_then(|id| self.model.entry(id)).cloned();
        let asked = first.and_then(|entry| {
            let request = entry.request()?.clone();
            match request.kind {
                RequestKind::Question { .. } => self.render_questions(window, cx),
                RequestKind::Unknown => {
                    Some(self.render_unsupported(&entry.id, true, entry.summary.clone(), cx))
                }
                _ => Some(self.render_card(&entry.id, request, window, cx)),
            }
        });
        // A question that came cut is on its way whole.
        asked.unwrap_or_else(|| {
            dim_line(cx)
                .child(spinner(cx.theme().muted_foreground).size_3p5())
                .child(t!("chat.request.loading"))
                .into_any_element()
        })
    }

    /// Whether its Agent may run what the folder brings. One answer holds for every Member.
    fn render_trust(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        v_flex()
            .debug_selector(|| "group-trust".into())
            .w_full()
            .min_w_0()
            .gap_2p5()
            .px(rems(0.875))
            .py_3()
            .border_1()
            .border_color(theme.primary)
            .rounded(px(10.))
            .child(
                h_flex()
                    .gap_2()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(Icon::new(Glyph::FolderTree).size_4().flex_none())
                    .child(t!("chat.trust.title")),
            )
            .child(
                div()
                    .w_full()
                    .text_size(rems(0.8125))
                    .child(self.facts.directory.clone()),
            )
            .child(
                div()
                    .text_size(rems(0.8125))
                    .text_color(theme.muted_foreground)
                    .child(t!("chat.trust.hooks")),
            )
            .child(
                h_flex().child(
                    Button::new("chat-trust-yes")
                        .debug_selector(|| "chat-trust-yes".into())
                        .primary()
                        .label(t!("chat.trust.accept"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.ask(ChatRequest::TrustChatFolder(actor(this.pane)), cx);
                        })),
                ),
            )
            .into_any_element()
    }
}
