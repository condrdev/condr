//! Syntax highlighting for the Preview Pane's Editor (ADR 0032), the code blocks of a
//! rendered Markdown file (ADR 0037) and the Diff Pane (ADR 0046): the Sublime syntaxes
//! `bat` curates, parsed by syntect on Oniguruma behind GPUI Kit's `InputHighlighter`,
//! code block and Diff seams, and coloured by the theme Settings picks.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ops::Range,
    rc::Rc,
    sync::{
        Arc, LazyLock, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

use gpui_kit::base::text::CodeBlock;
use gpui_kit::component::input::{
    EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter,
    InputHighlighterFactory, Rope,
};
use gpui_kit::component::theme::Theme as GuiTheme;
use gpui_kit::{
    App, Context, FontWeight, Global, HighlightStyle, Hsla, Rgba, SharedString, Task,
    UnderlineStyle, Window, px,
};
use relative_path::RelativePath;
use syntect::{
    easy::ScopeRangeIterator,
    highlighting::{Color, FontStyle, Highlighter, Style, Theme, ThemeSet},
    parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet},
};
use two_face::theme::{EmbeddedLazyThemeSet, EmbeddedThemeName};

macro_rules! vendored {
    ($file:literal) => {
        Source::Vendored(include_str!(concat!(
            "../../assets/code_themes/",
            $file,
            ".tmTheme"
        )))
    };
}

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);
static BUNDLED_THEMES: LazyLock<EmbeddedLazyThemeSet> = LazyLock::new(two_face::theme::extra);

/// Longer lines are left plain, as Kit's own painting does past the same length: a
/// minified bundle would otherwise keep a background thread busy for seconds.
const MAX_LINE_LENGTH: usize = 10_000;

/// How many code blocks keep their parser: enough for several Chats streaming at once.
const MAX_RECENT_BLOCKS: usize = 8;

/// Where a theme Settings offers comes from.
enum Source {
    Bundled(EmbeddedThemeName),
    /// A tmTheme `cargo xtask code-themes` vendored.
    Vendored(&'static str),
}

/// The themes Settings offers, by the name it shows and stores, in alphabetical order: a
/// light and a dark variant of each family that has both.
const CODE_THEMES: &[(&str, Source)] = &[
    ("Dracula", Source::Bundled(EmbeddedThemeName::Dracula)),
    ("GitHub Dark", vendored!("github-dark")),
    ("GitHub Light", vendored!("github-light")),
    (
        "Gruvbox Dark",
        Source::Bundled(EmbeddedThemeName::GruvboxDark),
    ),
    (
        "Gruvbox Light",
        Source::Bundled(EmbeddedThemeName::GruvboxLight),
    ),
    ("JetBrains Darcula", vendored!("jetbrains-darcula")),
    ("JetBrains Light", vendored!("jetbrains-light")),
    ("Nord", Source::Bundled(EmbeddedThemeName::Nord)),
    (
        "One Half Dark",
        Source::Bundled(EmbeddedThemeName::OneHalfDark),
    ),
    (
        "One Half Light",
        Source::Bundled(EmbeddedThemeName::OneHalfLight),
    ),
    (
        "Solarized Dark",
        Source::Bundled(EmbeddedThemeName::SolarizedDark),
    ),
    (
        "Solarized Light",
        Source::Bundled(EmbeddedThemeName::SolarizedLight),
    ),
    ("Tokyo Night", vendored!("tokyo-night")),
    ("Tokyo Night Day", vendored!("tokyo-night-day")),
];

/// Each theme, loaded the first time it paints.
static LOADED: [OnceLock<Theme>; CODE_THEMES.len()] =
    [const { OnceLock::new() }; CODE_THEMES.len()];

/// What an empty theme name, Settings' "Default", paints with in a light and a dark GUI.
const DEFAULT_LIGHT_THEME: &str = "GitHub Light";
const DEFAULT_DARK_THEME: &str = "GitHub Dark";

pub(crate) fn theme_names() -> impl Iterator<Item = &'static str> {
    CODE_THEMES.iter().map(|(name, _)| *name)
}

/// The named theme when Settings offers it, else the default for the GUI's mode.
fn theme(name: &str, dark: bool) -> &'static Theme {
    let default = if dark {
        DEFAULT_DARK_THEME
    } else {
        DEFAULT_LIGHT_THEME
    };
    let position = |wanted: &str| CODE_THEMES.iter().position(|(name, _)| *name == wanted);
    let index = position(name)
        .or_else(|| position(default))
        .expect("the default themes are listed");
    LOADED[index].get_or_init(|| match CODE_THEMES[index].1 {
        Source::Bundled(name) => BUNDLED_THEMES.get(name).clone(),
        Source::Vendored(plist) => ThemeSet::load_from_reader(&mut std::io::Cursor::new(plist))
            .expect("a vendored theme parses"),
    })
}

/// The theme Settings chose, empty for Default, and the one the highlighters paint with
/// now. Every highlighter holds `painting`, so a new choice recolours each open Editor
/// on its next paint without parsing it again.
pub(crate) struct CodeTheme {
    pub(crate) name: SharedString,
    painting: Rc<Cell<&'static Theme>>,
}

impl Global for CodeTheme {}

/// Records the chosen theme and applies it.
pub(crate) fn set_code_theme(name: SharedString, cx: &mut App) {
    let painting = painting(cx);
    cx.set_global(CodeTheme { name, painting });
    apply_code_theme(cx);
}

fn painting(cx: &App) -> Rc<Cell<&'static Theme>> {
    cx.try_global::<CodeTheme>().map_or_else(
        || Rc::new(Cell::new(theme("", false))),
        |chosen| chosen.painting.clone(),
    )
}

/// Paints with the chosen theme and gives Kit's code editors its background and
/// current-line colours, so the gutter matches the text. Changing the GUI mode resets
/// Kit's highlight theme, and Default follows the mode, so this runs again after every
/// mode change.
pub(crate) fn apply_code_theme(cx: &mut App) {
    let Some(code) = cx.try_global::<CodeTheme>() else {
        return;
    };
    let chosen = theme(&code.name, GuiTheme::global(cx).is_dark());
    code.painting.set(chosen);
    let default = code.name.is_empty();

    let gui = GuiTheme::global_mut(cx);
    let mut highlight = (*gui.highlight_theme).clone();
    // Default sits on the interface's own surface (ADR 0062); a named theme brings its own.
    let background = if default {
        Some(gui.background)
    } else {
        chosen.settings.background.map(hsla)
    };
    highlight.style.editor_background = background;
    highlight.style.editor_gutter_background = background;
    highlight.style.editor_foreground = chosen.settings.foreground.map(text_color);
    highlight.style.editor_active_line = chosen.settings.line_highlight.map(hsla);
    gui.highlight_theme = Arc::new(highlight);
    cx.refresh_windows();
}

/// Builds a highlighter for the language names the Editors use: a file extension
/// (`rs`), a file name the syntax lists (`Makefile`) or a syntax name (`diff`). A name
/// without a syntax still gets one, to paint the text in the theme's foreground.
pub(crate) fn highlighter_factory(cx: &App) -> InputHighlighterFactory {
    let painting = painting(cx);
    Rc::new(move |language| {
        Some(Box::new(SyntaxHighlighter::new(
            language,
            syntax_for(language),
            painting.clone(),
        )) as Box<dyn InputHighlighter>)
    })
}

/// Colours the fenced code blocks of a rendered Markdown file by their info string.
pub(crate) type CodeBlockHighlighter =
    Arc<dyn Fn(&CodeBlock) -> Vec<(Range<usize>, HighlightStyle)> + Send + Sync>;

/// Colours one side of a Diff Pane hunk, given the file's language name.
pub(crate) type DiffHighlighter =
    Arc<dyn Fn(&str, &str) -> Vec<(Range<usize>, HighlightStyle)> + Send + Sync>;

/// The code block highlighter for the theme painting now. Kit keeps a block's colours
/// only while it is handed the same highlighter, so there is one per theme.
pub(crate) fn code_block_highlighter(cx: &App) -> CodeBlockHighlighter {
    highlighters(cx).0
}

/// The Diff highlighter for the theme painting now. Kit keeps the styles it returns, so
/// a Diff handed another one still paints with that one's theme.
pub(crate) fn diff_highlighter(cx: &App) -> DiffHighlighter {
    highlighters(cx).1
}

fn highlighters(cx: &App) -> (CodeBlockHighlighter, DiffHighlighter) {
    thread_local! {
        static SHARED: RefCell<Option<(&'static Theme, CodeBlockHighlighter, DiffHighlighter)>> =
            const { RefCell::new(None) };
        /// Outside the highlighter, which has to be `Send` and a parser is not.
        static RECENT_BLOCKS: RefCell<RecentBlocks> = RefCell::default();
    }
    let theme = painting(cx).get();
    SHARED.with_borrow_mut(|shared| match shared {
        Some((shared_theme, block, diff)) if std::ptr::eq(*shared_theme, theme) => {
            (block.clone(), diff.clone())
        }
        _ => {
            // ponytail: a block parses on the UI thread the first time it paints; Markdown
            // blocks are short, move it off if a long one shows. Kit runs a Diff's off it.
            let block: CodeBlockHighlighter = Arc::new(move |block| {
                block.lang().map_or_else(Vec::new, |language| {
                    RECENT_BLOCKS
                        .with_borrow_mut(|recent| recent.highlight(theme, &language, &block.code()))
                })
            });
            let diff: DiffHighlighter =
                Arc::new(move |language, text| highlight(theme, language, text));
            *shared = Some((theme, block.clone(), diff.clone()));
            (block, diff)
        }
    })
}

/// Styles all of `text` at once, for Kit's seams that take styles rather than an
/// `InputHighlighter`.
fn highlight(
    theme: &'static Theme,
    language: &str,
    text: &str,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let Some(syntax) = syntax_for(language) else {
        return Vec::new();
    };
    let Some(parsed) = parse(text, syntax, &AtomicBool::new(false)) else {
        return Vec::new();
    };
    styled(theme, parsed.spans, &parsed.stacks)
}

fn styled(
    theme: &'static Theme,
    spans: Vec<(Range<usize>, u32)>,
    stacks: &[Vec<Scope>],
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut styles = StackStyles::new(theme, stacks.len());
    spans
        .into_iter()
        .map(|(range, stack)| (range, styles.get(stack, stacks)))
        .collect()
}

/// The code blocks highlighted last, the latest at the end. Kit hands over a block's whole
/// text each time a Chat's answer adds to it (ADR 0115), so its parser is found again by
/// the text it has read.
#[derive(Default)]
struct RecentBlocks(Vec<RecentBlock>);

struct RecentBlock {
    syntax: &'static SyntaxReference,
    /// The complete lines `parser` has read.
    read: String,
    parser: Parser,
}

impl RecentBlocks {
    /// What `highlight` gives, parsing only what follows the lines already read.
    fn highlight(
        &mut self,
        theme: &'static Theme,
        language: &str,
        text: &str,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let Some(syntax) = syntax_for(language) else {
            return Vec::new();
        };
        // The longest, so that a block does not take over another that only starts alike.
        let known = (0..self.0.len())
            .filter(|&index| {
                let block = &self.0[index];
                std::ptr::eq(block.syntax, syntax) && text.starts_with(&block.read)
            })
            .max_by_key(|&index| self.0[index].read.len());
        let mut block = match known {
            Some(index) => self.0.remove(index),
            None => RecentBlock {
                syntax,
                read: String::new(),
                parser: Parser::new(syntax),
            },
        };

        let (complete, unfinished) = text.split_at(text.rfind('\n').map_or(0, |at| at + 1));
        let added = &complete[block.read.len()..];
        for line in added.split_inclusive('\n') {
            block.parser.line(line);
        }
        block.read.push_str(added);
        // The last line may still grow, so the parser kept has not read it.
        let mut parser = block.parser.clone();
        if !unfinished.is_empty() {
            parser.line(unfinished);
        }

        if self.0.len() == MAX_RECENT_BLOCKS {
            self.0.remove(0);
        }
        self.0.push(block);
        styled(theme, parser.spans, &parser.stacks)
    }
}

fn syntax_for(language: &str) -> Option<&'static SyntaxReference> {
    let syntaxes = &*SYNTAXES;
    syntaxes
        .find_syntax_by_token(language)
        .filter(|syntax| syntax.name != syntaxes.find_syntax_plain_text().name)
}

/// What a parse found, and the styles one theme gives it.
#[derive(Default)]
struct Parsed {
    /// Ordered, non-overlapping byte ranges, each with the index of its scope stack.
    spans: Vec<(Range<usize>, u32)>,
    stacks: Vec<Vec<Scope>>,
    styles: Option<StackStyles>,
}

/// The style of each stack under one theme, resolved the first time painting needs it.
struct StackStyles {
    theme: &'static Theme,
    highlighter: Highlighter<'static>,
    by_stack: Vec<Option<HighlightStyle>>,
}

impl StackStyles {
    fn new(theme: &'static Theme, stacks: usize) -> Self {
        Self {
            theme,
            highlighter: Highlighter::new(theme),
            by_stack: vec![None; stacks],
        }
    }

    fn get(&mut self, stack: u32, stacks: &[Vec<Scope>]) -> HighlightStyle {
        let Self {
            theme,
            highlighter,
            by_stack,
        } = self;
        *by_stack[stack as usize].get_or_insert_with(|| {
            highlight_style(
                highlighter.style_for_stack(&stacks[stack as usize]),
                theme.settings.background,
            )
        })
    }
}

struct SyntaxHighlighter {
    language: SharedString,
    syntax: Option<&'static SyntaxReference>,
    painting: Rc<Cell<&'static Theme>>,
    /// The text `parsed` describes, as Kit last handed it over.
    text: Rope,
    parsed: Rc<RefCell<Parsed>>,
    parse: Option<Task<()>>,
}

impl SyntaxHighlighter {
    fn new(
        language: &str,
        syntax: Option<&'static SyntaxReference>,
        painting: Rc<Cell<&'static Theme>>,
    ) -> Self {
        Self {
            language: SharedString::from(language.to_owned()),
            syntax,
            painting,
            text: Rope::new(),
            parsed: Rc::default(),
            parse: None,
        }
    }
}

impl InputHighlighter for SyntaxHighlighter {
    fn language(&self) -> SharedString {
        self.language.clone()
    }

    fn update(
        &mut self,
        _: Option<InputEdit>,
        text: &Rope,
        _: bool,
        window: &mut Window,
        cx: &mut Context<EditorState>,
    ) {
        let Some(syntax) = self.syntax else {
            return;
        };
        // Every refresh of a read-only Editor reaches here as a whole-document edit, so
        // the part that changed comes from comparing the texts. The old colours stay on
        // the unchanged start and end while the new parse runs, so an agent editing the
        // shown file neither blanks nor shifts them.
        keep_unchanged(&mut self.parsed.borrow_mut().spans, &self.text, text);
        self.text = text.clone();

        // ponytail: every update parses the whole text again (a second or so for a 1 MiB
        // file); cache a ParseState every few hundred lines and resume from the one
        // before the change if agents editing large files make that visible.
        let parsed = self.parsed.clone();
        let text = text.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        self.parse = Some(cx.spawn_in(window, async move |editor, cx| {
            let _cancel = CancelOnDrop(cancel.clone());
            let result = cx
                .background_executor()
                .spawn(async move { parse(&text.to_string(), syntax, &cancel) })
                .await;
            if let Some(result) = result {
                *parsed.borrow_mut() = result;
                editor.update(cx, |_, cx| cx.notify()).ok();
            }
        }));
    }

    fn styles(
        &self,
        range: &Range<usize>,
        _: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let theme = self.painting.get();
        // Kit draws unstyled text in the GUI's foreground; the theme's own keeps it
        // readable on the theme's background.
        let plain = HighlightStyle {
            color: theme.settings.foreground.map(text_color),
            ..HighlightStyle::default()
        };
        let mut parsed = self.parsed.borrow_mut();
        let Parsed {
            spans,
            stacks,
            styles,
        } = &mut *parsed;
        let styles = match styles {
            Some(styles) if std::ptr::eq(styles.theme, theme) => styles,
            _ => styles.insert(StackStyles::new(theme, stacks.len())),
        };

        let first = spans.partition_point(|(span, _)| span.end <= range.start);
        let mut runs = Vec::new();
        let mut at = range.start;
        for (span, stack) in spans[first..]
            .iter()
            .take_while(|(span, _)| span.start < range.end)
        {
            let start = span.start.max(at);
            let end = span.end.min(range.end);
            if at < start {
                runs.push((at..start, plain));
            }
            runs.push((start..end, styles.get(*stack, stacks)));
            at = end;
        }
        if at < range.end {
            runs.push((at..range.end, plain));
        }
        runs
    }

    fn fold_ranges(&self, _: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}

/// Stops the background parse once the task awaiting it is dropped for a newer one.
struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Parses `text` from the start, or gives up when `cancel` is set.
fn parse(text: &str, syntax: &SyntaxReference, cancel: &AtomicBool) -> Option<Parsed> {
    let mut parser = Parser::new(syntax);
    for line in text.split_inclusive('\n') {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        parser.line(line);
    }
    Some(Parsed {
        spans: parser.spans,
        stacks: parser.stacks,
        styles: None,
    })
}

/// A parse between two lines: what it found so far, and what the next line needs.
#[derive(Clone)]
struct Parser {
    state: ParseState,
    stack: ScopeStack,
    /// As in `Parsed`, with `ids` finding a stack's index.
    spans: Vec<(Range<usize>, u32)>,
    stacks: Vec<Vec<Scope>>,
    ids: HashMap<Vec<Scope>, u32>,
    offset: usize,
}

impl Parser {
    fn new(syntax: &SyntaxReference) -> Self {
        Self {
            state: ParseState::new(syntax),
            stack: ScopeStack::new(),
            spans: Vec::new(),
            stacks: Vec::new(),
            ids: HashMap::new(),
            offset: 0,
        }
    }

    /// Reads the next line, its line break included. One the syntax fails on stays plain.
    fn line(&mut self, line: &str) {
        #[cfg(test)]
        tests::LINES_PARSED.set(tests::LINES_PARSED.get() + 1);
        let start = self.offset;
        self.offset += line.len();
        if line.len() > MAX_LINE_LENGTH {
            return;
        }
        let Ok(ops) = self.state.parse_line(line, &SYNTAXES) else {
            return;
        };
        for (range, op) in ScopeRangeIterator::new(&ops, line) {
            if self.stack.apply(op).is_err() {
                break;
            }
            if range.is_empty() {
                continue;
            }
            let scopes = self.stack.as_slice();
            let id = match self.ids.get(scopes) {
                Some(&id) => id,
                None => {
                    let id = self.stacks.len() as u32;
                    self.stacks.push(scopes.to_vec());
                    self.ids.insert(scopes.to_vec(), id);
                    id
                }
            };
            let range = start + range.start..start + range.end;
            match self.spans.last_mut() {
                Some((last, last_id)) if last.end == range.start && *last_id == id => {
                    last.end = range.end;
                }
                _ => self.spans.push((range, id)),
            }
        }
    }
}

fn highlight_style(style: Style, background: Option<Color>) -> HighlightStyle {
    let font = style.font_style;
    HighlightStyle {
        color: Some(text_color(style.foreground)),
        // A theme resolves every scope to some background; only one that differs from
        // the editor's is a highlight of its own, such as a diff's added line.
        background_color: (Some(style.background) != background).then(|| hsla(style.background)),
        font_weight: font.contains(FontStyle::BOLD).then_some(FontWeight::BOLD),
        font_style: font
            .contains(FontStyle::ITALIC)
            .then_some(gpui_kit::FontStyle::Italic),
        underline: font.contains(FontStyle::UNDERLINE).then(|| UnderlineStyle {
            thickness: px(1.),
            ..UnderlineStyle::default()
        }),
        ..HighlightStyle::default()
    }
}

fn hsla(color: Color) -> Hsla {
    Rgba {
        r: f32::from(color.r) / 255.,
        g: f32::from(color.g) / 255.,
        b: f32::from(color.b) / 255.,
        a: f32::from(color.a) / 255.,
    }
    .into()
}

/// Text ignores a theme's alpha, as bat does: gruvbox gives its foreground half of it.
fn text_color(color: Color) -> Hsla {
    hsla(Color { a: 255, ..color })
}

/// Keeps the spans on the start and end `old` and `new` share, the end ones moved to
/// where that text now sits, and drops the rest.
fn keep_unchanged<T>(spans: &mut Vec<(Range<usize>, T)>, old: &Rope, new: &Rope) {
    let prefix = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let longest_suffix = old.len().min(new.len()) - prefix;
    let suffix = old
        .bytes_at(old.len())
        .reversed()
        .zip(new.bytes_at(new.len()).reversed())
        .take(longest_suffix)
        .take_while(|(a, b)| a == b)
        .count();
    let old_end = old.len() - suffix;
    let new_end = new.len() - suffix;
    spans.retain_mut(|(range, _)| {
        if range.end <= prefix {
            true
        } else if range.start >= old_end {
            *range = range.start - old_end + new_end..range.end - old_end + new_end;
            true
        } else {
            false
        }
    });
}

/// The highlighter name for a file: its extension, which `syntax::highlighter_factory` resolves
/// (`rs` → Rust); an unknown one leaves the text plain.
pub(super) fn language_for(path: &RelativePath) -> SharedString {
    path.extension()
        .map(|extension| extension.to_ascii_lowercase())
        .unwrap_or_else(|| "text".to_owned())
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// Lines this test's thread has parsed.
        pub(super) static LINES_PARSED: Cell<usize> = const { Cell::new(0) };
    }

    struct NoTheme;

    impl HighlightStyleResolver for NoTheme {
        fn style(&self, _: &str) -> Option<HighlightStyle> {
            None
        }
    }

    /// A highlighter over `text` as parsed, painting with the named theme.
    fn highlighted(language: &str, text: &str, theme_name: &str) -> SyntaxHighlighter {
        let syntax = syntax_for(language);
        let highlighter = SyntaxHighlighter::new(
            language,
            syntax,
            Rc::new(Cell::new(theme(theme_name, false))),
        );
        if let Some(syntax) = syntax {
            *highlighter.parsed.borrow_mut() =
                parse(text, syntax, &AtomicBool::new(false)).expect("not cancelled");
        }
        highlighter
    }

    /// The style painted at the start of `needle`.
    fn style_at(highlighter: &SyntaxHighlighter, text: &str, needle: &str) -> HighlightStyle {
        let at = text.find(needle).expect("the needle is in the text");
        highlighter.styles(&(at..at + 1), &NoTheme)[0].1
    }

    #[test]
    fn languages_resolve_by_extension_file_name_or_syntax_name() {
        // Kotlin is here because Kit's tree-sitter Kotlin once shipped without ever
        // colouring a file.
        for language in [
            "rs", "ts", "tsx", "kt", "toml", "md", "yml", "Makefile", "diff",
        ] {
            assert!(syntax_for(language).is_some(), "{language}");
        }
        for language in ["text", "txt", "no-such-language"] {
            assert!(syntax_for(language).is_none(), "{language}");
        }
    }

    #[test]
    fn every_theme_loads_and_default_follows_the_mode() {
        let names: Vec<_> = theme_names().collect();
        assert!(
            names.is_sorted_by_key(|name| name.to_lowercase()),
            "Settings lists the themes by name"
        );
        assert!(names.contains(&DEFAULT_LIGHT_THEME) && names.contains(&DEFAULT_DARK_THEME));
        for name in names {
            // Loading parses a vendored tmTheme; each must come with its own colours.
            let settings = &theme(name, false).settings;
            assert!(
                settings.background.is_some() && settings.foreground.is_some(),
                "{name}"
            );
        }

        assert!(std::ptr::eq(
            theme("", false),
            theme(DEFAULT_LIGHT_THEME, false)
        ));
        assert!(std::ptr::eq(
            theme("", true),
            theme(DEFAULT_DARK_THEME, true)
        ));
        assert!(std::ptr::eq(
            theme("no such theme", true),
            theme(DEFAULT_DARK_THEME, true)
        ));
        assert!(
            std::ptr::eq(theme("Dracula", false), theme("Dracula", true)),
            "a named theme holds in either mode"
        );
    }

    #[test]
    fn the_theme_colours_each_scope_and_the_rest_in_its_foreground() {
        let text = "// note\nfn main() { let s = \"x\"; }\n";
        let highlighter = highlighted("rs", text, "GitHub Light");
        let comment = style_at(&highlighter, text, "// note");
        let keyword = style_at(&highlighter, text, "fn");
        let string = style_at(&highlighter, text, "\"x\"");
        assert!(comment.color != keyword.color && keyword.color != string.color);

        let foreground = theme("GitHub Light", false)
            .settings
            .foreground
            .map(text_color);
        let plain = highlighted("text", "just words\n", "GitHub Light");
        assert_eq!(style_at(&plain, "just words\n", "words").color, foreground);
    }

    #[test]
    fn a_new_theme_recolours_without_parsing_again() {
        let text = "fn main() {}\n";
        let highlighter = highlighted("rs", text, "GitHub Light");
        let before = style_at(&highlighter, text, "fn");
        highlighter.painting.set(theme("Solarized Light", false));
        let after = style_at(&highlighter, text, "fn");
        assert_ne!(before.color, after.color);
    }

    #[test]
    fn styles_cover_the_asked_range() {
        let text = "fn main() {}\n";
        let highlighter = highlighted("rs", text, "GitHub Light");
        let runs = highlighter.styles(&(1..text.len()), &NoTheme);
        assert_eq!(runs.first().unwrap().0.start, 1);
        assert_eq!(runs.last().unwrap().0.end, text.len());
        assert!(runs.windows(2).all(|pair| pair[0].0.end == pair[1].0.start));
    }

    #[test]
    fn code_blocks_and_diffs_are_coloured_by_their_language() {
        let theme = theme("GitHub Light", false);
        let code = "fn main() {}\n";
        let runs = highlight(theme, "rust", code);
        let keyword = runs.iter().find(|(range, _)| range.start == 0).unwrap().1;
        let name = runs.iter().find(|(range, _)| range.start == 3).unwrap().1;
        assert_ne!(keyword.color, name.color);
        assert_eq!(
            highlight(theme, "rs", code),
            runs,
            "an extension names it too"
        );
        assert!(
            highlight(theme, "text", code).is_empty(),
            "a name without a syntax stays plain"
        );
    }

    /// Highlights `text` as a block's next state, checks it against a parse of the whole,
    /// and returns how many lines it parsed.
    fn highlight_next(recent: &mut RecentBlocks, language: &str, text: &str) -> usize {
        let theme = theme("GitHub Light", false);
        LINES_PARSED.set(0);
        let styles = recent.highlight(theme, language, text);
        let parsed = LINES_PARSED.get();
        assert!(!styles.is_empty());
        assert!(
            styles == highlight(theme, language, text),
            "{language} differs from a whole parse at {} bytes",
            text.len()
        );
        parsed
    }

    #[test]
    fn a_growing_block_is_parsed_from_its_last_line_on() {
        let start = "/* one\n * two */\r\nfn main() {\r\n    let s = \"é\n  // in it\n\";\n\n";
        let long = format!("let long = \"{}\"; /*\n", "x".repeat(MAX_LINE_LENGTH));
        let end = "still a comment */ let r = r#\"raw\n\"# ; // done\n}\n// last";
        let pieces = |text: &str, size: usize| -> Vec<String> {
            let chars: Vec<char> = text.chars().collect();
            chars
                .chunks(size)
                .map(|piece| piece.iter().collect())
                .collect()
        };
        for size in [1, 3, 20] {
            let mut recent = RecentBlocks::default();
            let mut text = String::new();
            for piece in [pieces(start, size), pieces(&long, 4_000), pieces(end, size)].concat() {
                text.push_str(&piece);
                let finished = piece.matches('\n').count();
                let unfinished = usize::from(!text.ends_with('\n'));
                assert_eq!(
                    highlight_next(&mut recent, "rs", &text),
                    finished + unfinished
                );
            }
            assert_eq!(recent.0.len(), 1);
        }
    }

    #[test]
    fn blocks_growing_in_turn_each_go_on() {
        // The first two start alike, and the third has the same text in another language.
        let blocks = [
            ("rs", "let a = 1;\nlet b = \"\n"),
            ("rs", "let a = 1;\n/* c\n"),
            ("js", "let a = 1;\nlet b = \"\n"),
        ];
        let mut recent = RecentBlocks::default();
        let mut texts = blocks.map(|(language, text)| {
            highlight_next(&mut recent, language, text);
            (language, text.to_owned())
        });
        assert_eq!(recent.0.len(), 3);
        for _ in 0..5 {
            for (language, text) in &mut texts {
                text.push_str("more */ \" 1\n");
                assert_eq!(highlight_next(&mut recent, language, text), 1);
            }
        }
        assert_eq!(recent.0.len(), 3);
    }

    #[test]
    fn a_changed_line_parses_the_block_again() {
        let mut recent = RecentBlocks::default();
        assert_eq!(
            highlight_next(&mut recent, "rs", "let a;\nlet b;\nlet c;\n"),
            3
        );
        assert_eq!(
            highlight_next(&mut recent, "rs", "/* a;\nlet b;\nlet c;\n"),
            3
        );
        assert_eq!(
            highlight_next(&mut recent, "rs", "/* a;\nlet b;"),
            2,
            "a shorter text has lost a line that was read"
        );
    }

    #[test]
    fn only_the_blocks_highlighted_last_are_kept() {
        let mut recent = RecentBlocks::default();
        let mut growing = "// growing\n".to_owned();
        highlight_next(&mut recent, "rs", &growing);
        for other in 0..3 * MAX_RECENT_BLOCKS {
            highlight_next(&mut recent, "rs", &format!("// other {other}\n"));
            growing.push_str("// more\n");
            assert_eq!(highlight_next(&mut recent, "rs", &growing), 1);
            assert!(recent.0.len() <= MAX_RECENT_BLOCKS);
        }
        assert_eq!(recent.0.len(), MAX_RECENT_BLOCKS);
        assert_eq!(
            highlight_next(&mut recent, "rs", "// other 0\n"),
            1,
            "a block let go is parsed again"
        );
    }

    #[test]
    fn a_cancelled_parse_gives_up() {
        let syntax = syntax_for("rs").unwrap();
        assert!(parse("fn main() {}\n", syntax, &AtomicBool::new(true)).is_none());
    }

    #[test]
    fn an_edit_keeps_the_spans_on_either_side() {
        let old = Rope::from("aaa\nbbb\nccc\n");
        let new = Rope::from("aaa\nXXXXX\nccc\n");
        let mut spans = vec![(0..3, "a"), (4..7, "b"), (8..11, "c")];
        keep_unchanged(&mut spans, &old, &new);
        assert_eq!(spans, vec![(0..3, "a"), (10..13, "c")]);

        let mut spans = vec![(0..3, "a"), (4..7, "b")];
        keep_unchanged(&mut spans, &old, &old);
        assert_eq!(
            spans,
            vec![(0..3, "a"), (4..7, "b")],
            "an unchanged text keeps all"
        );
    }

    #[test]
    fn the_highlighter_follows_the_extension_and_falls_back_to_plain_text() {
        assert_eq!(
            language_for(RelativePath::new("src/main.RS")).as_ref(),
            "rs"
        );
        assert_eq!(
            language_for(RelativePath::new("Cargo.toml")).as_ref(),
            "toml"
        );
        assert_eq!(
            language_for(RelativePath::new("Dockerfile")).as_ref(),
            "text"
        );
        assert_eq!(
            language_for(RelativePath::new(".gitignore")).as_ref(),
            "text"
        );
    }
}
