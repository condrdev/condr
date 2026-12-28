---
title: 快捷键参考
description: macOS、Windows 与 Linux 平台的窗口与终端快捷键、搜索与导航按键，以及快捷键修改与 Option 作为 Meta 说明
---

Condr 的快捷键分为两层：

- **窗口快捷键**：用于操作窗口、Workspace、Tab 与 Pane，由客户端直接拦截处理，不发送给终端前台程序。下表列出默认按键，可在 [快捷键修改](#快捷键修改) 中自定义。
- **终端快捷键**：用于文本与图片剪贴板、缓冲区滚动与鼠标交互，仅在终端 Pane 获得焦点时生效。

未在本页列出的按键组合会全部发送给当前 Pane 内的前台程序。

:::note
在 macOS 上，`Option` 键默认输入特殊字符（例如 `Option + S` 输出 `ß`），与 Terminal.app、iTerm2 一致。如需在 Shell 中按单词移动（例如 `Option + B`、`Option + F`），启用 [Option 作为 Meta](#option-作为-meta)。
:::

## 窗口与侧边栏

| 操作 | macOS | Windows / Linux |
| :--- | :--- | :--- |
| 打开设置 | `Cmd + ,` | `Ctrl + ,` |
| 关闭设置 | `Esc` | `Esc` |
| 切换侧边栏 | `Cmd + B` | `Ctrl + Shift + B` |
| 切换右侧栏（上次显示的视图） | `Cmd + Option + B` | `Ctrl + Alt + B` |

- **无默认按键的动作**：**切换 Tasks**（Toggle Tasks）、**新建 Task**（New Task）、**切换 Experts**（Toggle Experts）、**切换 Forward Ports**（Toggle Forward Ports）、**打开 Git Graph**（Open Git Graph）、**运行**（Run）、**编辑运行配置**（Edit run configurations）与 **打开首次设置**（Open First-run Setup）没有默认按键，可在搜索中调用，或分别使用 `toggle-tasks`、`new-task`、`toggle-experts`、`toggle-ports`、`open-git-graph`、`run`、`edit-run-configurations` 与 `open-first-run-setup` 在 [快捷键修改](#快捷键修改) 中绑定。

## 后退与前进

| 操作 | macOS | Windows / Linux |
| :--- | :--- | :--- |
| 后退 | 鼠标后退键 | 鼠标后退键 |
| 前进 | 鼠标前进键 | 鼠标前进键 |

- **记录范围**：每个窗口记住其显示过的 Workspace、Tab 与 Pane，以及设置、Tasks、Forward Ports 与 Experts 页面，最多 50 处，退出 Condr 后清空。后退返回上一处；前进回到后退前的位置，直至跳转到新位置。
- **Tab 内部焦点**：点击同一 Tab 内的另一个 Pane 或用快捷键切换焦点仅更新当前 Tab 的记录位置，不单独计为一步。从侧边栏、搜索或通知跳转到某个 Agent 计为一步，即使该 Agent 位于当前 Tab。
- **失效位置**：已关闭的 Tab 或 Workspace、未连接的设备或已移到独立窗口的 Tab 会被跳过。Pane 已关闭但所属 Tab 仍在时，回到该 Tab。
- **终端隔离**：即使 Pane 内程序启用了鼠标上报，也不会收到鼠标后退与前进键。
- **macOS 触控板**：在 **系统设置 › 触控板 › 更多手势 › 在页面之间轻扫** 中选择 **用三指轻扫** 或 **用两指或三指轻扫** 后，三指轻扫同样可触发后退与前进。不支持两指轻扫。
- **自定义按键**：**后退**（Go Back）与 **前进**（Go Forward）没有默认按键，可在搜索中调用，或通过 `go-back` 与 `go-forward` 自行绑定。

## 搜索

| 操作 | macOS | Windows / Linux |
| :--- | :--- | :--- |
| 搜索 | 连按两次 `Shift` | 连按两次 `Shift` |
| 搜索：操作 | `Cmd + Shift + P` | `Ctrl + Shift + P` |
| 搜索：前往 | `Cmd + P` | `Ctrl + Shift + K` |
| 搜索页的切换 | `Tab` / `Shift + Tab` | `Tab` / `Shift + Tab` |
| 选中项的执行 | `Enter` | `Enter` |
| 关闭搜索 | `Esc` 或打开按键 | `Esc` 或打开按键 |

- **三个页面**：**全部**（All）列出匹配的位置与操作，各最多五条；**操作**（Actions）列出全部窗口动作及当前快捷键，当前窗口无法执行的动作显示为灰色；**前往**（Go to）列出每个已连接设备及其 Workspace、Tab 与 Agent，需要处理的 Agent 排在最前。
- **匹配规则**：按顺序输入名称中的字符即可，不必连续；空格分隔的多个词均需匹配。仅匹配名称，不搜索终端输出或文件内容。
- **连按两次 `Shift`**：1 秒内按下并松开 `Shift` 两次，期间不按其他键。该方式不可修改，另外两个快捷键可修改。
- **侧边栏入口**：点击左侧边栏顶部的 **搜索**（Search）行同样可打开；侧边栏折叠时对应顶部的放大镜图标。

## Workspace

| 操作 | macOS | Windows / Linux |
| :--- | :--- | :--- |
| 上一个 Workspace | `Cmd + Shift + ↑` | `Ctrl + Shift + ↑` |
| 下一个 Workspace | `Cmd + Shift + ↓` | `Ctrl + Shift + ↓` |

- **循环顺序**：按侧边栏顺序跨设备遍历所有 Workspace，到达边界后循环。
- **未选中状态**：当前未显示任何 Workspace 时，`↓` 跳至首个 Workspace，`↑` 跳至最后一个。

## Agent

| 操作 | macOS | Windows / Linux |
| :--- | :--- | :--- |
| 上一个 Agent | `Cmd + [` | `Alt + [` |
| 下一个 Agent | `Cmd + ]` | `Alt + ]` |

- **循环顺序**：按侧边栏 Agent 分段的显示顺序（由标题栏的分组与排序决定）跨设备遍历，到达边界后循环。在 Tasks 模式中按卡片顺序（逐列，限于当前范围）遍历，并在卡片旁显示对应 Agent 终端。
- **未选中状态**：当前聚焦 Pane 未运行 Agent 时，下一个跳至首个 Agent，上一个跳至最后一个。
- **Windows 与 Linux 冲突**：终端内程序不会收到 `Alt + [`；如有需要，可在 [快捷键修改](#快捷键修改) 中重新绑定。

## Tab

| 操作 | macOS | Windows / Linux |
| :--- | :--- | :--- |
| 新建 Tab | `Cmd + T` | `Ctrl + Shift + T` |
| 新建对话 | `Cmd + Shift + T` | `Alt + Shift + T` |
| 下一个 Tab | `Cmd + }` 或 `Ctrl + Tab` | `Ctrl + Tab` |
| 上一个 Tab | `Cmd + {` 或 `Ctrl + Shift + Tab` | `Ctrl + Shift + Tab` |
| 前往 Tab 1 ~ 9 | `Cmd + 1` ~ `Cmd + 9` | `Alt + 1` ~ `Alt + 9` |

- **键位对应**：`Cmd + }` 与 `Cmd + {` 对应 `Cmd + Shift + ]` 与 `Cmd + Shift + [`。
- **循环顺序**：Tab 切换到达边界后循环。

## Git Graph

[Git Graph](/zh-cn/docs/using/changes/#git-graph) Pane 获得键盘焦点时支持以下按键，交互方式与 IntelliJ IDEA 的 Git 日志一致。

| 操作 | macOS | Windows / Linux |
| :--- | :--- | :--- |
| 上一个 / 下一个提交 | `↑` / `↓` | `↑` / `↓` |
| 父提交 / 子提交 | `→` / `←` | `→` / `←` |
| 文本过滤框 | `Cmd + L` | `Ctrl + L` |
| 选中文件的差异 | `Cmd + D` | `Ctrl + D` |
| 选中提交的 ID | `Cmd + C` | `Ctrl + C` |

- **双击操作**：双击分支仅显示该分支提交，双击文件打开其 Diff Pane。
- **右键菜单**：右键点击提交、分支或文件可复制或打开相关内容。

## Pane 布局与导航

| 操作 | macOS | Windows / Linux |
| :--- | :--- | :--- |
| 在终端中查找 | `Cmd + F` | `Ctrl + Shift + F` |
| 向右拆分 | `Cmd + D` | `Alt + Shift + =` |
| 向下拆分 | `Cmd + Shift + D` | `Alt + Shift + -` |
| 关闭 Pane | `Cmd + W` | `Ctrl + Shift + W` |
| 切换放大 | `Cmd + Shift + Enter` | `Alt + Shift + Enter` |
| 聚焦相邻 Pane | `Cmd + Option + 方向键` | `Alt + 方向键` |
| 调整 Pane 大小 | `Cmd + Ctrl + 方向键` | `Alt + Shift + 方向键` |
| 聚焦对话 | `Cmd + L` | `Ctrl + L` |

- **聚焦对话**：跳到当前 Pane 中[对话](/zh-cn/docs/using/chats/)的输入框；当前 Pane 不是对话时，跳到本 Tab 中最近使用的对话。Tab 中没有对话时，键盘焦点回到当前 Pane。终端获得焦点时，`Ctrl + L` 仍发送给终端用于清屏；在 Git Graph 中，该按键用于文本过滤框。
- **调整步进**：每次按键调整 5% 的宽度或高度比例。
- **拖拽操作**：
  - **交换位置**：拖动 Pane 标题栏并释放至目标 Pane 中央。
  - **拆分停靠**：拖动至目标 Pane 边缘，沿对应方向拆分并停靠。

## 终端：文本复制与粘贴

| 操作 | macOS | Windows | Linux |
| :--- | :--- | :--- | :--- |
| 复制选区 | `Cmd + C` | `Ctrl + C` / `Ctrl + Shift + C` | `Ctrl + Shift + C` |
| 粘贴文本 | `Cmd + V` | `Ctrl + Shift + V` / `Ctrl + V` | `Ctrl + Shift + V` |
| 复制选区（通用） | `Ctrl + Insert` | `Ctrl + Insert` | `Ctrl + Insert` |
| 粘贴文本（通用） | `Shift + Insert` | `Shift + Insert` | `Shift + Insert` |

### 按键发送规则

- **选区清空**：复制后自动清除当前选区高亮。
- **复制提示**：经由 Condr 完成的复制会提示 **已复制到剪贴板**（Copied to clipboard），包括 Condr 自身选区以及程序（如 Claude Code）经由终端复制的内容。程序直接写入其所在机器系统剪贴板时不经过 Condr，无此提示；例如 Codex 写入其所在设备的剪贴板，在远程设备上可使用 `Shift + 拖动` 由 Condr 复制。
- **macOS 无选区时的 `Cmd + C`**：发送给前台程序。支持的程序（如 Claude Code）会复制自身选区，Shell 等其他程序不接收输入。在 Windows 设备上，只要 Condr 已识别 Pane 中的 Claude Code，`Cmd + C` 同样会送达该程序。
- **Windows 冲突处理**：无选区时按 `Ctrl + C` 发送给前台程序，通常用于中断命令；`Ctrl + V` 始终由 Condr 拦截执行粘贴，不发送原始按键。
- **Linux 行为**：`Ctrl + C` 与 `Ctrl + V` 发送给前台程序。唯一例外是在远程 Pane 且剪贴板包含图片时按 `Ctrl + V`，此时触发图片粘贴（见下一节）；macOS 上同样如此。

## 终端：远程设备图片粘贴

| 操作 | macOS | Windows | Linux |
| :--- | :--- | :--- | :--- |
| 粘贴剪贴板图片 | `Ctrl + V` | `Alt + V` | `Ctrl + V` |

- **工作原理**：仅对远程设备的 Pane 生效。Condr 将本机剪贴板中的图片上传至远程设备的临时目录，并将远程绝对路径输入至光标位置，供 CLI Agent 读取。
- **按键归属**：按键由窗口所在平台决定，与远程设备系统无关。Windows 窗口连接 macOS 时按 `Alt + V`，macOS 窗口连接 Windows 时按 `Ctrl + V`。该按键与本机平台上向 Agent 粘贴图片的按键一致：Windows 上 `Ctrl + V` 用于粘贴文本，Claude Code 在 Windows 上同样使用 `Alt + V`。
- **回退行为**：剪贴板无图片，或当前 Pane 位于本机设备时，按键直接发送给前台程序。
- **大小限制与清理**：单张图片上限为 16 MiB；远程临时文件在客户端断开或远程 Server 退出时清除。

## 终端：滚动与缓冲区浏览

| 操作 | macOS | Windows / Linux |
| :--- | :--- | :--- |
| 向上翻页 | `Shift + PageUp` | `Shift + PageUp` |
| 向下翻页 | `Shift + PageDown` | `Shift + PageDown` |
| 上一个 / 下一个 Shell 提示符 | `Cmd + ↑` / `Cmd + ↓` | `Ctrl + ↑` / `Ctrl + ↓` |
| 逐行滚动 | 鼠标滚轮 | 鼠标滚轮 |

- **滚动条**：滚动进入历史内容、正在查找或鼠标移至 Pane 右边缘时显示滚动条，可拖动浏览历史。
- **查找**：macOS 为 `Cmd + F`，Windows 与 Linux 为 `Ctrl + Shift + F`，在整个滚动历史中查找，见 [查找](/zh-cn/docs/using/terminal/#查找)。
- **输入归底**：浏览历史缓冲区时，向终端输入任意按键会立即回到底部最新行。
- **提示符跳转**：仅在 Shell 位于提示符时生效，需要启用 [Shell 集成](/zh-cn/docs/using/terminal/#shell-集成)；其他场景（例如在 vim 中）按键照常发送给前台程序。
- **Alt Screen 模式**：在 vim、less 等程序中，`Shift + PageUp` 与 `Shift + PageDown` 发送给前台程序；鼠标滚轮转为 `↑` 与 `↓` 方向键事件。
- **鼠标报告模式**：前台程序开启鼠标追踪时，滚轮事件由前台程序接管。

## 终端：鼠标交互

| 操作 | macOS | Windows / Linux |
| :--- | :--- | :--- |
| 打开链接 | `Cmd + 点击` | `Ctrl + 点击` |
| 强制选择文本（程序接管鼠标时） | `Shift + 拖动` | `Shift + 拖动` |

## 快捷键修改

上文窗口与侧边栏、后退与前进、搜索、Workspace、Agent、Tab 与 Pane 各节中的窗口快捷键均可修改或删除，连按两次 `Shift` 除外。没有默认按键的动作（如关闭 Tab、重命名 Workspace 或交换 Pane）也可绑定按键。终端自身按键（复制粘贴、图片粘贴、提示符跳转与鼠标交互）不可修改。

- **图形界面**：打开 **设置 › 快捷键**（Settings › Shortcuts），点击动作旁的编辑（铅笔）图标并按下新按键，按 `Esc` 取消；新按键会替换该动作的原有按键。点击重置按钮恢复默认。修改立即生效。
- **配置文件**：在 `config.toml` 的 [`[client.keybindings]`](/zh-cn/docs/reference/configuration/#clientkeybindings-窗口快捷键) 中按动作名称配置。手动编辑后需重启窗口。
- **绑定规则**：
  - 除 F 键外，快捷键须包含 `Cmd`、`Ctrl` 或 `Option`（Windows 与 Linux 为 `Ctrl` 或 `Alt`），其余按键保留给文本输入。
  - 每个按键仅归属一个动作；分配给新动作时会从原动作移出。
  - macOS 上 `Cmd + Q`、`Cmd + H`、`Cmd + Option + H`、`Cmd + M` 与 `Cmd + Ctrl + F` 由系统保留，不可绑定。
  - 每个快捷键只能是单个按键组合，不支持 tmux 前缀键形式的按键序列。
  - 窗口快捷键优先于终端被 Condr 拦截，即使该按键为程序常用键（如 `Ctrl + C`）。
  - 无法使用的按键会被忽略，原因显示在 **快捷键** 页面对应动作下方。

## Option 作为 Meta

仅限 macOS。在 **设置 › 快捷键 › 将 Option 用作 Meta 键**（Settings › Shortcuts › Option as Meta）中，可选择将哪一侧 `Option` 键作为 Meta（向终端发送 `Esc` 后跟该键）而非输入特殊字符：**左 Option**（Left Option）、**右 Option**（Right Option）或 **两侧**（Both）。

仅启用一侧时，该侧的 `Option + B` 可在 Shell 中向后移动一个单词，另一侧 `Option` 仍可输入 `å`、`é` 或部分键盘布局映射在该处的 `@`。作为 Meta 的 `Option` 不再触发 `Option + E` 等重音组合。对应配置项为 [`[client.terminal]`](/zh-cn/docs/reference/configuration/#clientterminal-终端显示) 中的 `macos_option_as_meta`。

Windows 与 Linux 上，`Alt` 始终作为 Meta。

## 相关文档

- [常用设置](/zh-cn/docs/using/preferences/)
- [Workspace、Tab 与 Pane](/zh-cn/docs/using/workspaces/)
- [配置参考](/zh-cn/docs/reference/configuration/)
