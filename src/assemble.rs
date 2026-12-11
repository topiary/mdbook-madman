//! Assembling manpages from the book's chapters, per the configuration
//!
//! Each content entry contributes headings and blocks from its sources. A
//! source has a *title* if it starts with a heading that is the only one at
//! its level, as is the case for a conventional chapter, or for any fragment.
//! Otherwise its shallowest headings are its top-level divisions.
//!
//! Every entry produces one section (`.SH`) per source, or per entry when its
//! heading is explicit:
//!
//! * A bare entry's section is headed by the source's title or, without one,
//!   by its chapter's name.
//! * An explicit entry's section is headed as given, replacing any titles.
//!
//! Either way, the source's top-level divisions become subsections (`.SS`) and
//! anything deeper becomes a lead-in. Deciding structure by the title, rather
//! than by whatever happens to precede the first heading, keeps sibling
//! headings alike and insensitive to incidental prose.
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

/// A source, split into its title (if it has one) and the rest
#[derive(Debug, PartialEq, Eq)]
struct Split {
    title: Option<String>,
    body: Vec<Node>,

    /// The level that the body's top-level divisions are immediately beneath
    base: u8,
}

fn split(mut nodes: Vec<Node>) -> Split {
    let levels = || {
        nodes.iter().filter_map(|node| match node {
            Node::Heading(heading) => Some(heading.level),
            Node::Block(_) => None,
        })
    };

    let Some(shallowest) = levels().min() else {
        return Split {
            title: None,
            body: nodes,
            base: 0,
        };
    };

    let titled = matches!(nodes.first(), Some(Node::Heading(heading)) if heading.level == shallowest)
        && levels().filter(|&level| level == shallowest).count() == 1;

    if titled {
        let Node::Heading(title) = nodes.remove(0) else {
            unreachable!("checked to be a heading");
        };
        Split {
            title: Some(title.text),
            body: nodes,
            base: shallowest,
        }
    } else {
        Split {
            title: None,
            body: nodes,
            base: shallowest - 1,
        }
    }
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

    /// Add a bare source, as a section headed by its title or else by its
    /// chapter's name
    fn bare(&mut self, chapter_name: &str, nodes: Vec<Node>) {
        let split = split(nodes);
        self.open_section(split.title.as_deref().unwrap_or(chapter_name));
        self.body(split);
    }

    /// Add a source to the section opened for an explicit entry, which
    /// replaces its title
    fn explicit(&mut self, nodes: Vec<Node>) {
        self.body(split(nodes));
    }

    fn body(&mut self, Split { body, base, .. }: Split) {
        for node in body {
            match node {
                // A split's body has no headings at or above its base
                Node::Heading(heading) if heading.level <= base + 1 => {
                    self.open_subsection(&heading.text)
                }
                Node::Heading(heading) => self.push(Block::LeadIn(heading.text)),
                Node::Block(block) => self.push(block),
            }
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
        let options = lower::Options::new(&Default::default(), &config);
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
            &lower::Options::new(&Default::default(), &config),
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
                // An untitled chapter is headed by its name
                section(
                    "Two",
                    vec![para("Untitled.")],
                    vec![subsection("Sub", vec![para("Second.")])]
                ),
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
    fn sibling_headings_are_alike_regardless_of_preceding_prose() {
        for content in ["## A\n\na\n\n## B\n\nb", "Intro.\n\n## A\n\na\n\n## B\n\nb"] {
            let book = book(&[("Chapter", "c.md", content)]);
            let intro = if content.starts_with("Intro") {
                vec![para("Intro.")]
            } else {
                vec![]
            };
            let subsections = vec![
                subsection("A", vec![para("a")]),
                subsection("B", vec![para("b")]),
            ];

            assert_eq!(
                assemble_one(&page(r#"["c.md"]"#), &book).unwrap(),
                vec![section("Chapter", intro.clone(), subsections.clone())],
                "bare, for {content:?}"
            );
            assert_eq!(
                assemble_one(&page(r#"[{ heading = "H", source = "c.md" }]"#), &book).unwrap(),
                vec![section("H", intro, subsections)],
                "explicit, for {content:?}"
            );
        }
    }

    #[test]
    fn several_top_level_headings_are_not_a_title() {
        let book = book(&[("Chapter", "c.md", "# A\n\na\n\n# B\n\nb")]);

        assert_eq!(
            assemble_one(&page(r#"["c.md"]"#), &book).unwrap(),
            vec![section(
                "Chapter",
                vec![],
                vec![
                    subsection("A", vec![para("a")]),
                    subsection("B", vec![para("b")])
                ]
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
