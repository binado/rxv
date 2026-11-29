use std::fmt::Write as _;

use clap::Args;
use rxv_core::{Arxiv, ArxivId, Paper};

use super::write_stdout;

/// Print a BibTeX entry for a paper.
///
/// The citation key is `arXiv:<versioned ID>`. The year is the first arXiv posting year.
/// TeX in the title is kept, unless its braces are unbalanced.
#[derive(Debug, Args)]
pub struct CiteArgs {
    /// arXiv ID or URL, e.g. `2005.12345`, `hep-th/9711200v2` or `https://arxiv.org/abs/2005.12345`.
    id: ArxivId,
}

pub fn run(args: CiteArgs) -> anyhow::Result<()> {
    let papers = Arxiv::new().papers(&[args.id])?;
    write_stdout(render(&papers[0]))
}

fn render(paper: &Paper) -> String {
    let id = paper.id.as_str();
    let mut out = format!("@misc{{arXiv:{id},\n");
    let mut field = |name: &str, value: &str| {
        writeln!(out, "  {name} = {{{value}}},").unwrap();
    };

    field("title", &format!("{{{}}}", title_tex(&paper.title)));
    let authors: Vec<_> = paper.authors.iter().map(|name| escape_name(name)).collect();
    field("author", &authors.join(" and "));
    if let Some((year, _)) = paper.published.split_once('-') {
        field("year", year);
    }
    field("howpublished", &format!("arXiv:{id}"));
    field("eprint", id);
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

/// arXiv titles are TeX source, so keep commands, math and braces, and escape only what
/// would break outside them. Titles with unbalanced braces are escaped as literal text.
fn title_tex(title: &str) -> String {
    // BibTeX counts every brace; TeX skips escaped ones.
    if !braces_balance(title, true) || !braces_balance(title, false) {
        return escape_text(title);
    }
    let mut out = String::with_capacity(title.len());
    let mut math = false;
    let mut chars = title.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next() {
                Some(next) => out.extend(['\\', next]),
                None => out.push_str(r"{\textbackslash}"),
            },
            '$' if math || has_unescaped_dollar(chars.as_str()) => {
                math = !math;
                out.push('$');
            }
            '{' | '}' => out.push(ch),
            '&' | '_' | '^' | '~' if math => out.push(ch),
            _ => out.push_str(&escape_text(ch.encode_utf8(&mut [0; 4]))),
        }
    }
    out
}

fn braces_balance(text: &str, count_escaped: bool) -> bool {
    let mut depth = 0_usize;
    let mut escaped = false;
    for ch in text.chars() {
        if count_escaped || !escaped {
            match ch {
                '{' => depth += 1,
                '}' => match depth.checked_sub(1) {
                    Some(less) => depth = less,
                    None => return false,
                },
                _ => {}
            }
        }
        escaped = !escaped && ch == '\\';
    }
    depth == 0
}

fn has_unescaped_dollar(text: &str) -> bool {
    let mut escaped = false;
    text.chars().any(|ch| {
        let found = ch == '$' && !escaped;
        escaped = !escaped && ch == '\\';
        found
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_keep_their_tex() {
        for title in [
            r"On the Large $R$-charge Expansion in ${\mathcal N} = 2$ Theories",
            r"$g\to b\bar b$ jets, $x_1^2 & y~z$",
            r#"Schr\"odinger operators and {GANs}"#,
            r"A set $\{x\}$ and \$5 \& more",
        ] {
            assert_eq!(title_tex(title), title);
        }
    }

    #[test]
    fn titles_escape_stray_specials() {
        for (title, expected) in [
            ("R&D at 50% #1", r"R\&D at 50\% \#1"),
            ("a_b^c~d", r"a\_b{\textasciicircum}c{\textasciitilde}d"),
            ("Costs in $", r"Costs in \$"),
            ("$50%$", r"$50\%$"),
            ("ends with \\", r"ends with {\textbackslash}"),
        ] {
            assert_eq!(title_tex(title), expected, "{title}");
        }
    }

    #[test]
    fn titles_with_unbalanced_braces_are_literal() {
        for title in ["a}", "{a", "}{", r"$\{x$", r"\{x}"] {
            assert_eq!(title_tex(title), escape_text(title), "{title}");
        }
        assert_eq!(title_tex("a}"), r"a{\textbraceright}");
    }

    #[test]
    fn the_word_and_is_braced_in_any_case() {
        assert_eq!(escape_name("A And B AND C"), "A {And} B {AND} C");
    }
}
