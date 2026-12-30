---
title: Agent integrations
description: Supported Agent levels, state sources and Hook management, Agent state definitions, and per-Agent setup
---

Condr identifies and monitors command-line Agents running in terminals or in [Chats](/docs/using/chats/), aggregating completion, wait, and error states in the sidebar and system notifications.

## Support levels

Condr supports only Agents with official integrations, grouped into three levels based on how each Agent reports state in a terminal. Requests for additional CLIs can be submitted via [Issue](https://github.com/condrdev/condr/issues) or pull request.

| Level | State source | Conversation recovery | `agent wait` | Agents |
| :--- | :--- | :--- | :--- | :--- |
| Fully supported | Program Status Protocol (OSC 7501) or Hooks (OSC 777); distinguishes subagents from the main Agent | Supported (with Hooks installed) | Supported | Claude Code, Codex, OpenCode, Pi, Oh My Pi, Antigravity CLI, Grok Build, Cursor CLI, GitHub Copilot CLI, Qwen Code, Kilo Code, CodeBuddy Code, Mistral Vibe, Qoder CLI, Qoder CLI CN, MiMo Code |
| Fully supported through its own reports | Program Status Protocol (OSC 7501) only; Hooks record the session ID only | Supported (with Hooks installed) | Supported | Kimi Code (2.4 and newer), MiniMax Code (0.7.8 and newer) |
| Recognition only | Process detection only; no Hooks installed; shows Unknown unless the Agent reports via Program Status Protocol | Not supported | Not supported | Goose |

Level-specific exceptions:

- **Cursor CLI and Antigravity CLI**: their Hooks lack permission-prompt events, so they do not show as Blocked when waiting for approval. Antigravity CLI still shows as Blocked when asking a question and waiting for a reply.
- **Kimi Code**: its Hooks cannot distinguish subagent turns from the main Agent's turns, so Condr uses OSC 7501 reports exclusively for state and installs Hooks only to record the session ID. Before the Agent reports, or when reports cannot reach Condr (such as in older versions), its state shows as Unknown.
- **MiniMax Code**: its Hooks do not report interrupted or failed turns, so Condr uses OSC 7501 reports exclusively for state and installs a Hook only to record the session ID when a message is sent. MiniMax Code runs the Hooks in `~/.minimax/hooks.json` only while its `enabled` is `true`. If the file is off during installation, Condr turns it on and marks each Hook already in it as disabled, so those still do not run. After one of its questions is canceled, MiniMax Code keeps reporting Working until the next message.
- **Goose**: the sidebar shows its icon while running and removes it on exit, and it supports `condr agent start` and `condr agent prompt` without `--wait`. Running `condr agent wait` or `condr agent prompt --wait` returns `agent_reports_no_state` immediately instead of timing out. Goose's Hooks open subagent sessions in the same way as the main Agent. It can report state itself through the Program Status Protocol, which Condr displays.

## State sources and Hooks

Condr does not infer state by matching screen text against regular expressions; it relies exclusively on what each Agent reports.

- **Program Status Protocol and Hooks**: Agents supporting the terminal [Program Status Protocol](https://www.superlogical.com/rex/docs/build/program-status) (OSC 7501) report state directly to Condr's terminal with nothing to install. Hooks remain useful for recording the session ID needed to resume conversations after a Server restart and for reporting state for other Agents.
- **Versions supporting Program Status Protocol**: Claude Code 2.1.295, Codex 0.163, OpenCode 2.2 (not the 1.x line), Pi 1.1, Oh My Pi 18.8.7, Antigravity CLI 1.4, Grok Build 1.0.52, GitHub Copilot CLI 1.0.107, Kimi Code 2.4, Qwen Code 0.26.9, Goose 1.56, MiniMax Code 0.6.12, Mistral Vibe 3.0 (Linux and macOS only), Qoder CLI and Qoder CLI CN 1.1.82, and newer releases. **Settings › Agent integrations** marks these Agents **OSC 7501**; the mark does not check the installed version.
- **GUI management**: open **Settings › Agent integrations** to install, update, or uninstall Hooks. **Found** and **Not found** say whether the Agent itself is on the Server's `PATH`, and the buttons act on its Hooks. Installing Hooks does not install the Agent; **Install guide** opens its official install page.
- **Command-line management**: run `condr agent hooks install <agent>` (for example `condr agent hooks install claude`), check status with `condr agent hooks status <agent>`, and remove Hooks with `condr agent hooks uninstall <agent>`.

An Agent in a Chat reports its state through its structured protocol, so a Chat needs no Hooks.

## Agent states

Once an Agent reports state, the sidebar displays live status for each Pane:

| State | Description |
| :--- | :--- |
| Working | Processing work (reasoning, generating output, or calling tools). |
| Blocked | Waiting for user input, approval, or sign-in; listed in Needs you with the wait reason. |
| Error | The turn failed and the Agent stopped; listed in Needs you with the reason. |
| Done | Completed a turn that has not been viewed yet; changes to Idle once the Pane is opened or the Agent detects user return. |
| Idle | Idle after completing the current turn, waiting for the next instruction. |
| Unknown | A plain Shell session, or an Agent that has not reported state. |
| Bell | Terminal bell alert; takes display priority over regular lifecycle states. |

:::tip
When a background Agent finishes, fails, or becomes Blocked, Condr sends a system notification; clicking it jumps to the corresponding Pane.
:::

## PATH and available Agents

Before running an Agent in Condr, verify that the Server can locate its executable:

- **Checking available Agents**: run `condr agent available` to list all supported Agents found on `PATH`.
- **PATH inheritance**: the Server inherits the system `PATH` at startup and does not read aliases or custom paths from Shell configuration files such as `.zshrc`.
- **Handling missing commands**: install the Agent into a system-wide `PATH` directory (such as `/usr/local/bin`), or run `condr server restart` from a terminal environment to restart the Server.

## Additional setup per Agent

- **Codex**: after installing Hooks, run `/hooks` inside Codex and confirm trust.
- **Antigravity CLI**: after installing Hooks, enable the Condr plugin in its settings.
- **Pi and Oh My Pi**: when using multiple profiles, install Hooks once per profile.
