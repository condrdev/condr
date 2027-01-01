---
title: 架构
description: Condr 的进程模型、Crate 划分、终端渲染与协议机制、持久化文件与代码入口
---

Condr 将运行时与图形界面拆分为两个进程。Server 托管终端、Agent 与 Session，窗口仅是连接到 Server 的客户端。本页面向计划阅读或修改 Condr 代码的开发者。

## 进程模型

- **每台机器一个 Server**：Server 始终监听本机私有 socket（Windows 上为命名管道）。配置 `[server] listen` 后，Server 额外监听一个 TCP 端口接受 Direct 连接；启用 Peer-to-peer 后，同时接受 Peer-to-peer 连接。所有入口访问同一个 Session。
- **Server 与 CLI 共用二进制**：`condr server …` 管理 Server，其余子命令均作为客户端连接 Server。
- **独立的窗口客户端**：`condr-gui` 启动时优先检测本机 Server。未检测到响应时，通过小型 Supervisor 进程在后台启动 Server；Server 崩溃后由 Supervisor 重新启动。关闭窗口仅断开连接，Server、终端与 Agent 保持运行，除非已将桌面应用设为[退出时停止](/zh-cn/docs/start/install/#退出时停止)。
- **桌面应用单实例**：桌面应用启动时锁定运行时目录下的 `condr.lock`。锁已被占用时，新启动的实例直接退出。

## Crate 结构

| Crate | 构建产物 | 职责 |
| :--- | :--- | :--- |
| `condr-core` | 库 | 领域模型、协议、PTY 与终端模拟、Agent 识别与 Git。不依赖 GUI，可在无显示器环境下测试。 |
| `condr-ghostty-vt` | 库 | `libghostty-vt` 的绑定与安全封装，使用 Zig 编译固定版本的 Ghostty 源码 |
| `condr-client` | 库 | 客户端与 Server 通信的共用层：连接、加密、Peer-to-peer 与 Session 读取模型，由桌面端与手机端共用 |
| `condr-host` | 库 | 桌面客户端所需的本机能力：查找与启动本机 Server、本地 socket 与 SSH 连接、已保存的设备、设备密钥、日志与登录时启动 |
| `condr-server` | `condr` | Server 进程与命令行工具，负责管理 Session、终端运行时、持久化状态与各连接监听 |
| `condr-gui` | `condr-gui` | 窗口客户端，使用 GPUI Kit 渲染，经由 `condr-client` 与 `condr-host` 连接 Server |
| `condr-mobile` | 库 | iOS 与 Android App 链接的 uniffi 层，基于 `condr-client` |
| `xtask` | 开发工具 | 生成仓库内提交的图标、许可证清单与主题等文件，不随产品发布 |

## 终端画面

1. Server 调用 `portable-pty` 创建 PTY。Windows 使用 Condr 随附的 ConPTY（与 `condr.exe` 同目录），而非系统自带版本，因为后者会拦截终端对颜色与状态查询的应答；各终端进程归入独立的 Job Object 管理，关闭 Pane 时结束其中启动的进程。
2. PTY 输出交由 Ghostty 的终端内核 `libghostty-vt` 解析。
3. 解析过程中将非画面序列交给 Server：OSC 7 更新当前工作目录，OSC 7501 传递 Program Status Protocol 上报，OSC 777 传递 Agent 事件。
4. Server 以 60 Hz 频率合并唤醒，仅重读 `libghostty-vt` 标记为变动的行：整屏变动时生成完整画面，局部变动时仅生成发生变化的单元格。
5. Server 结合各客户端当前的画面基准生成对应帧，经由协议发送。
6. 窗口使用自定义 GPUI 元素绘制终端界面，并缓存未变化内容的排版结果。

## 可靠事件与画面帧

- **可靠事件**：布局变动、生命周期、Agent 状态与 Git 变更按顺序发送，附带重放游标，确保不丢失。
- **画面帧**：终端画面通过独立通道传输。每个客户端仅分配一个可丢弃的画面缓冲槽位，可靠消息优先发送。槽位已满时，Server 仅记录需要刷新的 Pane 标识；槽位释放后，直接基于最新终端状态生成新帧，不重放过期历史画面。
- **重连同步**：窗口建立连接后先请求 Bootstrap（包含完整结构快照与各 Pane 当前画面），完成后再订阅实时事件。检测到事件序号出现缺口时，重新请求一次 Bootstrap。

## Agent 状态

1. 支持 Program Status Protocol 的 Agent 先以 `OSC 7501 ; ?` 询问终端；Server 抢在终端模拟器回复紧随其后的设备属性查询之前应答，此后 Agent 每次状态变化都在自身 PTY 上写入 OSC 7501 序列。
2. 其余 Agent 由 `condr agent hooks install` 将 Hook 写入其配置。触发 Hook 时执行 `condr agent-hook <agent> <event>`，读取 Agent 输出的 JSON 并转为 OSC 777 序列写回当前终端。
3. Server 从 PTY 输出流拦截上述两种序列，更新对应 Pane 的 Agent 状态为 Unknown、Idle、Working、Blocked、Done 或 Error。Agent 一旦通过 OSC 7501 上报过，其 Hook 仅提供重启后恢复会话所需的会话 ID。Blocked 与 Error 可附带 `detail` 字段，说明等待的原因或失败原因。
4. 对话中的 Agent，其状态来自 Server 与 Agent CLI 之间的结构化协议，不经过 Hook 与 OSC 序列。
5. 未曾上报的 Agent 状态保持为 Unknown。Condr 不通过解析屏幕文本推断 Agent 状态。

Done 是 Agent 在一轮工作结束后上报的状态。Server 额外维护一位所有窗口与手机共用的已读标记：在 Pane 处于焦点时到达的 Done，或此后任意客户端聚焦过该 Pane 的 Done，在所有客户端上均显示为 Idle，重启 GUI 或手机 App 后同样保持。

## 连接方式

| 方式 | 实现机制 |
| :--- | :--- |
| 本机 | 基于 `interprocess` 提供的 Unix domain socket 或 Windows 命名管道 |
| Direct | 基于 TCP 与 `snow` 实现的 `Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s`，静态密钥双向认证；新设备通过一次性邀请完成配对，配对码通过 SPAKE2 交换取得该邀请 |
| SSH | 调用系统 `ssh -T` 在远端执行 `condr server bridge`，将远端私有 socket 转发至本机；认证与加密完全由 OpenSSH 处理 |
| Peer-to-peer | 基于 `iroh` 的 QUIC 连接，按设备公钥拨号并尝试 NAT 打洞；直连失败时经由 Condr 中继（`relay.condr.dev`、`la.relay.condr.dev`）转发 |

执行 `condr --device <名称>` 直接连接 `[[client.servers]]` 中记录的设备，不经过本机 Server 转发。

## 协议

- **数据编码**：数据帧采用 Protocol Buffers 格式，使用 varint 长度前缀分包，单帧上限为 2 MiB。协议定义位于 `proto/condr/v1/`，由 `condr-core` 的 `build.rs` 编译；生成类型仅在 `protocol::pb` 内部使用，在模块边界转换为领域类型。
- **请求与应答**：客户端的每个请求是一次 Call，对应所属领域 `service` 的一个方法；Server 以响应或 `Failure`（`kind`、`message`、`details`）应答一次；返回 `stream` 的方法持续推送更新，直至最后一条。
- **握手流程**：客户端发送 `ClientHandshake`，Server 返回 `Welcome`（拒绝时附带拒绝原因）。握手消息的 Protobuf 字段编号固定不变，双方在握手阶段互报构建版本。
- **版本兼容**：双方各自声明支持的最低对端协议版本。字段与 oneof 成员仅追加、不移除；未识别的枚举值按 `.proto` 定义的默认值处理；未识别的 oneof 成员使所在消息被忽略，不断开连接。两端构建版本不一致时，窗口仅显示警告标记。

## 持久化

| 文件 | 格式 | 内容 |
| :--- | :--- | :--- |
| `condr-server-<id>.snapshot` | Protocol Buffers | Session 结构：Workspace、Tab、Pane 布局与比例、工作目录、Agent 类型与会话恢复 ID、在对话中设置的模式、模型、思考强度、快速模式与 Ultracode、Worktree 关联关系。不包含终端历史回滚内容。 |
| `server.sqlite` | SQLite | Task、Team、群聊及其消息、已确认的仓库命令，以及每个打开的对话中排队的消息、各条消息的发送者与各个请求的回答者、所属进程。会话内容仍保存在 Agent 自己的记录中。仅由 Server 打开 |
| `condr-gui.state` | Protocol Buffers | 窗口位置与尺寸、侧边栏宽度，以及各设备与 Workspace 的视图状态。仅由窗口读写，Server 不访问。 |
| `config.toml` | TOML | 窗口、Server 与命令行共用的配置文件。所有读写均通过 `condr_core::{read_config_value, update_config_values}` 完成，带跨进程文件锁并保留原有格式。 |

## 主要依赖

| 依赖项 | 用途 |
| :--- | :--- |
| `gpui-kit` | GPUI 框架、UI 组件、Dock 布局引擎与资源管理 |
| `libghostty-vt` | Ghostty 终端内核：终端仿真、VT 解析与 kitty 键盘编码，使用 Zig 从源码编译 |
| `portable-pty` | 跨平台 PTY（Unix pty 与 Windows ConPTY） |
| `gix` | 全部 Git 查询及 Worktree 创建与清理，不链接 libgit2。仅两处调用 `git` 命令：从远程分支新建 Worktree 前运行本机 `git fetch`，以及克隆仓库时在终端中输入 `git clone`。 |
| `snow` | Direct 连接的 Noise 握手实现 |
| `spake2` | 配对码背后的口令密钥交换 |
| `iroh` | Peer-to-peer 的 QUIC 传输与 NAT 打洞 |
| `syntect` 与 `two-face` | Preview Pane 与 Diff Pane 的语法高亮引擎 |
| `tracing` | 结构化日志 |
| `tokio` | Server 与 core 的异步运行时；窗口使用 GPUI 内置执行器 |

## 代码入口

| 功能领域 | 路径 |
| :--- | :--- |
| 终端渲染 | `crates/condr-gui/src/terminal_element.rs`、`crates/condr-server/src/server/terminal_stream.rs`、`crates/condr-server/src/client_writer.rs` |
| 终端输入 | `crates/condr-gui/src/app/terminal_input.rs`、`crates/condr-core/src/terminal/input.rs` |
| 传输协议 | `proto/condr/v1/`、`crates/condr-core/src/protocol.rs`、`crates/condr-server/src/server/client.rs` |
| Agent 识别 | `crates/condr-core/src/agent/`、`crates/condr-core/src/terminal/osc.rs`、`crates/condr-server/src/server/agents.rs` |
| Git 与 Worktree | `crates/condr-core/src/git.rs`、`crates/condr-server/src/server/workspace_git.rs` |
| 设置面板 | `crates/condr-gui/src/app/settings.rs`、`crates/condr-gui/src/app/config.rs` |

完整模块划分见 [`docs/code-organization.md`](https://github.com/condrdev/condr/blob/main/docs/code-organization.md)。

## 构建与测试

```sh
cargo build                                  # 构建全部
cargo run -p condr-gui                       # 运行窗口，需要显示器
cargo test --workspace --features condr-gui/test-support
cargo clippy --workspace --all-targets --features condr-gui/test-support -- -D warnings
cargo fmt --all
```

- **Zig 版本要求**：`libghostty-vt` 使用 `crates/condr-ghostty-vt/ghostty.toml` 中 `zig = "…"` 指定的精确 Zig 版本从源码编译，可通过 [mise](https://mise.jdx.dev) 安装。
- **GUI 构建限制**：GPUI 不支持交叉编译，窗口必须在目标系统本地构建。`condr-core` 与 `condr-server` 支持在无显示器环境下编译与测试。
- **开发构建优化**：根目录 `Cargo.toml` 为 GPUI、文本排版、终端模拟与 Condr 核心热点路径开启了编译优化，使 `cargo run -p condr-gui` 在开发构建下保持可用帧率。

代码贡献说明见 [CONTRIBUTING.md](https://github.com/condrdev/condr/blob/main/CONTRIBUTING.md)。

## 设计决策

重大架构决策记录在 [ADR](https://github.com/condrdev/condr/tree/main/docs/adr) 目录。修改相关模块前可先查阅对应文档。
