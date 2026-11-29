use std::fmt::Write as _;

use clap::Args;
use rxv_core::{Arxiv, ArxivId, Paper};

use super::write_stdout;

#[derive(Debug, Args)]
pub struct CiteArgs {
    /// arXiv ID or URL, e.g. `2005.12345`, `hep-th/9711200v2` or `https://arxiv.org/abs/2005.12345`.
    id: ArxivId,
}

pub fn run(args: CiteArgs) -> anyhow::Result<()> {
    let paper = Arxiv::new().paper(&args.id)?;
    write_stdout(render(&paper))
}

fn render(paper: &Paper) -> String {
    let mut out = format!("@misc{{arXiv:{},\n", paper.id);
    let mut field = |name: &str, value: &str| {
        writeln!(out, "  {name} = {{{value}}},").unwrap();
    };

    field("title", &format!("{{{}}}", escape_text(&paper.title)));
    if !paper.authors.is_empty() {
        let authors: Vec<_> = paper.authors.iter().map(|name| escape_name(name)).collect();
        field("author", &authors.join(" and "));
    }
    if let Some((year, _)) = paper.published.split_once('-') {
        field("year", year);
    }
    field("howpublished", &format!("arXiv:{}", paper.id));
    field("eprint", &paper.id);
    field("archivePrefix", "arXiv");
    if let Some(category) = &paper.primary_category {
        field("primaryClass", category);
    }
    if let Some(doi) = &paper.doi {
        field("doi", doi);
    }
    field("url", &paper.abs_url);
    out.push_str("}\n");
    out
}

fn escape_name(name: &str) -> String {
    name.split_whitespace()
        .map(|word| {
            if word.eq_ignore_ascii_case("and") {
                format!("{{{word}}}")
            } else {
                escape_text(word)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Encode literal TeX special characters while keeping BibTeX's braces balanced.
fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        let replacement = match ch {
            '\\' => r"{\textbackslash}",
            '{' => r"{\textbraceleft}",
            '}' => r"{\textbraceright}",
            '~' => r"{\textasciitilde}",
            '^' => r"{\textasciicircum}",
            '&' => r"\&",
            '%' => r"\%",
            '$' => r"\$",
            '#' => r"\#",
            '_' => r"\_",
            _ => {
                out.push(ch);
                continue;
            }
        };
        out.push_str(replacement);
    }
    out
}
