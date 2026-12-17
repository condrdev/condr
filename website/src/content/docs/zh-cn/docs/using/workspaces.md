---
title: Workspace、Tab 与 Pane
description: 打开项目、用 Git Worktree 为 Agent 分配隔离分支，以及排布终端布局。
---

Workspace（工作区）是 Condr 管理项目的基本单位。一个工作区对应一个项目文件夹，你可以在其中通过分屏和多标签页运行多个终端或 Agent。

## 打开项目（Workspace）

- **界面打开**：在侧边栏点击 **新建 Workspace**（New Workspace），从三种方式里选一种；欢迎页也列出同样三项。
  - **打开项目**（Open Project）：打开已有的文件夹。本地直接选择，远程服务器上输入文件夹的绝对路径。
  - **克隆仓库**（Clone Repository）：粘贴仓库 URL，确认放在哪、文件夹叫什么，点 **克隆**（Clone）。Condr 建好文件夹、打开工作区，等 Shell 就绪后在第一个终端里输入 `git clone`。克隆就在那里用那台机器自己的 git、密钥和凭据运行，密码、主机指纹等提问直接在终端里回答，按 Ctrl+C 可以中止。
  - **新建目录**（New Directory）：在工作区所在的机器上新建一个空文件夹。
- **命令行打开**：在终端运行 `condr workspace create --cwd ~/code/my-app`，或用 `condr workspace clone <url> [<目录>]` 克隆到一个新文件夹。

### 识别项目状态

侧边栏的项目列表会直接显示状态：

- **项目名称**：默认显示文件夹名字，右键 → **重命名**（Rename）可重命名。
- **置顶**：右键 → **置顶**（Pin）让项目固定排在所属设备列表的最前面，名字后带一个图钉；**取消置顶**（Unpin）把它放回其余项目的最前面。把项目拖到已置顶的项目旁边，也会把它置顶。
- **Git 状态**：第二行显示当前分支，以及相对上游领先和落后的提交数，例如 `main ↑1 ↓2`。不在 Git 仓库里时显示 `no git`。
- **快捷操作**：右键 → **复制路径**（Copy Path）、**复制分支名**（Copy Branch Name）、**在 Finder 中打开**（Windows 上是文件资源管理器；仅限本机上的项目）或 **在新窗口中打开**（Open in New Window）。
- **折叠设备**：鼠标移到设备标题上，点名字前面的箭头，就能收起它下面的项目。折叠后，名字旁会按状态统计其中的 Agent；重启后仍然保持折叠；当前正在看的项目在它里面时，标题会高亮。

## 给每个 Agent 一个自己的 Worktree

几个 Agent 在同一个文件夹里干活，会互相踩到对方的改动。Git Worktree 是同一个仓库的另一份检出，用自己的分支，每个 Agent 各用一份，仓库自己的文件夹保持原样。

- **新建**：右键仓库的工作区 → **创建 Worktree**（Create Worktree），或者在 [Git Graph](/zh-cn/docs/using/changes/) 里右键一个分支 → **从“…”新建 Worktree**。**起点**（From）是开始的分支：默认是仓库当前所在的分支，也可以选其他本地分支或 `origin/main` 这样的远程分支；已被其他 Worktree 检出的分支旁边会显示那个 Worktree 的文件夹。在 **新分支** 里输入名字，就从起点新建一个分支；取消勾选新分支，则直接检出起点分支本身，前提是没有别的文件夹检出了它。对话框打开时，Condr 会在后台用你自己的 `git fetch` 获取远程分支，用的是你自己的密钥、凭据和代理；获取失败时，起点下方会写出原因，远程分支停留在你上次获取的状态。直接检出的远程分支会变成一个跟踪它的本地分支。
- **放在哪**：**名称** 是 Worktree 的文件夹名，默认是把分支名里的 `/` 换成 `-`，你也可以自己改；**位置** 是它所在的文件夹：默认在仓库旁边的 `<仓库名>.worktrees`，Server 配置里的 `worktree_root` 可以改；之后会记住你上次给这个仓库选的位置。它会作为一个独立的工作区打开，列在仓库下面。
- **审查**：Changes 会拿 Worktree 和它的起点分支比较，并显示两边各自多出的提交，例如 `领先 3 · 落后 12`。落后时，让 Agent 把基准分支合并进来。
- **打开已有的**：右键仓库的工作区 → **打开已有 Worktree**（Open Existing Worktree）会列出这个仓库的其他检出，包括用 `git worktree add` 建的；**浏览…** 可以选任意文件夹。Condr 不会删除不是它创建的 Worktree。
- **准备好再用**：新 Worktree 里只有已提交的文件。右键仓库的工作区（或它的某个 Worktree）→ **打开设置**（Open Settings），设定 Condr 在 Agent 启动前为每个新 Worktree 做的准备。同一页也在 **设置 → Workspace** 里：
  - **复制到新 Worktree 的文件**：列出要从仓库文件夹复制过来的被忽略文件，每行一个模式，写法同 `.gitignore`，例如 `.env*` 或 `node_modules/`。只复制 git 忽略的文件，文件夹整个复制，Worktree 里已有的文件保留不动。没有模式写到的被忽略文件夹不会往里找，所以被忽略的 `build/` 下的 `build/keep.txt` 不会复制。保存为 `.worktreeinclude`。
  - **Setup** 在新 Worktree 的第一个终端里运行（输出留在那个终端里）；**Teardown** 在 Condr 移除 Worktree 前运行。两者都保存在仓库的 `condr.toml` 里，这个文件还声明随时可以运行的命令，也可以手写：

    ```toml
    [worktree]
    setup = "pnpm install"

    [run]
    dev = "pnpm dev"

    [windows.worktree]   # Windows 上替代上面那条
    setup = "pnpm install"
    ```

    Condr 直接读取仓库文件夹里这两个文件的当前内容，所以改动不用提交就会用到下一个 Worktree；提交它们可以和团队共享。这些命令用 `sh` 运行（Windows 上用 PowerShell），和你自己用什么 shell 无关。创建 Worktree 底部折叠的 **复制本地项目配置**（Copy local project setup）会列出新 Worktree 会得到什么：**复制 .worktreeinclude 中列出的文件**，以及 **运行 Setup** 和它要运行的完整 setup，确认过的默认勾上。在设置里保存就等于确认了这些命令；setup 以其他方式改变时（比如 pull 之后），运行 Setup 默认不勾，勾上即确认显示的这段 setup。teardown 单独确认，在删除 Worktree 的对话框显示它时确认。对话框显示之后文件又变了，setup 会被跳过，删除会被拒绝。在 Worktree 里启动的 Agent 会等 setup 跑完，setup 失败时不启动，Worktree 保留下来供你查看。Condr 靠 [shell 集成](/zh-cn/docs/using/preferences/#shell-集成) 知道 setup 何时结束：关掉了它，或者用的 shell 它不支持时，setup 不会运行，终端里会显示要你自己运行的命令。
- **运行配置**：常用的命令（比如开发服务器）放在标题栏 **Open in** 左边：从列表里选一个，**▶** 会在以它命名的 Tab 里运行，第一次需要你确认，命令启动前按钮会转圈。运行中时 **⟳** 重新运行，**■** 用 Ctrl+C 停止它；再点一次 ■ 会关掉它的 Tab。运行中再次运行会先问你要不要停掉正在运行的那个，除非勾了 **允许多个实例**（Allow multiple instances），那样会再开一个 Tab。列表底部的 **编辑配置**、搜索里的 **运行** 和 **编辑运行配置**，以及 **设置 → Workspace**，都可以添加和修改运行配置。它们保存在仓库的 `condr.toml` 里，写在 `[run]` 下，例如 `dev = "pnpm dev"`；可以同时运行多个的写成 `dev = { command = "pnpm dev", parallel = true }`。Worktree 运行的是它所属仓库的配置。是否还在运行来自 shell 集成，没有 shell 集成的 shell 只会切到那个 Tab。
- **移除**：右键 Worktree 的工作区 → **移除 Worktree**（Remove Worktree）。对话框会写清要删掉什么：文件夹、有未提交或未跟踪改动的文件（选 **仍然移除** 时这些改动会丢失），以及分支——勾着 **删除分支** 就会一起删掉；分支里没有基准分支缺少的提交时，默认是勾上的；删不掉的分支会保留，并提示原因。仓库的 teardown 会先运行；运行失败时 Worktree 保留，Condr 会提供跳过 teardown 再移除的选项。
- **命令行**：`condr worktree create fix-login --from origin/main --trust --agent claude --prompt "修复登录跳转"` 会建好 Worktree，运行它的 setup，再在里面启动 Agent、发出第一条提示；不加 `--trust` 时，没确认过的 setup 会被跳过；`condr worktree list`、`open` 和 `remove` 负责其余操作。参见 [CLI 参考](/zh-cn/docs/reference/cli/#worktrees)。

## 划分与整理终端界面

### 多标签页（Tabs）

- **新建**：点击顶部 **+** 号新建标签页，每个标签页继承当前的工作目录。
- **整理**：右键标签页 → **重命名 Tab**（Rename Tab）可重命名，按住标签页可**拖拽排序**。

### 分屏布局（Panes）

点击 Pane 右上角的菜单：

- **分屏**：选择 **向右拆分**（Split Right）或 **向下拆分**（Split Down）。
- **放大专注（Zoom）**：选择 **切换放大**（Toggle Zoom），将当前分屏临时铺满整个窗口，再按一次恢复原样（适合查看长日志）。
- **调整位置**：直接按住分屏的标题栏**拖拽**，即可与旁边分屏交换位置或重新组合。
- **移到别的 Tab**：把分屏的标题栏拖到标签栏上，或在它的菜单中选择 **移到新 Tab**（Move to New Tab），它就有了自己的 Tab。把一个 Tab 拖到当前 Tab 的某个分屏上，整个 Tab 会放到这个分屏旁边；放在分屏边缘时就在那一侧拆分。把正在看的 Tab 拖到它自己分屏的边缘，它会和相邻的 Tab（右边那个，没有就左边那个）合并，并放在你松手的那一侧。

### Diff、Preview 和 Git Graph 也是 Pane

[Diff Pane、Preview Pane 和 Git Graph](/zh-cn/docs/using/changes/) 第一次打开时各占一个 Tab，之后再点别的文件，会在同一个 Pane 中显示，不管它在哪个 Tab。把这个 Tab 拖到终端上，就能在做出改动的 Agent 旁边审查它。它们和其他 Pane 一样可以拆分、放大和移动；拆分时会在项目根目录新开一个终端。

## 高效使用技巧

### 在终端中查找

按 `Cmd + F`（Windows 和 Linux 上是 `Ctrl + Shift + F`），或在 Pane 的菜单中选择 **查找**。Pane 右上角会出现查找框，输入的内容会在这个 Pane 的全部历史中查找，早已滚出屏幕的内容也包括在内：

- **高亮**：每个匹配都铺上一层略亮的底色，选中的那个以强调色打底、文字加粗；两者都跟随配色和深浅色。查找框显示匹配数，选中某个匹配后显示为 `3/17`，仍在查找时末尾带 `+`。
- **在匹配之间移动**：`Enter` 跳到上一个匹配，往历史里走；`Shift + Enter` 往回走。匹配不在屏幕上时才会滚动。
- **关闭**：`Esc` 或 **×** 结束查找，键盘回到终端。
- **匹配方式**：按纯文本匹配，英文字母不分大小写。需要正则表达式时，可以在命令行读出历史再筛选：`condr pane read <pane> --lines 5000 | grep -E '…'`。

查找属于 Pane，和它的滚动位置一样：另一个窗口显示同一个 Pane 时，看到的是同一个查找；在匹配之间移动会让这个 Pane 在所有显示它的地方一起滚动，手机 App 也一样。

### 向远程 Agent 发送截图

当你连接远程服务器跑 Agent 时，本地复制一张截图，直接在远程终端按下和本机给 Agent 粘贴图片相同的键。按键看你正在用的这台电脑，与远程 Device 无关：

- macOS / Linux：Ctrl+V
- Windows：Alt+V

Condr 会自动将图片传到服务器，并将远程图片路径粘贴到命令行中，直接供 Agent 读取。

### 把文件拖进 Pane

从 Finder 或文件资源管理器把文件拖到终端 Pane 上，它们的路径会输入到光标处，含空格时会加引号，可以直接交给 Agent 或你正在写的命令。从 **文件**（Files）列表拖出的文件和文件夹、从 **变更**（Changes）列表拖出的文件也一样，输入的是完整路径。拖到 Pane 上方时 Pane 会显示描边，松开后键盘焦点会移到这个 Pane。

拖到远程 Device 的 Pane 上时，文件会先上传到项目的 `.condr/drops/` 文件夹，全部传完后再输入它们在那里的路径，进度显示在右侧栏底部。传输期间连接断开的话，传输会中止，不会输入任何路径。这个文件夹不会进入 Git；重名时会加编号（`notes-2.txt`）；文件会一直保留，直到你删除。文件夹不能拖到远程 Pane 上。

### 打开终端里的超链接

按住按键并点击终端里的网址，即可用默认浏览器打开：

- **macOS**：`Cmd + 鼠标左键`
- **Windows / Linux**：`Ctrl + 鼠标左键`

### 强制选择文本

在运行 `vim` 或其他占用鼠标的终端程序时，按住 `Shift` 键再用鼠标拖拽，即可强行选中并复制终端文本。

### 终端里的图片

用 kitty 图形协议画图的程序，图片会直接显示在 Pane 里：yazi 的预览、`kitten icat`、viu、OpenCode 的图片预览、image.nvim、snacks.nvim、presenterm、timg，以及基于 ratatui-image 的程序。图片跟着文字滚动，动画会播放，远程 Device 和手机 App 上也一样能看到。

少数程序只看环境变量，需要手动告诉它们：

- **chafa**：`chafa -f kitty`
- **Codex**：目前在 Condr 里不画图，它只认环境变量里的 kitty、Ghostty 或 WezTerm。

不支持 Sixel 和 iTerm2 的图片协议。Windows 上程序运行在系统的控制台层（ConPTY）之后，它不会把协议的应答传回给程序，所以大多数程序会判断不支持，退回文字。
