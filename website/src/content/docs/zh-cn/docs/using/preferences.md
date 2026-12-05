---
title: 快捷键与偏好设置
description: 常用键盘快捷键、自定义外部编辑器联动及终端偏好设置。
---

通过设置界面与键盘快捷键，你可以根据个人习惯提升 Condr 的操作效率与界面体验。

## 打开设置界面

- **快捷键入口**：在 macOS 上按下 `Cmd + ,`，在 Windows / Linux 上按下 `Ctrl + ,`，或点击侧边栏的设置按钮。设置会占满主窗口；点击 **返回**、按 `Esc` 或再按一次快捷键即可回到原处。
- **两个分区**：
  - **应用**（App）：本机的设置（包含外观主题、终端字体、系统通知开关及快捷键）。
  - **设备**（Device）：分区顶部所选设备的设置（包含默认 Shell、配对、Agent 集成及仓库）。

## 界面语言

Condr 的界面有英文和简体中文两种。默认跟随系统的首选语言：首选简体中文时显示中文，其余情况（包括繁体中文）显示英文。

在 **设置 > 外观 > 语言**（Settings > Appearance > Language）中可以固定选用 English 或简体中文，切换后立即生效，无需重启。

中文界面里有几样保持原样：

- Workspace、Tab、Pane、Agent 等 Condr 自己的概念保留英文名称，与本文档一致。
- Server、操作系统或 Agent 发来的错误与状态说明按原文显示。
- macOS 菜单栏的 Window 菜单保留英文名称，系统才会在其中列出各个窗口。

## 选择侧边栏顶部的入口

侧边栏顶部有四个入口：**搜索**（Search）、**Tasks**、**Experts** 和 **Forward Ports**。在 **设置 > 侧边栏**（Settings > Sidebar）中可以分别关掉它们，收起的侧边栏也会一起隐藏。隐藏后功能照常可用：连按两次 Shift 打开搜索，在搜索里也能找到 Tasks、Experts 和 Forward Ports。

## 自定义外部编辑器 (Open in Editor)

在文件列表（Files）或变更列表（Changes）中右键点击文件，可以调用外部 IDE 或编辑器直接打开对应文件。标题栏的 **在 … 中打开**（Open in）按钮则打开整个 Workspace 根目录。两者都只对本机 Device 有效。

Condr 会自动找到已安装的 Zed、VS Code、Cursor 和 IntelliJ IDEA。如果默认列表中没有你常用的编辑器，可以在配置文件 `config.toml` 中添加 `[[client.editors]]` 配置：

```toml
[[client.editors]]
name = "Helix"
command = ["hx"]

[[client.editors]]
name = "VS Code Insiders"
command = ["code-insiders", "--reuse-window"]
```

### 参数说明
- `name`：显示在“在 … 中打开”（Open in）菜单中的名称。
- `command`：程序和它的前置参数，Condr 会把要打开的路径追加为最后一个参数。
- 手改配置文件后要重启窗口才生效。Condr 会把每个仓库上次选的编辑器记在 `[[client.workspace_editors]]` 里，这一项不要手改。

## 常用快捷键参考

### 窗口与工作区

| 动作 | macOS | Windows / Linux |
| --- | --- | --- |
| 搜索 | 连按两次 Shift | 连按两次 Shift |
| 打开设置 | Cmd+, | Ctrl+, |
| 开关左侧栏 | Cmd+B | Ctrl+Shift+B |
| 开关右侧改动面板 | Cmd+Option+B | Ctrl+Alt+B |
| 上一个工作区 | Cmd+Shift+↑ | Ctrl+Shift+↑ |
| 下一个工作区 | Cmd+Shift+↓ | Ctrl+Shift+↓ |

### 标签页与分屏

| 动作 | macOS | Windows / Linux |
| --- | --- | --- |
| 新建标签页 | Cmd+T | Ctrl+Shift+T |
| 向右分屏 | Cmd+D | Alt+Shift+= |
| 向下分屏 | Cmd+Shift+D | Alt+Shift+- |
| 关闭当前分屏 | Cmd+W | Ctrl+Shift+W |
| 放大或还原当前分屏 | Cmd+Shift+Enter | Alt+Shift+Enter |

### 终端

| 动作 | macOS | Windows / Linux |
| --- | --- | --- |
| 粘贴图片到远程 Device | Ctrl+V | Windows 上 Alt+V，Linux 上 Ctrl+V |
| 程序开启鼠标模式时选择文本 | Shift+拖动 | Shift+拖动 |
| 打开终端里的链接 | Cmd+点击 | Ctrl+点击 |

以上是默认按键。要修改快捷键，或在 macOS 上让 `Option` 作为 Meta，请打开 **设置 > 快捷键**（Settings > Shortcuts）；完整列表与规则见[快捷键速查](/zh-cn/docs/reference/keybindings/#修改快捷键)。

## 设置终端默认 Shell

默认情况下，新建分屏会使用系统的默认 Shell。你可以通过以下方式修改：

### 在界面中修改
前往 **设置 › 通用**（Settings › General），在 **终端**（Terminal）区域的 Shell 框中输入目标 Shell 的路径（例如 `/bin/zsh` 或 `/opt/homebrew/bin/fish`）。

### 在配置文件中修改
在 `config.toml` 中写入：

```toml
[server.terminal]
shell = "/opt/homebrew/bin/fish"
```

## Shell 集成

Condr 会给新 Pane 启动的 zsh、bash 或 fish（Windows 上是 PowerShell 和 Git Bash）加载一段小脚本，标出每个提示符和每条命令。这样你可以：

* **在提示符之间跳转**：Shell 停在提示符时，macOS 上按 `Cmd + ↑` / `Cmd + ↓`，Windows 和 Linux 上按 `Ctrl + ↑` / `Ctrl + ↓`。
* **长命令完成时收到通知**：运行 10 秒以上的命令在你没看着的 Pane 里结束时，会弹出系统通知，失败时附带退出码。Agent 里跑的命令不会单独通知，由 Agent 自己的通知覆盖。
* **光标跟着提示符变**：不管上一个程序把光标改成什么样，输入命令的地方都是闪烁的细线；zsh 的 vi 命令模式下是闪烁的方块；你运行的命令则用终端默认的光标。

你自己的启动文件照常加载：Condr 的脚本与它们并存，会在提示符里加上看不见的标记，但不改变它的样子，也不改你的设置。4.4 之前的 bash（包括 macOS 自带的版本）无法标出命令开始，所以不加载集成；用 Homebrew 装的 bash 可以。

在 **设置 › 通用 › Shell 集成**（Settings › General › Shell integration）里可以关闭，也可以在 `[server.terminal]` 下写 `shell_integration = false`。修改对之后新建的 Pane 生效。
