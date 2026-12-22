---
title: Troubleshooting
description: Server status and log inspection, and symptom-based diagnostics for startup, connections, Agent state, configuration and issue reporting
---

When troubleshooting an issue, check Server status and logs first, then consult the matching symptom section below.

## Server status

On the Device running the Server, run:

```sh
condr server status
```

- **Output fields**: run state, socket path, Device fingerprint, version and protocol number, uptime, Direct listen address, Peer-to-peer status, and counts of Workspaces, Tabs, Panes, Agents, windows and connected Devices.
- **Pending line**: appears when the saved listen address or Peer-to-peer setting differs from the active runtime configuration, indicating that a Server restart is required for changes to apply.
- **Recent errors**: the latest 20 warnings and errors recorded since the Server started, in chronological order.
- **JSON output**: add `--json` for structured JSON suitable for attaching to an Issue.
- **Exit code**: when the Server is not running, the command exits with code `1` and prints the reason.

To inspect a remote Device's status, select that Device at the top of **Settings** and open **General**.

## Logs

| Log category | File pattern | Rotation and retention |
| :--- | :--- | :--- |
| Server log | `condr-server-<id>.<date>.log` | Daily rotation; latest 7 files kept |
| Window log | `condr-gui.<date>.log` | Daily rotation; latest 7 files kept |
| Server stderr | `condr-server-<id>.stderr` | Captures background Server stdout and stderr for diagnosing startup failures or crashes; not rotated |

Default log directories are listed in [Configuration reference](/docs/reference/configuration/#storage-directories-and-files). The directory can also be opened from **Settings › Developer › Locations** by clicking **Open** beside **Logs**.

### Log verbosity

Run the following in an external terminal outside Condr:

```sh
CONDR_LOG=condr_server=debug,condr_core=debug condr server restart
```

- **Execution location**: `condr server restart` cannot run inside a Condr Pane. Because restarting terminates all active Panes, the command is rejected inside Panes.
- **Filter syntax**: `CONDR_LOG` uses `tracing` EnvFilter syntax and replaces the default filter. Setting it to `debug` alone enables debug logs for all dependencies and produces high volume output.
- **Invalid filter fallback**: when the filter fails to parse, Condr falls back to the default filter and adds a warning to Recent errors.
- **Window log level**: the desktop app also reads `CONDR_LOG`. To increase window log verbosity, set the variable in an external terminal before launching the desktop app; a Server started by that window inherits the same environment variables.

## Local Server startup failure

When the window connects locally and finds no running Server, it starts a new instance and waits for it to become ready. On failure, the connection page shows:

```text
The Condr server could not start on this device. Click Connect to try again.
```

The accompanying error details include `condr-server did not become ready`, the `.stderr` file path, and its output since this startup attempt. Common causes include:

- **Device key permissions too broad**: when Direct or Peer-to-peer is enabled, the Server validates and reads the local Device key. On Linux and macOS, if other users can read the key file, `.stderr` logs `… is readable by other users (mode …); make it 0600 or delete it`. Set the file mode to `0600`, or delete the file to regenerate it.
- **Missing `condr` binary**: the error contains `condr is not installed beside condr-gui`. Official desktop releases bundle `condr`; this typically occurs when building the desktop app without building the `condr` binary.

The following configuration problems do not prevent the Server from starting:

- An invalid `[server] listen` format is treated as unconfigured.
- When the Direct listen address is already in use or does not belong to the local machine, the Server starts without Direct and records `failed to listen on tcp://…` under **Settings › General** recent errors and in `condr server status`; change or free the port and restart.
- A Peer-to-peer startup failure does not stop the Server and is logged as `p2p endpoint not bound`.

## Server restarts automatically after stopping

Running `condr server stop` externally while the desktop app remains open causes the window to detect the disconnect after its 0.5-second reconnect interval and start a new Server. To keep the Server stopped, quit the desktop app first, then run `condr server stop`.

## Version mismatch between sides

- **Different builds**: the icon before the Device name turns amber and an amber warning triangle appears on the right of the heading. Hover to compare versions and see update guidance; click to dismiss until that Device's version changes again.
- **Local Server older than the window**: after updating Condr, the window asks whether to restart the local Server. Restarting stops all terminal processes and then restores Workspace layouts and Agent conversations.
- **Incompatible protocols**: the connection is refused, the connection page displays `Condr there and here are different versions. Update both to the same version.`, and the CLI returns error code `protocol_mismatch`. Retrying does not resolve this; both sides must update to matching versions.

After updating both sides, run `condr server restart` in an external terminal on the target Device, or select that Device at the top of **Settings**, open **General** and click **Restart Condr**. That button is available only over local or SSH connections.

## Agent state stays Unknown

Agent state comes exclusively from the Agent itself. Agents supporting the Program Status Protocol report state without installing Hooks (supported versions are listed under [State sources and Hooks](/docs/using/agents/#state-sources-and-hooks)); all other Agents, along with Claude Code and Pi when the Condr Server runs on Windows, report via Hooks. For Hook-based Agents, check the following in order:

1. **Hook status**: run `condr agent hooks status <agent>` (for example, `condr agent hooks status claude`). `missing` requires installation; `outdated` requires reinstallation; `unsupported` indicates a recognition-only Agent for which Condr does not install Hooks and whose state remains Unknown (see [Support levels](/docs/using/agents/#support-levels)). For remote Devices, select the Device at the top of **Settings** and open **Agent integrations**; the `agent hooks` CLI operates on the local machine only.
2. **Pane runtime environment**: Hooks report only inside terminals where `CONDR_ENV=1` is set. Condr does not monitor Agents running in external terminals.
3. **Agent-specific initial behavior**: Codex and Antigravity do not report state before receiving their first prompt; Cursor does not report state while resuming a session, remaining Unknown during that phase.
4. **Codex Hook trust**: Codex requires enabling its hooks feature and trusting the hooks. Condr attempts to configure this during Hook installation; if that does not apply, add `[features] hooks = true` to Codex's `config.toml` and run `/hooks` inside Codex to confirm trust.
5. **Antigravity plugin**: after installing Hook files, enable the `condr` plugin manually inside Antigravity CLI.
6. **Hook path environment variables**: during installation, Condr resolves Hook paths from environment variables such as `CLAUDE_CONFIG_DIR` and `CODEX_HOME`. The CLI uses the current terminal's environment, while Settings uses the Server process's environment. If the Agent runs with different environment variables than at install time, Hooks will not load.

## Agent not found in Pane

- **Server environment source**: launching Condr from the Dock, Finder or a desktop menu reads the login shell environment once on startup, giving the Server the same `PATH` as a terminal. A Server started with `condr server start` inherits that terminal's environment. Run `condr agent available` to list Agents visible to the Server.
- **Restart after environment changes**: after installing a new Agent or updating `PATH`, the Server keeps its startup environment. Run `condr server restart` in a terminal where the new environment is active.
- **Slow login shell startup**: Condr waits up to 5 seconds for the login shell environment. On timeout, it starts with the initial system environment and records a message in the window log.

## Remote Device connection failure

Open the Device's connection page (or view the overlay shown over Panes during reconnection) and match the displayed message against the table below:

| Interface message | Cause and resolution |
| :--- | :--- |
| SSH could not connect. Check your SSH configuration. | Run `ssh user@host` in a terminal to verify login, then run `ssh user@host condr --version`. If `condr` is not found, specify its absolute path in the address as described below. |
| SSH connected, but no Condr server was found. Run `condr server start` on the device. | Condr attempted to start the remote Server without success. Log in to the target Device, run `condr server start` and inspect the terminal output. |
| The device refused the connection. Check that the devices are still paired. | The target Device has not authorized this machine, authorization was revoked, or the remote Device key changed. Run `condr server invite` on the target Device and pair again with a new pairing code. |
| Nothing answers at this address. Check that the address is right and that the Condr server is running. | The remote Server is not running, or the address or port is mistyped. |
| The device did not answer. | The target Device is asleep or offline, or a firewall blocks traffic. Direct, SSH and Peer-to-peer all time out after 10 seconds with no response. |
| Cannot reach that address. Check the network and VPN settings. | Local routing is unavailable or a VPN blocks the connection; check local network and VPN settings. |
| The device closed the connection. Check that the Condr server is running there. | The remote Server stopped, exited unexpectedly or is restarting. |

### SSH cannot find `condr`

`PATH` entries added to shell profiles by the install script are not loaded in non-interactive SSH sessions. Specify the absolute path to `condr` in the SSH address:

```text
ssh://user@host?bin=/home/user/.local/bin/condr
```

Condr invokes system `ssh` non-interactively and cannot prompt for passwords or confirm unknown host keys. Configure key-based authentication (public key or ssh-agent) and add the host key to `known_hosts` beforehand.

### Peer-to-peer connection failure

- **Remote Peer-to-peer state**: run `condr server status` on the remote Device to verify that Peer-to-peer is enabled.
- **Invalid invite**: an error containing `invite unknown, used or expired` indicates that the invite expired or was already used; generate a new invite on the Server.
- **Local Server state**: outbound Peer-to-peer connections route through the local Server. If the error reports `this machine's Server is unreachable`, start the local Server first.
- **Proxy-only networks**: configure a proxy under **Settings › Network**. Default **System** reads `HTTPS_PROXY` or `ALL_PROXY` first, then falls back to Windows or macOS system proxy settings; **Manual** accepts a proxy URL such as `http://user:password@proxy:8080`. When the Server runs as a service it cannot read shell environment variables, so **Manual** is recommended. Peer-to-peer loads proxy settings only at Server startup; click **Restart to apply** after changing them. The `p2p endpoint bound` entry in the Server log shows the active proxy. Such networks usually prevent direct hole punching, so connections continue through the relay.

### Pairing code rejected

The **Connect Remote Device** dialog displays the reason under the pairing code:

| Interface message | Resolution |
| :--- | :--- |
| No device is showing this code | Over Peer-to-peer, no Device has registered this code with Condr Cloud. Verify the code and confirm Peer-to-peer is enabled on the other Device; if it shows no code, click **Paste link** and paste the link instead. |
| This code is wrong | Verify and re-enter the code. Five wrong attempts retire the code. |
| This code was entered wrong too many times; show a new one | Click **New code** on the other Device, or run `condr server invite` again. The original QR code and link remain valid. |
| This code has expired or was already used | Generate a new pairing code on the other Device. |
| That device's Condr is too old for pairing codes; paste its link | Click **Paste link** and paste the link shown on the other Device, or update Condr on that Device. |

## Automatic reconnection rules

- **Initial startup connection failure**: no automatic retry occurs; click **Connect** on the Device's connection page.
- **Dropped established connection**: retries every 0.5 seconds for up to 45 seconds. After 2 seconds of reconnecting, a translucent overlay appears over Panes showing connection status.
- **Wake from system sleep**: when heartbeats receive no response for 10 seconds, the window treats the connection as timed out and starts automatic reconnection.
- **Newer remote protocol**: when a peer keeps sending messages that the current build cannot parse, the window disconnects without retrying and reports `this Device sends messages this build cannot read; update it`.

## Installation and launch

- **Windows SmartScreen prompt**: click **More info** › **Run anyway**. Installers are not code-signed yet.
- **Linux AppImage FUSE dependency**: AppImages require FUSE. On systems without FUSE, launch with `--appimage-extract-and-run`.
- **Repeated launch shows no window**: Condr runs only one desktop app instance at a time; duplicate launches exit silently without raising the existing window. Check the taskbar or other virtual desktops for the running window.
- **Update check failure behind a proxy**: update checks use the proxy configured in **Settings › Network** (`condr.dev` for `stable`, `api.github.com` for `nightly`), and packages for both channels download from `github.com`. If the proxy blocks GitHub, only `stable` can check for updates, and packages cannot download from Condr or the download page; allow `github.com` through the proxy.
- **Windows Pane error 448**: for example, pnpm reporting `untrusted mount point`. This occurs when the Server inherits a parent process's Redirection Guard restriction and passes it to child Panes. Save work in open Panes, then run `condr server restart` in an external standard terminal so the Server restarts in an unrestricted environment.

## Configuration changes not taking effect

- **Applying manual edits**: restart the window after editing `[client]` and its sub-tables; run `condr server restart` in a terminal after editing `[server]` and its sub-tables; perform both steps after editing `[network]`. Changes made in Settings usually apply immediately, except for **Connections** on **Pair device** and the Peer-to-peer proxy.
- **Syntax error in `config.toml`**: on TOML syntax errors, the window reports `Failed to load … Device list changes are disabled; fix the file and restart Condr.`, falls back to default settings, and disables Device list modifications. Fix the syntax and restart the window to recover.
- **External editor warnings on Windows**: when another editor has `config.toml` open, Condr writing to the file may trigger an external modification warning in that editor.

## Issue reporting

When filing an issue on [GitHub Issues](https://github.com/condrdev/condr/issues), include the following details:

1. **Version information**: check the desktop app version under **Settings › About**. For the running Server version, use the `Version` field from `condr server status`; `condr --version` reports only the on-disk binary version, which may differ from the running Server.
2. **Status output**: output of `condr server status --json`.
3. **Log excerpts**: logs around the time of failure (ideally captured after increasing log verbosity and reproducing the issue).
4. **Reproduction steps**: clear sequence of actions.
5. **Remote connection details**: for issues involving remote Devices, include both versions and the connection method in use.

Do not report security vulnerabilities in public Issues; see [Security model](/docs/help/security/#reporting-security-issues).
