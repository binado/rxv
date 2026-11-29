//! Keys to actions, by mode, and `:` commands to queries.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use jiff::civil::Date;
use rxv_core::{ArxivId, Query, validate_category};

/// What keys mean right now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Normal,
    /// Typing the filter, which [`crate::app::App::filter`] holds.
    Filter,
    /// Typing a `:` command.
    Command(String),
    /// Asking whether to quit and cancel downloads.
    ConfirmQuit,
}

/// What the user asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    None,
    Down,
    Up,
    HalfPageDown,
    HalfPageUp,
    StartFilter,
    StartCommand,
    Input(char),
    Backspace,
    Submit,
    Cancel,
    CopyId,
    CopyBibtex,
    OpenWeb,
    Download,
    Redownload,
    Quit,
}

pub fn on_key(mode: &Mode, key: KeyEvent) -> Action {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    match mode {
        Mode::Normal => match key.code {
            KeyCode::Char('c') if ctrl => Action::Quit,
            KeyCode::Char('d') if ctrl => Action::HalfPageDown,
            KeyCode::Char('u') if ctrl => Action::HalfPageUp,
            KeyCode::Char('j') | KeyCode::Down => Action::Down,
            KeyCode::Char('k') | KeyCode::Up => Action::Up,
            KeyCode::Char('/') => Action::StartFilter,
            KeyCode::Char(':') => Action::StartCommand,
            KeyCode::Char('y') => Action::CopyId,
            KeyCode::Char('b') => Action::CopyBibtex,
            KeyCode::Char('w') => Action::OpenWeb,
            KeyCode::Char('p') => Action::Download,
            KeyCode::Char('P') => Action::Redownload,
            KeyCode::Char('q') => Action::Quit,
            _ => Action::None,
        },
        Mode::Filter | Mode::Command(_) => match key.code {
            KeyCode::Char('c') if ctrl => Action::Cancel,
            KeyCode::Char(_) if ctrl => Action::None,
            KeyCode::Char(c) => Action::Input(c),
            KeyCode::Backspace => Action::Backspace,
            KeyCode::Enter => Action::Submit,
            KeyCode::Esc => Action::Cancel,
            KeyCode::Down => Action::Down,
            KeyCode::Up => Action::Up,
            _ => Action::None,
        },
        Mode::ConfirmQuit => match key.code {
            KeyCode::Char('c') if ctrl => Action::Submit,
            KeyCode::Char('y') => Action::Submit,
            _ => Action::Cancel,
        },
    }
}

/// Parses `search <query>`, `feed <category> [YYYY-MM-DD]` or `view <ids>`.
pub fn parse_command(line: &str) -> Result<Query, String> {
    let line = line.trim();
    let (command, rest) = line.split_once(' ').unwrap_or((line, ""));
    let rest = rest.trim();
    let args: Vec<_> = rest.split_whitespace().collect();
    match command {
        "search" if !rest.is_empty() => Ok(Query::Search {
            query: rest.into(),
            limit: Query::DEFAULT_SEARCH_LIMIT,
        }),
        "search" => Err("usage: search <query>".into()),
        "feed" => {
            let (category, date) = match args.as_slice() {
                [category] => (category, None),
                [category, date] => (category, Some(parse_date(date)?)),
                _ => return Err("usage: feed <category> [YYYY-MM-DD]".into()),
            };
            validate_category(category).map_err(|err| err.to_string())?;
            Ok(Query::Feed {
                category: (*category).into(),
                date,
            })
        }
        "view" if args.is_empty() => Err("usage: view <id>...".into()),
        "view" => args
            .iter()
            .map(|arg| {
                arg.parse::<ArxivId>()
                    .map_err(|err| format!("{arg}: {err}"))
            })
            .collect::<Result<_, _>>()
            .map(Query::Papers),
        _ => Err(format!(
            "unknown command `{command}`; try search, feed or view"
        )),
    }
}

fn parse_date(value: &str) -> Result<Date, String> {
    value
        .parse::<Date>()
        .ok()
        .filter(|date| value.len() == 10 && date.to_string() == value)
        .ok_or_else(|| format!("expected a date in YYYY-MM-DD format, not `{value}`"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    #[test]
    fn normal_mode_moves_and_scrolls() {
        let normal = Mode::Normal;
        assert_eq!(on_key(&normal, key(KeyCode::Char('j'))), Action::Down);
        assert_eq!(on_key(&normal, key(KeyCode::Down)), Action::Down);
        assert_eq!(on_key(&normal, key(KeyCode::Char('k'))), Action::Up);
        assert_eq!(on_key(&normal, ctrl('d')), Action::HalfPageDown);
        assert_eq!(on_key(&normal, ctrl('u')), Action::HalfPageUp);
        assert_eq!(on_key(&normal, key(KeyCode::Char('d'))), Action::None);
        assert_eq!(on_key(&normal, key(KeyCode::Char('q'))), Action::Quit);
        assert_eq!(
            on_key(&normal, key(KeyCode::Char('/'))),
            Action::StartFilter
        );
        assert_eq!(
            on_key(&normal, key(KeyCode::Char(':'))),
            Action::StartCommand
        );
        assert_eq!(on_key(&normal, key(KeyCode::Char('y'))), Action::CopyId);
        assert_eq!(on_key(&normal, key(KeyCode::Char('b'))), Action::CopyBibtex);
        assert_eq!(on_key(&normal, key(KeyCode::Char('w'))), Action::OpenWeb);
        assert_eq!(on_key(&normal, key(KeyCode::Char('p'))), Action::Download);
        let shift_p = KeyEvent::new(KeyCode::Char('P'), KeyModifiers::SHIFT);
        assert_eq!(on_key(&normal, shift_p), Action::Redownload);
    }

    #[test]
    fn typing_modes_take_letters() {
        for mode in [Mode::Filter, Mode::Command(String::new())] {
            assert_eq!(on_key(&mode, key(KeyCode::Char('q'))), Action::Input('q'));
            assert_eq!(on_key(&mode, key(KeyCode::Char('j'))), Action::Input('j'));
            assert_eq!(on_key(&mode, key(KeyCode::Enter)), Action::Submit);
            assert_eq!(on_key(&mode, key(KeyCode::Esc)), Action::Cancel);
            assert_eq!(on_key(&mode, ctrl('c')), Action::Cancel);
            assert_eq!(on_key(&mode, key(KeyCode::Backspace)), Action::Backspace);
            assert_eq!(on_key(&mode, key(KeyCode::Down)), Action::Down);
        }
    }

    #[test]
    fn only_y_confirms_quitting() {
        let mode = Mode::ConfirmQuit;
        assert_eq!(on_key(&mode, key(KeyCode::Char('y'))), Action::Submit);
        assert_eq!(on_key(&mode, ctrl('c')), Action::Submit);
        assert_eq!(on_key(&mode, key(KeyCode::Char('n'))), Action::Cancel);
        assert_eq!(on_key(&mode, key(KeyCode::Char('q'))), Action::Cancel);
    }

    #[test]
    fn commands_parse_to_queries() {
        assert_eq!(
            parse_command("search  cat:cs.LG AND ti:diffusion "),
            Ok(Query::Search {
                query: "cat:cs.LG AND ti:diffusion".into(),
                limit: Query::DEFAULT_SEARCH_LIMIT,
            })
        );
        assert_eq!(
            parse_command("feed gr-qc"),
            Ok(Query::Feed {
                category: "gr-qc".into(),
                date: None,
            })
        );
        assert_eq!(
            parse_command("feed gr-qc 2026-01-20"),
            Ok(Query::Feed {
                category: "gr-qc".into(),
                date: Some("2026-01-20".parse().unwrap()),
            })
        );
        assert_eq!(
            parse_command("view 2005.12345 arXiv:hep-th/9711200v2"),
            Ok(Query::Papers(vec![
                "2005.12345".parse().unwrap(),
                "hep-th/9711200v2".parse().unwrap(),
            ]))
        );
    }

    #[test]
    fn bad_commands_explain_themselves() {
        assert_eq!(
            parse_command("search  "),
            Err("usage: search <query>".into())
        );
        assert_eq!(
            parse_command("feed"),
            Err("usage: feed <category> [YYYY-MM-DD]".into())
        );
        assert_eq!(
            parse_command("feed gr-qc 2026-1-2"),
            Err("expected a date in YYYY-MM-DD format, not `2026-1-2`".into())
        );
        assert_eq!(
            parse_command("feed gr_qc"),
            Err("expected an arXiv category like cs.LG or hep-th".into())
        );
        assert!(
            parse_command("view 2005.123")
                .unwrap_err()
                .starts_with("2005.123: ")
        );
        assert_eq!(
            parse_command("frob x"),
            Err("unknown command `frob`; try search, feed or view".into())
        );
    }
}
