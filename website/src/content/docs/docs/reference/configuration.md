---
title: Configuration reference
description: Settings interface, config.toml keys, repository configuration files, environment variables and storage directories by platform
---

Condr organizes configuration into three layers:

- **Client settings**: interface appearance and interaction behavior, applying to the current Device only.
- **Server settings**: terminals, worktrees and remote connections, applying to the Device running the Server.
- **Machine-wide settings**: shared across the entire machine and read by every Condr process on it, such as proxy configuration.

All three layers live in the same `config.toml` file and can be edited through Settings or directly in the file.

## Settings interface

- **Opening and closing**: press `Cmd + ,` on macOS (`Ctrl + ,` on Windows and Linux) from any window. Settings covers the main window; click **Back**, press `Esc`, or press the shortcut again to return.
- **Saving**: option changes write to `config.toml` immediately. Text fields write on focus loss, `Enter`, or clicking **Save**. Any setting that differs from its default shows a reset button beside it.

Navigation has two sections. **App** holds pages for the local Client and stays the same regardless of the selected Device. **Device** holds pages for the Device chosen in the picker at the top of the section (defaulting to the local machine whenever Settings opens); the dot beside the picker indicates connection status, and hovering shows the connection method. Disconnected Devices display no pages until connected.

| Page | Section | Contents |
| :--- | :--- | :--- |
| **Appearance** | App | Interface language, theme (System, Light, Dark), interface font, terminal and code font, separate dark and light terminal color schemes (which derive interface colors), and syntax highlighting for the Preview Pane and Diff Pane |
| **Terminal & Chat** | App | Whether a new Tab opens a terminal or a Chat, what `Enter` does in a Chat while its Agent works, and the **Copy on select** switch for terminals |
| **Sidebar** | App | Visibility toggles for top entries in the left sidebar (Search, Tasks, Experts, Forward Ports) |
| **Notifications** | App | System notifications switch and test notification button |
| **Shortcuts** | App | Rebinding or clearing window shortcuts, configuring **Option as Meta** on macOS, and a read-only list of terminal keys |
| **External apps** | App | Editors offered by **Open in**, and the commands that open folders and reveal files |
| **About** | App | Version information and third-party **Licenses**. **Updates**: current status and next action (Check, Install, Retry or View), automatic check switch and update channel. **Diagnostics**: **FPS monitor** switch. **Locations**: buttons to open the application, config, data, state and log directories. |
| **General** | Device | **Connection** (remote Devices only): connection method, address or Peer-to-peer path, and latency. **Status**: version, uptime, Session counts, operating system, CPU, memory, GPU and disk usage, and recent errors. **Terminal**: default shell for new Panes (empty uses the system default) and **Shell integration** switch. **Startup**: **Start Condr at login** (**Start Condr at boot** on Linux). **Restart Condr** sits at the bottom. |
| **Network** | Device | Proxy used by the Device for Peer-to-peer connections and update checks: **System**, **None** or **Manual** with a proxy URL |
| **Pair device** | Device | **Pair**: pairing code, QR code and pairing link generation (details below). **Devices**: paired Devices with online entries first, each offering **Revoke**. **Connections**: **Peer-to-peer** and **Direct** switches, Direct listen address, and **Restart Condr** when changes await a restart. |
| **Agent integrations** | Device | **Chat**: how long an idle Agent keeps running (**End idle Agents after**). **Orchestration**: status of the Condr Skill. **Hooks**: whether each supported Agent is on the Device's `PATH`, a link to its install page when it is not, and support for OSC 7501. The Skill and Hooks can be installed, updated and uninstalled here. |
| **Workspaces** | Device | List of Workspaces on the Device that belong to Git repositories; opening one edits `.worktreeinclude`, `condr.toml` Setup and Teardown, and run configurations. **Save** (`Cmd + S` or `Ctrl + S`) writes the files and approves the commands, **Cancel** discards edits, and leaving with unsaved edits prompts first. |

Under **Pair** on the **Pair device** page, clicking **Show pairing code** displays the following:

- The left side lists steps for another computer: open **Connect Remote Device**, select **Peer-to-peer** or **Direct**, and enter the one-time pairing code (with a copy button beside it); the right side shows the QR code for the mobile app.
- Clicking **New code** generates a fresh set, and clicking **Copy link** copies the underlying link; the pairing code, QR code and link all expire after 10 minutes. Once a Device pairs, the card shows its name.
- When both Peer-to-peer and Direct are enabled, the card lets the pairing method be switched, updating the QR code and link accordingly. Direct also shows the host and port to enter, where the host can be selected from the list or typed manually. When Condr Cloud is unreachable, Peer-to-peer omits the pairing code and shows link-pasting steps instead.

:::note
When connected to a remote Device over Direct or Peer-to-peer, settings that could break the current connection (proxy under **Network**, and all items under **Connections** on **Pair device**, including **Restart Condr**) are disabled, with hover tooltips explaining why. Change those settings on the Device itself or over SSH. All other settings remain editable, including **Show pairing code** and **Revoke** for any Device other than the current connection.
:::

## The `config.toml` file

The desktop app, Server and `condr` CLI share `config.toml` in the config directory (see [Storage directories and files](#storage-directories-and-files)). Every key is optional and falls back to its built-in default when omitted.

- **Concurrent writes**: Condr reads and writes `config.toml` under a cross-process file lock and preserves existing comments and formatting.
- **When changes apply**:
  - Changes made in Settings usually take effect immediately, except for **Connections** on **Pair device** and the Peer-to-peer proxy.
  - Manual edits to `[client]` and its sub-tables take effect after restarting the window.
  - Manual edits to `[server]` and its sub-tables take effect after running `condr server restart` in a terminal.
  - Manual edits to `[network]` require both steps.
- **Syntax error handling**: when `config.toml` contains a syntax or parse error, the window reports the error and falls back to defaults. Until the syntax is fixed and Condr is restarted, Device list changes made in the interface are not saved.

## Client keys

### `[client]` basic preferences

```toml
[client]
appearance = "dark"
language = "zh-CN"
notifications = true
keep_awake = false
keep_running_after_quit = true
fps_monitor = false
```

| Key | Type or values | Default | Description |
| :--- | :--- | :--- | :--- |
| `appearance` | `system` / `light` / `dark` | `dark` | Interface theme mode; invalid values fall back to `dark` |
| `language` | `en` / `zh-CN` / `zh-TW` / `ja` | Unset | Interface language. When unset, follows the system preferred languages, or English when Condr speaks none of them; invalid values are treated as unset. |
| `notifications` | bool | `true` | System notifications toggle covering finished or blocked Agents, program notification requests (OSC 9 or 777), and long-running commands finishing in unfocused Panes |
| `keep_awake` | bool | `false` | Keeps the screen awake and prevents idle system sleep, matching the icon at the bottom of the sidebar |
| `keep_running_after_quit` | bool | `true` | Keeps the local Server, with its terminals and Agents, running after the desktop app quits; `false` stops it on quit |
| `new_tab_opens` | `terminal` / `chat` | `terminal` | What **+**, its shortcut and the first Pane of a new Workspace open; `chat` applies where the Device supports [Chats](/docs/using/chats/) |
| `default_send` | `steer` / `queue` | `steer` | What `Enter` does in a [Chat](/docs/using/chats/#messages) while its Agent works, matching **Default send** under **Settings › Terminal & Chat**; `Cmd/Ctrl + Enter` does the other |
| `fps_monitor` | bool | `false` | Overlays live frame rate and resource usage on the interface |
| `editor` | string | Empty | Name of the editor last used via **Open in**, also serving as the default editor (maintained automatically by Condr) |

### `[client.sidebar]` sidebar entries

```toml
[client.sidebar]
search = true
tasks = true
experts = true
ports = true
```

| Key | Type | Default | Description |
| :--- | :--- | :--- | :--- |
| `search` | bool | `true` | **Search** entry |
| `tasks` | bool | `true` | **Tasks** entry |
| `experts` | bool | `true` | **Experts** entry |
| `ports` | bool | `true` | **Forward Ports** entry |

Setting a key to `false` hides the corresponding entry without affecting the feature itself.

### `[client.interface]` interface font

```toml
[client.interface]
font_family = "Segoe UI"
font_size = 14
```

| Key | Type or values | Default | Description |
| :--- | :--- | :--- | :--- |
| `font_family` | string | System interface font | Font family of the interface and Chats, matching **Font** under **Interface font**. Empty uses the default font; an uninstalled family, or on Linux a family whose embedded bitmaps cannot be rendered, renders with the default font while keeping the saved value and showing a notice under the dropdown. |
| `font_size` | 10 ~ 24 | `14` | Font size of the interface and Chats, in pixels; the rest of the interface scales with it. Floating-point values round to the nearest integer, and out-of-range values clamp to the bounds. |

### `[client.terminal]` terminal display

```toml
[client.terminal]
font_family = "Cascadia Mono"
font_size = 14
dark_color_scheme = "Dracula"
light_color_scheme = "Catppuccin Latte"
macos_option_as_meta = "left"
copy_on_select = true
```

| Key | Type or values | Default | Description |
| :--- | :--- | :--- | :--- |
| `font_family` | string | `JetBrains Mono NL` (bundled with Condr) | Font family of terminals and code, matching **Font** under **Terminal and code font**. Code covers the Preview Pane, the Diff Pane, and code blocks, diffs, commands and their output in Chats. Empty uses the default font; an uninstalled family, or on Linux a family whose embedded bitmaps cannot be rendered, renders with the default font while keeping the saved value and showing a notice under the dropdown. |
| `font_size` | 6 ~ 24 | `14` | Font size of terminals and code, in pixels; floating-point values round to the nearest integer, and out-of-range values clamp to the bounds |
| `dark_color_scheme` | string | Empty | Terminal Color Scheme in dark mode, matching an entry in **Dark colors**. Interface colors in dark mode derive from this scheme; empty, unrecognized or light schemes fall back to the default dark palette. Programs querying terminal colors (OSC 10/11 or light/dark mode) receive the active mode's scheme; when multiple desktop clients connect to one Device, the last to connect, change schemes or switch modes takes precedence. |
| `light_color_scheme` | string | Empty | Terminal Color Scheme in light mode, matching an entry in **Light colors**; empty, unrecognized or dark schemes fall back to GitHub Light Default |
| `macos_option_as_meta` | `off` / `left` / `right` / `both` | `off` | macOS only: selects which `Option` key sends Meta (`Esc` plus the key) instead of typing a character; invalid values fall back to `off`, see [Option as Meta](/docs/reference/keybindings/#option-as-meta) |
| `copy_on_select` | bool | `false` | Copies terminal text to the clipboard as soon as it is selected, matching **Copy on select** under **Settings › Terminal & Chat**, see [Links and text selection](/docs/using/terminal/#links-and-text-selection) |

### `[client.code]` code views

```toml
[client.code]
theme = "Dracula"
```

| Key | Type or values | Default | Description |
| :--- | :--- | :--- | :--- |
| `theme` | string | Empty | Syntax highlight theme for Preview Pane and Diff Pane, matching an entry in **Highlight theme**; when empty or unrecognized, light mode uses GitHub Light and dark mode uses GitHub Dark |

### `[client.keybindings]` window shortcuts

```toml
[client.keybindings]
split-right = ["cmd-d", "cmd-\\"]
toggle-zoom = []
```

Each entry replaces an action's default keys on the current platform; `[]` clears all keys, and omitted actions keep their defaults. **Settings › Shortcuts** writes to this table and stores only entries that differ from the defaults.

- **Key syntax**: join modifiers (`cmd`, `ctrl`, `alt`, `shift`) and a key with `-`, such as `cmd-shift-d`, `alt-shift-=` or `f6`. On Windows and Linux, `cmd` refers to the Windows or Super key.
- **Conflict resolution**: a configured key is removed from any action's defaults. When two entries specify the same key, the action listed earlier in the table below keeps it.
- **Ignored keys**: unparseable keys, keys without `cmd`, `ctrl` or `alt` (unless an F-key), and macOS system-reserved chords (`cmd-q`, `cmd-h`, `cmd-alt-h`, `cmd-m`, `cmd-ctrl-f`) are ignored. Other keys in the same list remain active, and **Shortcuts** explains the reason under the action. Non-list values keep defaults.
- **Applying edits**: restart the window after editing this table manually.

| Group | Action names |
| :--- | :--- |
| Application | `open-settings`, `open-first-run-setup`, `toggle-sidebar`, `toggle-right-sidebar`, `open-git-graph`, `toggle-tasks`, `toggle-experts`, `toggle-ports`, `new-task`, `search-actions`, `go-to`, `go-back`, `go-forward` |
| Devices | `connect-remote-device`, `reconnect-device` |
| Workspaces | `next-workspace`, `previous-workspace`, `new-workspace`, `rename-workspace`, `run`, `edit-run-configurations`, `close-workspace` |
| Agents | `next-agent`, `previous-agent` |
| Tabs | `new-tab`, `next-tab`, `previous-tab`, `rename-tab`, `close-tab`, `go-to-tab-1` … `go-to-tab-9` |
| Panes | `find`, `split-right`, `split-down`, `close-pane`, `toggle-zoom`, `focus-left`, `focus-right`, `focus-up`, `focus-down`, `resize-left`, `resize-right`, `resize-up`, `resize-down`, `swap-left`, `swap-right`, `swap-up`, `swap-down` |

`open-first-run-setup`, `open-git-graph`, `toggle-tasks`, `toggle-experts`, `toggle-ports`, `new-task`, `go-back`, `go-forward`, `run`, `edit-run-configurations`, all actions in Devices, creating/renaming/closing Workspaces, renaming/closing Tabs and all Pane swaps have no default keys and must be bound manually. Pressing `Shift` twice to open [Search](/docs/reference/keybindings/#search) is not in this table and cannot be changed.

### `[client.updates]` software updates

```toml
[client.updates]
auto_check = true
channel = "stable"
```

| Key | Type or values | Default | Description |
| :--- | :--- | :--- | :--- |
| `auto_check` | bool | `true` | Automatic update checks (first check 5 seconds after startup, then every 5 hours). On macOS and Windows, newer builds download in the background and nothing installs until **Install** is clicked. |
| `channel` | `stable` / `nightly` | Channel of the current build | Update channel followed by the desktop app and `condr server upgrade`; see [Update channels](/docs/start/install/#update-channels) |

### `[[client.servers]]` remote Device list

```toml
[[client.servers]]
name = "build-box"
address = "ssh://rocky@build-box"

[[client.servers]]
name = "home"
address = "tcp://<device key>@192.168.1.20:2637"
```

An array of tables stores saved remote Devices:

- `name`: Device name shown in the sidebar and targeted by `condr --device <name>`.
- `address`: connection address starting with `ssh://`, `tcp://` or `p2p://` (without a one-time invite). Format details are in [Remote connections](/docs/using/remote/).
- `auto_connect`: whether the desktop app connects automatically at startup; defaults to `true`. Disconnecting manually writes `auto_connect = false` so the next launch stays disconnected; reconnecting removes the key.

:::note
This list is maintained automatically by the desktop app and read-only for the CLI. If one entry's address fails to parse, Condr skips that entry, reports an error, and connects the remaining Devices normally.
:::

### `[[client.editors]]` external editors

```toml
[[client.editors]]
name = "Helix"
command = "wezterm start hx"

[[client.editors]]
name = "VS Code Insiders"
command = "code-insiders --reuse-window"
```

Adds an external editor to the **Open in** menu:

- `name`: label shown in the menu.
- `command`: the program and its arguments on one line. The target file or directory path takes the place of `{path}`, or is appended as the final argument without one.

Entries can also be managed under **Settings › External apps**. Manual edits take effect after restarting the window. Per-project editor selections are stored in `[[client.workspace_editors]]` (maintained automatically by Condr; manual editing is not recommended). See [External editors](/docs/using/preferences/#external-editors) for examples.

### `[client.file_manager]` file manager

```toml
[client.file_manager]
open = 'C:\Tools\XYplorer\XYplorer.exe'
reveal = 'C:\Tools\XYplorer\XYplorer.exe /select={path}'
```

| Key | Type | Default | Description |
| :--- | :--- | :--- | :--- |
| `open` | string | Empty | Command that shows the contents of a folder; when empty, the system file manager is used |
| `reveal` | string | Empty | Command that shows a file or folder selected inside its parent folder; when empty, `open` opens the parent folder, or the system file manager is used if `open` is empty too |

Commands follow the same rules as `[[client.editors]]`. Single quotes keep Windows backslashes as written. Both can also be set under **Settings › External apps**; manual edits take effect after restarting the window. See [File manager](/docs/using/preferences/#file-manager) for examples.

## Server keys

Server configuration is read on startup. Run `condr server restart` after manual edits to apply changes.

### `[server]` network listening

```toml
[server]
listen = "0.0.0.0:2637"
```

| Key | Type or format | Default | Description |
| :--- | :--- | :--- | :--- |
| `listen` | `IP:PORT` | Empty | Extra TCP listen address for Direct connections (must be an IP address; hostnames are not resolved). When empty, the Server does not listen on TCP and accepts local socket connections only; `condr server start --listen` writes this key. |

### `[server]` worktree location

```toml
[server]
worktree_root = "~/worktrees"
```

| Key | Type or format | Default | Description |
| :--- | :--- | :--- | :--- |
| `worktree_root` | path | Empty | Default root directory for Managed Worktrees |

Path form determines the resulting directory structure:

| Path form | Resolution rule | Directory example |
| :--- | :--- | :--- |
| Unset | Beside the repository directory | `<repo>.worktrees/<branch>` |
| Absolute path or starting with `~` | Grouped by repository under the specified root | `<root>/<repo>/<branch>` |
| Relative path | Inside each repository's root | `<repo>/<root>/<branch>` |

Characters in the branch name other than letters, digits, `.`, `_` and `-` are replaced with `-`. With the example above, branch `feat/login` of repository `my-app` maps to `~/worktrees/my-app/feat-login`.

`condr worktree create` places new worktrees using this rule; **Location** in the Create Worktree dialog starts from this path, after which the desktop app remembers the last chosen location per repository.

### `[server.p2p]` Peer-to-peer connections

```toml
[server.p2p]
enabled = true
```

| Key | Type | Default | Description |
| :--- | :--- | :--- | :--- |
| `enabled` | bool | `false` | Enables Peer-to-peer; `condr server start --p2p` writes `true` |

### `[server.terminal]` terminal environment

```toml
[server.terminal]
shell = "/opt/homebrew/bin/fish"
shell_integration = true
```

| Key | Type | Default | Description |
| :--- | :--- | :--- | :--- |
| `shell` | string | Empty | Command line that starts the default shell in new Panes: a program, by path or name, and any arguments. See [Default Shell](/docs/using/preferences/#default-shell) for quoting and variables. When empty, Unix reads `$SHELL`, and Windows checks `pwsh.exe`, `powershell.exe` and `%ComSpec%` in order. |
| `shell_integration` | bool | `true` | Loads [Shell integration](/docs/using/terminal/#shell-integration) into zsh, bash, fish, and PowerShell and Git Bash on Windows; applies to subsequent new Panes |

Changing the default shell under **Settings › General** takes effect immediately for new Panes without restarting the Server.

### `[server.chat]` Chats

```toml
[server.chat]
idle_minutes = 480
```

| Key | Type | Default | Description |
| :--- | :--- | :--- | :--- |
| `idle_minutes` | integer | `180` | Minutes an [idle Agent](/docs/using/chats/#running-and-restarting) in a Chat keeps its process; `0` never ends it |

## Machine-wide keys

Tables without a `client` or `server` prefix are shared by every Condr process on the machine. In Settings, they are modified through that machine's Server in the same way as Server settings.

### `[network.proxy]` proxy

```toml
[network.proxy]
mode = "manual"
url = "http://user:password@proxy:8080"
```

| Key | Type or values | Default | Description |
| :--- | :--- | :--- | :--- |
| `mode` | `system` / `none` / `manual` | `system` | `system` checks `HTTPS_PROXY` (or `ALL_PROXY`) and `NO_PROXY` first, then falls back to Windows or macOS system proxy settings; `none` disables proxying; `manual` uses `url` |
| `url` | `http://` or `https://` URL | Empty | Proxy address used in `manual` mode, optionally including `user:password@` for authentication. Retained when switching modes; an empty `url` in `manual` mode disables proxying. |

Proxy settings apply to the Server's Peer-to-peer relay connections, update checks and downloads in the desktop app, and `condr server upgrade`. Peer-to-peer requires a Server restart to apply changes; the desktop app applies them immediately.

## Repository configuration files

The root directory of a Git repository can contain two repository-level files for Managed Worktree preparation and run configurations:

- `condr.toml`: declares `[worktree]` `setup` and `teardown` commands, `[run]` run configurations, and Windows overrides `[windows.worktree]` and `[windows.run]`.
- `.worktreeinclude`: lists Git-ignored files to copy into new worktrees using `.gitignore` pattern syntax.

See [condr.toml](/docs/using/worktrees/#condrtoml) for the complete format and behavior.

## Environment variables

| Variable | Description |
| :--- | :--- |
| `CONDR_LOG` | Log filter in `tracing` EnvFilter syntax (such as `debug` or `condr_server=trace`). Default: `warn,condr_core=info,condr_client=info,condr_host=info,condr_server=info,condr_gui=info,iroh::net_report=error` |
| `CONDR_LOG_DIR` | Custom log directory |
| `CONDR_CONFIG_DIR` | Custom configuration directory |
| `CONDR_DATA_DIR` | Custom persistent data directory |
| `CONDR_STATE_DIR` | Custom state directory (window state and Session Snapshots) |
| `CONDR_RUNTIME_DIR` | Custom runtime directory (local Server default socket and single-instance lock for the desktop app) |
| `CONDR_SOCKET_PATH` | Custom local IPC path for the local Server (Unix domain socket or Windows named pipe) |
| `CONDR_DEVICE` | Default target Device name for `--device` |
| `CONDR_VERSION` | Version downloaded by the install script (such as `nightly` or `v0.1.0`) |
| `CONDR_INSTALL_DIR` | Target binary directory for the install script and `condr server install` |
| `CONDR_INSTALL_ARGS` | Extra arguments passed by the Windows install script to `condr server install` (such as `--force`) |

:::note
The Server inherits the environment variables of the process that starts it and does not read shell profiles on its own. Running `CONDR_LOG=debug condr server restart` in a terminal restarts the Server with debug logging. After editing `.zshrc` or `.bashrc`, run `condr server restart` in a terminal that has loaded the updated profile; **Restart Condr** in Settings retains the previous Server's environment.
:::

Environment variables injected into every Pane are listed in [Agent orchestration](/docs/using/automation/).

## Storage directories and files

### Directories by platform

| Category | Linux | macOS | Windows |
| :--- | :--- | :--- | :--- |
| Config (`config.toml`) | `~/.config/condr` | `~/Library/Application Support/condr` | `%APPDATA%\condr` |
| Data (Device key, paired list, `server.sqlite`) | `~/.local/share/condr` | `~/Library/Application Support/condr` | `%LOCALAPPDATA%\condr` |
| State (Session Snapshot, window state) | `~/.local/state/condr` | `~/Library/Application Support/condr` | `%LOCALAPPDATA%\condr` |
| Logs | `~/.local/state/condr` | `~/Library/Logs/condr` | `%LOCALAPPDATA%\condr` |
| Runtime (socket and temporary files) | `$XDG_RUNTIME_DIR/condr` | `$TMPDIR/condr` | `%LOCALAPPDATA%\condr\runtime` |
| Binary (`condr` executable) | `~/.local/opt/condr` | `~/.local/opt/condr` | `%LOCALAPPDATA%\Programs\Condr` |

- **XDG conventions**: Linux honors `XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `XDG_STATE_HOME`. When `XDG_RUNTIME_DIR` is unset, runtime files fall back to `~/.local/share/condr/runtime`.
- **Settings shortcut**: open **Settings › About › Locations** and click **Open** beside any directory.

### Core files

| File | Directory | Purpose | Effect of removal |
| :--- | :--- | :--- | :--- |
| `config.toml` | Config | Shared configuration for desktop app, Server and CLI | All settings revert to defaults and the saved remote Device list is cleared |
| `device-key` | Data | Device Ed25519 key pair | Next startup generates a new key pair; existing peer Devices must pair again |
| `authorized-clients.json` | Data | Paired Device list (JSON array, one entry per Device) | Paired Devices are refused on next connection and must pair again |
| `server.sqlite` | Data | Server database storing Tasks, Teams, group chats with their messages, approved repository commands, and the messages queued in Chats | Remove only while the Server is stopped; removing it loses those records |
| `updates/` | Data | Downloaded update packages (macOS and Windows only) | Downloaded again on the next update check |
| `condr-server-<id>.snapshot` | State | Session Snapshot (Workspace, Tab and Pane layout) | Remove only while the Server is stopped; next startup discards Session layout (disk files and worktrees remain) |
| `condr-gui.state` | State | Window position and size, sidebar widths and per-Workspace View state | Window resets to default size and layout |
| `condr-server-<id>.<date>.log` | Logs | Server log (rotated daily; latest 7 files kept) | No direct effect |
| `condr-gui.<date>.log` | Logs | Desktop app log (rotated daily; latest 7 files kept) | No direct effect |
| `condr-server-<id>.stderr` | Logs | Background Server stderr output and uncaught panic traces | No direct effect |

:::caution
`device-key` is a sensitive credential. On Linux and macOS, permissions must be `0600` (owner read and write only); if group or other users have read access, Condr refuses to load it. On Windows, Condr automatically restricts the file ACL to the owner and SYSTEM.
:::

## Related documentation

- [Common settings](/docs/using/preferences/)
- [Keyboard shortcuts](/docs/reference/keybindings/)
- [Remote connections](/docs/using/remote/)
- [CLI reference](/docs/reference/cli/)
- [Troubleshooting](/docs/help/troubleshooting/)
