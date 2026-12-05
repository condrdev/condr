---
title: 任务
description: 在一个视图里看到每台设备上的所有 Agent，不离开它就能回复，并为写下的工作启动 Agent。
---

同时推进好几个项目时，一个 Workspace 一个 Workspace 地切换很耗注意力。**Tasks** 模式把每台已连接设备上的所有 Agent 放进同一个窗口，按它们需要你做什么排好，点开任何一个就在旁边回复，然后接着处理下一个。

## Tasks 模式

点侧栏顶部的 **Tasks** 行，或侧栏收起时的 Tasks 图标进入；它和 Forward Ports 页一样占据 Workspace 的位置，侧栏留在旁边。再点一次 **Tasks** 行，回到你之前看的 Tab。侧栏里的其他东西和不在 Tasks 时一样：点一个 Workspace 或 Agent 就去那里。只有主窗口有 Tasks 模式；想把它放在 Workspace 旁边，可以让它在单独的窗口打开（见下文）。

Agent 按状态分列：**To do**（还没开始的任务）、**Needs you**（Bell、Blocked 或 Error）、**Done**（完成了还没看过）、**Working** 和 **Idle**。卡片不能拖，它们随 Agent 上报的状态移动。点列名可以把一列收成窄条；Needs you 来了新 Agent 时会自己展开。

- **看板或表格**：用卡片上方工具栏右侧的 **布局** 切换。看板显示完整的卡片（Workspace、设备、分支、改动、Agent 在等什么），打开 **紧凑卡片** 后每个 Agent 一行；表格每个 Agent 一行。
- **范围**：工具栏左侧的面包屑 `MacBook › api-server` 可以只看一台设备或一个 Workspace；仓库的范围包括从它建出来的 worktree。
- **未连接的设备**：它们的 Agent 卡片会被隐藏，侧栏里设备上的标记会说明原因。

### 回复 Agent

点一张卡片，它的终端就在卡片旁边打开（看板在下方，表格在右侧），直接打字，键盘已经交给了 Agent。`Cmd+]` 和 `Cmd+[`（`Alt+]` 和 `Alt+[`）切到下一个和上一个 Agent，不用鼠标就能挨个回复。再点一次这张卡片、点终端上方的 ✕，或点卡片区的空白处，都会关掉终端。

点卡片区的空白处，键盘也会回到卡片区：这时方向键只预览每个 Agent，不会往里打字，也不会改变它的终端尺寸；按 `Enter` 把键盘交给它。**在 Workspace 中打开** 会离开 Tasks 模式，去这个 Agent 自己的 Tab，在那里可以分屏或调整 Pane。Tasks 模式下，布局和 Tab 的快捷键不起作用。

### 在单独的窗口中使用 Tasks

有两块屏幕时，可以把 Tasks 放在一块屏幕上，把 Workspace 放在另一块：点 Tasks 模式下标题栏最右边的 **在新窗口中打开**，Tasks 就移到一个单独的窗口里，主窗口回到你之前看的 Tab。Tasks 窗口里的卡片和终端都和原来一样，只是没有侧栏；范围菜单里会标出未连接的设备。其他内容都留在主窗口：用 **Go to** 选的任何东西（包括 Agent）和 **在 Workspace 中打开**，都会在主窗口里显示。

同一个终端同一时间只在一个窗口里显示。主窗口正显示所选 Agent 的 Tab 时，Tasks 窗口会提示这一点，并提供 **前往该窗口**；主窗口切走后，终端就回到 Tasks 窗口。点系统通知会在主窗口里显示这个 Agent 的终端，和不用 Tasks 时一样。

点 Tasks 窗口标题栏最右边的 **移回主窗口**，Tasks 就回到主窗口。直接关闭窗口只是把它收起来：下次打开 Tasks，选中的卡片和没保存的任务都还在。Condr 重新启动时，会在原来的位置重新打开 Tasks 窗口。

## 任务

**任务**是你在任何 Agent 动手之前先写下来的工作。任务保存在各台设备的 Server 上，所以每个窗口和 `condr task` 命令看到的都是同一批。

- **写任务**：点 To do 最上面的 **+ New task**，或在搜索里选 **New Task**。填标题、纯文本描述、它属于哪台设备，仓库可选。按 **保存** 之前什么都不会留下。
- **开始任务**：在表单右半边选择在哪里做：仓库自己的 Workspace、**New worktree**（分支、文件夹和 setup 跟创建 Worktree 一样设置），或者（以前开始过的任务）接着在上次的地方做。选好 Agent，按 **开始**。Condr 会打开 Workspace、在里面启动 Agent，并让它去读 Server 写下的任务文件，内容是标题和描述。
- **进行中**：它的 Workspace 里的每个 Agent，卡片上都显示任务的标题。如果 Workspace 里已经没有 Agent，任务会以 “No agent running” 出现在 Idle 列，可以再次开始。
- **归档**：做完或放弃时归档。归档已开始的任务时会问你：要不要关闭它的 Workspace（会结束里面的 Agent），要不要删除它的 worktree（分支总会保留）。worktree 里有未提交的改动、或者它的 teardown 运行失败时，worktree 会保留，Condr 会说明原因。归档的任务放在 To do 最下面，可以恢复或删除。

一个 Workspace 同一时间只属于一个任务。启动 Agent 不要求安装 hook；不装的话，Server 重启后不会恢复它的对话。

命令行里管理同一批任务：[`condr task`](/zh-cn/docs/reference/cli/#task)。
