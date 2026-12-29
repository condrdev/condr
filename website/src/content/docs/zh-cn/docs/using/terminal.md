---
title: 终端
description: 终端查找、Shell 集成、图片粘贴、文件拖放、图片显示与进程关闭规则
---

Condr 的终端 Pane 基于 Ghostty 的 `libghostty-vt` 内核，支持历史查找、Shell 集成、远程图片粘贴、文件拖放以及 kitty 图形协议显示。

## 查找

打开查找的快捷键在 macOS 为 `Cmd + F`，Windows 与 Linux 为 `Ctrl + Shift + F`；也可在 Pane 菜单中选择 **查找**（Find）。Pane 右上角会出现查找框，查找范围覆盖该 Pane 的全部历史输出，包括已滚出屏幕的内容：

- **高亮与计数**：所有匹配以略亮的底色标出，当前选中的匹配以强调色打底且文字加粗，两者均跟随配色方案与深浅色主题。查找框显示匹配数量，选中某项后显示为 `3/17`，仍在查找时末尾带 `+`。
- **匹配跳转**：`Enter` 跳到上一个匹配（向历史方向），`Shift + Enter` 跳到下一个匹配（向最新内容方向）。仅当匹配不在当前屏幕内时滚动。
- **关闭**：`Esc` 或点击 **×** 结束查找，键盘焦点回到终端。
- **匹配方式**：按纯文本匹配，英文字母不区分大小写。如需正则表达式，可通过命令行读取历史后筛选：`condr pane read <pane> --lines 5000 | grep -E '…'`。

查找状态属于 Pane，与滚动位置相同：另一个窗口显示同一个 Pane 时看到同一个查找；在匹配之间移动时，该 Pane 在所有显示位置（包括手机端）同步滚动。

## Shell 集成

Condr 会为新 Pane 启动的 zsh、bash 或 fish（Windows 上为 PowerShell 与 Git Bash）加载集成脚本，在提示符与命令边界添加不可见标记：

- **提示符跳转**：Shell 停在提示符时，macOS 为 `Cmd + ↑` 与 `Cmd + ↓`，Windows 与 Linux 为 `Ctrl + ↑` 与 `Ctrl + ↓`。
- **长命令通知**：运行超过 10 秒的命令在未查看的 Pane 中结束时，发送系统通知，失败时附带退出码。Agent 内部运行的命令不单独通知，由 Agent 自身的通知覆盖。
- **光标形状**：无论上一个程序如何修改光标，输入命令处均为闪烁细线；zsh 的 vi 命令模式下为闪烁方块；运行中的命令使用终端默认光标。

用户自身的 Shell 启动文件照常加载，Condr 的脚本与之并存，不改变提示符外观与用户配置。4.4 之前的 bash（包括 macOS 自带版本）无法标记命令开始，不加载集成；通过 Homebrew 安装的新版 bash 可正常使用。[默认 Shell](/zh-cn/docs/using/preferences/#默认-shell) 配置了参数时，bash 以及 Windows 上的 PowerShell 也不加载集成。

如需停用，可在 **设置 › 通用**（Settings › General）关闭 **Shell 集成**（Shell integration），或在 `config.toml` 的 `[server.terminal]` 下写入 `shell_integration = false`。修改对之后新建的 Pane 生效。

## 图片粘贴

连接到远程设备运行 Agent 时，在本地复制截图后，在远程终端按下与本机粘贴图片相同的按键即可发送图片。按键取决于当前使用的本机平台，与远程设备无关：macOS 与 Linux 为 `Ctrl + V`，Windows 为 `Alt + V`。

Condr 会将剪贴板中的图片上传至远程设备（上限 16 MiB），并将远程图片路径粘贴到命令行中供 Agent 读取。

## 文件拖放

- **本机拖放**：从 Finder 或文件资源管理器将文件拖到终端 Pane 上时，文件路径会输入到光标处，含空格的路径自动加引号。从 **文件**（Files）视图拖出的文件与文件夹、从 **变更**（Changes）视图拖出的文件同样输入完整路径。拖到 Pane 上方时 Pane 显示描边，松开后键盘焦点移到该 Pane。
- **远程拖放**：拖到远程设备的 Pane 上时，文件先上传到 Workspace 根目录下的 `.condr/drops/`，全部上传完成后输入远程路径，进度显示在右侧栏底部。传输期间连接断开会中止传输，不会输入任何路径。
- **远程目录规则**：`.condr/drops/` 不进入 Git；同名文件自动追加编号（例如 `notes-2.txt`）；上传后的文件一直保留，直至手动删除。不支持将文件夹拖到远程 Pane。

## 链接与文本选择

- **超链接打开**：按住修饰键并点击终端中的网址，使用默认浏览器打开。macOS 为 `Cmd + 鼠标左键`，Windows 与 Linux 为 `Ctrl + 鼠标左键`。
- **强制选择文本**：运行 `vim` 或其他启用鼠标模式的终端程序时，按住 `Shift` 并拖动鼠标可强制选择并复制终端文本。
- **选中即复制**：在 **设置 › 终端与对话**（Settings › Terminal & Chat）中开启 **选中即复制**（Copy on select）后，拖选、双击或三击选中文本时立即复制到剪贴板。选区保持显示；只选中空白时剪贴板内容不变。在 Windows 上，有选区时按 `Ctrl + C` 仍为复制，再按一次才会中断程序。

## 图片显示

支持 kitty 图形协议的程序可直接在 Pane 中显示图片，包括 yazi 的预览、`kitten icat`、viu、OpenCode 的图片预览、image.nvim、snacks.nvim、presenterm、timg 以及基于 ratatui-image 的程序。图片随文本滚动，动画正常播放，在远程设备与手机端同样可见。

少数程序仅检查环境变量，需显式指定协议：

- **chafa**：`chafa -f kitty`
- **Codex**：目前在 Condr 中不显示图片，仅识别环境变量中的 kitty、Ghostty 或 WezTerm。

:::note
终端不支持 Sixel 与 iTerm2 图片协议。在 Windows 上，程序运行在控制台层（ConPTY）之后，该层不将协议应答传回程序，多数程序因此判断不支持并回退到文本显示。
:::

## 进程与关闭

关闭终端 Pane 或其中的 Shell 退出时，Server 会结束在该终端中启动的所有进程。主动脱离终端的进程除外：Unix 上处于独立会话的进程，以及 Windows 上脱离终端 Job 的进程。
