# AGENTS.md

Repo-wide guidance for AI agents. Crate-specific rules live in `crates/<crate>/AGENTS.md`.

- Commits must follow Conventional Commits.
- Keep `README.md` examples and tables in sync with CLI changes. Keep the README and comments concise: detail belongs in `--help`, rustdoc and tests.
- Don't use code comments to enforce invariance or patterns. Those should be manifested in the code design.
- Downloads are saved byte for byte as arXiv serves them, through a temporary file, and never overwrite without `--force`.

## Commands

MSRV is Rust 1.88.

```bash
mise run ci                                # format-check + lint + test + build + doc
mise run bless                             # rewrite expected output in Markdown fixtures (MDTEST_UPDATE=1)
mise run snap                              # rewrite rxv-tui insta snapshots (INSTA_UPDATE=always)
cargo test --workspace --all-features -- --ignored   # live arXiv tests (network)
```

## Crates

- `crates/rxv-core/`: arXiv identifiers, the metadata API client, downloads. No `clap`.
- `crates/rxv/`: The CLI (package and binary `rxv`). Thin.
- `crates/rxv-tui/`: The interactive browser behind plain `rxv` and `-i` (the `tui` feature of `rxv`).
- `crates/mdtest/`: Markdown fixture harness (`rxv-mdtest`, dev-only, not published).
