---
title: 安全模型
description: Condr 的默认访问范围、外部网络服务、设备密钥、各连接方式的安全机制与权限边界
---

本页说明 Condr 默认对外开放的范围、各类连接方式的信任边界、已配对设备的权限，以及运行期间访问的外部网络服务。

## 默认访问范围

- **本机 socket**：新安装的 Server 仅监听本机私有 socket。在 macOS 与 Linux 上，socket 权限为 `0600`，仅允许当前用户连接；在 Windows 上，命名管道仅允许当前用户与 SYSTEM 访问。
- **TCP 端口**：在配置 `[server] listen` 之前，Server 不监听任何 TCP 端口。该配置通过 `condr server start --listen` 或在 **设置 › 配对设备**（Settings › Pair device）开启 **Direct** 写入。
- **Peer-to-peer 访问**：在手动开启 Peer-to-peer 之前，其他设备无法通过 Peer-to-peer 连接当前 Server。
- **同用户进程权限**：以当前用户身份运行的任意程序均可连接本机 socket 并执行全部操作，包括管理 Server。Pane 内运行的程序与 Agent 同样具备该权限，且可使用本机设备密钥连接已配对的远程设备。

## 外部网络服务

Condr 不设用户账号，不收集遥测数据。运行期间仅访问以下六个外部服务：

| 服务地址 | 触发条件 | 用途 |
| :--- | :--- | :--- |
| `condr.dev` | `stable` 通道：窗口启动 5 秒后，之后每 5 小时一次 | 检查更新。可在 **设置 › 关于**（Settings › About）关闭自动检查，或设置 `[client.updates] auto_check = false`。 |
| `api.github.com` | `nightly` 通道：同上 | 检查更新，同上 |
| `github.com` | macOS 与 Windows 检测到新版本时，以及运行 `condr server upgrade` 时 | 下载安装包及 `SHA256SUMS`（GitHub 会重定向至其存储）；校验和不符的安装包会被丢弃。 |
| `relay.condr.dev`、`la.relay.condr.dev` | Server 启用 Peer-to-peer，或本机发起 `p2p://` 连接 | 辅助 NAT 打洞；直连失败时中继加密流量；每台设备使用响应最快的一个。 |
| `dns.condr.dev` | Server 启用 Peer-to-peer，或本机发起 `p2p://` 连接 | 发布并查询各设备当前使用的中继地址 |
| `push.condr.dev` | Agent 完成、出错或需要处理且有已配对手机接收通知；本机显示 Peer-to-peer 配对码，或在本机输入配对码 | Condr Cloud：经 Apple 或 Google 转发通知到手机，并查找显示配对码的设备，见 [推送通知](#推送通知) 与 [邀请与配对](#邀请与配对)。 |

## 设备密钥

- **单设备唯一密钥**：每台运行 Condr 的设备持有一对 Ed25519 密钥，存放在数据目录的 `device-key` 文件中。
- **入站与出站共用**：Server 接受外部连接以及本机窗口和命令行向外连接均共用同一对密钥。每台设备仅有一个指纹，在对端授权列表中仅占一行。
- **指纹格式**：43 个字符的 base64url 字符串。在连接链接中为设备公钥（Device key），在 `condr server status` 中显示为 Fingerprint。
- **Linux 与 macOS 权限**：文件权限必须为 `0600`。若其他用户可读，Condr 拒绝加载并报错 `… is readable by other users (mode …); make it 0600 or delete it`，此时 Direct 与 Peer-to-peer 均无法启动。
- **Windows 权限**：仅限所有者与 SYSTEM 访问，不继承父目录权限。Condr 在创建文件时设置该 ACL。
- **同用户进程访问**：密钥以普通文件存放，未存入系统钥匙串。以当前用户身份运行的本机进程均可读取该文件。

### 密钥更换

停止 Server，同时删除数据目录中的 `device-key` 与 `authorized-clients.json`，再重启 Server。Condr 会生成新密钥，原有配对关系需重新建立。

若仅删除 `device-key`，窗口可能先于 Server 生成新密钥，导致旧的授权列表残留。

## SSH 连接

- **认证与加密**：认证与传输加密完全由本机 OpenSSH 处理，Condr 不介入底层安全逻辑。
- **非交互模式**：Condr 以 `BatchMode=yes` 调用系统 `ssh`，无法提示输入密码，也无法确认未知主机密钥；主机密钥校验遵循本机 OpenSSH 配置。
- **socket 桥接**：Condr 在远端执行 `condr server bridge`，将远端 Server 的私有 socket 转发至本机。远端 Server 未运行时，`bridge` 会自动启动它。
- **权限范围**：远端 Server 将通过 SSH 接入的连接等同于本机连接，可执行包括管理 Server 在内的全部操作。具备 SSH 登录权限即具备目标设备的命令执行能力，Condr 未引入额外权限。
- **连接复用**：在 macOS 与 Linux 上，Condr 默认启用 OpenSSH 连接复用，控制 socket 存放在运行时目录，闲置 60 秒后自动关闭。若本机 SSH 配置已声明 `ControlPath`，保持既有配置不变。

## Direct 连接

- **握手协议**：经由 TCP 传输，使用 `Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s`（与 WireGuard 同类握手模式）。两端以静态密钥双向认证，连接全程加密。
- **公钥校验**：连接地址包含 Server 的设备公钥，客户端仅向该公钥发起握手，首次连接无需人工确认指纹。
- **已配对设备**：直接完成握手并建立加密连接。
- **未配对设备**：须提供有效邀请作为预共享密钥（PSK）。缺少邀请时无法解密 Server 返回的握手包，Server 会终止该连接。

## 邀请与配对

- **邀请机制**：由 32 字节随机数构成，有效期 10 分钟，仅可使用一次。同一时刻仅存在一个有效邀请，新生成会立即使旧邀请失效。邀请仅保存在运行中的 Server 内存里，不写入磁盘，Server 重启后失效。
- **使用范围**：首台设备完成握手后，邀请即失效。有效期内任何持有该邀请或配对码的设备均可完成配对，仅通过受信任渠道分发。
- **配对码**：每个邀请附带一个 8 位配对码（例如 `K7QF-2M9X`），与邀请共享 10 分钟有效期及单次使用限制；通过配对码、二维码或链接任一方式配对后，三者均失效。配对码作为与 Server 进行 SPAKE2（基于口令的密钥交换）的口令；该交换在 Direct 上直接经 TCP 连接进行，在 Peer-to-peer 上于加密信道内进行。配对码不经网络传输，每次猜测需一次实时交换，无法离线穷举。交换完成后新设备取得邀请并完成配对。
- **错误次数限制**：Server 按邀请合并统计 Direct 与 Peer-to-peer 的输错次数，第五次输错后配对码失效。二维码与链接仍可使用，猜测者最多使配对码失效，无法阻止配对。
- **Condr Cloud 登记**：仅对 Peer-to-peer，Server 会将配对码前 4 位（slot）与本机设备 ID 登记到 Condr Cloud，最长保留 10 分钟，供输入配对码的设备查找目标设备；设备 ID 并非秘密，每个 `p2p://` 链接均包含它。
  - Condr Cloud 与 Cloudflare 可见 slot、对应设备 ID 以及登记和查询的来源地址，无法看到配对码其余部分、邀请或任何密钥。
  - 查询在每个 Cloudflare 节点上限速；配对码被使用、失效或邀请过期时，slot 立即删除。
  - 仅开启 Direct 的设备不登记任何内容，不经过第三方。
- **服务端记录**：配对成功后，Server 在 `authorized-clients.json` 中记录对端设备公钥、配对时间、最后活跃时间、对端主机名，以及是否接收推送通知（`push`，在手机端允许通知后开启）。
- **客户端记录**：客户端仅在 `config.toml` 中保存已连接 Server 的设备公钥与地址，不保存邀请。

## Peer-to-peer 连接

- **共用授权体系**：Peer-to-peer 与 Direct 共用设备密钥、邀请机制与已授权客户端列表。撤销授权同时作用于两种连接。
- **传输加密**：两端通过 `iroh` 建立 QUIC 连接，以各自设备密钥完成 TLS 1.3 双向认证，全程端到端加密。邀请或配对码交换在加密信道建立后进行。
- **握手公开性**：任何获取当前设备公钥的主体均可完成基础 QUIC 握手，随后因不在授权名单中被拒绝。被拒绝前对方可读取 Server 的构建版本号。目前未设连接频率限制。
- **中继服务**：`relay.condr.dev` 与 `la.relay.condr.dev` 辅助 NAT 打洞；直连失败时转发端到端加密数据，直连建立后退出传输路径。每台设备选择响应最快的一个中继。中继可见双方设备公钥、连接时间与来源 IP，无法解密内容。两个中继由 Condr 官方维护，运行未修改的开源 `iroh-relay`，不写磁盘，不设用户账号。
- **DNS 服务**：启用 Peer-to-peer 的 Server 每 5 分钟以设备私钥签名向 `dns.condr.dev` 发布当前中继地址（仅含中继地址，不含设备实际 IP）。持有设备公钥的主体均可查询。
- **服务连接时机**：启用 Peer-to-peer 的 Server 与中继保持长连接。仅向外发起 `p2p://` 连接的设备不向 DNS 发布记录，并在最后一个活跃 Peer-to-peer 连接断开 60 秒后关闭与中继的连接。

## 推送通知

Server 通过 Condr Cloud（`push.condr.dev`，运行在 Cloudflare Worker 上）向 `authorized-clients.json` 中 `push` 为真的已配对手机推送通知，再由 Condr Cloud 转交 Apple 或 Google。

- **可见内容**：Condr Cloud、Cloudflare、Apple 与 Google 可见 Agent 名称与状态、Workspace、Agent 的 `detail`、终端或对话的标题、Server 名称及手机为其设置的名称，以及双方设备公钥。对话的标题可能是第一条消息开头的文字；终端内容与会话的其余内容均不可见。推送为明文，未做端到端加密。
- **存储内容**：手机设备公钥与推送令牌、允许向其推送的设备及手机为其设置的名称、最近注册时间。超过 90 天未更新的注册会被清除；Apple 或 Google 报告令牌失效时立即删除。
- **身份认证**：每次请求均以调用方设备密钥签名，不设用户账号。
- **关闭方式**：拒绝通知权限的手机不连接 Condr Cloud。在手机上关闭通知即可停止推送；撤销该手机后，当前 Server 也不再向其推送。

## 设备撤销

运行 `condr server revoke <指纹或前缀>`，或在 **设置 › 配对设备** 点击 **取消配对**（Revoke）。

- **即时生效**：Condr 立即从 `authorized-clients.json` 移除目标记录，并断开该设备的所有活跃连接。
- **后续连接**：后续 Direct 连接在 Noise 握手阶段被阻断；Peer-to-peer 连接在 QUIC 握手完成后被拒绝。

## 配对设备的权限

当前授权范围覆盖整个 Session。通过 Direct 或 Peer-to-peer 连接的设备具备以下权限：

- 创建、修改与关闭 Workspace、Tab、Pane 以及关联的 Worktree。
- 在终端中输入、粘贴与复制文本（即以 Server 运行用户身份执行任意命令）。
- 读取各 Pane 内容与 Git 状态变更，读取、修改、上传与下载 Workspace 中的文件，并列出该设备上任意目录的子目录。
- 转发 Server 所在设备回环地址上的端口。转发仅在发起设备的回环地址上监听，发起设备上的任意本地进程（包括其他用户的进程）均可访问。
- 管理与启动 Task 与 Team。
- 启动 Agent，并在图形界面中安装 Agent Hook。
- 修改 Server 的默认 Shell。
- 读取 Server 运行状态，包括监听配置、已连接设备指纹及最近错误记录。
- 在设置中显示配对码、查看已配对设备，以及撤销除当前设备外的任意设备。

以下操作仅限本机或通过 SSH 执行。前两项若经 Direct 或 Peer-to-peer 执行，可能断开该连接本身，因此仅限本机或 SSH：

- 开启或关闭 Direct 与 Peer-to-peer，修改监听地址或代理。
- 重启或停止 Server。
- 将当前设备用作 Peer-to-peer 连接的中转。

因此仅应配对本人持有的设备。当前未拆分只读权限与控制权限，多人共用同一 Server 需等待权限控制功能上线。

## 终端内程序的权限边界

- **剪贴板写入**：Pane 内程序（含远程设备上的程序）可通过 OSC 52 转义序列静默写入本机剪贴板。所有已连接窗口均会响应且不弹出确认框。程序无法读取系统剪贴板。
- **超链接打开**：按 `Cmd + 点击` 或 `Ctrl + 点击` 终端内链接时，Condr 直接调用系统默认程序打开目标 URL，不对协议做白名单限制。程序可通过 OSC 8 使显示文本与实际目标地址不一致，点击前需核对目标 URL。
- **Agent 状态上报**：Pane 内任意进程均可自行构造并伪造 Agent 状态事件，并触发推送通知。Agent 状态仅用于界面展示，不可作为鉴权或安全判断依据。
- **远程粘贴图片临时文件**：向远程设备粘贴图片时，文件写入远程设备的独立私有目录。在 Linux 与 macOS 上，目录权限为 `0700`、文件权限为 `0600`；文件在窗口断开或 Server 退出时清除，残留文件 24 小时后自动清理。在 Windows 上，临时目录权限继承父目录配置。

## 仓库声明的命令

仓库的 `condr.toml` 可声明 Worktree 的 setup、teardown 与运行配置，具备仓库提交权限的人员均可修改。

Condr 仅运行在当前 Server 上确认过原文的命令：在设置中保存、在创建 Worktree 对话框勾选 **运行 Setup**（Run setup）、在移除 Worktree 对话框点击 **移除**（Remove），以及首次点击运行配置的 `▶` 并在确认对话框点击 **运行**（Run），均会确认当时显示的命令；setup 与 teardown 分别确认。

命令文本变化（例如拉取更新后）需重新确认；对话框显示后文件再次变化时不会运行。命令行 `--trust` 确认当前文件中的命令。确认记录保存在 Server 数据库中，按仓库目录与命令原文区分。

## 文件权限

| 文件 | Linux 与 macOS 权限 | Windows 权限 |
| :--- | :--- | :--- |
| `device-key` | `0600`，权限过宽时拒绝加载 | 仅所有者与 SYSTEM 可访问 |
| `config.toml`、Session 快照、`server.sqlite`、Server 的 `.stderr` 文件 | `0600` | 继承父目录 ACL 权限 |
| `authorized-clients.json`、日志文件 | 遵循系统默认 umask | 继承父目录 ACL 权限 |

各文件的具体存放路径见 [配置参考](/zh-cn/docs/reference/configuration/#存储目录与文件)。

## 安全问题报告

安全漏洞不在公开 Issue 中提交。通过 GitHub 的 [Security › Report a vulnerability](https://github.com/condrdev/condr/security/advisories/new) 私密报告，并包含以下信息：

- Condr 版本标识（Release tag 或 Git commit hash）。
- 操作系统。
- 复现步骤。
- 影响范围评估。

报告将在 7 天内获得回复。具体披露指引见 [SECURITY.md](https://github.com/condrdev/condr/blob/main/SECURITY.md)。
