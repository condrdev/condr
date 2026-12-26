# Condr

<p align="center">
  <img src="assets/brand/condr.svg" alt="Condr" width="64" />
</p>

<p align="center">
  <b>编程 Agent 的工作台</b>
  <br />
  一个窗口管理本地与远程所有 Agent。随时断开，随时接续。
</p>

<p align="center">
  <a href="README.md">English</a> · 简体中文
</p>

<p align="center">
  <a href="https://github.com/condrdev/condr/releases/latest"><img src="https://img.shields.io/github/v/release/condrdev/condr?label=version&color=brightgreen" alt="最新版本" /></a>
  <a href="https://condr.dev/download/"><img src="https://img.shields.io/badge/platform-macOS%20%C2%B7%20Windows%20%C2%B7%20Linux-blue" alt="支持 macOS、Windows 和 Linux" /></a>
  <a href="https://condr.dev/download/"><img src="https://img.shields.io/badge/supported-iOS%20%C2%B7%20Android-blue" alt="iOS 与 Android 版" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue" alt="Apache 2.0 许可证" /></a>
</p>

<p align="center">
  <img src="assets/screenshots/hero-with-phone.png" alt="Condr 同时连接本地和远程 Server 并排运行 Claude Code 和 Codex，通过手机端随时操控 Agent" />
</p>

Condr 是一个专为多 Agent 协同与终端管理打造的轻量应用。在一个窗口里同时运行 Claude Code、Codex 和任何命令行程序，无论是本地还是远程服务器。

Condr 由两部分组成：

- **Server**：常驻后台的服务端。负责托管所有终端进程与 Agent 状态，哪怕关闭窗口或网络中断，后台任务也不会挂断。
- **Client**：高性能原生桌面应用。作为可随时接入的视图窗口，支持在一处同时连接并管理多台 Server。

## 特性

- **保持运行** — 合上笔记本或断开连接时， Agent 和长任务不再中断，随时重新连入接续上下文。
- **远程管理** — 无需切窗口，在一个界面总览本地与远程所有 Agent。内置 SSH、Direct 和 P2P 免配置穿透直连。
- **Agent 状态** — 侧栏显示每个 Agent 正在做什么。Agent 完成任务时，Condr 会向你发送通知。
- **Agent 驱动** — Agent 也能反向控制 Condr，自动创建窗格、跨窗格任务分发、与其他 Agent 沟通。组建一个 Team，由 Leader 拉入不同厂商的 Agent，在它们之间分派工作。
- **Worktree** — 给每个 Agent 一个独立的 git worktree。Condr 会复制被忽略的文件，在 Agent 启动前运行 setup，删除时一并清理。
- **真实终端** — 基于 Ghostty 终端内核的真实终端，完整保留原生 Shell 生态，还支持跨设备的截图一键粘贴。
- **对话** — 在桌面和手机上以对话界面打开 Agent，沿用你自己的账号与配置：查看回答、工具调用与 diff，点按钮回答权限请求，附带图片和文件，运行中排队发消息。以前的会话可以搜索并继续，Claude Code、Codex 等 Agent 还能在对话与终端间来回切换。
- **极致流畅** — 原生全栈，以 Rust 编写，不使用 Electron。体积小，响应快，Agent 忙碌时界面不卡顿。
- **移动端 App** — 通过手机随时随地管理 Agent，你可以打开任意 Pane 查看或者回复，离开电脑也不耽误。

## 安装

根据你的使用场景选择安装组件：
- **日常开发电脑**：安装 **桌面应用**（已内置 Server，开箱即用）。
- **远程服务器 / 云主机**：安装 **Headless Server**（仅包含命令行工具，无图形界面）。
- **你的手机**：安装 **手机端 App**，并与你的电脑配对。

> [!TIP]
> 请保持客户端（Client）与服务端（Server）版本一致。如需体验最新特性，可下载每天自动构建的 [Nightly](https://github.com/condrdev/condr/releases/tag/nightly) 版本。

### 桌面应用

安装在你使用的电脑上（已内置 Server，无需单独配置）。

从[最新版本](https://github.com/condrdev/condr/releases/latest)下载对应平台的安装包：

| 平台                 | 安装包   |
| -------------------- | -------- |
| Linux x86_64 / arm64 | AppImage |
| macOS Apple Silicon  | `.dmg`   |
| Windows x86_64       | `.exe`   |

### Headless Server

安装在你想远程运行 Agent 的设备上（仅包含 `condr` 命令行工具，无图形界面）。

在终端中运行安装命令：

| 平台                 | 安装命令                                        |
| -------------------- | ----------------------------------------------- |
| Linux x86_64 / arm64 | `curl -fsSL https://condr.dev/install.sh \| sh` |
| macOS Apple Silicon  | `curl -fsSL https://condr.dev/install.sh \| sh` |
| Windows x86_64       | `irm https://condr.dev/install.ps1 \| iex`      |

### 移动端 App （早期预览）

安装在你的手机上，再与每台运行 Condr 的电脑配对：

| 平台             | 安装方式                                                                          |
| ---------------- | --------------------------------------------------------------------------------- |
| iPhone（iOS 26+） | [App Store](https://apps.apple.com/app/condr/id6822124264)                        |
| Android 10+      | 从 [Companion 发布页](https://github.com/condrdev/condr/releases?q=companion)下载 APK |

配对步骤见官方文档站 [手机端](https://condr.dev/zh-cn/docs/using/mobile/)。

## 快速上手

30 秒体验 Condr 的核心工作流：

1. **创建工作区**：打开 Condr，在侧边栏点击 **New Workspace** 选择你的项目文件夹。
2. **启动 Agent**：在终端窗格中运行你常用的命令行 Agent（如 `claude` 或 `codex`）。
3. **开启 Agent 状态监听**：在 **设置 › Agent 集成** 中为已在使用的 Agent 安装 Condr 的 Hook，侧边栏即可实时显示 Agent 的思考、完成与提问授权状态。

**更多使用指南**：访问 [Condr 官方文档站](https://condr.dev/zh-cn/docs/start/getting-started/) 了解远程连接、Agent 自动化协同及快捷键等完整特性。

## 连接远程设备

Condr 支持在单个窗口中跨机器集中管理本地与远程的所有 Agent 任务。将计算任务部署在远程服务器上，可以让 Agent 彻底脱离本地工作站的限制，实现无视重启与断网的不间断运行。

- **SSH**：适用于已配置 OpenSSH 访问权限的远程服务器或云主机，完全复用现有配置。
- **P2P**：适用于双方均处于 NAT 或防火墙之后、无公网 IP 的网络环境，自动打洞直连或加密中继转发。
- **Direct**：适用于具有固定 IP 或可直接访问的局域网服务器，通信全程采用 `Noise_IKpsk2` 端到端加密。

具体设置步骤见官方文档站 [远程连接](https://condr.dev/zh-cn/docs/using/remote/)。

## 开发

构建需要 `crates/condr-ghostty-vt/ghostty.toml` 中 `zig = "…"` 指定的精确版本的 Zig，用于编译 `libghostty-vt`；可用 [mise](https://mise.jdx.dev) 安装，例如 `mise use zig@<version>`。

```bash
git clone https://github.com/condrdev/condr
cd condr
cargo build
cargo run -p condr-gui

cargo fmt --all -- --check
cargo clippy --workspace --all-targets --features condr-gui/test-support -- -D warnings
cargo test --workspace --features condr-gui/test-support
```

## 致谢

Condr 建立在这些项目之上：

- **[GPUI](https://www.gpui.rs)**：Zed 团队的 UI 框架。
- **[GPUI Kit](https://github.com/longbridge/gpui-kit)**：Condr 依赖的组件库。
- **[Ghostty](https://github.com/ghostty-org/ghostty)**：其 `libghostty-vt` 库是终端模拟的核心。

## 许可证

[Apache License 2.0](LICENSE)
