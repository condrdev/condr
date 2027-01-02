---
title: 手机端
description: iPhone 与 Android 手机端的系统要求、安装、配对、功能与限制，以及手机遗失处理
---

手机版 Condr（iPhone 与 Android）用于查看所有已配对电脑上的 Agent，将需要处理的 Agent 置于最前，并支持打开任意 Pane 进行查看与回复。iPhone 版已在 App Store 上架；Android 版以 APK 形式在 GitHub 单独发布，首个正式版时上架 Google Play。

## 要求

- 运行 iOS 26 或更高版本的 iPhone，或运行 Android 10 或更高版本的 Android 手机。
- 每台配对电脑运行 Condr 0.1.13 或更高版本。

## 安装

### iPhone

从 [App Store 安装 Condr](https://apps.apple.com/app/condr/id6822124264)。App 免费，在中国大陆和法国以外的地区提供；中国大陆正在备案中。

若已安装 TestFlight 测试版，请直接安装 App Store 版本将其覆盖：测试版不再更新。

### Android

1. 在手机上打开最新的 [Condr Companion 版本](https://github.com/condrdev/condr/releases?q=companion)，下载 `condr-companion-<版本>.apk`。
2. 打开下载的文件，按 Android 提示允许从浏览器安装。

更新时直接安装新版本 APK 即可：所有 APK 使用同一密钥签名，更新后保留已有的配对。

## 配对

1. 在电脑端 Condr 中打开 **设置 › 配对设备**（Settings › Pair device）。
2. 若 **添加手机或电脑**（Add a phone or computer）提示其他设备尚无法连接，点击 **允许连接**（Allow connections），然后点击 **重启**（Restart）。此操作会启用适用于各类网络环境的 Peer-to-peer，重启将停止该电脑上的所有 Pane 与 Agent。若手机可直接访问电脑的 IP 地址，也可改为在 **连接方式**（Connections）下启用 **Direct**。
3. 点击 **显示配对码**（Show pairing code）。
4. 在手机上轻点 **与电脑配对**（Pair with Your Computer），再轻点 **扫描二维码**（Scan Code），并为该电脑设置名称。

二维码限用一次，有效期 10 分钟。摄像头无法对焦时，轻点 **改为输入配对码**（Enter a Code Instead），输入二维码旁的配对码（若对方仅启用 Direct，还需填写电脑地址）；如需使用链接，轻点 **改为粘贴链接**（Paste a Link Instead），或直接将链接粘贴至配对码输入框，界面会自动切换。

未安装桌面应用的电脑可运行 `condr server invite`，在足够宽的终端中扫描输出的二维码或输入配对码；命令行启用 Peer-to-peer 或 Direct 的方式见 [远程连接](/zh-cn/docs/using/remote/)。若暂无可配对的电脑，可轻点 **扫描二维码** 下方的 **体验演示**（Try Demo）进入演示模式。

## 功能

- **Agents**：显示所有已配对电脑上的 Agent，顶部为 **Needs you** 列表，汇总处于 Blocked 或 Error 状态的 Agent 及其说明；轻点任意条目可打开对应的 Pane。
- **终端**：手机作为该终端的一个客户端窗口，按手机屏幕自动调整终端尺寸。在电脑端的该 Pane 中点击或输入时，终端尺寸恢复为电脑尺寸；在手机上退出该 Pane 后，数秒内自动恢复电脑尺寸。支持软键盘输入，键盘上方提供按键排（包含 `Escape`、`Tab`、`Shift + Tab`、`Control`、方向键、`Home`、`End`、`Page Up` 与 `Page Down`）；支持滑动滚动内容、轻点触发点击或打开链接，以及长按选中复制。
- **对话**：见 [手机上的对话](#手机上的对话)。
- **群聊**：见 [手机上的群聊](#手机上的群聊)。
- **Workspace 管理**：在 **设备**（Devices）中打开一台电脑，轻点 **+** 新建 Workspace，可打开文件夹、克隆仓库、新建文件夹，或从已打开的仓库新建 worktree；除克隆外，均可选择要启动的 Agent。轻点 Workspace 旁的 **…**（Android 为 **⋮**），或长按其名称，可新建终端、新建 worktree、重命名、置顶、关闭 Workspace 或移除 worktree。通过右上角菜单中的 **排序**（Reorder）调整顺序。所有更改会同步显示在电脑端。关闭终端可长按该终端，或使用终端页右上角的菜单。
- **不支持的操作**：拆分与排列 Pane、编辑文件以及管理任务仅可在电脑端完成。
- **App 锁**：启用后，App 启动时或切至后台超过 5 分钟再次返回时要求验证身份（iPhone 使用 Face ID、触控 ID 或锁屏密码，Android 使用指纹、人脸或锁屏密码）。此锁定默认停用，可在 App 内的 **设置**（Settings）中启用。
- **界面语言**：支持英文、简体中文、繁体中文与日文，默认跟随手机系统语言。可在 App 内的 **设置**（Settings）› **语言**（Language）中另选；Android 需 13 或更高版本。

## 手机上的对话

[对话](/zh-cn/docs/using/chats/)（Chat）在手机上与电脑端内容相同，并按手机屏幕排版。与终端不同，对话没有固定尺寸，在手机上打开不会影响电脑端。

- **开始**：在 Workspace 的菜单中选择 **新建对话**（New Chat）。新建 Workspace 或 Worktree 并启动 Agent 时，可在 **打开为**（Opens as）中选择 **对话** 或 **终端**（Terminal），并沿用上次的选择。
- **阅读**：对话中的各行与电脑上一致。轻点步骤行可列出其中的步骤，再轻点某一步可查看输出或 Diff。轻点缩略图可全屏查看图片，左右滑动可切换同一行中的其他图片。待办、子 Agent 与后台任务可从输入框上方的按钮列出；轻点子 Agent 或后台任务可查看输出，轻点 **■** 可将其停止。长按消息或回答可复制全文或选取其中一部分；长按消息还可[编辑](/zh-cn/docs/using/chats/#编辑消息)后重新发送，长按一轮的最后一个回答还可从那里[分叉](/zh-cn/docs/using/chats/#分叉会话)。
- **请求**：权限请求、问题与计划显示在输入框的位置。可先将其收起再输入，此时发送的消息会排队，不作为对请求的回答。正在输入时到达的请求先显示为一条细栏，避免将键盘上的点击误作回答。
- **建议**：一轮结束后，Agent [建议的下一条消息](/zh-cn/docs/using/chats/#消息)显示在空输入框的上方。轻点即可填入输入框，可直接发送，也可先修改。
- **发送**：Agent 工作时，发送按钮会在当前这一轮插话，仅 Claude Code 与 Codex 支持，其他 Agent 会将消息排入队列。长按该按钮可选择 **插话**（Steer）或 **排队**（Queue），也可在 App 设置的 **默认发送**（Default Send）中更改轻点时的作用。输入框为空时，该按钮用于中断 Agent。
- **附件、文件与命令**：**+** 可添加现拍的照片、相册中的照片或文件，并列出 Agent 的命令与 Skill。照片在上传前会缩小到 2000 像素以内。`/` 与 `@` 的用法与电脑端相同。
- **模式、模型与思考强度**：轻点输入框中的 Agent 图标。同一面板中还有快速模式与 Ultracode 的开关，并显示上下文的使用情况，也可 **压缩**（Compact）。
- **使用终端继续会话与以前的会话**：右上角的菜单可将对话中的会话转到终端（Continue in Terminal），或将终端中的会话转到对话（**使用对话继续会话**，Continue in Chat），Workspace 的菜单中有 **以前的会话**（Past Conversations）。条件与[电脑端](/zh-cn/docs/using/chats/#使用终端或对话继续会话)相同。

App 从后台返回后，标题处显示 **正在更新…**（Updating…），直到内容更新完毕。此时可以输入消息，更新完毕后再发送。

## 手机上的群聊

[群聊](/zh-cn/docs/using/teams/)（Group Chat）的页面与对话相同：所有人的消息都在其中，正在工作的成员显示在消息末尾。

- **开始**：在 Workspace 的菜单中选择 **新建群聊**（New Group Chat），再选择一个 Team。Team 的新建与编辑在电脑端进行。
- **发送**：消息发给谁的[规则](/zh-cn/docs/using/teams/#消息发给谁)与电脑端相同，并显示在输入框中。输入 `@` 可选择成员。长按一条消息可回复或复制。
- **成员**：轻点标题或显示其他成员在工作的那一行，可查看每个成员正在做什么；轻点某个成员可打开它自己的对话。**添加成员**（Add Member）与 **全部停止**（Stop All）也在这个面板中。
- **请求**：成员的请求显示在输入框的位置，并标明是哪个成员。

## 限制

- App 仅在打开时保持连接。Agent 完成、出错或需要用户输入时，App 通过推送接收通知；Android 端推送依赖 Google Play 服务，缺少该服务的设备仅在打开 App 时刷新。
- 手机不保存对话内容，离线时无法发送消息。
- 对话与群聊要求电脑端的 Condr 版本支持该功能，需要更新时 App 会给出提示。
- 通过 SSH 连接的电脑无法与手机配对，需使用 Peer-to-peer 或 Direct。
- 为新 worktree 选择的 Agent 会在其 setup 完成后启动。若 App 在此之前离开前台，需在终端中手动启动 Agent。
- 从手机关闭 Workspace 时，不会提示电脑端文件预览中尚未保存的内容。
- 仅支持手机屏幕，暂无 iPad 或平板布局。

## 手机遗失处理

在曾配对过的每台电脑上打开 **设置 › 配对设备**，点击该手机旁的 **取消配对**（Revoke），或运行 `condr server revoke <fingerprint 或前缀>`。更换新手机后，需作为新设备重新配对。
