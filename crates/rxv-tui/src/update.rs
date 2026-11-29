//! State changes: a message in, effects out.

use std::error::Error as _;

use crossterm::event::KeyEvent;
use ratatui::layout::Rect;
use rxv_core::{Paper, Query};

use crate::app::{App, Status};
use crate::effect::Effect;
use crate::input::{Action, on_key};
use crate::view;

/// Something that happened: a key, or a reply from a worker.
#[derive(Debug)]
pub enum Msg {
    Key(KeyEvent),
    Resize(u16, u16),
    /// Show the papers `query` names.
    Load(Query),
    /// The reply to [`Effect::Fetch`] number `seq`.
    Listed {
        seq: u64,
        result: rxv_core::Result<Vec<Paper>>,
    },
}

pub fn update(app: &mut App, msg: Msg) -> Vec<Effect> {
    match msg {
        Msg::Key(key) => {
            app.status = None;
            act(app, on_key(&app.mode, key))
        }
        Msg::Resize(width, height) => {
            app.area = Rect::new(0, 0, width, height);
            app.scroll_into_view();
            app.scroll_detail(0);
            Vec::new()
        }
        Msg::Load(query) => {
            app.latest_request += 1;
            app.loading = true;
            app.query = Some(query.clone());
            vec![Effect::Fetch(app.latest_request, query)]
        }
        Msg::Listed { seq, result } => {
            if seq != app.latest_request {
                return Vec::new();
            }
            app.loading = false;
            match result {
                Ok(papers) => {
                    app.status = Some(Status::Info(match papers.len() {
                        1 => "1 paper".into(),
                        n => format!("{n} papers"),
                    }));
                    app.set_papers(papers);
                }
                Err(err) => app.status = Some(Status::Error(describe(&err))),
            }
            Vec::new()
        }
    }
}

pub(crate) fn act(app: &mut App, action: Action) -> Vec<Effect> {
    match action {
        Action::None => {}
        Action::Down => app.select(app.selected_index().map_or(0, |i| i + 1)),
        Action::Up => app.select(app.selected_index().map_or(0, |i| i.saturating_sub(1))),
        Action::HalfPageDown => app.scroll_detail(half_page(app)),
        Action::HalfPageUp => app.scroll_detail(-half_page(app)),
        Action::Quit => return vec![Effect::Quit],
    }
    Vec::new()
}

fn half_page(app: &App) -> i32 {
    (i32::from(view::detail_height(app.area)) / 2).max(1)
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
    use rxv_core::ArxivId;

    use super::*;

    pub(crate) fn paper(id: &str, title: &str) -> Paper {
        let id: ArxivId = id.parse().unwrap();
        Paper {
            title: title.into(),
            authors: vec!["Ada Lovelace".into(), "Charles Babbage".into()],
            summary: "An abstract.".into(),
            published: "2026-01-20T00:00:00Z".into(),
            updated: "2026-01-20T00:00:00Z".into(),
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

    pub(crate) fn feed() -> Query {
        Query::Feed {
            category: "gr-qc".into(),
            date: None,
        }
    }

    /// An app at 100×30 showing `papers`.
    pub(crate) fn app_with(papers: Vec<Paper>) -> App {
        let mut app = App::default();
        update(&mut app, Msg::Resize(100, 30));
        update(&mut app, Msg::Load(feed()));
        let seq = app.latest_request;
        update(
            &mut app,
            Msg::Listed {
                seq,
                result: Ok(papers),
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
            update(&mut app, Msg::Load(feed())),
            [Effect::Fetch(1, feed())]
        );
        assert!(app.loading);
        assert_eq!(
            update(&mut app, Msg::Load(feed())),
            [Effect::Fetch(2, feed())]
        );
    }

    #[test]
    fn stale_replies_are_ignored() {
        let mut app = App::default();
        update(&mut app, Msg::Load(feed()));
        update(&mut app, Msg::Load(feed()));
        let stale = Msg::Listed {
            seq: 1,
            result: Ok(three()),
        };
        update(&mut app, stale);
        assert!(app.papers.is_empty());
        assert!(app.loading);
        let latest = Msg::Listed {
            seq: 2,
            result: Ok(three()),
        };
        update(&mut app, latest);
        assert_eq!(app.papers.len(), 3);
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
    fn the_list_scrolls_with_the_selection() {
        let papers = (1..=40)
            .map(|n| paper(&format!("2601.{n:05}"), "T"))
            .collect();
        let mut app = app_with(papers);
        let rows = view::list_rows(app.area);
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

    #[test]
    fn failures_go_to_the_status_bar() {
        let mut app = App::default();
        update(&mut app, Msg::Load(feed()));
        let failed = Msg::Listed {
            seq: 1,
            result: Err(rxv_core::Error::Http(500)),
        };
        update(&mut app, failed);
        assert_eq!(
            app.status,
            Some(Status::Error("arXiv answered with HTTP 500".into()))
        );
    }
}
