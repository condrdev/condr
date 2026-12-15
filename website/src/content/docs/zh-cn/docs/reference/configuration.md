---
title: 配置与设置
description: Condr 的配置体系详解：UI 与 config.toml 设置、完整配置项、环境变量与各平台存储路径。
---

Condr 采用分层配置架构：
* **客户端设置**：控制前端外观与交互逻辑，仅作用于当前设备。
* **Server 设置**：控制终端实例、Worktree 及远程连接策略，作用于运行 Server 的宿主设备。
* **整机设置**：整台机器共用一组配置，本机上的所有 Condr 进程均会读取，例如代理设置。

所有配置均保存在同一份 `config.toml` 中，可在图形界面中调整，也可直接编辑文件。

---

## 图形设置界面

* **快捷键**：macOS 为 `Cmd + ,`，Windows / Linux 为 `Ctrl + ,`，在任何窗口都可以打开。设置会占满主窗口；点击 **返回**（Back）、按 `Esc` 或再按一次快捷键，即可回到之前的界面。
* **自动保存**：设置项变更会立即同步至 `config.toml`。文本输入框失焦、回车或点击 **保存**（Save）时触发写入。与默认值不同的设置项旁边有一个恢复默认值的按钮。

导航分为两个分区。**应用**（App）是本机自己的页面，不随所选设备变化。**设备**（Device）是一台设备的页面，在分区顶部的选择器中切换（每次打开设置都默认选中本机）；选择器旁的圆点显示连接状态，悬停可看到本机经由哪种方式连接它。未连接的设备在连上之前不会显示页面。

| 页面 | 分区 | 说明 |
| :--- | :--- | :--- |
| **外观**（Appearance） | 应用 | 外观主题（跟随系统、浅色、深色）、终端字体、深色与浅色模式各自的终端配色（整个界面的颜色都从它推导），以及 Preview 和 Diff 的语法高亮与字号 |
| **通知**（Notifications） | 应用 | 系统通知总开关及测试通知按钮 |
| **电源**（Power） | 应用 | 保持屏幕常亮（与侧边栏底部的咖啡杯图标联动） |
| **快捷键**（Shortcuts） | 应用 | 改绑或删除窗口级快捷键，macOS 上选择 **将 Option 用作 Meta 键**（Option as Meta），并列出终端自身的按键（只读） |
| **开发者**（Developer） | 应用 | 帧率监控开关，以及快速打开应用、配置、数据、状态和日志目录的按钮 |
| **许可证**（Licenses） | 应用 | 第三方开源依赖及开源协议 |
| **关于**（About） | 应用 | 版本信息与更新：当前状态及下一步（检查、安装、重试或查看）、自动检查开关与更新通道 |
| **通用**（General） | 设备 | **状态**（Status）：版本、运行时间、会话指标（Workspace 和 Pane 数量）以及最近错误日志。**终端**（Terminal）：新 Pane 启动的默认 Shell（留空则继承系统环境）和 **Shell 集成**（Shell integration）开关。最下方是 **重启 Condr**（Restart Condr） |
| **网络**（Network） | 设备 | 该设备用于 Peer-to-peer 连接和检查更新的代理：**系统**（System）、**不使用**（None），或选择 **手动**（Manual）并填写 URL |
| **配对设备**（Pair device） | 设备 | **配对**（Pair）：点击 **显示配对码**（Show pairing code）后，卡片左侧列出另一台电脑的操作步骤：打开 **连接远程设备**（Connect Remote Device），选择 **Peer-to-peer** 或 **Direct**，输入一次性配对码（后面带复制按钮）；右侧是供手机上的 Condr 扫描的二维码。**更换配对码**（New code）会生成新的一组，**复制链接**（Copy link）复制它们所代表的链接，三者都在 10 分钟后过期。设备配对成功后卡片会显示它的名字。同时开启 Peer-to-peer 和 Direct 时，在这里选择与另一台电脑相同的一种，二维码和链接会随之切换。选择 Direct 时还会显示要输入的主机和端口，主机是这台电脑提供的地址，可从输入框的列表中选择，也可以自行输入。连不上 Condr Cloud 时，Peer-to-peer 不显示配对码，步骤会改为粘贴链接。**设备**（Devices）：已配对设备，在线设备排在前面，每行都有 **取消配对**（Revoke）。**连接方式**（Connections）：**Peer-to-peer** 和 **Direct** 两个开关，以及 Direct 的监听地址；有修改等待重启时会出现 **重启 Condr**（Restart Condr） |
| **Agent 集成**（Agent integrations） | 设备 | 查看各 Agent 的 Hook 状态，支持一键安装、更新或卸载 |
| **Workspace**（Workspaces） | 设备 | 列出该设备上属于 Git 仓库的工作区；点进一个，编辑新 Worktree 要复制的被忽略文件（`.worktreeinclude`）、Setup 与 Teardown（`condr.toml`），以及运行配置。下方的**保存**（Save，`Cmd/Ctrl + S`）写入这些文件并确认其中的命令，**取消**（Cancel）丢弃修改；有未保存的修改时离开会先询问 |

> **权限限制**：通过 Direct 或 P2P 连接时，决定其他设备如何连入这台设备的设置（`网络`（Network）中的代理，以及 `配对设备`（Pair device）页 **连接方式**（Connections）中的所有项，包括 **重启 Condr**（Restart Condr））会置灰禁用，以防止改动导致当前连接中断；悬停可查看说明。如需修改，请在该设备上操作或通过 SSH 连接修改。其余设置均可正常调整，包括 **显示配对码**（Show pairing code），以及对当前所用设备之外的任意设备执行 **Remove**。

---

## 配置文件 `config.toml`

GUI 客户端、后台 Server 与 `condr` CLI 共用位于配置目录下的 `config.toml`（见[存储目录与文件系统](#存储目录与文件系统)）。所有字段均可选，缺省时载入系统内置默认值。

* **写入机制**：Condr 写入配置时使用文件锁规避并发竞争，并完整保留文件内的自定义注释与排版结构。
* **生效规则**：
  * 在图形界面修改的设置通常立即生效，但 `配对设备`（Pair device）页 **连接方式**（Connections）中的设置和 Peer-to-peer 代理除外。
  * 手动编辑 `[client]` 及其子表后，重启 GUI 窗口生效。
  * 手动编辑 `[server]` 及其子表后，需在终端运行 `condr server restart` 重启 Server。
  * 手动编辑 `[network]` 后，上述两项操作均需执行。
* **容错降级**：若配置文件出现语法或解析错误，Condr 会在窗口报错警示，并回退至全套默认参数运行。在修复语法错误前，UI 界面的改动将无法持久化。

---

## 客户端配置项

### `[client]` 基础偏好

```toml
[client]
appearance = "dark"
language = "zh-CN"
notifications = true
keep_awake = false
fps_monitor = false
```

| 键 | 类型 / 可选值 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `appearance` | `system` / `light` / `dark` | `dark` | 界面色彩模式。非法值自动降级为 `dark` |
| `language` | `en` / `zh-CN` | 不设 | 界面语言。不设时跟随系统首选语言：简体中文显示中文，其余显示英文。非法值视同不设 |
| `notifications` | bool | `true` | Agent 任务完成或需介入确认、程序请求通知（OSC 9 或 777），以及你没在看的 Pane 里长命令结束时的系统通知 |
| `keep_awake` | bool | `false` | 保持屏幕常亮，并阻止系统因空闲而休眠 |
| `fps_monitor` | bool | `false` | 在界面叠加显示实时帧率与资源占用 |
| `editor` | string | 空 | 上次通过 **在 … 中打开**（Open in）调用的编辑器名称，亦作为全局默认值（由 Condr 内部维护写入） |

### `[client.terminal]` 终端显示

```toml
[client.terminal]
font_family = "Cascadia Mono"
font_size = 13
dark_color_scheme = "Dracula"
light_color_scheme = "Catppuccin Latte"
macos_option_as_meta = "left"
```

| 键 | 类型 / 可选值 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `font_family` | string | `JetBrains Mono NL`（Condr 内置） | 终端以及界面中等宽文字的渲染字体，对应 **字体**（Font）下拉框，其中列出本机已安装的字体。留空时使用默认字体。未安装的字体，或在 Linux 上内嵌位图无法绘制的字体，会改用默认字体渲染，配置保持不变，设置页会在下拉框下方说明 |
| `font_size` | 6 ~ 72 | 界面等宽基准字号 | 像素单位。浮点数自动四舍五入，溢出范围截断至边界值 |
| `dark_color_scheme` | string | 空 | 深色模式下的终端配色：内置 iTerm2 主题标识，需与 **深色配色**（Dark colors）下拉项严格一致。深色模式下整个界面的颜色都从它推导。缺省、无法识别或是浅色配色时，使用默认深色调色板。程序向终端查询颜色（OSC 10/11，或问终端是深色还是浅色）时，得到的是当前模式的配色；多台桌面端连同一个 Device 时，以最后连上、最后改配色或最后切换模式的那台为准 |
| `light_color_scheme` | string | 空 | 浅色模式下的终端配色，对应 **浅色配色**（Light colors）下拉项。缺省、无法识别或是深色配色时，使用 GitHub Light Default |
| `macos_option_as_meta` | `off` / `left` / `right` / `both` | `off` | 仅 macOS：哪个 `Option` 键发送 Meta（`Esc` 加该键），而不是输入字符。非法值按 `off` 处理。见 [Option 作为 Meta](/zh-cn/docs/reference/keybindings/#option-作为-meta) |

### `[client.code]` 代码视图（Preview / Diff）

```toml
[client.code]
theme = "Dracula"
font_size = 14
```

| 键 | 类型 / 可选值 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `theme` | string | 空 | 语法高亮主题，需匹配 **外观 › 语法高亮**（Appearance › Syntax）选项。缺省或无法识别时，浅色界面使用 GitHub Light，深色界面使用 GitHub Dark |
| `font_size` | 6 ~ 72 | 界面等宽基准字号 | 代码视图字号，边界与取整逻辑同终端配置 |

### `[client.keybindings]` 窗口快捷键

```toml
[client.keybindings]
split-right = ["cmd-d", "cmd-\\"]
toggle-zoom = []
```

每一项整体替换一个动作在本平台的默认按键；`[]` 表示不留任何按键；没有写的动作保持默认。**设置 › 快捷键**（Settings › Shortcuts）也写在这里，并且只写与默认不同的部分。

* **按键写法**：`cmd`、`ctrl`、`alt`、`shift` 用 `-` 连接一个键，例如 `cmd-shift-d`、`alt-shift-=` 或 `f6`。Windows 和 Linux 上 `cmd` 指 Windows 键或 Super 键。
* **抢占按键**：一项写到的按键会从任何动作的默认按键中拿走。两项写了同一个键时，在下表中排在前面的动作保留它。
* **被忽略的按键**：无法解析的、既不带 `cmd`、`ctrl`、`alt` 也不是 F 键的，以及 macOS 自身占用的（`cmd-q`、`cmd-h`、`cmd-alt-h`、`cmd-m`、`cmd-ctrl-f`）。同一项里的其余按键照常生效，快捷键（Shortcuts）页会在该动作下方说明原因。值不是列表时保持默认。
* 手动编辑此表后需重启客户端。

| 分组 | 名称 |
| --- | --- |
| 应用（Application） | `open-settings`、`toggle-sidebar`、`toggle-right-sidebar`、`open-git-graph`、`search-actions`、`go-to`、`go-back`、`go-forward` |
| 设备（Devices） | `connect-remote-device`、`reconnect-device` |
| Workspaces | `next-workspace`、`previous-workspace`、`new-workspace`、`rename-workspace`、`close-workspace` |
| Agents | `next-agent`、`previous-agent` |
| Tabs | `new-tab`、`next-tab`、`previous-tab`、`rename-tab`、`close-tab`、`go-to-tab-1` … `go-to-tab-9` |
| Panes | `find`、`split-right`、`split-down`、`close-pane`、`toggle-zoom`、`focus-left`、`focus-right`、`focus-up`、`focus-down`、`resize-left`、`resize-right`、`resize-up`、`resize-down`、`swap-left`、`swap-right`、`swap-up`、`swap-down` |

设备（Devices）组、Workspace 与 Tab 的重命名和关闭、新建 Workspace（New workspace）以及 Pane 的交换默认没有按键，需要时自己绑定。打开[搜索](/zh-cn/docs/reference/keybindings/#搜索)的双击 `Shift` 不在这张表里，不能修改。

### `[client.updates]` 软件更新

```toml
[client.updates]
auto_check = true
channel = "stable"
```

| 键 | 类型 / 可选值 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `auto_check` | bool | `true` | 自动检查更新（客户端启动 5 秒后首次运行，随后每 5 小时一次）。macOS 与 Windows 上发现新版本会在后台下载；点击 **安装** 之前不会安装任何东西 |
| `channel` | `stable` / `nightly` | 当前版本通道 | 窗口与 `condr server upgrade` 跟随的更新通道。通道特性详见[版本发布说明](/zh-cn/docs/start/install/#版本发布通道) |

### `[[client.servers]]` 远程设备列表

```toml
[[client.servers]]
name = "build-box"
address = "ssh://rocky@build-box"

[[client.servers]]
name = "home"
address = "tcp://<device key>@192.168.1.20:2637"
```

通过数组表管理远程设备：

* `name`：设备在侧边栏中的名称，同时作为 `condr --device <name>` 的路由参数。
* `address`：连接 URI，格式需以 `ssh://`、`tcp://` 或 `p2p://` 开头（不含一次性 Invite 密钥）。各协议格式要求参见[远程连接规范](/zh-cn/docs/using/remote/)。
* `auto_connect`：GUI 启动时是否连接该设备，省略时为 `true`。断开设备会写入 `auto_connect = false`，下次启动时它保持断开；再次连接会删除这一项。

> 该列表由 GUI 自动持久化管理；CLI 仅具备只读权限。若某个设备的 URI 解析失败，Condr 会跳过该项并提示错误，其余设备照常连接。

### `[[client.editors]]` 外部编辑器注册

```toml
[[client.editors]]
name = "Helix"
command = ["hx"]
```

向右键 **在 … 中打开**（Open in）级联菜单注册外部可执行程序：

* `name`：菜单中渲染的项目展示名。
* `command`：可执行程序及前置参数。Condr 在拉起进程时会将目标文件/目录路径作为末尾参数传入。

手工编辑此块需重启客户端生效。Condr 针对各项目的选定记录存放于 `[[client.workspace_editors]]`（此表供运行时内部存储，不建议手动改动）。详细示例见[首选项配置](/zh-cn/docs/using/preferences/#自定义外部编辑器-open-in-editor)。

---

## Server 端配置项

Server 配置仅在守护进程冷启动时装载。手动编辑后，必须通过 `condr server restart` 重新加载。

### `[server]` 网络监听

```toml
[server]
listen = "0.0.0.0:2637"
```

| 键 | 类型 / 格式 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `listen` | `IP:PORT` | 空 | 供 Direct 连接使用的附加 TCP 监听地址（必须为标准 IP 地址，不支持主机名域名解析）。未设置时不监听 TCP，仅接受本机 socket 连接。执行 `condr server start --listen` 会自动回写该项 |

### `[server]` Worktree 存放位置

```toml
[server]
worktree_root = "~/worktrees"
```

| 键 | 类型 / 格式 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `worktree_root` | path | 空 | 统一托管 Git Worktree 的物理根路径 |

`worktree_root` 的路径风格直接决定 Worktree 的磁盘存放结构：

| 模式 | 解析规则 | 目录结构示例 |
| --- | --- | --- |
| **缺省** | 依附各代码仓库同级 | `<repo>.worktrees/<branch>` |
| **绝对路径 / `~` 开头** | 统一收拢至指定根目录 | `<root>/<repo>/<branch>` |
| **相对路径** | 挂载于各仓库根目录内部 | `<repo>/<root>/<branch>` |

*注：分支路径中除字母、数字、`.`、`_`、`-` 外的特殊字符统一转义为 `-`。例如按上方示例配置，仓库 `my-app` 的分支 `feat/login` 将映射至 `~/worktrees/my-app/feat-login`。*

`condr worktree create` 按这条规则放置 Worktree，创建 Worktree 对话框的 **位置** 也从这里开始；之后 GUI 会记住你上次给每个仓库选的位置。

### `[server.p2p]` 点对点连接

```toml
[server.p2p]
enabled = true
```

| 键 | 类型 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `enabled` | bool | `false` | 启用 P2P 穿透服务。执行 `condr server start --p2p` 时自动置为 `true` |

### `[server.terminal]` 终端环境

```toml
[server.terminal]
shell = "/opt/homebrew/bin/fish"
shell_integration = true
```

| 键 | 类型 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `shell` | path | 空 | 新 Pane 派生进程的可执行路径。缺省状态下，Unix-like 系统读取 `$SHELL`，Windows 依序探测 `pwsh.exe`、`powershell.exe` 与 `%ComSpec%` |
| `shell_integration` | bool | `true` | 给 zsh、bash、fish 以及 Windows 上的 PowerShell 和 Git Bash 加载 Condr 的 [Shell 集成](/zh-cn/docs/using/preferences/#shell-集成)。对之后新建的 Pane 生效 |

若在 **设置 › 通用**（Settings › General）界面中修改 Shell，系统将直接热更新：后续新建的 Pane 立即生效，无须重启 Server。

---

## 整机配置项

不带 `client` 或 `server` 前缀的配置表由该机器上的所有 Condr 进程读取。在 GUI 中，它们与 Server 设置一样通过该机器的 Server 进行修改。

### `[network.proxy]` 代理

```toml
[network.proxy]
mode = "manual"
url = "http://user:password@proxy:8080"
```

| 键 | 类型 / 取值 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `mode` | `system` / `none` / `manual` | `system` | `system` 优先读取 `HTTPS_PROXY`（或 `ALL_PROXY`）与 `NO_PROXY`，再读取 Windows 或 macOS 系统代理。`none` 完全不使用代理。`manual` 使用 `url` 的配置 |
| `url` | `http://` 或 `https://` URL | 空 | `manual` 模式使用的代理地址，若需认证可包含 `user:password@`。切换到其他模式时保留该值。在 `manual` 模式下留空表示不使用代理 |

代理设置作用于 Server 连接 Condr relay 的 Peer-to-peer 网络连接、窗口的检查与下载更新，以及 `condr server upgrade`。Peer-to-peer 在 Server 重启后应用新代理；窗口则立即生效。

---

## 环境变量参考

| 变量 | 描述 |
| --- | --- |
| `CONDR_LOG` | 基于 `tracing` 的 EnvFilter 日志过滤规则（例如 `debug` 或 `condr_server=trace`）。默认：`warn,condr_core=info,condr_client=info,condr_host=info,condr_server=info,condr_gui=info` |
| `CONDR_LOG_DIR` | 自定义日志落盘目录 |
| `CONDR_CONFIG_DIR` | 自定义配置文件根目录 |
| `CONDR_DATA_DIR` | 自定义应用持久化数据目录 |
| `CONDR_STATE_DIR` | 自定义状态目录（窗口状态与 Session 快照） |
| `CONDR_RUNTIME_DIR` | 自定义运行时目录（本机 Server 的默认 socket 与窗口的单实例锁） |
| `CONDR_SOCKET_PATH` | 自定义本机 Server 的 IPC 路径（Unix domain socket 或 Windows 命名管道） |
| `CONDR_DEVICE` | 指定 `--device` 参数的全局缺省目标 |
| `CONDR_VERSION` | 安装脚本抓取的软件版本（例如 `nightly` 或 `v0.1.0`） |
| `CONDR_INSTALL_DIR` | 安装脚本与 `condr server install` 部署二进制文件的目标目录 |
| `CONDR_INSTALL_ARGS` | Windows 安装脚本透传给 `condr server install` 的扩展入参（如 `--force`） |

> **进程上下文继承**：Server 会完整继承启动它的进程环境，不会自行读取 Shell 配置文件。例如在终端执行 `CONDR_LOG=debug condr server restart` 即可重启 Server 并开启 Debug 日志。修改 `.zshrc` / `.bashrc` 后，需在已加载新配置的终端中执行 `condr server restart`；设置界面的 **重启 Condr**（Restart Condr）会沿用旧 Server 的环境变量。

每个 Pane 会话自动挂载的环境变量见 [Agent 自动化指南](/zh-cn/docs/using/automation/)。

---

## 存储目录与文件系统

### 跨平台目录映射

| 分类 | Linux | macOS | Windows |
| --- | --- | --- | --- |
| **配置** (`config.toml`) | `~/.config/condr` | `~/Library/Application Support/condr` | `%APPDATA%\condr` |
| **数据** (设备公私钥、配对表) | `~/.local/share/condr` | `~/Library/Application Support/condr` | `%LOCALAPPDATA%\condr` |
| **状态** (Session 拓扑快照) | `~/.local/state/condr` | `~/Library/Application Support/condr` | `%LOCALAPPDATA%\condr` |
| **日志** | `~/.local/state/condr` | `~/Library/Logs/condr` | `%LOCALAPPDATA%\condr` |
| **运行时** (Socket / 临时文件) | `$XDG_RUNTIME_DIR/condr` | `$TMPDIR/condr` | `%LOCALAPPDATA%\condr\runtime` |
| **二进制** (`condr` 核心程序) | `~/.local/opt/condr` | `~/.local/opt/condr` | `%LOCALAPPDATA%\Programs\Condr` |

* **XDG 兼容**：Linux 平台严格遵循 `XDG_CONFIG_HOME`、`XDG_DATA_HOME` 与 `XDG_STATE_HOME` 规范。未指定 `XDG_RUNTIME_DIR` 时自动回退至 `~/.local/share/condr/runtime`。
* **快速访问**：UI 界面可在 **设置 › 开发者 › 位置**（Settings › Developer › Locations）点击对应按钮直达目标路径。

### 核心运行时文件

| 文件名 | 所属范畴 | 功能定义 | 移除影响 |
| --- | --- | --- | --- |
| `config.toml` | 配置 | 全局窗口与 Server 核心配置 | 所有参数回退为默认值，已保存的远程连接列表清空 |
| `device-key` | 数据 | 设备非对称加密密钥 | 下次启动重新生成公私钥对并清空配对表；既有对端连接需重新授权 |
| `authorized-clients.json` | 数据 | 配对白名单列表（JSON 数组，每台设备一项） | 已配对设备下次连接时被拒绝，需重新配对 |
| `condr-server-<id>.snapshot` | 状态 | Session 结构快照（Workspace、Tab 与 Pane 布局） | *需停机操作*。下次冷启动时丢弃所有会话上下文（磁盘已检出 Worktree 不受损） |
| `updates/` | 数据 | 最新下载的更新安装包，仅 macOS 与 Windows | 下次检查时重新下载 |
| `condr-gui.state` | 状态 | 前端窗口几何尺寸、分栏折叠与各 Workspace 打开的 Tab 状态 | 窗口重置为初始居中尺寸与默认布局 |
| `condr-server-<id>.<date>.log` | 日志 | Server 运行流水（按日轮转，仅滚动保留近 7 份） | 无直接影响 |
| `condr-gui.<date>.log` | 日志 | 前端渲染流水（轮转规则同上） | 无直接影响 |
| `condr-server-<id>.stderr` | 日志 | 后台崩溃或未捕获的 Panic 堆栈输出 | 无直接影响 |

> **安全与权限约束**：密钥与 Invite 属于敏感鉴权文件。在 Linux / macOS 下，权限必须限制为 `0600`（所有者读写），任何组读或其他可读权限将导致 Condr 拒绝加载；Windows 环境下程序会自动配置 ACL，将其严格收敛至当前用户上下文。

:::note[配对白名单格式]
0.1.13 及更早版本以逐行文本 `authorized-clients` 保存配对白名单；新版本首次读取时会将其转换为 `authorized-clients.json`，既有配对不受影响。
:::

---

## 延伸阅读

* [快捷键与偏好设置](/zh-cn/docs/using/preferences/)：按键映射、外部编辑器挂载与默认终端 Shell 调整
* [远程连接与网络拓扑](/zh-cn/docs/using/remote/)：配置 Direct 与 P2P 穿透的端到端安全实践
* [CLI 参考手册](/zh-cn/docs/reference/cli/)：命令行语法与 Server 后台服务生命周期管理
* [故障排查指南](/zh-cn/docs/help/troubleshooting/)：常见连接中断、权限被拒与崩溃日志分析
