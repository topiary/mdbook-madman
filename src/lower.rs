//! Lowering a chapter's Markdown into the manpage document model
//!
//! A chapter becomes a flat sequence of top-level headings and blocks. The
//! headings aren't nested into sections here, because how they map to `.SH`
//! and `.SS` depends on how the chapter is used in a page.
//!
//! Markdown that has no manpage equivalent is dropped. Logging that is the one
//! effect permitted here: threading diagnostics out as values would complicate
//! every function for no gain in testability.

mod code;
mod ids;

use std::collections::HashMap;
use std::iter::Peekable;

use mdbook_markdown::pulldown_cmark::{self, BlockQuoteKind, Event, LinkType, Tag, TagEnd};
use mdbook_markdown::{MarkdownOptions, new_cmark_parser};
use mdbook_renderer::config::Config as BookConfig;

use crate::config::Config;
use crate::man::{
    AdmonitionKind, Alignment, Block, Cell, Definition, Inline, List, ListItem, ListKind, Table,
    Task, image_description,
};
use ids::IdGenerator;

/// A lowered chapter
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chapter {
    pub nodes: Vec<Node>,

    /// Footnote definitions, by label, wherever they appear in the chapter
    pub footnotes: HashMap<String, Vec<Block>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    Heading(Heading),
    Block(Block),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    /// From 1 to 6
    pub level: u8,

    /// The id mdBook gives the heading in HTML, to which fragments refer
    pub id: String,

    pub text: String,
}

/// The Markdown dialect and code options. These follow the HTML renderer's
/// configuration, so that a chapter means the same in both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub smart_punctuation: bool,
    pub definition_lists: bool,
    pub admonitions: bool,

    /// Line prefixes, by language, that hide lines in code blocks
    pub hidelines: HashMap<String, String>,

    pub describe_images: bool,
}

impl Options {
    pub fn new(book: &BookConfig, config: &Config) -> Self {
        let html = book.html_config().unwrap_or_default();

        Self {
            smart_punctuation: html.smart_punctuation,
            definition_lists: html.definition_lists,
            admonitions: html.admonitions,
            hidelines: html.code.hidelines,
            describe_images: config.describe_images,
        }
    }

    fn markdown(&self) -> MarkdownOptions {
        let mut options = MarkdownOptions::default();
        options.smart_punctuation = self.smart_punctuation;
        options.definition_lists = self.definition_lists;
        options.admonitions = self.admonitions;
        options
    }
}

pub fn lower(content: &str, options: &Options) -> Chapter {
    let mut lowerer = Lowerer {
        events: new_cmark_parser(content, &options.markdown()).peekable(),
        ids: IdGenerator::default(),
        options,
        task: None,
        footnotes: HashMap::new(),
    };

    let nodes = lowerer.nodes(Until::Input);
    Chapter {
        nodes,
        footnotes: lowerer.footnotes,
    }
}

/// A recursive descent over pulldown-cmark's event stream, where each method
/// consumes events up to and including the end of the construct it handles
struct Lowerer<'a, 'o, I: Iterator<Item = Event<'a>>> {
    events: Peekable<I>,
    ids: IdGenerator,
    options: &'o Options,

    /// A task list marker, seen in a list item's content, for the item to claim
    task: Option<Task>,

    footnotes: HashMap<String, Vec<Block>>,
}

impl<'a, I: Iterator<Item = Event<'a>>> Lowerer<'a, '_, I> {
    /// Nodes up to the given terminator
    fn nodes(&mut self, until: Until) -> Vec<Node> {
        let mut nodes = Vec::new();

        // Inline content outside a paragraph, as in tight list items
        let mut run = Vec::new();
        let flush = |run: &mut Vec<Inline>, nodes: &mut Vec<Node>| {
            if !run.is_empty() {
                nodes.push(Node::Block(Block::Paragraph(std::mem::take(run))));
            }
        };

        loop {
            // An unclosed <div> mustn't consume the end of its container
            if until == Until::DivClose && matches!(self.events.peek(), Some(Event::End(_))) {
                log::warn!("Unclosed warning <div>");
                break;
            }

            let Some(event) = self.events.next() else {
                break;
            };

            match event {
                Event::End(tag) if until == Until::End(tag) => break,

                Event::Start(Tag::HtmlBlock) => {
                    flush(&mut run, &mut nodes);
                    match classify_html(&self.html_block()) {
                        Html::DivClose if until == Until::DivClose => break,

                        // mdBook styles these divs as warnings, which was the
                        // way to write one before it supported admonitions
                        Html::Warning { text, closed } => {
                            let mut blocks: Vec<Block> = Some(text)
                                .filter(|text| !text.is_empty())
                                .map(|text| Block::Paragraph(vec![Inline::Text(text)]))
                                .into_iter()
                                .collect();
                            if !closed {
                                blocks.extend(self.blocks(Until::DivClose));
                            }
                            nodes.push(Node::Block(Block::Admonition {
                                kind: AdmonitionKind::Warning,
                                blocks,
                            }));
                        }

                        // HTML is meaningless in a manpage, and often comments
                        _ => log::debug!("Skipping HTML block"),
                    }
                }

                Event::Start(tag) if is_block(&tag) => {
                    flush(&mut run, &mut nodes);
                    nodes.extend(self.block(tag));
                }

                Event::Rule => {
                    flush(&mut run, &mut nodes);
                    log::debug!("Skipping horizontal rule");
                }

                event => self.inline(event, &mut run),
            }
        }

        flush(&mut run, &mut nodes);
        nodes
    }

    /// Blocks within a container, where headings can't be structural
    fn blocks(&mut self, until: Until) -> Vec<Block> {
        self.nodes(until)
            .into_iter()
            .map(|node| match node {
                Node::Heading(heading) => Block::LeadIn(heading.text),
                Node::Block(block) => block,
            })
            .collect()
    }

    /// The raw content of an HTML block
    fn html_block(&mut self) -> String {
        let mut html = String::new();
        for event in self.events.by_ref() {
            match event {
                Event::Html(text) | Event::Text(text) => html.push_str(&text),
                Event::End(TagEnd::HtmlBlock) => break,
                _ => {}
            }
        }
        html
    }

    fn block(&mut self, tag: Tag<'a>) -> Option<Node> {
        let block = match tag {
            Tag::Paragraph => {
                let inlines = self.inlines(TagEnd::Paragraph);
                // e.g. a paragraph that only contained an image
                if inlines.is_empty() {
                    return None;
                }
                Block::Paragraph(inlines)
            }

            Tag::Heading { level, id, .. } => {
                let inlines = self.inlines(TagEnd::Heading(level));
                return Some(Node::Heading(Heading {
                    level: level as u8,
                    id: self.ids.heading(id.as_deref(), &id_text(&inlines)),
                    text: display_text(&inlines),
                }));
            }

            Tag::BlockQuote(None) => {
                Block::Quote(self.blocks(Until::End(TagEnd::BlockQuote(None))))
            }

            Tag::BlockQuote(Some(kind)) => Block::Admonition {
                kind: match kind {
                    BlockQuoteKind::Note => AdmonitionKind::Note,
                    BlockQuoteKind::Tip => AdmonitionKind::Tip,
                    BlockQuoteKind::Important => AdmonitionKind::Important,
                    BlockQuoteKind::Warning => AdmonitionKind::Warning,
                    BlockQuoteKind::Caution => AdmonitionKind::Caution,
                },
                blocks: self.blocks(Until::End(TagEnd::BlockQuote(Some(kind)))),
            },

            Tag::CodeBlock(kind) => {
                let mut text = String::new();
                for event in self.events.by_ref() {
                    match event {
                        Event::Text(chunk) => text.push_str(&chunk),
                        Event::End(TagEnd::CodeBlock) => break,
                        _ => {}
                    }
                }
                Block::Code(code::visible(&kind, &text, &self.options.hidelines))
            }

            Tag::List(start) => Block::List(self.list(start)),

            Tag::DefinitionList => Block::DefinitionList(self.definition_list()),

            Tag::Table(alignments) => Block::Table(self.table(alignments)),

            Tag::FootnoteDefinition(label) => {
                let blocks = self.blocks(Until::End(TagEnd::FootnoteDefinition));
                self.footnotes.insert(label.into_string(), blocks);
                return None;
            }

            // HTML is meaningless in a manpage, and often just comments
            tag => {
                log::debug!("Skipping {tag:?}");
                self.skip(tag.to_end());
                return None;
            }
        };

        Some(Node::Block(block))
    }

    fn list(&mut self, start: Option<u64>) -> List {
        let mut items = Vec::new();

        while let Some(event) = self.events.next() {
            match event {
                Event::Start(Tag::Item) => {
                    let blocks = self.blocks(Until::End(TagEnd::Item));
                    items.push(ListItem {
                        task: self.task.take(),
                        blocks,
                    });
                }
                Event::End(TagEnd::List(_)) => break,
                _ => {}
            }
        }

        List {
            kind: start.map_or(ListKind::Bullet, |start| ListKind::Ordered { start }),
            items,
        }
    }

    /// Inline content up to the given end tag
    fn inlines(&mut self, end: TagEnd) -> Vec<Inline> {
        let mut inlines = Vec::new();

        while let Some(event) = self.events.next() {
            match event {
                Event::End(tag) if tag == end => break,
                event => self.inline(event, &mut inlines),
            }
        }

        inlines
    }

    fn inline(&mut self, event: Event<'a>, out: &mut Vec<Inline>) {
        match event {
            Event::Text(text) | Event::InlineMath(text) | Event::DisplayMath(text) => {
                push_text(out, &text)
            }

            Event::Code(code) => out.push(Inline::Code(code.into_string())),
            Event::SoftBreak => out.push(Inline::SoftBreak),
            Event::HardBreak => out.push(Inline::HardBreak),

            Event::Start(Tag::Emphasis) => {
                out.push(Inline::Emphasis(self.inlines(TagEnd::Emphasis)))
            }
            Event::Start(Tag::Strong) => out.push(Inline::Strong(self.inlines(TagEnd::Strong))),

            // Formatting without a manpage equivalent keeps its content
            Event::Start(tag @ (Tag::Strikethrough | Tag::Superscript | Tag::Subscript)) => {
                for inline in self.inlines(tag.to_end()) {
                    match inline {
                        Inline::Text(text) => push_text(out, &text),
                        inline => out.push(inline),
                    }
                }
            }

            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) => {
                let content = self.inlines(TagEnd::Link);

                if matches!(link_type, LinkType::Autolink | LinkType::Email)
                    || display_text(&content) == *dest_url
                {
                    // The URL is already the content, so there's no need for a note
                    out.push(Inline::Url(dest_url.into_string()));
                } else if is_absolute(&dest_url) {
                    out.push(Inline::Link {
                        content,
                        url: dest_url.into_string(),
                    });
                } else {
                    // A link within the book can't be followed from a manpage
                    log::debug!("Keeping only the text of the link to {dest_url}");
                    for inline in content {
                        match inline {
                            Inline::Text(text) => push_text(out, &text),
                            inline => out.push(inline),
                        }
                    }
                }
            }

            Event::Start(Tag::Image { dest_url, .. }) => {
                // Alt text is plain, as in HTML's alt attribute
                let alt = id_text(&self.inlines(TagEnd::Image));
                if self.options.describe_images {
                    out.push(Inline::Image { alt });
                } else {
                    log::debug!("Omitting image {dest_url}");
                }
            }

            Event::Start(tag) => {
                log::debug!("Skipping {tag:?}");
                self.skip(tag.to_end());
            }

            Event::TaskListMarker(done) => {
                self.task = Some(if done { Task::Done } else { Task::Todo });
            }

            Event::FootnoteReference(label) => out.push(Inline::Footnote(label.into_string())),

            Event::InlineHtml(_) | Event::Html(_) => log::debug!("Skipping inline HTML"),

            Event::End(_) | Event::Rule => {}
        }
    }

    /// Consume events up to and including the given end tag
    fn skip(&mut self, end: TagEnd) {
        let mut depth = 0usize;

        for event in self.events.by_ref() {
            match event {
                Event::Start(_) => depth += 1,
                Event::End(tag) if depth == 0 && tag == end => break,
                Event::End(_) => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }

    /// pulldown-cmark pads or truncates every row to the header's width, so
    /// each has one cell per column
    fn table(&mut self, alignments: Vec<pulldown_cmark::Alignment>) -> Table {
        let mut header = Vec::new();
        let mut rows = Vec::new();

        while let Some(event) = self.events.next() {
            match event {
                Event::End(TagEnd::Table) => break,
                Event::Start(Tag::TableHead) => header = self.table_cells(TagEnd::TableHead),
                Event::Start(Tag::TableRow) => rows.push(self.table_cells(TagEnd::TableRow)),
                _ => {}
            }
        }

        Table {
            columns: alignments
                .into_iter()
                .map(|alignment| match alignment {
                    pulldown_cmark::Alignment::Center => Alignment::Centre,
                    pulldown_cmark::Alignment::Right => Alignment::Right,
                    pulldown_cmark::Alignment::Left | pulldown_cmark::Alignment::None => {
                        Alignment::Left
                    }
                })
                .collect(),
            header,
            rows,
        }
    }

    fn table_cells(&mut self, end: TagEnd) -> Vec<Cell> {
        let mut cells = Vec::new();

        while let Some(event) = self.events.next() {
            match event {
                Event::End(tag) if tag == end => break,
                Event::Start(Tag::TableCell) => cells.push(self.inlines(TagEnd::TableCell)),
                _ => {}
            }
        }

        cells
    }

    fn definition_list(&mut self) -> Vec<Definition> {
        let mut definitions: Vec<Definition> = Vec::new();

        while let Some(event) = self.events.next() {
            match event {
                Event::End(TagEnd::DefinitionList) => break,

                Event::Start(Tag::DefinitionListTitle) => {
                    let term = self.inlines(TagEnd::DefinitionListTitle);

                    // mdBook gives terms ids, which affect the numbering of
                    // duplicate heading ids
                    self.ids.generate(&id_text(&term));

                    definitions.push(Definition {
                        term: single_line(term),
                        body: Vec::new(),
                    });
                }

                Event::Start(Tag::DefinitionListDefinition) => {
                    let blocks = self.blocks(Until::End(TagEnd::DefinitionListDefinition));
                    match definitions.last_mut() {
                        Some(definition) => definition.body.extend(blocks),
                        None => log::warn!("Skipping a definition without a term"),
                    }
                }

                _ => {}
            }
        }

        definitions
    }
}

/// Whether a URL has a scheme, as opposed to being relative to the book
fn is_absolute(url: &str) -> bool {
    let Some((scheme, _)) = url.split_once(':') else {
        return false;
    };

    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// Where a sequence of nodes ends
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Until {
    Input,
    End(TagEnd),

    /// The `</div>` closing a warning `<div>`
    DivClose,
}

/// HTML blocks that carry meaning for a manpage
#[derive(Debug, PartialEq, Eq)]
enum Html {
    /// A `<div class="warning">`, with any raw text following the opening tag
    /// in the same block, and whether the block also closes it
    Warning {
        text: String,
        closed: bool,
    },
    DivClose,
    Other,
}

fn classify_html(html: &str) -> Html {
    let html = html.trim();
    if html.eq_ignore_ascii_case("</div>") {
        return Html::DivClose;
    }

    let Some(rest) = after_warning_div(html) else {
        return Html::Other;
    };

    // Without blank lines, mdBook shows the content as raw HTML, not Markdown
    let (content, closed) = match rest.trim_end().strip_suffix("</div>") {
        Some(content) => (content, true),
        None => (rest, false),
    };

    Html::Warning {
        text: strip_tags(content)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
        closed,
    }
}

/// The remainder of the HTML after an opening `<div>` tag with the `warning`
/// class, if that's how it starts
fn after_warning_div(html: &str) -> Option<&str> {
    let end = html.find('>')?;
    let tag = html[..end].to_ascii_lowercase();
    let attributes = tag.strip_prefix("<div")?;

    // Attributes must be separated from the tag name
    if !attributes.is_empty() && !attributes.starts_with(char::is_whitespace) {
        return None;
    }

    let value = attributes.split_once("class=")?.1;
    let classes = match value.chars().next()? {
        quote @ ('"' | '\'') => value[1..].split(quote).next()?,
        _ => value.split_whitespace().next()?,
    };

    classes
        .split_whitespace()
        .any(|class| class == "warning")
        .then(|| &html[end + 1..])
}

fn strip_tags(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut in_tag = false;

    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            c if !in_tag => text.push(c),
            _ => {}
        }
    }

    text
}

fn is_block(tag: &Tag) -> bool {
    matches!(
        tag,
        Tag::Paragraph
            | Tag::Heading { .. }
            | Tag::BlockQuote(_)
            | Tag::CodeBlock(_)
            | Tag::HtmlBlock
            | Tag::List(_)
            | Tag::FootnoteDefinition(_)
            | Tag::DefinitionList
            | Tag::Table(_)
            | Tag::MetadataBlock(_)
    )
}

/// Append text, merging with preceding text; pulldown-cmark splits text at
/// arbitrary points, such as around smart punctuation
fn push_text(out: &mut Vec<Inline>, text: &str) {
    match out.last_mut() {
        Some(Inline::Text(last)) => last.push_str(text),
        _ => out.push(Inline::Text(text.to_string())),
    }
}

/// Inlines on a single line, with breaks as spaces: a term spread over
/// several source lines is still one term, as in HTML
fn single_line(inlines: Vec<Inline>) -> Vec<Inline> {
    let mut out = Vec::new();

    for inline in inlines {
        match inline {
            Inline::SoftBreak | Inline::HardBreak => push_text(&mut out, " "),
            Inline::Text(text) => push_text(&mut out, &text),
            Inline::Emphasis(children) => out.push(Inline::Emphasis(single_line(children))),
            Inline::Strong(children) => out.push(Inline::Strong(single_line(children))),
            Inline::Link { content, url } => out.push(Inline::Link {
                content: single_line(content),
                url,
            }),
            inline => out.push(inline),
        }
    }

    out
}

/// The text content of inlines, as mdBook uses for heading ids. Images
/// contribute nothing: in HTML, their alt text is an attribute, not content.
fn id_text(inlines: &[Inline]) -> String {
    flatten(inlines, &|_| String::new())
}

/// The text of inlines for display, where formatting can't be shown (e.g. in
/// a section heading)
fn display_text(inlines: &[Inline]) -> String {
    flatten(inlines, &image_description)
}

fn flatten(inlines: &[Inline], image: &dyn Fn(&str) -> String) -> String {
    let mut text = String::new();

    for inline in inlines {
        match inline {
            Inline::Text(t) | Inline::Code(t) => text.push_str(t),
            Inline::Emphasis(children) | Inline::Strong(children) => {
                text.push_str(&flatten(children, image))
            }
            Inline::SoftBreak | Inline::HardBreak => text.push(' '),
            Inline::Image { alt } => text.push_str(&image(alt)),
            Inline::Url(url) => text.push_str(url),
            Inline::Link { content, .. } => text.push_str(&flatten(content, image)),
            Inline::Footnote(_) | Inline::NoteRef(_) => {}
        }
    }

    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_options() -> Options {
        let book = BookConfig::default();
        Options::new(&book, &Config::from_book(&book).unwrap())
    }

    fn lower_default(content: &str) -> Vec<Node> {
        lower(content, &default_options()).nodes
    }

    fn heading(level: u8, id: &str, text: &str) -> Node {
        Node::Heading(Heading {
            level,
            id: id.into(),
            text: text.into(),
        })
    }

    fn text(text: &str) -> Inline {
        Inline::Text(text.into())
    }

    fn para(inlines: Vec<Inline>) -> Block {
        Block::Paragraph(inlines)
    }

    fn block(block: Block) -> Node {
        Node::Block(block)
    }

    fn item(blocks: Vec<Block>) -> ListItem {
        ListItem { task: None, blocks }
    }

    #[test]
    fn options_follow_the_html_renderer() {
        let config: BookConfig = r#"
            [output.html]
            smart-punctuation = false
            definition-lists = false

            [output.html.code.hidelines]
            python = "~"
        "#
        .parse()
        .unwrap();

        let options = Options::new(&config, &Config::from_book(&config).unwrap());
        assert!(!options.smart_punctuation);
        assert!(!options.definition_lists);
        assert!(options.admonitions);
        assert_eq!(
            options.hidelines.get("python").map(String::as_str),
            Some("~")
        );
    }

    #[test]
    fn headings_and_paragraphs() {
        assert_eq!(
            lower_default("# Title\n\nOne\ntwo.  \nThree.\n\n## Sub `code`\n\nFour."),
            vec![
                heading(1, "title", "Title"),
                block(para(vec![
                    text("One"),
                    Inline::SoftBreak,
                    text("two."),
                    Inline::HardBreak,
                    text("Three."),
                ])),
                heading(2, "sub-code", "Sub code"),
                block(para(vec![text("Four.")])),
            ]
        );
    }

    #[test]
    fn heading_ids_follow_mdbook() {
        // Checked against the ids in mdBook 0.5.4's HTML output
        let ids: Vec<String> = lower_default(
            "# Usage\n# Usage\n# Custom {#usage}\n# Don't panic\n\nTerm\n: Definition\n\n\
             # Term\n\n> # Inside\n\n# `--flag` *and* **more**\n\n# Usage\n\n# Inside",
        )
        .into_iter()
        .filter_map(|node| match node {
            Node::Heading(heading) => Some(heading.id),
            Node::Block(_) => None,
        })
        .collect();

        // The definition list term and the heading in the quote claim ids too
        assert_eq!(
            ids,
            [
                "usage",
                "usage-1",
                "usage",
                "dont-panic",
                "term-1",
                "--flag-and-more",
                "usage-2",
                "inside-1"
            ]
        );
    }

    #[test]
    fn nested_headings_are_lead_ins() {
        assert_eq!(
            lower_default("> # Inside\n>\n> Text"),
            vec![block(Block::Quote(vec![
                Block::LeadIn("Inside".into()),
                para(vec![text("Text")]),
            ]))]
        );
    }

    #[test]
    fn inline_formatting() {
        assert_eq!(
            lower_default("a *b **c** `d`* ~~e~~ g"),
            vec![block(para(vec![
                text("a "),
                Inline::Emphasis(vec![
                    text("b "),
                    Inline::Strong(vec![text("c")]),
                    text(" "),
                    Inline::Code("d".into()),
                ]),
                text(" e g"),
            ]))]
        );
    }

    #[test]
    fn smart_punctuation_follows_options() {
        assert_eq!(
            lower_default("\"a\" -- b"),
            vec![block(para(vec![text("\u{201C}a\u{201D} \u{2013} b")]))]
        );
    }

    #[test]
    fn html_is_dropped() {
        assert_eq!(
            lower_default("<!-- comment -->\n\na <b>b</b> c"),
            vec![block(para(vec![text("a b c")]))]
        );
    }

    #[test]
    fn images_are_described_by_plain_alt_text() {
        assert_eq!(
            lower_default("a ![*bold* alt](i.png) ![](j.png)"),
            vec![block(para(vec![
                text("a "),
                Inline::Image {
                    alt: "bold alt".into()
                },
                text(" "),
                Inline::Image { alt: String::new() },
            ]))]
        );
    }

    #[test]
    fn images_can_be_omitted() {
        let options = Options {
            describe_images: false,
            ..default_options()
        };

        assert_eq!(
            lower("![alt](i.png)\n\na ![alt](i.png) b", &options).nodes,
            vec![block(para(vec![text("a  b")]))]
        );
    }

    #[test]
    fn images_in_headings_are_described_but_not_in_ids() {
        // Checked against the ids in mdBook 0.5.4's HTML output
        assert_eq!(
            lower_default("# Logo ![the logo](l.png)\n\n# ![x](y.png) Badge *b* ![](z.png) end"),
            vec![
                heading(1, "logo", "Logo [image: the logo]"),
                heading(1, "badge-b--end", "[image: x] Badge b [image] end"),
            ]
        );
    }

    #[test]
    fn tight_and_loose_lists() {
        assert_eq!(
            lower_default("- one\n- two\n  - nested\n\n3. a\n\n4. b"),
            vec![
                block(Block::List(List {
                    kind: ListKind::Bullet,
                    items: vec![
                        item(vec![para(vec![text("one")])]),
                        item(vec![
                            para(vec![text("two")]),
                            Block::List(List {
                                kind: ListKind::Bullet,
                                items: vec![item(vec![para(vec![text("nested")])])],
                            }),
                        ]),
                    ],
                })),
                block(Block::List(List {
                    kind: ListKind::Ordered { start: 3 },
                    items: vec![
                        item(vec![para(vec![text("a")])]),
                        item(vec![para(vec![text("b")])]),
                    ],
                })),
            ]
        );
    }

    #[test]
    fn task_lists() {
        let task = |task, label| ListItem {
            task: Some(task),
            blocks: vec![para(vec![text(label)])],
        };

        // Tight and loose lists place the marker differently
        for markdown in ["- [x] done\n- [ ] todo", "- [x] done\n\n- [ ] todo"] {
            assert_eq!(
                lower_default(markdown),
                vec![block(Block::List(List {
                    kind: ListKind::Bullet,
                    items: vec![task(Task::Done, "done"), task(Task::Todo, "todo")],
                }))],
                "for {markdown:?}"
            );
        }
    }

    #[test]
    fn code_blocks() {
        assert_eq!(
            lower_default("```rust\n# fn main() {\nlet x = 1;\n# }\n```\n\n    indented\n"),
            vec![
                block(Block::Code("let x = 1;".into())),
                block(Block::Code("indented".into())),
            ]
        );
    }

    #[test]
    fn block_quotes_and_admonitions() {
        assert_eq!(
            lower_default("> quoted\n\n> [!NOTE]\n> noted\n\n> [!CAUTION]\n> careful"),
            vec![
                block(Block::Quote(vec![para(vec![text("quoted")])])),
                block(Block::Admonition {
                    kind: AdmonitionKind::Note,
                    blocks: vec![para(vec![text("noted")])],
                }),
                block(Block::Admonition {
                    kind: AdmonitionKind::Caution,
                    blocks: vec![para(vec![text("careful")])],
                }),
            ]
        );
    }

    #[test]
    fn definition_lists() {
        assert_eq!(
            lower_default("`-q`\n`--quiet`\n: Say less.\n: Or *nothing*.\n\nTerm\n: Tight"),
            vec![block(Block::DefinitionList(vec![
                Definition {
                    // One term over two lines, joined
                    term: vec![
                        Inline::Code("-q".into()),
                        text(" "),
                        Inline::Code("--quiet".into()),
                    ],
                    // Two definitions, concatenated
                    body: vec![
                        para(vec![text("Say less.")]),
                        para(vec![
                            text("Or "),
                            Inline::Emphasis(vec![text("nothing")]),
                            text(".")
                        ]),
                    ],
                },
                Definition {
                    term: vec![text("Term")],
                    body: vec![para(vec![text("Tight")])],
                },
            ]))]
        );
    }

    #[test]
    fn tables() {
        assert_eq!(
            lower_default("| Key | Value | |\n|:--|:-:|--:|\n| `a` | *1* |\n| b | 2 | 3 | 4 |"),
            vec![block(Block::Table(Table {
                columns: vec![Alignment::Left, Alignment::Centre, Alignment::Right],
                header: vec![vec![text("Key")], vec![text("Value")], vec![]],
                rows: vec![
                    // Short rows are padded and long rows truncated
                    vec![
                        vec![Inline::Code("a".into())],
                        vec![Inline::Emphasis(vec![text("1")])],
                        vec![],
                    ],
                    vec![vec![text("b")], vec![text("2")], vec![text("3")]],
                ],
            }))]
        );
    }

    #[test]
    fn warning_divs_are_admonitions() {
        let warning = |blocks| {
            block(Block::Admonition {
                kind: AdmonitionKind::Warning,
                blocks,
            })
        };

        // Content separated by blank lines is Markdown
        assert_eq!(
            lower_default("<div class=\"warning\">\n\nCareful *now*.\n\n- one\n\n</div>\n\nAfter."),
            vec![
                warning(vec![
                    para(vec![
                        text("Careful "),
                        Inline::Emphasis(vec![text("now")]),
                        text(".")
                    ]),
                    Block::List(List {
                        kind: ListKind::Bullet,
                        items: vec![item(vec![para(vec![text("one")])])],
                    }),
                ]),
                block(para(vec![text("After.")])),
            ]
        );

        // Otherwise it's raw text
        assert_eq!(
            lower_default("<div class='note warning'>\nUse with <em>care</em>.\n</div>"),
            vec![warning(vec![para(vec![text("Use with care.")])])]
        );
    }

    #[test]
    fn other_divs_are_skipped() {
        assert_eq!(
            lower_default(
                "<div class=\"warnings\">\n\nText\n\n</div>\n\n<div id=\"warning\">\nRaw\n</div>"
            ),
            vec![block(para(vec![text("Text")]))]
        );
    }

    #[test]
    fn unclosed_warning_divs_stay_within_their_container() {
        assert_eq!(
            lower_default("- <div class=\"warning\">\n\n  Inside\n\nOutside"),
            vec![
                block(Block::List(List {
                    kind: ListKind::Bullet,
                    items: vec![item(vec![Block::Admonition {
                        kind: AdmonitionKind::Warning,
                        blocks: vec![para(vec![text("Inside")])],
                    }])],
                })),
                block(para(vec![text("Outside")])),
            ]
        );
    }

    #[test]
    fn links() {
        assert_eq!(
            lower_default(
                "<https://a.example> <me@example.com> [https://b.example](https://b.example) \
                 [*c*](https://c.example) [d](d.md#x) [e](#e) [f](mailto:f@example.com)"
            ),
            vec![block(para(vec![
                Inline::Url("https://a.example".into()),
                text(" "),
                Inline::Url("me@example.com".into()),
                text(" "),
                Inline::Url("https://b.example".into()),
                text(" "),
                Inline::Link {
                    content: vec![Inline::Emphasis(vec![text("c")])],
                    url: "https://c.example".into(),
                },
                text(" d e "),
                Inline::Link {
                    content: vec![text("f")],
                    url: "mailto:f@example.com".into(),
                },
            ]))]
        );
    }

    #[test]
    fn footnotes() {
        let chapter = lower("A[^n].\n\n[^n]: The *note*.", &default_options());

        assert_eq!(
            chapter.nodes,
            vec![block(para(vec![
                text("A"),
                Inline::Footnote("n".into()),
                text("."),
            ]))]
        );
        assert_eq!(
            chapter.footnotes,
            HashMap::from([(
                "n".to_string(),
                vec![para(vec![
                    text("The "),
                    Inline::Emphasis(vec![text("note")]),
                    text(".")
                ])]
            )])
        );
    }

    #[test]
    fn absolute_urls_have_schemes() {
        for url in ["https://x", "mailto:a@b", "git+ssh://x"] {
            assert!(is_absolute(url), "{url}");
        }
        for url in ["x.md", "../x.md#y", "#frag", "/root", "1st:thing"] {
            assert!(!is_absolute(url), "{url}");
        }
    }

    #[test]
    fn unsupported_blocks_are_skipped() {
        assert_eq!(
            lower_default("Text\n\n---\n\nEnd"),
            vec![
                block(para(vec![text("Text")])),
                block(para(vec![text("End")])),
            ]
        );
    }
}
