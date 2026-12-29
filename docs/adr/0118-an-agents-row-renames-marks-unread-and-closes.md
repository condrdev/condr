# An Agent's Row Renames, Marks Unread and Closes

Status: accepted 2026-12-29. Amends ADR 0103, whose Agent row's menu held Pin or Unpin alone, ADR 0052, under which nothing turned a seen Done back, and ADR 0068, whose cards always carried the Task's title.

A row in the tree or the Agents section stands for an Agent the person comes back to, and its menu could only pin it. Three things sent them elsewhere. An Agent is called what its CLI last put in the title, which changes as it works and often says little. A Done looked at in passing turns Idle and is forgotten. Closing an Agent took opening its Pane first.

## Prior art

Read from each project's source on 2026-12-29.

- **herdr-app** (Apache-2.0) names the Pane on its server, an empty name giving the automatic one back, and marks unread only an Agent whose turn has finished.
- **T3 Code** (MIT) marks a thread unread only after a completed run.
- **Orca** (MIT) has one item that turns between Mark Read and Mark Unread.

## Decision

**The menu is Rename, Pin or Unpin, Mark as Unread, a separator and Close**, in the tree and in the Agents section. The rows of "Needs you" still have none. All of it is greyed while the Device is not connected.

**Rename names the Pane.** `Pane` carries an optional `name`, in the Session Snapshot as on the wire, set by the Layout command `RenamePane`; like the pin it is shared by every Client and survives a restart. It belongs to the Pane, not to the Agent, so it outlasts an exit, a `/clear` and a switch between Chat and terminal, and ends with the Pane. The name shows wherever the Pane's title did: the rows, "Needs you", the Pane's header, Search, notifications, the phones' lists and pushes, and an unnamed Tab. A named Tab keeps its own. On the Tasks page it comes before the Task's title. The CLI's own session name is not touched.

**An empty name is the automatic title.** The dialog shows that title as the placeholder, saving nothing takes the name away, and saving the text unchanged names nothing. There is no item to reset it.

**Mark as Unread sets the bit of ADR 0052 again**, through the Agent Call `SetAgentUnread`. It is for an Agent whose state is `Done` and that someone has looked at, and greyed for any other: unread means a result nobody has read, and no other state has one. Codex before 0.164 reports only `idle` after a turn, so it is never offered there. Nothing marks as read, since opening the row does. Marking tells nobody: no notification, no push.

**A mark holds against the Client that made it.** The Agent in front can be marked too, and closing the menu gives its terminal the focus back, which would read it at once. So the Server keeps which Client marked a Pane and takes no look of that Client's for reading it; the GUI says so itself, with the same Call, once the person leaves the Pane and comes back or clicks its row. Coming back to Condr from another app is not that. Another Client looking, or the Agent moving on, ends the mark as it ends any unseen Done, and so does the marking Client disconnecting: the Done stays unseen, and the next look reads it.

**Close closes the Pane**, by the path its own menu takes: it asks while an Agent runs, and the last Pane of a Workspace asks to close the Workspace. The item says Close and the question "Close Agent?", since someone who right-clicked an Agent did not pick a Pane. The Pane's own menu and shortcut still ask "Close Pane?".

**`condr pane rename <id> <name>`** does the same, and `pane list` carries `name` beside `title`, which stays what the program set.

`PROTOCOL_VERSION` stays `1`. A Server from before refuses both commands, and the GUI reports it as it does for a pin.

## Considered

- **Naming the Tab**, which could already be done. A Tab may hold several Agents.
- **Renaming the CLI's own session.** Few CLIs offer it from outside, and the name would go with `/clear`.
- **Unread on any Agent, as a bookmark.** Pin is that.
- **Keeping the mark in the GUI alone.** The phone and a second computer would show the Agent as read.
- **"Close Pane" in the menu.** Read as something other than closing the Agent that was clicked.
- **Rename and Mark as Unread on the phones, and marking from the CLI.** Not needed for this.

## Tests

The name trimmed, cleared by a blank one, round-tripping through the Snapshot and the wire, and refused for an unknown Pane; the CLI naming a Pane and listing it. The Server refuses to mark an Agent that is not `Done`, keeps the mark through the marker's own focus, and drops it when another Client looks or the marker says it was read. In the GUI, the row's menu names, marks and closes: the mark on the Pane in front holds until the person leaves and returns, and the question is the Agent's from its row and the Pane's from the Pane. A name comes before the Task's title on a card.
