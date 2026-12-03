//! Settings' navigation (ADR 0089): ← Back in the title bar, then the App section and the
//! Device section, whose heading is the Device picker.

use super::*;
use crate::app::workspace::{SIDEBAR_CONTENT_GUTTER, TITLE_BAR_LEFT_PADDING};
use gpui_kit::component::sidebar::{Sidebar, SidebarGroup, SidebarMenu, SidebarMenuItem};
use rust_i18n::t;
use std::borrow::Cow;

/// The navigation's width; the title bar's segment above it matches it.
pub(in crate::app) const SETTINGS_NAV_WIDTH: Rems = rems(16.);

/// Every page, in the order the navigation lists them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::app) enum SettingsPageId {
    Appearance,
    Notifications,
    Power,
    Shortcuts,
    Developer,
    Licenses,
    About,
    General,
    Network,
    Paired,
    Agents,
    Repositories,
}

impl SettingsPageId {
    /// The App section: this Client's own, the same whichever Device is picked.
    pub(in crate::app) const APP: [Self; 7] = [
        Self::Appearance,
        Self::Notifications,
        Self::Power,
        Self::Shortcuts,
        Self::Developer,
        Self::Licenses,
        Self::About,
    ];

    /// The Device section, shown while the picked Device is connected.
    pub(in crate::app) const DEVICE: [Self; 5] = [
        Self::General,
        Self::Network,
        Self::Paired,
        Self::Agents,
        Self::Repositories,
    ];

    pub(in crate::app) fn is_device(self) -> bool {
        Self::DEVICE.contains(&self)
    }

    pub(in crate::app) fn title(self) -> Cow<'static, str> {
        match self {
            Self::Appearance => t!("settings.appearance.title"),
            Self::Notifications => t!("settings.notifications.title"),
            Self::Power => t!("settings.power.title"),
            Self::Shortcuts => t!("shortcuts.title"),
            Self::Developer => t!("settings.developer.title"),
            Self::Licenses => t!("settings.licenses.title"),
            Self::About => t!("settings.about.title"),
            Self::General => t!("settings.general.title"),
            Self::Network => t!("settings.network.title"),
            Self::Paired => t!("settings.paired.title"),
            Self::Agents => t!("settings.agents.title"),
            Self::Repositories => t!("settings.repositories.title"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Appearance => IconName::Palette.into(),
            Self::Notifications => IconName::Bell.into(),
            Self::Power => IconName::BatteryCharging.into(),
            Self::Shortcuts => IconName::LayoutDashboard.into(),
            Self::Developer => IconName::Inspector.into(),
            Self::Licenses => IconName::BookOpen.into(),
            Self::About => IconName::Info.into(),
            Self::General => IconName::Settings2.into(),
            Self::Network => IconName::Globe.into(),
            Self::Paired => IconName::Network.into(),
            Self::Agents => IconName::Bot.into(),
            Self::Repositories => Glyph::FolderGit2.into(),
        }
    }
}

/// Where opening Settings goes: a page, a repository's group on Repositories, or About's
/// Updates, where the update dot points.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::app) enum SettingsTarget {
    Page(SettingsPageId),
    Repository(ConnectionKey, WorkspaceId),
    Updates,
}

/// The title bar while Settings shows: ← Back and its name over the navigation, the rest
/// empty to drag the window by.
pub(in crate::app) fn settings_title_bar(
    nav_width: Pixels,
    owner: WeakEntity<Condr>,
    cx: &App,
) -> TitleBar {
    let theme = cx.theme();
    TitleBar::new()
        .h(WORKSPACE_TITLE_BAR_HEIGHT)
        .bg(theme.sidebar)
        .border_color(theme.border)
        .child(
            h_flex()
                .h_full()
                .w(nav_width - TITLE_BAR_LEFT_PADDING)
                .pr(SIDEBAR_CONTENT_GUTTER)
                .gap_2()
                .items_center()
                .border_r_1()
                .border_color(theme.sidebar_border)
                .child(
                    Button::new("settings-back")
                        .debug_selector(|| "settings-back".into())
                        .ghost()
                        .small()
                        .icon(IconName::ArrowLeft)
                        .label(t!("settings.back"))
                        .tooltip_with_action(
                            t!("settings.back"),
                            &CloseSettings,
                            Some(SETTINGS_CONTEXT),
                        )
                        // Inside the title bar an unclaimed press starts a window move on
                        // Windows.
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, cx| {
                            let _ = owner.update(cx, |this, cx| this.close_settings(window, cx));
                        }),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(theme.muted_foreground)
                        .child(t!("settings.title")),
                ),
        )
}

impl SettingsView {
    /// The App section, then the Device section under the picker: its pages while the
    /// Device is connected, and Repositories' repositories under it.
    pub(in crate::app) fn render_nav(&self, width: Pixels, cx: &Context<Self>) -> impl IntoElement {
        let connected = self
            .selected_connection(cx, |c| c.status == ConnectionStatus::Connected)
            .unwrap_or(false);
        let repositories = if connected {
            self.repository_entries(cx)
        } else {
            Vec::new()
        };
        let item = |page: SettingsPageId, cx: &Context<Self>| {
            let view = cx.weak_entity();
            SidebarMenuItem::new(page.title())
                .icon(page.icon())
                .active(self.page == page && self.repository.is_none())
                .on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.go_to(SettingsTarget::Page(page), cx);
                    });
                })
        };
        let app = SidebarMenu::new().children(SettingsPageId::APP.map(|page| item(page, cx)));
        let device = SidebarMenu::new().children(
            SettingsPageId::DEVICE
                .into_iter()
                .filter(|_| connected)
                .filter(|page| *page != SettingsPageId::Repositories || !repositories.is_empty())
                .map(|page| {
                    let row = item(page, cx);
                    if page != SettingsPageId::Repositories {
                        return row;
                    }
                    let key = self.selected_device;
                    row.default_open(true).children(repositories.iter().map(
                        |(workspace_id, name)| {
                            let workspace_id = *workspace_id;
                            let view = cx.weak_entity();
                            SidebarMenuItem::new(name.clone())
                                .active(
                                    self.page == SettingsPageId::Repositories
                                        && self.repository == Some(workspace_id),
                                )
                                .on_click(move |_, _, cx| {
                                    let _ = view.update(cx, |this, cx| {
                                        this.go_to(
                                            SettingsTarget::Repository(key, workspace_id),
                                            cx,
                                        );
                                    });
                                })
                        },
                    ))
                }),
        );
        let picker = self.device_select.clone();
        let status = self.device_status(cx);
        Sidebar::new("settings-nav")
            .w(width)
            .collapsible(false)
            .collapsed(false)
            .child(SidebarGroup::new(t!("settings.section.app")).child(app))
            .child(
                SidebarGroup::new(t!("settings.section.device"))
                    .suffix(move |_, _| device_picker(&picker, status.clone()))
                    .child(device),
            )
    }
}

/// The Device picker and, before it, the Device's connection as a dot, with the word and
/// the route this window takes to it on hover.
fn device_picker(select: &Entity<DeviceSelect>, (color, state): (Hsla, SharedString)) -> Div {
    h_flex()
        .gap_1p5()
        .items_center()
        .child(
            div()
                .id("settings-device-status")
                .debug_selector(|| "settings-server-status".into())
                .tooltip(move |window, cx| Tooltip::new(state.clone()).build(window, cx))
                .child(
                    Icon::new(crate::app::icons::CondrIconName::CircleFilled)
                        .size_2()
                        .text_color(color),
                ),
        )
        .child(
            div()
                .debug_selector(|| "settings-server".into())
                .w(rems(8.5))
                .child(Select::new(select).xsmall()),
        )
}
