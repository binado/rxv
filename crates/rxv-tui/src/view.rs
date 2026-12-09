//! Drawing an [`App`].

use ratatui::Frame;
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Clear, HighlightSpacing, List, ListItem, ListState, Paragraph, Wrap};
use rxv_core::{Announcement, Paper};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::app::{AnnouncementTab, App, DownloadState, Status};
use crate::command;
use crate::input::{Mode, shortcuts};

/// Below this width, only the list is shown.
const MIN_DETAIL_WIDTH: u16 = 80;
const HIGHLIGHT: &str = "▌ ";
const CORNELL_RED: Color = Color::Rgb(179, 27, 27);
const PALETTE_RED: Color = Color::Rgb(72, 11, 11);

struct Areas {
    tabs: Rect,
    list: Rect,
    detail: Option<Rect>,
    bar: Rect,
}

fn areas(area: Rect, show_tabs: bool) -> Areas {
    let [tabs, main, bar] = Layout::vertical([
        Constraint::Length(u16::from(show_tabs)),
        Constraint::Fill(1),
        Constraint::Length(1),
    ])
    .areas(area);
    if area.width < MIN_DETAIL_WIDTH {
        return Areas {
            tabs,
            list: main,
            detail: None,
            bar,
        };
    }
    let [list, detail] =
        Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)])
            .spacing(1)
            .areas(main);
    Areas {
        tabs,
        list,
        detail: Some(detail),
        bar,
    }
}

fn pane_rows(area: Rect) -> [Rect; 2] {
    Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(area)
}

/// How many papers fit in the list at once.
pub fn list_rows(area: Rect, show_tabs: bool) -> usize {
    let [_, body] = pane_rows(areas(area, show_tabs).list);
    usize::from(body.height / 2)
}

/// The detail panel's text height, or 0 when it is hidden.
pub fn detail_height(area: Rect, show_tabs: bool) -> u16 {
    areas(area, show_tabs)
        .detail
        .map_or(0, |detail| pane_rows(detail)[1].height)
}

/// How far the detail panel can scroll for the selected entry.
pub fn detail_max_scroll(app: &App) -> u16 {
    let Some(index) = app.selected else {
        return 0;
    };
    let Some([_, body]) = areas(app.area, app.shows_announcements())
        .detail
        .map(pane_rows)
    else {
        return 0;
    };
    let lines = Paragraph::new(selected_detail_text(app, index))
        .wrap(Wrap { trim: false })
        .line_count(body.width);
    u16::try_from(lines)
        .unwrap_or(u16::MAX)
        .saturating_sub(body.height)
}

pub fn view(app: &App, frame: &mut Frame<'_>) {
    let areas = areas(frame.area(), app.shows_announcements());
    if !areas.tabs.is_empty() {
        tabs(app, frame, areas.tabs);
    }
    list(app, frame, areas.list);
    if let Some(area) = areas.detail {
        detail(app, frame, area);
    }
    if let Mode::Command(line) = &app.mode {
        command_palette(line, app.command_selection, frame, areas.bar);
    }
    bar(app, frame, areas.bar);
}

fn tabs(app: &App, frame: &mut Frame<'_>, area: Rect) {
    let mut line = Line::default();
    for tab in AnnouncementTab::ALL {
        let label = Span::from(format!(" {} ", tab.label()));
        line.push_span(if tab == app.tab {
            label.white().bg(CORNELL_RED).bold()
        } else {
            label.dim()
        });
    }
    frame.render_widget(line, area);
}

fn list(app: &App, frame: &mut Frame<'_>, area: Rect) {
    let [header, body] = pane_rows(area);
    let mut title = match &app.query {
        Some(query) => query.to_string(),
        None => "rxv".into(),
    };
    if app.loading {
        title.push_str(" · loading…");
    } else if app.query.is_some() {
        title.push_str(&format!(" · {}", app.visible.len()));
    }
    if !app.filter.is_empty() {
        let in_tab = (0..app.result_count()).filter(|&i| app.in_tab(i)).count();
        title.push_str(&format!(" of {in_tab} · /{}", app.filter));
    }
    frame.render_widget(Line::from(title), header);

    if app.visible.is_empty() {
        let hint = match () {
            _ if app.loading => "",
            _ if app.shows_announcements() && app.filter.is_empty() => "no announcements",
            _ if app.result_count() == 0 => "no papers",
            _ => "no matches",
        };
        let [middle] = Layout::vertical([Constraint::Length(1)])
            .flex(Flex::Center)
            .areas(body);
        frame.render_widget(Paragraph::new(hint).centered().dim(), middle);
        return;
    }

    let width = usize::from(body.width).saturating_sub(HIGHLIGHT.width());
    let items = app.visible.iter().map(|&index| {
        let (id, title) = app.id_title(index);
        let subtitle = match (app.paper(index), app.announcement(index)) {
            (Some(paper), _) if !paper.authors.is_empty() => short_authors(&paper.authors),
            (_, Some(entry)) if !entry.authors.is_empty() => short_authors(&entry.authors),
            _ => id.to_string(),
        };
        item(title, &subtitle, app.downloads.get(id), width)
    });
    let list = List::new(items)
        .highlight_symbol(HIGHLIGHT)
        .repeat_highlight_symbol(true)
        .highlight_spacing(HighlightSpacing::Always)
        .highlight_style(Style::new().white().bg(CORNELL_RED).not_dim());
    let mut state = ListState::default()
        .with_offset(app.list_offset)
        .with_selected(app.selected_index());
    frame.render_stateful_widget(list, body, &mut state);
}

/// Two lines: the title with any download badge on the right, then the authors or ID.
fn item(
    title: &str,
    subtitle: &str,
    download: Option<&DownloadState>,
    width: usize,
) -> ListItem<'static> {
    let badge = download.map(badge).unwrap_or_default();
    let room = width.saturating_sub(badge.width() + usize::from(badge.width() > 0));
    let title = truncate(title, room);
    let gap = width.saturating_sub(title.width() + badge.width());
    ListItem::new(vec![
        Line::from(vec![
            Span::from(title).bold(),
            Span::from(" ".repeat(gap)),
            badge,
        ]),
        Line::from(truncate(subtitle, width)).dim(),
    ])
}

fn badge(state: &DownloadState) -> Span<'static> {
    match state {
        DownloadState::Queued => Span::from("queued").yellow(),
        DownloadState::Running {
            received,
            total: Some(total @ 1..),
        } => Span::from(format!("{}%", received * 100 / total)).cyan(),
        DownloadState::Running { received, .. } => Span::from(megabytes(*received)).cyan(),
        DownloadState::Done(_) => Span::from("✓ pdf").green(),
        DownloadState::Exists(_) => Span::from("exists").yellow(),
        DownloadState::Cancelled => Span::from("cancelled").dim(),
        DownloadState::Failed(_) => Span::from("failed").red(),
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1e6)
}

/// `A`, `A, B`, or `Surname et al.` for more than two authors.
fn short_authors(authors: &[String]) -> String {
    match authors {
        [first, _, _, ..] => {
            let surname = first.rsplit(' ').next().unwrap_or(first);
            format!("{surname} et al.")
        }
        _ => authors.join(", "),
    }
}

/// `text` cut to `width` columns, ending in `…` when cut.
fn truncate(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w + 1 > width {
            break;
        }
        out.push(c);
        used += w;
    }
    if width > 0 {
        out.push('…');
    }
    out
}

fn detail(app: &App, frame: &mut Frame<'_>, area: Rect) {
    let Some(index) = app.selected else {
        return;
    };
    let (id, _) = app.id_title(index);
    let [header, body] = pane_rows(area);
    frame.render_widget(Line::from(id.to_string()), header);
    let text = Paragraph::new(selected_detail_text(app, index))
        .wrap(Wrap { trim: false })
        .scroll((app.detail_scroll, 0));
    frame.render_widget(text, body);
}

struct EntryDetail<'a> {
    title: &'a str,
    authors: &'a [String],
    tagline: String,
    fields: Vec<(&'static str, &'a str)>,
    summary: &'a str,
}

impl<'a> From<&'a Paper> for EntryDetail<'a> {
    fn from(paper: &'a Paper) -> Self {
        let mut tagline = format!("arXiv:{}", paper.id);
        if let Some(category) = &paper.primary_category {
            tagline.push_str(&format!(" [{category}]"));
        }
        let (published, updated) = (paper.published.date(), paper.updated.date());
        tagline.push_str(&format!(" {published}"));
        if updated != published {
            tagline.push_str(&format!(", updated {updated}"));
        }
        let fields = [
            ("Journal", paper.journal_ref.as_deref()),
            ("DOI", paper.doi.as_deref()),
            ("Comments", paper.comment.as_deref()),
        ]
        .into_iter()
        .filter_map(|(label, value)| value.map(|v| (label, v)))
        .collect();
        Self {
            title: &paper.title,
            authors: &paper.authors,
            tagline,
            fields,
            summary: &paper.summary,
        }
    }
}

impl<'a> From<&'a Announcement> for EntryDetail<'a> {
    fn from(entry: &'a Announcement) -> Self {
        let mut tagline = format!("arXiv:{}", entry.id);
        if !entry.categories.is_empty() {
            tagline.push_str(&format!(" [{}]", entry.categories.join(", ")));
        }
        tagline.push_str(&format!(" ({})", entry.kind.as_str()));
        Self {
            title: &entry.title,
            authors: &entry.authors,
            tagline,
            fields: Vec::new(),
            summary: &entry.summary,
        }
    }
}

impl From<EntryDetail<'_>> for Text<'static> {
    fn from(detail: EntryDetail<'_>) -> Self {
        let mut lines = vec![Line::from(detail.title.to_owned()).bold()];
        if !detail.authors.is_empty() {
            lines.push(Line::from(format_authors(detail.authors)));
        }
        lines.push(Line::from(detail.tagline).dim());
        for (label, value) in detail.fields {
            lines.push(Line::from(vec![
                Span::from(format!("{label}: ")).dim(),
                Span::from(value.to_owned()),
            ]));
        }
        if !detail.summary.is_empty() {
            lines.push(Line::default());
            lines.push(Line::from(detail.summary.to_owned()));
        }
        Text::from(lines)
    }
}

fn selected_detail_text(app: &App, index: usize) -> Text<'static> {
    if let Some(paper) = app.paper(index) {
        return EntryDetail::from(paper).into();
    }
    if let Some(entry) = app.announcement(index) {
        return EntryDetail::from(entry).into();
    }
    let (_, title) = app.id_title(index);
    Text::from(Line::from(title.to_owned()).bold())
}

fn format_authors(authors: &[String]) -> String {
    let count = authors.len().min(10);
    let mut out = authors[..count].join(", ");
    if count < authors.len() {
        out.push_str(", et al.");
    }
    out
}

fn command_palette(line: &str, selected: usize, frame: &mut Frame<'_>, bar: Rect) {
    let items: Vec<_> = command::matches(line)
        .map(|(name, command, description)| {
            let padding = 20usize.saturating_sub(name.len());
            let keys = match command {
                command::Command::Run(action) => shortcuts(action).collect::<Vec<_>>().join(" / "),
                _ => String::new(),
            };
            ListItem::new(Line::from(vec![
                Span::from(name),
                Span::from(format!("{:<padding$}", command.arguments())).dim(),
                Span::from(format!("{keys:<12}")),
                Span::from(description).dim(),
            ]))
        })
        .collect();
    let height = (items.len() as u16 + 1).min(9).min(bar.y - frame.area().y);
    if items.is_empty() || height < 2 {
        return;
    }
    let area = Rect::new(bar.x, bar.y - height, bar.width, height);
    frame.render_widget(Clear, area);
    let [header, body] = pane_rows(area);
    frame.render_widget(
        Line::from("Commands · ↑/↓ select · Tab complete")
            .white()
            .bg(PALETTE_RED),
        header,
    );
    let list = List::new(items)
        .style(Style::new().white().bg(PALETTE_RED))
        .highlight_style(Style::new().white().bg(CORNELL_RED).bold());
    frame.render_stateful_widget(
        list,
        body,
        &mut ListState::default().with_selected(Some(selected)),
    );
}

fn bar(app: &App, frame: &mut Frame<'_>, area: Rect) {
    if area.is_empty() {
        return;
    }
    frame
        .buffer_mut()
        .set_style(area, Style::new().white().bg(PALETTE_RED));

    let prompt = match &app.mode {
        Mode::Normal => None,
        Mode::Filter => Some(format!("/{}", app.filter)),
        Mode::Command(line) => Some(format!(":{line}")),
        Mode::ConfirmQuit => None,
    };
    let (queued, running) = app.download_counts();
    let mut left_area = area;
    if queued + running > 0 {
        let counts = Line::from(format!("↓ {queued} queued · {running} running ")).right_aligned();
        let width = counts.width().min(usize::from(area.width)) as u16;
        left_area.width -= width;
        let right_area = Rect::new(left_area.right(), area.y, width, area.height);
        frame.render_widget(counts, right_area);
    }
    if left_area.is_empty() {
        return;
    }

    let left = match (prompt, &app.status) {
        _ if app.mode == Mode::ConfirmQuit => {
            Span::from("Quit and cancel downloads? (y/N)").yellow()
        }
        (Some(prompt), _) => {
            let cursor = 1 + app.prompt_cursor;
            let (visible, column) = prompt_window(&prompt, cursor, usize::from(left_area.width));
            frame.set_cursor_position((left_area.x + column as u16, left_area.y));
            frame.render_widget(Line::from(visible), left_area);
            return;
        }
        (None, Some(Status::Info(text))) => Span::from(text.as_str()),
        (None, Some(Status::Error(text))) => Span::from(text.as_str()).light_red(),
        (None, None) => Span::from(": commands").dim(),
    };
    frame.render_widget(Line::from(left), left_area);
}

fn prompt_window(prompt: &str, cursor: usize, width: usize) -> (&str, usize) {
    let before = &prompt[..cursor];
    let column = before.width();
    if column < width {
        return (prompt, column);
    }

    let mut column = 0;
    let mut start = cursor;
    for (i, c) in before.char_indices().rev() {
        let next = column + c.width().unwrap_or(0);
        if next >= width {
            break;
        }
        column = next;
        start = i;
    }
    (&prompt[start..], column)
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::input::Action;
    use crate::update::tests::{app_with, three};
    use crate::update::{Msg, act, update};

    fn draw(app: &mut App, width: u16, height: u16) -> Terminal<TestBackend> {
        update(app, Msg::Resize(width, height));
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| view(app, frame)).unwrap();
        terminal
    }

    fn assert_palette_background(backend: &TestBackend) {
        let buffer = backend.buffer();
        let y = buffer.area.bottom() - 1;
        for x in 0..buffer.area.width {
            assert_eq!(buffer[(x, y)].bg, Color::Rgb(72, 11, 11));
        }
    }

    #[test]
    fn empty() {
        let terminal = draw(&mut App::default(), 60, 8);
        let backend = terminal.backend();
        assert_palette_background(backend);
        assert_eq!(backend.buffer()[(0, 7)].symbol(), ":");
        assert_eq!(backend.buffer()[(59, 7)].symbol(), " ");
        insta::assert_snapshot!(backend);
    }

    #[test]
    fn list_and_detail() {
        let mut app = app_with(three());
        insta::assert_snapshot!(draw(&mut app, 120, 12).backend());
    }

    #[test]
    fn announcement_tabs_cycle_without_refetching() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        use rxv_core::{Announcement, AnnouncementKind::*, Query, QueryResult};

        let mut app = App::default();
        let effects = update(
            &mut app,
            Msg::Load(Query::Feed {
                category: "cs.LG".into(),
            }),
        );
        assert_eq!(effects.len(), 1);
        let entries = [
            ("2601.00001v1", "New paper", New),
            ("2601.00002v1", "Cross-listed paper", Cross),
            ("2601.00001v2", "Revised paper", Replace),
            ("2601.00003v3", "Cross-listed revision", ReplaceCross),
        ]
        .map(|(id, title, kind)| Announcement {
            id: id.parse().unwrap(),
            title: title.into(),
            authors: vec!["Ada Lovelace".into(), "Charles Babbage".into()],
            summary: "An abstract.".into(),
            categories: vec!["cs.LG".into()],
            kind,
        });
        update(
            &mut app,
            Msg::Listed {
                seq: 1,
                result: Ok(QueryResult::Announcements(entries.to_vec())),
            },
        );

        for (tab, visible) in [
            (AnnouncementTab::Regular, &[0][..]),
            (AnnouncementTab::CrossListings, &[1][..]),
            (AnnouncementTab::Replacements, &[2, 3][..]),
        ] {
            assert_eq!(app.tab, tab);
            assert_eq!(app.visible, visible);
            assert_eq!(app.selected_id(), Some(entries[visible[0]].id.clone()));
            if tab == AnnouncementTab::Replacements {
                let terminal = draw(&mut app, 90, 10);
                let backend = terminal.backend();
                assert_eq!(backend.buffer()[(26, 0)].bg, CORNELL_RED);
                insta::assert_snapshot!(backend);
            }
            assert!(
                update(
                    &mut app,
                    Msg::Key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE))
                )
                .is_empty()
            );
        }
        assert_eq!(app.tab, AnnouncementTab::Regular);
        assert_eq!(app.visible, [0]);
    }

    #[test]
    fn narrow() {
        let mut app = app_with(three());
        insta::assert_snapshot!(draw(&mut app, 60, 12).backend());
    }

    #[test]
    fn filtering() {
        let mut app = app_with(three());
        act(&mut app, Action::StartFilter);
        for c in "BLACK".chars() {
            act(&mut app, Action::Input(c));
        }
        let mut terminal = draw(&mut app, 90, 8);
        assert_eq!(terminal.get_cursor_position().unwrap(), (6, 7).into());
        let backend = terminal.backend();
        assert_palette_background(backend);
        assert_eq!(backend.buffer()[(0, 7)].fg, Color::White);
        insta::assert_snapshot!(backend);
    }

    #[test]
    fn command_palette_shows_matching_canonical_names() {
        let mut app = app_with(three());
        act(&mut app, Action::StartCommand);
        for c in "copy".chars() {
            act(&mut app, Action::Input(c));
        }
        act(&mut app, Action::Down);
        let terminal = draw(&mut app, 60, 8);
        let backend = terminal.backend();
        assert_eq!(backend.buffer()[(59, 4)].bg, PALETTE_RED);
        assert_eq!(backend.buffer()[(59, 5)].bg, PALETTE_RED);
        assert_eq!(backend.buffer()[(0, 6)].bg, CORNELL_RED);
        assert_eq!(backend.buffer()[(59, 6)].bg, CORNELL_RED);
        insta::assert_snapshot!(backend);
    }

    #[test]
    fn command_line() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

        let mut app = app_with(three());
        act(&mut app, Action::StartCommand);
        for c in "feed hep-誤".chars() {
            act(&mut app, Action::Input(c));
        }
        for code in [
            KeyCode::Left,
            KeyCode::Delete,
            KeyCode::Char('t'),
            KeyCode::Char('h'),
        ] {
            update(&mut app, Msg::Key(KeyEvent::new(code, KeyModifiers::NONE)));
        }
        let mut terminal = draw(&mut app, 60, 6);
        assert_eq!(terminal.get_cursor_position().unwrap(), (12, 5).into());
        let backend = terminal.backend();
        assert_palette_background(backend);
        assert_eq!(backend.buffer()[(0, 5)].fg, Color::White);
        insta::assert_snapshot!(backend);

        update(
            &mut app,
            Msg::Key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE)),
        );
        let mut terminal = draw(&mut app, 60, 6);
        assert_eq!(terminal.get_cursor_position().unwrap(), (11, 5).into());
        let mut terminal = draw(&mut app, 8, 6);
        assert_eq!(terminal.get_cursor_position().unwrap(), (7, 5).into());
        assert_eq!(terminal.backend().buffer()[(7, 5)].symbol(), "h");
    }

    #[test]
    fn download_badges() {
        let mut app = app_with(three());
        let ids: Vec<_> = (0..app.result_count())
            .map(|i| app.id_title(i).0.clone())
            .collect();
        let states = [
            DownloadState::Running {
                received: 512,
                total: Some(2048),
            },
            DownloadState::Queued,
            DownloadState::Failed("HTTP 500".into()),
        ];
        app.downloads.extend(ids.into_iter().zip(states));
        app.status = None;
        let terminal = draw(&mut app, 60, 10);
        let backend = terminal.backend();
        let buffer = backend.buffer();
        for y in [1, 2] {
            assert_eq!(buffer[(0, y)].symbol(), "▌");
            for x in 0..60 {
                assert_eq!(buffer[(x, y)].fg, Color::White);
                assert_eq!(buffer[(x, y)].bg, Color::Rgb(179, 27, 27));
            }
        }
        insta::assert_snapshot!(backend);
    }

    #[test]
    fn confirm_quit() {
        let mut app = app_with(three());
        act(&mut app, Action::Download);
        act(&mut app, Action::Quit);
        let terminal = draw(&mut app, 80, 5);
        let backend = terminal.backend();
        assert_palette_background(backend);
        assert_eq!(backend.buffer()[(0, 4)].fg, Color::Yellow);
        assert_eq!(backend.buffer()[(79, 4)].fg, Color::White);
        insta::assert_snapshot!(backend);
    }

    #[test]
    fn error_status_is_light_red() {
        let mut app = App::default();
        app.status = Some(Status::Error("Download failed".into()));
        let terminal = draw(&mut app, 60, 8);
        let backend = terminal.backend();
        assert_palette_background(backend);
        assert_eq!(backend.buffer()[(0, 7)].fg, Color::LightRed);
        assert_eq!(backend.buffer()[(59, 7)].fg, Color::White);
    }

    #[test]
    fn authors_are_shortened() {
        let names = |n: usize| (0..n).map(|i| format!("Ada L{i}")).collect::<Vec<_>>();
        assert_eq!(short_authors(&names(1)), "Ada L0");
        assert_eq!(short_authors(&names(2)), "Ada L0, Ada L1");
        assert_eq!(short_authors(&names(3)), "L0 et al.");
    }

    #[test]
    fn detail_shows_at_most_ten_authors() {
        let mut paper = three().remove(0);
        paper.authors = (1..=10).map(|i| format!("Author {i}")).collect();
        let first_ten = paper.authors.join(", ");
        assert_eq!(
            Text::from(EntryDetail::from(&paper)).lines[1].to_string(),
            first_ten
        );

        paper.authors.push("Author 11".into());
        assert_eq!(
            Text::from(EntryDetail::from(&paper)).lines[1].to_string(),
            format!("{first_ten}, et al.")
        );
    }

    #[test]
    fn truncation_counts_columns() {
        assert_eq!(truncate("short", 10), "short");
        assert_eq!(truncate("a long title", 6), "a lon…");
        assert_eq!(truncate("日本語の題", 5), "日本…");
        assert_eq!(truncate("abc", 0), "");
    }
}
