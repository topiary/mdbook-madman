# `mdbook-madman`

An [mdBook](https://rust-lang.github.io/mdBook/) renderer that turns a
book, or parts of it, into manpages.

It's written for mdBook 0.5 and produces `man(7)` roff, with `tbl` for
tables, for display by [groff](https://www.gnu.org/software/groff/) or
[mandoc](https://mandoc.bsd.lv/).

## Installation

From [crates.io](https://crates.io/crates/mdbook-madman), with Cargo:

```console
cargo install mdbook-madman
```

Or with Nix:

```console
nix profile install github:topiary/mdbook-madman
```

mdBook finds the renderer by its name, `mdbook-madman`, on your `PATH`.
The Nix package also includes a manpage, `mdbook-madman(1)`, rendered from
this README by `mdbook-madman` itself.

## Usage

Add an output table to your `book.toml`:

```toml
[output.madman]
```

Running `mdbook build` then renders the whole book as a single manpage in
section 7, named after the book's title. The output is written to
`book/madman/`, or directly to the build directory if `madman` is the
book's only output. To view it:

```console
man -l book/madman/my-book.7
```

## Configuration

### General settings

| Key               | Default | Description                                                      |
|:------------------|:--------|:-----------------------------------------------------------------|
| `manual`          | (none)  | The name of the manual, shown in the centre of each page header  |
| `source`          | (none)  | The source of the pages (e.g., a project and its version), shown in the left of each page footer |
| `describe-images` | `true`  | Whether images are described by their alt text, or omitted       |
| `page`            | (none)  | The pages to render; see below                                   |

### Pages

Each page is an entry in the `output.madman.page` array:

```toml
[[output.madman.page]]
name = "topiary"
section = 1
description = "universal code formatter"
content = ["cli/usage.md", "cli/configuration.md"]
```

| Key           | Description                                                                 |
|:--------------|:----------------------------------------------------------------------------|
| `name`        | The page's name, which is also its filename (with the section as its extension) |
| `section`     | The manual section: a digit, optionally followed by letters (e.g., `1` or `3p`) |
| `description` | A short description, for the `NAME` section that `apropos` and `whatis` index |
| `content`     | What the page contains, in order; omit it to use the whole book             |

The `NAME` section is always generated from the page's name and
description.

### Content

Each entry in `content` refers to a chapter by its path, as it appears in
`SUMMARY.md`. A path may be followed by `#` and a heading's id, to select
that heading and everything beneath it; the ids are those that mdBook
gives the headings in the HTML book.

An entry is either *bare* or *explicit*:

```toml
content = [
  # Explicit: the section's heading is given
  { heading = "SYNOPSIS", source = "cli/usage.md#synopsis" },
  { heading = "DESCRIPTION", source = ["introduction.md", "cli/usage.md#description"] },

  # Bare: the section's heading comes from the chapter
  "cli/configuration.md",
]
```

An entry in table form may also set `subsections = false`, to include
only the introduction of each source: its title, if it has one, and what
precedes its first subheading. A table without a `heading` is a bare
entry, with a single source:

```toml
content = [
  { heading = "DESCRIPTION", source = "introduction.md", subsections = false },
  { source = "cli/usage.md#exit-status", subsections = false },
]
```

How a chapter's headings map onto the manpage depends on whether it has a
*title*: a heading that comes first and is the only one at its level, as
in a conventional chapter, or in any selected fragment.

* A bare entry becomes a section headed by the chapter's title or, if it
  doesn't have one, by its name in `SUMMARY.md`.
* An explicit entry becomes a section with the given heading, which
  replaces the titles of its sources.

In both cases, the chapter's top-level headings (below its title, if it
has one) become subsections and anything deeper becomes a bold lead-in
paragraph, as `man(7)` only has two levels of heading.

## Markdown

Markdown is parsed exactly as mdBook does, honouring the
`smart-punctuation`, `definition-lists` and `admonitions` options under
`[output.html]`, so that a chapter means the same in both. Lines that
mdBook hides in code blocks, per Rust's convention or
`[output.html.code.hidelines]`, are omitted.

| Markdown                       | Manpage                                                          |
|:-------------------------------|:-----------------------------------------------------------------|
| Emphasis, strong and code      | Italic, bold and bold                                            |
| Lists and task lists           | Indented paragraphs, with bullets, numbers or `[x]` and `[ ]`    |
| Definition lists               | Tagged paragraphs, conventionally used for options               |
| Code blocks                    | Indented examples                                                |
| Block quotes                   | Indented blocks                                                  |
| Admonitions                    | Indented blocks, labelled with their kind (e.g., "Warning")      |
| `<div class="warning">`        | Warning admonitions, as styled by mdBook                         |
| Tables                         | Tables, with long columns wrapping to fit the terminal           |
| Links to other chapters        | Their text                                                       |
| Links to absolute URLs         | Their text and a numbered reference to a note with the URL       |
| Autolinks                      | Their URL                                                        |
| Footnotes                      | Numbered references to notes                                     |
| Images                         | `[image: <alt text>]`, unless `describe-images` is `false`       |
| Strikethrough                  | Plain text                                                       |
| Horizontal rules and raw HTML  | Omitted                                                          |

Notes are listed under `NOTES`: in a section of that name, if a page has
one, or otherwise in one added to its end. They're numbered in the order
they're first referred to on the page.

Pages are dated by the `SOURCE_DATE_EPOCH` environment variable, if it's
set, for [reproducible builds](https://reproducible-builds.org/docs/source-date-epoch/),
or otherwise by the current date.

## Limitations

* Output is 7-bit ASCII, so characters outside it are written as roff
  escapes. These are rendered correctly, but make the roff harder to read.
* Every hyphen-minus is written as `\-`, so that command line options can
  be copied from the rendered page. In prose, this can render a hyphenated
  word with a minus sign.
* Wrapped table columns are filled from the left, whatever their
  alignment in the Markdown.
* The text of a compact warning `div` (without blank lines around its
  content) is treated as raw text, with tags removed but HTML entities
  left as they are.
* Heading ids don't account for footnote references within headings, nor
  for headings within footnotes, which mdBook handles specially.

## Migrating from `mdbook-man` and `mdbook-manmunge`

`mdbook-madman` replaces both
[`mdbook-man`](https://github.com/vv9k/mdbook-man), which doesn't support
mdBook 0.5, and the `mdbook-manmunge` pre- and post-processor that was
written to work around it.

1. Remove the `[preprocessor.manmunge]` and `[output.man]` tables from
   your `book.toml`, along with any post-processing step.
2. Add an `[output.madman]` table. The section number and manual name
   that `mdbook-manmunge` patched into the title line are now the
   `section` of a page and `manual`.
3. If you kept a separate book, with its own `SUMMARY.md`, just to choose
   which chapters to include, you can render pages from the main book
   instead and list those chapters as a page's `content`.

Tables, lists and definition lists no longer need to be rendered as
preformatted text.

## Development

The Nix flake provides a development shell, with the tools for building
and testing, and mdBook, groff and mandoc for trying the output:

```console
nix develop
```

`nix flake check` builds the renderer, runs Clippy, rustfmt and the tests,
and renders the fixture book in `tests/fixtures/book` with mdBook,
checking every page with mandoc and groff. Snapshot tests use
[insta](https://insta.rs/); review changes to them with
`cargo insta review`.

## Licence

[MIT](LICENSE)
