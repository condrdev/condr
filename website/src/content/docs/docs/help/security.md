---
title: Security model
description: Default access scope, external network services, Device keys, security mechanisms for each connection method and permission boundaries
---

This page describes what Condr exposes by default, the trust boundaries of each connection method, the permissions granted to paired Devices, and the external network services contacted at runtime.

## Default access scope

- **Local socket**: a newly installed Server listens only on a private local socket. On macOS and Linux, socket permissions are `0600`, permitting only the current user; on Windows, the named pipe permits only the current user and SYSTEM.
- **TCP port**: until `[server] listen` is configured, the Server opens no TCP port. This setting is written by `condr server start --listen` or by enabling **Direct** under **Settings › Pair device**.
- **Peer-to-peer access**: until Peer-to-peer is enabled manually, other Devices cannot connect to the Server over Peer-to-peer.
- **Same-user process permissions**: any program running as the current user can connect to the local socket and perform all operations, including managing the Server. Programs and Agents running inside Panes share these permissions and can use the local Device key to connect to paired remote Devices.

## External network services

Condr has no user accounts and collects no telemetry. At runtime it contacts only six external services:

| Service | Trigger | Purpose |
| :--- | :--- | :--- |
| `condr.dev` | `stable` channel: 5 seconds after window launch, then every 5 hours | Checks for updates. Automatic checks can be disabled under **Settings › About** or by setting `[client.updates] auto_check = false`. |
| `api.github.com` | `nightly` channel: same as above | Checks for updates, same as above |
| `github.com` | When a newer version is found on macOS or Windows, and when running `condr server upgrade` | Downloads release packages and `SHA256SUMS` (GitHub redirects to its storage); packages failing checksum verification are discarded. |
| `relay.condr.dev`, `la.relay.condr.dev` | When the Server enables Peer-to-peer, or the local machine initiates a `p2p://` connection | Assists NAT hole punching and relays encrypted traffic when direct connectivity fails; each Device uses the fastest responder. |
| `dns.condr.dev` | When the Server enables Peer-to-peer, or the local machine initiates a `p2p://` connection | Publishes and looks up each Device's active relay address |
| `push.condr.dev` | When an Agent finishes, fails or needs input with a paired phone accepting notifications; while showing a Peer-to-peer pairing code or entering one locally | Condr Cloud: forwards notifications to mobile devices via Apple or Google, and locates the Device showing a pairing code; see [Push notifications](#push-notifications) and [Invites and pairing](#invites-and-pairing). |

## Device key

- **One key per Device**: each Device running Condr holds a single Ed25519 key pair stored in `device-key` in its data directory.
- **Shared for inbound and outbound connections**: the Server accepting incoming connections and the local desktop app and CLI connecting out share this key pair. Each Device therefore has one fingerprint and occupies one entry in a peer's authorized list.
- **Fingerprint format**: a 43-character base64url string, shown as the Device key in connection links and as Fingerprint in `condr server status`.
- **Linux and macOS permissions**: permissions must be `0600`. If other users have read access, Condr refuses to load the key with `… is readable by other users (mode …); make it 0600 or delete it`, and neither Direct nor Peer-to-peer can start.
- **Windows permissions**: accessible only to the owner and SYSTEM, without inheriting parent directory permissions. Condr configures this ACL when creating the file.
- **Same-user process access**: the key is stored as a regular file rather than in an OS keychain. Any local process running as the current user can read the file.

### Key replacement

Stop the Server, delete both `device-key` and `authorized-clients.json` from the data directory, and restart the Server. Condr generates a new key pair, and all previous pairings must be re-established.

Deleting only `device-key` allows the desktop app to generate a new key before the Server starts, leaving stale entries in `authorized-clients.json`.

## SSH connections

- **Authentication and encryption**: handled entirely by local OpenSSH; Condr does not implement transport security for SSH.
- **Non-interactive mode**: Condr invokes system `ssh` with `BatchMode=yes`; it cannot prompt for passwords or confirm unknown host keys, and host key verification follows the local OpenSSH configuration.
- **Socket bridging**: Condr executes `condr server bridge` on the remote Device to forward the remote Server's private socket locally. If the remote Server is not running, `bridge` starts it automatically.
- **Permission scope**: the remote Server treats SSH connections identically to local connections, granting full access including Server administration. SSH login access already grants arbitrary command execution on that Device, so Condr introduces no additional privilege.
- **Connection sharing**: on macOS and Linux, Condr enables OpenSSH connection sharing by default, placing the control socket in the runtime directory and closing it after 60 idle seconds. If the local SSH configuration already defines `ControlPath`, Condr preserves that setting.

## Direct connections

- **Handshake protocol**: runs over TCP using `Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s` (the same handshake pattern family as WireGuard). Both sides authenticate mutually with static keys, and all traffic is encrypted.
- **Public key pinning**: the connection address carries the Server's Device public key, and the Client initiates the handshake only against that key, eliminating manual fingerprint verification on first connect.
- **Paired Devices**: complete the handshake directly and establish an encrypted connection.
- **Unpaired Devices**: must present a valid invite as the pre-shared key (PSK). Without a valid invite, the Client cannot decrypt the Server's handshake reply and the Server closes the connection.

## Invites and pairing

- **Invite design**: 32 random bytes, valid for 10 minutes and usable once. Only one invite is active at any time; generating a new invite invalidates the previous one immediately. Invites reside solely in the running Server's memory, are never written to disk, and vanish when the Server restarts.
- **Usage scope**: once the first Device completes the handshake, the invite expires. Anyone holding a valid invite or its pairing code can pair during its lifetime, so distribute them only over trusted channels.
- **Pairing code**: every invite includes an 8-character pairing code (such as `K7QF-2M9X`) sharing the 10-minute lifetime and single-use limit; pairing via code, QR code or link invalidates all three. The code serves as the password for a SPAKE2 password-authenticated key exchange with the Server, run directly over the TCP connection for Direct, or inside the encrypted channel for Peer-to-peer. The code never crosses the network, and every guess requires a live exchange, preventing offline brute force. Upon completion, the new Device receives the invite and pairs.
- **Wrong-attempt limit**: the Server counts wrong attempts per invite across Direct and Peer-to-peer combined; the fifth wrong attempt retires the pairing code. The QR code and link remain usable, so guessing can at most retire the code without preventing pairing.
- **Condr Cloud registration**: for Peer-to-peer only, the Server registers the first 4 characters of the pairing code (the slot) and its Device ID with Condr Cloud for up to 10 minutes so the joining Device can locate it; the Device ID is not secret and appears in every `p2p://` link.
  - Condr Cloud and Cloudflare can see the slot, the corresponding Device ID, and the source addresses registering and querying it; they cannot see the rest of the pairing code, the invite or any keys.
  - Lookups are rate-limited at each Cloudflare edge location, and the slot is deleted immediately when the code is used or retired or when the invite expires.
  - Devices with only Direct enabled register nothing and involve no third party.
- **Server record**: after pairing succeeds, the Server adds an entry to `authorized-clients.json` storing the peer's Device public key, pairing timestamp, last-active timestamp, peer hostname, and whether push notifications are enabled (`push`, enabled by the mobile app when notifications are allowed).
- **Client record**: the Client stores only the paired Server's Device public key and address in `config.toml` and never stores the invite.

## Peer-to-peer connections

- **Shared authorization**: Peer-to-peer and Direct share the same Device key, invite mechanism and authorized-client list. Revoking a Device takes effect across both transports.
- **Transport encryption**: peers establish a QUIC connection via `iroh` with mutual TLS 1.3 authentication using Device keys, providing end-to-end encryption. Invite and pairing code exchanges occur only after the encrypted channel is established.
- **Public handshake**: any party possessing the Device public key can complete the initial QUIC handshake before being rejected for lacking authorization. Before rejection, the peer can read the Server's build version. Connection rate limiting is not currently implemented.
- **Relay services**: `relay.condr.dev` and `la.relay.condr.dev` assist NAT hole punching, relay end-to-end encrypted traffic when direct paths fail, and exit the data path once direct connectivity succeeds. Each Device selects the fastest responder. Relays can see both Device public keys, connection timestamps and source IP addresses, but cannot decrypt traffic. Both relays are operated by Condr, run unmodified open-source `iroh-relay`, write nothing to disk and maintain no user accounts.
- **DNS service**: a Server with Peer-to-peer enabled signs and publishes its active relay address to `dns.condr.dev` every 5 minutes using its Device private key (containing only the relay address, not the Device's real IP). Any party holding the Device public key can query this record.
- **Service connection lifetime**: a Server with Peer-to-peer enabled maintains a persistent connection to its relay. A Device that only initiates outbound `p2p://` connections publishes no DNS record and closes its relay connection 60 seconds after the last active Peer-to-peer connection ends.

## Push notifications

The Server sends notifications through Condr Cloud (`push.condr.dev`, a Cloudflare Worker) to each paired phone with `push` enabled in `authorized-clients.json`, which then forwards them to Apple or Google.

- **Visible contents**: Condr Cloud, Cloudflare, Apple and Google can see the Agent name and state, Workspace, Agent `detail`, the title of the terminal or Chat, Server name and phone-assigned name, and both Device public keys. A Chat's title can be the opening words of its first message; terminal contents and the rest of a conversation are not visible. Pushes are plaintext and not end-to-end encrypted.
- **Stored data**: each phone's Device public key and push token, allowed sender Devices and phone-assigned names, and last registration time. Registrations not refreshed for 90 days are purged; tokens reported invalid by Apple or Google are deleted immediately.
- **Authentication**: every request is signed with the caller's Device key, with no user accounts.
- **Disabling**: a phone that declines notification permission never contacts Condr Cloud. Disabling notifications on the phone stops pushes; revoking the phone stops pushes from that Server as well.

## Revoking a Device

Run `condr server revoke <fingerprint or prefix>`, or open **Settings › Pair device** and click **Revoke**.

- **Immediate effect**: Condr removes the entry from `authorized-clients.json` immediately and terminates all active connections from that Device.
- **Subsequent attempts**: future Direct connections are blocked during the Noise handshake; future Peer-to-peer connections are refused after the QUIC handshake completes.

## Permissions of paired Devices

Authorization currently applies to the entire Session. A Device connected over Direct or Peer-to-peer can:

- Create, edit and close Workspaces, Tabs, Panes and associated worktrees.
- Type, paste and copy text in terminals (effectively executing arbitrary commands as the Server's OS user).
- Read Pane contents and Git changes; read, edit, upload and download files in Workspaces; and list subdirectories of any directory on that Device.
- Forward ports on the loopback address of the Device running the Server. A forward listens only on the loopback address of the initiating Device, and any local process on the initiating Device (including processes of other users) can access it.
- Manage and start Tasks and Teams.
- Start Agents and install Agent Hooks through Settings.
- Change the Server's default shell.
- Read Server status, including listen settings, connected Device fingerprints and recent errors.
- Show pairing codes in Settings, view paired Devices and revoke any Device except the current connection.

The following operations are available only locally or over SSH. Because performing the first two over Direct or Peer-to-peer could break that connection itself, they are restricted to local or SSH access:

- Enabling or disabling Direct or Peer-to-peer, and modifying listen addresses or proxy settings.
- Restarting or stopping the Server.
- Using the Device as a relay hop for Peer-to-peer connections.

Pair only Devices owned by the same user. Read-only and control permissions are not separated yet; sharing one Server among multiple people awaits that feature.

## Permission boundaries of terminal programs

- **Clipboard writes**: programs running in a Pane (including on remote Devices) can silently write to the local clipboard via OSC 52 escape sequences. All connected windows apply the write without confirmation prompts. Programs cannot read the system clipboard.
- **Hyperlinks**: pressing `Cmd + click` or `Ctrl + click` on a terminal link opens the URL with the OS default handler without a scheme allowlist. Programs can use OSC 8 to display text differing from the actual target URL; verify the target URL before clicking.
- **Agent state reporting**: any process inside a Pane can emit forged Agent state events and trigger push notifications. Agent state is strictly informational for the UI and must not be used for authentication or security decisions.
- **Remote image paste temporary files**: images pasted to a remote Device are written to a private directory on that Device. On Linux and macOS, directory permissions are `0700` and file permissions are `0600`; files are deleted when the window disconnects or the Server exits, and leftover files are cleaned up after 24 hours. On Windows, the temporary directory inherits parent folder permissions.

## Commands declared by repositories

A repository's `condr.toml` can declare worktree setup, teardown and run configurations, editable by anyone with commit access to the repository.

Condr executes only commands whose exact text has been approved on the current Server: saving in Settings, checking **Run setup** in Create Worktree, clicking **Remove** in Remove Worktree, and clicking **Run** in the prompt shown on a run configuration's first `▶` all approve the displayed commands; setup and teardown are approved separately.

If command text changes (for example after a pull), approval is required again; if the file changes after a dialog opens, execution is refused or skipped. CLI `--trust` approves the commands currently in the file. Approvals are stored in the Server database keyed by repository directory and exact command text.

## File permissions

| File | Linux and macOS permissions | Windows permissions |
| :--- | :--- | :--- |
| `device-key` | `0600`; refused if permissions are too broad | Owner and SYSTEM only |
| `config.toml`, Session Snapshot, `server.sqlite`, Server `.stderr` | `0600` | Inherits parent directory ACL |
| `authorized-clients.json`, log files | System default umask | Inherits parent directory ACL |

File storage paths are listed in [Configuration reference](/docs/reference/configuration/#storage-directories-and-files).

## Reporting security issues

Do not report security vulnerabilities in public Issues. Submit private reports through GitHub [Security › Report a vulnerability](https://github.com/condrdev/condr/security/advisories/new) including:

- Exact Condr version identifier (release tag or Git commit hash).
- Operating system.
- Reproduction steps.
- Impact assessment.

Reports receive a response within 7 days. Full disclosure guidelines are in [SECURITY.md](https://github.com/condrdev/condr/blob/main/SECURITY.md).
