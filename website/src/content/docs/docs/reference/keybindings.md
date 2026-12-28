---
title: Keyboard shortcuts
description: Window and terminal keyboard shortcuts on macOS, Windows and Linux, Search and navigation keys, changing shortcuts and Option as Meta
---

Condr shortcuts operate on two layers:

- **Window shortcuts**: control windows, Workspaces, Tabs and Panes. The Client intercepts and handles them without sending them to the terminal foreground program. The tables below list defaults; they can be customized under [Changing shortcuts](#changing-shortcuts).
- **Terminal shortcuts**: cover text and image clipboard actions, scrollback navigation and mouse interactions, taking effect only when a terminal Pane has focus.

Key combinations not listed on this page are sent to the foreground program running in the current Pane.

:::note
On macOS, `Option` types special characters by default (for example, `Option + S` types `ß`), matching Terminal.app and iTerm2. To move by word in a shell (such as `Option + B` and `Option + F`), enable [Option as Meta](#option-as-meta).
:::

## Window and sidebars

| Action | macOS | Windows / Linux |
| :--- | :--- | :--- |
| Open Settings | `Cmd + ,` | `Ctrl + ,` |
| Close Settings | `Esc` | `Esc` |
| Toggle sidebar | `Cmd + B` | `Ctrl + Shift + B` |
| Toggle right sidebar (last shown view) | `Cmd + Option + B` | `Ctrl + Alt + B` |

- **Actions without default keys**: **Toggle Tasks**, **New Task**, **Toggle Experts**, **Toggle Forward Ports**, **Open Git Graph**, **Run**, **Edit run configurations** and **Open First-run Setup** have no default keys. Invoke them through Search, or bind them under [Changing shortcuts](#changing-shortcuts) as `toggle-tasks`, `new-task`, `toggle-experts`, `toggle-ports`, `open-git-graph`, `run`, `edit-run-configurations` and `open-first-run-setup`.

## Go back and forward

| Action | macOS | Windows / Linux |
| :--- | :--- | :--- |
| Go Back | Mouse back button | Mouse back button |
| Go Forward | Mouse forward button | Mouse forward button |

- **Scope**: each window remembers the Workspaces, Tabs and Panes it displayed, along with Settings, Tasks, Forward Ports and Experts pages, up to 50 places until Condr quits. Go Back returns to the previous place; Go Forward steps ahead again until navigating somewhere new.
- **Focus within a Tab**: clicking another Pane or moving focus with shortcuts updates the current position in that Tab without adding a separate step. Jumping to an Agent from the sidebar, Search or a notification adds a step even when the Agent is in the current Tab.
- **Missing places**: closed Tabs or Workspaces, disconnected Devices and Tabs moved to separate windows are skipped. When a Pane has closed while its Tab remains open, navigation returns to that Tab.
- **Terminal isolation**: mouse back and forward buttons are never sent to programs inside a Pane, even when mouse reporting is enabled.
- **macOS trackpad**: setting **System Settings › Trackpad › More Gestures › Swipe between pages** to **Swipe with three fingers** or **Swipe with two or three fingers** enables three-finger swipes for Go Back and Go Forward. Two-finger swipes are not supported.
- **Custom keys**: **Go Back** and **Go Forward** have no default keys. Invoke them through Search, or bind `go-back` and `go-forward`.

## Search

| Action | macOS | Windows / Linux |
| :--- | :--- | :--- |
| Search | `Shift` twice | `Shift` twice |
| Search: Actions | `Cmd + Shift + P` | `Ctrl + Shift + P` |
| Search: Go to | `Cmd + P` | `Ctrl + Shift + K` |
| Switch Search page | `Tab` / `Shift + Tab` | `Tab` / `Shift + Tab` |
| Run selected row | `Enter` | `Enter` |
| Close Search | `Esc` or the key that opened it | `Esc` or the key that opened it |

- **Pages**: **All** lists matching places and actions, up to five each; **Actions** lists every window action with its current key, greyed out when unavailable in the current window; **Go to** lists every connected Device with its Workspaces, Tabs and Agents, placing Agents that need attention first.
- **Matching**: characters in a name match in order without requiring adjacency; space-separated terms must all match. Search matches names only, not terminal output or file contents.
- **`Shift` twice**: press and release `Shift` twice within one second with no other key in between. This trigger cannot be changed; the other two shortcuts can be changed.
- **Sidebar entry**: clicking the **Search** row at the top of the left sidebar also opens Search; when the sidebar is collapsed, click the magnifier icon at the top.

## Workspaces

| Action | macOS | Windows / Linux |
| :--- | :--- | :--- |
| Previous workspace | `Cmd + Shift + ↑` | `Ctrl + Shift + ↑` |
| Next workspace | `Cmd + Shift + ↓` | `Ctrl + Shift + ↓` |

- **Cycling order**: traverses all Workspaces across Devices in sidebar order and wraps around at both ends.
- **No active Workspace**: when no Workspace is shown, `↓` jumps to the first Workspace and `↑` jumps to the last.

## Agents

| Action | macOS | Windows / Linux |
| :--- | :--- | :--- |
| Previous agent | `Cmd + [` | `Alt + [` |
| Next agent | `Cmd + ]` | `Alt + ]` |

- **Cycling order**: follows the order shown in the sidebar Agents section (as controlled by its grouping and ordering menu) across all Devices and wraps around at both ends. In Tasks mode, follows card order column by column within the active filter scope and opens the Agent terminal beside the cards.
- **No active Agent**: when the focused Pane runs no Agent, Next jumps to the first Agent and Previous jumps to the last.
- **Windows and Linux conflict**: programs inside terminals do not receive `Alt + [`; rebind these actions under [Changing shortcuts](#changing-shortcuts) if a terminal program requires that key.

## Tabs

| Action | macOS | Windows / Linux |
| :--- | :--- | :--- |
| New tab | `Cmd + T` | `Ctrl + Shift + T` |
| New chat | `Cmd + Shift + T` | `Alt + Shift + T` |
| Next tab | `Cmd + }` or `Ctrl + Tab` | `Ctrl + Tab` |
| Previous tab | `Cmd + {` or `Ctrl + Shift + Tab` | `Ctrl + Shift + Tab` |
| Go to tab 1 ~ 9 | `Cmd + 1` ~ `Cmd + 9` | `Alt + 1` ~ `Alt + 9` |

- **Key equivalents**: `Cmd + }` and `Cmd + {` correspond to `Cmd + Shift + ]` and `Cmd + Shift + [`.
- **Cycling order**: Tab switching wraps around at both ends.

## Git Graph

These keys apply when the [Git Graph](/docs/using/changes/#git-graph) Pane has keyboard focus, matching the Git log in IntelliJ IDEA.

| Action | macOS | Windows / Linux |
| :--- | :--- | :--- |
| Previous / next commit | `↑` / `↓` | `↑` / `↓` |
| Parent / child commit | `→` / `←` | `→` / `←` |
| Text filter | `Cmd + L` | `Ctrl + L` |
| Diff of selected file | `Cmd + D` | `Ctrl + D` |
| Selected commit ID | `Cmd + C` | `Ctrl + C` |

- **Double-click**: double-click a branch to filter commits to that branch, or double-click a file to open its Diff Pane.
- **Context menu**: right-click a commit, branch or file to copy or open related items.

## Pane layout and navigation

| Action | macOS | Windows / Linux |
| :--- | :--- | :--- |
| Find in terminal | `Cmd + F` | `Ctrl + Shift + F` |
| Split right | `Cmd + D` | `Alt + Shift + =` |
| Split down | `Cmd + Shift + D` | `Alt + Shift + -` |
| Close pane | `Cmd + W` | `Ctrl + Shift + W` |
| Toggle zoom | `Cmd + Shift + Enter` | `Alt + Shift + Enter` |
| Focus adjacent Pane | `Cmd + Option + Arrow` | `Alt + Arrow` |
| Resize Pane | `Cmd + Ctrl + Arrow` | `Alt + Shift + Arrow` |
| Focus chat | `Cmd + L` | `Ctrl + L` |

- **Focus chat**: goes to the text field of the [Chat](/docs/using/chats/) in the focused Pane, or else of the Chat in this Tab that had the focus last. In a Tab without a Chat, the keyboard returns to the focused Pane. While a terminal has the keyboard, `Ctrl + L` is sent to it and clears the screen; in Git Graph the key goes to the text filter.
- **Resize step**: each keypress adjusts width or height proportion by 5%.
- **Drag and drop**:
  - **Swap positions**: drag a Pane title bar and drop it onto the center of another Pane.
  - **Split and dock**: drag a Pane title bar to an edge of another Pane to split and dock on that side.

## Terminal: copy and paste text

| Action | macOS | Windows | Linux |
| :--- | :--- | :--- | :--- |
| Copy selection | `Cmd + C` | `Ctrl + C` / `Ctrl + Shift + C` | `Ctrl + Shift + C` |
| Paste text | `Cmd + V` | `Ctrl + Shift + V` / `Ctrl + V` | `Ctrl + Shift + V` |
| Copy selection (universal) | `Ctrl + Insert` | `Ctrl + Insert` | `Ctrl + Insert` |
| Paste text (universal) | `Shift + Insert` | `Shift + Insert` | `Shift + Insert` |

### Key forwarding rules

- **Selection reset**: copying clears the current selection highlight.
- **Copy confirmation**: copies handled by Condr display **Copied to clipboard**, whether from Condr's own selection or from a program such as Claude Code copying through the terminal. Programs that write directly to their host system clipboard bypass Condr and show no notice; for example, Codex copies to the machine it runs on, so on a remote Device use `Shift + drag` to let Condr copy.
- **`Cmd + C` without selection on macOS**: sent to the foreground program. Supporting programs (such as Claude Code) copy their own selection, while shells and other programs receive no input. On a Windows Device, `Cmd + C` reaches Claude Code as well once Condr has recognized it in the Pane.
- **Windows handling**: `Ctrl + C` without a selection is sent to the foreground program, typically to interrupt a running command. `Ctrl + V` is always intercepted by Condr for pasting and is never sent raw to the child process.
- **Linux behavior**: `Ctrl + C` and `Ctrl + V` are sent to the foreground program. The only exception is `Ctrl + V` in a remote Pane when the clipboard holds an image, which triggers image paste (see the next section); macOS behaves the same way.

## Terminal: paste image to a remote Device

| Action | macOS | Windows | Linux |
| :--- | :--- | :--- | :--- |
| Paste clipboard image | `Ctrl + V` | `Alt + V` | `Ctrl + V` |

- **Behavior**: applies only to Panes running on a remote Device. Condr uploads the local clipboard image to a temporary directory on the remote Device and types the absolute remote path at the cursor for a CLI Agent to read.
- **Platform key**: determined by the platform running the desktop app, regardless of the remote Device's OS. A Windows desktop app connected to macOS uses `Alt + V`; a macOS desktop app connected to Windows uses `Ctrl + V`. This matches the local key for pasting images into an Agent on each platform: on Windows `Ctrl + V` pastes text, so Claude Code on Windows also uses `Alt + V`.
- **Fallback**: when the clipboard holds no image, or when the Pane is on the local Device, the key is sent directly to the foreground program.
- **Size limit and cleanup**: maximum size per image is 16 MiB. Staged remote files are removed when the Client disconnects or the remote Server exits.

## Terminal: scrolling and scrollback

| Action | macOS | Windows / Linux |
| :--- | :--- | :--- |
| Page up | `Shift + PageUp` | `Shift + PageUp` |
| Page down | `Shift + PageDown` | `Shift + PageDown` |
| Previous / next shell prompt | `Cmd + ↑` / `Cmd + ↓` | `Ctrl + ↑` / `Ctrl + ↓` |
| Line-by-line scrolling | Mouse wheel | Mouse wheel |

- **Scrollbar**: appears along the right edge of a Pane when scrolled into history, during a search, or when hovering over the right edge; drag to navigate scrollback.
- **Find**: `Cmd + F` on macOS (`Ctrl + Shift + F` on Windows and Linux) searches the entire scrollback history; see [Find](/docs/using/terminal/#find).
- **Snap to bottom**: typing any key while viewing scrollback jumps back to the newest line.
- **Prompt jumps**: work only while the shell waits at its prompt and require [Shell integration](/docs/using/terminal/#shell-integration). In other contexts (such as inside vim), the keys are sent to the foreground program.
- **Alt screen mode**: in programs such as vim or less, `Shift + PageUp` and `Shift + PageDown` are sent to the foreground program; the mouse wheel translates into `↑` and `↓` arrow keys.
- **Mouse reporting**: when the foreground program enables mouse tracking, wheel events are handled by the foreground program.

## Terminal: mouse interaction

| Action | macOS | Windows / Linux |
| :--- | :--- | :--- |
| Open link | `Cmd + click` | `Ctrl + click` |
| Force text selection (when program captures mouse) | `Shift + drag` | `Shift + drag` |

## Changing shortcuts

Every window shortcut in the Window and sidebars, Go back and forward, Search, Workspaces, Agents, Tabs and Pane tables above can be rebound or cleared, except `Shift` twice. Actions without default keys (such as Close tab, Rename workspace or Pane swaps) can also be bound. Terminal keys (copy and paste, image paste, prompt jumps and mouse interaction) cannot be changed.

- **Settings interface**: open **Settings › Shortcuts**, click the edit (pencil) icon beside an action and press the new key, or press `Esc` to cancel; the new key replaces the action's existing keys. Click the reset button to restore defaults. Changes take effect immediately.
- **Configuration file**: configure actions by name under [`[client.keybindings]`](/docs/reference/configuration/#clientkeybindings-window-shortcuts) in `config.toml`. Manual edits require restarting the desktop app.
- **Rules**:
  - Except for F-keys, a shortcut must include `Cmd`, `Ctrl` or `Option` (`Ctrl` or `Alt` on Windows and Linux); other keys remain reserved for typing.
  - Each key belongs to a single action; assigning it to another action removes it from the previous one.
  - On macOS, `Cmd + Q`, `Cmd + H`, `Cmd + Option + H`, `Cmd + M` and `Cmd + Ctrl + F` are reserved by the system and cannot be bound.
  - Each shortcut is a single key chord; key sequences such as tmux prefix bindings are not supported.
  - Window shortcuts are intercepted before the terminal, even for keys normally used by programs (such as `Ctrl + C`).
  - Unusable keys are ignored, with the reason shown under the action on the **Shortcuts** page.

## Option as Meta

macOS only. Under **Settings › Shortcuts › Option as Meta**, choose which `Option` key sends Meta (`Esc` followed by the key) to the terminal instead of typing special characters: **Left Option**, **Right Option** or **Both**.

When only one side is enabled, `Option + B` on that side moves back one word in a shell while the other `Option` key continues to type `å`, `é`, or `@` on keyboard layouts that map it there. An `Option` key set as Meta no longer starts dead-key accent combinations such as `Option + E`. The corresponding key in `config.toml` is `macos_option_as_meta` under [`[client.terminal]`](/docs/reference/configuration/#clientterminal-terminal-display).

On Windows and Linux, `Alt` is always Meta.

## Related documentation

- [Common settings](/docs/using/preferences/)
- [Workspaces, Tabs and Panes](/docs/using/workspaces/)
- [Configuration reference](/docs/reference/configuration/)
