use std::sync::Arc;

use base64::{Engine, engine::general_purpose::STANDARD};
use rmcp::{
    RoleServer,
    handler::server::wrapper::Parameters,
    model::{CallToolResult, ContentBlock, ResourceContents},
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
) -> StreamableHttpService<ArxivTools, LocalSessionManager> {
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .enforce_origin_validation();
    StreamableHttpService::new(
        move || {
            Ok(ArxivTools {
                scheduler: scheduler.clone(),
            })
        },
        Arc::new(LocalSessionManager::default()),
        config,
    )
}

#[derive(Clone)]
pub(super) struct ArxivTools {
    scheduler: Scheduler,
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
        description = "Download an arXiv paper PDF as an embedded binary resource. Fails for files over 20 MiB, giving the direct arXiv URL.",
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
        description = "Download the submitted arXiv source as an embedded binary resource. It may be a gzipped tar bundle, a gzipped single file, or a PDF. Fails for files over 20 MiB, giving the direct arXiv URL.",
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
        let bytes = self
            .scheduler
            .download(id, artifact)
            .await
            .map_err(|mut error| {
                error.body.message = format!("{}. Direct arXiv URL: {url}", error.body.message);
                error
            })?;
        // The download holds only PDF or gzip bytes.
        let mime_type = match artifact::extension(&bytes) {
            "pdf" => "application/pdf",
            _ => "application/gzip",
        };
        Ok(CallToolResult::success(vec![ContentBlock::resource(
            ResourceContents::blob(STANDARD.encode(bytes.as_slice()), url)
                .with_mime_type(mime_type),
        )]))
    }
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
