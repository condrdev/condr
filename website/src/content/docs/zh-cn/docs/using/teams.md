---
title: Team
description: 保存一组 Role，启动一个 Leader Agent，让它按 Role 拉起成员，成员之间直接传结果，不用你来回复制。
---

一个 Agent 写、另一个审，或者一个拆活、几个各做一块时，最费事的是在它们之间来回搬结果。**Team** 把 Role 保存下来；一次 **Team run** 先启动它的 **Leader**，由 Leader 按 Role 拉起**成员**，并通过 Condr 给它们发消息。成员可以是不同的 Agent：Claude Code 领队、Codex 写代码、另一个 Claude Code 审查。

Condr 只负责启动 Agent、传递消息和显示。谁做什么、什么时候做，由 Leader 通过简报里列出的 `condr` 命令决定。

## 保存 Team

打开侧栏顶部 **Tasks** 下面的 **Experts**。你的 Team 以卡片列出，下面是**全栈小队**模板：Claude Code 领队，按需拉入 Codex 开发、Claude Code 审查和 Codex 测试。连了多台设备时，在工具栏里选设备：每台设备的 Server 各自保存自己的 Team，因为它的 Agent 跑在那里。

点卡片会以只读方式打开这个 Team。点**编辑**进入表单；**新建 Team** 和模板的**使用模板**会打开一个新 Team 的表单：

- **名称**和**描述**。
- **成员上限**：一次运行同时最多几个成员，包括 Leader，1 到 16。
- **Role**：最多八个。每个有名字（小写字母、数字和 `-`，比如 `dev`、`review`）、一个 Agent、给 Leader 看的**描述**（什么时候该叫它），以及给成员看的 **Prompt**。其中一个 Role 是 **Leader**，排在最前；每个 Role 的 **⋯** 里有**设为 Leader**。

点**保存**之前什么都不会保存；带着修改点**取消**或离开都会先问你。在 CLI 里，同一个 Team 是一段 JSON：

```bash
condr team get "全栈小队" > team.json   # 含所有 Role 和 Prompt
condr team set --file team.json          # 新建，或替换 "team" id 指向的那个
```

## 启动一次运行

在 Team 的卡片或页面上点**启动**，选 Workspace，写下要做什么；留空时 Leader 就做这个 Workspace 关联的任务。Leader 启动后，Condr 会切到这次运行新开的 Tab。

也可以从命令行启动，可以是你，也可以是一个 Agent：

```bash
condr team start "全栈小队" "修复 session 过期后的跳转"
```

在 Pane 里运行时，Team run 在这个 Pane 的 Workspace 里启动，这个 Pane 成为 **requester**，成员可以向它汇报；在 Pane 外运行要加 `--workspace <id>`。从 Experts 或在 Pane 外启动的运行没有 requester：你直接在 Leader 的 Pane 里跟它对话，Team log 里你发的消息显示为**你**。Condr 会开一个以 Team 命名的 Tab，放 Leader 的终端，旁边是 **Team log**，并让 Leader 先读它的**简报**：Workspace 关联的任务（如果有）、请求内容、各个 Role 及其描述，以及可用的命令。一个 Workspace 同时只能有一个 Team run。

## Leader 怎么干活

```bash
condr team member add dev "把 session 检查移到 auth/session.rs"   # 拉起 dev-1
condr team send dev-1 "顺便更新测试"            # 发给一个成员
condr team send dev "先停下汇报"                # 发给这个 Role 的所有成员
condr team send requester "完成了，看 diff"      # 发给启动这次运行的 Pane
condr team status                               # 成员、状态、待投递的消息
condr team member remove dev-1                  # 关掉它的 Pane
condr team stop [--close-members]               # 结束运行；Pane 默认保留
```

每个成员在自己的 Pane 里打开，排在其他成员旁边，一个 Tab 最多六个终端。成员读的是自己的简报：分派给它的活、它所属 Role 的 Prompt，以及怎么汇报（`condr team send leader "…"`）。只有 Leader，或者不在这次运行里的你，才能拉人、减人。

**消息**不会让发送方等待：`send` 立刻返回。收件人的 Agent 回到输入状态时，Condr 把所有待投递的消息合成一个 prompt 输入进去，每行以 `[team · from dev-1 (Pane 13)]` 开头；它还在干活时，消息先排队。很长的消息会写进文件，那一行只给路径。

成员共用 Workspace 里的文件。给每个成员分一块自己的范围，审查的成员只读不改。

## Team log

Team log viewer 像一个群聊。顶部是 Team 和它的成员，每个成员一个标签，显示 Agent、状态和待投递消息数，点一下就转到它的 Pane。下面每条消息排在发送者名下，开头用 @ 标出发给谁；时间旁的标记表示送达情况：送达是 ✓，排队中是时钟，收件人的 Pane 关闭或运行结束导致未送达是警告，悬停可以看每个收件人的情况。你自己发的消息，左侧有一条竖线。`condr team log` 输出同样的内容。Team log 一直保留到 Workspace 的任务被归档或删除；没有任务的话，保留到 Workspace 关闭。

## 放行 `condr`

大多数 Agent 执行命令前会先问，所以 Leader 每次调用 `condr` 都会显示 **Blocked**，直到你放行。在 Claude Code 里，选一次“不再询问”，或者加到 `.claude/settings.json`：

```json
{ "permissions": { "allow": ["Bash(condr team:*)"] } }
```

其他 Agent 有各自的命令审批设置，在那里放行 `condr team` 即可。只有 Condr 知道某个 Agent 回到了输入状态，消息才会投递给它，所以除非它自己上报状态，请装好它的 hooks（`condr agent hooks install <agent>`）；hooks 缺失时，`team start` 和 `member add` 会给出警告。
