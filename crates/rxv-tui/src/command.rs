//! Canonical names for actions available in the command palette.

use rxv_core::{ArxivId, Query, SearchOptions, validate_category};

use crate::input::Action;

#[derive(Clone, Copy)]
pub(crate) enum Command {
    Run(Action),
    Search,
    Feed,
    View,
}

const COMMANDS: &[(&str, Command, &str)] = &[
    ("search", Command::Search, "Search arXiv for papers"),
    (
        "feed",
        Command::Feed,
        "Show a category’s latest announcements",
    ),
    ("view", Command::View, "Look up papers by ID or URL"),
    (
        "filter",
        Command::Run(Action::StartFilter),
        "Filter the current list by title",
    ),
    (
        "copy-id",
        Command::Run(Action::CopyId),
        "Copy the paper’s arXiv ID",
    ),
    (
        "copy-bibtex",
        Command::Run(Action::CopyBibtex),
        "Copy the paper’s BibTeX entry",
    ),
    (
        "open-web",
        Command::Run(Action::OpenWeb),
        "Open the abstract page in your browser",
    ),
    (
        "download-pdf",
        Command::Run(Action::Download),
        "Save the selected PDF to the current directory",
    ),
    (
        "redownload-pdf",
        Command::Run(Action::Redownload),
        "Replace an existing PDF or retry a failed download",
    ),
    (
        "next-tab",
        Command::Run(Action::NextTab),
        "Switch to the next announcement tab",
    ),
    (
        "next-row",
        Command::Run(Action::NextRow),
        "Move to the next paper, wrapping at the end",
    ),
    (
        "previous-row",
        Command::Run(Action::PreviousRow),
        "Move to the previous paper, wrapping at the start",
    ),
    (
        "first-row",
        Command::Run(Action::FirstRow),
        "Jump to the first paper",
    ),
    (
        "last-row",
        Command::Run(Action::LastRow),
        "Jump to the last paper",
    ),
    (
        "select-down",
        Command::Run(Action::Down),
        "Move down one paper",
    ),
    ("select-up", Command::Run(Action::Up), "Move up one paper"),
    (
        "scroll-down",
        Command::Run(Action::HalfPageDown),
        "Scroll the abstract down half a page",
    ),
    (
        "scroll-up",
        Command::Run(Action::HalfPageUp),
        "Scroll the abstract up half a page",
    ),
    ("quit", Command::Run(Action::Quit), "Exit the browser"),
];

impl Command {
    pub(crate) fn arguments(self) -> &'static str {
        match self {
            Self::Run(_) => "",
            Self::Search => " <query>",
            Self::Feed => " <category>",
            Self::View => " <id>...",
        }
    }
}

/// Suggestions apply to the command name, before any arguments are entered.
pub(crate) fn matches(
    line: &str,
) -> impl Iterator<Item = (&'static str, Command, &'static str)> + '_ {
    let prefix = line.trim_start();
    COMMANDS
        .iter()
        .copied()
        .filter(move |(name, _, _)| name.starts_with(prefix))
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Invocation {
    Action(Action),
    Load(Query),
}

/// Parses a canonical command name and its arguments.
pub(crate) fn parse(line: &str) -> Result<Invocation, String> {
    let line = line.trim();
    let (name, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let rest = rest.trim();
    let Some((_, command, _)) = COMMANDS.iter().find(|(candidate, _, _)| *candidate == name) else {
        return Err(format!("unknown command `{name}`"));
    };
    let usage = || format!("usage: {name}{}", command.arguments());
    let query = match command {
        Command::Run(action) if rest.is_empty() => return Ok(Invocation::Action(*action)),
        Command::Run(_) => return Err(usage()),
        Command::Search if !rest.is_empty() => Query::Search {
            query: rest.into(),
            opts: SearchOptions::default(),
        },
        Command::Search => return Err(usage()),
        Command::Feed => {
            let mut args = rest.split_whitespace();
            let category = args
                .next()
                .filter(|_| args.next().is_none())
                .ok_or_else(usage)?;
            validate_category(category).map_err(|err| err.to_string())?;
            Query::Feed {
                category: category.into(),
            }
        }
        Command::View if rest.is_empty() => return Err(usage()),
        Command::View => Query::Papers(
            rest.split_whitespace()
                .map(|arg| {
                    arg.parse::<ArxivId>()
                        .map_err(|err| format!("{arg}: {err}"))
                })
                .collect::<Result<_, _>>()?,
        ),
    };
    Ok(Invocation::Load(query))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_parse_to_queries() {
        assert_eq!(
            parse("search  cat:cs.LG AND ti:diffusion "),
            Ok(Invocation::Load(Query::Search {
                query: "cat:cs.LG AND ti:diffusion".into(),
                opts: SearchOptions::default(),
            }))
        );
        assert_eq!(
            parse("feed gr-qc"),
            Ok(Invocation::Load(Query::Feed {
                category: "gr-qc".into(),
            }))
        );
        assert_eq!(
            parse("view 2005.12345 arXiv:hep-th/9711200v2"),
            Ok(Invocation::Load(Query::Papers(vec![
                "2005.12345".parse().unwrap(),
                "hep-th/9711200v2".parse().unwrap(),
            ])))
        );
    }

    #[test]
    fn bad_commands_explain_themselves() {
        assert_eq!(parse("search  "), Err("usage: search <query>".into()));
        assert_eq!(parse("feed"), Err("usage: feed <category>".into()));
        assert_eq!(
            parse("feed gr-qc 2026-1-2"),
            Err("usage: feed <category>".into())
        );
        assert_eq!(
            parse("feed gr_qc"),
            Err("expected an arXiv category like cs.LG or hep-th".into())
        );
        assert!(
            parse("view 2005.123")
                .unwrap_err()
                .starts_with("2005.123: ")
        );
        assert_eq!(parse("frob x"), Err("unknown command `frob`".into()));
    }
}
