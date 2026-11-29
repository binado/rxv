//! The browser's state.

use std::collections::HashMap;
use std::path::PathBuf;

use ratatui::layout::Rect;
use rxv_core::{ArxivId, Paper, Query};

use crate::input::Mode;
use crate::view;

/// Everything the browser shows. Only [`crate::update::update`] changes it.
#[derive(Debug, Default)]
pub struct App {
    /// The papers the last query returned.
    pub papers: Vec<Paper>,
    /// Indices into `papers` that pass the filter, in order.
    pub visible: Vec<usize>,
    /// The selected row, as an index into `papers`. A list can hold one paper twice.
    pub selected: Option<usize>,
    /// The first visible row of the list.
    pub list_offset: usize,
    /// Lines scrolled off the top of the detail panel.
    pub detail_scroll: u16,
    pub mode: Mode,
    /// Case-insensitive text that visible titles contain.
    pub filter: String,
    /// The query being shown or loaded.
    pub query: Option<Query>,
    pub loading: bool,
    pub status: Option<Status>,
    pub downloads: HashMap<ArxivId, DownloadState>,
    /// BibTeX entries fetched so far.
    pub bibtex: HashMap<ArxivId, String>,
    /// Numbers each fetch, so that only the reply to the latest one is shown.
    pub latest_request: u64,
    /// The terminal's size.
    pub area: Rect,
}

/// The message in the bottom bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Info(String),
    Error(String),
}

/// Where a paper's PDF download has got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadState {
    Queued,
    Running {
        received: u64,
        total: Option<u64>,
    },
    Done(PathBuf),
    /// The file was already there; `P` replaces it.
    Exists(PathBuf),
    Cancelled,
    Failed(String),
}

impl DownloadState {
    pub fn is_active(&self) -> bool {
        matches!(self, DownloadState::Queued | DownloadState::Running { .. })
    }
}

impl App {
    /// How many downloads are queued and how many are running.
    pub fn download_counts(&self) -> (usize, usize) {
        self.downloads
            .values()
            .fold((0, 0), |(queued, running), state| match state {
                DownloadState::Queued => (queued + 1, running),
                DownloadState::Running { .. } => (queued, running + 1),
                _ => (queued, running),
            })
    }

    /// The selected paper's position in `visible`.
    pub fn selected_index(&self) -> Option<usize> {
        let selected = self.selected?;
        self.visible.iter().position(|&i| i == selected)
    }

    pub fn selected_paper(&self) -> Option<&Paper> {
        self.selected_index()
            .map(|index| &self.papers[self.visible[index]])
    }

    pub fn selected_id(&self) -> Option<ArxivId> {
        self.selected_paper().map(|paper| paper.id.clone())
    }

    /// Replaces the list, clears the filter and selects the first paper.
    pub fn set_papers(&mut self, papers: Vec<Paper>) {
        self.visible = (0..papers.len()).collect();
        self.selected = (!papers.is_empty()).then_some(0);
        self.papers = papers;
        self.filter.clear();
        if self.mode == Mode::Filter {
            self.mode = Mode::Normal;
        }
        self.list_offset = 0;
        self.detail_scroll = 0;
    }

    /// Applies `filter`. The selection stays put if still visible, and otherwise moves
    /// to the first match.
    pub fn refilter(&mut self) {
        let needle = self.filter.to_lowercase();
        self.visible = (0..self.papers.len())
            .filter(|&i| self.papers[i].title.to_lowercase().contains(&needle))
            .collect();
        if self.selected_index().is_none() {
            self.selected = self.visible.first().copied();
            self.detail_scroll = 0;
        }
        self.scroll_into_view();
    }

    /// Selects the visible paper at `index`, clamped to the list.
    pub fn select(&mut self, index: usize) {
        let Some(last) = self.visible.len().checked_sub(1) else {
            return;
        };
        let row = self.visible[index.min(last)];
        if self.selected != Some(row) {
            self.selected = Some(row);
            self.detail_scroll = 0;
        }
        self.scroll_into_view();
    }

    /// Moves `list_offset` so the selected paper is on screen.
    pub fn scroll_into_view(&mut self) {
        let rows = view::list_rows(self.area);
        let index = self.selected_index().unwrap_or(0);
        if index < self.list_offset {
            self.list_offset = index;
        } else if rows > 0 && index >= self.list_offset + rows {
            self.list_offset = index + 1 - rows;
        }
    }

    /// Scrolls the detail panel by `lines`, keeping its last line on screen.
    pub fn scroll_detail(&mut self, lines: i32) {
        let max = self
            .selected_paper()
            .map_or(0, |paper| view::detail_max_scroll(paper, self.area));
        let scroll = (i32::from(self.detail_scroll) + lines).clamp(0, i32::from(max));
        self.detail_scroll = scroll as u16;
    }
}
