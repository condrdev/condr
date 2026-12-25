---
title: 隐私
description: Condr 桌面端、手机端、网站与服务的数据可见范围，以及留在本地设备上的内容
---

Condr 没有账号，也没有统计分析。桌面端、Server 与手机端均不会向 Condr 上传任何关于用户个人或工作内容的信息，唯一的例外是在手机上允许的通知文字。本页列出所有会离开用户设备的内容。

## 留在本地设备上的内容

- **工作内容**：终端、Agent 输出、Workspace、Git 数据与文件均留在运行它们的 Server 所在设备上。其他设备仅能通过用户建立的连接查看这些内容，这些连接均为端到端加密。单条通知仅带有关于某个 Agent 的少量信息（见下文 Condr Cloud），从不包含终端内容。
- **设备密钥**：电脑将密钥存放在数据目录的 `device-key` 文件中。iPhone App 将密钥存放在 iOS 钥匙串中，仅本台手机可读取，且不会随备份恢复到其他手机。Android App 使用 Android Keystore 中的密钥加密保存它，存放位置不参与备份。密钥从不离开设备。
- **手机端数据**：已配对的电脑、为其设置的名称以及偏好设置，均保存在手机本地。若允许通知，这些名称也会发送给下文所述的 Condr Cloud。

## Condr 运营的服务

- **Peer-to-peer 中继与 DNS**（`relay.condr.dev`、`la.relay.condr.dev`、`dns.condr.dev`）：仅用于 Peer-to-peer 连接。中继无法读取传输流量；但当中继处在连接路径上时，可获知通信双方的设备标识、连接时间以及来源 IP 地址。中继不在磁盘上存储任何内容。详见 [安全模型](/zh-cn/docs/help/security/)。
- **Condr Cloud**（`push.condr.dev`，运行在 Cloudflare Workers 上）：负责向手机端送达通知，并查找正在显示配对码的电脑。当 Agent 完成、出错或需要用户处理时，用户的 Server 会请求 Condr Cloud 推送，Condr Cloud 再转交 Apple（Android 上为 Google）。
  - **存储内容**：对每台允许通知的手机，保存其设备标识、推送令牌、允许向其推送的设备及用户在 App 中为它们设置的名称，以及最近一次注册时间。不保存任何通知。超过 90 天未更新的注册会被删除；Apple 或 Google 报告令牌失效时，该令牌立即删除。
  - **推送中可见的内容**：Condr Cloud、运行它的 Cloudflare、Apple 与 Google 可见 Agent 的名称与状态、Workspace、Agent 给出的简短说明（如有）、终端或对话的标题、Server 的名称及用户在 App 中为它设置的名称，以及双方的设备标识。对话的标题可能是第一条消息开头的文字。终端内容与会话的其余内容均不可见。推送为明文，未做端到端加密。
  - **无账号**：每个请求均使用设备密钥签名。
  - **配对码**：开启 Peer-to-peer 的电脑显示配对码时，Condr Cloud 会保存配对码的前 4 位及该电脑的设备标识，最长 10 分钟，以便输入配对码的设备找到它。Condr Cloud 无法看到配对码的其余部分。仅开启 Direct 的电脑不登记任何内容。
- **更新检查**：桌面端每 5 小时读取一次 `https://condr.dev/version.txt`（跟随 `nightly` 通道时查询 GitHub API），以确认是否有新版本；在 macOS 与 Windows 上，随后会从 GitHub 下载新版本的安装包。这些请求不会携带任何能够识别用户个人或当前安装实例的信息。可在 **设置 › 关于**（Settings › About）关闭自动检查。
- **网站**（`condr.dev`）：托管于 Cloudflare Pages，不含任何统计分析代码，不设置 Cookie。页面字体从 Google Fonts 加载。与其他网页请求一样，Cloudflare 与 Google 会在请求过程中收到用户的 IP 地址。

## 手机端

- **相机**：仅用于扫描电脑显示的二维码，不保存也不发送任何画面。在 Android 上，二维码由 Google Play 服务中的 Google 扫码器读取，App 本身不会获得相机权限；扫码期间，Google 会按照 [Google 隐私权政策](https://policies.google.com/privacy) 收集扫码器的诊断信息，例如手机型号、App 版本、一个安装标识和扫码耗时。改为粘贴链接则不会使用扫码器。
- **Face ID、指纹或屏幕锁**：App 锁向 iOS 或 Android 请求验证，Condr 仅接收验证是否通过的结果，无法读取用户的生物特征数据。
- **本地网络**：用于在同一 Wi-Fi 下直接连接电脑。
- **连接**：App 仅连接已配对的电脑；当电脑使用 Peer-to-peer 时，还会连接上述中继与 DNS；允许通知时，还会连接 Condr Cloud。连接仅在 App 打开时保持。
- **通知**：App 仅在首次配对后询问一次。若拒绝，App 不连接 Condr Cloud。在手机设置中关闭通知即可停止推送。
- **崩溃报告与 TestFlight 反馈**：若用户在 iOS 设置中选择与开发者共享崩溃数据，或从 TestFlight 发送反馈，Apple 会按照 [Apple 隐私政策](https://www.apple.com/legal/privacy/) 将其转交给 Condr。若用户从 Google Play 安装 Android App 并选择与 Google 共享使用情况和诊断信息，Google 会按照 [Google 隐私权政策](https://policies.google.com/privacy) 以同样方式将崩溃报告转交给 Condr。

## 数据删除

Condr 没有账号，无需注销。Condr 保存的相关数据按以下方式删除：

- **手机端**：在 App 中忘记某台电脑即可移除它。删除 App 会清除其保存的全部内容，包括设备密钥。
- **Condr Cloud**：在手机设置中关闭 Condr 的通知，或忘记所有电脑，App 下次打开时会删除该手机的注册。超过 90 天未更新的注册会自动删除。如需不通过 App 删除，发送邮件至 [hello@condr.dev](mailto:hello@condr.dev)。
- **中继与 DNS**：不存储任何内容，无需删除。

Apple 或 Google 收集的数据（例如崩溃报告或扫码器诊断信息）按照它们各自的政策删除。

## 联系方式

隐私相关问题可发送邮件至 [hello@condr.dev](mailto:hello@condr.dev)。本页的每次修改均记录在 [仓库历史](https://github.com/condrdev/condr/commits/main/website/src/content/docs/zh-cn/docs/help/privacy.md) 中。
