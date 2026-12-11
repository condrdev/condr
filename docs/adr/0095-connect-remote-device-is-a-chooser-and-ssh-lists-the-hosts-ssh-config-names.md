# Connect Remote Device Is a Chooser and SSH Lists the Hosts ~/.ssh/config Names

Status: accepted 2026-12-08. Amends ADR 0094, whose Forward Ports page offered Connect Remote Device "its menu as in the sidebar", and the way ADR 0015's `ssh://` and ADR 0011's and ADR 0040's pairing links were typed in.

Connect Remote Device was a menu of two rows, Connect over SSH and Pair a Device, each opening a dialog with one address field. The sidebar's "+" dropped that menu down, the Welcome page's row and Forward Ports' button each built it again, and the command palette's action (ADR 0064) went straight to a dialog of its own. Over SSH the person typed `user@host` although their `~/.ssh/config` already names every machine they reach, under a short alias, with its user and port.

## Decision

**One dialog, opened from everywhere.** The sidebar's "+", the Welcome page's row, Forward Ports' button and the action all open the same Connect Remote Device dialog, `Condr::open_add_device`, and nothing else adds a Device. It is a chooser, as New Workspace's is (ADR 0059), of two rows:

- **SSH**, "Connect over SSH".
- **Pairing link**, "Connect with end-to-end encryption".

Up and Down move the highlight, which starts on SSH and is not remembered; Enter takes the row; Esc closes; the footer shows those keys. A row turns the dialog into its way in place, under that way's title, and Esc goes back to the list with the highlight on it; ✕ closes from anywhere. The Welcome page keeps its one row. The list, its keys and its footer are `chooser.rs`, which New Workspace's chooser now draws from too.

**SSH is a palette of the configured hosts.** Built as Search is, on Kit's `Command`: a field over the literal `Host` aliases of `~/.ssh/config` and the files it `Include`s, globs and `~` as OpenSSH expands them, read in file order, each with its `[user@]hostname[:port]` dimmed at its right as its own blocks spell it. A pattern, a negation and a `Match` block name nothing one can pick and are left out, and so is a host whose `User` is `git`, a forge rather than a Device. A host already added is checked and cannot be picked. Picking one adds `ssh://<alias>`, so the system `ssh` resolves it from the same configuration, and closes the dialog.

**Typing filters, and the typed address is the last row.** The hosts whose alias or target contain what is typed come first, so part of a name and Enter picks it. Below them `Connect ssh://<typed>`, unless it is a listed host; what would refuse it, an address that does not hold or one already added, takes the row's place, greyed. The palette has no buttons: its rows are its actions.

**A pairing link is a form.** One field for the `tcp://` or `p2p://` link, its refusal under it, and Back and Connect. Anything else is refused there, before a connection is tried.

## Considered

- **The menu as it was, SSH's dialog listing hosts.** Declined: a menu, then a dialog, then a list inside it, and each entry point kept its own copy of the menu.
- **A dropdown of hosts under SSH's field, Kit's `Input::list`.** Declined: a popup inside a dialog opened from a menu is three layers; it highlighted nothing until an arrow key and covered the dialog's buttons.
- **Tabs for SSH and the pairing link.** Declined: New Workspace already chooses with rows, and two kinds of choosing for the same kind of dialog read as unfinished.
- **`ssh -G` for each host's target.** Declined: a process per host on every open, for a dimmed hint; the saved address is the alias, which `ssh` resolves itself.

## Tests

The configuration reader takes Host blocks, `Include`s with globs and relative paths, quoted and `=` arguments, first values winning and `%h` in HostName, and leaves out patterns, `Match` and `User git`. In the GUI, Connect Remote Device opens the chooser from the sidebar and the Welcome page; Enter opens SSH, Esc goes back to the list, Down and Enter open the pairing link, and Esc on the list closes. SSH lists the configured hosts as it opens; a click on an added host keeps the dialog and the field's focus; `box:port` is refused in the typed row; part of a name and Enter adds that host; an address typed with or without `ssh://` adds the same Device. The pairing link keeps the dialog open on an `ssh://` address and adds a `tcp://` one. The tests never read the developer's own `~/.ssh/config`.

> ADR 0098 replaces the pairing link's row with Direct and Peer-to-peer, each asking for a pairing code, Direct with the other Device's address, and keeping the link a click away.
