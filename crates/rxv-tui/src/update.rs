//! State changes: a message in, effects out.

use std::error::Error as _;
use std::path::PathBuf;

use crossterm::event::KeyEvent;
use ratatui::layout::Rect;
use rxv_core::{ArxivId, Error, Overwrite, Query, QueryResult};

use crate::app::{App, DownloadState, Status};
use crate::command::{self, Invocation};
use crate::effect::Effect;
use crate::input::{Action, Mode, on_key};
use crate::view;

/// Something that happened: a key, or a reply from a worker.
#[derive(Debug)]
pub enum Msg {
    Key(KeyEvent),
    Resize(u16, u16),
    /// Show the results for `query`.
    Load(Query),
    /// The reply to [`Effect::Fetch`] number `seq`.
    Listed {
        seq: u64,
        result: anyhow::Result<QueryResult>,
    },
    /// The reply to [`Effect::FetchBibtex`].
    Bibtex {
        id: ArxivId,
        result: rxv_core::Result<String>,
    },
    /// News from the download queue.
    Download {
        id: ArxivId,
        event: DownloadEvent,
    },
    /// An effect went wrong.
    Failed(String),
    /// A termination signal: quit now, cancelling downloads.
    Terminate,
}

/// A step in one download.
#[derive(Debug)]
pub enum DownloadEvent {
    Started,
    Progress {
        received: u64,
        total: Option<u64>,
    },
    /// arXiv was busy; the job waits at the front of the queue.
    Requeued,
    Finished(rxv_core::Result<PathBuf>),
}

pub fn update(app: &mut App, msg: Msg) -> Vec<Effect> {
    match msg {
        Msg::Key(key) => {
            app.status = None;
            let pending_g = std::mem::take(&mut app.pending_g);
            let action = match on_key(&app.mode, key) {
                Action::GPrefix if pending_g => Action::FirstRow,
                action => action,
            };
            act(app, action)
        }
        Msg::Resize(width, height) => {
            app.area = Rect::new(0, 0, width, height);
            app.scroll_into_view();
            app.scroll_detail(0);
            Vec::new()
        }
        Msg::Load(query) => load(app, query),
        Msg::Listed { seq, result } => {
            if seq != app.latest_request {
                return Vec::new();
            }
            app.loading = false;
            match result {
                Ok(results) => {
                    app.set_results(results);
                    let (singular, plural) = if app.shows_announcements() {
                        ("announcement", "announcements")
                    } else {
                        ("paper", "papers")
                    };
                    let count = app.result_count();
                    let noun = if count == 1 { singular } else { plural };
                    app.status = Some(Status::Info(format!("{count} {noun}")));
                }
                Err(err) => app.status = Some(Status::Error(format!("{err:#}"))),
            }
            Vec::new()
        }
        Msg::Bibtex { id, result } => match result {
            Ok(entry) => {
                app.bibtex.insert(id.clone(), entry.clone());
                copy(app, entry, format!("BibTeX for {id}"))
            }
            Err(err) => {
                app.status = Some(Status::Error(describe(&err)));
                Vec::new()
            }
        },
        Msg::Download { id, event } => {
            let state = match event {
                DownloadEvent::Started => DownloadState::Running {
                    received: 0,
                    total: None,
                },
                DownloadEvent::Progress { received, total } => {
                    DownloadState::Running { received, total }
                }
                DownloadEvent::Requeued => {
                    app.status = Some(Status::Info(
                        "arXiv is busy; downloads resume in a minute".into(),
                    ));
                    DownloadState::Queued
                }
                DownloadEvent::Finished(Ok(path)) => {
                    app.status = Some(Status::Info(format!("saved {}", path.display())));
                    DownloadState::Done(path)
                }
                DownloadEvent::Finished(Err(Error::Exists(path))) => {
                    app.status = Some(Status::Info(exists(&path)));
                    DownloadState::Exists(path)
                }
                DownloadEvent::Finished(Err(Error::Cancelled)) => DownloadState::Cancelled,
                DownloadEvent::Finished(Err(err)) => {
                    let message = describe(&err);
                    app.status = Some(Status::Error(format!("downloading {id}: {message}")));
                    DownloadState::Failed(message)
                }
            };
            app.downloads.insert(id, state);
            Vec::new()
        }
        Msg::Terminate => vec![Effect::CancelDownloads, Effect::Quit],
        Msg::Failed(message) => {
            app.status = Some(Status::Error(message));
            Vec::new()
        }
    }
}

pub(crate) fn act(app: &mut App, action: Action) -> Vec<Effect> {
    match action {
        Action::None => {}
        Action::Up | Action::Down => {
            let down = action == Action::Down;
            if let Mode::Command(line) = &app.mode {
                let last = command::matches(line).count().saturating_sub(1);
                app.command_selection = match (down, app.command_selection) {
                    (true, i) if i == last => 0,
                    (true, i) => i + 1,
                    (false, 0) => last,
                    (false, i) => i - 1,
                };
            } else if let Some(i) = app.selected_index() {
                app.select(if down { i + 1 } else { i.saturating_sub(1) });
            } else {
                app.select(0);
            }
        }
        Action::NextRow => {
            let next = app.selected_index().map_or(0, |i| i + 1);
            app.select(if next < app.visible.len() { next } else { 0 });
        }
        Action::PreviousRow => app.select(
            app.selected_index()
                .and_then(|i| i.checked_sub(1))
                .unwrap_or_else(|| app.visible.len().saturating_sub(1)),
        ),
        Action::GPrefix => app.pending_g = true,
        Action::FirstRow => app.select(0),
        Action::LastRow => app.select(app.visible.len().saturating_sub(1)),
        Action::HalfPageDown => app.scroll_detail(half_page(app)),
        Action::HalfPageUp => app.scroll_detail(-half_page(app)),
        Action::NextTab => app.next_tab(),
        Action::StartFilter => {
            app.prompt_cursor = app.filter.len();
            app.mode = Mode::Filter;
        }
        Action::StartCommand => {
            app.prompt_cursor = 0;
            app.command_selection = 0;
            app.mode = Mode::Command(String::new());
        }
        Action::Input(_)
        | Action::Backspace
        | Action::Delete
        | Action::Left
        | Action::Right
        | Action::Home
        | Action::End => edit_prompt(app, action),
        Action::CompleteCommand => {
            let Mode::Command(line) = &mut app.mode else {
                return Vec::new();
            };
            let Some((name, command, _)) = command::matches(line).nth(app.command_selection) else {
                return Vec::new();
            };
            *line = name.into();
            if !command.arguments().is_empty() {
                line.push(' ');
            }
            app.prompt_cursor = line.len();
            app.command_selection = 0;
        }
        Action::Submit => match std::mem::take(&mut app.mode) {
            Mode::ConfirmQuit => return vec![Effect::CancelDownloads, Effect::Quit],
            Mode::Command(line) if !line.trim().is_empty() => match command::parse(&line) {
                Ok(Invocation::Action(action)) => return act(app, action),
                Ok(Invocation::Load(query)) => return load(app, query),
                Err(message) => app.status = Some(Status::Error(message)),
            },
            _ => {}
        },
        Action::Cancel => {
            if std::mem::take(&mut app.mode) == Mode::Filter {
                app.filter.clear();
                app.refilter();
            }
        }
        Action::CopyId => {
            if let Some(id) = app.selected_id() {
                return copy(app, id.to_string(), id.to_string());
            }
        }
        Action::CopyBibtex => {
            if let Some(id) = app.selected_id() {
                if let Some(entry) = app.bibtex.get(&id) {
                    return copy(app, entry.clone(), format!("BibTeX for {id}"));
                }
                app.status = Some(Status::Info(format!("fetching BibTeX for {id}…")));
                return vec![Effect::FetchBibtex(id)];
            }
        }
        Action::OpenWeb => {
            if let Some(id) = app.selected_id() {
                let url = id.abs_url();
                app.status = Some(Status::Info(format!("opening {url}")));
                return vec![Effect::OpenUrl(url)];
            }
        }
        Action::Download => {
            let Some(id) = app.selected_id() else {
                return Vec::new();
            };
            match app.downloads.get(&id) {
                Some(state) if state.is_active() => {}
                Some(DownloadState::Done(path)) => {
                    app.status = Some(Status::Info(format!("saved as {}", path.display())));
                }
                Some(DownloadState::Exists(path)) => {
                    app.status = Some(Status::Info(exists(path)));
                }
                _ => return download(app, id, Overwrite::Never),
            }
        }
        Action::Redownload => {
            if let Some(id) = app.selected_id()
                && matches!(
                    app.downloads.get(&id),
                    Some(DownloadState::Exists(_) | DownloadState::Failed(_))
                )
            {
                return download(app, id, Overwrite::Replace);
            }
        }
        Action::Quit => {
            if app.downloads.values().any(DownloadState::is_active) {
                app.mode = Mode::ConfirmQuit;
            } else {
                return vec![Effect::Quit];
            }
        }
    }
    Vec::new()
}

fn edit_prompt(app: &mut App, action: Action) {
    let line = match &mut app.mode {
        Mode::Filter => &mut app.filter,
        Mode::Command(line) => line,
        _ => return,
    };
    let cursor = &mut app.prompt_cursor;
    let left = line[..*cursor]
        .char_indices()
        .next_back()
        .map_or(0, |(i, _)| i);
    let right = *cursor + line[*cursor..].chars().next().map_or(0, char::len_utf8);
    match action {
        Action::Left => *cursor = left,
        Action::Right => *cursor = right,
        Action::Home => *cursor = 0,
        Action::End => *cursor = line.len(),
        Action::Backspace if line.is_empty() => app.mode = Mode::Normal,
        Action::Input(c) => {
            line.insert(*cursor, c);
            *cursor += c.len_utf8();
        }
        Action::Backspace => {
            line.drain(left..*cursor);
            *cursor = left;
        }
        Action::Delete => {
            line.drain(*cursor..right);
        }
        _ => unreachable!("expected a prompt edit"),
    }
    if matches!(
        action,
        Action::Input(_) | Action::Backspace | Action::Delete
    ) {
        match app.mode {
            Mode::Filter => app.refilter(),
            Mode::Command(_) => app.command_selection = 0,
            _ => {}
        }
    }
}

fn download(app: &mut App, id: ArxivId, overwrite: Overwrite) -> Vec<Effect> {
    app.downloads.insert(id.clone(), DownloadState::Queued);
    vec![Effect::Download(id, overwrite)]
}

fn exists(path: &std::path::Path) -> String {
    format!(
        "{} already exists. Use :redownload-pdf to replace it",
        path.display()
    )
}

fn copy(app: &mut App, text: String, what: String) -> Vec<Effect> {
    app.status = Some(Status::Info(format!("copied {what}")));
    vec![Effect::Copy(text)]
}

fn load(app: &mut App, query: Query) -> Vec<Effect> {
    app.latest_request += 1;
    app.loading = true;
    app.query = Some(query.clone());
    vec![Effect::Fetch(app.latest_request, query)]
}

fn half_page(app: &App) -> i32 {
    (i32::from(view::detail_height(app.area, app.shows_announcements())) / 2).max(1)
}

/// An error and its causes, like `anyhow`'s `{:#}`.
pub(crate) fn describe(err: &rxv_core::Error) -> String {
    let mut text = err.to_string();
    let mut source = err.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

#[cfg(test)]
pub(crate) mod tests {
    use crossterm::event::{KeyCode, KeyModifiers};
    use rxv_core::{ArxivId, Paper, SearchOptions};

    use super::*;

    pub(crate) fn paper(id: &str, title: &str) -> Paper {
        let id: ArxivId = id.parse().unwrap();
        Paper {
            title: title.into(),
            authors: vec!["Ada Lovelace".into(), "Charles Babbage".into()],
            summary: "An abstract.".into(),
            published: "2026-01-20T00:00:00Z[+00:00]".parse().unwrap(),
            updated: "2026-01-20T00:00:00Z[+00:00]".parse().unwrap(),
            primary_category: Some("gr-qc".into()),
            categories: vec!["gr-qc".into()],
            comment: None,
            journal_ref: None,
            doi: None,
            abs_url: id.abs_url(),
            pdf_url: id.pdf_url(),
            id,
        }
    }

    pub(crate) fn search() -> Query {
        Query::Search {
            query: "cat:gr-qc".into(),
            opts: SearchOptions::default(),
        }
    }

    /// An app at 100×30 showing `papers`.
    pub(crate) fn app_with(papers: Vec<Paper>) -> App {
        let mut app = App::default();
        update(&mut app, Msg::Resize(100, 30));
        update(&mut app, Msg::Load(search()));
        let seq = app.latest_request;
        update(
            &mut app,
            Msg::Listed {
                seq,
                result: Ok(QueryResult::Papers(papers)),
            },
        );
        app
    }

    pub(crate) fn three() -> Vec<Paper> {
        vec![
            paper("2601.00001v1", "Black hole mergers"),
            paper("2601.00002v1", "Gravitational waves"),
            paper("2601.00003v1", "Black hole shadows"),
        ]
    }

    #[test]
    fn loading_numbers_each_fetch() {
        let mut app = App::default();
        assert_eq!(
            update(&mut app, Msg::Load(search())),
            [Effect::Fetch(1, search())]
        );
        assert!(app.loading);
        assert_eq!(
            update(&mut app, Msg::Load(search())),
            [Effect::Fetch(2, search())]
        );
    }

    #[test]
    fn stale_replies_are_ignored() {
        let mut app = App::default();
        update(&mut app, Msg::Load(search()));
        update(&mut app, Msg::Load(search()));
        let stale = Msg::Listed {
            seq: 1,
            result: Ok(QueryResult::Papers(three())),
        };
        update(&mut app, stale);
        assert!(app.result_count() == 0);
        assert!(app.loading);
        let latest = Msg::Listed {
            seq: 2,
            result: Ok(QueryResult::Papers(three())),
        };
        update(&mut app, latest);
        assert_eq!(app.result_count(), 3);
        assert!(!app.loading);
    }

    #[test]
    fn moving_stays_in_the_list() {
        let mut app = app_with(three());
        assert_eq!(app.selected_index(), Some(0));
        act(&mut app, Action::Up);
        assert_eq!(app.selected_index(), Some(0));
        for _ in 0..5 {
            act(&mut app, Action::Down);
        }
        assert_eq!(app.selected_index(), Some(2));
    }

    #[test]
    fn vim_keys_wrap_and_jump() {
        let mut app = app_with(three());
        for (key, row) in [
            ('k', 2),
            ('j', 0),
            ('G', 2),
            ('g', 2),
            ('k', 1),
            ('g', 1),
            ('g', 0),
        ] {
            let modifiers = if key == 'G' {
                KeyModifiers::SHIFT
            } else {
                KeyModifiers::NONE
            };
            update(
                &mut app,
                Msg::Key(KeyEvent::new(KeyCode::Char(key), modifiers)),
            );
            assert_eq!(app.selected_index(), Some(row), "after {key}");
        }
    }

    #[test]
    fn moving_passes_a_repeated_paper() {
        let papers = vec![
            paper("2005.12345v1", "Twice"),
            paper("2005.12345v1", "Twice"),
            paper("1706.03762v7", "After"),
        ];
        let mut app = app_with(papers);
        act(&mut app, Action::Down);
        assert_eq!(app.selected_index(), Some(1));
        act(&mut app, Action::Down);
        assert_eq!(app.selected_id().unwrap().as_str(), "1706.03762v7");
        act(&mut app, Action::Up);
        assert_eq!(app.selected_index(), Some(1));
    }

    #[test]
    fn the_list_scrolls_with_the_selection() {
        let papers = (1..=40)
            .map(|n| paper(&format!("2601.{n:05}"), "T"))
            .collect();
        let mut app = app_with(papers);
        let rows = view::list_rows(app.area, app.shows_announcements());
        for _ in 0..rows {
            act(&mut app, Action::Down);
        }
        assert_eq!(app.list_offset, 1);
        act(&mut app, Action::Up);
        assert_eq!(app.list_offset, 1);
    }

    #[test]
    fn detail_scroll_is_clamped_and_reset_by_moving() {
        let mut long = paper("2601.00001", "Long");
        long.summary = "word ".repeat(2000);
        let mut app = app_with(vec![long, paper("2601.00002", "Short")]);
        act(&mut app, Action::HalfPageDown);
        assert_eq!(app.detail_scroll, half_page(&app) as u16);
        act(&mut app, Action::HalfPageUp);
        act(&mut app, Action::HalfPageUp);
        assert_eq!(app.detail_scroll, 0);
        act(&mut app, Action::HalfPageDown);
        act(&mut app, Action::Down);
        assert_eq!(app.detail_scroll, 0);
        act(&mut app, Action::HalfPageDown);
        assert_eq!(app.detail_scroll, 0, "a short abstract does not scroll");
    }

    fn type_in(app: &mut App, text: &str) {
        for c in text.chars() {
            act(app, Action::Input(c));
        }
    }

    fn titles(app: &App) -> Vec<&str> {
        app.visible.iter().map(|&i| app.id_title(i).1).collect()
    }

    #[test]
    fn the_filter_keeps_the_selection_while_visible() {
        let mut app = app_with(three());
        act(&mut app, Action::Down);
        act(&mut app, Action::Down);
        act(&mut app, Action::StartFilter);
        type_in(&mut app, "black");
        assert_eq!(titles(&app), ["Black hole mergers", "Black hole shadows"]);
        assert_eq!(app.selected_id().unwrap().as_str(), "2601.00003v1");
        type_in(&mut app, " hole m");
        assert_eq!(titles(&app), ["Black hole mergers"]);
        assert_eq!(app.selected_id().unwrap().as_str(), "2601.00001v1");
        act(&mut app, Action::Submit);
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(titles(&app).len(), 1, "Enter keeps the filter");
    }

    #[test]
    fn escape_clears_the_filter() {
        let mut app = app_with(three());
        act(&mut app, Action::StartFilter);
        type_in(&mut app, "waves");
        act(&mut app, Action::Cancel);
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(titles(&app).len(), 3);
        assert_eq!(app.selected_id().unwrap().as_str(), "2601.00002v1");
    }

    #[test]
    fn backspace_on_empty_input_leaves_the_mode() {
        let mut app = app_with(three());
        act(&mut app, Action::StartCommand);
        type_in(&mut app, "x");
        act(&mut app, Action::Backspace);
        assert_eq!(app.mode, Mode::Command(String::new()));
        act(&mut app, Action::Backspace);
        assert_eq!(app.mode, Mode::Normal);
    }

    #[test]
    fn commands_load_queries() {
        let mut app = app_with(three());
        act(&mut app, Action::StartCommand);
        type_in(&mut app, "search ti:diffusion");
        let query = Query::Search {
            query: "ti:diffusion".into(),
            opts: SearchOptions::default(),
        };
        assert_eq!(act(&mut app, Action::Submit), [Effect::Fetch(2, query)]);
        assert_eq!(app.mode, Mode::Normal);
    }

    #[test]
    fn palette_completes_and_runs_the_same_action_as_a_shortcut() {
        let mut app = app_with(three());
        let key = |code| Msg::Key(KeyEvent::new(code, KeyModifiers::NONE));
        update(&mut app, key(KeyCode::Char(':')));
        for c in "copy-".chars() {
            update(&mut app, key(KeyCode::Char(c)));
        }
        update(&mut app, key(KeyCode::Up));
        assert_eq!(app.command_selection, 1);
        update(&mut app, key(KeyCode::Down));
        assert_eq!(app.command_selection, 0);
        update(&mut app, key(KeyCode::Down));
        assert_eq!(app.selected_index(), Some(0));
        update(&mut app, key(KeyCode::Tab));
        assert_eq!(app.mode, Mode::Command("copy-bibtex".into()));
        assert_eq!(
            update(&mut app, key(KeyCode::Enter)),
            update(&mut app, key(KeyCode::Char('b')))
        );
        assert_eq!(app.mode, Mode::Normal);

        update(&mut app, key(KeyCode::Char(':')));
        type_in(&mut app, "fe");
        update(&mut app, key(KeyCode::Tab));
        assert_eq!(app.mode, Mode::Command("feed ".into()));
        assert_eq!(app.prompt_cursor, 5);
    }

    #[test]
    fn bad_commands_show_an_error() {
        let mut app = app_with(three());
        act(&mut app, Action::StartCommand);
        type_in(&mut app, "feed");
        assert!(act(&mut app, Action::Submit).is_empty());
        assert_eq!(
            app.status,
            Some(Status::Error("usage: feed <category>".into()))
        );
    }

    #[test]
    fn y_copies_the_id_and_w_opens_the_abstract() {
        let mut app = app_with(three());
        assert_eq!(
            act(&mut app, Action::CopyId),
            [Effect::Copy("2601.00001v1".into())]
        );
        assert_eq!(app.status, Some(Status::Info("copied 2601.00001v1".into())));
        assert_eq!(
            act(&mut app, Action::OpenWeb),
            [Effect::OpenUrl("https://arxiv.org/abs/2601.00001v1".into())]
        );
        assert!(act(&mut App::default(), Action::CopyId).is_empty());
    }

    #[test]
    fn bibtex_is_fetched_once_then_copied_from_the_cache() {
        let mut app = app_with(three());
        let id: ArxivId = "2601.00001v1".parse().unwrap();
        assert_eq!(
            act(&mut app, Action::CopyBibtex),
            [Effect::FetchBibtex(id.clone())]
        );
        let entry = "@misc{x}".to_owned();
        let reply = Msg::Bibtex {
            id,
            result: Ok(entry.clone()),
        };
        assert_eq!(update(&mut app, reply), [Effect::Copy(entry.clone())]);
        assert_eq!(act(&mut app, Action::CopyBibtex), [Effect::Copy(entry)]);
        assert_eq!(
            app.status,
            Some(Status::Info("copied BibTeX for 2601.00001v1".into()))
        );
    }

    fn finish(app: &mut App, result: rxv_core::Result<PathBuf>) {
        let id = app.selected_id().unwrap();
        let event = DownloadEvent::Finished(result);
        update(app, Msg::Download { id, event });
    }

    #[test]
    fn pressing_p_twice_downloads_once() {
        let mut app = app_with(three());
        let id = app.selected_id().unwrap();
        assert_eq!(
            act(&mut app, Action::Download),
            [Effect::Download(id.clone(), Overwrite::Never)]
        );
        assert!(act(&mut app, Action::Download).is_empty());
        finish(&mut app, Ok("2601.00001v1.pdf".into()));
        assert!(act(&mut app, Action::Download).is_empty());
        assert_eq!(
            app.status,
            Some(Status::Info("saved as 2601.00001v1.pdf".into()))
        );
    }

    #[test]
    fn capital_p_replaces_only_existing_or_failed_downloads() {
        let mut app = app_with(three());
        let id = app.selected_id().unwrap();
        let replace = [Effect::Download(id.clone(), Overwrite::Replace)];
        assert!(act(&mut app, Action::Redownload).is_empty());
        act(&mut app, Action::Download);
        assert!(act(&mut app, Action::Redownload).is_empty(), "queued");
        finish(&mut app, Err(Error::Exists("x.pdf".into())));
        assert!(act(&mut app, Action::Download).is_empty());
        assert_eq!(act(&mut app, Action::Redownload), replace);
        finish(&mut app, Err(Error::Http(500)));
        assert_eq!(act(&mut app, Action::Redownload), replace);
        finish(&mut app, Ok("x.pdf".into()));
        assert!(act(&mut app, Action::Redownload).is_empty(), "done");
        finish(&mut app, Err(Error::Cancelled));
        assert!(act(&mut app, Action::Redownload).is_empty(), "cancelled");
    }

    #[test]
    fn q_asks_first_while_downloads_run() {
        let mut app = app_with(three());
        assert_eq!(act(&mut app, Action::Quit), [Effect::Quit]);
        act(&mut app, Action::Download);
        assert!(act(&mut app, Action::Quit).is_empty());
        assert_eq!(app.mode, Mode::ConfirmQuit);
        act(&mut app, Action::Cancel);
        assert_eq!(app.mode, Mode::Normal);
        act(&mut app, Action::Quit);
        assert_eq!(
            act(&mut app, Action::Submit),
            [Effect::CancelDownloads, Effect::Quit]
        );
    }

    #[test]
    fn a_signal_quits_without_asking() {
        let mut app = app_with(three());
        act(&mut app, Action::Download);
        assert_eq!(
            update(&mut app, Msg::Terminate),
            [Effect::CancelDownloads, Effect::Quit]
        );
    }

    #[test]
    fn failures_go_to_the_status_bar() {
        let mut app = App::default();
        update(&mut app, Msg::Load(search()));
        let failed = Msg::Listed {
            seq: 1,
            result: Err(rxv_core::Error::Http(500).into()),
        };
        update(&mut app, failed);
        assert_eq!(
            app.status,
            Some(Status::Error("arXiv answered with HTTP 500".into()))
        );
    }
}
