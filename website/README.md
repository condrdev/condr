# Condr website

[condr.dev](https://condr.dev) 的官网与文档站，使用 Astro + Starlight。部署由 `.github/workflows/website.yml` 完成，在 GitHub Actions 里构建并用 `wrangler pages deploy dist` 上传到 Cloudflare Pages 项目 `condr`（Direct Upload，不连接 GitHub，不占 Pages 构建配额），分两个站：

- **正式站 condr.dev**：最新正式版的文档、安装脚本和下载页，从它的 tag 构建。`release.yml` 和 `companion.yml` 发布完 release 后调用 `website.yml` 部署，所以文档不会写到用户还装不到的功能。
- **预览站 next.condr.pages.dev**：`main`，也就是 nightly 的文档。push 到 `main` 且改动 `website/**`、`assets/**` 或 `script/install-condr.*` 时部署；每页顶部有横幅说明，并且 `noindex`。构建时设 `CONDR_SITE_CHANNEL=next`，见 `src/channel.ts`。

两个站的下载页和 `/version.txt` 都写最新已发布的桌面版和 Companion 版本，由 workflow 通过 `CONDR_RELEASE_VERSION` 和 `CONDR_COMPANION_VERSION` 传入，不看构建所用 ref 里的版本文件；本地构建没有这两个变量时才读 `Cargo.toml` 和 `mobile/version.xcconfig`。已发布版本的文档要紧急修正时，从 release tag 拉一个分支、cherry-pick 修正，再运行 `gh workflow run website.yml -f target=production -f ref=<分支>`。

需要仓库 secrets `CLOUDFLARE_API_TOKEN`（权限：Cloudflare Pages: Edit）和 `CLOUDFLARE_ACCOUNT_ID`。

## 本地开发

```sh
cd website
pnpm install --frozen-lockfile
pnpm dev
```

## 构建

```sh
pnpm build
pnpm preview
```

## 内容

- `src/layouts/Site.astro`：首页和下载页共用的 head（canonical、hreflang、分享卡片）、页眉（含语言菜单）、页脚。
- `src/i18n/`：首页和下载页的文字，英文、简体中文、繁体中文、日文各一个 JSON，`en.json` 定结构。英文在 `/`，其余在 `/zh-cn/`、`/zh-tw/`、`/ja/`，下载页同理。访客打开英文地址时，`Site.astro` 开头的脚本按菜单里选过的语言（存在 localStorage）、否则按浏览器语言跳到对应版本；带语言前缀的地址和站内链接不跳。改文字时四个文件一起改：漏了键、丢了 `{name}` 占位符，构建会失败。演示窗口里 App 自己的界面保持英文。标题里的 `\u200b` 是允许换行的位置。
- `script/dots-font.py`：中文和日文标题的点阵字体。Doto 只有拉丁字母，这个脚本把标题用到的字从 Fusion Pixel 12px 位图画成同样的圆点，写到 `public/fonts/dots-*.woff2`，每个约 2 KB，只含标题用到的字。改了中文或日文标题后要重新运行（用法见文件开头），缺字时构建会失败并列出缺哪些。
- `src/pages/[...locale]/index.astro`：官网首页，以产品为主，一共五块：标题下的主图区用一排标签切换 App 的各个视图（依次是 Agents、Panes、Tasks、Git Graph、Diff，全部用 HTML 重建、可以点和打字：Agents、Tasks、Git Graph、Diff 是同一个 `src/components/AppWindow.astro` 窗口的不同视图，左右侧栏、标签页、搜索都能用，Panes 是分屏演示），无人操作时自动轮播，访客一点或一打字就停；然后是远程连接（`src/scripts/floor.ts` 在构建时画的等轴测工厂，每台 Device 一台机器，屏幕和指示灯跟着旁边的 agent 列表走）、移动端、agent 编排，最后是安装。每块一个标题加一句话，技术说明留给文档。底部常驻 tmux 式状态栏，数字键 0–4 跳到各块。
- `src/scripts/session.ts`：首页演示用的模拟 Session（Device、agent、各自的输出脚本和状态切换），纯数据加步进器。构建时用它渲染首帧，浏览器里 `src/scripts/home.ts` 让它实时跑下去，并存进 localStorage，访客再来时按离开的时长快进。`src/scripts/render.ts` 是两边共用的 HTML 片段；`window.ts` 把整个窗口渲染成字符串，`app.ts` 在浏览器里接管它（点击、打字、搜索、通知）；`tasks.ts`、`graph.ts`、`diff.ts` 分别是 Tasks、Git Graph、Diff 视图的数据和渲染，`repo.ts` 是右侧栏 Files 和 History 的演示数据，Git Graph 的提交照抄 `website.rs` 的 `dashboard_history`。agent 的可执行名和品牌色以 `crates/condr-core/src/agent/<id>.rs` 为准，状态颜色以 `crates/condr-gui/src/app/left_sidebar/icon.rs` 为准。
- `src/pages/[...locale]/download.astro`：下载页 `/download/`，居中一列，访客自己的系统是首屏正中的大框。链接指向最新已发布的 release 的文件（见上），所以 `main` 上先改版本号不会让页面指向还不存在的文件。
- `src/styles/home.css`：共用外壳（设计 token、页眉页脚、按钮）和下载页样式；`src/styles/index.css`：首页各章节。视觉规范见 `DESIGN.md`，产品事实见 `PRODUCT.md`。
- `src/content/docs/docs/`：英文文档，对应 `/docs/`，按侧栏分组放在 `start/`、`using/`、`reference/`、`help/` 四个子目录里，URL 带上子目录，例如 `/docs/using/workspaces/`。`src/content/docs/zh-cn/docs/` 是同样结构的中文版，对应 `/zh-cn/docs/`，改英文文档时同步改中文；缺中文版的页面由 Starlight 显示英文原文并提示未翻译。文档只有这两种语言：繁体中文首页链到简体中文文档，日文首页链到英文文档。文档页左上角的标题链到各自语言的 `/docs/`，由 `src/routeData.ts` 设置。
- `public/`：只放网站自己的静态文件（目前只有 `_headers`）。`install.sh` / `install.ps1`、`condr.svg`、`agents/*.svg` 由 `prebuild` 从仓库根的 `script/` 和 `assets/` 拷入，已 gitignore；要改就改原件。首页截图从 `../assets/screenshots/` import，由 Astro 优化输出。首页只用到 `phone-*`（`needs-you`、`panes`、`tasks`、`git-graph`、`beside`、`diff`、`preview`、`history`、`ports`、`transfers`、`screen-*` 目前没有页面使用）；`hero` 用在文档的总览页，`hero-with-phone` 用在仓库 README（把 `phone-agents.png` 放在主图前）。其中 `phone-*.png` 是手动截的；其余由 GUI 离屏渲染生成，在 macOS 上于仓库根目录运行 `CONDR_GUI_WEBSITE_SCREENSHOTS=assets/screenshots cargo run -p condr-gui --features test-support` 重新生成（需要装好 Claude Code、Codex 和 lazygit，前两者要信任本仓库；场景见 `crates/condr-gui/src/app/screenshots/website.rs`）。

产品文案和资源以仓库根目录的 README 为准。
