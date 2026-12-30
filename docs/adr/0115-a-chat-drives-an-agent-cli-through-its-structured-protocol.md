# A Chat Drives an Agent CLI Through Its Structured Protocol

Status: accepted 2026-12-25. Reverses the roadmap's "no input box and no model picker of our own". Builds on ADR 0078, whose Panes gain a third kind; ADR 0014 and 0044, whose rule that an Agent's state comes only from its CLI holds for a third source; ADR 0035, whose `AgentSpec` gains a field; ADR 0104, whose Calls and watches carry a Chat; ADR 0061, whose Streams carry its images; ADR 0005 and 0068, whose Snapshot and `server.sqlite` keep the little a Chat stores; ADR 0053, whose rule that a failure ends only its own Pane it keeps; and ADR 0039 and 0112, whose Companion shows Chats. ADR 0005, 0012, 0014, 0024, 0032, 0035, 0041, 0052, 0068, 0078, 0082, 0096, 0101, 0104 and 0112 carry notes pointing here.

Condr shows an Agent as its CLI draws it, in a terminal. That stays the default and loses nothing. But a terminal is a poor place to read a long answer or a diff, it is nearly unusable at a phone's width, some people avoid it altogether, and text typed into one is a poor base for what comes next, Agents talking in a group and work started on a timer. The vendors' CLIs now also speak structured protocols: messages, tool calls, permission requests and state as data. A **Chat** starts the same official CLI in that mode and draws the conversation natively.

Condr remains a front end. The conversation loop, the tools, the sign-in, the models and the record of the conversation stay the CLI's. Condr shows what it reports, sends it what is typed and carries answers to what it asks.

## Terms

- A **Chat** is the conversation interface a Pane presents to one Agent, which Condr starts and drives through the CLI's structured protocol instead of a Terminal. _Avoid_: Thread, Session, Conversation.
- An **Agent** becomes an agent CLI at work in a Pane: a process recognized inside a Terminal, or the one a Chat starts and drives, which stays that Chat's Agent while its process is not running. The subagents it starts are its own work, not Agents.
- An **Entry** is one item of a Chat: a message, an answer, a thought, a tool call, a plan, a Request, a marker, or one this build does not know.
- A **Turn** is what an Agent does from a message reaching it, or from starting work on its own, until its CLI reports it idle.
- A **queued message** is one the Server holds until the Agent's current Turn ends. To **steer** is to send a message into the Turn under way instead.
- To **edit** a message is to send another in its place: the Agent goes back to before it, and what came after leaves the conversation. A **fork** is another Agent Conversation, in a Chat of its own, that begins as this one up to an answer. _Avoid_: rewind, branch, which is Git's.
- A **Request** is what an Agent in a Chat waits for before it goes on: a **permission request**, answered Allow or Deny; a question; or a **plan review**. _Avoid_: Approval, which is the person's consent to a repository's commands (ADR 0084).
- **Folder trust** is the consent an agent CLI asks for before it uses what a folder brings, its hooks and MCP servers. The CLI keeps it.
- An **attachment** is an image or a file added to a message; a **reference** is a file or folder of the Workspace named in one with `@`; a **draft** is a message not sent yet.

In the interface a Chat is 对话 in Simplified Chinese, a pair with 终端; 聊天 in Traditional Chinese, as VS Code has it, since `CONTEXT.md` already gives 對話 to an Agent Conversation; and チャット in Japanese. A Turn is 一轮, a permission request 权限请求 with 允许 and 拒绝, a plan review 计划确认. The other words are written with the interface, in the four languages of ADR 0114. Six Simplified Chinese messages that call an Agent Conversation 对话 change to 会话. `CONTEXT.md` gains these entries with the implementation.

## Prior art

Read from source on 2026-12-25: paseo (Apache-2.0), T3 Code and Orca (MIT); JetBrains Air from its documentation and the adapters it uses.

- **Claude Code.** paseo, T3 Code and Orca start the user's own `claude` through Anthropic's JavaScript Agent SDK, itself a wrapper over the CLI's `stream-json`. Orca had a version that spoke `stream-json` directly and passed its tests for streaming, permissions, questions, changing models and cancelling; it was closed for the SDK one without a reason given.
- **Codex.** All three speak to `codex app-server`.
- **ACP.** None uses it for Claude Code or Codex by default. T3 Code moved Copilot and Cursor from it to the vendors' SDKs, and Orca keeps some twenty dialects. Air uses it for everything, and what makes it good there is a private extension its adapters mostly send only to Air.
- **The record.** All three keep a copy of the conversation. paseo lived on the CLI's record alone until 2026-11-30 and moved to SQLite to change vendors within a chat, to read archived ones without the CLI, to save memory, and to keep history a rewind had deleted.
- **Handing over.** None ships moving one conversation in place between terminal and chat. Orca built it and did not merge it. Opening the conversation again is easy; proving that only one process writes to it is not.
- **What goes wrong everywhere**: a turn that never ends, an approval that hangs, a message shown or sent twice, a process left running, a start with no deadline.

## What holds throughout

**A Chat equals a terminal.** The person chooses at the start, the terminal by default, and may continue the same Agent Conversation in the other while the Agent is idle. Condr never runs the two at once: that would mean following the CLI's record file or its screen as it changes, which breaks ADR 0014.

**Whoever sends is equal.** A person, the `condr` command and an Agent use the same Server interface to send a message, interrupt, answer a Request, choose "always allow", change the mode or the model and trust a folder. Condr records who did it and checks no one's standing. The cost is plain: a misled Agent can allow another Agent's dangerous command, or give it full access. Condr shows that afterwards and does not prevent it.

**No window is needed.** Everything a Chat does happens in the Server, so it goes on with every GUI closed, and it is the same on this machine and over SSH, Direct and Peer-to-peer.

**Nothing unknown passes silently.** A kind of Entry, a tool's status, a Turn's outcome or a Request this build does not know is shown as unknown, never dropped and never taken for success.

**Not Condr's part.** It installs no CLI and signs no one in: a missing or signed-out CLI is reported as the CLI says it. It ships and changes no CLI, reads no credential, and gives its own name to each. Vendors' terms on third-party interfaces and on automated use differ from plan to plan, and the account is the person's.

## A Chat is a Pane

- **The third kind of Pane**, beside the terminal and the viewers. One Pane holds one Chat, and a Workspace has any number of them. It splits, zooms, moves, opens in a window of its own and comes back after a restart as any Pane does; splitting it opens a terminal in its directory. Closing the Pane ends the Chat and its process, asking first as closing an Agent's terminal does, except for a Chat with no message yet, not even a queued one; the Agent Conversation stays with the CLI.
- **One Agent**, whose kind is fixed by the first message. It keeps its row in the sidebar while its process has not started, has crashed or was ended for being idle.
- **One directory**, fixed when the Chat starts: the Workspace's Root Directory, the directory of the Pane it was opened beside, the Agent's own when it comes from a terminal, or a past conversation's.
- **One Agent Conversation at a time**, none before the first message. `/clear` keeps the Pane, its Agent and its pin and replaces the content; a past conversation opens in a Pane of its own. Compaction keeps the conversation and leaves a marker.
- **One Pane per conversation.** On one Device an Agent Conversation is open in at most one Pane, as a terminal or as a Chat, and opening one already open goes to its Pane. If someone resumes in a Condr terminal the conversation a Chat has open, the Chat gives way: it interrupts its Turn, ends its process, says which Pane has it, and works again once that one has left. Condr learns of it only when that terminal's Agent reports its session id, so for a moment both run, and without Condr's hooks it never learns.
- **No difference elsewhere.** The Agents section, "Needs you", Tasks' cards, pins, notifications, `next-agent` and `condr agent list` treat both the same, and a row carries no mark of which it is.

`WatchTerminals`, terminal input, the find bar and the process probe pass a Chat over, as they do a viewer.

## Which protocol drives which Agent

| Agent | Interface | Phase |
| --- | --- | --- |
| Claude Code | its own `stream-json`, both ways | 1 |
| Codex | `codex app-server` over stdio, its stable part and, for plan mode, the experimental `collaborationMode` | 1 |
| OpenCode, Grok Build, Oh My Pi, Antigravity | ACP | 2 |
| Qwen Code, Kimi Code, CodeBuddy Code, MiMo Code, MiniMax Code, Qoder and Qoder CN | ACP | after 2 |
| Copilot, Goose, Vibe, Kilo | ACP, one at a time | after 2 |
| Cursor, Pi | none: Cursor's CLI is becoming Grok Build and its ACP pages are gone; Pi has only an RPC of its own | |

- **No JavaScript runtime**, shipped or required, for any Agent, now or later.
- **Claude Code** is started as `claude --input-format stream-json --output-format stream-json --verbose --include-partial-messages --permission-prompt-tool stdio --thinking-display summarized`, with `--session-id` or `--resume`. There is no `-p`, as the official SDKs pass none: `--bare` is announced as `-p`'s future default and would drop hooks, MCP, skills and the sign-in. A test checks that `system/init` still lists skills and hooks. The control protocol has no published specification; Condr follows it, and its adapter tolerates what it does not know.
- **Codex** is spoken to with a few dozen lenient types of Condr's own, checked in the tests against `codex app-server generate-json-schema`.
- **Everything else goes through ACP, as a rule.** The code follows the specification and names no Agent; what differs is data in `AgentSpec`, and a missing ability is not shown. Moving an Agent off ACP takes a decision of its own. The adapter reads and writes the JSON itself. The official Rust SDK, `agent-client-protocol`, owns the connection as a set of async tasks, which an adapter that touches no process has no use for, and its types turn an unknown value into a default without a word, fail a whole update for an unknown kind and lack the older `models` some of these Agents still answer with. Only the tests use its schema crate, pinned: every line Condr writes must read and write again unchanged through it. Condr declares `elicitation.form`, compaction, notices, plans and subagents, and declares neither `fs`, `terminal` nor `auth.terminal`.
- **ACP v2 is preferred, v1 the fallback, and only v1 is written now**: the twelve of these Agents in the registry's daily probe all answer v1. The model below already has v2's shape: running state apart from requests, Entries updated by id, Turns no message began. The v2 side is written with the first supported Agent that answers it; the Server then remembers which version each CLI version answered, and `AgentSpec` can hold an Agent to v1.

**`AgentSpec` gains one required field**: the interface, or the reason there is none; the program and its arguments; the oldest version; known differences; and whether handing over to and from a terminal is verified. ADR 0035's three levels stay as they are, since they say how far a terminal's state can be trusted; Goose, recognized only there, may have a Chat. Agents a person defines stay declined. One of ADR 0035's reasons falls, that others accept them over ACP and Condr does not speak it. The rest stand: nobody has verified such an Agent's state, and `AgentKind` is a closed set on the wire.

**Versions** are read from the handshake, with no `--version` run. An older one than the spec names starts no Chat and says which version is needed, and which is here where the CLI got as far as saying so; Condr updates nothing, and the terminal still works. A newer one than was tested is used without a warning. The floors are the oldest versions tested: Claude Code 2.1.296, the first to name its version in the handshake, so one that does not is too old, and Codex 0.165, which has `--no-daemon`.

**An Agent's Chat opens to people once the real CLI, on a fake model, passes**: a streamed answer, a permission allowed and denied, an interrupt, a question where it has them, and resuming after a Server restart. Where a CLI cannot be pointed at a fake model, someone with an account tries an answer, a permission allowed and denied, an interrupt and the handover by hand, and until then it stays closed. Antigravity can: its documentation has a provider, a key and a base URL for the Gemini API. Handing over is a separate list, below; an Agent that fails it has a Chat without it. `docs/research/chat-agents.md` says what each was tested with.

## What a Chat shows, and where it comes from

**The CLI's record is the one source.** The Server keeps a Chat's Entries in memory. After a restart, a handover from a terminal, or on opening a past conversation it loads them again by session id, terminal Turns included: from Codex with `thread/turns/list` and `thread/items/list`, over ACP with `session/load`, and for Claude Code by reading `~/.claude/projects/…/<id>.jsonl` and the `subagents/` beside it.

- Claude's file format is documented as internal. Condr reads only the record types it knows and skips the rest. If the file cannot be read, the Chat says that earlier messages cannot be shown and goes on; the model's memory is not affected. A test has the real CLI write a record and reads it back.
- The file is read once, on loading. It is never followed and never decides a state, so ADR 0014 stands.
- In one comparison 160 of the 161 frames received live were in Claude's file with the same text; the missing one was a tool call killed while it waited for permission.
- While it loads, the Chat shows its frame and its composer, and what is sent queues. A conversation the CLI no longer has is said to be gone, with Start new conversation; Condr never starts one in its place unasked.

**`server.sqlite` keeps only what no CLI does**, in a new migration's tables: queued messages, whole until delivered and afterwards only their id; who sent each message and who answered each Request; the PID and start time of each Chat's process; that a Turn is under way, and why the last one failed until another begins. An edit that is queued has its place with it. A closed Chat's rows go with it. Unlike Tasks, which are written a moment later, a message is answered "queued" once its row is written, and a process gets its first message once its PID is. A Server built without the `store` feature has Chats and forgets these on restart. The Session Snapshot keeps a Chat's directory, Agent kind, session id and title, where a fork branches off until its CLI has it, and the mode, model, effort, speed and Ultracode changed in it. A session id is checked before it is kept, since one with other characters than a CLI's would make the whole Snapshot unreadable.

**No copy of it goes into SQLite.** Asked again once all of it was built, and decided on 2026-12-26: a Claude record of 25 MiB loads in 66 ms and one of 100 MiB in 0.31 seconds; a Codex conversation of 100 MiB takes 3.4, of which Codex itself opening it, as in a terminal, is 2.2. The price is that a record its CLI deleted is gone, which Claude Code does after 30 days by default. Every source becomes the same Entries, so keeping them after all would touch only the loading.

**Entries.** Eight kinds: the user's message, an answer, a thought, a tool call, a plan or to-do list, a Request, a marker (compacted, interrupted, failed, process lost, mode, model, effort, speed or Ultracode changed, Fast mode not in effect, folder trusted, or a notice from the CLI), and unknown.

- An Entry is a common shell, its id, Turn, parent, time, status and a one-line plain summary, around a `oneof` of contents. A new kind is one more member, and an older Client shows its summary.
- Tool calls are not typed by vendor. Each has a category (read, edit, run, search, subagent and so on), a title, a status, its input, its output and a diff. A subagent's work sits under the tool call that started it.
- Each Chat declares what it can do, such as steering or changing the model. A Client reads that and never the Agent's name.
- One adapter per protocol turns it into these Entries; a new protocol or Agent changes no model.
- A tool call is cut at 64 KiB and any other Entry at 256 KiB, saying how long it was. A Request is never cut for the one who answers it: a longer one is marked, fetched whole in parts when it is shown or asked for, and can only be denied before it is there; once answered it is cut like any other, saying so. A Chat holds at most 32 MiB and drops its oldest Entries beyond that, never a Request that waits, saying so; the number is an estimate, to be measured. Of 212 Claude records on one machine 25 are over 20 MB, so loading never holds a whole file. A Chat with no process and no one watching frees its Entries, unless a problem stands in its way or a Request waits, which only they tell.

**Turns.** A Turn ends when the CLI reports idle: Claude's `session_state_changed`, not a `result`, of which one message can bring two; this thread's `thread/status/changed` in Codex, not `turn/completed`, and that of every subagent it started, each of which an interrupt has to name. ACP v1 reports no idle, so there the request's return ends it, though the Chat stays Working while a subagent goes on, and work that arrives later is a Turn of its own. Grok Build says a Turn's end itself, one it began on its own among them, and may ask about the folder just after a conversation opens; so Condr first sends it a request no Agent knows, `_condr/settle`, and holds the first message until that is refused. Waiting for an answer does not end a Turn, and a steered message joins it, except where only Codex's subagents hold it open, which for Codex is a Turn that is over: such a message stays queued; one that Claude Code had not read when it went idle begins the next, which is then its own. Work the Agent starts by itself, a background task coming back or a Codex goal, is a Turn with no sender. It ends completed, interrupted, failed, lost with its process, or unknown, and whatever was open in it is closed with it. Its answer is its last answer Entry.

## Sending and queuing

**One way in.** A message carries its sender, an id its sender made, its content, and whether it queues or steers. The Server answers refused with a reason, queued or delivered, and a sender may then wait for that message's Turn to end and receive the outcome and the answer.

- The id goes to the CLI as it is, Claude's `uuid` and Codex's `clientUserMessageId`. Sending the same id twice queues it once, after a restart and `/clear` too, which keeps the last 1000 ids, and after a crash the id tells whether the CLI's record has the message.
- The text reaches the Agent unchanged. A sender that wants to be known to the Agent writes its name in the text.
- **The sender** is recorded as a kind (the user, an Agent in a Pane, a Team Member, Condr itself when it asks an Agent to go on, later a timer), the name it had then, and where it came from (desktop, phone or `condr`). It is taken from `CONDR_PANE_ID`, as a Team message's is, and is not verified, being a record and not a permission. The user's own messages from the desktop and the phone carry no label; any other says who sent it.
- **The queue** is the Server's, one per Chat, in order of arrival, of at most 100 messages; the next is refused with that reason. Every Client sees it and may take a message back until it is delivered. One that goes at once is never seen there: a message comes into sight, and its sender hears "queued", only when it has to wait for more than its row and its images. Each queued message is a Turn of its own.
- **It pauses** after an interrupt, a failed Turn, a lost process or a Server restart, and keeps its messages. An interrupt before the message at its front has gone, while the process still starts, pauses it too. A new message from anyone, or Continue, lets it run again, from its front. A full queue refuses both until a message is taken back, since Continue after a Turn that was cut is a message too.
- **A steered message joins the Turn under way**, past what is queued, or the one that the message before it is about to begin, for which it waits; if that is stopped first, or cannot be steered, it queues.
- **Automatic senders queue** by default, and `condr agent prompt` does, so that `--wait` returns the answer to one message. Steering is there for those that need it.

**Commands.** `/clear`, `/model`, `/effort` and `/fast` are carried out by Condr, the same for every Agent, because they change what the Server keeps. `/fast` takes `on` or `off`, and stays the Agent's own where its list has one; `/effort ultracode`, or `/effort ultracode off`, switches Ultracode and leaves the effort as it is. Codex reads no `/`, so for it the Server recognizes `/compact`, `/review` and the names of its Skills at the start of a message and sends each as the app-server's own request or `skill` input; anything else is plain text there. To Claude Code, and over ACP, everything else goes as typed. A command always queues: Codex, given `thread/compact/start` or `review/start` during a Turn, ends the Turn, and it loads no Skill from a steered message. All of it is in the Server, so `condr agent prompt "/compact"` does the same. What the Server sends itself, a Task's first message or a Team's, is never a command, since a title may well begin with `/`: Codex gets it as text alone, and Claude Code, which looks for a command in a message's last text block, gets the leading `/` in a block before it, so the text still arrives unchanged. ACP has no mark for it and its Agents look past blocks and spaces, so there a zero-width space goes before the `/`.

**Attachments.**

- **An image goes as content.** It is uploaded when it is chosen, through the Device's Stream connection, to a private directory of the Server that survives a restart, and is removed once delivered, or over ACP, where no record gives it back, once its Entry goes; one still in a draft goes after 24 hours, and a queued message's stays as long as the message. Claude receives base64 and Codex a data URL: Codex's `localImage` would leave only a path in its record. An image in the history comes from the CLI's record, over a Stream as a terminal's image does (ADR 0065), since one may be 16 MiB and a frame holds 2. Over ACP a CLI gives an image only as it tells the conversation, and asking again would take a second process on it, so the Server keeps those beside the Entries, the newest 32 MiB of them; an older one is no longer shown.
- **Any other file goes as a path**, by ADR 0096's rules: its own on this machine, and on a remote Device uploaded into the Workspace's `.condr/drops/`. Text pasted beyond 32 KiB becomes such a file, in `.condr/drops/` on this machine too, since Claude asks before it reads outside its own directory.
- An image that cannot be opened is refused when chosen; both CLIs would take it silently and finish the Turn. The GUI turns a format the CLI does not take into PNG. An image is at most 16 MiB and is not scaled on the desktop, since both CLIs do that. When the model takes no images they are marked, and sending waits for another model.

**References.** The Server searches the Workspace's files and folders itself, leaves out what Git ignores and returns the best few dozen, so `@` works alike for every Agent and before one runs. A message is a list of text, references and images, and each adapter writes a reference as its CLI reads it: `@"path"` for Claude, the path for Codex, a `resource_link` over ACP. Images go first, or Claude reads neither `@` nor a command. An `@` someone types by hand is sent as it is.

## Editing and forking

**Three things can be done with what was said**: copy it, edit a message, and fork from an answer. All three use what the CLI itself can do. Condr cuts no record, imitates no ability an Agent lacks and takes no snapshot of the files; where the CLI cannot, the action is not there.

| Agent | Edit | Fork |
| --- | --- | --- |
| Claude Code | started again with `--resume-session-at`, up to its last compaction | `--resume … --fork-session --resume-session-at` |
| Codex | `thread/revert` | `thread/fork` |
| over ACP | not in v1 | not yet: `session/fork` is unstable there, and most take only the whole conversation |

- **An edit cuts when it is sent, not before.** Until then nothing has happened and the Agent works on. Sent, it interrupts, ends the process, starts one that goes on from the Turn before, and only when that one can take the message does the Chat let go of what came after. If it cannot start there, or refuses the message, everything is as it was, with the message on hold and the reason beside it. A message that stands first has no Turn before it: its edit begins a new conversation, as `/clear` does, and the old one stays with the CLI.
- **It passes the queue**, whose messages stay and follow it. Only one can be under way in a Chat. After a restart of the Server it waits, as any queued message does, and still knows its place. An edit of a message that is gone, because someone else's came first, is refused and sends nothing.
- **Files stay as they are.** Codex can restore none, and Claude Code's own restoring leaves out what a command changed and overwrites without a word what the person changed since. The composer says so where the Agent did change files after the message. Undoing that is Git's part.
- **What the Agent left running ends with its process**, in both CLIs. So the Server refuses an edit that would end something, naming it, until the sender agrees, as with a handover.
- **What can be edited** is a message that began a Turn, whoever sent it; the new one is whoever's edits it. Not a steered one, which shares its Turn, nor a command, nor what Condr itself sent, nor one shown cut. In Claude Code not one from before the last compaction either: its record would bring back after a restart what was let go of. A fork works there, and the button says so.
- **A fork is made of a Turn that is over**, its answer the last thing kept, while the Agent goes on or not. It opens in a new Tab of the same Workspace, in the same directory, with the same mode, model, effort, speed and Ultracode, called as the original with the next free number, "Fix the login redirect (2)", until the CLI names it. No worktree is made for it. Claude Code writes a fork only with its first message, so until then the Snapshot keeps where it branches off; should the original go back before that point meanwhile, its record still has what it left.
- **Why the process starts anew** though Claude Code has a `rewind_conversation`: that is in no documentation, needs a field found only in the binary, answers before it has written, and leaves background commands running into the conversation that no longer has them. The start options are the Agent SDK's own.

A `--wait` on a Turn that an edit cuts returns `interrupted`. Tasks and Teams see a Chat that goes on.

## Requests

- **Three kinds**, each with the vendor's options in the vendor's order, each option marked with what it means (allow or deny, once or always) and returned as it came. A permission request may be denied with a reason. A question may have one answer, several, or one's own words, and MCP's and ACP's forms are questions. A plan review shows the whole plan and takes approval, approval with edits accepted, or comments to go on planning.
- **"Always allow"** stands apart from the main buttons and says the rule itself, where it is kept, and whether it holds in the terminal too. Condr invents none, and ACP gives neither rule nor place, only the Agent's own label, which is all there is to show. Codex's two, this conversation and a permanent rule, are written as two.
- **Condr never answers by itself**, and never imitates a mode a CLI lacks by allowing on its behalf.
- **The first answer counts**, as the Server decides; the others are told it was answered. The conversation says who gave it when it was not the user in the app: "Allowed by dev-1". With no one there, the Request waits, and notifications and pushes go out as for any `Blocked`.
- **Answering and sending are two interfaces**, and the Server never guesses which one a text is for. On the desktop, what is sent from the composer while a permission request waits refuses it, with that text as the reason, and while a plan waits it is comments on it, for the oldest Request only. An image sent with it cannot be part of a reason and follows into the Turn as a message. A message sent by anything else queues. Codex cannot carry a reason, so there the refusal goes first and the text follows into the Turn as a message from whoever refused. ACP v1 cannot either, nor take a message into a Turn, so the text is the next message; the reasons of several refusals in a Turn go together, so that the Agent knows them all before it tries again.
- **A Request this build does not know** is answered "not supported" at once, so the Agent goes on, and leaves a prominent line saying what it wanted and how it was answered, with Check for updates. One that a newer Server lets wait, but this Client does not know, says that it needs a newer Condr. A permission request for an unknown tool is an ordinary one.
- **Codex** has two that do not block it, a question asked in a message and a plan written at the end of a Turn. Both show as Requests, and the Agent is `Blocked`, until answered or passed over by a new message; neither keeps the process alive nor prevents a handover. Approving the plan leaves plan mode and sends a message to carry it out. Both outlive the process, whose successor gets the answer, and a restart of the Server, after which they show again once the conversation is read, as it is when the Chat is opened.
- **A secret answer** is masked as it is typed and goes only to the CLI: not to the conversation, which says only "Answered", nor to the log or the disk.

"Needs you", notifications and the phone's lists still only lead to the Pane (ADR 0024), because the whole Request cannot be read there. Agents in terminals are answered in their terminals, as before.

## State

ADR 0044's states and ADR 0052's rule for a seen `Done`, from the protocol alone:

| State | When |
| --- | --- |
| Working | a Turn is under way, background subagents included, though not a command left running after it, as a dev server is |
| Blocked | a Request waits, or whether to trust the folder is asked; `detail` is written as a terminal's, `Bash: cargo test (+2)`, the oldest first and then how many more |
| Done | a Turn completed; `Idle` once seen |
| Idle | a new Chat, a Turn someone interrupted, or a conversation another Pane has now |
| Error | a Turn failed, its process was lost, a start failed, no sign-in, a used-up quota, the conversation is gone; `detail` says which, until the next Turn |

A process ended for being idle changes nothing. After a Server restart a Chat that was idle is `Idle`, not `Unknown`, since it takes a message; one whose Turn was cut or had failed is `Error` with that reason, and so on "Needs you".

**Seen.** A new message, for any kind of Pane, says that a Client is looking at it, under the rule there is now: the window is in front and the Pane selected. A terminal keeps its focus report, which also sizes it. The message spares the phone that sends it that Pane's pushes, as watching a terminal does. An older Client does not send it, so a `Done` seen only there stays `Done`.

## Folder trust, mode and model

**A Chat asks before it starts in a folder no one trusted.** Claude's structured interface runs such a folder's hooks and MCP servers without asking, while ignoring its allow rules. Codex, started with a writable sandbox, marks the folder trusted by itself. So the Server first reads the CLI's own record of trust, and if there is none the Pane asks "Trust this folder?", says that its hooks and MCP servers will run without asking, and starts nothing in the folder until told: no Claude process, and for Codex, whose app-server is what reads and writes its record, no conversation. Yes is written to the CLI's own record, so the terminal does not ask again: Codex's through its config request, Claude's as `hasTrustDialogAccepted` in `~/.claude.json`, which its documentation lets people set, under the CLI's own lock file and by atomic replacement. Claude keeps it by a repository's main checkout, so its worktrees are not asked about again. Each Agent has its own record, so choosing another in an empty Chat looks there. ACP has no word for trust. Grok Build asks over it with a request of its own, once its process runs, and until then leaves the folder's hooks and MCP servers off. Antigravity, CodeBuddy Code, MiMo Code and Qoder CLI ask only in their terminals and over ACP run them at once, CodeBuddy the hooks alone and MiMo a folder's plugins too, so Condr reads and writes the list of folders the terminal keeps: `trustedWorkspaces` in `~/.gemini/antigravity-cli/settings.json`, `trustedDirectories` in `~/.codebuddy/settings.json`, `trustedPaths` in `~/.local/share/mimocode/trusted-workspaces.json` and `permissions.trustDirectories` in `~/.qoder/settings.json`, or `~/.qoder-cn/settings.json`; in these last two a folder stands for those below it too. OpenCode, Oh My Pi and Qwen Code, whose question is off unless a person turns it on, ask nowhere and start as in a terminal. Kimi Code asks in its terminal for the sake of a folder's MCP servers and over ACP leaves them off until it was told there; its record of that is documented nowhere, so Condr does not write it, and does not ask. No closes the Chat. A command that starts one is told `folder_not_trusted`, while the Chat waits in its Pane and queues what it is sent; `--trust-folder` gives the consent with the start and `condr agent trust` afterwards. `condr worktree create` succeeds all the same, with that as a warning, since the worktree is made and the prompt is queued; `--trust` already approves a repository's setup (ADR 0084).

**A new Chat follows the CLI's own settings** for mode, model, effort and speed, as a terminal does, and shows what the CLI then reports. What is changed in a Chat is that Chat's alone, is kept in the Snapshot, is given again whenever its process starts, and goes with it to a terminal. During a Turn, Claude takes a new mode at once, a new model from its next request to the model and a new effort from the next Turn; Codex takes all from the next Turn. None touches a Request already waiting.

**Fast mode is a speed the model offers, Ultracode a switch of its own.** A speed is a list per model, as efforts are: Codex's service tiers, and `fast` for a Claude model that has it. Clients show Fast alone, as a switch, and none where the model has no such speed. Condr never changes the model for it, as Claude's own `/fast` does; the choice is kept while a model without Fast is in use. Ultracode is Claude Code's and offered while it reports `ultracodeAvailable`. It is kept beside the effort, never as one of its levels, since the CLI has them apart; and since a new effort alone turns it off there, both are always sent together. Codex's `ultra` is an effort like any other.

**Whether Fast took effect is known when a Turn is over.** Claude Code takes the setting without a word and may then answer at the usual speed, and during a Turn it reports either. So the last `result` of a Turn that had Fast on from its start decides. Where it says why Fast cannot be, the plan, usage credits, or a setting of the organization, the conversation says so once and the switch goes off. Where that may pass by itself, a rate limit's cooldown or the network, it stays on, and is said once until Fast is back. `fastMode` in the person's own settings has no effect in a Chat: the CLI wants it asked for by the session, so a new Chat shows it off.

## The process

**Starting.** One process per Chat, started directly, not through a shell, in a session of its own without a controlling terminal, when someone opens the Chat or a message is due. Opening it starts it because the sign-in, the models and the commands come with the handshake, which calls no model.

- **Its environment is a terminal Pane's**: on Unix the Server's, which is the login shell's (ADR 0057), on Windows the registry's, read at each start, and the same `CONDR_*` variables, `CONDR_ENV=1` among them, so `condr`, its Skill and the person's scripts find themselves in a Pane. Nothing inherited is taken out. Claude Code gets two more, `CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS=1` and `CLAUDE_AGENT_SDK_CLIENT_APP=condr/<version>`; the undocumented `CLAUDE_CODE_ENTRYPOINT` is not set. What a shell sets on entering a directory, direnv's or mise's, is missing, and the documentation says so.
- **Hooks stay quiet by themselves.** Condr's hooks run in a Chat too, but they write to a controlling terminal and there is none. `condr agent-hook` stops its search for one at the Pane's own process, or it would climb on and could reach the terminal of a Server run in the foreground.
- **Ended after an hour idle**, with no background work, no Request and nothing queued. The content stays, and the next message starts it again. A Claude process holds 260 to 430 MB.

**When it goes wrong**, only that Chat is affected, and nothing is retried by itself.

- **Lost during a Turn**: the Turn is lost, the Chat is `Error` and the queue pauses. **Lost between Turns**: one line in the conversation, no error, no notification.
- **A start that fails, or no handshake within 30 seconds**: the reason, and Retry; messages stay queued.
- **A message without any response for 90 seconds**: the process is ended and the Turn failed, and the message is looked up as one caught in between, below. **An interrupt not obeyed in 10 seconds**, by a Turn or by a subagent that goes on after one: the process is ended. A Turn under way is never stopped for its length; the Chat shows how long it has run. Waiting for an answer has no limit. Time counts only while the machine is awake.
- **A Server restart during a Turn** does not carry the Turn on, for Tasks and Teams either: the step it cut may be half done and no one may be watching. The Turn ends lost and says a restart cut it off, which is not *interrupted*, someone's own act; the Chat is `Error`, with Continue.
- **Continue** on a Turn that was cut or lost starts the process if need be and sends one short message of Condr's own, shown as such, since a resumed CLI waits to be spoken to; the queue follows that Turn. It is there after a restart, and in a past conversation that ended so, until a message follows that Turn. On a failed Turn the same button is called Retry. On a queue paused with nothing cut, it only lets the queue run.
- **A Server that crashed** may have left a process behind; a busy Claude finishes its Turn even with its input closed. On starting, the Server ends each recorded process whose PID and start time still match before it resumes anything. On Windows its Job has already ended it: the process is created suspended and runs only once it is in one, and otherwise the start fails, where `ProcessTree` goes on without.

**Ending a process** is one procedure, for closing, idling, handing over, an interrupt not obeyed, removing the worktree it works in and stopping the Server, which ends all its Chats at once so that a GUI starting it again does not wait too long:

1. Record every descendant, by PID and start time, and again before each signal.
2. Send SIGTERM and wait up to 5 seconds. Windows has no SIGTERM: close its input and wait 3 seconds.
3. Kill it, then whatever on the list is left. On Windows, terminate its Job.

A command that left the session and whose own parent had already exited cannot be found and may be missed, as from a terminal today (ADR 0030). Killing the process group alone is not enough. Claude Code and Codex run commands in sessions of their own, and when they were killed the command ran on; on SIGTERM each took its command with it within 0.1 seconds. Closing the input is not enough for a busy Claude, which was still running 12 seconds later. A dev server the Agent started ends with it, and closing a working Agent asks first, as today.

**A message caught in between** is looked up by its id in the CLI's record. Found, it was delivered. Certainly absent, it returns to the front of the paused queue, as does a steered message the Agent had not read when it was interrupted or its process was lost, which Codex drops without a trace. If it cannot be told, as mostly with ACP v1, it is marked Unconfirmed with Send again. It is never sent again by itself: Codex would do the work twice. After a restart the messages still queued are looked up too, since the Server may have stopped a moment after it sent one: found, it was delivered, and any other goes on waiting. Unconfirmed is only the first in line, and only where the conversation ends in a message that reads the same and its record has no ids (one with files is told in each Agent's own form, so there its words are looked for, or else the files' names), or where a process was there to take it and the Server had not kept which conversation that was.

**One writer.** Before each start the Server looks for another holder of the conversation. Condr's own Panes are compared by session id. Codex refuses with `already has an active writer`. For Claude, which stops no one, Condr reads `~/.claude/sessions/<pid>.json` and checks the PID and its start time; its format is undocumented, and unreadable means free. A conversation held outside Condr starts nothing, says so and offers Retry; Condr ends no process it did not start.

**Handing over** between a terminal and a Chat, Continue in Chat and Continue in Terminal in the Pane's menu, keeps the conversation and the Pane: its id, place, pin, the name `agent start` gave its Agent, and any Team Member or requester it is.

1. Only while the CLI reports idle and no Request blocks it, and from a terminal only once its Agent has reported a session id, which Codex does at its first prompt and none does without hooks. From a terminal whose shell runs something besides the Agent, or a Chat whose Agent left a command running after its Turn, Condr asks first and lists what will end. The whole terminal goes, with its scrollback. A Chat with messages in its queue stays one until they are sent or taken back: a terminal has no queue to put them in. An empty Chat has nothing to hand over and gives its Pane to a new shell in its directory.
2. End the old process as above, a terminal's too, whose own closing covers only its session and waits 250 ms, and make sure every process recorded is gone. If one is not, nothing is handed over and the reason is given. A terminal that had to end before that was known, or before the person cancelled, comes back as a new shell in its Pane with the conversation resumed. What the Session has is the old side until the new one begins, so a Server that stops halfway goes on with it.
3. Start the other side in the same directory by session id. To a terminal, that is a new shell with the resume command typed in, so the shell remains when the Agent exits; what was chosen in the Chat, mode, model, effort, speed and Ultracode, goes along as arguments, Fast only with a model that has it, since Claude Code would otherwise start with another model. Back in a Chat, the model and the effort are the ones the CLI then reports, and the mode, the speed and Ultracode are those last chosen in the Chat: no CLI tells which a conversation was in, and its own default mode may allow more. One changed in the terminal is therefore not taken over. What no CLI records, who sent a message and who answered a Request, stays with the Server while the conversation is in the terminal, and is there again in its next Chat; over ACP, whose records have no ids of Condr's, who sent a message is not known again, as after a restart.
4. If the new side does not start, the Pane stays on it, with the reason, Retry and Go Back, a Retry that fails too included. An Agent that ends within three seconds in its terminal did not start, unless it reported a state before; on Windows, where nothing tells of a new foreground job, the shell's mark that its command ended says so, and in a shell without one, `cmd.exe` say, the wait is six seconds. A terminal has no place of its own for them, so there the reason, Retry and Go Back are over its Pane, only in the Client that asked and while it stays connected; for any other the shell is there, and the conversation in Past Conversations.

An Agent offers it once the real CLI passes a fixed list: a Turn in the terminal is remembered in the Chat; a Turn there and back in the terminal leaves both; after each handover the old process and its children are gone; a handover that fails halfway leaves the conversation intact. `docs/agents/adding-an-agent.md` takes the list. Claude Code and Codex have to pass it on macOS, Linux and Windows, any other on one Unix and Windows, before a release offers it there.

**Condr starts `codex` with `--no-daemon`**, in terminal Panes too, where the installed version knows the flag. Otherwise `codex` attaches to a shared background server that holds the conversation for some 60 seconds after its terminal has gone. A `codex` a person typed is not changed; handing it over says it is waiting for Codex to let go, for at most 90 seconds, and can be cancelled. Codex could let a Chat and a terminal share that server and be live together. Condr does not: the server's life is experimental, it updates and restarts itself, it has a version and environment of its own, and it runs every terminal's hooks below the one that started it. So only that Pane learns its conversation from them; any other `codex` on that server is told no Pane, and is not handed over. Condr ends no such server: other terminals may be on it.

## On the wire

- **The Pane.** `PaneSnapshot.kind` gains `chat`, with `viewer` set: the flag means "not a terminal", and without it an older build would start a shell for the Pane. An older GUI shows an Unsupported Pane with its Agent and state in the sidebar, an older Server drops it from a Snapshot it restores, and `PROTOCOL_VERSION` stays.
- **`ChatService`**, in `proto/condr/v1/chat.proto`, holds the Calls, among them: open, fork, watch, an earlier page, send, in the place of another message or not, take back, wait for a message's Turn, read Turns, list Requests, answer, interrupt, continue, change the settings, trust, hand over, search files, and list past conversations. Images are two Stream targets, one each way.
- **One watch for each Chat on screen**; what a Client does not show is not sent. The sidebar's state keeps coming with the Session's events. The first Reply is the present state and the last stretch of Entries; earlier ones are paged. Every Reply is bounded in bytes as a whole, queued messages included, which are shown cut, because one too large for a frame ends its watch and would end it again on every reopening.
- **Text is appended** and anything else about an Entry replaces it by id. Text is gathered for about 50 ms, and goes out before an Entry completes or a Request appears.
- **A slow Client misses steps, never text.** A watch has at most one unsent update in the connection's reliable queue, and the next is made from the Server's present state when that one has gone, which the connection's writer reports. The Client lets Replies pass between the chunks of a large terminal frame; an older one drops the frame there and asks for a Bootstrap.
- **Reconnecting sends the difference.** A watch opens with the position its Client has seen, so opened again after a Bootstrap (ADR 0104) it need not resend everything. After a Server restart or a reload the position is void, and the reply says so and replaces what the Client had.

**Where the code goes.** `condr-core`'s `chat` has the types; `condr-server`'s `server/chats` the queue, the loading, the process and an adapter per protocol; `condr-client` the reading model the GUI and the phone share.

**With older peers.** An older GUI whose terminal Pane becomes a Chat keeps the terminal's last frame until its layout changes, because it compares only Pane ids; the new one compares kinds as well. An older phone app lists the Chat's Agent under "Needs you", and opening it closes again at once. An older `condr` can still prompt a Chat; a new one says `feature_unavailable` for an older Server. A new field on `agent start`, `task start` or `worktree create` would be ignored there and start a terminal Agent, so a Client asks for a Chat only where `Welcome` names `ChatService`'s methods.

## On the desktop

**Starting one.**

- **`+` still opens a terminal.** A `⌄` beside it offers Terminal, Chat and, under a line, Past conversations. Search has New Chat, a Pane's menu has Open Chat to the Right, and the key is `Cmd+Shift+T`, or `Alt+Shift+T` on Linux and Windows. The sidebar, the Start Page and First-run setup gain nothing.
- **"New tab opens"**, Terminal or Chat, is a setting of the GUI, a terminal by default, for `+`, its shortcut and a new Workspace's first Pane, a worktree's included, whose dialog starts on it. The menu always has both. Clone Repository still opens a terminal, for its `git clone`, and a new worktree whose setup is to run (ADR 0084) has a terminal until it has ended; the Chat asked for then takes that Pane, or does not if the setup failed, as with any Agent. A first Pane's shell is waited for, for five seconds even where it runs something and has no integration to say that it is through with its startup files.
- **An empty Chat** is a title, "Start a chat with Claude Code", and the composer in the middle, with the directory above it when it is not the Root Directory. The Agent is chosen in the composer's row, before the model, and is fixed by the first message; the default is the one used last, else the first installed. Agents not installed are apart from the others, greyed in a submenu at the end, Unavailable; those without a Chat are not listed. A Chat starts in the Root Directory, and Open Chat to the Right in that Pane's.
- **Switch to Chat** is in the header, and first in the menu, of a new terminal nobody has used, for who opened one by habit and wanted a Chat; an empty Chat has Switch to Terminal there. Each puts a new one in the Pane's place and carries nothing over, so it is gone once there is something to lose: a key typed, a command run, an Agent, a message sent. Only the Client that opened the terminal knows it for a new one, until its connection ends.
- With no supported Agent installed, or on a Device whose Server is too old, the entries are greyed with the reason, and Switch to Chat is not there.

**The conversation** is one centred column of at most 47rem, the user's messages at the right on a tint and answers unframed.

- **While a Turn runs** what the Agent does between two things it says shares a row, as in Claude Code's terminal: "Running 3 commands" and, on two lines at most, the present one, or what the Agent says that is for when it is alone. Done, the row is one line, "Ran 3 commands · Read 2 files", which says how many of them failed, or the step itself when there was but one. What a step does is in English in every language, as in the CLIs' own terminals; how it went and how long it took are translated. An edit, for its counts, and a subagent, which shows the step it is at, have a row each. Nothing opens by itself, output least of all; a row opens on its steps and a step on its output. **When it ends** nothing folds: what the Agent said on the way and the rows of what it did stay where they were, as in Claude Code's terminal, and a conversation opened again looks the same. How long the Turn took and when it ended stand under its last answer, beside Copy and Fork, and a card of the files changed follows; the outcome of a Turn that was interrupted, failed or lost says how long it took instead. A CLI that records no times has none shown. A row opened stays where it is on the screen. What opens or closes takes a moment to, unless the system asks for less motion, and only the rows in sight move. What is at work has the sidebar's dot; nothing in the conversation spins.
- **What can be done with a message** is under it while the pointer is on it, Edit and Copy, after the time it was sent, with the date unless that is today; under a Turn's last answer Copy is joined by Fork, always there. Edit puts the message with its images into the composer, whose own draft is put aside and comes back, dims the conversation from that message on, and says so on a line above the text with a way out, which `Esc` is too. Nothing asks whether one is sure, except when something would end, and there is no undo: a fork is how to keep both. `Esc` twice in an empty composer edits the last message, the first of which interrupts a Turn under way, as in Claude Code's terminal. The composer sends while a message is edited, whatever the Agent does, and takes the place of a question. An edited message stands in its place at once. One the Server refuses is in the composer again, with the reason; one the Agent cannot take there is in the queue, on hold.
- **Its text is the interface's**, family and size, and what stands in a block of its own, code, a diff, a command and its output, takes the terminal and code font (ADR 0116). The line height is not a setting, and there is no key for the size.
- **It follows new content** only while it is at the bottom and no text is selected; otherwise a button leads back down, and says so when a Request waits there.
- **A permission request and a plan review** are a card at the end, with the diff or the whole command, and the composer stays below. **A question** takes the composer's place, since "other" needs typing.
- **Where a problem is said**: a Turn's outcome at the end of that Turn, the last one's with Retry or Continue until the next message; an Unconfirmed message under it; a problem of the whole Chat above the composer, or in its place when nothing can be sent, with the queue still there to take messages back from; an earlier page that does not come, with Retry, and a record that cannot be read, where that would stand. No sign-in and a CLI too old fill the Pane, as folder trust does, with a button that opens a terminal instead. A lost connection has ADR 0020's veil.
- **Titles** are the CLI's, else the first message's opening, else the Agent's name, under a name the person gave the Tab. One reaches Clients as a terminal's title does, whether or not they have the Chat open. An Agent on ACP sends its own. Claude Code makes one when asked, after each Turn until there is one, since it makes none from less than ten characters. Condr makes none up: Codex's `app-server` cannot be asked for one, since its terminal and desktop app each make theirs with a small model in a hidden conversation. Condr would have to follow every change to that, so a conversation in Codex goes by its first message until Codex names it. The Tab looks as a terminal's does; the Pane's header has the Agent's mark.
- **Selecting** across Entries needs the gpui-kit release after 1.1.0, whose #5120 keeps a selection that scrolls out of sight. Text cards must not clip their text with `overflow_hidden`, or the selection is lost in them; jumping more than a screen still clears it. Every answer and code block has Copy.

**The composer** is one frame: the text on top, two lines that grow, and one row of buttons under it, `+`, the model with its effort, the mode, a ring for the context used, and send. In a narrow Pane the names are cut short and the row never wraps. The ring is yellow from 70% and red from 90%; a click on it says how much of how much, with Compact.

- **One key leads to the Chat**, `Cmd+L`, or `Ctrl+L` on Windows and Linux: to the focused Pane's, else to the Tab's Chat that had the focus last, which takes the zoom if another Pane has it. In a Tab without one the keyboard goes back to the focused Pane, never to another Tab. A terminal with the keyboard keeps `Ctrl+L`, which clears its screen, and Git Graph keeps the key for its text filter.
- **Model and effort share one menu**, short whatever the CLI offers: the model in use, whose submenu lists the others, and the effort as a slider with a stop for each level, by its name, from Faster to Smarter, which `Left` and `Right` move too. It asks the Agent once it rests, and the menu stays open. Under a separator stand Fast mode and Ultracode, each a switch where the Agent and the model have it, with what it does and costs on hover; the menu stays open after one too, and what is on has its icon on the composer's button. A model with none of these has the list there at once, as `/model` has.
- **During a Turn Enter steers and `Cmd/Ctrl+Enter` queues**, as Enter does in Claude Code's and Codex's own terminals, or the other way round by the GUI's setting "Default send", `[client] default_send`. A command queues whatever the key, and so does every message to an Agent that cannot be steered: ACP v1 leaves steering undefined and Agents differ. The empty composer says which of the two Enter does. The send button does what Enter does once something is written, and interrupts while nothing is; `Esc` always interrupts, as in the CLIs' own terminals. Queued messages sit above the composer, each with Take back and with Send now, which steers it into the Turn and is missing for a command and for an Agent that cannot be steered. Continue stands there when the queue is paused, unless the Turn has its own.
- `/` at the start lists only commands that work in a Chat: Claude's own list, replaced when it says so, Codex's Skills and its two commands, or what an ACP Agent announces, and Condr's own, `/fast` where the model has it. `/model` alone opens the list of models, `/effort` and `/fast` the menu with the slider and the switches. `@` lists the Server's files. `Up` in an empty composer takes back the last queued message, else recalls earlier ones.
- **A draft** is the Client's own, kept across restarts until the Chat closes. Sending clears only what was sent, never what was typed since.
- To-dos and subagents are a card at the right in a Pane of 1040 px or more, more with larger text, and small tags above the composer in a narrower one. A to-do list shows when the CLI keeps one; Condr turns on no tool the CLI leaves off.

**Past conversations** is a dialog, opened from the `⌄` menu or Search, that lists what the CLIs have recorded, a closed Chat's and those before a `/clear` among them, which Claude's own `/resume` leaves out.

- **Read each time, with no index**: Codex's `thread/list`, and the first and last part of each Claude record, cached in memory by path, time and size; an ACP Agent's `session/list`, page by page, from a process started for it that ends once it has answered, or 30 seconds after a question it has not answered; its titles are searched, since it tells no first message. Fifty at first, then more on scrolling. One CLI's failure is a line at the bottom and leaves the other's list alone.
- **It lists** the current Workspace's folder and those below it, or everything on the Device: Agent, title, branch, time, and Open for one already in a Pane. The folder is the one the conversation started in, and another worktree is another Workspace. Codex's `cwd` filter is exact, so Condr picks those below itself. Codex lists a conversation once more for each time it went back, of which Condr shows the newest. Subagents', empty and archived conversations are left out; those of `claude -p` and of SDK programs are listed, since nothing tells them from a Chat's. The search field covers titles, first messages, folders and branches, of everything in the scope and not only the rows loaded.
- **Enter opens it as a Chat**, `Cmd/Ctrl+Enter` in a terminal, in a new Tab of the current Workspace if that contains its folder, else of the one that contains it most closely, which is then shown, else of a new one at the root of its repository or worktree, or at the folder itself outside Git. The Agent works in the conversation's own folder.
- **A folder that is gone**, as a merged worktree's is, is common enough to handle. Condr asks whether to go on in the current Workspace's Root Directory, because the Agent will then change other files. Claude Code, Codex, Antigravity and CodeBuddy Code resume there; OpenCode, Grok Build, Oh My Pi, Qwen Code and MiniMax Code do not, and the Chat says so. Kimi Code says that it does and works on in the old folder, which it makes again, Qoder CLI works on in the old one too, and MiMo Code says so and then answers nothing, so Condr refuses and says why.

**Fluency.** `app/syntax.rs` goes on highlighting a growing code block from its last line instead of starting over. A piece of new text rebuilds its Entry alone, a Chat redraws no terminal beside it and no sidebar row, and the reverse.

## On the phone

- **The conversation is the desktop's**, the rows of steps and the end of each Turn among it, told by the same rules in `condr-client`. A row opens a drawer with its steps, and a step has a page there; a row of one step opens that page. Opening in place, as on the desktop, was dropped by paseo and Orca because nested scrolling fights the finger. What a hand does is at the bottom: how far the to-dos are and how many subagents work, while there are any, which opens both; the queue; and the composer.
- **A Request takes the composer's place** and does not scroll away. One that arrives while the person types is first a thin bar to tap, so that no tap meant for a key answers it. Deny offers a line for the reason. With the Request folded, what is sent **queues** and refuses nothing, unlike the desktop, because refusing has its own field here.
- **The composer** is one capsule: `+` for the camera, photos, files and commands; the text; the Agent's mark for its mode, model and context, whose sheet has the switches with their words under them; send. Send steers or queues by a setting of the phone's own, at first to steer; a long press on it offers both, and it is interrupt only while the field is empty. There is no microphone. A long press on a message offers Copy, or Select Text, which opens the whole text on a page of its own; Edit for a message, with the reason on its second line where it cannot be, and Fork from here for an answer. Editing looks as on the desktop.
- **Photos** become JPEG of at most 2000 px before they go up, unlike the desktop: Codex takes no HEIC, mobile data is slow, and Claude scales to that size itself.
- **A Chat can be made here**, from a Workspace's menu, and the New Workspace and New Worktree forms ask whether the Agent opens as a Chat or in a terminal. A Chat is the first default, then whatever was chosen last: showing a terminal means resizing it for the desktop too (ADR 0041), and a Chat has no size. Past conversations and Continue in Chat or Terminal are here as on the desktop.
- **Back from the background** the old content stays, headed "Updating…", and a draft can be written; sending waits until it has caught up. What was missed appears at once. The phone stores no conversation and queues nothing offline, since the queue is the Server's.
- **Drawing.** `condr-mobile` parses Markdown into blocks with `pulldown-cmark`, only the last block again as text arrives, and gives the apps the blocks that changed. Text is laid out in the background, in pieces of at most 16 lines whose heights are known before they are drawn, and the main thread only draws them: left to SwiftUI, an answer that grows held it for 15 to 20 ms (p95) at each update, on a simulator, and Compose's cost grows with the answer (`docs/research/chat-phone-text-layout.md`). The lists are a `UICollectionView` with a layout of its own and a reversed `LazyColumn`, and SwiftUI cells hold only rows that do not grow. Code is monospaced without colours at first.

## The `condr` command, Tasks and Teams

**Everything is under `condr agent`**, so a script need not know which kind an Agent is; what only a Chat can do answers `agent_not_chat` for a terminal.

```
condr agent start <name> --kind <agent> --pane <id> --chat [--trust-folder] [--resume <session id> [--here]]
condr agent prompt <target> <text> [--steer] [--wait]
condr agent prompt <target> <text> --replace <message id> [--end-processes] [--wait]
condr agent fork <target> [--through <turn id>]      # up to the last Turn that is over
condr agent read <target> [--turns <n>]              # JSON, the last Turn by default
condr agent requests [<target>]
condr agent answer <target> <request id> --allow | --deny [--reason <text>] | --option <id> | --answers <json>
condr agent interrupt <target>
condr agent continue <target>
condr agent trust <target>                           # the folder a Chat asks about
condr agent set <target> [--mode <m>] [--model <m>] [--effort <e>] [--fast on|off] [--ultracode on|off]
condr agent sessions [--workspace <id> | --all] [--kind <agent>] [--search <text>]
```

- `prompt` delivers to an idle Chat and queues at a busy one, answering which, with the message's id. `--wait` waits for that message's Turn and returns its outcome and answer, or returns `blocked` with the whole Request. Past its time limit, today's 120 seconds or the `--timeout` of at most 300, it returns `timeout` with the message's id; the message stays queued or its Turn goes on. An Agent may prompt itself but not wait for itself. For an Agent in a terminal nothing changes.
- `--replace` edits, with the id `read` gives, and does not go with `--steer`; what would end is an error that lists it until `--end-processes` is there. `fork` prints the new Chat's Pane.
- `answer` always takes the Request's id, so it cannot meet the one that came next.
- `agent wait` takes a Chat as it does a terminal's Agent, and says when the queue is paused and why. `agent list` adds whether it is a Chat, how many messages are queued and the same reason. `pane read` and `pane send-*` refuse a Chat with `pane_not_terminal` and name the command to use.
- `start` replaces an idle shell's terminal with the Chat, keeping the Pane. The arguments after `--` are the terminal CLI's and are refused with `--chat`; `worktree create --prompt` becomes the Chat's first message. `--resume` without `--chat` resumes in the terminal. A conversation open elsewhere is an error that says where, and one whose folder is gone needs `--here`, which goes on in that Pane's directory. The name `start` gives lasts while the Chat is open, its process running or not, and as today not past a Server restart.

**The Condr Skill** now says an Agent may answer within what the person asked of it, and hands over what goes beyond, cannot be undone or is unclear, and that "always allow" and a looser mode are the person's to choose. Existing lines are rewritten and `--help` carries the usage; the file ends no longer than it is.

**Tasks**, in phase one: Start chooses Terminal or Chat, a terminal by default whatever "New tab opens" says, and so do `task start --chat` and `worktree create --agent … --chat`. A Chat is given the title and the description as its first message, with no task file. The interaction area shows either.

**Teams**, in phase one, only deliver: a Member or a requester in a Chat still gets its messages, by ADR 0082's rules, those that came while it was busy as one once it is idle, through the way in above instead of by typing, so that they cannot land in what the person is writing. Those already waiting when a Chat's queue pauses wait with it, so a restart sends none by itself; one sent afterwards lets the queue run, as anyone's does. Starting Leaders and Members as Chats waits for the group chat's own decision.

## What comes later, and how it connects

A Team's group chat and scheduled work each get an ADR. What they can rely on:

1. A message with a sender and an id of the sender's own; the same id again is not queued twice, so a timer may repeat itself after a restart.
2. Waiting for a Turn's outcome and its last answer, with no window open.
3. Reading a Request whole and answering it; left alone, it reaches the person as any other.
4. They run in the Server and use the same way in as `condr`, with no other door.
5. Left to them: skipping a run while the last still goes, making up missed ones, who answers in a group, and limiting the cost.

## Considered

- **`claude-agent-acp` for Claude Code**, and so ACP for all. Rejected: Node, or a single file of 230 to 253 MB to ship, for one more layer over the same protocol, behind the CLI's version; what it does well for Air is private to Air. Its source serves as a list of edge cases.
- **Anthropic's Agent SDK**, as the three others use. Rejected: it needs a JavaScript runtime.
- **A Chat drawn over a live terminal**, both at once. Rejected: it has to follow the record file or the screen.
- **A Chat apart from Panes.** Rejected: a Pane already belongs to the Server without any window, and pins, Members and Tasks hold on to Panes.
- **Handing over into a new Pane beside the old one.** Rejected: identity would stay behind on the old one, and each handover would leave an empty terminal.
- **Keeping a copy of the conversation in SQLite.** Not now; see "The CLI's record is the one source". Of paseo's reasons only memory was Condr's, and the 32 MiB a Chat holds settles that.
- **Only a person may answer Requests**, as Orca has it by default. Rejected by the maintainer: senders are equal.
- **Taking Claude's own variables out of the environment**, against a Server started inside another Claude session. Rejected: by prefix it removes sign-ins such as `CLAUDE_CODE_USE_BEDROCK`, and a full inheritance was tested inside one and changed nothing: handshake, permissions, state, session id, record, resuming and the name it gave were all as in a clean environment.
- **Leaving `CONDR_ENV` unset** to silence the hooks. Rejected: it also says "this is a Condr Pane", to the Skill and to people's scripts.
- **One Codex app-server for all Chats.** Rejected: a crash would end them all, and it lets a conversation go only after a minute.
- **More to do with a message**: summarizing from there, which `/compact` is near enough to; deleting one, which no CLI can; quoting, which copying does; a link to share, for which Condr has no server.
- **Snapshots of the files** in Git, as others take for going back. Rejected: it is Condr reaching into the person's repository, and the Agent's changes are mixed there with everyone else's.
- **Editing in place, inside the message**, as ChatGPT does. Rejected: images, `@`, `/` and pasted files are the composer's.
- **Continuing a cut Turn by itself** after a restart, as a new Orca does. Rejected, above.
- **A menu of Agents in `+`, a page to choose from on every new Tab, a Chat button of its own in the Tab strip.** Rejected: each costs those who only use terminals a step or a place.
- **An index of past conversations.** Rejected: reading the ends of 212 records took 0.04 seconds.

## Not in this decision

A Team's group chat and scheduled work; buttons that approve for an Agent in a terminal, or from a list or a notification; installing or signing in to a CLI; changing the Agent within a Chat; cost and quota; full-text search, and renaming, archiving or deleting past conversations; finding text within a Chat; line ranges in references, uploading folders, naming another Pane in a message; voice; storing conversations on the phone, and sending offline.

Consequences:

- **An unpublished protocol to follow.** Claude Code changes weekly, and its control protocol, its record and its `sessions/` files promise nothing.
- **A task on fake models tells of a break, it does not prevent one.** Until Condr follows, that Agent's Chat may fail while its terminal works.
- **A line of history can be lost** where the CLI wrote none, and Claude deletes its records after 30 days by default.
- **Memory**: a process per open Chat, for up to an hour after its last Turn.
- **Going back to a build before Chats** sets `server.sqlite` aside, Tasks, approvals and Teams with it, as after any new migration (ADR 0068), and drops the Chats' Panes.
- **Agents may allow Agents**, as said above.
- **Three dependencies** that are new to the workspace, or were only in its lockfile: `url` in the Server with phase two, already in its lockfile, for the `file:` addresses of ACP's references, and `agent-client-protocol-schema` in its tests; `pulldown-cmark` in `condr-mobile` with phase three. `base64` in the Server and more of `uuid` are what the workspace had.

On Windows 11 the tests of Chats pass, Claude Code 2.1.358 and Codex 0.177.4 passed the handover list on a fake model, and both were used in the GUI with an account, Claude also through a `.cmd` of npm's shape. Not verified there: an input method. On a fake model, and never with an account but for those two, all six speak on Linux and Windows as they were recorded on macOS, and Claude Code, Codex, Grok Build and Antigravity pass the handover list on all three; OpenCode and Oh My Pi failed it. None of the four tells whether another process has a conversation. Grok Build 2.x may be replaced by the next in line. The limits of 30 and 90 seconds and one hour follow the others' and were not measured for Condr. Claude's command line was tested in parts. On the phone, laying out a long answer as it streams is the largest risk; it was measured on a simulator and an emulator, not on a phone.

## Tests

**Two layers, neither with an account or a cost.** A fake CLI in the ordinary tests, on all three systems with every push, replays output recorded from the real ones, and can hang, crash and say things no one knows. What needs a shell script for a CLI runs on macOS and Linux only: `condr agent` against a Server the test plays, a secret answer, a plan that outlives its process, hooks kept from the Server's own terminal, and the rules that take hours, run on the test's clock. The real CLI against a fake model is a workflow of its own, daily and on demand, on three systems with the newest version: it finds a vendor's change, and what a fake cannot show, ending processes, resuming, reading the real record. It warns and blocks nothing, and no push starts it, as what it finds is the vendor's doing and Condr's own is the fake CLI's to find. `script/agent-e2e` stays the terminal's.

A phase is not done without automatic tests of these:

- **Processes**: nothing recorded left running after an end, a removed worktree's and a stopped Server's among them; one writer per conversation; no Turn carried on after a crash or a restart.
- **Messages**: none lost, none twice; one id queued once; `prompt --wait` returning its own message's answer; an image still there when a queued message outlives a restart; images before text; a command in a Turn queued; text typed after sending kept.
- **Requests**: two answers counted once; unknown Entries and Requests visible; a secret in no log and no file.
- **Going back**: the Agent told exactly the Turns that were kept, after a restart too; nothing let go of before the Agent is there; an edit refused where someone was first; the original untouched by a fork.
- **Environment**: `CONDR_ENV` and an inherited `CLAUDE_CODE_*` reaching the process; a hook in a Chat writing to no terminal.
- **Starting**: nothing started in an untrusted folder without consent; what Claude writes to `~/.claude.json` at the same moment kept; a bad image refused when chosen.
- **Settings**: a new effort leaving Ultracode on; Fast mode that was not in effect said once, at the end of a Turn that asked for it, and never from what is said during one.
- **Past conversations**: one CLI's failure leaving the other's list; one already open starting no second process; the right Workspace; a missing folder asked about.
- **Selection**: dragged past a screen and copied whole; kept while new text arrives.
- **Older peers**: an older GUI, `condr` and phone app stay connected to a new Server; an older Server is never asked for a Chat; a Team's message reaches a Member that became a Chat.
- **Steps**: what shares a row and what a row says, by one set of rules for the desktop and the phone; all of it there once the Turn is over.
- **Fluency, by counting and never by the clock**: new text rebuilds one Entry; highlighting goes on from its last line; a Chat repaints no terminal and no sidebar row, and the reverse; of ten thousand Entries only the visible are built; a slow connection piles nothing up and gets the last state; a Chat streaming beside a large terminal frame asks for no Bootstrap.
- **The phone**: parsing as it streams ends as parsing once does; an update carries only changed blocks; reconnecting leaves no gap and no double; a message sent past a folded Request queues.

By hand, at the end of each phase and once more before the merge, with the maintainer's own Claude Code and Codex: everything on macOS, with the handover list; the same on Windows, there with Chinese input, copying, processes ending, and a terminal under heavy output beside a streaming Chat; a Server on Linux from a Mac over SSH and Direct, with handing over; Past conversations with several hundred of them; and for phase three both phones, light and dark, a real one going to the background and back, reached from a notification on its lock screen, and sending a photo over mobile data. The Linux GUI is covered by CI alone.

## Delivery

Everything is built on this decision's own branch, `worktree/chat-ui`, and merges into `main` when all three phases are done, so no nightly carries half of it and nothing needs an experimental switch. `main` is merged into it often. Where a protocol field, a migration or this decision's number collides, the branch gives way, since it has not shipped. A build of it therefore runs only on data of its own (`script/isolated`): a migration renumbered later makes a Server set the whole `server.sqlite` aside.

**Phase one, the desktop with Claude Code and Codex.**

1. **Groundwork that stands alone**: ending a process with its descendants; Replies between a terminal frame's chunks, and the writer saying when one has gone; the hook's search stopping at the Pane; `--no-daemon`; "a Client is looking at this Pane"; incremental highlighting; gpui-kit with #5120.
2. **The model and the wire**: `condr-core`'s `chat`, the Pane kind, `chat.proto`, the watch, the reading model in `condr-client`.
3. **Claude Code in the Server**: the adapter, starting, trust, state, Requests, the queue, the store, loading, every way a process ends; the fake CLI, and the CI job with the real one.
4. **Codex in the Server**, on the same.
5. **The Chat Pane**: the conversation, Requests, the composer with attachments, references and commands.
6. **Starting and handing over**: the menu, the setting, the empty Chat, folder trust, both directions of the handover.
7. **Past conversations.**
8. **`condr agent`, the Skill, Tasks' Start, Teams' delivery.**
9. **The hand checks, then the question of SQLite**, answered above.

**Phase two, ACP.** The adapter for v1, then OpenCode, Grok Build, Oh My Pi and Antigravity, each opened by its list, and `session/list` in Past conversations.

**Phase three, the phone.** First, on a real iPhone and a real Android phone, a 10 KB answer growing twenty times a second in SwiftUI and Compose; if the main thread is held longer than about 8 ms, text is laid out in the background before anything else is built. Then the blocks and `companion/chats.rs`; the conversation, Requests and the composer on both; making, finding and handing over; the demo's sample Chat.

**With the merge**: `CONTEXT.md`'s entries and the six messages; `docs/code-organization.md`; `docs/agents/adding-an-agent.md` with the field and both lists; what each Agent's Chat was tested with, in `docs/research/`; the roadmap's entry removed; and the website in its languages, a page on Chats and the pages that now say Condr has no chat interface (Why Condr, Concepts, Roadmap).
