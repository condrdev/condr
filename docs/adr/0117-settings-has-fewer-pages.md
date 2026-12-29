# Settings Has Fewer Pages

Status: accepted 2026-12-29. Amends ADR 0089, whose App section had a page for each topic.

App had grown to ten pages, and with the Device section Settings listed fifteen. Some held little: Power one switch, Terminal two rows. Developer and Licenses are opened once in a while, yet stood beside the pages people come back to.

## Decision

**App has seven pages:** Appearance, Terminal & Chat, Sidebar, Notifications, Shortcuts, External apps and About, in that order. The Device section stays as it is.

- **Terminal becomes Terminal & Chat.** What a new Tab opens tops it, since it is about both. Then comes a group for terminals, and one for Chats once there is a setting for them.
- **Power goes.** The coffee cup at the bottom of the sidebar is the one switch for keeping the screen awake, and `[client] keep_awake` still holds it. A collapsed sidebar has no cup, so it has to be opened first.
- **Developer's groups, Diagnostics and Locations, end About.** Someone reporting a problem finds the version and the logs on one page.
- **Licenses opens from a row of About.** It stays a page, as a repository's editor is one (ADR 0086): a button before its title and Escape both go back to About, which stays lit in the navigation. Settings' search finds it by that row and goes straight to the page.

## Considered

- **Sidebar as a group of Appearance:** its switches say which rows are there, not how they look, and Appearance is long already.
- **One General or Behavior page for Terminal, Notifications and Power:** people look for notifications by name, Terminal & Chat will grow with the settings of Chats, and Power needs no page.
- **Merging Network into the Device's General:** left for later.
- **The licenses' text in About itself or in a dialog:** it is some 900 KB, and wants the whole page.

## Tests

The Settings tests open Licenses from About and go back by its button and by Escape, and find it once in the search, which goes to the page. The new Tab setting is on Terminal & Chat. The offscreen screenshots show Terminal & Chat and Licenses.
