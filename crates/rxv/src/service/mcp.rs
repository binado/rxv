use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

use rmcp::{
    RoleServer,
    handler::server::wrapper::Parameters,
    model::{CallToolResult, ContentBlock},
    schemars::{self, JsonSchema},
    service::RequestContext,
    tool, tool_router,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};
use rxv_core::{Artifact, Arxiv, ArxivId, artifact};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{ApiError, Scheduler, SearchParams, get_papers, list_announcements, search_papers};

pub(super) fn service(
    scheduler: Scheduler,
    downloads: PathBuf,
) -> StreamableHttpService<ArxivTools, LocalSessionManager> {
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .enforce_origin_validation();
    StreamableHttpService::new(
        move || {
            Ok(ArxivTools {
                scheduler: scheduler.clone(),
                downloads: downloads.clone(),
            })
        },
        Arc::new(LocalSessionManager::default()),
        config,
    )
}

#[derive(Clone)]
pub(super) struct ArxivTools {
    scheduler: Scheduler,
    downloads: PathBuf,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PapersParams {
    /// From 1 to 100 arXiv IDs or arxiv.org paper URLs. Without a version, an ID means
    /// the latest one.
    #[schemars(length(min = 1, max = Arxiv::IDS_PER_REQUEST))]
    ids: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CategoryParams {
    /// arXiv category code, such as cs.LG or hep-th.
    category: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ArtifactParams {
    /// arXiv ID or arxiv.org paper URL, optionally including a version.
    id: String,
}

#[tool_router(server_handler)]
impl ArxivTools {
    #[tool(
        description = "Search arXiv and return a page of paper metadata with abstracts and links.",
        annotations(read_only_hint = true)
    )]
    async fn search_papers(
        &self,
        Parameters(params): Parameters<SearchParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        unless_cancelled(context, async {
            let page = search_papers(&self.scheduler, params).await?;
            structured(page.as_ref())
        })
        .await
    }

    #[tool(
        description = "Get arXiv paper metadata in the order of the requested IDs. Fails if any ID is invalid or has no paper.",
        annotations(read_only_hint = true)
    )]
    async fn get_papers(
        &self,
        Parameters(params): Parameters<PapersParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        unless_cancelled(context, async {
            let max = Arxiv::IDS_PER_REQUEST;
            if !(1..=max).contains(&params.ids.len()) {
                return Err(ApiError::invalid_input(format!(
                    "ids must hold from 1 to {max} IDs, not {}",
                    params.ids.len()
                )));
            }
            let ids = params
                .ids
                .iter()
                .map(|id| id.parse())
                .collect::<rxv_core::Result<Vec<_>>>()?;
            #[derive(Serialize)]
            struct Papers {
                papers: Vec<rxv_core::metadata::Paper>,
            }
            let papers = get_papers(&self.scheduler, &ids).await?;
            structured(Papers { papers })
        })
        .await
    }

    #[tool(
        description = "List the latest arXiv announcements for a category.",
        annotations(read_only_hint = true)
    )]
    async fn list_announcements(
        &self,
        Parameters(params): Parameters<CategoryParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        unless_cancelled(context, async {
            let feed = list_announcements(&self.scheduler, params.category).await?;
            structured(feed.as_ref())
        })
        .await
    }

    #[tool(
        description = "Download an arXiv paper PDF to a file in the server's downloads directory and return its path. A file already saved for this artifact and ID is returned without downloading again. Fails for files over 20 MiB, giving the direct arXiv URL.",
        annotations(read_only_hint = true)
    )]
    async fn get_paper_pdf(
        &self,
        Parameters(params): Parameters<ArtifactParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        unless_cancelled(context, self.download(params, Artifact::Pdf)).await
    }

    #[tool(
        description = "Download the submitted arXiv source to a file in the server's downloads directory and return its path. It may be a gzipped tar bundle, a gzipped single file, or a PDF, kept apart from the rendered PDF. A file already saved for this artifact and ID is returned without downloading again. Fails for files over 20 MiB, giving the direct arXiv URL.",
        annotations(read_only_hint = true)
    )]
    async fn get_paper_source(
        &self,
        Parameters(params): Parameters<ArtifactParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        unless_cancelled(context, self.download(params, Artifact::Source)).await
    }

    async fn download(
        &self,
        params: ArtifactParams,
        artifact: Artifact,
    ) -> Result<CallToolResult, ApiError> {
        let id = params.id.parse::<ArxivId>()?;
        let url = artifact.url(&id);
        if let Some(path) = existing_file(&self.downloads, &id, artifact) {
            return structured(saved_file(&path, url)?);
        }
        let bytes = self
            .scheduler
            .download(id.clone(), artifact)
            .await
            .map_err(|mut error| {
                error.body.message = format!("{}. Direct arXiv URL: {url}", error.body.message);
                error
            })?;
        let dir = cache_dir(&self.downloads, artifact);
        let path = dir.join(format!(
            "{}.{}",
            id.file_stem(),
            artifact::extension(&bytes)
        ));
        save_file(&dir, &path, &bytes)?;
        structured(saved_file(&path, url)?)
    }
}

#[derive(Serialize)]
struct SavedFile {
    path: String,
    mime_type: &'static str,
    size_bytes: u64,
    url: String,
}

fn saved_file(path: &Path, url: String) -> Result<SavedFile, ApiError> {
    let size_bytes = fs::metadata(path)
        .map_err(|error| save_error(path, error))?
        .len();
    // Saved downloads hold only PDF or gzip bytes.
    let mime_type = if path.extension().is_some_and(|ext| ext == "pdf") {
        "application/pdf"
    } else {
        "application/gzip"
    };
    Ok(SavedFile {
        path: path.to_string_lossy().into_owned(),
        mime_type,
        size_bytes,
        url,
    })
}

/// `downloads/pdf` or `downloads/src`, so a PDF-only source is not the rendered PDF.
fn cache_dir(downloads: &Path, artifact: Artifact) -> PathBuf {
    downloads.join(match artifact {
        Artifact::Pdf => "pdf",
        Artifact::Source => "src",
    })
}

fn existing_file(downloads: &Path, id: &ArxivId, artifact: Artifact) -> Option<PathBuf> {
    let extensions: &[&str] = match artifact {
        Artifact::Pdf => &["pdf"],
        Artifact::Source => &["pdf", "tar.gz", "gz"],
    };
    let dir = cache_dir(downloads, artifact);
    extensions
        .iter()
        .map(|ext| dir.join(format!("{}.{ext}", id.file_stem())))
        .find(|path| path.is_file())
}

/// Writes through a temporary file in the same directory, so a failed write
/// leaves nothing behind. A file saved by a concurrent call is reused.
fn save_file(dir: &Path, path: &Path, bytes: &[u8]) -> Result<(), ApiError> {
    fs::create_dir_all(dir).map_err(|error| save_error(dir, error))?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|error| save_error(dir, error))?;
    tmp.write_all(bytes)
        .map_err(|error| save_error(tmp.path(), error))?;
    match tmp.persist_noclobber(path) {
        Ok(_) => Ok(()),
        Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(save_error(path, error.error)),
    }
}

fn save_error(path: &Path, source: std::io::Error) -> ApiError {
    use axum::http::StatusCode;
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal_error",
        format!("saving {}: {source}", path.display()),
    )
}

/// Runs a tool until the client cancels the request or disconnects. Dropping `work`
/// tells the scheduler that nobody is waiting for it.
async fn unless_cancelled(
    context: RequestContext<RoleServer>,
    work: impl Future<Output = Result<CallToolResult, ApiError>>,
) -> CallToolResult {
    tokio::select! {
        () = context.ct.cancelled() => {
            CallToolResult::error(vec![ContentBlock::text("the request was cancelled")])
        }
        result = work => result.unwrap_or_else(tool_error),
    }
}

fn structured(value: impl Serialize) -> Result<CallToolResult, ApiError> {
    serde_json::to_value(value)
        .map(CallToolResult::structured)
        .map_err(ApiError::unserializable)
}

/// The same error body as the JSON API's.
fn tool_error(error: ApiError) -> CallToolResult {
    CallToolResult::structured_error(json!({
        "code": error.body.code,
        "message": error.body.message,
    }))
}
