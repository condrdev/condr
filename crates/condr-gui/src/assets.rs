use gpui_kit::assets::Assets;
use gpui_kit::{App, AssetSource, Global, Result, SharedString};
use std::borrow::Cow;

pub(crate) const APP_LOGO: &str = "brand/condr.png";

/// The terminal's default font, bundled so a Pane's columns do not depend on what the
/// machine has installed (ADR 0100). Its four faces are what the terminal draws: bold and
/// italic each, and both.
pub(crate) const TERMINAL_FONT_FAMILY: &str = "JetBrains Mono NL";

/// Marks an App whose text system has the bundled fonts.
struct BundledFonts;

impl Global for BundledFonts {}

/// Adds the bundled fonts to `cx`'s text system, once per App, before any text names them.
pub(crate) fn load_fonts(cx: &mut App) {
    if cx.has_global::<BundledFonts>() {
        return;
    }
    cx.text_system()
        .add_fonts(vec![
            Cow::Borrowed(include_bytes!(
                "../assets/fonts/JetBrainsMonoNL-Regular.ttf"
            )),
            Cow::Borrowed(include_bytes!("../assets/fonts/JetBrainsMonoNL-Bold.ttf")),
            Cow::Borrowed(include_bytes!("../assets/fonts/JetBrainsMonoNL-Italic.ttf")),
            Cow::Borrowed(include_bytes!(
                "../assets/fonts/JetBrainsMonoNL-BoldItalic.ttf"
            )),
        ])
        .expect("the bundled fonts are valid font files");
    cx.set_global(BundledFonts);
}

/// Shared by the main and Settings windows. Wayland looks up condr.desktop;
/// X11 also accepts pixels directly. Windows uses the executable's icon resource.
pub(crate) fn window_options() -> gpui_kit::WindowOptions {
    gpui_kit::WindowOptions {
        app_id: Some("condr".into()),
        #[cfg(target_os = "linux")]
        icon: Some(std::sync::Arc::new(
            image::load_from_memory(include_bytes!("../../../assets/brand/condr.png"))
                .expect("bundled application icon is a valid PNG")
                .into_rgba8(),
        )),
        ..gpui_kit::component::TitleBar::window_options()
    }
}

/// Condr's own icons: status glyphs, the marks of the agent CLIs, kept for every agent
/// Condr may come to name (shared with the website from the repository's assets/agents/,
/// see its NOTICE), then the marks of the editors "Open in" launches
/// (assets/icons/NOTICE-EDITOR-ICONS). The file-type icons under `icons/jetbrains/` are
/// served from `app::file_icons` instead (assets/icons/NOTICE-FILE-ICONS).
const CONDR_ICON_PATHS: [&str; 33] = [
    "icons/qr-code.svg",
    "icons/circle.svg",
    "icons/circle-filled.svg",
    "icons/server-plus.svg",
    "icons/folder-plus.svg",
    "icons/git-branch.svg",
    "icons/maximize-2.svg",
    "icons/minimize-2.svg",
    "icons/coffee.svg",
    "icons/claude.svg",
    "icons/codex.svg",
    "icons/opencode.svg",
    "icons/pi.svg",
    "icons/omp.svg",
    "icons/copilot.svg",
    "icons/kimi.svg",
    "icons/kilo.svg",
    "icons/qoder.svg",
    "icons/qwen.svg",
    "icons/goose.svg",
    "icons/codebuddy.svg",
    "icons/minimax.svg",
    "icons/vibe.svg",
    "icons/cursor.svg",
    "icons/grok.svg",
    "icons/antigravity.svg",
    "icons/square-plus.svg",
    "icons/square-minus.svg",
    "icons/square-dot.svg",
    "icons/square-kanban.svg",
    "icons/vscode.svg",
    "icons/zed.svg",
    "icons/intellij.svg",
];

// Lucide icons Kit bundles but does not load by default.
gpui_kit::assets::icon_assets!(
    KitIcons,
    [
        Rows2,
        Columns2,
        Link,
        // Enter code, under a pairing link's field.
        RectangleEllipsis,
        // Bring Back, and Open in New Window in the sidebars' menus and Tasks mode's title.
        SquareArrowDownLeft,
        // The Experts row and page, its Leader mark, and the Team log (ADR 0082).
        UserRoundGroup,
        Crown,
        Sparkles,
        UserRound,
        // A Team log message still waiting for its recipient.
        Clock,
        SquareArrowUpRight,
        // The sidebars' right-click menus.
        Pencil,
        // Settings > Sidebar (ADR 0091).
        PanelLeft,
        // The Run widget and its configurations (ADR 0088).
        SquareTerminal,
        GitBranchPlus,
        GitBranchMinus,
        FolderGit2,
        // Repository Settings (ADR 0086).
        FolderCog,
        Plug,
        PlugZap,
        Unplug,
        // A Device whose last connection failed.
        CircleAlert,
        Trash,
        Download,
        Upload,
        CopySlash,
        FilePlus,
        // The transfer strip's Clear.
        BrushCleaning,
        // Tasks mode's scope and Layout (ADR 0068).
        ListFilter,
        Table,
        Kanban,
        Layers,
        Monitor,
        Server,
        ServerCrash,
        FoldHorizontal,
        // The right sidebar's strip of views (ADR 0076).
        FolderTree,
        GitCommitHorizontal,
        // Git Graph's button, its tags and its file tree's Expand All and Collapse All (ADR 0079).
        GitGraph,
        Tag,
        ChevronsUpDown,
        ChevronsDownUp,
        // A commit's file's Show Diff, and a branch's Show Only.
        FileDiff,
        Funnel,
    ]
);

pub(super) struct CondrAssets {
    pub(super) base: Assets,
}

impl CondrAssets {
    pub(super) fn new() -> Self {
        Self { base: Assets }
    }
}

impl AssetSource for CondrAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        // The file-type icons (assets/icons/NOTICE-FILE-ICONS) come from their own table.
        if let Some(bytes) = crate::widgets::file_icons::icon_bytes(path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        match path {
            APP_LOGO => Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/brand/condr.png"
            )))),
            "icons/circle.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/circle.svg"
            )))),
            "icons/circle-filled.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/circle-filled.svg"
            )))),
            "icons/server-plus.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/server-plus.svg"
            )))),
            "icons/folder-plus.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/folder-plus.svg"
            )))),
            "icons/arrow-left-right.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/arrow-left-right.svg"
            )))),
            "icons/git-branch.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/git-branch.svg"
            )))),
            "icons/maximize-2.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/maximize-2.svg"
            )))),
            "icons/minimize-2.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/minimize-2.svg"
            )))),
            "icons/coffee.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/coffee.svg"
            )))),
            "icons/qr-code.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/qr-code.svg"
            )))),
            "icons/claude.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/agents/claude.svg"
            )))),
            "icons/codex.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/agents/codex.svg"
            )))),
            "icons/opencode.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/agents/opencode.svg"
            )))),
            "icons/pi.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/agents/pi.svg"
            )))),
            "icons/omp.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/agents/omp.svg"
            )))),
            "icons/copilot.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/agents/copilot.svg"
            )))),
            "icons/kimi.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/agents/kimi.svg"
            )))),
            "icons/kilo.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/agents/kilo.svg"
            )))),
            "icons/qoder.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/agents/qoder.svg"
            )))),
            "icons/qwen.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/agents/qwen.svg"
            )))),
            "icons/goose.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/agents/goose.svg"
            )))),
            "icons/codebuddy.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/agents/codebuddy.svg"
            )))),
            "icons/minimax.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/agents/minimax.svg"
            )))),
            "icons/vibe.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/agents/vibe.svg"
            )))),
            "icons/cursor.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/agents/cursor.svg"
            )))),
            "icons/grok.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/agents/grok.svg"
            )))),
            "icons/antigravity.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/agents/antigravity.svg"
            )))),
            "icons/square-plus.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/square-plus.svg"
            )))),
            "icons/square-minus.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/square-minus.svg"
            )))),
            "icons/square-dot.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/square-dot.svg"
            )))),
            "icons/square-kanban.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/square-kanban.svg"
            )))),
            "icons/vscode.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/vscode.svg"
            )))),
            "icons/zed.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/zed.svg"
            )))),
            "icons/intellij.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/intellij.svg"
            )))),
            _ => match KitIcons.load(path)? {
                Some(bytes) => Ok(Some(bytes)),
                None => self.base.load(path),
            },
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut assets = self.base.list(path)?;
        if APP_LOGO.starts_with(path) {
            assets.push(APP_LOGO.into());
        }
        assets.extend(
            CONDR_ICON_PATHS
                .into_iter()
                .filter(|asset| asset.starts_with(path))
                .map(SharedString::from),
        );
        assets.extend(KitIcons.list(path)?);
        assets.extend(
            crate::widgets::file_icons::icon_paths()
                .filter(|asset| asset.starts_with(path))
                .map(SharedString::from),
        );
        Ok(assets)
    }
}
