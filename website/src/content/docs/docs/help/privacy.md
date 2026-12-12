---
title: Privacy
description: What Condr's desktop app, mobile app, website, and services can see, and what stays on your own devices.
---

Condr has no accounts and no analytics. Neither the desktop app, the Server, nor the mobile app reports anything about you or your work to us; the only exception is the text of the notifications you allow on your phone. This page lists everything that does leave your devices.

---

## What stays on your devices

* **Your work**: terminals, Agent output, Workspaces, Git data, and files stay on the Device whose Server runs them. Other Devices see them only over connections you set up, and those are encrypted end to end. A notification carries a few details about an Agent, listed under Condr Cloud below, never terminal contents.
* **Device keys**: a computer keeps its key in the `device-key` file in its data directory. The iPhone app keeps its key in the iOS Keychain, readable only on that phone and never restored to another one from a backup. The Android app keeps it encrypted with a key from the Android Keystore, in storage that is never backed up. Keys never leave the device.
* **The mobile app's data**: the computers you paired, the names you gave them, and your preferences are stored on the phone. If you allow notifications, those names also go to Condr Cloud, below.

---

## Services Condr runs

* **Peer-to-peer relay and DNS** (`relay.condr.dev`, `la.relay.condr.dev`, `dns.condr.dev`): used only for Peer-to-peer connections. The relay can't read your traffic, but while it is in the path it sees which Device connects to which, when, and from which IP address. It stores nothing on disk. See [Security model](/docs/help/security/) for details.
* **Condr Cloud** (`push.condr.dev`, running on Cloudflare Workers): delivers the mobile app's notifications, and finds the computer showing a pairing code. When an Agent finishes, fails or needs you, your Server asks Condr Cloud to push, and Condr Cloud passes it to Apple, or to Google on Android.
  * **What it stores**: for each phone that allows notifications, its Device id, its push token, which of your Devices may push to it and the name you gave each in the app, and when it last registered. It keeps no notification. A registration not refreshed for 90 days is deleted, and a token is deleted as soon as Apple or Google reports it invalid.
  * **What a push shows**: Condr Cloud and Cloudflare, which runs it, Apple and Google see the Agent's name and state, the Workspace, the Agent's short message if it gave one, the terminal title, the Server's name and the name you gave it in the app, and both Device ids. They never see terminal contents. Pushes are plain text, not end-to-end encrypted.
  * **No accounts**: requests are signed with the Device key.
  * **Pairing codes**: while a computer with Peer-to-peer on shows a pairing code, Condr Cloud holds the code's first 4 characters against that computer's Device id for at most 10 minutes, so the Device entering the code can find it. It never sees the rest of the code. A computer with only Direct on registers nothing.
* **Update check**: every five hours the desktop app reads `https://condr.dev/version.txt`, or the GitHub API if it follows the nightly channel, to find out whether a newer build exists; on macOS and Windows a newer build's package then downloads from GitHub. The requests carry nothing that identifies you or your installation. Turn them off under **Settings › About**.
* **Website** (`condr.dev`): hosted on Cloudflare Pages, with no analytics and no cookies of ours. Pages load their fonts from Google Fonts. Cloudflare and Google receive your IP address as with any web request.

---

## The mobile app

* **Camera**: used only to scan the QR code your computer shows. Nothing is saved or sent. On Android, Google's code scanner in Google Play services reads the code, so the app itself never gets the camera; while it scans, Google collects diagnostics about the scanner, such as the phone model, the app's version, an installation ID and how long scanning took, under [Google's privacy policy](https://policies.google.com/privacy). Pasting the link instead skips the scanner.
* **Face ID, fingerprint or screen lock**: the app lock asks iOS or Android, which tells Condr only whether you were recognized.
* **Local network**: used to connect directly to a computer on the same Wi-Fi.
* **Connections**: the app connects only to the computers you paired with it, to the relay and DNS above when a computer uses Peer-to-peer, and to Condr Cloud if you allow notifications. It connects only while it is open.
* **Notifications**: the app asks once, after your first pairing. If you decline, it never contacts Condr Cloud. Turning notifications off in the phone's settings stops them.
* **Crash reports and TestFlight feedback**: if you share crash data with app developers in iOS Settings, or send feedback from TestFlight, Apple passes it to us under [Apple's privacy policy](https://www.apple.com/legal/privacy/). If you installed the Android app from Google Play and share usage and diagnostics with Google, Google passes crash reports to us the same way, under [Google's privacy policy](https://policies.google.com/privacy).

---

## Deleting your data

Condr has no accounts, so there is nothing to close. What Condr keeps about you goes like this:

* **On your phone**: forget a computer in the app to remove it. Deleting the app removes everything it stored, its Device key included.
* **In Condr Cloud**: turn notifications off for Condr in the phone's settings, or forget every computer, and the app deletes this phone's registration the next time it is open. A registration not refreshed for 90 days is deleted on its own. To have it deleted without the app, write to [hello@condr.dev](mailto:hello@condr.dev).
* **The relay and DNS** store nothing, so there is nothing to delete.

What Apple or Google collect, such as crash reports or the code scanner's diagnostics, is deleted under their own policies.

---

## Contact

Questions about privacy: [hello@condr.dev](mailto:hello@condr.dev). Every change to this page is in the [repository's history](https://github.com/condrdev/condr/commits/main/website/src/content/docs/docs/help/privacy.md).
