# First-launch onboarding in agent-orchestration apps

Researched 2026-12-18. The question: how do comparable apps take a brand-new user to the first value moment, an Agent running in a project with its state visible, and what should Condr's first launch do? Each product was read from source at the commit named below; none was built or run, so screens are reconstructed from routes, components and their strings. Tags: [code] read in source, [docs] README/docs/PR text, [inferred].

## Condr today

- With no Workspace on the Device, the main window shows the Welcome page (`crates/condr-gui/src/app/workspace.rs` `render_welcome`): logo, "Welcome to Condr", then four equal rows, Open Project, Clone Repository, New Directory, Connect Remote Device, and GitHub · Docs links. No word on what Condr does or what happens next.
- The documented first path (`website/.../start/getting-started.md`) is three steps: Open Project (a Workspace with a plain shell), install Hooks under **Settings › Agent integrations**, then type `claude` yourself. Nothing in the GUI points to steps 2 and 3.
- Claude Code ≥ 2.1.295, Codex ≥ 0.163 and a few others report state over OSC 7501 with nothing installed; older versions, most other Agents, and Claude Code and Pi on a Windows Server need Hooks, which also carry the session ID that resumes a conversation after a Server restart. Without either the sidebar shows `Unknown` and the user never sees what Condr is for.
- Already built and reusable: `agent::discover()` and `AgentInstallations` (which CLIs a Server's PATH has, with versions), the Hooks status/install Calls that the Tasks form uses with its "Hooks not installed" line, `AgentStart` into a Pane, Clone Repository typing its command into the first Pane (ADR 0059), the GUI adopting the login shell's environment (ADR 0057).

## Products

### Paseo — getpaseo/paseo @ fc701bb5, Electron + Expo, own chat UI over agent SDKs
- Gate: the setup Server is connected, has no projects, and this client never finished setup (`packages/app/src/onboarding/model.ts`). Loading screen waits up to 3 s for that decision so a new user never sees the empty home first. [code]
- 5-step modal with a clickable step rail: Appearance (theme) → Providers (reuses the Settings list: version, "Not installed" with a link to the vendor's install page) → Projects (suggested from agent session history of the last 30 days, repos with ≥ 3 sessions pre-checked) → Orchestration (installs Paseo tools/skills into `~/.claude`, `~/.codex`… and a CLI, all on by default) → Mobile (store badges, relay QR). Skip setup on every step. [code]
- Ends on the empty "New workspace" composer: the first agent still needs a prompt. [code]
- Notifications requested at app mount with no context. No CLI login handling. Re-run: Settings › General › Show setup. [code]

### Orca — stablyai/orca @ 26f8edcb, Electron, chat or terminal
- Full-window wizard while `onboarding.closedAt` is null; upgraders skip. Steps: Chat or Terminal → default agent (detected via login-shell PATH, grouped Detected / Popular / Not installed, first detected preselected; Yolo mode **on** by default) → theme + Ghostty import → GitHub/Linear (only when `gh` missing) → Windows terminal (Windows) → notifications (sound, test notification, macOS permission asked here with a System Settings fallback). "Set up later" on every step; Esc asks to confirm skipping. [code]
- Final button "Add your first project" opens the Add Project dialog (folder, clone, new, SSH). Chat mode then opens the agent's chat; Terminal mode gives a plain shell on purpose ("no unrequested agent TUI"). [code]
- Status hooks installed automatically, toggle in Settings › Agents. [docs]
- After: a sidebar checklist with a progress ring, coach marks for first-run users, feature tips held until 2 launches and 24 h after onboarding. Progress saved per step; re-run from Help. [code]

### T3 Code — pingdotgg/t3code @ 0138ed35, web + Electron, own chat UI
- Gate: home route, no completion timestamp, and the workspace verifiably fresh (≤ 1 untouched project/thread); otherwise the flag is written silently. [code]
- Optional cloud sign-in (desktop), then one progressive page: "Set up your agents. Install, sign in, paste a code." Each agent's probe (`--version`, `claude auth status --json`) maps to one action: Install (vendor script, Show command), Sign in (runs the CLI's own `auth login`, pipes the pasted code), Update. **Start** enables once one agent is ready; "Start without an agent" always works. Projects appear only after an agent is ready, imported from agent history on "Find my projects". [code]
- Ends on an empty draft thread in the first imported project. [code]
- Errors fixed where they appear: a chat banner "Codex is not set up on this computer" with "Set up Codex" back into that agent's setup. No OS permission prompts; notifications off by default. Re-run from Settings › About. [code]

### Superset, now Paradev — ParadevAI/Paradev @ 0dd1f7a, Electron
- Mandatory GitHub/Google sign-in and an org before anything local. Completion stored per account (`users.onboarded_at`), so a second machine skips the tool check. [code]
- "Set up your tools" lists only what is missing (Git, gh, Claude Code / Codex), re-checks every 4 s; one-click install of the official binaries with signature checks; CLI login in an embedded terminal. Skip names the cost ("Chats and tasks need Claude Code or Codex…"). [code]
- "How do you want to work?" (Chat preselected) → "Add your first project" (folder, clone, template, empty; import worktrees from Conductor/T3/Orca), which completes on the action and opens the prompt screen with the project selected. [code]
- After onboarding: hooks silently merged into `~/.claude/settings.json` etc. on every launch; a burst of notification, Automation and Local Network prompts with no explanation. Their comment: onboarding completion is the main "first opened" signal, ~84 % of signups. [code]

### herdr-app — herdrdev/herdr-app, Rust + GPUI (as Condr), status only from OSC 7501
- A setup window only when herdr-core is missing or too old. Otherwise a movable 4-page welcome floats over the live app, each choice applied behind it: what the core does + appearance/zoom → add SSH machines → Files/Changes panels → customise (palette, a line to paste to your agent). Esc skips; outcome `finished`/`skipped` in `shared.json`; re-run from the palette or the app menu. [code]
- "Open a space" opens a shell in the home folder, no project picker; agents start from the tab bar's +, which lists installed agents (login-shell lookup, cached per machine) and greys out missing ones. No install help, no login handling, no hooks. [code]
- Notifications in-app by default; system notifications are opt-in with "Send a test notification" so the person is present when macOS asks. [code]
- The herdr TUI's single welcome card ends at Settings › Integrations, where one key installs every available agent's integration. [code]

## Across the five

| | Paseo | Orca | T3 Code | Paradev | herdr-app |
|---|---|---|---|---|---|
| Shown when | Server has no project + client flag | client flag | fresh workspace + flag | account flag | shared flag |
| Account | none | none | optional | **required** | none |
| Customisation in flow | theme | mode, theme, sound | — | mode | theme, zoom, panels |
| Missing CLI | vendor link | vendor link | official installer | official installer | greyed out |
| CLI login | — | — | CLI's own login | CLI's own login, embedded terminal | — |
| Status integration | n/a (SDK) | auto hooks | n/a | silent hooks every launch | OSC 7501 only |
| First project | history suggestions | Add Project dialog | history import | folder/clone/template/import | none (home shell) |
| Ends with agent running | no (composer) | chat yes / terminal no | no (draft) | no (prompt box) | no (shell) |
| Notification permission | upfront, no context | last step, test button | off by default | burst after onboarding | opt-in, test button |
| Re-run | Settings | Help | Settings | Settings | palette, menu |

None of the five ends with an Agent actually running.

## Apple HIG, Onboarding (fetched 2026-12-18)

- Ideally people understand the app by experiencing it; if onboarding is needed, make it fast, fun and optional.
- Teach through interactivity: let people perform the task rather than read about it. Prefer context-specific tips near the area they concern over one onboarding flow.
- A prerequisite flow is brief and asks people to memorise nothing. A skipped tutorial is not shown again but stays findable.
- Postpone nonessential setup and customisation; ship reasonable defaults.
- Ask for a permission in onboarding only if the app cannot function without it; otherwise when people first use the feature that needs it.
- Don't make people wait on downloads; leave ratings and purchases until they are engaged.

## What this suggests for Condr

- The Welcome page is already gated the way Paseo and T3 Code gate theirs (a Device with no Workspace), so it can become the onboarding itself: no wizard, no flag, no re-run entry, upgraders unaffected, and a remote Device shows its own Agents.
- Shortest path: pick an Agent (installed ones listed, one preselected) and a folder, then one button opens the Workspace with that Agent already running in its first Pane. Its own login and trust prompts appear right there in the terminal, so Condr needs no sign-in step, unlike T3 Code and Paradev.
- Install the chosen Agent's Hooks on that button behind a visible checkbox, ticked by default and saying why, rather than silently (Paradev) or only in Settings (Condr today).
- Leave theme, language, panels, remote Devices, mobile pairing, worktrees, Tasks and Teams out of the flow; they keep their existing entries (no guide cards).
- Ask notification permission when the first Agent starts, before its first Done or Blocked could be lost to the prompt.
- Open: a missing CLI as a vendor link or as its official install command typed into a Pane (ADR 0059's pattern); project suggestions from `~/.claude/projects` and Codex sessions; a hint on an Agent row that stays `Unknown`.
