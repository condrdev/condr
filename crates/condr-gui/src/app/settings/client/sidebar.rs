//! The Sidebar page: which rows top the left sidebar (ADR 0091, ADR 0094).

use super::*;
use rust_i18n::t;

pub(in crate::app) fn sidebar_page(owner: &WeakEntity<Condr>) -> SettingsPage {
    SettingsPage::new(t!("settings.sidebar.title")).group(
        SettingsGroup::new()
            .title(message!("settings.sidebar.entries"))
            .item(SettingRow::new(
                message!("sidebar.search"),
                condr_switch(
                    owner,
                    "sidebar-entry-search",
                    t!("sidebar.search"),
                    true,
                    |condr| condr.sidebar_entries.search,
                    |condr, search, cx| {
                        let entries = SidebarEntries {
                            search,
                            ..condr.sidebar_entries
                        };
                        condr.set_sidebar_entries(entries, cx);
                    },
                ),
            ))
            .item(SettingRow::new(
                message!("tasks.title"),
                condr_switch(
                    owner,
                    "sidebar-entry-tasks",
                    t!("tasks.title"),
                    true,
                    |condr| condr.sidebar_entries.tasks,
                    |condr, tasks, cx| {
                        let entries = SidebarEntries {
                            tasks,
                            ..condr.sidebar_entries
                        };
                        condr.set_sidebar_entries(entries, cx);
                    },
                ),
            ))
            .item(SettingRow::new(
                message!("experts.title"),
                condr_switch(
                    owner,
                    "sidebar-entry-experts",
                    t!("experts.title"),
                    true,
                    |condr| condr.sidebar_entries.experts,
                    |condr, experts, cx| {
                        let entries = SidebarEntries {
                            experts,
                            ..condr.sidebar_entries
                        };
                        condr.set_sidebar_entries(entries, cx);
                    },
                ),
            ))
            .item(SettingRow::new(
                message!("ports.title"),
                condr_switch(
                    owner,
                    "sidebar-entry-ports",
                    t!("ports.title"),
                    true,
                    |condr| condr.sidebar_entries.ports,
                    |condr, ports, cx| {
                        let entries = SidebarEntries {
                            ports,
                            ..condr.sidebar_entries
                        };
                        condr.set_sidebar_entries(entries, cx);
                    },
                ),
            )),
    )
}
