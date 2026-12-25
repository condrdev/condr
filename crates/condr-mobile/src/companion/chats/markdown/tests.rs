use super::*;

/// Every kind of block, and what a cut in the middle of one can be taken for.
const ANSWER: &str = include_str!("tests/answer.md");

const TRAPS: &[&str] = &[
    "para\n***\nafter",
    "para\n***so*** it goes on\nand on",
    "para\n```\ncode\n```\nafter",
    "para\n```a`b\nstill the paragraph\n\nnext",
    "above\n| a | b |\n| - | - |\n| 1 | 2 |\nafter",
    "above\n| a | b |\n| - | - x\nnot a table\n\nnext",
    "| a |\n| - |\n| 1 |\n\n| b |\n| - |\n",
    "title\n=====\nafter\n\nanother\n---\nafter",
    "- a\n- b\n\n  more of b\n- c\n\nafter\n\n- d\n  1. e\n  2. f\n\n    g\n",
    "- a\n\n- b\n\n\n    code after\n\n* another list\n+ and another",
    "- - a\n  - b\n-\n- [ ] open\n- [x] done\n",
    "> quote\nlazy\n> > deeper\n>\n> - in it\n\nafter",
    "    indented\n    code\n\nafter\n\n\tand again\n",
    "<div>\nhtml\n</div>\n\nafter <b>it</b> and<br>a line",
    "see [this] and [that][1]\n\nmore\n\n[this]: https://a.example\n\n[1]: https://b.example 'title'\n",
    "[a]:\nhttps://a.example\n\n[a]",
    "one\r\ntwo\r\n\r\n```\r\ncode\r\n```\r\nthree\rfour\r\rfive\n",
    "x\na\r\rb\nc",
    "text  \nhard break\\\nand another",
    "🙂 *emoji* 和**中文** `代码` https://a.example/路径?q=1。后面",
    "1) a\n2) b\n\n10. c\n11. d\n",
    "#\n\n# a #\n\n#no\n\n####### seven\n",
    "~~~~md\n```\ninner\n```\n~~~~\nout",
    "```\nnever closed\n\n# not a title\n",
    "a\n\n---\n\n- - -\n\n-\n\n--",
    "![alt](https://a.example/i.png) ![](https://b.example/i.png)",
    "\n\n\n   three spaces\n\n\n",
    "- a\n  ```rust\n  fn a() {}\n\n  fn b() {}\n  ```\n  after\n",
    "- a\n  | b | c |\n  | - | -: |\n  | `d|e` | **f** https://g.example |\n",
];

/// Streams `text` in the pieces `cuts` gives, keeping what an app would have.
fn streamed(text: &str, mut cut: impl FnMut() -> usize) -> Vec<ChatBlock> {
    let mut markdown = Markdown::default();
    let mut shown = Vec::new();
    let mut end = 0;
    while end < text.len() {
        end = text.floor_char_boundary((end + cut()).min(text.len())).max(
            text[end..]
                .chars()
                .next()
                .map_or(end, |c| end + c.len_utf8()),
        );
        markdown.grow(&text[..end]);
        let (keep, blocks) = markdown.take_changed();
        shown.truncate(keep as usize);
        shown.extend(blocks);
        assert_eq!(
            shown,
            Markdown::new(&text[..end]).blocks,
            "{:?}",
            &text[..end]
        );
    }
    shown
}

/// A small xorshift, so a failure comes again.
fn random(seed: &mut u64) -> usize {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed as usize
}

#[test]
fn an_answer_parsed_as_it_streams_is_the_answer_parsed_whole() {
    for text in TRAPS {
        streamed(text, || 1);
    }
    let mut seed = 0x9e37_79b9_7f4a_7c15;
    for round in 0..200 {
        let most = [3, 17, 60, 400][round % 4];
        streamed(ANSWER, || 1 + random(&mut seed) % most);
    }
    // One after another, so that what one leaves open meets the next.
    for _ in 0..400 {
        let mut text = String::new();
        for _ in 0..4 {
            text.push_str(TRAPS[random(&mut seed) % TRAPS.len()]);
            text.push_str(["\n\n", "\n", ""][random(&mut seed) % 3]);
        }
        streamed(&text, || 1 + random(&mut seed) % 9);
    }
}

/// ADR 0115: only the last block again, and the app is given only what changed.
#[test]
fn a_longer_answer_costs_no_more_to_go_on_with() {
    let mut markdown = Markdown::default();
    let mut text = String::new();
    let mut most = 0;
    for part in 0..500 {
        text.push_str(&format!(
            "Paragraph {part} with **bold** text.\n\n- a\n- b\n\n"
        ));
        markdown.grow(&text);
        let (_, blocks) = markdown.take_changed();
        most = most.max(blocks.len());
        assert!(
            text.len() - markdown.settled < 200,
            "{} bytes are parsed again",
            text.len() - markdown.settled
        );
    }
    assert!(most <= 4, "{most} blocks given again");
    markdown.grow(&text);
    assert_eq!(markdown.take_changed(), (1500, Vec::new()));

    // A list is one block of the top level, yet only its last item is given again.
    let mut markdown = Markdown::default();
    let mut text = String::new();
    for item in 0..50 {
        text.push_str(&format!("- item {item}\n"));
        markdown.grow(&text);
        assert_eq!(markdown.take_changed().1.len(), 1);
    }
}

#[test]
fn a_text_put_again_keeps_the_blocks_that_are_the_same() {
    let mut markdown = Markdown::new("one\n\ntwo\n\nthree");
    markdown.take_changed();
    markdown.replace("one\n\n2\n\nthree\n\nfour");
    let (keep, blocks) = markdown.take_changed();
    assert_eq!((keep, blocks.len()), (1, 3));
    markdown.replace("one");
    assert_eq!(markdown.take_changed(), (1, Vec::new()));
    assert_eq!(markdown.blocks.len(), 1);
}

fn paragraph(id: u32, text: &str, spans: Vec<TextSpan>) -> ChatBlock {
    ChatBlock {
        id,
        insets: Vec::new(),
        marker: None,
        content: ChatBlockContent::Paragraph {
            text: RichText {
                text: text.into(),
                spans,
            },
        },
    }
}

fn span(start: u32, end: u32, style: TextStyle) -> TextSpan {
    TextSpan { start, end, style }
}

fn link(start: u32, end: u32, target: &str) -> TextSpan {
    span(
        start,
        end,
        TextStyle::Link {
            target: target.into(),
        },
    )
}

#[test]
fn inline_styles_are_counted_as_the_platforms_index_text() {
    assert_eq!(
        Markdown::new("🙂 **bold *both*** `code` ~~gone~~ [a](/src/a.rs#L3)").blocks,
        [paragraph(
            0,
            "🙂 bold both code gone a",
            vec![
                span(8, 12, TextStyle::Italic),
                span(3, 12, TextStyle::Bold),
                span(13, 17, TextStyle::Code),
                span(18, 22, TextStyle::Strikethrough),
                link(23, 24, "/src/a.rs#L3"),
            ]
        )]
    );
}

#[test]
fn a_bare_web_address_is_a_link_without_what_ends_its_sentence() {
    for (text, start, target) in [
        ("see https://a.example/b_c_d.", 4, "https://a.example/b_c_d"),
        ("(https://a.example/x_(y))", 1, "https://a.example/x_(y)"),
        ("xhttps://a.example", 0, ""),
        ("见https://a.example/x。然后", 1, "https://a.example/x"),
        ("🙂 http://localhost:3000", 3, "http://localhost:3000"),
        ("https://", 0, ""),
        ("`https://a.example`", 0, ""),
    ] {
        let blocks = Markdown::new(text).blocks;
        let ChatBlockContent::Paragraph { text: rich } = &blocks[0].content else {
            panic!("{blocks:?}");
        };
        let links: Vec<_> = rich
            .spans
            .iter()
            .filter(|span| matches!(span.style, TextStyle::Link { .. }))
            .cloned()
            .collect();
        let expected = (!target.is_empty())
            .then(|| link(start, start + target.encode_utf16().count() as u32, target));
        assert_eq!(links, Vec::from_iter(expected), "{text}");
    }
}

#[test]
fn a_block_says_what_it_stands_in() {
    let blocks = Markdown::new(
        "3. three\n   - inner\n\n     more\n4.\n\n> - [x] done\n> - - twice\n\n```rust no_run\nfn a() {}\n```\n\n---",
    )
    .blocks;
    let shown: Vec<_> = blocks
        .iter()
        .map(|block| {
            let text = match &block.content {
                ChatBlockContent::Paragraph { text } => text.text.clone(),
                ChatBlockContent::Code { language, text } => format!("{language}: {text}"),
                ChatBlockContent::Rule => "rule".into(),
                other => panic!("{other:?}"),
            };
            (block.insets.clone(), block.marker, text)
        })
        .collect();
    use ChatInset::{List, Quote};
    use ChatListMarker::{Bullet, Number, Task};
    let expected: [(&[ChatInset], Option<ChatListMarker>, &str); 9] = [
        (&[List], Some(Number { number: 3 }), "three"),
        (&[List, List], Some(Bullet), "inner"),
        (&[List, List], None, "more"),
        (&[List], Some(Number { number: 4 }), ""),
        (&[Quote, List], Some(Task { done: true }), "done"),
        (&[Quote, List], Some(Bullet), ""),
        (&[Quote, List, List], Some(Bullet), "twice"),
        (&[], None, "rust: fn a() {}"),
        (&[], None, "rule"),
    ];
    assert_eq!(
        shown,
        expected.map(|(insets, marker, text)| (insets.to_vec(), marker, text.to_owned()))
    );
}

#[test]
fn a_table_keeps_its_columns_and_the_styles_in_its_cells() {
    let blocks = Markdown::new("| a | b | c |\n| --- | :-: | --: |\n| `x` | y<br>z |  |\n").blocks;
    let plain = |text: &str| RichText {
        text: text.into(),
        spans: Vec::new(),
    };
    assert_eq!(
        blocks[0].content,
        ChatBlockContent::Table {
            columns: vec![
                ChatColumn::Leading,
                ChatColumn::Center,
                ChatColumn::Trailing
            ],
            header: vec![plain("a"), plain("b"), plain("c")],
            rows: vec![vec![
                RichText {
                    text: "x".into(),
                    spans: vec![span(0, 1, TextStyle::Code)],
                },
                plain("y\nz"),
                plain(""),
            ]],
        }
    );
}
