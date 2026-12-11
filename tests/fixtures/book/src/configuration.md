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
> Admonitions are indented too.

## Settings

| Setting   | Default | Description                                                              |
|:----------|:-------:|:-------------------------------------------------------------------------|
| `verbose` | `false` | Whether to say more, in a cell long enough that it has to wrap somewhere |
| `colour`  |         | *Unset*, so no colour                                                    |
