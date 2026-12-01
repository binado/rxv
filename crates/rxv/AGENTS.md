# AGENTS.md (rxv CLI)

The CLI: argv parsing, stdout/stderr formatting and exit codes. Keep it thin; logic lives in `rxv-core`. Data goes to stdout, messages to stderr.

Exit codes: 0 ok, 1 error, 2 usage.

## Adding a CLI test

Add offline cases to `tests/cli_offline.rs` and use Insta snapshots for help text and longer diagnostics. Run `mise run snap` to update snapshots and review the diff. Tests that need the mock arXiv server belong in `tests/cli.rs`.
