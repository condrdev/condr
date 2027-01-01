//! What a Chat makes of its Entries' text, kept for as long as the text (ADR 0115): the
//! Markdown of an answer, a thought or a plan, and the Kit's `Diff` of an edit. New text goes
//! into the one it belongs to, so nothing else is parsed or highlighted again.

use super::host::Host;
use super::view::ChatView;
use crate::app::diff_pane::patch_text;
use crate::app::preview_pane::{LinkTarget, UnreachableImages, link_target, markdown_style};
use crate::app::syntax::{self, DiffHighlighter, language_for};
use crate::widgets::code_diff::{DIFF_REM, code_diff};
use condr_core::chat::{EntryId, ToolDiff};
use condr_core::is_absolute_path;
use gpui_kit::base::text::{MarkdownExtensions, TextView, TextViewState};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::diff::{Diff, DiffFile, DiffHunkSeparator, DiffMode, DiffState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::*;
use relative_path::{RelativePath, RelativePathBuf};
use rust_i18n::t;
use std::collections::HashMap;
use std::sync::Arc;

/// The most of a diff that is shown before it scrolls by itself, in rems.
const DIFF_MAX_HEIGHT: f32 = 16.;

/// A text by its Entry, and among that one's by a number of its own.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct TextKey {
    pub(super) entry: EntryId,
    pub(super) part: usize,
}

impl TextKey {
    /// The Entry's one text, which may grow.
    pub(super) fn of(entry: &EntryId) -> Self {
        Self {
            entry: entry.clone(),
            part: 0,
        }
    }
}

impl std::fmt::Display for TextKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}-{}", self.entry, self.part)
    }
}

#[derive(Default)]
pub(super) struct Texts {
    markdown: HashMap<TextKey, Markdown>,
    diffs: HashMap<TextKey, DiffView>,
    /// The texts taken in, a new one or a grown one: what a piece of new text costs.
    #[cfg(feature = "test-support")]
    pub(super) built: usize,
}

struct Markdown {
    state: Entity<TextViewState>,
    /// The Pane is a cached view, which only what it observes draws again.
    _changed: Subscription,
}

struct DiffView {
    /// `None` for hunks the Kit takes for no patch, such as edits numbered out of order.
    state: Option<Entity<DiffState>>,
    diff: ToolDiff,
    highlighter: DiffHighlighter,
    _changed: Option<Subscription>,
}

impl Texts {
    /// The Markdown state of `key`, made of `text` the first time it is drawn.
    pub(super) fn markdown<H: Host>(
        &mut self,
        key: TextKey,
        text: &str,
        cx: &mut Context<H>,
    ) -> Entity<TextViewState> {
        if let Some(markdown) = self.markdown.get(&key) {
            return markdown.state.clone();
        }
        #[cfg(feature = "test-support")]
        {
            self.built += 1;
        }
        let state = cx.new(|cx| TextViewState::markdown(text, cx));
        let changed = cx.observe(&state, |_, _, cx| cx.notify());
        self.markdown.insert(
            key,
            Markdown {
                state: state.clone(),
                _changed: changed,
            },
        );
        state
    }

    /// `entry`'s text is `text` now: what is new at its end goes in after the rest, and a
    /// selection in it stays.
    pub(super) fn grown(&mut self, entry: &EntryId, text: &str, cx: &mut Context<ChatView>) {
        if let Some(markdown) = self.markdown.get(&TextKey::of(entry)) {
            #[cfg(feature = "test-support")]
            {
                self.built += 1;
            }
            markdown
                .state
                .update(cx, |state, cx| state.set_text(text, cx));
        }
    }

    /// Whether `entry`'s text is still being read, so its height is not known yet.
    pub(super) fn is_parsing(&self, entry: &EntryId, cx: &App) -> bool {
        self.markdown
            .get(&TextKey::of(entry))
            .is_some_and(|markdown| markdown.state.read(cx).is_parsing())
    }

    /// Forgets what is not of an Entry `keep` accepts.
    pub(super) fn retain(&mut self, keep: impl Fn(&EntryId) -> bool) {
        self.markdown.retain(|key, _| keep(&key.entry));
        self.diffs.retain(|key, _| keep(&key.entry));
    }

    /// `diff` as the Kit draws it, as high as its lines up to a limit; `None` if it cannot.
    pub(super) fn diff(
        &mut self,
        key: TextKey,
        diff: &ToolDiff,
        cx: &mut Context<ChatView>,
    ) -> Option<AnyElement> {
        let highlighter = syntax::diff_highlighter(cx);
        let kept = self
            .diffs
            .get(&key)
            .is_some_and(|view| view.diff == *diff && Arc::ptr_eq(&view.highlighter, &highlighter));
        if !kept {
            let language = language_for(RelativePath::new(&diff.path));
            let highlight = highlighter.clone();
            let state = DiffFile::parse(&patch_text(Some(diff.status), &diff.hunks))
                .ok()
                .map(|files| {
                    let files = files
                        .into_iter()
                        .map(|file| file.with_language(language.clone()))
                        .collect::<Vec<_>>();
                    cx.new(|cx| {
                        DiffState::new(files, cx)
                            .with_mode(DiffMode::Unified)
                            .with_context_lines(None)
                            .with_syntax_highlighter(move |language, text| {
                                highlight(language, text)
                            })
                    })
                });
            let changed = state
                .as_ref()
                .map(|state| cx.observe(state, |_, _, cx| cx.notify()));
            self.diffs.insert(
                key.clone(),
                DiffView {
                    state,
                    diff: diff.clone(),
                    highlighter,
                    _changed: changed,
                },
            );
        }
        let state = self.diffs[&key].state.as_ref()?;
        // The Kit's own row height, since a `Diff` fills what it is given.
        let row = cx.theme().mono_font_size * 1.6;
        let lines: usize = diff.hunks.iter().map(|hunk| hunk.lines.len()).sum();
        let height = row * lines as f32 + DIFF_REM * 0.25 * diff.hunks.len() as f32;
        let most = cx.theme().font_size * DIFF_MAX_HEIGHT;
        let diff = Diff::new(state)
            .header_visible(false)
            .hunk_separator(DiffHunkSeparator::Simple)
            .size_full();
        Some(
            div()
                .w_full()
                .h(height.min(most))
                .child(code_diff(diff))
                .into_any_element(),
        )
    }
}

/// A Markdown text as a Chat shows it: selectable, each code block with Copy, its links
/// opened in the browser or in a Preview Pane. It loads nothing that the text names.
pub(super) fn markdown_view<H: Host>(
    state: &Entity<TextViewState>,
    places: &Places,
    cx: &mut Context<H>,
) -> TextView {
    let theme = cx.theme();
    let view = cx.weak_entity();
    let places = places.clone();
    TextView::new(state)
        .selectable(true)
        .style(markdown_style(
            theme,
            theme.mono_font_family.clone(),
            theme.mono_font_size,
        ))
        .shared_code_block_highlighter(syntax::code_block_highlighter(cx))
        .markdown_extensions(
            MarkdownExtensions::default()
                .plugin(UnreachableImages { all: true })
                .parser_revision(1),
        )
        .code_block_actions(|block, _, _| {
            let code = block.code();
            Clipboard::new("copy-code")
                .xsmall()
                .tooltip(t!("chat.copy"))
                .accessibility_label(t!("chat.copy"))
                .value(code)
        })
        .on_link_click(move |url, event, window, cx| {
            if let ClickEvent::Mouse(click) = event
                && click.up.button == MouseButton::Right
            {
                return;
            }
            let own = view.update(cx, |view, cx| view.follow_link(url, window, cx));
            if own.unwrap_or(true) {
                return;
            }
            match places.link(url) {
                LinkTarget::Browser => cx.open_url(url),
                LinkTarget::File(path) => {
                    let _ = view.update(cx, |view, cx| view.show_file(path, window, cx));
                }
                LinkTarget::Nothing => {}
            }
        })
}

/// Where the paths a CLI writes lie: below the Chat's directory, or absolute.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Places {
    /// The Workspace's Root Directory, `/`-separated.
    root: String,
    /// The Chat's directory below it; `None` outside.
    base: Option<RelativePathBuf>,
}

impl Places {
    pub(super) fn new(root: &std::path::Path, directory: &std::path::Path) -> Self {
        let root = slashed(&root.to_string_lossy());
        let base = below(&root, &slashed(&directory.to_string_lossy()));
        Self { root, base }
    }

    /// The Chat's `directory` unless it is the Root Directory: below that, or whole.
    pub(super) fn folder<'a>(&'a self, directory: &'a str) -> Option<&'a str> {
        match &self.base {
            Some(base) => Some(base.as_str()).filter(|base| !base.is_empty()),
            None => Some(directory),
        }
    }

    /// `path` as a file of the Workspace, when it is one.
    pub(super) fn file(&self, path: &str) -> Option<RelativePathBuf> {
        let path = slashed(path);
        if is_absolute_path(&path) {
            return below(&self.root, &path).filter(|path| !path.as_str().is_empty());
        }
        let path = self.base.as_ref()?.join_normalized(path);
        condr_core::valid_diff_path(&path).then_some(path)
    }

    /// Where a link of an answer goes. An Agent names a file as its CLI does, absolute or
    /// not, with a line after it.
    fn link(&self, url: &str) -> LinkTarget {
        let file = without_line(url);
        if is_absolute_path(file) {
            return self
                .file(file)
                .map_or(LinkTarget::Nothing, LinkTarget::File);
        }
        match &self.base {
            Some(base) => link_target(base, file),
            None => match link_target(RelativePath::new(""), file) {
                LinkTarget::File(_) => LinkTarget::Nothing,
                target => target,
            },
        }
    }
}

/// `path` without the `:12` or `:12:5` of a line in it.
fn without_line(path: &str) -> &str {
    let mut path = path;
    for _ in 0..2 {
        match path.rsplit_once(':') {
            Some((file, line))
                if !line.is_empty()
                    && line.bytes().all(|byte| byte.is_ascii_digit())
                    && !file.contains("://") =>
            {
                path = file;
            }
            _ => break,
        }
    }
    path
}

/// A Windows path, which has a drive or is a share, with the separators of any other.
fn slashed(path: &str) -> String {
    if is_absolute_path(path) && !path.starts_with('/') {
        path.replace('\\', "/")
    } else {
        path.to_owned()
    }
}

fn below(root: &str, path: &str) -> Option<RelativePathBuf> {
    let rest = path.strip_prefix(root.trim_end_matches('/'))?;
    if !rest.is_empty() && !rest.starts_with('/') {
        return None;
    }
    let path = RelativePathBuf::from(rest.trim_matches('/')).normalize();
    (path.as_str().is_empty() || condr_core::valid_diff_path(&path)).then_some(path)
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI's own `test` attribute would shadow the standard one.
    use super::{LinkTarget, Places};
    use std::path::Path;

    #[test]
    fn a_path_is_the_workspaces_file_from_the_chats_directory_or_absolute() {
        let places = Places::new(Path::new("/w/condr"), Path::new("/w/condr/crates/gui"));
        let file = |path| places.file(path).map(|path| path.to_string());
        assert_eq!(places.folder("/w/condr/crates/gui"), Some("crates/gui"));
        assert_eq!(file("src/app.rs").as_deref(), Some("crates/gui/src/app.rs"));
        assert_eq!(file("../core/a.rs").as_deref(), Some("crates/core/a.rs"));
        assert_eq!(file("/w/condr/README.md").as_deref(), Some("README.md"));
        assert_eq!(file("/w/condr2/README.md"), None);
        assert_eq!(file("/etc/passwd"), None);

        let root = Places::new(Path::new("/w/condr"), Path::new("/w/condr"));
        assert_eq!(root.folder("/w/condr"), None);
        // The Chat works outside the Workspace, as a past conversation's may.
        let outside = Places::new(Path::new("/w/condr"), Path::new("/w/other"));
        assert_eq!(outside.folder("/w/other"), Some("/w/other"));
        assert_eq!(outside.file("a.rs"), None);
        assert_eq!(
            outside.file("/w/condr/a.rs").map(|path| path.to_string()),
            Some("a.rs".into())
        );
    }

    #[test]
    fn a_windows_servers_paths_are_read_as_its_own() {
        let places = Places::new(Path::new(r"C:\w\condr"), Path::new(r"C:\w\condr\gui"));
        assert_eq!(places.folder(r"C:\w\condr\gui"), Some("gui"));
        assert_eq!(
            places.file(r"C:\w\condr\gui\a.rs").unwrap().as_str(),
            "gui/a.rs"
        );
    }

    #[test]
    fn a_link_opens_the_file_an_agent_names_with_its_line() {
        let places = Places::new(Path::new("/w/condr"), Path::new("/w/condr"));
        let file = |path: &str| LinkTarget::File(path.into());
        assert_eq!(places.link("src/app.rs:12"), file("src/app.rs"));
        assert_eq!(places.link("src/app.rs:12:5"), file("src/app.rs"));
        assert_eq!(places.link("/w/condr/src/app.rs:12"), file("src/app.rs"));
        assert_eq!(places.link("src/app.rs#L12"), file("src/app.rs"));
        assert_eq!(places.link("https://condr.dev:8080"), LinkTarget::Browser);
        assert_eq!(places.link("/etc/passwd"), LinkTarget::Nothing);
        assert_eq!(places.link("file:///etc/passwd"), LinkTarget::Nothing);
    }
}
