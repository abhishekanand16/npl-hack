use super::*;
use crate::openai::OpenAi;
use axum::{
    body::{Body, to_bytes},
    http::{HeaderMap, Method, Request},
};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};
use tower::ServiceExt;

async fn request(app: &Router, method: Method, path: &str, content_type: &str, body: Body) -> Response {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", content_type)
        .body(body)
        .unwrap();
    app.clone().oneshot(request).await.unwrap()
}

async fn json_request(app: &Router, method: Method, path: &str, body: Value) -> Response {
    request(app, method, path, "application/json", Body::from(body.to_string())).await
}

async fn response_bytes(response: Response) -> axum::body::Bytes {
    to_bytes(response.into_body(), 4 * 1024 * 1024).await.unwrap()
}

async fn json_response(response: Response, expected: StatusCode) -> Value {
    assert_eq!(response.status(), expected);
    serde_json::from_slice(&response_bytes(response).await).unwrap()
}

fn model_envelope(text: &str) -> Json<Value> {
    Json(json!({
        "status": "completed",
        "output": [{"type": "message", "content": [{"type": "output_text", "text": text}]}]
    }))
}

async fn mock_openai(
    State(requests): State<Arc<AtomicUsize>>,
    headers: HeaderMap,
    Json(request): Json<Value>,
) -> Response {
    assert_eq!(headers["authorization"], "Bearer test-openai-key");
    assert_eq!(request["model"], "gpt-6-luna");
    assert_eq!(request["store"], false);
    assert_eq!(request["reasoning"]["effort"], "low");
    let format = &request["text"]["format"];
    assert_eq!(format["type"], "json_schema");
    assert_eq!(format["strict"], true);
    assert_eq!(format["schema"]["type"], "object");
    assert_eq!(format["schema"]["additionalProperties"], false);
    let context: Value = serde_json::from_str(request["input"].as_str().unwrap()).unwrap();
    let request_number = requests.fetch_add(1, Ordering::SeqCst);
    if request_number == 0 {
        return model_envelope("{").into_response();
    }
    if let Some(bullets) = context["bullets"].as_array() {
        assert_eq!(format["name"], "brief_translation");
        assert_eq!(format["schema"]["properties"]["translations"]["items"]["additionalProperties"], false);
        assert!(context.get("judgment").is_none());
        assert!(!context.to_string().contains("[[PAGE"));
        assert_eq!(bullets[0]["text"], "The school received unsigned notice. ⟦REF_0⟧ was discussed, and counsel distinguished ⟦REF_1⟧.");
        assert_eq!(bullets[0]["references"], json!([
            {"marker": "⟦REF_0⟧", "citation": "(2017) 8 SCC 746"},
            {"marker": "⟦REF_1⟧", "citation": "(2017) 8 SCC 746"}
        ]));
        let fact = if request_number == 2 {
            "अदालत ने ⟦REF_0⟧ का उल्लेख किया।"
        } else {
            "अदालत ने ⟦REF_0⟧ का उल्लेख किया और वकील ने ⟦REF_1⟧ को अलग बताया।"
        };
        let draft = json!({"translations": [
            {"id": 1, "text": fact},
            {"id": 2, "text": "परमिट का निलंबन रद्द किया गया।"},
            {"id": 3, "text": "⟦REF_0⟧ लागू है।"}
        ]});
        return model_envelope(&draft.to_string()).into_response();
    }
    if context.get("question").is_some() {
        assert_eq!(format["name"], "judgment_answer");
        assert_eq!(request["max_output_tokens"], 2_048);
        assert!(context.get("judgment").is_none());
        assert!(context.get("source_citations").is_none());
        let passages = context["passages"].as_array().unwrap();
        assert!((1..=6).contains(&passages.len()));
        let question = context["question"].as_str().unwrap();
        let draft = if question.contains("mayor") {
            json!({"answered": false, "answer": "", "passage_ids": []})
        } else if question.contains("citation") {
            json!({"answered": true, "answer": "AIR 1999 SC 99999 controls.", "passage_ids": [passages[0]["id"]]})
        } else {
            let supporting = passages.iter().find(|p| p["text"].as_str().unwrap().contains("loose bolts")).unwrap();
            json!({"answered": true, "answer": "The inspection found loose bolts.", "passage_ids": [supporting["id"]]})
        };
        return model_envelope(&draft.to_string()).into_response();
    }
    assert!(context["judgment"].as_str().unwrap().contains("[[PAGE 3]]"));
    assert!(context["source_citations"].as_array().unwrap().iter().any(|citation| citation["text"] == "(2017) 8 SCC 746"));
    assert_eq!(format["name"], "judgment_brief");
    assert_eq!(request["max_output_tokens"], 8_192);
    let argument = &format["schema"]["properties"]["arguments"]["items"];
    assert_eq!(argument["additionalProperties"], false);
    assert_eq!(argument["properties"]["citation_ids"]["items"]["type"], "integer");
    assert!(request["instructions"].as_str().unwrap().contains("in English"));
    let draft = json!({
        "case_title": "River School v. District Board", "court": "SUPREME COURT OF INDIA", "date": "12 March 2025", "bench": "Justice Unknown",
        "facts": [{"text": "The school received unsigned notice. (2017) 8 SCC 746 was discussed, and counsel distinguished (2017) 8 SCC 746.", "citation_ids": [99_999]}],
        "issues": [], "arguments": [{"side": "respondent", "text": "AIR 1999 SC 99999 controls.", "citation_ids": [1]}],
        "decision": [{"text": "The permit suspension is set aside.", "citation_ids": []}], "reasoning": []
    });
    model_envelope(&draft.to_string()).into_response()
}

async fn upload_example(app: &Router) -> String {
    upload_text(app, include_str!("../fixtures/mini_judgment.txt")).await
}

async fn upload_text(app: &Router, contents: &str) -> String {
    let boundary = "nyayabrief-test-boundary";
    let body = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"judgment.txt\"\r\nContent-Type: text/plain\r\n\r\n{contents}\r\n--{boundary}--\r\n");
    let response = request(app, Method::POST, "/api/judgments", &format!("multipart/form-data; boundary={boundary}"), Body::from(body)).await;
    let upload = json_response(response, StatusCode::CREATED).await;
    assert_eq!(upload["page_count"], 3);
    let id = upload["id"].as_str().unwrap();
    format!("/api/judgments/{id}")
}

#[tokio::test]
async fn upload_brief_hindi_and_questions_use_the_source_ledger() {
    let requests = Arc::new(AtomicUsize::new(0));
    let provider = Router::new().route("/openai", post(mock_openai)).with_state(Arc::clone(&requests));
    let models = Models::with_test_provider(Some(OpenAi::with_mock(provider)));
    let app = router(AppState::new(models));
    let judgment = upload_example(&app).await;
    let english = format!("{judgment}/summarise?lang=en&model=auto");
    let response = json_request(&app, Method::GET, &english, Value::Null).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(requests.load(Ordering::SeqCst), 0);

    let invalid = json_request(&app, Method::POST, &english, Value::Null).await;
    assert_eq!(invalid.status(), StatusCode::BAD_GATEWAY);
    let second_session = upload_example(&app).await;
    assert_ne!(judgment, second_session);
    let second_english = format!("{second_session}/summarise?lang=en");
    let (first, second) = tokio::join!(
        json_request(&app, Method::POST, &english, Value::Null),
        json_request(&app, Method::POST, &second_english, Value::Null),
    );
    let english_brief = json_response(first, StatusCode::OK).await;
    assert_eq!(english_brief, json_response(second, StatusCode::OK).await);
    assert_eq!(requests.load(Ordering::SeqCst), 2);

    let hindi = format!("{judgment}/summarise?lang=hi");
    let hindi_brief = json_response(json_request(&app, Method::POST, &hindi, Value::Null).await, StatusCode::OK).await;
    assert_eq!(hindi_brief, json_response(json_request(&app, Method::GET, &hindi, Value::Null).await, StatusCode::OK).await);
    assert_eq!(english_brief["facts"][0]["evidence"], hindi_brief["facts"][0]["evidence"]);
    for brief in [&english_brief, &hindi_brief] {
        assert_eq!(brief["model"]["provider"], "openai");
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
    }
    let hindi_fact = &hindi_brief["facts"][0];
    let text = hindi_fact["text"].as_str().unwrap();
    assert!(text.starts_with("अदालत"));
    let spans = hindi_fact["verified"].as_array().unwrap();
    assert_eq!(spans.len(), 2);
    for (span, (offset, citation)) in spans.iter().zip(text.match_indices("(2017) 8 SCC 746")) {
        assert_eq!(span["byte_start"], offset);
        assert_eq!(span["byte_end"], offset + citation.len());
    }
    assert_eq!(text.matches("(2017) 8 SCC 746").count(), 2);
    assert_eq!(requests.load(Ordering::SeqCst), 4);

    for (question, withheld, invented) in [
        ("What did the bridge inspection find?", false, 0),
        ("What did the mayor say about the bridge?", true, 0),
        ("Which citation did the court mention about the bridge?", true, 1),
    ] {
        let response = json_request(&app, Method::POST, &format!("{judgment}/ask"), json!({"question": question})).await;
        let answer = json_response(response, StatusCode::OK).await;
        assert_eq!(answer["withheld"], withheld);
        assert_eq!(answer["answer"].is_null(), withheld);
        assert!((1..=6).contains(&answer["passages"].as_array().unwrap().len()));
        assert_eq!(answer["invented"].as_array().unwrap().len(), invented);
    }
}

#[tokio::test]
async fn homepage_uses_openai_only_and_has_no_model_picker() {
    let rate_limited = || async { StatusCode::TOO_MANY_REQUESTS };
    let provider = Router::new().route("/openai", post(rate_limited));
    let app = router(AppState::new(Models::with_test_provider(Some(OpenAi::with_mock(provider)))));
    let html = String::from_utf8(response_bytes(json_request(&app, Method::GET, "/", Value::Null).await).await.to_vec()).unwrap();
    assert!(html.contains("data-language"));
    assert!(!html.contains("model-select"));

    let judgment = upload_example(&app).await;
    let removed = json_request(&app, Method::POST, &format!("{judgment}/summarise?model=gemini"), Value::Null).await;
    assert_eq!(removed.status(), StatusCode::BAD_REQUEST);
    let failed = json_request(&app, Method::POST, &format!("{judgment}/summarise?model=openai"), Value::Null).await;
    let error = json_response(failed, StatusCode::BAD_GATEWAY).await;
    assert!(error["error"].as_str().unwrap().contains("rate-limiting"));
}

#[tokio::test]
async fn check_endpoint_sorts_citations_into_verified_review_and_invented_without_a_model() {
    let app = router(AppState::new(Models::with_test_provider(None)));
    let judgment = upload_example(&app).await;
    let text = "Tara Sen v. Town Board, (2017) 8 SCC 746; AIR 2014 SC 2765; Kesavananda Bharati v. State of Kerala, (1973) 4 SCC 225.";
    let path = format!("{judgment}/check");
    let checked = json_response(json_request(&app, Method::POST, &path, json!({"text": text})).await, StatusCode::OK).await;
    let raws = |key: &str| checked[key].as_array().unwrap().iter().map(|span| span["raw"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    assert_eq!(raws("verified"), ["Tara Sen v. Town Board", "(2017) 8 SCC 746"]);
    assert_eq!(raws("review"), ["AIR 2014 SC 2765"]);
    assert_eq!(checked["review"][0]["closest"]["raw"], "AIR 2014 SC 2756");
    assert_eq!(checked["review"][0]["closest"]["pages"], json!([2]));
    assert_eq!(raws("invented"), ["Kesavananda Bharati v. State of Kerala", "(1973) 4 SCC 225"]);

    let empty = json_request(&app, Method::POST, &path, json!({"text": "  "})).await;
    assert_eq!(empty.status(), StatusCode::BAD_REQUEST);
}

async fn mock_suggestions(Json(request): Json<Value>) -> Json<Value> {
    let context: Value = serde_json::from_str(request["input"].as_str().unwrap()).unwrap();
    assert!(context["judgment"].as_str().unwrap().contains("[[PAGE 3]]"));
    assert!(context["already_found"].as_array().unwrap().iter().any(|citation| citation["text"] == "(2017) 8 SCC 746"));
    let draft = json!({"citations": [
        {"text": "bridge inspection record", "page": 2},
        {"text": "Rule 14(3) of the Motor Vehicle Permit Rules, 1989", "page": 2},
        {"text": "Tara Sen v. Town Board", "page": 2},
        {"text": "Kesavananda Bharati v. State of Kerala", "page": 1}
    ]});
    model_envelope(&draft.to_string())
}

#[tokio::test]
async fn suggested_citations_are_kept_only_when_found_in_the_judgment() {
    let provider = Router::new().route("/openai", post(mock_suggestions));
    let models = Models::with_test_provider(Some(OpenAi::with_mock(provider)));
    let app = router(AppState::new(models));
    let contents = include_str!("../fixtures/mini_judgment.txt").replace(
        "the best evidence of the safety risk.",
        "the best evidence of the safety risk. The Board relied on Rule 14(3) of the Motor Vehicle Permit Rules, 1989.",
    );
    let judgment = upload_text(&app, &contents).await;
    let path = format!("{judgment}/suggest");
    let report = json_response(json_request(&app, Method::POST, &path, Value::Null).await, StatusCode::OK).await;
    assert_eq!(report["found"].as_array().unwrap().len(), 1);
    assert_eq!(report["found"][0]["raw"], "Rule 14(3) of the Motor Vehicle Permit Rules, 1989");
    assert_eq!(report["found"][0]["page"], 2);
    assert_eq!(report["duplicates"], 1);
    assert_eq!(report["rejected"], json!(["bridge inspection record", "Kesavananda Bharati v. State of Kerala"]));

    let citation = &report["found"][0];
    let checked = json_request(&app, Method::POST, &format!("{judgment}/check"), json!({"text": citation["raw"]})).await;
    let checked = json_response(checked, StatusCode::OK).await;
    assert_eq!(checked["verified"][0]["source_id"], citation["id"]);
    assert_eq!(checked["verified"][0]["source"], citation["occurrences"][0]);
    let repeated = json_response(json_request(&app, Method::POST, &path, Value::Null).await, StatusCode::OK).await;
    assert_eq!(repeated["found"], json!([]));
    assert_eq!(repeated["duplicates"], 2);
}

#[tokio::test]
async fn demo_source_page_and_exact_citation_work_without_a_provider() {
    let app = router(AppState::new(Models::with_test_provider(None)));
    let demo = json_response(json_request(&app, Method::POST, "/api/demo", Value::Null).await, StatusCode::CREATED).await;
    let path = format!("/api/judgments/{}", demo["id"].as_str().unwrap());
    let citation = demo["citations"].as_array().unwrap().iter().find(|citation| citation["raw"] == "(2017) 8 SCC 746").unwrap();
    let occurrence = &citation["occurrences"][0];
    let page = json_request(&app, Method::GET, &format!("{path}/pages/{}", occurrence["page"]), Value::Null).await;
    assert_eq!(page.status(), StatusCode::OK);
    let page = String::from_utf8(response_bytes(page).await.to_vec()).unwrap();
    let start = occurrence["byte_start"].as_u64().unwrap() as usize;
    let end = occurrence["byte_end"].as_u64().unwrap() as usize;
    assert_eq!(&page[start..end], "(2017) 8 SCC 746");
    let missing = json_request(&app, Method::GET, &format!("{path}/pages/0"), Value::Null).await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    let response = json_request(&app, Method::POST, &format!("{path}/ask"), json!({"question": "Show me the source for (2017) 8 SCC 746"})).await;
    let answer = json_response(response, StatusCode::OK).await;
    assert!(answer.get("model").is_none());
    assert_eq!(answer["withheld"], false);
    assert_eq!(answer["passage_ids"], json!([answer["passages"][0]["id"]]));
    assert!(answer["answer"].as_str().unwrap().contains("(2017) 8 SCC 746"));
}
