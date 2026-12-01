use crate::{models::{ModelError, Output}, provider::{ProviderClient, Usage, status_error}};
use reqwest::header;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

const DEFAULT_MODEL: &str = "gpt-6-luna";
const RESPONSES_ENDPOINT: &str = "https://api.openai.com/v1/responses";

#[derive(Clone)]
pub(crate) struct OpenAi {
    client: ProviderClient,
    endpoint: String,
    model: String,
    authorization: header::HeaderValue,
}

// The shared schemas use Gemini's type names. OpenAI requires lowercase
// JSON Schema types and closed objects for strict structured output.
fn make_strict_schema(schema: &mut Value) {
    if let Some(kind) = schema["type"].as_str() {
        schema["type"] = Value::String(kind.to_ascii_lowercase());
    }
    if let Some(properties) = schema.get_mut("properties").and_then(Value::as_object_mut) {
        for property in properties.values_mut() {
            make_strict_schema(property);
        }
        schema["additionalProperties"] = Value::Bool(false);
    }
    if let Some(items) = schema.get_mut("items") {
        make_strict_schema(items);
    }
}

fn parse_response<T: DeserializeOwned>(envelope: &Value) -> Option<T> {
    if envelope["status"] != "completed" {
        return None;
    }
    let mut text = String::new();
    for item in envelope["output"].as_array()? {
        if item["type"] != "message" {
            continue;
        }
        for part in item["content"].as_array()? {
            match part["type"].as_str() {
                Some("output_text") => text.push_str(part["text"].as_str()?),
                Some("refusal") => return None,
                _ => {}
            }
        }
    }
    serde_json::from_str(&text).ok()
}

impl OpenAi {
    pub(crate) fn model(&self) -> &str {
        &self.model
    }

    pub(crate) fn new(client: ProviderClient, key: Option<String>, model: Option<String>) -> Option<Self> {
        let key = key?;
        let key = key.trim();
        if key.is_empty() {
            return None;
        }
        let mut authorization = header::HeaderValue::from_str(&format!("Bearer {key}")).ok()?;
        authorization.set_sensitive(true);
        let model = model
            .as_deref()
            .map(str::trim)
            .filter(|model| !model.is_empty())
            .unwrap_or(DEFAULT_MODEL)
            .to_owned();
        Some(Self {
            client,
            endpoint: RESPONSES_ENDPOINT.to_owned(),
            model,
            authorization,
        })
    }

    pub(crate) async fn generate<T: DeserializeOwned>(
        &self,
        instruction: &str,
        input: &str,
        output: Output,
        mut schema: Value,
        max_tokens: usize,
        usage: &mut Usage,
    ) -> Result<T, ModelError> {
        make_strict_schema(&mut schema);
        let (name, max_output_tokens) = match output {
            Output::Brief => ("judgment_brief", max_tokens),
            Output::Translation => ("brief_translation", max_tokens),
            Output::Answer => ("judgment_answer", 2_048),
            Output::Citations => ("judgment_citations", max_tokens),
        };
        let mut request = json!({
            "model": self.model,
            "instructions": instruction,
            "input": input,
            "store": false,
            "max_output_tokens": max_output_tokens,
            "text": {"format": {"type": "json_schema", "name": name, "strict": true, "schema": schema}}
        });
        if self.model == DEFAULT_MODEL {
            request["reasoning"] = json!({"effort": "low"});
        }
        usage.attempts += 1;
        let response = self.client.send(self.client.post(&self.endpoint)
            .header(header::AUTHORIZATION, self.authorization.clone()).json(&request)).await?;
        if !response.status.is_success() {
            return Err(status_error(response.status));
        }
        let envelope: Value = serde_json::from_str(&response.body).map_err(|_| ModelError::InvalidResponse)?;
        usage.input_tokens = envelope["usage"]["input_tokens"].as_u64();
        usage.output_tokens = envelope["usage"]["output_tokens"].as_u64();
        parse_response(&envelope).ok_or(ModelError::InvalidResponse)
    }

    #[cfg(test)]
    pub(crate) fn with_mock(service: axum::Router) -> Self {
        let mut openai = Self::new(ProviderClient::mock(service), Some("test-openai-key".to_owned()), None).unwrap();
        openai.endpoint = "http://provider.test/openai".to_owned();
        openai
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_structured_output_and_rejects_incomplete_or_refused_responses() {
        let mut response = json!({
            "status": "completed",
            "output": [
                {"type": "reasoning", "summary": []},
                {"type": "message", "content": [{"type": "output_text", "text": "{\"answer\":\"Yes\"}"}]}
            ]
        });
        assert_eq!(parse_response::<Value>(&response), Some(json!({"answer": "Yes"})));

        response["status"] = json!("incomplete");
        assert_eq!(parse_response::<Value>(&response), None);

        response["status"] = json!("completed");
        response["output"][1]["content"][0] = json!({"type": "refusal", "refusal": "Unable to answer"});
        assert_eq!(parse_response::<Value>(&response), None);
    }
}
