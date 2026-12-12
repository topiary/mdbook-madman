# Configuration

Fixture reads `fixture.toml`.

## File format

```toml
# A comment, not a hidden line
verbose = true
```

```rust
# fn main() {
let config = fixture::Config::load()?;
## [derive(Debug)] is shown with one hash
# }
```

> Quoted text is indented.

> [!NOTE]
> Admonitions are labelled and indented.

> [!WARNING]
> They can contain anything:
>
> - such as
> - lists

<div class="warning">

A warning `div`, as written before mdBook supported admonitions.

</div>

<div class="warning">
A compact warning div, whose content is <em>raw</em> HTML.
</div>

## Settings

| Setting   | Default | Description                                                              |
|:----------|:-------:|:-------------------------------------------------------------------------|
| `verbose` | `false` | Whether to say more, in a cell long enough that it has to wrap somewhere |
| `colour`  |         | *Unset*, so no colour                                                    |
