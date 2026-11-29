//! Drawing an [`App`].

use ratatui::Frame;
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, HighlightSpacing, List, ListItem, ListState, Paragraph, Wrap};
use rxv_core::Paper;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::app::{App, DownloadState, Status};
use crate::input::Mode;

/// Below this width, only the list is shown.
const MIN_DETAIL_WIDTH: u16 = 80;
const HIGHLIGHT: &str = "▌ ";
const EMPTY_HINT: &str = ":search <query>  :feed <category>";

struct Areas {
    list: Rect,
    detail: Option<Rect>,
    bar: Rect,
}

fn areas(area: Rect) -> Areas {
    let [main, bar] = Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]).areas(area);
    if area.width < MIN_DETAIL_WIDTH {
        return Areas {
            list: main,
            detail: None,
            bar,
        };
    }
    let [list, detail] =
        Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)]).areas(main);
    Areas {
        list,
        detail: Some(detail),
        bar,
    }
}

/// Inside a bordered block.
fn inner(area: Rect) -> Rect {
    Block::bordered().inner(area)
}

/// How many papers fit in the list at once.
pub fn list_rows(area: Rect) -> usize {
    usize::from(inner(areas(area).list).height / 2)
}

/// The detail panel's text height, or 0 when it is hidden.
pub fn detail_height(area: Rect) -> u16 {
    areas(area).detail.map_or(0, |detail| inner(detail).height)
}

/// How far the detail panel can scroll for `paper`.
pub fn detail_max_scroll(paper: &Paper, area: Rect) -> u16 {
    let Some(detail) = areas(area).detail.map(inner) else {
        return 0;
    };
    let lines = Paragraph::new(detail_text(paper))
        .wrap(Wrap { trim: false })
        .line_count(detail.width);
    u16::try_from(lines)
        .unwrap_or(u16::MAX)
        .saturating_sub(detail.height)
}

pub fn view(app: &App, frame: &mut Frame) {
    let areas = areas(frame.area());
    list(app, frame, areas.list);
    if let Some(area) = areas.detail {
        detail(app, frame, area);
    }
    bar(app, frame, areas.bar);
}

fn list(app: &App, frame: &mut Frame, area: Rect) {
    let mut title = match &app.query {
        Some(query) => format!(" {query} "),
        None => " rxv ".into(),
    };
    if app.loading {
        title.push_str("· loading… ");
    } else if app.query.is_some() {
        title.push_str(&format!("· {} ", app.visible.len()));
    }
    if !app.filter.is_empty() {
        title.push_str(&format!("of {} · /{} ", app.papers.len(), app.filter));
    }
    let block = Block::bordered().title(title);

    if app.visible.is_empty() {
        let hint = match () {
            _ if app.loading => "",
            _ if app.papers.is_empty() => EMPTY_HINT,
            _ => "no matches",
        };
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let [middle] = Layout::vertical([Constraint::Length(1)])
            .flex(Flex::Center)
            .areas(inner);
        frame.render_widget(Paragraph::new(hint).centered().dim(), middle);
        return;
    }

    let width = usize::from(block.inner(area).width).saturating_sub(HIGHLIGHT.width());
    let items = app.visible.iter().map(|&index| {
        let paper = &app.papers[index];
        item(paper, app.downloads.get(&paper.id), width)
    });
    let list = List::new(items)
        .block(block)
        .highlight_symbol(HIGHLIGHT)
        .repeat_highlight_symbol(true)
        .highlight_spacing(HighlightSpacing::Always)
        .highlight_style(Style::new().on_dark_gray());
    let mut state = ListState::default()
        .with_offset(app.list_offset)
        .with_selected(app.selected_index());
    frame.render_stateful_widget(list, area, &mut state);
}

/// Two lines: the title with any download badge on the right, then the authors.
fn item(paper: &Paper, download: Option<&DownloadState>, width: usize) -> ListItem<'static> {
    let badge = download.map(badge).unwrap_or_default();
    let room = width.saturating_sub(badge.width() + usize::from(badge.width() > 0));
    let title = truncate(&paper.title, room);
    let gap = width.saturating_sub(title.width() + badge.width());
    ListItem::new(vec![
        Line::from(vec![
            Span::from(title).bold(),
            Span::from(" ".repeat(gap)),
            badge,
        ]),
        Line::from(truncate(&short_authors(&paper.authors), width)).dim(),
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

fn detail(app: &App, frame: &mut Frame, area: Rect) {
    let Some(paper) = app.selected_paper() else {
        frame.render_widget(Block::bordered(), area);
        return;
    };
    let block = Block::bordered().title(format!(" {} ", paper.id));
    let text = Paragraph::new(detail_text(paper))
        .wrap(Wrap { trim: false })
        .scroll((app.detail_scroll, 0))
        .block(block);
    frame.render_widget(text, area);
}

fn detail_text(paper: &Paper) -> Text<'static> {
    let mut lines = vec![
        Line::from(paper.title.clone()).bold(),
        Line::from(paper.authors.join(", ")),
    ];
    let mut dates = format!("arXiv:{}", paper.id);
    if let Some(category) = &paper.primary_category {
        dates.push_str(&format!(" [{category}]"));
    }
    let (published, updated) = (date(&paper.published), date(&paper.updated));
    dates.push_str(&format!(" {published}"));
    if updated != published {
        dates.push_str(&format!(", updated {updated}"));
    }
    lines.push(Line::from(dates).dim());
    for (label, value) in [
        ("Journal", &paper.journal_ref),
        ("DOI", &paper.doi),
        ("Comments", &paper.comment),
    ] {
        if let Some(value) = value {
            lines.push(Line::from(vec![
                Span::from(format!("{label}: ")).dim(),
                Span::from(value.clone()),
            ]));
        }
    }
    lines.push(Line::default());
    lines.push(Line::from(paper.summary.clone()));
    Text::from(lines)
}

/// The date portion of an arXiv timestamp.
fn date(timestamp: &str) -> &str {
    timestamp.get(..10).unwrap_or(timestamp)
}

fn bar(app: &App, frame: &mut Frame, area: Rect) {
    let prompt = match &app.mode {
        Mode::Normal => None,
        Mode::Filter => Some(format!("/{}", app.filter)),
        Mode::Command(line) => Some(format!(":{line}")),
        Mode::ConfirmQuit => None,
    };
    let left = match (&prompt, &app.status) {
        _ if app.mode == Mode::ConfirmQuit => {
            Line::from("Downloads are running. Quit and cancel them? (y/n)").yellow()
        }
        (Some(prompt), _) => Line::from(prompt.clone()),
        (None, Some(Status::Info(text))) => Line::from(text.clone()),
        (None, Some(Status::Error(text))) => Line::from(text.clone()).red(),
        (None, None) => Line::default(),
    };
    if let Some(prompt) = prompt {
        let column = u16::try_from(prompt.width()).unwrap_or(u16::MAX);
        frame.set_cursor_position((area.x.saturating_add(column), area.y));
    }
    frame.render_widget(left, area);

    let (queued, running) = app.download_counts();
    if queued + running > 0 {
        let counts = Line::from(format!("↓ {queued} queued · {running} running ")).right_aligned();
        frame.render_widget(counts, area);
    }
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

    #[test]
    fn empty() {
        insta::assert_snapshot!(draw(&mut App::default(), 60, 8).backend());
    }

    #[test]
    fn list_and_detail() {
        let mut app = app_with(three());
        insta::assert_snapshot!(draw(&mut app, 90, 12).backend());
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
        insta::assert_snapshot!(draw(&mut app, 90, 8).backend());
    }

    #[test]
    fn command_line() {
        let mut app = app_with(three());
        act(&mut app, Action::StartCommand);
        for c in "feed hep-th".chars() {
            act(&mut app, Action::Input(c));
        }
        let mut terminal = draw(&mut app, 60, 6);
        assert_eq!(terminal.get_cursor_position().unwrap(), (12, 5).into());
        insta::assert_snapshot!(terminal.backend());
    }

    #[test]
    fn download_badges() {
        let mut app = app_with(three());
        let ids: Vec<_> = app.papers.iter().map(|paper| paper.id.clone()).collect();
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
        insta::assert_snapshot!(draw(&mut app, 60, 9).backend());
    }

    #[test]
    fn confirm_quit() {
        let mut app = app_with(three());
        act(&mut app, Action::Download);
        act(&mut app, Action::Quit);
        insta::assert_snapshot!(draw(&mut app, 80, 4).backend());
    }

    #[test]
    fn authors_are_shortened() {
        let names = |n: usize| (0..n).map(|i| format!("Ada L{i}")).collect::<Vec<_>>();
        assert_eq!(short_authors(&names(1)), "Ada L0");
        assert_eq!(short_authors(&names(2)), "Ada L0, Ada L1");
        assert_eq!(short_authors(&names(3)), "L0 et al.");
    }

    #[test]
    fn truncation_counts_columns() {
        assert_eq!(truncate("short", 10), "short");
        assert_eq!(truncate("a long title", 6), "a lon…");
        assert_eq!(truncate("日本語の題", 5), "日本…");
        assert_eq!(truncate("abc", 0), "");
    }
}
