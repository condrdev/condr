---
title: Installation and updates
description: Desktop app and Headless Server installation, autostart, update channels, upgrades, and uninstallation
---

Condr ships in two deployment forms: the desktop app for interactive local development, and the Headless Server for remote or GUI-less machines.

## Deployment forms

| Form | Use case | Components |
| :--- | :--- | :--- |
| Desktop app | Daily local development and interaction | Graphical interface and bundled Server |
| Headless Server | Remote servers, cloud hosts, GUI-less containers, and development machines | `condr` CLI and Server only |

## Desktop app

The desktop app bundles the Server and starts it automatically when the app launches, with no separate background service to configure. To access the machine from another Device, see [Remote connections](/docs/using/remote/).

Installers for each platform are available on the [download page](/download/):

| Platform | Architecture | Package |
| :--- | :--- | :--- |
| macOS | Apple Silicon | `.dmg` |
| Windows | x86_64 | `.exe` |
| Linux | x86_64 / arm64 | `.AppImage` |

### Platform requirements

- **macOS**: requires macOS 13 or later.
- **Windows**: the installer is not code-signed yet. If SmartScreen prompts, click **More info › Run anyway**.
- **Linux**: make the AppImage executable and run it:

```sh
chmod +x condr-*-linux-*.AppImage
./condr-*-linux-*.AppImage
```

:::tip
If the environment lacks FUSE support, pass `--appimage-extract-and-run` to extract and run directly:

```sh
./condr-*-linux-*.AppImage --appimage-extract-and-run
```
:::

## Headless Server

Environments without a graphical interface need only the `condr` CLI and Server.

### Install script

- **Linux and macOS**:

```sh
curl -fsSL https://condr.dev/install.sh | sh
```

- **Windows (PowerShell)**:

```powershell
irm https://condr.dev/install.ps1 | iex
```

The install script places the binary in the following directory and adds it to `PATH`:

- **Linux and macOS**: `~/.local/opt/condr`
- **Windows**: `%LOCALAPPDATA%\Programs\Condr`

Reopen the terminal and verify the installation:

```sh
condr --version
```

### Startup

Start the Server:

```sh
condr server start
```

The Server runs in the background; closing the terminal does not stop it. If the Server exits unexpectedly, it restarts automatically.

### Autostart

To start the Server automatically at login (or at boot on Linux) so other Devices and the mobile app can reconnect after a restart, run:

```sh
condr server autostart on
```

Run `condr server autostart off` to disable it. The desktop app provides the same switch in **Settings › General** under **Startup**: **Start Condr at login** (labeled **Start Condr at boot** on Linux).

On Linux, this registers a systemd user unit and enables linger, which may prompt for a password. On macOS, it adds a LaunchAgent and the system shows a background item notification.

### Stop on quit

Quitting the desktop app leaves the local Server running, along with its terminals and Agents. To stop them on quit, turn off **Keep terminals and Agents running after quit** in **Settings › General** under **Startup**. If an Agent is working or waiting for you, Condr asks before quitting.

The next start restores the layout and resumes Agent conversations; other programs running in terminals end. While the Server is stopped, other Devices and the mobile app cannot connect to this machine. Remote Servers are not affected.

### Install options

Environment variables and flags select the update channel, pin a version, or force a reinstall:

- **Linux and macOS**:

```sh
# Switch to the daily Nightly build
curl -fsSL https://condr.dev/install.sh | CONDR_VERSION=nightly sh

# Install a specific version
curl -fsSL https://condr.dev/install.sh | CONDR_VERSION=v0.1.0 sh

# Force-reinstall the current version
curl -fsSL https://condr.dev/install.sh | sh -s -- --force
```

- **Windows (PowerShell)**:

```powershell
# Switch to the daily Nightly build
$env:CONDR_VERSION = 'nightly'; irm https://condr.dev/install.ps1 | iex

# Install a specific version
$env:CONDR_VERSION = 'v0.1.0'; irm https://condr.dev/install.ps1 | iex

# Force-reinstall the current version
$env:CONDR_INSTALL_ARGS = '--force'; irm https://condr.dev/install.ps1 | iex
```

## Update channels

By default, Condr checks for updates in the background every 5 hours and downloads newer versions automatically on macOS and Windows. The current status and manual check are under **Settings › About** in the **Updates** section.

| Channel | Characteristics | Use case |
| :--- | :--- | :--- |
| **Stable** | Tested stable releases (default) | Daily use and production |
| **Nightly** | Daily builds from the `main` branch with the latest changes | Feature testing and issue verification |

## Upgrades

:::note
Running the same version on the client and the Server is recommended. When the two sides differ in version but share a compatible protocol, the Device icon in the sidebar turns amber. When the protocol is incompatible, the connection is refused.
:::

### Desktop app

On macOS and Windows, Condr downloads new versions automatically. When **Updates** under **Settings › About** reports a downloaded release, click **Install**: Condr quits and opens the same installer available from the download page. On macOS, drag Condr into Applications to replace the previous copy and reopen it; on Windows, complete the installer steps. On Linux, click **View** to download the new AppImage.

Installing a manually downloaded package over the existing copy is also supported. Both methods handle the previous Server as follows:

- **Windows**: the installer stops the previous Server automatically, and launching the new client starts the updated Server. If an Agent is working, Condr asks for confirmation before opening the installer.
- **macOS and Linux**: the previous Server continues running after installation. The new client prompts to restart the Server on launch; a restart can also be triggered later from **Settings › General** via **Restart Condr**.

### Headless Server

```bash
condr server upgrade
```

This command downloads the latest `condr` binary from the configured Update Channel (use `--channel nightly` or `--channel stable` to pick another), verifies it against the published checksum, and installs it in place. When the installed version is already current, it reports so and exits (`--force` reinstalls). Re-running the install script has the same effect.

When a running Server is detected, the command prompts to restart it (`--restart --yes` restarts without prompting):

- **Immediate restart**: switches to the new version immediately.
- **Deferred restart**: keeps the current Server running until restarted manually.

### Restart impact

Restarting the Server terminates all running Pane processes, then restores the Workspace, Tab, and Pane layout from the Session Snapshot. Agents with Hooks installed resume their conversations automatically; see [Core concepts](/docs/start/concepts/) and [Agent integrations](/docs/using/agents/).

## Uninstallation

Uninstalling removes only the application and executables. Configuration, runtime state, and local logs remain on disk; to remove those directories, see [Storage directories and files](/docs/reference/configuration/#storage-directories-and-files).

### Main application

| Install form | Uninstall steps |
| :--- | :--- |
| Windows desktop app | Uninstall under system **Settings › Apps › Installed apps**. The installer disables autostart, stops the background Server, and removes environment variables automatically. |
| macOS desktop app | Move `Condr.app` to the Trash, then run the cleanup command below. |
| Linux desktop app | Delete the `.AppImage` file, then run the cleanup command below. |
| Headless Server | Run the cleanup command directly. |

### CLI and background service

In a system terminal outside Condr, run:

```sh
condr server uninstall
```

After confirmation, this command stops the running Server, disables autostart if it points to this `condr` binary, and removes the binary along with its `PATH` entry. Pass `--yes` in scripts to skip confirmation (`condr server uninstall --yes`).
