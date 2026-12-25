---
title: 远程连接
description: 远程设备准备，SSH、Peer-to-peer 与 Direct 三种连接方式，配对机制，以及端口转发
---

Condr 采用客户端与 Server 分离的架构：`condr`（Server）运行在目标设备上，持有终端进程与 Agent；`condr-gui`（客户端）连接一个或多个 Server 并呈现界面。关闭客户端窗口或短暂断网不会终止远程 Server 与运行中的 Agent，重新连接后自动同步最新的终端输出与 Agent 状态。

## 远程设备准备

若目标设备已安装 Condr 桌面应用，无需额外安装：桌面应用内置 Server，打开应用时自动启动，关闭窗口后继续在后台运行。仅无图形界面的机器需要按操作系统安装 Headless Server（即 `condr` 命令行程序）：

| 操作系统 | 安装命令 |
| --- | --- |
| Linux（x86_64 / arm64） | `curl -fsSL https://condr.dev/install.sh \| sh` |
| macOS（Apple Silicon） | `curl -fsSL https://condr.dev/install.sh \| sh` |
| Windows（x86_64） | `irm https://condr.dev/install.ps1 \| iex` |

安装完成后可运行 `condr --version` 验证安装，后续升级运行 `condr server upgrade`。

## 连接方式

点击侧边栏底部的 **连接远程设备**（Connect Remote Device）添加远程设备。三种连接方式的差异如下：

| 连接方式 | 适用网络 | 前提 | 是否配对 | 是否经过 Condr 服务 |
| --- | --- | --- | --- | --- |
| SSH | 可通过 SSH 访问的服务器或云主机 | 本机已配置 OpenSSH 登录权限 | 否 | 否 |
| Peer-to-peer | 双方位于 NAT 或防火墙后、无公网 IP 的网络 | 远程 Server 已启用 Peer-to-peer | 是 | 是（使用中继协助打洞或转发加密数据；配对时由 Condr Cloud 按配对码前 4 位查找设备） |
| Direct | 固定 IP 或可直接访问的局域网 | 远程 Server 已配置 TCP 监听地址并放行端口 | 是 | 否 |

### SSH

适用于已配置 OpenSSH 登录权限与密钥对的服务器或云主机。

1. 在客户端点击 **连接远程设备 › SSH**。
2. 从列表中选择主机：列表自动读取 `~/.ssh/config` 及其 `Include` 文件中的主机（已添加的主机带 `✓`，`github.com` 等 `User git` 主机不列出）。输入关键字可过滤列表，按 `Enter` 连接首项。
3. 若主机不在列表中，输入地址（例如 `user@192.168.1.100` 或 `my-cloud-server:2222`），选择底部的 **连接 ssh://…**（Connect ssh://…）。

Condr 使用本机 OpenSSH 配置建立加密连接，并自动启动或复用远程 `condr` 服务。

### Peer-to-peer

适用于双方均位于 NAT 或防火墙后、无固定公网 IP 的网络环境（例如跨网段的办公电脑与家庭开发机）。

1. 在远程设备以 Peer-to-peer 模式启动 Server（配置会写入配置文件；Server 已运行时将 `start` 替换为 `restart`）：

   ```sh
   condr server start --p2p
   ```

2. 运行 `condr server invite` 获取邀请。输出中的 `Code` 一行显示形如 `K7QF-2M9X` 的配对码，同时提供供手机扫描的二维码与 `p2p://` 链接；已安装桌面应用的设备也可在 **设置 › 配对设备**（Settings › Pair device）点击 **显示配对码**（Show pairing code）。配对码有效期 10 分钟，限用一次。
3. 在客户端点击 **连接远程设备 › Peer-to-peer**，输入配对码。无需填写地址，Condr Cloud 会查找正在显示该配对码的设备。

连接建立时优先尝试点对点直连；网络受限无法直连时，自动通过加密中继节点转发数据。当前使用的路径可在[连接详情](#连接详情)中查看。

### Direct

适用于拥有固定 IP 或可直接访问的局域网设备，不依赖 SSH，也不经过 Condr Cloud 或中继，全程使用 `Noise_IKpsk2` 端到端加密。

1. 在远程设备开启监听地址（Server 默认仅监听本机；监听地址写入配置文件，后续启动无需重复传入；Server 已运行时将 `start` 替换为 `restart`）：

   ```sh
   condr server start --listen 0.0.0.0:2637
   ```

2. 运行 `condr server invite` 生成邀请。输出中的 `Code` 一行显示配对码，`Hosts` 一行按连通可能性排序列出设备地址。配对码有效期 10 分钟，限用一次。
3. 在客户端点击 **连接远程设备 › Direct**，输入配对码，并在 **主机**（Host）中填写上述地址之一或可解析的主机名。**端口**（Port）默认为 `2637`，远程设备监听其他端口时再修改。

连接时，客户端与 Server 先通过 SPAKE2 验证配对码（配对码本身不经网络传输），随后客户端获取一次性邀请并以其作为预共享密钥完成加密握手。配对完成后，客户端仅保存设备密钥与地址，不保存邀请。

## 配对码、二维码与链接

每个邀请同时以配对码、二维码与链接三种形式呈现，对应同一份一次性密钥；通过任一方式完成配对后，三者同时失效。

- **配对码输错**：连续输错 5 次后配对码失效，二维码与链接仍可使用。在远程设备的 **设置 › 配对设备** 点击 **更换配对码**（New code），或重新运行 `condr server invite`，即可生成新的配对码。
- **链接配对**：在 **Direct** 或 **Peer-to-peer** 表单中点击 **粘贴链接**（Paste link），输入框切换为链接模式以粘贴 `tcp://` 或 `p2p://` 链接；点击 **输入配对码**（Enter code）可切回。当对方 Condr 版本过低不支持配对码，或仅启用 Peer-to-peer 且无法连接 Condr Cloud 而未显示配对码时，改用链接。在 **设置 › 配对设备** 点击 **复制链接**（Copy link）可复制链接，`condr server invite` 同样会输出 `p2p://` 链接。
- **手机配对**：手机端支持扫描二维码或在 **改为输入配对码**（Enter a Code Instead）中输入配对码，详见 [手机端](/zh-cn/docs/using/mobile/)。

## 连接详情

将鼠标停留在侧边栏中已连接的远程设备标题上，可查看连接方式与延迟、机器的繁忙程度，以及它运行的 Condr 版本；Peer-to-peer 连接还会显示当前走 **直连**（Direct path）还是 **中继**（Relay）。

如需查看具体地址，在 **设置**（Settings）顶部选择该设备并打开 **通用**（General）。**连接**（Connection）分组列出 **方式**（Method）、**地址**（Address，SSH 与 Direct）或 **路径**（Path，Peer-to-peer，含对端 IP 地址或中继名称），以及 **延迟**（Latency）。

延迟为桌面应用与远程 Server 之间的往返时间，仅在卡片或 **通用** 页面打开时每 2 秒测量一次；设备超过 5 秒未响应时显示 `—`。卡片上的延迟低于 100 ms 为绿色，100 ms 起为黄色，300 ms 起为红色。Peer-to-peer 连接期间可能在直连与中继之间切换。若路径始终为空，请更新并重启本机 Server。

机器状态按同样的频率刷新，**通用** 页面的 **状态**（Status）分组中也有，本机与远程设备均可查看：

- **CPU 与内存**：整台机器的用量，不只是 Condr。
- **GPU**：支持 Apple、NVIDIA 与 AMD 显卡，以及 macOS 和 Windows 上的 Intel 显卡。显存仅在 Linux 与 Windows 上的 NVIDIA 显卡、Linux 上的 AMD 显卡中显示。有多块 GPU 时，卡片显示最忙的一块，**通用** 页面逐块列出；Windows 上只列出 NVIDIA 显卡，没有时显示最忙的一块。
- **磁盘**：只列出放有 Workspace 的磁盘及其剩余空间。

内存或磁盘用量达到 90% 时以警告色显示；Condr 版本与桌面应用不同时亦然。远程 Server 版本过旧时不显示这些内容，更新那台设备上的 Condr 即可。

## 端口转发

端口转发用于在本机浏览器中访问远程设备上运行的服务（例如 Agent 启动的开发服务器）。

1. 点击侧边栏顶部的 **Forward Ports**。页面以卡片列出各设备的转发，工具栏菜单可筛选单台设备。
2. 点击 **转发端口**（Forward a Port），在 **设备**（Device）中选择目标设备，填写远程端口与可选的 **本地端口**（Local port），点击 **转发**（Forward）。
3. 点击卡片上的地址或选择 **在浏览器中打开**（Open in Browser）；卡片的 **⋯** 菜单提供 **复制地址**（Copy Address）与 **停止**（Stop）。

端口转发仅在本机回环地址上监听，也仅连接远程设备的回环地址。本机端口被占用时，Condr 自动改用下一个空闲端口并在卡片上注明。SSH、Direct 与 Peer-to-peer 连接均支持端口转发。转发在 Condr 运行期间持续有效，退出应用、断开连接或移除该设备时结束；断线期间转发等待，连接恢复后自动恢复。

命令行可通过 `condr --device <名称> port forward <端口>` 发起转发，按 `Ctrl + C` 结束，详见 [CLI 参考](/zh-cn/docs/reference/cli/#port)。

## 连接问题

### SSH 的 condr: not found 错误

通过 SSH 连接时若报错 `bash: condr: not found` 或 `command not found`，原因通常是安装脚本将 `condr` 安装在 `~/.local/opt/condr` 并在 `~/.local/bin` 建立软链接后，将 PATH 写入了 `~/.profile` 或 `~/.zprofile`，而非交互式 SSH 连接通常不加载这两个文件。

可通过以下任一方式解决：

- **连接地址指定路径（推荐）**：不修改远程设备，在 SSH 地址中直接指定二进制路径：

  ```text
  ssh://user@host?bin=/home/user/.local/bin/condr
  ```

- **Shell 初始化文件配置**：登录远程设备运行 `which condr` 确认路径，在 `~/.bashrc` 或 `~/.zshenv` 顶部（位于非交互式 Shell 提前返回代码之前）添加：

  ```sh
  export PATH="$HOME/.local/bin:$PATH"
  ```

- **系统路径软链接**：在远程设备创建指向标准路径的软链接：

  ```sh
  sudo ln -s ~/.local/bin/condr /usr/local/bin/condr
  ```

### Direct 连接超时或握手失败

1. 检查远程设备的防火墙与云服务商安全组是否放行对应的 TCP 监听端口。
2. 确认 `condr server invite` 生成的配对码未过期（有效期 10 分钟，限用一次，输错 5 次失效）；失效时重新生成。
3. 在远程设备运行 `condr server status`，确认服务正在运行且 `Listen` 一行显示了监听地址。

其他连接错误与排查方法见 [故障排查](/zh-cn/docs/help/troubleshooting/)。
