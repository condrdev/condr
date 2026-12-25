# A Pane Takes Dropped Files as Their Paths

Status: accepted 2026-12-09. Builds on ADR 0018, whose Insert Path into Terminal it changes, ADR 0045, whose path checks and write lock a drop's upload keeps, and ADR 0061, whose Stream connection and transfer strip it uses. Leaves ADR 0012's clipboard images as they are. ADR 0012, 0018, 0045 and 0061 carry notes pointing here.

A person has a screenshot, a log or a spec on their desktop and wants the Agent in a Pane to read it. In a terminal they would drag it in and the terminal would type its path; Condr's Panes took no drop at all. On a remote Device the path of a file on this machine names nothing, so the file has to cross first. The same goes for a file the person sees in Files: Insert Path into Terminal reached it through a menu, as a path relative to the Root Directory, which is wrong once the shell has left it or the Agent started in one of several repositories (ADR 0073).

Paseo, Orca, Paradev (formerly Superset), cmux and iTerm2 upload a file dropped onto a remote terminal and type the path it landed at; Paseo and cmux keep it under the user's home, Orca and Paradev in a folder of the worktree that Git ignores. VS Code, Zed and WezTerm do not upload: VS Code types the local path, Zed refuses the drop. A file tree dragged onto a terminal types the absolute path in Zed, Orca, Paradev and VS Code.

## Decision

**A terminal Pane takes drops.** Files from the system's file manager, and rows of Files (files and directories) and of Changes (but not a deleted file), dragged onto a terminal Pane anywhere it shows: in a Tab, in a Tab window, on the Tasks page and in the Tasks window. The whole Pane, its header included, takes the drop, and outlines itself in the accent colour, two pixels drawn over its edge, while something droppable is over it. A viewer Pane takes nothing, nor a terminal Pane whose program has exited. A drop puts the keyboard in the Pane, as a click does.

**What goes in is typed text.** The paths, each followed by a space, as one paste, bracketed when the program asked for bracketed paste. Never a file's content, and no modifier changes it. A path is quoted only when a shell would split or expand it: a Windows path, one with a drive or a UNC prefix, in double quotes, which cmd and PowerShell both read; any other in POSIX single quotes, a quote inside it the `'\''` idiom. A directory has no trailing `/`.

**Every path is absolute on the Pane's machine.** A Files or Changes row is its Root Directory joined to its path, spelled as the Server spells the root. Insert Path into Terminal, on a file and now on a directory too, writes the same text, into the terminal last focused in the Workspace, which it then focuses. Condr does not know the shell's working directory as it changes, so a relative path would be right only while the shell sits at the root.

**A local Pane takes the files' own paths.** Whether a Pane is local is its own connection's, which on the Tasks page may differ card by card. Folders go in like files.

**A remote Pane's Device gets the files first.** Each goes up through the Stream connection into the Pane's Workspace, `.condr/drops/` under its Root Directory, then its path goes in. The directory is made on the first drop with a `.gitignore` holding `*`, so neither it nor the files show to Git, and the person's own `.gitignore` is not touched. A file keeps its name; one already taken becomes `name-2.ext`, `name-3.ext` and on. Nothing removes them: they are the person's files, in Files to delete, and removing the Workspace's worktree takes them with it. A folder is refused with a toast, as Files' upload refuses one.

A drop is a new Stream target, `drop { workspace, name }`, beside `upload`. The Server writes it as an upload is written, to a temporary file beside the target with no lock held, then, under the write lock, links it under the first numbered name nothing holds, so a name another program takes meanwhile only moves it on. It then writes the path it chose, `/`-separated and relative to the Root Directory, on its own direction of the Stream and finishes. A Server that predates this answers `UNSUPPORTED`, which shows as the upload's failure.

**A drop's files go in together.** They join the Device's transfers: at most four at once, in the strip at the bottom of the right sidebar, with no size limit, cancelled there. The Pane is fixed when the files are dropped. Once the last of them has ended, the paths of those that landed go in at once, in the order dropped. A failed one is a toast; a cancelled one is left out. If the Pane has closed or exited meanwhile, the files stay and nothing is typed. If the connection was lost or is resyncing when the last one ends, the drop is aborted: nothing is typed, even later, and a toast says File transfer aborted.

**Clipboard images stay ADR 0012's.** Pasting an image into a remote Pane still sends it on the terminal connection, keeping the input's order, to the Server's private staging directory, removed when the Client disconnects.

## Considered

- **Staging remote drops in the Server's private directory**, as Paseo, cmux and ADR 0012 do. Declined: ADR 0012 removes a file when its Client disconnects, while an Agent may read a dropped spec long after the GUI closed; and an Agent reading outside its working directory may ask for permission first.
- **The Root Directory itself**, or the directory the shell is in. Declined: the files would mix with the person's own and could be committed.
- **Reusing `upload`**, with the GUI making the directory and its `.gitignore` and trying numbered names. Declined: several round trips, and a race between two drops of one name.
- **Clipboard images through the same path.** Declined: a Stream connection opens for its first transfer, an SSH Device's with a handshake of its own, and the image's path would land after keys typed behind it.
- **Uploading folders**, as Orca and iTerm2 do. Declined, as in ADR 0061.
- **An overlay saying the files will be uploaded.** Declined: GPUI has no event for a drag leaving an element, so it would need hover tracking of its own; the strip shows the upload.
- **Paths relative to the Root Directory**, as Insert Path wrote them. Declined: see above.
- **An agent's reference syntax, such as `@path`.** Declined, as in ADR 0018: Condr does not tell agents apart here.
- **Image paths backslash-escaped rather than quoted**, as Orca does because an Agent might undo only one pair of quotes. Declined: Claude Code reads a quoted dropped path, and one rule is easier to predict.

## Tests

In core, a drop's numbered names, the `.gitignore`, the refused names and a vanished root left unmade. The Stream message's round trip. In the GUI, a local Pane takes a file manager's drop and a dragged Files row through GPUI's own events, and a TCP Device's Pane gets two files, one with a space in its name, uploaded and typed in one paste while a folder is refused, then a second drop of a taken name typed as its numbered one, and a third, its connection resyncing as it lands, aborted with nothing typed. Quoting has its own tests for POSIX and Windows paths.

> ADR 0115: files added to a message in a Chat follow these rules and go in as paths, except images, which go to the Agent as content.
