use crate::models::ModelError;
use reqwest::{Client, RequestBuilder, StatusCode};
use serde::Serialize;

#[derive(Clone)]
pub(crate) struct ProviderClient {
    client: Client,
    #[cfg(test)]
    mock: Option<axum::Router>,
}

pub(crate) struct ProviderResponse {
    pub status: StatusCode,
    pub body: String,
}

#[derive(Default, Serialize)]
pub(crate) struct Usage {
    pub attempts: usize,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

impl ProviderClient {
    pub(crate) fn new(client: Client) -> Self {
        Self {
            client,
            #[cfg(test)]
            mock: None,
        }
    }

    pub(crate) fn post(&self, endpoint: &str) -> RequestBuilder {
        self.client.post(endpoint)
    }

    pub(crate) async fn send(&self, request: RequestBuilder) -> Result<ProviderResponse, ModelError> {
        let request = request.build().map_err(|_| ModelError::InvalidResponse)?;
        #[cfg(test)]
        if let Some(service) = &self.mock {
            use axum::{body::{Body, to_bytes}, http::Request};
            use tower::ServiceExt;

            let body = request.body().and_then(|body| body.as_bytes()).unwrap_or(&[]);
            let mut outgoing = Request::builder()
                .method(request.method())
                .uri(request.url().as_str())
                .body(Body::from(body.to_vec()))
                .unwrap();
            *outgoing.headers_mut() = request.headers().clone();
            let response = service.clone().oneshot(outgoing).await.unwrap();
            let status = response.status();
            let bytes = to_bytes(response.into_body(), 2 * 1024 * 1024).await.unwrap();
            let body = String::from_utf8(bytes.to_vec()).unwrap();
            return Ok(ProviderResponse { status, body });
        }

        let response = self.client.execute(request).await.map_err(|_| ModelError::Unavailable)?;
        let status = response.status();
        let body = response.text().await.map_err(|_| ModelError::Unavailable)?;
        Ok(ProviderResponse { status, body })
    }

    #[cfg(test)]
    pub(crate) fn mock(service: axum::Router) -> Self {
        Self { client: Client::new(), mock: Some(service) }
    }
}

pub(crate) fn status_error(status: StatusCode) -> ModelError {
    if status == StatusCode::TOO_MANY_REQUESTS {
        ModelError::RateLimited
    } else if status.is_server_error() || status == StatusCode::REQUEST_TIMEOUT {
        ModelError::Unavailable
    } else {
        ModelError::Rejected
    }
}
