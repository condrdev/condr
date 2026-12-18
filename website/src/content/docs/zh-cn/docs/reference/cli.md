---
title: CLI 参考
description: condr 命令行工具的语法格式、核心工作流、子命令参考及自动化集成规范。
---

`condr` 是一个面向多端与 AI Agent 协作的高性能终端复用控制工具。它既可在交互式终端中操作，也能作为无头脚本驱动后端会话。

运行 `condr <命令组> <子命令> --help` 可查看各命令的动态帮助信息。

---

## 命令行格式与语法规范

```text
condr [--device <名称>] <命令组> <子命令> [参数...]
condr [选项]
```

### 符号约定

* `<参数>`：必需参数。
* `[参数]`：可选参数（在 Condr Pane 内通常继承当前上下文）。
* `a|b`：互斥选项。
* `--`：其后的参数原样传递给下游进程（如 Shell 或 Agent）。

### 全局选项

| 选项 | 说明 |
| --- | --- |
| `--device <名称>` | 指定目标远程设备（名称需与侧栏配置一致），支持置于命令组前或末尾。可通过环境变量 `CONDR_DEVICE` 设置默认值。*注意：`server` 组、`agent hooks` 与 `agent skill` 不支持该选项。* |
| `--skill` | 打印内置 Agent Skill 描述文本（用于直接注入 AI 上下文），不连接 Server 进程。 |
| `-V, --version` | 查看版本信息。 |
| `-h, --help` | 显示使用说明。未传递子命令时返回帮助信息（退出码为 `2`）。 |

---

## 上下文与执行环境

`condr` 在不同的运行环境下具有智能的上下文继承策略：

```text
[当前环境]
 ├── Condr Pane 内部 ────► 读取环境变量 CONDR_SOCKET_PATH / CONDR_PANE_ID
 │                         默认省略 Workspace、Tab、Pane 参数
 │
 ├── 外部终端 (Bash/Zsh) ─► 直连本机默认 Server Socket
 │                         无当前上下文，需显式传入 ID
 │
 └── 附加 --device ──────► 连接远程设备 Server
                           本地上下文失效，路径与 ID 必须显式传入
```

> **提示**：如果 Server 尚未运行，绝大多数命令不会隐式启动服务，而是返回标准错误 `server_not_running`（退出码 `1`）。

---

## 常用工作流

### 切分 Pane 并执行任务

在当前 Tab 中向右切分出一个新 Pane，并在其中执行构建脚本：

```bash
# 切分 Pane 并获取新建的 Pane ID
NEW_PANE=$(condr pane split --direction right | jq -r '.pane.pane_id')

# 发送执行指令并回车
condr pane run "$NEW_PANE" "cargo build --release"
```

### 跨机远程操作

在名为 `mac-mini` 的远程设备上新建工作区并查看终端内容：

```bash
# 远程创建工作区
condr --device mac-mini workspace create --cwd "/home/dev/project" --label "Backend"

# 读取远程指定 Pane 的最新 50 行终端输出
condr --device mac-mini pane read 3 --lines 50
```

### Agent 自动化接入

启动一个自主 Agent 并等待其执行完成：

```bash
# 在指定 Pane 启动 Claude Agent
condr agent start claude-agent --kind claude --pane 1

# 发送任务提示并等待其进入就绪/等待确认状态（超时 120 秒）
condr agent prompt claude-agent "优化当前目录下的构建配置" --wait --timeout 120000
```

---

## 命令参考手册

### `server`

管理本机服务生命周期、监听端口及设备配对。本组命令只作用于本机，不支持 `--device`。

```bash
# 后台启动 Server，已在运行时不做任何事
# --listen 与 --p2p 会持久化写入配置文件
condr server start [--listen <IP:PORT>] [--p2p] [--snapshot <路径>]

# 重启 Server，基于最新快照恢复布局；禁止在 Condr Pane 内部调用
condr server restart [--listen <IP:PORT>] [--p2p] [--snapshot <路径>]

# 安全停止 Server；若服务未运行仍返回退出码 0
condr server stop

# 前台临时调试运行；配置项仅本次有效，不写入配置文件
condr server run [--listen <IP:PORT>] [--p2p] [--snapshot <路径>] [--endpoint <路径>]

# 查看运行状态、运行时长、会话计数、最近错误及自启状态；未运行退出码为 1
condr server status [--json]

# 登录时（Linux 上为开机时）自动启动 Server，或取消；不带 on/off 时显示当前状态
condr server autostart [on|off] [--json]

# 将当前二进制安装到用户执行路径并注册 PATH
condr server install [--start] [--restart] [--yes] [--json]

# 下载更新通道上最新的 condr，校验后按 `install` 的方式安装
condr server upgrade [--channel stable|nightly] [--force] [--restart] [--yes]

# 停止 Server 并清理二进制与 PATH 项（保留用户数据与日志）
condr server uninstall [--yes] [--json]

# 生成一次性邀请（有效期 10 分钟）：输出二维码（终端足够宽时）、配对码、Hosts（开启 Direct 时）
# 和 Peer-to-peer 链接；需要 Server 正在运行并已开启 Direct 或 P2P
condr server invite

# 列出所有已授权的远程设备指纹与连接状态，需要 Server 正在运行
condr server clients

# 吊销指定客户端权限并立即断开连接；支持唯一前缀匹配，需要 Server 正在运行
condr server revoke <指纹或前缀>

# 将 Stdio 桥接至本地 Socket；通常由 SSH 自动化调用，无需手动执行
condr server bridge [--endpoint <路径>]
```

---

### `workspace`

```bash
# 列出所有工作区
# --all-devices 并行聚合所有远程设备的工作区，连不上的列在 unreachable 下
condr workspace list [--all-devices]

# 创建工作区；--cwd 默认继承当前目录（跨机调用 --device 时为必填项）
condr workspace create [--cwd <路径>] [--label <名称>] [--focus]

# 把仓库克隆到一个新目录并在那里打开工作区；目录默认是 git 会取的名字，放在当前目录下
# （跨机调用 --device 时为必填项）。第一个窗格在 Shell 显示提示符后输入 `git clone`，结果读那个窗格
condr workspace clone <url> [<目录>] [--label <名称>] [--focus]

# 获取指定工作区元数据及 Tab、Pane 计数
condr workspace get <id>

# 将全部已连接的 GUI 窗口聚焦至该工作区
condr workspace focus <id>

# 重命名指定工作区
condr workspace rename <id> <新名称>

# 关闭工作区并终止其附属的所有终端进程（不影响磁盘文件）
condr workspace close <id>
```

---

### `worktree`

```bash
# 在仓库工作区的一个新 Managed Worktree 里检出 <分支>，并为它打开一个 Workspace。
# --parent 默认是当前 Pane 所在的 Workspace；在 worktree 里调用时，是它所属的仓库。
# 分支不存在时：从 --from 新建（本地分支，或 origin/main 这样的远程分支，会先用你自己的
# git fetch 获取，获取失败写在 .warnings 里）；没给 --from 时，从同名的远程分支新建并跟踪它；
# 都没有时从仓库的 HEAD 新建。
# --agent 在新 Workspace 的第一个 Pane 里启动该 Agent，以分支名命名，--prompt 是它的第一条
# 提示（- 从 stdin 读取），在仓库 condr.toml 声明的 setup 跑完之后启动。--trust 表示确认并运行
# 这个 setup；不加时，没确认过的 setup 会被跳过。
# 返回 .workspace、.tab、.root_pane、.setup（没有 setup 时为 null；否则是 running、succeeded、
# failed … 或 skipped: …）和 .agent
condr worktree create <分支> [--parent <id>] [--from <ref>] [--trust] [--agent <kind> [--prompt <文本|->]] [--focus]

# 仓库的 linked worktree 及打开它们的 Workspace，以及上次获取时的本地和远程分支
condr worktree list [--parent <id>]

# 打开一个已有的 linked worktree；不是 Condr 创建的 worktree，Condr 不会删除
condr worktree open <路径> [--parent <id>] [--focus]

# 移除一个 Managed Worktree 并关闭它的 Workspace，之前先运行 condr.toml 声明的 teardown，
# 它确认过才会运行（--trust 表示确认，--skip-teardown 表示跳过）。有未提交或未跟踪的文件时拒绝，
# 除非加 --force（这些改动会丢失）；分支保留，除非加 --delete-branch，删不掉的分支会保留，原因写在 `notices` 里
condr worktree remove <workspace id> [--force] [--delete-branch] [--trust | --skip-teardown]
```

给每个 Agent 一个自己的 worktree：`condr worktree create fix-login --from origin/main --trust --agent claude --prompt "修复登录跳转"`。分支或起点被拒绝时返回 `rejected`，并附上 Git 给出的原因。在 setup 还没跑完的 worktree 里 `agent start` 会等它；setup 失败时返回 `setup_failed`。

---

### `tab`

```bash
# 列出 Tab，支持按 Workspace 过滤
condr tab list [--workspace <id>]

# 新建 Tab，Shell 默认继承当前 Pane 目录
# 在 Condr 外部或跨机调用时 --workspace 为必填项
condr tab create [--workspace <id>] [--label <名称>] [--focus]

# 查询、切换聚焦或重命名
condr tab get <id>
condr tab focus <id>
condr tab rename <id> <新名称>

# 关闭 Tab；若关闭的是最后一个 Tab，其父级 Workspace 也会自动关闭
condr tab close <id>
```

---

### `pane`

*注：命令中的 `[id]` 若省略，均默认指向当前上下文中的 Pane。*

#### 布局与管理

```bash
# 查看所有窗格及关联的 Agent 状态
condr pane list [--workspace <id>]

# 查看指定窗格或当前窗格的详情
condr pane get <id>
condr pane current

# 切分窗格并在同一目录启动默认 Shell
condr pane split --direction right|down [--focus] [id]

# 聚焦指定 Pane（并让所有窗口切换到其所在 Tab），或按相对方位切换
condr pane focus [--direction <left|right|up|down>] [id]

# 调整边缘，默认调整 0.05
condr pane resize --direction <left|right|up|down> [--amount <比例>] [id]

# 与指定方向的相邻窗格互换位置
condr pane swap --direction <left|right|up|down> [id]

# 重新锚定窗格相对拓扑
condr pane move --to <目标ID> --side <left|right|up|down> [id]

# 最大化当前 Pane 或恢复分屏视图
condr pane zoom [--on|--off] [id]

# 打印当前 Tab 的分割树 JSON（包含各窗格边界及邻居）
condr pane layout [id]

# 终止窗格内进程并关闭；若关闭的是最后一个 Pane，其所在 Tab 也会自动关闭
condr pane close <id>
```

#### 交互与 I/O 自动化

```bash
# 获取指定窗格的终端文本内容（含滚动缓存，默认最后 80 行）
condr pane read <id> [--lines <N>]

# 向终端注入原始文本（不附带回车符）
condr pane send-text <id> <文本>

# 发送控制键或组合键：enter、esc、tab、ctrl+c、alt+shift+x、f1~f20
condr pane send-keys <id> <按键...>

# 快捷指令：向终端粘贴命令文本并立即注入 enter 回车
condr pane run <id> <命令>
```

---

### `agent`

`condr` 原生支持识别与调度主流终端 AI Agent。`<目标>` 参数支持使用 `agent start` 时命名的自定义别名（`[a-z][a-z0-9_-]{0,31}`），亦可直接传入其所在的 Pane ID。

#### 运行与协同

```bash
# 扫描并列出 Server PATH 中已安装且被支持的 Agent CLI 工具
condr agent available

# 查询所有活动 Agent 进程、运行状态、阻塞或失败原因（detail）及原生会话 ID
condr agent list

# 在空闲 Pane 中初始化并启动 Agent，等待其就绪；默认超时 30 秒（30000ms）
condr agent start <名称> --kind <种类> --pane <id> [--timeout <毫秒>] [-- 附加参数...]

# 下发任务提示；--wait 阻塞直至 Agent 返回目标状态（默认等到 idle、done、blocked 或 error）
# --until 与 --timeout 需配合 --wait 使用
condr agent prompt <目标> <内容> [--wait] [--until <状态>] [--timeout <毫秒>]

# 阻塞等待 Agent 状态流转（常用于异步轮询或长任务同步），不发送输入
# 默认超时 120 秒（120000ms）
condr agent wait <目标> [--until <状态>] [--timeout <毫秒>]
```

*支持的种类 (`--kind`)*：`claude`、`codex`、`opencode`、`pi`、`omp`、`antigravity`、`grok`、`cursor`、`copilot`、`kimi`、`qwen`、`kilo`、`codebuddy`、`vibe`、`goose`、`minimax`。

对仅识别的 Agent，`agent wait` 和 `agent prompt --wait` 会立即返回 `agent_reports_no_state` 错误，详见[支持级别](/zh-cn/docs/using/agents/#支持级别)。

#### Hook 集成

```bash
# 查看特定 Agent 的状态探测钩子：installed / outdated / missing / unsupported（仅识别的 Agent）
condr agent hooks status <种类>

# 为指定 Agent 自动配置或清理环境集成钩子；只修改本机配置
condr agent hooks install <种类>
condr agent hooks uninstall <种类>
```

#### Condr Skill

```bash
# 查看 Condr Skill 的整体状态，以及 PATH 上每个 Agent 所读目录中的状态：installed / outdated / missing
condr agent skill status

# 把 Skill 写入共享的 ~/.agents/skills，以及 PATH 上自有目录的 Agent（Claude Code、CodeBuddy Code）的目录；或移除所有副本。只修改本机
condr agent skill install
condr agent skill uninstall
```

---

### `task`

任务是写下来、由 Agent 去做的事（参见[任务](/zh-cn/docs/using/tasks/)）。每台设备的 Server 各自保存自己的任务；`<id>` 是任务的 id，即 `task create` 和 `task list` 打印的完整 UUID。在 Pane 里运行时，省略 `<id>` 表示这个 Pane 所在 Workspace 的任务。

```bash
# 列出待办和已开始的任务；--archived 列出已归档的（列表里不含描述）
condr task list [--archived]

# 查看一个任务，含描述
condr task get [<id>]

# 写一个任务；--description-file - 从标准输入读描述
condr task create --title <文本> [--description <文本> | --description-file <路径|->] [--repository <workspace id>]
condr task edit [<id>] [--title <文本>] [--description <文本> | --description-file <路径|->] [--repository <workspace id>]

# 为它启动 Agent：默认位置与 GUI 相同，也可以指定 Workspace、新建 worktree，或在上次的地方继续
# 返回 .workspace、.tab 和 .pane；--focus 请所有已连接的 GUI 显示这个 Workspace
# --from <ref> 是新 worktree 分支的起点；是远程分支时会先获取
condr task start [<id>] --kind <kind> [--workspace <id> | --worktree [<分支>] [--from <ref>] [--trust] | --continue] [--focus]

# 归档；只有明确指定时才关闭它的 Workspace、删除它的 worktree（--remove-worktree 需要同时给 --close-workspace）
condr task archive [<id>] [--close-workspace] [--remove-worktree]

# 把已归档的任务放回待办；删除待办或已归档的任务
condr task restore [<id>]
condr task delete [<id>]
```

开始一个任务时，Agent 收到的只有一句话：去读 Server 数据目录里这个任务的文件，按其中的描述去做。错误码包括 `task_not_found`、`no_task`、`task_starting`、`task_started`、`workspace_has_task`、`where_required`（没有默认位置，需要指定一个）和 `feature_unavailable`（Server 不认识任务）。

---

### `team`

Team 是一组由 Leader Agent 按需拉起的 Role，以及它们之间的消息（见 [Team](/zh-cn/docs/using/teams/)）。每台设备的 Server 各自保存。在 Pane 里运行时，与运行相关的命令指向这个 Pane 所属的 Team run，否则指向它所在 Workspace 的；这个 Pane 也是启动、发消息、拉人的一方。在 Pane 外，用 `--run <id>` 或 `--workspace <id>` 指定。

```bash
# 设备上的 Team（列表不含提示）；以 JSON 查看一个，含所有提示
condr team list
condr team get <team>

# 用 get 输出的 JSON 新建 Team，或替换 "team" id 指向的那个；删除一个
condr team set --file <path|->
condr team delete <team>

# 启动一次运行：Leader 在 Pane 所在 Workspace 的新 Tab 里，旁边是 Team log
condr team start <team> [<text> | --message-file <path|->] [--workspace <id>]

# 运行中：拉起或移除成员（Leader 或非成员），发消息，查看，结束
condr team member add <role> [<text> | --message-file <path|->]   [--run <id> | --workspace <id>]
condr team member remove <member>                                [--run <id> | --workspace <id>]
condr team send <to> [<text> | --message-file <path|->]           [--run <id> | --workspace <id>]
condr team status                                                [--run <id> | --workspace <id>]
condr team log                                                   [--run <id> | --workspace <id>]
condr team stop [--close-members]                                [--run <id> | --workspace <id>]
```

`<to>` 可以是成员名（`dev-2`）、Role 名（发给它的所有成员）、`leader` 或 `requester`。`start` 和 `member add` 返回 `.run`、`.tab` 和带 `.pane` 的 `.member`，Agent 缺少 hooks 时还有 `.warnings`。错误码包括 `team_not_found`、`invalid_team`、`name_taken`、`team_run_going`、`no_team_run`、`team_run_ended`、`not_allowed`、`role_not_found`、`member_not_found`、`team_full`、`agent_unavailable`，以及 `feature_unavailable`（Server 不认识 Team）。

---

### `port`

```bash
# 把远程设备的端口转发到本机，按 Ctrl+C 结束。每个端口写作 REMOTE 或 LOCAL:REMOTE；
# LOCAL 为 0 时由系统分配。所有端口都开始监听后输出一行 JSON。
condr --device my-server port forward 5173 8080:80
```

本机端口严格按所写的使用，被占用时报 `port_in_use`。可以放到后台或另一个 Pane 运行，读到第一行输出就说明转发已就绪。连接断开时以 `connection_lost` 退出。

---

### `file`

```bash
# 下载远程设备上某个 Workspace 里的一个文件，默认保存为当前目录下的同名文件
condr --device my-server file download docs/report.pdf --workspace 3

# 上传一个文件到远程设备上的 Workspace
condr --device my-server file upload ./hero.png public/hero.png --workspace 3
```

路径相对于 Workspace 的根目录；不接受目录。目标已存在时，无论在本机还是在设备上，都会报 `already_exists`，加 `--replace` 才覆盖。stderr 是终端时会显示进度。两个命令都需要 `--device`。

---

### `device`

```bash
# 列出 config.toml 中配置的所有远程设备，包含连通性（reachable）及远程工作区数量
condr device list
```

> 提示：设备的添加、重命名与注销建议在 GUI 侧栏中直观完成，命令行只读取该配置。

---

## 自动化与脚本规范

### 输出规范

1. **结构化数据（JSON）**：除 `pane read` 输出原始终端字符、`server` 组默认输出交互文本外，其余所有子命令**默认输出机器可读的标准 JSON**。`server status`、`autostart`、`install`、`uninstall` 附加 `--json` 时同样输出 JSON。
2. **错误输出（Stderr）**：发生业务逻辑或网络错误时，命令行以标准 JSON 输出至标准错误（Stderr）：

```json
{
  "error": {
    "code": "pane_not_found",
    "message": "pane 9 not found"
  }
}
```

*注意：`server` 守护进程类命令错误格式为交互式文本（以 `error: ` 开头）。*

### 退出码

| 退出码 | 类型 | 场景说明 |
| --- | --- | --- |
| `0` | **成功 (Success)** | 命令正常执行并返回。 |
| `1` | **执行错误 (Runtime Error)** | 业务逻辑失败、找不到资源、权限拒绝或网络不可达。Stderr 返回对应错误信息。 |
| `2` | **语法错误 (Usage Error)** | 缺失必填参数、提供了未知选项或标记解析失败。 |

### 常见错误码列表

在脚本编写中，建议通过解析 `error.code` 做针对性容错。来自 Server 的错误码就是这次失败的 kind，与 Condr 各客户端据以判断的名字相同；表中没有列出的错误码会附带可展示的 `message`：

| 错误码 | 触发原因及处理建议 |
| --- | --- |
| `server_not_running` | Server 未启动。可通过 `condr server start` 先行拉起。 |
| `feature_unavailable` | 该设备上的 Condr 版本太旧，不支持 `port forward` 或 `file`，请先更新。 |
| `already_exists` | `file download` 或 `file upload` 的目标已存在；传入 `--replace` 覆盖它。 |
| `no_current_pane` | 运行于 Condr 外部或附加了 `--device`，且未显式指定 Pane ID。 |
| `cwd_required` | 使用 `--device` 跨机创建 Workspace 时未传入 `--cwd` 绝对路径。 |
| `directory_required` | `workspace clone` 带 `--device`，或从 URL 推不出目录名时，没有给出 `<目录>`。 |
| `invalid_clone_url` | URL 为空、含引号或控制字符、超过 2048 字节，或是相对的本地路径。 |
| `workspace_not_found` / `tab_not_found` / `pane_not_found` | 指定的实体 ID 不存在或已关闭。 |
| `pane_busy` | 目标窗格已有 Agent 或待启动的 Agent，或其 Shell 尚未就绪。 |
| `agent_timeout` | 在 `agent start`、`agent prompt` 或 `agent wait` 设定的超时时间内未等到指定状态。 |
| `not_authorized` | 本机 Device key 不在目标设备的配对名单中，或已被吊销。 |
| `local_only` | 尝试通过 `--device` 远程执行 `agent hooks` 或 `agent skill`，它们只能在目标机器本地运行。 |
| `not_in_repository` | `worktree create` 或 `worktree list` 指定的 Workspace 不在任何 Git 仓库中。 |
| `git_failed` | Git 自身出错，例如提交不存在或对象无法读取；`message` 中附有原因。 |
| `server_stopping` | Server 正在停止，不再接受改动。待它恢复后重新执行命令。 |
| `internal_error` | Server 未能给出回答，原因见它的日志。 |
