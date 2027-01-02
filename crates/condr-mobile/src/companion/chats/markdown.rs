//! An answer's Markdown as the blocks both apps draw (ADR 0115). The list is flat, each
//! block saying what it stands in, so that an app lays every one out as a row of its own.

use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

/// How deep a block may stand in lists and quotes before the rest stands beside it: a
/// phone's width takes no more.
const MOST_INSETS: usize = 8;

/// One block of an answer, a plan or a thought.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatBlock {
    /// Unique within its text, and the same as the text grows.
    pub id: u32,
    /// The quotes and list items it stands in, outermost first.
    pub insets: Vec<ChatInset>,
    /// What the list item it begins is marked with.
    pub marker: Option<ChatListMarker>,
    pub content: ChatBlockContent,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum ChatInset {
    Quote,
    List,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum ChatListMarker {
    Bullet,
    Number { number: u64 },
    Task { done: bool },
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum ChatBlockContent {
    Paragraph {
        text: RichText,
    },
    /// `level` is 1 to 6.
    Heading {
        level: u8,
        text: RichText,
    },
    /// `language` is empty when the answer names none.
    Code {
        language: String,
        text: String,
    },
    Table {
        columns: Vec<ChatColumn>,
        header: Vec<RichText>,
        rows: Vec<Vec<RichText>>,
    },
    Rule,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum ChatColumn {
    Leading,
    Center,
    Trailing,
}

/// Text with its inline styles; `spans` may overlap.
#[derive(Clone, Debug, Default, Eq, PartialEq, uniffi::Record)]
pub struct RichText {
    pub text: String,
    pub spans: Vec<TextSpan>,
}

/// `start` and `end` count UTF-16 units, as both platforms index their text.
#[derive(Clone, Debug, Eq, PartialEq, uniffi::Record)]
pub struct TextSpan {
    pub start: u32,
    pub end: u32,
    pub style: TextStyle,
}

#[derive(Clone, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum TextStyle {
    Bold,
    Italic,
    Strikethrough,
    Code,
    /// As the answer has it: a web address, or a path on the Device.
    Link {
        target: String,
    },
}

/// A growing text's blocks, of which only the last one of the top level is parsed again.
#[derive(Debug, Default)]
pub(super) struct Markdown {
    blocks: Vec<ChatBlock>,
    /// Bytes of the text `blocks` are made from.
    length: usize,
    /// The start of the line the last top-level block begins on, and how many blocks come
    /// before it: they can no longer change.
    settled: usize,
    settled_blocks: usize,
    /// A link's definition may stand after its use, so a text that has one is parsed whole.
    definitions: bool,
    /// The blocks from here on are not those the app has.
    changed_from: usize,
}

impl Markdown {
    pub(super) fn new(text: &str) -> Self {
        let mut markdown = Self::default();
        markdown.parse(text);
        markdown
    }

    pub(super) fn length(&self) -> usize {
        self.length
    }

    /// `text` in place of what was parsed; blocks at the front that are the same stay.
    pub(super) fn replace(&mut self, text: &str) {
        (self.settled, self.settled_blocks, self.definitions) = (0, 0, false);
        self.parse(text);
    }

    /// `text` begins with everything parsed so far.
    pub(super) fn grow(&mut self, text: &str) {
        self.parse(text);
    }

    /// How many blocks at the front the app has already, and those that follow them.
    pub(super) fn take_changed(&mut self) -> (u32, Vec<ChatBlock>) {
        let keep = std::mem::replace(&mut self.changed_from, self.blocks.len());
        (keep as u32, self.blocks[keep..].to_vec())
    }

    /// All of it, for an app that has nothing yet.
    pub(super) fn take_all(&mut self) -> Vec<ChatBlock> {
        self.changed_from = 0;
        self.take_changed().1
    }

    fn parse(&mut self, text: &str) {
        let mut parsed = parse(text, self.settled);
        if parsed.definitions && !self.definitions {
            self.definitions = true;
            if self.settled > 0 {
                (self.settled, self.settled_blocks) = (0, 0);
                parsed = parse(text, 0);
            }
        }
        let same = self.blocks[self.settled_blocks..]
            .iter()
            .zip(&parsed.blocks)
            .take_while(|(old, new)| old == new)
            .count();
        let changed = self.settled_blocks + same;
        // Blocks may also only have gone from the end.
        self.changed_from = self.changed_from.min(changed);
        self.blocks.truncate(changed);
        self.blocks.extend(parsed.blocks.drain(same..));
        self.length = text.len();
        // Until its first line has ended, what looks like a new block may turn out to go on
        // the one before: `***` is a rule and `***so` is text. A table needs its second.
        if !self.definitions
            && let Some(last) = parsed.last
            && text[last.start..]
                .bytes()
                .filter(|byte| *byte == b'\n')
                .nth(usize::from(last.table))
                .is_some()
        {
            self.settled_blocks += last.blocks_before;
            self.settled = text[..last.start]
                .rfind(['\n', '\r'])
                .map_or(0, |line_end| line_end + 1);
        }
    }
}

/// The blocks of a text that does not grow.
pub(in crate::companion) fn blocks(text: &str) -> Vec<ChatBlock> {
    parse(text, 0).blocks
}

struct Parsed {
    blocks: Vec<ChatBlock>,
    last: Option<LastBlock>,
    definitions: bool,
}

/// The last block of the top level, a whole list or quote among them.
struct LastBlock {
    start: usize,
    blocks_before: usize,
    table: bool,
}

/// The blocks of `text` from byte `from` on.
fn parse(text: &str, from: usize) -> Parsed {
    let parser = Parser::new_ext(
        &text[from..],
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS,
    );
    let definitions = parser.reference_definitions().iter().next().is_some();
    let mut builder = Builder::default();
    let mut last = None;
    let mut depth = 0usize;
    for (event, range) in parser.into_offset_iter() {
        let start = from + range.start;
        if depth == 0 && !matches!(event, Event::End(_)) {
            last = Some(LastBlock {
                start,
                blocks_before: builder.blocks.len(),
                table: matches!(event, Event::Start(Tag::Table(_))),
            });
        }
        match event {
            Event::Start(tag) => {
                depth += 1;
                builder.open(tag, start);
            }
            Event::End(tag) => {
                depth -= 1;
                builder.close(tag);
            }
            event => builder.inline(event, start),
        }
    }
    Parsed {
        blocks: builder.blocks,
        last,
        definitions,
    }
}

#[derive(Default)]
struct Builder {
    blocks: Vec<ChatBlock>,
    insets: Vec<ChatInset>,
    /// The next number of each open list, `None` for bullets.
    lists: Vec<Option<u64>>,
    /// The marker of an item none of whose blocks has come, and where the item starts.
    marker: Option<(ChatListMarker, usize)>,
    /// The block the text goes to.
    open: Option<ChatBlock>,
    /// The cell the text goes to within an open table.
    cell: RichText,
    in_table: bool,
    /// The length of the open text in UTF-16.
    length: u32,
    styles: Vec<(u32, TextStyle)>,
}

impl Builder {
    fn open(&mut self, tag: Tag<'_>, start: usize) {
        let text = RichText::default;
        match tag {
            Tag::Paragraph => self.begin(start, ChatBlockContent::Paragraph { text: text() }),
            Tag::HtmlBlock => self.begin(start, ChatBlockContent::Paragraph { text: text() }),
            Tag::Heading { level, .. } => self.begin(
                start,
                ChatBlockContent::Heading {
                    level: level as u8,
                    text: text(),
                },
            ),
            Tag::CodeBlock(kind) => {
                let language = match &kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or_default()
                    }
                    CodeBlockKind::Indented => "",
                };
                self.begin(
                    start,
                    ChatBlockContent::Code {
                        language: language.to_owned(),
                        text: String::new(),
                    },
                );
            }
            Tag::Table(columns) => {
                self.in_table = true;
                self.begin(
                    start,
                    ChatBlockContent::Table {
                        columns: columns
                            .into_iter()
                            .map(|column| match column {
                                Alignment::Center => ChatColumn::Center,
                                Alignment::Right => ChatColumn::Trailing,
                                Alignment::None | Alignment::Left => ChatColumn::Leading,
                            })
                            .collect(),
                        header: Vec::new(),
                        rows: Vec::new(),
                    },
                );
            }
            Tag::TableRow => {
                if let Some(ChatBlockContent::Table { rows, .. }) = self.content() {
                    rows.push(Vec::new());
                }
            }
            Tag::BlockQuote(_) => {
                self.end();
                self.insets.push(ChatInset::Quote);
            }
            Tag::List(number) => {
                self.end();
                self.lists.push(number);
            }
            Tag::Item => {
                self.end();
                self.end_empty_item();
                let marker = match self.lists.last_mut() {
                    Some(Some(number)) => {
                        let marker = ChatListMarker::Number { number: *number };
                        *number += 1;
                        marker
                    }
                    _ => ChatListMarker::Bullet,
                };
                self.insets.push(ChatInset::List);
                self.marker = Some((marker, start));
            }
            Tag::Strong => self.style(TextStyle::Bold, start),
            Tag::Emphasis => self.style(TextStyle::Italic, start),
            Tag::Strikethrough => self.style(TextStyle::Strikethrough, start),
            // An image shows as its description, which opens it.
            Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => self.style(
                TextStyle::Link {
                    target: dest_url.into_string(),
                },
                start,
            ),
            _ => {}
        }
    }

    fn close(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::CodeBlock | TagEnd::HtmlBlock => {
                self.end();
            }
            TagEnd::Table => {
                self.end();
                self.in_table = false;
            }
            TagEnd::TableCell => {
                let cell = std::mem::take(&mut self.cell);
                self.length = 0;
                if let Some(ChatBlockContent::Table { header, rows, .. }) = self.content() {
                    rows.last_mut().unwrap_or(header).push(linked(cell));
                }
            }
            TagEnd::BlockQuote(_) => {
                self.end();
                self.insets.pop();
            }
            TagEnd::Item => {
                self.end();
                self.end_empty_item();
                self.insets.pop();
            }
            TagEnd::List(_) => {
                self.lists.pop();
            }
            TagEnd::Strong
            | TagEnd::Emphasis
            | TagEnd::Strikethrough
            | TagEnd::Link
            | TagEnd::Image => {
                let Some((start, style)) = self.styles.pop() else {
                    return;
                };
                if start == self.length
                    && let TextStyle::Link { target } = &style
                {
                    let target = target.clone();
                    self.push(&target);
                }
                let end = self.length;
                if start < end
                    && let Some(text) = self.text()
                {
                    text.spans.push(TextSpan { start, end, style });
                }
            }
            _ => {}
        }
    }

    fn inline(&mut self, event: Event<'_>, start: usize) {
        match event {
            Event::Rule => {
                self.begin(start, ChatBlockContent::Rule);
                self.end();
            }
            Event::TaskListMarker(done) => {
                let marker = ChatListMarker::Task { done };
                if let Some(item) = &mut self.marker {
                    item.0 = marker;
                } else if let Some(open) = &mut self.open {
                    open.marker = Some(marker);
                }
            }
            Event::Text(text) | Event::Html(text) => self.write(&text, start),
            Event::InlineHtml(html) => {
                let tag = html.trim_matches(['<', '/', '>', ' ']);
                let line_break = tag.eq_ignore_ascii_case("br");
                self.write(if line_break { "\n" } else { &html }, start);
            }
            Event::Code(text) => {
                self.style(TextStyle::Code, start);
                self.push(&text);
                let (start, style) = self.styles.pop().expect("pushed above");
                let end = self.length;
                if let Some(text) = self.text() {
                    text.spans.push(TextSpan { start, end, style });
                }
            }
            Event::SoftBreak => self.write(" ", start),
            Event::HardBreak => self.write("\n", start),
            _ => {}
        }
    }

    fn style(&mut self, style: TextStyle, start: usize) {
        self.begin_text(start);
        self.styles.push((self.length, style));
    }

    fn write(&mut self, text: &str, start: usize) {
        self.begin_text(start);
        self.push(text);
    }

    /// A tight list's item holds its text without a paragraph.
    fn begin_text(&mut self, start: usize) {
        if self.open.is_none() {
            self.begin(
                start,
                ChatBlockContent::Paragraph {
                    text: RichText::default(),
                },
            );
        }
    }

    fn push(&mut self, piece: &str) {
        self.length += utf16_length(piece);
        if let Some(ChatBlockContent::Code { text, .. }) = self.content() {
            text.push_str(piece);
        } else if let Some(text) = self.text() {
            text.text.push_str(piece);
        }
    }

    fn content(&mut self) -> Option<&mut ChatBlockContent> {
        self.open.as_mut().map(|block| &mut block.content)
    }

    fn text(&mut self) -> Option<&mut RichText> {
        if self.in_table {
            return Some(&mut self.cell);
        }
        match self.content()? {
            ChatBlockContent::Paragraph { text } | ChatBlockContent::Heading { text, .. } => {
                Some(text)
            }
            _ => None,
        }
    }

    fn begin(&mut self, start: usize, content: ChatBlockContent) {
        self.end();
        self.length = 0;
        self.styles.clear();
        self.open = Some(ChatBlock {
            id: start as u32,
            insets: self.insets.iter().copied().take(MOST_INSETS).collect(),
            marker: self.marker.take().map(|(marker, _)| marker),
            content,
        });
    }

    fn end(&mut self) {
        let Some(mut block) = self.open.take() else {
            return;
        };
        match &mut block.content {
            ChatBlockContent::Code { text, .. } => {
                if text.ends_with('\n') {
                    text.pop();
                }
            }
            ChatBlockContent::Paragraph { text } | ChatBlockContent::Heading { text, .. } => {
                text.text.truncate(text.text.trim_end().len());
                let end = utf16_length(&text.text);
                text.spans.retain_mut(|span| {
                    span.end = span.end.min(end);
                    span.start < span.end
                });
                *text = linked(std::mem::take(text));
            }
            _ => {}
        }
        self.blocks.push(block);
    }

    /// An item that holds nothing yet, or begins with a list of its own, still shows.
    fn end_empty_item(&mut self) {
        if let Some((_, start)) = self.marker {
            self.begin(
                start,
                ChatBlockContent::Paragraph {
                    text: RichText::default(),
                },
            );
            self.end();
        }
    }
}

/// Bare web addresses become links too, as GitHub's Markdown and the desktop have them.
fn linked(mut text: RichText) -> RichText {
    let mut found = Vec::new();
    // Up to `counted` the text is `units` long in UTF-16.
    let (mut from, mut counted, mut units) = (0, 0, 0u32);
    while let Some(at) = text.text[from..].find("http") {
        let start = from + at;
        let rest = &text.text[start..];
        from = start + "http".len();
        let in_a_word = text.text[..start]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric());
        if in_a_word || !(rest.starts_with("http://") || rest.starts_with("https://")) {
            continue;
        }
        let target = web_address(rest);
        // A scheme alone, still being written.
        if !target.trim_end_matches('/').contains("//") {
            continue;
        }
        units += utf16_length(&text.text[counted..start]);
        let end = units + utf16_length(target);
        from = start + target.len();
        counted = from;
        found.push(TextSpan {
            start: units,
            end,
            style: TextStyle::Link {
                target: target.to_owned(),
            },
        });
        units = end;
    }
    found.retain(|address| {
        !text.spans.iter().any(|span| {
            matches!(span.style, TextStyle::Code | TextStyle::Link { .. })
                && span.start < address.end
                && address.start < span.end
        })
    });
    text.spans.append(&mut found);
    text
}

/// The address `text` begins with. What ends its sentence is not the address's, nor is the
/// bracket it stands in; Chinese and Japanese set no space before their punctuation.
fn web_address(text: &str) -> &str {
    let end = text
        .find(|c: char| {
            c.is_whitespace()
                || matches!(c, '<' | '`' | '"')
                || matches!(
                    c,
                    '，' | '。' | '；' | '：' | '！' | '？' | '、' | '（' | '）'
                )
                || matches!(c, '「' | '」' | '『' | '』' | '【' | '】' | '“' | '”')
        })
        .unwrap_or(text.len());
    let mut address = &text[..end];
    while let Some(last) = address.chars().next_back() {
        let ends = matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' | '_')
            || last == ')' && address.matches(')').count() > address.matches('(').count();
        if !ends {
            break;
        }
        address = &address[..address.len() - last.len_utf8()];
    }
    address
}

fn utf16_length(text: &str) -> u32 {
    text.encode_utf16().count() as u32
}

#[cfg(test)]
mod tests;
