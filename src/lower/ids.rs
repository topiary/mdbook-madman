//! Heading ids, as mdBook's HTML renderer generates them
//!
//! Fragments in the configuration refer to these ids, so they must agree with
//! mdBook exactly. mdBook doesn't export its implementation, so this follows
//! `id_from_content` and `unique_id` in `mdbook-html` 0.5.

use std::collections::HashSet;

/// Allocates ids within a single chapter, in document order
#[derive(Debug, Default)]
pub struct IdGenerator {
    used: HashSet<String>,
}

impl IdGenerator {
    /// An explicit `{#id}` is used verbatim and, as in mdBook, doesn't reserve
    /// the id against later generated ones
    pub fn heading(&mut self, explicit: Option<&str>, text: &str) -> String {
        match explicit {
            Some(id) => id.to_string(),
            None => self.generate(text),
        }
    }

    /// Generate a unique id from text content. mdBook also does this for
    /// definition list terms, which therefore affect the numbering of
    /// duplicate heading ids.
    pub fn generate(&mut self, text: &str) -> String {
        let id = id_from_content(text);

        if self.used.insert(id.clone()) {
            return id;
        }

        (1..)
            .map(|counter| format!("{id}-{counter}"))
            .find(|candidate| self.used.insert(candidate.clone()))
            .expect("the counter is unbounded")
    }
}

fn id_from_content(content: &str) -> String {
    content
        .trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' {
                Some(c)
            } else if c.is_whitespace() {
                Some('-')
            } else {
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // These cases are mdBook's own

    #[test]
    fn ids_from_content() {
        assert_eq!(
            id_from_content("`--passes`: add more rustdoc passes"),
            "--passes-add-more-rustdoc-passes"
        );
        assert_eq!(
            id_from_content("Method-call \u{1F419} expressions \u{1F47C}"),
            "method-call--expressions-"
        );
        assert_eq!(id_from_content("_-_12345"), "_-_12345");
        assert_eq!(id_from_content("12345"), "12345");
        assert_eq!(id_from_content("\u{4E2D}\u{6587}"), "\u{4E2D}\u{6587}");
        assert_eq!(id_from_content(""), "");
        assert_eq!(
            id_from_content("\u{4E2D}\u{6587}\u{6A19}\u{984C} CJK title"),
            "\u{4E2D}\u{6587}\u{6A19}\u{984C}-cjk-title"
        );
        assert_eq!(id_from_content("\u{DC}ber"), "\u{FC}ber");
    }

    #[test]
    fn duplicates_are_numbered() {
        let mut ids = IdGenerator::default();

        assert_eq!(ids.generate("Usage"), "usage");
        assert_eq!(ids.generate("Usage"), "usage-1");
        assert_eq!(ids.generate("usage"), "usage-2");
    }

    #[test]
    fn explicit_ids_are_not_reserved() {
        let mut ids = IdGenerator::default();

        assert_eq!(ids.heading(Some("usage"), "Anything"), "usage");
        assert_eq!(ids.heading(None, "Usage"), "usage");
    }
}
