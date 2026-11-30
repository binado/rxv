use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use rxv_core::{
    Arxiv, ArxivId, SearchOptions,
    metadata::{AnnouncementFeed, Paper, SearchPage},
};
use tokio::{
    sync::{mpsc, oneshot},
    time::{Instant, sleep_until},
};

use super::ApiError;

const CAPACITY: usize = 64;
const CACHE_CAPACITY: usize = 256;
const CACHE_TTL: Duration = Duration::from_secs(15 * 60);
const INTERVAL: Duration = Duration::from_secs(3);

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) enum Request {
    Search(String, u32, SearchOptions),
    Papers(Vec<ArxivId>),
    Feed(String),
}

pub(super) enum Reply {
    Search(SearchPage),
    Papers(Vec<Paper>),
    Feed(AnnouncementFeed),
}

impl Request {
    fn fetch(self, upstream: &Arxiv) -> Result<Reply, ApiError> {
        Ok(match self {
            Self::Search(query, start, opts) => {
                Reply::Search(upstream.search_page(&query, start, opts)?)
            }
            Self::Papers(ids) => Reply::Papers(upstream.paper_batch(&ids)?),
            Self::Feed(category) => Reply::Feed(upstream.announcement_feed(&category)?),
        })
    }
}

type Outcome = Result<Arc<Reply>, ApiError>;
type Waiters = Vec<oneshot::Sender<Outcome>>;

#[derive(Default)]
struct Pending {
    requests: HashMap<Request, Waiters>,
    feeds: HashMap<String, (Instant, Arc<Reply>)>,
}

#[derive(Clone)]
pub(super) struct Scheduler {
    jobs: mpsc::Sender<Request>,
    pending: Arc<Mutex<Pending>>,
}

impl Scheduler {
    pub(super) fn new(upstream: Arxiv) -> Self {
        let upstream = Arc::new(upstream);
        Self::with_fetch(move |request| request.fetch(&upstream))
    }

    fn with_fetch(
        fetch: impl Fn(Request) -> Result<Reply, ApiError> + Send + Sync + 'static,
    ) -> Self {
        let (jobs, queue) = mpsc::channel(CAPACITY);
        let pending = Arc::new(Mutex::new(Pending::default()));
        tokio::spawn(run(queue, pending.clone(), Arc::new(fetch)));
        Self { jobs, pending }
    }

    pub(super) async fn request(&self, request: Request) -> Outcome {
        let (reply, result) = oneshot::channel();
        {
            let mut pending = self.pending.lock().unwrap();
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

    pub(super) fn is_idle(&self) -> bool {
        self.pending.lock().unwrap().requests.is_empty()
    }
}

async fn run(
    mut queue: mpsc::Receiver<Request>,
    pending: Arc<Mutex<Pending>>,
    fetch: Arc<impl Fn(Request) -> Result<Reply, ApiError> + Send + Sync + 'static>,
) {
    let mut next_start = Instant::now();
    while let Some(request) = queue.recv().await {
        sleep_until(next_start).await;
        let job = request.clone();
        let fetch = fetch.clone();
        let (start, outcome) = tokio::task::spawn_blocking(move || {
            let start = Instant::now();
            (start, fetch(job).map(Arc::new))
        })
        .await
        .unwrap_or_else(|_| (Instant::now(), Err(ApiError::scheduler_stopped())));
        next_start = start + INTERVAL;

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
    use std::sync::mpsc as blocking;
    use tokio::{task::yield_now, time::advance};

    async fn admit(scheduler: &Scheduler, job: Request) -> tokio::task::JoinHandle<Outcome> {
        let scheduler = scheduler.clone();
        let handle = tokio::spawn(async move { scheduler.request(job).await });
        yield_now().await;
        handle
    }

    #[tokio::test(start_paused = true)]
    async fn batches_yield_to_search_and_duplicate_waiters_share_a_fetch() {
        let (started, mut starts) = mpsc::unbounded_channel();
        let (release, gate) = blocking::channel();
        let gate = Mutex::new(gate);
        let scheduler = Scheduler::with_fetch(move |job| {
            let wait = matches!(&job, Request::Papers(ids) if ids[0].as_str() == "1602.03837");
            started.send((job, Instant::now())).unwrap();
            if wait {
                gate.lock().unwrap().recv().unwrap();
            }
            Ok(Reply::Papers(Vec::new()))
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
        release.send(()).unwrap();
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
        let (release, gate) = blocking::channel();
        let gate = Mutex::new(gate);
        let scheduler = Scheduler::with_fetch(move |job| {
            if matches!(&job, Request::Feed(category) if category == "first") {
                started.send(()).unwrap();
                let _ = gate.lock().unwrap().recv();
            }
            Ok(Reply::Papers(Vec::new()))
        });
        let first = admit(&scheduler, Request::Feed("first".into())).await;
        starts.recv().await.unwrap();
        let mut waiting = Vec::new();
        for i in 1..CAPACITY {
            waiting.push(admit(&scheduler, Request::Feed(format!("feed-{i}"))).await);
        }
        let result = scheduler.request(Request::Feed("overflow".into())).await;
        assert!(matches!(result, Err(error) if error.body.code == "queue_full"));
        release.send(()).unwrap();
        first.await.unwrap().unwrap();
        for waiter in waiting {
            waiter.abort();
        }
    }

    #[tokio::test(start_paused = true)]
    async fn expires_cached_feeds() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let fetches = Arc::new(AtomicUsize::new(0));
        let scheduler = Scheduler::with_fetch({
            let fetches = fetches.clone();
            move |_| {
                fetches.fetch_add(1, Ordering::Relaxed);
                Ok(Reply::Papers(Vec::new()))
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
