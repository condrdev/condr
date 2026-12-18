---
title: Getting started
description: Install Condr and run and manage multiple Agent instances from one workspace.
---

Condr is a workbench for managing and orchestrating Agent command-line tools such as Claude Code and Codex in one place. Whether an Agent runs locally or on a remote server, Condr lets you monitor it and work with it from a single view.

Condr comes in two forms: the **desktop app** and the **Headless Server**.

## Desktop app (recommended)

Go to the [download page](/download/) to get the package for your platform, then unpack or install it and launch it.

The desktop app bundles the Server component and starts it with the app by default, so no extra setup is needed. The first time it opens, **First-run setup** walks you through five steps, any of which you can skip:

1. **Appearance**: language, theme, terminal colors and font size, applied as you change them.
2. **Agents**: the Agents found on this computer. Click **Install hooks** so that Condr can capture and track their state. The last row sends a test notification, which is when macOS asks whether to allow notifications.
3. **Workspaces**: open a project, clone a repository or create a directory. Each becomes a Workspace, and you can add several.
4. **Orchestration**: install the [Condr Skill](/docs/using/automation/), which teaches your Agents to orchestrate others through the `condr` CLI.
5. **Phone**: download the Companion and pair your phone right there.

Once it is closed, run the Agent command (for example `claude`) in a Workspace's terminal. To open First-run setup again, click **First-run setup** at the foot of the Start Page, or find it in Search.

## Headless Server

For cloud hosts, GUI-less dev machines or remote servers, only the core `condr` CLI needs to be installed:

**Linux / macOS:**
```sh
curl -fsSL https://condr.dev/install.sh | sh
```

**Windows:**
```powershell
irm https://condr.dev/install.ps1 | iex
```

After installation, **reopen your terminal window** to pick up the updated environment variables, then start the service:

```sh
condr server start
```

:::note
- The Server keeps running in the background; closing the terminal does not stop it.
- To connect to this machine, see [Remote connections](/docs/using/remote/).
- To start the Server by itself after a reboot, run `condr server autostart on` once (see [Install](/docs/start/install/)).
:::

## Dig deeper

- [Core concepts](/docs/start/concepts/): learn the architecture model of Device, Server, Workspace, Pane and Agent.
- [Workspaces, Tabs and Panes](/docs/using/workspaces/): set up split-Pane layouts and give each Agent its own branch environment with Git Worktree.
- [Agent integrations](/docs/using/agents/): see the list of compatible Agents, lifecycle Hooks and the state-tracking definitions.
- [Remote connections](/docs/using/remote/): reach remote devices over SSH, Direct or P2P.
- [Agent automation](/docs/using/automation/): coordinate Agents with each other through the `condr` CLI.
- [CLI reference](/docs/reference/cli/): the complete manual of commands and options.
- [Troubleshooting](/docs/help/troubleshooting/): common connection drops, state drift and how to diagnose them.
