//! Blocking client for a running rxv metadata server.

use std::{
    io::{self, BufReader},
    net::SocketAddrV4,
    time::Duration,
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use url::form_urlencoded;

use crate::{ArxivId, SearchOptions, SortBy, SortOrder, metadata, validate_category};

/// An authenticated connection to a local rxv metadata endpoint.
pub struct ArxivMetadataClient {
    agent: ureq::Agent,
    address: SocketAddrV4,
    authorization: String,
}

impl ArxivMetadataClient {
    /// Path for checking whether a server at a known address is ready.
    pub const HEALTH_PATH: &str = "/v1/health";

    /// Use the loopback address and bearer token of a running server.
    pub fn new(address: SocketAddrV4, token: &str) -> Result<Self, ArxivMetadataClientError> {
        if !address.ip().is_loopback() {
            return Err(ArxivMetadataClientError::NonLoopback(address));
        }
        Ok(Self {
            agent: ureq::Agent::config_builder()
                .proxy(None)
                .max_redirects(0)
                .http_status_as_error(false)
                .timeout_connect(Some(Duration::from_secs(1)))
                .build()
                .into(),
            address,
            authorization: format!("Bearer {token}"),
        })
    }

    /// Check whether the endpoint accepts the token and is ready for requests.
    pub fn is_ready(&self) -> bool {
        self.request(Self::HEALTH_PATH)
            .config()
            .timeout_global(Some(Duration::from_millis(250)))
            .build()
            .call()
            .is_ok_and(|response| response.status() == 204)
    }

    /// Fetch metadata in the order of the requested IDs.
    pub fn papers(
        &self,
        ids: &[ArxivId],
    ) -> Result<Vec<metadata::Paper>, ArxivMetadataClientError> {
        let ids = ids
            .iter()
            .map(ArxivId::as_str)
            .collect::<Vec<_>>()
            .join(",");
        let params = form_urlencoded::Serializer::new(String::new())
            .append_pair("ids", &ids)
            .finish();
        self.get(&format!("/v1/papers?{params}"))
    }

    /// Fetch one search page at the given zero-based offset.
    pub fn search_page(
        &self,
        query: &str,
        start: u32,
        opts: SearchOptions,
    ) -> Result<metadata::SearchPage, ArxivMetadataClientError> {
        let sort_by = match opts.sort_by {
            SortBy::Relevance => "relevance",
            SortBy::SubmittedDate => "submitted",
            SortBy::LastUpdatedDate => "updated",
        };
        let sort_order = match opts.sort_order {
            SortOrder::Ascending => "asc",
            SortOrder::Descending => "desc",
        };
        let params = form_urlencoded::Serializer::new(String::new())
            .append_pair("q", query)
            .append_pair("start", &start.to_string())
            .append_pair("limit", &opts.max_results.to_string())
            .append_pair("sort_by", sort_by)
            .append_pair("sort_order", sort_order)
            .finish();
        self.get(&format!("/v1/search?{params}"))
    }

    /// Fetch the latest announcement batch for a category.
    pub fn announcement_feed(
        &self,
        category: &str,
    ) -> Result<metadata::AnnouncementFeed, ArxivMetadataClientError> {
        validate_category(category)?;
        self.get(&format!("/v1/feeds/{category}"))
    }

    fn request(&self, path: &str) -> ureq::RequestBuilder<ureq::typestate::WithoutBody> {
        self.agent
            .get(format!("http://{}{path}", self.address))
            .header("Authorization", &self.authorization)
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, ArxivMetadataClientError> {
        let mut response = self.request(path).call()?;
        let status = response.status();
        let body = BufReader::new(
            response
                .body_mut()
                .with_config()
                .limit(128 * 1024 * 1024)
                .reader(),
        );
        if !status.is_success() {
            let status = status.as_u16();
            let error: ErrorResponse = serde_json::from_reader(body)
                .map_err(|source| ArxivMetadataClientError::InvalidError { status, source })?;
            return Err(ArxivMetadataClientError::Response { status, error });
        }
        serde_json::from_reader(body).map_err(ArxivMetadataClientError::Decode)
    }
}

/// Error body returned by the rxv metadata API.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ErrorResponse {
    pub code: String,
    pub message: String,
}

/// A failure calling the local metadata server.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ArxivMetadataClientError {
    #[error("the metadata server address must be loopback: {0}")]
    NonLoopback(SocketAddrV4),
    #[error(transparent)]
    Input(#[from] crate::Error),
    #[error("calling the local metadata server")]
    Transport(#[from] ureq::Error),
    #[error("{}", error.message)]
    Response { status: u16, error: ErrorResponse },
    #[error("local metadata server returned HTTP {status}")]
    InvalidError {
        status: u16,
        source: serde_json::Error,
    },
    #[error("decoding the local metadata response")]
    Decode(#[source] serde_json::Error),
}

impl ArxivMetadataClientError {
    /// Whether the connection closed or could not be established.
    pub fn is_disconnected(&self) -> bool {
        matches!(
            self,
            Self::Transport(ureq::Error::Io(error)) if matches!(
                error.kind(),
                io::ErrorKind::ConnectionRefused | io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe
            )
        )
    }
}
