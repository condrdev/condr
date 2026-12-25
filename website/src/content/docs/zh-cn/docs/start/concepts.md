---
title: 核心概念
description: Condr 的实体分层模型、Session 快照机制与多客户端协作规则
---

Condr 在终端或对话中运行各厂商原生的 Agent CLI，由 Server 统一托管进程、Agent 状态与布局，客户端窗口负责呈现视图与交互。

## 设计原则

- **官方 CLI**：Condr 不接管对话循环。Claude Code、Codex 等 Agent 作为原生子进程运行，可以在 PTY 中使用，也可以通过 CLI 自身提供的结构化协议以[对话](/zh-cn/docs/using/chats/)方式使用，保留各自的配置、上下文管理与工具链。
- **运行时与视图分离**：Server（`condr server`）持有终端进程、Agent 状态与 Session 快照，桌面应用（`condr-gui`）与命令行工具（`condr`）均作为客户端接入。关闭窗口不会停止后台进程，多个客户端可同时连接同一 Server。
- **基于上报的状态识别**：Condr 不解析屏幕文本。Agent 状态仅来自 CLI 自身通过终端输出的 Program Status Protocol（OSC 7501）、官方生命周期 Hook（OSC 777），或对话中的结构化协议。

## 实体层级模型

Condr 的资源按以下层级组织：

```text
Device（计算机或虚拟机，持有唯一的 Ed25519 密钥）
└── Server（单机唯一的后台服务 condr server，管理运行时）
    └── Session（Server 维护的 Workspace 与布局快照）
        ├── Workspace 1（绑定根目录，例如 ~/code/my-app）
        │   ├── Tab 1（包含终端 Pane 与 Diff Pane）
        │   └── Tab 2 Preview（Preview Pane，用于浏览和编辑文件）
        │
        └── Workspace 2（Managed Worktree，基于 Git Worktree 的独立分支检出）
            └── Tab 1
                └── Pane 1（运行另一项工作的 Agent）
```

| 实体 | 职责与生命周期 |
| :--- | :--- |
| Device 与 Server | 每台运行 Condr 的计算机对应一个设备（Device），持有唯一的设备密钥；单机运行一个 Server（`condr server`），关闭客户端不会停止 Server，除非已将桌面应用设为[退出时停止](/zh-cn/docs/start/install/#退出时停止)。 |
| Session | Server 维护的布局结构，包含 Workspace、Tab、Pane 与焦点状态；布局变化写入 Session 快照，重启 Server 后恢复结构与 Agent 会话引用。 |
| Workspace | 项目容器，绑定唯一的绝对路径根目录；关闭 Workspace 会停止其中的终端，不删除磁盘文件或 Git Worktree。 |
| Managed Worktree | 由 Condr 创建并与所属仓库关联的独立 Git Worktree，作为独立的 Workspace 打开。 |
| Tab | Workspace 内的页面容器，按当前顺序从 `1` 开始编号，可自定义名称。 |
| Pane | Tab 中的布局节点，分为终端 Pane、对话与查看器 Pane（Diff Pane、Preview Pane、Git Graph）；终端基于 Ghostty 的 `libghostty-vt`。 |
| 对话（Chat） | 单个 Agent 的对话界面，由 Condr 通过 CLI 的结构化协议启动。会话保存在 CLI 自身的记录中，可以切换到终端或切换回来。 |
| Agent | 运行在终端 Pane 内或对话背后的受识别命令行程序，自行上报状态。 |
| 客户端 | 连接到 Server 的桌面应用（`condr-gui`）、命令行工具（`condr`）或手机端，不持有终端进程。 |

## Session 快照与重启恢复

Session 与 Agent 会话属于不同层级：

- **Session**：由 Server 维护的 Workspace、Tab 与 Pane 结构。
- **Agent 会话**：由原生 Agent CLI 自行存储在磁盘中的对话记录，通过该 CLI 的会话 ID 标识。

Session 快照的保存范围如下：

- **保存的内容**：Workspace 树形结构、Tab 与 Pane 的拆分布局、工作目录以及正在运行的 Agent 与对话的原生会话 ID。
- **不保存的内容**：终端历史输出、进程内存状态以及 Agent 对话内容（后者仍由原生 CLI 持有）。

重启 Server 后，Condr 会重建布局与工作目录，并对支持恢复的 Agent 自动执行恢复命令以重新接入原会话。对话从 CLI 的记录中重新载入会话内容。

## Managed Worktree

多个 Agent 同时修改同一目录容易互相覆盖改动。Managed Worktree 是 Condr 为仓库创建的独立 Git Worktree 检出，默认位于仓库旁的 `<repo>.worktrees/<branch>` 目录，并作为独立 Workspace 显示在仓库下方。

移除 Managed Worktree 前，对话框会列出将被删除的文件夹、未提交或未跟踪的改动以及对应分支。未提交的改动仅在用户确认后删除，分支仅在勾选时删除，仓库配置的 teardown 会在移除前执行。详见 [Worktree 与运行配置](/zh-cn/docs/using/worktrees/)。

## 客户端与视图

- **独立视图**：每个客户端各自记录当前展示的 Workspace 与 Tab，该信息不写入 Session 或 Session 快照。多个客户端同时连接同一 Server 时，切换视图互不影响。
- **同时操作**：每个已连接的客户端均可以直接输入、滚动、选择文本与调整布局，不会互相锁定。
- **终端尺寸**：同一终端 Pane 在多端共享统一尺寸，并自动适配最近获得焦点的窗口。其余窗口默认从左上角对齐显示，获得焦点后按当前窗口尺寸重新调整。

## Agent 状态

Agent 状态包含 Unknown、Idle、Working、Blocked、Done、Error 与 Bell，各状态的含义与配置方法见 [Agent 状态](/zh-cn/docs/using/agents/#agent-状态)。

## 相关文档

- [Workspace、Tab 与 Pane](/zh-cn/docs/using/workspaces/)：Workspace 创建、Tab 与 Pane 布局、独立窗口
- [Worktree 与运行配置](/zh-cn/docs/using/worktrees/)：Managed Worktree 的创建、环境准备、移除与运行配置
- [对话](/zh-cn/docs/using/chats/)：用对话界面使用 Agent
- [Agent 集成](/zh-cn/docs/using/agents/)：支持的 Agent 列表、支持级别、状态来源与 Hook
- [变更与文件](/zh-cn/docs/using/changes/)：Diff Pane、Preview Pane 与 Git Graph
- [远程连接](/zh-cn/docs/using/remote/)：SSH、Direct 与 Peer-to-peer 连接方式
