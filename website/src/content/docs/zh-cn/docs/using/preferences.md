---
title: 常用设置
description: 设置页分区、界面语言、侧边栏入口、外部编辑器与文件管理器、默认 Shell、通知与电源选项
---

Condr 的图形界面设置按功能分组排列，涵盖界面外观、侧边栏布局、外部编辑器与文件管理器、默认 Shell、通知与电源选项。完整配置键说明见 [配置参考](/zh-cn/docs/reference/configuration/)。

## 设置页

- **打开入口**：快捷键在 macOS 为 `Cmd + ,`，Windows 与 Linux 为 `Ctrl + ,`；也可点击侧边栏底部的 **设置**（Settings）按钮。设置覆盖整个主窗口，点击 **返回**（Back）、按 `Esc` 或再次按下该快捷键可回到原处。
- **搜索设置**：打开设置后可直接在顶部的搜索框中输入设置名称，按 `Enter` 或点击结果即可前往该项；任何界面语言下都可使用英文名称搜索。在 macOS 按 `Cmd + F`，在 Windows 与 Linux 按 `Ctrl + F` 可回到搜索框，按 `Esc` 清空搜索。
- **两个分区**：
  - **应用**（App）：本机客户端设置，包含外观、终端、侧边栏、外部应用、通知、电源与快捷键等。
  - **设备**（Device）：分区顶部所选设备的设置，包含通用（默认 Shell、Shell 集成、启动）、网络、配对设备、Agent 集成与 Workspace 仓库设置等。

## 界面语言

Condr 提供英文、简体中文、繁体中文（台湾用语）与日文四种界面。默认跟随系统首选语言，取其中第一个 Condr 支持的语言；都不支持时显示英文。

在 **设置 › 外观**（Settings › Appearance）的 **语言**（Language）中可指定语言，切换后立即生效，无需重启。手机 App 有自己的语言设置，见[移动端](/zh-cn/docs/using/mobile/)。

以下内容在各语言界面中都保持英文原文：

- Workspace、Tab、Pane、Agent 等 Condr 概念名称（与本文档一致），以及 Agent 状态。
- Server、操作系统或 Agent 返回的错误与状态说明。
- macOS 菜单栏的 Window 菜单名称，以便系统在其中列出各个窗口。

## 侧边栏顶部入口

侧边栏顶部包含四个入口：**搜索**（Search）、**Tasks**、**Experts** 与 **Forward Ports**。

在 **设置 › 侧边栏**（Settings › Sidebar）中可分别关闭各入口的显示，收起的侧边栏同步隐藏。隐藏后功能本身不受影响：连按两次 `Shift` 仍可打开搜索，并在搜索中找到 Tasks、Experts 与 Forward Ports。

## 外部编辑器

在 **文件**（Files）或 **变更**（Changes）视图中右键文件，可在外部编辑器中打开该文件；标题栏的 **在 … 中打开**（Open in）按钮用于打开整个 Workspace 根目录。两者均仅对本机设备有效。

Condr 自动检测已安装的 Zed、VS Code、Cursor 与 IntelliJ IDEA。如需添加其他编辑器，在 **设置 › 外部应用**（Settings › External apps）中点击 **添加**（Add），填写名称与命令：

- **名称**（Name）：显示在 **在 … 中打开** 菜单中的名称。
- **命令**（Command）：程序及其参数，写在一行内，例如 `code-insiders --reuse-window`。Condr 会将待打开路径追加到末尾；命令中包含 `{path}` 时，则填入该位置。程序路径或参数含空格时需加引号。

Condr 启动命令时不提供终端，因此在终端中运行的编辑器需由终端程序启动，例如 Helix 可填写 `wezterm start hx`。

也可在 `config.toml` 中以 `[[client.editors]]` 条目编写同一列表，见 [配置参考](/zh-cn/docs/reference/configuration/#clienteditors-外部编辑器)。

## 文件管理器

Condr 默认使用系统文件管理器打开文件夹和显示文件。在 Windows 上，文件夹会在系统设为默认的文件夹打开程序中打开。

如需使用其他文件管理器，在 **设置 › 外部应用**（Settings › External apps）中填写对应命令：

- **打开文件夹**（Open folders）：显示文件夹中的内容。
- **显示文件**（Reveal files）：在所在文件夹中选中文件或文件夹。此项留空且已填写 **打开文件夹** 时，改为打开所在文件夹。

命令的写法与编辑器相同，例如：

| 文件管理器 | 打开文件夹 | 显示文件 |
| :--- | :--- | :--- |
| Files | `files-stable.exe` | `files-stable.exe -select {path}` |
| XYplorer | `C:\Tools\XYplorer\XYplorer.exe` | `C:\Tools\XYplorer\XYplorer.exe /select={path}` |
| Total Commander | `C:\totalcmd\TOTALCMD64.EXE /O /T /L={path}` | |
| Dolphin | `dolphin` | `dolphin --select {path}` |

清空输入框即恢复使用系统文件管理器。修改后立即生效。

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
