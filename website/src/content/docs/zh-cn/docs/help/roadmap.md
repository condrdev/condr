---
title: 路线图
description: Condr 的近期计划、待定事项、远期计划，以及不在计划内的方向
---

本页列出后续计划开发的功能，排列顺序即为开发顺序，不承诺具体交付日期。如需推动某项进展或提出新需求，可在 [GitHub Issues](https://github.com/condrdev/condr/issues) 中说明具体使用场景。

## 近期计划

### 端口探测

Agent 在 Workspace 中启动开发服务器后，Condr 会在对应 Pane 与 **Forward Ports** 页面列出其监听的端口。对于远程设备，点击端口即可转发至本机。

### GitHub 集成

Workspace 将展示当前分支关联的 GitHub PR、PR 状态与 CI 检查结果，点击可在浏览器中打开。支持输入 PR 编号或链接，将该 PR 检出为独立的 Managed Worktree。PR 合并后，Condr 提示清理对应的 Worktree，不自动删除。

创建、合并与评审 PR 仍交由 Agent 与 `gh` 处理。

### WSL 发行版设备

在 Windows 上，WSL 2 发行版可作为独立设备连接，其中运行的 Agent 可被识别并上报状态，Git 也在 Linux 一侧照常运行。**连接远程设备**（Connect Remote Device）会列出本机已安装的发行版。

## 待定事项

以下事项已纳入考量，需更多实际使用场景支撑后才会正式排期。相关工作流细节可在 Issue 中补充。

- **从 Diff Pane 打开外部编辑器**：支持在 Diff Pane 中直接调用外部编辑器打开当前文件。
- **图形界面启动 Agent**：列出设备上已安装的 Agent，点击即可在 Pane 中启动。
- **定时执行**：按预设时间启动 Agent，或定时向运行中的 Agent 发送提示词。

## 远期计划

以下方向已在规划中，排在上述所有事项之后，满足对应前置条件后才会启动。

| 事项 | 启动条件 |
| :--- | :--- |
| 多人协作与权限管理 | 出现多人共用同一 Server 的实际需求 |
| 编辑器 | 审查改动时经常需要直接修改代码，而远程设备上的文件无法通过 **在 … 中打开**（Open in）在本机编辑器中打开 |
| 内置浏览器 | 查看转发端口时在系统浏览器与 Condr 之间切换仍是常见不便 |

## 不在计划内

- **Web 客户端**：Condr 仅提供原生桌面客户端，不将界面移植到浏览器。离开电脑时的使用场景由 Peer-to-peer 连接与手机端满足。
- **自建对话循环**：Condr 专注于编排原生 Agent CLI，不重写其对话与工具循环，也不绑定特定模型供应商。[对话](/zh-cn/docs/using/chats/)是同一个 CLI 的另一种界面。语音交互由各 CLI 自行处理。
- **自定义 Agent**：Condr 仅集成官方支持的 Agent CLI，不提供通过配置文件或插件接入其他 CLI 的方式。每种 CLI 的状态依赖专门编写并实测过的 Hook 集成。如需支持新的 CLI，可提交 Issue 或 PR。
