---
title: 快速入门
description: Condr 桌面应用与 Headless Server 的安装、首次设置以及第一个 Agent 的运行
---

Condr 用于在统一界面中管理本地与远程设备上的命令行 Agent（例如 Claude Code、Codex）。产品提供桌面应用与 Headless Server 两种形态。

## 桌面应用安装

前往 [下载页](/download/) 获取对应平台的安装包并安装启动。桌面应用内置 Server 并随应用自动启动，无需单独配置后台服务；各平台要求与升级方式见 [安装与升级](/zh-cn/docs/start/install/)。

## 首次设置

仅在本机尚无任何 Workspace 时，首次打开桌面应用会自动弹出 **首次设置**（First-run setup）一次。对话框包含五个步骤，每一步均可跳过：

1. **外观**（Appearance）：选择界面语言、主题、终端配色方案，以及终端和代码的字号，修改立即生效。
2. **Agent**（Agents）：列出本机检测到的 Agent，点击 **安装 Hook**（Install hooks）安装对应 Hook，用于监听状态并在重启后恢复会话；最后一行可发送测试通知，macOS 会在此询问通知权限。
3. **Workspace**（Workspaces）：通过打开项目、克隆仓库或新建目录添加 Workspace，可连续添加多个。
4. **编排**（Orchestration）：安装 [Condr Skill](/zh-cn/docs/using/automation/)，使 Agent 能够通过 `condr` CLI 调度其他 Agent。
5. **手机**（Phone）：获取手机端并与本机配对，详见 [手机端](/zh-cn/docs/using/mobile/)。

关闭后如需再次打开首次设置，可通过起始页底部的 **首次设置**、**搜索**（Search），或在 macOS 的应用菜单中选择 **首次设置**。

## 第一个 Agent

关闭首次设置后，在 Workspace 的终端 Pane 中直接运行 Agent 命令（例如 `claude`）。Agent 运行、完成、出错或等待输入时，侧边栏会实时显示其状态。

## Headless Server

Headless Server 适用于云主机、无图形界面开发机或远程服务器，仅安装 `condr` CLI 与 Server。

- **Linux 与 macOS**：

```sh
curl -fsSL https://condr.dev/install.sh | sh
```

- **Windows**：

```powershell
irm https://condr.dev/install.ps1 | iex
```

安装完成后，重新打开终端窗口以加载环境变量，随后启动 Server：

```sh
condr server start
```

:::note
- Server 在后台持续运行，关闭当前终端不会停止进程。
- 连接该设备的方法见 [远程连接](/zh-cn/docs/using/remote/)。
- 如需在设备重启后自动启动 Server，运行 `condr server autostart on`（详见 [安装与升级](/zh-cn/docs/start/install/)）。
:::

## 后续阅读

- [核心概念](/zh-cn/docs/start/concepts/)：Device、Server、Session、Workspace、Tab、Pane 与 Agent 的层级模型
- [Workspace、Tab 与 Pane](/zh-cn/docs/using/workspaces/)：Workspace 创建、Tab 与 Pane 布局以及独立窗口
- [Worktree 与运行配置](/zh-cn/docs/using/worktrees/)：Managed Worktree 的隔离分支环境与运行配置
- [Agent 集成](/zh-cn/docs/using/agents/)：支持的 Agent 列表、状态来源与 Hook 管理
- [远程连接](/zh-cn/docs/using/remote/)：SSH、Direct 与 Peer-to-peer 远程接入方式
- [Agent 编排](/zh-cn/docs/using/automation/)：通过 `condr` CLI 与 Condr Skill 实现多 Agent 协作
- [CLI 参考](/zh-cn/docs/reference/cli/)：完整子命令与参数说明
- [故障排查](/zh-cn/docs/help/troubleshooting/)：连接中断、状态异常与日志诊断
