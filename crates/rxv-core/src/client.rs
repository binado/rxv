use std::io::Read;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use crate::announcement::{Announcement, parse_announcements};
use crate::artifact::Artifact;
use crate::error::{Error, Result};
use crate::id::ArxivId;
use crate::metadata::{self, AnnouncementFeed, SearchPage};
use crate::paper::{Paper, parse_feed};
use crate::query::SearchOptions;

mod async_client;
pub use async_client::AsyncArxiv;

pub(crate) const SITE_URL: &str = "https://arxiv.org";
const API_URL: &str = "https://export.arxiv.org";
const ANNOUNCEMENTS_URL: &str = "https://rss.arxiv.org";
const REQUEST_INTERVAL: Duration = Duration::from_secs(3);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// A request fails if arXiv sends nothing for this long, so a stalled download ends.
const READ_TIMEOUT: Duration = Duration::from_secs(30);
/// Room for a full page of search results with long author lists.
const MAX_FEED_BYTES: usize = 64 * 1024 * 1024;
const MAX_REDIRECTS: usize = 10;
const USER_AGENT: &str = concat!("rxv/", env!("CARGO_PKG_VERSION"));

type BlockingClient = OnceLock<std::result::Result<reqwest::blocking::Client, Arc<reqwest::Error>>>;

/// A client for arXiv downloads, BibTeX, metadata queries and category announcements.
///
/// arXiv asks API clients to leave three seconds between successive metadata and
/// announcement requests.
/// [`Self::papers`] does so between its own requests. Spacing
/// separate calls is up to the caller.
pub struct Arxiv {
    site_client: BlockingClient,
    metadata_client: BlockingClient,
    read_timeout: Duration,
    site_url: String,
    urls: MetadataUrls,
}

impl Arxiv {
    /// The largest result limit for one search request.
    pub const MAX_SEARCH_RESULTS: u16 = 2000;

    /// Maximum number of IDs per upstream metadata request.
    pub const IDS_PER_REQUEST: usize = 100;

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
        Self {
            site_client: OnceLock::new(),
            metadata_client: OnceLock::new(),
            read_timeout,
            site_url: site_url.trim_end_matches('/').into(),
            urls: MetadataUrls::new(api_url, announcements_url),
        }
    }

    fn http<'a>(
        &self,
        cache: &'a BlockingClient,
        redirects: reqwest::redirect::Policy,
    ) -> Result<&'a reqwest::blocking::Client> {
        cache
            .get_or_init(|| {
                reqwest::blocking::Client::builder()
                    .connect_timeout(CONNECT_TIMEOUT)
                    .timeout(self.read_timeout)
                    .user_agent(USER_AGENT)
                    .redirect(redirects)
                    .retry(reqwest::retry::never())
                    .no_gzip()
                    .no_brotli()
                    .no_deflate()
                    .no_zstd()
                    .build()
                    .map_err(Arc::new)
            })
            .as_ref()
            .map_err(|error| Error::Network(error.clone().into()))
    }

    /// The latest batch for a category such as `cs.LG` or `hep-th`, in arXiv's feed order.
    ///
    /// Includes new papers, cross-lists, replacements and cross-listed replacements.
    /// Returns an empty vector when the feed contains no announcements.
    pub fn announcements(&self, category: &str) -> Result<Vec<Announcement>> {
        Ok(self
            .announcement_feed(category)?
            .announcements
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// Fetch one category announcement feed with its upstream metadata.
    pub fn announcement_feed(&self, category: &str) -> Result<AnnouncementFeed> {
        self.fetch_feed(self.urls.announcement(category)?, parse_announcements)
    }

    /// Papers matching a native arXiv query expression, from one request.
    /// Returns an empty vector when there are no matches.
    ///
    /// Fails without a request if `query` is blank or `opts.max_results` is outside 1 to
    /// [`Self::MAX_SEARCH_RESULTS`].
    pub fn search(&self, query: &str, opts: SearchOptions) -> Result<Vec<Paper>> {
        Ok(self
            .search_page(query, 0, opts)?
            .papers
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// Fetch one search page at the given zero-based offset.
    pub fn search_page(&self, query: &str, start: u32, opts: SearchOptions) -> Result<SearchPage> {
        self.fetch_feed(self.urls.search(query, start, opts)?, |xml| {
            parse_feed(xml, start)
        })
    }

    /// Metadata for each of `ids`, in input order. Unversioned IDs resolve to the latest
    /// version, and a repeated ID is returned each time. Fails with the first missing ID.
    ///
    /// Large batches are split across several requests, spaced three seconds apart.
    pub fn papers(&self, ids: &[ArxivId]) -> Result<Vec<Paper>> {
        let mut entries = Vec::new();
        for (index, batch) in ids.chunks(Self::IDS_PER_REQUEST).enumerate() {
            if index > 0 {
                std::thread::sleep(REQUEST_INTERVAL);
            }
            entries.extend(self.paper_batch(batch)?);
        }
        Ok(metadata::resolve_papers(ids, &entries)?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// Fetch one batch of up to [Self::IDS_PER_REQUEST] IDs in upstream order.
    pub fn paper_batch(&self, ids: &[ArxivId]) -> Result<Vec<metadata::Paper>> {
        let Some(url) = self.urls.papers(ids)? else {
            return Ok(Vec::new());
        };
        Ok(self.fetch_feed(url, |xml| parse_feed(xml, 0))?.papers)
    }

    fn fetch_feed<T>(&self, url: String, parse: impl FnOnce(&str) -> Result<T>) -> Result<T> {
        let response = self
            .http(&self.metadata_client, reqwest::redirect::Policy::none())?
            .get(url)
            .send()
            .map_err(|error| Error::Network(error.into()))?;
        let status = response.status().as_u16();
        parse_feed_response(status, read_text(response, MAX_FEED_BYTES), parse)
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
        let body = self.site_body(&artifact.path(id), || artifact.not_found(id))?;
        let total = body.content_length();
        Ok((total, body))
    }

    /// Fetch the BibTeX entry for `id` from `/bibtex/<id>`, preserving arXiv's formatting.
    pub fn bibtex(&self, id: &ArxivId) -> Result<String> {
        let response = self.site_body(&format!("/bibtex/{id}"), || Error::NotFound(id.clone()))?;
        read_text(response, 10 * 1024 * 1024)
    }

    fn site_body(
        &self,
        path: &str,
        not_found: impl FnOnce() -> Error,
    ) -> Result<reqwest::blocking::Response> {
        let response = self
            .http(&self.site_client, site_redirects())?
            .get(format!("{}{path}", self.site_url))
            .header(reqwest::header::ACCEPT_ENCODING, "identity")
            .send()
            .map_err(|error| Error::Network(error.into()))?;
        match response.status().as_u16() {
            200 => Ok(response),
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

struct MetadataUrls {
    api: String,
    announcements: String,
}

impl MetadataUrls {
    fn new(api: &str, announcements: &str) -> Self {
        Self {
            api: api.trim_end_matches('/').into(),
            announcements: announcements.trim_end_matches('/').into(),
        }
    }

    fn announcement(&self, category: &str) -> Result<String> {
        validate_category(category)?;
        Ok(format!("{}/atom/{category}", self.announcements))
    }

    fn search(&self, query: &str, start: u32, opts: SearchOptions) -> Result<String> {
        if query.trim().is_empty() {
            return Err(Error::BlankQuery);
        }
        if !(1..=Arxiv::MAX_SEARCH_RESULTS).contains(&opts.max_results) {
            return Err(Error::SearchLimit(opts.max_results));
        }
        let mut params = url::form_urlencoded::Serializer::new(String::new());
        params
            .append_pair("search_query", query)
            .append_pair("max_results", &opts.max_results.to_string())
            .append_pair("sortBy", opts.sort_by.as_param())
            .append_pair("sortOrder", opts.sort_order.as_param());
        if start != 0 {
            params.append_pair("start", &start.to_string());
        }
        Ok(self.query(&params.finish()))
    }

    fn papers(&self, ids: &[ArxivId]) -> Result<Option<String>> {
        if ids.is_empty() {
            return Ok(None);
        }
        if ids.len() > Arxiv::IDS_PER_REQUEST {
            return Err(Error::PaperBatchLimit(ids.len()));
        }
        let id_list = ids
            .iter()
            .map(ArxivId::as_str)
            .collect::<Vec<_>>()
            .join(",");
        let mut query = format!("id_list={id_list}");
        // The API returns at most 10 entries unless asked for more.
        if ids.len() > 10 {
            query.push_str(&format!("&max_results={}", ids.len()));
        }
        Ok(Some(self.query(&query)))
    }

    fn query(&self, params: &str) -> String {
        format!("{}/api/query?{params}", self.api)
    }
}

fn read_text(response: impl Read, limit: usize) -> Result<String> {
    let mut text = String::new();
    response
        .take((limit + 1) as u64)
        .read_to_string(&mut text)
        .map_err(|error| Error::Network(error.into()))?;
    if text.len() > limit {
        return Err(body_too_large(limit));
    }
    Ok(text)
}

fn body_too_large(limit: usize) -> Error {
    Error::TooLarge(limit)
}

/// Follows redirects for downloads only where [`may_redirect`] allows.
fn site_redirects() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() > MAX_REDIRECTS {
            attempt.error("too many redirects")
        } else if may_redirect(&attempt.previous()[0], attempt.url()) {
            attempt.follow()
        } else {
            let reason = format!("refusing to follow a redirect to {}", attempt.url());
            attempt.error(reason)
        }
    })
}

/// Whether a request first sent to `from` may be redirected to `to`: within the same
/// origin, or to an arXiv host over HTTPS.
fn may_redirect(from: &url::Url, to: &url::Url) -> bool {
    from.origin() == to.origin()
        || to.scheme() == "https"
            && to
                .host_str()
                .is_some_and(|host| host == "arxiv.org" || host.ends_with(".arxiv.org"))
}

fn parse_feed_response<T>(
    status: u16,
    body: Result<String>,
    parse: impl FnOnce(&str) -> Result<T>,
) -> Result<T> {
    if status != 200 {
        // Error entries can carry a more useful explanation than the HTTP status.
        return Err(match body.and_then(|body| parse(&body)) {
            Err(error @ Error::Api(_)) => error,
            _ => Error::Http(status),
        });
    }
    parse(&body?)
}

#[cfg(test)]
mod tests {
    use super::may_redirect;

    #[test]
    fn redirects_stay_on_the_origin_or_on_arxiv_over_https() {
        let allows =
            |from: &str, to: &str| may_redirect(&from.parse().unwrap(), &to.parse().unwrap());
        let from = "https://arxiv.org/pdf/1706.03762";
        for to in [
            "https://arxiv.org/pdf/1706.03762v7",
            "https://export.arxiv.org/pdf/1706.03762",
        ] {
            assert!(allows(from, to), "{to}");
        }
        for to in [
            "http://arxiv.org/pdf/1706.03762",
            "https://example.org/pdf/1706.03762",
            "https://evilarxiv.org/pdf/1706.03762",
            "https://arxiv.org.example.org/pdf/1706.03762",
        ] {
            assert!(!allows(from, to), "{to}");
        }
        assert!(allows("http://127.0.0.1:1/a", "http://127.0.0.1:1/b"));
        assert!(!allows("http://127.0.0.1:1/a", "http://127.0.0.1:2/b"));
    }
}
