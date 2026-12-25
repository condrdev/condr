---
title: 设计目标与适用场景
description: Condr 的适用场景、核心设计目标、与终端复用器的功能对照以及不适用场景
---

Condr 是面向多命令行 Agent 协作的原生桌面与跨设备工作台，由后台 Server 托管终端进程并在客户端统一呈现状态、布局与代码变更。

## 适用场景

- **多 Agent 并行**：在同一窗口的多个 Workspace、Tab 与 Pane 中同时运行多个命令行 Agent，配合 Managed Worktree 隔离分支，并在侧边栏集中查看各 Agent 的完成与等待状态。
- **多设备分布**：Agent 分布在本机与远程机器（云主机、GPU 开发机或内网服务器）时，在同一界面中统一管理各设备上的终端、文件与变更。
- **离开电脑后的查看与回复**：通过手机端接收 Agent 完成、失败或需要确认的推送通知，离开电脑后仍可在手机上查看终端输出并输入回复。

## 设计目标

- **Server 持有的终端进程**：Server 持有所有终端进程、Agent 状态与 Session 快照，窗口只是视图。每台计算机运行一个后台 Server（`condr server`），桌面应用（`condr-gui`）、命令行工具与手机端均作为客户端接入；关闭窗口不会停止后台进程，断网重连后恢复画面；多个客户端可同时连接同一 Server 并保持各自独立的视图。
- **官方 CLI 的直接运行**：Condr 直接运行官方 CLI，不重写对话循环，也不代发模型 API 请求。Claude Code、Codex、OpenCode 等官方 CLI 作为原生子进程运行，可以在终端中使用，也可以通过 CLI 自身提供的结构化协议以[对话](/zh-cn/docs/using/chats/)方式使用，保留各工具自身的本地配置、上下文管理、权限提示与工具生态。
- **基于上报的 Agent 状态**：状态只来自 Agent 自身的上报，不对终端输出做正则表达式匹配或屏幕文本解析。Agent 的状态与等待原因仅来自 CLI 通过 Program Status Protocol（OSC 7501）、官方生命周期 Hook（OSC 777）或对话中的结构化协议的上报；未收到上报时显示为 Unknown。
- **原生界面**：Condr 使用 Rust 与 GPUI 编写桌面界面，终端内核为 Ghostty 的 `libghostty-vt`。应用不依赖 Electron 与 WebView。
- **连接方式与隐私**：远程连接支持 SSH、Direct（基于 TCP 的 Noise 协议双向加密认证）与 Peer-to-peer 三种方式。Peer-to-peer 在两端均位于 NAT 之后时无需公网 IP 与端口映射。Condr 不需要注册账号，也不收集遥测数据。

## 与终端复用器的功能对照

下表列出 Condr 与常见终端复用器组合（SSH + tmux）的功能对应情况：

| 功能 | SSH + tmux | Condr |
| :--- | :--- | :--- |
| 后台保持运行 | 有 | 有 |
| Agent 状态 | 无 | 有（通过 Program Status Protocol 或 Hook 上报，含等待原因与通知） |
| 多设备汇总 | 需另行配置 | 有（同一侧边栏汇总本机与远程设备、Workspace 与 Agent） |
| NAT 穿透 | 需另行配置 | 有（内置 Peer-to-peer 连接） |
| 变更审查 | 无 | 有（内置 Diff Pane、Preview Pane、Git 历史与 Git Graph） |
| 手机端 | 需另行配置 | 有（iOS 与 Android 客户端，支持推送通知与终端交互） |

## 不适用的场景

以下需求目前不适合使用 Condr，相关方向的状态见 [路线图](/zh-cn/docs/help/roadmap/)：

- **Web 客户端**：需要浏览器客户端时，Condr 仅提供原生桌面应用与手机端，不提供 Web 界面。
- **直接与模型对话**：对话是已安装的 Agent CLI 的一种界面，登录与模型均由 CLI 提供，Condr 自身不调用模型 API。
- **内置浏览器**：需要内置浏览器时，该功能目前仅列于远期计划，当前版本不提供。

## 相关文档

- [快速入门](/zh-cn/docs/start/getting-started/)：桌面应用与 Headless Server 的安装以及首次设置
- [核心概念](/zh-cn/docs/start/concepts/)：Device、Server、Session、Workspace、Tab、Pane 与 Agent 的层级模型
- [远程连接](/zh-cn/docs/using/remote/)：SSH、Direct 与 Peer-to-peer 连接配置
