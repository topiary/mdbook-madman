# Usage

## Synopsis

```
fixture [--verbose] <FILE>...
```

## Description

Fixture reads each `FILE` and does *very little with it, **quite** quickly*.
Lines in the Markdown source are
refilled by roff, unless broken explicitly:\
like this.

.This line starts with a full stop and 'this' with an apostrophe.

A backslash \\ and a [relative link](configuration.md), which keeps only
its text. An [absolute link](https://example.com/docs) gets a numbered
note, as does a footnote,[^footnote] while <https://example.com> is shown
as it is. Linking to [the same place](https://example.com/docs) again
reuses its note.
Images, like ![this one](logo.png), are described by their alt text.

### Options

`-q`, `--quiet`
: Say less.
: Or nothing at all.

`--config` *FILE*
: Read configuration from *FILE*.

  A second paragraph, then some code:

  ```
  fixture --config fixture.toml
  ```

`-v`
`--verbose`
: A term spread over two source lines.

### Lists

- `--verbose`: say more
- `--help`: show help
  1. nested and ordered
  2. lists

     with a second paragraph

* [x] a finished task
* [ ] an unfinished task

#### Exit status

Zero on success.

[^footnote]: Footnotes can contain [links](https://example.com/a/rather/long/path/that/will/not/fit/on/one/line) too.
