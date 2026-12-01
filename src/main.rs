mod benchmark;
mod brief;
mod citations;
mod clean;
mod extract;
mod gemini;
mod models;
mod openai;
mod provider;
mod retrieve;
mod session;
mod suggest;
mod verify;

use axum::{
    Json, Router,
    extract::{
        DefaultBodyLimit, Multipart, Path, Query, State,
        multipart::{MultipartError, MultipartRejection},
        rejection::{JsonRejection, QueryRejection},
    },
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use brief::{AnswerResponse, BriefResponse, Language};
use extract::{ExtractError, Format, MAX_FILE_BYTES};
use models::{ModelChoice, ModelError, ModelId, ModelResult, Models};
use serde::{Deserialize, Serialize};
use session::{Document, Session, Sessions};
use std::{path::PathBuf, sync::Arc};
use tower_http::{limit::RequestBodyLimitLayer, services::ServeDir};
use uuid::Uuid;

const MAX_UPLOAD_BODY: usize = MAX_FILE_BYTES + 64 * 1024;
const MAX_QUESTION_CHARS: usize = 2_000;

#[derive(Clone)]
struct AppState {
    sessions: Arc<Sessions>,
    models: Models,
}

impl AppState {
    fn new(models: Models) -> Self {
        Self {
            sessions: Arc::new(Sessions::default()),
            models,
        }
    }

    fn session(&self, id: Uuid) -> Result<Arc<Session>, ApiError> {
        self.sessions.get(id).ok_or(ApiError(
            StatusCode::NOT_FOUND,
            "This judgment session has expired. Upload the file again.",
        ))
    }
}

struct ApiError(StatusCode, &'static str);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({"error": self.1}))).into_response()
    }
}

impl From<ModelError> for ApiError {
    fn from(error: ModelError) -> Self {
        match error {
            ModelError::NotConfigured(ModelChoice::Auto) => Self(
                StatusCode::SERVICE_UNAVAILABLE,
                "Set GEMINI_API_KEY or OPENAI_API_KEY on the server and restart NyayaBrief to generate briefs and answers.",
            ),
            ModelError::NotConfigured(ModelChoice::Gemini) => Self(
                StatusCode::SERVICE_UNAVAILABLE,
                "Set GEMINI_API_KEY on the server and restart NyayaBrief to use Gemini.",
            ),
            ModelError::NotConfigured(ModelChoice::OpenAi) => Self(
                StatusCode::SERVICE_UNAVAILABLE,
                "Set OPENAI_API_KEY on the server and restart NyayaBrief to use OpenAI.",
            ),
            ModelError::RateLimited => Self(
                StatusCode::BAD_GATEWAY,
                "The model provider is rate-limiting requests or its quota is exhausted. Check your API quota or try again shortly.",
            ),
            ModelError::Unavailable | ModelError::Rejected => Self(
                StatusCode::BAD_GATEWAY,
                "The model provider could not complete the request. Check the server's key, model setting and connection.",
            ),
            ModelError::InvalidResponse => Self(
                StatusCode::BAD_GATEWAY,
                "The model provider returned an incomplete response. Try again.",
            ),
        }
    }
}

fn file_too_large() -> ApiError {
    ApiError(StatusCode::PAYLOAD_TOO_LARGE, "The maximum file size is 20 MB.")
}

fn multipart_error(error: MultipartError) -> ApiError {
    if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
        file_too_large()
    } else {
        ApiError(
            StatusCode::BAD_REQUEST,
            "The upload could not be read. Try selecting the file again.",
        )
    }
}

#[derive(Serialize)]
struct UploadResponse<'a> {
    id: Uuid,
    page_count: usize,
    char_count: usize,
    citations: &'a [citations::Citation],
}

async fn upload(
    State(state): State<AppState>,
    multipart: Result<Multipart, MultipartRejection>,
) -> Result<Response, ApiError> {
    let mut multipart = multipart.map_err(|_| {
        ApiError(StatusCode::BAD_REQUEST, "Send a multipart upload with a file field.")
    })?;
    let mut upload = None;
    while let Some(mut field) = multipart.next_field().await.map_err(multipart_error)? {
        if field.name() != Some("file") {
            continue;
        }
        if upload.is_some() {
            return Err(ApiError(StatusCode::BAD_REQUEST, "Upload one judgment at a time."));
        }
        let name = field.file_name().unwrap_or("").to_owned();
        let mut contents = Vec::new();
        while let Some(chunk) = field.chunk().await.map_err(multipart_error)? {
            if contents.len() + chunk.len() > MAX_FILE_BYTES {
                return Err(file_too_large());
            }
            contents.extend_from_slice(&chunk);
        }
        upload = Some((name, contents));
    }
    let (name, contents) = upload.ok_or(ApiError(
        StatusCode::BAD_REQUEST,
        "Choose a PDF or .txt judgment to upload.",
    ))?;
    open_judgment(state, &name, contents).await
}

async fn demo(State(state): State<AppState>) -> Result<Response, ApiError> {
    open_judgment(state, "mini_judgment.txt", include_bytes!("../fixtures/mini_judgment.txt").to_vec()).await
}

impl From<ExtractError> for ApiError {
    fn from(error: ExtractError) -> Self {
        let status = match error {
            ExtractError::UnsupportedFile => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            _ => StatusCode::UNPROCESSABLE_ENTITY,
        };
        Self(status, error.message())
    }
}

async fn open_judgment(state: AppState, name: &str, contents: Vec<u8>) -> Result<Response, ApiError> {
    let format = Format::from_name(name)?;
    let (id, session, timing) = tokio::task::spawn_blocking(move || state.sessions.open(format, &contents))
        .await.map_err(|_| ApiError(StatusCode::UNPROCESSABLE_ENTITY, "This judgment could not be read."))??;
    let judgment = session.judgment();
    benchmark::profile("upload", &timing);
    let payload = UploadResponse {
        id,
        page_count: judgment.pages.len(),
        char_count: judgment.char_count,
        citations: &judgment.citations,
    };
    Ok((StatusCode::CREATED, Json(payload)).into_response())
}

async fn source_page(
    State(state): State<AppState>,
    Path((id, page)): Path<(Uuid, usize)>,
) -> Result<Response, ApiError> {
    let session = state.session(id)?;
    let text = page.checked_sub(1).and_then(|index| session.judgment().pages.get(index))
        .ok_or(ApiError(StatusCode::NOT_FOUND, "This source page does not exist."))?;
    Ok(text.clone().into_response())
}

async fn model_options(State(state): State<AppState>) -> Response {
    Json(state.models.options()).into_response()
}

#[derive(Deserialize)]
struct BriefQuery {
    #[serde(default)]
    lang: Language,
    #[serde(default)]
    model: ModelChoice,
}

fn brief_query(query: Result<Query<BriefQuery>, QueryRejection>) -> Result<BriefQuery, ApiError> {
    query.map(|Query(query)| query)
        .map_err(|_| ApiError(StatusCode::BAD_REQUEST, "Use lang=en or hi and model=auto, gemini or openai."))
}

fn lookup_brief(
    models: &Models, document: &Document, query: &BriefQuery,
) -> Result<Option<(ModelId, Arc<BriefResponse>)>, ModelError> {
    let primary = models.identity(query.model)?;
    let models = Some(primary).into_iter().chain(models.alternate(query.model));
    Ok(models.into_iter().find_map(|model| {
        document.cached_brief(model.clone(), query.lang).map(|brief| (model, brief))
    }))
}

fn brief_response(brief: &BriefResponse, model: ModelId, fallback_from: Option<ModelChoice>) -> Response {
    Json(ModelResult { result: brief, model, fallback_from }).into_response()
}

async fn cached_brief(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    query: Result<Query<BriefQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    let query = brief_query(query)?;
    let session = state.session(id)?;
    Ok(match lookup_brief(&state.models, &session.document, &query)? {
        Some((model, brief)) => brief_response(&brief, model, None),
        None => StatusCode::NO_CONTENT.into_response(),
    })
}

async fn summarise(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    query: Result<Query<BriefQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    let query = brief_query(query)?;
    let session = state.session(id)?;
    if let Some((model, brief)) = lookup_brief(&state.models, &session.document, &query)? {
        return Ok(brief_response(&brief, model, None));
    }
    let models = &state.models;
    let document = &session.document;
    let request = models.run(query.model, |provider| async move {
        document.brief(models.clone(), models.identity(provider)?, query.lang).await
    });
    let served = tokio::time::timeout(std::time::Duration::from_secs(125), request)
        .await.map_err(|_| ModelError::Unavailable)??;
    Ok(brief_response(&served.result, served.model, served.fallback_from))
}

#[derive(Deserialize)]
struct Question {
    question: String,
    #[serde(default)]
    model: ModelChoice,
}

#[derive(Deserialize)]
struct CheckRequest {
    text: String,
}

/// Checks citations in any text against the judgment, with no model call. This is the
/// same check every brief bullet and answer goes through, exposed for spot checks.
async fn check_citations(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<CheckRequest>, JsonRejection>,
) -> Result<Json<verify::CheckedCitations>, ApiError> {
    let Json(body) = body.map_err(|_| ApiError(StatusCode::BAD_REQUEST, "Send the text to check as a text string."))?;
    let text = body.text.trim();
    if text.is_empty() || text.chars().take(MAX_QUESTION_CHARS + 1).count() > MAX_QUESTION_CHARS {
        return Err(ApiError(StatusCode::BAD_REQUEST, "Enter text between 1 and 2,000 characters."));
    }
    let session = state.session(id)?;
    Ok(Json(session.check(text)))
}

#[derive(Deserialize)]
struct SuggestQuery {
    #[serde(default)]
    model: ModelChoice,
}

/// Asks the model for citations the ledger missed and keeps only those found in the text.
async fn suggest_citations(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    query: Result<Query<SuggestQuery>, QueryRejection>,
) -> Result<Json<ModelResult<suggest::SuggestionReport>>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError(StatusCode::BAD_REQUEST, "Use model=auto, gemini or openai."))?;
    let session = state.session(id)?;
    let served = state.models.run(query.model, |provider| state.models.suggest_citations(session.judgment(), provider)).await?;
    let report = tokio::task::spawn_blocking(move || {
        let judgment = session.judgment();
        let mut report = suggest::admit(&judgment.pages, &judgment.citations, served.result);
        session.add_suggestions(&mut report);
        report
    }).await.map_err(|_| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "The suggested citations could not be checked."))?;
    Ok(Json(ModelResult { result: report, model: served.model, fallback_from: served.fallback_from }))
}

async fn ask(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<Question>, JsonRejection>,
) -> Result<Response, ApiError> {
    let Json(body) = body.map_err(|_| {
        ApiError(StatusCode::BAD_REQUEST, "Send a question string and an optional model of auto, gemini or openai.")
    })?;
    let question = body.question.trim();
    if question.is_empty() || question.chars().take(MAX_QUESTION_CHARS + 1).count() > MAX_QUESTION_CHARS {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "Enter a question between 1 and 2,000 characters.",
        ));
    }
    let session = state.session(id)?;
    if let Some(passage) = session.citation_passage(question) {
        let verified = session.check(&passage.text).verified;
        return Ok(Json(AnswerResponse::quote(passage, verified)).into_response());
    }
    let judgment = session.judgment();
    let passages = judgment.evidence.for_question(question);
    if passages.first().is_none_or(|passage| passage.score == 0.0) {
        return Ok(Json(AnswerResponse::withhold(passages)).into_response());
    }
    let served = state.models.run(body.model, |provider| state.models.ask(question, &passages, provider)).await?;
    let result = AnswerResponse::check(judgment, served.result, passages);
    Ok(Json(ModelResult { result, model: served.model, fallback_from: served.fallback_from }).into_response())
}

fn router(state: AppState) -> Router {
    let web_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("web");
    let upload_route = Router::new()
        .route("/api/judgments", post(upload))
        .layer(DefaultBodyLimit::disable())
        .layer(RequestBodyLimitLayer::new(MAX_UPLOAD_BODY));
    Router::new()
        .merge(upload_route)
        .route("/api/models", get(model_options))
        .route("/api/demo", post(demo))
        .route("/api/judgments/{id}/pages/{page}", get(source_page))
        .route("/api/judgments/{id}/summarise", get(cached_brief).post(summarise))
        .route("/api/judgments/{id}/ask", post(ask))
        .route("/api/judgments/{id}/check", post(check_citations))
        .route("/api/judgments/{id}/suggest", post(suggest_citations))
        .fallback_service(ServeDir::new(web_root))
        .with_state(state)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    if benchmark::run(std::env::args().skip(1).collect()).await? {
        return Ok(());
    }
    let models = Models::from_env()?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
    println!("NyayaBrief is listening on http://{}", listener.local_addr()?);
    axum::serve(listener, router(AppState::new(models))).await?;
    Ok(())
}

#[cfg(test)]
mod tests;
