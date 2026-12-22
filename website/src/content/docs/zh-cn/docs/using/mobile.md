---
title: 手机端
description: iPhone 与 Android 手机端的系统要求、安装、配对、功能与限制，以及手机遗失处理
---

手机版 Condr（iPhone 与 Android）用于查看所有已配对电脑上的 Agent，将需要处理的 Agent 置于最前，并支持打开任意 Pane 进行查看与回复。iPhone 版目前通过 TestFlight 公开测试；Android 版以 APK 形式在 GitHub 单独发布，首个正式版时上架 Google Play。

## 要求

- 运行 iOS 26 或更高版本的 iPhone，或运行 Android 10 或更高版本的 Android 手机。
- 每台配对电脑运行 Condr 0.1.13 或更高版本。

## 安装

### iPhone

1. 从 App Store 安装 [TestFlight](https://apps.apple.com/app/testflight/id899247664)。
2. 在 iPhone 上打开 [Condr 测试邀请](https://testflight.apple.com/join/6qQE7Pbx)，轻点 **Accept**，然后轻点 **Install**。

新测试版发布后可在 TestFlight 中直接更新。每个测试版的有效期为 90 天，通常在到期前即会推出新版本。

### Android

1. 在手机上打开最新的 [Condr Companion 版本](https://github.com/condrdev/condr/releases?q=companion)，下载 `condr-companion-<版本>.apk`。
2. 打开下载的文件，按 Android 提示允许从浏览器安装。

更新时直接安装新版本 APK 即可：所有 APK 使用同一密钥签名，更新后保留已有的配对。

## 配对

1. 在电脑端 Condr 中打开 **设置 › 配对设备**（Settings › Pair device）。
2. 若 **添加手机或电脑**（Add a phone or computer）提示其他设备尚无法连接，点击 **允许连接**（Allow connections），然后点击 **重启**（Restart）。此操作会启用适用于各类网络环境的 Peer-to-peer，重启将停止该电脑上的所有 Pane 与 Agent。若手机可直接访问电脑的 IP 地址，也可改为在 **连接方式**（Connections）下启用 **Direct**。
3. 点击 **显示配对码**（Show pairing code）。
4. 在手机上轻点 **Pair with Your Computer**，再轻点 **Scan Code** 扫描二维码，并为该电脑设置名称。

二维码限用一次，有效期 10 分钟。摄像头无法对焦时，轻点 **Enter a Code Instead** 输入二维码旁的配对码（若对方仅启用 Direct，还需填写电脑地址）；如需使用链接，轻点 **Paste a Link Instead**，或直接将链接粘贴至配对码输入框，界面会自动切换。

未安装桌面应用的电脑可运行 `condr server invite`，在足够宽的终端中扫描输出的二维码或输入配对码；命令行启用 Peer-to-peer 或 Direct 的方式见 [远程连接](/zh-cn/docs/using/remote/)。若暂无可配对的电脑，可轻点 **Scan Code** 下方的 **No computer to pair? Try Demo** 进入演示模式。

## 功能

- **Agents**：显示所有已配对电脑上的 Agent，顶部为 **Needs you** 列表，汇总处于 Blocked 或 Error 状态的 Agent 及其说明；轻点任意条目可打开对应的 Pane。
- **Pane 交互**：手机作为该终端的一个客户端窗口，按手机屏幕自动调整终端尺寸。在电脑端的该 Pane 中点击或输入时，终端尺寸恢复为电脑尺寸；在手机上退出该 Pane 后，数秒内自动恢复电脑尺寸。支持软键盘输入，键盘上方提供按键排（包含 `Escape`、`Tab`、`Shift + Tab`、`Control`、方向键、`Home`、`End`、`Page Up` 与 `Page Down`）；支持滑动滚动内容、轻点触发点击或打开链接，以及长按选中复制。
- **不支持的操作**：手机端不支持创建或关闭 Workspace、Tab 与 Pane，也不支持启动 Agent，这些操作需在电脑端完成。
- **App 锁**：启用后，App 启动时或切至后台超过 5 分钟再次返回时要求验证身份（iPhone 使用 Face ID、触控 ID 或锁屏密码，Android 使用指纹、人脸或锁屏密码）。此锁定默认停用，可在 App 内的 **Settings** 中启用。

## 限制

- App 仅在打开时保持连接。Agent 完成、出错或需要用户输入时，App 通过推送接收通知；Android 端推送依赖 Google Play 服务，缺少该服务的设备仅在打开 App 时刷新。
- 通过 SSH 连接的电脑无法与手机配对，需使用 Peer-to-peer 或 Direct。
- 仅支持手机屏幕，暂无 iPad 或平板布局。

## 手机遗失处理

在曾配对过的每台电脑上打开 **设置 › 配对设备**，点击该手机旁的 **取消配对**（Revoke），或运行 `condr server revoke <fingerprint 或前缀>`。更换新手机后，需作为新设备重新配对。
