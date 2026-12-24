# Settings Can Be Searched from the Top of Its Navigation

Status: accepted 2026-12-23. Amends ADR 0089, which gave Settings no search.

ADR 0089 held that two sections of about a dozen pages are read faster than searched. That is so for someone who knows the pages. Someone new to Condr knows roughly what a setting is called, from the docs or another terminal, and not which page to read (#64). There are thirteen pages now, and Shortcuts alone lists every window action. Search (ADR 0064) finds actions and places, not settings.

**A field tops the navigation.** Settings opens with the keyboard in it, whichever page it opens at. While it holds a query, a list of what it finds takes the place of both sections; the page beside it stays whole. Each row has the setting's title over the page and group it is under, with the Device's name after a Device's page when there are several, as Search has it.

**What it finds** is App's pages and the picked Device's: each page, each titled group and each row, every shortcut and every Agent's row in Agent integrations among them. It never finds what the person made or the Device reports: Workspaces, paired devices, the licenses' text. While the Device is not connected, the list ends with the line that stands in for its pages.

- **Titles** match as names do in Search: fuzzy, in the language shown and in English. Among equal matches the shorter title comes first, so a name typed whole is the one Enter goes to.
- **Descriptions** match by part of their text, below every title. Fuzzy matching over a sentence finds too much.
- **A page's or group's name** finds itself, not every row under it. It narrows other words: "terminal font size" is the terminal's size and not the code's.
- **There is no table of other names.** A setting that a common word misses gets a better title or description, as the two color rows did for "color scheme".

**Going to one.** Enter or a click shows its page, scrolls to it unless it is in view, and tints it. The tint fades when the person clicks or scrolls in Settings, or after ten seconds, as in Kit's own `Settings`. The list stays and the keyboard stays in the field, so the next result is a key away. Up and Down only move through the list: a page shown at each step would ask about an edited repository at each step (ADR 0086).

**The update dot goes to its row the same way.** Settings opened while the dot shows (ADR 0029) goes to About's update row and tints it as a result is; on so short a page, scrolling alone showed nothing. Only that row is tinted, not the Updates group, since the new version and its button are in it. Its title changes with the check (ADR 0097), so it goes by an id of its own rather than by its title, and the tint stays on it.

**Keys.** Cmd+F (Ctrl+F elsewhere) returns to the field with its text selected; it is fixed, as Cmd+S is in Settings, and in the licenses' text it stays that text's own find. Escape first leaves a page's field, then clears the search, and then goes on as ADR 0089 and ADR 0086 have it. The empty field takes no Escape of its own. Recording a shortcut takes the keyboard out of the field, whose input method would otherwise see the key first.

**The rows are the index.** A row, a group and a page take their titles as a `Message`, the text shown and its English, and the search builds the pages and reads them. A `SettingRow` joins a group only with its title, and `t!`'s text is no title, so a new setting is found without anyone listing it. The cost is that a row that is not shown is not found: Proxy URL while the proxy is not Manual, Listen on while Direct is off, and the fields of a repository's editor.

Declined:
- **Settings in Search (Shift twice),** until asked for: the person this is for is already in Settings.
- **Filtering the navigation and the page, as Zed does:** it shows one page's matches at a time and takes a setting out of its surroundings.
- **A list that drops down over the navigation, as Windows Terminal's does:** it closes at each choice.
- **A table of settings apart from the pages:** it would find rows that are not shown, and lead to nothing.
- **Every Device's pages at once:** each setting would come back once per Device.

Tests:
- **Matching,** without a window: titles in both languages, titles before descriptions, and pages and groups that only narrow.
- **In the GUI:**
  - Settings opens in the field; Enter and a click go to a setting, scroll to it and mark it with the keyboard still in the field; a click lets the mark go; Escape clears and then leaves.
  - A Device's pages are found only while it is connected.
  - The update dot opens Settings on the update row alone marked, and the mark stays as the row's title changes.
- **Offscreen screenshots** of a search in light, dark and Chinese, and of one that finds nothing.
