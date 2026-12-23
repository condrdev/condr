---
title: Common settings
description: Settings sections, interface language, sidebar entries, external editors, default Shell, notifications, and power options
---

Condr's graphical settings are organized by topic, covering appearance, sidebar entries, external editors, default Shell, notifications, and power options. For all configuration keys, see [Configuration reference](/docs/reference/configuration/).

## Settings page

- **Opening Settings**: press `Cmd + ,` on macOS or `Ctrl + ,` on Windows and Linux, or click **Settings** at the bottom of the sidebar. Settings covers the entire main window; click **Back**, press `Esc`, or press the shortcut again to return.
- **Searching**: type the name of a setting in the field at the top, where Settings opens, then press `Enter` or click a result to go to it. English names work in the Chinese interface too. `Cmd + F` on macOS or `Ctrl + F` on Windows and Linux returns to the field, and `Esc` clears it.
- **Two sections**:
  - **App**: local client preferences, including appearance, terminal, sidebar, notifications, power, and shortcuts.
  - **Device**: settings for the Device selected at the top of the section, including general options (default Shell, Shell Integration, startup), network, paired devices, Agent integrations, and Workspace repository settings.

## Interface language

Condr provides English and Simplified Chinese interfaces. By default it follows the system's preferred languages: Simplified Chinese displays Chinese, while all other languages (including Traditional Chinese) display English.

Select English or Simplified Chinese explicitly under **Settings › Appearance** in **Language**; changes take effect immediately without restarting.

The Chinese interface keeps the following items in English:

- Condr concepts such as Workspace, Tab, Pane, and Agent (matching the Chinese documentation).
- Error messages and status details sent by a Server, the operating system, or an Agent.
- The macOS Window menu title, so the operating system continues listing application windows inside it.

## Sidebar top entries

The top of the sidebar contains four entries: **Search**, **Tasks**, **Experts**, and **Forward Ports**.

Each entry can be hidden individually under **Settings › Sidebar**, which also hides it in the collapsed sidebar. Hiding an entry does not disable the underlying feature: pressing `Shift` twice still opens Search, which also locates Tasks, Experts, and Forward Ports.

## External editors

Right-clicking a file in **Files** or **Changes** opens that file in an external editor; the **Open in** button in the title bar opens the entire Workspace Root Directory. Both apply to local Devices only.

Condr detects installed copies of Zed, VS Code, Cursor, and IntelliJ IDEA automatically. To add another editor, define a `[[client.editors]]` entry in `config.toml`:

```toml
[[client.editors]]
name = "Helix"
command = ["hx"]

[[client.editors]]
name = "VS Code Insiders"
command = ["code-insiders", "--reuse-window"]
```

- **`name`**: label displayed in the **Open in** menu.
- **`command`**: executable and leading arguments; Condr appends the target path as the final argument.
- **Applying edits**: restart the window after editing `config.toml` manually. Condr stores each repository's last selected editor in `[[client.workspace_editors]]`, which does not require manual editing.

## Default Shell

New terminal Panes use the system default Shell unless configured otherwise:

- **Graphical interface**: open **Settings › General** and enter the target Shell (such as `/opt/homebrew/bin/fish` or `zsh -l`) in the Shell field under **Terminal**. A program that cannot be found is reported beside the field and not saved.
- **Configuration file**: add the following to `config.toml`:

```toml
[server.terminal]
shell = "/opt/homebrew/bin/fish"
```

The value is a command line, so the Shell can take arguments. For example, Cmder on Windows:

```toml
[server.terminal]
shell = 'cmd /k "%OneDrive%\Apps\Cmder\vendor\init.bat"'
```

A login zsh on macOS:

```toml
[server.terminal]
shell = "zsh -l"
```

- **Quotes**: quote an argument that contains spaces. Windows recognizes double quotes only; macOS and Linux follow POSIX shell quoting. A program path with spaces works without quotes.
- **Variables**: `%NAME%` expands on Windows; `$NAME`, `${NAME}` and a leading `~` expand on macOS and Linux. A variable that is not set stays as written.
- **Shell integration**: bash, and PowerShell on Windows, start without Shell integration when given arguments. zsh and fish keep it.
- **Parentheses in a `cmd /k` path**: `cmd` drops the quotes around a path such as `C:\Program Files (x86)\Cmder\vendor\init.bat`. Add `call` before it: `cmd /k call "C:\Program Files (x86)\Cmder\vendor\init.bat"`.

For [Shell integration](/docs/using/terminal/#shell-integration), terminal find, and other terminal behavior, see [Terminal](/docs/using/terminal/).

## Notifications

Under **Settings › Notifications**, toggle **Enable notifications** to control whether system notifications fire when an Agent finishes, fails, or needs input. Click **Send** beside **Send a test notification** to verify notification permissions and display.

## Keeping the screen awake

Click **Keep the screen awake** at the bottom of the sidebar, or enable the switch under **Settings › Power**, to prevent the local machine from blanking the screen, locking, or sleeping while idle waiting on Agents.

## Keyboard shortcuts

Modify window shortcuts or configure `Option` as Meta on macOS under **Settings › Shortcuts**. For the full default keymap and customization syntax, see [Keyboard shortcuts](/docs/reference/keybindings/) and [Changing shortcuts](/docs/reference/keybindings/#changing-shortcuts).
