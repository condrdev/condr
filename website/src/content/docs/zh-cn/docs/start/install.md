---
title: 安装与升级
description: 桌面应用与 Headless Server 的安装、登录时启动、更新通道、升级与卸载
---

Condr 提供桌面应用与 Headless Server 两种安装形态，分别面向交互式开发环境与无图形界面的远程设备。

## 安装形态

| 形态 | 适用场景 | 包含组件 |
| :--- | :--- | :--- |
| 桌面应用 | 本地日常开发与交互 | 图形界面与内置 Server |
| Headless Server | 远程服务器、云主机、无图形界面容器或开发机 | 仅 `condr` CLI 与 Server |

## 桌面应用

桌面应用内置 Server 并随应用自动启动，无需单独配置后台服务。如需从其他设备远程接入，参见 [远程连接](/zh-cn/docs/using/remote/)。

前往 [下载页](/download/) 获取对应平台的安装包：

| 平台 | 架构 | 安装包类型 |
| :--- | :--- | :--- |
| macOS | Apple Silicon | `.dmg` |
| Windows | x86_64 | `.exe` |
| Linux | x86_64 / arm64 | `.AppImage` |

### 各平台要求

- **macOS**：需要 macOS 13 或更高版本。
- **Windows**：当前安装包尚未完成代码签名。若系统弹出 SmartScreen 拦截提示，点击 **更多信息 › 仍要运行**。
- **Linux**：下载后赋予可执行权限并启动：

```sh
chmod +x condr-*-linux-*.AppImage
./condr-*-linux-*.AppImage
```

:::tip
若运行环境缺少 FUSE 支持，可附加 `--appimage-extract-and-run` 以解包模式运行：

```sh
./condr-*-linux-*.AppImage --appimage-extract-and-run
```
:::

## Headless Server

无图形界面的环境仅需安装 `condr` CLI 与 Server。

### 安装脚本

- **Linux 与 macOS**：

```sh
curl -fsSL https://condr.dev/install.sh | sh
```

- **Windows（PowerShell）**：

```powershell
irm https://condr.dev/install.ps1 | iex
```

安装脚本会将可执行文件安装到以下目录并自动加入环境变量 `PATH`：

- **Linux 与 macOS**：`~/.local/opt/condr`
- **Windows**：`%LOCALAPPDATA%\Programs\Condr`

重新打开终端并验证安装结果：

```sh
condr --version
```

### 启动

运行以下命令启动 Server：

```sh
condr server start
```

Server 在后台持续运行，关闭当前终端不会停止进程；Server 异常退出后会自动重启。

### 登录时启动

如需在登录后（Linux 上为开机时）自动启动 Server，使其他设备与手机端在机器重启后仍能连接，运行：

```sh
condr server autostart on
```

运行 `condr server autostart off` 停用。桌面应用在 **设置 › 通用**（Settings › General）的 **启动**（Startup）一组中提供相同开关：**登录时启动 Condr**（Start Condr at login）；Linux 上文案为 **开机时启动 Condr**（Start Condr at boot）。

Linux 上该命令会注册 systemd 用户 unit 并启用 linger，可能需要输入密码；macOS 上会添加 LaunchAgent，系统会弹出后台项目通知。

### 退出时停止

退出桌面应用后，本机 Server 及其终端与 Agent 默认继续运行。如需随退出一并停止，在 **设置 › 通用**（Settings › General）的 **启动**（Startup）一组中关闭 **退出后保持终端和 Agent 继续运行**（Keep terminals and Agents running after quit）。有 Agent 正在工作或等待处理时，Condr 会在退出前询问。

下次启动时恢复布局并继续 Agent 对话，终端中运行的其他程序会结束。Server 停止期间，其他设备与手机端无法连接本机。远端 Server 不受影响。

### 安装选项

通过环境变量或参数可切换更新通道、指定版本或强制重装：

- **Linux 与 macOS**：

```sh
# 切换至每日 Nightly 构建
curl -fsSL https://condr.dev/install.sh | CONDR_VERSION=nightly sh

# 安装指定版本
curl -fsSL https://condr.dev/install.sh | CONDR_VERSION=v0.1.0 sh

# 强制重装当前版本
curl -fsSL https://condr.dev/install.sh | sh -s -- --force
```

- **Windows（PowerShell）**：

```powershell
# 切换至每日 Nightly 构建
$env:CONDR_VERSION = 'nightly'; irm https://condr.dev/install.ps1 | iex

# 安装指定版本
$env:CONDR_VERSION = 'v0.1.0'; irm https://condr.dev/install.ps1 | iex

# 强制重装当前版本
$env:CONDR_INSTALL_ARGS = '--force'; irm https://condr.dev/install.ps1 | iex
```

## 更新通道

Condr 默认每 5 小时在后台检查一次更新，在 macOS 与 Windows 上还会自动下载新版本。可在 **设置 › 关于**（Settings › About）的 **更新**（Updates）区域查看当前状态或手动检查。

| 通道 | 特性 | 适用场景 |
| :--- | :--- | :--- |
| **稳定版**（Stable） | 经过测试的稳定发行版（默认） | 日常使用与生产环境 |
| **Nightly 版**（Nightly） | 每日由 `main` 分支自动构建，包含最新特性 | 功能测试与问题验证 |

## 升级

:::note
建议客户端与 Server 使用相同版本。两端版本不同但协议兼容时，侧边栏中该设备的图标变为黄色；协议不兼容时，连接会被拒绝。
:::

### 桌面应用

在 macOS 与 Windows 上，Condr 会自动下载新版本。当 **设置 › 关于** 的 **更新** 区域显示已下载时，点击 **安装**（Install），Condr 会退出并打开安装程序（与手动下载的安装包相同）。macOS 上将 Condr 拖入“应用程序”替换旧版并重新打开；Windows 上按安装程序步骤完成。Linux 上点击 **查看**（View）下载新的 AppImage。

也可手动下载新版本覆盖安装。两种方式对旧版 Server 的处理如下：

- **Windows**：安装程序自动停止旧版 Server，启动新版客户端时同步启动新 Server。若有 Agent 正在工作，Condr 会在打开安装程序前先确认。
- **macOS 与 Linux**：安装后旧版 Server 继续运行，新版客户端启动时会提示重启服务；也可稍后在 **设置 › 通用** 中点击 **重启 Condr**（Restart Condr）。

### Headless Server

```bash
condr server upgrade
```

该命令从更新通道下载最新 `condr`（通过 `--channel nightly` 或 `--channel stable` 指定通道），校验发布的校验和后原地安装；当前已是最新版本时会直接说明并结束（`--force` 强制重装）。重新运行安装脚本也可完成升级。

若检测到 Server 正在运行，命令会询问是否立即重启（附加 `--restart --yes` 跳过确认直接重启）：

- **立即重启**：立即切换至新版本。
- **稍后重启**：保留当前进程，待手动重启后生效。

### 重启影响

重启 Server 会中断正在运行的所有 Pane 进程，随后系统基于 Session 快照恢复 Workspace、Tab 与 Pane 布局。已配置 Hook 的 Agent 会自动恢复会话，详见 [核心概念](/zh-cn/docs/start/concepts/) 与 [Agent 集成](/zh-cn/docs/using/agents/)。

## 卸载

卸载仅移除应用本体与可执行文件，不删除配置、状态数据与本地日志。如需清理残留数据，参见 [存储目录与文件](/zh-cn/docs/reference/configuration/#存储目录与文件)。

### 主应用清理

| 安装形态 | 卸载步骤 |
| :--- | :--- |
| Windows 桌面应用 | 在系统的 **设置 › 应用 › 已安装的应用** 中卸载。安装程序会自动关闭登录时启动、停止后台服务并清理环境变量。 |
| macOS 桌面应用 | 将 `Condr.app` 移至废纸篓，再执行下方清理命令。 |
| Linux 桌面应用 | 删除 `.AppImage` 文件，再执行下方清理命令。 |
| Headless Server | 直接执行下方清理命令。 |

### CLI 与后台服务清理

在 Condr 自带终端之外的系统终端中运行：

```sh
condr server uninstall
```

该命令确认后会停止运行中的 Server；若自启配置指向该 `condr`，会一并关闭，并删除 `condr` 二进制文件及对应的 `PATH` 环境变量。在脚本中可附加 `--yes` 跳过交互确认（`condr server uninstall --yes`）。
