//! Provider 层测试。
//!
//! **全部走本地 Mock HTTP Server**：不依赖真实模型、不需要任何真实 API Key、
//! 不需要联网。这样"错误处理 / 重试 / 脱敏 / 严格解析"这些最容易出错的地方
//! 才真的被测到 —— 用真模型反而测不了 401 和 429。
//!
//! Mock server 用 `std::net::TcpListener` + 一个后台线程手写实现（不引 dev 依赖）：
//! 它只需要能做三件事 —— 收一个请求、按脚本回一个响应、把收到的请求记下来
//! 供断言。

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::{Arc, Mutex};

use super::capability::*;
use super::model::*;
use super::provider::{parse_suggestion, AiAdvisor, OpenAiCompatibleAdvisor};
use super::url::{validate_base_url, BaseUrlPolicy};
use crate::deployment::proposal::ai::{AiPrompt, AiReviewFailure, AiSuggestion};
use crate::deployment::proposal::model::AiRejectionKind;

type Requests = Arc<Mutex<Vec<String>>>;

/// 一个会按脚本回答的极简 HTTP server。
struct MockServer {
    addr: SocketAddr,
    requests: Requests,
}

/// 脚本中的一次回答。
#[derive(Clone)]
enum Reply {
    /// 状态 + JSON 正文。
    Json(u16, String),
    /// 状态 + 额外响应头 + 正文。
    Raw {
        status: u16,
        headers: Vec<(&'static str, String)>,
        body: String,
    },
    /// 先睡一会儿再回答（模拟超时）。
    Slow(u64),
}

impl MockServer {
    fn spawn(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let requests: Requests = Arc::new(Mutex::new(Vec::new()));
        let captured = requests.clone();
        std::thread::spawn(move || {
            let mut index = 0usize;
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let request = read_request(&mut stream);
                if let Ok(mut captured) = captured.lock() {
                    captured.push(request);
                }
                let reply = replies
                    .get(index)
                    .cloned()
                    .or_else(|| replies.last().cloned())
                    .unwrap_or(Reply::Json(500, "{}".to_string()));
                index += 1;
                write_reply(&mut stream, reply);
            }
        });
        Self { addr, requests }
    }

    fn base_url(&self) -> String {
        format!("http://{}/v1", self.addr)
    }

    fn requests(&self) -> Vec<String> {
        self.requests
            .lock()
            .map(|list| list.clone())
            .unwrap_or_default()
    }
}

fn read_request(stream: &mut std::net::TcpStream) -> String {
    let mut buffer: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                buffer.extend_from_slice(&chunk[..read]);
                let text = String::from_utf8_lossy(&buffer).to_string();
                if let Some(header_end) = text.find("\r\n\r\n") {
                    let length = text
                        .lines()
                        .find_map(|line| {
                            let lower = line.to_ascii_lowercase();
                            lower
                                .strip_prefix("content-length:")
                                .map(|value| value.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if buffer.len() >= header_end + 4 + length {
                        break;
                    }
                }
            }
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&buffer).to_string()
}

fn write_reply(stream: &mut std::net::TcpStream, reply: Reply) {
    let (status, headers, body) = match reply {
        Reply::Json(status, body) => (status, Vec::new(), body),
        Reply::Raw {
            status,
            headers,
            body,
        } => (status, headers, body),
        Reply::Slow(seconds) => {
            std::thread::sleep(std::time::Duration::from_secs(seconds));
            (
                200,
                Vec::new(),
                chat_body("{\"notes\":[],\"alternatives\":[]}"),
            )
        }
    };
    let mut response = format!(
        "HTTP/1.1 {status} {}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n",
        if status == 200 { "OK" } else { "ERR" },
        body.len()
    );
    for (name, value) in headers {
        response.push_str(&format!("{name}: {value}\r\n"));
    }
    response.push_str("\r\n");
    response.push_str(&body);
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

fn chat_body(content: &str) -> String {
    serde_json::json!({
        "id": "chatcmpl-1",
        "object": "chat.completion",
        "choices": [{"index": 0, "message": {"role": "assistant", "content": content}, "finish_reason": "stop"}],
        "usage": {"prompt_tokens": 10, "completion_tokens": 20},
    })
    .to_string()
}

fn config(base_url: &str) -> AiProviderConfig {
    let mut config = AiProviderConfig::new("p1", "本地 mock", 1);
    config.base_url = base_url.to_string();
    config.model = "mock-model".to_string();
    config.timeout_seconds = 5;
    // 测试用环回地址，`http` 是允许的。
    config
}

fn advisor(server: &MockServer, key: &str) -> OpenAiCompatibleAdvisor {
    // 明文 http 的策略由 `config.allow_insecure_http` 决定（环回地址默认允许）。
    OpenAiCompatibleAdvisor::new(config(&server.base_url()), key.to_string()).expect("advisor")
}

fn prompt() -> AiPrompt {
    AiPrompt {
        system: "你是复核者".to_string(),
        payload: serde_json::json!({"deterministic_proposal": {"summary": "x"}}),
    }
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    // 仓库没有 tokio 的 dev-dependency；tauri 的 async_runtime 已经提供了
    // 运行时，测试直接复用它。
    tauri::async_runtime::block_on(future)
}

#[test]
fn extreme_chat_accepts_plain_text_without_requesting_json_mode() {
    let server = MockServer::spawn(vec![Reply::Json(200, chat_body("你好，我是极核助手。"))]);
    let advisor = advisor(&server, "test-key");
    let messages = vec![serde_json::json!({"role": "user", "content": "你是谁"})];
    let result = block_on(advisor.chat(messages, &AiCancel::new())).expect("chat reply");
    assert_eq!(result, "你好，我是极核助手。");
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    let (_, body) = requests[0].split_once("\r\n\r\n").expect("request body");
    let body: serde_json::Value = serde_json::from_str(body).expect("JSON body");
    assert!(body.get("response_format").is_none());
    assert_eq!(body["messages"][0]["content"], "你是谁");
}

/// 跑一次复核并**取出结果**（测试里的取消令牌始终"未取消"）。
///
/// 只取 `AiReviewOutcome.result`，让测试专注在模型答复上；要断言真实尝试次数
/// 或取消行为，用 [`review_outcome`]。
fn run(advisor: &OpenAiCompatibleAdvisor) -> Result<AiSuggestion, AiProviderError> {
    block_on(advisor.review(&prompt(), &AiCancel::new())).result
}

/// 跑一次复核并保留**完整结果**（含真实 attempts 与取消状态）。
fn review_outcome(advisor: &OpenAiCompatibleAdvisor, cancel: &AiCancel) -> AiReviewOutcome {
    block_on(advisor.review(&prompt(), cancel))
}

#[test]
fn model_catalog_only_reads_valid_unique_ids_and_never_generates() {
    let body = serde_json::json!({"data":[
        {"id":"deepseek-flash"}, {"id":" deepseek-flash "}, {"id":"deepseek-v4-pro"},
        {"id":"sk-test-private"}, {"id":""}, {"id":null}, {"name":"not-an-id"}
    ]})
    .to_string();
    let server = MockServer::spawn(vec![Reply::Json(200, body)]);
    let client = advisor(&server, "sk-test-private");
    let ids = block_on(client.list_models()).unwrap();
    assert_eq!(ids, ["deepseek-flash", "deepseek-v4-pro"]);
    assert!(server.requests()[0].starts_with("GET /v1/models"));
    for (code, data) in [(404, "{}"), (200, "bad"), (200, r#"{"data":[]}"#)] {
        let server = MockServer::spawn(vec![Reply::Json(code, data.to_string())]);
        assert!(block_on(advisor(&server, "sk-test-private").list_models()).is_err());
        assert_eq!(server.requests().len(), 1);
    }
}

#[test]
fn model_variant_changes_wire_id_without_changing_saved_model_or_copying_limits() {
    let server = MockServer::spawn(vec![Reply::Json(200, chat_body("ok"))]);
    let mut saved = config(&server.base_url());
    saved.context_window = Some(100_000);
    saved.reasoning_efforts = Some(vec!["low".into()]);
    let selected = saved.clone().for_model(Some("deepseek-v4-pro")).unwrap();
    assert_eq!(saved.model, "mock-model");
    assert_eq!(saved.keyring_account(), selected.keyring_account());
    assert!(selected.capability_override().is_none());
    assert!(saved
        .clone()
        .for_model(Some("mock-model"))
        .unwrap()
        .capability_override()
        .is_some());
    assert!(saved.for_model(Some("broken\nid")).is_err());
    let client = OpenAiCompatibleAdvisor::new(selected, "sk-test".to_string()).unwrap();
    block_on(client.chat(
        vec![serde_json::json!({"role":"user","content":"test"})],
        &AiCancel::new(),
    ))
    .unwrap();
    let requests = server.requests();
    let body: serde_json::Value =
        serde_json::from_str(requests[0].split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(body["model"], "deepseek-v4-pro");
}

// -- 连接测试 ----------------------------------------------------------------

#[test]
fn a_successful_connection_is_reported_with_latency_and_model() {
    let server = MockServer::spawn(vec![Reply::Json(200, "{\"data\":[]}".to_string())]);
    let advisor = advisor(&server, "sk-secret-key-value");
    let result = block_on(advisor.test_connection());
    assert!(result.ok, "{}", result.message);
    assert_eq!(result.model, "mock-model");
    assert!(result.error_code.is_none());
    // 请求确实发出了，而且带的是 Bearer 头（不是把 Key 拼进 URL）。
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].starts_with("GET /v1/models"));
    assert!(
        requests[0].contains("authorization: Bearer sk-secret-key-value")
            || requests[0].contains("Authorization: Bearer sk-secret-key-value")
    );
}

#[test]
fn a_gateway_without_models_endpoint_falls_back_to_a_minimal_generation() {
    let server = MockServer::spawn(vec![
        Reply::Json(404, "{\"error\":\"not found\"}".to_string()),
        Reply::Json(200, chat_body("{}")),
    ]);
    let advisor = advisor(&server, "sk-x");
    let result = block_on(advisor.test_connection());
    assert!(result.ok, "{}", result.message);
    assert!(result.message.contains("最小生成请求"));
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn an_invalid_key_is_reported_as_an_auth_failure_and_never_retried() {
    let server = MockServer::spawn(vec![Reply::Json(
        401,
        "{\"error\":{\"message\":\"invalid api key sk-abcdef0123456789\"}}".to_string(),
    )]);
    let advisor = advisor(&server, "sk-secret-key-value");
    let result = block_on(advisor.test_connection());
    assert!(!result.ok);
    assert_eq!(result.error_code.as_deref(), Some("auth"));
    // 只请求一次：认证失败重试没有意义。
    assert_eq!(server.requests().len(), 1);
    // 脱敏：既不回显我们自己的 Key，也不回显服务端回显出来的那串。
    assert!(
        !result.message.contains("sk-secret-key-value"),
        "{}",
        result.message
    );
    assert!(
        !result.message.contains("sk-abcdef0123456789"),
        "{}",
        result.message
    );
    assert!(result.message.contains("<redacted>"), "{}", result.message);
}

#[test]
fn a_forbidden_response_is_reported_as_auth_too() {
    let server = MockServer::spawn(vec![Reply::Json(
        403,
        "{\"error\":\"forbidden\"}".to_string(),
    )]);
    let advisor = advisor(&server, "sk-x");
    let result = block_on(advisor.test_connection());
    assert!(!result.ok);
    assert_eq!(result.error_code.as_deref(), Some("auth"));
}

#[test]
fn rate_limiting_is_retried_within_budget_then_succeeds() {
    let server = MockServer::spawn(vec![
        Reply::Raw {
            status: 429,
            headers: vec![("retry-after", "0".to_string())],
            body: "{\"error\":\"slow down\"}".to_string(),
        },
        Reply::Json(200, "{\"data\":[]}".to_string()),
    ]);
    let advisor = advisor(&server, "sk-x");
    let result = block_on(advisor.test_connection());
    assert!(result.ok, "限流后重试应当成功：{}", result.message);
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn rate_limiting_that_never_clears_reports_a_rate_limit_error() {
    let server = MockServer::spawn(vec![Reply::Raw {
        status: 429,
        headers: vec![("retry-after", "0".to_string())],
        body: "{\"error\":\"slow down\"}".to_string(),
    }]);
    let advisor = advisor(&server, "sk-x");
    let result = block_on(advisor.test_connection());
    assert!(!result.ok);
    assert_eq!(result.error_code.as_deref(), Some("rate_limited"));
    // 有上限：不会无限重试。
    let attempts = server.requests().len();
    assert!(
        (1..=3).contains(&attempts),
        "重试次数应当有上限，实际 {attempts}"
    );
}

#[test]
fn a_server_error_is_retried_and_then_reported_redacted() {
    let server = MockServer::spawn(vec![Reply::Json(
        500,
        "{\"error\":\"internal boom sk-1234567890abcdefghij\"}".to_string(),
    )]);
    let advisor = advisor(&server, "sk-x");
    let result = block_on(advisor.test_connection());
    assert!(!result.ok);
    assert_eq!(result.error_code.as_deref(), Some("http"));
    assert!(
        !result.message.contains("sk-1234567890abcdefghij"),
        "{}",
        result.message
    );
}

// -- 复核调用 ----------------------------------------------------------------

#[test]
fn a_clean_json_answer_is_parsed_into_notes() {
    let content = serde_json::json!({
        "notes": [{"text": "建议补充回滚演练记录", "target": "rollback", "evidence_ids": [], "confidence": 80}],
        "alternatives": ["可以考虑对象存储托管静态站点"],
        "open_questions": ["上线窗口是什么时候？"],
        "knowledge_citations": []
    })
    .to_string();
    let server = MockServer::spawn(vec![Reply::Json(200, chat_body(&content))]);
    let advisor = advisor(&server, "sk-x");
    let suggestion = run(&advisor).expect("应当解析成功");
    assert_eq!(suggestion.notes.len(), 1);
    assert_eq!(suggestion.notes[0].confidence, Some(80));
    assert_eq!(suggestion.alternatives.len(), 1);
    assert_eq!(suggestion.open_questions.len(), 1);
}

#[test]
fn the_request_body_carries_the_prompt_but_never_the_key() {
    let server = MockServer::spawn(vec![Reply::Json(
        200,
        chat_body("{\"notes\":[],\"alternatives\":[]}"),
    )]);
    let advisor = advisor(&server, "sk-top-secret");
    let _ = run(&advisor);
    let request = server.requests().join("\n");
    // 提示词进去了（system + 分区输入）。
    assert!(request.contains("你是复核者"), "提示词应当发出去");
    assert!(request.contains("deterministic_proposal"));
    // 密钥只在 Authorization 头里出现一次，正文里没有。
    let body = request.split("\r\n\r\n").nth(1).unwrap_or("");
    assert!(!body.contains("sk-top-secret"), "正文里不能出现密钥");
}

#[test]
fn markdown_code_fences_are_rejected() {
    let content = "```json\n{\"notes\":[],\"alternatives\":[]}\n```";
    let server = MockServer::spawn(vec![Reply::Json(200, chat_body(content))]);
    let advisor = advisor(&server, "sk-x");
    let error = run(&advisor).expect_err("必须拒绝");
    match error {
        AiProviderError::RejectedContent { kind, .. } => {
            assert_eq!(kind, AiRejectionKind::Markdown)
        }
        other => panic!("错误类型不对：{other:?}"),
    }
}

#[test]
fn invalid_json_is_rejected() {
    let server = MockServer::spawn(vec![Reply::Json(200, chat_body("这不是 JSON"))]);
    let advisor = advisor(&server, "sk-x");
    let error = run(&advisor).expect_err("必须拒绝");
    match error {
        AiProviderError::RejectedContent { kind, .. } => {
            assert_eq!(kind, AiRejectionKind::InvalidJson)
        }
        other => panic!("错误类型不对：{other:?}"),
    }
}

#[test]
fn an_unknown_field_is_rejected_instead_of_being_ignored() {
    let content = "{\"notes\":[],\"alternatives\":[],\"command\":\"rm -rf /\"}";
    let failure = parse_suggestion(content).expect_err("未知字段必须被拒");
    assert_eq!(failure.kind, AiRejectionKind::UnknownField);
    assert!(
        failure.reason.contains("unknown field"),
        "{}",
        failure.reason
    );
}

#[test]
fn prose_around_the_json_is_tolerated_but_a_missing_object_is_not() {
    // 兼容现实：模型常常前后各说一句话。
    let parsed =
        parse_suggestion("好的，我的建议如下：{\"notes\":[],\"alternatives\":[\"a\"]} 以上。")
            .expect("应当能抠出 JSON");
    assert_eq!(parsed.alternatives.len(), 1);
    // 完全没有 JSON 对象 → 明确拒绝。
    assert!(parse_suggestion("我认为这个方案不错。").is_err());
}

#[test]
fn confidence_accepts_numbers_and_strings_and_is_clamped() {
    let content = "{\"notes\":[{\"text\":\"a\",\"confidence\":\"85\"},{\"text\":\"b\",\"confidence\":900}],\"alternatives\":[]}";
    let suggestion = parse_suggestion(content).expect("应当解析成功");
    assert_eq!(suggestion.notes[0].confidence, Some(85));
    assert_eq!(suggestion.notes[1].confidence, Some(100));
}

#[test]
fn citation_versions_accept_both_numbers_and_system_labels() {
    let content = "{\"notes\":[],\"alternatives\":[],\"knowledge_citations\":[{\"knowledge_id\":\"k1\",\"version\":2},{\"knowledge_id\":\"kb\",\"version\":\"kb-2026.09.1\"}]}";
    let suggestion = parse_suggestion(content).expect("应当解析成功");
    assert_eq!(suggestion.knowledge_citations[0].version, "2");
    assert_eq!(suggestion.knowledge_citations[1].version, "kb-2026.09.1");
}

#[test]
fn a_gateway_that_rejects_response_format_gets_a_second_chance_without_it() {
    let server = MockServer::spawn(vec![
        Reply::Json(
            400,
            "{\"error\":\"unsupported parameter: response_format\"}".to_string(),
        ),
        Reply::Json(200, chat_body("{\"notes\":[],\"alternatives\":[]}")),
    ]);
    let advisor = advisor(&server, "sk-x");
    let suggestion = run(&advisor).expect("去掉 response_format 后应当成功");
    assert!(suggestion.notes.is_empty());
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[1].contains("你是复核者"));
    assert!(!requests[1].contains("response_format"), "第二次不该再带它");
}

#[test]
fn an_oversized_response_is_refused_instead_of_being_read_whole() {
    let max_response_bytes = AiRequestBudget::default().max_response_bytes;
    let huge = chat_body(&"x".repeat(max_response_bytes));
    let server = MockServer::spawn(vec![Reply::Json(200, huge)]);
    let advisor = advisor(&server, "sk-x");
    let error = run(&advisor).expect_err("必须拒绝超大响应");
    assert_eq!(error.code(), "response_too_large");
}

/// 真实超时：Mock 睡 8 秒，预算被夹到最小值 5 秒 → 必然超时。
///
/// 这个用例**故意慢**（约 5 秒）：它是唯一能证明"我们真的会放弃一个卡住的
/// 模型服务"的方式。超时后不允许重试（同一份预算里连试 3 次会把界面卡 15 秒）。
#[test]
fn a_stalled_server_hits_the_timeout_and_is_not_retried_forever() {
    let server = MockServer::spawn(vec![Reply::Slow(8)]);
    let mut config = config(&server.base_url());
    config.timeout_seconds = 5;
    let advisor = OpenAiCompatibleAdvisor::new(config, "sk-x".to_string()).expect("advisor");
    let error = run(&advisor).expect_err("必须超时");
    assert_eq!(error.code(), "timeout");
    assert_eq!(error.user_message(), "请求模型超时");
}

// -- 脱敏 --------------------------------------------------------------------

#[test]
fn the_debug_impl_never_prints_the_key() {
    let server = MockServer::spawn(vec![Reply::Json(200, "{}".to_string())]);
    let advisor = advisor(&server, "sk-very-secret-value");
    let text = format!("{advisor:?}");
    assert!(!text.contains("sk-very-secret-value"), "{text}");
    assert!(text.contains("<redacted>"), "{text}");
}

#[test]
fn server_messages_are_scrubbed_of_key_like_tokens() {
    let scrubbed = super::provider::sanitize_server_message(
        "bad key sk-abcdef0123456789 and Bearer zzzzzz and 0123456789abcdef0123456789abcdef",
        "sk-abcdef0123456789",
    );
    assert!(!scrubbed.contains("sk-abcdef0123456789"), "{scrubbed}");
    assert!(!scrubbed.contains("zzzzzz"), "{scrubbed}");
    assert!(
        !scrubbed.contains("0123456789abcdef0123456789abcdef"),
        "{scrubbed}"
    );
    assert!(scrubbed.contains("<redacted>"), "{scrubbed}");
}

#[test]
fn a_missing_key_is_a_config_error_not_a_request() {
    let error = OpenAiCompatibleAdvisor::new(config("https://api.example.com/v1"), String::new())
        .expect_err("没有密钥就该拒绝");
    assert_eq!(error.code(), "invalid_config");
}

// -- 与合并层的接口 ----------------------------------------------------------

#[test]
fn review_failures_keep_their_classification() {
    let failure = AiReviewFailure::provider("connection refused");
    assert!(failure.is_provider_failure());
    let rejected = parse_suggestion("### hi").expect_err("非 JSON 内容必须被拒");
    assert!(!rejected.is_provider_failure(), "内容被拒 ≠ 请求失败");
    assert_eq!(rejected.kind, AiRejectionKind::InvalidJson);
}

#[test]
fn base_url_validation_is_reused_by_the_provider() {
    // 明文公网 http 在默认策略下会被 Provider 构造拦住（不是等到发请求）。
    let mut config = config("http://api.example.com/v1");
    config.model = "m".to_string();
    let error = OpenAiCompatibleAdvisor::new(config, "sk-x".to_string()).expect_err("应当被拒");
    assert_eq!(error.code(), "invalid_config");
    assert!(validate_base_url("https://api.example.com/v1", BaseUrlPolicy::default()).is_ok());
}

// -- allow_insecure_http：策略只有一个来源（config）---------------------------------

#[test]
fn non_loopback_http_is_rejected_unless_explicitly_allowed() {
    // 未允许：构造阶段直接拒绝（不是等到发请求）。
    let mut blocked = config("http://api.example.com/v1");
    blocked.allow_insecure_http = false;
    let error = OpenAiCompatibleAdvisor::new(blocked, "sk-x".to_string()).expect_err("应当被拒");
    assert_eq!(error.code(), "invalid_config");

    // 显式允许：构造放行 —— 策略只来自 `config.allow_insecure_http`。
    let mut allowed = config("http://api.example.com/v1");
    allowed.allow_insecure_http = true;
    assert!(OpenAiCompatibleAdvisor::new(allowed, "sk-x".to_string()).is_ok());
}

#[test]
fn loopback_http_still_works_without_the_flag() {
    let server = MockServer::spawn(vec![Reply::Json(200, "{\"data\":[]}".to_string())]);
    let mut config = config(&server.base_url()); // http://127.0.0.1:<port>/v1
    config.allow_insecure_http = false;
    let advisor = OpenAiCompatibleAdvisor::new(config, "sk-x".to_string()).expect("环回 http 允许");
    let result = block_on(advisor.test_connection());
    assert!(result.ok, "{}", result.message);
}

#[test]
fn the_insecure_flag_reaches_both_connection_test_and_review() {
    // 显式允许后，连接测试与正式复核都不再被配置策略挡下：这里指向一个保留
    // （必定不解析）的域名，因此结果是 network / timeout，而**不是**
    // invalid_config —— 证明策略确实放行了。
    let mut config = config("http://ai-provider.invalid/v1");
    config.allow_insecure_http = true;
    let advisor =
        OpenAiCompatibleAdvisor::new(config, "sk-x".to_string()).expect("显式允许应当放行");

    let probe = block_on(advisor.test_connection());
    assert_ne!(
        probe.error_code.as_deref(),
        Some("invalid_config"),
        "连接测试应当真的发出请求：{}",
        probe.message
    );

    let outcome = review_outcome(&advisor, &AiCancel::new());
    let code = outcome.result.expect_err("无法解析的主机必然失败").code();
    assert_ne!(code, "invalid_config", "AI 复核应当真的发出请求");
    assert!(outcome.attempts >= 1, "attempts 至少要记录一次尝试");
}

// -- 真实尝试次数与取消 --------------------------------------------------------

#[test]
fn review_reports_the_real_number_of_attempts() {
    // 429（retry-after: 0）→ 重试一次后成功：真实尝试次数是 2，不是 1。
    let server = MockServer::spawn(vec![
        Reply::Raw {
            status: 429,
            headers: vec![("retry-after", "0".to_string())],
            body: "{\"error\":\"slow down\"}".to_string(),
        },
        Reply::Json(200, chat_body("{\"notes\":[],\"alternatives\":[]}")),
    ]);
    let advisor = advisor(&server, "sk-x");
    let outcome = review_outcome(&advisor, &AiCancel::new());
    assert!(outcome.result.is_ok(), "第二次应当成功");
    assert_eq!(outcome.attempts, 2, "应当报告真实的请求次数");
    assert_eq!(server.requests().len(), 2);
}

// -- 模型能力 ----------------------------------------------------------------

#[test]
fn gpt6_uses_openai_efforts() {
    let capability = model_capability("gpt-6");
    assert_eq!(capability.efforts, &["low", "medium", "high"][..]);
    assert_eq!(
        resolve_effort("gpt-6", Some("high")).as_deref(),
        Some("high")
    );
}

#[test]
fn deepseek_capability_maps_efforts_and_context() {
    let capability = model_capability("deepseek-chat");
    assert_eq!(capability.context_window, DEEPSEEK_CONTEXT_WINDOW);
    // 菜单里就是这三档：300K / 600K / 1M。
    assert_eq!(
        capability.budgets,
        &[300 * 1024, 600 * 1024, 1024 * 1024][..]
    );
    assert_eq!(capability.efforts, &["low", "high", "max"][..]);
    assert_eq!(
        resolve_effort("deepseek-chat", Some("max")).as_deref(),
        Some("max")
    );
    // 不支持的档位不替用户"猜一个"。
    assert_eq!(resolve_effort("deepseek-chat", Some("medium")), None);
    // MAX = 当前模型最高档：只支持到 high 的模型就发 high。
    assert_eq!(
        resolve_effort("o3-mini", Some("max")).as_deref(),
        Some("high")
    );
    // 认不出模型：不传 reasoning_effort。
    assert_eq!(resolve_effort("qwen-max", Some("high")), None);
    // 预算档位也由能力表给出；未知模型没有档位。
    assert_eq!(
        context_budget_options("deepseek-reasoner", None),
        vec![300 * 1024, 600 * 1024, 1024 * 1024]
    );
    assert!(context_budget_options("qwen-max", None).is_empty());
    // 档位不能超过窗口，否则菜单能选、请求必然 400。
    assert!(DEEPSEEK_CONTEXT_BUDGETS
        .iter()
        .all(|budget| *budget <= DEEPSEEK_CONTEXT_WINDOW));
}

#[test]
fn context_budget_stays_inside_the_model_window() {
    let auto = auto_input_tokens("deepseek-chat");
    assert_eq!(
        auto,
        DEEPSEEK_CONTEXT_WINDOW as usize - DEEPSEEK_CONTEXT_WINDOW as usize / 5
    );
    assert_eq!(context_budget_tokens("deepseek-chat", None), auto);
    // 声明过的档位原样生效：菜单写 1M，请求就带 1M。
    assert_eq!(
        context_budget_tokens("deepseek-chat", Some(300 * 1024)),
        300 * 1024
    );
    assert_eq!(
        context_budget_tokens("deepseek-chat", Some(600 * 1024)),
        600 * 1024
    );
    assert_eq!(
        context_budget_tokens("deepseek-chat", Some(1024 * 1024)),
        1024 * 1024
    );
    // 不在档位表里的值收敛到**窗口**以内（不是收敛到 80% 的 auto：
    // 否则"选了 900K、实际只有 816K"这类缩水看不出原因）。
    assert_eq!(
        context_budget_tokens("deepseek-chat", Some(2_000_000)),
        DEEPSEEK_CONTEXT_WINDOW as usize
    );
    assert_eq!(
        context_budget_tokens("deepseek-chat", Some(64 * 1024)),
        64 * 1024
    );
    // 未知模型按保守预算，绝不按用户选择放大。
    assert_eq!(
        context_budget_tokens("qwen-max", Some(200_000)),
        FALLBACK_INPUT_TOKENS
    );
}

#[test]
fn declared_capability_overrides_the_builtin_table() {
    // 内置表不认识的模型（MiMo 这类）：用户在设置里声明之后，菜单与请求都能用上。
    let overrides = CapabilityOverride {
        context_window: Some(256 * 1024),
        budgets: Some(vec![128 * 1024, 256 * 1024]),
        efforts: Some(vec!["low".to_string(), "high".to_string()]),
        ..CapabilityOverride::default()
    };
    let capability = resolve_capability("mimo-2.6-pro", Some(&overrides));
    assert!(capability.known, "声明过就必须算已知，界面不能再报未登记");
    assert!(capability.overridden);
    assert_eq!(capability.context_window, 256 * 1024);
    assert_eq!(
        resolve_effort_with("mimo-2.6-pro", Some(&overrides), Some("high")),
        Some("high".to_string())
    );
    // 没声明的档位仍然不发：不替用户猜。
    assert_eq!(
        resolve_effort_with("mimo-2.6-pro", Some(&overrides), Some("medium")),
        None
    );
    assert_eq!(
        context_budget_tokens_with("mimo-2.6-pro", Some(&overrides), Some(128 * 1024)),
        128 * 1024
    );
    // 没有声明时保持"未知"：界面据此提示用户去补，而不是装作支持。
    let unknown = resolve_capability("mimo-2.6-pro", None);
    assert!(!unknown.known);
    assert!(unknown.efforts.is_empty());
    assert_eq!(unknown.auto_input_tokens(), FALLBACK_INPUT_TOKENS);
}

#[test]
fn partial_declaration_falls_back_to_the_builtin_row() {
    // 只声明窗口：档位仍走内置表（deepseek 的三档）。
    let overrides = CapabilityOverride {
        context_window: Some(512 * 1024),
        ..CapabilityOverride::default()
    };
    let capability = resolve_capability("deepseek-chat", Some(&overrides));
    assert_eq!(capability.context_window, 512 * 1024);
    assert_eq!(capability.efforts, vec!["low", "high", "max"]);
    assert_eq!(
        capability.budgets,
        vec![300 * 1024, 600 * 1024, 1024 * 1024]
    );
}

// -- 思考强度与工具对话 ------------------------------------------------------

/// 一段 SSE：每个事件以 `data:` 开头，最后是 `[DONE]`。
fn sse(events: &[&str]) -> String {
    let mut body = String::new();
    for event in events {
        body.push_str("data: ");
        body.push_str(event);
        body.push_str("\n\n");
    }
    body.push_str("data: [DONE]\n\n");
    body
}

fn tool_round_reply(body: String) -> Reply {
    Reply::Raw {
        status: 200,
        headers: Vec::new(),
        body,
    }
}

#[test]
fn usage_only_chunks_replace_snapshots_and_never_enter_history() {
    let server = MockServer::spawn(vec![tool_round_reply(sse(&[
        r#"{"choices":[{"delta":{"content":"OK"}}],"usage":null}"#,
        r#"{"choices":[],"usage":{"prompt_tokens":100,"completion_tokens":3}}"#,
        r#"{"choices":[],"usage":{"prompt_tokens":100,"completion_tokens":8,"total_tokens":108}}"#,
    ]))]);
    let mut text = String::new();
    let reply = block_on(advisor(&server, "test-key").chat_with_tools_stream(
        vec![],
        serde_json::json!([]),
        &AiCancel::new(),
        None,
        None,
        |part, _| text.push_str(part),
    ))
    .unwrap();
    assert_eq!(text, "OK");
    assert!(reply.message.get("usage").is_none());
    let usage = reply.usage.unwrap();
    assert_eq!((usage.input, usage.output), (100, 8));
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].contains(r#""include_usage":true"#));
}

#[test]
fn usage_json_completion_and_tool_fallback_preserve_counts() {
    for fallback in [false, true] {
        let mut replies = Vec::new();
        if fallback {
            replies.push(Reply::Json(
                400,
                r#"{"error":{"message":"unsupported tools"}}"#.into(),
            ));
        }
        replies.push(Reply::Json(200, chat_body("done")));
        let server = MockServer::spawn(replies);
        let reply = block_on(advisor(&server, "test-key").chat_with_tools_stream(
            vec![],
            serde_json::json!([]),
            &AiCancel::new(),
            None,
            None,
            |_, _| {},
        ))
        .unwrap();
        assert_eq!(reply.content, "done");
        let usage = reply.usage.unwrap();
        assert_eq!((usage.input, usage.output), (10, 20));
        assert_eq!(server.requests().len(), if fallback { 2 } else { 1 });
    }
}

#[test]
fn usage_option_rejection_keeps_tools_and_partial_usage_is_not_zero() {
    let server = MockServer::spawn(vec![
        Reply::Json(
            422,
            r#"{"error":{"message":"unsupported stream_options"}}"#.into(),
        ),
        tool_round_reply(sse(&[
            r#"{"choices":[{"delta":{"content":"OK"}}],"usage":{"prompt_tokens":15}}"#,
        ])),
    ]);
    let reply = block_on(advisor(&server, "test-key").chat_with_tools_stream(
        vec![],
        serde_json::json!([]),
        &AiCancel::new(),
        None,
        None,
        |_, _| {},
    ))
    .unwrap();
    assert!(reply.usage.is_none());
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[0].contains("stream_options"));
    assert!(!requests[1].contains("stream_options"));
    assert!(requests[1].contains("tool_choice"));
}

#[test]
fn tool_round_sends_reasoning_effort_and_returns_reasoning_content() {
    let server = MockServer::spawn(vec![tool_round_reply(sse(&[
        r#"{"choices":[{"delta":{"reasoning_content":"先看一下"}}]}"#,
        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","function":{"name":"run_shell","arguments":"{\"command\":\"uname -a\"}"}}]}}]}"#,
    ]))]);
    let advisor = advisor(&server, "test-key");
    let messages = vec![serde_json::json!({"role": "user", "content": "看看机器"})];
    let tools = serde_json::json!([{"type": "function", "function": {"name": "run_shell"}}]);
    let reply = block_on(advisor.chat_with_tools_stream(
        messages,
        tools,
        &AiCancel::new(),
        Some(512),
        Some("high"),
        |_, _| {},
    ))
    .expect("tool reply");

    assert_eq!(reply.tool_calls.len(), 1);
    // DeepSeek 带工具的下一轮必须把思考内容原样带回。
    assert_eq!(reply.message["reasoning_content"], "先看一下");

    let requests = server.requests();
    let (_, body) = requests[0].split_once("\r\n\r\n").expect("request body");
    let body: serde_json::Value = serde_json::from_str(body).expect("JSON body");
    assert_eq!(body["reasoning_effort"], "high");
    assert!(
        body.get("temperature").is_none(),
        "思考模式不能同时发 temperature"
    );
}

#[test]
fn tool_stream_preserves_provider_phases_and_excludes_internal_text() {
    let server = MockServer::spawn(vec![tool_round_reply(sse(&[
        r#"{"choices":[{"delta":{"phase":"analysis","content":"private"}}]}"#,
        r#"{"choices":[{"delta":{"phase":"commentary","content":"Checking."}}]}"#,
        r#"{"choices":[{"delta":{"phase":"final"}}]}"#,
        r#"{"choices":[{"delta":{"content":"Ready."}}]}"#,
    ]))]);
    let mut visible = Vec::new();
    let reply = block_on(advisor(&server, "test-key").chat_with_tools_stream(
        vec![],
        serde_json::json!([]),
        &AiCancel::new(),
        Some(512),
        Some("high"),
        |text, phase| visible.push((text.to_owned(), phase.map(str::to_owned))),
    ))
    .expect("reply");
    assert_eq!(
        visible,
        vec![
            ("Checking.".into(), Some("commentary".into())),
            ("Ready.".into(), Some("final".into())),
        ]
    );
    assert_eq!(reply.content, "Ready.");
    // Without a subsequent tool round, private reasoning is not replayed to the provider.
    assert!(reply.message.get("reasoning_content").is_none());
    assert_eq!(reply.message["content"], "Checking.Ready.");
}

#[test]
fn default_effort_keeps_temperature_and_omits_reasoning_effort() {
    let server = MockServer::spawn(vec![tool_round_reply(sse(&[
        r#"{"choices":[{"delta":{"content":"机器正常。"}}]}"#,
    ]))]);
    let advisor = advisor(&server, "test-key");
    let messages = vec![serde_json::json!({"role": "user", "content": "还好吗"})];
    let tools = serde_json::json!([]);
    let _ = block_on(advisor.chat_with_tools_stream(
        messages,
        tools,
        &AiCancel::new(),
        Some(512),
        None,
        |_, _| {},
    ))
    .expect("reply");

    let requests = server.requests();
    let (_, body) = requests[0].split_once("\r\n\r\n").expect("request body");
    let body: serde_json::Value = serde_json::from_str(body).expect("JSON body");
    assert!(body.get("reasoning_effort").is_none());
    assert_eq!(body["temperature"], 0.2);
}

#[test]
fn a_cancelled_review_stops_before_sending_anything() {
    let server = MockServer::spawn(vec![Reply::Json(200, chat_body("{}"))]);
    let advisor = advisor(&server, "sk-x");
    let cancel = AiCancel::new();
    cancel.cancel();
    let outcome = review_outcome(&advisor, &cancel);
    assert_eq!(outcome.result.expect_err("已取消").code(), "cancelled");
    assert_eq!(server.requests().len(), 0, "取消后一个请求都不该发出");
}

#[test]
fn a_cancelled_retry_wait_returns_without_sending_again() {
    // 第一次 429（可重试），退避等待中取消 → 不应再发第二次请求。
    let server = MockServer::spawn(vec![Reply::Raw {
        status: 429,
        // 给取消线程留足窗口，避免慢 runner 上退避已结束才取消。
        headers: vec![("retry-after", "5".to_string())],
        body: "{\"error\":\"slow down\"}".to_string(),
    }]);
    let advisor = advisor(&server, "sk-x");
    let cancel = AiCancel::new();
    let cancel_for_thread = cancel.clone();
    let seen = server.requests.clone();
    std::thread::spawn(move || {
        /*
         * 不要从测试开始就固定睡 150ms：慢 runner 上第一个请求可能还没到，
         * 取消会发生在发送前，断言就变成 0 次请求。等到第一次请求真的被
         * mock server 收到，再留 50ms 进入退避，然后取消。
         */
        for _ in 0..200 {
            let received = seen.lock().map(|items| !items.is_empty()).unwrap_or(false);
            if received {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        cancel_for_thread.cancel();
    });
    let outcome = review_outcome(&advisor, &cancel);
    assert_eq!(outcome.result.expect_err("应当取消").code(), "cancelled");
    assert_eq!(server.requests().len(), 1, "退避期间取消，第二次没有发出");
    assert!(outcome.attempts >= 1);
}

#[test]
fn multimodal_capabilities_and_overrides_resolve_correctly() {
    let gemini = resolve_capability("gemini-2.5-pro", None);
    assert_eq!(gemini.supports_image, Some(true));
    assert_eq!(gemini.supports_video, Some(true));

    let gpt = resolve_capability("gpt-4o", None);
    assert_eq!(gpt.supports_image, Some(true));
    assert_eq!(gpt.supports_video, Some(false));

    let deepseek = resolve_capability("deepseek-chat", None);
    assert_eq!(deepseek.supports_image, Some(false));
    assert_eq!(deepseek.supports_video, Some(false));

    let overridden = resolve_capability(
        "deepseek-chat",
        Some(&CapabilityOverride {
            supports_image: Some(true),
            supports_video: Some(false),
            ..CapabilityOverride::default()
        }),
    );
    assert_eq!(overridden.supports_image, Some(true));
    assert_eq!(overridden.supports_video, Some(false));
}
