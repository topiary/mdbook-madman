//! Escaping text so that roff reproduces it literally
//!
//! Output is always 7-bit ASCII: anything else is written as a named glyph or
//! a `\[uXXXX]` escape, which both groff and mandoc understand regardless of
//! the input encoding they assume.

/// Escape text for the body of a page, in either fill or no-fill mode
pub fn text(input: &str) -> String {
    text_from(input, true)
}

/// Escape text that will be written mid-line, when `line_start` is false, so
/// that its first character needn't be guarded
pub fn text_from(input: &str, line_start: bool) -> String {
    let mut output = String::with_capacity(input.len());
    let mut line_start = line_start;

    for c in input.chars() {
        // A control character at the start of a line would make it a request.
        // The zero-width `\&` is harmless elsewhere, so a fragment is guarded
        // without needing to know where it will land in the output.
        if line_start && matches!(c, '.' | '\'') {
            output.push_str("\\&");
        }
        line_start = c == '\n';

        match c {
            '\\' => output.push_str("\\e"),

            // Unescaped, groff renders a hyphen glyph, which breaks
            // copy-and-paste of command line options. Markdown can't
            // distinguish options from hyphenated words, so err on the side
            // of literal correctness.
            '-' => output.push_str("\\-"),

            '\n' | '\t' | ' '..='~' => output.push(c),

            // Remaining ASCII control characters have no printable meaning
            c if c.is_ascii() => {}

            // Glyphs produced by mdBook's smart punctuation
            '\u{2018}' => output.push_str("\\(oq"),
            '\u{2019}' => output.push_str("\\(cq"),
            '\u{201C}' => output.push_str("\\(lq"),
            '\u{201D}' => output.push_str("\\(rq"),
            '\u{2013}' => output.push_str("\\(en"),
            '\u{2014}' => output.push_str("\\(em"),

            '\u{00A0}' => output.push_str("\\ "),

            c => output.push_str(&format!("\\[u{:04X}]", u32::from(c))),
        }
    }

    output
}

/// Escape and quote text for use as a single macro argument (e.g. `.SH`)
pub fn argument(input: &str) -> String {
    // Arguments end at the end of the line
    let single_line = input.replace(['\n', '\r'], " ");
    format!("\"{}\"", text(&single_line).replace('"', "\\(dq"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn plain_text_is_unchanged() {
        assert_eq!(text("Hello, world!"), "Hello, world!");
    }

    #[test]
    fn backslashes_are_escaped() {
        assert_eq!(text(r"C:\path\to"), r"C:\epath\eto");
    }

    #[test]
    fn hyphens_are_literal() {
        assert_eq!(text("--config"), r"\-\-config");
    }

    #[test]
    fn control_characters_at_line_start_are_guarded() {
        assert_eq!(text(".hidden"), r"\&.hidden");
        assert_eq!(text("'quoted"), r"\&'quoted");
        assert_eq!(text("a\n.b\n'c"), "a\n\\&.b\n\\&'c");
        assert_eq!(text("mid.line's"), "mid.line's");
    }

    #[test]
    fn mid_line_text_is_only_guarded_after_newlines() {
        assert_eq!(text_from(". then\n.next", false), ". then\n\\&.next");
    }

    #[test]
    fn smart_punctuation_becomes_named_glyphs() {
        assert_eq!(
            text("\u{201C}a\u{201D} \u{2018}b\u{2019} c\u{2013}d\u{2014}e"),
            r"\(lqa\(rq \(oqb\(cq c\(end\(eme"
        );
    }

    #[test]
    fn other_non_ascii_becomes_unicode_escapes() {
        assert_eq!(text("caf\u{E9}\u{2026}"), r"caf\[u00E9]\[u2026]");
        assert_eq!(text("\u{1F600}"), r"\[u1F600]");
    }

    #[test]
    fn non_breaking_space_is_unpaddable_space() {
        assert_eq!(text("a\u{A0}b"), r"a\ b");
    }

    #[test]
    fn stray_ascii_control_characters_are_dropped() {
        assert_eq!(text("a\u{7}b\rc"), "abc");
    }

    #[test]
    fn arguments_are_quoted_on_one_line() {
        assert_eq!(argument("SEE ALSO"), r#""SEE ALSO""#);
        assert_eq!(argument("say \"hi\"\nthere"), r#""say \(dqhi\(dq there""#);
    }

    proptest! {
        #[test]
        fn text_output_is_ascii(input in any::<String>()) {
            prop_assert!(text(&input).is_ascii());
        }

        #[test]
        fn no_text_output_line_is_a_request(input in any::<String>()) {
            for line in text(&input).lines() {
                prop_assert!(!line.starts_with(['.', '\'']), "line {line:?}");
            }
        }

        #[test]
        fn safe_text_is_unchanged(input in "[A-Za-z0-9 ,;:!?()]*") {
            prop_assert_eq!(text(&input), input);
        }

        #[test]
        fn argument_is_one_quoted_ascii_line(input in any::<String>()) {
            let output = argument(&input);

            prop_assert!(output.is_ascii());
            prop_assert!(!output.contains('\n'));
            prop_assert!(output.starts_with('"') && output.ends_with('"'));
            prop_assert_eq!(output.matches('"').count(), 2);
        }
    }
}
