//! Keys to actions, by mode.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// What keys mean right now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Normal,
}

/// What the user asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    None,
    Down,
    Up,
    HalfPageDown,
    HalfPageUp,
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
            KeyCode::Char('q') => Action::Quit,
            _ => Action::None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn key(code: KeyCode) -> KeyEvent {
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
    }
}
