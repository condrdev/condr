---
title: Roadmap
description: Near-term plans, pending items, longer-term plans and directions not planned for Condr
---

This page lists planned features in order of development, without promising specific delivery dates. To support an item or propose a new feature, describe the concrete use case on [GitHub Issues](https://github.com/condrdev/condr/issues).

## Near-term plans

### Port detection

When an Agent starts a development server in a Workspace, Condr lists its listening ports on the corresponding Pane and on the **Forward Ports** page. For remote Devices, clicking a port forwards it to the local machine.

### GitHub integration

Workspaces display the GitHub pull request associated with the current branch, along with PR state and CI check results; clicking opens the PR in a browser. Entering a PR number or URL checks it out as a standalone Managed Worktree. After a PR merges, Condr suggests removing the corresponding Worktree without deleting it automatically.

Creating, merging and reviewing pull requests remain with the Agent and `gh`.

### WSL distributions as Devices

On Windows, WSL 2 distributions connect as standalone Devices, allowing Agents inside them to be detected and report state while Git operates on the Linux side. **Connect Remote Device** lists distributions installed on the local machine.

## Pending items

The following items are under consideration and require more real-world use cases before formal scheduling. Workflow details can be shared in GitHub Issues.

- **Opening an external editor from Diff Pane**: open the current file directly in an external editor from Diff Pane.
- **Starting Agents from the GUI**: list Agents installed on a Device and start one in a Pane with a click.
- **Scheduled execution**: start an Agent on a schedule, or send prompts to a running Agent at configured times.

## Longer-term plans

The following directions are planned after all items above and begin only when their trigger conditions are met.

| Item | Trigger condition |
| :--- | :--- |
| Multi-user collaboration and permissions | Real demand for multiple users sharing a single Server |
| Editor | Reviewing changes frequently requires direct code edits, while remote files cannot be opened in a local editor via **Open in** |
| Built-in browser | Switching between the system browser and Condr to view forwarded ports remains a common friction point |

## Not planned

- **Web client**: Condr provides a native desktop client only and does not port its interface to a browser. Working away from a computer is covered by Peer-to-peer connections and the mobile app.
- **Own conversation loop**: Condr orchestrates native Agent CLIs, does not rebuild their conversation or tool loop, and does not bind to a specific model provider. A [Chat](/docs/using/chats/) is another interface to the same CLI. Voice interaction remains with each CLI.
- **Custom Agents**: Condr integrates only officially supported Agent CLIs and does not provide configuration-based or plugin-based support for arbitrary CLIs, because reliable state detection depends on dedicated, tested Hook integrations. Open an Issue or pull request to request support for a new CLI.
