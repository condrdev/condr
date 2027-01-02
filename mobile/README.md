# Condr Companion

Condr 的 iOS 与 Android App（ADR 0039、0040、0041）。两端界面都是原生的：iOS 用 SwiftUI，最低 iOS 26（ADR 0042）；Android 用 Jetpack Compose，最低 API 29。连接、密钥、Session 模型和 Agent 状态只有一份 Rust 实现，即 `crates/condr-mobile`，两端各链接这一个库：iOS 是 xcframework 里的静态库，Android 是 JNA 加载的 `libcondr_mobile.so`。

`mobile.yml` 在 `mobile/**`、协议、`condr-mobile` 或它链接的 `condr-client`、`condr-core` 变化时，为两个平台编译这个库并生成绑定，编译 `ios/CondrKit`，在模拟器上跑 iOS App 的测试，并构建、检查和测试 Android App。只改 GUI 或 Server 时不跑。

## 环境

- Rust targets：`rustup target add aarch64-apple-ios aarch64-apple-ios-sim aarch64-linux-android x86_64-linux-android`
- iOS：Xcode 26（`xcode-select` 指向它，或设置 `DEVELOPER_DIR`）；`mise use -g xcodegen` 装 XcodeGen
- Android：JDK 17 或更新（本机用 25）、Android SDK（platform 37.2、build-tools 36.0.0）与 NDK、`cargo-ndk`；`ANDROID_HOME` 指向 SDK

## 构建库和绑定

```sh
script/build-mobile.sh ios       # ios/CondrKit：condr_mobileFFI.xcframework 与 Swift 绑定
script/build-mobile.sh android   # android/condr/src/main：jniLibs 与 Kotlin 绑定
```

`CONDR_MOBILE_PROFILE=release` 构建优化版本。产物与生成的绑定都不提交。克隆后先手动运行一次 `ios`，Xcode 解析 `CondrKit` 时就需要 xcframework；之后 Xcode 工程的预构建脚本在每次构建前调用它。

只想验证 Swift 包能编译：

```sh
cd ios/CondrKit
xcodebuild -scheme CondrKit -destination 'generic/platform=iOS Simulator' build
```

## iOS App

`ios/project.yml` 是工程的来源，`xcodegen generate` 生成 `Condr.xcodeproj`（不提交）。工程有三个 target：`Condr`、`CondrTests`（Swift Testing）和 `CondrUITests`（XCUITest），都是同步文件夹，新文件不用重新生成。依赖本地包 `CondrKit` 和 [SwiftTerm](https://github.com/migueldeicaza/SwiftTerm)（终端渲染器，钉在 1.99.0）。

```sh
cd ios
xcodegen generate
xcodebuild build -project Condr.xcodeproj -scheme Condr \
  -destination 'platform=iOS Simulator,name=iPhone 17' -skipPackagePluginValidation
xcodebuild test -project Condr.xcodeproj -scheme Condr \
  -destination 'platform=iOS Simulator,name=iPhone 17' -skipPackagePluginValidation
xcrun swift-format lint --strict --recursive Condr CondrTests CondrUITests
```

SwiftTerm 带一个构建插件，命令行构建要加 `-skipPackagePluginValidation`；Xcode 里第一次构建时点一次信任即可。模拟器构建别关掉签名（`CODE_SIGNING_ALLOWED=NO`），Keychain 测试需要临时签名带上的 entitlements。

连真实 Server 的端到端测试 `LivePairingUITests` 默认跳过；给它一个邀请就会在模拟器上走完配对、打开 Pane、输入命令、Forget：

```sh
TEST_RUNNER_CONDR_INVITE='tcp://…@127.0.0.1:7418' TEST_RUNNER_CONDR_DEVICE_NAME="$(hostname)" \
  xcodebuild test … -only-testing:CondrUITests/LivePairingUITests
```

`LiveChatUITests` 用替身 CLI（`cargo build -p condr-server --features fake-agent` 的 `fake-agent`，以 `claude` 为名放在 Server 的 PATH 最前）跑真实 Server 的 Chat：步骤、每种 Request、打断与排队、图片与文件、与终端来回交接、过去的对话。要准备什么写在它的开头。

### 结构

- `Condr/App`：入口、各 store 的组装（`Stores`）、生命周期、锁与遮罩的窗口、横幅与提示
- `Condr/Model`：`Session`（库的状态与变更）、`Router`、`Preferences`、`AppLock`、`Alerts`、CondrKit 类型的展示扩展，以及演示世界 `Demo.swift`
- `Condr/Persistence`：Keychain 里的 Device 密钥、app group 里的配对列表
- `Condr/Views`：Agents 首页与 Score、Devices、Settings、配对流程
- `Condr/Terminal`：`ScreenEncoder` 把 Server 的帧按行差分编成 ANSI，`TerminalHost` 喂给 SwiftTerm，`KeyRow` 和 `TerminalPage`
- `Condr/Chat`：Chat（ADR 0115）。`ChatPage` 是整页和占满整页的状态，`ChatRoom` 是打开着的那一个，`ChatWriter` 与 `ChatDraft` 是没发出去的消息；`ChatComposer`、`ChatDock`、`ChatRequests` 是对话下面的输入框、正在做的那一行与排队的消息、要回答的 Request；`ChatSheets` 与 `AgentSheet` 是从下面出来的步骤、文件和 Agent 的设置；`Handover` 是与终端之间的交接。`Room` 是打开着的 Chat 或群聊共有的那部分；`Group/` 是群聊（ADR 0120），`GroupPage`、`GroupRoom`、`GroupRows`、`GroupComposer`、`GroupFoot` 与 Chat 的同名部分对应，`GroupSheets` 是成员与 Team 的列表。正文不用 `Text`：`ChatType` 在主线程外用 CoreText 把块排成小段，`ChatList` 的 cell 只画，原因见[手机上的 Chat](../docs/research/chat-phone-text-layout.md)
- `Condr/Theme`：颜色、Bars、标与头像、Logo、主按钮

### 文案与语言

界面有英文、简体、繁体（台湾用语）和日文四种（ADR 0114）。文案在 `Condr/Resources/Localizable.xcstrings`，以英文原文为键；权限说明在 `InfoPlist.xcstrings`。加了新文案后，在 Xcode 里构建一次就会写进目录；命令行构建不会，要按 `mobile.yml` 里 “Check that the String Catalog holds every text the app uses” 那一步运行 `xcstringstool sync`。然后补上三种译文，各语言读起来一样的标 `shouldTranslate: false`。缺译文由 `CatalogTests` 报错，缺键由 CI 报错。不在 View 里的文字用 `localized(_:)` 而不是 `String(localized:)`，否则在 App 内切换语言后仍是旧语言。

### 演示场景

首次配对的二维码说明页在 **Scan Code**、**Paste a Link Instead** 下方提供 **No computer to pair? Try Demo** 入口；已配对用户从 Devices 页添加电脑时不显示。点击演示入口后可浏览示例 Agents、Devices 和终端，顶部始终注明示例数据并提供 **Exit Demo**；退出或点击 **Pair a Computer** 会关闭演示，回到真实配对页。演示独立保存临时偏好，不连接真实设备，也不修改已有配对。当前沿用设计评审的静态场景，终端输入不执行命令，不代表完整的联网审核流程。

`-scene <name>` 启动参数让 App 跑在一个静止的演示世界上，供设计评审与 UI 测试：`welcome` `pair` `scan` `name` `connecting` `paired` `agents` `lock` `devices` `device` `offline` `terminal` `terminal-error` `question` `codex` `shell` `settings` `empty` `banner` `error` `computer`，以及一台电脑跑 15 个 Agent 的 `crowd` `crowd-device` 和五台电脑的 `many`。`chat` 是示例 Chat，`-chat <state>` 选它的状态，名字见 `DemoChatState`；里面的 Request 能回答，消息能写，哪里都不会发去。`group` 是示例群聊，`-group <state>` 选它的状态，名字见 `DemoGroupState`。`-focus YES` 打开终端后聚焦回复框，`-offset <pt>` 让首页一开始就滚过一段，`-scrub "<设备序号>:<条序号>"` 定住一次 Score 的滑动。

### 真机

模拟器没有相机，扫码页会退回到粘贴链接。真机运行在 Xcode 里选自己的开发团队即可，`project.yml` 里的团队是作者的。

## Android App

`android/` 是一个 Gradle 工程（Kotlin DSL，版本目录在 `gradle/libs.versions.toml`）：`app` 是 App，`condr` 是库模块，它的 `preBuild` 会先跑 `script/build-mobile.sh android`，所以 Gradle 构建永远链接当前的库。界面按 ADR 0048：Jetpack Compose 与 Material 3 Expressive（取自 `material3` 1.5.0 的 beta，钉死版本，不开全局 opt-in），Navigation 3，没有 ViewModel，Application 级的 `Session` 把库的状态投影给 Compose；终端由 `ui/terminal/TerminalCanvas.kt` 自绘 Server 的格子。

```sh
cd android
./gradlew :app:installDebug                                   # 装到已连接的设备或模拟器
./gradlew :app:testDebugUnitTest :app:lintDebug :app:ktfmtCheck
./gradlew ktfmtFormat                                         # 格式化（Google 风格）
./gradlew :app:assembleRelease -Prelease                     # Rust release 库 + R8；有 ANDROID_KEYSTORE_FILE/ANDROID_KEYSTORE_PASSWORD/ANDROID_KEY_PASSWORD 时用上传密钥签名，否则 debug 密钥
```

两端共用 `version.xcconfig` 里的版本号，Android 的 `versionCode` 与 iOS 的构建号都由它算出；发版是推一个 `companion-v<版本>` tag，见 [docs/releases.md](../docs/releases.md#companion-release)（ADR 0049）。

推送要 `app/google-services.json`（不提交；没有它也能构建，App 显示通知不可用）。`compileSdk` 是 37.2（Compose 1.13 的 beta 需要），`targetSdk` 36，`minSdk` 29。

### 结构

- `CompanionApplication` / `MainActivity` / `Stores`：进程级的对象装配、前后台与网络回调、通知点开进 Pane
- `model/`：`Session`（库的状态与变更）、`Router`、`Preferences`（Preferences DataStore）、`AppLock`（系统的 BiometricPrompt）、`Alerts`、`Push`（Condr Cloud 登记）
- `persistence/`：Keystore 包裹的 Device 密钥、Proto DataStore 里的配对列表
- `demo/`：演示世界与 `DemoClient`，和 iOS 的 `Demo.swift` 一一对应
- `push/`：通知渠道与 FCM 服务
- `ui/`：`agents`（首页与 Score）、`devices`、`settings`、`pairing`、`terminal`（Canvas 渲染、键排、输入栏）、`chat`、`theme`

#### Chat

Chat（ADR 0115）的状态在 `model/`：`OpenChat` 是打开着的那一个，`Conversation` 把库给的改动合进行里，`Draft` 与 `Writing` 是没发出去的消息和它的附件（`Writing` 由 `Session` 按 Pane 留着，离开页面后在途的消息和附件照样走完），`QuestionForm` 是填到一半的回答，`PastList` 是过去的对话。群聊（ADR 0120）是 `OpenGroup`，与 `OpenChat` 共有的部分在 `OpenRoom`。

`ui/chat/` 里，`ChatPage` 是整页和占满整页的状态，`ConversationList` 是反向的 `LazyColumn`，`Foot` 是正在做的那一行与排队的消息，`Composer`、`Adding`、`RunsWithSheet` 是输入框和它打开的东西，`RequestDock` 与 `QuestionPage` 在输入框的位置回答 Request，`StepsSheet` 是步骤，`Words` 把库的枚举写成文字。`TalkList` 是 Chat 和群聊共用的列表；`group/` 是群聊的整页、列表、输入框、下面那几行和成员的列表，选 Team 的列表在 `devices/TeamsSheet`。

正文不用 `Text`：`Layout.kt` 的 `Layouts` 在后台把块排成小段，`PieceRow` 只画，原因见[手机上的 Chat](../docs/research/chat-phone-text-layout.md)。

### 文案与语言

文案在 `app/src/main/res/values/strings.xml`，译文在 `values-b+zh+Hans`、`values-b+zh+Hant` 和 `values-ja`，措辞与 iOS 一致（ADR 0114）；缺译文或占位符不同由 `lintDebug` 报错。Composable 里用 `stringResource`，回调里用 `LocalResources`。

### 演示场景

和 iOS 同一份场景名单，经 Intent extra 启动：

```sh
adb shell am start -n dev.condr.companion/.MainActivity -e scene agents
adb shell am start -n dev.condr.companion/.MainActivity -e scene agents -e scrub 0:1   # 定住一次 Score 的滑动
adb shell am start -n dev.condr.companion/.MainActivity -e scene terminal -e focus true
adb shell am start -n dev.condr.companion/.MainActivity -e scene chat -e chat plan     # 示例 Chat 的一种状态
adb shell am start -n dev.condr.companion/.MainActivity -e scene group -e group request # 示例群聊的一种状态
```

`chat` 的状态：`asks`（默认）`edit` `question` `several` `together` `form` `secret` `plan` `long` `working` `answering` `queued` `paused` `done` `text` `failed` `lost` `unconfirmed` `marks` `empty` `trust` `missing` `signin` `old` `held` `gone` `stuck` `failedstart` `updating` `editing`。`group` 的状态：`working`（默认）`request` `trust` `paused` `queued` `done` `failed` `marks` `empty` `ended` `updating`。里面的 Request 能回答，消息能写，哪里都不会发去。

`scan` 在 Android 上只到配对页：扫码是 Google Play services 的系统界面，没有 Play services 的手机只能粘贴链接。

### 测试

JVM 单测只测纯 Kotlin：`Push` 的登记逻辑对假发送器，Chat 的状态对假的 `ChatInterface`，屏幕上是终端还是 Chat 对假的 `CompanionInterface`。模拟器上的 `connectedDebugAndroidTest` 跑每个演示场景（`ScenesTest`，群聊的在 `GroupScenesTest`）、终端渲染器对位图的检查（`RendererTest`：格子尺寸、宽字符占两列、选区与光标的颜色）和 Chat 的排版（`ChatLayoutTest`：回答变长时只重排变了的段；`ChatRowsTest`：对话列表往前翻页、在途的消息、表格里的链接）。连真实 Server 的端到端配对测试（`LivePairingTest`）只在给了邀请时才进入运行，它在模拟器上走完配对并看到 Agents 页（App 须未配对，`adb uninstall dev.condr.companion`；模拟器经 `10.0.2.2` 访问宿主机）：

```sh
./gradlew :app:connectedDebugAndroidTest \
  -Pandroid.testInstrumentationRunnerArguments.invite='tcp://…@10.0.2.2:7419' \
  -Pandroid.injected.androidTest.leaveApksInstalledAfterRun=true
```

Agent 的标由 `cargo xtask agent-marks` 从 `assets/agents/` 生成到 `app/src/main/res/drawable/agent_*.xml`，改了标就重跑它。终端字体是 JetBrains Mono（OFL，`res/raw/ofl_jetbrains_mono.txt`）。
