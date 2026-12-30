---
title: Agent 集成
description: 支持的 Agent 级别、状态来源与 Hook 管理、Agent 状态定义及附加配置
---

Condr 识别并监控终端或[对话](/zh-cn/docs/using/chats/)中命令行 Agent 的运行状态，将完成、阻塞与错误状态汇总到侧边栏与系统通知。

## 支持级别

Condr 仅对官方提供集成的 Agent 提供支持，按其在终端中的状态上报方式分为三个级别。尚未收录的命令行工具可通过 [Issue](https://github.com/condrdev/condr/issues) 或 PR 提出。

| 级别 | 状态来源 | 会话恢复 | `agent wait` | Agent 列表 |
| :--- | :--- | :--- | :--- | :--- |
| 完整支持 | Program Status Protocol（OSC 7501）或 Hook（OSC 777）；能区分子 Agent 与主 Agent | 支持（安装 Hook 后） | 支持 | Claude Code、Codex、OpenCode、Pi、Oh My Pi、Antigravity CLI、Grok Build、Cursor CLI、GitHub Copilot CLI、Qwen Code、Kilo Code、CodeBuddy Code、Mistral Vibe、Qoder CLI、Qoder CLI CN、MiMo Code |
| 经自身上报完整支持 | 仅 Program Status Protocol（OSC 7501）；Hook 仅记录会话 ID | 支持（安装 Hook 后） | 支持 | Kimi Code（2.4 及以上版本）、MiniMax Code（0.7.8 及以上版本） |
| 仅识别 | 仅进程识别，不安装 Hook；除非 Agent 自行通过 Program Status Protocol 上报，否则显示为 Unknown | 不支持 | 不支持 | Goose |

各级别的例外情况如下：

- **Cursor CLI 与 Antigravity CLI**：Hook 缺少权限弹框事件，等待授权时不会显示为 Blocked；Antigravity CLI 主动提问等待回复时仍会正常显示为 Blocked。
- **Kimi Code**：Hook 无法区分子 Agent 与主 Agent 的轮次，因此 Condr 仅依据 OSC 7501 上报显示状态，安装 Hook 仅用于记录会话 ID。在 Agent 上报之前，或其上报无法到达 Condr 时（例如较旧版本），状态显示为 Unknown。
- **MiniMax Code**：Hook 不报告中断或失败的轮次，因此 Condr 仅依据 OSC 7501 上报显示状态，安装 Hook 仅用于在发送消息时记录会话 ID。MiniMax Code 只在 `~/.minimax/hooks.json` 的 `enabled` 为 `true` 时运行其中的 Hook；安装时该文件若未启用，Condr 会将其启用，并把其中原有的 Hook 逐条设为停用，它们仍不会运行。取消它的提问后，MiniMax Code 会一直上报 Working，直到下一条消息。
- **Goose**：运行时侧边栏显示图标，退出后消失，支持通过 `condr agent start` 启动与不带 `--wait` 的 `condr agent prompt`；执行 `condr agent wait` 与 `condr agent prompt --wait` 会直接返回 `agent_reports_no_state` 错误而不等待超时。Goose 的 Hook 为子 Agent 开启会话的方式与主 Agent 相同，无法区分；它可通过 Program Status Protocol 自行上报状态，Condr 会据此显示。

## 状态来源与 Hook

Condr 不通过屏幕文本正则匹配推断状态，只采信 Agent 自身的上报。

- **Program Status Protocol 与 Hook 的分工**：支持终端 [Program Status Protocol](https://www.superlogical.com/rex/docs/build/program-status)（OSC 7501）的 Agent 可直接向 Condr 终端上报状态，无需额外安装。Hook 仍用于记录 Server 重启后恢复会话所需的会话 ID，并负责其余 Agent 的状态上报。
- **支持 Program Status Protocol 的版本**：Claude Code 2.1.295、Codex 0.163、OpenCode 2.2（1.x 系列除外）、Pi 1.1、Oh My Pi 18.8.7、Antigravity CLI 1.4、Grok Build 1.0.52、GitHub Copilot CLI 1.0.107、Kimi Code 2.4、Qwen Code 0.26.9、Goose 1.56、MiniMax Code 0.6.12、Mistral Vibe 3.0（仅 Linux 与 macOS）、Qoder CLI 与 Qoder CLI CN 1.1.82 及更新版本。**设置 › Agent 集成** 以 **OSC 7501** 标签标示这些 Agent，标签不检查已安装的版本。
- **图形界面管理**：前往 **设置 › Agent 集成**（Settings › Agent integrations）安装、更新或卸载 Hook。**已检测到**（Found）与 **未检测到**（Not found）表示 Agent 本身是否位于 Server 的 `PATH` 中，按钮仅作用于其 Hook。安装 Hook 不会安装 Agent；**安装说明**（Install guide）打开其官方安装页面。
- **命令行管理**：运行 `condr agent hooks install <agent>` 安装（例如 `condr agent hooks install claude`），运行 `condr agent hooks status <agent>` 查看状态，运行 `condr agent hooks uninstall <agent>` 卸载。

对话中的 Agent 通过其结构化协议上报状态，因此对话不需要安装 Hook。

## Agent 状态

Agent 上报状态后，侧边栏会显示各 Pane 中 Agent 的实时状态：

| 状态 | 说明 |
| :--- | :--- |
| Working | 正在处理工作（推理思考、生成文本或调用工具）。 |
| Blocked | 阻塞状态，等待用户输入、授权或登录；在 Needs you 中列出，并显示等待原因。 |
| Error | 本轮失败，Agent 已停止；在 Needs you 中列出，并显示原因。 |
| Done | 完成且尚未查看的一轮工作；打开其 Pane，或 Agent 检测到用户返回后，显示为 Idle。 |
| Idle | 空闲状态，当前轮次结束，等待新指令。 |
| Unknown | 原生 Shell 会话，或尚未上报状态的 Agent。 |
| Bell | 终端发出响铃提醒，显示优先级高于常规生命周期状态。 |

:::tip
处于后台的 Agent 完成、失败或进入 Blocked 时，Condr 会发送系统通知，点击通知可定位至对应 Pane。
:::

## PATH 与可用 Agent

在 Condr 中运行 Agent 前，需确认 Server 能够找到对应的命令行程序：

- **检查可用 Agent**：运行 `condr agent available`，列出当前在环境变量 `PATH` 中找到的所有支持的 Agent。
- **PATH 继承机制**：Server 启动时继承系统 `PATH`，不读取 Shell 配置文件（如 `.zshrc`）中的别名（alias）或自定义路径。
- **未检测到命令的处理**：将 Agent 安装到系统全局 `PATH`（例如 `/usr/local/bin`），或在终端中运行 `condr server restart` 重启 Server。

## 各 Agent 的附加步骤

- **Codex**：完成 Hook 安装后，在 Codex 内部运行 `/hooks` 命令并确认信任。
- **Antigravity CLI**：安装后需在其设置中启用 Condr 插件。
- **Pi 与 Oh My Pi**：使用多个 Profile 时，每个 Profile 均需单独安装一次 Hook。
