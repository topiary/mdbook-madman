//! A manpage document model
//!
//! This sits between Markdown and roff. Its shape follows what `man(7)` can
//! express, rather than what Markdown can, so that lowering decides what to
//! do with Markdown's surplus (e.g. deep headings) and emission is a
//! straightforward walk.

pub use jiff::civil::Date;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub title: Title,

    /// The short description in the NAME section
    pub description: String,

    pub sections: Vec<Section>,
}

/// Fields of the `.TH` title line
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Title {
    pub name: String,
    pub section: String,
    pub date: Option<Date>,

    /// Left footer; conventionally the project and its version
    pub source: Option<String>,

    /// Centre header; conventionally the name of the manual
    pub manual: Option<String>,
}

/// A `.SH` section. Markdown headings only nest, so a section's own blocks
/// always precede its subsections.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub heading: String,
    pub blocks: Vec<Block>,
    pub subsections: Vec<Subsection>,
}

/// A `.SS` subsection
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subsection {
    pub heading: String,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Paragraph(Vec<Inline>),

    /// A bold, paragraph-like heading, for headings deeper than `man(7)`'s two
    /// levels allow
    LeadIn(String),

    List(List),

    /// Terms and their definitions, as in a list of command line options
    DefinitionList(Vec<Definition>),

    Table(Table),

    /// Verbatim text, without a trailing newline
    Code(String),

    /// An indented block
    Quote(Vec<Block>),

    /// A labelled, indented block, such as a note or warning
    Admonition {
        kind: AdmonitionKind,
        blocks: Vec<Block>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdmonitionKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

impl AdmonitionKind {
    /// As titled in mdBook's HTML
    pub fn label(self) -> &'static str {
        match self {
            Self::Note => "Note",
            Self::Tip => "Tip",
            Self::Important => "Important",
            Self::Warning => "Warning",
            Self::Caution => "Caution",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct List {
    pub kind: ListKind,
    pub items: Vec<ListItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListKind {
    Bullet,
    Ordered { start: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListItem {
    pub task: Option<Task>,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Definition {
    /// A single line, which `.TP` requires
    pub term: Vec<Inline>,

    /// The blocks of all the term's definitions, in order
    pub body: Vec<Block>,
}

/// A table, in which every row has one cell per column
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub columns: Vec<Alignment>,
    pub header: Vec<Cell>,
    pub rows: Vec<Vec<Cell>>,
}

pub type Cell = Vec<Inline>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alignment {
    Left,
    Centre,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    Done,
    Todo,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inline {
    Text(String),
    Emphasis(Vec<Inline>),
    Strong(Vec<Inline>),

    /// Literal text, which `man(7)` convention sets in bold
    Code(String),

    /// A line break in the source, which roff refills
    SoftBreak,

    /// A forced line break
    HardBreak,

    /// An image, which can only be described
    Image {
        alt: String,
    },

    /// A URL, shown as it is
    Url(String),

    /// A reference, by number, to the page's notes
    NoteRef(usize),

    /// A hyperlink, which assembly resolves into its content and a reference
    /// to a note with its URL
    Link {
        content: Vec<Inline>,
        url: String,
    },

    /// A footnote reference, by its label within the chapter, which assembly
    /// resolves into a reference to a note with its definition
    Footnote(String),
}

/// How an image is described, by its alternative text
pub fn image_description(alt: &str) -> String {
    if alt.trim().is_empty() {
        "[image]".to_string()
    } else {
        format!("[image: {}]", alt.trim())
    }
}
