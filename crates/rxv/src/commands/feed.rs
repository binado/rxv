use clap::Args;
use jiff::civil::Date;
use rxv_core::{Arxiv, Error, Query, validate_category};

use super::interactive::{self, Interactive};
use super::papers::write_papers;

/// List papers first submitted to an arXiv category on a UTC date.
///
/// Results include papers indexed so far, newest first. Text output is a table
/// in a terminal or tab-separated ID and title when piped.
#[derive(Debug, Args)]
pub struct FeedArgs {
    /// arXiv category code, such as cs.LG or hep-th.
    #[arg(value_parser = parse_category)]
    category: String,

    /// UTC submission date (YYYY-MM-DD). Defaults to today.
    #[arg(long, value_parser = parse_date)]
    date: Option<Date>,

    /// Print an array of paper metadata as JSON.
    #[arg(long)]
    json: bool,

    #[command(flatten)]
    interactive: Interactive,
}

fn parse_category(value: &str) -> Result<String, Error> {
    validate_category(value)?;
    Ok(value.to_owned())
}

fn parse_date(value: &str) -> Result<Date, &'static str> {
    value
        .parse::<Date>()
        .ok()
        .filter(|date| value.len() == 10 && date.to_string() == value)
        .ok_or("expected a date in YYYY-MM-DD format")
}

pub fn run(args: FeedArgs) -> anyhow::Result<()> {
    let query = Query::Feed {
        category: args.category,
        date: args.date,
    };
    if args.interactive.requested() {
        return interactive::run(Some(query));
    }
    let papers = Arxiv::new().list(&query)?;
    write_papers(&papers, args.json)
}
