use std::fmt::Write as _;
use std::process::Command;

use anyhow::{Context, bail};
use clap::error::ErrorKind;
use clap::{Args, Error};
use rxv_core::{Arxiv, ArxivId, Paper, Query};

use super::write_stdout;

/// Above this many authors, the text view shows the first few and a count.
const MAX_AUTHORS: usize = 10;
const SHOWN_AUTHORS: usize = 3;

/// Show titles, authors and abstracts in input order.
///
/// The text view lists at most 10 authors in full; longer lists show the first three and
/// the count. If any ID is missing, the command fails before printing metadata.
///
/// `--web` opens the abstract page without contacting the API. It uses the command in
/// `$BROWSER` if set, or the platform's default (`open`, `xdg-open` or `start`).
#[derive(Debug, Args)]
pub struct ViewArgs {
    /// arXiv ID or URL, e.g. `2005.12345`, `hep-th/9711200v2` or `https://arxiv.org/abs/2005.12345`.
    #[arg(required = true, value_name = "ID")]
    ids: Vec<ArxivId>,

    /// Print a JSON object for one ID or an array for multiple IDs.
    #[arg(long, conflicts_with = "web")]
    json: bool,

    /// Open the abstract page in a web browser. Requires exactly one ID.
    #[arg(long)]
    web: bool,
}

pub fn run(args: ViewArgs) -> anyhow::Result<()> {
    if args.web {
        let [id] = args.ids.as_slice() else {
            Error::raw(
                ErrorKind::ArgumentConflict,
                "--web requires exactly one ID\n",
            )
            .exit();
        };
        return open(&id.abs_url());
    }
    let papers = Arxiv::new().list(&Query::Papers(args.ids))?;
    let out = if args.json {
        let json = match papers.as_slice() {
            [paper] => serde_json::to_string_pretty(paper)?,
            _ => serde_json::to_string_pretty(&papers)?,
        };
        json + "\n"
    } else {
        papers.iter().map(render).collect::<Vec<_>>().join("\n")
    };
    write_stdout(out)
}

fn render(paper: &Paper) -> String {
    let mut out = format!("{}\n{}\n", paper.title, authors(&paper.authors));
    write!(out, "arXiv:{}", paper.id.as_str()).unwrap();
    if let Some(category) = &paper.primary_category {
        write!(out, " [{category}]").unwrap();
    }
    let (published, updated) = (date(&paper.published), date(&paper.updated));
    write!(out, " {published}").unwrap();
    if updated != published {
        write!(out, ", updated {updated}").unwrap();
    }
    out.push('\n');
    for (label, value) in [
        ("Journal", &paper.journal_ref),
        ("DOI", &paper.doi),
        ("Comments", &paper.comment),
    ] {
        if let Some(value) = value {
            writeln!(out, "{label}: {value}").unwrap();
        }
    }
    writeln!(out, "\n{}", paper.summary).unwrap();
    out
}

fn authors(authors: &[String]) -> String {
    if authors.len() > MAX_AUTHORS {
        format!(
            "{} et al. ({} authors)",
            authors[..SHOWN_AUTHORS].join(", "),
            authors.len()
        )
    } else {
        authors.join(", ")
    }
}

/// The date portion of an arXiv timestamp.
fn date(timestamp: &str) -> &str {
    timestamp.get(..10).unwrap_or(timestamp)
}

fn open(url: &str) -> anyhow::Result<()> {
    let mut command = match std::env::var("BROWSER").ok().filter(|b| !b.is_empty()) {
        Some(browser) => Command::new(browser),
        None if cfg!(target_os = "macos") => Command::new("open"),
        None if cfg!(windows) => {
            let mut command = Command::new("cmd");
            command.args(["/C", "start", ""]);
            command
        }
        None => Command::new("xdg-open"),
    };
    let program = command.get_program().to_string_lossy().into_owned();
    let status = command
        .arg(url)
        .status()
        .with_context(|| format!("running `{program}` to open {url}"))?;
    if !status.success() {
        bail!("`{program}` failed to open {url} ({status})");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_author_lists_are_abridged() {
        let names: Vec<String> = (1..=11).map(|i| format!("A{i}")).collect();
        assert_eq!(authors(&names[..2]), "A1, A2");
        assert_eq!(authors(&names[..10]).matches(", ").count(), 9);
        assert_eq!(authors(&names), "A1, A2, A3 et al. (11 authors)");
    }
}
