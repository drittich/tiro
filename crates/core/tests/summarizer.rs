use tiro_core::openrouter::{OpenRouterSummarizer, SUMMARY_MAX_TOKENS};
use tiro_core::spend::Usage;
use tiro_core::summary::{SummarizeError, Summarizer};
use serde_json::json;
use std::time::Duration;
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// No retries, so a failure comes straight back.
fn summarizer(server: &MockServer) -> OpenRouterSummarizer {
    summarizer_at(&server.uri()).retrying_after(vec![])
}

fn summarizer_at(uri: &str) -> OpenRouterSummarizer {
    OpenRouterSummarizer::new(format!("{uri}/api/v1"), "sk-or-test".into(), "deepseek/deepseek-v4.1-flash".into())
}

/// A server whose first reply is cut off mid-body, as when a connection drops, and whose second is whole.
async fn server_that_drops_the_first_reply() -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        for attempt in 0..2 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buf = [0u8; 4096];
            // The whole request: headers, then a body of Content-Length bytes.
            loop {
                let n = socket.read(&mut buf).await.unwrap();
                request.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&request).to_lowercase();
                if let Some(end) = text.find("\r\n\r\n") {
                    let length = text
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                        .unwrap_or(0);
                    if request.len() >= end + 4 + length {
                        break;
                    }
                }
            }
            let body = r#"{"choices":[{"message":{"role":"assistant","content":"Ok."},"finish_reason":"stop"}]}"#;
            let reply = if attempt == 0 {
                format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 1000\r\n\r\n{}", &body[..20])
            } else {
                format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}", body.len())
            };
            socket.write_all(reply.as_bytes()).await.unwrap();
            socket.shutdown().await.unwrap();
        }
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn a_reply_cut_off_mid_body_is_tried_again() {
    let uri = server_that_drops_the_first_reply().await;

    let reply = summarizer_at(&uri).retrying_after(vec![Duration::from_millis(10)]).summarize("x").await.result;

    assert_eq!(reply.as_deref(), Ok("Ok."));
}

#[tokio::test]
async fn a_reply_cut_off_with_no_retries_left_says_what_went_wrong() {
    let uri = server_that_drops_the_first_reply().await;

    let result = summarizer_at(&uri).retrying_after(vec![]).summarize("x").await.result;

    let Err(SummarizeError::Failed(message)) = result else { panic!("{result:?}") };
    // reqwest's own message stops at "error decoding response body"; the cause says why.
    assert!(message.starts_with("reading response: ") && message.matches(": ").count() >= 2, "{message}");
}

#[tokio::test]
async fn a_server_error_is_tried_again_and_a_client_error_is_not() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(502).set_body_string(r#"{"error":{"message":"upstream overloaded"}}"#))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "choices": [{ "message": { "role": "assistant", "content": "Ok." }, "finish_reason": "stop" }],
        })))
        .expect(1)
        .mount(&server)
        .await;
    let reply = summarizer_at(&server.uri()).retrying_after(vec![Duration::from_millis(10)]).summarize("x").await.result;
    assert_eq!(reply.as_deref(), Ok("Ok."));

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(400).set_body_string(r#"{"error":{"message":"bad request"}}"#))
        .expect(1)
        .mount(&server)
        .await;
    let result = summarizer_at(&server.uri()).retrying_after(vec![Duration::from_millis(10)]).summarize("x").await.result;
    assert!(result.is_err());
}

#[tokio::test]
async fn the_prompt_goes_to_chat_completions_with_a_generous_token_budget() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/chat/completions"))
        .and(header("authorization", "Bearer sk-or-test"))
        .and(body_partial_json(json!({
            "model": "deepseek/deepseek-v4.1-flash",
            "messages": [{ "role": "user", "content": "Summarize this." }],
            "max_tokens": SUMMARY_MAX_TOKENS,
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "choices": [{ "message": { "role": "assistant", "content": "Title: T\n\n## TL;DR\nOk.", "reasoning": "hmm" }, "finish_reason": "stop" }],
        })))
        .expect(1)
        .mount(&server)
        .await;

    let reply = summarizer(&server).summarize("Summarize this.").await.result.unwrap();

    assert_eq!(reply, "Title: T\n\n## TL;DR\nOk.");
    const { assert!(SUMMARY_MAX_TOKENS >= 16_000, "a reasoning model needs room to think") };
}

#[tokio::test]
async fn an_empty_reply_is_an_error_that_says_why() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "choices": [{ "message": { "role": "assistant", "content": "" }, "finish_reason": "length" }],
        })))
        .mount(&server)
        .await;

    let result = summarizer(&server).summarize("x").await.result;
    let Err(SummarizeError::Failed(message)) = result else { panic!("{result:?}") };
    assert!(message.contains("length"), "{message}");
}

#[tokio::test]
async fn a_zdr_violation_and_a_rejected_key_say_how_to_fix_them() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(404).set_body_string(r#"{"error":{"message":"ZDR violation (guardrail): 1 endpoint excluded"}}"#))
        .mount(&server)
        .await;
    let result = summarizer(&server).summarize("x").await.result;
    let Err(SummarizeError::ZdrViolation(message)) = result else { panic!("{result:?}") };
    assert!(message.contains("deepseek/deepseek-v4.1-flash") && message.contains("Settings"), "{message}");

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(401).set_body_string(r#"{"error":{"message":"User not found."}}"#))
        .mount(&server)
        .await;
    let result = summarizer(&server).summarize("x").await.result;
    assert!(matches!(result, Err(SummarizeError::Unauthorized(_))), "{result:?}");
}

#[tokio::test]
async fn other_failures_carry_the_providers_message() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(502).set_body_string(r#"{"error":{"message":"upstream overloaded"}}"#))
        .mount(&server)
        .await;
    let result = summarizer(&server).summarize("x").await.result;
    let Err(SummarizeError::Failed(message)) = result else { panic!("{result:?}") };
    assert!(message.contains("502") && message.contains("upstream overloaded"), "{message}");
}

#[tokio::test]
async fn a_summary_request_names_tiro_as_the_app() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/chat/completions"))
        .and(header("x-openrouter-title", "Tiro"))
        .and(header("http-referer", "https://github.com/drittich/tiro"))
        .and(header("x-openrouter-app-visibility", "hidden"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "choices": [{ "message": { "role": "assistant", "content": "Ok." }, "finish_reason": "stop" }],
        })))
        .expect(1)
        .mount(&server)
        .await;

    summarizer(&server).summarize("x").await.result.unwrap();
}

#[tokio::test]
async fn a_summary_reports_its_tokens_and_what_openrouter_charged() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "gen-1",
            "choices": [{ "message": { "role": "assistant", "content": "Ok." }, "finish_reason": "stop" }],
            "usage": { "prompt_tokens": 32, "completion_tokens": 37, "total_tokens": 69, "cost": 0.000029751 },
        })))
        .mount(&server)
        .await;

    let billed = summarizer(&server).summarize("x").await;

    assert_eq!(billed.result.as_deref(), Ok("Ok."));
    assert_eq!(
        billed.usage,
        Some(Usage {
            model: "deepseek/deepseek-v4.1-flash".into(),
            cost: 0.000029751,
            estimated: false,
            prompt_tokens: Some(32),
            completion_tokens: Some(37),
            seconds: None,
            generation_id: Some("gen-1".into()),
        })
    );
}

#[tokio::test]
async fn an_empty_summary_is_a_failure_that_was_still_charged() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "gen-2",
            "choices": [{ "message": { "role": "assistant", "content": "" }, "finish_reason": "length" }],
            "usage": { "prompt_tokens": 9000, "completion_tokens": 32000, "cost": 0.04 },
        })))
        .mount(&server)
        .await;

    let billed = summarizer(&server).summarize("x").await;

    assert!(billed.result.is_err());
    assert_eq!(billed.usage.map(|u| u.cost), Some(0.04));
}

#[tokio::test]
async fn a_failure_with_no_cost_reports_none() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500).set_body_string(r#"{"error":{"message":"boom"}}"#))
        .mount(&server)
        .await;

    assert_eq!(summarizer(&server).summarize("x").await.usage, None);
}

/// Runs only with TIRO_LIVE_TESTS=1. Reads the key from the key file exactly as the app does. Summarizes
/// the brainstorming-heavy fixture Transcript and checks that every explored idea and set-aside alternative
/// survives in Discussion (ADR-0006).
#[tokio::test]
async fn live_summary_of_a_brainstorm_keeps_every_explored_idea_in_discussion() {
    use tiro_core::openrouter::DEFAULT_BASE_URL;
    use tiro_core::store::MeetingStore;
    use tiro_core::summary::{summarize_meeting, SummarySettings, DEFAULT_PROMPT_TEMPLATE, DEFAULT_SUMMARY_MODEL};

    if std::env::var("TIRO_LIVE_TESTS").as_deref() != Ok("1") {
        return;
    }
    let key = tiro_core::keyfile::read_key(&tiro_core::keyfile::default_key_path()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = MeetingStore::open(&dir.path().join("meetings"), &dir.path().join("index.sqlite")).unwrap();
    let meeting = store.create("Manual", chrono::DateTime::parse_from_rfc3339("2026-10-17T14:05:00-04:00").unwrap()).unwrap();
    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/brainstorm-transcript.jsonl");
    std::fs::copy(fixture, meeting.dir.join("transcript.jsonl")).unwrap();

    let summarizer = OpenRouterSummarizer::new(DEFAULT_BASE_URL.into(), key, DEFAULT_SUMMARY_MODEL.into());
    let settings = SummarySettings { template: DEFAULT_PROMPT_TEMPLATE.into(), display_name: "Darcy".into() };
    let spend = tiro_core::spend::SpendLedger::new(dir.path().join("spend.jsonl"));
    let summary = summarize_meeting(&store, &meeting.id, &summarizer, &settings, &spend).await.unwrap();
    println!("Suggested title: {:?}\n\n{}", summary.suggested_title, summary.markdown);

    assert!(summary.suggested_title.is_some(), "a suggested title");
    assert!(spend.entries()[0].usage.cost > 0.0, "OpenRouter reports what the Summary cost");
    let md = summary.markdown.to_lowercase();
    let section = |name: &str| {
        let heading = format!("## {name}");
        md.match_indices(&heading)
            .map(|(i, _)| i)
            .find(|&i| i == 0 || md[..i].ends_with('\n'))
            .unwrap_or_else(|| panic!("no {name} section:\n{md}"))
    };
    let (discussion_at, key_points_at) = (section("discussion"), section("key points"));
    assert!(section("tl;dr") < discussion_at && discussion_at < key_points_at, "sections out of order");
    for later in ["decisions", "action items", "open questions"] {
        assert!(section(later) > key_points_at, "{later} out of order");
    }
    let discussion = &md[discussion_at..key_points_at];
    // Every idea raised, including the half-formed and the set-aside ones.
    for idea in ["checklist", "video", "sandbox", "buddy", "lisbon", "vermont", "hackathon", "commit message", "template"] {
        assert!(discussion.contains(idea), "Discussion dropped {idea:?}:\n{discussion}");
    }
    assert!(md[section("action items")..].contains("darcy"), "the user's action item is owned by their display name");
}
