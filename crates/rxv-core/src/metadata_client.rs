//! Blocking client for a running rxv metadata server.

use std::{
    error::Error as _,
    fs,
    io::{self, BufReader, Read},
    net::SocketAddrV4,
    path::PathBuf,
    time::Duration,
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use url::form_urlencoded;

use crate::{ArxivId, SearchOptions, SortBy, SortOrder, metadata, validate_category};

/// An authenticated connection to a local rxv metadata endpoint.
pub struct ArxivMetadataClient {
    client: reqwest::blocking::Client,
    address: SocketAddrV4,
    token: String,
}

impl ArxivMetadataClient {
    /// Path for checking whether a server at a known address is ready.
    pub const HEALTH_PATH: &str = "/v1/health";

    /// Path to the per-user file containing the server address and bearer token.
    ///
    /// Uses `RXV_RUNTIME_DIR` when set, then the platform's runtime or cache directory.
    pub fn discovery_path() -> Result<PathBuf, ArxivMetadataClientError> {
        let directory = match std::env::var_os("RXV_RUNTIME_DIR") {
            Some(directory) => PathBuf::from(directory),
            None => dirs::runtime_dir()
                .or_else(dirs::cache_dir)
                .ok_or(ArxivMetadataClientError::NoRuntimeDirectory)?
                .join("rxv"),
        };
        Ok(directory.join("server.json"))
    }

    /// Connect to a running local server using its discovery file.
    ///
    /// Checks that the server accepts the token. Call this from synchronous code
    /// or a blocking thread.
    pub fn discover() -> Result<Self, ArxivMetadataClientError> {
        let path = Self::discovery_path()?;
        let bytes = fs::read(&path).map_err(|source| ArxivMetadataClientError::DiscoveryRead {
            path: path.clone(),
            source,
        })?;
        let endpoint: ServerEndpoint = serde_json::from_slice(&bytes).map_err(|source| {
            ArxivMetadataClientError::DiscoveryDecode {
                path: path.clone(),
                source,
            }
        })?;
        let client = Self::new(endpoint.address, &endpoint.token)?;
        if !client.is_ready() {
            return Err(ArxivMetadataClientError::ServerNotReady(endpoint.address));
        }
        Ok(client)
    }

    /// Use the loopback address and bearer token of a running server.
    /// Construct and use this client from synchronous code or a blocking thread.
    pub fn new(address: SocketAddrV4, token: &str) -> Result<Self, ArxivMetadataClientError> {
        if !address.ip().is_loopback() {
            return Err(ArxivMetadataClientError::NonLoopback(address));
        }
        Ok(Self {
            client: reqwest::blocking::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .connect_timeout(Duration::from_secs(1))
                .timeout(None)
                .build()?,
            address,
            token: token.into(),
        })
    }

    /// Check whether the endpoint accepts the token and is ready for requests.
    pub fn is_ready(&self) -> bool {
        self.request(Self::HEALTH_PATH)
            .timeout(Duration::from_millis(250))
            .send()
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

    fn request(&self, path: &str) -> reqwest::blocking::RequestBuilder {
        self.client
            .get(format!("http://{}{path}", self.address))
            .bearer_auth(&self.token)
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, ArxivMetadataClientError> {
        let response = self.request(path).send()?;
        let status = response.status();
        let body = BufReader::new(response.take(128 * 1024 * 1024));
        if !status.is_success() {
            let status = status.as_u16();
            let error: ErrorResponse = serde_json::from_reader(body)
                .map_err(|source| ArxivMetadataClientError::InvalidError { status, source })?;
            return Err(ArxivMetadataClientError::Response { status, error });
        }
        serde_json::from_reader(body).map_err(ArxivMetadataClientError::Decode)
    }
}

/// Address and bearer token published by the local server.
#[derive(Serialize, Deserialize)]
pub struct ServerEndpoint {
    pub address: SocketAddrV4,
    pub token: String,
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
    #[error("could not find a per-user directory for the metadata server")]
    NoRuntimeDirectory,
    #[error("could not read metadata server discovery file {}", path.display())]
    DiscoveryRead { path: PathBuf, source: io::Error },
    #[error("could not decode metadata server discovery file {}", path.display())]
    DiscoveryDecode {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("the local metadata server at {0} did not accept the readiness check")]
    ServerNotReady(SocketAddrV4),
    #[error("the metadata server address must be loopback: {0}")]
    NonLoopback(SocketAddrV4),
    #[error(transparent)]
    Input(#[from] crate::Error),
    #[error("calling the local metadata server")]
    Transport(#[from] reqwest::Error),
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
        let Self::Transport(error) = self else {
            return false;
        };
        !error.is_timeout()
            && (error.is_connect()
                || std::iter::successors(error.source(), |source| (*source).source())
                    .filter_map(|source| source.downcast_ref::<io::Error>())
                    .any(|source| {
                        matches!(
                            source.kind(),
                            io::ErrorKind::ConnectionRefused
                                | io::ErrorKind::ConnectionReset
                                | io::ErrorKind::BrokenPipe
                        )
                    }))
    }
}
