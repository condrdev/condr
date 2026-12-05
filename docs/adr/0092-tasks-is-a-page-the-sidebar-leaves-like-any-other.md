# Tasks Is a Page the Sidebar Leaves Like Any Other

Status: accepted 2026-12-03. Amends ADR 0068, whose sidebar Agent rows, Go to, notifications and toolbar ✕ acted inside Tasks mode, and ADR 0069, whose notifications and Go to selected a card in the Tasks window.

In Tasks mode the sidebar did two things. A Workspace or a Device chosen there left Tasks, as it leaves the Ports page, but an Agent chosen there, in Needs you, the Agents section or the Workspace tree, selected its card and stayed. Go to and an OS notification did the same for an Agent, and widened the scope to reach it. The toolbar's ✕ and Open in Workspace each left Tasks through code of their own. The same row in the sidebar did one thing in Tasks and another everywhere else, and Tasks had five ways out.

## Decision

**Tasks is a page of the main window, as Ports and Experts are.** The sidebar's Tasks row, and `toggle-tasks`, open and close it. Nothing else is written for leaving it: whatever is chosen elsewhere shows in its place, as it would over any page.

- **The sidebar does what it does outside Tasks.** An Agent's row, in Needs you, the Agents section or the Workspace tree, goes to its Pane in its own Workspace and Tab. Workspace and Device rows already did; the Experts row and Ports already showed their pages. Search, keep-awake and Connect Remote Device open what they open and leave Tasks alone. Settings takes over the window and comes back to Tasks when closed (ADR 0089).
- **Only Tasks' own cards select one.** A click on a card or a Table row, the arrows and Enter in the card area, `next-agent` and `previous-agent`, and the selection following a Task just started. A press inside the area's terminal gives it the keyboard; everything else that names an Agent goes to its Pane.
- **Search's Go to and a notification's click go to the Pane**, for an Agent as for a place. In the Tasks window, which has no Workspace to show, the Pane shows in the main window, which comes forward; the Tasks window keeps its selection.
- **The toolbar's ✕ is gone.** The toolbar keeps the scope on the left and Layout on the right.
- **Open in Workspace stays**, and goes to the Pane as the sidebar's row does. It is the Tasks window's one way from a card to the main window.
- **A click on the cards' background closes an Agent's terminal or a To do Task's form**, as a second click on its card or the area's ✕ does, and leaves the keyboard with the cards. An edited form asks first, as a second click on its card does. A press that moves before it is released is no click, and a new Task's form, which has no card, stays open: only its ✕, Save or Discard closes it. Every card, row and heading in the area claims its own click, so a click on one never reaches the background.

`Activated` (ADR 0021) still changes the View under Tasks without leaving it: a program focusing a Pane is not the person choosing one.

## Considered

- **Making each sidebar row leave Tasks explicitly.** Declined: it adds a case per row to what is a page like any other.
- **Keeping notifications on the cards**, since Needs you is there to answer from. Declined: a notification is not Tasks' own, and with Tasks in its own window the Pane is a window away anyway.
- **Keeping a To do Task's form open on the background**, since a stray click beside an edited form asks about its changes. Declined (2026-12-04): its card closes it with the same question, and the background closing an Agent's terminal but not a form read as broken.

## Tests

In Tasks mode, an Agent's row in the sidebar shows its Pane and leaves Tasks; the toolbar has no ✕, and the Tasks row leaves; Go to's Agent and a notification show the Pane, from the Tasks window in the main window, which comes forward, over its Tasks page; selecting a card outside the scope widens it; a click on the cards' background closes the area, a drag does not, and a click on a card opens it; it closes a To do Task's form, asking first when edited, and leaves a new Task's form.

> 2026-12-05: ADR 0094 builds the toolbar from the one the pages share, its buttons at Kit's default size.
