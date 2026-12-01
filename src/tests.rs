use super::*;
use axum::http::HeaderMap;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};

async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{address}")
}

fn model_envelope(text: &str) -> Json<Value> {
    Json(json!({"candidates": [{"content": {"parts": [
        {"text": "internal thought", "thought": true}, {"text": text}
    ]}, "finishReason": "STOP"}]}))
}

async fn mock_gemini(
    State(requests): State<Arc<AtomicUsize>>,
    headers: HeaderMap,
    Json(request): Json<Value>,
) -> Response {
    assert_eq!(headers["x-goog-api-key"], "test-key");
    let generation = &request["generationConfig"];
    assert_eq!(generation["responseMimeType"], "application/json");
    assert!(generation.get("temperature").is_none());
    let context: Value = serde_json::from_str(request["contents"][0]["parts"][0]["text"].as_str().unwrap()).unwrap();
    let count = requests.fetch_add(1, Ordering::SeqCst);
    if count == 0 {
        assert_eq!(generation["thinkingConfig"]["thinkingLevel"], "LOW");
        return (StatusCode::BAD_REQUEST, Json(json!({"error": {"message": "thinking_level is not supported"}}))).into_response();
    }
    if count == 1 {
        assert!(generation.get("thinkingConfig").is_none());
        return model_envelope("{").into_response();
    }
    if context.get("question").is_some() {
        assert!(context.get("judgment").is_none());
        assert!(context.get("source_citations").is_none());
        let id = context["passages"][0]["id"].as_u64().unwrap();
        assert_eq!(context["passages"].as_array().unwrap().len(), 6);
        let question = context["question"].as_str().unwrap();
        let draft = if question.contains("mayor") {
            json!({"answered": false, "answer": "", "passage_ids": []})
        } else if question.contains("citation") {
            json!({"answered": true, "answer": "AIR 1999 SC 99999 controls.", "passage_ids": [id]})
        } else {
            json!({"answered": true, "answer": "The inspection found loose bolts.", "passage_ids": [id]})
        };
        return model_envelope(&draft.to_string()).into_response();
    }
    assert!(context["judgment"].as_str().unwrap().contains("[[PAGE 3]]"));
    assert!(context["source_citations"].as_array().unwrap().iter().any(|citation| citation["text"] == "(2017) 8 SCC 746"));
    let hindi = request["systemInstruction"]["parts"][0]["text"].as_str().unwrap().contains("Devanagari");
    let fact = if hindi { "अदालत ने (2017) 8 SCC 746 का उल्लेख किया।" } else { "The school received unsigned notice. (2017) 8 SCC 746 was discussed." };
    let draft = json!({
        "case_title": "River School v. District Board", "court": "SUPREME COURT OF INDIA", "date": "12 March 2025", "bench": "Justice Unknown",
        "facts": [{"text": fact, "citation_ids": [99_999]}],
        "issues": [], "arguments": [{"side": "respondent", "text": "AIR 1999 SC 99999 controls.", "citation_ids": [1]}],
        "decision": [{"text": "The permit suspension is set aside.", "citation_ids": []}], "reasoning": []
    });
    model_envelope(&draft.to_string()).into_response()
}

#[tokio::test]
async fn upload_brief_hindi_and_questions_use_the_source_ledger() {
    let requests = Arc::new(AtomicUsize::new(0));
    let model = serve(Router::new().route("/gemini", post(mock_gemini)).with_state(Arc::clone(&requests))).await;
    let app = serve(router(AppState::new(Gemini::with_test_endpoint(format!("{model}/gemini"))))).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let boundary = "nyayabrief-test-boundary";
    let contents = include_str!("../fixtures/mini_judgment.txt");
    let body = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"judgment.txt\"\r\nContent-Type: text/plain\r\n\r\n{contents}\r\n--{boundary}--\r\n");
    let upload = client.post(format!("{app}/api/judgments")).header("content-type", format!("multipart/form-data; boundary={boundary}"))
        .body(body).send().await.unwrap();
    assert_eq!(upload.status(), StatusCode::CREATED);
    assert_eq!(requests.load(Ordering::SeqCst), 0);
    let upload: Value = upload.json().await.unwrap();
    assert_eq!(upload["page_count"], 3);
    let id = upload["id"].as_str().unwrap();
    let judgment = format!("{app}/api/judgments/{id}");

    for language in ["en", "hi"] {
        let brief: Value = client.post(format!("{judgment}/summarise?lang={language}")).send().await.unwrap()
            .error_for_status().unwrap().json().await.unwrap();
        assert_eq!(brief["bench"], "");
        assert_eq!(brief["case_title"], "River School v. District Board");
        assert_eq!(brief["date"], "12 March 2025");
        assert_eq!(brief["stats"]["used_in_brief"], 1);
        assert_eq!(brief["stats"]["invented"], 1);
        let fact = &brief["facts"][0];
        assert_eq!(fact["verified"][0]["raw"], "(2017) 8 SCC 746");
        assert_ne!(fact["citation_ids"][0], 99_999);
        assert!(fact["evidence"]["page"].is_number());
        assert_eq!(brief["arguments"][0]["invented"][0]["raw"], "AIR 1999 SC 99999");
        assert!(brief["arguments"][0]["invented"][0].get("kanoon_url").is_none());
        if language == "hi" {
            assert!(fact["text"].as_str().unwrap().contains("अदालत"));
        }
    }
    assert_eq!(requests.load(Ordering::SeqCst), 4);

    for (question, withheld, invented) in [
        ("What did the bridge inspection find?", false, 0),
        ("What did the mayor say about the bridge?", true, 0),
        ("Which citation did the court mention about the bridge?", true, 1),
    ] {
        let answer: Value = client.post(format!("{judgment}/ask")).json(&json!({"question": question})).send().await.unwrap()
            .error_for_status().unwrap().json().await.unwrap();
        assert_eq!(answer["withheld"], withheld);
        assert_eq!(answer["answer"].is_null(), withheld);
        assert_eq!(answer["passages"].as_array().unwrap().len(), 6);
        assert_eq!(answer["invented"].as_array().unwrap().len(), invented);
    }
}
