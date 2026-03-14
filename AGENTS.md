# agents.md

Guidance for AI coding agents working in this repository.

## Project overview

- Project: `reviewer`
- Language: Rust
- Type: terminal UI app for Git commit exploration and diff review
- Entry point: `src/main.rs`

## Repository map

- `src/main.rs`: app startup and CLI wiring
- `src/app/`: app state and orchestration
- `src/actions/`: user actions and command handling
- `src/input/`: keyboard/input handling
- `src/model/`: domain and view models
- `src/git/`: Git history/diff access
- `src/ui/`: terminal rendering and syntax highlighting
- `Makefile`: canonical local workflow commands

## Environment assumptions

- Rust stable toolchain
- Running inside or against a local Git repository

## Preferred local commands

Use Make targets when possible:

```bash
make run
make run-release
make build
make build-release
make fmt
make fmt-check
make lint
make test
make check
```

Direct Cargo equivalents:

```bash
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets --all-features
```

## Change guidelines

- Keep changes focused and minimal.
- Preserve keyboard-first UX and terminal performance characteristics.
- Avoid unnecessary architectural churn.
- Follow existing module boundaries and naming patterns.
- Add or adjust tests when behavior changes.

## UX and interaction expectations

Based on README behavior:

- Maintain keybindings and navigation consistency.
- Keep fuzzy search responsive.
- Keep diff expansion/collapse and scrolling behavior stable.
- Prefer non-blocking/lazy approaches for expensive UI work.

## Quality gate before handoff

Run and pass:

1. `make fmt-check`
2. `make lint`
3. `make test`

Or run `make check`.

## Contribution hygiene

- Keep PRs small and explain user-visible impact.
- Include concise test notes.
- For UI changes, include a screenshot or terminal capture.
- Follow `CODE_OF_CONDUCT.md` in all collaboration.

## Bug reproduction standard

When fixing bugs, use the issue template structure from `.github/ISSUE_TEMPLATE/bug_report.md`:

- What happened
- Steps to reproduce
- Expected behavior
- Environment (OS, terminal, reviewer version)

## Non-goals for routine changes

- Do not change licensing or broad project policy unless requested.
- Do not rewrite major subsystems without explicit approval.

