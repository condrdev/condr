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
| Oh My Pi | ACP v1 | 19.8.14、19.9.1 | 19.8.14 | 通过 | 不通过：终端退出后 MCP 服务器还在 |
| Antigravity CLI | ACP v1 | 1.6.4 | 1.6.4 | 通过 | macOS、Linux、Windows 通过 |
| Qwen Code | ACP v1 | 0.34.0 | 0.34.0 | 通过（macOS） | macOS 通过，等 Linux 和 Windows |
| Kimi Code | ACP v1 | 2.11.1、2.12.0 | 2.11.1 | 通过（macOS） | macOS 通过，等 Linux 和 Windows |
| CodeBuddy Code | ACP v1 | 2.192.0 | 2.192.0 | 通过（macOS） | 不做 |
| MiMo Code | ACP v1 | 0.1.18 | 0.1.18 | 通过（macOS） | 不通过：换了没用过的模型带不到终端 |
| MiniMax Code | ACP v1 | 0.9.3 | 0.9.3 | 通过（macOS） | 不做 |
| Qoder CLI、Qoder CLI CN | ACP v1 | 1.2.7，没登录；1.2.9 | 1.2.7 | 只测了一半：国际版 1.2.9 登录后能打开对话，账号没有额度，没发过消息；CN 版没测 | 不做 |

Copilot、Goose、Vibe、Kilo 在这一阶段之后逐个开。Cursor 和 Pi 没有 ACP。

## 怎么测的

- 没有登录任何账号，没有花钱。CLI 用自己的临时主目录，除了 `127.0.0.1` 上的假模型，别的网络都不通。
- 都在 macOS（arm64）上跑过。OpenCode、Grok Build 1.0.116、Oh My Pi 和 Antigravity CLI 还在 Linux（Ubuntu 24.04 容器，arm64，完全断网）上用 `check` 跑过全部剧本，都通过。2026-12-27 起 `.github/workflows/chat.yml` 每天在 Ubuntu、Windows Server 和 macOS 上拿它们的最新版跑 `check`，再跑 Claude Code、Codex、Grok Build、Antigravity 的 `handover` 和前两个的 `back`；它只警告，要看日志里的 `FAILED`。Windows 11（x64）上还跑过 Claude Code 2.1.358 和 Codex 0.177.4，见下面“Windows”。
- `script/chat-e2e/chat_e2e.py record` 按剧本对话，存成 `crates/condr-server/tests/chat_recordings/` 里的录制；`check` 拿今天的 CLI 和录制比；`handover` 用真的 Server 在一个 Pane 里来回交接。
- 开放清单里“Server 重启后接着聊”分两半：剧本 `resume` 是真的 CLI 换一个进程接着聊；真的 Server 重启用的是替身 `fake-agent`，它放的是上面的录制。
- **Qoder CLI 没有录制**：没登录时 `session/new`、`session/list`、`session/load` 都只答“要登录”，也接不了假模型。所以它和规范的差别是从 1.2.7 的代码里读出来的 `[推断]`，适配器的测试照着代码写了几条它会发的消息。两个版本没登录时的 `initialize` 除了名字和登录方式都一样，`_meta` 里用的键也一样，共用一份 `AcpSpec`，只有信任列表的文件不同。国际版没有人测。
- 假模型怎么接：OpenCode、Oh My Pi 在配置里加一个 provider，Grok Build 在 `config.toml` 里加 `[model.<名字>]`，三个都说 Anthropic Messages。Antigravity CLI 用 Gemini API：`settings.json` 写 `"modelProvider": "gemini"`，环境变量给 `GEMINI_API_KEY` 和 `GOOGLE_GEMINI_BASE_URL` `[文档]`。ADR 0115 原来猜它接不了假模型，猜错了。Qwen Code 在 `settings.json` 的 `modelProviders.openai` 里写模型和 `baseUrl`，说 Chat Completions。Kimi Code 在 `config.toml` 里写 `[providers.<名字>]` 和 `[models.<名字>]`，`type = "anthropic"` 时说 Anthropic Messages。CodeBuddy Code 在 `~/.codebuddy/models.json` 里写模型和 `url`，说 Chat Completions，环境变量 `CODEBUDDY_API_KEY` 随便给一个值就算登录了。MiMo Code 和 OpenCode 一样在配置里加一个 provider，文件是 `~/.config/mimocode/mimocode.json`。MiniMax Code 在 `~/.minimax/config.yaml` 的 `custom_provider` 里加一个，`api: anthropic-messages`。

## 最低版本为什么是这些

- **Claude Code**：2.1.296 起握手的回答里才有 `claude_code_version`，更早的认不出版本；2.1.285 的记录里也没有权限请求的回答，重新载入后就看不到了。用 2.1.296 重录全部剧本再跑适配器的测试，差别只在措辞、模型名、时间和编号，交接清单也通过。那时 npm 的 `stable` 是 2.1.352。
- **Codex**：0.165 起有 `--no-daemon`。用 0.165.0 重录后同样只差措辞、顺序和默认的推理强度，交接清单通过；有两个剧本录不出来：它只在 Plan 模式里提问，`by-itself` 会停不下来。
- **OpenCode**：npm 上的 `opencode-ai` 还是 1.19.6，它从不把 subagent 的权限请求发出来，那一轮就永远停在那里。2.4.0 过不了 `check`。2.x 不在 npm 上，要用官网的安装脚本。所以从 npm 装的人会看到“版本太旧”。
- **Grok Build**：1.0.116 和 1.0.120 都过了，更早的没试。
- **Oh My Pi**：19.0.0 过不了 `check`。
- **Qwen Code**、**Kimi Code**、**CodeBuddy Code**、**MiMo Code**、**MiniMax Code**、**Qoder CLI**：都是测的时候的最新版，更早的没试。
- **Antigravity CLI**：厂商只提供最新版下载，测不了更早的。文档说 1.5.0 起有 ACP `[文档]`。

## ACP 用不用官方的库

不用它的连接，只在测试里用它的类型。

- `agent-client-protocol` 5.10.0 的连接是一组 async actor，要自己读写 `AsyncRead` 和 `AsyncWrite`。Condr 的适配器不碰进程的输入输出，套不进去。
- 它的类型遇到不认识的取值会悄悄换成默认值，遇到不认识的 `sessionUpdate` 则整帧失败，而 ADR 0115 要求不认识的东西照样显示出来。旧的 `models` 和 `session/set_model` 它也没有，Grok Build 和 Antigravity 还在用。
- 所以适配器直接读 JSON。测试把写给 CLI 的每一行都用 `agent-client-protocol-schema` 读一遍再写出来，两边必须一样。

## 各 Agent 和规范不一样的地方

代码里不写 Agent 的名字，差别都是 `AcpSpec` 里的数据。录制的 README 列了读录制时容易漏的，下面是影响使用的。

| | 拒绝权限之后 | “以后都允许” | 一轮当中再发一条 | 在后台的 subagent | 后台有了结果 | 信任文件夹 |
| --- | --- | --- | --- | --- | --- | --- |
| OpenCode | 这一轮结束 | 有 | 报错 | 总在后台，不说何时结束 | 另起一轮 | 没有这回事 |
| Grok Build | 这一轮结束 | 有 | 排队 | 有自己的通知 | 另起一轮 | 在 ACP 里问 |
| Oh My Pi | 接着做 | 有 | 打断前一条 | 做完了这一轮才结束 | 还在这一轮里 | 没有这回事 |
| Antigravity | 这一轮结束 | 没有 | 排队，前一条的请求先返回 | 做完了这一轮才结束 | 还在这一轮里 | ACP 里不问，直接跑文件夹里的 hooks 和 MCP 服务器 |
| Qwen Code | 这一轮结束 | 有 | 打断前一条 | 说一句做完了，做了什么不说 | 另起一轮 | 默认不问；文件夹里的 MCP 服务器在终端里批准过才开，ACP 里不会不问就跑它们或 hooks |
| Kimi Code | 接着做 | 有，管这一次会话 | 报错 | 2.12.0 起做完了会说，之前不说 | 另起一轮 | 只管 MCP 服务器：在终端里信任过才开，ACP 里不问也不开 |
| CodeBuddy Code | 这一轮结束 | 有 | 排队，后一条的请求先返回 | 做完了这一轮才结束 | 还在这一轮里 | ACP 里不问，直接跑文件夹里的 hooks；MCP 服务器要在终端里批准过才开 |
| MiMo Code | 这一轮结束 | 有 | 并进这一轮，后一条的请求马上返回 | 做完了这一轮才结束 | 还在这一轮里 | ACP 里不问，直接跑文件夹里的 MCP 服务器和插件 |
| MiniMax Code | 接着做 | 有 | 排队 | 做完了这一轮才结束 | 还在这一轮里 | 没有这回事；文件夹里的 MCP 服务器要用 `mcode mcp approve` 批准，hooks 要在它的设置里打开，否则 ACP 里也不跑 |
| Qoder CLI `[推断]` | 接着做 | 有 | 排队 | 没看出来 | 另起一轮，不说何时结束 | ACP 里不问，直接跑文件夹里的 hooks 和 MCP 服务器，要在终端里批准的那些也跑 |

- **一轮当中再发一条**各家不同，所以 ACP 的 Chat 不能把消息插进正在进行的一轮，只能排队。
- **Antigravity 的信任**：终端会问，答案记在 `~/.gemini/antigravity-cli/settings.json` 的 `trustedWorkspaces` 里，一个文件夹一条，不管子文件夹。Condr 在开始之前读它，没有就先问，信任了就写进去。CodeBuddy Code 也一样，记在 `~/.codebuddy/settings.json` 的 `trustedDirectories` 里，写成 `路径/**` 的那条连子文件夹一起算。它的 `trustAll` Condr 不看，会多问一次。MiMo Code 记在 `~/.local/share/mimocode/trusted-workspaces.json` 的 `trustedPaths` 里，一条管它下面所有的文件夹；用 `MIMOCODE_HOME` 或 `XDG_DATA_HOME` 挪了位置的，Condr 会多问一次。Qoder CLI 记在 `~/.qoder/settings.json`（CN 版是 `~/.qoder-cn/settings.json`）的 `permissions.trustDirectories` 里，也是一条管下面所有的；用 `QODER_CONFIG_DIR` 挪了位置的，Condr 同样会多问一次。
- **Grok Build 的信任**：文件夹里有自己的设置，或者主目录里装了 hooks（Condr 的也算），它才问。没信任的文件夹也能聊，只是 MCP 服务器、hooks 和 LSP 不开，信任之后才开。
- **以 `/` 开头但不是命令的消息**：ACP 没有办法标出来，都会当命令。前面加一个零宽空格就不当了，也看不见。
- **重新打开的对话比当时少**：各家的 `session/load` 都会漏东西，比如被中断的工具调用、图片、思考、subagent 做过什么。最后一件事不是回答的那一轮，结果记作“不知道”。
- **文件夹没了的对话**：只有 Antigravity 和 CodeBuddy Code 能换一个文件夹接着聊。OpenCode、Grok Build、Oh My Pi 和 Qwen Code 的 `session/load` 都会拒绝，Chat 里能看到原因；Grok Build 和 Qwen Code 按文件夹存对话，所以说的是“找不到”。
- **子 Agent 说的话**：OpenCode 只在主回答还没结束时转来，之后只剩权限请求，所以慢一点的机器上一句也看不到。
- **Kimi Code 的参数来得早**：模型写参数的时候，它把写到一半的 JSON 当成这次调用的内容发来，`rawInput` 要等开始执行才有。请求权限在执行之前，写文件的请求里又没有要写的内容，所以 Condr 从那段 JSON 里读出参数，请求里才看得到完整的命令和内容。
- **Kimi Code 换不了文件夹**：`session/load` 给它另一个文件夹，它说好，却还在原来的文件夹里干活，没了就重新建一个。所以原来的文件夹没了的对话，Condr 不让它换地方继续，并说明原因。
- **Kimi Code 的 subagent** 做过什么它不说，只在要权限时来问。
- **Kimi Code 的压缩**：2.11.1 在后台做，`/compact` 马上就返回，做完了它自己起一轮说一声；2.12.0 在这一轮里做完。
- **Kimi Code 的提问**从 2.12.0 起可以写自己的话：每个问题旁边多一个 `<问题>_other` 字段，Condr 不当成另一个问题，填了就用它。
- **CodeBuddy Code 不列以前的对话**：它没有 `session/list`，所以“以前的会话”里没有它的。它在自己的客户端里用别的办法列，Condr 只用规范里有的。
- **CodeBuddy Code 不认识的对话**，它不报错，另开一个空的。Condr 看它一句以前的话也没讲，就说这个对话没有了。
- **CodeBuddy Code 不提问**：要客户端声明它自己的扩展（`_meta["codebuddy.ai"].question`），它才给模型提问的工具。Condr 不声明，模型就用普通的话来问。
- **CodeBuddy Code 的 ACP v2**：更新日志说支持，2.192.0 的 `--acp` 对 `protocolVersion: 2` 答的还是 1。
- **MiMo Code 出错时一声不响**：模型拒绝了（401），或者根本没登录，它照样说这一轮正常结束，一个字的原因也没有。它代码里把错误直接丢了，ACP 上没有别的地方能看到。Condr 看这一轮什么也没说、用掉的 token 是 0，就记作失败，说可能是没登录或者模型拒绝了。被中断的那一轮它也说正常结束，Condr 按同一个数字记作已中断。
- **MiMo Code 的 subagent** 做的事，它不说是谁做的，所以和主对话混在一起显示；重新打开之后就没有了。
- **MiMo Code 换不了文件夹**：`session/load` 给它另一个文件夹，它说好，之后发什么都没有回答，所以 Condr 也不让它换地方继续。
- **MiMo Code 的压缩**：`/compact` 的回答就是那份摘要，和普通的回答没有分别；重新打开之后 `/compact` 这条消息也不在了。
- **MiniMax Code 一件事有两行**：模型写一小段程序（`run_code`）去调用工具，它把程序和里面的每次调用都报出来，Chat 照样显示，一行是程序，一行是它跑的命令或改的文件。
- **MiniMax Code 的权限模式**（询问、自动、完全访问）是整个进程的，用的是它自己的类别，Chat 不显示，也改不了，要改 `~/.minimax/config.yaml` 的 `permissionMode`。没设的话是“自动”。在“询问”里它也只问有风险的命令：`git init`、`rm`、`git push` 直接跑，`sh -c`、`node -e`、`curl` 才问。
- **MiniMax Code 的改动**在 ACP 的 `diff` 里每行前面带着行号，照着画就错了，所以 Condr 用它结果里另给的那份 unified diff。
- **MiniMax Code 的 subagent** 做了什么不说，只有最后的结果。计划模式写完计划，用普通的表单问要不要开始做。
- **Qoder CLI 的命令输出** `[推断]`：当时给的是包在代码框里的文字，重新打开后给的是整条记录的 JSON。Condr 从 `rawOutput` 里取输出和读到的文件内容，两次显示一样；搜索、subagent 等别的工具，重新打开后还是那段 JSON。
- **Qoder CLI 的 subagent** `[推断]`：用了什么工具会报，但不说是谁用的，所以和主对话的混在一起；它说的话不报。
- **Qoder CLI 换不了文件夹** `[推断]`：`session/load` 按 ID 在所有项目里找，找到了就在对话原来的文件夹里干活，所以 Condr 也不让它换地方继续。
- **Qoder CLI 的提问**只能选它给的选项，不能写自己的话。
- **待办**：OpenCode 2.x 没有这个工具。Antigravity 的 `update_steps`、CodeBuddy Code 的 `TaskCreate` 和 `TaskUpdate`、MiMo Code 的 `task`、MiniMax Code 的 `todowrite` 目前只显示成普通的工具调用，没有画成待办列表。Qwen Code 的要在设置里打开 `tools.todoWrite.enabled`。
- **Qwen Code 的压缩命令叫 `/compress`**，在它报的命令里，所以 Chat 没有自己的“压缩”按钮，要在输入框里选。
- **Qwen Code 的命令输出**是写给模型的那一份，带着 `Directory`、`Exit Code` 和 `PGID`，别的 ACP 客户端里也是这样。
- **Qwen Code 在后台的 subagent 要权限时**，它自己直接拒绝，不来问；等着它做完的那种会问。
- **Qwen Code 的两个请求**，`craft/drainMidTurnQueue`（这一轮里还有没有别的消息）和 `_qwencode/start_turn`（它自己起了一轮），问的是客户端，不是人。Condr 回“不支持”，不显示，它照常往下做。

## 交接

`chat_e2e.py handover` 走完整份清单：终端里一轮、Chat 里一轮、换模型、回终端，两个方向各失败一次再回来，一共六轮，每一轮都检查模型收到了前面的全部内容，每次交接都检查旧的进程和它起的 MCP 服务器都没了。

- **Grok Build、Antigravity**：全部通过，在 Chat 里选的模型也带到了终端。2026-12-26 起 `hands_over` 是 `true`；Linux 和 Windows 上 2026-12-27 在 CI 里通过。
- **OpenCode**：有两处不通过。Condr 的插件写在 `tui.json` 里，2.x 的终端改用 `cli.json`，不加载它，所以不报会话 ID，从终端切不过来。另外 2.x 的终端都连到一个后台服务（`opencode serve --service`），对话和 MCP 服务器都在那里跑，终端退出后它还在；加 `--standalone` 启动就没有。对话本身两边都看得到，也记得住。
- **Oh My Pi**：终端把 MCP 服务器放在一个后台进程（`__omp_worker_daemon`）里跑，终端退出后还要留一分钟左右。其余都通过。
- **Qwen Code、Kimi Code**：macOS 上全部通过，2026-12-30。Linux 和 Windows 还没跑，所以 `hands_over` 还是 `false`；打开时把它们加进 `chat.yml` 的 `handover`。Qwen Code 的模型在 ACP 里叫 `名字(openai)`，终端的 `--model` 只认名字。
- **MiMo Code**：`--session` 恢复会话时不理会 `--model`，只看记录里最后用的是哪个。在 Chat 里换了模型、还没发消息就回终端，换的就丢了。其余都通过。
- **Qwen Code、Kimi Code 的“空闲”报早了**：启动后先报 `state=idle`，过 0.1 到 0.2 秒才开始收输入，这之间打进去的字会丢。人碰不到，`condr agent start` 之后马上 `condr agent prompt` 会碰到。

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
- Qoder CLI 的 Chat：发消息之后的一切只有代码为证，见上面。
- Qwen Code、Kimi Code、CodeBuddy Code、MiMo Code 和 MiniMax Code 在 Windows 上跑完全部剧本。2026-12-31 的 `chat.yml` 里，脚本每跑一个剧本就留下一个 CLI 进程，越跑越慢，到 60 分钟的上限也没轮到 MiniMax Code；脚本改好之后，只在一台 Windows 11 上跑过 CodeBuddy Code 和 MiMo Code 的 `answer`、`command`，都通过。Qwen Code 的 `busy` 和 `interrupt-command` 那次在 Windows 上没过，原因没查。
- 同一次在 Linux 上，Qwen Code、MiMo Code 和 MiniMax Code 全过；CodeBuddy Code 的 `subagent-background` 少一条工具调用的 `completed`，原因没查；Kimi Code 差在 2.12.0，已经重录，还没在 Linux 上再跑。
- OpenCode、Grok Build、Oh My Pi 更早的版本里，哪一个是第一个能用的。
