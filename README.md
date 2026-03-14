# reviewer

Explore project history with the speed of light.

`reviewer` is a fast, keyboard-first terminal app for commit review and history navigation.

## What it does

- Navigate commits in a clean table view
- Fuzzy-search history instantly
- Filter by author, date, and path
- Review diffs with sticky file context and folded unchanged blocks
- Keep terminal workflows fast with lazy loading and lazy syntax highlighting

## Install

Requirements:
- Rust stable
- Local Git repository

Build and run:

```bash
cargo build --release
./target/release/reviewer --repo .
```

Or with `make`:

```bash
make run
make check
make build-release
```

## Keybindings

- `1`/`2`/`3`/`4`: switch `Review` / `History` / `Contributors` / `Health` page
- `[` / `]`: previous/next page
- `j` / `Down`: move selection down (`expanded`: scroll diff)
- `k` / `Up`: move selection up (`expanded`: scroll diff)
- Type to fuzzy-search (`message`, `hash`, `author`)
- `b`: open branch switcher
- `r`: in branch switcher, toggle remote branches
- `f`: open filter bar (`author`, `since`, `until`, `path`, `query`)
- `Enter` / `Tab`: expand or collapse commit view
- `m`: toggle diff mode (`unified` / `raw`)
- `PgUp` / `PgDn`: scroll diff pane
- `Ctrl+u` / `Ctrl+d`: scroll diff pane up/down
- `c` / `y`: copy commit hash
- `?`: help
- `q`: quit

## CLI

```bash
reviewer
reviewer --repo /path/to/repo
reviewer --branch main
reviewer --since 30d
reviewer --author alice
reviewer --path src
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).
