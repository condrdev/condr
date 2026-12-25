---
title: Worktree 与运行配置
description: Managed Worktree 的创建、环境准备与移除，运行配置，以及 condr.toml 格式
---

多个 Agent 在同一目录修改代码容易互相覆盖改动。Git Worktree 为同一仓库提供另一份独立检出与分支，每个 Agent 使用各自的检出，仓库原目录保持不变。

## 创建

在侧边栏右键仓库的 Workspace，选择 **创建 Worktree**（Create Worktree）；也可以在 [Git Graph](/zh-cn/docs/using/changes/#git-graph) 中右键分支，选择 **从“…”新建 Worktree**（New Worktree from '...'）。

- **起点**（From）：新 Worktree 开始的分支。默认为仓库当前所在分支，也可选择其他本地分支或 `origin/main` 等远程分支；已被其他 Worktree 检出的分支旁会标注所在文件夹。
- **新分支**（New branch）：输入分支名时从起点新建分支；取消勾选则直接检出起点分支本身，前提是该分支未被其他文件夹检出。直接检出的远程分支会建立一个跟踪它的本地分支。
- **远程分支获取**：对话框打开时，Condr 在后台于仓库所在设备上运行 `git fetch`，使用该设备上用户自己的密钥、凭据与代理配置。获取失败时，起点下方会显示原因，远程分支保持上次获取的状态。
- **名称**（Name）：Worktree 的文件夹名称。默认将分支名中的 `/` 替换为 `-`，可手动修改。
- **位置**（Location）：Worktree 的存放目录。默认为仓库旁的 `<仓库名>.worktrees`，可通过 Server 配置项 `worktree_root` 修改。Condr 会记住每个仓库上次选择的位置。
- **打开为**（Opens as）：终端或[对话](/zh-cn/docs/using/chats/)，默认与 **新建 Tab 时打开**（New tab opens）的设置一致。需要运行 **Setup** 时，对话在其成功后打开。

点击 **创建并打开 Worktree**（Create and Open Worktree）后，新 Worktree 会作为独立 Workspace 打开并列在仓库下方。

## 环境准备

新创建的 Worktree 仅包含已提交的文件。在侧边栏右键仓库的 Workspace 或其任意 Worktree，选择 **打开设置**（Open Settings），或前往 **设置 › Workspace**（Settings › Workspaces），可配置新 Worktree 的准备工作。

- **复制到新 Worktree 的文件**（Files to copy into new worktrees）：指定需要从仓库目录复制的被忽略文件，保存为 `.worktreeinclude`。仅复制被 Git 忽略的文件；目录整体复制；Worktree 中已有的文件保留不动。未被任何模式匹配的被忽略目录不会向内查找。例如 `build/` 被忽略、模式只写了 `build/keep.txt` 时，该文件不会被复制。
- **Setup 与 Teardown**：**Setup** 在新 Worktree 的第一个终端中运行（输出保留在该终端中）；**Teardown** 在移除 Worktree 前运行。两者保存在仓库根目录的 `condr.toml` 中。
- **命令确认**：创建 Worktree 对话框底部折叠的 **复制本地项目配置**（Copy local project setup）会列出 **复制 .worktreeinclude 中列出的文件**（Copy files listed in .worktreeinclude）与 **运行 Setup**（Run setup），并展示完整 Setup 命令：
  - 已确认过的 Setup 默认勾选；在设置中保存会确认对应命令。
  - Setup 通过其他方式变更（例如拉取更新）后默认不勾选，勾选即表示确认当前显示的 Setup。
  - Teardown 单独确认，在移除 Worktree 的对话框展示该命令时确认。
  - 对话框打开后文件若再次变化，Setup 会被跳过，移除操作会被拒绝。
- **与 Agent 启动的先后**：在 Worktree 中启动的 Agent 会等待 Setup 运行完成。Setup 失败时 Agent 不会启动，Worktree 会保留供排查。

:::note
Condr 通过 [Shell 集成](/zh-cn/docs/using/terminal/#shell-集成) 判断 Setup 何时结束。停用 Shell 集成或使用不受支持的 Shell 时，Setup 不会自动运行，终端中会显示需手动执行的命令。
:::

## 变更对比

**变更**（Changes）视图会将 Worktree 与其基准分支对比，并显示双方各自多出的提交数，例如 `领先 3 · 落后 12`。落后于基准分支时，可让 Agent 将基准分支合并进来。

## 打开已有 Worktree

右键仓库的 Workspace，选择 **打开已有 Worktree**（Open Existing Worktree），对话框会列出该仓库的其他检出（包括通过 `git worktree add` 创建的目录）。点击 **浏览…**（Browse…）可选择任意文件夹。Condr 不会删除并非由 Condr 创建的 Worktree。

## 移除

右键 Managed Worktree 的 Workspace，选择 **移除 Worktree**（Remove Worktree）。

- **对话框内容**：列出将被删除的文件夹、存在未提交或未跟踪改动的文件，以及对应分支；未勾选 **删除分支**（Delete the branch）时分支保留。选择 **仍然移除**（Remove anyway）时，列出的未提交或未跟踪改动会丢失。
- **分支处理**：勾选 **删除分支** 会同时删除该分支。分支中没有基准分支缺少的提交时默认勾选；无法删除的分支会保留并提示原因。
- **Teardown 失败**：仓库的 Teardown 会先运行。运行失败时 Worktree 保留，对话框提供 **跳过 teardown 移除**（Remove without the teardown）选项。

## 运行配置

仓库的常用命令（例如开发服务器）可通过标题栏 **在 … 中打开**（Open in）按钮左侧的运行配置控件管理。Worktree 运行其所属仓库的配置。

- **选择与运行**：在列表中选择配置后点击 `▶`，命令会在以该配置命名的 Tab 中运行。首次运行需要确认，命令启动前按钮显示旋转状态。
- **重新运行与停止**：运行期间点击 `⟳` 重新运行，点击 `■` 发送 `Ctrl + C` 停止；再次点击 `■` 会关闭该 Tab。多个配置同时运行时，`■` 显示运行数量并展开菜单，可停止单个配置或选择 **全部停止**（Stop All）。
- **多个实例**：配置运行期间再次执行时，默认会询问是否 **停止并重新运行**（Stop and Rerun），对话框中可勾选 **不再询问**（Do not ask again）。勾选 **允许多个实例**（Allow multiple instances）后，再次运行会新建 Tab 并行运行。
- **编辑入口**：可通过列表底部的 **编辑配置**（Edit Configurations）、**搜索**（Search）中的 **运行**（Run）与 **编辑运行配置**（Edit run configurations），或 **设置 › Workspace** 添加与修改配置。

:::note
运行状态的检测依赖 [Shell 集成](/zh-cn/docs/using/terminal/#shell-集成)。未启用 Shell 集成的 Shell 只会切换到对应 Tab。
:::

## condr.toml

`condr.toml` 与 `.worktreeinclude` 均存放在仓库根目录。Condr 直接读取仓库目录中的当前内容，修改无需提交即可应用于下一个 Worktree；提交到仓库可与团队共享。

```toml
[worktree]
setup = "pnpm install"
teardown = "pnpm clean"

[run]
dev = "pnpm dev"
worker = { command = "pnpm worker", parallel = true }

[windows.worktree]   # Windows 上替代 [worktree] 中的同名命令
setup = "pnpm install"

[windows.run]        # Windows 上替代 [run] 中的同名命令
dev = "pnpm dev"
```

- **执行环境**：`condr.toml` 中的命令在 macOS 与 Linux 上由 `sh` 执行，在 Windows 上由 PowerShell 执行，与用户配置的默认 Shell 无关。
- **`[run]` 写法**：普通配置写作 `名称 = "命令"`；需要并行运行多个实例时写作 `名称 = { command = "命令", parallel = true }`。
- **`.worktreeinclude` 语法**：每行一个模式，语法与 `.gitignore` 相同，例如 `.env*` 或 `node_modules/`。

## 命令行

```bash
condr worktree create fix-login --from origin/main --trust --agent claude --prompt "修复登录跳转"
```

上述命令会创建 Worktree、运行 Setup，并在其中启动 Agent、发送第一条提示。不加 `--trust` 时，未确认的 Setup 会被跳过。其余操作通过 `condr worktree list`、`condr worktree open` 与 `condr worktree remove` 执行，参数说明见 [CLI 参考](/zh-cn/docs/reference/cli/#worktree)。
