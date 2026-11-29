use clap::{Args, value_parser};
use rxv_core::{Arxiv, Error, Query};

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
    #[arg(long, default_value_t = Query::DEFAULT_SEARCH_LIMIT, value_parser = value_parser!(u16).range(1..=i64::from(Arxiv::MAX_SEARCH_RESULTS)))]
    limit: u16,

    /// Print an array of paper metadata as JSON.
    #[arg(long)]
    json: bool,

    #[command(flatten)]
    interactive: Interactive,
}

fn non_blank(query: &str) -> Result<String, Error> {
    if query.trim().is_empty() {
        return Err(Error::BlankQuery);
    }
    Ok(query.to_owned())
}

pub fn run(args: SearchArgs) -> anyhow::Result<()> {
    if args.interactive.requested() {
        return interactive::run(Some(Query::Search {
            query: args.query,
            limit: args.limit,
        }));
    }
    let papers = Arxiv::new().search(&args.query, args.limit)?;
    write_papers(&papers, args.json)
}
