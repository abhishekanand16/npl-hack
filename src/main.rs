mod brief;
mod citations;
mod eval;
mod clean;
mod extract;
mod gemini;
mod models;
mod openai;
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
use extract::{MAX_FILE_BYTES, extract_pages};
use models::{ModelChoice, ModelError, Models};
use serde::{Deserialize, Serialize};
use session::{Judgment, Sessions};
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

    fn judgment(&self, id: Uuid) -> Result<Arc<Judgment>, ApiError> {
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
            ModelError::Unavailable => Self(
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
    let judgment = tokio::task::spawn_blocking(move || {
        extract_pages(&name, &contents).map(Judgment::new)
    })
        .await
        .map_err(|_| ApiError(StatusCode::UNPROCESSABLE_ENTITY, "This judgment could not be read."))?
        .map_err(|error| {
            let status = match error {
                extract::ExtractError::UnsupportedFile => StatusCode::UNSUPPORTED_MEDIA_TYPE,
                _ => StatusCode::UNPROCESSABLE_ENTITY,
            };
            ApiError(status, error.message())
        })?;

    let (id, judgment) = state.sessions.insert(judgment);
    let payload = UploadResponse {
        id,
        page_count: judgment.pages.len(),
        char_count: judgment.char_count,
        citations: &judgment.citations,
    };
    Ok((StatusCode::CREATED, Json(payload)).into_response())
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

async fn summarise(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    query: Result<Query<BriefQuery>, QueryRejection>,
) -> Result<Json<BriefResponse>, ApiError> {
    let Query(query) = query
        .map_err(|_| ApiError(StatusCode::BAD_REQUEST, "Use lang=en or hi and model=auto, gemini or openai."))?;
    let judgment = state.judgment(id)?;
    let draft = state.models.summarise(&judgment, query.lang, query.model).await?;
    let brief = tokio::task::spawn_blocking(move || BriefResponse::check(&judgment, draft))
        .await
        .map_err(|_| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "The brief could not be checked."))?;
    Ok(Json(brief))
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
    let judgment = state.judgment(id)?;
    Ok(Json(judgment.verifier.check(&judgment.pages, text)))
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
) -> Result<Json<suggest::SuggestionReport>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError(StatusCode::BAD_REQUEST, "Use model=auto, gemini or openai."))?;
    let judgment = state.judgment(id)?;
    let suggestions = state.models.suggest_citations(&judgment, query.model).await?;
    let report = tokio::task::spawn_blocking(move || suggest::admit(&judgment.pages, &judgment.citations, suggestions))
        .await
        .map_err(|_| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "The suggested citations could not be checked."))?;
    Ok(Json(report))
}

async fn ask(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<Question>, JsonRejection>,
) -> Result<Json<AnswerResponse>, ApiError> {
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
    let judgment = state.judgment(id)?;
    let cases: Vec<String> = judgment.citations.iter()
        .filter(|citation| matches!(citation.kind, citations::CitationKind::Party | citations::CitationKind::Reporter | citations::CitationKind::Neutral))
        .map(|citation| citations::normalize(&citation.raw))
        .collect();
    let passages = judgment.evidence.rank_question(question, 6, &cases);
    if passages.first().is_none_or(|passage| passage.score == 0.0) {
        return Ok(Json(AnswerResponse::withhold(passages)));
    }
    let draft = state.models.ask(question, &passages, body.model).await?;
    Ok(Json(AnswerResponse::check(&judgment, draft, passages)))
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
        .route("/api/judgments/{id}/summarise", post(summarise))
        .route("/api/judgments/{id}/ask", post(ask))
        .route("/api/judgments/{id}/check", post(check_citations))
        .route("/api/judgments/{id}/suggest", post(suggest_citations))
        .fallback_service(ServeDir::new(web_root))
        .with_state(state)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.first().map(String::as_str) == Some("eval") {
        return eval::run(&arguments[1..]);
    }
    let models = Models::from_env()?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
    println!("NyayaBrief is listening on http://{}", listener.local_addr()?);
    axum::serve(listener, router(AppState::new(models))).await?;
    Ok(())
}

#[cfg(test)]
mod tests;
