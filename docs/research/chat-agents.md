# 各 Agent 的 Chat 用什么测过

日期：2026-12-26。ADR 0115 规定，一个 Agent 的 Chat 要先让真的 CLI 配假模型通过一份清单，才对用户开放；与终端互相交接会话另有一份。两份清单在 [adding-an-agent.md](../agents/adding-an-agent.md)，这里记结果。

依据的写法：`[实测]` 真的 CLI 跑出来的；`[文档]` 厂商文档写的；`[推断]` 自己推出来的。没有标的都是实测。

## 结论

| Agent | 协议 | 测过的版本 | 最低版本 | 开放清单 | 交接清单 |
| --- | --- | --- | --- | --- | --- |
| Claude Code | `stream-json` | 2.1.296、2.1.358 | 2.1.296 | 通过 | macOS、Linux、Windows 通过 |
| Codex | `app-server` | 0.165.0、0.177.4、0.180.0 | 0.165 | 通过 | macOS、Linux、Windows 通过 |
| OpenCode | ACP v1 | 2.6.7 | 2.6.7 | 通过 | 不通过：终端不报会话 ID，后台服务留着 |
| Grok Build | ACP v1 | 1.0.116、1.0.120 | 1.0.116 | 通过 | macOS、Linux、Windows 通过 |
| Oh My Pi | ACP v1 | 19.8.14 | 19.8.14 | 通过 | 不通过：终端退出后 MCP 服务器还在 |
| Antigravity CLI | ACP v1 | 1.6.4 | 1.6.4 | 通过 | macOS、Linux、Windows 通过 |

Copilot、Kimi Code、Qwen Code、Goose、Vibe、Kilo、CodeBuddy、MiniMax、Qoder、MiMo Code 在这一阶段之后逐个开。Cursor 和 Pi 没有 ACP。

## 怎么测的

- 没有登录任何账号，没有花钱。CLI 用自己的临时主目录，除了 `127.0.0.1` 上的假模型，别的网络都不通。
- 六个都在 macOS（arm64）上跑过。OpenCode、Grok Build 1.0.116、Oh My Pi 和 Antigravity CLI 还在 Linux（Ubuntu 24.04 容器，arm64，完全断网）上用 `check` 跑过全部剧本，都通过。2026-12-27 起 `.github/workflows/chat.yml` 每天在 Ubuntu、Windows Server 和 macOS 上拿六个的最新版跑 `check`，再跑 Claude Code、Codex、Grok Build、Antigravity 的 `handover` 和前两个的 `back`；它只警告，要看日志里的 `FAILED`。Windows 11（x64）上还跑过 Claude Code 2.1.358 和 Codex 0.177.4，见下面“Windows”。
- `script/chat-e2e/chat_e2e.py record` 按剧本对话，存成 `crates/condr-server/tests/chat_recordings/` 里的录制；`check` 拿今天的 CLI 和录制比；`handover` 用真的 Server 在一个 Pane 里来回交接。
- 开放清单里“Server 重启后接着聊”分两半：剧本 `resume` 是真的 CLI 换一个进程接着聊；真的 Server 重启用的是替身 `fake-agent`，它放的是上面的录制。
- 假模型怎么接：OpenCode、Oh My Pi 在配置里加一个 provider，Grok Build 在 `config.toml` 里加 `[model.<名字>]`，三个都说 Anthropic Messages。Antigravity CLI 用 Gemini API：`settings.json` 写 `"modelProvider": "gemini"`，环境变量给 `GEMINI_API_KEY` 和 `GOOGLE_GEMINI_BASE_URL` `[文档]`。ADR 0115 原来猜它接不了假模型，猜错了。

## 最低版本为什么是这些

- **Claude Code**：2.1.296 起握手的回答里才有 `claude_code_version`，更早的认不出版本；2.1.285 的记录里也没有权限请求的回答，重新载入后就看不到了。用 2.1.296 重录全部剧本再跑适配器的测试，差别只在措辞、模型名、时间和编号，交接清单也通过。那时 npm 的 `stable` 是 2.1.352。
- **Codex**：0.165 起有 `--no-daemon`。用 0.165.0 重录后同样只差措辞、顺序和默认的推理强度，交接清单通过；有两个剧本录不出来：它只在 Plan 模式里提问，`by-itself` 会停不下来。
- **OpenCode**：npm 上的 `opencode-ai` 还是 1.19.6，它从不把 subagent 的权限请求发出来，那一轮就永远停在那里。2.4.0 过不了 `check`。2.x 不在 npm 上，要用官网的安装脚本。所以从 npm 装的人会看到“版本太旧”。
- **Grok Build**：1.0.116 和 1.0.120 都过了，更早的没试。
- **Oh My Pi**：19.0.0 过不了 `check`。
- **Antigravity CLI**：厂商只提供最新版下载，测不了更早的。文档说 1.5.0 起有 ACP `[文档]`。

## ACP 用不用官方的库

不用它的连接，只在测试里用它的类型。

- `agent-client-protocol` 5.10.0 的连接是一组 async actor，要自己读写 `AsyncRead` 和 `AsyncWrite`。Condr 的适配器不碰进程的输入输出，套不进去。
- 它的类型遇到不认识的取值会悄悄换成默认值，遇到不认识的 `sessionUpdate` 则整帧失败，而 ADR 0115 要求不认识的东西照样显示出来。旧的 `models` 和 `session/set_model` 它也没有，Grok Build 和 Antigravity 还在用。
- 所以适配器直接读 JSON。测试把写给 CLI 的每一行都用 `agent-client-protocol-schema` 读一遍再写出来，两边必须一样。

## 各 Agent 和规范不一样的地方

代码里不写 Agent 的名字，差别都是 `AcpSpec` 里的数据。录制的 README 列了读录制时容易漏的，下面是影响使用的。

| | OpenCode | Grok Build | Oh My Pi | Antigravity |
| --- | --- | --- | --- | --- |
| 拒绝权限之后 | 这一轮结束 | 这一轮结束 | 接着做 | 这一轮结束 |
| “以后都允许” | 有 | 有 | 有 | 没有 |
| 一轮当中再发一条 | 报错 | 排队 | 打断前一条 | 排队，前一条的请求先返回 |
| 在后台的 subagent | 总在后台，不说何时结束 | 有自己的通知 | 做完了这一轮才结束 | 做完了这一轮才结束 |
| 后台有了结果 | 另起一轮 | 另起一轮 | 还在这一轮里 | 还在这一轮里 |
| 信任文件夹 | 没有这回事 | 在 ACP 里问 | 没有这回事 | ACP 里不问，直接跑文件夹里的 hooks 和 MCP 服务器 |

- **一轮当中再发一条**四家各不相同，所以 ACP 的 Chat 不能把消息插进正在进行的一轮，只能排队。
- **Antigravity 的信任**：终端会问，答案记在 `~/.gemini/antigravity-cli/settings.json` 的 `trustedWorkspaces` 里，一个文件夹一条，不管子文件夹。Condr 在开始之前读它，没有就先问，信任了就写进去。
- **Grok Build 的信任**：文件夹里有自己的设置，或者主目录里装了 hooks（Condr 的也算），它才问。没信任的文件夹也能聊，只是 MCP 服务器、hooks 和 LSP 不开，信任之后才开。
- **以 `/` 开头但不是命令的消息**：ACP 没有办法标出来，四家都会当命令。前面加一个零宽空格就不当了，也看不见。
- **重新打开的对话比当时少**：四家的 `session/load` 都会漏东西，比如被中断的工具调用、图片、思考、subagent 做过什么。最后一件事不是回答的那一轮，结果记作“不知道”。
- **文件夹没了的对话**：只有 Antigravity 能换一个文件夹接着聊。OpenCode、Grok Build 和 Oh My Pi 的 `session/load` 都会拒绝，Chat 里能看到原因；Grok Build 按文件夹存对话，所以它说的是“找不到”。
- **子 Agent 说的话**：OpenCode 只在主回答还没结束时转来，之后只剩权限请求，所以慢一点的机器上一句也看不到。
- **待办**：OpenCode 2.x 没有这个工具。Antigravity 的 `update_steps` 目前只显示成普通的工具调用，没有画成待办列表。

## 交接

`chat_e2e.py handover` 走完整份清单：终端里一轮、Chat 里一轮、换模型、回终端，两个方向各失败一次再回来，一共六轮，每一轮都检查模型收到了前面的全部内容，每次交接都检查旧的进程和它起的 MCP 服务器都没了。

- **Grok Build、Antigravity**：全部通过，在 Chat 里选的模型也带到了终端。2026-12-26 起 `hands_over` 是 `true`；Linux 和 Windows 上 2026-12-27 在 CI 里通过。
- **OpenCode**：有两处不通过。Condr 的插件写在 `tui.json` 里，2.x 的终端改用 `cli.json`，不加载它，所以不报会话 ID，从终端切不过来。另外 2.x 的终端都连到一个后台服务（`opencode serve --service`），对话和 MCP 服务器都在那里跑，终端退出后它还在；加 `--standalone` 启动就没有。对话本身两边都看得到，也记得住。
- **Oh My Pi**：终端把 MCP 服务器放在一个后台进程（`__omp_worker_daemon`）里跑，终端退出后还要留一分钟左右。其余都通过。

## Windows

2026-12-27 在一台 Windows 11 上，Claude Code 2.1.358、Codex 0.177.4：

- `handover` 和 `back` 都通过。
- `check` 和 macOS 上的录制比，Condr 要用的都在。Codex 没设 `[windows] sandbox` 时按只读跑，每条命令都要批准；设成 `unelevated` 后，改文件仍然每次都问，PowerShell 的命令里也认不出路径。这几个剧本和 `cut`（Windows 没有 SIGTERM）在 Windows 上不比。`held` 要建符号链接，没有管理员权限时做不到。
- Grok Build、Oh My Pi、Antigravity CLI、OpenCode 在 CI 的 Windows Server 上 `check` 通过。
- Codex 用 PowerShell 跑命令，报来的是 `"C:\\…\\pwsh.exe" -Command '…'`，Condr 只显示里面的命令。
- Codex 启动时的设置警告说两遍，一遍是 `configWarning`，一遍是 `warning`，字一样，Condr 只留一条。
- Antigravity CLI 1.3.5 没有 `acp`，Chat 和“以前的会话”都会说需要 1.6.4。

## 没有验证的

- 用真账号、真模型。
- OpenCode、Grok Build、Oh My Pi 更早的版本里，哪一个是第一个能用的。
