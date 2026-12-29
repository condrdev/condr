# Workspaces and Agents Pin to the Top of the Sidebar

Status: accepted 2026-12-17. Amends ADR 0067, whose Agent rows had no menu.

A Device's Workspaces keep the order they were dragged into, and a new one goes last, so a person with many Workspaces and worktrees scrolls past the ones they no longer care about to reach the few they return to. The Agents section moves its rows with their states, by urgency or by the tree's order (ADR 0074), so an Agent the person keeps an eye on has no fixed place. Neither list had a way to say "this one, always here".

## Prior art

Read from each project's source on 2026-12-17.

- **herdr-app** (Apache-2.0) pins Agents only. They form a "Pinned" section at the top of its Agent list, above the ones that need the person, each row naming its space; a hover button pins. The pin first lived in the client's local storage and was moved onto the terminal on the server, so every client shows it, and it ends with the terminal.
- **paseo** (Apache-2.0) pins Workspaces, on the server, into a "Pinned" section at the top; a drag never crosses its edge.
- **orca** (MIT) pins worktrees, in its main process, into a "Pinned" section; dropping onto it pins.
- **T3 Code** (MIT) pins threads into a "Pinned" section and puts pinned projects first, on its server; a drag into or out of the section pins or unpins.
- **Superset** (MIT) pins Workspaces in the client's local storage, into a "Pinned" section; a drag across its edge pins or unpins.
- **cmux** (GPL, read for ideas only) keeps pinned Workspaces as a block at the top of the one list, marked with a pin, with no heading; a drag stays within its block.

All six keep the pinned above everything, attention included. Four of the five with a separate server keep the pin there.

## Decision

**The pin is Session state, on the Server, shared by every Client.** `Workspace` and `Pane` each carry `pinned`, in the Session Snapshot as on the wire, so another computer's GUI shows the same pins and they survive a restart. Two Layout commands set them, `PinWorkspace` and `PinPane`, and `MoveWorkspace` gains an optional `pinned` for a drag that pins on the way. A Server that predates them refuses the commands as it refuses any member it does not know (ADR 0028).

**A Device's pinned Workspaces always come first in its Session order.** The Server keeps that order: pinning puts a Workspace last among the pinned, unpinning first among the rest, a move without `pinned` stays within its own part of the list, and a Snapshot whose pinned Workspaces are out of place is put in order when restored. Every list that follows Session order follows the pins with no code of its own: the tree, the folded sidebar's avatars, the Command Palette's Go to, the Companion's Devices tab and `condr workspace list`.

**In the tree, a pinned Workspace is marked by a muted pin after its name**, with no heading and no rule between the pinned and the rest. Its menu carries Pin or Unpin under Rename. A drag let go beside a pinned Workspace pins the one dragged, beside an unpinned one unpins it, wherever over the list it lands.

**A pinned Agent sits in the Agents section's Pinned group.** The pin belongs to the Agent's Pane: an Agent that exits leaves the section as before, and one started or resumed in that Pane comes back to the group; closing the Pane ends the pin. Pinned is a group as any other is, so ADR 0074's rule holds unchanged: a group holding a `Blocked` or `Error` Agent comes first, Pinned too when it holds one, and Pinned first among them on a tie. Otherwise Pinned comes right after those groups and before the rest, grouped by Workspace or by state. A pinned Agent shows only there. Within it the rows keep the tree's order but for `Blocked` and `Error`, which lead, so a state change never moves the others. A row names its Workspace on its right, with ` · Device` once more than one is configured, as a row grouped by state does, and its state shows in its mark's badge. `next-agent` and `previous-agent` step through the order shown.

**An Agent row's menu is Pin or Unpin**, in the tree and in the Agents section; ADR 0067 gave the rows none. The rows still cannot be dragged.

The interface says Pin, Unpin and Pinned; 置顶, 取消置顶 and 置顶.

## Considered

- **Pins in the GUI's state file.** No protocol change, but the Companion and a second computer would not see them, which is why herdr-app moved its pins to the server.
- **A cross-Device "Pinned" section above the Devices.** It would list a Workspace twice or take it from its Device, whose heading carries its connection state (ADR 0020), and most people connect one Device.
- **A Move to Top item and no pin.** Dragging already orders Workspaces; a pin is a mark and a part of the list that new Workspaces do not enter.
- **Pinned Agents above every group, attention included**, as all six projects do. Declined: "Needs you" and ADR 0074 keep `Blocked` and `Error` first, and a pinned Agent that needs its person takes the group up with it.
- **Taking a pinned Agent that turns `Blocked` out of the group until answered.** Its row would jump each time.
- **Keeping a pinned Workspace where it was in Session order**, as Superset returns one to its old place. A new pin would land in the middle of the pinned ones; cmux's last-of-the-pinned is predictable.
- **Refusing a drag across the edge**, as paseo and cmux do. Dragging into place is what a person tries first.
- **The pin on the Agent rather than its Pane.** An Agent has no identity of its own, and a resumed one is not recognised the moment a Client bootstraps, so the pin would be dropped by mistake.
- **A keyboard shortcut, a Command Palette action, a hover button, `condr workspace pin` and protection from closing.** Not needed to pin; the CLI's JSON carries `pinned` for Workspaces and Panes. The Companion shows the Workspace order and no Pinned group yet.

## Tests

The Session's order through pins, unpins and moves with and without `pinned`, the pins round-tripping through the Snapshot, and a Snapshot with a pinned Workspace after others restoring it first. The new Layout commands round-trip on the wire, and the Server applies them and refuses an unknown Pane. The Agents section's order puts Pinned after the groups holding `Blocked` or `Error` under every grouping and order, ahead of them when it holds one, and keeps its own rows in the tree's order. A real GPUI drag across the edge pins and unpins against a Server, and a pinned Agent heads its group.

> ADR 0118: an Agent row's menu is Rename, Pin or Unpin, Mark as Unread and Close.
