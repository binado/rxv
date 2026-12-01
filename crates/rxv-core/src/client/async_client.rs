use super::{
    ANNOUNCEMENTS_URL, API_URL, AnnouncementFeed, Artifact, ArxivId, CONNECT_TIMEOUT, Error,
    MAX_FEED_BYTES, MetadataUrls, READ_TIMEOUT, Result, SITE_URL, SearchOptions, SearchPage,
    USER_AGENT, body_too_large, metadata, parse_announcements, parse_feed, parse_feed_response,
    site_redirects,
};
use std::time::Duration;

use reqwest::header;

/// Async client for arXiv metadata and bounded artifact downloads.
///
/// The caller schedules requests to follow arXiv's limits.
pub struct AsyncArxiv {
    metadata_client: reqwest::Client,
    site_client: reqwest::Client,
    site_url: String,
    urls: MetadataUrls,
}

impl AsyncArxiv {
    /// Talks to arXiv. With the `testing` feature, `RXV_ARXIV_TEST_URL` replaces all hosts.
    pub fn new() -> Result<Self> {
        #[cfg(feature = "testing")]
        if let Ok(url) = std::env::var("RXV_ARXIV_TEST_URL")
            && !url.is_empty()
        {
            return Self::build(&url, &url, &url);
        }
        Self::build(SITE_URL, API_URL, ANNOUNCEMENTS_URL)
    }

    /// Sends every request to `base_url`; for tests.
    #[cfg(feature = "testing")]
    pub fn with_base_url(base_url: &str) -> Result<Self> {
        Self::build(base_url, base_url, base_url)
    }

    fn build(site: &str, api: &str, announcements: &str) -> Result<Self> {
        let client = || {
            reqwest::Client::builder()
                .connect_timeout(CONNECT_TIMEOUT)
                .read_timeout(READ_TIMEOUT)
                .user_agent(USER_AGENT)
                .retry(reqwest::retry::never())
        };
        Ok(Self {
            metadata_client: client()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|error| Error::Network(error.into()))?,
            site_client: client()
                .redirect(site_redirects())
                .no_gzip()
                .no_brotli()
                .no_deflate()
                .no_zstd()
                .build()
                .map_err(|error| Error::Network(error.into()))?,
            site_url: site.trim_end_matches('/').into(),
            urls: MetadataUrls::new(api, announcements),
        })
    }

    /// Fetch one search page at the given zero-based offset.
    pub async fn search_page(
        &self,
        query: &str,
        start: u32,
        opts: SearchOptions,
    ) -> Result<SearchPage> {
        self.fetch(self.urls.search(query, start, opts)?, |xml| {
            parse_feed(xml, start)
        })
        .await
    }

    /// Fetch one batch of up to [crate::Arxiv::IDS_PER_REQUEST] IDs in upstream order.
    pub async fn paper_batch(&self, ids: &[ArxivId]) -> Result<Vec<metadata::Paper>> {
        let Some(url) = self.urls.papers(ids)? else {
            return Ok(Vec::new());
        };
        Ok(self.fetch(url, |xml| parse_feed(xml, 0)).await?.papers)
    }

    /// Fetch one category announcement feed with its upstream metadata.
    pub async fn announcement_feed(&self, category: &str) -> Result<AnnouncementFeed> {
        self.fetch(self.urls.announcement(category)?, parse_announcements)
            .await
    }

    /// Fetch an artifact byte for byte.
    ///
    /// Fails with [`Error::TooLarge`] if it exceeds `limit` bytes, and with
    /// [`Error::UnexpectedContent`] if the bytes are not in a format arXiv serves for
    /// `artifact`.
    pub async fn download(
        &self,
        id: &ArxivId,
        artifact: Artifact,
        limit: usize,
    ) -> Result<Vec<u8>> {
        let mut response = self
            .site_client
            .get(format!("{}{}", self.site_url, artifact.path(id)))
            .header(header::ACCEPT_ENCODING, "identity")
            .send()
            .await
            .map_err(|error| Error::Network(error.into()))?;
        match response.status().as_u16() {
            200 => {}
            404 | 410 => return Err(artifact.not_found(id)),
            status => return Err(throttled(&response).unwrap_or(Error::Http(status))),
        }
        if response
            .content_length()
            .is_some_and(|length| length > limit as u64)
        {
            return Err(body_too_large(limit));
        }
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = read_body(&mut response, limit).await?;
        if !artifact.accepts(&body) {
            return Err(Error::UnexpectedContent {
                artifact,
                content_type,
            });
        }
        Ok(body)
    }

    async fn fetch<T>(&self, url: String, parse: impl FnOnce(&str) -> Result<T>) -> Result<T> {
        let mut response = self
            .metadata_client
            .get(url)
            .send()
            .await
            .map_err(|error| Error::Network(error.into()))?;
        if let Some(error) = throttled(&response) {
            return Err(error);
        }
        let status = response.status().as_u16();
        let body = read_body(&mut response, MAX_FEED_BYTES)
            .await
            .and_then(|body| String::from_utf8(body).map_err(|error| Error::Network(error.into())));
        parse_feed_response(status, body, parse)
    }
}

/// The error for a response asking the caller to slow down: any 429, or a 503 that
/// says when to retry.
fn throttled(response: &reqwest::Response) -> Option<Error> {
    let status = response.status().as_u16();
    let retry_after = response
        .headers()
        .get(header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse().ok())
        .map(Duration::from_secs);
    (status == 429 || status == 503 && retry_after.is_some()).then_some(Error::Throttled {
        status,
        retry_after,
    })
}

async fn read_body(response: &mut reqwest::Response, limit: usize) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| Error::Network(error.into()))?
    {
        if chunk.len() > limit - body.len() {
            return Err(body_too_large(limit));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}
