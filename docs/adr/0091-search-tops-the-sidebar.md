# Search Tops the Sidebar

Status: accepted 2026-12-03. Amends ADR 0064: the Command Palette is named Search, and its way in from the sidebar moves from the bottom to the top.

The Command Palette's way in for the mouse was a ⌘ icon at the bottom of the sidebar, between keep-awake and Ports, with its keys only in a tooltip. Its name said what it is built as, not what people do with it: type part of a name to find an action or a place.

## Decision

**It is named Search.** "Search" (搜索) replaces "Command Palette" (命令面板) everywhere the interface says it: the sidebar's row, the Shift twice row of Settings > Shortcuts, and the shortcut rows "Search: Actions" and "Search: Go to". Its pages stay All, Actions and Go to, and CONTEXT.md's term follows. A Pane's search of its scrollback (ADR 0077), already "Find" in English, becomes 查找 in Chinese, so 搜索 names only this.

**A row at the top of every window's sidebar.** In the main window it sits above Tasks; in a Device or Workspace window, which has no Tasks or Experts, it sits alone above the separator. It has the Tasks row's height and weight, a magnifier, and Shift twice drawn as two keys at its right. A click opens All, as Shift twice does. It is never lit, since Search is a dialog and not a page. The collapsed sidebar has a magnifier above the Tasks icon, whose tooltip carries the keys. The ⌘ button at the bottom is gone.

Only Shift twice is shown. It is what opens All, and it cannot be rebound, so the row needs nothing from the keymap; `Cmd+Shift+P` and `Cmd+P` open Actions and Go to.

**Settings > Sidebar hides any of the rows topping the sidebar.** An App page of its own, after Appearance, has a switch for Search, Tasks and Experts, all on by default and kept in `[client.sidebar]` as `search`, `tasks` and `experts`. A row switched off is gone from the collapsed sidebar too, and with all three off the separator under them goes as well. Only the row goes: Shift twice still opens Search, Search still finds Tasks and Experts, and a shortcut bound to either still opens it.

**The keybinding name `command-palette` becomes `search-actions`**; `go-to` keeps its name. There is no migration: an entry under the old name is listed on the Shortcuts page among the names that are no shortcut, as any unknown name is (ADR 0063), and the action keeps its default key.

## Considered

- **Renaming the row alone**, the dialog staying the Command Palette. Declined: one thing with two names in one window.
- **Showing `Cmd+Shift+P` at the row's right.** Declined: it opens Actions, not what the row opens.
- **Keeping the bottom button beside the row.** Declined: two ways in from the same sidebar.
- **A hidden row taking its page with it**, its action and shortcut gone and Search not finding it. Declined: the switch tidies the sidebar, as hiding an icon from VS Code's activity bar does, and turns no feature off.
- **Experts hidden by default.** Declined: every row starts shown, and hiding one is each person's choice.

## Tests

The Search row sits above the Tasks row and opens Search; collapsed, the magnifier sits above the Tasks icon and opens it too. Each switch of Settings > Sidebar hides its row and its collapsed icon, and the preference reads back from the config, a malformed value showing the row. The offscreen screenshots show the sidebar in each window, Search's pages, Settings > Sidebar, and the sidebar with all three rows hidden.

> 2026-12-05: ADR 0094 adds a fourth row, Forward Ports, under Experts in every window with a sidebar, and its switch.
