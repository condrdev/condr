---
title: Install
description: Install the Condr desktop app or the Headless Server, and learn how to start it, manage versions, upgrade smoothly and uninstall.
---

Condr ships in two deployment forms:

| Form | Best for | Components |
| :--- | :--- | :--- |
| **Desktop app** (recommended) | Everyday local development and interaction | GUI + bundled Server |
| **Headless Server** | Remote servers, cloud hosts, GUI-less containers and dev machines | `condr` CLI and Server only |

---

## Desktop app

The desktop app bundles the Server and starts it automatically when the app opens, so there is no background service to configure separately. To connect to this device remotely, see [Remote connections](/docs/using/remote/).

Get the package for your platform from the [download center](/download/):

| Platform | Architecture | Package |
| :--- | :--- | :--- |
| macOS | Apple Silicon | `.dmg` |
| Windows | x86_64 | `.exe` |
| Linux | x86_64 / arm64 | `.AppImage` |

### Platform notes

**macOS**
Requires macOS 13 or later.

**Windows**
The installer is not code-signed yet. If SmartScreen blocks it, click **More info → Run anyway**.

**Linux**
After downloading, make the AppImage executable and launch it:

```sh
chmod +x condr-*-linux-*.AppImage
./condr-*-linux-*.AppImage
```

> **Tip**: if your environment lacks FUSE support, add this flag to extract and run it directly:
> ```sh
> ./condr-*-linux-*.AppImage --appimage-extract-and-run
> ```

---

## Headless Server

In environments without a graphical interface, only the `condr` CLI needs to be installed.

### 1. One-line install

**Linux / macOS**:
```sh
curl -fsSL https://condr.dev/install.sh | sh
```

**Windows (PowerShell)**:
```powershell
irm https://condr.dev/install.ps1 | iex
```

The install script places the binary in the directory below and adds it to your `PATH` automatically:
- **Linux / macOS**: `~/.local/opt/condr`
- **Windows**: `%LOCALAPPDATA%\Programs\Condr`

Reopen your terminal and verify the installation:
```sh
condr --version
```

### 2. Start the service

```sh
condr server start
```

The Server runs as a daemon; closing the current terminal does not affect it.

To have the Server start by itself when you log in (when the machine boots, on Linux), so other devices and your phone reach it after a restart:

```sh
condr server autostart on
```

`condr server autostart off` undoes it, and the desktop app has the same switch under Settings › General. On Linux this registers a systemd user unit and enables lingering, which may ask for your password; on macOS it adds a LaunchAgent, and macOS shows a "Background Items Added" notice. A Server that crashes is started again on its own.

### 3. Advanced install and environment options

Environment variables let you switch release channels, pin a version or force a reinstall:

**Linux / macOS**:
```sh
# Switch to the daily Nightly build
curl -fsSL https://condr.dev/install.sh | CONDR_VERSION=nightly sh

# Install a specific version
curl -fsSL https://condr.dev/install.sh | CONDR_VERSION=v0.1.0 sh

# Force-reinstall the current version
curl -fsSL https://condr.dev/install.sh | sh -s -- --force
```

**Windows (PowerShell)**:
```powershell
# Switch to the daily Nightly build
$env:CONDR_VERSION = 'nightly'; irm https://condr.dev/install.ps1 | iex

# Install a specific version
$env:CONDR_VERSION = 'v0.1.0'; irm https://condr.dev/install.ps1 | iex

# Force-reinstall the current version
$env:CONDR_INSTALL_ARGS = '--force'; irm https://condr.dev/install.ps1 | iex
```

---

## Release channels

By default, Condr checks its channel for updates in the background every 5 hours, and on macOS and Windows downloads a newer version. You can see where it stands, and check by hand, under **Settings › About › Updates**.

| Channel | What it is | Who it is for |
| :--- | :--- | :--- |
| **Stable** | Tested, standard stable releases (default) | Most production and everyday use |
| **Nightly** | Built automatically from the `main` branch every day, with the latest features | Early adopters, feature testing and bug verification |

---

## Upgrading

> **Compatibility note**: the client and Server versions need to match. If the two sides differ in version but the protocol is compatible, the Device's icon in the sidebar turns amber; if the protocol is incompatible, the connection is refused.

### Upgrading the desktop app

On macOS and Windows, Condr downloads the new version for you. When **Settings › About › Updates** says it is ready, click **Install**: Condr quits and opens the installer, the same one you would download yourself. On macOS, drag Condr to Applications to replace the old one, then open it; on Windows, go through the installer's steps. On Linux, click **View** and download the new AppImage.

You can also download the new version yourself and install it over the old one. Either way, the old Server is handled as follows:

- **Windows**: the installer stops the old Server automatically, and the new Server is started when you launch the new client. If an Agent is working, Condr asks before it opens the installer.
- **macOS / Linux**: the old Server keeps running after installation. The new client prompts you to restart the service when it launches; you can also do it later by clicking **Restart Condr** under **Settings › General**.

### Upgrading the Headless Server

```bash
condr server upgrade
```

It downloads the newest `condr` on your update channel (`--channel nightly` or `stable` picks another), checks it against the release's checksums and installs it in place; when this version is already the newest it says so and stops (`--force` installs it again). Running the install script again does the same.

If it finds a Server running, it asks whether to restart it now (`--restart --yes` restarts it without asking):
- **Restart now**: the new version takes effect immediately.
- **Restart later**: the current process keeps running, and the switch completes once you restart it by hand.

> **About the impact of a restart**: restarting the Server interrupts every running Pane process. Afterwards, Condr restores the Workspaces, Tabs and Pane layout from the snapshot. Agents with Hooks configured resume their sessions automatically; see [Workspaces, Tabs and Panes](/docs/using/workspaces/).

---

## Uninstall

Uninstalling removes only the application itself and its executables. **It does not delete your configuration, runtime state or local logs.** To remove the remaining data completely, see [Configuration and settings](/docs/reference/configuration/#storage-directories-and-files) and clean up the directories by hand.

### Step 1: remove the main application

| Install type | How to uninstall |
| :--- | :--- |
| **Windows desktop app** | Uninstall it under **Settings › Apps › Installed apps**. The installer turns Autostart off, stops the background service and cleans up the environment variables automatically. |
| **macOS desktop app** | Move `Condr.app` to the Trash, then run the cleanup command below. |
| **Linux desktop app** | Delete the `.AppImage` file, then run the cleanup command below. |
| **Headless Server** | Run the cleanup command directly. |

### Step 2: remove the CLI and background service

In a regular system terminal, **not a terminal inside Condr**, run:

```sh
condr server uninstall
```

After confirmation, this command stops the running Server process, turns off Autostart if it starts this `condr`, and deletes the `condr` binary together with its `PATH` entry.
*In scripted environments, add `--yes` to skip the interactive confirmation: `condr server uninstall --yes`*
