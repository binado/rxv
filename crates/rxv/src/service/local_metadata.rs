use std::{
    thread,
    time::{Duration, Instant},
};

use anyhow::Result;
use rxv_core::{
    Announcement, ArxivId, ArxivMetadataClient, ArxivMetadataClientError, Paper, SearchOptions,
};
#[cfg(feature = "tui")]
use rxv_core::{Query, QueryResult};

use super::discovery::Discovery;

const STARTUP_TIMEOUT: Duration = Duration::from_secs(5);
const RELAUNCH_INTERVAL: Duration = Duration::from_millis(250);

pub(crate) struct LocalMetadata;

impl LocalMetadata {
    #[cfg(feature = "tui")]
    pub(crate) fn list(&self, query: &Query) -> Result<QueryResult> {
        match query {
            Query::Search { query, opts } => self.search(query, *opts).map(QueryResult::Papers),
            Query::Papers(ids) => self.papers(ids).map(QueryResult::Papers),
            Query::Feed { category } => {
                self.announcements(category).map(QueryResult::Announcements)
            }
        }
    }

    pub(crate) fn papers(&self, ids: &[ArxivId]) -> Result<Vec<Paper>> {
        Ok(call(|client| client.papers(ids))?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    pub(crate) fn search(&self, query: &str, opts: SearchOptions) -> Result<Vec<Paper>> {
        let page = call(|client| client.search_page(query, 0, opts))?;
        Ok(page.papers.into_iter().map(Into::into).collect())
    }

    pub(crate) fn announcements(&self, category: &str) -> Result<Vec<Announcement>> {
        let feed = call(|client| client.announcement_feed(category))?;
        Ok(feed.announcements.into_iter().map(Into::into).collect())
    }
}

fn call<T>(
    request: impl Fn(&ArxivMetadataClient) -> Result<T, ArxivMetadataClientError>,
) -> Result<T> {
    match request(&connect()?) {
        Err(error) if error.is_server_gone() => Ok(request(&connect()?)?),
        result => Ok(result?),
    }
}

/// The running server, or why there is none to use yet. Fails outright for a server
/// that is running but incompatible, which starting another cannot fix.
fn discover() -> Result<Result<ArxivMetadataClient, ArxivMetadataClientError>> {
    match ArxivMetadataClient::discover() {
        Err(error @ ArxivMetadataClientError::ProtocolMismatch { .. }) => Err(error.into()),
        result => Ok(result),
    }
}

pub(super) fn connect() -> Result<ArxivMetadataClient> {
    if let Ok(client) = discover()? {
        return Ok(client);
    }
    let discovery = Discovery::new()?;
    let mut child = discovery.launch()?;
    let mut launched = Instant::now();
    let deadline = launched + STARTUP_TIMEOUT;
    loop {
        let cause = match discover()? {
            Ok(client) => {
                thread::spawn(move || {
                    let _ = child.wait();
                });
                return Ok(client);
            }
            Err(cause) => cause,
        };
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                return Err(anyhow::Error::new(cause).context(format!(
                    "the local metadata server exited with {status}; see {}",
                    discovery.log_path().display()
                )));
            }
            // It found the lock taken. The holder may be a server on its way out,
            // so try again once it has had time to release it.
            if launched.elapsed() >= RELAUNCH_INTERVAL {
                child = discovery.launch()?;
                launched = Instant::now();
            }
        }
        if Instant::now() >= deadline {
            return Err(anyhow::Error::new(cause).context(format!(
                "the local metadata server did not become ready. Another rxv process may be \
                 stuck holding {}. See {}",
                discovery.lock_path().display(),
                discovery.log_path().display()
            )));
        }
        thread::sleep(Duration::from_millis(25));
    }
}
