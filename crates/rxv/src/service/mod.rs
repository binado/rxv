mod discovery;
mod local_metadata;
mod mcp;
mod scheduler;
mod termination;

use std::{
    io,
    net::{Ipv4Addr, SocketAddr},
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Context, bail};
use axum::{
    Json, Router,
    extract::{
        Path, Query, Request, State,
        rejection::{PathRejection, QueryRejection},
    },
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use clap::{Args, Subcommand};
use rmcp::schemars::{self, JsonSchema};
use rxv_core::{
    Arxiv, ArxivId, ArxivMetadataClient, ArxivMetadataClientError, AsyncArxiv, SearchOptions,
    SortBy, SortOrder, metadata, metadata_client::ErrorResponse, validate_category,
};
use serde::{Deserialize, Serialize};
use tokio::{
    net::TcpListener,
    sync::{Notify, oneshot},
    time::Instant,
};

use discovery::Discovery;
pub(crate) use local_metadata::LocalMetadata;
use scheduler::Scheduler;
use termination::Termination;

#[derive(Debug, Subcommand)]
pub(crate) enum ServerCommand {
    /// Ensure the background server is running. It exits after 5 idle minutes.
    Start,
    /// Report whether the server is ready and print its discovery file path.
    Status,
    /// Request graceful shutdown of the running server.
    Stop,
}

impl ServerCommand {
    pub(crate) fn run(self) -> anyhow::Result<()> {
        match self {
            Self::Start => {
                local_metadata::connect()?;
                print_running()?;
            }
            Self::Status | Self::Stop => {
                let client = match ArxivMetadataClient::discover() {
                    Ok(client) => client,
                    Err(ArxivMetadataClientError::DiscoveryRead { source, .. })
                        if source.kind() == io::ErrorKind::NotFound =>
                    {
                        eprintln!("Server is not running");
                        return Ok(());
                    }
                    Err(ArxivMetadataClientError::ServerNotReady(address))
                        if matches!(self, Self::Status) =>
                    {
                        eprintln!("Server at {address} is not ready");
                        return Ok(());
                    }
                    Err(error) => return Err(error.into()),
                };
                match self {
                    Self::Status => print_running()?,
                    Self::Stop => {
                        client.request_shutdown()?;
                        eprintln!("Server shutdown requested");
                    }
                    Self::Start => unreachable!(),
                }
            }
        }
        Ok(())
    }
}

fn print_running() -> anyhow::Result<()> {
    let path = ArxivMetadataClient::discovery_path()?;
    eprintln!("Server is running ({})", path.display());
    Ok(())
}

/// Serve arXiv over authenticated local JSON and MCP endpoints.
///
/// The server publishes its address and token in a user-private server.json file.
/// Set RXV_RUNTIME_DIR to choose its directory. A server started on demand writes
/// its errors to server.log in that directory, and exits after 5 idle minutes. A
/// server run in the foreground stays up.
///
/// MCP clients use Streamable HTTP at /mcp with the same bearer token as the JSON
/// API. Requests with an Origin header, as browsers send, are refused. Each start
/// makes a new token and usually a new address.
///
/// An interrupt, termination or hangup signal stops the server once open
/// connections finish. A second one stops it without waiting.
#[derive(Debug, Args)]
pub(crate) struct ServeArgs {
    #[arg(long, hide = true)]
    background_child: bool,
}

pub(crate) fn serve(args: ServeArgs) -> anyhow::Result<()> {
    let discovery = Discovery::new()?;
    let Some(lease) = discovery.claim()? else {
        if !args.background_child {
            eprintln!(
                "The metadata server is already running. See {}.",
                discovery.path().display()
            );
        }
        return Ok(());
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
            let SocketAddr::V4(address) = listener.local_addr()? else {
                unreachable!("bound an IPv4 address")
            };
            // Before publishing, so that whoever finds the server can also stop it.
            let termination = Termination::listen().context("handling termination signals")?;
            let endpoint = discovery::new_endpoint(address)?;
            let state = Service {
                scheduler: Scheduler::new(AsyncArxiv::new()?),
                authorization: format!("Bearer {}", endpoint.token).into(),
                shutdown: Arc::new(Notify::new()),
                activity: Arc::new(Mutex::new((0, Instant::now()))),
            };
            let app = Router::new()
                .route(ArxivMetadataClient::HEALTH_PATH, get(health))
                .route(ArxivMetadataClient::SHUTDOWN_PATH, post(shutdown))
                .route("/v1/papers", get(papers))
                .route("/v1/search", get(search))
                .route("/v1/feeds/{category}", get(feed))
                .route_service(
                    "/mcp",
                    mcp::service(state.scheduler.clone(), discovery.downloads_path()),
                )
                .fallback(|| async {
                    ApiError::new(StatusCode::NOT_FOUND, "not_found", "unknown route")
                })
                .method_not_allowed_fallback(|| async {
                    ApiError::new(
                        StatusCode::METHOD_NOT_ALLOWED,
                        "method_not_allowed",
                        "use GET",
                    )
                })
                .with_state(state.clone())
                .layer(middleware::from_fn_with_state(state.clone(), authenticate));
            lease.publish(&endpoint)?;
            if !args.background_child {
                eprintln!(
                    "JSON API at http://{0}/v1, MCP at http://{0}/mcp. Discovery file: {1}",
                    endpoint.address,
                    discovery.path().display()
                );
            }
            run_until_stopped(listener, app, state, termination, args.background_child).await
        })
}

#[derive(Clone)]
struct Service {
    scheduler: Scheduler,
    authorization: Arc<str>,
    shutdown: Arc<Notify>,
    activity: Arc<Mutex<(usize, Instant)>>,
}

struct ActiveRequest(Arc<Mutex<(usize, Instant)>>);

impl Drop for ActiveRequest {
    fn drop(&mut self) {
        let mut activity = self.0.lock().unwrap();
        activity.0 -= 1;
        activity.1 = Instant::now();
    }
}

async fn authenticate(State(state): State<Service>, request: Request, next: Next) -> Response {
    let authorized = request
        .headers()
        .get(header::AUTHORIZATION)
        .is_some_and(|header| header.as_bytes() == state.authorization.as_bytes());
    if !authorized {
        return ApiError::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "bearer token required",
        )
        .into_response();
    }

    state.activity.lock().unwrap().0 += 1;
    let _active = ActiveRequest(state.activity);
    next.run(request).await
}

async fn run_until_stopped(
    listener: TcpListener,
    app: Router,
    state: Service,
    mut termination: Termination,
    background: bool,
) -> anyhow::Result<()> {
    let (drain, draining) = oneshot::channel::<()>();
    let server = axum::serve(listener, app).with_graceful_shutdown(async {
        let _ = draining.await;
    });
    let stop = async {
        tokio::select! {
            () = termination.recv() => {}
            () = state.shutdown.notified() => {}
            () = idle(&state), if background => {}
        }
        state.scheduler.stop();
        let _ = drain.send(());
        termination.recv().await;
    };
    tokio::select! {
        result = async { server.await } => result.context("serving the metadata API"),
        () = stop => bail!("stopped by a second signal while connections were still open"),
    }
}

/// Returns once there has been nothing to do for the idle timeout.
async fn idle(state: &Service) {
    let timeout = discovery::idle_timeout();
    let mut interval = tokio::time::interval(Duration::from_secs(1));
    loop {
        interval.tick().await;
        let (active, last) = *state.activity.lock().unwrap();
        if active == 0 && last.elapsed() >= timeout && state.scheduler.is_idle() {
            break;
        }
    }
}

async fn shutdown(State(state): State<Service>) -> StatusCode {
    state.shutdown.notify_one();
    StatusCode::ACCEPTED
}

/// Not ready once stopping, so that clients start a replacement.
async fn health(State(state): State<Service>) -> Result<StatusCode, ApiError> {
    if state.scheduler.is_stopped() {
        return Err(ApiError::scheduler_stopped());
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct PaperParams {
    ids: String,
}

async fn papers(
    State(state): State<Service>,
    params: Result<Query<PaperParams>, QueryRejection>,
) -> Result<Json<Vec<metadata::Paper>>, ApiError> {
    let ids = query_params(params)?
        .ids
        .split(',')
        .map(str::parse)
        .collect::<rxv_core::Result<Vec<ArxivId>>>()?;
    Ok(Json(get_papers(&state.scheduler, &ids).await?))
}

async fn get_papers(
    scheduler: &Scheduler,
    ids: &[ArxivId],
) -> Result<Vec<metadata::Paper>, ApiError> {
    let mut entries = Vec::new();
    for batch in ids.chunks(Arxiv::IDS_PER_REQUEST) {
        let papers = scheduler.paper_batch(batch.to_vec()).await?;
        entries.extend(papers.iter().cloned());
    }
    Ok(metadata::resolve_papers(ids, &entries)?)
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SearchParams {
    /// Native arXiv query, such as cat:cs.LG AND ti:diffusion.
    q: String,
    /// Zero-based result offset.
    #[serde(default)]
    start: u32,
    /// Maximum results to return, from 1 to 2000.
    #[serde(default = "default_limit")]
    #[schemars(range(min = 1, max = Arxiv::MAX_SEARCH_RESULTS))]
    limit: u16,
    /// Field to sort by. Defaults to relevance.
    #[serde(default)]
    sort_by: SearchSort,
    /// Sort direction. Defaults to desc.
    #[serde(default)]
    sort_order: SearchOrder,
}

fn default_limit() -> u16 {
    SearchOptions::DEFAULT_MAX_RESULTS
}

#[derive(Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SearchSort {
    #[default]
    Relevance,
    Submitted,
    Updated,
}

#[derive(Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SearchOrder {
    Asc,
    #[default]
    Desc,
}

async fn search(
    State(state): State<Service>,
    params: Result<Query<SearchParams>, QueryRejection>,
) -> Result<Response, ApiError> {
    let page = search_papers(&state.scheduler, query_params(params)?).await?;
    Ok(Json(page.as_ref()).into_response())
}

async fn search_papers(
    scheduler: &Scheduler,
    params: SearchParams,
) -> Result<Arc<metadata::SearchPage>, ApiError> {
    let opts = SearchOptions {
        max_results: params.limit,
        sort_by: match params.sort_by {
            SearchSort::Relevance => SortBy::Relevance,
            SearchSort::Submitted => SortBy::SubmittedDate,
            SearchSort::Updated => SortBy::LastUpdatedDate,
        },
        sort_order: match params.sort_order {
            SearchOrder::Asc => SortOrder::Ascending,
            SearchOrder::Desc => SortOrder::Descending,
        },
    };
    if params.q.trim().is_empty() {
        return Err(rxv_core::Error::BlankQuery.into());
    }
    if !(1..=Arxiv::MAX_SEARCH_RESULTS).contains(&params.limit) {
        return Err(rxv_core::Error::SearchLimit(params.limit).into());
    }
    scheduler.search(params.q, params.start, opts).await
}

async fn feed(
    State(state): State<Service>,
    path: Result<Path<String>, PathRejection>,
) -> Result<Response, ApiError> {
    let Path(category) = path.map_err(|error| ApiError::invalid_input(error.body_text()))?;
    let feed = list_announcements(&state.scheduler, category).await?;
    Ok(Json(feed.as_ref()).into_response())
}

async fn list_announcements(
    scheduler: &Scheduler,
    category: String,
) -> Result<Arc<metadata::AnnouncementFeed>, ApiError> {
    validate_category(&category)?;
    scheduler.feed(category).await
}

fn query_params<T>(params: Result<Query<T>, QueryRejection>) -> Result<T, ApiError> {
    params
        .map(|Query(params)| params)
        .map_err(|error| ApiError::invalid_input(error.body_text()))
}

#[derive(Clone, Debug)]
struct ApiError {
    status: StatusCode,
    body: ErrorResponse,
    /// How long arXiv should be left alone after this error.
    backoff: Option<Duration>,
}

/// The pause when arXiv asks for one without saying how long.
const DEFAULT_BACKOFF: Duration = Duration::from_secs(30);

impl ApiError {
    fn new(status: StatusCode, code: &str, message: impl Into<String>) -> Self {
        Self {
            status,
            body: ErrorResponse {
                code: code.into(),
                message: message.into(),
            },
            backoff: None,
        }
    }

    fn invalid_input(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_input", message)
    }

    fn queue_full() -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "queue_full",
            "the request queue is full",
        )
    }

    fn scheduler_stopped() -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorResponse::SCHEDULER_STOPPED,
            "the request scheduler stopped",
        )
    }

    fn upstream_timeout() -> Self {
        Self::new(
            StatusCode::GATEWAY_TIMEOUT,
            "upstream_timeout",
            "arXiv did not finish answering in time",
        )
    }

    fn unserializable(error: serde_json::Error) -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            format!("the result could not be serialized: {error}"),
        )
    }

    fn fetch_failed(error: tokio::task::JoinError) -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            format!("the request failed unexpectedly: {error}"),
        )
    }
}

impl From<rxv_core::Error> for ApiError {
    fn from(error: rxv_core::Error) -> Self {
        use rxv_core::{Error, ErrorKind};

        let (status, code) = match error.kind() {
            ErrorKind::InvalidInput => (StatusCode::BAD_REQUEST, "invalid_input"),
            ErrorKind::PaperNotFound => (StatusCode::NOT_FOUND, "paper_not_found"),
            ErrorKind::SourceNotFound => (StatusCode::NOT_FOUND, "source_not_found"),
            ErrorKind::Throttled => (StatusCode::SERVICE_UNAVAILABLE, "upstream_throttled"),
            ErrorKind::TooLarge => (StatusCode::BAD_GATEWAY, "too_large"),
            ErrorKind::UnexpectedContent => (StatusCode::BAD_GATEWAY, "unexpected_content"),
            ErrorKind::Upstream => (StatusCode::BAD_GATEWAY, "upstream_failure"),
            ErrorKind::Local => (StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
        };
        let backoff = match &error {
            Error::Throttled { retry_after, .. } => Some(retry_after.unwrap_or(DEFAULT_BACKOFF)),
            _ => None,
        };
        Self {
            backoff,
            ..Self::new(status, code, format!("{:#}", anyhow::Error::new(error)))
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(self.body)).into_response()
    }
}
