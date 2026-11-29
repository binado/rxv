use clap::{Parser, Subcommand};

use crate::commands::cite::CiteArgs;
use crate::commands::get::GetArgs;
use crate::commands::search::SearchArgs;
use crate::commands::view::ViewArgs;

/// Fetch papers, sources and metadata from arXiv.
///
/// An ID is a new-style (2005.12345) or old-style (hep-th/9711200) arXiv identifier,
/// optionally versioned (v2) or prefixed with `arXiv:`, or an arxiv.org URL to its
/// abs, pdf, html, src, e-print or format page, with or without `https://`. Unversioned
/// IDs refer to the latest version.
///
/// Data goes to stdout and messages to stderr. Exit codes: 0 ok, 1 error, 2 usage.
#[derive(Debug, Parser)]
#[command(name = "rxv", version, about)]
pub struct Cli {
    #[command(subcommand)]
    pub cmd: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Download a paper's PDF or source.
    Get(GetArgs),
    /// Show a paper's title, authors and abstract.
    View(ViewArgs),
    /// Print a BibTeX entry for a paper.
    ///
    /// The citation key is `arXiv:<versioned ID>`. The year is the first arXiv posting year.
    Cite(CiteArgs),
    /// Search arXiv for papers.
    Search(SearchArgs),
}
