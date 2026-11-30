use std::io::{self, IsTerminal};

use anyhow::bail;
use clap::Args;
use rxv_core::Query;

/// The `-i` flag shared by commands that list papers.
#[derive(Debug, Args)]
pub struct Interactive {
    /// Browse the results in the interactive TUI.
    #[arg(short, long, conflicts_with = "json")]
    interactive: bool,
}

impl Interactive {
    pub fn requested(&self) -> bool {
        self.interactive
    }
}

/// Whether stdin and stdout are both a terminal, as the TUI needs.
pub fn is_terminal() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

/// Opens the TUI, on `query` if given.
pub fn run(query: Option<Query>) -> anyhow::Result<()> {
    if !is_terminal() {
        bail!("the interactive browser needs a terminal");
    }
    tui(query)
}

#[cfg(feature = "tui")]
fn tui(query: Option<Query>) -> anyhow::Result<()> {
    let client = crate::service::LocalMetadata;
    rxv_tui::run_with_metadata(query, move |query| client.list(query))
}

#[cfg(not(feature = "tui"))]
fn tui(_: Option<Query>) -> anyhow::Result<()> {
    bail!("rxv was built without the TUI")
}
