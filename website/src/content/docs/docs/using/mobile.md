---
title: Mobile app
description: Requirements, installation, pairing, features, limitations and lost phone handling for Condr on iPhone and Android
---

Condr for iPhone and Android displays every Agent across paired computers, places Agents needing attention first, and opens any Pane to read and reply. The iPhone app is available on the App Store; the Android app is distributed as a standalone APK on GitHub Releases and will move to Google Play with the first stable release.

## Requirements

- An iPhone running iOS 26 or later, or an Android phone running Android 10 or later.
- Condr 0.1.13 or later on each paired computer.

## Installation

### iPhone

Install [Condr from the App Store](https://apps.apple.com/app/condr/id6822124264). It is free, and available in every region except France and mainland China, where the required filing is in progress.

If the TestFlight beta is installed, install the App Store version over it: the beta receives no further builds.

### Android

1. Open the latest [Condr Companion release](https://github.com/condrdev/condr/releases?q=companion) on the phone and download `condr-companion-<version>.apk`.
2. Open the downloaded file and allow installation from the browser when prompted by Android.

To update, install a newer APK directly: every APK is signed with the same key, so existing pairings are preserved.

## Pairing

1. Open **Settings › Pair device** in Condr on the computer.
2. If **Add a phone or computer** indicates that other devices cannot connect yet, click **Allow connections**, then click **Restart**. This enables Peer-to-peer for any network environment; restarting stops all Panes and Agents on that computer. If the phone can reach the computer's IP address directly, enable **Direct** under **Connections** instead.
3. Click **Show pairing code**.
4. On the phone, tap **Pair with Your Computer**, tap **Scan Code** to scan the QR code, and assign a name to the computer.

The QR code is single-use and expires after 10 minutes. When the camera cannot focus on the screen, tap **Enter a Code Instead** and enter the pairing code beside the QR code (also enter the computer's address if only Direct is enabled); to use a link, tap **Paste a Link Instead**, or paste the link straight into the pairing code field so the form switches automatically.

On a computer without the desktop app, run `condr server invite` and scan the printed QR code in a wide enough terminal or enter the printed pairing code; see [Remote connections](/docs/using/remote/) for enabling Peer-to-peer or Direct from the command line. When no computer is available for pairing, tap **No computer to pair? Try Demo** below **Scan Code** to enter demo mode.

## Features

- **Agents**: Lists every Agent on every paired computer, with **Needs you** at the top summarizing Blocked or Error Agents along with their details; tapping any row opens its Pane.
- **Terminals**: The phone acts as a client window on that terminal and resizes it to the phone screen. Clicking or typing in the Pane on the computer restores the computer size; leaving the Pane on the phone also restores the computer size within a few seconds. The soft keyboard is accompanied by a key row above it (`Escape`, `Tab`, `Shift + Tab`, `Control`, arrow keys, `Home`, `End`, `Page Up` and `Page Down`), with swipe to scroll, tap to click or open links, and long-press to select and copy.
- **Chats**: See [Chats on the phone](#chats-on-the-phone).
- **Group chats**: See [Group chats on the phone](#group-chats-on-the-phone).
- **Workspaces**: Open a computer from **Devices** and tap **+** to create a Workspace by opening a folder, cloning a repository, creating a folder, or creating a worktree of an open repository; except for a clone, choose which Agent to start in it. Tap **…** (**⋮** on Android) beside a Workspace, or long-press its name, to open a terminal, create a worktree, rename, pin or close the Workspace, or remove its worktree. Use **Reorder** in the menu at the top right to change the order. Changes appear on the computer as well. To close a terminal, long-press it or use the menu at its top right.
- **Unsupported actions**: Splitting and arranging Panes, editing files and managing Tasks are available only on the computer.
- **App lock**: When enabled, the app requires authentication on launch or when returning after more than 5 minutes in the background (Face ID, Touch ID or passcode on iPhone; fingerprint, face or screen lock on Android). App lock is disabled by default and can be enabled in the app's **Settings**.
- **Language**: The app speaks English, Simplified Chinese, Traditional Chinese and Japanese, and follows the phone's language. To choose another, use **Language** in the app's **Settings**; on Android this requires Android 13 or later.

## Chats on the phone

A [Chat](/docs/using/chats/) shows the same conversation as on the computer, laid out for the phone. Unlike a terminal it has no size, so opening it changes nothing on the computer.

- **Starting**: choose **New Chat** in a Workspace's menu. When creating a Workspace or a worktree with an Agent, **Opens as** selects **Chat** or **Terminal** and keeps the last choice.
- **Reading**: the conversation shows the same rows as on the computer. Tap a row of steps to list them, and a step to read its output or diff. Tap a thumbnail to see the image in full screen, and swipe for the others in the row. To-dos, subagents and background tasks are listed under the button above the text field; tap a subagent or background task to read its output, or **■** to stop it. Long-press a message or an answer to copy it or select part of it, to [edit](/docs/using/chats/#editing-a-message) a message and send it again, or to [fork](/docs/using/chats/#forking-a-conversation) the conversation from the last answer of a turn.
- **Requests**: a permission request, question or plan takes the place of the text field. Collapse it to write first; messages sent meanwhile are queued and do not answer it. One that arrives while you are typing appears as a bar, so that a tap meant for the keyboard cannot answer it.
- **Suggestions**: the message the Agent [suggests next](/docs/using/chats/#messages) stands above the empty field after a turn. Tap it to write it into the field, then send it or change it first.
- **Sending**: while the Agent works, the send button steers the current turn, which Claude Code and Codex support; with other Agents the message waits in the queue. Long-press it to choose between **Steer** and **Queue**, or change what a tap does with **Default Send** in the app's settings. When the field is empty the button interrupts the Agent.
- **Attachments, files and commands**: **+** adds a photo from the camera or the library, or a file, and lists the Agent's commands and Skills. Photos are reduced to 2000 pixels before upload. Typing `/` and `@` works as on the computer.
- **Mode, model and effort**: tap the Agent's icon in the text field. The same sheet has the switches for Fast mode and Ultracode, shows the context in use and has **Compact**.
- **Continue in Terminal and past conversations**: the menu at the top right moves a conversation from a Chat to a terminal, or back with **Continue in Chat**, and a Workspace's menu has **Past Conversations**. The conditions are the same [as on the computer](/docs/using/chats/#continuing-in-a-terminal-or-a-chat).

After the app returns from the background, the title shows **Updating…** until the conversation is current. A message can be written meanwhile and sent once it is.

## Group chats on the phone

A [group chat](/docs/using/teams/) is a page like a Chat's: everyone's messages are there, and who works stands at the end of them.

- **Starting**: choose **New Group Chat** in a Workspace's menu, then a Team. Teams are made and edited on the computer.
- **Sending**: who gets the message follows [the same rules](/docs/using/teams/#who-a-message-goes-to), and stands in the text field. Type `@` to choose Members. Long-press a message to reply to it or copy it.
- **Members**: tap the title, or the line of the others at work, to see what each of them is doing. Tap one to open its own Chat. **Add Member** and **Stop All** are in the same sheet.
- **Requests**: a Member's request takes the place of the text field, with the Member's name on it.

## Limitations

- The app stays connected only while open. Push notifications arrive when an Agent finishes, fails or needs input; on Android this requires Google Play services, and devices without them refresh only while the app is open.
- Conversations are not stored on the phone, and messages cannot be sent while it is offline.
- Chats and group chats require a version of Condr that supports them on the computer; the app indicates when an update is needed.
- Computers connected over SSH cannot be paired with the phone; use Peer-to-peer or Direct instead.
- An Agent chosen for a new worktree starts once the worktree's setup finishes. If the app leaves the foreground before then, start the Agent from the terminal.
- Closing a Workspace from the phone does not warn about unsaved text in a file preview on the computer.
- Phone layout only; iPad and tablet layouts are not supported yet.

## Lost phone handling

Open **Settings › Pair device** on every paired computer and click **Revoke** next to the phone, or run `condr server revoke <fingerprint or prefix>`. A replacement phone must be paired again as a new Device.
