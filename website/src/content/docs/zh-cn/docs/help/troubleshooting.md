---
title: 故障排查
description: Server 状态与日志查看，以及启动、连接、Agent 状态、配置与问题报告的排查说明
---

排查问题时，先查看 Server 状态与日志，再按具体症状查阅对应小节。

## Server 状态

在运行 Server 的设备上执行：

```sh
condr server status
```

- **输出内容**：包含运行状态、socket 路径、设备指纹、程序版本与协议号、运行时长、Direct 监听地址、Peer-to-peer 状态，以及当前维护的 Workspace、Tab、Pane、Agent、窗口与已连接设备数量。
- **Pending 行**：已保存的监听地址或 Peer-to-peer 配置与当前运行状态不一致时，输出包含 `Pending` 行，提示重启 Server 使修改生效。
- **Recent errors**：按时间正序列出当前 Server 启动后记录的最近 20 条警告与错误。
- **JSON 输出**：追加 `--json` 参数输出结构化 JSON，便于附在 Issue 中。
- **退出码**：Server 未运行时，命令以退出码 `1` 退出并打印原因。

查看远程设备状态时，在 **设置**（Settings）顶部选择该设备并打开 **通用**（General）。

## 日志

| 日志类别 | 文件名模式 | 轮转与保留规则 |
| :--- | :--- | :--- |
| Server 日志 | `condr-server-<id>.<date>.log` | 按天轮转，保留最近 7 个文件 |
| 窗口日志 | `condr-gui.<date>.log` | 按天轮转，保留最近 7 个文件 |
| Server 标准错误输出 | `condr-server-<id>.stderr` | 记录后台 Server 的 stdout 与 stderr，用于排查启动失败或崩溃，不轮转 |

默认日志目录见 [配置参考](/zh-cn/docs/reference/configuration/#存储目录与文件)。也可在 **设置 › 开发者 › 位置**（Settings › Developer › Locations）找到 **日志**（Logs），点击 **打开**（Open）进入该目录。

### 日志详细程度

在 Condr 之外的终端执行：

```sh
CONDR_LOG=condr_server=debug,condr_core=debug condr server restart
```

- **执行位置**：不可在 Condr 内部的 Pane 中执行 `condr server restart`。该命令会终止所有运行中的 Pane，在 Pane 内执行会被拒绝。
- **过滤语法**：`CONDR_LOG` 使用 `tracing` 的 EnvFilter 语法，传入后会替换默认过滤规则。仅设为 `debug` 会同时开启所有依赖库的调试日志，输出量较大。
- **解析失败回退**：过滤规则解析失败时，Condr 回退至默认规则，并在 Recent errors 中记录一条警告。
- **窗口日志**：窗口同样读取 `CONDR_LOG`。如需提高窗口日志级别，先在外部终端设置该环境变量再启动窗口；由该窗口启动的 Server 会继承相同环境变量。

## 本机 Server 启动失败

窗口连接本机且未检测到运行中的 Server 时，会自动启动新实例并等待其就绪。启动失败时，连接页显示：

```text
Condr 服务无法在这台设备上启动。请点击“连接”重试。
```

随附的详细错误信息包含 `condr-server did not become ready`、`.stderr` 文件路径以及本次启动后的输出内容。常见原因如下：

- **设备密钥权限过宽**：启用 Direct 或 Peer-to-peer 时，Server 会校验并读取本机设备密钥。在 Linux 与 macOS 上，若其他用户可读取密钥文件，`.stderr` 会记录 `… is readable by other users (mode …); make it 0600 or delete it`。将文件权限设为 `0600` 或删除后重新生成即可。
- **`condr` 程序缺失**：报错包含 `condr is not installed beside condr-gui`。官方桌面安装包自带 `condr`，该问题通常发生在仅编译了窗口客户端而未编译 `condr` 二进制文件时。

以下配置错误不会阻止 Server 启动：

- `[server] listen` 格式无效时，Server 视其为未配置监听。
- Direct 监听地址被占用或不属于本机时，Server 照常启动但不开启 Direct，并在 **设置 › 通用** 的最近错误与 `condr server status` 中记录 `failed to listen on tcp://…`；更换端口或释放占用后重启即可。
- Peer-to-peer 启动失败不会导致 Server 退出，日志中记录 `p2p endpoint not bound`。

## Server 停止后自动重启

窗口保持打开时在外部执行 `condr server stop`，窗口会在约 0.5 秒的重连间隔后检测到断开并自动启动新的 Server。如需保持 Server 停止，先退出窗口，再执行 `condr server stop`。

## 两端版本不一致

- **构建版本不同**：设备名称前的图标变为黄色，标题右侧显示黄色警告三角。悬停可查看两端版本号与更新建议，点击可收起提示直至该设备版本再次变化。
- **本机 Server 版本落后于窗口**：升级 Condr 后，窗口会询问是否重启本机 Server。重启会结束所有终端进程，随后恢复 Workspace 布局与 Agent 会话。
- **协议不兼容**：连接被拒绝，连接页显示 `两端的 Condr 版本不同，请将两端更新到同一版本。`，CLI 返回错误码 `protocol_mismatch`。此情况无法通过重试恢复，需将两端更新至匹配版本。

更新两端后，在目标设备的外部终端执行 `condr server restart`，或在 **设置** 顶部选择该设备、打开 **通用** 并点击 **重启 Condr**（Restart Condr）。该按钮仅在本机或通过 SSH 连接时可用。

## Agent 状态保持 Unknown

Agent 状态仅来自 Agent 自身。支持 Program Status Protocol 的 Agent 无需安装 Hook 即可上报（支持的版本见 [状态来源与 Hook](/zh-cn/docs/using/agents/#状态来源与-hook)）；其余 Agent，以及 Condr Server 运行在 Windows 上时的 Claude Code 与 Pi，通过 Hook 上报。对于通过 Hook 上报的 Agent，按以下顺序排查：

1. **Hook 状态**：运行 `condr agent hooks status <agent>`（例如 `condr agent hooks status claude`）。显示 `missing` 时执行安装；显示 `outdated` 时重新安装；显示 `unsupported` 表示该 Agent 为仅识别级别，Condr 不安装 Hook，状态保持 Unknown，见 [支持级别](/zh-cn/docs/using/agents/#支持级别)。远程设备需在 **设置** 顶部选择该设备并打开 **Agent 集成**（Agent integrations）查看；命令行 `agent hooks` 仅作用于本机。
2. **Pane 运行环境**：Hook 仅在环境变量包含 `CONDR_ENV=1` 的终端中上报。Condr 不监视外部终端中运行的 Agent。
3. **特定 Agent 的初始行为**：Codex 与 Antigravity 在收到首条提示前不上报状态；Cursor 在恢复会话期间不上报状态，在此期间状态保持 Unknown。
4. **Codex 的 Hook 授权**：Codex 要求启用 hooks 开关并授予信任。安装 Hook 时 Condr 会尝试自动配置；若未生效，在 Codex 的 `config.toml` 中添加 `[features] hooks = true`，随后在 Codex 终端中执行 `/hooks` 完成信任确认。
5. **Antigravity 插件**：安装 Hook 文件后，需在 Antigravity CLI 中手动启用 `condr` 插件。
6. **Hook 路径环境变量**：安装阶段 Condr 按当前环境变量（例如 `CLAUDE_CONFIG_DIR`、`CODEX_HOME`）确定写入路径。命令行使用当前终端的环境变量，图形界面使用 Server 进程的环境变量。Agent 运行时的环境变量若与安装时不一致，Hook 不会被加载。

## Pane 中未找到 Agent

- **Server 环境变量来源**：从 Dock、Finder 或桌面菜单启动 Condr 时，窗口会在启动时读取一次登录 Shell 的环境变量，Server 由此获得与终端一致的 `PATH`。在终端中运行 `condr server start` 启动的 Server 继承该终端的环境。运行 `condr agent available` 可查看 Server 找到的 Agent。
- **环境变更后的重启**：安装新 Agent 或修改 `PATH` 后，Server 保持启动时的环境。在已生效新环境的终端中执行 `condr server restart`。
- **登录 Shell 启动超时**：Condr 最多等待 5 秒。超时后使用系统初始环境启动，并在窗口日志中记录。

## 远程设备连接失败

打开该设备的连接页（重连期间也可查看 Pane 上方的遮罩），对照下表排查：

| 界面提示 | 原因与处理方式 |
| :--- | :--- |
| SSH 连接失败。请检查 SSH 连接配置。 | 在终端执行 `ssh user@host` 验证基本登录，再执行 `ssh user@host condr --version`。若找不到程序，按下一小节在地址中指定绝对路径。 |
| SSH 已连接，但未找到 Condr 服务。请在目标设备上执行启动命令 `condr server start`。 | Condr 已尝试在远端启动 Server 但未成功。登录目标设备执行 `condr server start`，查看终端报错。 |
| 对方拒绝了连接。请确认设备配对状态是否正常。 | 目标设备未授权本机、授权已撤销，或远端设备密钥已更换。在目标设备执行 `condr server invite`，使用新配对码重新配对。 |
| 目标地址没有响应。请确认地址是否正确或 Condr 服务是否正常。 | 远端 Server 未运行，或地址、端口填写有误。 |
| 设备没有响应。 | 目标设备处于休眠、断网状态，或网络被防火墙阻断。Direct、SSH 与 Peer-to-peer 均在 10 秒无响应后超时。 |
| 无法访问目标地址。请检查网络和 VPN 设置。 | 本机路由异常或 VPN 阻断连接，检查本机网络与 VPN 设置。 |
| 对方关闭了连接。请检查 Condr 服务状态是否正常。 | 远端 Server 已停止、异常退出或正在重启。 |

### SSH 未找到 `condr`

安装脚本写入 Shell 配置文件的 `PATH` 不会在非交互式 SSH 会话中加载。可在 SSH 地址中指定 `condr` 的绝对路径：

```text
ssh://user@host?bin=/home/user/.local/bin/condr
```

Condr 以非交互模式调用系统 `ssh`，无法弹出密码输入或确认未知主机密钥。需提前在系统终端配置免密登录（公钥或 ssh-agent），并将目标主机写入 `known_hosts`。

### Peer-to-peer 连接失败

- **远端 Peer-to-peer 状态**：在远端设备执行 `condr server status`，确认 Peer-to-peer 已开启。
- **邀请失效**：错误包含 `invite unknown, used or expired` 时，表示邀请已过期或已被使用，需在服务端重新生成。
- **本机 Server 状态**：Peer-to-peer 出站连接经由本机 Server 建立。若提示 `this machine's Server is unreachable`，先启动本机 Server。
- **代理网络环境**：在 **设置 › 网络**（Settings › Network）配置代理。默认 **系统**（System）优先读取 `HTTPS_PROXY` 或 `ALL_PROXY`，其次读取 Windows 或 macOS 的系统代理；**手动**（Manual）可填写代理 URL，例如 `http://user:password@proxy:8080`。Server 作为服务运行时无法读取 Shell 环境变量，建议选用 **手动**。Peer-to-peer 仅在 Server 启动时加载代理，修改后点击 **重启以应用**（Restart to apply）。Server 日志中的 `p2p endpoint bound` 会显示当前使用的代理。此类网络通常无法直连打洞，连接会持续经由中继转发。

### 配对码被拒绝

**连接远程设备**（Connect Remote Device）对话框会在配对码下方显示具体原因：

| 界面提示 | 处理方式 |
| :--- | :--- |
| 没有设备在显示这个配对码 | 通过 Peer-to-peer 连接时，没有设备在 Condr Cloud 登记该配对码。核对配对码并确认对方已启用 Peer-to-peer；若对方未显示配对码，点击 **粘贴链接**（Paste link）粘贴对应链接。 |
| 配对码不对 | 核对后重新输入。输错五次后配对码失效。 |
| 这个配对码输错次数太多，已失效，请重新生成 | 在对方设备点击 **更换配对码**（New code），或重新执行 `condr server invite`。原二维码与链接仍然有效。 |
| 这个配对码已过期或已被使用 | 在对方设备重新生成配对码。 |
| 对方的 Condr 版本太旧，不支持配对码，请粘贴链接 | 点击 **粘贴链接**，粘贴对方设备显示的链接，或升级对方设备上的 Condr。 |

## 自动重连规则

- **启动时首次连接失败**：不自动重试，需在设备连接页点击 **连接**（Connect）。
- **已建立的连接断开**：每 0.5 秒重试一次，持续最多 45 秒。重连超过 2 秒后，Pane 上方显示半透明遮罩并展示连接状态。
- **系统休眠唤醒**：心跳连续 10 秒无应答时，窗口判定连接超时并进入自动重连。
- **远端协议版本过高**：若对端持续发送当前版本无法解析的消息，窗口会主动断开连接且不再重试，并报错 `this Device sends messages this build cannot read; update it`。

## 安装与启动

- **Windows SmartScreen 提示**：点击弹窗中的 **更多信息** › **仍要运行**。安装程序尚未签名。
- **Linux AppImage 的 FUSE 依赖**：AppImage 运行依赖 FUSE。环境缺少 FUSE 时，追加 `--appimage-extract-and-run` 参数启动。
- **重复启动无窗口弹出**：Condr 同一时间仅运行一个桌面应用实例，重复启动的新进程会静默退出，不会唤起已有窗口。在任务栏或其他虚拟桌面中查找已有窗口。
- **代理环境下的更新检查失败**：更新检查使用 **设置 › 网络** 中的代理（`stable` 通道访问 `condr.dev`，`nightly` 通道访问 `api.github.com`），两个通道的安装包均从 `github.com` 下载。代理屏蔽 GitHub 时，仅 `stable` 通道可检查更新，且无法在 Condr 内或下载页下载安装包；需在代理中放行 `github.com`。
- **Windows Pane 报错 448**：例如 pnpm 报错 `untrusted mount point`。原因是 Server 继承了父进程的 Redirection Guard 限制并传递给子 Pane。保存 Pane 中的改动后，在外部标准终端执行 `condr server restart`，使 Server 在不受限的环境中重新启动。

## 配置修改未生效

- **手动编辑配置后的生效方式**：修改 `[client]` 及其子表后重启窗口；修改 `[server]` 及其子表后在终端执行 `condr server restart`；修改 `[network]` 后两项均需执行。图形界面中的修改通常立即生效，**配对设备**（Pair device）页 **连接方式**（Connections）中的设置与 Peer-to-peer 代理除外。
- **配置文件语法错误**：TOML 语法有误时，窗口报错 `无法加载 …。设备列表已禁止更改；请修复该文件后重启 Condr。`，并回退至默认配置且禁止修改设备列表。修复语法后重启窗口即可恢复。
- **Windows 外部编辑器修改提示**：其他编辑器打开 `config.toml` 时，Condr 写入配置可能触发该编辑器的外部文件变动提示。

## Issue 提交信息

在 [GitHub Issues](https://github.com/condrdev/condr/issues) 提交问题报告时，附带以下信息：

1. **版本信息**：窗口版本可在 **设置 › 关于**（Settings › About）查看。运行中的 Server 版本以 `condr server status` 中的 `Version` 字段为准；`condr --version` 仅显示磁盘上的程序版本，可能与运行中的 Server 不同。
2. **状态信息**：`condr server status --json` 的输出。
3. **日志片段**：故障发生前后的日志（建议提高日志详细程度后复现并截取）。
4. **复现步骤**：清晰的操作顺序。
5. **远程连接信息**：涉及远程设备时，注明两端版本与使用的连接方式。

安全漏洞不在公开 Issue 中提交，参见 [安全模型](/zh-cn/docs/help/security/#安全问题报告)。
