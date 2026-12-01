use crate::models::{ModelError, Output};
use reqwest::{Client, StatusCode, header::HeaderValue};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::time::Duration;

const DEFAULT_MODEL: &str = "gemini-3.8-flash";
const DEFAULT_FALLBACK_MODEL: &str = "gemini-3.5-flash";

// Free-tier Gemini often answers 429/500/503 under load; these usually clear within seconds.
#[cfg(not(test))]
const TRANSIENT_RETRY_DELAYS: [Duration; 3] =
    [Duration::from_secs(2), Duration::from_secs(5), Duration::from_secs(10)];
#[cfg(test)]
const TRANSIENT_RETRY_DELAYS: [Duration; 3] = [Duration::ZERO; 3];

#[derive(Clone)]
pub(crate) struct Gemini {
    client: Client,
    endpoint: String,
    /// Tried once when the primary model is still overloaded after the transient retries.
    fallback_endpoint: Option<String>,
    model: String,
    key: HeaderValue,
}

fn valid_model(value: String) -> Option<String> {
    let model = value.trim().trim_start_matches("models/");
    (!model.is_empty() && model.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')))
        .then(|| model.to_owned())
}

fn model_endpoint(model: &str) -> String {
    format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent")
}

fn is_transient(status: StatusCode) -> bool {
    matches!(status, StatusCode::TOO_MANY_REQUESTS | StatusCode::INTERNAL_SERVER_ERROR | StatusCode::SERVICE_UNAVAILABLE)
}

fn parse_candidate<T: DeserializeOwned>(envelope: &Value) -> Option<T> {
    let candidate = &envelope["candidates"][0];
    if candidate["finishReason"].as_str().is_some_and(|reason| reason != "STOP") {
        return None;
    }
    let parts = candidate["content"]["parts"].as_array()?;
    let text: String = parts.iter().filter(|part| part["thought"].as_bool() != Some(true))
        .filter_map(|part| part["text"].as_str()).collect();
    serde_json::from_str(&text).ok()
}

fn thinking_rejected(message: &str) -> bool {
    let message = message.to_ascii_lowercase().replace(['_', ' ', '.'], "");
    message.contains("thinkinglevel") || message.contains("thinkingconfig")
}

impl Gemini {
    pub(crate) fn model(&self) -> &str {
        &self.model
    }

    pub(crate) fn new(client: Client, key: Option<String>, model: Option<String>) -> Option<Self> {
        let key = key?;
        let key = key.trim();
        if key.is_empty() {
            return None;
        }
        let mut key = HeaderValue::from_str(key).ok()?;
        key.set_sensitive(true);

        let model = model.and_then(valid_model).unwrap_or_else(|| DEFAULT_MODEL.to_owned());
        let endpoint = model_endpoint(&model);
        let mut gemini = Self { client, endpoint, fallback_endpoint: None, model, key };
        gemini.set_fallback(None);
        Some(gemini)
    }

    /// Sets the Gemini model tried when the primary one stays overloaded.
    /// `None` uses the default; a value equal to the primary model disables the fallback.
    pub(crate) fn set_fallback(&mut self, model: Option<String>) {
        let fallback = model.and_then(valid_model).unwrap_or_else(|| DEFAULT_FALLBACK_MODEL.to_owned());
        self.fallback_endpoint = (fallback != self.model).then(|| model_endpoint(&fallback));
    }

    pub(crate) async fn generate<T: DeserializeOwned>(
        &self, instruction: &str, input: &str, output: Output, schema: &Value, max_tokens: usize,
    ) -> Result<T, ModelError> {
        // Gemini 3.8 Flash starts at LOW. Other Flash models may accept MINIMAL.
        let thinking = if matches!(output, Output::Answer) && self.model != DEFAULT_MODEL {
            "MINIMAL"
        } else {
            "LOW"
        };
        let mut request = json!({
            "systemInstruction": {"parts": [{"text": instruction}]},
            "contents": [{"role": "user", "parts": [{"text": input}]}],
            "generationConfig": {
                "responseMimeType": "application/json", "responseSchema": schema,
                "thinkingConfig": {"thinkingLevel": thinking}, "maxOutputTokens": max_tokens
            }
        });
        let mut with_thinking = true;
        let mut retry_parse = true;
        let mut endpoint = &self.endpoint;
        let mut transient_delays = TRANSIENT_RETRY_DELAYS.iter();
        loop {
            let response = self.client.post(endpoint).header("x-goog-api-key", self.key.clone()).json(&request)
                .send().await.map_err(|_| ModelError::Unavailable)?;
            let status = response.status();
            if is_transient(status) {
                if let Some(delay) = transient_delays.next() {
                    tokio::time::sleep(*delay).await;
                    continue;
                }
                if let Some(fallback) = self.fallback_endpoint.as_ref().filter(|fallback| *fallback != endpoint) {
                    eprintln!("Gemini {} is overloaded (HTTP {status}); switching to the fallback model.", self.model);
                    endpoint = fallback;
                    transient_delays = TRANSIENT_RETRY_DELAYS.iter();
                    continue;
                }
            }
            if status == StatusCode::BAD_REQUEST && with_thinking {
                if thinking_rejected(&response.text().await.unwrap_or_default()) {
                    request["generationConfig"].as_object_mut().unwrap().remove("thinkingConfig");
                    with_thinking = false;
                    continue;
                }
                return Err(ModelError::Unavailable);
            }
            if status == StatusCode::TOO_MANY_REQUESTS {
                return Err(ModelError::RateLimited);
            }
            if !status.is_success() {
                return Err(ModelError::Unavailable);
            }
            let envelope = response.json::<Value>().await.ok();
            if let Some(result) = envelope.as_ref().and_then(parse_candidate) {
                return Ok(result);
            }
            if !retry_parse {
                return Err(ModelError::InvalidResponse);
            }
            retry_parse = false;
        }
    }

    #[cfg(test)]
    pub(crate) fn with_test_endpoint(endpoint: String) -> Self {
        let client = Client::builder().no_proxy().build().unwrap();
        let mut gemini = Self::new(client, Some("test-key".to_owned()), None).unwrap();
        gemini.endpoint = endpoint;
        gemini.fallback_endpoint = None;
        gemini
    }

    #[cfg(test)]
    pub(crate) fn with_test_fallback(mut self, endpoint: String) -> Self {
        self.fallback_endpoint = Some(endpoint);
        self
    }
}
