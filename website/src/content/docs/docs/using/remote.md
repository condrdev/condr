---
title: Remote connections
description: Remote Device setup, SSH, Peer-to-peer and Direct connections, pairing methods, and port forwarding
---

Condr uses a split Client and Server architecture: `condr` (the Server) runs on the target Device and owns terminal processes and Agents, while `condr-gui` (the Client) connects to one or more Servers and renders the interface. Closing the Client window or losing the network briefly does not stop the remote Server or its running Agents; reconnecting synchronizes the latest terminal output and Agent states automatically.

## Remote Device setup

If the target Device already has the Condr desktop app installed, no separate installation is needed: the desktop app includes the Server, starts it automatically when opened, and keeps it running after the window closes. Machines without a graphical interface install the Headless Server (the `condr` command-line binary) according to their operating system:

| Operating system | Install command |
| --- | --- |
| Linux (x86_64 / arm64) | `curl -fsSL https://condr.dev/install.sh \| sh` |
| macOS (Apple Silicon) | `curl -fsSL https://condr.dev/install.sh \| sh` |
| Windows (x86_64) | `irm https://condr.dev/install.ps1 \| iex` |

Run `condr --version` to verify the installation, and run `condr server upgrade` later to update.

## Connection methods

Click **Connect Remote Device** at the bottom of the sidebar to add a remote Device. The three connection methods compare as follows:

| Method | Suitable network | Prerequisite | Pairing required | Uses Condr services |
| --- | --- | --- | --- | --- |
| SSH | Servers or cloud hosts reachable over SSH | Local OpenSSH login configured | No | No |
| Peer-to-peer | Networks where both sides sit behind NAT or firewalls without a public IP | Peer-to-peer enabled on the remote Server | Yes | Yes (Relay assists hole-punching or forwards encrypted traffic; Condr Cloud looks up the Device by the first 4 characters of the pairing code during pairing) |
| Direct | Static IP or directly reachable LAN | TCP listen address configured and port allowed on the remote Server | Yes | No |

### SSH

Suitable for servers or cloud hosts with existing OpenSSH access and key pairs.

1. Click **Connect Remote Device › SSH** in the Client.
2. Select a host from the list: Condr reads hosts from `~/.ssh/config` and any files it `Include`s (already-added hosts show `✓`, and `User git` entries such as `github.com` are omitted). Type to filter the list and press `Enter` to connect to the first match.
3. For a host not in the list, type its address (for example, `user@192.168.1.100` or `my-cloud-server:2222`) and select **Connect ssh://…** at the bottom.

Condr uses the local OpenSSH configuration to open an encrypted connection and starts or reuses the remote `condr` Server automatically.

### Peer-to-peer

Suitable when both sides sit behind NAT or firewalls without a fixed public IP (such as office computers across networks or home development machines).

1. Start the remote Server in Peer-to-peer mode (the setting is saved to configuration; replace `start` with `restart` if the Server is already running):

   ```sh
   condr server start --p2p
   ```

2. Run `condr server invite` to create an invite. The `Code` line prints a pairing code such as `K7QF-2M9X`, alongside a QR code for the mobile app and a `p2p://` link; on a Device with the desktop app, click **Show pairing code** under **Settings › Pair device**. The pairing code is valid for 10 minutes and single-use.
3. Click **Connect Remote Device › Peer-to-peer** in the Client and enter the pairing code. No address is needed: Condr Cloud looks up the Device currently showing that pairing code.

When connecting, Condr attempts a direct peer-to-peer path first; if network restrictions prevent a direct path, encrypted traffic is forwarded through a Relay automatically. [Connection details](#connection-details) show which path is in use.

### Direct

Suitable for Devices with a static IP or direct LAN reachability, without relying on SSH, Condr Cloud or a Relay. All traffic is protected end to end with `Noise_IKpsk2`.

1. Start the remote Server with a listen address (by default the Server listens only locally; the listen address is written to configuration so later starts do not need it again; replace `start` with `restart` if already running):

   ```sh
   condr server start --listen 0.0.0.0:2637
   ```

2. Run `condr server invite` to generate an invite. The `Code` line prints the pairing code, and the `Hosts` line lists the Device's addresses ordered by likelihood of reachability. The pairing code is valid for 10 minutes and single-use.
3. Click **Connect Remote Device › Direct** in the Client, enter the pairing code, and fill **Host** with one of those addresses or a resolvable hostname. **Port** defaults to `2637`; change it when the remote Device listens on another port.

During connection, the Client and Server verify knowledge of the pairing code with SPAKE2 (the pairing code itself never crosses the network), after which the Client receives the one-time invite and uses it as the pre-shared key to complete the encrypted handshake. Once paired, the Client saves only the Device key and address, not the invite.

## Pairing codes, QR codes and links

Every invite is presented as a pairing code, a QR code and a link representing the same one-time secret; completing pairing with any one of them invalidates all three.

- **Wrong pairing codes**: After 5 wrong attempts the pairing code is retired, while the QR code and link remain usable. Click **New code** under **Settings › Pair device** on the remote Device, or run `condr server invite` again, to generate a new pairing code.
- **Link pairing**: Click **Paste link** in the **Direct** or **Peer-to-peer** form to switch to a link input accepting `tcp://` or `p2p://` links; click **Enter code** to switch back. Use a link when the other Device's Condr version is too old for pairing codes, or when Peer-to-peer is enabled without Direct and Condr Cloud cannot be reached so no pairing code is shown. Click **Copy link** under **Settings › Pair device** to copy the link; `condr server invite` also prints the `p2p://` link.
- **Phone pairing**: Scan the QR code in the mobile app or enter the pairing code under **Enter a Code Instead** (see [Mobile app](/docs/using/mobile/)).

## Connection details

Rest the pointer on a connected remote Device's heading in the sidebar to see its connection method and latency, how busy the machine is, and which Condr version it runs. For Peer-to-peer, the card also shows whether the connection currently uses a **Direct path** or a **Relay**.

To also see the address in use, select the Device at the top of **Settings** and open **General**. The **Connection** group lists **Method**, **Address** (SSH and Direct) or **Path** (Peer-to-peer, with the remote IP address or the Relay's name), and **Latency**.

Latency is the round trip between the desktop app and the remote Server. It is measured every 2 seconds, only while the card or the **General** page is open, and shows `—` when the Device has not answered for 5 seconds. On the card it is green under 100 ms, amber from 100 ms and red from 300 ms. A Peer-to-peer connection can switch between a direct path and a Relay while it is up. If the path stays empty, update and restart the local Server.

The machine's numbers refresh on the same schedule. The **Status** group in **General** has them too, for this machine as well as remote Devices:

- **CPU and memory** cover the whole machine, not only Condr.
- **GPU** covers Apple, NVIDIA and AMD GPUs, plus Intel GPUs on macOS and Windows. Video memory shows for NVIDIA on Linux and Windows and for AMD on Linux. With several GPUs, the card shows the busiest one and **General** lists each; on Windows, **General** lists only NVIDIA GPUs, or the busiest one when there are none.
- **Disk** lists only the disks that hold a Workspace, with the space left on each.

Memory and disks turn the warning color at 90% used, and the Condr version does when it differs from the desktop app's. If the remote Server predates these numbers, the rows are left out; update Condr there to see them.

## Port forwarding

Port forwarding exposes a service running on a remote Device (such as a dev server started by an Agent) to the local browser.

1. Click **Forward Ports** near the top of the sidebar. The page displays each Device's forwards as cards, with a toolbar menu to filter to a single Device.
2. Click **Forward a Port**, choose the target **Device**, enter the remote port and an optional **Local port**, and click **Forward**.
3. Click the address on the card or select **Open in Browser**; the card's **⋯** menu offers **Copy Address** and **Stop**.

A forward listens only on the local loopback address and connects only to the remote Device's loopback address. When the local port is already in use, Condr uses the next free port and notes it on the card. Port forwarding works over SSH, Direct and Peer-to-peer alike. Forwards remain active while Condr runs and end when quitting the app, disconnecting or removing the Device; during a temporary disconnect, forwards wait and resume automatically once the connection recovers.

From the command line, run `condr --device <name> port forward <port>` and press `Ctrl + C` to stop (see [CLI reference](/docs/reference/cli/#port)).

## Connection issues

### SSH condr: not found error

When SSH reports `bash: condr: not found` or `command not found`, the typical cause is that the install script places `condr` in `~/.local/opt/condr`, symlinks it into `~/.local/bin`, and writes PATH into `~/.profile` or `~/.zprofile`, which non-interactive SSH sessions usually do not load.

Use any of the following fixes:

- **Binary path in the SSH address (recommended)**: Specify the executable path directly in the SSH address without changing the remote Device:

  ```text
  ssh://user@host?bin=/home/user/.local/bin/condr
  ```

- **Shell startup file configuration**: Log in to the remote Device, run `which condr` to confirm the path, and add the following at the very top of `~/.bashrc` or `~/.zshenv` (before any early return for non-interactive shells):

  ```sh
  export PATH="$HOME/.local/bin:$PATH"
  ```

- **System path symlink**: Create a symlink in a standard executable directory on the remote Device:

  ```sh
  sudo ln -s ~/.local/bin/condr /usr/local/bin/condr
  ```

### Direct connection timeout or handshake failure

1. Verify that the remote Device's firewall and any cloud security group allow the configured TCP listen port.
2. Verify that the pairing code from `condr server invite` has not expired (valid for 10 minutes, single-use, retired after 5 wrong attempts); generate a new one if needed.
3. Run `condr server status` on the remote Device to confirm the Server is running and that the `Listen` line shows the expected address.

See [Troubleshooting](/docs/help/troubleshooting/) for other connection errors and diagnostics.
