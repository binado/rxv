use std::fmt::Write as _;
use std::io::{self, IsTerminal};

use clap::{Args, value_parser};
use comfy_table::presets::UTF8_FULL_CONDENSED;
use comfy_table::{ColumnConstraint, ContentArrangement, Table};
use rxv_core::{Arxiv, Error, Paper};

use super::write_stdout;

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
    } else if io::stdout().is_terminal() && !papers.is_empty() {
        format!("{}\n", table(&papers))
    } else {
        let mut out = String::new();
        for paper in papers {
            writeln!(out, "{}\t{}", paper.id.as_str(), paper.title)?;
        }
        out
    };
    write_stdout(out)
}

/// Titles wrap to the terminal width. IDs never wrap, so they stay easy to copy.
fn table(papers: &[Paper]) -> Table {
    let mut table = Table::new();
    table
        .load_style(UTF8_FULL_CONDENSED)
        .set_content_arrangement(ContentArrangement::Dynamic)
        .set_header(["ID", "Title"])
        .add_rows(
            papers
                .iter()
                .map(|paper| [paper.id.as_str(), paper.title.as_str()]),
        );
    if let Some(ids) = table.column_mut(0) {
        ids.set_constraint(ColumnConstraint::ContentWidth);
    }
    table
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_tables_wrap_titles_but_not_ids() {
        let paper = Paper {
            id: "hep-th/9711200v3".parse().unwrap(),
            title: "The Large N Limit of Superconformal field theories and supergravity".into(),
            authors: Vec::new(),
            summary: String::new(),
            published: String::new(),
            updated: String::new(),
            primary_category: None,
            categories: Vec::new(),
            comment: None,
            journal_ref: None,
            doi: None,
            abs_url: String::new(),
            pdf_url: String::new(),
        };
        let mut table = table(std::slice::from_ref(&paper));
        table.set_width(40);

        let lines: Vec<_> = table.lines().collect();
        assert!(lines.iter().any(|line| line.contains(paper.id.as_str())));
        assert!(!lines.iter().any(|line| line.contains(&paper.title)));
        assert!(lines.iter().all(|line| line.chars().count() <= 40));
    }
}
