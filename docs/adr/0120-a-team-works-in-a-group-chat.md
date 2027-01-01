# A Team Works in a Group Chat

Status: accepted 2027-01-02, after a survey of products that put a person and several Agents in one conversation and two rounds of prototypes the same day. Replaces ADR 0082's Team runs, its Team log, its Briefs and the way it delivers messages; its Teams, its Experts page and where both live stay. Builds on ADR 0115, whose Chats the Members are, and on ADR 0078, whose Panes gain one that holds others.

ADR 0082 started each Member in a terminal and typed messages into it. The person read the Leader in one Pane, the others in theirs, and what they said to each other in a log that could not be written to. To ask the reviewer something they had to find its Pane. A Team is now one conversation: the person writes in it, one Member or several answer in it, and the Members ask each other in it.

## Terms

- A **group chat** is a Team at work in one Workspace: a Pane that holds its Members' Chats and what was said between them. _Avoid_: Team run, room, channel.
- A **Member** is one Agent's place in a group chat: a name, a Role and a Chat of its own. The first of a Role has the Role's name, `dev`; more are `dev-2`, `dev-3`.
- The **Leader** is the Member a message goes to when it names nobody.
- The **requester** is the Pane whose Agent opened the group chat, if one did; a shell that runs the command is none. It is no Member.
- To **wake** a Member is to give it a message, which begins a Turn in its Chat. Who is not woken still sees what was said, the next time it is.

## Prior art

Read from source or documentation on 2027-01-02.

- **Without an `@`** a fixed Agent answers in Orca (the first picked), Multica (the squad's leader) and Claude Code's agent teams. In Raft everyone wakes and decides, which costs the most. Nobody answers in Teams and Slack, and Orca had to add a line saying so, because people took the silence for a fault.
- **How an answer gets in.** Orca posts a Turn's last text by itself and takes `NO_REPLY` for silence. OpenClaw required a tool call for three weeks, then went back: "made silent rooms too easy when a model returned final text but did not call" the tool. Raft and Multica require a command.
- **Agents calling Agents.** Orca and Multica read `@` in the answer, Claude Code has a tool. AutoGen, OpenClaw and Multica have a limit; where there is none, two Agents thanking each other is the most reported cost.
- **Context.** Orca gives what was said since the Agent last spoke, up to 24,000 characters. Raft gives a count and has the Agent read.
- **Nobody** lets the person answer a permission request in the room except Orca, above its composer.

## What a Team holds now

Everything ADR 0082 gave it. A **Role** also keeps, each optional, what a Chat's composer sets: the permission mode, the model, the effort, the speed and Ultracode. Left out, the CLI's own setting counts. They are where a Member's Chat starts, and the person may change them there for that Member.

**Only an Agent with a Chat can be a Role's**, since a Member is one: Kimi Code comes in, and Copilot, Cursor, Vibe, Kilo Code and Pi go out. The form chooses it from the menu an empty Chat has, where those the Device lacks are only to be seen. A Team kept with one of those stays as it is, says which Role it is, and can neither start nor be saved until that Role has another Agent. `max_members` is at least the number of Roles; for a Team kept with less the number of Roles counts.

## The group chat is a Pane that holds Panes

`PaneContent::Group` has the Team's name and the Members in order, each with its name, its Role, whether it leads, and its own Pane, which has an id and a Chat. A Member's Pane is not in the Tab's layout: nothing splits, moves, focuses or closes it, and moving or closing the group chat's Pane takes them along. Everything that finds a Pane by its id finds a Member's too, so a Chat's Calls, its watches, `condr agent` and its folder's removal need no second way.

On the wire it is another `kind` of `PaneSnapshot`, with `viewer` set as on every Pane that is no terminal, so an older Client shows an Unsupported Pane. A group chat is named by its Pane's id, as a Chat is. A Workspace may have any number.

It opens in a Tab of its own, empty, with one Member for every Role. No process starts before a Member is first addressed or opened.

**It has no end.** Like a Chat it stays until its Pane closes, which asks first, ends the Members' processes and deletes what was said in the group; their conversations stay with their CLIs. **Stop all** interrupts every Member.

## Who a message goes to

| What is written | Who it wakes |
| --- | --- |
| no `@` | the Leader |
| `@dev` | `dev` alone |
| `@dev @review` | both, at once |
| `@all`, `@所有人` or `@全員` | every Member, unless one is called that |
| a reply, without an `@` | whoever wrote what it replies to |

`@` counts where a name follows it and no letter or digit comes before it, so `改好了@dev看一下` names `dev` and `me@dev.com` names nobody. In code, in a fenced block and in a quoted line it is text, and so it is where the composer's menu put a file or a folder. A name the group has not is text too. Recipients do not stick: the next message without an `@` is the Leader's again, and the composer always says whose it will be.

Everything said in the group is there for all its Members; who is not named is not woken. What someone says in a Member's own Chat stays there, and so does its answer.

## Giving a Member its messages

The group keeps what waits for each Member and hands it over in one piece, as a message in the Member's Chat through ADR 0115's one way in, by `condr` itself and never a command.

- **When.** A Member at rest gets it at once. While it works, or its own Chat has messages waiting, it waits. So do Members' messages for one whose own Chat is paused, as an interrupt or a failure leaves it, until the person writes in the group or continues, and the group says that it is paused meanwhile; the person's own message lets that Chat go on. The person's message follows the default their Settings have for sending: with it set to steer, and an Agent that can be, it joins the Turn under way. Members' messages always wait.
- **All at once.** What waits is given as one message, so three answers that came meanwhile are one Turn.
- **With what was said since.** Before it comes what others said since the Member was last given anything, oldest first, each with its author, marked as background and no instruction. That is at most 8,000 characters; the newest stay, and a line says how many were left out and that `condr team log` has them. What the Member is addressed with is never cut.
- **With how the group works**, once in every conversation and again after the CLI compacted it or `/clear`: the Role's prompt, who the others are, how `@` works, `NO_REPLY`, and the commands, and for the Leader that an Agent outside asked for the work, if one did, who is to be told what came of it. It goes in the message and not in the CLIs' system prompts: ACP has no place for one, and Claude Code records it once per conversation and gives the record from then on, whatever a later start says.

The text has a form that `condr-core` writes and reads, `group::wake`, so a Member's own Chat shows the message with "from lead · group chat" over it and not the rest.

## Answers

**The last answer of a Turn that a message in the group began is posted by itself.** So is that of a Turn the Agent then begins by itself, for a command it left running. Nothing else of its work is: the conversation ends with a line for each Member the person waits for and one for all the others at work.

- It goes to whoever asked. A Member who asked is woken with it once. A Member that only got an answer wakes nobody with what it says next, unless it writes an `@`.
- An `@` in it wakes that Member, by the rules above, as the person's would.
- An answer that is only `NO_REPLY`, or none, is not posted. When the person asked, a quiet line says that the Member did not reply.
- `condr team send` posts before a Turn ends.

**A limit on Members waking each other.** Counted from the person's last message, after 50 the group pauses, says so, and offers Continue, which counts from zero. What the person or an Agent from outside says is not counted. 50 is an estimate.

**A failure** ends nothing: the group shows why with Retry, which is Continue in that Member's Chat, and the answer that follows is posted as it would have been. Nobody else is woken. A Member the person interrupted in its own Chat has a quiet line.

**Stop all** interrupts every Member. What Members had waiting for each other is dropped and marked as not delivered. What the person or an Agent from outside said waits, with Continue, and may be taken back; so does what a Member's Chat had and its Agent had not read.

**After the Server restarts** nothing goes on by itself, as in a Chat: where something was under way or waiting, the group is paused and says why. If the person writes in place of Continue, what no Agent had read is given again, and a Member cut off in a Turn says so unless the message is for it.

## What the person sees

**The state of the group's Pane** is one Agent's to every Client, so the sidebar, Needs you, the notifications and the phones' pushes work as they are. Its kind is the Leader's. It is `Blocked` for the oldest Request; `Error` for the Member that failed last, until it goes on or the person does anything else here, who knows of it then; `Blocked` while the group is paused; `Working` while any does; `Done` when the person's message, here or in a Member's Chat, was answered and everyone is at rest. `detail` starts with the Member's name, and while it is `Working` has the names of those who work. The Members' own states are told only to those who watch the group. So there are two reasons for a notification: someone needs the person, each Member that fails included, or the person's question is answered and nobody works any more. Coming to rest without that, as after work an Agent from outside asked for, is none, where for an Agent alone it is.

**On the desktop** the group looks as a Chat does: the person's messages at the right, each Member's under its Agent's mark, its name and the time, with what it replies to. The Members are a column at the right, each with what it does and for how long; in a narrow Pane the column is a row of marks over the messages. Above the composer are the person's messages that wait, and the oldest Request with the others behind it, answered there or in the Member's Chat, whichever comes first. A folder trusted in one Member's Chat is trusted for every Member that asks. A Member opens its Chat in the column's place, or over the group where there is no room for both. **All** of a Member's settings are in its Chat.

**Who is at work stands where the conversation ends.** A Member that has a message of the person's and has not answered it is **awaited**: its line, with what it does and for how long, is as high as the head of a message and stands where its answer will, which takes its place. It is there as soon as the message is, and says so when the Member waits for the person. All others at work, for the Leader, for each other or in their own Chats, share one line, their marks, a dot and `dev, test`, which opens into a line for each; so eight busy Members are two lines. A line opens the Member's Chat. Every line of every Member was too much, and the column alone left the person looking at nothing after an `@`.

It opens from a Team's Start on the Experts page, which asks only for the Workspace.

**On the phones** the group is a page like a Chat's. A Request takes the composer's place and folds down. The conversation ends as on the desktop, without the times. The title, or the line of the others at work, opens a sheet with the Members, Add member and Stop all; a Member's Chat is a page of its own. New group chat is in a Workspace's menu and picks a Team. Teams are edited on the desktop.

## On the wire

`GroupService`, in `group.proto`. Each request has a target: the group chat's Pane, or none and the Pane it comes from, whose group chat the Server finds as the command below says. `StartGroup`; `WatchGroup`, a watch that first gives the last messages and the whole state and then what changes, paced as a Chat's is; `GetGroupEntries` for earlier ones or the last; `SendGroupMessage` with an id of the sender's own, as in a Chat; `TakeBackGroupMessage`; `AddGroupMember`, `RemoveGroupMember`, `StopGroup`, `ContinueGroup` and `GetGroup`. `ChatService` gains `GetChatOffer`: what an Agent's CLI offers without a Chat being open, which the Role form's menus show; it is asked in an empty folder in Condr's data directory, which nobody has to trust and nobody else can put hooks in.

`TeamService` keeps the Teams. `StartTeam`, `ActOnTeamRun` and `WatchTeamLog` go, with the flat members 0.3.3 had for them: such a Client hears `unsupported` and keeps its Teams. A Client greys Start on a Server whose Welcome has no `GroupService`. `PROTOCOL_VERSION` stays `1`.

## What is kept

In `server.sqlite`, by a new migration: `groups`, a row per group chat with its copy of the Team, its requester, what each Member was given, what waits, and the failures the person has not seen; and `group_entries`, a row per message. Editing a Team changes no group chat. `team_runs` goes, and with it every old run and its log; the Members' terminals that are still open become ordinary ones, and a Team log's Pane is dropped. The files under `team-runs/` are deleted once, `compat(0.4.0)`.

## The `condr` command

```
condr team list | get <team> | set --file <path|-> | delete <team>
condr team start <team> [<text> | --message-file <path|->] [--workspace <id>]
condr team send [<text> | --message-file <path|->] [--to <name>]... [--reply <entry>]
condr team log [--last <n>]                  # JSON, the last 50
condr team status
condr team member add <role> [<text> | --message-file <path|->]
condr team member remove <member>
condr team stop | continue
```

All but the first two lines take `--group <pane id>`; without it they mean the group chat the calling Pane is a Member of, else the one it opened, else its Workspace's only one. `send` follows the table above, `--to` standing for an `@`, and for `leader`, `requester` and `user` too; what is sent to `user` is for the person to read and wakes nobody. `--run`, `--workspace` on the others and `--close-members` are gone.

**Who acts is recorded and gates nobody** (ADR 0115). An Agent outside the group may open one and write in it. It is no Member; its messages have its name, and what is answered to it also reaches its Pane, as a message in its Chat or typed when its terminal's Agent is at its prompt, as before; if it is a Member of another group chat, as a message there.

A Workspace's Task is named to the Leader, as before.

## Considered

- **Everyone wakes and decides who answers.** Every message would cost a Turn of each Member.
- **The Leader as the only one the person talks to.** It is the default; asking the reviewer directly is what people do in a group.
- **Requiring `condr team send` to speak.** OpenClaw's silent rooms; and not every CLI lets a command run without asking.
- **Members as Panes of the Tab's layout, hidden.** Every rule of the layout, and every older Client, would meet Panes with no place.
- **A failed Member wakes the Leader.** It would try again in the same minute, against the same rate limit.
- **An end to a group chat.** ADR 0082's runs had one, and then nothing could be asked any more.
- **A group of Agents picked on the spot.** A Team with one more Role is as quick, and is there the next time.
- **Role prompts in system prompts.** Three mechanisms in place of one, and the one that matters most keeps the first text it saw.

## Not in this decision

Opening a group chat from a Task; Agents from outside the Team as Members; editing or deleting what was said; search in a group; Members on other Devices; letting a CLI run `condr team` without asking.

## Tests

The rules, who is woken, what waits, the limit, Stop, a restart, are a state machine without processes, `groups/group.rs`, tested as such. With the fake CLI ADR 0115's tests have: a question to the Leader that asks two Members and answers; a steered message; a failure and Retry from both places; `/clear`; a crash between a hand-over and its answer. `mentions` has the cases above in English and Chinese. The wire tests cover an older Client's Unsupported Pane. The GUI's screenshots follow the prototype's scenes, light and dark; both phones have theirs.

## Delivery

Two steps, each usable: the Server, `condr` and the desktop; then the iPhone and Android.
