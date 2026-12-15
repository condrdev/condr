---
title: Configuration and settings
description: The full guide to configuring Condr, covering Settings and config.toml, every configuration key, environment variables and storage paths on each platform.
---

Condr's configuration is layered:
* **Client settings**: control the front end's appearance and interaction, and apply to the current machine only.
* **Server settings**: control terminal instances, worktrees and remote connection policy, and apply to the host Device that runs the Server.
* **Machine-wide settings**: apply to the whole machine and are read by every Condr process on it, such as the proxy.

All settings are stored in `config.toml`, which you can modify in the graphical interface or edit directly.

---

## Settings

* **Shortcut**: `Cmd + ,` on macOS, `Ctrl + ,` on Windows and Linux, from any window. Settings covers the main window; **Back**, `Esc` or the same shortcut return to what it showed.
* **Auto-save**: changes are written to `config.toml` immediately. A text field writes when it loses focus, when you press Enter or when you click **Save**. A setting that differs from its default has a reset button beside it.

The navigation has two sections. **App** holds this machine's own pages, the same whichever Device is picked. **Device** holds one Device's pages, picked at its top (this machine whenever Settings opens); the dot beside the picker shows the connection and, on hover, how this machine reaches it. A Device that is not connected shows no pages until it connects.

| Page | Section | Description |
| :--- | :--- | :--- |
| **Appearance** | App | Theme (follow system, light or dark), terminal fonts, the terminal colors for dark and for light mode, which the whole interface takes its colors from, and syntax highlighting and font sizes for Preview and Diff |
| **Notifications** | App | System notification toggle and test notification button |
| **Power** | App | Keep display awake (mirrors the coffee cup icon in the sidebar footer) |
| **Shortcuts** | App | Rebind or remove the window shortcuts, choose **Option as Meta** on macOS, and the terminal's own keys (read-only) |
| **Developer** | App | Frame rate display toggle and quick-access buttons for application, config, data, state and log directories |
| **Licenses** | App | Open-source dependencies and license details |
| **About** | App | Version details and updates: where the check stands with its next step (Check, Install, Retry or View), the automatic check toggle and the update channel |
| **General** | Device | **Status**: version, uptime, session metrics (Workspace and Pane counts) and recent errors. **Terminal**: default shell for new Panes (defaults to the system environment if left blank) and the **Shell integration** switch. **Restart Condr** below them |
| **Network** | Device | Proxy settings for Peer-to-peer connections and update checks: **System**, **None** or **Manual** with a custom URL |
| **Pair device** | Device | **Pair**: click **Show pairing code**. The card shows the steps for another computer, which opens **Connect Remote Device**, chooses **Peer-to-peer** or **Direct** and enters the one-time pairing code (with a copy button after it), and beside them a QR code that Condr on a phone scans; **New code** replaces them, **Copy link** copies the link they stand for, and all of them expire after 10 minutes. The card names the device once it pairs. With both Peer-to-peer and Direct on, choose the same one as the other computer; the QR code and the link follow the choice. Direct also shows the host and port to enter: the host is an address this computer offers, picked from the field's list or typed. When Condr Cloud is out of reach, Peer-to-peer shows no pairing code and the steps say to paste the link instead. **Devices**: paired Devices with online ones first, each with **Revoke**. **Connections**: the **Peer-to-peer** and **Direct** switches, Direct's listen address, and **Restart Condr** while a change waits for a restart |
| **Agent integrations** | Device | View hook status for each Agent, with one-click options to install, update or remove them |
| **Workspaces** | Device | A list of the Device's Workspaces that are Git repositories; click one to edit the ignored files a new worktree copies (`.worktreeinclude`), its setup and teardown (`condr.toml`), and its run configurations. **Save** (`Cmd/Ctrl + S`) under them writes them and approves the commands, **Cancel** drops the edits; leaving it with unsaved edits asks first |

> **Access restriction**: when connected over Direct or P2P, settings that affect how other Devices connect to that Device (the proxy under `Network` and everything under **Connections** on `Pairing`, including **Restart Condr**) are disabled to prevent accidental disconnection. Hover over any disabled option to view details. Change them on the Device itself or over SSH. All other settings remain editable, including **Show pairing code** and **Remove** (for any Device except the one currently in use).

---

## The `config.toml` file

The GUI client, the background Server and the `condr` CLI share the `config.toml` in the config directory (see [Storage directories and files](#storage-directories-and-files)). Every field is optional and falls back to its built-in default when absent.

* **Writing**: Condr takes a file lock when writing the config to avoid concurrent writes, and keeps your comments and layout intact.
* **When changes apply**:
  * Changes made in the GUI apply immediately, except for the **Connections** options on the `Pair device` page and the Peer-to-peer proxy.
  * After editing `[client]` or its sub-tables manually, restart the GUI window.
  * After editing `[server]` or its sub-tables manually, run `condr server restart` in a terminal.
  * After editing `[network]` manually, perform both steps.
* **Error fallback**: if the file has a syntax or parse error, Condr reports it in the window and runs on the full set of defaults. Until the error is fixed, changes made in the UI cannot be saved.

---

## Client keys

### `[client]` basic preferences

```toml
[client]
appearance = "dark"
language = "zh-CN"
notifications = true
keep_awake = false
fps_monitor = false
```

| Key | Type / values | Default | Description |
| --- | --- | --- | --- |
| `appearance` | `system` / `light` / `dark` | `dark` | Interface color mode. An invalid value falls back to `dark` |
| `language` | `en` / `zh-CN` | unset | Interface language. Unset follows the system's preferred languages: Simplified Chinese shows Chinese, anything else English. An invalid value counts as unset |
| `notifications` | bool | `true` | System notifications when an Agent finishes a task or needs your confirmation, when a program asks for one (OSC 9 or 777), and when a long shell command ends in a Pane you are not looking at |
| `keep_awake` | bool | `false` | Keep the screen on, and stop the system from sleeping when idle |
| `fps_monitor` | bool | `false` | Overlay the live frame rate and resource usage on the interface |
| `editor` | string | Empty | The editor last used through **Open in**, also the global default (written and maintained by Condr) |

### `[client.terminal]` terminal display

```toml
[client.terminal]
font_family = "Cascadia Mono"
font_size = 13
dark_color_scheme = "Dracula"
light_color_scheme = "Catppuccin Latte"
macos_option_as_meta = "left"
```

| Key | Type / values | Default | Description |
| --- | --- | --- | --- |
| `font_family` | string | `JetBrains Mono NL`, bundled with Condr | The font terminals and the interface's monospace text render with, as the **Font** dropdown lists the families installed. Empty uses the default. A family that is not installed, or on Linux one whose embedded bitmaps Linux cannot draw, renders with the default and stays saved; Settings says so under the dropdown |
| `font_size` | 6 ~ 72 | The interface's base monospace size | In pixels. Fractions are rounded, and out-of-range values are clamped to the nearest bound |
| `dark_color_scheme` | string | Empty | The terminal colours in dark mode: a built-in iTerm2 scheme name, matching the **Dark colors** dropdown exactly. The whole interface takes its colours from it while dark mode shows. Empty, unrecognized or light schemes use the default dark palette. Programs that ask the terminal for its colours (OSC 10/11, or whether it is dark or light) get the scheme of the mode showing; with several desktops on one Device, the last to connect, change its scheme or switch modes decides |
| `light_color_scheme` | string | Empty | The same for light mode, from the **Light colors** dropdown. Empty, unrecognized or dark schemes use GitHub Light Default |
| `macos_option_as_meta` | `off` / `left` / `right` / `both` | `off` | macOS only: which `Option` key sends Meta (`Esc` and the key) instead of typing a character. An invalid value counts as `off`. See [Option as Meta](/docs/reference/keybindings/#option-as-meta) |

### `[client.code]` code views (Preview / Diff)

```toml
[client.code]
theme = "Dracula"
font_size = 14
```

| Key | Type / values | Default | Description |
| --- | --- | --- | --- |
| `theme` | string | Empty | The syntax highlight theme, matching an **Appearance › Syntax** option. When empty or unrecognized, a light interface uses GitHub Light and a dark one uses GitHub Dark |
| `font_size` | 6 ~ 72 | The interface's base monospace size | The font size of code views, with the same bounds and rounding as the terminal |

### `[client.keybindings]` window shortcuts

```toml
[client.keybindings]
split-right = ["cmd-d", "cmd-\\"]
toggle-zoom = []
```

Each entry replaces one action's default keys on this platform; `[]` leaves it no key, and an action without an entry keeps its defaults. **Settings › Shortcuts** writes here, and only what differs from the defaults.

* **Keys**: `cmd`, `ctrl`, `alt` and `shift` joined to a key with `-`, such as `cmd-shift-d`, `alt-shift-=` or `f6`. On Windows and Linux, `cmd` is the Windows or Super key.
* **Taking a key**: an entry takes its keys from any action's defaults. When two entries name the same key, the one earlier in the list below keeps it.
* **Left out**: a key that does not parse, has no `cmd`, `ctrl` or `alt` and is not an F-key, or is one of macOS's own (`cmd-q`, `cmd-h`, `cmd-alt-h`, `cmd-m`, `cmd-ctrl-f`). The rest of the entry still applies, and the Shortcuts page says why under the action. A value that is not a list keeps the defaults.
* Restart the client after editing this table by hand.

| Group | Names |
| --- | --- |
| Application | `open-settings`, `toggle-sidebar`, `toggle-right-sidebar`, `open-git-graph`, `search-actions`, `go-to`, `go-back`, `go-forward` |
| Devices | `connect-remote-device`, `reconnect-device` |
| Workspaces | `next-workspace`, `previous-workspace`, `new-workspace`, `rename-workspace`, `close-workspace` |
| Agents | `next-agent`, `previous-agent` |
| Tabs | `new-tab`, `next-tab`, `previous-tab`, `rename-tab`, `close-tab`, `go-to-tab-1` … `go-to-tab-9` |
| Panes | `find`, `split-right`, `split-down`, `close-pane`, `toggle-zoom`, `focus-left`, `focus-right`, `focus-up`, `focus-down`, `resize-left`, `resize-right`, `resize-up`, `resize-down`, `swap-left`, `swap-right`, `swap-up`, `swap-down` |

The Devices group, Rename and Close for Workspaces and Tabs, New workspace and the Pane swaps have no key until you give them one. `Shift` pressed twice, which opens [Search](/docs/reference/keybindings/#search), is not in this table and cannot be changed.

### `[client.updates]` software updates

```toml
[client.updates]
auto_check = true
channel = "stable"
```

| Key | Type / values | Default | Description |
| --- | --- | --- | --- |
| `auto_check` | bool | `true` | Check for updates automatically (first 5 seconds after the client starts, then every 5 hours). On macOS and Windows a newer version also downloads in the background; nothing installs until you click **Install** |
| `channel` | `stable` / `nightly` | The installed build's channel | Which release stream to follow, in the window and for `condr server upgrade`. See [release channels](/docs/start/install/#release-channels) for how they differ |

### `[[client.servers]]` remote Device list

```toml
[[client.servers]]
name = "build-box"
address = "ssh://rocky@build-box"

[[client.servers]]
name = "home"
address = "tcp://<device key>@192.168.1.20:2637"
```

An array of tables manages the remote Devices:

* `name`: the Device's name in the sidebar, which `condr --device <name>` also uses to route a command.
* `address`: the connection URI, starting with `ssh://`, `tcp://` or `p2p://` (without the one-time invite secret). See [Remote connections](/docs/using/remote/) for each protocol's format.
* `auto_connect`: whether the GUI connects the Device when it starts, `true` when absent. Disconnecting a Device writes `auto_connect = false`, so the next launch leaves it disconnected; connecting it again removes the key.

> The GUI maintains and persists this list; the CLI only reads it. When one entry's URI fails to parse, Condr skips it and reports an error, and the other Devices connect as usual.

### `[[client.editors]]` external editors

```toml
[[client.editors]]
name = "Helix"
command = ["hx"]
```

Registers an external program in the **Open in** submenu of the context menu:

* `name`: the label shown in the menu.
* `command`: the program and its leading arguments. When Condr launches it, the target file or directory path is passed as the last argument.

Restart the client after editing this table by hand. Condr records each project's choice in `[[client.workspace_editors]]` (runtime storage; editing it by hand is not recommended). For more examples, see [Shortcuts and preferences](/docs/using/preferences/#add-an-external-editor-open-in).

---

## Server keys

The Server loads its configuration only on a cold start. After editing it by hand, run `condr server restart` to reload it.

### `[server]` network listening

```toml
[server]
listen = "0.0.0.0:2637"
```

| Key | Type / format | Default | Description |
| --- | --- | --- | --- |
| `listen` | `IP:PORT` | Empty | An extra TCP listen address for Direct connections (a plain IP address; host names are not resolved). When unset, the Server does not listen on TCP and accepts only local socket connections. `condr server start --listen` writes this key back |

### `[server]` worktree location

```toml
[server]
worktree_root = "~/worktrees"
```

| Key | Type / format | Default | Description |
| --- | --- | --- | --- |
| `worktree_root` | path | Empty | The root directory that holds every Git worktree |

How `worktree_root` is written decides where worktrees go on disk:

| Mode | Rule | Layout |
| --- | --- | --- |
| **Unset** | Next to each repository | `<repo>.worktrees/<branch>` |
| **Absolute path / starts with `~`** | Gathered under the given root | `<root>/<repo>/<branch>` |
| **Relative path** | Inside each repository's root | `<repo>/<root>/<branch>` |

*Note: characters in the branch name other than letters, digits, `.`, `_` and `-` become `-`. With the example above, branch `feat/login` of repository `my-app` maps to `~/worktrees/my-app/feat-login`.*

This is where `condr worktree create` puts a worktree, and where Create Worktree's **Location** starts; after that the GUI remembers where you last put each repository's worktrees.

### `[server.p2p]` peer-to-peer connections

```toml
[server.p2p]
enabled = true
```

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `enabled` | bool | `false` | Enable P2P connections through NATs. `condr server start --p2p` sets it to `true` |

### `[server.terminal]` terminal environment

```toml
[server.terminal]
shell = "/opt/homebrew/bin/fish"
shell_integration = true
```

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `shell` | path | Empty | The executable new Panes start. When empty, Unix-like systems read `$SHELL`, and Windows tries `pwsh.exe`, `powershell.exe` and `%ComSpec%` in that order |
| `shell_integration` | bool | `true` | Load Condr's [shell integration](/docs/using/preferences/#shell-integration) into zsh, bash and fish, and PowerShell and Git Bash on Windows. Applies to new Panes |

A shell changed under **Settings › General** applies right away: the next new Pane uses it, with no Server restart.

---

## Machine-wide keys

Tables without a `client` or `server` prefix apply to all Condr processes on the machine. In the GUI, they are managed through that machine's Server just like Server settings.

### `[network.proxy]` proxy

```toml
[network.proxy]
mode = "manual"
url = "http://user:password@proxy:8080"
```

| Key | Type / values | Default | Description |
| --- | --- | --- | --- |
| `mode` | `system` / `none` / `manual` | `system` | `system` checks `HTTPS_PROXY` (or `ALL_PROXY`) and `NO_PROXY`, then falls back to Windows or macOS system proxy settings. `none` disables proxies entirely. `manual` uses the `url` value |
| `url` | `http://` or `https://` URL | Empty | The proxy URL used in `manual` mode, including `user:password@` if authentication is required. Retained when switching to other modes. An empty `url` in `manual` mode disables proxying |

Proxy settings apply to the Server's connection to the Condr relay for Peer-to-peer networking to update checks and downloads in the window, and to `condr server upgrade`. Peer-to-peer applies changes when the Server restarts; the window applies them immediately.

---

## Environment variables

| Variable | Description |
| --- | --- |
| `CONDR_LOG` | Log filter in `tracing` EnvFilter syntax (such as `debug` or `condr_server=trace`). Default: `warn,condr_core=info,condr_client=info,condr_host=info,condr_server=info,condr_gui=info` |
| `CONDR_LOG_DIR` | A custom log directory |
| `CONDR_CONFIG_DIR` | A custom config directory |
| `CONDR_DATA_DIR` | A custom data directory |
| `CONDR_STATE_DIR` | A custom state directory (the window state and the Session Snapshots) |
| `CONDR_RUNTIME_DIR` | A custom runtime directory (the local Server's default socket and the window's single-instance lock) |
| `CONDR_SOCKET_PATH` | A custom IPC path for the local Server (a Unix domain socket or a Windows named pipe) |
| `CONDR_DEVICE` | The default target for `--device` |
| `CONDR_VERSION` | The version the install script fetches (such as `nightly` or `v0.1.0`) |
| `CONDR_INSTALL_DIR` | Where the install script and `condr server install` put the binary |
| `CONDR_INSTALL_ARGS` | Extra arguments the Windows install script passes to `condr server install` (such as `--force`) |

> **Inherited environment**: the Server inherits the full environment of the process that starts it, and never reads shell profiles itself. For example, `CONDR_LOG=debug condr server restart` in a terminal restarts the Server with debug logging. After changing `.zshrc` or `.bashrc`, run `condr server restart` in a terminal that has loaded the new profile; **Restart Condr** in Settings keeps the old Server's environment.

For the variables set in every Pane, see [Agent automation](/docs/using/automation/).

---

## Storage directories and files

### Directories by platform

| Category | Linux | macOS | Windows |
| --- | --- | --- | --- |
| **Config** (`config.toml`) | `~/.config/condr` | `~/Library/Application Support/condr` | `%APPDATA%\condr` |
| **Data** (Device key pair, paired list) | `~/.local/share/condr` | `~/Library/Application Support/condr` | `%LOCALAPPDATA%\condr` |
| **State** (Session snapshot) | `~/.local/state/condr` | `~/Library/Application Support/condr` | `%LOCALAPPDATA%\condr` |
| **Logs** | `~/.local/state/condr` | `~/Library/Logs/condr` | `%LOCALAPPDATA%\condr` |
| **Runtime** (socket / temporary files) | `$XDG_RUNTIME_DIR/condr` | `$TMPDIR/condr` | `%LOCALAPPDATA%\condr\runtime` |
| **Binary** (the `condr` program) | `~/.local/opt/condr` | `~/.local/opt/condr` | `%LOCALAPPDATA%\Programs\Condr` |

* **XDG**: on Linux, `XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `XDG_STATE_HOME` are honored. Without `XDG_RUNTIME_DIR`, runtime files fall back to `~/.local/share/condr/runtime`.
* **Quick access**: **Settings › Developer › Locations** has a button that opens each directory.

### Core files

| File | Category | Purpose | If removed |
| --- | --- | --- | --- |
| `config.toml` | Config | Every window and Server setting | All settings return to their defaults, and the saved remote Device list is emptied |
| `device-key` | Data | This Device's asymmetric key | The next start generates a new key pair and clears the paired list; existing peers must pair again |
| `authorized-clients.json` | Data | The pairing allowlist (a JSON array, one entry per Device) | Paired Devices are refused on their next connection and must pair again |
| `condr-server-<id>.snapshot` | State | The Session structure snapshot (Workspace, Tab and Pane layout) | *Stop the Server first*. The next cold start discards every session context (worktrees checked out on disk are untouched) |
| `updates/` | Data | The newest downloaded update package, macOS and Windows only | Downloaded again on the next check |
| `condr-gui.state` | State | Window geometry, sidebar collapse state and the Tab each Workspace has open | The window resets to its default centered size and layout |
| `condr-server-<id>.<date>.log` | Logs | The Server's running log (rotated daily, the latest 7 kept) | No direct effect |
| `condr-gui.<date>.log` | Logs | The front end's log (rotated the same way) | No direct effect |
| `condr-server-<id>.stderr` | Logs | Output from a background Server crash or an uncaught panic, with its stack | No direct effect |

> **Security and permissions**: the key and the invite are sensitive authentication files. On Linux and macOS their permissions must be `0600` (owner read and write); any group or other read permission makes Condr refuse to load them. On Windows, Condr sets their ACL itself and restricts them to the current user.

:::note[Allowlist format]
Releases up to 0.1.13 kept the allowlist as lines in `authorized-clients`; a newer release converts it to `authorized-clients.json` the first time it opens it, and every pairing carries over.
:::

---

## Further reading

* [Shortcuts and preferences](/docs/using/preferences/): key bindings, external editors and the default terminal shell
* [Remote connections](/docs/using/remote/): end-to-end secure setup of Direct and P2P connections
* [CLI reference](/docs/reference/cli/): command syntax and managing the Server's background lifecycle
* [Troubleshooting](/docs/help/troubleshooting/): common disconnects, permission denials and reading crash logs
