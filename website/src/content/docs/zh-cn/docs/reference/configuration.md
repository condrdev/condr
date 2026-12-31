---
title: 配置参考
description: 图形设置界面、config.toml 配置项、仓库级配置文件、环境变量与各平台存储目录
---

Condr 的配置分为三个层级：

- **客户端设置**：控制界面外观与交互行为，仅作用于当前设备。
- **Server 设置**：控制终端、Worktree 与远程连接，作用于运行 Server 的设备。
- **整机设置**：整台机器共用一组配置，本机所有 Condr 进程均会读取，例如代理设置。

三类配置保存在同一份 `config.toml` 文件中，可通过图形界面修改，也可直接编辑文件。

## 图形设置界面

- **打开与返回**：按 `Cmd + ,`（Windows 与 Linux 为 `Ctrl + ,`）可在任意窗口打开设置页。设置占满主窗口；点击 **返回**（Back）、按 `Esc` 或再按一次快捷键可回到原界面。
- **保存方式**：选项变更后立即写入 `config.toml`。文本输入框在失焦、按 `Enter` 或点击 **保存**（Save）时写入。与默认值不同的项旁显示恢复默认值的按钮。

设置导航分为两个分区。**应用**（App）分区属于本机客户端，不随所选设备变化。**设备**（Device）分区属于选中的设备，在分区顶部的选择器中切换（每次打开默认选中本机）；选择器旁的圆点表示连接状态，悬停显示本机使用的连接方式。未连接的设备在连上之前不显示设置页。

| 页面 | 分区 | 内容 |
| :--- | :--- | :--- |
| **外观**（Appearance） | 应用 | 界面语言、主题（**跟随系统**、**浅色**、**深色**）、界面字体、终端和代码字体、深色与浅色模式各自的终端配色（界面颜色由此推导），以及 Preview Pane 与 Diff Pane 的语法高亮 |
| **终端与对话**（Terminal & Chat） | 应用 | 新建 Tab 时打开终端还是对话、Agent 工作时在对话中按 `Enter` 的作用，以及终端的 **选中即复制**（Copy on select）开关 |
| **侧边栏**（Sidebar） | 应用 | 左侧边栏顶部入口（搜索、Tasks、Experts、Forward Ports）的显示开关 |
| **通知**（Notifications） | 应用 | 系统通知总开关与发送测试通知按钮 |
| **快捷键**（Shortcuts） | 应用 | 修改或清除窗口快捷键，macOS 上配置 **将 Option 用作 Meta 键**（Option as Meta），并只读列出终端自身按键 |
| **外部应用**（External apps） | 应用 | **在 … 中打开**（Open in）提供的编辑器，以及打开文件夹与显示文件所用的命令 |
| **关于**（About） | 应用 | 版本信息与第三方 **许可证**（Licenses）。**更新**（Updates）：当前状态与操作按钮（检查、安装、重试或查看）、自动检查开关与更新通道。**诊断**（Diagnostics）：**FPS 监视器**（FPS monitor）开关。**位置**（Locations）：打开应用程序、配置、数据、状态与日志目录的按钮。 |
| **通用**（General） | 设备 | **连接**（Connection，仅远程设备）：连接方式、地址或 Peer-to-peer 路径，以及延迟。**状态**（Status）：版本、运行时长、会话计数、操作系统、CPU、内存、GPU 与磁盘用量，以及最近错误。**终端**（Terminal）：新 Pane 的默认 Shell（留空时沿用系统默认）与 **Shell 集成**（Shell integration）开关。**启动**（Startup）：**登录时启动 Condr**（Start Condr at login；Linux 为 **开机时启动 Condr**，Start Condr at boot）。页面底部为 **重启 Condr**（Restart Condr）。 |
| **网络**（Network） | 设备 | 该设备用于 Peer-to-peer 连接与更新检查的代理：**系统**（System）、**不使用**（None）或 **手动**（Manual）并填写代理 URL |
| **配对设备**（Pair device） | 设备 | **配对**（Pair）：配对码、二维码与配对链接生成（详见下文）。**设备**（Devices）：已配对设备列表，在线设备排在前面，每行提供 **取消配对**（Revoke）。**连接方式**（Connections）：**Peer-to-peer** 与 **Direct** 开关以及 Direct 监听地址；存在待重启生效的修改时显示 **重启 Condr**。 |
| **Agent 集成**（Agent integrations） | 设备 | **对话**（Chat）：空闲的 Agent 保留多久（**结束空闲的 Agent**，End idle Agents after）。**编排**（Orchestration）：Condr Skill 的状态。**Hook**（Hooks）：各 Agent 是否位于该设备的 `PATH` 中，未检测到时提供官方安装页面链接，并标示对 OSC 7501 的支持。Skill 与 Hook 均可在此安装、更新或卸载。 |
| **Workspace**（Workspaces） | 设备 | 列出该设备上属于 Git 仓库的 Workspace；点入后编辑 `.worktreeinclude`、`condr.toml` 的 Setup 与 Teardown，以及运行配置。下方 **保存**（`Cmd + S` 或 `Ctrl + S`）写入文件并确认命令，**取消**（Cancel）放弃修改；存在未保存修改时离开会先询问。 |

在 **配对设备** 的 **配对** 一组中，点击 **显示配对码**（Show pairing code）后：

- 卡片左侧列出另一台电脑的操作步骤：打开 **连接远程设备**（Connect Remote Device），选择 **Peer-to-peer** 或 **Direct**，输入一次性配对码（旁附复制按钮）；右侧为供手机端扫描的二维码。
- 点击 **更换配对码**（New code）生成新的一组，点击 **复制链接**（Copy link）复制对应链接；配对码、二维码与链接均在 10 分钟后过期。设备配对成功后，卡片显示其名称。
- 同时开启 Peer-to-peer 与 Direct 时，可在此切换配对方式，二维码与链接随之更新。选择 Direct 时同时显示主机与端口，主机可从列表选择或手动输入。无法连接 Condr Cloud 时，Peer-to-peer 不显示配对码，步骤改为粘贴链接。

:::note
通过 Direct 或 Peer-to-peer 连接远程设备时，可能中断当前连接的设置（**网络** 中的代理，以及 **配对设备** 中 **连接方式** 的所有项与 **重启 Condr**）会置灰禁用，悬停可查看原因。如需修改，需在该设备本机操作或通过 SSH 连接后修改。其余设置均可正常修改，包括 **显示配对码** 以及对当前连接设备之外的任意设备执行 **取消配对**。
:::

## 配置文件 `config.toml`

图形界面、Server 与 `condr` CLI 共用位于配置目录的 `config.toml`（见 [存储目录与文件](#存储目录与文件)）。所有字段均可选，缺省时使用内置默认值。

- **并发写入**：Condr 通过跨进程文件锁读写 `config.toml`，并保留文件中的原有注释与格式。
- **生效方式**：
  - 在图形界面修改的设置通常立即生效，**配对设备** 页 **连接方式** 中的设置与 Peer-to-peer 代理除外。
  - 手动编辑 `[client]` 及其子表后，重启窗口生效。
  - 手动编辑 `[server]` 及其子表后，在终端运行 `condr server restart` 生效。
  - 手动编辑 `[network]` 后，两项操作均需执行。
- **语法错误处理**：配置文件存在语法或解析错误时，窗口报错并回退至默认配置。修复语法并重启前，界面中对设备列表的更改不会保存。

## 客户端配置项

### `[client]` 基础偏好

```toml
[client]
appearance = "dark"
language = "zh-CN"
notifications = true
keep_awake = false
keep_running_after_quit = true
fps_monitor = false
```

| 键 | 类型或可选值 | 默认值 | 说明 |
| :--- | :--- | :--- | :--- |
| `appearance` | `system` / `light` / `dark` | `dark` | 界面主题模式；无效值按 `dark` 处理 |
| `language` | `en` / `zh-CN` / `zh-TW` / `ja` | 不设 | 界面语言。不设时跟随系统首选语言，都不支持时显示英文；无效值视同不设。 |
| `notifications` | bool | `true` | 系统通知开关，涵盖 Agent 工作完成或需要处理、程序请求通知（OSC 9 或 777）以及未查看的 Pane 中长命令结束 |
| `keep_awake` | bool | `false` | 保持屏幕常亮并阻止系统因空闲休眠，对应侧边栏底部的图标 |
| `keep_running_after_quit` | bool | `true` | 退出桌面应用后，本机 Server 及其终端与 Agent 继续运行；设为 `false` 时随退出一并停止 |
| `new_tab_opens` | `terminal` / `chat` | `terminal` | **+**、其快捷键与新 Workspace 的首个 Pane 打开的内容；`chat` 仅在设备支持[对话](/zh-cn/docs/using/chats/)时生效 |
| `default_send` | `steer` / `queue` | `steer` | Agent 工作时在[对话](/zh-cn/docs/using/chats/#消息)中按 `Enter` 是插话还是排队，对应 **设置 › 终端与对话**（Settings › Terminal & Chat）中的 **默认发送**（Default send）；`Cmd/Ctrl + Enter` 的作用相反 |
| `fps_monitor` | bool | `false` | 在界面叠加显示实时帧率与资源占用 |
| `editor` | string | 空 | 上次通过 **在 … 中打开**（Open in）使用的编辑器名称，作为默认编辑器（由 Condr 自动维护） |

### `[client.sidebar]` 侧边栏入口

```toml
[client.sidebar]
search = true
tasks = true
experts = true
ports = true
```

| 键 | 类型 | 默认值 | 说明 |
| :--- | :--- | :--- | :--- |
| `search` | bool | `true` | **搜索**（Search）入口 |
| `tasks` | bool | `true` | **Tasks** 入口 |
| `experts` | bool | `true` | **Experts** 入口 |
| `ports` | bool | `true` | **Forward Ports** 入口 |

设为 `false` 时隐藏对应入口，功能本身不受影响。

### `[client.interface]` 界面字体

```toml
[client.interface]
font_family = "Microsoft YaHei UI"
font_size = 14
```

| 键 | 类型或可选值 | 默认值 | 说明 |
| :--- | :--- | :--- | :--- |
| `font_family` | string | 系统界面字体 | 界面与对话的字体，对应 **界面字体**（Interface font）下的 **字体**（Font）。留空使用默认字体；未安装的字体，以及在 Linux 上内嵌位图无法绘制的字体，改用默认字体渲染；配置值保持不变，并在下拉列表下方提示。 |
| `font_size` | 10 ~ 24 | `14` | 界面与对话的字号，像素单位，界面其余尺寸随之缩放；浮点数四舍五入，超出范围截断至边界值 |

### `[client.terminal]` 终端显示

```toml
[client.terminal]
font_family = "Cascadia Mono"
font_size = 14
dark_color_scheme = "Dracula"
light_color_scheme = "Catppuccin Latte"
macos_option_as_meta = "left"
copy_on_select = true
```

| 键 | 类型或可选值 | 默认值 | 说明 |
| :--- | :--- | :--- | :--- |
| `font_family` | string | `JetBrains Mono NL`（Condr 内置） | 终端和代码的字体，对应 **终端和代码字体**（Terminal and code font）下的 **字体**（Font）。代码包括 Preview Pane、Diff Pane，以及对话中的代码块、diff、命令和输出。留空使用默认字体；未安装的字体，以及在 Linux 上内嵌位图无法绘制的字体，改用默认字体渲染；配置值保持不变，并在下拉列表下方提示。 |
| `font_size` | 6 ~ 24 | `14` | 终端和代码的字号，像素单位；浮点数四舍五入，超出范围截断至边界值 |
| `dark_color_scheme` | string | 空 | 深色模式下的终端配色，需与 **深色配色**（Dark colors）列表项一致。深色模式下整个界面的颜色由此推导；缺省、无法识别或为浅色配色时使用默认深色调色板。程序查询终端颜色（OSC 10/11 或深浅模式）时返回当前模式配色；多台桌面端连接同一设备时，以最后连接、修改配色或切换模式的一台为准。 |
| `light_color_scheme` | string | 空 | 浅色模式下的终端配色，对应 **浅色配色**（Light colors）列表项；缺省、无法识别或为深色配色时使用 GitHub Light Default |
| `macos_option_as_meta` | `off` / `left` / `right` / `both` | `off` | 仅 macOS：指定哪个 `Option` 键发送 Meta（`Esc` 加该键）而非输入字符；无效值按 `off` 处理，见 [Option 作为 Meta](/zh-cn/docs/reference/keybindings/#option-作为-meta) |
| `copy_on_select` | bool | `false` | 选中终端文本后立即复制到剪贴板，对应 **设置 › 终端与对话**（Settings › Terminal & Chat）中的 **选中即复制**（Copy on select），见 [链接与文本选择](/zh-cn/docs/using/terminal/#链接与文本选择) |

### `[client.code]` 代码视图

```toml
[client.code]
theme = "Dracula"
```

| 键 | 类型或可选值 | 默认值 | 说明 |
| :--- | :--- | :--- | :--- |
| `theme` | string | 空 | Preview Pane 与 Diff Pane 的语法高亮主题，需与 **高亮主题**（Highlight theme）列表项一致；缺省或无法识别时，浅色界面使用 GitHub Light，深色界面使用 GitHub Dark |

### `[client.keybindings]` 窗口快捷键

```toml
[client.keybindings]
split-right = ["cmd-d", "cmd-\\"]
toggle-zoom = []
```

每条配置整体替换对应动作在当前平台的默认按键；`[]` 表示清除所有按键；未列出的动作保持默认。**设置 › 快捷键**（Settings › Shortcuts）也会写入此表，且仅写入与默认不同的项。

- **按键写法**：使用 `-` 连接修饰键（`cmd`、`ctrl`、`alt`、`shift`）与按键，例如 `cmd-shift-d`、`alt-shift-=` 或 `f6`。Windows 与 Linux 上 `cmd` 表示 Windows 键或 Super 键。
- **冲突处理**：写入的按键会从原有动作的默认绑定中移出。两项指定同一按键时，下表中排在前面的动作保留该按键。
- **忽略规则**：无法解析的按键、未带 `cmd` / `ctrl` / `alt` 且非 F 键的按键，以及 macOS 系统保留键（`cmd-q`、`cmd-h`、`cmd-alt-h`、`cmd-m`、`cmd-ctrl-f`）会被忽略。同一列表中的其他按键照常生效，**快捷键** 页面会在对应动作下方说明原因。值不是列表时保持默认。
- **生效方式**：手动编辑此表后需重启窗口。

| 分组 | 动作名称 |
| :--- | :--- |
| 应用（Application） | `open-settings`、`open-first-run-setup`、`toggle-sidebar`、`toggle-right-sidebar`、`open-git-graph`、`toggle-tasks`、`toggle-experts`、`toggle-ports`、`new-task`、`search-actions`、`go-to`、`go-back`、`go-forward` |
| 设备（Devices） | `connect-remote-device`、`reconnect-device` |
| Workspace | `next-workspace`、`previous-workspace`、`new-workspace`、`rename-workspace`、`run`、`edit-run-configurations`、`close-workspace` |
| Agent | `next-agent`、`previous-agent` |
| Tab | `new-tab`、`next-tab`、`previous-tab`、`rename-tab`、`close-tab`、`go-to-tab-1` … `go-to-tab-9` |
| Pane | `find`、`split-right`、`split-down`、`close-pane`、`toggle-zoom`、`focus-left`、`focus-right`、`focus-up`、`focus-down`、`resize-left`、`resize-right`、`resize-up`、`resize-down`、`swap-left`、`swap-right`、`swap-up`、`swap-down` |

其中 `open-first-run-setup`、`open-git-graph`、`toggle-tasks`、`toggle-experts`、`toggle-ports`、`new-task`、`go-back`、`go-forward`、`run`、`edit-run-configurations`，以及设备组全部动作、新建/重命名/关闭 Workspace、重命名/关闭 Tab 与 Pane 交换均默认没有按键，需自行绑定。打开 [搜索](/zh-cn/docs/reference/keybindings/#搜索) 的连按两次 `Shift` 不在此表中，不可修改。

### `[client.updates]` 软件更新

```toml
[client.updates]
auto_check = true
channel = "stable"
```

| 键 | 类型或可选值 | 默认值 | 说明 |
| :--- | :--- | :--- | :--- |
| `auto_check` | bool | `true` | 自动检查更新（窗口启动 5 秒后首次检查，之后每 5 小时一次）。macOS 与 Windows 发现新版本后会在后台下载，点击 **安装**（Install）前不会安装。 |
| `channel` | `stable` / `nightly` | 当前版本通道 | 窗口与 `condr server upgrade` 跟随的更新通道，详见 [更新通道](/zh-cn/docs/start/install/#更新通道) |

### `[[client.servers]]` 远程设备列表

```toml
[[client.servers]]
name = "build-box"
address = "ssh://rocky@build-box"

[[client.servers]]
name = "home"
address = "tcp://<device key>@192.168.1.20:2637"
```

通过数组表记录远程设备：

- `name`：设备在侧边栏中的名称，同时作为 `condr --device <name>` 的目标名称。
- `address`：连接地址，以 `ssh://`、`tcp://` 或 `p2p://` 开头（不含一次性邀请）。格式说明见 [远程连接](/zh-cn/docs/using/remote/)。
- `auto_connect`：窗口启动时是否自动连接该设备，缺省为 `true`。手动断开设备会写入 `auto_connect = false`，下次启动保持断开；再次连接会移除该键。

:::note
该列表由窗口自动维护，CLI 仅读取。若某台设备的地址解析失败，Condr 会跳过该项并提示错误，其余设备照常连接。
:::

### `[[client.editors]]` 外部编辑器

```toml
[[client.editors]]
name = "Helix"
command = "wezterm start hx"

[[client.editors]]
name = "VS Code Insiders"
command = "code-insiders --reuse-window"
```

向 **在 … 中打开** 菜单添加外部编辑器：

- `name`：菜单中显示的名称。
- `command`：程序及其参数，写在一行内。目标文件或目录路径填入 `{path}` 所在位置；未写 `{path}` 时作为末尾参数传入。

也可在 **设置 › 外部应用**（Settings › External apps）中管理。手动编辑后需重启窗口生效。每个项目选用的编辑器保存在 `[[client.workspace_editors]]`（由 Condr 自动维护，不建议手动修改）。配置示例见 [外部编辑器](/zh-cn/docs/using/preferences/#外部编辑器)。

### `[client.file_manager]` 文件管理器

```toml
[client.file_manager]
open = 'C:\Tools\XYplorer\XYplorer.exe'
reveal = 'C:\Tools\XYplorer\XYplorer.exe /select={path}'
```

| 键 | 类型 | 默认值 | 说明 |
| :--- | :--- | :--- | :--- |
| `open` | string | 空 | 显示文件夹内容的命令；留空时使用系统文件管理器 |
| `reveal` | string | 空 | 在所在文件夹中选中文件或文件夹的命令；留空时用 `open` 打开所在文件夹，`open` 也为空时使用系统文件管理器 |

命令的写法与 `[[client.editors]]` 相同。Windows 路径用单引号可保留反斜杠原样。也可在 **设置 › 外部应用**（Settings › External apps）中设置；手动编辑后需重启窗口生效。示例见 [文件管理器](/zh-cn/docs/using/preferences/#文件管理器)。

## Server 配置项

Server 配置在启动时读取。手动编辑后需执行 `condr server restart` 使修改生效。

### `[server]` 网络监听

```toml
[server]
listen = "0.0.0.0:2637"
```

| 键 | 类型或格式 | 默认值 | 说明 |
| :--- | :--- | :--- | :--- |
| `listen` | `IP:PORT` | 空 | Direct 连接使用的附加 TCP 监听地址（须为 IP 地址，不支持域名）。留空时不监听 TCP，仅接受本机 socket 连接；执行 `condr server start --listen` 会写入此项。 |

### `[server]` Worktree 存放位置

```toml
[server]
worktree_root = "~/worktrees"
```

| 键 | 类型或格式 | 默认值 | 说明 |
| :--- | :--- | :--- | :--- |
| `worktree_root` | path | 空 | Managed Worktree 的默认根路径 |

路径形式决定 Worktree 的目录结构：

| 路径形式 | 解析规则 | 目录示例 |
| :--- | :--- | :--- |
| 缺省 | 位于仓库目录同级 | `<repo>.worktrees/<branch>` |
| 绝对路径或 `~` 开头 | 按仓库分组存放在指定目录下 | `<root>/<repo>/<branch>` |
| 相对路径 | 位于各仓库根目录内 | `<repo>/<root>/<branch>` |

分支名中除字母、数字、`.`、`_`、`-` 以外的字符替换为 `-`。按上方示例配置时，仓库 `my-app` 的分支 `feat/login` 对应 `~/worktrees/my-app/feat-login`。

`condr worktree create` 按此规则确定目录；创建 Worktree 对话框的 **位置**（Location）默认取该值，之后窗口会记住每个仓库上次选择的位置。

### `[server.p2p]` Peer-to-peer 连接

```toml
[server.p2p]
enabled = true
```

| 键 | 类型 | 默认值 | 说明 |
| :--- | :--- | :--- | :--- |
| `enabled` | bool | `false` | 启用 Peer-to-peer；执行 `condr server start --p2p` 会写入 `true` |

### `[server.terminal]` 终端环境

```toml
[server.terminal]
shell = "/opt/homebrew/bin/fish"
shell_integration = true
```

| 键 | 类型 | 默认值 | 说明 |
| :--- | :--- | :--- | :--- |
| `shell` | string | 空 | 新 Pane 启动默认 Shell 的命令行：程序的路径或名称，可带参数。引号与变量规则见 [默认 Shell](/zh-cn/docs/using/preferences/#默认-shell)。留空时，Unix 读取 `$SHELL`，Windows 依次查找 `pwsh.exe`、`powershell.exe` 与 `%ComSpec%`。 |
| `shell_integration` | bool | `true` | 为 zsh、bash、fish 以及 Windows 上的 PowerShell 与 Git Bash 加载 [Shell 集成](/zh-cn/docs/using/terminal/#shell-集成)，对之后新建的 Pane 生效 |

在 **设置 › 通用** 中修改默认 Shell 会立即对后续新建的 Pane 生效，无需重启 Server。

### `[server.chat]` 对话

```toml
[server.chat]
idle_minutes = 480
```

| 键 | 类型 | 默认值 | 说明 |
| :--- | :--- | :--- | :--- |
| `idle_minutes` | 整数 | `180` | 对话中 [空闲的 Agent](/zh-cn/docs/using/chats/#运行与重启) 保留进程的分钟数；`0` 表示从不结束 |

## 整机配置项

不带 `client` 或 `server` 前缀的配置表由本机所有 Condr 进程共用。在图形界面中，这类设置与 Server 设置一样通过该设备的 Server 修改。

### `[network.proxy]` 代理

```toml
[network.proxy]
mode = "manual"
url = "http://user:password@proxy:8080"
```

| 键 | 类型或可选值 | 默认值 | 说明 |
| :--- | :--- | :--- | :--- |
| `mode` | `system` / `none` / `manual` | `system` | `system` 优先读取 `HTTPS_PROXY`（或 `ALL_PROXY`）与 `NO_PROXY`，其次读取 Windows 或 macOS 系统代理；`none` 不使用代理；`manual` 使用 `url` 指定的代理 |
| `url` | `http://` 或 `https://` URL | 空 | `manual` 模式使用的代理地址，需要认证时可包含 `user:password@`。切换至其他模式时保留该值；`manual` 模式下留空表示不使用代理。 |

代理作用于 Server 连接中继的 Peer-to-peer 流量、窗口的更新检查与下载，以及 `condr server upgrade`。Peer-to-peer 需重启 Server 生效，窗口立即生效。

## 仓库级配置文件

每个 Git 仓库的根目录可包含两份仓库级文件，用于配置 Managed Worktree 的环境准备与运行配置：

- `condr.toml`：声明 `[worktree]` 的 `setup` / `teardown` 命令、`[run]` 运行配置，以及 Windows 专用覆盖表 `[windows.worktree]` 与 `[windows.run]`。
- `.worktreeinclude`：声明创建新 Worktree 时需复制的被 Git 忽略文件，语法与 `.gitignore` 相同。

完整格式与行为见 [condr.toml](/zh-cn/docs/using/worktrees/#condrtoml)。

## 环境变量

| 变量 | 说明 |
| :--- | :--- |
| `CONDR_LOG` | `tracing` 的 EnvFilter 日志过滤规则（例如 `debug` 或 `condr_server=trace`）。默认：`warn,condr_core=info,condr_client=info,condr_host=info,condr_server=info,condr_gui=info,iroh::net_report=error` |
| `CONDR_LOG_DIR` | 自定义日志存放目录 |
| `CONDR_CONFIG_DIR` | 自定义配置文件目录 |
| `CONDR_DATA_DIR` | 自定义持久化数据目录 |
| `CONDR_STATE_DIR` | 自定义状态目录（窗口状态与 Session 快照） |
| `CONDR_RUNTIME_DIR` | 自定义运行时目录（本机 Server 默认 socket 与桌面应用的单实例锁） |
| `CONDR_SOCKET_PATH` | 自定义本机 Server 的本地通信路径（Unix domain socket 或 Windows 命名管道） |
| `CONDR_DEVICE` | 指定 `--device` 参数的默认设备名 |
| `CONDR_VERSION` | 安装脚本下载的版本（例如 `nightly` 或 `v0.1.0`） |
| `CONDR_INSTALL_DIR` | 安装脚本与 `condr server install` 安装二进制文件的目标目录 |
| `CONDR_INSTALL_ARGS` | Windows 安装脚本传递给 `condr server install` 的额外参数（例如 `--force`） |

:::note
Server 继承启动它的进程的环境变量，不会自行读取 Shell 配置文件。例如在终端执行 `CONDR_LOG=debug condr server restart` 可开启调试日志重启 Server。修改 `.zshrc` 或 `.bashrc` 后，需在已加载新配置的终端执行 `condr server restart`；图形界面中的 **重启 Condr** 会沿用旧 Server 的环境变量。
:::

每个 Pane 内自动注入的环境变量见 [Agent 编排](/zh-cn/docs/using/automation/)。

## 存储目录与文件

### 跨平台目录

| 类别 | Linux | macOS | Windows |
| :--- | :--- | :--- | :--- |
| 配置（`config.toml`） | `~/.config/condr` | `~/Library/Application Support/condr` | `%APPDATA%\condr` |
| 数据（设备密钥、配对列表、`server.sqlite`） | `~/.local/share/condr` | `~/Library/Application Support/condr` | `%LOCALAPPDATA%\condr` |
| 状态（Session 快照、窗口状态） | `~/.local/state/condr` | `~/Library/Application Support/condr` | `%LOCALAPPDATA%\condr` |
| 日志 | `~/.local/state/condr` | `~/Library/Logs/condr` | `%LOCALAPPDATA%\condr` |
| 运行时（socket 与临时文件） | `$XDG_RUNTIME_DIR/condr` | `$TMPDIR/condr` | `%LOCALAPPDATA%\condr\runtime` |
| 二进制（`condr` 程序） | `~/.local/opt/condr` | `~/.local/opt/condr` | `%LOCALAPPDATA%\Programs\Condr` |

- **XDG 规范**：Linux 遵循 `XDG_CONFIG_HOME`、`XDG_DATA_HOME` 与 `XDG_STATE_HOME`。未设置 `XDG_RUNTIME_DIR` 时回退至 `~/.local/share/condr/runtime`。
- **图形界面入口**：在 **设置 › 关于 › 位置**（Settings › About › Locations）点击 **打开**（Open）可进入对应目录。

### 核心文件

| 文件 | 目录 | 用途 | 删除影响 |
| :--- | :--- | :--- | :--- |
| `config.toml` | 配置 | 窗口、Server 与 CLI 共用的配置 | 全部设置回退为默认值，已保存的远程设备列表清空 |
| `device-key` | 数据 | 设备 Ed25519 密钥 | 下次启动重新生成密钥，原有对端设备需重新配对 |
| `authorized-clients.json` | 数据 | 已配对设备列表（JSON 数组，每台设备一项） | 已配对设备下次连接时被拒绝，需重新配对 |
| `server.sqlite` | 数据 | Server 数据库，保存 Task、Team 及其运行记录、已确认的仓库命令，以及对话中排队的消息 | 需在 Server 停止时操作；删除后上述内容丢失 |
| `updates/` | 数据 | 已下载的更新安装包（仅 macOS 与 Windows） | 下次检查更新时重新下载 |
| `condr-server-<id>.snapshot` | 状态 | Session 快照（Workspace、Tab 与 Pane 布局） | 需在 Server 停止时操作；下次启动丢弃所有会话布局（磁盘文件与 Worktree 不受影响） |
| `condr-gui.state` | 状态 | 窗口位置与尺寸、侧边栏宽度以及各 Workspace 的视图状态 | 窗口恢复默认尺寸与布局 |
| `condr-server-<id>.<date>.log` | 日志 | Server 日志（按天轮转，保留最近 7 个文件） | 无直接影响 |
| `condr-gui.<date>.log` | 日志 | 窗口日志（按天轮转，保留最近 7 个文件） | 无直接影响 |
| `condr-server-<id>.stderr` | 日志 | 后台 Server 的标准错误输出与未捕获 panic 信息 | 无直接影响 |

:::caution
`device-key` 属于敏感凭据。在 Linux 与 macOS 上，权限必须为 `0600`（仅所有者可读写），组或其他用户可读时 Condr 会拒绝加载；在 Windows 上，Condr 会自动将文件 ACL 限制为所有者与 SYSTEM。
:::

## 相关文档

- [常用设置](/zh-cn/docs/using/preferences/)
- [快捷键参考](/zh-cn/docs/reference/keybindings/)
- [远程连接](/zh-cn/docs/using/remote/)
- [CLI 参考](/zh-cn/docs/reference/cli/)
- [故障排查](/zh-cn/docs/help/troubleshooting/)
