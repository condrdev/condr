---
title: CLI 参考
description: condr 命令行工具的语法格式、运行上下文、常用示例、子命令参考，以及输出与错误码规范
---

`condr` 是 Condr 的 Server 与命令行工具，可用于管理本机 Server、操作 Session 中的 Workspace、Tab、Pane 与 Agent，以及在脚本中编排多设备流程。

运行 `condr <命令组> <子命令> --help` 可查看对应命令的帮助信息。

## 命令行格式

```text
condr [--device <名称>] <命令组> <子命令> [参数...]
condr [选项]
```

### 符号约定

- `<参数>`：必填参数。
- `[参数]`：可选参数（在 Condr Pane 内通常继承当前上下文）。
- `a|b`：互斥选项。
- `--`：其后的参数原样传递给下游进程（例如 Shell 或 Agent）。

### 全局选项

| 选项 | 说明 |
| :--- | :--- |
| `--device <名称>` | 指定目标远程设备（名称与侧边栏配置一致），可置于命令组前或命令末尾；可通过环境变量 `CONDR_DEVICE` 设置默认值。`server` 组、`agent hooks` 与 `agent skill` 不支持该选项。 |
| `--skill` | 输出内置 Condr Skill 文本，不连接 Server |
| `-V, --version` | 输出版本信息 |
| `-h, --help` | 输出使用说明；未传递子命令时输出帮助并以退出码 `2` 退出 |

## 上下文与运行环境

`condr` 按运行环境决定默认目标与上下文：

```text
[当前环境]
 ├── Condr Pane 内部 ────► 读取环境变量 CONDR_SOCKET_PATH / CONDR_PANE_ID
 │                         可省略 Workspace、Tab、Pane 参数
 │
 ├── 外部终端 (Bash/Zsh) ─► 连接本机默认 Server Socket
 │                         无当前上下文，须显式传入 ID
 │
 └── 指定 --device ──────► 连接远程设备 Server
                           本机上下文不生效，路径与 ID 须显式传入
```

:::note
Server 未运行时，除 `server` 管理命令外，其余命令不会自动启动 Server，而是返回错误码 `server_not_running`（退出码 `1`）。
:::

## 常用示例

### Pane 拆分与命令运行

在当前 Tab 向右拆分一个新 Pane，并在其中运行构建命令：

```bash
# 向右拆分 Pane 并获取新建的 Pane ID
NEW_PANE=$(condr pane split --direction right | jq -r '.pane.pane_id')

# 向该 Pane 发送命令并回车执行
condr pane run "$NEW_PANE" "cargo build --release"
```

### 远程设备操作

在名为 `mac-mini` 的远程设备上创建 Workspace 并读取终端输出：

```bash
# 在远程设备创建 Workspace
condr --device mac-mini workspace create --cwd "/home/dev/project" --label "Backend"

# 读取远程指定 Pane 的最后 50 行终端输出
condr --device mac-mini pane read 3 --lines 50
```

### Agent 编排调用

在指定 Pane 启动 Agent，发送提示并等待其完成或等待确认：

```bash
# 在指定 Pane 启动 Claude Code
condr agent start claude-agent --kind claude --pane 1

# 发送提示并等待状态进入 idle、done、blocked 或 error（超时 120 秒）
condr agent prompt claude-agent "优化当前目录下的构建配置" --wait --timeout 120000
```

## 命令参考

### `server`

管理本机 Server 生命周期、网络监听与设备配对。本组命令仅作用于本机，不支持 `--device`。

```bash
# 后台启动 Server；已在运行时不做改动
# --listen 与 --p2p 会写入配置文件
condr server start [--listen <IP:PORT>] [--p2p] [--snapshot <路径>]

# 重启 Server 并从最新快照恢复布局；禁止在 Condr Pane 内执行
condr server restart [--listen <IP:PORT>] [--p2p] [--snapshot <路径>]

# 停止 Server；未运行时仍返回退出码 0
condr server stop

# 前台运行以便调试；传入选项仅本次有效，不写入配置文件
condr server run [--listen <IP:PORT>] [--p2p] [--snapshot <路径>] [--endpoint <路径>]

# 查看运行状态、运行时长、会话计数、最近错误与自启状态；未运行时退出码为 1
condr server status [--json]

# 开启或关闭登录时（Linux 为开机时）启动 Server；不带参数时显示当前状态
condr server autostart [on|off] [--json]

# 将当前可执行文件安装到用户目录并配置 PATH
condr server install [--start] [--restart] [--yes] [--json]

# 下载更新通道上的最新 condr，校验后按 install 方式安装
condr server upgrade [--channel stable|nightly] [--force] [--restart] [--yes]

# 停止 Server 并移除二进制文件与 PATH 项（保留用户数据与日志）
condr server uninstall [--yes] [--json]

# 生成一次性邀请（有效期 10 分钟）：输出二维码（终端足够宽时）、配对码、Hosts（启用 Direct 时）
# 与 Peer-to-peer 链接；需 Server 正在运行且已启用 Direct 或 Peer-to-peer
condr server invite

# 列出已配对的远程设备指纹与连接状态；需 Server 正在运行
condr server clients

# 撤销指定设备配对并立即断开连接；支持唯一前缀匹配，需 Server 正在运行
condr server revoke <指纹或前缀>

# 将标准输入输出桥接至本机私有 socket；通常由 SSH 自动调用
condr server bridge [--endpoint <路径>]
```

### `workspace`

```bash
# 列出 Workspace
# --all-devices 并行聚合所有已保存远程设备的 Workspace，无法连接的设备列在 unreachable 下
condr workspace list [--all-devices]

# 创建 Workspace；--cwd 默认使用当前目录（使用 --device 时必填）
condr workspace create [--cwd <路径>] [--label <名称>] [--focus]

# 将仓库克隆到新目录并打开 Workspace；目录默认取 git 推导的名称并位于当前目录下
# （使用 --device 时目录参数必填）。第一个 Pane 在 Shell 显示提示符后输入 `git clone`，结果在该 Pane 查看
condr workspace clone <url> [<目录>] [--label <名称>] [--focus]

# 查询指定 Workspace 的元数据及 Tab、Pane 数量
condr workspace get <id>

# 使全部已连接窗口聚焦至该 Workspace
condr workspace focus <id>

# 重命名指定 Workspace
condr workspace rename <id> <新名称>

# 关闭 Workspace 并终止其中所有终端进程（不删除磁盘文件）
condr workspace close <id>
```

### `worktree`

```bash
# 为仓库 Workspace 创建 Managed Worktree，检出 <分支> 并打开对应 Workspace。
# --parent 默认为当前 Pane 所在的 Workspace；在 Worktree 中调用时指向所属仓库。
# 分支不存在时：从 --from 新建（支持本地分支或 origin/main 等远程分支，远程分支会先使用本机 git fetch
# 获取，获取失败记录在 .warnings 中）；未指定 --from 时，从同名远程分支新建并建立跟踪；
# 均不存在时从仓库 HEAD 新建。
# --agent 在新 Workspace 的第一个 Pane 启动对应 Agent（以分支名命名），--prompt 指定首条提示
# （`-` 从标准输入读取），在仓库 condr.toml 的 setup 完成后启动。--trust 确认并运行该 setup；
# 不加 --trust 时，未确认的 setup 会被跳过。
# 使用 --chat 且 Agent 尚未信任该文件夹时，会在 .warnings 中说明；对话将保持等待，--prompt 的内容排队，
# 直到运行 `condr agent trust`。传入 --trust-folder 表示直接同意
# 返回 .workspace、.tab、.root_pane、.setup（无 setup 时为 null，否则为 running、succeeded、
# failed … 或 skipped: …）与 .agent
condr worktree create <分支> [--parent <id>] [--from <ref>] [--trust] [--agent <kind> [--chat [--trust-folder]] [--prompt <文本|->]] [--focus]

# 列出仓库的 linked worktree、打开它们的 Workspace，以及上次获取时的本地与远程分支
condr worktree list [--parent <id>]

# 打开已有 linked worktree；非 Condr 创建的 Worktree 不会被 Condr 删除
condr worktree open <路径> [--parent <id>] [--focus]

# 移除 Managed Worktree 并关闭对应 Workspace。移除前先运行 condr.toml 声明的 teardown，
# 须经确认才会运行（--trust 表示确认，--skip-teardown 表示跳过）。存在未提交或未跟踪改动时拒绝移除，
# 除非传入 --force（相关改动会丢失）；分支默认保留，传入 --delete-branch 时删除，无法删除的分支会保留并将原因写入 notices
condr worktree remove <workspace id> [--force] [--delete-branch] [--trust | --skip-teardown]
```

为单个 Agent 创建独立 Worktree 的示例：`condr worktree create fix-login --from origin/main --trust --agent claude --prompt "修复登录跳转"`。分支或起点无效时返回 `rejected` 并附带 Git 报错原因。在 Setup 尚未完成的 Worktree 中调用 `agent start` 会等待其结束；Setup 失败时返回 `setup_failed`。

### `tab`

```bash
# 列出 Tab，可按 Workspace 过滤
condr tab list [--workspace <id>]

# 新建 Tab，Shell 默认继承当前 Pane 工作目录
# 在 Condr 外部或使用 --device 时 --workspace 必填
condr tab create [--workspace <id>] [--label <名称>] [--focus]

# 查询、聚焦或重命名 Tab
condr tab get <id>
condr tab focus <id>
condr tab rename <id> <新名称>

# 关闭 Tab；关闭最后一个 Tab 时，所属 Workspace 一并关闭
condr tab close <id>
```

### `pane`

命令中省略 `[id]` 时，默认指向当前上下文中的 Pane。

#### 布局与管理

```bash
# 列出所有 Pane 及关联的 Agent 状态
condr pane list [--workspace <id>]

# 查询指定 Pane 或当前 Pane 详情
condr pane get <id>
condr pane current

# 拆分 Pane 并在同一目录启动默认 Shell
condr pane split --direction right|down [--focus] [id]

# 聚焦指定 Pane（并使所有窗口切换至其所在 Tab），或按方向移动焦点
condr pane focus [--direction <left|right|up|down>] [id]

# 按方向调整 Pane 边缘，默认步进 0.05
condr pane resize --direction <left|right|up|down> [--amount <比例>] [id]

# 与指定方向的相邻 Pane 交换位置
condr pane swap --direction <left|right|up|down> [id]

# 将 Pane 移动到目标 Pane 指定一侧
condr pane move --to <目标ID> --side <left|right|up|down> [id]

# 放大当前 Pane 或恢复原布局
condr pane zoom [--on|--off] [id]

# 输出当前 Tab 的分割树 JSON（包含各 Pane 边界与相邻关系）
condr pane layout [id]

# 为 Pane 命名；空名称（""）恢复自动标题
condr pane rename <id> <名称>

# 终止 Pane 内进程并关闭；关闭最后一个 Pane 时，所属 Tab 一并关闭
condr pane close <id>
```

#### 读写与输入

```bash
# 读取指定 Pane 的终端文本内容（含滚动历史，默认最后 80 行）
condr pane read <id> [--lines <N>]

# 向终端写入原始文本（不附加回车）
condr pane send-text <id> <文本>

# 发送控制键或组合键：enter、esc、tab、ctrl+c、alt+shift+x、f1~f20
condr pane send-keys <id> <按键...>

# 向终端输入命令文本并发送 enter 执行
condr pane run <id> <命令>
```

### `agent`

`<目标>` 可传入 `agent start` 指定的名称（须符合 `[a-z][a-z0-9_-]{0,31}`），也可直接传入所在 Pane ID。

#### 运行与控制

```bash
# 列出 Server PATH 中已安装且受支持的 Agent CLI
condr agent available

# 列出所有运行中的 Agent、当前状态、阻塞或失败原因（detail）及原生会话 ID
condr agent list

# 在空闲 Pane 启动 Agent 并等待就绪；默认超时 30 秒（30000ms）
condr agent start <名称> --kind <种类> --pane <id> [--timeout <毫秒>] [-- 附加参数...]

# 发送提示；--wait 阻塞至 Agent 进入目标状态（默认等待 idle、done、blocked 或 error）
# --until 与 --timeout 需配合 --wait 使用
condr agent prompt <目标> <内容> [--wait] [--until <状态>] [--timeout <毫秒>]

# 阻塞等待 Agent 进入指定状态，不发送输入；默认超时 120 秒（120000ms）
condr agent wait <目标> [--until <状态>] [--timeout <毫秒>]
```

支持的种类（`--kind`）：`claude`、`codex`、`opencode`、`pi`、`omp`、`antigravity`、`grok`、`cursor`、`copilot`、`kimi`、`qwen`、`kilo`、`codebuddy`、`vibe`、`qoder`、`qodercn`、`mimo`、`goose`、`minimax`。

对仅识别级别的 Agent，`agent wait` 与 `agent prompt --wait` 会立即返回错误码 `agent_reports_no_state`，见 [支持级别](/zh-cn/docs/using/agents/#支持级别)。

#### 对话

以下命令用于[对话](/zh-cn/docs/using/chats/)中的 Agent。`agent prompt`、`agent wait` 与 `agent list` 适用于两种 Agent；其余命令用于终端中的 Agent 时返回 `agent_not_chat`。

```bash
# 以对话方式启动 Agent，取代 Pane 中空闲的 Shell
# --trust-folder 表示同意运行该文件夹自带的 Hook 与 MCP 服务器；不加时，若 Agent 尚未信任该文件夹，
# 对话会在 Pane 中等待，命令返回 folder_not_trusted
condr agent start <名称> --kind <种类> --pane <id> --chat [--trust-folder]

# 在会话原来的文件夹中继续以前的会话，默认在终端中，加 --chat 则在对话中；--here 改用 Pane 的目录
condr agent start <名称> --kind <种类> --pane <id> --resume <会话 id> [--here] [--chat]

# 发送消息；Agent 工作时排队，加 --steer 则在 Agent 能够接收时加入当前这一轮
# 返回 .status（delivered 或 queued）与 .message_id。--wait 等待该消息对应的一轮结束，另返回
# .outcome（completed、interrupted、failed、lost、unknown、blocked 或 timeout）、.answer 与 .requests
condr agent prompt <目标> <内容> [--steer] [--wait] [--timeout <毫秒>]

# 编辑一条消息，用它在 `agent read` 中的 .id 指定：会话回到这条消息之前，文件不还原。
# --end-processes 结束 Agent 留下的命令，不加时返回 other_processes 错误
condr agent prompt <目标> <内容> --replace <消息 id> [--end-processes] [--wait] [--timeout <毫秒>]

# 打开一个新对话，包含到 --through 为止的各轮（默认到最近结束的一轮）；返回 .pane_id
condr agent fork <目标> [--through <一轮的 id>]

# 读取最近几轮的消息、回答、工具调用与请求
condr agent read <目标> [--turns <n>]

# 列出等待回答的请求，以及回答请求
condr agent requests [<目标>]
condr agent answer <目标> <请求 id> --allow
condr agent answer <目标> <请求 id> --deny [--reason <理由>]
condr agent answer <目标> <请求 id> --option <选项 id>
condr agent answer <目标> <请求 id> --answers '{"<问题 id>": ["<选项 id 或自行填写的内容>"]}'

# 中断当前这一轮并暂停队列；继续被打断的一轮，或恢复暂停的队列
condr agent interrupt <目标>
condr agent continue <目标>

# 列出正在工作的子 Agent（.subagents）与 Agent 留着运行的命令（.background），并按 .id 停止其中一项；
# 当前这一轮与其他任务不受影响
condr agent background <目标>
condr agent stop <目标> <id>

# 信任对话所询问的文件夹，Agent 会记住该选择
condr agent trust <目标>

# 更改模式、模型、思考强度、快速模式或 Ultracode，仅对该对话生效
condr agent set <目标> [--mode <模式>] [--model <模型>] [--effort <思考强度>] [--fast on|off] [--ultracode on|off]

# 列出以前的会话，最新的在前；默认为当前 Workspace
condr agent sessions [--workspace <id> | --all] [--kind <种类>] [--search <文字>]
```

`pane read` 与 `pane send-*` 用于对话时返回 `pane_not_terminal`。`worktree create --agent` 与 `task start` 同样支持 `--chat`，`worktree create --chat` 还支持 `--trust-folder`。

#### Hook 集成

```bash
# 查看指定 Agent 的 Hook 状态：installed / outdated / missing / unsupported（仅识别 Agent）
condr agent hooks status <种类>

# 安装或卸载指定 Agent 的 Hook；仅修改本机配置
condr agent hooks install <种类>
condr agent hooks uninstall <种类>
```

#### Condr Skill

```bash
# 查看 Condr Skill 整体状态及 PATH 上各 Agent 目录中的状态：installed / outdated / missing
condr agent skill status

# 将 Skill 写入共享目录 ~/.agents/skills 及 PATH 上使用独立目录的 Agent（Claude Code、CodeBuddy Code）目录，
# 或移除全部副本；仅修改本机
condr agent skill install
condr agent skill uninstall
```

### `task`

Task 是记录待办工作并由 Agent 执行的条目（见 [Tasks](/zh-cn/docs/using/tasks/)）。每台设备的 Server 各自保存其 Task；`<id>` 为 `task create` 与 `task list` 输出的完整 UUID。在 Pane 内运行时，省略 `<id>` 表示当前 Pane 所在 Workspace 关联的 Task。

```bash
# 列出 To do 与已开始的 Task；--archived 列出已归档项（列表不含描述）
condr task list [--archived]

# 查看单个 Task 详情（含描述）
condr task get [<id>]

# 创建或编辑 Task；--description-file - 从标准输入读取描述
condr task create --title <文本> [--description <文本> | --description-file <路径|->] [--repository <workspace id>]
condr task edit [<id>] [--title <文本>] [--description <文本> | --description-file <路径|->] [--repository <workspace id>]

# 为 Task 启动 Agent：默认位置与 GUI 一致，也可指定 Workspace、新建 Worktree 或在上次位置继续
# 返回 .workspace、.tab 与 .pane；--focus 使全部已连接窗口显示该 Workspace
# --from <ref> 指定新 Worktree 分支起点；远程分支会先获取
condr task start [<id>] --kind <kind> [--chat] [--workspace <id> | --worktree [<分支>] [--from <ref>] [--trust] | --continue] [--focus]

# 归档 Task；仅在显式指定时关闭其 Workspace 或移除其 Worktree（--remove-worktree 须同时指定 --close-workspace）
condr task archive [<id>] [--close-workspace] [--remove-worktree]

# 将已归档 Task 恢复至 To do；删除 To do 或已归档 Task
condr task restore [<id>]
condr task delete [<id>]
```

启动 Task 时，Agent 收到的首条消息仅指示其读取 Server 数据目录中对应的 Task 文件并按描述执行；加上 `--chat` 时，首条消息即为标题与描述。相关错误码包括 `task_not_found`、`no_task`、`task_starting`、`task_started`、`workspace_has_task`、`where_required`（无默认位置，须显式指定）与 `feature_unavailable`（目标 Server 不支持 Task）。

### `team`

Team 是一组 Role，其 Agent 在一个群聊中工作（见 [Team](/zh-cn/docs/using/teams/)）。每台设备的 Server 各自保存其 Team。在 Pane 内执行时，默认指向该 Pane 作为成员所在的群聊，否则指向由它启动的群聊，再否则指向所在 Workspace 中唯一的群聊；其他情况通过 `--group <id>` 指定，即群聊所在 Pane 的 ID。

```bash
# 列出设备上的 Team（不含各 Role 提示）；以 JSON 查看单个 Team（含全部提示）
condr team list
condr team get <team>

# 按 get 输出的 JSON 格式新建 Team，或替换 "team" 字段指向的 Team；删除指定 Team
condr team set --file <path|->
condr team delete <team>

# 在新 Tab 中打开 Team 的群聊，可附带第一条消息
condr team start <team> [<text> | --message-file <path|->] [--workspace <id>]

# 在群聊中发消息：发给 Leader、文本中以 @ 指定的成员，或各个 --to
condr team send [<text> | --message-file <path|->] [--to <name>]... [--reply <entry>] [--group <id>]

# 读取群聊记录，默认最后 50 条；查看成员及各自正在做的事
condr team log [--last <n>]                                       [--group <id>]
condr team status                                                 [--group <id>]

# 添加某个 Role 的成员，可附带给它的第一条消息；移出成员
condr team member add <role> [<text> | --message-file <path|->]   [--group <id>]
condr team member remove <member>                                 [--group <id>]

# 中断所有成员；让暂停的群聊继续
condr team stop                                                   [--group <id>]
condr team continue                                               [--group <id>]
```

`<name>` 可指定成员名（如 `dev-2`）、`leader`、`all`、`requester`（启动群聊的 Agent 所在的 Pane）或 `user`（只显示在群聊中，不叫醒任何成员）。`<entry>` 为 `team log` 输出的 `.entries[].id`。

`start` 与 `status` 返回 `.group`、`.workspace`、`.members[]`（`name`、`role`、`agent`、`pane`、`agent_status`、`detail`、`waiting`），群聊暂停时还有 `.paused`（`wakes`、`restarted` 或 `stopped`）；`start` 另返回 `.tab`。`send` 返回 `.to`，消息需要等待时 `.queued` 为真。相关错误码包括 `team_not_found`、`invalid_team`、`name_taken`、`group_not_found`、`group_required`（符合条件的群聊不止一个，须指定 `--group`）、`role_not_found`、`member_not_found`、`message_not_found`、`team_full`、`queue_full`、`nothing_to_continue`、`not_allowed`（不能移出 Leader）、`agent_unavailable` 与 `feature_unavailable`（目标 Server 不支持群聊）。

### `port`

```bash
# 将远程设备端口转发至本机，按 Ctrl + C 结束。每个端口写作 REMOTE 或 LOCAL:REMOTE；
# LOCAL 为 0 时由系统分配。全部端口开始监听后输出一行 JSON。
condr --device my-server port forward 5173 8080:80
```

本机端口严格按指定值绑定，被占用时返回 `port_in_use`。可在后台或另一个 Pane 中运行，读到首行输出即表示转发已就绪。连接断开时以 `connection_lost` 退出。

### `file`

```bash
# 下载远程设备指定 Workspace 中的单个文件，默认保存为当前目录下的同名文件
condr --device my-server file download docs/report.pdf --workspace 3

# 上传单个文件至远程设备指定 Workspace
condr --device my-server file upload ./hero.png public/hero.png --workspace 3
```

路径相对于 Workspace 根目录，不支持目录。目标文件已存在时（无论在本机还是在远程设备）均返回 `already_exists`，传入 `--replace` 才会覆盖。标准错误输出连接终端时显示进度。两条命令均须指定 `--device`。

### `device`

```bash
# 列出 config.toml 中保存的远程设备、连通状态（reachable）及远程 Workspace 数量
condr device list
```

:::note
远程设备的添加、重命名与删除在图形界面侧边栏中完成，命令行仅读取配置。
:::

## 输出、退出码与错误码

### 输出格式

- **标准输出**：除 `pane read` 输出原始终端文本、`server` 组默认输出可读文本外，其余子命令均默认输出标准 JSON。`server status`、`autostart`、`install`、`uninstall` 传入 `--json` 时同样输出 JSON。
- **错误输出**：发生业务或网络错误时，向标准错误输出 JSON：

```json
{
  "error": {
    "code": "pane_not_found",
    "message": "pane 9 not found"
  }
}
```

`server` 组命令的错误以文本格式输出（以 `error: ` 开头）。

### 退出码

| 退出码 | 类型 | 说明 |
| :--- | :--- | :--- |
| `0` | 成功 | 命令正常执行并返回 |
| `1` | 执行错误 | 业务失败、目标不存在、权限不足或网络不可达，标准错误输出原因 |
| `2` | 语法错误 | 缺少必填参数、存在未知选项或参数解析失败 |

### 常见错误码

脚本可通过 `error.code` 处理错误。来自 Server 的错误码对应本次 `Failure` 的 `kind`，与各客户端用于分支判断的标识一致；未列出的错误码同样附带可读的 `message`：

| 错误码 | 原因与处理方式 |
| :--- | :--- |
| `server_not_running` | Server 未运行；先执行 `condr server start` 启动 |
| `feature_unavailable` | 目标设备上的 Condr 版本过低，不支持所调用的功能（例如 `port forward`、`file`、`task` 或 `team`），需更新该设备的 Condr |
| `already_exists` | `file download` 或 `file upload` 的目标文件已存在；传入 `--replace` 覆盖 |
| `no_current_pane` | 在 Condr 外部运行或指定了 `--device`，且未显式传入 Pane ID |
| `cwd_required` | 使用 `--device` 创建远程 Workspace 时未传入 `--cwd` 绝对路径 |
| `directory_required` | `workspace clone` 带有 `--device`，或无法从 URL 推导目录名且未传入 `<目录>` |
| `invalid_clone_url` | URL 为空、含引号或控制字符、超过 2048 字节，或为相对本地路径 |
| `workspace_not_found` / `tab_not_found` / `pane_not_found` | 指定的实体 ID 不存在或已关闭 |
| `unavailable` | 命令所需的对象不可用，例如对程序已退出的 Pane 执行 `pane send-text`、`pane send-keys` 或 `pane run`；`message` 附带具体原因 |
| `pane_busy` | 目标 Pane 已有 Agent 或待启动 Agent，或其 Shell 尚未就绪 |
| `pane_not_terminal` | 对对话或查看器 Pane 使用了 `pane read` 或 `pane send-*`；对话请使用 `agent read` 与 `agent prompt` |
| `agent_not_chat` | 该命令仅适用于对话中的 Agent |
| `chat_unsupported` | 该 Agent 不支持以对话方式运行 |
| `folder_not_trusted` | Agent 尚未信任该文件夹，对话正在 Pane 中等待；运行 `condr agent trust` 表示同意，或在启动时传入 `--trust-folder` |
| `folder_missing` | `--resume` 指定的会话所在的文件夹已不存在；传入 `--here` 可在 Pane 的目录中继续 |
| `conversation_not_found` | Agent 没有 `--resume` 所指定 ID 的会话 |
| `conversation_open` | 该会话已在其他 Pane 中打开，`message` 会说明位置 |
| `message_not_found` | 对话中没有 `--replace` 指定的消息，可能已被编辑 |
| `cannot_edit` | 该消息不可编辑，`message` 会说明原因 |
| `cannot_fork` | 该 Agent 不能分叉会话 |
| `no_conversation` | 对尚无消息的对话使用了 `agent fork`，或指定的一轮不存在 |
| `other_processes` | Agent 留有命令在运行，`message` 会列出；加 `--end-processes` 将其结束 |
| `queue_full` | 该对话已有 100 条排队的消息 |
| `waits_for_itself` | Agent 对自己所在的对话使用了 `--wait` |
| `nothing_to_continue` | `agent continue` 没有找到被打断的一轮或暂停的队列 |
| `step_not_found` | 会话中没有 `agent stop` 所指定的 ID |
| `not_stopped` | 子 Agent 或后台任务仍在运行，或该 Agent 不支持单独停止；`message` 会说明原因 |
| `request_closed` | 该请求已被回答或撤回，或对话并未询问文件夹信任时使用了 `agent trust` |
| `agent_timeout` | 在 `agent start`、`agent prompt` 或 `agent wait` 指定的超时时间内未等到目标状态 |
| `not_authorized` | 本机设备密钥不在目标设备的配对名单中，或配对已撤销 |
| `local_only` | 对 `agent hooks` 或 `agent skill` 传入了 `--device`；这两组命令仅可在目标本机运行 |
| `not_in_repository` | `worktree create` 或 `worktree list` 指定的 Workspace 不在任何 Git 仓库中 |
| `git_failed` | Git 操作失败（例如提交不存在或对象无法读取），`message` 附带具体原因 |
| `server_stopping` | Server 正在停止，不再接受变更；恢复后重试 |
| `internal_error` | Server 未能返回结果，原因见 Server 日志 |
