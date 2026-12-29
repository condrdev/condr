---
title: 界面概览
description: Condr 桌面界面的各个功能区域、连接状态呈现与系统通知机制
---

Condr 桌面客户端负责界面展示与交互，终端进程、Agent 状态与布局由后台 Server 管理；关闭窗口不会停止后台运行。如需以命令行或脚本操作界面中的各项功能，参见 [CLI 参考](/zh-cn/docs/reference/cli/)。

![Condr 主窗口：左侧边栏列出设备与 Workspace，中间为终端 Pane，右侧栏显示文件树](../../../../../../../assets/screenshots/hero.png)

## 左侧边栏

左侧边栏管理设备、Workspace、全局入口与 Agent 状态，支持直接拖动设备或 Workspace 调整顺序。

- **顶部入口**：包含 **搜索**（Search，见 [搜索](/zh-cn/docs/reference/keybindings/#搜索)）、**Tasks**（见 [Tasks](/zh-cn/docs/using/tasks/)）、**Experts**（见 [Team](/zh-cn/docs/using/teams/)）与 **Forward Ports**（见 [端口转发](/zh-cn/docs/using/remote/#端口转发)）。各入口的显示开关位于 [常用设置](/zh-cn/docs/using/preferences/)。
- **Needs you**：待处理列表，置顶显示需要确认、输入或出错的 Agent，点击一行直达对应 Pane。
- **设备列表**：按设备分组列出 Workspace（本机显示为 `Local`）。点击设备选中，再次点击已选中的设备可折叠或展开其下的 Workspace，悬停时也显示折叠箭头。右键菜单提供连接与断开，远程设备另提供编辑与删除；断开的远程设备在 Condr 下次启动时保持断开，直至再次连接。
- **连接状态图标**：设备名称前的图标区分设备类型（本机为显示器，远程设备为服务器）与状态：绿色为已连接，黄色渐隐渐显为正在连接，黄色常亮为版本与当前窗口不一致，灰色为未连接，红色故障服务器图标为上次连接失败。版本不一致或连接失败时，标题右端显示黄色三角或红色警示图标，悬停查看原因，点击可忽略版本提示或重新连接。
- **Workspace 行**：显示项目图标、名称、Git 分支（非仓库显示 **无 Git**（no git））以及相对上游的领先与落后提交数（`↑N ↓N`）；下方按 Workspace 列出其中的 Agent，角标反映实时状态（状态定义见 [Agent 状态](/zh-cn/docs/using/agents/#agent-状态)），右键 Agent 行可打开菜单（见 [Agent 分段](#agent-分段)）。置顶的 Workspace 保持在所属设备列表顶部并带图钉标记，同步至所有客户端；新置顶项排在已有置顶项之后；拖动到已置顶项旁会置顶，拖到未置顶项旁会取消置顶。其余菜单与布局操作见 [Workspace、Tab 与 Pane](/zh-cn/docs/using/workspaces/)。
- **底部按钮**：依次为 **保持屏幕常亮**（Keep the screen awake，咖啡图标）、**连接远程设备**（Connect Remote Device，支持 SSH、Direct 与 Peer-to-peer，见 [远程连接](/zh-cn/docs/using/remote/)）与 **设置**（Settings，齿轮图标，有可用更新时显示红点）。

### Agent 分段

侧边栏底部标题为 **Agent**（Agents）的分段汇总所有已连接设备与 Workspace 中的 Agent：

- **分组与排序**：默认按 Workspace 分组并按紧急程度排序（Blocked 与 Error 最前，其次为 Bell、未查看的 Done、Working，最后为 Idle；含有待处理 Agent 的 Workspace 排在顶部）。点击标题右侧的 **分组和排序**（Group and Order）可改为按状态分组或保持侧边栏顺序（后者在状态变化时不移动行位置）；无论采用哪种方式，Blocked 与 Error 始终排在最前。状态变化时，对应行会移动到新位置，包括当前选中的行。
- **置顶**：右键一行可 **置顶**（Pin）或 **取消置顶**（Unpin），置顶项归入 **置顶**（Pinned）分组。该分组排在含 Blocked 或 Error 的分组之后、其余分组之前；若置顶的 Agent 自身处于 Blocked 或 Error，整个分组排在最前，分组内仅 Blocked 与 Error 前置。置顶绑定到 Pane，同一 Pane 内重启的 Agent 仍保持置顶。
- **行菜单**：在此处或 Workspace 下方右键一个 Agent，还可选择：
  - **重命名**（Rename）：为 Agent 所在的 Pane 命名，名称会替代侧边栏、Pane 标题栏、搜索、通知与手机上的标题，直到 Pane 关闭。清空名称并保存即恢复自动标题。
  - **标为未读**（Mark as Unread）：让已查看过的 Agent 重新显示为 Done，同步至所有客户端，直到再次打开其 Pane。Agent 完成一轮后可用；Codex 需要 0.164 或更高版本。
  - **关闭**（Close）：关闭 Agent 所在的 Pane，Agent 正在运行时会先询问。
- **行内容**：每行显示 Agent 的工作标题，处于 Blocked、Error、Done 或 Working 时右侧显示状态（按状态分组或位于置顶分组时显示所属 Workspace）。Agent 报告等待原因或错误说明时，下一行显示该说明；点击一行直达对应 Pane。
- **尺寸与折叠**：拖动标题上方的分隔线可调整高度；点击标题折叠至仅剩标题栏，折叠后标题旁按状态显示 Agent 数量。
- **逐个切换**：按分段顺序切换 Agent 的快捷键在 macOS 为 `Cmd + ]` 与 `Cmd + [`，Windows 与 Linux 为 `Alt + ]` 与 `Alt + [`。

## 标题栏

| 区域 | 说明 |
| :--- | :--- |
| 侧边栏开关 | 折叠或展开左侧边栏；折叠状态下仅保留 Workspace 缩写图标。 |
| Tab 栏 | 显示当前 Workspace 的所有 Tab（按顺序编号，支持快捷键切换）；点击 **+** 从当前 Pane 所在目录新建 Shell。 |
| 运行配置 | 当仓库的 `condr.toml` 定义了运行配置时显示在 **在 … 中打开**（Open in）左侧，用于选择、运行与停止命令，见 [运行配置](/zh-cn/docs/using/worktrees/#运行配置)。 |
| **在 … 中打开** | 在外部编辑器或文件管理器中打开 Workspace 根目录；仅限本机设备，自动记住每个项目的选择，见 [外部编辑器](/zh-cn/docs/using/preferences/#外部编辑器)。 |
| 右侧栏标题 | 位于展开的右侧栏上方，显示当前视图名称（变更视图附带数量）与 **刷新**（Refresh）按钮。 |

## Pane

终端 Pane 与查看器 Pane（Diff Pane、Preview Pane、Git Graph）均为 Pane，支持拆分、放大、交换、停靠与拖动分隔线调整尺寸，详见 [Workspace、Tab 与 Pane](/zh-cn/docs/using/workspaces/)。

- **标题栏按钮**：终端 Pane 标题栏显示 Agent 标识、终端标题，以及向右拆分、向下拆分与放大还原按钮；Pane 较窄时按钮自动收起以留出标题空间。Diff Pane、Preview Pane 与 Git Graph 的标题栏仅保留各自专属按钮，拆分与放大通过 **⋮** 菜单执行。
- **⋮ 菜单**：提供查找、拆分、交换、放大、移到新 Tab 与关闭等操作。
- **进度条**：程序通过 OSC 9;4 或 OSC 7501 报告进度时，终端顶部显示一条细线，颜色取自终端配色方案：正常为蓝色，失败为红色，暂停或等待处理为黄色，进度未知时来回移动。
- **程序通知**：程序通过 OSC 9 或 OSC 777 请求桌面通知且用户未查看该 Pane 时，弹出系统通知；Condr 已代发状态通知的 Agent 除外。

## 右侧栏

窗口最右侧的图标列用于切换以下三个视图，再次点击高亮图标可收起右侧栏；视图选择与展开状态按 Workspace 独立保存，操作细节见 [变更与文件](/zh-cn/docs/using/changes/)。

- **文件**（Files）：浏览项目目录树。含改动的目录显示圆点，被 `.gitignore` 忽略的文件置灰显示；单击文件在 Preview Pane 中查看，右键支持复制路径、插入终端、外部编辑器打开、在文件管理器中显示、新建、重命名、删除以及上传与下载。
- **变更**（Changes）：仅在 Git 仓库中启用，按 **冲突**（Conflicts）、**已跟踪**（Tracked）、**未跟踪**（Untracked）分类显示修改文件与增删行数；单击文件在 Diff Pane 中审查改动。
- **Git 历史**（Git History）：按时间倒序列出当前分支的提交。单击提交列出改动文件，单击文件在 Diff Pane 中查看差异；标题栏可打开 **Git Graph**。

## 起始页

设备已连接且尚未打开任何 Workspace 时显示起始页，提供 **打开项目**（Open Project）、**克隆仓库**（Clone Repository）、**新建目录**（New Directory）与 **连接远程设备** 入口，底部提供重新打开 **首次设置**（First-run setup）的链接。

## 连接状态

- **重连遮罩**：连接中断并自动重连超过 2 秒后，在已打开的 Pane 上方覆盖半透明遮罩，显示当前连接步骤。
- **连接页**：重连失败或该设备尚未打开任何 Workspace 时显示连接页，包含排查建议、原始错误信息、**复制错误信息**（Copy error）按钮与 **连接**（Connect）按钮。
- **后台保持**：连接断开期间 Server 仍在后台运行，网络恢复后重新同步窗口状态与终端输出。

## 系统通知

窗口位于后台或未查看对应 Pane 时，Condr 在以下情况发送系统通知，点击通知可定位至对应 Pane：

- **Agent 状态变化**：Agent 完成工作、运行失败或进入 Blocked 等待输入。
- **长命令结束**：通过 [Shell 集成](/zh-cn/docs/using/terminal/#shell-集成) 检测到运行超过 10 秒的命令结束。
- **程序主动请求**：终端内程序通过 OSC 9 或 OSC 777 主动请求桌面通知。
