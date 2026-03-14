# Contributing

Thanks for improving reviewer.

## Local checks

```bash
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets --all-features
```

## Workflow

1. Make a focused change.
2. Run checks locally.
3. Open a PR with short context and test notes.

For UI changes, include a screenshot or terminal capture.
