use std::path::PathBuf;
use std::time::Duration;

use crate::artifact::Artifact;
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
    #[error(
        "arXiv asked to slow down with HTTP {status}{}",
        retry_after.map(|delay| format!("; retry after {} seconds", delay.as_secs())).unwrap_or_default()
    )]
    Throttled {
        status: u16,
        retry_after: Option<Duration>,
    },
    #[error("the response exceeds the limit of {0} bytes")]
    TooLarge(usize),
    #[error(
        "arXiv answered with something other than {} (content type: {})",
        artifact.description(),
        content_type.as_deref().unwrap_or("not given")
    )]
    UnexpectedContent {
        artifact: Artifact,
        content_type: Option<String>,
    },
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

/// The category of an [`Error`], for callers that respond by category, such as a server
/// choosing a status. Unlike [`Error`], it is exhaustive, so a new category breaks the
/// build of a caller until it is handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The caller asked for something malformed or out of range.
    InvalidInput,
    PaperNotFound,
    SourceNotFound,
    /// arXiv asked the caller to slow down.
    Throttled,
    TooLarge,
    UnexpectedContent,
    /// Reaching arXiv or reading its answer failed.
    Upstream,
    /// Something went wrong on this machine, or the caller cancelled.
    Local,
}

impl Error {
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::InvalidId
            | Self::BlankQuery
            | Self::InvalidCategory
            | Self::SearchLimit(_)
            | Self::PaperBatchLimit(_) => ErrorKind::InvalidInput,
            Self::NotFound(_) => ErrorKind::PaperNotFound,
            Self::NoSource(_) => ErrorKind::SourceNotFound,
            Self::Throttled { .. } => ErrorKind::Throttled,
            Self::TooLarge(_) => ErrorKind::TooLarge,
            Self::UnexpectedContent { .. } => ErrorKind::UnexpectedContent,
            Self::Http(_) | Self::Api(_) | Self::Network(_) | Self::Feed(_) => ErrorKind::Upstream,
            Self::Exists(_) | Self::Cancelled | Self::Io { .. } => ErrorKind::Local,
        }
    }
}
