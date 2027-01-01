---
title: Team
description: Team 与 Role 的管理，以及与不同厂商的 Agent 一起工作的群聊
---

Team 是一组 Role，每个 Role 由一个 Agent 担任。在 Workspace 中启动后会打开一个群聊：用户在其中发消息，成员在其中回答并互相询问，每个成员在自己的[对话](/zh-cn/docs/using/chats/)中工作。

成员可使用不同的 Agent，例如由 Claude Code 担任 Leader，由 Codex 负责实现，再由另一个 Claude Code 负责审查。凡是[支持对话](/zh-cn/docs/using/chats/#支持的-agent)的 Agent 都能加入；设备上没有的收在 Agent 菜单末尾的 **不可用**（Unavailable）中。所有成员共用同一个 Workspace 中的文件。

## Team 管理

点击侧边栏顶部 **Tasks** 下方的 **Experts** 进入管理页面。页面上方以卡片形式列出当前设备保存的 Team，下方提供 **全栈小队**（Full stack）模板。通过工具栏可切换设备：每台设备的 Server 各自保存本机的 Team。

- **只读与编辑**：点击卡片以只读方式查看 Team，点击 **编辑**（Edit）进入表单；点击 **新建 Team**（New team）或模板上的 **使用模板**（Use template）打开新建表单。
- **名称与描述**：填写 **名称**（Name）与 **描述**（Description）。
- **成员上限**（Max members）：一个群聊同时允许的最大成员数（含 Leader），最多 16，且不少于 Role 的数量。
- **Role**：最多 8 个。每个 Role 包含名称（以小写字母开头，仅含小写字母、数字与 `-`，不能以 `-` 加数字结尾，例如 `dev`、`review`）、所属 Agent、告诉其他成员什么事找它的 **描述**，以及发给该 Role 成员的 **Prompt**。其中一个 Role 为 **Leader** 并排在首位，可通过各 Role 的 **⋯** 菜单选择 **设为 Leader**（Make Leader）。
- **模型与权限模式**：该 Role 的成员启动时使用的设置。**跟随 CLI 设置**（As set in the CLI）表示沿用 Agent 自身的配置。之后可在某个成员的对话中单独更改。
- **保存确认**：点击 **保存**（Save）前不会写入数据；存在未保存修改时点击 **取消**（Cancel）或离开页面会弹出确认提示。

保存或删除 Team 不影响已经打开的群聊。

在命令行中，Team 以 JSON 格式读写：

```bash
condr team get "全栈小队" > team.json   # 包含所有 Role 与 Prompt
condr team set --file team.json          # 新建，或替换 "team" id 对应的 Team
```

## 开始群聊

- **Experts**：在 Team 卡片或详情页点击 **启动**（Start）并选择 Workspace。
- **命令行**：用户或 Agent 均可启动，第一条消息可以省略：

```bash
condr team start "全栈小队" "修复 session 过期后的跳转"
```

群聊在独立的 Tab 中打开，每个 Role 各有一个成员。成员第一次收到消息或其对话被打开之前，不会启动 Agent。一个 Workspace 中可以有任意数量的群聊。

## 消息发给谁

| 消息 | 发给 |
| :--- | :--- |
| 不含 `@` | Leader |
| `@dev` | 仅 `dev` |
| `@dev @review` | 两者同时 |
| `@所有人` | 全部成员 |
| 回复某条消息，不含 `@` | 被回复消息的作者 |

输入 `@` 可从列表中选择，输入框会显示这条消息将发给谁。将指针移到一条消息上并点击 **回复**（Reply）即可回复。

只有收到消息的成员会开始工作，其他成员在下次收到消息时才会看到此前的内容。在某个成员自己的对话中发送的消息及其回答只留在那里。

发给正在工作的成员的消息会在输入框上方等待，或直接加入它正在做的事，取决于[发送方式的设置](/zh-cn/docs/using/chats/#消息)。等待中的消息可以取回修改。

## 成员

右侧列出每个成员正在做什么以及用时。Pane 较窄时，成员在顶部显示为一排图标。

- **打开成员**：点击成员可查看它的完整对话，包括命令、Diff、模型与权限模式。
- **添加与移出**：**+** 可添加任意 Role 的又一个成员，例如 `dev-2`；打开成员的对话后，可在其 **⋯** 菜单中将该成员移出，它的会话仍保留在 Agent 自己的记录中。
- **谁在工作**：收到用户消息的成员会在回答即将出现的位置显示它正在做什么；其他正在工作的成员合为下方的一行，点击可逐个查看。
- **回答**：成员完成后，最后一段回答会自动出现在群聊中；没有回复时会留下一行说明。
- **成员互相询问**：成员回答中的 `@` 会把工作交给对方。用户没有发消息期间，这样的消息达到 50 条后群聊会暂停，点击 **继续**（Continue）即可接着进行。

## 请求与出错

任何成员的权限请求、问题或计划都会显示在群聊的输入框上方，可以在那里回答，也可以在该成员的对话中回答；有多个时依次回答。

出错的成员会显示原因与 **重试**（Retry），其他成员不受影响。

**全部停止**（Stop All）会中断所有成员。用户等待中的消息会保留，点击 **继续** 后送达。

群聊在侧边栏中为一项：有成员需要用户时为 Blocked，有成员工作时为 Working 并显示成员名，用户的消息得到回答且所有成员都停下后为 Done。

## 关闭

群聊会一直保留，直到其 Pane 被关闭。关闭会删除群聊记录；各成员自己的会话仍保留在 Agent 的记录中，可在[以前的会话](/zh-cn/docs/using/chats/#以前的会话)中找到。

Server 重启后，中途被打断的群聊会暂停，点击 **继续** 后接着进行。

## 命令行

成员与用户使用相同的命令：

```bash
condr team send "测试已经通过"                      # 发给 Leader
condr team send --to review "看一下 auth/session.rs"
condr team status                                   # 成员及各自正在做的事
condr team log                                      # 群聊记录
condr team member add dev "把 session 检查移到 auth/session.rs"
```

从群聊之外启动它的 Agent，会在自己的 Pane 中收到发给它的回答。完整命令见 [`condr team`](/zh-cn/docs/reference/cli/#team)。

成员的回答会自动出现在群聊中，因此很少需要这些命令。如需让 Claude Code 不经询问直接执行，可将以下规则加入 `.claude/settings.json`：

```json
{ "permissions": { "allow": ["Bash(condr team:*)"] } }
```
