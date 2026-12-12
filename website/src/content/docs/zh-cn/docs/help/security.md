---
title: 安全模型
description: Condr 默认对外开放什么、每种连接方式信任谁、配对设备能做什么，以及 Condr 会访问哪些网络服务。
---

本文档用于评估特定设备是否适合部署 Condr，并说明不同连接方式所授予的具体权限范围。

---

## 默认只对本机开放

* **本机 socket**：新安装的 Server 仅监听本机的私有 socket。在 macOS 和 Linux 上，socket 权限设为 `0600`，仅允许当前用户连接；在 Windows 上，命名管道仅允许当前用户和 SYSTEM 访问。
* **TCP 端口**：在显式配置 `[server] listen` 之前，Server 不打开任何 TCP 端口。该配置可通过执行 `condr server start --listen` 或在 **设置 › 已配对设备**（Settings › Paired devices）中打开 **Direct** 开关写入。
* **Peer-to-peer 访问**：在手动开启 Peer-to-peer 之前，其他设备无法通过 P2P 方式连接当前 Server。
* **本机连接权限边界**：以当前用户身份运行的任意程序均可连接本机 socket 并执行全部操作（包括管理 Server）。Pane 内运行的程序和 Agent 同样具备该权限，且能够使用当前设备的设备密钥连接已配对的远程设备。

---

## Condr 访问的网络服务

Condr 不设用户账号体系，亦不收集遥测数据。运行期间仅访问以下六个外部服务：

| 服务地址 | 触发条件 | 用途说明 |
| :--- | :--- | :--- |
| `condr.dev` | stable 通道：窗口启动 5 秒后，之后每 5 小时一次 | 检查更新。可在 **设置 › 关于**（Settings › About）中关闭自动检查，或设置 `[client.updates] auto_check = false` |
| `api.github.com` | nightly 通道：同上 | 检查更新，同上 |
| `github.com` | macOS 与 Windows 上检查到新版本时，以及运行 `condr server upgrade` 时 | 下载该版本的安装包及其 `SHA256SUMS`（GitHub 会重定向到它自己的存储）；与校验和不符的安装包会被丢弃 |
| `relay.condr.dev`、`la.relay.condr.dev` | Server 启用了 Peer-to-peer，或本机主动发起 `p2p://` 连接 | 辅助 NAT 打洞；在直连建立失败时中继加密流量；每台设备使用响应最快的那一个 |
| `dns.condr.dev` | Server 启用了 Peer-to-peer，或本机主动发起 `p2p://` 连接 | 发布并查询各设备当前使用的中继地址 |
| `push.condr.dev` | Agent 完成、出错或需要你处理，且有已配对手机接收通知；本机显示 Peer-to-peer 配对码，或在本机输入配对码时 | Condr Cloud：经 Apple 或 Google 把通知转发到手机，并找到显示配对码的设备，详见[推送通知](#推送通知)和 [Invite 与配对](#invite-与配对) |

---

## 设备密钥

* **单设备唯一密钥**：每台运行 Condr 的设备持有一对唯一的 Ed25519 密钥，存储于数据目录下的 `device-key` 文件中。
* **入站与出站共用**：Server 接收外部连接，以及本地窗口和命令行向外发起连接，均共用此单一密钥。因此每台设备仅具备一个指纹标识，在对端设备的授权列表中只对应单行记录。
* **指纹格式**：指纹为 43 个字符的 base64url 格式字符串。在连接链接中显示为 Device key，在 `condr server status` 命令输出中显示为 Fingerprint。
* **Linux 与 macOS 上的权限要求**：文件权限必须为 `0600`。若其他用户具备访问权限，Condr 将拒绝加载该密钥并报错 `… is readable by other users (mode …); make it 0600 or delete it`，此时 Direct 与 Peer-to-peer 连接均无法启动。
* **Windows 上的权限要求**：文件权限仅限文件所有者和 SYSTEM 访问，且不继承父目录权限。Condr 在创建该文件时即设置此 ACL。
* **本地同用户隔离限制**：密钥以纯文本文件存储，未集成进操作系统钥匙串。以当前用户身份执行的本地进程均具备读取该文件的物理权限。

### 更换密钥

停止 Server 进程，同时删除数据目录中的 `device-key` 和 `authorized-clients.json` 文件，随后重启 Server。Condr 将重新生成全新密钥，此前建立的所有配对关系均需重新配置。

若仅单独删除 `device-key`，窗口可能先于 Server 生成新密钥，导致旧的授权列表残留。

---

## SSH 连接

* **认证与加密实现**：认证与传输加密完全由本地 OpenSSH 实现，Condr 本身不参与底层安全逻辑。
* **非交互运行模式**：Condr 显式指定 `BatchMode=yes` 参数调用系统 `ssh` 命令，执行期间不会提示输入交互密码，亦不会要求手动确认未知的主机公钥指纹。主机密钥验证严格遵循本地既有的 OpenSSH 配置。
* **隧道转发机制**：Condr 在远端设备执行 `condr server bridge` 命令，将远端 Server 的私有 socket 隧道转发至本机。若远端 Server 尚未启动，`bridge` 命令会自动拉起远端实例。
* **权限等价性**：远端 Server 将通过 SSH 接入的连接等同视为主机本地连接，通过 SSH 连接的窗口可调用本地窗口拥有的全部权限（包括管理 Server 进程）。拥有 SSH 登录权限即意味着拥有目标设备的完整命令执行能力，Condr 未引入额外的越权风险。
* **连接复用机制**：在 macOS 和 Linux 上，Condr 默认启用 OpenSSH 连接复用特性，将生成的控制 socket 存放在运行时目录中，并在连接闲置 60 秒后自动关闭。若系统 SSH 配置已显式声明 `ControlPath`，Condr 保持既有配置不变。

---

## Direct 连接

* **握手安全协议**：Direct 连接经由 TCP 传输，基于 `Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s` 协议完成握手（与 WireGuard 属于同一类握手模式）。通信两端使用静态密钥进行双向身份认证，连接全程强制加密。
* **信任链建立方式**：连接字符串内包含 Server 端的设备公钥，客户端仅向该公钥发起握手，因此无需在首次连接时人工确认指纹。
* **已配对设备行为**：直接完成握手并建立加密信道。
* **未配对设备行为**：必须提供有效的 invite 凭证。invite 充当握手过程中的预共享密钥（PSK）；若缺失 invite 则无法解密 Server 返回的握手包，Server 将直接终止该连接。

---

## Invite 与配对

* **Invite 规范**：由 32 字节随机数构成，有效期为 10 分钟，且仅限单次消费。系统在同一时刻仅允许存在一个有效 invite，生成新 invite 将立即使历史凭证失效。该凭证只保存在运行中的 Server 内存里，从不写入磁盘，Server 重启后即失效。
* **使用限制**：首台成功完成握手接入的设备将直接消耗该 invite。在有效期内，任何持有该 invite 或其配对码的主体均可完成配对，必须仅通过受信渠道分发。
* **配对码**：每个 invite 同时附带一个 8 位配对码，形如 `K7QF-2M9X`，与 invite 共享 10 分钟有效期和单次使用限制：通过配对码、二维码或链接中任何一种完成配对，三者都会失效。配对码是与 Server 进行 SPAKE2 交换（一种基于口令的密钥交换）所用的口令，经 Direct 连接或在 Peer-to-peer 连接的加密信道内进行。配对码本身从不经过网络传输，每次猜测都需要一次实时交换，因此无法离线穷举。交换完成后新设备拿到 invite，再按上述方式完成配对。
* **输错配对码**：Server 按 invite 统计输错次数，Direct 与 Peer-to-peer 合并计算，第五次输错后配对码失效。二维码和链接仍可使用，因此猜测者最多只能让配对码作废，无法阻止配对。
* **Condr Cloud 的作用**：仅对 Peer-to-peer，Server 会把配对码的前 4 位（称为 slot）登记到 Condr Cloud，最长 10 分钟，对应到本机的 Device id；Device id 并非秘密，每个 `p2p://` 链接里都有。输入配对码的设备据此查到要连接哪台设备。Condr Cloud 及 Cloudflare 能看到 slot、对应的 Device id，以及登记和查询它的地址，但看不到配对码的其余部分、invite 或任何密钥。查询在每个 Cloudflare 节点上限速；配对码被使用或失效、或 invite 过期时，slot 随即删除。只开启 Direct 的设备不登记任何内容，因此 Direct 不经过任何第三方。
* **配对记录格式**：配对成功后，Server 在 `authorized-clients.json` 文件中新增一条记录，记录对端的设备公钥、配对时间戳、最后活跃时间、对端主机名，以及该设备是否接收推送通知（`push`）；你在手机端允许通知后，手机端会将其打开。
* **客户端本地持久化**：客户端仅在 `config.toml` 中存储已连接 Server 的设备密钥与网络地址，不留存 invite 凭据。

---

## Peer-to-peer 连接

* **共享凭据与鉴权体系**：Peer-to-peer 与 Direct 共享同一套设备密钥、invite 机制及已授权客户端列表。撤销某台设备的授权将同步作用于上述两种连接。
* **通信加密**：两端通过 `iroh` 建立 QUIC 链路，使用各自的设备密钥完成 TLS 1.3 双向身份认证，数据链路保持端到端加密。invite 凭证或配对码交换仅在底层加密信道就绪后才会进行。
* **握手公开性**：任何获取当前设备公钥的主体均可完成基础 QUIC 握手流程，随后才会因未进入授权名单而被阻断拦截。被拦截方在断开前可读取 Server 的程序构建版本号。目前未设置连接频次限制。
* **中继服务 `relay.condr.dev`、`la.relay.condr.dev`**：用于辅助对端建立 NAT 打洞通道；直连失败时中继端到端加密数据，直连打通后退出传输路径。每台设备使用响应最快的那一个中继。中继服务能获取通信两端的设备公钥标识、连接建立时间以及源 IP 地址，但无法解密传输内容。两个中继均由 Condr 官方维护，运行未作二次修改的开源 `iroh-relay` 服务，不执行磁盘持久化写入，亦不维护用户账户体系。
* **DNS 服务 `dns.condr.dev`**：启用 Peer-to-peer 的 Server 每隔 5 分钟使用自身设备私钥对当前所选中继地址签名并发布一条解析记录（记录仅包含中继地址信息，不包含设备实际 IP）。持有对应设备密钥的主体均可查询该条解析记录。
* **服务通信触发时机**：启用 Peer-to-peer 的 Server 将与中继服务器维持长连接。仅向外发起 `p2p://` 连接请求的设备不向 DNS 发布解析记录，并在最后一个活跃 P2P 连接断开 60 秒后关闭与中继的连接。

---

## 推送通知

Server 通过 Condr Cloud（`push.condr.dev`，一个 Cloudflare Worker）向每台记录中 `push` 为真的已配对手机推送通知，再由 Condr Cloud 转交 Apple 或 Google。

* **可见内容**：Condr Cloud 及运行它的 Cloudflare、Apple 与 Google 能看到 Agent 的名称和状态、Workspace、Agent 的 `detail`、终端标题、Server 的名称及手机为它设置的名称，以及双方的设备公钥，但看不到终端内容。推送为明文，未做端到端加密。
* **存储内容**：每台手机的设备公钥与推送令牌、允许向它推送的设备及手机为它们设置的名称，以及最近一次注册时间。超过 90 天未更新的注册会被清除；Apple 或 Google 报告令牌失效时，该令牌随即删除。
* **身份认证**：每个请求均以调用方的设备密钥签名，不设用户账号。
* **关闭方式**：拒绝通知权限的手机从不连接 Condr Cloud。在手机上关闭通知即可停止推送；撤销该手机后，当前 Server 也不再向它推送。

---

## 撤销设备

执行 `condr server revoke <指纹或前缀>`，或在界面打开 **设置 › 已配对设备**（Settings › Paired devices）点击 **取消配对**（Revoke）。

* **生效时效**：Condr 会立即从 `authorized-clients.json` 中移除目标记录，并同步切断该设备当前建立的所有活跃连接。
* **后续接入表现**：后续 Direct 连接请求将在 Noise 握手阶段阻断；Peer-to-peer 连接将在 QUIC 握手完成后予以拒绝。

---

## 配对设备能做什么

目前配对授权的作用范围覆盖整个 Session。通过 Direct 或 Peer-to-peer 连接的对端设备具备以下权限：

* 创建、修改和关闭 Workspace、Tab、Pane 以及关联的 Worktree。
* 在终端执行输入、粘贴与文本复制操作（即具备以 Server 所在运行用户权限执行任意命令的能力）。
* 读取各 Pane 内容、Git 状态变更及 Workspace 中的文件，并可列出这台设备上任意目录的子目录。
* 启动 Agent 进程，并通过图形配置界面安装 Agent Hook。
* 更改 Server 运行时的默认 Shell。
* 读取 Server 运行状态信息，包括网络监听配置、已连接设备指纹及最近的系统错误记录。
* 在设置中显示配对码、查看已配对设备，以及撤销除当前设备外的任意设备。

以下操作只能在本机或通过 SSH 连接执行。其中前两项若经 Direct 或 Peer-to-peer 连接执行，可能断开这条连接本身：

* 开启或关闭 Direct 及 Peer-to-peer 开关，修改监听地址或代理。
* 重启或停止 Server。
* 将当前设备用作 Peer-to-peer 连接的中转。

因此，请只将自己持有的设备与 Server 完成配对。当前系统尚未实现只读权限与控制权限的分权解耦，多用户协同共用单 Server 需等待该功能上线。

---

## 终端中的程序能做什么

* **剪贴板写入行为**：Pane 内运行的程序可通过 OSC 52 转义序列静默覆写本机剪贴板，远程设备执行的程序同样具备该能力。所有当前接入的窗口客户端均会响应写入，期间不会出现交互确认弹窗。程序本身无法反向读取系统剪贴板内容。
* **超链接处理安全**：按住 Cmd 或 Ctrl 点击终端内链接时，Condr 直接调用操作系统默认程序打开目标 URL，不对协议头作白名单限制。运行程序可通过 OSC 8 转义序列伪造显示文本与实际落地跳转地址不一致的链接，点击前需人工核实目标 URL。
* **Agent 状态可伪造性**：终端 Pane 内部任意进程均可自行构造并伪造 Agent 状态通知事件，并借此触发推送通知。Agent 状态仅用于前端 UI 视觉呈现，不可用作鉴权或安全判断凭据。
* **远程粘贴图像文件的存储生命周期**：在远程设备执行图像粘贴时，文件写入远程设备的独立私有目录。在 Linux 和 macOS 上，该存储目录权限为 `0700`、文件权限为 `0600`。文件在窗口连接终止或 Server 进程退出时自动清除，残留历史文件在 24 小时后由清理策略自动删除。在 Windows 上，该临时目录权限直接继承父文件夹配置。

---

## 仓库声明的命令

仓库的 `condr.toml` 可以声明 Worktree 的 setup、teardown 和运行配置，能向仓库提交的人都能写。Condr 只运行你在这台 Server 上确认过原文的命令：在设置里保存、在创建 Worktree 里勾上 **运行 Setup**、在移除 Worktree 里点 **移除**，以及第一次点运行配置的 **▶** 时在询问里点 **运行**，都会确认当时显示的命令；setup 和 teardown 各自确认。命令文本变了（比如 pull 之后），要重新确认；对话框显示之后又变了的不会运行。CLI 的 `--trust` 确认文件里写的命令。确认记录保存在 Server 的数据库里，按仓库文件夹和命令文本区分。

---

## 文件权限

| 文件名 | Linux 与 macOS 权限模型 | Windows 权限模型 |
| :--- | :--- | :--- |
| `device-key` | `0600`，权限过宽时拒绝加载运行 | 仅允许所有者及 SYSTEM 访问 |
| `config.toml`、Session 快照、Server 进程的 `.stderr` 文件 | `0600` | 继承父目录 ACL 权限 |
| `authorized-clients.json`、系统日志文件 | 遵循操作系统默认 umask 创建 | 继承父目录 ACL 权限 |

具体文件存储物理路径参见[配置与设置](/zh-cn/docs/reference/configuration/)。

---

## 报告安全问题

请勿通过公开 Issue 提交安全缺陷。请访问 GitHub 的 [Security › Report a vulnerability](https://github.com/condrdev/condr/security/advisories/new) 渠道进行私密漏洞披露，报告需包含：

* 具体的 Condr 版本标识（发行版 Release tag 或 Git commit hash）。
* 操作系统。
* 明确的漏洞复现步骤。
* 漏洞影响范围评估。

你会在 7 天内收到回复。具体披露指引参见 [SECURITY.md](https://github.com/condrdev/condr/blob/main/SECURITY.md)。
