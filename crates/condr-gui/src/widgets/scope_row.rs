//! A row of a Device menu, as Tasks' scope menu and the Device menus of Experts and Forward
//! Ports draw it (ADR 0094).

use super::icons::CondrIconName;
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

/// What a row of the scope's menu names, which sets its indent, icon and colour.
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

/// A scope's row: indented by its level, its icon, its name, and its count on the right
/// when there is one. All and the Devices lead in the primary colour; Workspaces and
/// worktrees, and counts, are secondary, a zero count fainter still. The Device menus of
/// Experts and Forward Ports draw their rows with it too (ADR 0094).
pub(crate) fn scope_row(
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
                        .debug_selector(|| "tasks-scope-disconnected".into())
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
