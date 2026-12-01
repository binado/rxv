//! The browser's state.

use std::collections::HashMap;
use std::path::PathBuf;

use ratatui::layout::Rect;
use rxv_core::{Announcement, AnnouncementKind, ArxivId, Paper, Query, QueryResult};

use crate::input::Mode;
use crate::view;

/// Everything the browser shows. Only [`crate::update::update`] changes it.
#[derive(Debug, Default)]
pub struct App {
    results: Option<QueryResult>,
    pub tab: AnnouncementTab,
    /// Indices into the results that match the current tab and filter.
    pub visible: Vec<usize>,
    /// The selected row, as an index into the results. A list can hold one paper twice.
    pub selected: Option<usize>,
    /// The first visible row of the list.
    pub list_offset: usize,
    /// Lines scrolled off the top of the detail panel.
    pub detail_scroll: u16,
    pub mode: Mode,
    pub(crate) pending_g: bool,
    /// Byte offset of the cursor within the active prompt's text.
    pub prompt_cursor: usize,
    pub(crate) command_selection: usize,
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

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum AnnouncementTab {
    #[default]
    Regular,
    CrossListings,
    Replacements,
}

impl AnnouncementTab {
    pub const ALL: [Self; 3] = [Self::Regular, Self::CrossListings, Self::Replacements];

    pub fn label(self) -> &'static str {
        match self {
            Self::Regular => "Regular",
            Self::CrossListings => "Cross-listings",
            Self::Replacements => "Replacements",
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Regular => Self::CrossListings,
            Self::CrossListings => Self::Replacements,
            Self::Replacements => Self::Regular,
        }
    }

    fn contains(self, kind: AnnouncementKind) -> bool {
        self == match kind {
            AnnouncementKind::New => Self::Regular,
            AnnouncementKind::Cross => Self::CrossListings,
            AnnouncementKind::Replace | AnnouncementKind::ReplaceCross => Self::Replacements,
        }
    }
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

    pub fn shows_announcements(&self) -> bool {
        matches!(self.results, Some(QueryResult::Announcements(_)))
    }

    pub fn result_count(&self) -> usize {
        match &self.results {
            Some(QueryResult::Papers(papers)) => papers.len(),
            Some(QueryResult::Announcements(entries)) => entries.len(),
            None => 0,
        }
    }

    pub fn id_title(&self, index: usize) -> (&ArxivId, &str) {
        match self.results.as_ref().expect("row requires results") {
            QueryResult::Papers(papers) => (&papers[index].id, &papers[index].title),
            QueryResult::Announcements(entries) => (&entries[index].id, &entries[index].title),
        }
    }

    pub fn paper(&self, index: usize) -> Option<&Paper> {
        match &self.results {
            Some(QueryResult::Papers(papers)) => papers.get(index),
            _ => None,
        }
    }

    pub fn announcement(&self, index: usize) -> Option<&Announcement> {
        match &self.results {
            Some(QueryResult::Announcements(entries)) => entries.get(index),
            _ => None,
        }
    }

    fn announcement_kind(&self, index: usize) -> Option<AnnouncementKind> {
        match &self.results {
            Some(QueryResult::Announcements(entries)) => Some(entries[index].kind),
            _ => None,
        }
    }

    pub fn selected_id(&self) -> Option<ArxivId> {
        self.selected.map(|index| self.id_title(index).0.clone())
    }

    /// Replaces the results, clears the filter and selects the first visible entry.
    pub fn set_results(&mut self, results: QueryResult) {
        self.results = Some(results);
        self.tab = AnnouncementTab::default();
        self.filter.clear();
        if self.mode == Mode::Filter {
            self.mode = Mode::Normal;
        }
        self.reset_selection();
    }

    pub fn next_tab(&mut self) {
        if self.shows_announcements() {
            self.tab = self.tab.next();
            self.reset_selection();
        }
    }

    fn reset_selection(&mut self) {
        self.selected = None;
        self.list_offset = 0;
        self.detail_scroll = 0;
        self.refilter();
    }

    pub fn in_tab(&self, index: usize) -> bool {
        self.announcement_kind(index)
            .is_none_or(|kind| self.tab.contains(kind))
    }

    /// Applies `filter`. The selection stays put if still visible, and otherwise moves
    /// to the first match.
    pub fn refilter(&mut self) {
        let needle = self.filter.to_lowercase();
        self.visible = (0..self.result_count())
            .filter(|&i| self.in_tab(i) && self.id_title(i).1.to_lowercase().contains(&needle))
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
        let rows = view::list_rows(self.area, self.shows_announcements());
        let index = self.selected_index().unwrap_or(0);
        if index < self.list_offset {
            self.list_offset = index;
        } else if rows > 0 && index >= self.list_offset + rows {
            self.list_offset = index + 1 - rows;
        }
    }

    /// Scrolls the detail panel by `lines`, keeping its last line on screen.
    pub fn scroll_detail(&mut self, lines: i32) {
        let max = view::detail_max_scroll(self);
        let scroll = (i32::from(self.detail_scroll) + lines).clamp(0, i32::from(max));
        self.detail_scroll = scroll as u16;
    }
}
