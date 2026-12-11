//! Assembling manpages from the book's chapters, per the configuration
//!
//! Each content entry contributes headings and blocks from its sources. How a
//! source heading maps onto the manpage is relative to the entry:
//!
//! * A bare entry's shallowest headings become sections (`.SH`), the next
//!   level down subsections (`.SS`) and anything deeper lead-ins.
//! * An explicit entry opens a section with the given heading. If a source
//!   begins with a heading (e.g. its title, or the heading its fragment
//!   selects), that heading is replaced, so its children become subsections.
//!
//! Because `man(7)` can't return to a section's body after a subsection,
//! blocks always append to the last subsection when there is one.

use std::path::PathBuf;

use mdbook_renderer::book::{Book, Chapter};

use crate::config::{Config, Content, ContentEntry, Page, SourceRef};
use crate::lower::{self, Heading, Node};
use crate::man::{Block, Date, Document, Section, Subsection, Title};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manpage {
    pub filename: String,
    pub document: Document,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum AssembleError {
    #[error("page {page}: {chapter:?} isn't a chapter in SUMMARY.md")]
    UnknownChapter { page: String, chapter: PathBuf },

    #[error("page {page}: {chapter:?} has no heading with the id {id:?}")]
    UnknownFragment {
        page: String,
        chapter: PathBuf,
        id: String,
    },
}

pub fn assemble(
    config: &Config,
    book: &Book,
    options: &lower::Options,
    date: Option<Date>,
) -> Result<Vec<Manpage>, AssembleError> {
    config
        .pages
        .iter()
        .map(|page| {
            Ok(Manpage {
                filename: format!("{}.{}", page.name.as_str(), page.section.as_str()),
                document: Document {
                    title: Title {
                        name: page.name.as_str().to_string(),
                        section: page.section.as_str().to_string(),
                        date,
                        source: config.source.clone(),
                        manual: config.manual.clone(),
                    },
                    description: page.description.clone(),
                    sections: sections(page, book, options)?,
                },
            })
        })
        .collect()
}

fn sections(
    page: &Page,
    book: &Book,
    options: &lower::Options,
) -> Result<Vec<Section>, AssembleError> {
    let mut builder = Builder::default();

    match &page.content {
        Content::WholeBook => {
            for chapter in book.chapters() {
                builder.bare(&chapter.name, lower::lower(&chapter.content, options));
            }
        }

        Content::Entries(entries) => {
            for entry in entries {
                match entry {
                    ContentEntry::Bare(source) => {
                        let (chapter, nodes) = resolve(page, book, source, options)?;
                        builder.bare(&chapter.name, nodes);
                    }

                    ContentEntry::Explicit { heading, sources } => {
                        builder.open_section(heading);
                        for source in sources {
                            let (_, nodes) = resolve(page, book, source, options)?;
                            builder.explicit(nodes);
                        }
                    }
                }
            }
        }
    }

    Ok(builder.finish())
}

/// Find a source's chapter and lower the selected part of it
fn resolve<'b>(
    page: &Page,
    book: &'b Book,
    source: &SourceRef,
    options: &lower::Options,
) -> Result<(&'b Chapter, Vec<Node>), AssembleError> {
    let wanted = source.chapter.strip_prefix(".").unwrap_or(&source.chapter);

    // SUMMARY.md may name a README, which mdBook renames to index.md
    let matches = |path: &Option<PathBuf>| path.as_deref() == Some(wanted);

    let chapter = book
        .chapters()
        .find(|chapter| matches(&chapter.path) || matches(&chapter.source_path))
        .ok_or_else(|| AssembleError::UnknownChapter {
            page: page.to_string(),
            chapter: source.chapter.clone(),
        })?;

    let nodes = lower::lower(&chapter.content, options);

    let nodes = match &source.fragment {
        None => nodes,
        Some(id) => select(nodes, id.as_str()).ok_or_else(|| AssembleError::UnknownFragment {
            page: page.to_string(),
            chapter: source.chapter.clone(),
            id: id.as_str().to_string(),
        })?,
    };

    Ok((chapter, nodes))
}

/// The heading with the given id and everything up to the next heading at the
/// same or a shallower level
fn select(nodes: Vec<Node>, id: &str) -> Option<Vec<Node>> {
    let start = nodes
        .iter()
        .position(|node| matches!(node, Node::Heading(heading) if heading.id == id))?;

    let Node::Heading(Heading { level, .. }) = nodes[start] else {
        unreachable!("found by matching a heading");
    };

    let mut selected: Vec<Node> = nodes.into_iter().skip(start).collect();
    if let Some(end) = selected
        .iter()
        .skip(1)
        .position(|node| matches!(node, Node::Heading(heading) if heading.level <= level))
    {
        selected.truncate(end + 1);
    }

    Some(selected)
}

/// Where a source heading lands, relative to a base level
enum Depth {
    Section,
    Subsection,
    LeadIn,
}

fn depth(level: u8, base: u8) -> Depth {
    match level.saturating_sub(base) {
        0 => Depth::Section,
        1 => Depth::Subsection,
        _ => Depth::LeadIn,
    }
}

fn shallowest(nodes: &[Node]) -> Option<u8> {
    nodes
        .iter()
        .filter_map(|node| match node {
            Node::Heading(heading) => Some(heading.level),
            Node::Block(_) => None,
        })
        .min()
}

#[derive(Debug, Default)]
struct Builder {
    sections: Vec<Section>,
}

impl Builder {
    fn open_section(&mut self, heading: &str) {
        self.sections.push(Section {
            heading: heading.to_string(),
            blocks: Vec::new(),
            subsections: Vec::new(),
        });
    }

    /// Open a subsection in the current section, which must exist
    fn open_subsection(&mut self, heading: &str) {
        let section = self.sections.last_mut().expect("a section is open");
        section.subsections.push(Subsection {
            heading: heading.to_string(),
            blocks: Vec::new(),
        });
    }

    /// Append a block to the current section, which must exist
    fn push(&mut self, block: Block) {
        let section = self.sections.last_mut().expect("a section is open");
        match section.subsections.last_mut() {
            Some(subsection) => subsection.blocks.push(block),
            None => section.blocks.push(block),
        }
    }

    /// Add a bare source, whose content before its first section-level
    /// heading goes in a section named after its chapter
    fn bare(&mut self, chapter_name: &str, nodes: Vec<Node>) {
        let Some(base) = shallowest(&nodes) else {
            if !nodes.is_empty() {
                self.open_section(chapter_name);
            }
            nodes.into_iter().for_each(|node| self.node(node, 0));
            return;
        };

        let mut opened = false;
        for node in nodes {
            let opens = matches!(&node, Node::Heading(heading) if heading.level == base);
            if !opened && !opens {
                self.open_section(chapter_name);
            }
            opened = true;
            self.node(node, base);
        }
    }

    /// Add a source to the section opened for an explicit entry
    fn explicit(&mut self, mut nodes: Vec<Node>) {
        let base = match nodes.first() {
            Some(Node::Heading(heading)) => {
                let base = heading.level;
                nodes.remove(0);
                base
            }
            // Headings at the shallowest level become subsections
            _ => shallowest(&nodes).map_or(0, |level| level - 1),
        };

        for node in nodes {
            match node {
                // Siblings of a replaced heading can't open sections of their
                // own within an explicit entry
                Node::Heading(heading) if heading.level <= base => {
                    self.open_subsection(&heading.text)
                }
                node => self.node(node, base),
            }
        }
    }

    fn node(&mut self, node: Node, base: u8) {
        match node {
            Node::Heading(heading) => match depth(heading.level, base) {
                Depth::Section => self.open_section(&heading.text),
                Depth::Subsection => self.open_subsection(&heading.text),
                Depth::LeadIn => self.push(Block::LeadIn(heading.text)),
            },
            Node::Block(block) => self.push(block),
        }
    }

    fn finish(self) -> Vec<Section> {
        // A heading with nothing beneath it, such as a chapter title directly
        // followed by another chapter, renders as a stray line
        self.sections
            .into_iter()
            .filter(|section| {
                let keep = !section.blocks.is_empty() || !section.subsections.is_empty();
                if !keep {
                    log::debug!("Dropping empty section {:?}", section.heading);
                }
                keep
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::man::Inline;
    use std::str::FromStr;

    fn book(chapters: &[(&str, &str, &str)]) -> Book {
        let mut book = Book::new();
        for (name, path, content) in chapters {
            book.push_item(Chapter::new(name, content.to_string(), *path, vec![]));
        }
        book
    }

    fn assemble_one(book_toml: &str, book: &Book) -> Result<Vec<Section>, AssembleError> {
        let config =
            Config::from_book(&mdbook_renderer::config::Config::from_str(book_toml).unwrap())
                .unwrap();
        let options = lower::Options::from_book(&Default::default());
        assemble(&config, book, &options, None).map(|mut pages| pages.remove(0).document.sections)
    }

    fn page(content: &str) -> String {
        format!(
            "[[output.madman.page]]\nname = \"p\"\nsection = 1\ndescription = \"d\"\ncontent = {content}"
        )
    }

    fn para(text: &str) -> Block {
        Block::Paragraph(vec![Inline::Text(text.into())])
    }

    fn section(heading: &str, blocks: Vec<Block>, subsections: Vec<Subsection>) -> Section {
        Section {
            heading: heading.into(),
            blocks,
            subsections,
        }
    }

    fn subsection(heading: &str, blocks: Vec<Block>) -> Subsection {
        Subsection {
            heading: heading.into(),
            blocks,
        }
    }

    const USAGE: &str =
        "# Usage\n\nIntro.\n\n## Synopsis\n\nsyn\n\n## Description\n\ndesc\n\n### Detail\n\ndet";

    #[test]
    fn page_metadata() {
        let config = Config::from_book(
            &mdbook_renderer::config::Config::from_str(
                "[output.madman]\nmanual = \"M\"\nsource = \"S\"\n\n[[output.madman.page]]\nname = \"topiary\"\nsection = \"1\"\ndescription = \"formatter\"",
            )
            .unwrap(),
        )
        .unwrap();
        let date = jiff::civil::date(2026, 12, 11);

        let pages = assemble(
            &config,
            &Book::new(),
            &lower::Options::from_book(&Default::default()),
            Some(date),
        )
        .unwrap();

        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].filename, "topiary.1");
        assert_eq!(
            pages[0].document.title,
            Title {
                name: "topiary".into(),
                section: "1".into(),
                date: Some(date),
                source: Some("S".into()),
                manual: Some("M".into()),
            }
        );
        assert_eq!(pages[0].document.description, "formatter");
    }

    #[test]
    fn whole_book_uses_every_chapter_in_order() {
        let book = book(&[
            ("One", "one.md", "# One\n\nFirst."),
            ("Two", "two.md", "Untitled.\n\n## Sub\n\nSecond."),
        ]);

        assert_eq!(
            assemble_one("", &book).unwrap(),
            vec![
                section("One", vec![para("First.")], vec![]),
                // Content before any heading is filed under the chapter's
                // name, but the chapter's own headings are unaffected by it
                section("Two", vec![para("Untitled.")], vec![]),
                section("Sub", vec![para("Second.")], vec![]),
            ]
        );
    }

    #[test]
    fn bare_entries_map_heading_levels_relative_to_the_source() {
        let book = book(&[("Usage", "usage.md", USAGE)]);

        assert_eq!(
            assemble_one(&page(r#"["usage.md"]"#), &book).unwrap(),
            vec![section(
                "Usage",
                vec![para("Intro.")],
                vec![
                    subsection("Synopsis", vec![para("syn")]),
                    subsection(
                        "Description",
                        vec![para("desc"), Block::LeadIn("Detail".into()), para("det")]
                    ),
                ]
            )]
        );

        // Selecting a fragment shifts everything up
        assert_eq!(
            assemble_one(&page(r#"["usage.md#description"]"#), &book).unwrap(),
            vec![section(
                "Description",
                vec![para("desc")],
                vec![subsection("Detail", vec![para("det")])]
            )]
        );
    }

    #[test]
    fn explicit_entries_replace_the_leading_heading() {
        let book = book(&[
            ("Usage", "usage.md", USAGE),
            ("Intro", "intro.md", "Preamble.\n\n## Background\n\nbg"),
        ]);

        assert_eq!(
            assemble_one(
                &page(
                    r#"[
                    { heading = "SYNOPSIS", source = "usage.md#synopsis" },
                    { heading = "DESCRIPTION", source = ["intro.md", "usage.md#description"] },
                ]"#
                ),
                &book
            )
            .unwrap(),
            vec![
                section("SYNOPSIS", vec![para("syn")], vec![]),
                section(
                    "DESCRIPTION",
                    vec![para("Preamble.")],
                    vec![
                        // Without a leading heading, the shallowest become subsections
                        subsection(
                            "Background",
                            vec![
                                para("bg"),
                                // The second source's body follows the last subsection
                                para("desc"),
                            ]
                        ),
                        subsection("Detail", vec![para("det")]),
                    ]
                ),
            ]
        );
    }

    #[test]
    fn explicit_entries_demote_sibling_headings() {
        let book = book(&[("Two", "two.md", "# A\n\na\n\n# B\n\nb")]);

        assert_eq!(
            assemble_one(&page(r#"[{ heading = "H", source = "two.md" }]"#), &book).unwrap(),
            vec![section(
                "H",
                vec![para("a")],
                vec![subsection("B", vec![para("b")])]
            )]
        );
    }

    #[test]
    fn readme_chapters_match_their_source_path() {
        let mut chapter = Chapter::new("Intro", "# Intro\n\nHi.".into(), "index.md", vec![]);
        chapter.source_path = Some("README.md".into());
        let book = Book::new_with_items(vec![chapter.into()]);

        assert!(assemble_one(&page(r#"["README.md"]"#), &book).is_ok());
        assert!(assemble_one(&page(r#"["./index.md"]"#), &book).is_ok());
    }

    #[test]
    fn empty_sections_are_dropped() {
        let book = book(&[
            ("Title", "t.md", "# Title"),
            ("Body", "b.md", "# Body\n\nText."),
        ]);

        assert_eq!(
            assemble_one("", &book).unwrap(),
            vec![section("Body", vec![para("Text.")], vec![])]
        );
    }

    #[test]
    fn unknown_chapters_and_fragments_are_errors() {
        let book = book(&[("Usage", "usage.md", USAGE)]);

        assert_eq!(
            assemble_one(&page(r#"["missing.md"]"#), &book),
            Err(AssembleError::UnknownChapter {
                page: "p(1)".into(),
                chapter: "missing.md".into(),
            })
        );
        assert_eq!(
            assemble_one(&page(r#"["usage.md#nope"]"#), &book),
            Err(AssembleError::UnknownFragment {
                page: "p(1)".into(),
                chapter: "usage.md".into(),
                id: "nope".into(),
            })
        );
    }

    #[test]
    fn draft_chapters_cannot_be_referenced() {
        let book = Book::new_with_items(vec![Chapter::new_draft("Draft", vec![]).into()]);

        assert!(matches!(
            assemble_one(&page(r#"["draft.md"]"#), &book),
            Err(AssembleError::UnknownChapter { .. })
        ));
    }
}
