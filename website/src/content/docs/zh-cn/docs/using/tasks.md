---
title: Tasks
description: 跨设备 Agent 汇总视图、独立 Tasks 窗口，以及待办 Task 的创建、启动与归档
---

Tasks 模式将所有已连接设备上的 Agent 汇总到同一个视图中，按状态分列显示。用户可在当前视图中直接回复 Agent，也可记录待办 Task 并为其启动 Agent。

## Tasks 模式

点击侧边栏顶部的 **Tasks** 行（或侧边栏折叠后的 Tasks 图标）即可进入；Tasks 页面占据主窗口内容区，左侧边栏保持显示。再次点击 **Tasks** 行可返回此前查看的 Tab，点击侧边栏中的其他 Workspace 或 Agent 则直接切换到对应位置。Tasks 模式仅在主窗口提供；如需与 Workspace 并排显示，可将其移至独立窗口。

Agent 按状态分为五列：**To do**（未开始的 Task）、**Needs you**（Bell、Blocked 或 Error）、**Done**（已完成且未查看）、**Working** 与 **Idle**。卡片不可拖动，随 Agent 上报的状态自动移动。点击列名可将对应列收起为窄条；**Needs you** 有新 Agent 进入时会自动展开。

- **看板与表格**：通过工具栏右侧的 **布局**（Layout）菜单在 **看板**（Board）与 **表格**（Table）之间切换。看板显示完整卡片（包含 Workspace、设备、分支、变更与 Agent 等待原因），开启 **紧凑卡片**（Compact cards）后每个 Agent 占一行；表格中每个 Agent 占一行。
- **范围筛选**：通过工具栏左侧的面包屑（例如 `MacBook › api-server`）限定单台设备或单个 Workspace；选择仓库时会同时包含该仓库的 Worktree。
- **未连接设备**：未连接设备的 Agent 卡片自动隐藏，侧边栏中该设备的标记会说明原因。

### 终端交互

- **终端打开与关闭**：点击卡片后，对应 Agent 的终端或对话在卡片区旁打开（看板模式下位于下方，表格模式下位于右侧），键盘焦点随即进入终端。使用快捷键可在 Agent 之间依次切换（macOS 为 `Cmd + ]` 与 `Cmd + [`，Windows 与 Linux 为 `Alt + ]` 与 `Alt + [`）。再次点击卡片、点击终端上方的关闭按钮，或点击卡片区空白处，即可关闭终端。
- **卡片预览**：点击卡片区空白处后，键盘焦点回到卡片区。此时按方向键仅预览各 Agent，不输入内容，也不改变其终端尺寸；按 `Enter` 将键盘焦点移入终端。
- **Workspace 视图**：点击 **在 Workspace 中打开**（Open in Workspace）会退出 Tasks 模式并转到该 Agent 所在的 Tab，以便拆分或调整 Pane。Tasks 模式下，布局与 Tab 快捷键不生效。

### 独立窗口

双屏环境下，可将 Tasks 与 Workspace 分置不同屏幕。点击 Tasks 模式标题栏右侧的 **在新窗口中打开**（Open in New Window），Tasks 移至独立窗口，主窗口返回此前查看的 Tab。

- **界面与跳转**：独立窗口中的卡片与终端行为与主窗口一致，不包含侧边栏，范围菜单会标出未连接的设备。通过 **搜索**（Search）的 **前往**（Go to）选择的条目（包括 Agent）以及 **在 Workspace 中打开**，均在主窗口显示。
- **单一终端显示**：同一终端同一时间仅在一个窗口中显示。主窗口正在显示所选 Agent 的 Tab 时，Tasks 窗口会提示并提供 **前往该窗口**（Go to Window）；主窗口切走后，终端回到 Tasks 窗口。点击系统通知仍会在主窗口显示对应 Agent 的终端。
- **窗口移回与关闭**：点击独立窗口标题栏右侧的 **移回主窗口**（Bring Back）可将 Tasks 移回主窗口。直接关闭窗口仅将其收起，下次打开 Tasks 时仍保留选中的卡片与未保存的 Task。重启 Condr 后，Tasks 窗口会在原位置重新打开。

## Task

Task 用于在启动 Agent 前记录待办工作。Task 保存在对应设备的 Server 上，各窗口与 `condr task` 命令访问同一份数据。

- **创建**：点击 **To do** 列顶部的 **新建 Task**（New task），或在 **搜索** 或侧边栏 Workspace 的右键菜单中选择 **新建 Task**（New Task）。从右键菜单新建时，会填好该 Workspace 所属的设备与仓库，**开始** 区域也默认选中该 Workspace。填写标题、纯文本描述、所属设备以及可选的仓库；点击 **保存**（Save）前不会写入数据。
- **创建副本**：打开 **To do** 中的 Task，点击 **创建副本**（Duplicate），会以相同的标题、描述、设备与仓库新建一个 Task，修改后点击 **保存**（Save）即可创建。如需让两个 Agent 分别完成同一项工作，请在启动前创建副本。
- **启动**：在表单右侧的 **开始**（Start）区域选择运行位置，包括 **已有 Workspace**（Existing Workspace）、**新建 Worktree**（New worktree，分支、目录与 Setup 设置同 [Worktree 与运行配置](/zh-cn/docs/using/worktrees/)），或对曾启动过的 Task 选择继续上次的位置。选择 Agent 以及 **终端**（Terminal）或 **对话**（Chat）后，点击 **用 … 开始**（Start …），Condr 会打开对应 Workspace 并启动 Agent。在终端中，Agent 会被指示读取 Server 写入的 Task 文件（包含标题与描述）；[对话](/zh-cn/docs/using/chats/)则直接以标题与描述作为第一条消息。
- **运行状态**：该 Task 对应 Workspace 中的所有 Agent 卡片均显示此 Task 的标题，已重命名的 Agent 显示自己的名称。若该 Workspace 中已无运行中的 Agent，Task 会以“没有运行中的 Agent”显示在 **Idle** 列，可再次启动。
- **归档**：工作完成或放弃时点击 **归档**（Archive）。归档已启动的 Task 时，对话框会询问是否关闭其 Workspace（会终止其中的 Agent）以及是否移除其 Worktree（分支始终保留）。Worktree 存在未提交改动或 Teardown 运行失败时，Worktree 会保留并提示原因。已归档的 Task 列在 **To do** 底部的 **已归档**（Archived）区域，支持 **恢复**（Restore）或 **删除**（Delete）。

同一时间一个 Workspace 只能属于一个 Task。启动 Agent 不要求安装 Hook；未安装 Hook 时，Server 重启后不会恢复该 Agent 会话。

命令行管理入口见 [`condr task`](/zh-cn/docs/reference/cli/#task)。
