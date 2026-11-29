use std::fmt::Write as _;

use clap::{Args, value_parser};
use rxv_core::{Arxiv, Error};

use super::write_stdout;

/// Search arXiv for papers.
///
/// Use native arXiv query syntax, such as 'cat:cs.LG AND ti:diffusion':
/// https://info.arxiv.org/help/api/user-manual.html#51-details-of-query-construction
///
/// Text output shows one paper per line with an ID you can pass to view or get.
#[derive(Debug, Args)]
pub struct SearchArgs {
    /// arXiv search expression.
    #[arg(value_parser = non_blank)]
    query: String,

    /// Maximum number of results (1–2000).
    #[arg(long, default_value_t = 10, value_parser = value_parser!(u16).range(1..=i64::from(Arxiv::MAX_SEARCH_RESULTS)))]
    limit: u16,

    /// Print an array of paper metadata as JSON.
    #[arg(long)]
    json: bool,
}

fn non_blank(query: &str) -> Result<String, Error> {
    if query.trim().is_empty() {
        return Err(Error::BlankQuery);
    }
    Ok(query.to_owned())
}

pub fn run(args: SearchArgs) -> anyhow::Result<()> {
    let papers = Arxiv::new().search(&args.query, args.limit)?;
    let out = if args.json {
        serde_json::to_string_pretty(&papers)? + "\n"
    } else {
        let mut out = String::new();
        for paper in papers {
            writeln!(out, "{}\t{}", paper.id, paper.title)?;
        }
        out
    };
    write_stdout(out)
}
