//! Keys to actions, by mode.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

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
    NextRow,
    PreviousRow,
    GPrefix,
    FirstRow,
    LastRow,
    HalfPageDown,
    HalfPageUp,
    NextTab,
    StartFilter,
    StartCommand,
    Input(char),
    Backspace,
    Delete,
    Left,
    Right,
    Home,
    End,
    CompleteCommand,
    Submit,
    Cancel,
    CopyId,
    CopyBibtex,
    OpenWeb,
    Download,
    Redownload,
    Quit,
}

enum Modifiers {
    Any,
    Control,
    Plain,
    NoControl,
}

impl Modifiers {
    fn matches(&self, modifiers: KeyModifiers) -> bool {
        match self {
            Self::Any => true,
            Self::Control => modifiers.contains(KeyModifiers::CONTROL),
            Self::Plain => modifiers.is_empty(),
            Self::NoControl => !modifiers.contains(KeyModifiers::CONTROL),
        }
    }
}

const NORMAL_KEYMAP: &[(KeyCode, Modifiers, Action, &str)] = {
    use KeyCode::{Char, Down, Tab, Up};
    use Modifiers::{Any, Control, NoControl, Plain};

    &[
        (Char('q'), Any, Action::Quit, "q"),
        (Char('c'), Control, Action::Quit, "Ctrl-c"),
        (Char('d'), Control, Action::HalfPageDown, "Ctrl-d"),
        (Char('u'), Control, Action::HalfPageUp, "Ctrl-u"),
        (Tab, Any, Action::NextTab, "Tab"),
        (Down, Any, Action::Down, "↓"),
        (Up, Any, Action::Up, "↑"),
        (Char('j'), Any, Action::NextRow, "j"),
        (Char('k'), Any, Action::PreviousRow, "k"),
        (Char('g'), Plain, Action::GPrefix, "gg"),
        (Char('G'), NoControl, Action::LastRow, "G"),
        (Char('/'), Any, Action::StartFilter, "/"),
        (Char(':'), Any, Action::StartCommand, ":"),
        (Char('y'), Any, Action::CopyId, "y"),
        (Char('b'), Any, Action::CopyBibtex, "b"),
        (Char('w'), Any, Action::OpenWeb, "w"),
        (Char('p'), Any, Action::Download, "p"),
        (Char('P'), Any, Action::Redownload, "P"),
    ]
};

pub(crate) fn shortcuts(action: Action) -> impl Iterator<Item = &'static str> {
    let action = match action {
        Action::FirstRow => Action::GPrefix,
        action => action,
    };
    NORMAL_KEYMAP
        .iter()
        .filter_map(move |&(_, _, bound, label)| (bound == action).then_some(label))
}

pub fn on_key(mode: &Mode, key: KeyEvent) -> Action {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    match mode {
        Mode::Normal => NORMAL_KEYMAP
            .iter()
            .find(|(code, modifiers, _, _)| *code == key.code && modifiers.matches(key.modifiers))
            .map_or(Action::None, |&(_, _, action, _)| action),
        Mode::Filter | Mode::Command(_) => match key.code {
            KeyCode::Char('c') if ctrl => Action::Cancel,
            KeyCode::Char(_) if ctrl => Action::None,
            KeyCode::Char(c) => Action::Input(c),
            KeyCode::Backspace => Action::Backspace,
            KeyCode::Delete => Action::Delete,
            KeyCode::Left => Action::Left,
            KeyCode::Right => Action::Right,
            KeyCode::Home => Action::Home,
            KeyCode::End => Action::End,
            KeyCode::Tab if matches!(mode, Mode::Command(_)) => Action::CompleteCommand,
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
        assert_eq!(on_key(&normal, key(KeyCode::Char('j'))), Action::NextRow);
        assert_eq!(on_key(&normal, key(KeyCode::Down)), Action::Down);
        assert_eq!(
            on_key(&normal, key(KeyCode::Char('k'))),
            Action::PreviousRow
        );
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
}
