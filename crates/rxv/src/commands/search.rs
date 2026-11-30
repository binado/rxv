use clap::{Args, ValueEnum, value_parser};
use rxv_core::{Arxiv, Error, Query, SearchOptions, SortBy, SortOrder};

use super::interactive::{self, Interactive};
use super::papers::write_papers;

/// Search arXiv for papers.
///
/// Use native arXiv query syntax, such as 'cat:cs.LG AND ti:diffusion':
/// https://info.arxiv.org/help/api/user-manual.html#51-details-of-query-construction
///
/// Text output lists each paper with an ID you can pass to view or get: as a table in a
/// terminal, otherwise as one tab-separated `ID<TAB>title` line per paper.
#[derive(Debug, Args)]
pub struct SearchArgs {
    /// arXiv search expression.
    #[arg(value_parser = non_blank)]
    query: String,

    /// Maximum number of results (1–2000).
    #[arg(long, default_value_t = SearchOptions::DEFAULT_MAX_RESULTS, value_parser = value_parser!(u16).range(1..=i64::from(Arxiv::MAX_SEARCH_RESULTS)))]
    limit: u16,

    /// Rank matches by relevance, first submission, or latest revision.
    #[arg(long, value_enum, default_value = "relevance")]
    sort_by: SearchSort,

    /// Direction of the sort.
    #[arg(long, value_enum, default_value = "desc")]
    sort_order: SearchOrder,

    /// Print an array of paper metadata as JSON.
    #[arg(long)]
    json: bool,

    #[command(flatten)]
    interactive: Interactive,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum SearchSort {
    Relevance,
    Submitted,
    Updated,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum SearchOrder {
    Asc,
    Desc,
}

fn non_blank(query: &str) -> Result<String, Error> {
    if query.trim().is_empty() {
        return Err(Error::BlankQuery);
    }
    Ok(query.to_owned())
}

pub fn run(args: SearchArgs) -> anyhow::Result<()> {
    let opts = SearchOptions {
        max_results: args.limit,
        sort_by: match args.sort_by {
            SearchSort::Relevance => SortBy::Relevance,
            SearchSort::Submitted => SortBy::SubmittedDate,
            SearchSort::Updated => SortBy::LastUpdatedDate,
        },
        sort_order: match args.sort_order {
            SearchOrder::Asc => SortOrder::Ascending,
            SearchOrder::Desc => SortOrder::Descending,
        },
    };
    if args.interactive.requested() {
        return interactive::run(Some(Query::Search {
            query: args.query,
            opts,
        }));
    }
    let papers = crate::service::LocalMetadata.search(&args.query, opts)?;
    write_papers(&papers, args.json)
}
