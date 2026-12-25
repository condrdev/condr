---
title: Workspace、Tab 与 Pane
description: Workspace 的创建与状态，Tab 与 Pane 的布局，以及独立窗口
---

Workspace 是 Condr 管理项目的基本单位，绑定一个项目目录。用户可在其中通过多个 Tab 与 Pane 组织终端、Agent 与查看器。

## Workspace 创建

- **界面入口**：点击侧边栏的 **新建 Workspace**（New Workspace），选择以下三种方式之一。起始页也提供相同的三个入口：
  - **打开项目**（Open Project）：打开已有文件夹。本机通过系统对话框选择，远程设备输入绝对路径。
  - **克隆仓库**（Clone Repository）：输入仓库 URL，确认位置与文件夹名称后点击 **克隆**（Clone）。Condr 创建目录并打开 Workspace，待 Shell 就绪后在第一个终端中输入 `git clone`。克隆过程使用目标设备自身的 git、密钥与凭据；密码或主机指纹提示直接在终端中应答，按 `Ctrl + C` 中止。
  - **新建目录**（New Directory）：在目标设备上创建空文件夹。
- **命令行入口**：运行 `condr workspace create --cwd ~/code/my-app` 打开已有目录，或运行 `condr workspace clone <url> [<目录>]` 克隆到新目录。

## Workspace 状态与菜单

侧边栏中的 Workspace 行会显示状态并提供右键操作：

- **名称**：默认显示文件夹名称；右键选择 **重命名**（Rename）可修改显示名称。
- **置顶**：右键选择 **置顶**（Pin）可将 Workspace 保持在所属设备列表顶部并显示图钉标记；选择 **取消置顶**（Unpin）会将其移回其余 Workspace 的顶部。将 Workspace 拖动到已置顶项旁边同样会置顶。
- **Git 状态**：第二行显示当前分支及相对上游的领先、落后提交数，例如 `main ↑1 ↓2`。目录不在 Git 仓库中时显示 **无 Git**（no git）。
- **新建 Task**：右键选择 **新建 Task**（New Task）可为该 Workspace 创建 [Task](/zh-cn/docs/using/tasks/#task)。
- **快捷操作**：右键菜单包含 **复制路径**（Copy Path）、**复制分支名**（Copy Branch Name）、**在新窗口中打开**（Open in New Window）与 **关闭 Workspace**（Close Workspace），以及仅限本机 Workspace 的文件管理器打开项：macOS 为 **在 Finder 中打开**（Open in Finder），Windows 为 **在文件资源管理器中打开**（Open in File Explorer），Linux 或设置了 [其他文件管理器](/zh-cn/docs/using/preferences/#文件管理器) 时为 **在文件管理器中打开**（Open in File Manager）。
- **设备折叠**：点击设备标题前的箭头可收起其下的 Workspace。折叠后，标题旁按状态统计 Agent 数量；重启后保持折叠状态；当前查看的 Workspace 位于该设备下时，设备标题高亮。

如需在独立 Git Worktree 与分支中并行运行多个 Agent，参见 [Worktree 与运行配置](/zh-cn/docs/using/worktrees/)。

## Tab

- **新建**：点击 Tab 栏的 **+** 按钮（即 **新建 Tab**，New Tab），新建的 Tab 继承当前工作目录。旁边的 **⌄** 菜单可选择打开终端、[对话](/zh-cn/docs/using/chats/)或以前的会话。
- **重命名**：右键 Tab 选择 **重命名 Tab**（Rename Tab）。
- **排序**：按住 Tab 拖动以调整顺序。
- **编号**：未命名的 Tab 显示从 `1` 开始的居中编号，命名后显示编号与名称。编号按当前顺序计算，调整顺序或关闭后重新编号。`Alt + 1` 至 `Alt + 9`（macOS 为 `Cmd + 1` 至 `Cmd + 9`）切换对应编号的 Tab；`9` 对应第 9 个 Tab，不存在对应编号时不响应。

## Pane 布局

Pane 的标题栏按钮与右上角 **⋮** 菜单（即 **Pane 操作**，Pane actions）提供以下布局操作：

- **拆分**：选择 **向右拆分**（Split Right）或 **向下拆分**（Split Down）。
- **放大**：选择 **切换放大**（Toggle Zoom），将当前 Pane 临时扩展至整个内容区域；再次执行恢复原布局。
- **交换与停靠**：按住 Pane 标题栏拖到另一个 Pane 的中央可交换位置，拖到边缘则在该侧拆分并停靠；也可通过菜单中的 **交换**（Swap）按方向交换。拖动 Pane 之间的分隔线可调整大小。
- **移到新 Tab**：将 Pane 标题栏拖到 Tab 栏，或在菜单中选择 **移到新 Tab**（Move to New Tab）。
- **Tab 合并**：将一个 Tab 拖到当前 Tab 的某个 Pane 上，该 Tab 的全部内容会并入目标 Pane 旁；拖到 Pane 边缘时会在该侧拆分。将当前 Tab 拖到自身 Pane 的边缘时，它会与相邻 Tab（优先右侧，无右侧时取左侧）合并，并位于松开鼠标的一侧。

终端查找、Shell 集成、图片粘贴、文件拖放与进程关闭行为参见 [终端](/zh-cn/docs/using/terminal/)。

## 查看器 Pane

[Diff Pane、Preview Pane 和 Git Graph](/zh-cn/docs/using/changes/) 均为 Pane。三种查看器遵循相同的布局规则：

- 每种查看器在同一个 Workspace 内最多存在一个。首次打开时各自占用一个新 Tab；再次选择其他文件时，无论原 Pane 位于哪个 Tab，均在该 Pane 中更新显示内容。
- 查看器 Pane 与终端 Pane 一样支持拆分、放大、交换与移动；将其 Tab 拖到终端 Pane 上即可在 Agent 旁审查代码或变更。
- 拆分查看器 Pane 时，会在 Workspace 根目录新建一个终端 Pane。

## 独立窗口

设备、Workspace 与 Tab 均可以移到单独的窗口显示。

- **移出方式**：右键目标项选择 **在新窗口中打开**，或将其拖出窗口外。窗口最大化时没有窗口外区域，需使用右键菜单。
- **单个 Pane 的限制**：单个 Pane 不能直接移到独立窗口。如需单独显示，先通过 **移到新 Tab** 将其移出。
- **侧边栏范围**：Workspace 窗口的侧边栏仅列出该 Workspace；Tab 窗口没有侧边栏。
- **单一显示规则**：同一内容同一时间仅在一个窗口中显示。原位置的页面会提示该内容正在其他窗口中显示，并提供 **前往该窗口**（Go to Window）与 **移回主窗口**（Bring Back）。
- **关闭与恢复**：关闭独立窗口等同于将内容移回主窗口；关闭主窗口会退出 Condr。重启 Condr 后会恢复各窗口的位置。
