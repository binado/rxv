use clap::{Parser, Subcommand};

use crate::commands::cite::CiteArgs;
use crate::commands::feed::FeedArgs;
use crate::commands::get::GetArgs;
use crate::commands::search::SearchArgs;
use crate::commands::view::ViewArgs;
use crate::service::{ServeArgs, ServerCommand};

/// Fetch papers, sources and metadata from arXiv.
///
/// An ID is a new-style (2005.12345) or old-style (hep-th/9711200) arXiv identifier,
/// optionally versioned (v2) or prefixed with `arXiv:`, or an arxiv.org URL to its
/// abs, pdf, html, src, e-print or format page, with or without `https://`. Unversioned
/// IDs refer to the latest version.
///
/// Without a command, rxv opens an interactive browser; `search`, `feed` and `view` open
/// it on their results with `-i`.
///
/// Data goes to stdout and messages to stderr. Exit codes: 0 ok, 1 error, 2 usage.
#[derive(Debug, Parser)]
#[command(name = "rxv", version, about)]
pub struct Cli {
    #[command(subcommand)]
    pub cmd: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    Get(GetArgs),
    View(ViewArgs),
    Cite(CiteArgs),
    Search(SearchArgs),
    Feed(FeedArgs),
    Serve(ServeArgs),
    /// Manage the local metadata server.
    #[command(subcommand)]
    Server(ServerCommand),
}
