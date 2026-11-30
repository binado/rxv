use std::sync::Arc;

use base64::{Engine, engine::general_purpose::STANDARD};
use rmcp::{
    handler::server::wrapper::Parameters,
    model::{CallToolResult, ContentBlock, ResourceContents},
    schemars::{self, JsonSchema},
    tool, tool_router,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};
use rxv_core::{Artifact, ArxivId, artifact};
use serde::{Deserialize, Serialize};

use super::{
    ApiError, Job, Reply, Scheduler, SearchParams, get_papers, list_announcements, search_papers,
};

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
struct PapersParams {
    /// arXiv IDs or arxiv.org paper URLs, optionally including a version.
    ids: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
struct CategoryParams {
    /// arXiv category code, such as cs.LG or hep-th.
    category: String,
}

#[derive(Deserialize, JsonSchema)]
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
    async fn search_papers(&self, Parameters(params): Parameters<SearchParams>) -> CallToolResult {
        match search_papers(&self.scheduler, params).await {
            Ok(result) => {
                let Reply::Search(page) = result.as_ref() else {
                    unreachable!()
                };
                structured(page)
            }
            Err(error) => tool_error(error.body.message),
        }
    }

    #[tool(
        description = "Get arXiv paper metadata in the order of the requested IDs.",
        annotations(read_only_hint = true)
    )]
    async fn get_papers(&self, Parameters(params): Parameters<PapersParams>) -> CallToolResult {
        let ids = match params
            .ids
            .iter()
            .map(|id| id.parse())
            .collect::<rxv_core::Result<Vec<_>>>()
        {
            Ok(ids) => ids,
            Err(error) => return tool_error(error.to_string()),
        };
        #[derive(Serialize)]
        struct Papers {
            papers: Vec<rxv_core::metadata::Paper>,
        }
        match get_papers(&self.scheduler, &ids).await {
            Ok(papers) => structured(Papers { papers }),
            Err(error) => tool_error(error.body.message),
        }
    }

    #[tool(
        description = "List the latest arXiv announcements for a category.",
        annotations(read_only_hint = true)
    )]
    async fn list_announcements(
        &self,
        Parameters(params): Parameters<CategoryParams>,
    ) -> CallToolResult {
        match list_announcements(&self.scheduler, params.category).await {
            Ok(result) => {
                let Reply::Feed(feed) = result.as_ref() else {
                    unreachable!()
                };
                structured(feed)
            }
            Err(error) => tool_error(error.body.message),
        }
    }

    #[tool(
        description = "Download an arXiv paper PDF as an embedded binary resource, up to 20 MiB.",
        annotations(read_only_hint = true)
    )]
    async fn get_paper_pdf(
        &self,
        Parameters(params): Parameters<ArtifactParams>,
    ) -> CallToolResult {
        self.download(params, Artifact::Pdf).await
    }

    #[tool(
        description = "Download the submitted arXiv source as an embedded binary resource, up to 20 MiB. It may be a gzip archive, a gzipped single file, or a PDF.",
        annotations(read_only_hint = true)
    )]
    async fn get_paper_source(
        &self,
        Parameters(params): Parameters<ArtifactParams>,
    ) -> CallToolResult {
        self.download(params, Artifact::Source).await
    }

    async fn download(&self, params: ArtifactParams, artifact: Artifact) -> CallToolResult {
        let id = match params.id.parse::<ArxivId>() {
            Ok(id) => id,
            Err(error) => return tool_error(error.to_string()),
        };
        let url = artifact.url(&id);
        let result = match self.scheduler.request(Job::Download(id, artifact)).await {
            Ok(result) => result,
            Err(ApiError { body, .. }) => {
                return tool_error(format!("{}. Direct arXiv URL: {url}", body.message));
            }
        };
        let Reply::Download(bytes) = result.as_ref() else {
            unreachable!()
        };
        let mime_type = match (artifact, artifact::extension(bytes)) {
            (Artifact::Pdf, _) | (_, "pdf") => "application/pdf",
            (_, "gz" | "tar.gz") => "application/gzip",
            _ => "application/octet-stream",
        };
        CallToolResult::success(vec![ContentBlock::resource(
            ResourceContents::blob(STANDARD.encode(bytes), url).with_mime_type(mime_type),
        )])
    }
}

fn structured(value: impl Serialize) -> CallToolResult {
    match serde_json::to_value(value) {
        Ok(value) => CallToolResult::structured(value),
        Err(error) => tool_error(error.to_string()),
    }
}

fn tool_error(message: String) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message)])
}
