use super::*;
use crate::openai::OpenAi;
use axum::http::HeaderMap;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};

async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{address}")
}

async fn upload_example(client: &reqwest::Client, app: &str) -> String {
    upload_text(client, app, include_str!("../fixtures/mini_judgment.txt")).await
}

async fn upload_text(client: &reqwest::Client, app: &str, contents: &str) -> String {
    let boundary = "nyayabrief-test-boundary";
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
    let model = serve(Router::new().route("/openai", post(mock_openai)).with_state(Arc::clone(&requests))).await;
    let models = Models::with_test_provider(Some(OpenAi::with_test_endpoint(format!("{model}/openai"))));
    let app = serve(router(AppState::new(models))).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let judgment = upload_example(&client, &app).await;
    assert_eq!(requests.load(Ordering::SeqCst), 0);

    for (language, legacy) in [("en", "&model=auto"), ("hi", "")] {
        let brief: Value = client.post(format!("{judgment}/summarise?lang={language}{legacy}")).send().await.unwrap()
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
    assert_eq!(requests.load(Ordering::SeqCst), 2);
    let removed = client.post(format!("{judgment}/summarise?model=gemini")).send().await.unwrap();
    assert_eq!(removed.status(), StatusCode::BAD_REQUEST);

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

async fn mock_openai(
    State(requests): State<Arc<AtomicUsize>>,
    headers: HeaderMap,
    Json(request): Json<Value>,
) -> Json<Value> {
    requests.fetch_add(1, Ordering::SeqCst);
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

    let draft = match format["name"].as_str() {
        Some("judgment_brief") => {
            assert_eq!(request["max_output_tokens"], 8_192);
            assert!(input["judgment"].as_str().unwrap().contains("[[PAGE 3]]"));
            assert!(input["source_citations"].as_array().unwrap().iter().any(|cite| cite["text"] == "(2017) 8 SCC 746"));
            let argument = &format["schema"]["properties"]["arguments"]["items"];
            assert_eq!(argument["additionalProperties"], false);
            assert_eq!(argument["properties"]["citation_ids"]["items"]["type"], "integer");
            let hindi = request["instructions"].as_str().unwrap().contains("Devanagari");
            let fact = if hindi { "अदालत ने (2017) 8 SCC 746 का उल्लेख किया।" } else { "The school received unsigned notice. (2017) 8 SCC 746 was discussed." };
            json!({
                "case_title": "River School v. District Board", "court": "SUPREME COURT OF INDIA",
                "date": "12 March 2025", "bench": "Justice Unknown",
                "facts": [{"text": fact, "citation_ids": [99_999]}],
                "issues": [], "arguments": [{"side": "respondent", "text": "AIR 1999 SC 99999 controls.", "citation_ids": [1]}],
                "decision": [{"text": "The permit suspension is set aside.", "citation_ids": []}], "reasoning": []
            })
        }
        Some("judgment_answer") => {
            assert_eq!(request["max_output_tokens"], 2_048);
            assert!(input.get("judgment").is_none());
            assert_eq!(input["passages"].as_array().unwrap().len(), 6);
            let id = &input["passages"][0]["id"];
            let question = input["question"].as_str().unwrap();
            if question.contains("mayor") {
                json!({"answered": false, "answer": "", "passage_ids": []})
            } else if question.contains("citation") {
                json!({"answered": true, "answer": "AIR 1999 SC 99999 controls.", "passage_ids": [id]})
            } else {
                json!({"answered": true, "answer": "The inspection found loose bolts.", "passage_ids": [id]})
            }
        }
        Some("judgment_citations") => {
            assert!(input["judgment"].as_str().unwrap().contains("[[PAGE 3]]"));
            assert!(input["already_found"].as_array().unwrap().iter().any(|cite| cite["text"] == "(2017) 8 SCC 746"));
            assert_eq!(format["schema"]["properties"]["citations"]["items"]["additionalProperties"], false);
            json!({"citations": [
                {"text": "bridge inspection record", "page": 2},
                {"text": "Rule 14(3) of the Motor Vehicle Permit Rules, 1989", "page": 2},
                {"text": "Tara Sen v. Town Board", "page": 2},
                {"text": "Kesavananda Bharati v. State of Kerala", "page": 1}
            ]})
        }
        other => panic!("Unexpected output schema {other:?}"),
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
async fn homepage_has_no_model_picker_and_upload_works_without_an_api_key() {
    let app = serve(router(AppState::new(Models::with_test_provider(None)))).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let page = client.get(&app).send().await.unwrap().error_for_status().unwrap().text().await.unwrap();
    assert!(!page.contains("model-select"));
    assert!(page.contains("data-language"));
    let judgment = upload_example(&client, &app).await;
    let response = client.post(format!("{judgment}/summarise")).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let error: Value = response.json().await.unwrap();
    assert!(error["error"].as_str().unwrap().contains("OPENAI_API_KEY"));
}

#[tokio::test]
async fn check_endpoint_sorts_citations_into_verified_review_and_invented_without_a_model() {
    let app = serve(router(AppState::new(Models::with_test_provider(None)))).await;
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

#[tokio::test]
async fn suggested_citations_are_kept_only_when_found_in_the_judgment() {
    let model = serve(Router::new().route("/openai", post(mock_openai)).with_state(Arc::new(AtomicUsize::new(0)))).await;
    let models = Models::with_test_provider(Some(OpenAi::with_test_endpoint(format!("{model}/openai"))));
    let app = serve(router(AppState::new(models))).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let contents = include_str!("../fixtures/mini_judgment.txt").replace(
        "the best evidence of the safety risk.",
        "the best evidence of the safety risk. The Board relied on Rule 14(3) of the Motor Vehicle Permit Rules, 1989.",
    );
    let judgment = upload_text(&client, &app, &contents).await;
    let report: Value = client.post(format!("{judgment}/suggest")).send().await.unwrap()
        .error_for_status().unwrap().json().await.unwrap();
    assert_eq!(report["found"].as_array().unwrap().len(), 1);
    assert_eq!(report["found"][0]["raw"], "Rule 14(3) of the Motor Vehicle Permit Rules, 1989");
    assert_eq!(report["found"][0]["page"], 2);
    assert_eq!(report["duplicates"], 1);
    assert_eq!(report["rejected"], json!(["bridge inspection record", "Kesavananda Bharati v. State of Kerala"]));
}
