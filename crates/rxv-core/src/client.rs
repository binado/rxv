use std::io::Read;
use std::time::Duration;

use crate::artifact::Artifact;
use crate::error::{Error, Result};
use crate::id::{ArxivId, split_version};
use crate::paper::{Paper, parse_feed};

const SITE_URL: &str = "https://arxiv.org";
const API_URL: &str = "https://export.arxiv.org";

/// A client for arxiv.org (downloads) and export.arxiv.org (the metadata API).
pub struct Arxiv {
    agent: ureq::Agent,
    site_url: String,
    api_url: String,
}

impl Arxiv {
    /// The largest result limit for one search request.
    pub const MAX_SEARCH_RESULTS: u16 = 2000;

    /// Talks to arXiv. With the `testing` feature, `$RXV_ARXIV_TEST_URL` replaces both hosts.
    pub fn new() -> Self {
        #[cfg(feature = "testing")]
        if let Some(url) = std::env::var("RXV_ARXIV_TEST_URL")
            .ok()
            .filter(|u| !u.is_empty())
        {
            return Self::with_base_url(&url);
        }
        Self::build(SITE_URL, API_URL)
    }

    /// Sends every request to `base_url`; for tests.
    #[cfg(feature = "testing")]
    pub fn with_base_url(base_url: &str) -> Self {
        Self::build(base_url, base_url)
    }

    fn build(site_url: &str, api_url: &str) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(30)))
            .user_agent(concat!("rxv/", env!("CARGO_PKG_VERSION")))
            .http_status_as_error(false)
            .build()
            .into();
        Self {
            agent,
            site_url: site_url.trim_end_matches('/').into(),
            api_url: api_url.trim_end_matches('/').into(),
        }
    }

    /// Search using a native arXiv query expression and a limit from 1 to
    /// [`Self::MAX_SEARCH_RESULTS`]. Returns an empty vector when there are no matches.
    ///
    /// This makes one API request. Space successive requests at least three seconds apart.
    pub fn search(&self, query: &str, limit: u16) -> Result<Vec<Paper>> {
        let params = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("search_query", query)
            .append_pair("max_results", &limit.to_string())
            .finish();
        self.query(&params)
    }

    /// Metadata for `id`: the given version, or the latest when unversioned.
    pub fn paper(&self, id: &ArxivId) -> Result<Paper> {
        Ok(self.papers(std::slice::from_ref(id))?.remove(0))
    }

    /// Metadata in input order. Returns the first missing ID as an error.
    pub fn papers(&self, ids: &[ArxivId]) -> Result<Vec<Paper>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let id_list = ids
            .iter()
            .map(ArxivId::as_str)
            .collect::<Vec<_>>()
            .join(",");
        let mut query = format!("id_list={id_list}");
        if ids.len() > 10 {
            query.push_str(&format!("&max_results={}", ids.len()));
        }
        let entries = self.query(&query)?;
        ids.iter()
            .map(|id| {
                let (base, version) = split_version(id.as_str());
                entries
                    .iter()
                    .filter_map(|paper| {
                        let (entry_base, entry_version) = split_version(&paper.id);
                        (entry_base == base && (version.is_none() || entry_version == version))
                            .then_some((entry_version, paper))
                    })
                    .max_by_key(|(version, _)| version.map(|v| (v.len(), v)))
                    .map(|(_, paper)| paper.clone())
                    .ok_or_else(|| Error::NotFound(id.clone()))
            })
            .collect()
    }

    fn query(&self, query: &str) -> Result<Vec<Paper>> {
        let mut response = self
            .agent
            .get(format!("{}/api/query?{query}", self.api_url))
            .call()
            .map_err(|e| Error::Network(e.into()))?;
        match response.status().as_u16() {
            200 => {}
            status => return Err(Error::Http(status)),
        }
        let body = response
            .body_mut()
            .with_config()
            .limit(10 * 1024 * 1024)
            .read_to_string()
            .map_err(|e| Error::Network(e.into()))?;
        parse_feed(&body)
    }

    /// A reader over `artifact` for `id`, byte for byte as arXiv serves it. Read errors
    /// are network failures.
    pub fn download(&self, id: &ArxivId, artifact: Artifact) -> Result<impl Read + use<>> {
        let response = self
            .agent
            .get(format!("{}{}", self.site_url, artifact.path(id)))
            // Keep gzipped source as served instead of letting a proxy or client unpack it.
            .header("Accept-Encoding", "identity")
            .call()
            .map_err(|e| Error::Network(e.into()))?;
        match (response.status().as_u16(), artifact) {
            (200, _) => {}
            (404 | 410, Artifact::Pdf) => return Err(Error::NotFound(id.clone())),
            (404 | 410, Artifact::Source) => return Err(Error::NoSource(id.clone())),
            (status, _) => return Err(Error::Http(status)),
        }
        Ok(response
            .into_body()
            .into_with_config()
            .limit(u64::MAX)
            .reader())
    }
}

impl Default for Arxiv {
    fn default() -> Self {
        Self::new()
    }
}
