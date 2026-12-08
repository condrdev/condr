//! Connect over SSH: one field over the hosts `~/.ssh/config` names, built as Search is on
//! Kit's `Command`, with the typed address as its last row.

use super::super::super::*;
use condr_server::ssh::ConfiguredHost;
use gpui_kit::component::command::{Command, CommandItem, CommandState};
use rust_i18n::t;

pub(in crate::app) struct SshPalette {
    owner: WeakEntity<Condr>,
    hosts: Vec<ConfiguredHost>,
    pub(super) command: Entity<CommandState>,
    /// The address each row of the last render connects to; `None` for a refused one.
    addresses: Vec<Option<String>>,
}

impl SshPalette {
    pub(super) fn new(
        owner: WeakEntity<Condr>,
        hosts: Vec<ConfiguredHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            owner,
            hosts,
            command: cx.new(|cx| CommandState::new(window, cx)),
            addresses: Vec::new(),
        }
    }
}

impl SshPalette {
    fn confirm(&mut self, index: IndexPath, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Some(address)) = self.addresses.get(index.row).cloned() else {
            return;
        };
        window.close_dialog(cx);
        let _ = self.owner.update(cx, |condr, cx| {
            if let Err(error) = condr.add_server_from_address(&address, cx) {
                condr.report_error(error, cx);
            }
            cx.notify();
        });
    }
}

/// A row: `label`, and dimmed at its right where it leads.
fn row(selector: String, label: SharedString, detail: SharedString, cx: &App) -> AnyElement {
    h_flex()
        .debug_selector(move || selector)
        .w_full()
        .gap_4()
        .justify_between()
        .child(div().truncate().child(label))
        .child(
            div()
                .flex_shrink_0()
                .text_color(cx.theme().muted_foreground)
                .child(detail),
        )
        .into_any_element()
}

impl Render for SshPalette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(condr) = self.owner.upgrade() else {
            return div();
        };
        let condr = condr.read(cx);
        let query = self.command.read(cx).query(cx);
        let typed = query.trim();
        let lower = typed.to_lowercase();
        let typed_address = format!("ssh://{}", typed.strip_prefix("ssh://").unwrap_or(typed));
        // Hosts that match first, so a part of a name and Enter picks it; the typed address
        // last, unless it is one of them.
        let mut items = Vec::new();
        self.addresses.clear();
        let mut typed_is_listed = false;
        for host in &self.hosts {
            let address = format!("ssh://{}", host.alias);
            typed_is_listed |= typed_address == address;
            if !(host.alias.to_lowercase().contains(&lower)
                || host.target.to_lowercase().contains(&lower))
            {
                continue;
            }
            let taken = condr.is_added(&address);
            let (alias, target) = (host.alias.clone(), host.target.clone());
            items.push(
                CommandItem::new()
                    .label(alias.clone())
                    .disabled(taken)
                    .checked(taken)
                    .child(move |_, cx| {
                        row(
                            format!("add-device-host-{alias}"),
                            alias.clone().into(),
                            target.clone().into(),
                            cx,
                        )
                    }),
            );
            self.addresses.push((!taken).then_some(address));
        }
        if !typed.is_empty() && !typed_is_listed {
            let address = typed_address;
            // A refusal takes the row's place, as a form shows one under its field.
            let (label, accepted) = match condr.new_device_endpoint(&address) {
                Ok(_) => (t!("devices.add.connect_to", address = address), true),
                Err(error) => (error.into(), false),
            };
            let label = SharedString::from(label.into_owned());
            items.push(
                CommandItem::new()
                    .label(label.clone())
                    .disabled(!accepted)
                    .child(move |_, cx| {
                        row("add-device-typed".into(), label.clone(), "".into(), cx)
                    }),
            );
            self.addresses.push(accepted.then_some(address));
        }
        let this = cx.entity().downgrade();
        let (query_owner, confirm_owner) = (this.clone(), this);
        let command = self.command.clone();
        div()
            // Kit's palette takes focus from its field on a click that picks nothing, a taken
            // host's say; give it back so typing goes on.
            .capture_any_mouse_up(move |_, window, cx| {
                command.update(cx, |command, cx| command.focus(window, cx));
            })
            .child(
                Command::new(&self.command)
                    .filterable(false)
                    .max_h(rems(24.))
                    .placeholder(t!("devices.add.ssh_placeholder"))
                    .items(items)
                    .on_query(move |_, _, cx| {
                        let _ = query_owner.update(cx, |_, cx| cx.notify());
                    })
                    .on_confirm(move |index, window, cx| {
                        let _ =
                            confirm_owner.update(cx, |this, cx| this.confirm(index, window, cx));
                    })
                    // Nothing to pick and nothing typed: the placeholder says what to do.
                    .empty(|_, _, _| div()),
            )
    }
}
