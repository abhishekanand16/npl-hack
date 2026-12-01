use crate::{models::{ModelError, Output}, provider::{ProviderClient, Usage, status_error}};
use reqwest::{StatusCode, header::HeaderValue};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

const DEFAULT_MODEL: &str = "gemini-3.8-flash";

#[derive(Clone)]
pub(crate) struct Gemini {
    client: ProviderClient,
    endpoint: String,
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

    pub(crate) fn new(client: ProviderClient, key: Option<String>, model: Option<String>) -> Option<Self> {
        let key = key?;
        let key = key.trim();
        if key.is_empty() {
            return None;
        }
        let mut key = HeaderValue::from_str(key).ok()?;
        key.set_sensitive(true);

        let model = model.and_then(valid_model).unwrap_or_else(|| DEFAULT_MODEL.to_owned());
        let endpoint = model_endpoint(&model);
        Some(Self { client, endpoint, model, key })
    }

    pub(crate) async fn generate<T: DeserializeOwned>(
        &self, instruction: &str, input: &str, output: Output, schema: &Value, max_tokens: usize, usage: &mut Usage,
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
        loop {
            usage.attempts += 1;
            let response = self.client.send(self.client.post(&self.endpoint)
                .header("x-goog-api-key", self.key.clone()).json(&request)).await?;
            if response.status == StatusCode::BAD_REQUEST && with_thinking && thinking_rejected(&response.body) {
                request["generationConfig"].as_object_mut().unwrap().remove("thinkingConfig");
                with_thinking = false;
                continue;
            }
            if !response.status.is_success() {
                return Err(status_error(response.status));
            }
            let envelope: Value = serde_json::from_str(&response.body).map_err(|_| ModelError::InvalidResponse)?;
            let tokens = &envelope["usageMetadata"];
            usage.input_tokens = tokens["promptTokenCount"].as_u64();
            usage.output_tokens = tokens["candidatesTokenCount"].as_u64()
                .map(|count| count + tokens["thoughtsTokenCount"].as_u64().unwrap_or(0));
            return parse_candidate(&envelope).ok_or(ModelError::InvalidResponse);
        }
    }

    #[cfg(test)]
    pub(crate) fn with_mock(service: axum::Router) -> Self {
        let mut gemini = Self::new(ProviderClient::mock(service), Some("test-key".to_owned()), None).unwrap();
        gemini.endpoint = "http://provider.test/gemini".to_owned();
        gemini
    }
}
