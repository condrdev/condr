---
title: 对话
description: 用对话界面代替终端使用 Agent，回答请求、排队与编辑消息、分叉会话、在终端与对话之间继续会话以及以前的会话
---

对话（Chat）把 Agent 显示为一段对话，而不是终端：消息、回答、命令与输出、Diff 均由 Condr 绘制。Condr 通过官方 CLI 自身提供的结构化协议启动同一个 CLI，对话循环、工具、登录、模型与会话记录仍归 CLI。终端仍是默认方式，同一段会话可以换到另一种方式中继续。

## 支持的 Agent

| Agent | 最低版本 | 与终端互相继续会话 |
| :--- | :--- | :--- |
| Claude Code | 2.1.296 | 支持 |
| Codex | 0.165 | 支持 |
| OpenCode | 2.6.7 | 不支持 |
| Grok Build | 1.0.116 | 支持 |
| Oh My Pi | 19.8.14 | 不支持 |
| Antigravity CLI | 1.6.4 | 支持 |
| Qwen Code | 0.34.0 | 不支持 |
| Kimi Code | 2.11.1 | 不支持 |
| CodeBuddy Code | 2.192.0 | 不支持 |
| MiMo Code | 0.1.18 | 不支持 |
| MiniMax Code | 0.9.3 | 不支持 |
| Qoder CLI、Qoder CLI CN | 1.2.7 | 不支持 |

OpenCode 2 需通过其[官方安装脚本](https://opencode.ai/v2/install)安装；npm 上的 `opencode-ai` 仍为 1.x，不支持对话。

CLI 需要已在该设备上安装并登录；Condr 不安装 CLI，也不处理凭据。CLI 未安装、未登录或版本过低时，对话会说明原因并提供 **打开终端**（Open Terminal）。MiMo Code 不会报告自己未登录，此时对话会显示它没有给出回答；请在终端中运行 `mimo auth login`。

## 开始对话

- **新建 Tab 菜单**：点击 **+** 旁的 **⌄** 并选择 **对话**（Chat），或按 `Cmd + Shift + T`（macOS）、`Alt + Shift + T`（Windows 与 Linux）。**搜索**（Search）中也有 **新建对话**（New chat）。
- **在 Pane 旁边**：Pane 菜单中的 **在右侧打开对话**（Open Chat to the Right）在该 Pane 的目录中开始对话。其他入口均从 Workspace 的根目录开始。
- **替换新终端**：刚打开的终端在输入内容之前，Pane 标题栏中有 **切换到对话**（Switch to Chat）按钮，可将其换成新对话；还没有消息的对话则有 **切换到终端**（Switch to Terminal）。
- **设为默认**：在 **设置 › 终端与对话**（Settings › Terminal & Chat）中将 **新建 Tab 时打开**（New tab opens）设为 **对话**，对 **+**、其快捷键以及新 Workspace 或新 Worktree 的首个 Pane 生效。
- **Worktree 与 Task**：**新建 Worktree**（Create Worktree）与 Task 的 **开始**（Start）区域可选择 **终端**（Terminal）或 **对话**。从 Task 开始的对话会以标题与描述作为第一条消息。

新对话使用上次选择的 Agent，可在输入框内 **+** 的右侧更换；设备上没有的 Agent 收在该菜单末尾的 **不可用**（Unavailable）中。发出第一条消息后，Agent 不再更改。

### 信任文件夹

文件夹中配置的 Hook 与 MCP 服务器会直接运行，不再询问。该 Agent 尚未信任某个文件夹时，对话会先询问 **信任这个文件夹？**（Trust this folder?），此前不启动任何进程。选择 **信任**（Trust）会写入该 Agent 自身的配置，之后在终端中也不再询问；选择 **不信任**（Don't Trust）会关闭对话。Grok Build 只在文件夹带有自己的设置或已安装 Hook 时询问；OpenCode、Oh My Pi、Qwen Code 与 MiniMax Code 在终端和对话中都不询问，其中 Qwen Code 与 MiniMax Code 只启动已在终端中批准的文件夹 MCP 服务器。Kimi Code 在对话中不询问，文件夹在其终端中被信任之前，不会启动其中的 MCP 服务器。

## 对话内容

- **步骤**：Agent 工作时，连续的命令、读取、搜索与思考合并为一行，并显示正在进行的一步；每次编辑与每个子 Agent 各占一行。点击一行可列出其中的步骤，再点击某一步可在同一个框内查看命令与输出，或查看 Diff；过长的行横向滚动。一轮结束后，这些内容都留在对话里，最后一段回答下方显示这一轮的用时与结束时间。
- **图片**：Agent 读取或生成的截图等图片以缩略图显示在所属步骤行的下方，自己发送的图片显示在消息上方。点击缩略图可查看大图，按 `←` 或 `→` 切换同一行中的其他图片。一行放不下时，最后一张缩略图会标出剩余数量，点击即可全部展开。
- **改动的文件**：回答之后的卡片列出这一轮改动的文件。
- **待办、子 Agent 与后台任务**：Pane 较宽时显示在对话旁边，较窄时显示在输入框上方。后台任务是 Agent 留着继续运行的命令，例如开发服务器。点击某个子 Agent 或后台任务，可跳到对应的步骤并查看实时输出。
- **滚动**：停在底部时视图跟随新内容。向上滚动后，会出现返回底部的按钮，Agent 等待回答时按钮会给出提示。

## 请求

Agent 在操作前询问时，对话会完整显示请求内容：

- **权限请求**：显示命令或 Diff，以及 **允许**（Allow）与 **拒绝**（Deny）。Agent 提供 **以后都允许**（Always allow）时，会写明所产生的规则、保存位置以及在终端中是否同样有效。权限请求等待期间发出的消息会拒绝该请求，并作为拒绝的理由。
- **问题**：单选、多选或自行填写回答。
- **计划确认**：显示完整计划，可选择 **批准**（Approve）、**批准，并自动接受编辑**（Approve and accept edits，取决于 Agent 是否提供）或 **继续规划**（Keep planning）。计划等待期间发出的消息会作为对计划的意见。

等待回答的 Agent 处于 Blocked 状态，与终端中的 Agent 一样列入 **Needs you** 并发送通知。以最先收到的回答为准，无论来自桌面应用、手机端、`condr` 命令还是其他 Agent；不是由当前用户回答时，对话中会注明回答者。

## 消息

在当前 Tab 的任意位置按 `Cmd + L`（macOS）或 `Ctrl + L`（Windows 与 Linux）即可跳到输入框。焦点在别处时，空的输入框会在右侧显示这个快捷键。终端中的 `Ctrl + L` 仍用于清屏，详见 [Pane 布局与导航](/zh-cn/docs/reference/keybindings/#pane-布局与导航)。

- **插话与排队**：Agent 工作时，按 `Enter` 在当前这一轮插话，Agent 在下一步读到消息；按 `Cmd + Enter`（macOS）或 `Ctrl + Enter`（Windows 与 Linux）则将消息排入下一轮。可在 **设置 › 终端与对话**（Settings › Terminal & Chat）的 **默认发送**（Default send）中对调。只有 Claude Code 与 Codex 能在一轮当中接收消息，其他 Agent 会将消息排入队列；命令始终排队。排队的消息列在输入框上方，可 **立即发送**（Send now）或 **撤回**（Take back）。输入框为空时按 `↑` 撤回最后一条排队的消息，没有排队的消息时调出以前发送的内容。
- **建议**：一轮结束后，Claude Code、Qwen Code 与 Grok Build 可能会建议下一条消息，以灰色文字显示在空的输入框中。按 `Tab` 或 `→`，或点击右侧的 `Tab` 键帽，即可将其填入输入框；按 `Enter` 之后才会发送。建议由 CLI 另发一次模型请求生成，计入用量。如不需要，请在 CLI 自身的配置中关闭，例如在 Claude Code 的设置文件中写入 `"promptSuggestionEnabled": false`，或在 Grok Build 配置的 `[ui]` 下写入 `prompt_suggestions = false`。
- **中断**：Agent 工作时，在输入框中按 `Esc`（与 CLI 自身的终端界面相同），或在输入框为空时点击由发送按钮变成的 **中断**（Interrupt）。
- **单独停止**：在 Claude Code 与 Codex 中，点击子 Agent 或后台任务右侧的 **■** 只停止这一项。中断 Agent 不会停止后台任务，关闭 Pane 则会将其结束。
- **队列暂停**：中断、一轮失败或 Server 重启后，队列暂停，消息不会丢失。点击 **继续**（Continue）或发送新消息后恢复。
- **命令**：输入 `/` 列出该 Agent 的命令与 Skill。`/clear` 在同一个 Pane 中开始新的会话，`/model` 打开模型列表，`/effort` 与 `/fast` 打开带思考强度滑块和开关的菜单。`/fast on` 与 `/effort ultracode` 不经菜单直接打开，后面加 `off` 则关闭。
- **文件**：输入 `@` 引用 Workspace 中的文件或文件夹，不列出被 Git 忽略的文件。
- **图片与附件**：可粘贴、拖放或通过 **+** 添加。单张图片上限为 16 MiB。其他文件以路径形式交给 Agent；在远程设备上会先上传到 `.condr/drops/`，规则与[文件拖放](/zh-cn/docs/using/terminal/#文件拖放)相同。

模型、思考强度与模式位于输入框底部；思考强度是模型菜单里的滑块，也可以用 `←` `→` 调节。滑块下方是开关，仅在 Agent 与模型支持时显示；悬停可查看其作用与代价：

- **快速模式**（Fast mode）：回答更快，价格更高，适用于 Claude Code 与 Codex。Claude Code 要到一轮结束时才说明它是否生效。未生效时，对话中会写明原因并关闭开关；如果原因会自行消失，例如速率限制，则保持打开。Condr 不会为此更换模型，也不沿用 Claude Code 设置文件中的 `fastMode`，该设置只在终端中有效。
- **Ultracode**：Claude Code 的功能，较大的任务由多个 Agent 分工完成，用量更多。可与任意思考强度同时使用。

除此之外，新对话沿用 CLI 自身的设置，更改仅对当前对话生效，分叉对话或在终端中继续时会一并带上。MiniMax Code 在操作前是否询问不在其中，由 `~/.minimax/config.yaml` 的 `permissionMode` 决定，设为 `default` 时询问。圆环表示上下文的使用比例，点击可查看具体数值并 **压缩**（Compact）。

### 编辑消息

将指针移到一条消息上，点击 **编辑**（Edit），即可修改后重新发送。消息的文字与图片会放入输入框，从这条消息起的内容变暗。按 `Esc` 或点击 **✕** 取消，输入框恢复原来的草稿。输入框为空时连按两次 `Esc` 可编辑最后一条消息；Agent 工作时，第一次按 `Esc` 会将其中断。

发送之前，对话不会有任何变化。发送后，正在工作的 Agent 会被中断，会话回到原消息之前的位置继续，其后的内容会被移除，无法恢复。需要保留两个版本时，请先分叉。

- **不还原文件**：Agent 在这条消息之后对文件的改动会保留，有改动时输入框上方会注明。需要撤销时请使用 Git。
- **排队的消息**：保留，在编辑后的消息之后发送。
- **仍在运行的命令**：Agent 在一轮结束后仍留有命令在运行时，Condr 会先列出这些命令并询问，再将其结束。
- **不可编辑的消息**：`/compact` 等命令，以及发送到正在进行的一轮中的消息。在 Claude Code 中，最近一次压缩之前的消息也不可编辑，但可以从那里分叉。

### 分叉会话

每一轮最后一个回答下方，**复制**（Copy）旁边有 **从这里分叉**（Fork from here）。选择后会打开一个新对话，包含到这个回答为止的全部内容。原来的会话不受影响，可以继续工作。新对话在同一 Workspace 的新 Tab 中打开，使用同一个文件夹，不会创建 Worktree。

编辑与分叉支持 Claude Code 与 Codex。

## 使用终端或对话继续会话

对于支持此功能的 Agent，Pane 菜单中的 **使用终端继续会话**（Continue in Terminal）可在终端中继续对话里的会话，**使用对话继续会话**（Continue in Chat）可在对话中继续终端里的会话。Pane 的位置、名称与置顶状态保持不变。

- 仅在 Agent 空闲且没有请求使其停下等待时可用。Codex 在一轮结束时留下的问题或计划不影响使用。
- 对话中还有排队的消息时不可用，需先发送或撤回；终端没有队列可存放这些消息。
- 对话中的 Agent 在一轮结束后仍留有命令在运行时，Condr 会先列出这些命令并询问，再将其结束。
- 从终端转到对话时，Agent 需要已上报会话 ID，这要求安装其 [Hook](/zh-cn/docs/using/agents/#状态来源与-hook)。终端及其历史输出会被关闭；其中还运行着其他程序时，Condr 会先列出这些程序并询问。
- 另一侧未能启动时，Pane 会说明原因并提供返回的选项，会话不受影响。

同一设备上，一段会话最多在一个 Pane 中打开。打开已打开的会话时，会转到其所在的 Pane。

## 以前的会话

在 **+** 旁的 **⌄** 菜单或 **搜索** 中选择 **以前的会话**（Past Conversations），列出各 Agent 为当前 Workspace 或整台设备记录的会话，包括在 Condr 之外的终端中开始的会话。搜索范围包括标题、文件夹与分支，Claude Code 与 Codex 还包括第一条消息。CodeBuddy Code 不提供会话列表，因此其会话不会出现在此处。

按 `Enter` 在对话中打开，按 `Cmd + Enter` 或 `Ctrl + Enter` 在终端中打开。会话原来的文件夹已不存在时（例如 Worktree 已移除），Condr 会询问是否改在当前 Workspace 中继续。OpenCode、Grok Build、Oh My Pi、Qwen Code、Kimi Code、MiMo Code、MiniMax Code 与 Qoder CLI 只能在会话原来的文件夹中打开。

## 运行与重启

- **后台运行**：对话由 Server 运行，关闭所有窗口后仍会继续。关闭 Pane 会结束 Agent，会话仍可在 **以前的会话** 中找到。
- **空闲的 Agent**：距离上次工作或上次打开对话满三小时后，Agent 进程会结束以释放内存。再次打开对话或发送消息时，进程会重新启动并恢复会话。可在 **设置 › Agent 集成** 的 **结束空闲的 Agent** 中调整时长，或选择 **从不**；每台设备分别设置。
- **重启之后**：Server 重启后不会自动继续进行到一半的一轮。对话会显示这一轮没有做完，并提供 **继续**。
- **历史记录**：Condr 从 CLI 自身的记录中读取会话，不另存副本。CLI 已删除的会话无法显示；Claude Code 默认在 30 天后删除记录。
- **环境变量**：Agent 由 Server 直接启动，不经过 Shell，带有与终端 Pane 相同的 `CONDR_*` 变量。direnv 或 mise 在进入目录时设置的变量不会出现；依赖这些变量的项目请使用终端。

## 命令行

`condr agent start --chat` 启动对话，`condr agent prompt`、`read`、`requests` 与 `answer` 可在脚本或其他 Agent 中使用对话，见 [CLI 参考](/zh-cn/docs/reference/cli/#对话)。

## 相关文档

- [Agent 集成](/zh-cn/docs/using/agents/)：支持级别、Agent 状态与 Hook
- [手机端](/zh-cn/docs/using/mobile/)：在 iPhone 与 Android 上使用对话
- [Agent 编排](/zh-cn/docs/using/automation/)：使用 `condr` 命令控制 Agent
