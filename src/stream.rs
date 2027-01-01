//! Incremental decoders for the CLIs' structured stdout streams.
//!
//! Pi (`--mode json`) and Gemini-style CLI streams emit newline-delimited JSON on stdout. Each decoder turns that stream
//! into a small set of display events: answer text and diagnostic logs. When stdout does not start with a JSON object the decoder
//! permanently falls back to plain text, so older CLIs, user overrides such as
//! `--mode text`, and fake test scripts keep working unchanged.

use std::collections::BTreeMap;

use serde_json::Value;

/// Cap on one JSONL record. Longer records are skipped with a diagnostic note
/// so a single giant tool result cannot grow memory without bound.
pub const MAX_LINE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamFormat {
    Plain,
    /// 纯文本输出，但丢弃 lac 结尾的 `[N 轮 · N 次工具调用 · N tokens]` 统计行。
    /// Plain text output that drops lac's trailing `[N turns · N tool calls · N tokens]` stats line.
    Lac,
    Pi,
    Gemini,
}

/// A decoded piece of one structured stdout stream.
#[derive(Clone, Debug, PartialEq)]
pub enum StreamItem {
    /// Answer text shown in the chat transcript.
    Text(String),
    /// Remove the most recent streamed bytes of the answer; used when
    /// an attempt is retried or a completed message replaces streamed deltas.
    Rollback { text_bytes: usize },
    /// Diagnostic line that belongs in the stderr log, not the answer.
    Log(String),
}

/// 读取 JSON 对象中的字符串字段，缺失时返回空串。
/// Reads a string field from a JSON object, or an empty string.
fn str_at<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

/// 拼接面向模型的内容值文本：字符串、文本块数组，或带 `content` 的对象。
/// Join the text of a model-facing content value: a string, an array of `{type:"text", text}` blocks, or an object carrying `content`.
fn content_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(items) => {
            let mut out = String::new();
            for item in items {
                if let Some(text) = item.get("text").and_then(Value::as_str) {
                    out.push_str(text);
                } else if let Some(text) = item.as_str() {
                    out.push_str(text);
                }
            }
            out
        }
        Value::Object(map) => match map.get("content") {
            Some(inner) => content_text(inner),
            None => map
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        },
        _ => String::new(),
    }
}

// ---------- Pi (`--mode json`) ----------

#[derive(Default)]
struct PiParser {
    open_assistant: bool,
    text_blocks: BTreeMap<u64, String>,
    /// Bytes of answer text emitted for the current assistant message.
    text_streamed: usize,
}

/// 按编号顺序拼接文本块。
/// Concatenates numbered text blocks in order.
fn concat_blocks(blocks: &BTreeMap<u64, String>) -> String {
    let mut out = String::new();
    for block in blocks.values() {
        out.push_str(block);
    }
    out
}

impl PiParser {
    /// 开始新一轮助手回合，重置已显示的答复状态。
    /// Starts a new assistant turn, resetting the shown answer.
    fn begin_assistant(&mut self, out: &mut Vec<StreamItem>) {
        if self.open_assistant && self.text_streamed > 0 {
            out.push(StreamItem::Rollback {
                text_bytes: self.text_streamed,
            });
        }
        self.open_assistant = true;
        self.text_blocks.clear();
        self.text_streamed = 0;
    }

    /// 用完整文本快照校正已流式输出的答复内容。
    /// Reconciles streamed answer text against a full snapshot.
    fn reconcile_text(&mut self, full: &str, out: &mut Vec<StreamItem>) {
        let current = concat_blocks(&self.text_blocks);
        if full == current {
            return;
        }
        if let Some(suffix) = full.strip_prefix(&current) {
            if !suffix.is_empty() {
                self.text_streamed += suffix.len();
                out.push(StreamItem::Text(suffix.to_string()));
            }
        } else {
            if self.text_streamed > 0 {
                out.push(StreamItem::Rollback {
                    text_bytes: self.text_streamed,
                });
            }
            if !full.is_empty() {
                out.push(StreamItem::Text(full.to_string()));
            }
            self.text_streamed = full.len();
        }
        self.text_blocks.clear();
        self.text_blocks.insert(0, full.to_string());
    }

    /// 处理一条 Pi 流式更新事件。
    /// Handles a Pi streaming update event.
    fn handle_update(&mut self, value: &Value, out: &mut Vec<StreamItem>) {
        let Some(event) = value.get("assistantMessageEvent") else {
            return;
        };
        let index = event
            .get("contentIndex")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        match str_at(event, "type") {
            "text_delta" => {
                let delta = str_at(event, "delta");
                if !delta.is_empty() {
                    self.text_blocks.entry(index).or_default().push_str(delta);
                    self.text_streamed += delta.len();
                    out.push(StreamItem::Text(delta.to_string()));
                }
            }
            "text_end" => {
                let content = str_at(event, "content");
                let old = self.text_blocks.get(&index).cloned().unwrap_or_default();
                if content == old {
                    return;
                }
                if let Some(suffix) = content.strip_prefix(&old) {
                    self.text_blocks.insert(index, content.to_string());
                    if !suffix.is_empty() {
                        self.text_streamed += suffix.len();
                        out.push(StreamItem::Text(suffix.to_string()));
                    }
                } else {
                    self.text_blocks.insert(index, content.to_string());
                    let full = concat_blocks(&self.text_blocks);
                    self.reconcile_text(&full, out);
                }
            }
            _ => {}
        }
    }

    /// 处理一条 Pi 消息结束事件。
    /// Handles a Pi message-end event.
    fn handle_message_end(&mut self, value: &Value, out: &mut Vec<StreamItem>) {
        let Some(message) = value.get("message") else {
            return;
        };
        if str_at(message, "role") != "assistant" {
            return;
        }
        self.open_assistant = false;
        let stop_reason = str_at(message, "stopReason");
        if stop_reason == "error" {
            // A failed attempt is retried or discarded, never committed: retract
            // whatever the live deltas already pushed into the transcript.
            if self.text_streamed > 0 {
                out.push(StreamItem::Rollback {
                    text_bytes: self.text_streamed,
                });
            }
            self.text_blocks.clear();
            self.text_streamed = 0;
            let err = str_at(message, "errorMessage");
            if !err.is_empty() {
                out.push(StreamItem::Log(format!("模型错误：{err}\n")));
            }
            return;
        }
        let mut full_text = String::new();
        match message.get("content") {
            Some(Value::String(text)) => full_text.push_str(text),
            Some(Value::Array(blocks)) => {
                for block in blocks {
                    if str_at(block, "type") == "text" {
                        full_text.push_str(str_at(block, "text"));
                    }
                }
            }
            _ => {}
        }
        self.reconcile_text(&full_text, out);
    }

    /// 分派一条 Pi JSONL 事件。
    /// Dispatches one Pi JSONL event.
    fn handle(&mut self, value: &Value, out: &mut Vec<StreamItem>) {
        match str_at(value, "type") {
            "message_start" => {
                let role = value
                    .get("message")
                    .map(|message| str_at(message, "role"))
                    .unwrap_or("");
                if role.is_empty() || role == "assistant" {
                    self.begin_assistant(out);
                }
            }
            "message_update" => self.handle_update(value, out),
            "message_end" => self.handle_message_end(value, out),
            "extension_error" => {
                let err = str_at(value, "error");
                out.push(StreamItem::Log(format!("扩展错误：{err}\n")));
            }
            _ => {}
        }
    }
}

// ---------- Decoder ----------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Unknown,
    Json,
    Plain,
}

/// Push-based decoder: feed it cleaned stdout chunks, collect display items.
/// Decoder for Gemini CLI `--output-format stream-json`: NDJSON with
/// `init` / `message` / `tool_use` / `tool_result` / `error` / `result` events.
#[derive(Default)]
struct GeminiParser {
    visible_text: String,
    pending_text: String,
}

impl GeminiParser {
    /// 输出一段 Gemini 文本。
    /// Emits a Gemini text chunk.
    fn emit_text(&mut self, text: &str, out: &mut Vec<StreamItem>) {
        if text.is_empty() {
            return;
        }
        out.push(StreamItem::Text(text.to_string()));
        self.visible_text.push_str(text);
    }

    /// 开始一个新的 Gemini 文本块。
    /// Starts a new Gemini text block.
    fn new_block(&mut self, out: &mut Vec<StreamItem>) {
        if !self.visible_text.is_empty() && !self.visible_text.ends_with('\n') {
            out.push(StreamItem::Text("\n".to_string()));
            self.visible_text.push('\n');
        }
    }

    /// 处理一条 Gemini 消息事件。
    /// Handles a Gemini message event.
    fn handle_message(&mut self, value: &Value, out: &mut Vec<StreamItem>) {
        if str_at(value, "role") != "assistant" {
            return;
        }
        let content = match value.get("content") {
            Some(Value::String(text)) => text.clone(),
            Some(other) => content_text(other),
            None => String::new(),
        };
        if content.is_empty() {
            return;
        }
        let delta = value.get("delta").and_then(Value::as_bool).unwrap_or(false);
        if delta {
            if self.pending_text.is_empty() {
                self.new_block(out);
            }
            self.emit_text(&content, out);
            self.pending_text.push_str(&content);
        } else if content != self.pending_text {
            if let Some(suffix) = content.strip_prefix(&self.pending_text) {
                if !suffix.is_empty() {
                    self.emit_text(
                        "
", out,
                    );
                    self.emit_text(suffix, out);
                }
            } else {
                if self.pending_text.is_empty() {
                    self.new_block(out);
                }
                self.emit_text(&content, out);
            }
            self.pending_text.clear();
        } else {
            self.pending_text.clear();
        }
    }

    /// 分派一条 Gemini JSONL 事件。
    /// Dispatches one Gemini JSONL event.
    fn handle(&mut self, value: &Value, out: &mut Vec<StreamItem>) {
        match str_at(value, "type") {
            "message" => self.handle_message(value, out),
            "error" => {
                let message = match str_at(value, "message") {
                    "" => content_text(value),
                    other => other.to_string(),
                };
                if !message.trim().is_empty() {
                    out.push(StreamItem::Log(format!("{}\n", message.trim())));
                }
            }
            "result" => {
                let status = str_at(value, "status");
                if self.visible_text.is_empty()
                    && let Some(result) = value.get("result").and_then(Value::as_str)
                    && !result.trim().is_empty()
                {
                    self.emit_text(result, out);
                }
                if !status.is_empty() && status != "success" && status != "completed" {
                    let err = value
                        .get("error")
                        .map(content_text)
                        .unwrap_or_else(|| status.to_string());
                    out.push(StreamItem::Log(format!("执行结束：{err}\n")));
                }
                self.pending_text.clear();
            }
            _ => {}
        }
    }
}

pub struct StreamDecoder {
    format: StreamFormat,
    mode: Mode,
    pending: String,
    skip_line: bool,
    skipped_bytes: usize,
    pi: PiParser,
    gemini: GeminiParser,
}

impl StreamDecoder {
    /// 为指定流格式创建流解码器。
    /// Creates a stream decoder for the given format.
    pub fn new(format: StreamFormat) -> Self {
        StreamDecoder {
            format,
            mode: if matches!(format, StreamFormat::Plain | StreamFormat::Lac) {
                Mode::Plain
            } else {
                Mode::Unknown
            },
            pending: String::new(),
            skip_line: false,
            skipped_bytes: 0,
            pi: PiParser::default(),
            gemini: GeminiParser::default(),
        }
    }

    /// 喂入一段文本块并追加解码出的流条目。
    /// Feeds a text chunk and appends decoded stream items.
    pub fn push(&mut self, chunk: &str, out: &mut Vec<StreamItem>) {
        if chunk.is_empty() {
            return;
        }
        if self.mode == Mode::Plain {
            if self.format == StreamFormat::Lac {
                self.push_lac_plain(chunk, out);
                return;
            }
            // Flush any partial line left from the transition out of JSON
            // detection first, then pass the rest straight through.
            if !self.pending.is_empty() {
                let pending = std::mem::take(&mut self.pending);
                out.push(StreamItem::Text(pending));
            }
            out.push(StreamItem::Text(chunk.to_string()));
            return;
        }
        // Plain output does not wait for a newline: the first visible character
        // already tells us this is not a JSON object.
        if self.mode == Mode::Unknown
            && self.pending.is_empty()
            && !self.skip_line
            && let Some(first) = chunk.chars().find(|ch| !ch.is_whitespace())
            && first != '{'
        {
            self.mode = Mode::Plain;
            out.push(StreamItem::Text(chunk.to_string()));
            return;
        }
        let mut rest = chunk;
        while let Some(pos) = rest.find('\n') {
            let (head, tail) = rest.split_at(pos);
            self.append_part(head, true, out);
            rest = &tail[1..];
            if rest.is_empty() {
                return;
            }
        }
        self.append_part(rest, false, out);
    }

    /// lac 的 inline 模式是纯文本输出，但结尾会附带一行用量统计；完整行立即转发，
    /// 只对「可能是统计行前缀」的行尾暂存，其余内容照常流式输出。
    /// lac's inline mode is plain text with a trailing stats line: complete lines are forwarded
    /// at once and only a trailing fragment that could still grow into the stats line is held back.
    fn push_lac_plain(&mut self, chunk: &str, out: &mut Vec<StreamItem>) {
        self.pending.push_str(chunk);
        while let Some(pos) = self.pending.find('\n') {
            let line: String = self.pending.drain(..=pos).collect();
            if !is_lac_stats_line(line.trim_end_matches(['\r', '\n'])) {
                out.push(StreamItem::Text(line));
            }
        }
        if !self.pending.is_empty() && !lac_stats_prefix(&self.pending) {
            let rest = std::mem::take(&mut self.pending);
            out.push(StreamItem::Text(rest));
        }
    }

    /// 输出一条日志类流事件。
    /// Emits one log stream item.
    fn emit_log(&self, text: String, out: &mut Vec<StreamItem>) {
        out.push(StreamItem::Log(text));
    }

    /// 追加一段原始输入片段；超过行长上限时跳过该行并输出提示日志，片段完整时送入 `process_line`。
    /// Appends a raw input part; lines over the byte cap are skipped with a notice, and complete parts are passed to `process_line`.
    fn append_part(&mut self, part: &str, complete: bool, out: &mut Vec<StreamItem>) {
        if self.skip_line {
            self.skipped_bytes += part.len() + usize::from(complete);
            if complete {
                let bytes = std::mem::take(&mut self.skipped_bytes);
                self.skip_line = false;
                self.emit_log(format!("（跳过超长的输出行：{bytes} 字节）\n"), out);
            }
            return;
        }
        if self.pending.len() + part.len() > MAX_LINE_BYTES {
            let total = self.pending.len() + part.len() + usize::from(complete);
            self.pending.clear();
            if complete {
                self.emit_log(format!("（跳过超长的输出行：{total} 字节）\n"), out);
            } else {
                self.skipped_bytes = total;
                self.skip_line = true;
            }
            return;
        }
        self.pending.push_str(part);
        if complete {
            let line = std::mem::take(&mut self.pending);
            let line = line.trim_end_matches('\r').to_string();
            self.process_line(&line, true, out);
        }
    }

    /// 处理一行输入（空行忽略），按当前格式解析或作为纯文本输出。
    /// Processes one input line: blank lines are dropped, otherwise it is parsed or emitted as plain text.
    fn process_line(&mut self, line: &str, had_newline: bool, out: &mut Vec<StreamItem>) {
        if line.trim().is_empty() {
            return;
        }
        match self.mode {
            Mode::Plain => {
                let mut text = line.to_string();
                if had_newline {
                    text.push('\n');
                }
                out.push(StreamItem::Text(text));
            }
            Mode::Unknown => match parse_object(line) {
                Some(value) => {
                    self.mode = Mode::Json;
                    self.dispatch(&value, out);
                }
                None => {
                    self.mode = Mode::Plain;
                    let mut text = line.to_string();
                    if had_newline {
                        text.push('\n');
                    }
                    out.push(StreamItem::Text(text));
                }
            },
            Mode::Json => match parse_object(line) {
                Some(value) => self.dispatch(&value, out),
                None => self.emit_log(format!("{line}\n"), out),
            },
        }
    }

    /// 把一条已解析的 JSON 值分派给当前格式对应的解析器。
    /// Dispatches one parsed JSON value to the parser for the active format.
    fn dispatch(&mut self, value: &Value, out: &mut Vec<StreamItem>) {
        match self.format {
            StreamFormat::Pi => self.pi.handle(value, out),
            StreamFormat::Gemini => self.gemini.handle(value, out),
            StreamFormat::Plain | StreamFormat::Lac => {}
        }
    }

    /// 在 EOF 时冲刷末尾没有换行的记录（只需调用一次）。
    /// Flush a trailing record without a newline; call once at EOF.
    pub fn finish(&mut self, out: &mut Vec<StreamItem>) {
        if self.skip_line {
            let bytes = std::mem::take(&mut self.skipped_bytes);
            self.skip_line = false;
            self.emit_log(format!("（跳过超长的输出行：{bytes} 字节）\n"), out);
        }
        let pending = std::mem::take(&mut self.pending);
        if !pending.is_empty() {
            if self.format == StreamFormat::Lac
                && is_lac_stats_line(pending.trim_end_matches(['\r', '\n']))
            {
                return;
            }
            let line = pending.trim_end_matches('\r').to_string();
            self.process_line(&line, false, out);
        }
    }
}

/// lac inline 结束时的统计行（去 ANSI 后）形如 `[1 轮 · 0 次工具调用 · 1884 tokens]`，
/// 新版可能追加 ` · 缓存命中 A/B`、` · 已中断`、` · 达到轮次上限` 等后缀。
/// lac's trailing inline stats line, optionally with cache-hit / interrupted / limit-reached suffixes.
fn is_lac_stats_line(line: &str) -> bool {
    let trimmed = line.trim();
    if !trimmed.starts_with('[') || !trimmed.ends_with(']') {
        return false;
    }
    let Some(rest) = lac_stats_head(&trimmed[1..]) else {
        return false;
    };
    // `rest` starts right after the ` tokens` head and still includes the closing `]`.
    rest == "]" || (rest.starts_with(" · ") && rest.ends_with(']'))
}

/// 匹配 `N 轮 · N 次工具调用 · N tokens` 固定头部；完整匹配时返回头部之后的文本。
/// Matches the fixed `N 轮 · N 次工具调用 · N tokens` head; returns the remaining text on a full match.
fn lac_stats_head(text: &str) -> Option<&str> {
    let mut rest = text;
    for sep in [" 轮 · ", " 次工具调用 · ", " tokens"] {
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if digits == 0 {
            return None;
        }
        rest = &rest[digits..];
        let after = rest.strip_prefix(sep)?;
        rest = after;
    }
    Some(rest)
}

/// 判断文本是否仍可能是上述统计行的前缀（用于决定暂存还是立即转发）。
/// Whether the text could still be a prefix of the stats line (used to hold back or flush).
fn lac_stats_prefix(text: &str) -> bool {
    if text.is_empty() {
        return true;
    }
    let Some(mut rest) = text.strip_prefix('[') else {
        return false;
    };
    for sep in [" 轮 · ", " 次工具调用 · ", " tokens"] {
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if digits == 0 {
            // Still waiting for the round/call/token digits: only an empty remainder can grow into them.
            return rest.is_empty();
        }
        rest = &rest[digits..];
        if let Some(after) = rest.strip_prefix(sep) {
            rest = after;
        } else {
            return sep.starts_with(rest);
        }
    }
    // Text after ` tokens`: `]` or a ` · ...` suffix could still complete a stats line.
    rest.is_empty() || rest == "]" || " · ".starts_with(rest) || rest.starts_with(" · ")
}

/// 过滤 lac inline 在 stdout 非 TTY 时写到 stderr 的侧栏输出（思考、工具轨迹、提示与统计行），
/// 只保留真正的错误信息，避免每条成功回复下都出现 stderr 卡片。
/// Filters lac's inline side-band stderr (thinking, tool trace, notices, stats) and keeps only real errors.
#[derive(Default)]
pub struct LacStderrFilter {
    pending: String,
    in_thinking: bool,
    in_tool: bool,
}

impl LacStderrFilter {
    /// 追加一段 stderr 文本，返回可转发的真实错误文本（未完成行暂存到下一次）。
    /// Appends stderr text and returns the real error text to forward (incomplete lines are buffered).
    pub fn push(&mut self, text: &str) -> String {
        if text.is_empty() {
            return String::new();
        }
        self.pending.push_str(text);
        let mut out = String::new();
        while let Some(pos) = self.pending.find('\n') {
            let line: String = self.pending.drain(..=pos).collect();
            let content = line.trim_end_matches(['\r', '\n']);
            if self.keep_line(content) {
                out.push_str(&line);
            }
        }
        out
    }

    /// 流结束时处理末尾未换行的残留行。
    /// Processes the trailing unterminated line at end of stream.
    pub fn finish(&mut self) -> String {
        let pending = std::mem::take(&mut self.pending);
        if pending.is_empty() {
            return String::new();
        }
        let content = pending.trim_end_matches(['\r', '\n']);
        if self.keep_line(content) {
            pending
        } else {
            String::new()
        }
    }

    /// 判断一行 stderr 是否应保留（维护思考块 / 工具块状态）。
    /// Whether a stderr line should be kept, tracking the thinking and tool-trace blocks.
    fn keep_line(&mut self, line: &str) -> bool {
        let trimmed = line.trim_end_matches('\r');
        let is_thinking = trimmed.starts_with("✎ 思考:");
        let is_tool = trimmed.starts_with("⏺ ");
        let is_notice = trimmed.starts_with("• ");
        let is_stats = is_lac_stats_line(trimmed);
        let is_error = trimmed.starts_with("错误:")
            || trimmed.starts_with("Error:")
            || trimmed.starts_with("thread '")
            || trimmed.contains("panicked at");
        if is_thinking {
            self.in_thinking = true;
            self.in_tool = false;
            return false;
        }
        if self.in_thinking {
            if is_tool || is_notice || is_stats || is_error {
                self.in_thinking = false;
            } else {
                return false;
            }
        }
        if is_tool {
            self.in_tool = true;
            return false;
        }
        if self.in_tool {
            if trimmed.starts_with("  ") || trimmed.trim().is_empty() {
                return false;
            }
            self.in_tool = false;
        }
        !(is_notice || is_stats)
    }
}

/// 解析一行 JSON 对象，非对象时返回 `None`。
/// Parses one JSON object line, returning `None` when it is not a JSON object.
fn parse_object(line: &str) -> Option<Value> {
    let value: Value = serde_json::from_str(line).ok()?;
    match &value {
        Value::Object(map) if map.get("type").and_then(Value::as_str).is_some() => Some(value),
        _ => None,
    }
}
