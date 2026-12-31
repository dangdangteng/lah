//! 「我」双向 webhook：出站复用系统 `curl` 异步 POST JSON，入站为仅绑定 127.0.0.1 的轻量 HTTP 接收器。
//! Bidirectional webhooks for "Me": outbound via system `curl`, inbound via a loopback-only HTTP receiver.

use crate::config;
use async_channel::Receiver;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering};
use std::thread;

/// 单次出站 webhook 请求超时上限（秒）。
/// Timeout in seconds for one outbound webhook delivery.
pub const WEBHOOK_TIMEOUT_SECS: u8 = 8;

/// 入站 webhook 默认监听端口（仅 127.0.0.1）。
/// Default loopback port for inbound webhooks.
pub const DEFAULT_INBOUND_PORT: u16 = 18765;
/// 覆盖入站端口的环境变量名。
/// Environment variable overriding the inbound port.
pub const INBOUND_PORT_ENV: &str = "ISME_WEBHOOK_PORT";
/// 记录实际入站端口的文件名。
/// File storing the effective inbound port.
pub const INBOUND_PORT_FILE: &str = "webhook.port";
/// HTTP 头最大字节数。
/// Maximum bytes of HTTP request headers.
pub const MAX_INBOUND_HEADERS_BYTES: usize = 8 * 1024;
/// HTTP 请求体最大字节数。
/// Maximum bytes of an HTTP request body.
pub const MAX_INBOUND_BODY_BYTES: usize = 64 * 1024;
/// 单条入站消息最大字符数。
/// Maximum characters of one inbound message.
pub const MAX_INBOUND_MESSAGE_CHARS: usize = 6000;
/// 单个连接读写超时（秒）。
/// Per-connection read/write timeout in seconds.
pub const INBOUND_TIMEOUT_SECS: u64 = 3;
/// 同时处理的入站连接上限。
/// Maximum number of concurrent inbound connections.
pub const MAX_INBOUND_CONNECTIONS: usize = 16;

static INBOUND_PORT: AtomicU16 = AtomicU16::new(0);
static INBOUND_ACTIVE: AtomicUsize = AtomicUsize::new(0);

/// 一条通过令牌校验的入站 webhook 消息，随后由「我」写入群聊并进入抢单队列。
/// One authenticated inbound webhook message, to be posted by "Me" into its group chat.
#[derive(Clone, Debug, PartialEq)]
pub struct InboundMessage {
    /// 目标「我」身份 ID。
    /// Target "Me" role id.
    pub me_role_id: String,
    /// 消息正文。
    /// Message body.
    pub message: String,
    /// 外部来源标签（可选，仅用于提示，不替换群聊中的「我」）。
    /// Optional external sender label, for notices only.
    pub from: String,
}

/// 入站请求解析失败原因，映射为 HTTP 状态码。
/// Failure reason for inbound request parsing, mapped to an HTTP status.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InboundError {
    /// 方法不是 POST。
    /// Method is not POST.
    Method,
    /// 路径或目标身份非法。
    /// Path or target identity is invalid.
    Path,
    /// 缺少或错误的令牌。
    /// Missing or invalid token.
    Token,
    /// 请求格式或正文非法。
    /// Malformed request or body.
    Body,
    /// 请求体超过上限。
    /// Request body exceeds the limit.
    TooLarge,
}

impl InboundError {
    /// 返回 HTTP 状态码与原因短语。
    /// Returns the HTTP status code and reason phrase.
    pub fn status(self) -> (u16, &'static str) {
        match self {
            Self::Method => (405, "Method Not Allowed"),
            Self::Path => (404, "Not Found"),
            Self::Token => (401, "Unauthorized"),
            Self::Body => (400, "Bad Request"),
            Self::TooLarge => (413, "Payload Too Large"),
        }
    }
}

/// 返回实际生效的入站 webhook 端口（未启动时为 0）。
/// Returns the effective inbound webhook port (0 when not started).
pub fn inbound_port() -> u16 {
    INBOUND_PORT.load(Ordering::Relaxed)
}

/// 构造转发到「我」的 webhook JSON 载荷。
/// Builds the JSON payload forwarded to a "Me" webhook.
pub fn build_payload(
    me_role_id: &str,
    group_id: &str,
    group_name: &str,
    from_bot: &str,
    task: &str,
    result: &str,
    message: &str,
) -> String {
    json!({
        "event": "bot_task_forwarded",
        "me_role_id": me_role_id,
        "group_id": group_id,
        "group_name": group_name,
        "from_bot": from_bot,
        "task": config::clip_chars(task, 2000),
        "result": config::clip_chars(result, 4000),
        "message": config::clip_chars(message, 6000),
        "timestamp": crate::tasks::unix_now(),
    })
    .to_string()
}

/// 后台异步发送 webhook，失败静默忽略，不阻塞 UI 线程。
/// Sends a webhook on a background thread; failures are ignored without blocking the UI.
pub fn send_async(url: &str, payload: String) {
    let Ok(url) = config::validate_webhook_url(url) else {
        return;
    };
    if url.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        let _ = send_blocking(&url, &payload);
    });
}

/// 同步执行单次 webhook POST（便于自检与确定性调用）。
/// Performs one synchronous webhook POST (used by self-tests and deterministic calls).
pub fn send_blocking(url: &str, payload: &str) -> Result<(), String> {
    let timeout = WEBHOOK_TIMEOUT_SECS.to_string();
    let mut child = Command::new("curl")
        .args([
            "-fsS",
            "--max-time",
            &timeout,
            "-X",
            "POST",
            "-H",
            "Content-Type: application/json",
            "--data-binary",
            "@-",
            url,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("启动 webhook 请求失败：{err}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(payload.as_bytes());
    }
    let status = child
        .wait()
        .map_err(|err| format!("等待 webhook 请求失败：{err}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("webhook 请求返回状态：{status}"))
    }
}

/// 解析一条入站 HTTP 请求并校验「我」的 webhook 令牌。
/// Parses one inbound HTTP request and validates the "Me" webhook token.
///
/// `token_for` returns the expected token for a role id when inbound is enabled for it.
pub fn parse_inbound_request(
    raw: &str,
    token_for: impl Fn(&str) -> Option<String>,
) -> Result<InboundMessage, InboundError> {
    let (head, body) = match raw.find("\r\n\r\n") {
        Some(idx) => (&raw[..idx], &raw[idx + 4..]),
        None => return Err(InboundError::Body),
    };
    let mut lines = head.lines();
    let request_line = lines.next().ok_or(InboundError::Body)?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or_default();
    if method != "POST" {
        return Err(InboundError::Method);
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let Some(role_id) = path.strip_prefix("/webhook/") else {
        return Err(InboundError::Path);
    };
    if role_id.is_empty()
        || role_id.len() > 80
        || role_id.contains('/')
        || !role_id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        return Err(InboundError::Path);
    }

    let mut content_length: Option<usize> = None;
    let mut header_token = String::new();
    for line in lines {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        match key.as_str() {
            "content-length" => {
                content_length = Some(value.parse::<usize>().map_err(|_| InboundError::Body)?);
            }
            "x-isme-token" => header_token = value.to_string(),
            _ => {}
        }
    }
    let len = content_length.ok_or(InboundError::Body)?;
    if len > MAX_INBOUND_BODY_BYTES {
        return Err(InboundError::TooLarge);
    }
    let body_bytes = body.as_bytes().get(..len).ok_or(InboundError::Body)?;

    let mut token = header_token;
    if token.is_empty() {
        for pair in query.split('&') {
            if let Some((key, value)) = pair.split_once('=')
                && key == "token"
            {
                token = value.to_string();
                break;
            }
        }
    }
    let expected = token_for(role_id).ok_or(InboundError::Token)?;
    if token.is_empty() || token != expected {
        return Err(InboundError::Token);
    }

    let text = String::from_utf8_lossy(body_bytes);
    let (message, from) = decode_inbound_body(text.trim());
    let message = clean_inbound_message(&message);
    if message.is_empty() {
        return Err(InboundError::Body);
    }
    Ok(InboundMessage {
        me_role_id: role_id.to_string(),
        message,
        from: config::clip_chars(from.trim(), 80),
    })
}

/// 从 JSON 或纯文本请求体中提取消息正文与外部来源标签。
/// Extracts message text and optional sender label from a JSON or plain-text body.
fn decode_inbound_body(body: &str) -> (String, String) {
    if body.is_empty() {
        return (String::new(), String::new());
    }
    if let Ok(value) = serde_json::from_str::<Value>(body)
        && let Some(obj) = value.as_object()
    {
        let from = ["from", "sender", "source"]
            .iter()
            .find_map(|key| obj.get(*key).and_then(Value::as_str))
            .unwrap_or_default()
            .to_string();
        let text = ["message", "content", "text", "body"]
            .iter()
            .find_map(|key| obj.get(*key).and_then(Value::as_str))
            .map(str::to_string)
            .unwrap_or_default();
        let title = obj
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let message = if title.is_empty() {
            text
        } else if text.is_empty() {
            title.to_string()
        } else {
            format!("{title}\n{text}")
        };
        return (message, from);
    }
    (body.to_string(), String::new())
}

/// 清洗入站消息文本：去控制字符（保留换行与制表符）、裁剪长度。
/// Cleans inbound message text by stripping control characters and bounding length.
fn clean_inbound_message(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|ch| !ch.is_control() || *ch == '\n' || *ch == '\t' || *ch == '\r')
        .collect();
    config::clip_chars(cleaned.trim(), MAX_INBOUND_MESSAGE_CHARS)
}

/// 构建 HTTP JSON 响应。
/// Builds one HTTP JSON response.
fn http_response(status: u16, reason: &str, body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// 从 HTTP 头中读取 Content-Length，供请求体定长读取。
/// Reads Content-Length from raw HTTP headers for bounded body reading.
fn header_content_length(head: &str) -> Option<usize> {
    for line in head.lines().skip(1) {
        if let Some((key, value)) = line.split_once(':')
            && key.trim().eq_ignore_ascii_case("content-length")
        {
            return value.trim().parse::<usize>().ok();
        }
    }
    None
}

/// 按「我」身份 ID 查询当前有效入站令牌的回调类型。
/// Callback type resolving the active inbound token for a "Me" role id.
pub type TokenResolver = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// 启动仅监听 127.0.0.1 的入站 webhook 服务，返回已校验消息通道。
/// Starts the loopback-only inbound webhook listener and returns authenticated messages.
pub fn start_inbound_listener() -> Result<Receiver<InboundMessage>, String> {
    let preferred = std::env::var(INBOUND_PORT_ENV)
        .ok()
        .and_then(|raw| raw.parse::<u16>().ok())
        .unwrap_or(DEFAULT_INBOUND_PORT);
    let resolver: TokenResolver = Arc::new(|role_id| {
        let dir = config::config_dir().ok()?;
        let file = config::load_existing(&dir).ok()??;
        let role = file
            .me_roles
            .iter()
            .find(|role| role.id == role_id && role.inbound_enabled)?;
        Some(role.inbound_token.clone())
    });
    start_inbound_listener_with(preferred, true, resolver)
}

/// 在指定环回端口启动入站监听（`0` 表示临时端口），使用给定的令牌解析器。
/// Starts the loopback listener on `preferred` (`0` = ephemeral) with a custom token resolver.
pub fn start_inbound_listener_with(
    preferred: u16,
    persist_port: bool,
    token_for: TokenResolver,
) -> Result<Receiver<InboundMessage>, String> {
    let listener = TcpListener::bind(("127.0.0.1", preferred))
        .or_else(|_| TcpListener::bind(("127.0.0.1", 0)))
        .map_err(|err| format!("绑定入站 webhook 监听失败：{err}"))?;
    let port = listener
        .local_addr()
        .map_err(|err| format!("读取入站 webhook 端口失败：{err}"))?
        .port();
    INBOUND_PORT.store(port, Ordering::Relaxed);
    if persist_port && let Ok(dir) = config::config_dir() {
        let _ = std::fs::write(dir.join(INBOUND_PORT_FILE), port.to_string());
    }
    let (tx, rx) = async_channel::bounded::<InboundMessage>(32);
    thread::spawn(move || {
        for incoming in listener.incoming() {
            let Ok(stream) = incoming else {
                continue;
            };
            if INBOUND_ACTIVE.fetch_add(1, Ordering::Relaxed) >= MAX_INBOUND_CONNECTIONS {
                INBOUND_ACTIVE.fetch_sub(1, Ordering::Relaxed);
                let _ = write_http(
                    &stream,
                    &http_response(
                        503,
                        "Service Unavailable",
                        "{\"ok\":false,\"error\":\"busy\"}",
                    ),
                );
                continue;
            }
            let tx = tx.clone();
            let token_for = token_for.clone();
            thread::spawn(move || {
                handle_connection(stream, &tx, &token_for);
                INBOUND_ACTIVE.fetch_sub(1, Ordering::Relaxed);
            });
        }
    });
    Ok(rx)
}

/// 处理单个入站连接：定长读取、校验令牌、投递消息并回写 JSON 响应。
/// Handles one inbound connection: bounded read, token check, message delivery, JSON reply.
fn handle_connection(
    stream: TcpStream,
    tx: &async_channel::Sender<InboundMessage>,
    token_for: &TokenResolver,
) {
    let timeout = std::time::Duration::from_secs(INBOUND_TIMEOUT_SECS);
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let response = match read_inbound_request(&stream) {
        Ok(raw) => match parse_inbound_request(&raw, |role_id| token_for(role_id)) {
            Ok(message) => {
                if tx.send_blocking(message).is_err() {
                    http_response(
                        503,
                        "Service Unavailable",
                        "{\"ok\":false,\"error\":\"app stopping\"}",
                    )
                } else {
                    http_response(200, "OK", "{\"ok\":true}")
                }
            }
            Err(err) => {
                let (status, reason) = err.status();
                let body = format!(
                    "{{\"ok\":false,\"error\":\"{}\"}}",
                    reason.to_lowercase().replace(' ', "_")
                );
                http_response(status, reason, &body)
            }
        },
        Err(err) => {
            let (status, reason) = err.status();
            let body = format!(
                "{{\"ok\":false,\"error\":\"{}\"}}",
                reason.to_lowercase().replace(' ', "_")
            );
            http_response(status, reason, &body)
        }
    };
    let _ = write_http(&stream, &response);
}

/// 从连接中读取 HTTP 头与定长请求体，限制总字节数。
/// Reads HTTP headers and the Content-Length body with a bounded byte budget.
fn read_inbound_request(mut stream: &TcpStream) -> Result<String, InboundError> {
    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    let header_end = loop {
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if raw.len() > MAX_INBOUND_HEADERS_BYTES {
            return Err(InboundError::TooLarge);
        }
        let read = stream.read(&mut buf).map_err(|_| InboundError::Body)?;
        if read == 0 {
            return Err(InboundError::Body);
        }
        raw.extend_from_slice(&buf[..read]);
    };
    let head = String::from_utf8_lossy(&raw[..header_end]);
    let content_length = header_content_length(&head).ok_or(InboundError::Body)?;
    if content_length > MAX_INBOUND_BODY_BYTES {
        return Err(InboundError::TooLarge);
    }
    let total = header_end + content_length;
    while raw.len() < total {
        let read = stream.read(&mut buf).map_err(|_| InboundError::Body)?;
        if read == 0 {
            return Err(InboundError::Body);
        }
        raw.extend_from_slice(&buf[..read]);
    }
    Ok(String::from_utf8_lossy(&raw[..total]).into_owned())
}

/// 把完整 HTTP 响应写入连接。
/// Writes a complete HTTP response to the connection.
fn write_http(stream: &TcpStream, bytes: &[u8]) -> std::io::Result<()> {
    let mut stream = stream;
    stream.write_all(bytes)?;
    stream.flush()
}
