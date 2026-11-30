//! Side effects, and the runner that carries them out.

use std::io::{self, Write};
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

use crossterm::clipboard::CopyToClipboard;
use crossterm::execute;
use rxv_core::{Arxiv, ArxivId, Overwrite, Query, QueryResult, browser_command};

use crate::download::Downloads;
use crate::update::Msg;

/// Work for the runner. Replies come back as [`Msg`]s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Fetch the results for `query`; reply with [`Msg::Listed`].
    Fetch(u64, Query),
    /// Fetch arXiv's BibTeX entry; reply with [`Msg::Bibtex`].
    FetchBibtex(ArxivId),
    /// Put text on the terminal's clipboard.
    Copy(String),
    OpenUrl(String),
    /// Queue a PDF download into the launch directory; progress comes as
    /// [`Msg::Download`].
    Download(ArxivId, Overwrite),
    CancelDownloads,
    Quit,
}

/// Where messages for [`crate::update::update`] go. A terminal read error ends the browser.
pub type Inbox = Sender<io::Result<Msg>>;

pub type Fetcher = dyn FnMut(&Query) -> anyhow::Result<QueryResult> + Send;

/// Where [`Effect::Fetch`] gets its results.
pub enum Lists {
    /// From arXiv, spaced along with the other requests to it.
    Arxiv,
    /// From a fetcher that does any spacing it needs.
    Custom(Box<Fetcher>),
}

/// arXiv asks for this gap between requests.
const REQUEST_GAP: Duration = Duration::from_secs(3);

/// Keeps requests at least `gap` apart.
struct Pacer {
    gap: Duration,
    last: Option<Instant>,
}

impl Pacer {
    fn new(gap: Duration) -> Self {
        Self { gap, last: None }
    }

    fn run<T>(&mut self, request: impl FnOnce() -> T) -> T {
        if let Some(last) = self.last {
            std::thread::sleep(self.gap.saturating_sub(last.elapsed()));
        }
        let result = request();
        self.last = Some(Instant::now());
        result
    }
}

/// Dropping it waits for running downloads to stop.
pub struct Runtime {
    inbox: Inbox,
    metadata: Sender<Job>,
    downloads: Downloads,
}

impl Runtime {
    pub fn new(inbox: Inbox, lists: Lists) -> Self {
        Self {
            metadata: spawn_metadata_worker(inbox.clone(), lists),
            downloads: Downloads::start(Arc::new(Arxiv::new()), PathBuf::new(), inbox.clone()),
            inbox,
        }
    }

    /// Waits for running downloads to stop. A cancelled one stops at its next chunk,
    /// or when its read times out.
    pub fn finish(self) {
        drop(self);
    }

    /// Carries out `effect`; [`ControlFlow::Break`] means quit.
    pub fn run(&mut self, effect: Effect) -> ControlFlow<()> {
        match effect {
            Effect::Fetch(seq, query) => self.queue(Job::List(seq, query)),
            Effect::FetchBibtex(id) => self.queue(Job::Bibtex(id)),
            Effect::Copy(text) => {
                let mut stdout = io::stdout();
                let copied = execute!(stdout, CopyToClipboard::to_clipboard_from(text))
                    .and_then(|()| stdout.flush());
                if let Err(err) = copied {
                    self.fail(format!("copying: {err}"));
                }
            }
            Effect::OpenUrl(url) => self.open(url),
            Effect::Download(id, overwrite) => self.downloads.push(id, overwrite),
            Effect::CancelDownloads => self.downloads.cancel(),
            Effect::Quit => return ControlFlow::Break(()),
        }
        ControlFlow::Continue(())
    }

    fn queue(&self, job: Job) {
        if self.metadata.send(job).is_err() {
            self.fail("the metadata worker stopped".into());
        }
    }

    /// Runs the browser in the background, so a slow one never blocks the screen.
    fn open(&self, url: String) {
        let inbox = self.inbox.clone();
        std::thread::spawn(move || {
            let mut command = browser_command(&url);
            let program = command.get_program().to_string_lossy().into_owned();
            let failure = match command
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
            {
                Ok(status) if status.success() => return,
                Ok(status) => format!("`{program}` failed to open {url} ({status})"),
                Err(err) => format!("running `{program}` to open {url}: {err}"),
            };
            let _ = inbox.send(Ok(Msg::Failed(failure)));
        });
    }

    fn fail(&self, message: String) {
        let _ = self.inbox.send(Ok(Msg::Failed(message)));
    }
}

/// A request for the metadata worker.
enum Job {
    List(u64, Query),
    Bibtex(ArxivId),
}

/// One thread runs list and BibTeX requests in order. It stops when the returned
/// sender is dropped.
fn spawn_metadata_worker(inbox: Inbox, mut lists: Lists) -> Sender<Job> {
    let (jobs, queue) = mpsc::channel();
    std::thread::spawn(move || {
        let arxiv = Arxiv::new();
        let mut pacer = Pacer::new(REQUEST_GAP);
        for job in queue {
            let msg = match job {
                Job::List(seq, query) => Msg::Listed {
                    seq,
                    result: match &mut lists {
                        Lists::Arxiv => pacer.run(|| arxiv.list(&query)).map_err(Into::into),
                        Lists::Custom(fetch) => fetch(&query),
                    },
                },
                Job::Bibtex(id) => Msg::Bibtex {
                    result: pacer.run(|| arxiv.bibtex(&id)),
                    id,
                },
            };
            if inbox.send(Ok(msg)).is_err() {
                break;
            }
        }
    });
    jobs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paces_requests_apart() {
        let gap = Duration::from_millis(50);
        let mut pacer = Pacer::new(gap);
        let first = pacer.run(Instant::now);
        let second = pacer.run(Instant::now);
        assert!(second - first >= gap);
    }
}
