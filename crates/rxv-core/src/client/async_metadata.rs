use super::{
    ANNOUNCEMENTS_URL, API_URL, AnnouncementFeed, ArxivId, CONNECT_TIMEOUT, Error, MAX_FEED_BYTES,
    MetadataUrls, READ_TIMEOUT, Result, SearchOptions, SearchPage, USER_AGENT, body_too_large,
    metadata, parse_announcements, parse_feed, parse_feed_response,
};

/// Async client for arXiv query and announcement feeds.
///
/// The caller schedules requests to follow arXiv's limits.
pub struct AsyncArxivMetadata {
    client: reqwest::Client,
    urls: MetadataUrls,
}

impl AsyncArxivMetadata {
    /// Talks to arXiv. With the `testing` feature, `RXV_ARXIV_TEST_URL` replaces both hosts.
    pub fn new() -> Result<Self> {
        #[cfg(feature = "testing")]
        if let Ok(url) = std::env::var("RXV_ARXIV_TEST_URL")
            && !url.is_empty()
        {
            return Self::build(&url, &url);
        }
        Self::build(API_URL, ANNOUNCEMENTS_URL)
    }

    fn build(api: &str, announcements: &str) -> Result<Self> {
        let client = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            .user_agent(USER_AGENT)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .build()
            .map_err(|error| Error::Network(error.into()))?;
        Ok(Self {
            client,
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

    async fn fetch<T>(&self, url: String, parse: impl FnOnce(&str) -> Result<T>) -> Result<T> {
        let mut response = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|error| Error::Network(error.into()))?;
        let status = response.status().as_u16();
        let body = read_body(&mut response).await;
        parse_feed_response(status, body, parse)
    }
}

async fn read_body(response: &mut reqwest::Response) -> Result<String> {
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| Error::Network(error.into()))?
    {
        if chunk.len() > MAX_FEED_BYTES - body.len() {
            return Err(body_too_large(MAX_FEED_BYTES));
        }
        body.extend_from_slice(&chunk);
    }
    String::from_utf8(body).map_err(|error| Error::Network(error.into()))
}
