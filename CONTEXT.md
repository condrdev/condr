# Condr

Condr organizes terminal-first work across projects while recognizing agent CLI processes as optional occupants of terminals.

## Language

**Server**:
A long-lived Condr runtime that owns one or more Sessions and their Terminals. Each computer runs one Server: it always answers on a private local socket for the GUI and CLI on that machine, and on a configured TCP address as well for other Devices, as ADR 0013 describes. Closing a Client does not stop it or its work, except that quitting the GUI stops the Server on its own machine once the person has turned off "Keep terminals and Agents running after quit" there (ADR 0111). Over Direct and Peer-to-peer a Server accepts paired Devices (ADR 0011, ADR 0026); SSH Clients access it with the remote login user’s permissions (ADR 0015). Server is an engineering term: the interface never shows it, and presents a Server together with the machine it runs on as one Device.

**Autostart**:
This machine's Server starting by itself when its user logs in, or when the machine boots on Linux, so other Devices and the Companion reach it after a restart (ADR 0057). Off until turned on, and turned on only on the machine itself; the interface calls it "Start Condr at login".
_Avoid_: service install, daemon, launch at login (that would be the GUI's window)

**Supervisor**:
The small process every local Server is started through: it runs the Server, starts it again when it crashes, and ends when the Server stops on purpose (ADR 0058). An engineering term; the interface never shows it.
_Avoid_: monitor (a Pane's monitor is the thread that publishes its frames), watchdog, keeper

**Build identity**:
What one Condr binary is, as `<version>[+<12-character commit>]` (ADR 0027): the workspace version, plus the commit CI built from. `condr --version` and `condr-gui --version` (with `(nightly)` after a nightly's) and the Server's `Status` report it, `Hello` and `Welcome` exchange it, and the GUI marks a Device whose Server is another build than the window. A different protocol number is a refusal; a different build under the same protocol is only that mark.

**Update Channel**:
Which published builds the GUI's update check follows (ADR 0029): `stable`, the `v*` releases, or `nightly`, the daily build of `main`. Unset, it is the channel the running build came from; the automatic check has its own switch. A newer build on it is named on the About page; on macOS and Windows its package downloads, and Install quits Condr into its installer (ADR 0097). Condr never replaces itself.
_Avoid_: release track, update ring

**Device**:
A machine running Condr, identified by its one persistent key: `device-key` in the data directory on a computer (ADR 0025, ADR 0033), the platform's secure storage on a phone (ADR 0040). That key is the machine's identity whether its Server is being connected to or its GUI or CLI connects out, so a Device has one fingerprint and appears once in any authorized list. A computer's Device runs a Server, and Device is the interface's name for the whole machine, its Server included, so people learn one concept for both what they connect to and what connects: the sidebar lists Devices, and Connect Remote Device adds one. A phone running the Companion is a Device without a Server: it is paired like any other and appears on the Pair device page, never in the sidebar. The Device key is also this machine's Peer-to-peer endpoint, so one pairing is honored over Direct and Peer-to-peer alike (ADR 0026). A Device reaching a Server over Direct or Peer-to-peer is paired once through an Invite and listed in that Server's `authorized-clients.json` until revoked (ADR 0047); local and SSH Clients need no pairing.

**Invite**:
A one-time secret that the running Server creates for ten minutes, for `condr server invite` or Settings, independent of connection method, and keeps only in memory, so a restart drops it. Its link names the Server's Device key with it, `tcp://<id>.<invite>@host:port` or `p2p://<id>.<invite>`; scanned from its QR code, pasted into Connect Remote Device or handed over by its Pairing code, the link lets one unknown Device complete the handshake and become authorized over either transport; it is never stored by the Client.
_Avoid_: Local backend, GUI runtime

**Pairing code**:
Eight letters and digits shown as `K7QF-2M9X` beside an Invite's QR code, standing for that Invite over Direct and Peer-to-peer alike (ADR 0098). Typed into Connect Remote Device, it opens a SPAKE2 exchange that hands the new Device the Invite's link, which then pairs as a pasted one does; the code itself never crosses the network. Its first four characters are the slot Condr Cloud resolves to a Device for Peer-to-peer; Direct takes the other Device's address instead. One use spends it for both transports, and five wrong tries retire it while the link still pairs.
_Avoid_: PIN, short code, 短码

**Direct**:
A connection method (ADR 0011): the other Device dials the address the Server listens on, `[server] listen`, over TCP encrypted and authenticated with `Noise_IKpsk2`, and no third party takes part. The address is `tcp://<id>@host:port`. Identifiers keep the transport's name (`tcp://`, `--listen`, `TcpEndpoint`); the interface says Direct in every language.
_Avoid_: TCP (in the interface), LAN connection

**Peer-to-peer**:
A connection method (ADR 0026). Two Devices both behind NAT connect directly after Condr's Relay helps them hole-punch, and fall back to relayed ciphertext when the direct path cannot open. It needs only the other Device's id, with no port to open and no VPN to install. The address is `p2p://<id>`; authorization is the same `authorized-clients` model as Direct.
_Avoid_: iroh, Relay (as the name of the method)

**Direct path**:
A Peer-to-peer connection that got through to the other Device without the Relay carrying it; the other way is through a **Relay**. Which one a connection takes can change while it is up, and a Device's card and its General page say which (ADR 0113).
_Avoid_: Direct (that is the method), P2P direct, hole-punched

**Relay**:
A Condr-hosted service that helps Peer-to-peer connections hole-punch and forwards end-to-end-encrypted bytes when a direct path fails. It never sees terminal contents and keeps nothing on disk; its outage affects only Peer-to-peer, never Direct or SSH.
_Avoid_: proxy, gateway

**Condr Cloud**:
A Condr-hosted service that forwards a Server's push for an Agent that finished or needs its person to the Companion through APNs or FCM (ADR 0047). It stores which phones accept pushes from which Devices, the name each phone gives those Devices, and the phones' push tokens, and sees the notification's text but never terminal contents. It also keeps, for at most ten minutes, which Device holds a Peer-to-peer Pairing code's slot, never the code itself (ADR 0098). It has nothing to do with the Relay; its outage stops only pushes and Peer-to-peer Pairing codes.
_Avoid_: push relay, 推送中转, push server, hub

**Client**:
The GUI, the CLI or the Companion connecting to a Server to inspect or change its Sessions. The native GUI and the Companion can present several Servers; the CLI reaches one per call, its own Pane's Server by default or a saved Device named with `--device` (ADR 0022); no Client owns Terminal processes.
_Avoid_: Server, runtime owner

**Stream**:
An ordered, reliable byte stream between a Client and a Server for one forwarded connection or one file transfer (ADR 0061). A Client's Streams to one Device share a Stream connection of their own beside its terminal connection, so a transfer never waits in line with the terminal. An engineering term: the interface says forward, download and upload. It is not ADR 0004's visual stream.
_Avoid_: channel, tunnel, pipe

**Call**:
A Client's request by method, one of a domain's protobuf services, which the Server answers exactly once with the method's response or a Failure, or, for a Watch, once per update until its final answer (ADR 0104). An engineering term: the interface never says it.
_Avoid_: RPC, command, request message

**Watch**:
A Call whose method returns a stream: the Server answers with the whole of what it watches, then each change, until its final answer, a Failure or the end of the Client's cancel (ADR 0104). It ends silently with its connection, and the Client opens each again after every Bootstrap. A Chat, a group chat and the Tasks are watched. An engineering term: the interface never says it.
_Avoid_: subscription (the Session's events), stream (ADR 0061's Stream)

**Failure**:
Why a Call did not do what it asked: a stable kind for code to branch on, a message for people, and the details a kind adds (ADR 0104). The interface shows the message.
_Avoid_: error code, refusal

**Drops directory**:
`.condr/drops/` under a Workspace's Root Directory, where files dropped onto a remote Pane are uploaded before their paths go in (ADR 0096). Made with a `.gitignore` that keeps it out of Git; nothing removes what lands there.
_Avoid_: attachments, staging directory (ADR 0012's, for clipboard images)

**Forward**:
A listener on the loopback of the Client's machine for one port of one Device, each connection it accepts one Stream to the Device's own loopback (ADR 0061). It belongs to the Client process that started it, the GUI or a running `condr port forward`, and ends with it; no Server holds one. The interface calls it a forward and lists the GUI's on the Forward Ports page (ADR 0094).
_Avoid_: tunnel, port mapping

**Companion**:
Condr's iOS and Android app (ADR 0039, ADR 0040, ADR 0041): a Client, and a Device without a Server. Paired through an Invite and connected only while in the foreground and reached by pushes through Condr Cloud otherwise, it shows every paired Device's Workspaces, Agents and "Needs you"; inside a Pane it is one more window, sizing the terminal it shows. It makes, orders and closes what is a list, Workspaces, Managed Worktrees and terminals, and never the desktop's layout (ADR 0112). Companion is an engineering term: the interface names the phone by the name given at pairing.
_Avoid_: mobile client, mobile app (as a name)

**Session**:
A Server-owned working arrangement containing zero or more Workspaces, their Tabs and Pane layouts, including Pane focus. Each Client owns its View (ADR 0021). It is not an agent conversation.
_Avoid_: Agent session, conversation

**Start Page**:
The window surface shown when a Session contains no Workspaces. It lists New Workspace's three ways in, Open Project, Clone Repository and New Directory (ADR 0059), and Connect Remote Device, and links First-run setup at its foot, but is not itself a Workspace.
_Avoid_: Empty Workspace, empty Pane

**First-run setup**:
A five-step dialog over the main window, Appearance, Agents, Workspaces, Orchestration and Phone, that opens by itself once per computer, the first time its GUI finds the local Device with no Workspace, and is reopened from the Start Page, Search or the macOS app menu (ADR 0105). Every step is optional and acts on the local Device; closing it starts no Agent.
_Avoid_: Onboarding, welcome wizard, tutorial

**Settings**:
A page of the main window that covers it whole, opened by Cmd/Ctrl+, from any window and left by Back, Escape or the same keys for what the window showed (ADR 0089). Its navigation has two sections: App, this Client's pages, the same whichever Device is picked, and Device, one Device's pages under a picker that opens on this machine, hidden while that Device is not connected; the field above them finds a page, group or setting by name (ADR 0108); pages are arranged by topic rather than by which process reads a setting (ADR 0038). Client preferences apply to all its Panes; a Server preference belongs to that Server and is shared by its Clients; a machine-wide setting, the proxy first, has one value per machine that every Condr process on it reads, and is changed through that machine's Server.
_Avoid_: Preferences, options, config

**Appearance**:
The Settings page owning how the GUI chrome looks, and the `System` / `Light` / `Dark` preference on it, labeled Theme in the UI. `System` follows the operating system's appearance for as long as it stays selected. It also owns the two fonts, each a family and a size, and the Terminal Color Scheme, which apply to every Pane on every connected Server. The interface font is that of the interface and of Chats; the terminal and code font is that of terminals and of code in a block of its own (ADR 0116).
_Avoid_: dark mode, mode

**Color Scheme**:
A named Terminal palette (background, foreground, cursor, selection and the 16 ANSI colors) chosen on the Appearance page. The built-in collection is vendored from iTerm2-Color-Schemes in Alacritty's TOML layout; `Default` is Condr's own dark palette. It is independent of the `System` / `Light` / `Dark` mode.
_Avoid_: Terminal theme, palette (as a user-facing name)

**Workspace**:
A project-level container, where the code is, with a stable identity and Root Directory. A started Task holds one (ADR 0068). It owns an ordered set of Tabs. Closing it terminates its terminals but never removes files or a Git worktree checkout.
_Avoid_: Project, space

**Root Directory**:
An absolute directory on the owning Server, selected when a Workspace is created or opened, or made by the Server one level under a chosen parent for a New Directory or a Clone Repository, which then types `git clone` into the Workspace's first Pane (ADR 0059). It keeps the path it was opened at, through any symbolic link, as a shell `cd`'d through the link does: the Workspace shows and copies that path, its shells start there, and its repository's worktrees are named through it; the Server compares folders by their real path, so opening a worktree finds the Workspace already open on it however that was reached. It is the fallback cwd for new terminals and remains stable when a shell changes directory. A local Client can choose it with the native directory picker; a Client connected through Direct, Peer-to-peer or SSH types the path in the Server's filesystem namespace, starting at its home directory, while the subdirectories the Server lists under the field narrow to the name being typed and Tab or a click steps into one.
_Avoid_: Current directory, identity cwd

**View**:
Which Workspace and which Tab one Client shows. It is that Client's own state, never part of the Session or its Snapshot (ADR 0021): two Clients on one Server look at different things, and selecting a Workspace or Tab in the GUI sends nothing. `ActivateWorkspace` and `ActivateTab` are requests to every Client to show a target, arriving as the `Activated` event; the CLI's `focus` commands and `--focus` flags send them. The GUI remembers its View, its window and its sidebars across runs in its own state file (ADR 0023).
_Avoid_: Active Workspace, active Tab, selection

**Go Back / Go Forward**:
Returning to a place a window showed before, or ahead again after going back (ADR 0093): by the mouse's back and forward buttons, a three-finger swipe on macOS, or the `go-back` and `go-forward` actions. A place is a page covering the content area, or a Tab the window drew with its focused Pane; moving the focus inside a Tab changes that Tab's place, and a jump to another of its Panes adds one. Each window keeps its own places, in memory only. In Chinese, 后退 and 前进. Nothing to do with a Forward.
_Avoid_: History, navigation history, Navigate

**Tab**:
A Workspace's view, optionally named by the user: a layout that owns an arrangement of Panes, terminals and viewers alike, and its current focus (ADR 0078). A Tab with no name is labelled by its focused Pane, a viewer by its kind ("Diff", "Preview", "Git Graph"). Dragging a Tab onto another Tab's Pane puts all of it beside that Pane, and dragging the shown Tab onto its own Pane's edge puts it beside the Tab closing it would show; dragging a Pane's header onto the Tab strip, or its menu's Move to New Tab, gives it a Tab of its own. The GUI numbers open Tabs from 1 in their current Workspace order, recalculating after reordering or closing. An unnamed Tab displays only its centered number; a named Tab displays the number followed by its user-provided name. The number is derived presentation, not a stable identity or a persisted name.

`Alt+1` through `Alt+9` (`Cmd+1` through `Cmd+9` on macOS) activate the corresponding displayed Tab number in the current Workspace, unless `[client.keybindings]` gives `go-to-tab-1` through `go-to-tab-9` other keys (ADR 0063). A missing number does nothing, and 9 means the ninth Tab, not the last. These GUI shortcuts are consumed before terminal input and do not switch Tabs while a modal dialog is open.

**Pane**:
A layout leaf within a Tab: a terminal, a Chat (ADR 0115), a group chat, which holds a Chat for each Member (ADR 0120), or a viewer, the Diff Pane, the Preview Pane or Git Graph (ADR 0078). A terminal Pane may show a shell or an Agent running inside that shell, and programs in it can draw images through the kitty graphics protocol (ADR 0065). Every Pane splits, zooms, moves and takes focus as a terminal does; splitting a viewer starts a terminal in the Workspace's Root Directory, splitting a Chat one in the Chat's directory. A Workspace has at most one viewer Pane of each kind: showing another file retargets it in place, and a viewer not yet open opens in a Tab of its own. A Pane of a kind a newer Condr added shows as an Unsupported Pane. The person may name a Pane, from its Agent's row or with `condr pane rename`; the name is Session state, stands wherever the Pane's title would, and ends with the Pane (ADR 0118).
_Avoid_: Agent

**Diff Pane**:
The one viewer Pane of its kind a Workspace may have, showing one file's working-tree changes as the Server computes them (ADR 0017), against whatever the Workspace's Changes view compares with: `HEAD` or its Base Branch (ADR 0034). Its header names which. It shows the old and new file side by side or in one column, one choice for every Diff Pane this Client shows (ADR 0046). A file clicked in Git History or Git Graph shows instead as that commit changed it against its first parent; which commit is this Client's own view, kept until it shows another path's diff. Clicking a file in the Changes sidebar creates it or retargets it; it is Session state like every Pane. Its header's "Show File" opens the same file in the Preview Pane at the line last clicked in the diff. Its name starts as "Diff" and is display only.

**Preview Pane**:
The one viewer Pane of its kind a Workspace may have for a file's content, read by the Server under the Root Directory (ADR 0018). Clicking a file in the Files view creates it or retargets it; it behaves like the Diff Pane. Markdown and SVG open rendered, with Source a click away, and image files show as pictures (ADR 0037); Rendered draws the Source's text, saved or not. Source edits a text file the Server can give back byte for byte and saves it with the shortcut Save (ADR 0045): a save names the version it started from, so a file that changed on disk meanwhile asks before it is overwritten. Unsaved text is this Client's own: it is asked about before this Client's action takes it away, and at once when another Client's does. Source marks the lines its text, saved or not, changed against what the Workspace's Changes compare with, in the gutter and on the scrollbar; it only shows them (ADR 0050). Its name starts as "Preview" and is display only.

**Changes**:
One of the three views of the right sidebar: the presented Workspace's working-tree changes, index and worktree folded into one status per path (ADR 0017). It edits nothing itself; a row's context menu shares Rename, Delete and the reveal action with Files (ADR 0045). While there are changes, a row above the sections counts their files, totals their lines and holds Locate in Files for the file the Diff Pane shows, Expand All and Collapse All (ADR 0102); a file's menu has Locate in Files too. It compares against `HEAD` or against the merge base with the Workspace's Base Branch; the choice is each Client's own view per Workspace, and without a Base Branch only `HEAD` is offered (ADR 0034). The default view for a Workspace inside a repository. Each repository right under the Root shows as a node inside each section, with its branch, and so does the Root's own repository beside them, first and named after the Workspace; a Workspace whose Root is in none has no Base Branch (ADR 0073).

**Base Branch**:
The branch a Workspace's work is reviewed against (ADR 0034). For a Managed Worktree whose branch Condr made, it is the branch it started from, a remote-tracking one such as `origin/main` included, or the parent Workspace's branch at that moment when it started from `HEAD`, recorded on the Worktree Association (ADR 0083); otherwise the branch the default remote's `HEAD` names, else a local `main`, else `master`. Against it the Changes view shows everything since the merge base, committed or not, and beside it how many commits each side has that the other lacks. A Workspace on the Base Branch itself or on its upstream has none.
_Avoid_: target branch, parent branch

**Files**:
Another view of the right sidebar: the presented Workspace's directory tree under its Root Directory, one level per Server answer, unfolded by the user (ADR 0018). `.git` is hidden, dotfiles are shown, ignored entries are dimmed but listed, rows carry JetBrains file-type icons, a changed file's name takes its status colour, and a directory holding a change carries a dot. The default view for a Workspace with no repository in or right under its Root. The Server's watcher refreshes it through `WorkspaceFilesChanged`, and the sidebar's Refresh asks the Server to rescan the Workspace when the watcher missed something (ADR 0046). A file row's context menu copies its path, opens it in the "Open in" editor, or inserts its path into the Workspace's terminal. Rows and the empty area below them also create a file or folder, and rows rename within their directory and delete, permanently and after asking (ADR 0045); on a local Server they reveal the entry in the platform's file manager, or the one Settings names (ADR 0110). Locate in Files, from Changes, Git History or Git Graph, opens it on a changed file with every directory above it unfolded, and draws that row selected and scrolled into view in place of the Preview Pane's file until a row of Files is clicked (ADR 0102).

**Git History**:
The third view of the right sidebar, for a Workspace inside a repository or above several; with more than one its first row picks one (ADR 0073): the commits reachable from its `HEAD`, children before parents and otherwise newest first, without a graph, a page at a time (ADR 0046, ADR 0079). Clicking a commit lists the files it changed against its first parent in a resizable pane below the commits, with Locate in Files, Expand All and Collapse All above them (ADR 0102), and clicking it again hides them; clicking a file shows it in the Diff Pane. It reads only; a commit's menu copies its id. It follows `HEAD` on its own when an agent commits. Its header opens Git Graph.
_Avoid_: History, Log, commit list

**Git Graph**:
The viewer Pane that shows a Workspace's commits on every branch and tag as IntelliJ's log does (ADR 0079): the branch tree, the commits with their graph, ref labels, author, date and id under text, branch (`HEAD` until another is picked), user and date filters, and the selected commit's files, with Locate in Files, Expand All and Collapse All (ADR 0102), above its details. Opened from Git History's header or Search; at most one per Workspace. The Session holds only that it exists; its filters and selection are each Client's own. It only reads.
_Avoid_: Log, History Tab, Git Graph Tab

**Unsupported Pane**:
How a Client shows a Pane of a kind a newer Condr added (ADR 0078): a Pane saying it needs a newer Condr. It closes, zooms and moves like any Pane; nothing else applies to it. A Server drops such Panes from a Snapshot it restores.

**Terminal**:
The interactive command-line environment presented by a Pane. A Terminal remains useful whether or not it currently contains an Agent. Closing a Terminal, or its shell exiting, ends every process started in it except one that detached on purpose: its own session on Unix, a breakaway from the Terminal's Job on Windows (ADR 0030).

**Shell Integration**:
The small scripts Condr loads into the zsh, bash or fish a Terminal starts, Git Bash and PowerShell on Windows among them, so the shell marks each prompt, its input and each command (OSC 133) for prompt jumps and long-command notifications, reports its directory (OSC 7, or OSC 9;9 from PowerShell) and sets the cursor's shape, as Ghostty's integration does. On unless turned off under Settings › General (ADR 0055, ADR 0072, ADR 0080). A bash or a Windows PowerShell whose configured command line has arguments starts without it (ADR 0109).
_Avoid_: shell hooks, prompt hooks

**Agent**:
An agent CLI at work in a Pane: a process recognized inside a Terminal, or the one a Chat starts and drives, which stays that Chat's Agent while its process is not running (ADR 0115). It does not own or create the Pane that presents it, and the subagents it starts are its own work, not Agents. Its state (`Unknown`, `Idle`, `Working`, `Blocked`, `Done`, `Error`) comes only from the CLI itself: in a Chat from the structured protocol, in a Terminal in-band on its own PTY, by its Program Status Protocol reports, OSC 7501, once it sends one (ADR 0044), otherwise hooks Condr installed into it, delivered as OSC 777 (ADR 0014); an Agent that has not reported is `Unknown`, never guessed. A `Blocked` or `Error` Agent may carry `detail`, what it said it waits for (a tool and command, a question, a login) or why it halted, cleared with the state (ADR 0024, ADR 0044).
_Avoid_: Pane, blocked_on

**Chat**:
The conversation interface a Pane presents to one Agent, which Condr starts and drives through the CLI's structured protocol instead of a Terminal (ADR 0115). One Pane holds one Chat, a Workspace any number of them, and a Chat one Agent Conversation at a time, none before its first message; the Agent is fixed by that message and the directory when the Chat starts. The Server drives it, so it goes on with every Client closed, and the CLI keeps the conversation: Condr reads it and stores none of it. A Handover takes its Agent Conversation to a Terminal and back. A Chat's Agent is in the Agents section, "Needs you", Tasks and notifications as any other.
_Avoid_: Thread, Session, Conversation

**Handover**:
The same Agent Conversation going on in its Pane's other form, from a Terminal to a Chat or from a Chat to a Terminal, only while the Agent is idle and never in both at once (ADR 0115). The interface calls it Continue in Chat and Continue in Terminal.
_Avoid_: switch

**Switch**:
Putting a new Chat in the place of a new Terminal nobody has used, or a new Terminal in the place of a Chat nothing was said in; nothing is carried over (ADR 0115). An Agent Conversation that goes on in the other form is a Handover.
_Avoid_: convert, Handover

**Entry**:
One item of a Chat: a message, an answer, a thought, a tool call, a plan, a Request, a marker of what happened between them (compacted, interrupted, model changed), or one this build does not know, which is shown by a line of plain text and never dropped (ADR 0115).
_Avoid_: event, block

**Turn**:
What an Agent in a Chat does from a message reaching it, or from starting work on its own, until its CLI reports it idle, its background subagents included (ADR 0115). It ends completed, interrupted, failed, lost with its process, or unknown; its answer is its last answer Entry. Waiting for an answer does not end it.
_Avoid_: round, run

**Background task**:
A command, or other work that is no subagent, which an Agent in a Chat left running while it goes on or rests (ADR 0121). It is its step in the conversation, which stays open until it ends; an interrupt leaves it, and it can be stopped alone. It does not make its Agent Working.
_Avoid_: background process, job, Task (written work)

**Queued message**:
A message the Server holds for a Chat until the Agent's current Turn ends, each a Turn of its own (ADR 0115). Anyone may take it back until it is delivered. The queue pauses after an interrupt, a failed Turn, a lost process or a Server restart, until a new message or Continue. To **steer** is to send a message into the Turn under way instead.
_Avoid_: pending message, draft (a message not sent yet)

**Suggestion**:
The message an agent CLI expects its user to send next, which a Chat offers in its empty composer until another is sent (ADR 0119). The CLI makes it; Condr only shows it, and sends it only as what the person took and sent.
_Avoid_: completion (what `/` and `@` list), prediction

**Edit** (of a message):
Sending another message in the place of one in a Chat (ADR 0115): once it is sent, the Agent goes back to before the old one and what came after leaves the conversation; the files stay as they are.
_Avoid_: rewind, undo

**Fork**:
Another Agent Conversation, in a Chat of its own, that begins as an existing one up to one of its answers and leaves that one as it is (ADR 0115). It gets no worktree.
_Avoid_: branch (Git's), copy

**Request**:
What an Agent in a Chat waits for before it goes on (ADR 0115): a **permission request**, answered Allow or Deny, a question, or a **plan review**. The first answer counts, whoever gives it, the user, the `condr` command or an Agent; Condr records who and never answers by itself.
_Avoid_: Approval (the person's consent to a repository's commands), prompt

**Folder trust**:
The consent an agent CLI asks for before it uses what a folder brings, its hooks and MCP servers; the CLI keeps it (ADR 0115). A Chat starts nothing in a folder without it.
_Avoid_: Approval

**Reference**:
A file or folder of the Workspace named in a Chat's message with `@`. An **attachment** is an image or a file added to one.
_Avoid_: mention, link

**Condr Skill**:
The instructions that teach an Agent to drive Condr through the `condr` CLI, the same text `condr --skill` prints, installed by a Server into the skills folders its Agents read and kept at its own version (ADR 0105).
_Avoid_: Plugin, the npx skill

**Done**:
An Agent's state once a turn finished and it has not seen the user come back for the result (ADR 0044); its own `Idle` ends it everywhere. The Server adds one bit, shared by every Client, whether anyone looked: a `Done` that arrived while a Client had its Pane focused, or whose Pane a Client focused since, shows as `Idle` on every Client, before and after a restart of any of them (ADR 0052). Mark as Unread, in an Agent row's menu, takes that look back (ADR 0118).
_Avoid_: Finished, Completed (as states)

**Needs you**:
The list of every `Blocked` or `Error` Agent on every connected Device, with its `detail`, at the top of the GUI's sidebar and on the Companion's first screen (ADR 0024, ADR 0044). Each Client builds it from state it already holds; it is not a Server feature, and choosing a row opens the Pane without answering anything. The Agents section lists the same Agents first among all the others; "Needs you" is what stays in sight while that section is collapsed.
_Avoid_: inbox, queue

**Agents section**:
The collapsible section at the bottom of the GUI's left sidebar that lists every Agent the window's tree lists, grouped under their Workspaces or their states, the most urgent first or in the tree's order, `Blocked` and `Error` first either way, the Pinned ones in a group of their own, in a height the person drags (ADR 0067, ADR 0074, ADR 0103). A row shows the Agent's title and, while it wants something or works, its state, with its `detail` below while it has one; choosing a row selects its Pane, as a row of "Needs you" does, and `next-agent` / `previous-agent` step through the same order. It adds to the Workspace tree and replaces none of it.
_Avoid_: Agents panel, Agents view, dashboard

**Pinned**:
A Workspace or an Agent the person keeps at the top of the sidebar (ADR 0103), as Session state every Client shares. A Device's pinned Workspaces come first in its order, each marked with a pin; a pinned Agent sits in the Agents section's Pinned group, right after the groups holding a `Blocked` or `Error` Agent. An Agent's pin belongs to its Pane, so it outlasts the Agent and ends with the Pane. Pin and Unpin are in a row's menu, an Agent's beside Rename, Mark as Unread and Close (ADR 0118), and a drag across the pinned Workspaces' edge pins or unpins. Not a Pairing code.
_Avoid_: favourite, star, sticky, 固定

**Tasks mode**:
The main window's view of every Agent on every connected Device, a page as Forward Ports and Experts are, which the Tasks row near the top of the left sidebar or `toggle-tasks` opens and closes (ADR 0068, ADR 0092). Its columns, To do, Needs you, Done, Working and Idle, are derived from state and never dragged between; it shows as a Board, in cards or compact rows, or as a Table, narrowed to one Device or one Workspace with its worktrees. A selected card opens its Agent's Pane alone in the interaction area beside the cards, without changing the window's View; only Tasks' own cards, keys and `next-agent` select one, and anything chosen in the sidebar, Search or a notification shows in Tasks' place, as over any page. It covers the content area as the Forward Ports page does, beside the left sidebar, or opens in the Tasks window, a window of its own without a sidebar, beside the main window (ADR 0069).
_Avoid_: Overview, Board (one of its layouts), dashboard, Agents view

**Task**:
A piece of work the person wrote down, which an Agent does once it is started (ADR 0068). It lives on one Device's Server; a started Task holds one Workspace, and every Agent in that Workspace works on it and carries its title, unless the person named that Agent (ADR 0118). Its status follows from whether it holds a Workspace and whether it is archived; nothing stores "in progress".
_Avoid_: issue, ticket, job

**To do**:
Tasks mode's column, and group, of Tasks not started, first in its order; a Task returns to it when its Workspace closes, keeping where it was last worked.

**Archive**:
Ending a Task, finished or dropped, which can be undone with Restore (ADR 0068). Archiving a started Task can close its Workspace and remove its Managed Worktree, and asks first.
_Avoid_: Close (which ends a Workspace's terminals), Done and 完成 (an Agent's state)

**Team**:
A named set of Roles kept on a Device's Server, exactly one of them the Leader, and how many Members a group chat may have (ADR 0082). It is kept and edited on the Experts page or with `condr team set`, and started as a group chat.
_Avoid_: crew, squad, preset, and "team" for several people sharing a Server

**Role**:
What a Member of a Team can be: a name, an Agent that has a Chat, the model, effort and permission mode its Chat starts with, a description the other Members read, and a prompt its own Members read (ADR 0082, ADR 0120).

**Group chat**:
A Team at work in one Workspace: a Pane that holds its Members' Chats and what was said between them and the person, with a copy of the Team as it was at the start (ADR 0120). A Workspace may have any number. It has no end but the closing of its Pane, which deletes what was said in it.
_Avoid_: Team run, room, channel

**Member**:
One Agent's place in a group chat: a name such as `dev` or `dev-2`, a Role and a Chat of its own, whose Pane is the group chat's and not the Tab's (ADR 0120). The person is none, nor is an Agent that writes in it from outside.

**Leader**:
The one Role, and its Member, that a message naming nobody goes to (ADR 0120). Everything else any Member or person can do as well.

**Requester**:
The Pane whose Agent opened a group chat, if one did: it is sent what is answered to it, and is no Member (ADR 0120).

**Wake**:
To give a Member a message, which begins a Turn in its Chat (ADR 0120). Whom a message does not name is not woken, and is given what was said with the next message it is.

**Experts**:
The page under the Tasks row in the main window's sidebar where a Device's Teams are kept and started (ADR 0082): their cards above the templates, a Team read-only with Start, and its form.
_Avoid_: Teams page

**Forward Ports**:
The page where the GUI's Forwards are made, shown as cards and stopped (ADR 0061, ADR 0094), opened and closed by its row near the top of the sidebar, in the main window and a remote Device's or its Workspace's, or `toggle-ports`. It shows the Forwards of the window's remote Devices, narrowed to one from its toolbar.
_Avoid_: Ports page, Ports

**Search**:
The GUI's one overlay for running a window action or going to a place by typing part of its name, opened by pressing Shift twice or from the Search row at the top of every window's sidebar (ADR 0064, ADR 0091). Its pages are All, Actions and Go to: Actions lists every window action with its current key, greyed where it cannot run in that window; Go to lists every connected Device and its Workspaces, Tabs and Agents, the most urgent Agents first. It searches names, never terminal output or file contents, and is the Client's own: nothing is sent until a choice is made. A Pane's own search of its scrollback is Find (查找).
_Avoid_: Command Palette, 命令面板, Search Everywhere, quick open, palette (alone, that word is the Color Scheme's)

**Agent Conversation**:
A conversation owned and stored by a native Agent CLI, identified by that CLI’s session ID. A Pane retains a reference to its running Agent Conversation so a replacement Server can reopen it, and on one Device it is open in at most one Pane, as a Terminal or as a Chat. Past conversations lists the ones the CLIs have recorded (ADR 0115).
_Avoid_: Session, process snapshot

**Managed Worktree**:
A linked Git worktree created by Condr and explicitly associated with its parent repository Workspace. Only a Managed Worktree is eligible for the separate Remove Worktree action; opening an existing directory never grants deletion authority. Removal names the files with changes it would lose and goes past them only when the person says so, runs its repository's teardown first, and deletes the branch only when asked, a merged one by default (ADR 0085). Its branch is checked out as it is when it exists, else made from a start point the person picks, a remote branch fetched first with their own `git fetch`, from the remote branch of that name, which it tracks, or from the parent's `HEAD`; where it started is recorded as its Base Branch (ADR 0034, ADR 0083). Before its Workspace opens it gets the ignored files its repository's `.worktreeinclude` names, and before an Agent starts in it, the setup its repository's `condr.toml` declares, once the person approved it (ADR 0084); both files are read from the repository's working tree as they are, which Repository Settings edits (ADR 0086). By default it lives in `<repo>.worktrees/<branch>` beside the repository, or where `[server] worktree_root` says: absolute or `~` paths group by repository, relative paths resolve against the repository (ADR 0002); the New Worktree dialog names its folder and where it goes, remembered per repository, and whether the files come and the setup runs (ADR 0087).
_Avoid_: Git Workspace, any detected worktree

**Approval**:
The person's consent to the commands a repository's `condr.toml` declares, a worktree's setup and teardown together or one Run Configuration, kept by the Server for exactly that text in that repository; a changed command asks again (ADR 0084). Saving them in Repository Settings or the Run Configurations dialog gives it (ADR 0086, ADR 0088), and so does ticking Run setup in the New Worktree dialog (ADR 0087).
_Avoid_: trust (the CLI's `--trust` gives one), permission (an Agent's)

**Repository Settings**:
The Settings page, Workspaces, that edits what a repository's own files declare for its worktrees: the ignored files to copy (`.worktreeinclude`), the setup and the teardown (`condr.toml`'s `[worktree]`), and its run configurations (ADR 0088). It lists each open Workspace on the selected Device whose Root is a repository's, and a row opens that repository's editor, with Cancel and Save under it; leaving the editor with an edit asks to save first. A Workspace's menu, Open Settings, opens its repository's editor, a worktree's its parent's (ADR 0086).
_Avoid_: project settings, worktree config

**Run Configuration**:
A named command of a repository's `condr.toml` `[run]`, picked and run from the Run widget in the title bar, each run in a Tab of its own named after it, which runs it again once its command ended; while it runs, running it again stops it first unless it allows multiple instances (ADR 0084, ADR 0088). The Run Configurations dialog and Repository Settings edit them with one editor.
_Avoid_: Run Command, script, task (a Task is written work)

**Session Snapshot**:
A durable description of Session structure and references to Agent Conversations, including an empty Session, used to rebuild the arrangement after a Server restart. It contains neither terminal history nor live processes nor conversation contents; those contents remain owned by the native CLI.
_Avoid_: Backup, process snapshot

## In the other languages

Condr's interface, on the desktop and the phone, keeps its own concepts in English in every language, as condr.dev does, and translates the rest (ADR 0066, ADR 0114). `zh-TW` is Taiwan's wording and serves all of Traditional Chinese. On the phone, the computer it is paired with is 电脑, 電腦 and PC.

| English | zh-CN | zh-TW | ja |
|---|---|---|---|
| Workspace, Tab, Pane, Session, Server, Agent, Worktree, Managed Worktree, Diff Pane, Preview Pane, Git Graph, Needs you, Direct, Peer-to-peer, Task, Tasks, To do, Team, Role, Leader, Experts, Forward Ports | unchanged | unchanged | unchanged |
| Unknown, Idle, Working, Blocked, Done, Error (Agent states), Bell | unchanged | unchanged | unchanged |
| What a step of a Chat does: Thought, Run, Read, Edit, Search, Fetch, Subagent, To-dos, "Ran 3 commands · Read 2 files" | unchanged | unchanged | unchanged |
| Condr, Condr Cloud, Condr Skill, Companion, Shell, agent CLI and editor names, `Local` (this machine's Device name) | unchanged | unchanged | unchanged |
| Device | 设备 | 裝置 | デバイス |
| Pair device | 配对设备 | 配對裝置 | デバイスをペアリング |
| Client | 客户端 | 用戶端 | クライアント |
| Agent Conversation | Agent 会话 | Agent 對話 | Agentの会話 |
| Chat | 对话 | 聊天 | チャット |
| Group chat | 群聊 | 群組聊天 | グループチャット |
| Member | 成员 | 成員 | メンバー |
| Turn | 一轮 | 一輪 | ターン |
| Permission request, Allow, Deny | 权限请求、允许、拒绝 | 權限請求、允許、拒絕 | 許可リクエスト、許可、拒否 |
| Plan review | 计划确认 | 計畫確認 | プランの確認 |
| Switch to Chat, Switch to Terminal (a Switch) | 切换到对话、切换到终端 | 切換到聊天、切換到終端機 | チャットに切り替え、ターミナルに切り替え |
| Continue in Chat, Continue in Terminal (a Handover) | 使用对话继续会话、使用终端继续会话 | 使用聊天繼續對話、使用終端機繼續對話 | チャットで会話を続ける、ターミナルで会話を続ける |
| Background task, Subagent (in the list of those at work) | 后台任务、子 Agent | 背景任務、子 Agent | バックグラウンドタスク、サブAgent |
| Suggestion | 建议 | 建議 | 提案 |
| Edit (of a message), Fork | 编辑、分叉 | 編輯、分叉 | 編集、分岐 |
| Past conversations | 以前的会话 | 過去的對話 | 過去の会話 |
| Session Snapshot | Session 快照 | Session 快照 | Sessionスナップショット |
| Invite | 邀请 | 邀請 | 招待 |
| Pairing code | 配对码 | 配對碼 | ペアリングコード |
| QR code | 二维码 | QR Code | QRコード |
| Relay | 中继 | 中繼 | リレー |
| Direct path | 直连 | 直接連線 | 直接接続 |
| Latency | 延迟 | 延遲 | 遅延 |
| Forward | 端口转发 | 轉送 | 転送 |
| Settings | 设置 | 設定 | 設定 |
| Appearance | 外观 | 外觀 | 外観 |
| Color Scheme | 配色方案 | 配色 | 配色 |
| Search | 搜索 | 搜尋 | 検索 |
| Find (a Pane's) | 查找 | 尋找 | 検索 |
| Start Page | 起始页 | 起始頁 | スタートページ |
| First-run setup | 首次设置 | 初次設定 | 初回設定 |
| Terminal | 终端 | 終端機 | ターミナル |
| Shell Integration | Shell 集成 | Shell 整合 | シェル統合 |
| Root Directory | 根目录 | 根目錄 | ルートディレクトリ |
| Base Branch | 基准分支 | 基準分支 | ベースブランチ |
| Repository Settings, Open Settings | 仓库设置、打开设置 | 儲存庫設定、開啟設定 | リポジトリ設定、設定を開く |
| Run Configuration, Run, Stop | 运行配置、运行、停止 | 執行設定、執行、停止 | 実行構成、実行、停止 |
| Changes, Files, Git History | 变更、文件、Git 历史 | 變更、檔案、Git 歷史 | 変更、ファイル、Git履歴 |
| Start Condr at login (Autostart) | 登录时启动 Condr | 登入時啟動 Condr | ログイン時にCondrを起動 |
| Update Channel | 更新通道 | 更新頻道 | アップデートチャンネル |
| View | 视图 | 檢視 | 表示 |
