use super::*;
use crate::{gemini::Gemini, openai::OpenAi};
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

async fn upload_example(client: &reqwest::Client, app: &str) -> String {
    let boundary = "nyayabrief-test-boundary";
    let contents = include_str!("../fixtures/mini_judgment.txt");
    let body = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"judgment.txt\"\r\nContent-Type: text/plain\r\n\r\n{contents}\r\n--{boundary}--\r\n");
    let upload = client.post(format!("{app}/api/judgments")).header("content-type", format!("multipart/form-data; boundary={boundary}"))
        .body(body).send().await.unwrap();
    assert_eq!(upload.status(), StatusCode::CREATED);
    let upload: Value = upload.json().await.unwrap();
    assert_eq!(upload["page_count"], 3);
    let id = upload["id"].as_str().unwrap();
    format!("{app}/api/judgments/{id}")
}

#[tokio::test]
async fn upload_brief_hindi_and_questions_use_the_source_ledger() {
    let requests = Arc::new(AtomicUsize::new(0));
    let model = serve(Router::new().route("/gemini", post(mock_gemini)).with_state(Arc::clone(&requests))).await;
    let models = Models::with_test_providers(Some(Gemini::with_test_endpoint(format!("{model}/gemini"))), None);
    let app = serve(router(AppState::new(models))).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let judgment = upload_example(&client, &app).await;
    assert_eq!(requests.load(Ordering::SeqCst), 0);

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

async fn mock_openai(headers: HeaderMap, Json(request): Json<Value>) -> Json<Value> {
    assert_eq!(headers["authorization"], "Bearer test-openai-key");
    assert_eq!(request["model"], "gpt-6-luna");
    assert_eq!(request["store"], false);
    assert_eq!(request["reasoning"]["effort"], "low");
    let format = &request["text"]["format"];
    assert_eq!(format["type"], "json_schema");
    assert_eq!(format["strict"], true);
    assert_eq!(format["schema"]["type"], "object");
    assert_eq!(format["schema"]["additionalProperties"], false);
    let input: Value = serde_json::from_str(request["input"].as_str().unwrap()).unwrap();

    let draft = if format["name"] == "judgment_brief" {
        assert_eq!(request["max_output_tokens"], 8_192);
        assert!(input["judgment"].as_str().unwrap().contains("[[PAGE 3]]"));
        let argument = &format["schema"]["properties"]["arguments"]["items"];
        assert_eq!(argument["additionalProperties"], false);
        assert_eq!(argument["properties"]["citation_ids"]["items"]["type"], "integer");
        json!({
            "case_title": "River School v. District Board", "court": "SUPREME COURT OF INDIA",
            "date": "12 March 2025", "bench": "Justice Unknown",
            "facts": [{"text": "(2017) 8 SCC 746 was discussed.", "citation_ids": [99_999]}],
            "issues": [], "arguments": [], "decision": [], "reasoning": []
        })
    } else {
        assert_eq!(format["name"], "judgment_answer");
        assert_eq!(request["max_output_tokens"], 2_048);
        assert!(input.get("judgment").is_none());
        assert_eq!(input["passages"].as_array().unwrap().len(), 6);
        json!({"answered": true, "answer": "The inspection found loose bolts.", "passage_ids": [input["passages"][0]["id"]]})
    };
    Json(json!({
        "status": "completed",
        "output": [
            {"type": "reasoning", "summary": []},
            {"type": "message", "role": "assistant", "status": "completed",
                "content": [{"type": "output_text", "text": draft.to_string()}]}
        ]
    }))
}

#[tokio::test]
async fn openai_handles_briefs_and_questions_when_gemini_is_rate_limited_or_absent() {
    let gemini_requests = Arc::new(AtomicUsize::new(0));
    let requests = Arc::clone(&gemini_requests);
    let rate_limited = move || {
        let requests = Arc::clone(&requests);
        async move {
            requests.fetch_add(1, Ordering::SeqCst);
            StatusCode::TOO_MANY_REQUESTS
        }
    };
    let providers = serve(Router::new().route("/gemini", post(rate_limited)).route("/openai", post(mock_openai))).await;
    let gemini = Gemini::with_test_endpoint(format!("{providers}/gemini"));
    let openai = OpenAi::with_test_endpoint(format!("{providers}/openai"));
    let client = reqwest::Client::builder().no_proxy().build().unwrap();

    for primary in [Some(gemini), None] {
        let models = Models::with_test_providers(primary, Some(openai.clone()));
        let app = serve(router(AppState::new(models))).await;
        let judgment = upload_example(&client, &app).await;
        let brief: Value = client.post(format!("{judgment}/summarise")).send().await.unwrap()
            .error_for_status().unwrap().json().await.unwrap();
        assert_eq!(brief["case_title"], "River School v. District Board");
        assert_eq!(brief["bench"], "");
        assert_eq!(brief["facts"][0]["verified"][0]["raw"], "(2017) 8 SCC 746");
        assert_eq!(brief["stats"]["used_in_brief"], 1);

        let answer: Value = client.post(format!("{judgment}/ask"))
            .json(&json!({"question": "What did the bridge inspection find?"})).send().await.unwrap()
            .error_for_status().unwrap().json().await.unwrap();
        assert_eq!(answer["withheld"], false);
        assert_eq!(answer["answer"], "The inspection found loose bolts.");
    }
    // Two requests (brief, answer), each tried once plus three transient retries.
    assert_eq!(gemini_requests.load(Ordering::SeqCst), 8);
}

#[tokio::test]
async fn gemini_retries_an_overloaded_model_then_uses_the_fallback_model() {
    let overloaded = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&overloaded);
    let busy = move || {
        let counter = Arc::clone(&counter);
        async move {
            counter.fetch_add(1, Ordering::SeqCst);
            StatusCode::SERVICE_UNAVAILABLE
        }
    };
    let fallback_requests = Arc::new(AtomicUsize::new(0));
    let model = serve(Router::new().route("/busy", post(busy)).route("/gemini", post(mock_gemini))
        .with_state(Arc::clone(&fallback_requests))).await;
    let gemini = Gemini::with_test_endpoint(format!("{model}/busy")).with_test_fallback(format!("{model}/gemini"));
    let app = serve(router(AppState::new(Models::with_test_providers(Some(gemini), None)))).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let judgment = upload_example(&client, &app).await;
    let brief: Value = client.post(format!("{judgment}/summarise")).send().await.unwrap()
        .error_for_status().unwrap().json().await.unwrap();
    assert_eq!(brief["case_title"], "River School v. District Board");
    // The primary model is tried once plus three transient retries before the switch.
    assert_eq!(overloaded.load(Ordering::SeqCst), 4);
    assert!(fallback_requests.load(Ordering::SeqCst) >= 1);
}

#[tokio::test]
async fn check_endpoint_sorts_citations_into_verified_review_and_invented_without_a_model() {
    let app = serve(router(AppState::new(Models::with_test_providers(None, None)))).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let judgment = upload_example(&client, &app).await;
    let text = "Tara Sen v. Town Board, (2017) 8 SCC 746; AIR 2014 SC 2765; Kesavananda Bharati v. State of Kerala, (1973) 4 SCC 225.";
    let checked: Value = client.post(format!("{judgment}/check")).json(&json!({"text": text})).send().await.unwrap()
        .error_for_status().unwrap().json().await.unwrap();
    let raws = |key: &str| checked[key].as_array().unwrap().iter().map(|span| span["raw"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    assert_eq!(raws("verified"), ["Tara Sen v. Town Board", "(2017) 8 SCC 746"]);
    assert_eq!(raws("review"), ["AIR 2014 SC 2765"]);
    assert_eq!(checked["review"][0]["closest"]["raw"], "AIR 2014 SC 2756");
    assert_eq!(checked["review"][0]["closest"]["pages"], json!([2]));
    assert_eq!(raws("invented"), ["Kesavananda Bharati v. State of Kerala", "(1973) 4 SCC 225"]);

    let empty = client.post(format!("{judgment}/check")).json(&json!({"text": "  "})).send().await.unwrap();
    assert_eq!(empty.status(), StatusCode::BAD_REQUEST);
}

async fn mock_suggestions(Json(request): Json<Value>) -> Json<Value> {
    let context: Value = serde_json::from_str(request["contents"][0]["parts"][0]["text"].as_str().unwrap()).unwrap();
    assert!(context["judgment"].as_str().unwrap().contains("[[PAGE 3]]"));
    assert!(context["already_found"].as_array().unwrap().iter().any(|citation| citation["text"] == "(2017) 8 SCC 746"));
    let draft = json!({"citations": [
        {"text": "bridge inspection record", "page": 2},
        {"text": "Tara Sen v. Town Board", "page": 2},
        {"text": "Kesavananda Bharati v. State of Kerala", "page": 1}
    ]});
    model_envelope(&draft.to_string())
}

#[tokio::test]
async fn suggested_citations_are_kept_only_when_found_in_the_judgment() {
    let model = serve(Router::new().route("/gemini", post(mock_suggestions))).await;
    let models = Models::with_test_providers(Some(Gemini::with_test_endpoint(format!("{model}/gemini"))), None);
    let app = serve(router(AppState::new(models))).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let judgment = upload_example(&client, &app).await;
    let report: Value = client.post(format!("{judgment}/suggest")).send().await.unwrap()
        .error_for_status().unwrap().json().await.unwrap();
    assert_eq!(report["found"].as_array().unwrap().len(), 1);
    assert_eq!(report["found"][0]["raw"], "bridge inspection record");
    assert_eq!(report["found"][0]["page"], 2);
    assert_eq!(report["duplicates"], 1);
    assert_eq!(report["rejected"], json!(["Kesavananda Bharati v. State of Kerala"]));
}
