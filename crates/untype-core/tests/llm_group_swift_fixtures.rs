//! Compares the `llm` group with outputs recorded from the Swift code
//! (`fixtures/llm_group.json`: UntypeCore's own LLMRefiners.swift,
//! LLMFailureNotice.swift and ProviderAccountAlert.swift, and Foundation's
//! `URL(string:)`, `JSONSerialization`, `AsyncLineSequence` and
//! `URLSession`, on macOS 27).
#![cfg(feature = "llm")]

use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use base64::Engine as _;
use futures_util::StreamExt as _;
use futures_util::stream::BoxStream;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use untype_core::exit_code::ExitCode;
use untype_core::llm_failure_notice::{
    LLMFailureCause, LLMIdentity, LLMOperatorFailure, LLMOperatorSteps, LLMSetupProblem, LLMSlot,
};
use untype_core::llm_refiners::*;
use untype_core::provider_account_alert::ProviderAccountAlert;
use untype_core::resolved_config::{LLMConfig, LLMProvider, ProviderConfig};
use untype_core::swift_compat::{self, URLError};
use untype_core::text_refining::TextRefining;
use untype_core::untype_error::UntypeError;

static FIXTURE: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("fixtures/llm_group.json")).unwrap());

fn cases(name: &str) -> &'static Vec<Value> {
    let cases = FIXTURE[name].as_array().unwrap();
    assert!(!cases.is_empty());
    cases
}

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key].as_str().unwrap_or_else(|| panic!("{key} in {row}"))
}

fn bytes(value: &Value) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD.decode(value.as_str().unwrap()).unwrap()
}

#[derive(Default)]
struct Mock {
    status: i64,
    body: Vec<u8>,
    payloads: Vec<String>,
    error: Option<Box<dyn Fn() -> anyhow::Error + Send + Sync>>,
    requests: Mutex<Vec<LLMHTTPRequest>>,
}

#[async_trait::async_trait]
impl LLMHTTPClient for Mock {
    async fn perform(&self, request: LLMHTTPRequest, _timeout_ms: i64) -> anyhow::Result<LLMHTTPResponse> {
        self.requests.lock().unwrap().push(request);
        match &self.error {
            Some(error) => Err(error()),
            None => Ok(LLMHTTPResponse::new(self.status, self.body.clone())),
        }
    }

    fn stream(&self, request: LLMHTTPRequest, _timeout_ms: i64) -> BoxStream<'static, anyhow::Result<String>> {
        self.requests.lock().unwrap().push(request);
        let mut items: Vec<anyhow::Result<String>> = self.payloads.iter().cloned().map(Ok).collect();
        items.extend(self.error.as_ref().map(|error| Err(error())));
        futures_util::stream::iter(items).boxed()
    }
}

fn refiner(config: &Value, http: Arc<Mock>) -> Arc<dyn LLMTextRefining> {
    let field = |key: &str, default: &str| config.get(key).and_then(Value::as_str).unwrap_or(default).to_string();
    let (kind, api_key) = (text(config, "kind"), field("key", "the-key"));
    let (base, model) = (field("base", "https://example.com"), field("model", "m-1"));
    let provider_config = match kind {
        "azure" => ProviderConfig::AzureOpenAI {
            api_key,
            endpoint: base,
            deployment: model.clone(),
            api_version: field("api_version", "2024-10-21"),
        },
        "compat" => ProviderConfig::OpenAICompatible { api_key, base_url: base },
        "google" => ProviderConfig::Google { api_key },
        _ => ProviderConfig::Anthropic { api_key, base_url: base },
    };
    let provider = LLMProvider::from_raw(&field("provider", "azure-openai")).unwrap();
    let mut llm = LLMConfig::new(true, provider, model, field("system", "s"), 1000, provider_config, false);
    llm.max_output_tokens = config.get("max_tokens").and_then(Value::as_i64);
    llm.reasoning_effort = config.get("effort").and_then(Value::as_str).map(str::to_string);
    llm.streaming_enabled = config.get("streaming") == Some(&json!(true));
    let thinking = config.get("thinking") != Some(&json!(false));
    match kind {
        "azure" | "compat" => {
            Arc::new(AzureOpenAIRefiner::new(&llm).unwrap().with_thinking(thinking).with_http_client(http))
        }
        "google" => Arc::new(GoogleRefiner::new(&llm).unwrap().with_thinking(thinking).with_http_client(http)),
        _ => Arc::new(AnthropicMessagesRefiner::new(&llm).unwrap().with_http_client(http)),
    }
}

fn error_json(error: &anyhow::Error) -> Value {
    match error.downcast_ref::<LLMRefinementError>() {
        Some(error) => json!({"kind": error.kind.as_str(), "message": error.message, "status": error.status_code}),
        None => {
            let code = error.downcast_ref::<URLError>().expect("a URLError").code;
            json!({"other": swift_compat::localized_description(error), "code": code})
        }
    }
}

fn record(row: &mut Map<String, Value>, result: anyhow::Result<String>) {
    match result {
        Ok(output) => row.insert("output".into(), json!(output)),
        Err(error) => row.insert("error".into(), error_json(&error)),
    };
}

fn ok_reply(kind: &str) -> (&'static str, &'static str) {
    match kind {
        "azure" | "compat" => {
            (r#"{"choices":[{"message":{"content":"ok"}}]}"#, r#"{"choices":[{"delta":{"content":"ok"}}]}"#)
        }
        "google" => {
            let body = r#"{"candidates":[{"content":{"parts":[{"text":"ok"}]}}]}"#;
            (body, body)
        }
        _ => (
            r#"{"content":[{"type":"text","text":"ok"}]}"#,
            r#"{"type":"content_block_delta","delta":{"type":"text_delta","text":"ok"}}"#,
        ),
    }
}

#[tokio::test]
async fn requests_are_the_ones_swift_sends() {
    let image =
        LLMImageAttachment::new((0..70u32).map(|value| (value * 3) as u8).collect::<Vec<u8>>(), "image/png", 2, 1);
    for row in cases("requests") {
        let config = &row["config"];
        let (body, payload) = ok_reply(text(config, "kind"));
        let http =
            Arc::new(Mock { status: 200, body: body.into(), payloads: vec![payload.into()], ..Mock::default() });
        let refiner = refiner(config, http.clone());
        let result = if row["image"] == json!(true) {
            refiner.as_image_input_refining().unwrap().refine_image(text(row, "text"), &image, None).await
        } else {
            refiner.as_streaming_text_refining().unwrap().refine_streaming(text(row, "text"), None).await
        };
        if let Some(expected) = row.get("error") {
            assert_eq!(&error_json(&result.unwrap_err()), expected, "{config}");
            continue;
        }
        result.unwrap();
        let request = http.requests.lock().unwrap()[0].clone();
        assert_eq!(request.url, text(row, "url"), "{config}");
        assert_eq!(request.http_method, text(row, "method"));
        let headers: Map<String, Value> =
            request.headers.iter().map(|(name, value)| (name.clone(), json!(value))).collect();
        assert_eq!(Value::Object(headers), row["headers"], "{config}");
        let sent: Value = serde_json::from_slice(&request.http_body.unwrap()).unwrap();
        assert_eq!(sent, serde_json::from_str::<Value>(text(row, "body")).unwrap(), "{config}");
    }
}

#[tokio::test]
async fn answers_are_read_as_swift_reads_them() {
    for row in cases("answers") {
        let http =
            Arc::new(Mock { status: row["status"].as_i64().unwrap(), body: bytes(&row["body"]), ..Mock::default() });
        let config = json!({"kind": row["kind"], "provider": row["provider"]});
        let mut found = Map::new();
        record(&mut found, refiner(&config, http).refine("x").await);
        for key in ["output", "error"] {
            assert_eq!(found.get(key), row.get(key), "{row} {:?}", String::from_utf8_lossy(&bytes(&row["body"])));
        }
    }
}

#[tokio::test]
async fn streams_are_read_as_swift_reads_them() {
    for row in cases("streams") {
        let payloads = row["payloads"].as_array().unwrap().iter().map(|item| item.as_str().unwrap().into()).collect();
        let http = Arc::new(Mock { payloads, ..Mock::default() });
        let config = json!({"kind": row["kind"], "provider": row["provider"], "streaming": true});
        let progress: Arc<Mutex<Vec<String>>> = Arc::default();
        let sink = progress.clone();
        let result = refiner(&config, http)
            .as_streaming_text_refining()
            .unwrap()
            .refine_streaming("x", Some(Arc::new(move |text| sink.lock().unwrap().push(text))))
            .await;
        let mut found = Map::new();
        record(&mut found, result);
        for key in ["output", "error"] {
            assert_eq!(found.get(key), row.get(key), "{row}");
        }
        assert_eq!(json!(*progress.lock().unwrap()), row["progress"], "{row}");
    }
}

#[tokio::test]
async fn transport_errors_are_mapped_as_in_swift() {
    for row in cases("transport_errors") {
        let source = row.clone();
        let error = move || -> anyhow::Error {
            match source.get("code") {
                Some(code) => URLError {
                    code: code.as_i64().unwrap(),
                    description: source["description"].as_str().map(str::to_string),
                }
                .into(),
                None => anyhow::anyhow!("{}", text(&source, "text")),
            }
        };
        let http = Arc::new(Mock { error: Some(Box::new(error)), ..Mock::default() });
        let config = json!({"kind": "azure", "streaming": row.get("streaming") == Some(&json!(true))});
        let refiner = refiner(&config, http);
        let result = refiner.as_streaming_text_refining().unwrap().refine_streaming("x", None).await;
        assert_eq!(error_json(&result.unwrap_err()), row["error"], "{row}");
    }
}

#[test]
fn partial_strings_are_the_ones_swift_shows() {
    for row in cases("partials") {
        let (key, json) = (row[0].as_str().unwrap(), row[1].as_str().unwrap());
        assert_eq!(partial_string_value(key, json).as_deref(), row[2].as_str(), "{key} in {json}");
    }
}

#[test]
fn composite_answers_are_parsed_as_in_swift() {
    for row in cases("parses") {
        match LLMCompositeRefineTranslator::parse_response(text(row, "text")) {
            Ok(result) => {
                assert_eq!(Some(result.refined_text.as_str()), row["refined"].as_str(), "{row}");
                assert_eq!(Some(result.translated_text.as_str()), row["translated"].as_str(), "{row}");
            }
            Err(error) => assert_eq!(Some(&error_json(&error.into())), row.get("error"), "{row}"),
        }
    }
}

#[derive(Default)]
struct Capture(Mutex<String>);

#[async_trait::async_trait]
impl TextRefining for Capture {
    async fn refine(&self, text: &str) -> anyhow::Result<String> {
        *self.0.lock().unwrap() = text.to_string();
        Ok(r#"{"refined_text":"a","translated_text":"b"}"#.to_string())
    }
}

impl LLMTextRefining for Capture {}

#[tokio::test]
async fn composite_prompts_are_the_ones_swift_renders() {
    for row in cases("prompts") {
        let capture = Arc::new(Capture::default());
        LLMCompositeRefineTranslator::new(capture.clone(), text(row, "refine"), text(row, "translate"))
            .refine_and_translate(&CompositeRefineTranslateRequest::new(text(row, "raw"), text(row, "language")))
            .await
            .unwrap();
        assert_eq!(*capture.0.lock().unwrap(), text(row, "prompt"), "{row}");
    }
}

#[test]
fn lines_end_where_swift_ends_them() {
    for row in cases("lines") {
        let data = bytes(&row[0]);
        let mut decoder = LineDecoder::default();
        let mut lines: Vec<String> = data.iter().filter_map(|byte| decoder.push(*byte)).collect();
        lines.extend(decoder.finish());
        assert_eq!(json!(lines), row[1], "{data:x?}");
    }
}

#[test]
fn urls_are_the_ones_foundation_makes() {
    let mut skipped = Vec::new();
    for row in cases("urls") {
        let source = row[0].as_str().unwrap();
        // Documented in `swift_compat` as not ported: an international host
        // name with percent escapes in it.
        let host = source.strip_prefix("https://").and_then(|rest| rest.split('/').next()).unwrap_or("");
        if !host.is_ascii() && host.contains('%') && !host.contains('@') {
            skipped.push(source);
            continue;
        }
        assert_eq!(swift_compat::url_string(source).as_deref(), row[1].as_str(), "{source:?}");
    }
    assert!(skipped.len() <= 2, "{skipped:?}");
}

#[test]
fn header_values_are_taken_as_foundation_takes_them() {
    for row in cases("header_values") {
        let mut request = LLMHTTPRequest::new("http://a");
        request.set_value(row[0].as_str().unwrap(), "x-api-key");
        assert_eq!(request.value_for_header("X-API-Key"), row[1].as_str(), "{row}");
    }
}

#[test]
fn json_is_read_as_foundation_reads_it() {
    fn same(left: &Value, right: &Value) -> bool {
        match (left, right) {
            (Value::Number(left), Value::Number(right)) => left.as_f64() == right.as_f64(),
            (Value::Array(left), Value::Array(right)) => {
                left.len() == right.len() && left.iter().zip(right).all(|(left, right)| same(left, right))
            }
            (Value::Object(left), Value::Object(right)) => {
                left.len() == right.len()
                    && left.iter().all(|(key, left)| right.get(key).is_some_and(|right| same(left, right)))
            }
            _ => left == right,
        }
    }
    for row in cases("json_reading") {
        let data = bytes(&row["data"]);
        let found = swift_compat::json_object(&data);
        // Read back with the same reader: `serde_json` stops at 128 levels.
        let expected = row.get("value").map(|value| swift_compat::json_object(value.as_str().unwrap().as_bytes()).unwrap());
        let matches = match (&found, &expected) {
            (Some(found), Some(expected)) => same(found, expected),
            (None, None) => true,
            _ => false,
        };
        assert!(matches, "{:?}: {found:?} instead of {expected:?}", String::from_utf8_lossy(&data));
    }
}

fn alert_json(alert: Option<ProviderAccountAlert>) -> Value {
    alert.map_or(Value::Null, |alert| {
        json!({
            "title": alert.title, "body": alert.body, "short": alert.short,
            "key": alert.key, "detail": alert.detail, "notifies": alert.notifies,
        })
    })
}

#[test]
fn alerts_are_worded_as_in_swift() {
    for row in cases("operator_alerts") {
        let status = row["status"].as_i64();
        let cause = match text(row, "tag") {
            "key_rejected" => LLMFailureCause::KeyRejected { status },
            "model_not_found" => LLMFailureCause::ModelNotFound,
            "rate_limited" => LLMFailureCause::RateLimited,
            "request_rejected" => LLMFailureCause::RequestRejected { status: status.unwrap() },
            "provider_error" => LLMFailureCause::ProviderError { status },
            "timeout" => LLMFailureCause::Timeout,
            "network" => LLMFailureCause::Network,
            "unexpected_answer" => LLMFailureCause::UnexpectedAnswer,
            "not_configured" => LLMFailureCause::NotConfigured,
            _ => LLMFailureCause::Unknown,
        };
        assert_eq!(cause.tag(), text(row, "tag"));
        let llm = row["provider"]
            .as_str()
            .map(|provider| LLMIdentity::new(LLMSlot::Primary, LLMProvider::from_raw(provider).unwrap(), "gpt x"));
        let steps = LLMOperatorSteps::new(row["steps"].as_i64().unwrap());
        let failure = LLMOperatorFailure::new(steps, llm, cause, "the detail");
        let problem = LLMSetupProblem::new(LLMSlot::Alternative2, "openai", "Why.");
        let alert = ProviderAccountAlert::make_for_operator_failure(
            &failure,
            (row["problem"] == json!(true)).then_some(&problem),
        );
        assert_eq!(alert_json(Some(alert)), row["alert"], "{row}");
    }
    for row in cases("setup_alerts") {
        let problem = LLMSetupProblem::new(LLMSlot::from_raw(text(row, "slot")).unwrap(), "openai", "Why.");
        assert_eq!(alert_json(Some(ProviderAccountAlert::make_for_setup_problem(&problem))), row["alert"]);
        assert_eq!(problem.to_string(), FIXTURE["setup_problem_localized"].as_str().unwrap());
    }
    for row in cases("error_alerts") {
        let exit_code = [ExitCode::Configuration, ExitCode::ProviderAuth, ExitCode::ProviderNetwork]
            .into_iter()
            .find(|code| json!(*code as i64) == row["exit"])
            .unwrap();
        let error = UntypeError::new(text(row, "code"), text(row, "message"), exit_code);
        assert_eq!(alert_json(ProviderAccountAlert::make_for_error(&error.into())), row["alert"], "{row}");
    }
}

#[test]
fn providers_are_described_as_in_swift() {
    for row in cases("providers") {
        let provider = LLMProvider::from_raw(text(row, "raw")).unwrap();
        assert_eq!(json!(provider.is_implemented()), row["implemented"]);
        assert_eq!(provider.display_name(), text(row, "name"));
        assert_eq!(provider.api_key_name(), row["key"].as_str());
        assert_eq!(LLMIdentity::new(LLMSlot::Primary, provider, "m").model_phrase(), text(row, "phrase"));
        let config =
            LLMConfig::new(true, provider, "m", "", 1, ProviderConfig::Unimplemented { provider }, false);
        let error = LLMRefinerFactory::make_refiner(&config).err().unwrap();
        assert_eq!(error.to_string(), FIXTURE["hints"][provider.as_str()].as_str().unwrap());
    }
}

// MARK: - The live client, against a local server that answers as the one
// the Swift outputs were recorded with.

const SSE: &[u8] = b": keep\r\n\r\ndata: {\"a\":1}\r\n\r\nevent: x\ndata:{\"b\":2}\n\n data:  {\"c\":3} \ndata:\ndata: \xc2\xa0\ndatax: no\ndata : no\ndata: [DONE]\ndata: {\"after\":1}\n\n";
const SSE_ODD: &[u8] = b"data: a\xe2\x80\xa8b\ndata: c\xc2\x85data: d\rdata: e\x0bdata: f\ndata: \xff\ndata:\xcc\x81x\ndata: \xcc\x81y\n\xef\xbb\xbfdata: bom\ndata: [DONE] \ndata: z";

fn http_answer(status: &str, headers: &str, length: usize, body: &[u8]) -> Vec<u8> {
    let mut answer =
        format!("HTTP/1.1 {status}\r\nContent-Type: text/event-stream\r\nContent-Length: {length}\r\n{headers}Connection: close\r\n\r\n")
            .into_bytes();
    answer.extend_from_slice(body);
    answer
}

fn chunked(body: &[u8]) -> Vec<u8> {
    [b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n", body].concat()
}

async fn serve(mut socket: tokio::net::TcpStream) -> std::io::Result<()> {
    let mut received = Vec::new();
    // The whole request, with its body (`{}` or none).
    let is_whole = |received: &[u8]| {
        let has_body = String::from_utf8_lossy(received).to_lowercase().contains("content-length: 2");
        received.ends_with(if has_body { b"\r\n\r\n{}" } else { b"\r\n\r\n" })
    };
    while !is_whole(&received) {
        let mut buffer = [0; 4096];
        match socket.read(&mut buffer).await? {
            0 => return Ok(()),
            count => received.extend_from_slice(&buffer[..count]),
        }
    }
    let head = String::from_utf8_lossy(&received).into_owned();
    let mut words = head.split(' ');
    let (method, path) = (words.next().unwrap(), words.next().unwrap());
    let ok = |body: &[u8]| http_answer("200 OK", "", body.len(), body);
    let answer = match path {
        "/sse" => ok(SSE),
        "/sse-odd" => ok(SSE_ODD),
        "/err401" => http_answer("401 Unauthorized", "", 14, br#"{"error":"no"}"#),
        "/err500" => http_answer("500 Oops", "", 300, &[b'x'; 300]),
        "/slow" => {
            tokio::time::sleep(Duration::from_secs(8)).await;
            Vec::new()
        }
        "/cut" => http_answer("200 OK", "", 100, b"partial"),
        "/cutsse" => http_answer("200 OK", "", 100, b"data: 1\ndata: 2"),
        "/redirect307" => http_answer("307 T", "Location: /echo\r\n", 0, b""),
        "/redirect302" => http_answer("302 F", "Location: /echo\r\n", 0, b""),
        "/redirect-loop" => http_answer("307 T", "Location: /redirect-loop\r\n", 0, b""),
        "/echo" => {
            let has = |name: &str| i32::from(head.to_lowercase().contains(name));
            ok(format!("data: {method} auth={} type={}\n", has("authorization"), has("content-type")).as_bytes())
        }
        "/empty" => ok(b""),
        "/slowdrip" => {
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n").await?;
            for number in 0..4 {
                socket.write_all(format!("data: {number}\n").as_bytes()).await?;
                tokio::time::sleep(Duration::from_millis(600)).await;
            }
            Vec::new()
        }
        // Chunked bodies that end between two chunks, within one, and with a
        // size that is not a number.
        "/nolength-cut" => chunked(b"8\r\ndata: 1\n\r\n"),
        "/chunk-cut-data" => chunked(b"20\r\ndata: 1\ndata: 2"),
        "/chunk-bad-size" => chunked(b"8\r\ndata: 1\n\r\nzz\r\n"),
        _ => Vec::new(),
    };
    socket.write_all(&answer).await?;
    socket.flush().await?;
    tokio::time::sleep(Duration::from_millis(50)).await;
    Ok(())
}

async fn start_server() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            tokio::spawn(serve(socket));
        }
    });
    base
}

async fn collect(mut stream: BoxStream<'static, anyhow::Result<String>>) -> (Vec<String>, Option<Value>) {
    let mut payloads = Vec::new();
    while let Some(item) = stream.next().await {
        match item {
            Ok(payload) => payloads.push(payload),
            Err(error) => return (payloads, Some(error_json(&error))),
        }
    }
    (payloads, None)
}

#[tokio::test]
async fn the_live_client_behaves_as_url_session() {
    let base = start_server().await;
    for row in cases("live").iter().filter(|row| row.get("cancel").is_none()) {
        let url = match row.get("path") {
            Some(path) => format!("{base}{}", path.as_str().unwrap()),
            // The recorded one is `https` to the plain HTTP server.
            None if text(row, "url").ends_with("/sse") => base.replace("http:", "https:") + "/sse",
            None => text(row, "url").to_string(),
        };
        let mut request = LLMHTTPRequest::new(url);
        request.http_method = "POST".to_string();
        request.http_body = Some("{}".into());
        request.set_value("application/json", "Content-Type");
        request.set_value("Bearer k", "Authorization");
        let client = URLSessionLLMHTTPClient::new();
        if text(row, "mode") == "perform" {
            match client.perform(request, 1000).await {
                Ok(response) => {
                    assert_eq!(json!(response.status_code), row["status"], "{row}");
                    assert_eq!(response.body, bytes(&row["body"]), "{row}");
                }
                Err(error) => assert_eq!(Some(&error_json(&error)), row.get("error"), "{row}"),
            }
        } else {
            let (payloads, error) = collect(client.stream(request, 1000)).await;
            assert_eq!(error.as_ref(), row.get("error"), "{row}");
            if let Some(expected) = row.get("payloads").and_then(Value::as_array) {
                // When the connection breaks at once, how many of the lines
                // before that `URLSession` still hands over is a race.
                if row.get("error").is_none() {
                    assert_eq!(payloads.len(), expected.len(), "{row}");
                }
                let found: Vec<Value> = payloads.into_iter().map(Value::from).collect();
                assert!(found.starts_with(expected), "{row} {found:?}");
            }
        }
    }
}

#[tokio::test]
async fn cancel_all_ends_calls_as_url_session_does() {
    let base = start_server().await;
    let client = Arc::new(URLSessionLLMHTTPClient::new());
    let cancel_soon = || {
        let client = client.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            client.cancel_all();
        })
    };
    let recorded = |kind: &str| cases("live").iter().find(|row| row.get("cancel") == Some(&json!(kind))).unwrap();
    cancel_soon();
    let error = client.perform(LLMHTTPRequest::new(format!("{base}/slow")), 5000).await.unwrap_err();
    assert_eq!(error_json(&error), recorded("perform")["error"]);
    cancel_soon();
    let (payloads, error) = collect(client.stream(LLMHTTPRequest::new(format!("{base}/slowdrip")), 5000)).await;
    assert_eq!(error, None);
    assert_eq!(json!(payloads), recorded("stream")["payloads"]);
}
