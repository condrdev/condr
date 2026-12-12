# Security Policy

## Reporting a vulnerability

Please do not open a public issue for security problems.

Report privately through GitHub: **Security → Report a vulnerability** on this repository
(<https://github.com/condrdev/condr/security/advisories/new>).

Include the Condr build (release name or commit), OS, a reproduction, and the impact you believe it has. You should hear back within 7 days.

## Scope

Anything that lets a party do more than the local user intended, for example:

- bypassing the `Noise_IKpsk2` handshake, invite pairing, the pairing code's SPAKE2 exchange, or SSH bridge authentication;
- reaching the Server's private socket or its Direct (TCP) endpoint from an unexpected principal;
- escaping the terminal (OSC handling, hook events over OSC 777, clipboard/image bridging) to run code or read data the agent CLI should not;
- leaking credentials, config, or session snapshots.

Bugs in the embedded agent CLIs themselves (Claude Code, Codex, OpenCode, …) belong to their own vendors.

## Port forwarding and file transfer

A forward listens only on the loopback of the machine that started it and connects only to the Device's own loopback. While it runs, any process on that machine, other users' included, can reach the forwarded port through it, as with `ssh -L`. Forwarding through `condr server bridge` is not governed by sshd's `AllowTcpForwarding`, `PermitOpen` or `DisableForwarding`, any more than socat run in a shell is. Opening a forward or a file transfer takes the same rights as typing into a Pane: every connection that may do one may do the other.

## Peer-to-peer and the Condr relay

Peer-to-peer is Condr's first hosted online service, and it is optional. A Server contacts the relay and DNS only while `[server.p2p] enabled` is set or while it is dialling out for a `p2p://` connection from this machine (it lets go of them a minute after the last such connection closes); a Device that never uses Peer-to-peer contacts nothing of ours. When it is on, be aware of what the Condr relays (`relay.condr.dev`, `la.relay.condr.dev`) and DNS (`dns.condr.dev`) can and cannot see:

- **The relay never sees your terminals.** Peer-to-peer traffic is end-to-end encrypted between the two Devices; the relay only helps them hole-punch and, when a direct path fails, forwards opaque encrypted bytes. It leaves the data path once a direct connection succeeds.
- **The relay does see connection metadata.** While it is in the path it observes which Device connects to which, when, and from which IP address. It keeps nothing on disk and runs no accounts.
- **DNS reveals which relay an enabled Server uses, not its address.** A Server with Peer-to-peer enabled publishes its relay URL under its Device id so peers can reach it; it does not publish any IP address. Anyone holding the id can learn which relay it is on.
- **An outage affects only Peer-to-peer.** If the relay or DNS is down, Peer-to-peer connections cannot be established; Direct and SSH are unaffected.

## Condr Cloud: push notifications and pairing codes

Condr Cloud (`push.condr.dev`, a Cloudflare Worker) delivers the mobile app's notifications when an Agent finishes, fails or needs you: a Server asks it to push, and it forwards the push to Apple (APNs) or Google (FCM). It also finds the Device showing a Peer-to-peer pairing code. It is unrelated to the relay. A phone whose owner declined notifications never contacts it, and turning notifications off on the phone stops pushes.

- **No accounts.** Every request is signed with the caller's Device key, and Condr Cloud checks it against the Device id, which is that key's public half. It issues no credential of its own.
- **What it stores.** For each phone that allows notifications: its Device id, its push token, which Devices may push to it and the name the phone gives each, and when it last registered. It keeps no notification. A registration not refreshed for 90 days is purged, and a token is deleted as soon as Apple or Google reports it invalid.
- **What a push reveals.** Condr Cloud and Cloudflare, which runs it, Apple and Google see the Agent's name and state, the Workspace, the Agent's `detail`, the terminal title, the Server's name and the name the phone gives it, and both Device ids. They never see terminal contents.
- **Pushes are not end-to-end encrypted.** They travel over TLS but as plain text, the same text the phone shows on its lock screen.
- **What a pairing code gives it.** A pairing code is eight characters; a Server with Peer-to-peer enabled registers only the first four, the slot, against its Device id, for at most ten minutes, and deletes it once the code is used, retired or expired. Condr Cloud never sees the other four characters, the Invite or any key, so it cannot pair with anything. The full code is the password of a SPAKE2 exchange between the two Devices: it never crosses the network, each wrong try is counted by the Server, and five retire the code.
- **What scanning slots reveals.** Anyone may look a slot up without signing, at ten lookups a minute per IP address, counted separately in each Cloudflare location. A hit tells them only that some Device is showing a code with that slot and that Device's id, which is no secret (it is in every `p2p://` link); it does not let them pair. A Device with only Direct enabled registers nothing.
- **An outage affects only pushes and Peer-to-peer pairing codes.** Connections to your Devices do not depend on Condr Cloud; while it is down, a Peer-to-peer Invite is shown without a code, and its QR code and link still pair.

## Supported versions

Condr is pre-release. Only the latest `main` and the current development build are supported.
