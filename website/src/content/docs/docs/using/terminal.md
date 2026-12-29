---
title: Terminal
description: Terminal find, Shell Integration, image paste, file drop, inline images, and process termination
---

Condr's terminal Panes use Ghostty's `libghostty-vt` core and support scrollback find, Shell Integration, remote image paste, file drop, and kitty graphics protocol rendering.

## Find

The shortcut to open find is `Cmd + F` on macOS and `Ctrl + Shift + F` on Windows and Linux; **Find** is also available in the Pane menu. A search bar appears at the top right of the Pane and searches the Pane's entire history, including lines scrolled off screen:

- **Highlights and match count**: all matches appear on a slightly raised background, while the selected match uses the accent background with bold text; both follow the active Color Scheme and light or dark mode. The bar displays the match count, formatted as `3/17` once a match is selected, with a trailing `+` while still searching.
- **Navigating matches**: `Enter` jumps to the previous match (upward into history), and `Shift + Enter` jumps to the next match (downward toward recent output). The viewport scrolls only when the match is off screen.
- **Closing**: `Esc` or clicking **×** closes find and returns keyboard focus to the terminal.
- **Matching**: plain-text search, case-insensitive for English letters. For regular expressions, read scrollback from the command line and filter it: `condr pane read <pane> --lines 5000 | grep -E '…'`.

Find state belongs to the Pane, like its scroll position: another window displaying the same Pane shows the same search, and stepping through matches scrolls the Pane everywhere it is displayed, including the mobile app.

## Shell integration

Condr loads a small integration script into zsh, bash, or fish started in new Panes (PowerShell and Git Bash on Windows), adding invisible markers around prompts and commands:

- **Prompt jumps**: while the Shell sits at a prompt, jump between prompts with `Cmd + ↑` and `Cmd + ↓` on macOS, or `Ctrl + ↑` and `Ctrl + ↓` on Windows and Linux.
- **Long-command notifications**: when a command running for more than 10 seconds finishes in a Pane that is not in view, a system notification fires, including the exit code on failure. Commands executed inside an Agent do not trigger separate notifications and are covered by the Agent's own notifications.
- **Cursor shape**: regardless of how a previous program altered the cursor, prompt input uses a blinking bar, zsh vi command mode uses a blinking block, and running commands use the terminal default cursor.

Existing Shell startup files load normally alongside Condr's script without changing prompt appearance or user settings. Versions of bash earlier than 4.4 (including the version bundled with macOS) cannot mark command boundaries and do not load integration; newer bash installed via Homebrew works normally. bash, and PowerShell on Windows, also load no integration when the [default Shell](/docs/using/preferences/#default-shell) is configured with arguments.

To disable integration, turn off **Shell integration** under **Settings › General**, or set `shell_integration = false` under `[server.terminal]` in `config.toml`. The change applies to Panes created afterward.

## Image paste

When running an Agent on a remote Device, copy a screenshot locally and press the same image-paste key used for local Agents. The shortcut follows the local machine rather than the remote Device: `Ctrl + V` on macOS and Linux, and `Alt + V` on Windows.

Condr uploads the clipboard image to the remote Device (up to 16 MiB) and pastes the remote file path into the command line for the Agent to read.

## File drop

- **Local drops**: dragging files from Finder or File Explorer onto a terminal Pane types their paths at the cursor, quoting paths that contain spaces. Files or folders dragged from **Files** and files dragged from **Changes** insert their full paths in the same way. The Pane shows an outline while hovering and receives keyboard focus on drop.
- **Remote drops**: dragging files onto a remote Device's Pane uploads them to `.condr/drops/` under the Workspace's Root Directory, typing their remote paths once every file finishes uploading; transfer progress appears at the bottom of the right sidebar. If the connection drops during transfer, the upload aborts and no paths are typed.
- **Remote directory rules**: `.condr/drops/` is excluded from Git; name conflicts append a number (such as `notes-2.txt`); uploaded files remain until deleted manually. Folders cannot be dropped onto remote Panes.

## Links and text selection

- **Opening links**: hold the modifier key and click a URL in the terminal to open it in the default browser (`Cmd + left click` on macOS, `Ctrl + left click` on Windows and Linux).
- **Forced text selection**: while `vim` or another program capturing mouse input is running, hold `Shift` and drag to force selection and copy terminal text.
- **Copy on select**: turn on **Copy on select** under **Settings › Terminal & Chat** to copy text as soon as a drag, double-click or triple-click selects it. The selection stays visible, and selecting only blanks leaves the clipboard unchanged. On Windows, `Ctrl + C` still copies while text is selected; press it again to interrupt the program.

## Inline images

Programs that render with the kitty graphics protocol display images directly inside the Pane, including yazi previews, `kitten icat`, viu, OpenCode image previews, image.nvim, snacks.nvim, presenterm, timg, and tools built on ratatui-image. Images scroll with text, animations play, and they appear on remote Devices and the mobile app.

A few programs rely only on environment variables and require explicit flags:

- **chafa**: `chafa -f kitty`
- **Codex**: does not render images in Condr yet, as it checks environment variables only for kitty, Ghostty, or WezTerm.

:::note
Sixel and iTerm2 image protocols are not supported. On Windows, programs run behind the console layer (ConPTY), which does not pass protocol replies back; most programs therefore detect no image support and fall back to text.
:::

## Processes and closing

When a terminal Pane closes or its Shell exits, the Server terminates all processes started in that terminal. Processes that intentionally detached are exempt: processes in their own session on Unix, and processes that broke away from the terminal's Job on Windows.
