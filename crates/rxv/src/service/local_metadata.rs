use std::{
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, bail};
use rxv_core::{
    Announcement, ArxivId, ArxivMetadataClient, ArxivMetadataClientError, Paper, SearchOptions,
};
#[cfg(feature = "tui")]
use rxv_core::{Query, QueryResult};

use super::discovery::{self, Discovery};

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
    let discovery = Discovery::new()?;
    match request(&connect(&discovery)?) {
        Err(error) if error.is_disconnected() => Ok(request(&connect(&discovery)?)?),
        result => Ok(result?),
    }
}

fn connect(discovery: &Discovery) -> Result<ArxivMetadataClient> {
    if let Some(client) = ready(discovery) {
        return Ok(client);
    }
    let mut child = discovery::launch()?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(client) = ready(discovery) {
            thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(client);
        }
        if let Some(status) = child.try_wait()?
            && !status.success()
        {
            bail!("the local metadata server exited with {status}; run rxv serve to see the error");
        }
        if Instant::now() >= deadline {
            bail!("the local metadata server did not become ready; run rxv serve to see the error");
        }
        thread::sleep(Duration::from_millis(25));
    }
}

fn ready(discovery: &Discovery) -> Option<ArxivMetadataClient> {
    let endpoint = discovery.read()?;
    let client = ArxivMetadataClient::new(endpoint.address, &endpoint.token).ok()?;
    client.is_ready().then_some(client)
}
