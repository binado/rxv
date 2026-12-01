//! Blocking client for a running rxv metadata server.

use std::{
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
    /// Allows for a long queue, while still ending a wait on a stuck server.
    const RESPONSE_TIMEOUT: Duration = Duration::from_secs(10 * 60);

    /// Path for checking whether a server at a known address is ready.
    pub const HEALTH_PATH: &str = "/v1/health";

    /// Path for requesting graceful shutdown with an authenticated POST.
    pub const SHUTDOWN_PATH: &str = "/v1/shutdown";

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
    /// Checks that the server accepts the token and speaks
    /// [`ServerEndpoint::PROTOCOL`]. Call this from synchronous code or a blocking
    /// thread.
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
        // Checked after readiness: a stale file from another version is replaceable.
        if endpoint.protocol != ServerEndpoint::PROTOCOL {
            return Err(ArxivMetadataClientError::ProtocolMismatch {
                address: endpoint.address,
                server: endpoint.protocol,
                client: ServerEndpoint::PROTOCOL,
            });
        }
        Ok(client)
    }

    /// Use the loopback address and bearer token of a running server.
    /// Construct and use this client from synchronous code or a blocking thread.
    pub fn new(address: SocketAddrV4, token: &str) -> Result<Self, ArxivMetadataClientError> {
        Self::with_timeout(address, token, Self::RESPONSE_TIMEOUT)
    }

    fn with_timeout(
        address: SocketAddrV4,
        token: &str,
        timeout: Duration,
    ) -> Result<Self, ArxivMetadataClientError> {
        if !address.ip().is_loopback() {
            return Err(ArxivMetadataClientError::NonLoopback(address));
        }
        Ok(Self {
            client: reqwest::blocking::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .connect_timeout(Duration::from_secs(1))
                .timeout(timeout)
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

    /// Ask the server to begin graceful shutdown.
    pub fn request_shutdown(&self) -> Result<(), ArxivMetadataClientError> {
        self.client
            .post(format!("http://{}{}", self.address, Self::SHUTDOWN_PATH))
            .bearer_auth(&self.token)
            .timeout(Duration::from_secs(2))
            .send()?
            .error_for_status()?;
        Ok(())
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
        let response = self.request(path).send().map_err(|error| {
            if error.is_timeout() && !error.is_connect() {
                ArxivMetadataClientError::TimedOut(error)
            } else {
                ArxivMetadataClientError::Transport(error)
            }
        })?;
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
    /// The server's [`Self::PROTOCOL`], or 0 if it published none.
    #[serde(default)]
    pub protocol: u32,
}

impl ServerEndpoint {
    /// Version of the HTTP API. Raise it on any change that breaks an older client
    /// or server, including new routes or response fields that a client requires.
    pub const PROTOCOL: u32 = 2;
}

/// Error body returned by the rxv metadata API.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ErrorResponse {
    pub code: String,
    pub message: String,
}

impl ErrorResponse {
    /// Code for a request refused or cut short because the server is stopping.
    pub const SCHEDULER_STOPPED: &str = "scheduler_stopped";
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
    #[error(
        "the metadata server at {address} uses protocol {server}, but this rxv needs {client}; \
         stop that `rxv serve` process and retry"
    )]
    ProtocolMismatch {
        address: SocketAddrV4,
        server: u32,
        client: u32,
    },
    #[error("the local metadata server did not answer in time; it may be busy or stuck")]
    TimedOut(#[source] reqwest::Error),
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
    /// Whether the server went away before answering, so that a request is safe to
    /// retry against a new one: it could not be reached, dropped the connection, or
    /// was stopping.
    pub fn is_server_gone(&self) -> bool {
        match self {
            Self::Transport(error) => {
                !error.is_timeout() && (error.is_connect() || error.is_request())
            }
            Self::Response { error, .. } => error.code == ErrorResponse::SCHEDULER_STOPPED,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::Write,
        net::{SocketAddr, TcpListener},
        thread,
    };

    use super::*;

    fn listen() -> (TcpListener, SocketAddrV4) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let SocketAddr::V4(address) = listener.local_addr().unwrap() else {
            unreachable!("bound an IPv4 address")
        };
        (listener, address)
    }

    /// The error from a server that reads one request, answers and hangs up.
    fn answered_with(response: String) -> ArxivMetadataClientError {
        let (listener, address) = listen();
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            assert_ne!(socket.read(&mut request).unwrap(), 0);
            socket.write_all(response.as_bytes()).unwrap();
        });
        let client = ArxivMetadataClient::new(address, "token").unwrap();
        let error = client.announcement_feed("cs.LG").unwrap_err();
        server.join().unwrap();
        error
    }

    fn unavailable(code: &str) -> String {
        let body = format!(r#"{{"code":"{code}","message":"unavailable"}}"#);
        format!(
            "HTTP/1.1 503 Service Unavailable\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    }

    #[test]
    fn retries_only_when_the_server_went_away() {
        assert!(answered_with(String::new()).is_server_gone());
        assert!(answered_with(unavailable("scheduler_stopped")).is_server_gone());
        assert!(!answered_with(unavailable("queue_full")).is_server_gone());

        let (listener, address) = listen();
        drop(listener);
        let client = ArxivMetadataClient::new(address, "token").unwrap();
        assert!(
            client
                .announcement_feed("cs.LG")
                .unwrap_err()
                .is_server_gone()
        );
    }

    #[test]
    fn stops_waiting_for_a_silent_server() {
        let (_listener, address) = listen();
        let client =
            ArxivMetadataClient::with_timeout(address, "token", Duration::from_millis(100))
                .unwrap();
        let error = client.announcement_feed("cs.LG").unwrap_err();
        assert!(matches!(error, ArxivMetadataClientError::TimedOut(_)));
        assert!(!error.is_server_gone());
    }
}
