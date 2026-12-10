---
title: 快捷键速查
description: Condr 在 macOS、Windows 与 Linux 平台的全量按键映射，如何修改窗口级快捷键、让 Option 作为 Meta，以及终端复制粘贴、滚动与鼠标交互行为规范。
---

Condr 的快捷键分为两层逻辑：
* **窗口级快捷键**：用于调度 Window、Workspace、Tab 与 Pane。由客户端直接拦截消费，不向终端前台进程透传。下表列出的是默认按键，可以[自行修改](#修改快捷键)。
* **终端级快捷键**：覆盖文本/媒体剪贴板、缓冲区滚动及鼠标交互，仅在当前终端 Pane 处于聚焦状态时生效。

未在本页声明的按键组合将全部透传至当前 Pane 内运行的子进程。

> **macOS 平台说明**：默认情况下 `Option` 键输入特殊字符（如 `Option + S` 输出 `ß`），与 Terminal.app、iTerm2 一致。要在 Shell 中按单词移动（如 `Option + B`、`Option + F`），请开启 [Option 作为 Meta](#option-作为-meta)。

---

## 窗口与侧边栏

| 操作 | macOS | Windows / Linux |
| :--- | :--- | :--- |
| 打开设置 | `Cmd + ,` | `Ctrl + ,` |
| 关闭设置 | `Esc` | `Esc` |
| 切换左侧栏显示状态 | `Cmd + B` | `Ctrl + Shift + B` |
| 切换右侧栏（打开上次显示的视图） | `Cmd + Option + B` | `Ctrl + Alt + B` |

* **Tasks 模式**、**New Task** 和 **打开 Git Graph** 没有默认快捷键，可以在搜索里找到，或者用 `toggle-tasks`、`new-task` 和 `open-git-graph` [自己绑一个](#修改快捷键)。

---

## 后退与前进

| 操作 | macOS | Windows / Linux |
| :--- | :--- | :--- |
| 后退 | 鼠标后退键 | 鼠标后退键 |
| 前进 | 鼠标前进键 | 鼠标前进键 |

* **范围**：每个窗口记住它显示过的 Workspace、Tab 和 Pane，以及设置、Tasks、Forward Ports 和 Experts 页面，最多 50 处，Condr 退出后清空。后退回到上一处；前进再走回来，直到你去了新的地方。
* **Tab 内部**：点另一个 Pane 或用快捷键移动焦点，只更新你在这个 Tab 里的位置，不单独算一步。从侧栏、搜索或通知跳到某个 Agent 算一步，即使它就在当前 Tab 里。
* **已经不在的位置**：关掉的 Tab 或 Workspace、未连接的设备，或者已经拆到单独窗口的 Tab，会被跳过。Pane 关掉了但 Tab 还在，就回到那个 Tab。
* **终端收不到**：Pane 里的程序即使开了鼠标上报，也收不到这两个键。
* **macOS 触控板**：在 **系统设置 > 触控板 > 更多手势 > 在页面之间轻扫** 里选 **用三指轻扫** 或 **用两指或三指轻扫** 后，三指在页面之间轻扫也能后退和前进。不支持两指轻扫。
* **快捷键**：**后退** 和 **前进** 没有默认快捷键，可以在搜索里找到，或者用 `go-back` 和 `go-forward` [自己绑一个](#修改快捷键)。

---

## 搜索

| 操作 | macOS | Windows / Linux |
| :--- | :--- | :--- |
| 打开搜索 | 连按两次 `Shift` | 连按两次 `Shift` |
| 打开到操作（Actions）页 | `Cmd + Shift + P` | `Ctrl + Shift + P` |
| 打开到前往（Go to）页 | `Cmd + P` | `Ctrl + Shift + K` |
| 下一页 / 上一页 | `Tab` / `Shift + Tab` | `Tab` / `Shift + Tab` |
| 执行选中的行 | `Enter` | `Enter` |
| 关闭 | `Esc` 或打开它的按键 | `Esc` 或打开它的按键 |

* **三页**：**全部**（All）列出匹配的地点和动作，各最多五条；**操作**（Actions）列出全部窗口动作及其快捷键，在当前窗口无法执行的显示为灰色；**前往**（Go to）列出每个已连接的设备及其 Workspace、Tab 和 Agent，需要你处理的 Agent 排在最前。
* **匹配**：按顺序输入名字里的字母即可，不必连续；用空格分开的几个词都要匹配。只搜名字，不搜终端输出和文件内容。
* **连按两次 `Shift`**：一秒内按下并松开 `Shift` 两次，中间不按别的键。它不能修改，另外两个可以。
* 左侧栏顶部的 **搜索** 行也能打开它，侧栏折叠时是最上面的放大镜图标。

---

## Workspace

| 操作 | macOS | Windows / Linux |
| :--- | :--- | :--- |
| 切换至上一个 Workspace | `Cmd + Shift + ↑` | `Ctrl + Shift + ↑` |
| 切换至下一个 Workspace | `Cmd + Shift + ↓` | `Ctrl + Shift + ↓` |

* **轮转逻辑**：遵循侧边栏顺序，跨设备遍历所有 Workspace，到达边界后自动循环。
* **初始行为**：当前未显示任何 Workspace 时，`↓` 跳到首个 Workspace，`↑` 跳到最后一个。

---

## Agent

| 操作 | macOS | Windows / Linux |
| :--- | :--- | :--- |
| 切换至上一个 Agent | `Cmd + [` | `Alt + [` |
| 切换至下一个 Agent | `Cmd + ]` | `Alt + ]` |

* **轮转逻辑**：遵循侧栏 Agent 分段显示的顺序（由标题上的按钮决定分组和排序），跨设备遍历，到达边界后自动循环。在 Tasks 模式里按卡片的顺序（一列一列，限于当前范围），Agent 的终端在卡片旁边打开。
* **初始行为**：当前聚焦的 Pane 没有运行 Agent 时，下一个跳到第一个 Agent，上一个跳到最后一个。
* 在 Windows 和 Linux 上，终端里的程序将收不到 `Alt + [`；如有需要，可以[改绑](#修改快捷键)这两个快捷键。

---

## Tab

| 操作 | macOS | Windows / Linux |
| :--- | :--- | :--- |
| 新建 Tab | `Cmd + T` | `Ctrl + Shift + T` |
| 切换至下一个 Tab | `Cmd + }` 或 `Ctrl + Tab` | `Ctrl + Tab` |
| 切换至上一个 Tab | `Cmd + {` 或 `Ctrl + Shift + Tab` | `Ctrl + Shift + Tab` |
| 直达指定 Tab（1~9） | `Cmd + 1` ~ `Cmd + 9` | `Alt + 1` ~ `Alt + 9` |

* **物理按键**：`Cmd + }` / `Cmd + {` 对应 `Cmd + Shift + ]` / `Cmd + Shift + [`。
* **轮转逻辑**：Tab 切换到达边界后自动循环。

---

## Git Graph

[Git Graph](/zh-cn/docs/using/changes/#一次看全部分支-git-graph) Pane 获得键盘焦点时可用，和 IntelliJ IDEA 的 Git 日志一致。

| 操作 | macOS | Windows / Linux |
| :--- | :--- | :--- |
| 在提交间移动 | `↑` / `↓` | `↑` / `↓` |
| 跳到父提交 / 子提交 | `→` / `←` | `→` / `←` |
| 跳到文本过滤框 | `Cmd + L` | `Ctrl + L` |
| 打开选中文件的 diff | `Cmd + D` | `Ctrl + D` |
| 复制选中提交的 ID | `Cmd + C` | `Ctrl + C` |

* **双击**分支只看它的提交，双击文件打开它的 diff。
* **右键点击**提交、分支或文件，可以复制或打开相关内容。

---

## Pane 分屏与调度

| 操作 | macOS | Windows / Linux |
| :--- | :--- | :--- |
| 在 Pane 的历史中查找 | `Cmd + F` | `Ctrl + Shift + F` |
| 水平拆分（向右新建） | `Cmd + D` | `Alt + Shift + =` |
| 垂直拆分（向下新建） | `Cmd + Shift + D` | `Alt + Shift + -` |
| 关闭当前 Pane | `Cmd + W` | `Ctrl + Shift + W` |
| 最大化 / 还原焦点 Pane | `Cmd + Shift + Enter` | `Alt + Shift + Enter` |
| 切换焦点方向 | `Cmd + Option + 方向键` | `Alt + 方向键` |
| 调整分屏占比 | `Cmd + Ctrl + 方向键` | `Alt + Shift + 方向键` |

* **微调步进**：快捷键每次调整分屏占比 5%。
* **拖拽调度**：
  * **交换位置**：拖拽 Pane 标题栏并释放于目标中央。
  * **拆分并置**：拖拽至目标边缘，将目标 Pane 朝对应方向拆分并嵌入。

---

## 终端：文本复制与粘贴

| 操作 | macOS | Windows | Linux |
| :--- | :--- | :--- | :--- |
| 复制选区 | `Cmd + C` | `Ctrl + C` / `Ctrl + Shift + C` | `Ctrl + Shift + C` |
| 粘贴文本 | `Cmd + V` | `Ctrl + Shift + V` / `Ctrl + V` | `Ctrl + Shift + V` |
| 复制选区（通用） | `Ctrl + Insert` | `Ctrl + Insert` | `Ctrl + Insert` |
| 粘贴文本（通用） | `Shift + Insert` | `Shift + Insert` | `Shift + Insert` |

### 按键透传机制

* **选区生命周期**：复制动作触发后自动清空当前选中高亮。
* **复制提示**：经过 Condr 的复制会显示“已复制到剪贴板”（Copied to clipboard）。来源可以是 Condr 自己的选区，也可以是程序（如 Claude Code）复制的内容。程序自行调用系统剪贴板的复制不经过 Condr，不会有提示；例如 Codex 会复制到它所在机器的剪贴板，在远程 Device 上请改用 `Shift + 拖动` 让 Condr 来复制。
* **macOS 无选区时的 `Cmd + C`**：按键会交给前台程序。支持的程序（如 Claude Code）会复制自己的选区，Shell 等其他程序收不到任何输入。在 Windows Device 上，只要 Condr 已识别出 Pane 里的 Claude Code，`Cmd + C` 同样会送达它。
* **Windows 平台的冲突处理**：
  * 无选区时按 `Ctrl + C`，按键透传至前台应用，通常用于中断当前命令。
  * `Ctrl + V` 始终由 Condr 拦截并执行粘贴，不向子进程发送原始按键。
* **Linux 平台**：`Ctrl + C` 与 `Ctrl + V` 透传至当前子进程。唯一的例外是在远程 Pane 中、剪贴板里有图片时按 `Ctrl + V`，这时会发送图片（见下文）；macOS 也是如此。

---

## 终端：远程设备图片投递

| 操作 | macOS | Windows | Linux |
| :--- | :--- | :--- | :--- |
| 粘贴剪贴板图片 | `Ctrl + V` | `Alt + V` | `Ctrl + V` |

* **投递逻辑**：仅针对运行在远程设备的 Pane 生效。Condr 会将本地剪贴板图片异步上传至该设备的临时目录，并将远程绝对路径自动回填至命令行光标处，供 CLI Agent 等程序读取。
* **按键**：由 GUI 所在的平台决定，与远程 Device 的系统无关。Windows 上的 GUI 连接 Mac 时按 `Alt + V`，Mac 上的 GUI 连接 Windows 时按 `Ctrl + V`。它就是在这个平台上给本机 Agent 粘贴图片的按键：Windows 上 `Ctrl + V` 用来粘贴文字，所以 Claude Code 在 Windows 上也用 `Alt + V`。
* **回退行为**：若剪贴板无图像资产，或当前 Pane 位于本机设备，该按键直接透传至前台程序。
* **配额与生命周期**：
  * 单张图片最大支持 **16 MiB**。
  * 远程暂存文件在当前客户端断开连接或远程 Server 进程终止时自动销毁。

---

## 终端：滚动与缓冲区浏览

| 操作 | macOS | Windows / Linux |
| :--- | :--- | :--- |
| 缓冲区向上翻页 | `Shift + PageUp` | `Shift + PageUp` |
| 缓冲区向下翻页 | `Shift + PageDown` | `Shift + PageDown` |
| 跳到上一个 / 下一个 Shell 提示符 | `Cmd + ↑` / `Cmd + ↓` | `Ctrl + ↑` / `Ctrl + ↓` |
| 逐行滚动 | 鼠标滚轮 | 鼠标滚轮 |

* **滚动条**：滚进历史内容、正在查找，或鼠标移到 Pane 右边缘时，右侧出现滚动条，拖动即可在历史中移动。
* **查找**：`Cmd + F`（Windows 和 Linux 上是 `Ctrl + Shift + F`）在整个历史中查找，详见[在终端中查找](/zh-cn/docs/using/workspaces/#在终端中查找)。
* **自动沉底**：浏览历史缓冲区时，向终端输入任意按键均会立即复位滚动条至最新行。
* **提示符跳转**：仅在 Shell 停在提示符时生效，需要开启 [Shell 集成](/zh-cn/docs/using/preferences/#shell-集成)。其他情况下（例如在 vim 里）按键照常交给程序。
* **Alt Screen 模式（vim / less 等）**：`Shift + PageUp / PageDown` 透传至 TUI 程序内部处理；鼠标滚轮将自动转义为 `↑` / `↓` 方向键事件分发。
* **鼠标报告模式（Mouse Reporting）**：前台程序显式开启鼠标追踪时，滚轮事件由其内部事件循环接管。

---

## 终端：鼠标交互

| 操作 | macOS | Windows / Linux |
| :--- | :--- | :--- |
| 访问 URL 链接 | `Cmd + 点击` | `Ctrl + 点击` |
| 强制选择文本（程序接管鼠标时） | `Shift + 拖动` | `Shift + 拖动` |

---

## 修改快捷键

上面 Window、搜索、Workspace、Agent、Tab 与 Pane 各表中的快捷键都可以改绑或删除，连按两次 `Shift` 除外。没有默认按键的动作，如关闭 Tab、重命名 Workspace 或交换 Pane，也可以绑定按键。终端自身的按键（复制粘贴、图片投递、跳转 prompt 与鼠标）保持不变。

* **在设置（Settings）中**：打开 **快捷键**（Shortcuts），点击动作旁的 **+** 后按下新按键，按 `Esc` 取消。**×** 删除一个按键，重置按钮恢复默认。修改立即生效。
* **在 `config.toml` 中**：[`[client.keybindings]`](/zh-cn/docs/reference/configuration/#clientkeybindings-窗口快捷键) 列出了每个动作的名称。手动编辑后需重启 Condr。
* **规则**：
  * 快捷键必须带 `Cmd`、`Ctrl` 或 `Option`（Windows 和 Linux 上为 `Ctrl` 或 `Alt`），F 键除外：其余按键都留给打字。
  * 一个按键只属于一个动作。把它分给另一个动作时，会从原动作上拿走。
  * macOS 上 `Cmd + Q`、`Cmd + H`、`Cmd + Option + H`、`Cmd + M` 与 `Cmd + Ctrl + F` 属于系统，不能占用。
  * 每个快捷键只能是一个按键组合，不支持 tmux 前缀键那样的按键序列。
  * 快捷键会先于终端被 Condr 拦截，即使是程序需要的按键（如 `Ctrl + C`）也一样。
  * Condr 无法使用的按键会被忽略，原因显示在快捷键（Shortcuts）页对应动作的下方。

---

## Option 作为 Meta

**仅限 macOS。** 在 **设置 > 快捷键 > 将 Option 用作 Meta 键**（Settings > Shortcuts > Option as Meta）中，选择哪个 `Option` 键向终端发送 Meta（`Esc` 后跟该键），而不是输入字符：**左 Option**（Left Option）、**右 Option**（Right Option）或 **两侧**（Both）。只设置一侧时，按这一侧的 `Option + B` 可以在 Shell 中后退一个单词，另一侧的 `Option` 仍然输入 `å`、`é`，或某些键盘布局放在那里的 `@`。作为 Meta 的 `Option` 也不会再触发 `Option + E` 这类重音组合。对应配置项是 [`[client.terminal]`](/zh-cn/docs/reference/configuration/#clientterminal-终端显示) 中的 `macos_option_as_meta`。

Windows 与 Linux 上，`Alt` 始终就是 Meta。

---

## 延伸阅读

* [快捷键与偏好设置](/zh-cn/docs/using/preferences/)：常用快捷键与外部编辑器绑定
* [Workspace、Tab 与 Pane](/zh-cn/docs/using/workspaces/)：分屏布局与多任务工作流管理
* [配置与设置](/zh-cn/docs/reference/configuration/)：设置界面参数及 `config.toml` 配置规范
