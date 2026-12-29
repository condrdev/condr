# Settings Takes Over the Main Window

Status: accepted 2026-12-03, after a review of the Settings of IntelliJ IDEA, VS Code, Zed, Warp and Windows Terminal, and of Paseo, Orca, Superset, the Codex app and Claude Code. Supersedes ADR 0038's Settings window and the Device picker heading it, keeping its tiers of settings and what is written through which Server; amends ADR 0086, whose page and Save lived in that window, and ADR 0063, whose recording took the next key in it.

> ADR 0108 gives Settings a search, in a field at the top of its navigation where Settings opens; Escape clears it before leaving.
>
> App also holds Terminal, how terminals behave, beginning with copy on select (#70). How they look stays on Appearance, whose colors are the whole window's (ADR 0062). It is not a General page, which the Device section already has.
>
> ADR 0117 leaves App seven pages: Terminal is Terminal & Chat, Developer and Licenses are reached from About, and Power is gone.

Settings was a window of its own, 54 by 34 rem, opened as Zed opens its own, with one flat list of pages under a Device picker (ADR 0038). It no longer holds what it has to. Repositories' multi-line fields and ADR 0088's run editor are cramped at that size. Picking another Device replaces the whole list, the GUI's own pages included, so nothing says which pages follow the Device. Kit's `Settings` has no section headings and no way to select a page after its first draw, which Condr worked around by building it again under a new id. And the window falls behind the main one, takes a taskbar button of its own, and a link that opens it at a page sends the person to another window.

The IDEs keep Settings out of the editor area, since a Tab belongs to a project: IDEA made its dialog a non-modal window in 2026, VS Code moved it from a Tab to a pop-over above the editors, Zed chose a window, and Windows Terminal plans one. The desktops built around coding agents, Paseo, Orca, Superset and the Codex app, let Settings take the whole window, with its own navigation and Back at its top; Paseo splits that navigation into This device and a Host with a picker over its pages.

**The main window shows Settings.** Settings is a page of the main window, `ContentPage::Settings`, which unlike Ports, Tasks and Experts covers the whole window: the left sidebar, the right sidebar and the title bar's Tab strip, Run widget and Open in give way. The title bar's left segment, as wide as the navigation below it, holds ← Back; the rest of the title bar is empty and drags the window. The page is a column centred in what remains, at most 52 rem wide. The Settings button, Cmd+, (Ctrl+, elsewhere), the macOS app menu and the Command Palette open it in the main window from any window, a Device, Workspace or Tab window and the Tasks window included, and activate the main window; the detached windows stay as they are, as ADR 0069 keeps every place but Tasks the main window's. The GUI state file does not keep it: after a restart the main window shows its Workspace.

**Leaving.** ← Back, Escape when no menu, dialog, field or repository's editor takes it (ADR 0086), and Cmd+, again leave Settings for what the main window showed before: the same Workspace and Tab, or the Tasks, Ports or Experts page. Going anywhere else, by the Command Palette's Go to, a notification's click or a link, leaves it too. Recording a shortcut still takes the next key before anything else (ADR 0063), so Escape there cancels the recording and Cmd+, is recorded.

**Two sections.** The navigation has two sections. App holds Appearance, Notifications, Power, Shortcuts, Developer, Licenses and About, which are this Client's and never change with a Device. Device opens with the Device picker, a row of its own under the heading, and holds General, Network, Paired devices, Agent integrations and Workspaces, whose list opens each repository's editor (ADR 0086). The picker opens on this machine every time Settings opens, one place to start from; a link to a Device's page, a Workspace's Open Settings among them, picks that Device. It shows with a single Device too, since it carries the Device's connection state (ADR 0020). A Device that is not connected keeps its heading and shows ADR 0038's line in place of its pages, and App is untouched. ADR 0038's tiers stand: a machine-wide setting's description still says it reaches the whole machine, and each setting is written where it was.

**What joins Settings.** The preferences and configuration files of this Client, of a Device, or of a repository. What a person works with stays where the work is, with at most a link from Settings: the Run Configurations dialog (ADR 0088), Experts (ADR 0082), and Connect and Edit Remote Device.

**No search, no Reset All.** Two sections of about a dozen pages are read faster than searched, so Settings has no search. A setting with a default shows a reset button beside its control while its value differs, as VS Code and Zed do; the page-wide Reset All, all Kit's `Settings` had, goes, since one click reset a page's colors and fonts together.

**Unsaved repository settings.** Leaving Settings while a repository's editor has edits asks first, as leaving the editor inside Settings does (ADR 0086): Save, Don't Save or Cancel. A save the Server refuses keeps Settings open, with its toast (ADR 0020). Quitting with edits loses them without asking, the gap ADR 0069 left for a Task's form.

**Condr draws Settings itself.** Kit's `Settings` goes: it has no section headings, no selection after its first draw, and a search that cannot be turned off, and it renders its pages and groups privately. Condr draws the navigation with Kit's `Sidebar` and each row itself, a label and description beside the control in Kit's `GroupBox`. `SettingsTarget` names a page, a repository's editor, a Device or About's Updates; opening Settings at one selects it in place, Settings showing already or not.

Declined:
- **Settings as a Session Tab:** a Tab belongs to one Workspace on one Device, and every Client of that Server would see it.
- **The window, made larger:** it gives the room but still falls behind and still sends links to another window. What it kept, the Panes in view while the font changes, matters less than it did: the interface takes its colors from the terminal's scheme (ADR 0062), so a new scheme shows at once, and only the terminal font waits for Back.
- **Settings beside the left sidebar, as Ports, Tasks and Experts are:** the sidebar's Devices and Workspaces have nothing to do while Settings shows.
- **A Settings window to pop out, as Tasks has (ADR 0069):** declined until asked for.
- **Navigation layouts:** a section per Device without a picker, which grows with every Device and repeats its pages; IDEA's tree by topic with a picker on every Device page.
- **Sections and a selection setter taken upstream into Kit's `Settings`, as ADR 0046 took the highlighter:** Condr would still wait for a release, and still carry the search it does not want.
- **Search,** which Orca, Superset and the Codex app have.
- **Opening on the Device of the Workspace in view.**
- **Edits kept in memory without asking, as a Task's form is.**
- **Asking on quit.**

Tests:
- **In the GUI:**
  - Opening Settings:
    - Cmd+, from the main window and from a detached Workspace window shows Settings in the main window, without either sidebar or the Tab strip, and activates it.
    - Each of ← Back, Escape and Cmd+, returns to the same Workspace and Tab, or to Tasks mode when that showed.
  - Device picker:
    - App's pages stay while the picker changes Device, and Device's pages follow it.
    - A disconnected Device shows the line while App still works.
    - A Workspace's Open Settings opens its repository's editor with its Device picked, also while Settings already shows.
  - Unsaved repository settings:
    - Leaving with an edited repository asks first; Save saves and leaves, Don't Save drops the edits, and Cancel stays.
    - Leaving the editor inside Settings with an edit asks too (ADR 0086).
  - A reset button shows only beside a changed value and restores the default.
  - Recording a shortcut takes Escape and Cmd+,.
  - The existing Settings tests move to the page and name pages by `SettingsTarget` rather than by index.
- **Offscreen screenshots,** in light and dark, show:
  - Settings over the main window, on App and on a remote Device;
  - the question asked on leaving.
