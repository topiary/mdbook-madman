//! Code blocks, with mdBook's hidden lines removed
//!
//! The HTML renderer hides some lines by default, such as boilerplate in Rust
//! examples. A manpage can't reveal them on demand, so they are dropped.

use std::borrow::Cow;
use std::collections::HashMap;

use mdbook_markdown::pulldown_cmark::CodeBlockKind;

/// The visible text of a code block, without a trailing newline
///
/// `hidelines` maps languages to the line prefix that hides a line, per
/// `output.html.code.hidelines`.
pub fn visible(kind: &CodeBlockKind, text: &str, hidelines: &HashMap<String, String>) -> String {
    // As in mdBook, the first token of the info string is the language and
    // the rest are classes, one of which may override the hidden-line prefix
    let mut info = match kind {
        CodeBlockKind::Fenced(info) => info.split([' ', '\t', ',']),
        CodeBlockKind::Indented => "".split([' ', '\t', ',']),
    }
    .filter(|token| !token.is_empty());

    let language = info.next().unwrap_or_default();
    let prefix = info.find_map(|token| token.strip_prefix("hidelines="));

    let prefix = prefix.or_else(|| hidelines.get(language).map(String::as_str));

    let lines: Vec<Cow<str>> = match (language, prefix) {
        // Rust's rule is built in and takes precedence
        ("rust", _) => text.lines().filter_map(rust_line).collect(),
        (_, Some(prefix)) => text
            .lines()
            .filter(|line| !line.trim_start().starts_with(prefix))
            .map(Cow::Borrowed)
            .collect(),
        (_, None) => text.lines().map(Cow::Borrowed).collect(),
    };

    lines.join("\n")
}

/// Rust hides lines starting with `#` followed by a space or nothing, after
/// any indentation; a leading `##` escapes this, showing a single `#`
fn rust_line(line: &str) -> Option<Cow<'_, str>> {
    let indent = line.len() - line.trim_start().len();
    let Some(after_hash) = line[indent..].strip_prefix('#') else {
        return Some(Cow::Borrowed(line));
    };

    match after_hash.chars().next() {
        None | Some(' ') => None,
        Some('#') if indent == 0 => Some(Cow::Borrowed(after_hash)),
        Some('#') => Some(Cow::Owned(format!("{}{after_hash}", &line[..indent]))),
        Some(_) => Some(Cow::Borrowed(line)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fenced(info: &str, text: &str) -> String {
        visible(&CodeBlockKind::Fenced(info.into()), text, &HashMap::new())
    }

    #[test]
    fn trailing_newline_is_removed() {
        assert_eq!(fenced("", "a\nb\n"), "a\nb");
    }

    #[test]
    fn rust_hidden_lines_are_dropped() {
        assert_eq!(
            fenced(
                "rust",
                "# fn main() {\nlet x = 1;\n    # hidden\n#\n#[derive(Debug)]\n## shown\n  ## indented\n# }\n"
            ),
            "let x = 1;\n#[derive(Debug)]\n# shown\n  # indented"
        );
    }

    #[test]
    fn rust_rule_applies_with_extra_classes() {
        assert_eq!(fenced("rust,ignore", "# hidden\nshown"), "shown");
    }

    #[test]
    fn other_languages_keep_hashes() {
        assert_eq!(fenced("sh", "# comment\nls"), "# comment\nls");
        assert_eq!(
            visible(&CodeBlockKind::Indented, "# comment\n", &HashMap::new()),
            "# comment"
        );
    }

    #[test]
    fn configured_prefixes_hide_lines() {
        let hidelines = HashMap::from([("python".to_string(), "~".to_string())]);
        let code = visible(
            &CodeBlockKind::Fenced("python".into()),
            "~import os\n  ~ hidden\nprint()\n",
            &hidelines,
        );
        assert_eq!(code, "print()");
    }

    #[test]
    fn info_string_prefix_overrides_configuration() {
        let hidelines = HashMap::from([("python".to_string(), "~".to_string())]);
        let code = visible(
            &CodeBlockKind::Fenced("python hidelines=!!!".into()),
            "!!!hidden\n~shown\n",
            &hidelines,
        );
        assert_eq!(code, "~shown");
    }
}
