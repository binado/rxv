use std::{
    collections::HashMap,
    future::Future,
    sync::{Arc, Mutex},
    time::Duration,
};

use rxv_core::{
    Artifact, ArxivId, AsyncArxiv, SearchOptions,
    metadata::{AnnouncementFeed, Paper, SearchPage},
};
use tokio::{
    sync::{mpsc, oneshot},
    task::{AbortHandle, JoinSet},
    time::{Instant, sleep_until, timeout},
};

use super::ApiError;

const CAPACITY: usize = 64;
/// Counted apart from [`CAPACITY`], so that downloads cannot crowd out metadata.
const DOWNLOAD_CAPACITY: usize = 8;
const MAX_BACKOFF: Duration = Duration::from_secs(5 * 60);
const CACHE_CAPACITY: usize = 256;
const CACHE_TTL: Duration = Duration::from_secs(15 * 60);
const INTERVAL: Duration = Duration::from_secs(3);
const FETCH_TIMEOUT: Duration = Duration::from_secs(2 * 60);
const MAX_ARTIFACT_BYTES: usize = 20 * 1024 * 1024;

#[derive(Clone, PartialEq, Eq, Hash)]
enum Request {
    Search(String, u32, SearchOptions),
    Papers(Vec<ArxivId>),
    Feed(String),
    Download(ArxivId, Artifact),
}

#[derive(Clone)]
enum Reply {
    Search(Arc<SearchPage>),
    Papers(Arc<Vec<Paper>>),
    Feed(Arc<AnnouncementFeed>),
    Download(Arc<Vec<u8>>),
}

impl Request {
    fn is_download(&self) -> bool {
        matches!(self, Self::Download(..))
    }

    async fn fetch(self, upstream: &AsyncArxiv) -> Result<Reply, ApiError> {
        Ok(match self {
            Self::Search(query, start, opts) => {
                Reply::Search(Arc::new(upstream.search_page(&query, start, opts).await?))
            }
            Self::Papers(ids) => Reply::Papers(Arc::new(upstream.paper_batch(&ids).await?)),
            Self::Feed(category) => {
                Reply::Feed(Arc::new(upstream.announcement_feed(&category).await?))
            }
            Self::Download(id, artifact) => Reply::Download(Arc::new(
                upstream.download(&id, artifact, MAX_ARTIFACT_BYTES).await?,
            )),
        })
    }
}

type Outcome = Result<Reply, ApiError>;
type Waiters = Vec<oneshot::Sender<Outcome>>;

#[derive(Default)]
struct Pending {
    stopped: bool,
    requests: HashMap<Request, Waiters>,
    feeds: HashMap<String, (Instant, Reply)>,
}

impl Pending {
    /// Drops `request` if every caller waiting for it has gone.
    fn discard_if_abandoned(&mut self, request: &Request) -> bool {
        let abandoned = self
            .requests
            .get(request)
            .is_none_or(|waiters| waiters.iter().all(oneshot::Sender::is_closed));
        if abandoned {
            self.requests.remove(request);
        }
        abandoned
    }
}

#[derive(Clone)]
pub(super) struct Scheduler {
    metadata: mpsc::Sender<Request>,
    downloads: mpsc::Sender<Request>,
    pending: Arc<Mutex<Pending>>,
    workers: [AbortHandle; 2],
}

impl Scheduler {
    pub(super) fn new(upstream: AsyncArxiv) -> Self {
        let upstream = Arc::new(upstream);
        Self::with_fetch(move |request| {
            let upstream = upstream.clone();
            async move { request.fetch(&upstream).await }
        })
    }

    fn with_fetch<F>(fetch: impl Fn(Request) -> F + Send + Sync + 'static) -> Self
    where
        F: Future<Output = Result<Reply, ApiError>> + Send + 'static,
    {
        let (metadata, metadata_queue) = mpsc::channel(CAPACITY);
        let (downloads, download_queue) = mpsc::channel(DOWNLOAD_CAPACITY);
        let pending = Arc::new(Mutex::new(Pending::default()));
        let pacer = Arc::new(Pacer::new());
        let fetch = Arc::new(fetch);
        let workers = [metadata_queue, download_queue].map(|queue| {
            tokio::spawn(run(queue, pending.clone(), pacer.clone(), fetch.clone())).abort_handle()
        });
        Self {
            metadata,
            downloads,
            pending,
            workers,
        }
    }

    pub(super) fn stop(&self) {
        let mut pending = self.pending.lock().unwrap();
        pending.stopped = true;
        self.workers.iter().for_each(AbortHandle::abort);
        pending.requests.clear();
    }

    pub(super) async fn search(
        &self,
        query: String,
        start: u32,
        opts: SearchOptions,
    ) -> Result<Arc<SearchPage>, ApiError> {
        match self.request(Request::Search(query, start, opts)).await? {
            Reply::Search(page) => Ok(page),
            _ => unreachable!("a search request gets a search reply"),
        }
    }

    /// One batch of paper metadata, in upstream order.
    pub(super) async fn paper_batch(&self, ids: Vec<ArxivId>) -> Result<Arc<Vec<Paper>>, ApiError> {
        match self.request(Request::Papers(ids)).await? {
            Reply::Papers(papers) => Ok(papers),
            _ => unreachable!("a papers request gets a papers reply"),
        }
    }

    pub(super) async fn feed(&self, category: String) -> Result<Arc<AnnouncementFeed>, ApiError> {
        match self.request(Request::Feed(category)).await? {
            Reply::Feed(feed) => Ok(feed),
            _ => unreachable!("a feed request gets a feed reply"),
        }
    }

    pub(super) async fn download(
        &self,
        id: ArxivId,
        artifact: Artifact,
    ) -> Result<Arc<Vec<u8>>, ApiError> {
        match self.request(Request::Download(id, artifact)).await? {
            Reply::Download(bytes) => Ok(bytes),
            _ => unreachable!("a download request gets a download reply"),
        }
    }

    async fn request(&self, request: Request) -> Outcome {
        let (reply, result) = oneshot::channel();
        {
            let mut pending = self.pending.lock().unwrap();
            if pending.stopped {
                return Err(ApiError::scheduler_stopped());
            }
            if let Request::Feed(category) = &request
                && let Some((expires, cached)) = pending.feeds.get(category)
                && Instant::now() < *expires
            {
                return Ok(cached.clone());
            }
            if let Some(waiters) = pending.requests.get_mut(&request) {
                waiters.push(reply);
            } else {
                let download = request.is_download();
                let (queue, capacity) = if download {
                    (&self.downloads, DOWNLOAD_CAPACITY)
                } else {
                    (&self.metadata, CAPACITY)
                };
                let admitted = pending
                    .requests
                    .keys()
                    .filter(|pending| pending.is_download() == download)
                    .count();
                if admitted >= capacity {
                    return Err(ApiError::queue_full());
                }
                queue
                    .try_send(request.clone())
                    .map_err(|error| match error {
                        mpsc::error::TrySendError::Full(_) => ApiError::queue_full(),
                        mpsc::error::TrySendError::Closed(_) => ApiError::scheduler_stopped(),
                    })?;
                pending.requests.insert(request, vec![reply]);
            }
        }
        result
            .await
            .unwrap_or_else(|_| Err(ApiError::scheduler_stopped()))
    }

    pub(super) fn is_stopped(&self) -> bool {
        self.pending.lock().unwrap().stopped
    }

    pub(super) fn is_idle(&self) -> bool {
        self.pending.lock().unwrap().requests.is_empty()
    }
}

/// Spaces the starts of all requests to arXiv, whichever lane they are in.
struct Pacer {
    next_start: Mutex<Instant>,
}

impl Pacer {
    fn new() -> Self {
        Self {
            next_start: Mutex::new(Instant::now()),
        }
    }

    /// Waits until a request may start, then claims that start if `wanted` still holds.
    async fn start(&self, wanted: impl FnOnce() -> bool) -> bool {
        loop {
            let due = *self.next_start.lock().unwrap();
            sleep_until(due).await;
            let mut next_start = self.next_start.lock().unwrap();
            let now = Instant::now();
            // Otherwise the other lane started first, or arXiv asked for a pause.
            if now >= *next_start {
                let wanted = wanted();
                if wanted {
                    *next_start = now + INTERVAL;
                }
                return wanted;
            }
        }
    }

    fn back_off(&self, pause: Duration) {
        let resume = Instant::now() + pause.min(MAX_BACKOFF);
        let mut next_start = self.next_start.lock().unwrap();
        *next_start = (*next_start).max(resume);
    }
}

/// One lane: fetches the requests in `queue` one at a time. Metadata and downloads have
/// a lane each, so that arXiv sees one metadata connection and a long download holds up
/// only other downloads.
async fn run<F>(
    mut queue: mpsc::Receiver<Request>,
    pending: Arc<Mutex<Pending>>,
    pacer: Arc<Pacer>,
    fetch: Arc<impl Fn(Request) -> F>,
) where
    F: Future<Output = Result<Reply, ApiError>> + Send + 'static,
{
    // Dropping the set, as aborting the worker does, cancels the fetch in flight.
    let mut fetches = JoinSet::new();
    while let Some(request) = queue.recv().await {
        let wanted = || !pending.lock().unwrap().discard_if_abandoned(&request);
        if !pacer.start(wanted).await {
            continue;
        }
        fetches.spawn(timeout(FETCH_TIMEOUT, fetch(request.clone())));
        let outcome = match fetches.join_next().await.expect("a fetch was spawned") {
            Ok(Ok(outcome)) => outcome,
            Ok(Err(_)) => Err(ApiError::upstream_timeout()),
            Err(panic) => Err(ApiError::fetch_failed(panic)),
        };

        if let Err(error) = &outcome
            && let Some(pause) = error.backoff
        {
            pacer.back_off(pause);
        }

        let waiters = {
            let mut pending = pending.lock().unwrap();
            if let (Request::Feed(category), Ok(reply)) = (&request, &outcome) {
                let now = Instant::now();
                pending.feeds.retain(|_, (expires, _)| now < *expires);
                if pending.feeds.len() >= CACHE_CAPACITY
                    && let Some(oldest) = pending
                        .feeds
                        .iter()
                        .min_by_key(|(_, (expires, _))| *expires)
                        .map(|(category, _)| category.clone())
                {
                    pending.feeds.remove(&oldest);
                }
                pending
                    .feeds
                    .insert(category.clone(), (now + CACHE_TTL, reply.clone()));
            }
            pending.requests.remove(&request).unwrap_or_default()
        };
        for waiter in waiters {
            let _ = waiter.send(outcome.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{sync::Notify, task::yield_now, time::advance};

    fn no_papers() -> Reply {
        Reply::Papers(Arc::default())
    }

    fn download(number: usize) -> Request {
        let id = format!("2601.{number:05}").parse().unwrap();
        Request::Download(id, Artifact::Pdf)
    }

    /// A scheduler that reports each fetch as it starts. Those equal to one in `held`
    /// then wait to be released.
    fn holding<const N: usize>(
        held: [Request; N],
    ) -> (
        Scheduler,
        mpsc::UnboundedReceiver<(Request, Instant)>,
        Arc<Notify>,
    ) {
        let (started, starts) = mpsc::unbounded_channel();
        let release = Arc::new(Notify::new());
        let scheduler = Scheduler::with_fetch({
            let release = release.clone();
            move |job| {
                let (started, release) = (started.clone(), release.clone());
                let hold = held.contains(&job);
                async move {
                    assert!(started.send((job, Instant::now())).is_ok());
                    if hold {
                        release.notified().await;
                    }
                    Ok(no_papers())
                }
            }
        });
        (scheduler, starts, release)
    }

    #[tokio::test(start_paused = true)]
    async fn a_running_download_holds_up_only_other_downloads() {
        let (scheduler, mut starts, release) = holding([download(1)]);
        let running = admit(&scheduler, download(1)).await;
        let (_, download_start) = starts.recv().await.unwrap();
        let queued = admit(&scheduler, download(2)).await;
        let feed_job = Request::Feed("cs.LG".into());
        let feed = admit(&scheduler, feed_job.clone()).await;

        let (job, feed_start) = starts.recv().await.unwrap();
        assert!(job == feed_job);
        assert_eq!(feed_start - download_start, INTERVAL);
        assert!(feed.await.unwrap().is_ok());
        advance(INTERVAL * 2).await;
        assert!(starts.try_recv().is_err(), "two downloads ran at once");

        release.notify_one();
        assert!(starts.recv().await.unwrap().0 == download(2));
        for handle in [running, queued] {
            assert!(handle.await.unwrap().is_ok());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn skips_jobs_that_every_caller_abandoned() {
        let (scheduler, mut starts, release) = holding([download(0)]);
        let first = admit(&scheduler, download(0)).await;
        starts.recv().await.unwrap();
        let abandoned = admit(&scheduler, download(1)).await;
        let partly_abandoned = admit(&scheduler, download(2)).await;
        let remaining = admit(&scheduler, download(2)).await;
        for handle in [abandoned, partly_abandoned] {
            handle.abort();
            assert!(handle.await.is_err());
        }
        release.notify_one();
        assert!(starts.recv().await.unwrap().0 == download(2));
        assert!(first.await.unwrap().is_ok());
        assert!(remaining.await.unwrap().is_ok());
        assert!(scheduler.is_idle());
    }

    #[tokio::test(start_paused = true)]
    async fn a_full_download_queue_still_admits_metadata() {
        let (scheduler, mut starts, _release) = holding([download(0)]);
        let _running = admit(&scheduler, download(0)).await;
        starts.recv().await.unwrap();
        let mut waiting = Vec::new();
        for number in 1..DOWNLOAD_CAPACITY {
            waiting.push(admit(&scheduler, download(number)).await);
        }
        let result = scheduler.request(download(DOWNLOAD_CAPACITY)).await;
        assert!(matches!(result, Err(error) if error.body.code == "queue_full"));
        let feed = scheduler.request(Request::Feed("cs.LG".into())).await;
        assert!(feed.is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn waits_as_long_as_arxiv_asks_before_the_next_fetch() {
        for (asked, waited) in [
            (Duration::from_secs(60), Duration::from_secs(60)),
            (Duration::MAX, MAX_BACKOFF),
        ] {
            let scheduler = Scheduler::with_fetch(move |job| async move {
                match job {
                    Request::Feed(category) if category == "throttled" => {
                        Err(ApiError::from(rxv_core::Error::Throttled {
                            status: 429,
                            retry_after: Some(asked),
                        }))
                    }
                    _ => Ok(no_papers()),
                }
            });
            let start = Instant::now();
            let result = scheduler.request(Request::Feed("throttled".into())).await;
            assert!(matches!(result, Err(error) if error.body.code == "upstream_throttled"));
            assert!(scheduler.request(download(1)).await.is_ok());
            assert!(start.elapsed() >= waited);
            assert!(start.elapsed() < waited + INTERVAL);
        }
    }

    async fn admit(scheduler: &Scheduler, job: Request) -> tokio::task::JoinHandle<Outcome> {
        let scheduler = scheduler.clone();
        let handle = tokio::spawn(async move { scheduler.request(job).await });
        yield_now().await;
        handle
    }

    #[tokio::test(start_paused = true)]
    async fn batches_yield_to_search_and_duplicate_waiters_share_a_fetch() {
        let (started, mut starts) = mpsc::unbounded_channel();
        let release = Arc::new(Notify::new());
        let scheduler = Scheduler::with_fetch({
            let release = release.clone();
            move |job| {
                let (started, release) = (started.clone(), release.clone());
                async move {
                    let wait =
                        matches!(&job, Request::Papers(ids) if ids[0].as_str() == "1602.03837");
                    started.send((job, Instant::now())).unwrap();
                    if wait {
                        release.notified().await;
                    }
                    Ok(no_papers())
                }
            }
        });

        let first_batch = Request::Papers(vec!["1602.03837".parse().unwrap()]);
        let first = admit(&scheduler, first_batch.clone()).await;
        let (first_job, first_start) = starts.recv().await.unwrap();
        assert!(first_job == first_batch);

        let duplicate = admit(&scheduler, first_batch).await;
        let search_job = Request::Search("ti:gravity".into(), 0, SearchOptions::default());
        let search = admit(&scheduler, search_job.clone()).await;
        assert_eq!(scheduler.pending.lock().unwrap().requests.len(), 2);
        first.abort();
        release.notify_one();
        assert!(duplicate.await.unwrap().is_ok());

        let next_batch = Request::Papers(vec!["1706.03762".parse().unwrap()]);
        let second = admit(&scheduler, next_batch.clone()).await;

        let (job, search_start) = starts.recv().await.unwrap();
        assert!(job == search_job);
        assert!(search_start - first_start >= INTERVAL);
        assert!(search.await.unwrap().is_ok());

        let (job, second_start) = starts.recv().await.unwrap();
        assert!(job == next_batch);
        assert!(second_start - search_start >= INTERVAL);
        assert!(second.await.unwrap().is_ok());
        assert!(scheduler.is_idle());
    }

    #[tokio::test(start_paused = true)]
    async fn rejects_new_jobs_when_full() {
        let (started, mut starts) = mpsc::unbounded_channel();
        let release = Arc::new(Notify::new());
        let scheduler = Scheduler::with_fetch({
            let release = release.clone();
            move |job| {
                let (started, release) = (started.clone(), release.clone());
                async move {
                    if matches!(&job, Request::Feed(category) if category == "first") {
                        started.send(()).unwrap();
                        release.notified().await;
                    }
                    Ok(no_papers())
                }
            }
        });
        let first = admit(&scheduler, Request::Feed("first".into())).await;
        starts.recv().await.unwrap();
        let mut waiting = Vec::new();
        for i in 1..CAPACITY {
            waiting.push(admit(&scheduler, Request::Feed(format!("feed-{i}"))).await);
        }
        let result = scheduler.request(Request::Feed("overflow".into())).await;
        assert!(matches!(result, Err(error) if error.body.code == "queue_full"));
        release.notify_one();
        assert!(first.await.unwrap().is_ok());
        for waiter in waiting {
            waiter.abort();
        }
    }

    #[tokio::test(start_paused = true)]
    async fn survives_panicking_and_stalled_fetches() {
        let scheduler = Scheduler::with_fetch(|job| async move {
            match job {
                Request::Feed(category) if category == "panic" => panic!("broken parser"),
                Request::Feed(category) if category == "stall" => std::future::pending().await,
                _ => Ok(no_papers()),
            }
        });
        for (category, code) in [("panic", "internal_error"), ("stall", "upstream_timeout")] {
            let result = scheduler.request(Request::Feed(category.into())).await;
            assert!(matches!(result, Err(error) if error.body.code == code));
            assert!(scheduler.is_idle());
        }
        scheduler
            .request(Request::Feed("cs.LG".into()))
            .await
            .ok()
            .unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn expires_cached_feeds() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let fetches = Arc::new(AtomicUsize::new(0));
        let scheduler = Scheduler::with_fetch({
            let fetches = fetches.clone();
            move |_| {
                fetches.fetch_add(1, Ordering::Relaxed);
                std::future::ready(Ok(no_papers()))
            }
        });
        let feed = Request::Feed("cs.LG".into());
        assert!(scheduler.request(feed.clone()).await.is_ok());
        assert!(scheduler.request(feed.clone()).await.is_ok());
        assert_eq!(fetches.load(Ordering::Relaxed), 1);

        advance(CACHE_TTL).await;
        assert!(scheduler.request(feed).await.is_ok());
        assert_eq!(fetches.load(Ordering::Relaxed), 2);
    }
}
