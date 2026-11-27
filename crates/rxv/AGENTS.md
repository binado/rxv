# AGENTS.md (rxv CLI)

The CLI: argv parsing, stdout/stderr formatting and exit codes. Keep it thin; logic lives in `rxv-core`. Data goes to stdout, messages to stderr.

Exit codes: 0 ok, 1 error, 2 usage.

## Adding a CLI test

Prefer a Markdown fixture in `resources/mdtest/*.md` (run by `tests/mdtest.rs`; format in [`crates/mdtest/README.md`](../mdtest/README.md)). Write the console block, run `mise run bless`, review the diff. Tests that need the mock arXiv server stay in `tests/cli.rs`.
