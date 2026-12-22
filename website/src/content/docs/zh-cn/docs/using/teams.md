---
title: Team
description: Team 与 Role 的管理、Team run 的启动与协作，以及 Team log 与命令授权
---

Team 用于保存一组 Role 定义。一次 Team run 先启动其中的 Leader，由 Leader 按需加入成员，并通过 Condr 在成员之间传递消息。

## Team 组成

Team 中的成员可使用不同的 Agent，例如由 Claude Code 担任 Leader，由 Codex 负责实现，再由另一个 Claude Code 负责审查。

Condr 仅负责启动 Agent、传递消息与展示状态。具体的分工与调度由 Leader 通过 Brief 中列出的 `condr` 命令决定。

## Team 管理

点击侧边栏顶部 **Tasks** 下方的 **Experts** 进入管理页面。页面上方以卡片形式列出当前设备保存的 Team，下方提供 **全栈小队**（Full stack）模板（Claude Code 担任 Leader，按需加入 Codex 开发、Claude Code 审查与 Codex 测试）。通过工具栏可切换设备：每台设备的 Server 各自保存本机的 Team。

- **只读与编辑**：点击卡片以只读方式查看 Team，点击 **编辑**（Edit）进入表单；点击 **新建 Team**（New team）或模板上的 **使用模板**（Use template）打开新建表单。
- **名称与描述**：填写 **名称**（Name）与 **描述**（Description）。
- **成员上限**（Max members）：单次运行同时允许的最大成员数（含 Leader），范围 1 至 16。
- **Role**：最多 8 个。每个 Role 包含名称（以小写字母开头，仅含小写字母、数字与 `-`，不能以 `-` 加数字结尾，例如 `dev`、`review`）、所属 Agent、供 Leader 参考的 **描述**（何时加入该成员）以及发给成员的 **Prompt**。其中一个 Role 为 **Leader** 并排在首位，可通过各 Role 的 **⋯** 菜单选择 **设为 Leader**（Make Leader）。
- **保存确认**：点击 **保存**（Save）前不会写入数据；存在未保存修改时点击 **取消**（Cancel）或离开页面会弹出确认提示。

在命令行中，Team 以 JSON 格式读写：

```bash
condr team get "全栈小队" > team.json   # 包含所有 Role 与 Prompt
condr team set --file team.json          # 新建，或替换 "team" id 对应的 Team
```

## Team run 启动

- **界面入口**：在 Team 卡片或详情页点击 **启动**（Start），选择 Workspace 并填写请求内容；留空时，Leader 处理该 Workspace 关联的 Task。Leader 启动后，Condr 自动切换到本次运行新建的 Tab。
- **命令行入口**：用户或 Agent 均可通过命令行启动：

```bash
condr team start "全栈小队" "修复 session 过期后的跳转"
```

在 Pane 内运行时，Team run 在该 Pane 所属的 Workspace 中启动，该 Pane 成为 `requester`，成员可向其汇报；在 Pane 外运行需通过 `--workspace <id>` 指定 Workspace。从 **Experts** 或在 Pane 外启动的运行没有 `requester`，用户直接在 Leader 的 Pane 中对话，用户发送的消息在 Team log 中显示为 **你**（You）。

Condr 会新建一个以 Team 命名的 Tab，放置 Leader 终端与 Team log，并指示 Leader 先读取其 Brief（包含 Workspace 关联的 Task、请求内容、各 Role 及其描述与可用命令）。每个 Workspace 同一时间仅允许存在一个 Team run。

## Leader 命令

```bash
condr team member add dev "把 session 检查移到 auth/session.rs"   # 加入成员 dev-1
condr team send dev-1 "顺便更新测试"            # 发送给指定成员
condr team send dev "先停下汇报"                # 发送给该 Role 的所有成员
condr team send requester "完成了，看 diff"      # 发送给启动本次运行的 Pane
condr team status                               # 查看成员、状态与待送达消息
condr team member remove dev-1                  # 关闭该成员的 Pane
condr team stop [--close-members]               # 结束运行；Pane 默认保留
```

每个成员在独立的 Pane 中打开并排布在其他成员旁，单个 Tab 最多容纳 6 个终端。成员启动后先读取自身的 Brief，内容包含分配的工作、所属 Role 的 Prompt 以及汇报方式（`condr team send leader "…"`）。仅 Leader 或不属于本次运行的用户可以加入、移除成员及结束运行。

所有成员共用同一个 Workspace 中的文件。分配工作时应为各成员划定互不重叠的范围，审查类成员仅读取而不修改文件。完整命令见 [`condr team`](/zh-cn/docs/reference/cli/#team)。

## 消息送达

`condr team send` 不阻塞发送方，调用后立即返回。收件人的 Agent 回到输入就绪状态时，Condr 将所有待送达消息合并为一条提示输入其终端，每行以 `[team · from dev-1 (Pane 13)]` 开头；Agent 仍在工作时，消息排队等待。过长的消息会写入文件，提示行中仅给出文件路径。

## Team log

Team log 视图顶部显示 Team 与成员列表。每个成员标签显示其 Agent、状态与待送达消息数，点击可转到对应 Pane。

下方消息按发送者分组排列，开头以 `@` 标明收件人；用户发送的消息左侧带有竖线。时间旁的标记表示送达状态：勾选标记表示已送达，时钟表示排队等待，警告图标表示因收件人 Pane 关闭或运行结束而未送达；悬停可查看各收件人的状态。

运行 `condr team log` 可输出相同内容。Team log 保留至 Workspace 关联的 Task 被归档或删除；无关联 Task 时，保留至 Workspace 关闭。

## 命令授权

多数 Agent 在执行命令前会请求确认，导致 Leader 每次调用 `condr` 时进入 Blocked 状态，直至用户放行。在 Claude Code 中可选择“不再询问”，或将以下规则加入 `.claude/settings.json`：

```json
{ "permissions": { "allow": ["Bash(condr team:*)"] } }
```

其他 Agent 可在各自的命令审批设置中放行 `condr team`。Condr 仅在确认 Agent 回到输入就绪状态时送达消息，未自行上报状态的 Agent 需安装 Hook（`condr agent hooks install <agent>`，参见 [Agent 集成](/zh-cn/docs/using/agents/#状态来源与-hook)）。缺少 Hook 时，`condr team start` 与 `condr team member add` 会输出警告。
