//! A request for papers or announcements, as `rxv search`, `rxv feed` and `rxv view` make it.

use std::fmt;

use crate::announcement::Announcement;
use crate::client::Arxiv;
use crate::error::Result;
use crate::id::ArxivId;
use crate::paper::Paper;

/// The field arXiv uses to rank search matches before returning results.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortBy {
    #[default]
    Relevance,
    SubmittedDate,
    LastUpdatedDate,
}

impl SortBy {
    pub(crate) fn as_param(self) -> &'static str {
        match self {
            Self::Relevance => "relevance",
            Self::SubmittedDate => "submittedDate",
            Self::LastUpdatedDate => "lastUpdatedDate",
        }
    }
}

/// The direction of the arXiv search sort.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortOrder {
    Ascending,
    #[default]
    Descending,
}

impl SortOrder {
    pub(crate) fn as_param(self) -> &'static str {
        match self {
            Self::Ascending => "ascending",
            Self::Descending => "descending",
        }
    }
}

/// Options for one arXiv search request. Defaults to 50 results by descending relevance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SearchOptions {
    pub max_results: u16,
    pub sort_by: SortBy,
    pub sort_order: SortOrder,
}

impl SearchOptions {
    pub const DEFAULT_MAX_RESULTS: u16 = 50;
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            max_results: Self::DEFAULT_MAX_RESULTS,
            sort_by: SortBy::default(),
            sort_order: SortOrder::default(),
        }
    }
}

/// A list to fetch with [`Arxiv::list`].
///
/// `Display` gives the command form (`search <query>`, `feed <category>`,
/// `view <ids>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Query {
    /// Papers matching a native arXiv query expression.
    Search { query: String, opts: SearchOptions },
    /// The latest announcements in `category`.
    Feed { category: String },
    /// These papers, in order.
    Papers(Vec<ArxivId>),
}

/// The results of a query, in the order returned by arXiv or requested by the caller.
#[derive(Debug)]
pub enum QueryResult {
    Papers(Vec<Paper>),
    Announcements(Vec<Announcement>),
}

impl fmt::Display for Query {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Query::Search { query, .. } => write!(f, "search {query}"),
            Query::Feed { category } => write!(f, "feed {category}"),
            Query::Papers(ids) => {
                f.write_str("view")?;
                ids.iter().try_for_each(|id| write!(f, " {id}"))
            }
        }
    }
}

impl Arxiv {
    /// The results of [`Self::search`], [`Self::announcements`] or [`Self::papers`].
    pub fn list(&self, query: &Query) -> Result<QueryResult> {
        match query {
            Query::Search { query, opts } => self.search(query, *opts).map(QueryResult::Papers),
            Query::Feed { category } => {
                self.announcements(category).map(QueryResult::Announcements)
            }
            Query::Papers(ids) => self.papers(ids).map(QueryResult::Papers),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn displays_as_a_command() {
        let search = Query::Search {
            query: "ti:diffusion".into(),
            opts: SearchOptions::default(),
        };
        assert_eq!(search.to_string(), "search ti:diffusion");
        let feed = Query::Feed {
            category: "gr-qc".into(),
        };
        assert_eq!(feed.to_string(), "feed gr-qc");
        let ids = ["2005.12345", "hep-th/9711200v2"].map(|s| s.parse().unwrap());
        assert_eq!(
            Query::Papers(ids.to_vec()).to_string(),
            "view 2005.12345 hep-th/9711200v2"
        );
    }
}
