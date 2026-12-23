---
title: 常用设置
description: 设置页分区、界面语言、侧边栏入口、外部编辑器、默认 Shell、通知与电源选项
---

Condr 的图形界面设置按功能分组排列，涵盖界面外观、侧边栏布局、外部编辑器、默认 Shell、通知与电源选项。完整配置键说明见 [配置参考](/zh-cn/docs/reference/configuration/)。

## 设置页

- **打开入口**：快捷键在 macOS 为 `Cmd + ,`，Windows 与 Linux 为 `Ctrl + ,`；也可点击侧边栏底部的 **设置**（Settings）按钮。设置覆盖整个主窗口，点击 **返回**（Back）、按 `Esc` 或再次按下该快捷键可回到原处。
- **搜索设置**：打开设置后可直接在顶部的搜索框中输入设置名称，按 `Enter` 或点击结果即可前往该项；中文界面下也可使用英文名称搜索。在 macOS 按 `Cmd + F`，在 Windows 与 Linux 按 `Ctrl + F` 可回到搜索框，按 `Esc` 清空搜索。
- **两个分区**：
  - **应用**（App）：本机客户端设置，包含外观、终端、侧边栏、通知、电源与快捷键等。
  - **设备**（Device）：分区顶部所选设备的设置，包含通用（默认 Shell、Shell 集成、启动）、网络、配对设备、Agent 集成与 Workspace 仓库设置等。

## 界面语言

Condr 提供英文与简体中文两种界面。默认跟随系统首选语言：首选简体中文时显示中文，其余情况（包括繁体中文）显示英文。

在 **设置 › 外观**（Settings › Appearance）的 **语言**（Language）中可指定使用 English 或简体中文，切换后立即生效，无需重启。

中文界面中以下内容保持英文原文：

- Workspace、Tab、Pane、Agent 等 Condr 概念名称（与本文档一致）。
- Server、操作系统或 Agent 返回的错误与状态说明。
- macOS 菜单栏的 Window 菜单名称，以便系统在其中列出各个窗口。

## 侧边栏顶部入口

侧边栏顶部包含四个入口：**搜索**（Search）、**Tasks**、**Experts** 与 **Forward Ports**。

在 **设置 › 侧边栏**（Settings › Sidebar）中可分别关闭各入口的显示，收起的侧边栏同步隐藏。隐藏后功能本身不受影响：连按两次 `Shift` 仍可打开搜索，并在搜索中找到 Tasks、Experts 与 Forward Ports。

## 外部编辑器

在 **文件**（Files）或 **变更**（Changes）视图中右键文件，可在外部编辑器中打开该文件；标题栏的 **在 … 中打开**（Open in）按钮用于打开整个 Workspace 根目录。两者均仅对本机设备有效。

Condr 自动检测已安装的 Zed、VS Code、Cursor 与 IntelliJ IDEA。如需添加其他编辑器，可在 `config.toml` 中增加 `[[client.editors]]` 条目：

```toml
[[client.editors]]
name = "Helix"
command = ["hx"]

[[client.editors]]
name = "VS Code Insiders"
command = ["code-insiders", "--reuse-window"]
```

- **`name`**：显示在 **在 … 中打开** 菜单中的名称。
- **`command`**：可执行程序及其前置参数，Condr 会将待打开路径追加为最后一个参数。
- **生效方式**：手动修改配置文件后需重启窗口生效。Condr 会将每个仓库上次选择的编辑器保存在 `[[client.workspace_editors]]` 中，该项无需手动修改。

## 默认 Shell

默认情况下，新建终端 Pane 使用系统默认 Shell，可通过以下方式修改：

- **图形界面**：前往 **设置 › 通用**（Settings › General），在 **终端**（Terminal）区域的 Shell 框中输入目标 Shell（例如 `/opt/homebrew/bin/fish` 或 `zsh -l`）。找不到程序时，输入框旁会显示原因，且不会保存。
- **配置文件**：在 `config.toml` 中写入：

```toml
[server.terminal]
shell = "/opt/homebrew/bin/fish"
```

该值是一条命令行，Shell 可以带参数。例如 Windows 上的 Cmder：

```toml
[server.terminal]
shell = 'cmd /k "%OneDrive%\Apps\Cmder\vendor\init.bat"'
```

macOS 上的登录 zsh：

```toml
[server.terminal]
shell = "zsh -l"
```

- **引号**：含空格的参数需加引号。Windows 只识别双引号；macOS 与 Linux 遵循 POSIX shell 的引号规则。含空格的程序路径可以不加引号。
- **变量**：Windows 展开 `%NAME%`；macOS 与 Linux 展开 `$NAME`、`${NAME}` 与开头的 `~`。未设置的变量保持原样。
- **Shell 集成**：bash 以及 Windows 上的 PowerShell 带参数时不加载 Shell 集成，zsh 与 fish 不受影响。
- **`cmd /k` 路径中的括号**：`cmd` 会去掉 `C:\Program Files (x86)\Cmder\vendor\init.bat` 这类路径两侧的引号，需在路径前加 `call`：`cmd /k call "C:\Program Files (x86)\Cmder\vendor\init.bat"`。

终端的 [Shell 集成](/zh-cn/docs/using/terminal/#shell-集成)、查找与其他交互功能见 [终端](/zh-cn/docs/using/terminal/)。

## 通知

在 **设置 › 通知**（Settings › Notifications）中可开关 **启用通知**（Enable notifications），控制 Agent 完成、失败或需要输入时是否发送系统通知。点击 **发送测试通知**（Send a test notification）旁的 **发送**（Send）可验证系统通知权限与显示是否正常。

## 保持屏幕常亮

在侧边栏底部点击 **保持屏幕常亮**（Keep the screen awake）按钮，或在 **设置 › 电源**（Settings › Power）中开启该选项，可防止本机在等待 Agent 期间因闲置而熄屏、锁屏或睡眠。

## 快捷键

修改窗口快捷键或在 macOS 上将 `Option` 用作 Meta 键，可前往 **设置 › 快捷键**（Settings › Shortcuts）。全部默认键位与自定义方式见 [快捷键参考](/zh-cn/docs/reference/keybindings/) 与 [快捷键修改](/zh-cn/docs/reference/keybindings/#快捷键修改)。
