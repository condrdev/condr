---
title: Getting started
description: Installation of the desktop app and Headless Server, First-run setup, and the first Agent
---

Condr manages command-line Agents such as Claude Code and Codex across local and remote Devices from a single interface. It ships in two forms: the desktop app and the Headless Server.

## Desktop app installation

Get the installer for the target platform from the [download page](/download/), install it, and launch the app. The desktop app bundles the Server and starts it automatically, with no separate background service to configure. For platform requirements and upgrades, see [Installation and updates](/docs/start/install/).

## First-run setup

**First-run setup** opens automatically once on the first launch when the local Device has no Workspaces. The dialog has five optional steps, each of which can be skipped:

1. **Appearance**: select the interface language, theme, terminal Color Scheme, and terminal and code font size. Changes apply immediately.
2. **Agents**: lists the Agents detected on this computer. Click **Install hooks** to install Hooks for state reporting and conversation recovery after a restart. The last row sends a test notification, which triggers the notification permission prompt on macOS.
3. **Workspaces**: add one or more Workspaces by opening a project, cloning a repository, or creating a directory.
4. **Orchestration**: install the [Condr Skill](/docs/using/automation/) so Agents can orchestrate other Agents through the `condr` CLI.
5. **Phone**: install the mobile app and pair it with this computer. See [Mobile app](/docs/using/mobile/).

To reopen First-run setup later, click **First-run setup** at the bottom of the Start Page, find it in **Search**, or select **First-run Setup** from the macOS application menu.

## First Agent

After closing First-run setup, run an Agent command such as `claude` in a Workspace's terminal Pane. The sidebar updates the Agent's state as it works, finishes a turn, encounters an error, or waits for input.

## Headless Server

The Headless Server is for cloud hosts, GUI-less development machines, and remote servers. It installs only the `condr` CLI and Server.

- **Linux and macOS**:

```sh
curl -fsSL https://condr.dev/install.sh | sh
```

- **Windows**:

```powershell
irm https://condr.dev/install.ps1 | iex
```

After installation, reopen the terminal window to load the updated environment variables, then start the Server:

```sh
condr server start
```

:::note
- The Server keeps running in the background; closing the terminal does not stop it.
- To connect to this Device, see [Remote connections](/docs/using/remote/).
- To start the Server automatically after a restart, run `condr server autostart on`. See [Installation and updates](/docs/start/install/).
:::

## Further reading

- [Core concepts](/docs/start/concepts/): hierarchy of Device, Server, Session, Workspace, Tab, Pane, and Agent
- [Workspaces, Tabs and Panes](/docs/using/workspaces/): Workspace creation, Tab and Pane layouts, and separate windows
- [Worktrees and run configurations](/docs/using/worktrees/): isolated Managed Worktrees and Run Configurations
- [Agent integrations](/docs/using/agents/): supported Agents, state sources, and Hook management
- [Remote connections](/docs/using/remote/): SSH, Direct, and Peer-to-peer remote access
- [Agent orchestration](/docs/using/automation/): multi-Agent workflows with the `condr` CLI and Condr Skill
- [CLI reference](/docs/reference/cli/): complete subcommands and options
- [Troubleshooting](/docs/help/troubleshooting/): connection drops, state issues, and log diagnostics
