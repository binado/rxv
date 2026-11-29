use std::io::Read;
use std::time::Duration;

use jiff::{Timestamp, civil::Date, tz::TimeZone};

use crate::announcement::{Announcement, parse_announcements};
use crate::artifact::Artifact;
use crate::error::{Error, Result};
use crate::id::{ArxivId, split_version};
use crate::paper::{Feed, Paper, parse_feed};

const SITE_URL: &str = "https://arxiv.org";
const API_URL: &str = "https://export.arxiv.org";
const ANNOUNCEMENTS_URL: &str = "https://rss.arxiv.org";
/// Keeps the request line under arXiv's 4094-byte cap, even with the longest old-style IDs.
const IDS_PER_REQUEST: usize = 100;
const REQUEST_INTERVAL: Duration = Duration::from_secs(3);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// A request fails if arXiv sends nothing for this long, so a stalled download ends.
const READ_TIMEOUT: Duration = Duration::from_secs(30);
/// Room for a full page of search results with long author lists.
const MAX_FEED_BYTES: u64 = 64 * 1024 * 1024;

/// A client for arXiv downloads, BibTeX, metadata queries and category announcements.
///
/// arXiv asks API clients to leave three seconds between successive metadata and
/// announcement requests.
/// [`Self::papers`] and [`Self::feed`] do so between their own requests; spacing
/// separate calls is up to the caller.
pub struct Arxiv {
    agent: ureq::Agent,
    site_url: String,
    api_url: String,
    announcements_url: String,
}

impl Arxiv {
    /// The largest result limit for one search request.
    pub const MAX_SEARCH_RESULTS: u16 = 2000;

    /// Talks to arXiv. With the `testing` feature, `$RXV_ARXIV_TEST_URL` replaces all hosts.
    pub fn new() -> Self {
        #[cfg(feature = "testing")]
        if let Some(url) = std::env::var("RXV_ARXIV_TEST_URL")
            .ok()
            .filter(|u| !u.is_empty())
        {
            return Self::with_base_url(&url);
        }
        Self::build(SITE_URL, API_URL, ANNOUNCEMENTS_URL, READ_TIMEOUT)
    }

    /// Sends every request to `base_url`; for tests.
    #[cfg(feature = "testing")]
    pub fn with_base_url(base_url: &str) -> Self {
        Self::with_base_url_and_read_timeout(base_url, READ_TIMEOUT)
    }

    /// [`Self::with_base_url`], giving up on a read after `read_timeout`; for tests.
    #[cfg(feature = "testing")]
    pub fn with_base_url_and_read_timeout(base_url: &str, read_timeout: Duration) -> Self {
        Self::build(base_url, base_url, base_url, read_timeout)
    }

    fn build(
        site_url: &str,
        api_url: &str,
        announcements_url: &str,
        read_timeout: Duration,
    ) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_per_read(Some(read_timeout))
            .user_agent(concat!("rxv/", env!("CARGO_PKG_VERSION")))
            .http_status_as_error(false)
            .build()
            .into();
        Self {
            agent,
            site_url: site_url.trim_end_matches('/').into(),
            api_url: api_url.trim_end_matches('/').into(),
            announcements_url: announcements_url.trim_end_matches('/').into(),
        }
    }

    /// The latest batch for a category such as `cs.LG` or `hep-th`, in arXiv's feed order.
    ///
    /// Includes new papers, cross-lists, replacements and cross-listed replacements.
    /// Returns an empty vector when the feed contains no announcements.
    pub fn announcements(&self, category: &str) -> Result<Vec<Announcement>> {
        validate_category(category)?;
        self.fetch_feed(
            format!("{}/atom/{category}", self.announcements_url),
            parse_announcements,
        )
    }

    /// Up to `limit` papers matching a native arXiv query expression, from one request.
    /// Returns an empty vector when there are no matches.
    ///
    /// Fails without a request if `query` is blank or `limit` is outside 1 to
    /// [`Self::MAX_SEARCH_RESULTS`].
    pub fn search(&self, query: &str, limit: u16) -> Result<Vec<Paper>> {
        if query.trim().is_empty() {
            return Err(Error::BlankQuery);
        }
        if !(1..=Self::MAX_SEARCH_RESULTS).contains(&limit) {
            return Err(Error::SearchLimit(limit));
        }
        let params = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("search_query", query)
            .append_pair("max_results", &limit.to_string())
            .finish();
        Ok(self.query(&params)?.papers)
    }

    /// All papers first submitted in `category` on the given UTC date, newest first.
    /// With no date, uses today in UTC. Returns the metadata currently indexed by arXiv.
    ///
    /// Use a category code such as `cs.LG` or `hep-th`. Requests are spaced three
    /// seconds apart when the results span multiple pages.
    pub fn feed(&self, category: &str, date: Option<Date>) -> Result<Vec<Paper>> {
        validate_category(category)?;
        let date = date.unwrap_or_else(|| Timestamp::now().to_zoned_datetime(TimeZone::UTC).date());
        let day = date.strftime("%Y%m%d");
        let query = format!("cat:{category} AND submittedDate:[{day}0000 TO {day}2359]");
        let mut papers = Vec::new();
        let mut expected_total = None;

        loop {
            let start = papers.len();
            let params = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("search_query", &query)
                .append_pair("start", &start.to_string())
                .append_pair("max_results", &Self::MAX_SEARCH_RESULTS.to_string())
                .append_pair("sortBy", "submittedDate")
                .append_pair("sortOrder", "descending")
                .finish();
            let page = self.query(&params)?;
            let total = page
                .total
                .ok_or_else(|| Error::Feed("arXiv omitted a valid total result count".into()))?;
            if expected_total
                .replace(total)
                .is_some_and(|previous| previous != total)
            {
                return Err(Error::Feed(
                    "arXiv changed the total result count between pages".into(),
                ));
            }
            if let Some(actual) = page.start {
                let actual = actual
                    .parse::<usize>()
                    .map_err(|_| Error::Feed("invalid OpenSearch startIndex".into()))?;
                if actual != start {
                    return Err(Error::Feed(
                        format!("arXiv returned a page starting at {actual}, expected {start}")
                            .into(),
                    ));
                }
            }
            if page.papers.is_empty() && start < total {
                return Err(Error::Feed(
                    "arXiv returned an empty page before the end".into(),
                ));
            }
            papers.extend(page.papers);
            if papers.len() > total {
                return Err(Error::Feed(
                    "arXiv returned more papers than its total result count".into(),
                ));
            }
            if papers.len() == total {
                return Ok(papers);
            }
            std::thread::sleep(REQUEST_INTERVAL);
        }
    }

    /// Metadata for each of `ids`, in input order. Unversioned IDs resolve to the latest
    /// version, and a repeated ID is returned each time. Fails with the first missing ID.
    ///
    /// Large batches are split across several requests, spaced three seconds apart.
    pub fn papers(&self, ids: &[ArxivId]) -> Result<Vec<Paper>> {
        let mut entries = Vec::new();
        for (index, batch) in ids.chunks(IDS_PER_REQUEST).enumerate() {
            if index > 0 {
                std::thread::sleep(REQUEST_INTERVAL);
            }
            let id_list = batch
                .iter()
                .map(ArxivId::as_str)
                .collect::<Vec<_>>()
                .join(",");
            let mut query = format!("id_list={id_list}");
            // The API returns at most 10 entries unless asked for more.
            if batch.len() > 10 {
                query.push_str(&format!("&max_results={}", batch.len()));
            }
            entries.extend(self.query(&query)?.papers);
        }
        ids.iter()
            .map(|id| {
                let (base, version) = split_version(id.as_str());
                entries
                    .iter()
                    .filter_map(|paper| {
                        let (entry_base, entry_version) = split_version(paper.id.as_str());
                        (entry_base == base && (version.is_none() || entry_version == version))
                            .then_some((entry_version, paper))
                    })
                    // Without leading zeros, (length, text) orders versions numerically.
                    .max_by_key(|(version, _)| version.map(|v| (v.len(), v)))
                    .map(|(_, paper)| paper.clone())
                    .ok_or_else(|| Error::NotFound(id.clone()))
            })
            .collect()
    }

    fn query(&self, query: &str) -> Result<Feed> {
        self.fetch_feed(format!("{}/api/query?{query}", self.api_url), parse_feed)
    }

    fn fetch_feed<T>(&self, url: String, parse: impl FnOnce(&str) -> Result<T>) -> Result<T> {
        let mut response = self
            .agent
            .get(url)
            .call()
            .map_err(|e| Error::Network(e.into()))?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .with_config()
            .limit(MAX_FEED_BYTES)
            .read_to_string();
        if status != 200 {
            // arXiv often explains a failure in an error entry.
            return Err(match body.map(|body| parse(&body)) {
                Ok(Err(err @ Error::Api(_))) => err,
                _ => Error::Http(status),
            });
        }
        parse(&body.map_err(|e| Error::Network(e.into()))?)
    }

    /// A reader over `artifact` for `id`, byte for byte as arXiv serves it. Read errors
    /// are network failures.
    pub fn download(&self, id: &ArxivId, artifact: Artifact) -> Result<impl Read + use<>> {
        Ok(self.fetch(id, artifact)?.1)
    }

    /// [`Self::download`] with the length arXiv announces for the body, if any.
    pub(crate) fn fetch(
        &self,
        id: &ArxivId,
        artifact: Artifact,
    ) -> Result<(Option<u64>, impl Read + use<>)> {
        let body = self.site_body(&artifact.path(id), || match artifact {
            Artifact::Pdf => Error::NotFound(id.clone()),
            Artifact::Source => Error::NoSource(id.clone()),
        })?;
        let total = body.content_length();
        Ok((total, body.into_reader()))
    }

    /// Fetch the BibTeX entry for `id` from `/bibtex/<id>`, preserving arXiv's formatting.
    pub fn bibtex(&self, id: &ArxivId) -> Result<String> {
        self.site_body(&format!("/bibtex/{id}"), || Error::NotFound(id.clone()))?
            .into_with_config()
            .limit(10 * 1024 * 1024)
            .read_to_string()
            .map_err(|e| Error::Network(e.into()))
    }

    fn site_body(&self, path: &str, not_found: impl FnOnce() -> Error) -> Result<ureq::Body> {
        let response = self
            .agent
            .get(format!("{}{path}", self.site_url))
            // Keep gzipped source as served instead of letting a proxy or client unpack it.
            .header("Accept-Encoding", "identity")
            .call()
            .map_err(|e| Error::Network(e.into()))?;
        match response.status().as_u16() {
            200 => Ok(response.into_body()),
            404 | 410 => Err(not_found()),
            status => Err(Error::Http(status)),
        }
    }
}

impl Default for Arxiv {
    fn default() -> Self {
        Self::new()
    }
}

/// Check the syntax of a category code for a feed query.
/// Codes are nonempty and contain only ASCII letters, digits, dots, and hyphens.
pub fn validate_category(category: &str) -> Result<()> {
    if category.is_empty()
        || !category
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
    {
        return Err(Error::InvalidCategory);
    }
    Ok(())
}
