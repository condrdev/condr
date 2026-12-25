# 代码组织与测试归档

## 模块边界

六个 crate 各有职责：Core 提供领域模型和终端能力，`runtime` feature 之外只剩协议与领域类型；Client 是所有 Client 共用的连接与读取模型；Host 是桌面上的 Client 需要本机提供的部分：本地 socket、SSH 与 `Tunnel` 的连接端，找到或启动本机 Server，已保存的 Device、`device-key` 文件、日志和开机启动（ADR 0100）；Server 拥有运行时；GUI 和 Mobile 分别是桌面与手机的 Client（ADR 0039）。一项东西放在 Host 还是 Server，看谁需要它：本机上的 Client 需要的进 Host，只有 Server 进程需要的留在 Server；CLI 也是 Client，与 GUI 一样经 Host 连接。crate 之间不转导出彼此的条目，类型从定义它的 crate 引入。GUI 只在 `test-support` 下依赖 Server，用来在进程内启动测试用的 Server。按功能拆分 crate 内部模块，不为文件拆分增加 crate 或依赖。

| 入口 | 职责与主要子模块 |
| --- | --- |
| `crates/condr-core/src/session.rs` | Session 模型；`workspace` 管理 Workspace/Tab，`pane` 管理 Pane 操作，`layout` 处理布局几何，`snapshot` 定义 Session Snapshot 及其上限，并校验和恢复结构；它的字节编解码与线上共用，在 `protocol/pb/session.rs`（ADR 0028） |
| `crates/condr-core/src/protocol.rs` | 协议公共入口和限制；`calls` 是 Call 的信封、`Failure` 与它的 `kind` 目录和 `Respond`，各领域的请求类型在 `calls/<领域>.rs`，其余由 `build.rs` 从 `.proto` 的 service 生成，`calls/compat.rs` 是 0.3.3 对端唯一的兼容处（ADR 0104）；`messages` 定义消息，`workspace_request` 是 0.3.3 Client 关于一个 Workspace 的平铺请求（`WorkspaceRequest`），每个都由 `calls/compat.rs` 当作 Call 服务，`framing` 编解码帧，`bootstrap` 组装分块快照，`pb` 是 protobuf 线上形式及其与领域类型的转换（ADR 0028），按领域分文件，见下文 |
| `crates/condr-core/src/agent/mod.rs` | Agent 领域类型和 `AgentKind::spec()`；每种 Agent 一个模块（如 `claude.rs`）放它的 `AgentSpec`（ADR 0035），`process` 识别进程并持有已知 Shell 列表，`discovery` 找 PATH 上的 Agent CLI（公开为 `condr_core::agent_discovery`），`version` 只在启动方式取决于版本时问一次 CLI 的版本（ADR 0115），`event` 定义 Hook 事件，`detector` 更新状态，`hook` 发送 Hook，`hooks` 是各 Agent 共用的四类 Hook 安装格式，`skill` 是 Condr Skill 及它在各 skills 目录里的安装（ADR 0105） |
| `crates/condr-core/src/terminal.rs` | 终端公共入口；`runtime` 集中管理 PTY 启动、失败回滚与关闭，`input_queue`/`pty_io`/`resize` 处理 I/O，`osc`/`notices` 截获上报，`probes` 探测进程与 cwd，`shell` 配置 Shell，`view`/`view_source` 生成和传输视图 |
| `crates/condr-client/src/connection.rs` | `ClientConnection<S>`、`Cancellation<S>` 与 `Refused`；`ServerStream`、`Connector` 两个 trait 把它们与具体传输分开，Host 的 `client.rs` 用别名接上桌面的 `Endpoint` |
| `crates/condr-client/src/noise.rs` | Noise 握手与加密记录的两端；接受连接的一侧经 `Authority` 读取本机密钥和已配对 Device，`key` 定义密钥类型，`tcp` 定义 `TcpEndpoint` 与拨号 |
| `crates/condr-client/src/p2p.rs` | `P2pNode`、`P2pStream` 与 `P2pEndpoint`：绑定、拨号、接受和流本身；Server 的 `p2p.rs` 只剩 `Tunnel` 的 `splice` |
| `crates/condr-client/src/chat.rs` | `ChatModel`：一个 Chat 在 Client 上的样子（ADR 0115），把 watch 的更新和往前翻的页合成 Entry、Turn 和状态，并说出每次更新改了什么，GUI 与手机共用 |
| `crates/condr-client/src/io.rs` | 一条连接的读写线程与心跳，`calls` 是连接上在途的 Call，按 id 把 Reply 读成它所答请求的 `Answer`，watch 在最终 Reply 前一直在途，Client 取消后丢弃它的更新，Server 列出 `WatchTasks` 时把 Session 流里的 Task 事件读成 `Omitted`，`frames` 处理分块、栅栏、视觉槽与帧合并，`model` 是 `SessionModel`：校验后的 Session、终端、Agent 跟踪与「Needs you」，以及可靠的 Session 事件流本身，GUI 与 Companion 共用；`stream` 管订阅、游标排序、补要 Bootstrap 与读不懂的消息窗口，`events` 管每个事件对模型的改动并交回 `AppliedEvent` |
| `crates/condr-mobile/src/companion.rs` | Companion 的 uniffi 接口：每个 Device 的连接与模型、合并通知（`changed` 加 `take_changes`）、一次性结果队列与终端命令；`workspaces` 增删改 Workspace、worktree 与终端并启动 Agent（ADR 0112），要等结果的方法阻塞到 Server 应答；`views` 定义给 Swift/Kotlin 的记录 |
| `crates/condr-mobile/src/companion/chats.rs` | 手机上打开的 Chat（ADR 0115）：uniffi 对象 `Chat` 与它的操作，watch 在每次 Bootstrap 后从已有的位置重开；`room` 持有一个 Chat 的内容与 App 还没取走的改动，有自己的锁，`take` 只给出改了的行；`rows` 把 Entry 按 Turn 归成对话的行与抽屉的步骤，`markdown` 把回答解析成块，回答变长时只重新解析最后一块，`views` 是给 Swift/Kotlin 的记录，不含文案；`past` 列出并打开过去的对话，`switch` 在终端与 Chat 之间切换；`tests/scripted` 是测试用的脚本化 Server |
| `crates/condr-host/src/endpoint.rs` | 地址解析、拨号、`Tunnel` 与配对码兑换；`local` 是本地 socket/named pipe 的连接端，`stream` 统一流操作与取消，`saved` 读写 `[[client.servers]]` |
| `crates/condr-host/src/ssh.rs` | SSH 地址；`config` 列出 `~/.ssh/config` 里的主机，`stream` 管理 SSH 子进程及原生管道 |
| `crates/condr-host/src/local_server.rs` | 找到、启动或停止本机 Server：`ServerLaunch`、`ensure_local_server`、启动所用的 `condr`，以及按 socket 命名的快照与日志文件 |
| `crates/condr-host/src/device.rs` | 本机身份目录、`device-key` 的读写和 `device_name()` |
| `crates/condr-host/src/desktop_shell.rs` | 仅 Windows：经系统 Shell API 打开文件夹、选中文件，跟随用户设的默认文件管理器（ADR 0110） |
| `crates/condr-host/src/logging.rs` | `tracing` subscriber、按天滚动的非阻塞文件层、`CONDR_LOG` 过滤和 panic hook；`condr server run` 与 GUI 共用（ADR 0019） |
| `crates/condr-server/src/endpoint.rs` | Server 的监听：`local` 管理 socket/named pipe 的绑定、所有权与 bind lock，另有 TCP 监听 |
| `crates/condr-server/src/noise.rs` | 身份库：`identity` 管理已配对设备与 invite，并作为 `Authority` 回答 Noise 与 Peer-to-peer 的接受方 |
| `crates/condr-server/src/server.rs` | Server 生命周期和权威 RuntimeState；`config` 配置，`recovery` 恢复，`client` 管握手、读帧、路由、连接收尾和连接自己的请求（Ping、监看终端、终端配色），`request` 是请求向连接借用的 `Requester`、锁外执行的唯一入口和 Workspace 查找；`calls` 是 Call 唯一检查 Server 与 Session 的地方，地址不对时回答 `stale_session`，`cancel` 按 id 找回 Client 取消的 watch 并结束它，再按服务交给领域模块（`workspace_git/requests` 回答 `GitService`，`files` 回答 `FilesService`：Workspace 的目录、文件、写入与刷新，以及在 Server 机器上浏览目录，`worktrees` 回答 `WorktreeService`：setup 的状态与删除的预览，`repository_settings` 回答 `RepositoryService`：Repository Settings 的读取与保存，`admin` 回答 `AdminService`：设置、可达性、已配对 Device，以及停止与重启 Server，它先回答，再说 `ServerStopping`，`tasks` 回答 `TaskService`：Task 的增删改查、排序、归档、启动与 Tasks 的 watch，`teams` 回答 `TeamService`：Team 的增删查、启动、run 的操作与每个 Workspace 的 Team log watch，没有 store 的 Server 对这两个都回答 `unsupported`，`agents` 回答 `AgentService`：PATH 上的 Agent CLI、Pane 里的 Agent，Agent 的启动、提示、等待、Hooks 与 Condr Skill，`chats` 回答 `ChatService`，见下一行，`layout` 回答 `LayoutService`：Session 结构的改动，回答排在它发布的 `LayoutChanged` 之后，`terminal_state` 回答 `PaneService`：读 Pane 的文字、复制它的选区、执行 CLI 的输入）；其余请求由所属模块回答：`bootstrap`（Overview）、`subscriptions`（订阅）、`terminal_state`（终端输入）、`clipboard_image`；`subscriptions` 发布可靠事件并回放订阅，`terminal_stream` 集中处理视觉帧准备、分块与基线提交；`paced_watch` 的 `PacedWatch` 是队列里最多只有一份更新的 watch：连接的写线程报告上一份已写出后，才按 Server 当时的状态生成下一份（ADR 0115）；`terminals` 的 `Terminals` 是每个 Pane 终端的唯一拥有者，`pane_input` 是 Server 自己要往 Pane 里输入的队列，`worktrees` 管 worktree 的整个生命周期，见下文；`run_configurations` 是 run configuration 的 Tab 与命令，`scripts` 把 `condr.toml` 声明的命令写成脚本文件 |
| `crates/condr-server/src/server/chats.rs` | Chat（ADR 0115）：每个 Chat 的状态都在 Server 的那把锁下，只经 `with_chat` 改变，由它把规则留下的 `Effect` 做完，再告诉 Session、Agent 列表、watch 与等待者；读盘、起停进程这类阻塞的事在锁外做，带着 generation 回来，过期的不算。`chats/chat` 是规则本身：队列、Turn、Request、进程何时起停，不碰进程与磁盘；`talk` 把适配器的 `Event` 写进会话，`conversation` 是 Entry 与 Turn 的存放、上限，以及每个 watch 的更新，`requests` 检查对 Request 的回答并写出 `Blocked` 的 `detail`。`calls` 逐个回答 `ChatService`，`watch` 是 watch 与等待，`open` 决定 Chat 或过去的会话开在哪里，`conversations` 合并各家的列表，`files` 是 `@` 的搜索，`images` 是消息里的图片文件。`start` 在锁外读会话、查信任与占用者再起进程，`process` 是一个进程的读写线程与结束；`stored` 是 store 里的行，`store_writer/chats` 写它。`adapter` 是每种协议的适配器要实现的 `Protocol` 与 `Adapter`，不碰进程的输入输出。规则的测试在 `chat/tests.rs`，用脚本当 CLI 的在 `server/tests/chats.rs`，用替身 `fake-agent` 走真实协议的在 `tests/chats.rs`（需要 feature `fake-agent`） |
| `crates/condr-server/src/server/chats/claude.rs` | Claude Code 的 `Protocol` 与适配器（ADR 0115）；`live` 是一个 `stream-json` 进程的 `Adapter`，`record` 按父子链读它的记录并取出其中的图片，两者都用 `content` 把同一条消息写成同一个 Entry，`tools` 是它的工具、结果与 Diff，`requests` 是它问的许可、问题、计划与 MCP 表单及回答，`past` 列出过去的会话并缓存，`config` 是它在主目录里的信任、锁与占用会话的进程；`tests` 用 `tests/chat_recordings/claude` 的录制逐个回放，再与记录对照 |
| `crates/condr-server/src/server/chats/codex.rs` | Codex 的 `Protocol` 与 `app-server` 适配器（ADR 0115）：JSON-RPC 的收发、握手、信任与线程；`wire` 是它读到的类型，不认识的字段与取值都放行，`transcript` 把线程、Turn 与 item 写成 Turn 与 Entry，现场与重新读取是同一条路，`items` 是每种 item 的样子，`history` 分页读取以前的 Turn，`requests` 是它问的许可、问题与计划及回答，`settings` 是模式、模型与正在使用的设置，`past` 用自己的短命进程列出过去的会话并取图片；`tests` 用 `tests/chat_recordings/codex` 的录制逐个回放，其中 `stand_in` 经管道驱动真的 `fake-agent` 进程，`cargo test -p condr-server -- --ignored codex_schema` 再把这些类型与已安装的 `codex` 的 schema 对照 |
| `crates/condr-server/src/persistence.rs` | Session 快照写入与关闭时刷盘；`write_private_file` 写只有本用户能读的文件（task file、Team 的 Brief 与长消息）；`config` 提供跨进程 TOML 配置事务 |
| `crates/condr-server/src/cli.rs` | CLI 连接与错误输出；`workspace`、`pane`、`agent` 各自定义参数、执行命令并组织结果；`chat` 是 `agent` 命令在 Chat 上的那一半（ADR 0115） |
| `crates/condr-gui/src/app.rs` | GUI 根实体与初始化；持有连接、Dock 和功能状态，协调窗口与呈现；`server_management` 管理连接生命周期，`connection` 把 `condr-client` 的读写线程接到 GPUI 并处理剪贴板图片，`events` 把每条 Server 消息和 Session 事件交给所属功能，`presentation` 同步布局呈现并接住 Layout 的回答与结构变化 |
| `crates/condr-gui/src/app/server_connection.rs` | 一条连接的 GUI 状态：这个 Client 对它的 Session 的视图（显示的 Workspace、Device 折叠、每个 Workspace 一条 `WorkspaceView`）、订阅与重连，读取模型放在内嵌的 `SessionModel` 里，各功能的 Device 状态是它的字段；Bootstrap 和 LayoutChanged 交给模型校验后替换，无效时保留旧状态并交由连接层断开，它只把视图带到新结构上；Session 事件的排序和应用都在模型里；`outbox` 是这条连接发往 Server 的唯一出口：连接检查、请求编号和 Bootstrap 给出的 Server 与 Session |
| `crates/condr-gui/src/app/agents.rs` | `DeviceAgents`：Device 上各 Agent CLI 的 Hooks 状态、Condr Skill 的状态与 PATH 上可启动 Task 的 Agent；按 Call 的 id 记住每个请求为何而问，Settings 和 Task 的 Start 读取它 |
| `crates/condr-gui/src/app/server_admin.rs` | `DeviceAdmin`：Device 上 Condr 自己的状态，监听地址、Peer-to-peer、健康、已配对 Device 与配对邀请；经 Outbox 发 `AdminService` 的 Call 并接收它们的 Answer，Settings 的 Device 页读取它 |
| `crates/condr-core/src/machine.rs` | 本机的系统、CPU、内存和放着 Workspace 的磁盘，经 `sysinfo` 读取；`gpu` 按平台读 GPU 占用（macOS 的 `ioreg`、NVIDIA 的 `nvidia-smi`、Linux 上 AMD 的 sysfs、Windows 的性能计数器）；Server 的 `GetMachineStatus` 在自己的线程上调用它（ADR 0113） |
| `crates/condr-gui/src/app/device_details.rs` | `DeviceDetails`：侧栏卡片和 Settings 的通用页共用的 Device 详情，只在它们显示时询问，过期即不显示（ADR 0113）；`link` 是远程 Device 的延迟（自己的 Ping 到 Pong）和 Peer-to-peer 走的路径，`machine` 是那台机器的状态，各自写成文字 |
| `crates/condr-gui/src/app/workspace_resources.rs` | Device 对其 Workspace 的回答，按种类各一个 Device 核心，互不依赖：`files` 的 `DeviceFiles` 是目录列表与文件内容，`diffs` 的 `DeviceDiffs` 是工作区与提交的 Diff 和改动标记的旧内容，`git_log` 的 `DeviceGitLog` 是 Git History 与 Git Graph 共用分页规则的 `LogPages`、提交详情与所在分支，`repositories` 的 `DeviceRepositories` 是仓库设置及发出未答的保存；共用的 `Fetched` 只让最新一次请求的回答落定。本文件余下的 `impl Condr` 把它们接到刷新、Workspace 移除与 Bootstrap 上 |
| `crates/condr-gui/src/app/dock.rs` | Dock 布局投影，Kit 的 `DockArea` 在这里作为 adapter；`pending_layouts.rs` 的 `PendingLayouts` 挂在每条连接上，记着拖动分隔条后发出、还没落定的布局：什么时候显示、什么时候落定、什么时候丢弃只在这里决定，`dock.rs` 只问它某个 Tab 要显示哪份；`terminal_panel.rs` 负责终端 Pane 的呈现、焦点和光标闪烁，`viewer_panel.rs` 把 Diff、Preview 和 Git Graph 呈现为 viewer Pane；两种 Pane 都是 `CondrTabGroupRenderer` 缓存的 view，观察 `Condr`，另一个 Pane 的终端帧不重绘它们 |
| `crates/condr-gui/src/app/terminal_input.rs` | 键盘输入与终端几何；`TerminalInputState` 管理目标、选择、链接、鼠标捕获、焦点、已转发按键和 IME 状态，统一按存活 Pane 清理，终端帧到达后由 `frames_applied` 更新；`terminal_frames_received` 接收视觉帧，只通知被触及的 Panel；子模块处理鼠标、选择、剪贴板，`app/ime.rs` 处理输入法组合文本 |
| `crates/condr-gui/src/app/right_sidebar.rs` | 右侧栏：开关与视图选择（记在 Workspace 的 `WorkspaceView` 上）、宽度、标题与 Refresh；正文是与左侧栏一样缓存的 `RightSidebar` view，终端帧不重建它；`changes`、`files`、`git_history` 各是一个视图，`change_tree` 是 Changes 与 Git History 共用的变更树，`entries` 新建、改名、删除条目；`RightSidebarState` 与各视图自己的状态按 Session 统一保留或清理 |
| `crates/condr-gui/src/app/diff_pane.rs` | Diff Pane；`DiffPaneState` 持有各 Pane 的 `Diff`、单栏选择和 Git History 选中的提交 |
| `crates/condr-gui/src/app/preview_pane.rs` | Preview Pane；`PreviewPaneState` 持有 Editor、跳转位置、图片、保存与待问的问题；`rendering` 渲染图片和 Markdown，`edits` 处理保存与冲突，`change_marks` 绘制改动标记 |
| `crates/condr-gui/src/app/git_graph.rs` | Git Graph；`GitGraphState` 持有各 Pane 的过滤、选择和表格，`branches` 画分支树，`table` 和 `lanes` 画提交表与提交图，`details` 画选中提交的文件和说明 |
| `crates/condr-gui/src/app/tasks.rs` | Tasks 模式（ADR 0068、0069）：`TasksPage` 是根实体上各窗口共用的表单与 Archived 展开，`TasksWindow` 是每个窗口自己的偏好、选择、焦点与 Dock，`requests` 的 `DeviceTasks` 是每个 Device 在途的 Task 请求、Archived 列表和 Start 等待 Agent 的计时，`tasks_watch_answered` 把 Tasks watch 的更新交给模型再逐个反应；其余子模块各画一部分（`board`、`table`、`form`、`start`、`todo`、`archive`…） |
| `crates/condr-gui/src/app/teams.rs` | Teams（ADR 0082）：`DeviceTeams` 是每个 Device 在途的 Team 请求、列出的 Team 与每个 Workspace 的 Team log watch；`experts` 是 Experts 页（`ExpertsPage`），`team_log` 是 Team log viewer，其折叠与滚动在 `TeamLogState` |
| `crates/condr-gui/src/app/run.rs` | Run 配置（ADR 0088）：`DeviceRuns` 是每个 Device 上 ▶ 尚未看到运行、■ 已发过一次的等待，`RunState` 是根实体上的下拉菜单与 Run Configurations 对话框；`widget` 画标题栏的 Run，`configurations` 是共用的编辑器与对话框 |
| `crates/condr-gui/src/app/updates.rs` | `UpdateCheck` 管理更新渠道、结果、已读状态及自动检查任务；设置窗口和侧栏读取同一个状态 |
| `crates/condr-gui/src/app/settings.rs` | 设置窗口，按 Device 分页（ADR 0038）：`client` 是本机 GUI 的页面（外观、快捷键、通知等），`device` 是每个 Device 的页面（通用、Agent、网络、仓库、配对）；`nav` 是导航，`search` 是导航顶部的搜索，直接读各页的行与分组（ADR 0108），`row`、`text_field` 是页面共用的行与输入框，`qr` 把配对邀请画成二维码 |
| `crates/condr-gui/src/app/left_sidebar.rs` | 左侧栏树，缓存的 `LeftSidebar` view；`drag_drop` 管理拖放，`icon` 定义状态图标，`item` 呈现树节点，`device_card` 是远程 Device 标题旁的悬停卡片（ADR 0113） |
| `crates/condr-gui/src/widgets.rs` | 与 `app` 并列，放几个功能画法相同的部件：`list_row` 是左右侧栏和 Tasks 共用的行（缩进、高亮、单行右键菜单），`git_marks` 画 Git 状态与行数，`format` 写时间和大小，`icons` 是 Condr 自己的图标，`file_icons` 是文件类型图标；`device_menu` 是 Tasks、Experts 和 Forward Ports 共用的 Device 菜单（ADR 0094），页面只给出它的行和选中后做什么，`dropdown` 让下拉按钮在一行里能缩窄；另有 `placeholders`、`pages`、`slide`、`spinner`（在已画好的场景里转的加载图标）、`viewer_header`、`sidebar_list`、`drag_preview`、`avatar`、`choice`、`chooser` 和 `dialogs`（对话框的画法与校验；要 `Condr` 的那一半，打开对话框的 `impl Condr`，留在 `app/dialogs.rs`）。一个部件只管画，至少两个功能用它，不依赖任何功能，也不依赖根实体 `Condr`；只有一个功能用的留在那个功能里。`widgets::tests::widgets_depend_on_no_feature` 读 `src/widgets/` 下的每个文件，代码里出现 `app::`、`Condr` 或 `use super::*` 就失败并指出文件 |
| `crates/condr-gui/src/terminal_element.rs` | GPUI Element 及完整的 `prepaint`/`paint` 实现；`cache` 缓存 shaping，`colors` 计算颜色，`geometry` 计算绘制区域，`input` 映射输入 |

condr-core 的模块单向依赖，从下到上依次是：`uri`、`network`、`clone`、`process_tree`、`agent`、`session`、`files`、`git`、`chat`、`task`、`team`、`terminal`、`protocol`，最上面是只在 `runtime` 里的 `paths`、`config`、`update`、`repository_commands`、`machine`。每个模块只引用比它低的模块；`runtime` 门后的代码（在 `mod` 行上门控，ADR 0039）站在全部词汇之上，另外可以用 `protocol`。唯一的例外是 `terminal/view/wire.rs` 用 `protocol::pb`：它属于协议，留在终端视图旁边（ADR 0028、0039）。下层要用上层的常量或小类型时，把它挪到用它的最低一层，不加反向引用；`tests/module_layers.rs` 检查这条规则，新加的顶层模块要先在它的 `LAYERS` 里排好位置。

模块文件开头集中声明 `mod`、导入和重导出，之后是类型和实现。公共路径通过入口文件显式重导出，换了所有者的项跟着所有者的路径走（领域词汇挂在根上，协议自己的类型和上限在 `protocol::` 下）；内部协作只开放到需要访问的共同父模块。共享状态仍由原来的所有者管理，相关实现可以放在子模块中。

功能状态使用普通 struct，由连接或 GUI 根实体持有；生命周期规则放在状态所属模块，根实体调用其清理入口。Pane/Workspace 移除与整条连接替换复用同一保留规则，并始终用连接与领域 ID 共同标识目标。Session 的 Server 权威不变：GUI 只在接收结构时恢复和校验，普通查询借用模型，Dock 需要本地推演时显式复制。

涉及资源的多阶段操作从首次取得资源起就拥有失败清理：Core 的 Worktree 创建守卫只回收本次创建的目录；PTY 在启动线程前建立完整所有者，各启动阶段失败复用正常关闭流程。Server 的 Hooks 入口先校验并登记在途操作，再执行锁外 I/O；Core 的 Hooks 模块按实际文件路径串行化读改写，并原子发布结果。

Server 的每个布局改动都经 `layout/operation.rs` 的 `Layouts` 提交：Client 的 Layout 请求（`ClientLayouts`）和 Server 自己发起的改动（Task 的 Start 与归档、Team 的运行、Member 的加入与移除、Run 配置的重启）走同样的步骤，即停止中拒绝、作为关闭要等的操作、先观测新 Pane 继承的 cwd（ADR 0005）、提交、发布，再启动新 shell 的 monitor；替某条连接做的改动排在这条连接的 Bootstrap 之后。一个 `LayoutCommand` 用 `apply`，要和其它状态同一步落地的改动（Task Start 预备好的 Workspace 及其认领、Run 的新 Tab）用 `commit`。只有撤销失败的 Start（停止中也要撤）和 Files 视图的改名（跟随已经移动的文件）直接提交。关闭的 Pane 与 Workspace 由各模块清理自己的表（`git_workspaces_closed`、`terminal_pane_closed`、`agent_pane_closed`、Team 的 `team_pane_closed` 与 `team_workspaces_closed`），`commit_layout_candidate` 按固定顺序调用它们；新加的按 Pane 记录的表在声明它的模块里清理。

Server 对每个 Pane 终端所知的一切都在 `RuntimeState.terminals`（`server/terminals.rs` 的 `Terminals`），字段私有，别的模块只经它的方法：终端处在运行中（带 runtime 和 instance）、关闭中（runtime 已取出到锁外结束，可能还要重启，如删除 worktree 失败时）或已退出（留着 runtime 供最后一帧和回滚区）；只有运行中的终端有当前 instance，`is_current` 即运行中且是同一个。它还持有最后一帧和终端自己报告的标题、进度、运行中的命令与没人看过的铃声：装上新终端时由调用方清空并发布，Pane 关闭时整条一起丢掉。需要「能否输入」的调用方看 `phase`，各自保留自己的线上文案与错误码。

Server 自己要在 shell 提示符出现后输入的命令（Clone Repository 的 `git clone`、新 worktree 的 setup、run configuration 的命令、恢复时 Agent 的 resume）都是 `server/pane_input.rs` 的 `PendingInput`，排在运行中终端自己的先进先出队列里，终端结束或被替换时一起丢掉；每种最多一条，新的顶替旧的。Pane 的 probe 每轮调用一次 `pane_input::drive`：锁外用 `step` 看 shell 决定等、输入、失败还是超时，锁内重查 instance 后用 `type_into` 输入，输入队列满时到期限前都重试，结束后的 `finish` 在锁内收尾，要经 `Layouts` 的后续（如 Rerun 换新 Tab）在锁外执行。各条目由它所属的模块实现（`clones`、`worktrees`、`run_configurations`、`agents`）。setup 输入后等它结束靠终端通知：命令结束时 `apply_terminal_notices` 调 `setup_command_ended`；resume 输入后等 Agent 出现由 `agents::watch_resume` 看期限。Task 与 Team 启动 Agent 不进队列，走 `server/launch.rs`：请求为 Agent 开的 Workspace、Tab 或 Pane 记在 `Placed` 里，没有 `keep` 就在 drop 时关掉，但不关 Workspace 的最后一个 Tab 或 Pane；`start_agent` 查 `.cmd` shim、拼 initial prompt、同步等到 shell 出现，在同一把锁下输入并执行调用方的提交，只与队列共用 `type_into`。规划、预留、worktree 回滚和回答留在 `tasks/start` 与 `teams/start`。新的「等提示符再输入」加一个 `PendingInput`，不在 probe 循环里另开一路。

worktree 的整个生命周期在 `server/worktrees.rs`：新建（找到父仓库、`create_worktree_at`、准备就绪所需的 `Readiness`、打开时开始 setup）、打开用户自己的 worktree、为 Task 重新打开 Managed Worktree，以及删除（`worktrees/removal.rs`：校验、teardown、经 `Terminals` 停下并在失败时重启各 Pane 的 shell、删除 worktree、按要求删分支）；setup 在 `worktrees/setup.rs`。从 Session 记下的根目录重新找到 worktree 都经 `worktrees::linked`（父仓库加它的 linked worktree），Recovery 与 Task 重新打开再要求文件夹就是 worktree 自己的根（`reopenable`）。新建失败只有一条回滚规则 `Rollback`：删掉 worktree，再删掉这次新建且没被移动过的分支；Client 的请求提交失败或停止中取消、Task Start 失败都用它。`Layouts` 只保留通用的 plan、prepare、approve、finish、commit、publish 步骤，worktree 的各阶段是一个 `PreparedExternalLayout::Worktree`，由 `worktrees::Prepared` 自己完成每一步。Core 里能否不强制删除只看 `GitRepository::removal_blockers`（变更与已初始化的子模块），删除预览和 `validate_worktree_removal` 共用它；删除只有一个带 `force` 的 `remove_worktree`。

Workspace Git 的文件通知和终端活动都交给同一个后台工作线程处理，扫描和发布由它串行执行；终端 probe 只提交刷新意图。Watcher 的所有者负责显式停止，Server 在 Session 锁外等待退出。GUI Settings 用明确的提交结果区分验证失败、连接不可用、本地暂存与成功入队；Device 切换同时清理提交提示。GUI 启动配置从 Core 读取一次 `[client]` 快照，再独立解码各字段，保留字段级容错。

GUI 状态文件（ADR 0023）由 `gui_state.rs` 读写，是这个 Client 的展示记忆，不属于 Server 的 Session Snapshot。一个要记住的值按它平时住在哪里选一种存法：

- **界面本来就持有的**（窗口、侧栏的宽度与折叠、页面、每个 Workspace 的视图）住在界面里，保存时收集、启动时恢复，两者都在 `gui_state.rs`。能整体存取的就整体存取：主窗口的侧栏是 `WindowView::sidebars`（`Sidebars`），每个 Device 的视图是它的 `ServerConnection` 上的 `view_workspace`、`folded` 与 `workspace_views`（每个 Workspace 一条 `WorkspaceView`：显示的 Tab、左侧栏展开、右侧栏开关与视图、Changes 比较基准），`ServerState::of` 与 `ServerState::restore` 是它们和文件之间不经 GPUI 的一对；Tasks 的 `TasksPrefs`、Git Graph 的 `GitGraphLayout` 也是这样。新加一项就加进这些结构，收集与恢复不用改。
- **只是「下次还这样选」的**（Run 选中的配置、worktree 位置、「不再询问」）没有界面持有，只住在 `Condr::remembered` 里，功能直接读它，改动只经 `remember`，它会安排保存。

`WorkspaceView` 的记录由连接自己在每次结构变化时增删；`Condr::sync_workspace_views` 只决定第一次见到的 Workspace 是否展开。面板内部的状态（Files 展开的目录、Changes 折叠的目录、Git History 选中的 commit、在途刷新）留在各自面板，只在本次运行中保留，Editor、请求和终端输入状态也一样。

GUI 对 Server 消息的反应：`events.rs` 的每个分支只解构消息并调用一个函数，Call 的回答 `Answer` 也一样，在 `call_answered` 里一变体一调用，Session 事件由其中的 `session_event` 先交给模型应用，再按返回的 `AppliedEvent` 同样一事件一调用，分支里不写功能逻辑。一个功能按三层放在自己的模块里：

- **Device 核心** `Device<Feature>`（`DeviceAdmin`、`DeviceAgents`、`DeviceTasks`、`DeviceTeams`、`DeviceRuns`，以及 `workspace_resources` 的四个）是 `ServerConnection` 的字段，持有这个 Device 的数据和在途请求，经 `Outbox` 发请求，接收 Server 消息（要时间就由调用方传入 `now`），返回领域结果。它不接触 `Condr`、`Context`、窗口或 GPUI 类型，单元测试不需要 GPUI。
- **呈现状态**：根实体上各窗口共用的叫 `<Feature>Page` 或 `<Feature>State`（`TasksPage`、`RunState`、`RemovalState`），每个窗口自己的叫 `<Feature>Window`，放在 `WindowView` 上（`TasksWindow`，ADR 0043）。纯数据的转换写成它们的方法。
- **胶水**：需要 `cx` 的部分（`report_error`、计时器、通知实体、转告另一个功能）只写在同一模块里一个薄的 `impl Condr` 函数中，返回是否重绘或 `IncomingEffect`。

连接生命周期只有一份清单：`ServerConnection::connection_closed` 放弃这条连接上的在途请求，`ServerConnection::bootstrapped` 是各功能对一次 Bootstrap 的反应，GUI 启动时交来的现成连接也经过它，每个 watch 都在这里取消并重开（ADR 0104），`Condr::device_bootstrapped` 是两条 Bootstrap 路径共用的后续，`device_closed`、`device_removed` 处理断开与移除；新功能在这里登记自己的重置，不在调用方各写一份。`Outbox` 是发往 Server 的唯一出口：`queue` 只在连接存活时为 `Some`，Server 与 Session 地址由每次 Bootstrap 设置，Call 经 `Outbox::call` 发出，watch 经 `ClientMessage::Cancel` 取消。测试接缝：Device 核心的测试用 `Outbox::connected()` 拿到已连接的 Outbox 和它的接收端；手工构造的连接要调用 `outbox.address(..)`，只设模型里的 ID 不会发出任何消息；代替 Server 回答的 GPUI 测试用 `capture_outgoing(sender)`，它同时拆掉真实的读取端；模拟离线的 Device 时把 `status` 设为 `Disconnected` 并调用 `end_transport()`。

Server 的请求：`client::handle_client` 的每个分支只解构消息并调用一个函数，分支里不写领域逻辑；只改连接自己状态的几个分支（Subscribe 先设读超时，WatchTerminals、TerminalColors）和 Unknown、Detach 直接写在分支里。函数接收 `&Requester` 和消息字段，返回连接是否必须关闭。要读盘、读 Git 或等网络的请求只经 `Requester::off_loop_call` 或 `off_loop_respond` 离开连接循环，并用 `Shutdown` 写明停机时是否等它（ADR 0053）：`Waits` 给写下 Server 还须记住的东西（文件、批准）的请求，停机等它、停机中拒绝它；`Abandons` 给只读或等网络的请求，停机不等。`off_loop_call` 把工作的返回值作为回答，`off_loop_respond` 把 `Respond<T>` 交给工作，供先回答再放开所持之物的请求。例外有三：Task 的启动与关闭 Workspace 的归档、Team 的启动与加 Member 在自己的模块里开线程、取 operation 并包 `answer_or_fail`；Layout 的外部命令要在同一把锁下回答并释放 `external_running`；Agent 的 Hooks 与 Available 仍在连接循环上回答，因为 0.3.3 Client 的 `AgentResult` 没有 request id，它按发送顺序配对回答（compat(0.3.3)）。新请求放进它所属的模块，没有就新建一个，不写进 `client.rs`。新请求是它所属领域 service 的一个方法（ADR 0104），由该领域模块的 `serve` 回答。返回 `stream` 的方法是 watch：领域模块拿到 `Watch<T>`，在发布变化的同一把锁下发出第一份状态并按连接登记，每次变化 `send`，`calls::cancel` 按 id 向它取回被取消的那个，连接收尾时 `forget` 这个连接的全部；Client 在每次 Bootstrap 后取消并重开它，watch 不另设队列。

协议的线上形式也按领域分文件：`proto/condr/v1/` 每个领域一个 `.proto`（`layout`、`terminal`、`git`、`files`、`worktree`、`repository`、`task`、`team`、`agent`、`chat`、`admin`；`session` 是 Session Snapshot 和它携带的 Agent、Git、文件类型），它与领域类型之间的转换在 `protocol/pb/` 下的同名 `.rs`。`messages.proto` 和 `pb/messages.rs` 只放 `ClientMessage`、`ServerMessage` 两个信封和 Session 自己的消息（订阅、Bootstrap、Overview、事件、Ping）；信封的分支只选 oneof 成员、填 ID、分 `Ok`/`Err`，领域载荷的转换调用领域文件里的函数。几个领域共用的类型放在用到它的最低一个文件里，文件只 `import` 自己用到的。新的协议领域有自己的 `.proto`（列进 `condr-core/build.rs`）和 `pb/<领域>.rs`，它的请求是该领域 service 的方法，作为 Call 发送和回答（ADR 0104），不在信封里另占成员。0.3.3 Client 的平铺请求仍是 `ClientMessage` 的成员并各带地址，只由 `calls/compat.rs` 当作 Call 服务（compat(0.3.3)）；一个 Workspace 的那些在领域里是嵌套的 `ClientMessage::Workspace`，`pb/workspace_request.rs` 在两者之间转换，信封每个成员一行。

按职责拆分，不按固定行数切块。消息枚举、请求分发或一个完整的验收场景可以较长；不要为了缩短文件把同一流程拆成难以追踪的小片段。

## 测试放置

- **只依赖公开 API 的测试**放在所属 crate 的 `tests/`，与 `src/` 同级。按功能命名，如 `protocol.rs`、`terminal_view.rs`、`agent_hooks.rs`、`config.rs`；CLI 验证通过 `CARGO_BIN_EXE_condr` 启动实际二进制。
- **需要私有实现的测试**保留为 `#[cfg(test)]` 单元测试。小组放在实现末尾；较大的测试组用 `mod tests;` 放在模块自己的 `tests.rs` 或 `tests/` 下，仍属于源模块，不是 Cargo 集成测试。
- 私有测试也按功能归档，例如 `terminal/tests/{input,osc,view}.rs`、`server/tests/{control,subscriptions,shutdown}.rs`。共享测试数据和辅助函数放在该测试模块的入口；只有一组测试使用的辅助函数留在该组。
- 不为迁移测试扩大生产 API，不通过 `#[path]` 或 `include!` 将私有生产文件重新编译进集成测试，也不复制生产实现。直接调用 `#[cfg(test)]` 辅助方法的测试仍是单元测试。
- GUI 目前是二进制 crate，状态与交互 API 都是私有实现，因此测试保留在模块内。需要 GPUI 测试环境的用例继续由 `test-support` feature 启用。
- 重构时保留测试名称、断言和平台/feature 条件；移动进程自启动测试后，同步修改 `--exact` 使用的完整测试名。

## 验证

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --features condr-gui/test-support -- -D warnings
cargo test --workspace --features condr-gui/test-support
```

Linux 无头环境可以运行 Core、Server 和 GPUI TestAppContext 测试。Windows 分支需另行编译检查；原生 GUI、ConPTY 和真实交互验收仍在 Windows 上执行。
