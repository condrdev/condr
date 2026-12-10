---
title: 安装
description: 安装 Condr 桌面端或 Headless 服务端，掌握启动、多版本管理、平滑升级与卸载方法。
---

Condr 提供两种部署形态：

| 形态 | 适用场景 | 包含组件 |
| :--- | :--- | :--- |
| **桌面应用**（推荐） | 本地日常开发与交互 | GUI 界面 + 内置 Server |
| **Headless Server** | 远程服务器、云主机、无 GUI 容器/开发机 | 仅 `condr` CLI 与 Server |

---

## 桌面应用

桌面端内置 Server 并在打开时自动拉起，无需单独配置后台服务。若需远程连接该设备，请参阅[远程连接](/zh-cn/docs/using/remote/)。

从[下载中心](/download/)获取对应平台的安装包：

| 平台 | 架构 | 安装包类型 |
| :--- | :--- | :--- |
| macOS | Apple Silicon | `.dmg` |
| Windows | x86_64 | `.exe` |
| Linux | x86_64 / arm64 | `.AppImage` |

### 平台注意事项

**macOS**
需要 macOS 13 或更高版本。

**Windows**
当前安装包尚未完成代码签名。如遇 SmartScreen 弹窗拦截，点击 **“更多信息” → “仍要运行”** 即可。

**Linux**
下载后赋予 AppImage 可执行权限并启动：

```sh
chmod +x condr-*-linux-*.AppImage
./condr-*-linux-*.AppImage
```

> **提示**：若运行环境缺少 FUSE 支持，可添加参数以解包模式直接运行：
> ```sh
> ./condr-*-linux-*.AppImage --appimage-extract-and-run
> ```

---

## Headless Server

在无图形界面的环境仅需安装 `condr` CLI 工具。

### 1. 一键安装

**Linux / macOS**：
```sh
curl -fsSL https://condr.dev/install.sh | sh
```

**Windows (PowerShell)**：
```powershell
irm https://condr.dev/install.ps1 | iex
```

安装脚本会将二进制文件安装至对应目录，并自动将其添加至系统环境变量 `PATH` 中：
- **Linux / macOS**: `~/.local/opt/condr`
- **Windows**: `%LOCALAPPDATA%\Programs\Condr`

重新打开终端，验证安装结果：
```sh
condr --version
```

### 2. 启动服务

```sh
condr server start
```

Server 运行于守护进程模式，关闭当前终端不影响其运行。

如果希望登录时（Linux 上为开机时）自动启动 Server，让其他设备和手机在机器重启后也能连上：

```sh
condr server autostart on
```

`condr server autostart off` 取消。桌面应用的设置 › 通用（Settings › General）里也有同样的开关。Linux 上会注册一个 systemd 用户 unit 并开启 linger，可能需要输入密码；macOS 上会添加一个 LaunchAgent，系统会弹出一条后台项目的通知。Server 崩溃后会自动重新启动。

### 3. 高级安装与环境配置

通过注入环境变量可切换发布通道、指定版本或强制覆盖安装：

**Linux / macOS**：
```sh
# 切换至每日 Nightly 构建
curl -fsSL https://condr.dev/install.sh | CONDR_VERSION=nightly sh

# 指定安装特定版本
curl -fsSL https://condr.dev/install.sh | CONDR_VERSION=v0.1.0 sh

# 强制重装当前版本
curl -fsSL https://condr.dev/install.sh | sh -s -- --force
```

**Windows (PowerShell)**：
```powershell
# 切换至每日 Nightly 构建
$env:CONDR_VERSION = 'nightly'; irm https://condr.dev/install.ps1 | iex

# 指定安装特定版本
$env:CONDR_VERSION = 'v0.1.0'; irm https://condr.dev/install.ps1 | iex

# 强制重装当前版本
$env:CONDR_INSTALL_ARGS = '--force'; irm https://condr.dev/install.ps1 | iex
```

---

## 版本发布通道

Condr 默认每 5 小时在后台检查一次通道更新，在 macOS 与 Windows 上还会下载新版本。可在客户端的 **设置 › 关于 › 更新**（Settings › About › Updates）查看当前状态，或手动检查。

| 渠道 | 特性 | 适用受众 |
| :--- | :--- | :--- |
| **稳定版**（Stable） | 经过测试的标准稳定发行版（默认） | 绝大多数生产与日常场景 |
| **Nightly 版**（Nightly） | 每日由 `main` 分支自动构建，包含最新特性 | 尝鲜用户、功能测试与 Bug 验证 |

---

## 升级指南

> **兼容性说明**：客户端与 Server 端版本需保持匹配。若两端存在版本差但协议兼容，侧边栏中该设备的图标会变为黄色；若协议不兼容，连接将被强制拒绝。

### 桌面应用升级

在 macOS 与 Windows 上，Condr 会替你下载新版本。当 **设置 › 关于 › 更新** 显示已下载时，点击 **安装**：Condr 会退出并打开安装程序，与你自己下载的那个完全相同。macOS 上把 Condr 拖进“应用程序”替换旧版，再打开它；Windows 上按安装程序的步骤完成即可。Linux 上点击 **查看**，下载新的 AppImage。

也可以自己下载新版本覆盖安装。无论哪种方式，旧 Server 的处理如下：

- **Windows**：安装程序自动停止旧版 Server，并在启动新版客户端时同步升级启动新 Server。如果有 Agent 正在工作，Condr 会在打开安装程序前先确认。
- **macOS / Linux**：安装后旧版 Server 仍维持运行，新版客户端启动时会提示重启服务；亦可稍后在 **设置 › 通用**（Settings › General）中手动点击 **重启 Condr**（Restart Condr）。

### Headless Server 升级

```bash
condr server upgrade
```

它下载更新通道上最新的 `condr`（`--channel nightly` 或 `stable` 可改选通道），按发布的校验和核对后原地安装；当前已是最新版本时会直接说明并结束（`--force` 强制重装）。重新执行安装脚本也能达到同样效果。

若检测到 Server 正在运行，会提示是否立即重启（`--restart --yes` 不询问直接重启）：
- **立即重启**：直接生效新版本。
- **稍后重启**：继续维持当前进程，待手动重启后完成版本过渡。

> **关于重启影响**：重启 Server 将中断正在运行的所有 Pane 进程，随后系统会基于快照自动恢复工作区（Workspace）、标签页（Tab）与分屏布局（Pane）。配置了 Hook 的 Agent 将自动恢复会话，详见 [Workspace、Tab 与 Pane](/zh-cn/docs/using/workspaces/)。

---

## 卸载

卸载过程仅移除应用本体与可执行脚本，**不会删除你的工作配置、运行状态及本地日志**。如需彻底清除残留数据，请参考[配置与设置](/zh-cn/docs/reference/configuration/#存储目录与文件系统)手动清理对应目录。

### 步骤 1：清理主应用

| 安装形式 | 卸载方式 |
| :--- | :--- |
| **Windows 桌面端** | 进入系统 **“设置” › “应用” › “已安装的应用”** 卸载。安装程序会自动关闭开机自启、终止后台服务并清理系统变量。 |
| **macOS 桌面端** | 将 `Condr.app` 移至废纸篓，并继续执行清理命令。 |
| **Linux 桌面端** | 删除对应的 `.AppImage` 文件，并继续执行清理命令。 |
| **Headless Server** | 直接执行清理命令。 |

### 步骤 2：清理 CLI 与后台服务

在 **除 Condr 自带终端之外** 的常规系统终端中执行：

```sh
condr server uninstall
```

此命令将确认后主动停止运行中的 Server 进程；如果开机自启启动的正是这个 `condr`，也会一并关闭，并删除 `condr` 二进制文件与关联的 PATH 环境变量。
*自动化脚本环境中可追加 `--yes` 参数跳过交互确认：`condr server uninstall --yes`*
