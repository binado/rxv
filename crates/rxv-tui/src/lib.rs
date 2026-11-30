//! An interactive arXiv paper browser: a paper list, a detail panel and a vim-style
//! command line.

mod app;
mod download;
mod effect;
mod input;
mod update;
mod view;

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyEventKind};
use ratatui::DefaultTerminal;
use rxv_core::{Arxiv, Query, QueryResult};

use crate::app::App;
use crate::effect::{Inbox, Runtime};
use crate::update::{Msg, update};

/// Takes over the terminal until the user quits, starting with `initial` if given.
/// The terminal is restored afterwards, and on panic. Cancelled downloads may take a
/// moment to stop after that.
///
/// SIGINT, SIGTERM and SIGHUP quit like a confirmed `q`, cancelling downloads. Once the
/// browser has closed, they exit the process at once, as they would by default.
pub fn run(initial: Option<Query>) -> anyhow::Result<()> {
    let arxiv = Arxiv::new();
    let mut last: Option<Instant> = None;
    run_with_metadata(initial, move |query| {
        if let Some(last) = last {
            std::thread::sleep(Duration::from_secs(3).saturating_sub(last.elapsed()));
        }
        let result = arxiv.list(query);
        last = Some(Instant::now());
        result.map_err(Into::into)
    })
}

/// Runs the browser with a caller-provided metadata fetcher on its background thread.
pub fn run_with_metadata(
    initial: Option<Query>,
    fetch: impl FnMut(&Query) -> anyhow::Result<QueryResult> + Send + 'static,
) -> anyhow::Result<()> {
    let (inbox, messages) = mpsc::channel();
    on_termination(inbox.clone())?;
    let mut runtime = Runtime::new(inbox.clone(), fetch);
    let mut terminal = ratatui::init();
    let keys = KeyReader::spawn(inbox);
    let result = event_loop(&mut terminal, &mut runtime, &messages, initial);
    drop(keys);
    ratatui::restore();
    drop(messages);
    runtime.finish();
    result
}

/// Sends [`Msg::Terminate`] on a termination signal, or exits if nothing is listening.
fn on_termination(inbox: Inbox) -> anyhow::Result<()> {
    let handler = move || {
        if inbox.send(Ok(Msg::Terminate)).is_err() {
            std::process::exit(130);
        }
    };
    match ctrlc::set_handler(handler) {
        Ok(()) | Err(ctrlc::Error::MultipleHandlers) => Ok(()),
        Err(err) => Err(anyhow::Error::new(err).context("handling termination signals")),
    }
}

fn event_loop(
    terminal: &mut DefaultTerminal,
    runtime: &mut Runtime,
    messages: &Receiver<io::Result<Msg>>,
    initial: Option<Query>,
) -> anyhow::Result<()> {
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
