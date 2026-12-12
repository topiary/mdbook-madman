//! Renderer configuration, from the `[output.madman]` table of `book.toml`
//!
//! Parsing happens in two stages: serde checks the *shape* of the TOML (the
//! `Raw*` types), then [`Config::from_book`] checks its *meaning*. Everything
//! downstream receives the refined types and needn't re-check them.

use std::collections::HashSet;
use std::fmt;
use std::path::PathBuf;

use mdbook_renderer::config::Config as BookConfig;
use nonempty::NonEmpty;
use serde::Deserialize;
use serde::de::value::MapAccessDeserializer;
use serde::de::{self, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};

const TABLE: &str = "output.madman";

/// Section for the implicit whole-book page: section 7 is for miscellany,
/// which a book in its entirety most resembles
const DEFAULT_SECTION: &str = "7";

/// Name for the implicit whole-book page, when the book has no usable title
const DEFAULT_NAME: &str = "book";

/* Refined types *********************************************************************************/

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Centre header of every page (the fifth argument of `.TH`)
    pub manual: Option<String>,

    /// Left footer of every page (the fourth argument of `.TH`)
    pub source: Option<String>,

    /// Whether images are described by their alt text, since they can't be
    /// shown, or omitted entirely
    pub describe_images: bool,

    pub pages: NonEmpty<Page>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub name: PageName,
    pub section: Section,

    /// The short description in the NAME section, which `apropos` and
    /// `whatis` index
    pub description: String,

    pub content: Content,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// Every chapter, in SUMMARY.md order
    WholeBook,
    Entries(NonEmpty<ContentEntry>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContentEntry {
    /// The source's own headings form the page's sections
    Bare {
        source: SourceRef,
        subsections: bool,
    },

    /// The heading is given and replaces each source's top-level heading
    Explicit {
        heading: String,
        sources: NonEmpty<SourceRef>,
        subsections: bool,
    },
}

/// A chapter, as its path appears in SUMMARY.md, optionally narrowed to the
/// heading with the given id and everything beneath it
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRef {
    pub chapter: PathBuf,
    pub fragment: Option<HeadingId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadingId(String);

impl HeadingId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A page name that is safe to use as a filename and in the NAME section
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PageName(String);

impl PageName {
    fn parse(name: &str) -> Option<Self> {
        let valid = !name.is_empty()
            && !name
                .chars()
                .any(|c| c == '/' || c.is_whitespace() || c.is_control());

        valid.then(|| Self(name.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A manual section: a digit, optionally followed by a suffix (e.g. `3p`)
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Section(String);

impl Section {
    fn parse(section: &str) -> Option<Self> {
        let mut chars = section.chars();
        let valid = chars.next().is_some_and(|c| c.is_ascii_digit())
            && chars.all(|c| c.is_ascii_alphanumeric());

        valid.then(|| Self(section.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Page {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}({})", self.name.as_str(), self.section.as_str())
    }
}

/* Errors ****************************************************************************************/

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    // mdBook's error already names the table
    #[error("{0:#}")]
    Malformed(anyhow::Error),

    #[error("[{TABLE}] page {page}: {problem}")]
    Page { page: String, problem: PageProblem },

    #[error("[{TABLE}] page {0} is defined more than once")]
    DuplicatePage(String),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PageProblem {
    #[error("missing `{0}`")]
    Missing(&'static str),

    #[error("invalid name {0:?}; it must be non-empty, without slashes or whitespace")]
    InvalidName(String),

    #[error("invalid section {0:?}; it must be a digit, optionally followed by letters or digits")]
    InvalidSection(String),

    #[error("`content` is empty; omit it to use the whole book")]
    EmptyContent,

    #[error("a content entry has an empty `heading`")]
    EmptyHeading,

    #[error("a content entry has an empty `source`")]
    EmptySources,

    #[error("a content entry without a `heading` takes a single `source`")]
    BareSources,

    #[error(
        "invalid source {0:?}; expected `path/to/chapter.md` or `path/to/chapter.md#heading-id`"
    )]
    InvalidSource(String),
}

/* Parsing ***************************************************************************************/

impl Config {
    pub fn from_book(book: &BookConfig) -> Result<Self, ConfigError> {
        let raw = book
            .get::<RawConfig>(TABLE)
            .map_err(ConfigError::Malformed)?
            .unwrap_or_default();

        let pages = match NonEmpty::from_vec(raw.page) {
            None => NonEmpty::new(default_page(book)),
            Some(raw_pages) => {
                let pages = raw_pages
                    .into_iter()
                    .enumerate()
                    .map(|(idx, raw)| {
                        // Name the page in errors, falling back to its ordinal
                        let label = raw.name.clone().unwrap_or_else(|| format!("#{}", idx + 1));
                        parse_page(raw).map_err(|problem| ConfigError::Page {
                            page: label,
                            problem,
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?;

                NonEmpty::from_vec(pages).expect("mapped from a non-empty list")
            }
        };

        // Pages sharing a name and section would overwrite one another's file
        let mut seen = HashSet::new();
        if let Some(duplicate) = pages
            .iter()
            .find(|page| !seen.insert((&page.name, &page.section)))
        {
            return Err(ConfigError::DuplicatePage(duplicate.to_string()));
        }

        Ok(Self {
            manual: raw.manual,
            source: raw.source,
            describe_images: raw.describe_images.unwrap_or(true),
            pages,
        })
    }
}

fn default_page(book: &BookConfig) -> Page {
    let title = book.book.title.as_deref().unwrap_or_default();

    let slug: String = title
        .trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            c if c.is_whitespace() => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect();

    Page {
        name: PageName::parse(&slug).unwrap_or_else(|| PageName(DEFAULT_NAME.to_string())),
        section: Section(DEFAULT_SECTION.to_string()),
        description: book
            .book
            .description
            .clone()
            .unwrap_or_else(|| title.to_string()),
        content: Content::WholeBook,
    }
}

fn parse_page(raw: RawPage) -> Result<Page, PageProblem> {
    let name = raw.name.ok_or(PageProblem::Missing("name"))?;
    let name = PageName::parse(&name).ok_or(PageProblem::InvalidName(name))?;

    let section = raw.section.ok_or(PageProblem::Missing("section"))?.0;
    let section = Section::parse(&section).ok_or(PageProblem::InvalidSection(section))?;

    let description = raw
        .description
        .filter(|description| !description.trim().is_empty())
        .ok_or(PageProblem::Missing("description"))?;

    let content = match raw.content {
        None => Content::WholeBook,
        Some(entries) => {
            let entries = entries
                .into_iter()
                .map(parse_entry)
                .collect::<Result<Vec<_>, _>>()?;
            Content::Entries(NonEmpty::from_vec(entries).ok_or(PageProblem::EmptyContent)?)
        }
    };

    Ok(Page {
        name,
        section,
        description,
        content,
    })
}

fn parse_entry(raw: RawEntry) -> Result<ContentEntry, PageProblem> {
    match raw {
        RawEntry::Source(source) => Ok(ContentEntry::Bare {
            source: parse_source(&source)?,
            subsections: true,
        }),

        RawEntry::Table(RawTable {
            heading,
            source,
            subsections,
        }) => {
            let sources = source
                .ok_or(PageProblem::Missing("source"))?
                .0
                .iter()
                .map(|source| parse_source(source))
                .collect::<Result<Vec<_>, _>>()?;
            let sources = NonEmpty::from_vec(sources).ok_or(PageProblem::EmptySources)?;
            let subsections = subsections.unwrap_or(true);

            match heading {
                // Each bare source would be a section of its own, so an entry
                // with several of them would just be several entries
                None if sources.len() > 1 => Err(PageProblem::BareSources),
                None => Ok(ContentEntry::Bare {
                    source: sources.head,
                    subsections,
                }),

                Some(heading) if heading.trim().is_empty() => Err(PageProblem::EmptyHeading),
                Some(heading) => Ok(ContentEntry::Explicit {
                    heading,
                    sources,
                    subsections,
                }),
            }
        }
    }
}

fn parse_source(source: &str) -> Result<SourceRef, PageProblem> {
    let invalid = || PageProblem::InvalidSource(source.to_string());

    let (chapter, fragment) = match source.split_once('#') {
        None => (source, None),
        Some((_, "")) => return Err(invalid()),
        Some((chapter, fragment)) => (chapter, Some(HeadingId(fragment.to_string()))),
    };

    if chapter.is_empty() {
        return Err(invalid());
    }

    Ok(SourceRef {
        chapter: PathBuf::from(chapter),
        fragment,
    })
}

/* Raw TOML shapes *******************************************************************************/

// Fields that are required are nonetheless optional here, so that their
// absence is reported by `parse_page` along with the offending page's name.

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(rename_all = "kebab-case")]
struct RawConfig {
    manual: Option<String>,
    source: Option<String>,
    describe_images: Option<bool>,

    #[serde(default)]
    page: Vec<RawPage>,

    // mdBook reads these from the same table, so they must be tolerated
    #[serde(rename = "command")]
    _command: Option<IgnoredAny>,
    #[serde(rename = "optional")]
    _optional: Option<IgnoredAny>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPage {
    name: Option<String>,
    section: Option<RawSection>,
    description: Option<String>,
    content: Option<Vec<RawEntry>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTable {
    heading: Option<String>,
    source: Option<OneOrMany>,
    subsections: Option<bool>,
}

/// Either `section = 1` or `section = "3p"`
#[derive(Debug)]
struct RawSection(String);

/// Either a source string or a `{ heading, source, subsections }` table
#[derive(Debug)]
enum RawEntry {
    Source(String),
    Table(RawTable),
}

/// Either `source = "a.md"` or `source = ["a.md", "b.md"]`
#[derive(Debug)]
struct OneOrMany(Vec<String>);

// These are written by hand, rather than with `#[serde(untagged)]`, because
// untagged enums discard the underlying error in favour of a generic message.

impl<'de> Deserialize<'de> for RawSection {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;

        impl Visitor<'_> for V {
            type Value = RawSection;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a section number or string")
            }

            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(RawSection(v.to_string()))
            }

            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(RawSection(v.to_string()))
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(RawSection(v.to_string()))
            }
        }

        deserializer.deserialize_any(V)
    }
}

impl<'de> Deserialize<'de> for RawEntry {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;

        impl<'de> Visitor<'de> for V {
            type Value = RawEntry;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a source string or a { heading, source } table")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(RawEntry::Source(v.to_string()))
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                RawTable::deserialize(MapAccessDeserializer::new(map)).map(RawEntry::Table)
            }
        }

        deserializer.deserialize_any(V)
    }
}

impl<'de> Deserialize<'de> for OneOrMany {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;

        impl<'de> Visitor<'de> for V {
            type Value = OneOrMany;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a source string or a list of them")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(OneOrMany(vec![v.to_string()]))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut sources = Vec::new();
                while let Some(source) = seq.next_element()? {
                    sources.push(source);
                }
                Ok(OneOrMany(sources))
            }
        }

        deserializer.deserialize_any(V)
    }
}

/* Tests *****************************************************************************************/

#[cfg(test)]
mod tests {
    use super::*;
    use nonempty::nonempty;
    use std::str::FromStr;

    fn parse(book_toml: &str) -> Result<Config, ConfigError> {
        Config::from_book(&BookConfig::from_str(book_toml).unwrap())
    }

    fn page_problem(book_toml: &str) -> PageProblem {
        match parse(book_toml) {
            Err(ConfigError::Page { problem, .. }) => problem,
            other => panic!("expected a page problem, got {other:?}"),
        }
    }

    fn source(chapter: &str, fragment: Option<&str>) -> SourceRef {
        SourceRef {
            chapter: chapter.into(),
            fragment: fragment.map(|id| HeadingId(id.into())),
        }
    }

    #[test]
    fn absent_table_gives_whole_book_page_from_metadata() {
        let config = parse(
            r#"
            [book]
            title = "The Topiary Book"
            description = "All about Topiary"
            "#,
        )
        .unwrap();

        assert_eq!(config.manual, None);
        assert_eq!(config.source, None);
        assert!(config.describe_images);
        assert_eq!(
            config.pages,
            nonempty![Page {
                name: PageName("the-topiary-book".into()),
                section: Section("7".into()),
                description: "All about Topiary".into(),
                content: Content::WholeBook,
            }]
        );
    }

    #[test]
    fn untitled_book_falls_back_to_generic_name() {
        let config = parse("[output.madman]").unwrap();
        assert_eq!(config.pages.head.name.as_str(), "book");
    }

    #[test]
    fn mdbook_keys_in_the_table_are_tolerated() {
        let config = parse(
            r#"
            [output.madman]
            command = "cargo run --"
            optional = true
            manual = "Topiary Manual"
            "#,
        )
        .unwrap();

        assert_eq!(config.manual.as_deref(), Some("Topiary Manual"));
    }

    #[test]
    fn images_can_be_omitted() {
        let config = parse("[output.madman]\ndescribe-images = false").unwrap();
        assert!(!config.describe_images);
    }

    #[test]
    fn unknown_keys_are_rejected() {
        assert!(matches!(
            parse("[output.madman]\nmanaul = \"typo\""),
            Err(ConfigError::Malformed(_))
        ));
    }

    #[test]
    fn mixed_content_entries_parse_in_order() {
        let config = parse(
            r#"
            [[output.madman.page]]
            name = "topiary"
            section = 1
            description = "universal code formatter"
            content = [
              { heading = "SYNOPSIS", source = "cli/usage.md#synopsis" },
              { heading = "DESCRIPTION", source = ["intro.md", "cli/usage.md#description"], subsections = false },
              "cli/configuration.md",
              { source = "cli/usage.md#examples", subsections = false },
            ]
            "#,
        )
        .unwrap();

        assert_eq!(
            config.pages,
            nonempty![Page {
                name: PageName("topiary".into()),
                section: Section("1".into()),
                description: "universal code formatter".into(),
                content: Content::Entries(nonempty![
                    ContentEntry::Explicit {
                        heading: "SYNOPSIS".into(),
                        sources: nonempty![source("cli/usage.md", Some("synopsis"))],
                        subsections: true,
                    },
                    ContentEntry::Explicit {
                        heading: "DESCRIPTION".into(),
                        sources: nonempty![
                            source("intro.md", None),
                            source("cli/usage.md", Some("description")),
                        ],
                        subsections: false,
                    },
                    ContentEntry::Bare {
                        source: source("cli/configuration.md", None),
                        subsections: true,
                    },
                    ContentEntry::Bare {
                        source: source("cli/usage.md", Some("examples")),
                        subsections: false,
                    },
                ]),
            }]
        );
    }

    #[test]
    fn page_without_content_uses_whole_book() {
        let config = parse(
            r#"
            [[output.madman.page]]
            name = "topiary"
            section = "1"
            description = "universal code formatter"
            "#,
        )
        .unwrap();

        assert_eq!(config.pages.head.content, Content::WholeBook);
    }

    #[test]
    fn section_suffixes_are_allowed() {
        let config = parse(
            r#"
            [[output.madman.page]]
            name = "foo"
            section = "3p"
            description = "a library"
            "#,
        )
        .unwrap();

        assert_eq!(config.pages.head.section.as_str(), "3p");
    }

    #[test]
    fn invalid_sections_are_rejected() {
        for section in [r#""""#, r#""x""#, r#""1-x""#] {
            let toml = format!(
                "[[output.madman.page]]\nname = \"foo\"\nsection = {section}\ndescription = \"d\""
            );
            assert!(
                matches!(page_problem(&toml), PageProblem::InvalidSection(_)),
                "section {section} should be invalid"
            );
        }
    }

    #[test]
    fn invalid_names_are_rejected() {
        for name in ["", "../escape", "two words"] {
            let toml = format!(
                "[[output.madman.page]]\nname = {name:?}\nsection = 1\ndescription = \"d\""
            );
            assert_eq!(page_problem(&toml), PageProblem::InvalidName(name.into()));
        }
    }

    #[test]
    fn missing_fields_are_reported_against_the_page() {
        let error = parse(
            r#"
            [[output.madman.page]]
            name = "foo"
            section = 1
            "#,
        )
        .unwrap_err();

        let ConfigError::Page { page, problem } = error else {
            panic!("expected a page problem, got {error:?}");
        };
        assert_eq!(page, "foo");
        assert_eq!(problem, PageProblem::Missing("description"));
    }

    #[test]
    fn nameless_pages_are_reported_by_position() {
        let error = parse(
            r#"
            [[output.madman.page]]
            name = "foo"
            section = 1
            description = "d"

            [[output.madman.page]]
            section = 1
            "#,
        )
        .unwrap_err();

        assert!(matches!(error, ConfigError::Page { ref page, .. } if page == "#2"));
    }

    #[test]
    fn empty_content_is_rejected() {
        assert_eq!(
            page_problem(
                "[[output.madman.page]]\nname = \"f\"\nsection = 1\ndescription = \"d\"\ncontent = []"
            ),
            PageProblem::EmptyContent
        );
    }

    #[test]
    fn table_entries_need_sources() {
        let page = |entry: &str| {
            format!(
                "[[output.madman.page]]\nname = \"f\"\nsection = 1\ndescription = \"d\"\ncontent = [{entry}]"
            )
        };

        assert_eq!(
            page_problem(&page(r#"{ source = ["a.md", "b.md"] }"#)),
            PageProblem::BareSources
        );
        assert_eq!(
            page_problem(&page(r#"{ heading = " ", source = "a.md" }"#)),
            PageProblem::EmptyHeading
        );
        assert_eq!(
            page_problem(&page(r#"{ heading = "H" }"#)),
            PageProblem::Missing("source")
        );
        assert_eq!(
            page_problem(&page(r#"{ heading = "H", source = [] }"#)),
            PageProblem::EmptySources
        );
    }

    #[test]
    fn sources_parse_with_and_without_fragments() {
        assert_eq!(parse_source("a/b.md"), Ok(source("a/b.md", None)));
        assert_eq!(
            parse_source("a/b.md#x-y"),
            Ok(source("a/b.md", Some("x-y")))
        );

        for invalid in ["", "#frag", "a.md#"] {
            assert_eq!(
                parse_source(invalid),
                Err(PageProblem::InvalidSource(invalid.into()))
            );
        }
    }

    #[test]
    fn duplicate_pages_are_rejected() {
        let error = parse(
            r#"
            [[output.madman.page]]
            name = "foo"
            section = 1
            description = "d"

            [[output.madman.page]]
            name = "foo"
            section = "1"
            description = "e"
            "#,
        )
        .unwrap_err();

        assert!(matches!(error, ConfigError::DuplicatePage(ref page) if page == "foo(1)"));
    }
}
