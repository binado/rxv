use std::path::PathBuf;

use crate::id::ArxivId;

pub type Result<T> = std::result::Result<T, Error>;

/// Each variant's `Display` leaves out its [source](std::error::Error::source), so print the
/// whole chain to show the cause.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error(
        "expected an arXiv ID like 2005.12345 or hep-th/9711200v2, optionally after arXiv:, or an arxiv.org URL like arxiv.org/abs/2005.12345"
    )]
    InvalidId,
    #[error("arXiv has no paper {0}")]
    NotFound(ArxivId),
    #[error("the search query is blank")]
    BlankQuery,
    #[error("expected an arXiv category like cs.LG or hep-th")]
    InvalidCategory,
    #[error("the search limit must be from 1 to {max}, not {0}", max = crate::Arxiv::MAX_SEARCH_RESULTS)]
    SearchLimit(u16),
    #[error("too many paper IDs for one upstream request: {0}")]
    PaperBatchLimit(usize),
    #[error("arXiv has no source for {0}")]
    NoSource(ArxivId),
    #[error("arXiv answered with HTTP {0}")]
    Http(u16),
    #[error("arXiv API error: {0}")]
    Api(String),
    #[error("network error")]
    Network(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error("invalid response from the arXiv API")]
    Feed(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error("{} already exists", .0.display())]
    Exists(PathBuf),
    #[error("the download was cancelled")]
    Cancelled,
    #[error("{action} {}", path.display())]
    Io {
        action: &'static str,
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}
