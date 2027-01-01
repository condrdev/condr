# A Chat Shows What the CLI Suggests Next

Status: accepted 2027-01-01. Amends ADR 0115, whose composer said "How can I help you?" in every idle Chat and had no suggestion.

The empty composer greeted the person in the middle of a conversation as in a new one, which said nothing there. Some agent CLIs work out what their user will probably write next and show it grey in their own prompt, where a key takes it. Their structured protocols carry it too, and Condr dropped it.

## Prior art

Read from each CLI's code or measured on 2026-12-31 and 2027-01-01.

- **Claude Code** sends a `prompt_suggestion` message about 1.4 seconds after a Turn, to a client whose `initialize` has `promptSuggestions: true`. It is off by default over `stream-json`. The user's `promptSuggestionEnabled: false` or `CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION=false` comes before what the client asks, and plan mode has none. One cost about 25,000 tokens read from the cache, 540 of new input and 125 of output.
- **Qwen Code** sends a notification of its own, `qwen/notify/session/prompt-suggestion`, with one or with several.
- **Grok Build** answers a request of its own, `_x.ai/suggestPrompt`, and answers `null` once its user has switched them off with `[ui] prompt_suggestions = false`.
- **The Agent Client Protocol** has a draft: `prompt_suggestions_update`, each suggestion a list of content blocks, to a client that declares `session.promptSuggestions`. The Agent keeps the list up to date and takes it back with an empty one; nothing is sent without the user doing it.
- **Codex** has none in `codex app-server`. Its adapter for the Agent Client Protocol writes a prompt of its own to make one.
- In their own terminals Claude Code takes a suggestion with `Tab` or `→`, and Enter then sends it.

## Decision

**A suggestion is the CLI's.** Condr shows one where the CLI gives it: Claude Code, Qwen Code and Grok Build each in its own way, and any Agent that follows the draft. It never makes one, so Codex has none. How an Agent on ACP does it is data in its `AcpSpec`, `suggests`.

**There is no setting.** Condr asks every CLI that has them, and who wants none switches them off in the CLI, which also keeps them out of its terminal. The cost is the CLI's and counts as any other use.

**It is part of the Chat's state**, `ChatState.suggestion`, in the parts a message has; empty is none. Every Client sees the same one. The Server keeps it in memory alone, drops it with the next message or `/clear`, and after a restart there is none. It gives none while the Agent works, a message is queued or a Request waits. One that comes after another message was sent is late and dropped, except over the draft, where the Agent answers for what stands. Of several the first counts that can be shown whole: one with an image, a link that is no file or anything else a composer cannot hold is passed over, not shown without it. One that is blank or longer than 4 KiB is none.

**Grok Build is asked only once a Turn completed and nothing waits to be sent**, since a suggestion nobody sees still costs.

**Nothing sends it but the person.** Taking it writes it into the composer, to be changed or sent; Enter in an empty composer still does nothing.

**On the desktop it is the placeholder**, on one line, cut short with "…", with a `Tab` key beside it. `Tab`, `→` and a click on that key write all of it. It is there while nothing is written and no message is on its way or being edited: typing hides it, and deleting what was typed brings it back.

**On the phones it is a strip above the composer**, up to two lines, and a tap writes it. The capsule's three buttons leave room for a few words only, and a tap on grey text there is meant for typing. The keyboard does not come up, so the answer stays in sight and Send is the next tap.

**"How can I help you?" is for a Chat without a message.** What says what Enter does stays: steering, queuing, denying with a reason, commenting on a plan. An idle conversation without a suggestion has an empty composer. To a screen reader the field is always "Message".

`PROTOCOL_VERSION` stays `1`: an older Client does not read the field, an older Server never sets it.

## Considered

- **Making suggestions for the CLIs without them**, with a prompt of Condr's. Condr would run an Agent's loop on the user's account.
- **A setting in Condr.** A second switch for what each CLI has one for, and the two could disagree.
- **Grey text alone on the desktop.** It reads like any other placeholder, not as something to take.
- **Sending on a tap.** One tap would start work on words nobody wrote.
- **Several suggestions as a list.** Claude Code and Grok Build give one, and a list would push the conversation up after every Turn.
- **`condr agent` printing it.** An Agent that drives another decides for itself what to say.

## Tests

Claude Code's and Grok Build's ways are replayed from recordings of the real CLIs, `suggestion`, and Qwen Code's from the recordings there were. The draft's is played by hand, since no Agent recorded so far gives it. Each covers one that comes late; the draft also one that cannot be shown whole and one taken back, Grok Build one refused and one switched off. The Chat's own tests cover the message, `/clear`, a blank and a long one, and a CLI that is asked only when nothing waits. The GUI and both phones cover taking it, a field with something in it and a message on its way, and the phones an edit too.
