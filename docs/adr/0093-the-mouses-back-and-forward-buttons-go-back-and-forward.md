# The Mouse's Back and Forward Buttons Go Back and Forward

Status: accepted 2026-12-04.

GPUI reports a mouse's side buttons as `MouseButton::Navigate(Back | Forward)` on every platform: XBUTTON1 and XBUTTON2 on Windows, buttons 3 and 4 on macOS, 8 and 9 on X11, `BTN_SIDE` and `BTN_EXTRA` on Wayland. On macOS it also sends a swipe between pages as the same press, with no release. Condr dropped them. Going to an Agent from Needs you, a notification or Search left no way back to where the person was, short of finding it again.

## Decision

**Each window keeps the places it showed.** A place is a page covering its content area, Settings, Tasks, Ports or Experts, or a Tab the window draws, with the Pane the Session focuses there. The window notes what it shows as it renders, so every way of getting somewhere counts the same: the sidebar, Search, a notification, a key, the CLI's `focus`, a new Workspace or Tab, a closed one's neighbour.

**A move inside a Tab is not a place.** Clicking another Pane, Move focus, a split's new Pane or the Session refocusing after a close changes the Tab's place. A jump to another Pane of the same Tab, from the sidebar's Agents, Search, a notification, Next Agent or a Team log, gets a place of its own. Settings' own pages and the card Tasks selects are not places either.

**No place.** The Start Page, a Device not connected and a unit another window draws are not noted. The Tasks window keeps none.

**Back and Forward walk them as a browser does.** Going somewhere new after going back drops the places ahead. A window keeps fifty, and drops the oldest first. They live in memory only, so a restart starts empty. A place that can no longer show is skipped and forgotten: its Tab or Workspace closed, its Device not connected, or another window drawing it now. A place whose Pane closed shows its Tab with the Session's focus. Leaving Settings with a repository edited asks first, as going anywhere does (ADR 0089); the step lands once the place shows.

**The mouse's buttons, macOS's swipe and two actions.** The window takes the back and forward buttons before anything under the pointer, so a program in a Pane that asked for the mouse never receives them. A dialog open takes them nowhere. On macOS a three-finger swipe between pages does the same, when System Settings > Trackpad > More Gestures > Swipe between pages is "Swipe with three fingers" or "Swipe with two or three fingers". `go-back` and `go-forward` are window actions with no default key. The usual chords are taken: macOS's `Cmd+[` and `Cmd+]` go through the Agents, `Cmd+Option+Arrow` and `Alt+Arrow` move the focus, and `Ctrl+Alt+Arrow` switches desktops on some Linux desktops.

**Settings' ← Back stays what it is.** ← Back, Escape and `Cmd+,` close Settings for what the main window showed before it (ADR 0089). Closing it is a move like any other, so Go Back afterwards returns to Settings.

**Names.** The interface says Go Back and Go Forward (后退, 前进). The list has no name of its own. "History" is Git History's word to avoid, and Forward alone is a port's (ADR 0061).

## Considered

- **The buttons only leave a page**, Settings, Tasks, Ports or Experts, for what it covered. Declined: it does nothing for the jump to an Agent and back.
- **Reporting them to the program**, as xterm's buttons 8 and 9. Declined: no agent CLI or shell uses them.
- **One list for every window.** Declined: each window has its own page and scope, and a step would bring another window forward.
- **The two-finger swipe, macOS's default.** Declined: Condr would have to guess it from horizontal scrolling, which the terminal, Git Graph, the Diff Pane and the Preview Pane use, and GPUI does not offer `trackSwipeEvent`.
- **Touchpad gestures on Windows and Linux.** Declined: GPUI has no swipe event there, and Windows keeps its three- and four-finger gestures for itself.
- **← Back built on the list.** Declined: Settings' way out would depend on places that may be gone.
- **Noting a place where each way of going somewhere starts.** Declined: there are many of them, and every new one would have to remember to note one.

## Tests

The list's own tests cover the focus moving inside a Tab, a jump, dropping the places ahead, the limit, a step that lands late and a forgotten place. A visual test presses the mouse's buttons over a Pane, through two Workspaces, Settings, a jump inside a Tab and a closed Workspace.
