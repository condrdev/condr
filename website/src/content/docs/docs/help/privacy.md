---
title: Privacy
description: Data visibility across the Condr desktop app, mobile app, website and services, and data that stays on local devices
---

Condr has no accounts and no analytics. Neither the desktop app, the Server, nor the mobile app reports anything about the user or the user's work to Condr; the only exception is the text of notifications allowed on a phone. This page lists everything that leaves a user's devices.

## Data that stays on local devices

- **Work data**: terminals, Agent output, Workspaces, Git data and files stay on the Device whose Server runs them. Other Devices can view them only over connections established by the user, and those connections are encrypted end to end. A notification carries only a few details about an Agent (listed under Condr Cloud below), never terminal contents.
- **Device keys**: a computer keeps its key in the `device-key` file in its data directory. The iPhone app keeps its key in the iOS Keychain, readable only on that phone and never restored to another phone from a backup. The Android app keeps it encrypted with a key from the Android Keystore, in storage that is never backed up. Keys never leave the device.
- **Mobile app data**: paired computers, names assigned to them and preferences are stored locally on the phone. If notifications are allowed, those names are also sent to Condr Cloud, below.

## Services operated by Condr

- **Peer-to-peer relay and DNS** (`relay.condr.dev`, `la.relay.condr.dev`, `dns.condr.dev`): used only for Peer-to-peer connections. The relay cannot read traffic, but while in the path it sees which Device connects to which, when, and from which IP address. It stores nothing on disk. See [Security model](/docs/help/security/) for details.
- **Condr Cloud** (`push.condr.dev`, running on Cloudflare Workers): delivers mobile app notifications and locates the computer showing a pairing code. When an Agent finishes, fails or needs attention, the Server asks Condr Cloud to push, and Condr Cloud passes the notification to Apple, or to Google on Android.
  - **Stored data**: for each phone that allows notifications, its Device ID, its push token, which Devices may push to it and the name assigned to each in the app, and when it last registered. No notifications are stored. A registration not refreshed for 90 days is deleted, and a token is deleted as soon as Apple or Google reports it invalid.
  - **Visible push contents**: Condr Cloud and Cloudflare (which runs it), Apple and Google can see the Agent's name and state, the Workspace, the Agent's short message if provided, the title of the terminal or Chat, the Server's name and the name assigned to it in the app, and both Device IDs. A Chat's title can be the opening words of its first message. They cannot see terminal contents or the rest of a conversation. Pushes are plain text, not end-to-end encrypted.
  - **No accounts**: requests are signed with the Device key.
  - **Pairing codes**: while a computer with Peer-to-peer enabled shows a pairing code, Condr Cloud holds the code's first 4 characters against that computer's Device ID for at most 10 minutes, so the Device entering the code can locate it. Condr Cloud cannot see the rest of the code. A computer with only Direct enabled registers nothing.
- **Update check**: every five hours the desktop app reads `https://condr.dev/version.txt`, or the GitHub API when following the nightly channel, to check whether a newer build exists; on macOS and Windows, a newer build's package then downloads from GitHub. The requests carry nothing that identifies the user or the installation. Automatic checks can be turned off under **Settings › About**.
- **Website** (`condr.dev`): hosted on Cloudflare Pages, with no analytics and no Condr cookies. Pages load their fonts from Google Fonts. Cloudflare and Google receive the visitor's IP address as with any web request.

## Mobile app

- **Camera**: used only to scan the QR code shown on a computer. Nothing is saved or sent. On Android, Google's code scanner in Google Play services reads the code, so the app itself never receives camera permission; while scanning, Google collects diagnostics about the scanner, such as phone model, app version, an installation ID and scan duration, under [Google's privacy policy](https://policies.google.com/privacy). Pasting the link instead skips the scanner.
- **Face ID, fingerprint or screen lock**: the app lock asks iOS or Android to authenticate, and Condr receives only whether authentication succeeded, without reading biometric data.
- **Local network**: used to connect directly to a computer on the same Wi-Fi.
- **Connections**: the app connects only to paired computers, to the relay and DNS above when a computer uses Peer-to-peer, and to Condr Cloud when notifications are allowed. Connections remain open only while the app is open.
- **Notifications**: the app asks once, after the first pairing. If declined, it never contacts Condr Cloud. Turning notifications off in the phone's settings stops pushes.
- **Crash reports and TestFlight feedback**: if crash data sharing with app developers is enabled in iOS Settings, or feedback is sent from TestFlight, Apple passes it to Condr under [Apple's privacy policy](https://www.apple.com/legal/privacy/). If the Android app is installed from Google Play and usage and diagnostics sharing with Google is enabled, Google passes crash reports to Condr in the same way, under [Google's privacy policy](https://policies.google.com/privacy).

## Data deletion

Condr has no accounts, so there is nothing to close. Data kept by Condr is deleted as follows:

- **On the phone**: forget a computer in the app to remove it. Deleting the app removes everything it stored, including its Device key.
- **In Condr Cloud**: turn notifications off for Condr in the phone's settings, or forget every computer, and the app deletes that phone's registration the next time it opens. A registration not refreshed for 90 days is deleted automatically. To request deletion without the app, write to [hello@condr.dev](mailto:hello@condr.dev).
- **Relay and DNS**: store nothing, so there is nothing to delete.

Data collected by Apple or Google, such as crash reports or code scanner diagnostics, is deleted under their own policies.

## Contact

Questions about privacy can be sent to [hello@condr.dev](mailto:hello@condr.dev). Every change to this page is recorded in the [repository history](https://github.com/condrdev/condr/commits/main/website/src/content/docs/docs/help/privacy.md).
