# A Team Starts a Leader That Brings In Members and Messages Them

Status: accepted 2026-12-01, after a survey of agent CLIs, orchestrators and "expert team" products the same day. Builds on ADR 0068, whose Task a Team's Agents work on when its Workspace holds one, whose task file a Brief points to, whose `StartTask` steps starting an Agent follows, and whose `server.sqlite` takes the Team tables; ADR 0078, whose viewer Panes gain the Team log; ADR 0041, whose `WatchTerminals` the Team log's subscription follows; ADR 0035, whose fully supported Agents a Role names; ADR 0044 and 0014, whose reported states decide when a message is delivered; ADR 0061, whose Ports page the Experts page covers the content area as; and ADR 0020 and 0066, whose error and interface-text rules it follows. Keeps the roadmap's line that Condr runs no conversation or tool loop of its own.

> ADR 0120 replaces the Team run with a group chat, whose Members are Chats in one Pane, and with it the Team log, the Brief, how a message is delivered and how a run ends. What stands here is the Team with its Roles, its place in `server.sqlite` and on the wire, and the Experts page. A Role also keeps what its Members' Chats start with, and its Agent is one that has a Chat.

Several Agents on one piece of work is common: one writes and another reviews, or one splits the work and others each take a part. What costs the person most is not starting them but carrying results between them: reading one Agent's answer and pasting it into another. Every agent CLI that has teams spawns only its own kind (Claude Code's agent teams, Codex's subagents, Copilot's `/fleet`), so a writer from one vendor and a reviewer from another is something only a host of several CLIs can offer. Condr keeps a Team's Roles, starts its Leader, lets the Leader bring in Members by Role, and carries messages between them by typing each into its recipient when it is at its prompt. How the work is split, and when, is decided by the Leader Agent through the `condr` CLI it already has.

Terms:

- A **Team** is a named set of Roles kept on a Device's Server, one of them its Leader. _Avoid_: crew, squad, preset, and "team" for several people sharing a Server, which the roadmap now calls multi-person use.
- A **Role** is what a Member can be: a name, a fully supported Agent, a description the Leader reads, and a prompt the Member reads. A Team defines Roles, not how many Members each has.
- The **Leader** is the one Role a Team run starts with, and the Member of it, which brings in the others.
- A **Team run** is a Team at work in one Workspace: a copy of the Team taken when it started, its Members, and its Team log. _Avoid_: instance, session (a Session is the Server's).
- A **Member** is one Agent's place in a Team run: a name such as `dev-2`, a Role and a Pane. A Member is a Pane, not an Agent: an Agent started again in its Pane is the same Member.
- The **requester** is the Pane a Team run was started from, when an Agent started it. It is not a Member; it can receive messages.
- The **user** is the person, as a Team run names them: whatever comes from outside any Pane, the Experts page's Start among it. A run the user starts has no requester: they talk to the Leader in its Pane.
- A **Brief** is the file a Member's Agent reads first.
- The **Team log** is every message of a Team run, and the viewer Pane that shows it.
- **Experts** is the page where a Device's Teams are kept and started. The interface calls it Experts.

By ADR 0066, Experts, Team, Role and Leader keep their English names in the Chinese interface, as Tasks and Task do; the actions translate.

## Prior art

Surveyed 2026-12-01 from documentation, changelogs and issues.

- **Agent CLIs.** Each has role files, Markdown or TOML with a name, a description, a prompt and often a model, at project and user scope (`.claude/agents/`, `.codex/agents/`, `.opencode/agents/`, `.gemini/agents/`, `.github/agents/`, `.cursor/agents/`), and several read Claude's. None keeps a team: Claude Code's agent teams, still experimental, have a lead form the team from a prompt and say not to pre-author its configuration. Only Claude Code lets members talk to each other, through a mailbox and a shared task list; everyone else reports to the parent. None spawns another vendor's CLI. Claude Code shows teammates as panes only in tmux or iTerm2, by driving their commands; other terminals ask for a pane backend and fake a `tmux` meanwhile.
- **Orchestrators.** Conductor, Paradev, Paseo, herdr, Warp and T3 Code give an Agent tools to start others, send to them, wait and read, and leave the coordinating to it. Paseo is the closest: profiles with "when to use" notes that an orchestrating Agent reads to pick one. Saved setups are per Agent nearly everywhere; Warp's Factories, YAML in its cloud, are the one saved team with roles. Several Agents on one worktree are tabs, with a warning and no locking.
- **"Expert team" products.** WorkBuddy keeps experts and teams in a sidebar entry of their own, with a marketplace; a team is a lead and members, all traffic through the lead. Qoder's Experts mode has a fixed lead plan the work, then experts run in parallel, each shown as a card. CodeBuddy's agent teams mirror Claude Code's. Users praise depth and complain of several times the cost, Agents not called when expected, and fix loops.

What this shows: coordination belongs to an Agent; the host's part is starting, messaging and showing; mixing vendors is open; and cost needs a bound.

## What a Team holds

An id, a UUIDv7 its Server gives it; a name, unique on its Device; a description; `max_members`, how many Members a Team run may have at once, the Leader included, 1 to 16, 8 by default; and one to eight Roles, exactly one of them the Leader.

A Role holds a name, unique within its Team, a lowercase letter then lowercase letters, digits and `-`, at most 32 bytes, not ending in `-` and digits, and none of `leader`, `requester` and `user`, since Member names are built from it; an Agent, by its `AgentSpec` id, among the fully supported ones; a description of one or two sentences saying when to use it, which the Leader reads; and a prompt, plain text of at most 64 KiB, which only its Members read.

## Where Teams live

On each Device's Server, in `server.sqlite` (ADR 0068): a `teams` table and a `team_runs` table, added by a new refinery migration, each row one protobuf record (ADR 0028), the Team with its Roles, or the run with its Members, queues and Team log. A Team's name is unique on its Device by the Server's rule, not the table's, since a batch replacing two rows may pass through a moment where they share one. The store's writer, which wrote the Tasks and the approvals (ADR 0084), writes every row the Server keeps there off its lock, Teams' too. A Team has to live where the CLI that starts it runs, and an Agent on a remote Device reaches only that Device's Server; which Agents are installed differs between Devices as well. It sits behind the `store` cargo feature, with the Tasks and the approvals; the GUI's builds leave it off.

**On the wire**, one request, `TeamRequest`, answered with `TeamReply`, carries every command the CLI has below. Teams are in no Bootstrap and no event and need no Client hint: the Experts page asks for a Device's Teams when it shows that Device. `list` returns Teams without their prompts; `get` adds them; `set` creates or replaces one whole, and the last save wins. A Server that predates Teams answers `UNSUPPORTED_REQUEST`, which the Experts page shows on that Device and the CLI turns into `feature_unavailable`.

## A Team run

A Team run has an id, a UUIDv7; its Workspace; the Task that Workspace held when it started, or none; its requester, or none; the copy of its Team taken at the start, so editing or deleting the Team changes no run; its Members; and its Team log. A Workspace has at most one Team run going at a time, and a Member cannot start one, so runs do not nest.

Members are kept in the run's own records, Member name to Pane id; no Pane, Session Snapshot or layout message changes. A Pane keeps its id across a Server restart, so the records hold; a Pane that closes leaves its run, and on starting the Server drops Members whose Panes did not come back.

**Which run a command means**: `--run <id>` when given, else `--workspace <id>`'s run, else the run the calling Pane is a Member of, else the run of the calling Pane's Workspace; `--run` and `--workspace` exclude each other.

## Starting a Team run

`condr team start <team> [<text> | --message-file <path|->] [--workspace <id>]`, in the calling Pane's Workspace by default; outside a Pane, `--workspace` is required. It is refused when that Workspace has a Team run going, when the caller is a Member, and when the Leader's Agent is not on the Device's PATH. Run from a Pane, that Pane is the requester and the text is its message to the Leader. From outside any Pane, the Experts page's Start among them, the user starts it: the run has no requester, since the user talks to the Leader in its Pane, and the text is the user's message.

The Server, following `StartTask`'s steps (ADR 0068):

1. Opens a new Tab in the Workspace, named after the Team, with the Leader's Pane and the Team log beside it.
2. Writes the Leader's Brief to `team-runs/<run id>/<Leader's Member name>.md` in its data directory: the Task's title and the path of its task file, when the Workspace holds a Task; the requester's Pane and Agent and its message, or, in a run the user started, that they talk to the Leader in its Pane, that the run has no `requester`, and their message; every Role as `name · Agent · description`; `max_members`; and the commands below with what they do, `requester` among the recipients only in a run that has one, including that Members share the Workspace's files and each should be given its own.
3. Waits for the shell, then types the Leader's Agent command with the prompt "Read ‹Brief› first: it says your task, your team and your role.", through `AgentSpec`'s initial-prompt argument, refusing a Brief path a `.cmd` shim would misread, as ADR 0068 does.

Typing the command is the commit point: a failure before it closes the Tab, unless that would close the Workspace with it, as when the person closed their own Tabs meanwhile, removes the run's directory with its Brief and records no run; after it nothing is undone. The answer is the run's id, its Tab, and the Leader's Member name and Pane. The Leader's Member name is its Role's name with `-1`, and `leader` always names it.

## Members

`condr team member add <role> [<text> | --message-file <path|->]` brings in a Member of that Role, the text being its assignment. The Leader's Pane may call it, and so may the person, from a Pane that is no Member's or from outside Condr; any other Member is refused, so only the Leader spreads work. It is refused for the Leader's Role, at `max_members`, and when the Role's Agent is not on the PATH.

- **Its name** is the Role's name and the next number for that Role in this run, `dev-1`, `dev-2`, never reused within the run.
- **Its place.** It splits the largest terminal Pane of the run's last Tab with fewer than six terminal Panes, along that Pane's longer side; when every such Tab is full, a new Tab, named after the Team with `· 2`, `· 3`. Nothing already placed moves.
- **Its Brief**, `team-runs/<run id>/<name>.md`: the Task's path, as the Leader's has it; the Leader and the requester; its name and its Role's prompt; the assignment; and how to report, `condr team send leader …`.
- **Its start** is the Leader's: Brief, shell, command, the same commit point and the same answer, its name and Pane. A failure before the commit point closes the Pane or Tab it opened, unless that would close the Workspace, and removes its Brief; the run's directory stays with the run.

`condr team member remove <member>` closes the Member's Pane, which ends the programs it started; the same callers as `add`, and not the Leader.

**Agents that report nothing.** A message is delivered only when its recipient's Agent is reported at its prompt (below), so an Agent that has neither its hooks installed nor the Program Status Protocol (ADR 0044) never receives one. `team start` and `member add` answer with a warning when the Agent's hooks are not installed; `team status` shows each Member's state.

## Messages

`condr team send <to> [<text> | --message-file <path|->]` puts a message in the run's Team log and queues it for `<to>`: a Member's name; a Role's name, for every Member of that Role at that moment; `leader`; or `requester`. A name the run does not have is refused at once. It returns when queued: there is no waiting for an answer, which is the recipient's own `send` back. The sender is the calling Pane's Member name, `requester`, or the Pane's id; from outside any Pane, the GUI or a CLI there, it is `user`, which a prompt reads as "the user". A message is at most 1 MiB with no terminal control characters, as `agent prompt` takes.

**Delivery**, per recipient, in order:

- When the recipient's Agent is at its prompt (`Idle`, `Done` or `Error`, as `agent prompt` has it), every message queued for it is typed in at once, as one prompt: a line per message, `[team · from dev-1 (Pane 13)]` and its text. A message over 4 KiB is written to `team-runs/<run id>/messages/<n>.md` and its line gives that path instead.
- While the Agent is `Working` or `Blocked`, messages wait; when it reaches its prompt they go.
- While its Pane has no Agent, they wait for one to start there and reach its prompt.
- When its Pane closes, they are marked undelivered in the Team log and dropped.

Typing is `agent prompt`'s: a paste and Enter, with the same check that the Agent is still the one running.

## The Team log

Every message, with its time, sender, recipients, when it was delivered or that it was not, and the run's start, Members joining and leaving, and end. `condr team log` prints it as JSON.

**The viewer.** A viewer Pane of a new kind, Team log (ADR 0078, `team_log` in `PaneSnapshot`, which an older build shows as Unsupported), one per Workspace, showing the Workspace's Team run going or its last one, read as a group chat: the Team's avatar, name, whether it is running and when it started; a chip per Member with its Agent, state and queued count, its Role on hover, that goes to its Pane; then the messages, newest at the bottom, each under its sender's Agent mark and name, the user's under a person's mark and You, its recipient an @ at its start as the sender wrote it, a tick, clock or warning by its time for how delivery went with each recipient's on hover, its text folded past a few lines, and a line down the side of the user's own. The run's start and end are rules across the log, and Members joining and leaving quiet lines; a Pane's number is not shown, the chip being the way to it. The Server sends a Workspace's Team log only to a connection that asks for it, `WatchTeamLog { workspaces }`, as `WatchTerminals` does for terminal frames (ADR 0041): the GUI watches every Workspace of the Device that has a Team log viewer, again after every Bootstrap, and each watch answers with the whole log, every later change following as it happens. `condr pane list` names the viewer `team-log`.

**Kept** with the run's records in `server.sqlite` and its files under `team-runs/<run id>/`, until its Task is archived or deleted, or, with no Task, until its Workspace closes.

## Ending

`condr team stop [--close-members]`, by the Leader or the person, ends the Team run: nothing more is delivered, waiting messages are marked undelivered, and its Panes stay, their Agents ordinary ones; `--close-members` closes the Members' Panes too, never the Leader's. When the Leader's Pane closes, the run ends as `stop` ends it. When the Leader's Agent exits and its Pane stays, the run goes on: messages for `leader` wait, and an Agent started again in that Pane is the Leader.

## The Experts page

A row **Experts** in the left sidebar under Tasks, and an Experts icon under the Tasks icon while the sidebar is collapsed to its avatars. It shows the Experts page over the content area as the Ports page does (ADR 0061), a `ContentPage::Experts`, left by choosing a place in the sidebar or its ✕; only the main window has it. A `toggle-experts` action, without a default key, enters and leaves it, and the Command Palette lists it. Its three states, the cards, a Team and its form, live in the page: none of them is a place of ADR 0093's Go Back, as Settings' sections are not.

As WorkBuddy's expert centre has it, the page opens on cards, a card shows its Team read-only with the action that uses it, and editing is a step of its own:

```
┌ Experts   MacBook ▾ ─────────────────────────────── [+ New team]  ✕ ┐
│ Your Teams                                                          │
│ ┌ 全栈小队 ───────────────┐ ┌ review ────────────────┐               │
│ │ 一个领队拆分任务……       │ │                        │               │
│ │ ✳ lead ♛  ◎ dev          │ │ ✳ reviewer ♛           │               │
│ │ ✳ review  ◎ test         │ │                        │               │
│ │          [⋯] [▶ Start]   │ │      [⋯] [▶ Start]     │               │
│ └──────────────────────────┘ └────────────────────────┘               │
│ Templates                                                           │
│ ┌ Full stack ─────────────┐                                         │
│ │ …          [Use template]│                                         │
│ └──────────────────────────┘                                         │
└─────────────────────────────────────────────────────────────────────┘

┌ ← 全栈小队 ─────────────────────────────── [▶ Start]  [Edit] [⋯]  ✕ ┐
│ 一个领队拆分任务，开发负责实现，审查和测试负责把关                  │
│ ┌ ✳ lead  Claude Code ───────────────────────────────── ♛ Leader ┐ │
│ │ 拆分任务，拉入其他成员，汇总他们的结果                          │ │
│ │ Prompt: 你是这个 Team 的领队……                    [Show all]    │ │
│ └─────────────────────────────────────────────────────────────────┘ │
│ The Leader brings these in as the work needs, at most 8 at once     │
│ ┌ ◎ dev  Codex ──────────────┐ ┌ ✳ review  Claude Code ──────────┐ │
│ │ 实现一个边界清楚的改动      │ │ 审查改动，不动代码               │ │
│ └─────────────────────────────┘ └──────────────────────────────────┘ │
└─────────────────────────────────────────────────────────────────────┘
```

- **The Device**, chosen in the toolbar over the cards, defaults to this machine's; the menu shows only while the window has more than one Device. Each Device in it carries ADR 0020's mark, a disconnected one cannot be chosen, and one whose Server predates Teams is greyed with "Update this Device's Server to keep Teams", which the page also says in place of the cards.
- **The cards** are the Device's Teams, then under **Templates** the one template Condr offers, Full stack: a lead on Claude Code who splits the work, and dev, review and test Roles it brings in, the writers on Codex and the checkers on Claude Code, so that a writer is checked by another vendor's Agent. A card shows the name, two lines of the description and each Role's Agent mark and name, the Leader first with a crown; a Team's card has Start and a ⋯ with Edit and Delete, the template's has Use template. With no Team the section says to make one or to start from a template. **New team** opens a blank Team's form, its one Role the Leader; a new Role, and that Leader, start on the first Agent the menu offers that the Device has installed.
- **A Team**, which a card shows, is fetched whole and read-only: its description, the Leader's card, then "the Leader brings these in as the work needs, at most N at once" over the other Roles in two columns. A Role's card has its Agent, its description and its prompt folded to three lines, with Show all. The toolbar has Start, Edit and a ⋯ with Delete; the template's has Use template, which opens a new Team's form filled from it and keeps nothing until Save.
- **The form**, which Edit, New team and Use template open in the Team's place: Name, Description, Max members with a stepper, and the Roles, the Leader first, each with its name, its Agent among every fully supported Agent (one not on the Device's PATH marked "not installed"), a Leader mark, a ⋯ with Make Leader and Remove, its Description and Prompt. Make Leader moves that Role first; removing the Leader makes the first Role the Leader. Add role sits under them. Validation sits under each field (ADR 0020). Cancel and **Save** stay under the form; nothing is kept until Save, which has no shortcut, as the Task form's has none, and which shows the Team as kept. Cancel with changes asks "Discard the changes to ‘…’?", and back to the cards or another Device with changes asks Save, Discard or Cancel; leaving the page keeps the form as it is. **Delete** asks "Delete ‘…’? This can't be undone." and touches no Team run.
- **Start** opens a dialog: the Workspace, among the Device's, the one the main window shows when it is on that Device, and What to do, which may stay empty, the Leader then working from its Brief and the Task its Workspace holds. Start sends `team start` with that Workspace from outside any Pane, so the user starts the run, and keeps the dialog until the Server answers: a refusal, such as a Team run already going there, sits under the Workspace; a start closes it and shows the new Tab's Leader, and each warning of the answer, such as missing hooks, is a toast. Start is only on a Team as kept, so it never starts edits not saved.
- **Another Client's change** shows the next time the list is fetched; a Save over it wins, and a card whose Team another Client deleted takes the page back to the cards.

The page keeps Teams and starts them; it shows no run, which the Team log viewer beside its Leader does.

## The CLI

`condr team` follows the other groups: JSON results, `.error.code` and `.error.message` on failure, `--device` before the group.

```
condr team list
condr team get <team>                        # JSON with every Role and prompt
condr team set --file <path|->               # create or replace from get's JSON
condr team delete <team>
condr team start <team> [<text> | --message-file <path|->] [--workspace <id>]
condr team status                            [--run <id> | --workspace <id>]
condr team member add <role> [<text> | --message-file <path|->]   [--run … | --workspace …]
condr team member remove <member>            [--run … | --workspace …]
condr team send <to> [<text> | --message-file <path|->]           [--run … | --workspace …]
condr team log                               [--run … | --workspace …]
condr team stop [--close-members]            [--run … | --workspace …]
```

`status` gives the run's id, Team, Task, requester and its Members with their Roles, Panes, Agent states and queued counts. The skill's table gains a `team` row; the Briefs carry the rest.

## Considered

- **Coordination in Condr**, a plan step, a pipeline or a router. Rejected: Condr runs no conversation; the Leader is an Agent and decides.
- **Leaning on the CLIs' own teams**, such as hosting Claude Code's teammates as Panes through a fake `tmux`. Rejected: each vendor's mechanism is its own, undocumented where it touches the terminal, and changes between versions; it would never mix vendors.
- **Saved Agents only**, Paseo's profiles, with teams formed per task. Rejected for Teams the person defines whole, each Role's description standing in for Paseo's "when to use".
- **Every Member started at once**, and no Leader in Condr, the Roles' prompts deciding who leads. Replaced by a Leader that brings in Members by Role, as many of each as the work needs within `max_members`.
- **Each Member's Role on the Pane**, a field of the Pane in the Session. Rejected: the run's own records route as well, and no Pane, Snapshot or layout message has to change.
- **A shared task list**, as Claude Code, Qoder and Copilot's `/fleet` have. Not now: messages carry results, and a list inside a Task would be a second kind of task. Added if Leaders fail to keep their Members' work apart through messages alone.
- **An MCP server** for sending. Rejected: each Agent registers MCP servers its own way, while `condr` is already on every Pane's PATH.
- **`send --wait`**, blocking until an answer. Rejected: Agents time out their commands within minutes; an answer is a message back, delivered when the sender is at its prompt.
- **A run without an id**, found by its Workspace alone. Rejected by the person: the id is in every answer and every command takes `--run`, so more than one run per Workspace later changes no command.
- **Each Member in a worktree of its own.** Rejected: a Task holds one Workspace (ADR 0068), and the Leader would have to merge branches. Members share the files and the Brief says to divide them.
- **Teams on the GUI's machine, or in the repository.** Rejected: an Agent on a remote Device reaches only that Device's Server; files in the repository are a second source to show read-only. Worth revisiting once Teams are shared between people.

## Not in this decision

Starting a Team from a Task, in Start's picker or with `task start --team`; quieter notifications for a Team run's Members; holding a message while the person is typing in its recipient; a Member's Role on its card or Pane header; a Member bringing in others; per-Role Agent arguments, a model for instance; Teams shared or copied to another Device, and templates beyond Full stack; a Team written by an Agent the person talks to, as WorkBuddy's are; the user beyond starting a run: a GUI to send a message, and `send user` for a Member to reach the user in any run; the Companion's view of Teams.

Consequences:

- **A message can land in the person's typing.** Delivery types into the recipient whenever its Agent is at its prompt, after anything left half-typed there.
- **Every Member notifies as an Agent does**, each `Done` and `Blocked` its own.
- **Approvals.** In most Agents a Leader's every `condr` asks for approval and shows `Blocked` until the person allows `condr` in that Agent's own settings; the documentation gives Claude Code's rule and points to each Agent's own approval settings.
- **Briefs and long messages must be readable without approval**, as ADR 0068's task file must; its per-Agent check, not yet done, covers `team-runs/`.
- **Shared files.** Members writing the same file at once overwrite each other; the Brief asks the Leader to divide the work.
- **Cost** is bounded only by `max_members` and the Leader's judgement.
- **The roadmap's "团队协作"** becomes "多人协作", so that Team means only this.

Tests:

- **Server**: the Team store creates, replaces, lists and deletes, with each field's rules; the migration recorded. A run: starting and its Brief, refused with one going, from a Member, and with a missing Agent; the commit point and the undo before it; `member add` from the Leader, the person and a Member (refused), at `max_members`, names never reused, the placement filling a Tab to six terminals and opening the next; `remove`; which run each command means; `send` to a name, a Role, `leader` and `requester`, an unknown name refused, the sender from outside any Pane `user` and how a prompt reads it, the Briefs of a run with no requester, delivery at the prompt, several waiting delivered as one prompt, a long message through a file, waiting through `Working`, `Blocked` and an Agent-less Pane, undelivered on close; `stop` and `--close-members`; the Leader's Pane closing; a Server restart keeping Members and dropping the ones not restored; the log and files removed with the Task or the Workspace; an older Server's `UNSUPPORTED_REQUEST`.
- **GUI**, `visual/experts.rs`: entering and leaving, the cards, a Team read-only, Edit and Save, the form's validation, Cancel and leaving with changes, Delete, the template made into a Team, Start sending its Workspace and message, keeping a refusal and showing the Leader, and an older Device; the Team log viewer filling from `WatchTeamLog`, folding a long message, and a change replacing its entry.
- **CLI**, `tests/team_cli.rs`: a whole run from a Pane: `set` and `get` round-tripping, `start` naming its requester and opening the Team log, the Leader's Brief, `member add` by the Leader and refused to a Member and at `max_members`, a message typed into the Leader at its prompt, one to a requester without an Agent left undelivered by `stop --close-members`, which closes the Member and keeps the Leader. A connection outlives its Team requests.

Delivery, each step merged on its own:

1. **The Server's Teams and runs**: the migration, the store, `TeamRequest`, starting, Members, Briefs, delivery, the log, ending, and their tests.
2. **`condr team`**, the skill's row, `team_cli.rs`.
3. **The Team log viewer** and `WatchTeamLog`.
4. **The Experts page.**
5. **Finishing**: CONTEXT.md's Team, Role, Leader, Team run, Member, requester, Brief, Team log and Experts entries; AGENTS.md's store feature; the roadmap's line; the website's page on Teams in English and `zh-cn`, with an example Team and how to allow `condr` in each Agent.

> 2026-12-05: ADR 0094 puts the page under the toolbar the pages share: no title of its own and no ✕, its row in the sidebar leaving it.

> ADR 0115: a Member or a requester in a Chat gets its messages by the delivery rules above, sent through the Chat's own way in instead of typed, so they cannot land in what the person is writing. Leaders and Members still start in terminals.
