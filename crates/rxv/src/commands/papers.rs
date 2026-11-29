use std::fmt::Write as _;
use std::io::{self, IsTerminal};

use comfy_table::presets::UTF8_FULL_CONDENSED;
use comfy_table::{ColumnConstraint, ContentArrangement, Table};
use rxv_core::Paper;

use super::write_stdout;

pub(super) fn write_papers(papers: &[Paper], json: bool) -> anyhow::Result<()> {
    write_list(papers, json, ["ID", "Title"], |paper| {
        [paper.id.as_str(), &paper.title]
    })
}

pub(super) fn write_list<T: serde::Serialize, const N: usize>(
    entries: &[T],
    json: bool,
    header: [&str; N],
    row: impl Fn(&T) -> [&str; N],
) -> anyhow::Result<()> {
    let out = if json {
        serde_json::to_string_pretty(entries)? + "\n"
    } else if io::stdout().is_terminal() && !entries.is_empty() {
        format!("{}\n", table(header, entries.iter().map(row)))
    } else {
        let mut out = String::new();
        for entry in entries {
            writeln!(out, "{}", row(entry).join("\t"))?;
        }
        out
    };
    write_stdout(out)
}

/// Titles wrap to the terminal width. IDs never wrap, so they stay easy to copy.
fn table<'a, const N: usize>(header: [&str; N], rows: impl Iterator<Item = [&'a str; N]>) -> Table {
    let mut table = Table::new();
    table
        .load_style(UTF8_FULL_CONDENSED)
        .set_content_arrangement(ContentArrangement::Dynamic)
        .set_header(header)
        .add_rows(rows);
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
            published: "2026-01-20T00:00:00Z[+00:00]".parse().unwrap(),
            updated: "2026-01-20T00:00:00Z[+00:00]".parse().unwrap(),
            primary_category: None,
            categories: Vec::new(),
            comment: None,
            journal_ref: None,
            doi: None,
            abs_url: String::new(),
            pdf_url: String::new(),
        };
        let mut table = table(
            ["ID", "Title"],
            std::iter::once([paper.id.as_str(), &paper.title]),
        );
        table.set_width(40);

        let lines: Vec<_> = table.lines().collect();
        assert!(lines.iter().any(|line| line.contains(paper.id.as_str())));
        assert!(!lines.iter().any(|line| line.contains(&paper.title)));
        assert!(lines.iter().all(|line| line.chars().count() <= 40));
    }
}
