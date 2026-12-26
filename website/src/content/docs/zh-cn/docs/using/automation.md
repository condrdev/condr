---
title: Agent 编排
description: 环境变量注入、Condr Skill 安装、命令行多 Agent 编排，以及提示词示例
---

在 Condr 终端 Pane 中运行的 Agent 可通过 `condr` 命令行工具操作 Workspace、Tab、Pane 与其他 Agent，实现多 Agent 协同、跨设备调度与自动化编排。

## 工作方式

进程在 Condr 的终端 Pane 中运行，或由[对话](/zh-cn/docs/using/chats/)中的 Agent 启动时，Server 会自动注入以下环境变量：

- `CONDR_ENV=1`：标识当前运行于 Condr Pane 中。
- `CONDR_PANE_ID`：当前 Pane 的编号。
- `CONDR_SOCKET_PATH`：连接本机 Condr Server 的 Socket 路径。
- `CONDR_BIN_PATH`：`condr` 可执行文件的绝对路径。
- `CONDR_WORKSPACE_ROOT`：当前 Workspace 的根目录。
- `CONDR_REPOSITORY_ROOT`：Worktree Workspace 所属仓库的根目录，供 Setup 脚本复制或链接文件。

在 Pane 中直接运行 `condr` 命令（例如 `condr pane split`）默认作用于当前 Workspace 与 Tab。除 `pane read` 输出纯文本外，其余命令默认输出 JSON，便于 Agent 解析。

## Condr Skill

Condr Skill 向 Agent 提供使用 `condr` 命令行工具的操作说明。

- **界面与命令行安装**：前往 **设置 › Agent 集成**（Settings › Agent integrations），在 **Condr Skill** 一栏点击 **安装**（Install）；远程设备可在其自身的设置页中安装。也可在终端运行：

  ```sh
  condr agent skill install
  ```

  Condr 会将内置 Skill 写入共享目录 `~/.agents/skills/condr/`（多数 Agent 均从此目录读取）；若 Claude Code 与 CodeBuddy Code 位于 `PATH` 中，还会同步写入各自的 skills 目录。安装不依赖网络、Node 或 git。之后每次 Server 启动都会将 Skill 更新至当前 `condr` 版本；运行 `condr agent skill status` 查看各 Agent 的状态，运行 `condr agent skill uninstall` 移除所有副本（移除后不再自动写入）。
- **手动导出**：如需手动注入提示词，运行以下命令直接输出完整的 Skill 内容：

  ```sh
  condr --skill
  ```

:::tip
在沙箱环境中运行 Agent 时，需确保沙箱允许访问 `CONDR_SOCKET_PATH` 指定的 Socket 路径。
:::

## 命令行编排

### Pane 与 Agent

- **Pane 与 Tab 创建**：

  ```sh
  condr pane split --direction right
  condr tab create
  ```

- **Agent 启动与命名**：在空闲 Pane 中启动指定 Agent 并命名，便于后续调用：

  ```sh
  condr agent start reviewer --kind claude --pane 12
  ```

- **提示发送与状态等待**：加上 `--wait` 参数后，命令会阻塞直到 Agent 进入 `idle`、`done`、`blocked` 或 `error` 状态；也可单独运行 `condr agent wait` 等待状态变化：

  ```sh
  condr agent prompt reviewer "审查 src/auth.rs 的改动，列出潜在问题" --wait
  condr agent wait reviewer
  ```

- **输出读取与输入发送**：

  ```sh
  condr pane read 12 --lines 50
  condr pane run 12 "npm test"        # 粘贴命令并按回车
  condr pane send-keys 12 enter       # 发送指定按键（如 enter、esc、ctrl+c）
  ```

:::note
`agent start`、`agent wait` 与 `--wait` 的前提是 Agent 能够上报状态（使用支持 Program Status Protocol 的版本，或已安装 Hook，参见 [Agent 集成](/zh-cn/docs/using/agents/#状态来源与-hook)）。仅识别级别的 Agent（Goose、MiniMax Code）会使等待命令立即返回 `agent_reports_no_state` 错误；其他尚未上报状态的 Agent 会使等待命令超时。
:::

### 对话

以 `--chat` 启动的 Agent 在[对话](/zh-cn/docs/using/chats/)中运行，回答以 JSON 返回，无需解析终端输出：

```sh
condr agent start reviewer --kind claude --pane 12 --chat
condr agent prompt reviewer "审查 src/auth.rs 的改动" --wait   # 返回 .outcome 与 .answer
condr agent requests reviewer                                  # 查看其等待回答的请求
condr agent answer reviewer <请求 id> --allow
```

Agent 工作期间发出的消息会排队。消息、回答与中断无论来自用户、脚本还是其他 Agent，效果相同，对话中会注明发送者。`agent prompt --replace` 可[编辑](/zh-cn/docs/using/chats/#编辑消息)以前的消息，`agent fork` 可从同一段会话打开另一个对话。

### 独立 Worktree

运行 `condr worktree create <分支> --from origin/main --agent <kind> --prompt "…"` 可为每个 Agent 分配独立的 Git Worktree 检出并启动 Agent，避免并行修改互相覆盖，详见 [Worktree 与运行配置](/zh-cn/docs/using/worktrees/) 与 [CLI 参考](/zh-cn/docs/reference/cli/#worktree)。

### Task

运行 `condr task start` 可为已记录的待办 Task 打开 Workspace 或新建 Worktree 并启动 Agent，详见 [Tasks](/zh-cn/docs/using/tasks/) 与 [CLI 参考](/zh-cn/docs/reference/cli/#task)。

### Team

运行 `condr team start` 可按保存的 Role 启动 Team run，由 Leader 按需加入成员并在成员间传递消息，详见 [Team](/zh-cn/docs/using/teams/) 与 [CLI 参考](/zh-cn/docs/reference/cli/#team)。

### 跨设备调度

在命令组前添加 `--device` 选项可控制已保存的远程设备：

```sh
# 查看保存的远程设备列表
condr device list

# 在名为 build-box 的远程设备上列出 Workspace
condr --device build-box workspace list

# 查看所有设备上的 Workspace
condr workspace list --all-devices
```

`--device` 位于命令组之前，参数为侧边栏显示的设备名；设置 `CONDR_DEVICE` 环境变量后可省略该选项。`server`、`agent hooks` 与 `agent skill` 仅作用于本机，不接受 `--device`。

## 提示词示例

以下提示词可直接发送给主控 Agent：

### 并行调查与汇总

```text
在这个 Workspace 里用 condr 打开三个 Pane，各启动一个 claude。
一个追踪请求的处理路径，一个检查测试覆盖，一个查找相关的历史回归。
三者均不要修改文件。待三个 Agent 均完成后，读取它们的输出，合并为一份完整的报告给我。
```

### 代码编写与实时审查

```text
用 condr 在旁边打开一个 Pane 并启动 codex，将其命名为 reviewer。
接下来每当我让你完成一项代码改动后，将代码 Diff 发给 reviewer 进行审查，待其完成后将审查意见汇总汇报给我。
```

### 远程设备测试与修复

```text
用 condr --device build-box 在该远程机器的 ~/code/app 目录下打开 Workspace，
启动 claude 并让其运行完整测试套件与修复失败项。待其完成后将最终结果读取返回。
```

### 构建日志监控与修复

```text
用 condr 在左侧 Pane 运行 npm run dev，在右侧 Pane 通过 condr pane read 监控左侧日志。
一旦检测到编译报错，立即提取报错信息并开始修复代码。
```
