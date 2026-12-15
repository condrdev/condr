//! The Device menu topping Tasks, Experts and Forward Ports (ADR 0094): a ghost button with
//! the filter icon and what is chosen, opening on rows drawn alike, a disconnected Device
//! marked. A page supplies its rows and what choosing one does.

use super::dropdown::capped_dropdown;
use super::icons::CondrIconName;
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::rc::Rc;

/// A row of the menu: what it names, its name, its count on the right when the page counts,
/// whether it is the one chosen and whether it can be, and the key choosing it hands back.
pub(crate) struct DeviceMenuRow<K> {
    pub(crate) kind: ScopeRow,
    pub(crate) name: SharedString,
    pub(crate) count: Option<usize>,
    pub(crate) selected: bool,
    pub(crate) enabled: bool,
    pub(crate) key: K,
}

/// What choosing a row does with its key.
type Choose<K> = Rc<dyn Fn(K, &mut Window, &mut App)>;

/// The menu: its rows in groups, a rule between groups, at least 260 wide and scrolled past
/// 480 high. `choose` runs with the key of the row clicked.
#[derive(IntoElement)]
pub(crate) struct DeviceMenu<K: Copy + 'static> {
    id: &'static str,
    label: SharedString,
    groups: Rc<Vec<Vec<DeviceMenuRow<K>>>>,
    choose: Choose<K>,
}

impl<K: Copy + 'static> DeviceMenu<K> {
    pub(crate) fn new(
        id: &'static str,
        label: impl Into<SharedString>,
        groups: Vec<Vec<DeviceMenuRow<K>>>,
        choose: impl Fn(K, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id,
            label: label.into(),
            groups: Rc::new(groups),
            choose: Rc::new(choose),
        }
    }
}

impl<K: Copy + 'static> RenderOnce for DeviceMenu<K> {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let Self {
            id,
            label,
            groups,
            choose,
        } = self;
        let menu = Button::new(id)
            .debug_selector(move || id.into())
            .ghost()
            .icon(Icon::new(Glyph::ListFilter))
            .label(label)
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let menu = menu.min_w(px(260.)).max_h(px(480.)).scrollable(true);
                groups
                    .iter()
                    .enumerate()
                    .fold(menu, |menu, (index, group)| {
                        let menu = if index > 0 { menu.separator() } else { menu };
                        group.iter().fold(menu, |menu, row| {
                            let (kind, name, count, selected) =
                                (row.kind, row.name.clone(), row.count, row.selected);
                            let (choose, key) = (choose.clone(), row.key);
                            menu.item(
                                PopupMenuItem::element(move |_, cx| {
                                    scope_row(kind, name.clone(), count, selected, cx)
                                })
                                .checked(selected)
                                .disabled(!row.enabled)
                                .on_click(move |_, window, cx| choose(key, window, cx)),
                            )
                        })
                    })
            });
        capped_dropdown(menu)
    }
}

/// What a row of a Device menu names, which sets its indent, icon and colour.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum ScopeRow {
    All,
    /// A Device, and whether it is disconnected, which its row marks as ADR 0020's
    /// sidebar does; the Tasks window has no sidebar to say so (ADR 0069).
    Device {
        local: bool,
        disconnected: bool,
    },
    Workspace,
    Worktree,
}

/// A row: indented by its level, its icon, its name, and its count on the right when there
/// is one. All and the Devices lead in the primary colour; Workspaces and worktrees, and
/// counts, are secondary, a zero count fainter still.
fn scope_row(
    row: ScopeRow,
    name: SharedString,
    count: Option<usize>,
    selected: bool,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let (indent, icon, primary) = match row {
        ScopeRow::All => (0., Icon::new(gpui_kit::assets::IconName::Layers), true),
        ScopeRow::Device { local: true, .. } => {
            (0., Icon::new(gpui_kit::assets::IconName::Monitor), true)
        }
        ScopeRow::Device { local: false, .. } => {
            (0., Icon::new(gpui_kit::assets::IconName::Server), true)
        }
        ScopeRow::Workspace => (1.25, Icon::new(IconName::Folder), false),
        ScopeRow::Worktree => (2.5, Icon::new(CondrIconName::GitBranch), false),
    };
    let color = if primary || selected {
        theme.foreground
    } else {
        theme.muted_foreground
    };
    h_flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .pl(rems(indent))
        .items_center()
        .text_color(color)
        .child(icon.small())
        .child(div().flex_1().min_w_0().truncate().child(name))
        .when(
            matches!(
                row,
                ScopeRow::Device {
                    disconnected: true,
                    ..
                }
            ),
            |this| {
                this.child(
                    div()
                        .debug_selector(|| "device-menu-disconnected".into())
                        .flex_none()
                        .child(
                            Icon::new(Glyph::CircleAlert)
                                .small()
                                .text_color(theme.danger),
                        ),
                )
            },
        )
        .children(count.map(|count| {
            div()
                .flex_none()
                .pl_4()
                .text_xs()
                .text_color(theme.muted_foreground)
                .when(count == 0, |this| this.opacity(0.6))
                .child(count.to_string())
        }))
}
