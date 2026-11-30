use std::{
    collections::HashMap,
    future::Future,
    sync::{Arc, Mutex},
    time::Duration,
};

use rxv_core::{
    Artifact, ArxivId, AsyncArxivMetadata, SearchOptions,
    metadata::{AnnouncementFeed, Paper, SearchPage},
};
use tokio::{
    sync::{mpsc, oneshot},
    task::{AbortHandle, JoinSet},
    time::{Instant, sleep_until, timeout},
};

use super::ApiError;

const CAPACITY: usize = 64;
const CACHE_CAPACITY: usize = 256;
const CACHE_TTL: Duration = Duration::from_secs(15 * 60);
const INTERVAL: Duration = Duration::from_secs(3);
const FETCH_TIMEOUT: Duration = Duration::from_secs(2 * 60);
const MAX_ARTIFACT_BYTES: usize = 20 * 1024 * 1024;

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) enum Request {
    Search(String, u32, SearchOptions),
    Papers(Vec<ArxivId>),
    Feed(String),
    Download(ArxivId, Artifact),
}

pub(super) enum Reply {
    Search(SearchPage),
    Papers(Vec<Paper>),
    Feed(AnnouncementFeed),
    Download(Vec<u8>),
}

impl Request {
    async fn fetch(self, upstream: &AsyncArxivMetadata) -> Result<Reply, ApiError> {
        Ok(match self {
            Self::Search(query, start, opts) => {
                Reply::Search(upstream.search_page(&query, start, opts).await?)
            }
            Self::Papers(ids) => Reply::Papers(upstream.paper_batch(&ids).await?),
            Self::Feed(category) => Reply::Feed(upstream.announcement_feed(&category).await?),
            Self::Download(id, artifact) => {
                Reply::Download(upstream.download(&id, artifact, MAX_ARTIFACT_BYTES).await?)
            }
        })
    }
}

type Outcome = Result<Arc<Reply>, ApiError>;
type Waiters = Vec<oneshot::Sender<Outcome>>;

#[derive(Default)]
struct Pending {
    stopped: bool,
    requests: HashMap<Request, Waiters>,
    feeds: HashMap<String, (Instant, Arc<Reply>)>,
}

#[derive(Clone)]
pub(super) struct Scheduler {
    jobs: mpsc::Sender<Request>,
    pending: Arc<Mutex<Pending>>,
    worker: AbortHandle,
}

impl Scheduler {
    pub(super) fn new(upstream: AsyncArxivMetadata) -> Self {
        let upstream = Arc::new(upstream);
        Self::with_fetch(move |request| {
            let upstream = upstream.clone();
            async move { request.fetch(&upstream).await }
        })
    }

    fn with_fetch<F>(fetch: impl Fn(Request) -> F + Send + 'static) -> Self
    where
        F: Future<Output = Result<Reply, ApiError>> + Send + 'static,
    {
        let (jobs, queue) = mpsc::channel(CAPACITY);
        let pending = Arc::new(Mutex::new(Pending::default()));
        let worker = tokio::spawn(run(queue, pending.clone(), fetch)).abort_handle();
        Self {
            jobs,
            pending,
            worker,
        }
    }

    pub(super) fn stop(&self) {
        let mut pending = self.pending.lock().unwrap();
        pending.stopped = true;
        self.worker.abort();
        pending.requests.clear();
    }

    pub(super) async fn request(&self, request: Request) -> Outcome {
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
                if pending.requests.len() >= CAPACITY {
                    return Err(ApiError::queue_full());
                }
                self.jobs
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

async fn run<F>(
    mut queue: mpsc::Receiver<Request>,
    pending: Arc<Mutex<Pending>>,
    fetch: impl Fn(Request) -> F,
) where
    F: Future<Output = Result<Reply, ApiError>> + Send + 'static,
{
    let mut next_start = Instant::now();
    // Dropping the set, as aborting the worker does, cancels the fetch in flight.
    let mut fetches = JoinSet::new();
    while let Some(request) = queue.recv().await {
        sleep_until(next_start).await;
        next_start = Instant::now() + INTERVAL;
        fetches.spawn(timeout(FETCH_TIMEOUT, fetch(request.clone())));
        let outcome = match fetches.join_next().await.expect("a fetch was spawned") {
            Ok(Ok(outcome)) => outcome.map(Arc::new),
            Ok(Err(_)) => Err(ApiError::upstream_timeout()),
            Err(panic) => Err(ApiError::fetch_failed(panic)),
        };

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
                    Ok(Reply::Papers(Vec::new()))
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
        duplicate.await.unwrap().unwrap();

        let next_batch = Request::Papers(vec!["1706.03762".parse().unwrap()]);
        let second = admit(&scheduler, next_batch.clone()).await;

        let (job, search_start) = starts.recv().await.unwrap();
        assert!(job == search_job);
        assert!(search_start - first_start >= INTERVAL);
        search.await.unwrap().unwrap();

        let (job, second_start) = starts.recv().await.unwrap();
        assert!(job == next_batch);
        assert!(second_start - search_start >= INTERVAL);
        second.await.unwrap().unwrap();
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
                    Ok(Reply::Papers(Vec::new()))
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
        first.await.unwrap().unwrap();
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
                _ => Ok(Reply::Papers(Vec::new())),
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
                std::future::ready(Ok(Reply::Papers(Vec::new())))
            }
        });
        let feed = Request::Feed("cs.LG".into());
        scheduler.request(feed.clone()).await.unwrap();
        scheduler.request(feed.clone()).await.unwrap();
        assert_eq!(fetches.load(Ordering::Relaxed), 1);

        advance(CACHE_TTL).await;
        scheduler.request(feed).await.unwrap();
        assert_eq!(fetches.load(Ordering::Relaxed), 2);
    }
}
