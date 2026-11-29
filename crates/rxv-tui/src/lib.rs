//! An interactive arXiv paper browser: a paper list, a detail panel and a vim-style
//! command line.

mod app;
mod download;
mod effect;
mod input;
mod update;
mod view;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use crossterm::event::{self, Event, KeyEventKind};
use ratatui::DefaultTerminal;
use rxv_core::Query;

use crate::app::App;
use crate::effect::{Inbox, Runtime};
use crate::update::{Msg, update};

/// Takes over the terminal until the user quits, starting with `initial` if given.
/// The terminal is restored afterwards, and on panic.
pub fn run(initial: Option<Query>) -> anyhow::Result<()> {
    let mut terminal = ratatui::init();
    let result = event_loop(&mut terminal, initial);
    ratatui::restore();
    result
}

fn event_loop(terminal: &mut DefaultTerminal, initial: Option<Query>) -> anyhow::Result<()> {
    let (inbox, messages) = std::sync::mpsc::channel();
    let _keys = KeyReader::spawn(inbox.clone());
    let mut runtime = Runtime::new(inbox);
    let mut app = App::default();

    let size = terminal.size()?;
    let mut effects = update(&mut app, Msg::Resize(size.width, size.height));
    if let Some(query) = initial {
        effects.extend(update(&mut app, Msg::Load(query)));
    }
    loop {
        for effect in effects {
            if runtime.run(effect).is_break() {
                return Ok(());
            }
        }
        terminal.draw(|frame| view::view(&app, frame))?;
        effects = update(&mut app, messages.recv()??);
    }
}

/// Forwards key presses and resizes to the inbox until dropped.
struct KeyReader {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl KeyReader {
    /// How long a read waits before checking whether to stop.
    const TICK: Duration = Duration::from_millis(100);

    fn spawn(inbox: Inbox) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::spawn({
            let stop = stop.clone();
            move || {
                while !stop.load(Ordering::Relaxed) {
                    let msg = match event::poll(Self::TICK) {
                        Ok(false) => continue,
                        Ok(true) => match event::read() {
                            Ok(Event::Key(key)) if key.kind != KeyEventKind::Release => {
                                Ok(Msg::Key(key))
                            }
                            Ok(Event::Resize(width, height)) => Ok(Msg::Resize(width, height)),
                            Ok(_) => continue,
                            Err(err) => Err(err),
                        },
                        Err(err) => Err(err),
                    };
                    let failed = msg.is_err();
                    if inbox.send(msg).is_err() || failed {
                        break;
                    }
                }
            }
        });
        Self {
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for KeyReader {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
