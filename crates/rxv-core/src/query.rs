//! A request for a list of papers, as `rxv search`, `rxv feed` and `rxv view` make it.

use std::fmt;

use jiff::civil::Date;

use crate::client::Arxiv;
use crate::error::Result;
use crate::id::ArxivId;
use crate::paper::Paper;

/// A list of papers to fetch with [`Arxiv::list`].
///
/// `Display` gives the command form (`search <query>`, `feed <category> [date]`,
/// `view <ids>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Query {
    /// Up to `limit` papers matching a native arXiv query expression.
    Search { query: String, limit: u16 },
    /// Papers first submitted in `category` on `date`, or today in UTC.
    Feed {
        category: String,
        date: Option<Date>,
    },
    /// These papers, in order.
    Papers(Vec<ArxivId>),
}

impl Query {
    /// The result limit for a search when none is given.
    pub const DEFAULT_SEARCH_LIMIT: u16 = 10;
}

impl fmt::Display for Query {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Query::Search { query, .. } => write!(f, "search {query}"),
            Query::Feed { category, date } => {
                write!(f, "feed {category}")?;
                match date {
                    Some(date) => write!(f, " {date}"),
                    None => Ok(()),
                }
            }
            Query::Papers(ids) => {
                f.write_str("view")?;
                ids.iter().try_for_each(|id| write!(f, " {id}"))
            }
        }
    }
}

impl Arxiv {
    /// The papers `query` names: see [`Self::search`], [`Self::feed`] and [`Self::papers`].
    pub fn list(&self, query: &Query) -> Result<Vec<Paper>> {
        match query {
            Query::Search { query, limit } => self.search(query, *limit),
            Query::Feed { category, date } => self.feed(category, *date),
            Query::Papers(ids) => self.papers(ids),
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
            limit: 10,
        };
        assert_eq!(search.to_string(), "search ti:diffusion");
        let feed = Query::Feed {
            category: "gr-qc".into(),
            date: None,
        };
        assert_eq!(feed.to_string(), "feed gr-qc");
        let dated = Query::Feed {
            category: "gr-qc".into(),
            date: Some("2026-01-20".parse().unwrap()),
        };
        assert_eq!(dated.to_string(), "feed gr-qc 2026-01-20");
        let ids = ["2005.12345", "hep-th/9711200v2"].map(|s| s.parse().unwrap());
        assert_eq!(
            Query::Papers(ids.to_vec()).to_string(),
            "view 2005.12345 hep-th/9711200v2"
        );
    }
}
