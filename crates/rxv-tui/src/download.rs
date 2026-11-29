//! The PDF download queue: a few worker threads sharing one queue.

use std::collections::VecDeque;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rxv_core::{Artifact, Arxiv, ArxivId, Destination, Error, Overwrite};

use crate::effect::Inbox;
use crate::update::{DownloadEvent, Msg};

/// How many downloads run at once.
const MAX_PARALLEL: usize = 2;
/// How long the queue waits after arXiv says it is busy.
const BUSY_PAUSE: Duration = Duration::from_secs(60);
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// Saves PDFs into a directory in the background, reporting each step as a
/// [`Msg::Download`]. Dropping it waits for the workers to finish their current download.
pub struct Downloads {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
}

struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
    cancel: AtomicBool,
}

#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    paused_until: Option<Instant>,
    closed: bool,
}

struct Job {
    id: ArxivId,
    overwrite: Overwrite,
}

impl Downloads {
    pub fn start(arxiv: Arc<Arxiv>, dir: PathBuf, inbox: Inbox) -> Self {
        let shared = Arc::new(Shared {
            queue: Mutex::default(),
            wake: Condvar::new(),
            cancel: AtomicBool::new(false),
        });
        let workers = (0..MAX_PARALLEL)
            .map(|_| {
                let worker = Worker {
                    shared: shared.clone(),
                    arxiv: arxiv.clone(),
                    dest: Destination::Dir(dir.clone()),
                    inbox: inbox.clone(),
                };
                std::thread::spawn(move || worker.run())
            })
            .collect();
        Self { shared, workers }
    }

    pub fn push(&self, id: ArxivId, overwrite: Overwrite) {
        self.shared.lock().jobs.push_back(Job { id, overwrite });
        self.shared.wake.notify_one();
    }

    /// Drops queued jobs and stops running ones, which leave no file behind.
    pub fn cancel(&self) {
        self.shared.cancel.store(true, Ordering::Relaxed);
        self.shared.lock().jobs.clear();
    }
}

impl Drop for Downloads {
    fn drop(&mut self) {
        self.shared.lock().closed = true;
        self.shared.wake.notify_all();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

struct Worker {
    shared: Arc<Shared>,
    arxiv: Arc<Arxiv>,
    dest: Destination,
    inbox: Inbox,
}

impl Worker {
    fn run(self) {
        while let Some(job) = self.next() {
            self.send(&job.id, DownloadEvent::Started);
            match self.save(&job) {
                Err(Error::Http(429 | 503)) => {
                    let id = job.id.clone();
                    let mut queue = self.shared.lock();
                    queue.jobs.push_front(job);
                    queue.paused_until = Some(Instant::now() + BUSY_PAUSE);
                    drop(queue);
                    self.send(&id, DownloadEvent::Requeued);
                }
                result => self.send(&job.id, DownloadEvent::Finished(result)),
            }
        }
    }

    /// Waits for a job, or `None` once the queue closes.
    fn next(&self) -> Option<Job> {
        let mut queue = self.shared.lock();
        loop {
            if queue.closed {
                return None;
            }
            if let Some(until) = queue.paused_until {
                let now = Instant::now();
                if until > now {
                    queue = self
                        .shared
                        .wake
                        .wait_timeout(queue, until - now)
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .0;
                    continue;
                }
                queue.paused_until = None;
            }
            if let Some(job) = queue.jobs.pop_front() {
                return Some(job);
            }
            queue = self
                .shared
                .wake
                .wait(queue)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }

    fn save(&self, job: &Job) -> rxv_core::Result<PathBuf> {
        let mut last: Option<Instant> = None;
        self.arxiv.save(
            &job.id,
            Artifact::Pdf,
            &self.dest,
            job.overwrite,
            |progress| {
                if self.shared.cancel.load(Ordering::Relaxed) {
                    return ControlFlow::Break(());
                }
                if last.is_none_or(|last| last.elapsed() >= PROGRESS_INTERVAL) {
                    last = Some(Instant::now());
                    self.send(
                        &job.id,
                        DownloadEvent::Progress {
                            received: progress.received,
                            total: progress.total,
                        },
                    );
                }
                ControlFlow::Continue(())
            },
        )
    }

    fn send(&self, id: &ArxivId, event: DownloadEvent) {
        let _ = self.inbox.send(Ok(Msg::Download {
            id: id.clone(),
            event,
        }));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{self, Receiver};

    use rxv_core::testing::{MockServer, Reply};

    use super::*;

    const ID: &str = "2601.00001v1";

    type Messages = Receiver<std::io::Result<Msg>>;

    fn start(reply: Reply) -> (MockServer, tempfile::TempDir, Downloads, Messages) {
        let server = MockServer::start(vec![(format!("/pdf/{ID}"), reply)]);
        let dir = tempfile::tempdir().unwrap();
        let (inbox, messages) = mpsc::channel();
        let arxiv = Arc::new(Arxiv::with_base_url(&server.url));
        let downloads = Downloads::start(arxiv, dir.path().into(), inbox);
        (server, dir, downloads, messages)
    }

    /// The next event, skipping progress.
    fn next_event(messages: &Messages) -> DownloadEvent {
        loop {
            let msg = messages
                .recv_timeout(Duration::from_secs(10))
                .unwrap()
                .unwrap();
            let Msg::Download { id, event } = msg else {
                panic!("unexpected {msg:?}");
            };
            assert_eq!(id.as_str(), ID);
            if !matches!(event, DownloadEvent::Progress { .. }) {
                return event;
            }
        }
    }

    #[test]
    fn saves_the_pdf_into_the_directory() {
        let pdf = Reply::bytes(200, "application/pdf", b"%PDF-1.5\n".to_vec());
        let (_server, dir, downloads, messages) = start(pdf);
        downloads.push(ID.parse().unwrap(), Overwrite::Never);
        assert!(matches!(next_event(&messages), DownloadEvent::Started));
        let DownloadEvent::Finished(Ok(path)) = next_event(&messages) else {
            panic!("the download failed");
        };
        assert_eq!(path, dir.path().join(format!("{ID}.pdf")));
        assert_eq!(std::fs::read(path).unwrap(), b"%PDF-1.5\n");

        downloads.push(ID.parse().unwrap(), Overwrite::Never);
        assert!(matches!(next_event(&messages), DownloadEvent::Started));
        assert!(matches!(
            next_event(&messages),
            DownloadEvent::Finished(Err(Error::Exists(_)))
        ));
    }

    #[test]
    fn a_busy_server_requeues_the_job() {
        let (server, _dir, downloads, messages) = start(Reply::status(503, "busy"));
        downloads.push(ID.parse().unwrap(), Overwrite::Never);
        assert!(matches!(next_event(&messages), DownloadEvent::Started));
        assert!(matches!(next_event(&messages), DownloadEvent::Requeued));
        let started = Instant::now();
        drop(downloads);
        assert!(started.elapsed() < BUSY_PAUSE, "dropping skips the pause");
        assert_eq!(server.requests().len(), 1);
    }
}
