//! Incremental decoders for the CLIs' structured stdout streams.
//!
//! Pi (`--mode json`), DSH (`--json`), Qoder (`--output-format stream-json`) and
//! Gemini/Qwen/Claude-style CLI streams all emit newline-delimited JSON on stdout. Each decoder turns that stream
//! into a small set of display events: answer text, reasoning, tool activity
//! and phase labels. When stdout does not start with a JSON object the decoder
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
    Pi,
    Dsh,
    Qoder,
    Gemini,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityKind {
    Tool,
    Notice,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityStatus {
    Running,
    Done,
    Failed,
}

/// One tool call or notice shown in the thinking-process panel. `id` lets a
/// later update replace the matching entry in place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Activity {
    pub id: String,
    pub kind: ActivityKind,
    pub title: String,
    pub detail: String,
    pub status: ActivityStatus,
}

impl Activity {
    /// 构造一条工具调用活动条目。
    /// Creates a tool activity entry.
    fn tool(id: String, name: &str, detail: String, status: ActivityStatus) -> Self {
        Activity {
            id,
            kind: ActivityKind::Tool,
            title: format!("工具 · {name}"),
            detail,
            status,
        }
    }

    /// 构造一条提示类活动条目。
    /// Creates a notice activity entry.
    fn notice(id: &str, title: &str, detail: String, status: ActivityStatus) -> Self {
        Activity {
            id: id.to_string(),
            kind: ActivityKind::Notice,
            title: title.to_string(),
            detail,
            status,
        }
    }

    /// 构造一条错误活动条目。
    /// Creates an error activity entry.
    fn error(id: String, title: &str, detail: String) -> Self {
        Activity {
            id,
            kind: ActivityKind::Error,
            title: title.to_string(),
            detail,
            status: ActivityStatus::Failed,
        }
    }
}

/// A decoded piece of one structured stdout stream.
#[derive(Clone, Debug, PartialEq)]
pub enum StreamItem {
    /// Answer text shown in the chat transcript.
    Text(String),
    /// Reasoning text appended to the current thought entry.
    Thinking(String),
    /// Remove the most recent streamed bytes of the answer / thought; used when
    /// an attempt is retried or a completed message replaces streamed deltas.
    Rollback {
        text_bytes: usize,
        thinking_bytes: usize,
    },
    /// Short label of what the model or CLI is doing right now.
    Phase(String),
    /// Tool call or notice in the thinking-process panel.
    Activity(Activity),
    /// Diagnostic line that belongs in the stderr log, not the answer.
    Log(String),
}

/// 折叠空白并截断到 `max_chars` 字符，截断时追加省略号。
/// Collapse whitespace and clip to `max_chars` characters, appending `…` when cut.
pub fn summarize(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    let mut pending_space = false;
    let mut truncated = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !out.is_empty() {
                pending_space = true;
            }
            continue;
        }
        if pending_space {
            if count + 1 >= max_chars {
                truncated = true;
                break;
            }
            out.push(' ');
            count += 1;
            pending_space = false;
        }
        if count >= max_chars {
            truncated = true;
            break;
        }
        out.push(ch);
        count += 1;
    }
    if truncated {
        out.push('…');
    }
    out
}

/// 读取 JSON 对象中的字符串字段，缺失时返回空串。
/// Reads a string field from a JSON object, or an empty string.
fn str_at<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

/// 把任意 JSON 值概括为一行有界文本。
/// Summarises any JSON value into one bounded line of text.
fn value_summary(value: &Value, max_chars: usize) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => summarize(text, max_chars),
        other => summarize(&serde_json::to_string(other).unwrap_or_default(), max_chars),
    }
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

/// 为已提交但缺少换行的推理块补一个换行。
/// Add a newline to a committed reasoning block that lacks one.
fn format_block(text: &str) -> String {
    if text.is_empty() || text.ends_with('\n') {
        text.to_string()
    } else {
        format!("{text}\n")
    }
}

/// 规范化工具调用详情（去空白、限制单行长度）。
/// Normalises a tool detail string (trimmed and bounded to one line).
fn tool_detail(detail: String) -> String {
    if detail.is_empty() {
        "（无参数）".to_string()
    } else {
        detail
    }
}

/// 规范化工具结果详情，并标记失败结果。
/// Normalises a tool result detail and marks failed results.
fn result_detail(text: &str, failed: bool) -> String {
    let summary = summarize(text, 160);
    if summary.is_empty() {
        if failed {
            "（工具出错，无输出）".to_string()
        } else {
            "（无输出）".to_string()
        }
    } else {
        summary
    }
}

/// 追加最终答复文本，同时避免重复已从提交事件显示过的内容。
/// Append the terminal answer text without duplicating content already shown from committed events.
fn emit_final_text(visible: &mut String, text: &str, out: &mut Vec<StreamItem>) {
    if text.is_empty() {
        return;
    }
    if *visible == text {
        return;
    }
    if !visible.is_empty() {
        if let Some(suffix) = text.strip_prefix(visible.as_str()) {
            if !suffix.is_empty() {
                out.push(StreamItem::Text(suffix.to_string()));
                visible.push_str(suffix);
            }
            return;
        }
        if visible.ends_with(text) {
            return;
        }
    }
    if !visible.is_empty() && !visible.ends_with('\n') && !text.starts_with('\n') {
        out.push(StreamItem::Text("\n".to_string()));
        visible.push('\n');
    }
    out.push(StreamItem::Text(text.to_string()));
    visible.push_str(text);
}

// ---------- Pi (`--mode json`) ----------

#[derive(Default)]
struct PiParser {
    open_assistant: bool,
    text_blocks: BTreeMap<u64, String>,
    thinking_blocks: BTreeMap<u64, String>,
    /// Bytes of answer text emitted for the current assistant message.
    text_streamed: usize,
    /// Bytes of reasoning emitted for the current assistant message.
    thinking_streamed: usize,
    error_seq: usize,
}

/// 从 Pi 工具事件中取出工具调用 ID。
/// Extracts a tool call id from a Pi tool event.
fn pi_tool_id(value: &Value) -> String {
    let id = str_at(value, "toolCallId");
    if !id.is_empty() {
        return id.to_string();
    }
    let name = str_at(value, "toolName");
    format!("tool-{}", if name.is_empty() { "tool" } else { name })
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
    /// 开始新一轮助手回合，重置已显示的答复与思考状态。
    /// Starts a new assistant turn, resetting the shown answer / thinking.
    fn begin_assistant(&mut self, out: &mut Vec<StreamItem>) {
        if self.open_assistant && (self.text_streamed > 0 || self.thinking_streamed > 0) {
            out.push(StreamItem::Rollback {
                text_bytes: self.text_streamed,
                thinking_bytes: self.thinking_streamed,
            });
        }
        self.open_assistant = true;
        self.text_blocks.clear();
        self.thinking_blocks.clear();
        self.text_streamed = 0;
        self.thinking_streamed = 0;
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
                    thinking_bytes: 0,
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

    /// 用完整文本快照校正已流式输出的思考内容。
    /// Reconciles streamed reasoning text against a full snapshot.
    fn reconcile_thinking(&mut self, full: &str, out: &mut Vec<StreamItem>) {
        let current = concat_blocks(&self.thinking_blocks);
        if full == current {
            return;
        }
        if let Some(suffix) = full.strip_prefix(&current) {
            if !suffix.is_empty() {
                self.thinking_streamed += suffix.len();
                out.push(StreamItem::Thinking(suffix.to_string()));
            }
        } else {
            if self.thinking_streamed > 0 {
                out.push(StreamItem::Rollback {
                    text_bytes: 0,
                    thinking_bytes: self.thinking_streamed,
                });
            }
            if !full.is_empty() {
                out.push(StreamItem::Thinking(format_block(full)));
            }
            self.thinking_streamed = full.len();
        }
        self.thinking_blocks.clear();
        self.thinking_blocks.insert(0, full.to_string());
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
            "text_start" => out.push(StreamItem::Phase("正在生成回复…".to_string())),
            "text_delta" => {
                let delta = str_at(event, "delta");
                if !delta.is_empty() {
                    self.text_blocks.entry(index).or_default().push_str(delta);
                    self.text_streamed += delta.len();
                    out.push(StreamItem::Text(delta.to_string()));
                    out.push(StreamItem::Phase("正在生成回复…".to_string()));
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
            "thinking_start" => out.push(StreamItem::Phase("思考中…".to_string())),
            "thinking_delta" => {
                let delta = str_at(event, "delta");
                if !delta.is_empty() {
                    self.thinking_blocks
                        .entry(index)
                        .or_default()
                        .push_str(delta);
                    self.thinking_streamed += delta.len();
                    out.push(StreamItem::Thinking(delta.to_string()));
                    out.push(StreamItem::Phase("思考中…".to_string()));
                }
            }
            "thinking_end" => {
                let content = str_at(event, "content");
                let old = self
                    .thinking_blocks
                    .get(&index)
                    .cloned()
                    .unwrap_or_default();
                if content == old {
                    return;
                }
                if let Some(suffix) = content.strip_prefix(&old) {
                    self.thinking_blocks.insert(index, content.to_string());
                    if !suffix.is_empty() {
                        self.thinking_streamed += suffix.len();
                        out.push(StreamItem::Thinking(suffix.to_string()));
                    }
                } else {
                    self.thinking_blocks.insert(index, content.to_string());
                    let full = concat_blocks(&self.thinking_blocks);
                    self.reconcile_thinking(&full, out);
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
            if self.text_streamed > 0 || self.thinking_streamed > 0 {
                out.push(StreamItem::Rollback {
                    text_bytes: self.text_streamed,
                    thinking_bytes: self.thinking_streamed,
                });
            }
            self.text_blocks.clear();
            self.thinking_blocks.clear();
            self.text_streamed = 0;
            self.thinking_streamed = 0;
            self.error_seq += 1;
            let err = str_at(message, "errorMessage");
            let detail = if err.is_empty() {
                "模型返回错误".to_string()
            } else {
                summarize(err, 200)
            };
            out.push(StreamItem::Activity(Activity::error(
                format!("error-{}", self.error_seq),
                "模型错误",
                detail,
            )));
            if !err.is_empty() {
                out.push(StreamItem::Log(format!("模型错误：{err}\n")));
            }
            out.push(StreamItem::Phase("模型出错".to_string()));
            return;
        }
        let mut full_text = String::new();
        let mut full_thinking = String::new();
        match message.get("content") {
            Some(Value::String(text)) => full_text.push_str(text),
            Some(Value::Array(blocks)) => {
                for block in blocks {
                    match str_at(block, "type") {
                        "text" => full_text.push_str(str_at(block, "text")),
                        "thinking" => full_thinking.push_str(str_at(block, "thinking")),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        self.reconcile_thinking(&full_thinking, out);
        self.reconcile_text(&full_text, out);
        if stop_reason == "aborted" {
            out.push(StreamItem::Phase("已中止".to_string()));
        }
    }

    /// 分派一条 Pi JSONL 事件。
    /// Dispatches one Pi JSONL event.
    fn handle(&mut self, value: &Value, out: &mut Vec<StreamItem>) {
        match str_at(value, "type") {
            "agent_start" => out.push(StreamItem::Phase("开始运行…".to_string())),
            "turn_start" => out.push(StreamItem::Phase("模型生成中…".to_string())),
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
            "tool_execution_start" => {
                let name = str_at(value, "toolName");
                let name = if name.is_empty() { "tool" } else { name };
                let detail = value
                    .get("args")
                    .map(|args| value_summary(args, 160))
                    .unwrap_or_default();
                out.push(StreamItem::Activity(Activity::tool(
                    pi_tool_id(value),
                    name,
                    tool_detail(detail),
                    ActivityStatus::Running,
                )));
                out.push(StreamItem::Phase(format!("调用工具 {name}…")));
            }
            "tool_execution_end" => {
                let name = str_at(value, "toolName");
                let name = if name.is_empty() { "tool" } else { name };
                let failed = value
                    .get("isError")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let mut detail = value
                    .get("result")
                    .map(|result| result_detail(&content_text(result), failed))
                    .unwrap_or_else(|| result_detail("", failed));
                if let Some(ms) = value.get("durationMs").and_then(Value::as_u64) {
                    detail.push_str(&format!(" · {:.1}s", ms as f64 / 1000.0));
                }
                out.push(StreamItem::Activity(Activity::tool(
                    pi_tool_id(value),
                    name,
                    detail,
                    if failed {
                        ActivityStatus::Failed
                    } else {
                        ActivityStatus::Done
                    },
                )));
            }
            "auto_retry_start" => {
                let attempt = value.get("attempt").and_then(Value::as_u64).unwrap_or(0);
                let max = value
                    .get("maxAttempts")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let message = str_at(value, "errorMessage");
                out.push(StreamItem::Activity(Activity::notice(
                    "retry",
                    "自动重试",
                    summarize(&format!("第 {attempt}/{max} 次 · {message}"), 180),
                    ActivityStatus::Running,
                )));
                out.push(StreamItem::Phase("等待自动重试…".to_string()));
            }
            "auto_retry_end" => {
                let success = value
                    .get("success")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if success {
                    out.push(StreamItem::Activity(Activity::notice(
                        "retry",
                        "自动重试",
                        "重试成功".to_string(),
                        ActivityStatus::Done,
                    )));
                } else {
                    let err = str_at(value, "finalError");
                    out.push(StreamItem::Activity(Activity::error(
                        "retry".to_string(),
                        "自动重试失败",
                        if err.is_empty() {
                            "重试失败".to_string()
                        } else {
                            summarize(err, 200)
                        },
                    )));
                }
            }
            "compaction_start" => {
                out.push(StreamItem::Activity(Activity::notice(
                    "compaction",
                    "压缩上下文",
                    str_at(value, "reason").to_string(),
                    ActivityStatus::Running,
                )));
                out.push(StreamItem::Phase("压缩上下文中…".to_string()));
            }
            "compaction_end" => {
                if let Some(result) = value.get("result") {
                    let before = result
                        .get("tokensBefore")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    let after = result
                        .get("estimatedTokensAfter")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    out.push(StreamItem::Activity(Activity::notice(
                        "compaction",
                        "上下文已压缩",
                        format!("{before} → {after} tokens"),
                        ActivityStatus::Done,
                    )));
                } else if value
                    .get("aborted")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    out.push(StreamItem::Activity(Activity::notice(
                        "compaction",
                        "压缩上下文",
                        "已取消".to_string(),
                        ActivityStatus::Done,
                    )));
                } else {
                    let err = str_at(value, "errorMessage");
                    out.push(StreamItem::Activity(Activity::error(
                        "compaction".to_string(),
                        "压缩失败",
                        if err.is_empty() {
                            "压缩失败".to_string()
                        } else {
                            summarize(err, 200)
                        },
                    )));
                }
            }
            "agent_end" => {
                if value
                    .get("willRetry")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    out.push(StreamItem::Phase("准备自动重试…".to_string()));
                }
            }
            "agent_settled" => {
                let aborted = value
                    .get("aborted")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                out.push(StreamItem::Phase(
                    if aborted { "已中止" } else { "已完成" }.to_string(),
                ));
            }
            "extension_error" => {
                let err = str_at(value, "error");
                out.push(StreamItem::Log(format!("扩展错误：{err}\n")));
            }
            _ => {}
        }
    }
}

// ---------- DSH (`--json`) ----------

#[derive(Default)]
struct DshParser {
    /// Exact answer text shown so far (committed `text` events plus separators).
    /// The terminal `final.text` repeats or extends it and must not duplicate it.
    visible_text: String,
    error_seq: usize,
    /// Call id → tool name, so a result without a name keeps the call's title.
    tool_names: BTreeMap<String, String>,
}

impl DshParser {
    /// 追加 Dsh 解析器的流式文本。
    /// Appends streamed text for the Dsh parser.
    fn push_text(&mut self, text: &str, out: &mut Vec<StreamItem>) {
        if text.is_empty() {
            return;
        }
        if !self.visible_text.is_empty()
            && !self.visible_text.ends_with('\n')
            && !text.starts_with('\n')
        {
            out.push(StreamItem::Text("\n".to_string()));
            self.visible_text.push('\n');
        }
        out.push(StreamItem::Text(text.to_string()));
        self.visible_text.push_str(text);
    }

    /// 分派一条 Dsh JSONL 事件。
    /// Dispatches one Dsh JSONL event.
    fn handle(&mut self, value: &Value, out: &mut Vec<StreamItem>) {
        match str_at(value, "type") {
            "session" => out.push(StreamItem::Phase("会话已建立".to_string())),
            "status" => {
                let phase = str_at(value, "phase");
                let turn = value.get("turn").and_then(Value::as_u64).unwrap_or(0);
                let step = value.get("step").and_then(Value::as_u64).unwrap_or(0);
                match phase {
                    "turn_start" => out.push(StreamItem::Phase(format!("第 {turn} 轮 · 开始"))),
                    "step_start" => out.push(StreamItem::Phase(format!(
                        "第 {turn} 轮 · 步骤 {step} · 生成中"
                    ))),
                    "step_end" => out.push(StreamItem::Phase(format!(
                        "第 {turn} 轮 · 步骤 {step} · 完成"
                    ))),
                    "turn_end" => {
                        let reason = value.get("reason");
                        let kind = reason.map(|r| str_at(r, "kind")).unwrap_or("");
                        if kind == "error" {
                            self.error_seq += 1;
                            let error = reason.and_then(|r| r.get("error"));
                            let code = error.map(|e| str_at(e, "code")).unwrap_or("");
                            let message = error.map(|e| str_at(e, "message")).unwrap_or("");
                            let detail = summarize(
                                &[code, message]
                                    .iter()
                                    .filter(|part| !part.is_empty())
                                    .cloned()
                                    .collect::<Vec<_>>()
                                    .join(" · "),
                                200,
                            );
                            out.push(StreamItem::Activity(Activity::error(
                                format!("turn-error-{turn}"),
                                "回合出错",
                                if detail.is_empty() {
                                    "运行失败".to_string()
                                } else {
                                    detail
                                },
                            )));
                            out.push(StreamItem::Phase("回合失败".to_string()));
                        } else {
                            out.push(StreamItem::Phase("回合完成".to_string()));
                        }
                    }
                    _ => {}
                }
            }
            "thinking" => {
                let text = str_at(value, "text");
                if !text.is_empty() {
                    out.push(StreamItem::Thinking(format_block(text)));
                }
            }
            "text" => {
                let text = str_at(value, "text");
                self.push_text(text, out);
            }
            "tool_call" => {
                let name = str_at(value, "tool");
                let name = if name.is_empty() { "tool" } else { name };
                let id = str_at(value, "callId");
                let id = if id.is_empty() {
                    format!("tool-{name}")
                } else {
                    id.to_string()
                };
                if self.tool_names.len() > 256 {
                    self.tool_names.pop_first();
                }
                self.tool_names.insert(id.clone(), name.to_string());
                let detail = value
                    .get("input")
                    .map(|input| value_summary(input, 160))
                    .unwrap_or_default();
                out.push(StreamItem::Activity(Activity::tool(
                    id,
                    name,
                    tool_detail(detail),
                    ActivityStatus::Running,
                )));
                out.push(StreamItem::Phase(format!("调用工具 {name}…")));
            }
            "tool_result" => {
                let id = str_at(value, "callId");
                let failed = str_at(value, "status") == "error";
                let mut detail = summarize(str_at(value, "result"), 160);
                if failed {
                    if let Some(err) = value.get("error") {
                        let err_text = summarize(&value_summary(err, 200), 160);
                        if !err_text.is_empty() {
                            detail = err_text;
                        }
                    }
                }
                let id = if id.is_empty() {
                    // No call id to match: keep the result as its own entry.
                    let index = self.tool_names.len() + 1;
                    format!("result-{index}")
                } else {
                    id.to_string()
                };
                let name = self
                    .tool_names
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| "结果".to_string());
                out.push(StreamItem::Activity(Activity::tool(
                    id,
                    &name,
                    result_detail(&detail, failed),
                    if failed {
                        ActivityStatus::Failed
                    } else {
                        ActivityStatus::Done
                    },
                )));
            }
            "error" => {
                self.error_seq += 1;
                let message = str_at(value, "message");
                out.push(StreamItem::Activity(Activity::error(
                    format!("error-{}", self.error_seq),
                    "运行错误",
                    if message.is_empty() {
                        "运行失败".to_string()
                    } else {
                        summarize(message, 200)
                    },
                )));
                if !message.is_empty() {
                    out.push(StreamItem::Log(format!("{message}\n")));
                }
                out.push(StreamItem::Phase("运行失败".to_string()));
            }
            "final" => {
                let text = str_at(value, "text");
                let reason = value.get("reason");
                let kind = reason.map(|r| str_at(r, "kind")).unwrap_or("");
                if !text.is_empty() {
                    emit_final_text(&mut self.visible_text, text, out);
                }
                if kind == "error" && self.error_seq == 0 {
                    self.error_seq += 1;
                    let error = reason.and_then(|r| r.get("error"));
                    let code = error.map(|e| str_at(e, "code")).unwrap_or("");
                    let message = error.map(|e| str_at(e, "message")).unwrap_or("");
                    let detail = summarize(
                        &[code, message]
                            .iter()
                            .filter(|part| !part.is_empty())
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(" · "),
                        200,
                    );
                    out.push(StreamItem::Activity(Activity::error(
                        "error-final".to_string(),
                        "运行失败",
                        if detail.is_empty() {
                            "运行失败".to_string()
                        } else {
                            detail
                        },
                    )));
                    out.push(StreamItem::Phase("运行失败".to_string()));
                } else if kind == "completed" || kind.is_empty() {
                    out.push(StreamItem::Phase("已完成".to_string()));
                }
            }
            _ => {}
        }
    }
}

// ---------- Qoder (`--output-format stream-json`) ----------

/// Defensive decoder for Qoder's stream-json: accepts the Claude-Code-style
/// `system` / `assistant` / `user` / `result` envelope as well as bare
/// `text` / `thinking` / `tool_use` / `tool_result` objects and partial
/// `stream_event` deltas. Qoder's exact schema is not published, so unknown
/// shapes are ignored and `result` provides the final answer fallback.
#[derive(Default)]
struct QoderParser {
    /// Exact answer text shown so far (committed blocks, separators, deltas).
    visible_text: String,
    pending_text: String,
    pending_thinking: String,
    streamed_text: usize,
    streamed_thinking: usize,
    seq: usize,
    tool_names: BTreeMap<String, String>,
}

impl QoderParser {
    /// 记录工具 ID 到名称的映射。
    /// Remembers a tool id to name mapping.
    fn remember_tool(&mut self, id: &str, name: &str) {
        if id.is_empty() {
            return;
        }
        if self.tool_names.len() > 256 {
            self.tool_names.pop_first();
        }
        self.tool_names.insert(id.to_string(), name.to_string());
    }

    /// 追加 Qoder 解析器的流式文本。
    /// Appends streamed text for the Qoder parser.
    fn push_text(&mut self, text: &str, out: &mut Vec<StreamItem>) {
        if text.is_empty() {
            return;
        }
        if !self.visible_text.is_empty()
            && !self.visible_text.ends_with('\n')
            && !text.starts_with('\n')
        {
            out.push(StreamItem::Text("\n".to_string()));
            self.visible_text.push('\n');
        }
        out.push(StreamItem::Text(text.to_string()));
        self.visible_text.push_str(text);
    }

    /// 收回尚未提交的临时输出。
    /// Retracts pending text / thinking that was not committed.
    fn rollback_pending(&mut self, out: &mut Vec<StreamItem>) {
        if self.streamed_text > 0 || self.streamed_thinking > 0 {
            out.push(StreamItem::Rollback {
                text_bytes: self.streamed_text,
                thinking_bytes: self.streamed_thinking,
            });
        }
        self.pending_text.clear();
        self.pending_thinking.clear();
        self.streamed_text = 0;
        self.streamed_thinking = 0;
    }

    /// 用完整文本快照校正已流式输出的答复内容。
    /// Reconciles streamed answer text against a full snapshot.
    fn reconcile_text(&mut self, full: &str, out: &mut Vec<StreamItem>) {
        if full == self.pending_text {
            // Already shown from deltas.
        } else if let Some(suffix) = full.strip_prefix(&self.pending_text) {
            if !suffix.is_empty() {
                out.push(StreamItem::Text(suffix.to_string()));
                self.visible_text.push_str(suffix);
            }
        } else {
            if self.streamed_text > 0 {
                out.push(StreamItem::Rollback {
                    text_bytes: self.streamed_text,
                    thinking_bytes: 0,
                });
                // Retract the streamed pending bytes from the visible tail.
                let mut keep = self.visible_text.len().saturating_sub(self.streamed_text);
                while keep > 0 && !self.visible_text.is_char_boundary(keep) {
                    keep -= 1;
                }
                self.visible_text.truncate(keep);
            }
            // After the rollback the previously committed messages are intact;
            // emit this completed message as a fresh block.
            if !full.is_empty() {
                if !self.visible_text.is_empty()
                    && !self.visible_text.ends_with('\n')
                    && !full.starts_with('\n')
                {
                    out.push(StreamItem::Text("\n".to_string()));
                    self.visible_text.push('\n');
                }
                out.push(StreamItem::Text(full.to_string()));
                self.visible_text.push_str(full);
            }
        }
        self.pending_text = full.to_string();
        self.streamed_text = full.len();
    }

    /// 用完整文本快照校正已流式输出的思考内容。
    /// Reconciles streamed reasoning text against a full snapshot.
    fn reconcile_thinking(&mut self, full: &str, out: &mut Vec<StreamItem>) {
        if full == self.pending_thinking {
            // Already displayed from deltas.
        } else if let Some(suffix) = full.strip_prefix(&self.pending_thinking) {
            if !suffix.is_empty() {
                out.push(StreamItem::Thinking(suffix.to_string()));
                self.streamed_thinking += suffix.len();
            }
        } else {
            if self.streamed_thinking > 0 {
                out.push(StreamItem::Rollback {
                    text_bytes: 0,
                    thinking_bytes: self.streamed_thinking,
                });
            }
            if !full.is_empty() {
                out.push(StreamItem::Thinking(format_block(full)));
            }
            self.streamed_thinking = full.len();
        }
        self.pending_thinking = full.to_string();
    }

    /// 处理一条 Qoder assistant 事件。
    /// Handles a Qoder assistant event.
    fn handle_assistant(&mut self, value: &Value, out: &mut Vec<StreamItem>) {
        let message = value.get("message").unwrap_or(value);
        let mut full_text = String::new();
        let mut full_thinking = String::new();
        let mut tools: Vec<(String, String, String)> = Vec::new();
        match message.get("content") {
            Some(Value::String(text)) => full_text.push_str(text),
            Some(Value::Array(blocks)) => {
                for block in blocks {
                    match str_at(block, "type") {
                        "text" => full_text.push_str(str_at(block, "text")),
                        "thinking" => full_thinking.push_str(str_at(block, "thinking")),
                        "tool_use" => {
                            let input = block.get("input").cloned().unwrap_or(Value::Null);
                            tools.push((
                                str_at(block, "id").to_string(),
                                str_at(block, "name").to_string(),
                                value_summary(&input, 160),
                            ));
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        if self.streamed_text > 0 || !self.pending_text.is_empty() {
            self.reconcile_text(&full_text, out);
        } else if !full_text.is_empty() {
            self.push_text(&full_text, out);
        }
        if self.streamed_thinking > 0 || !self.pending_thinking.is_empty() {
            self.reconcile_thinking(&full_thinking, out);
        } else if !full_thinking.is_empty() {
            out.push(StreamItem::Thinking(format_block(&full_thinking)));
        }
        self.pending_text.clear();
        self.pending_thinking.clear();
        self.streamed_text = 0;
        self.streamed_thinking = 0;
        for (id, name, detail) in tools {
            let name = if name.is_empty() {
                "tool".to_string()
            } else {
                name
            };
            let id = if id.is_empty() {
                self.seq += 1;
                format!("tool-{}", self.seq)
            } else {
                id
            };
            self.remember_tool(&id, &name);
            out.push(StreamItem::Activity(Activity::tool(
                id,
                &name,
                tool_detail(detail),
                ActivityStatus::Running,
            )));
            out.push(StreamItem::Phase(format!("调用工具 {name}…")));
        }
    }

    /// 处理一条 Qoder 工具结果事件。
    /// Handles a Qoder tool-result event.
    fn handle_tool_result(
        &mut self,
        id: &str,
        failed: bool,
        content: &Value,
        out: &mut Vec<StreamItem>,
    ) {
        let mut detail = summarize(&content_text(content), 160);
        if detail.is_empty() {
            detail = if failed {
                "（工具出错，无输出）".to_string()
            } else {
                "（无输出）".to_string()
            };
        }
        let id = if id.is_empty() {
            self.seq += 1;
            format!("result-{}", self.seq)
        } else {
            id.to_string()
        };
        let name = self
            .tool_names
            .get(&id)
            .cloned()
            .unwrap_or_else(|| "结果".to_string());
        out.push(StreamItem::Activity(Activity::tool(
            id,
            &name,
            detail,
            if failed {
                ActivityStatus::Failed
            } else {
                ActivityStatus::Done
            },
        )));
    }

    /// 处理一条 Qoder user 事件。
    /// Handles a Qoder user event.
    fn handle_user(&mut self, value: &Value, out: &mut Vec<StreamItem>) {
        let message = value.get("message").unwrap_or(value);
        let Some(Value::Array(blocks)) = message.get("content") else {
            return;
        };
        for block in blocks {
            if str_at(block, "type") != "tool_result" {
                continue;
            }
            let failed = block
                .get("is_error")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let content = block.get("content").cloned().unwrap_or(Value::Null);
            self.handle_tool_result(str_at(block, "tool_use_id"), failed, &content, out);
        }
    }

    /// 处理一条 Qoder result 事件（最终答复 / 状态）。
    /// Handles a Qoder result event (final answer / status).
    fn handle_result(&mut self, value: &Value, out: &mut Vec<StreamItem>) {
        let subtype = str_at(value, "subtype");
        let failed = value
            .get("is_error")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || subtype.starts_with("error");
        let text = str_at(value, "result");
        if failed {
            self.seq += 1;
            let detail = if text.is_empty() {
                if subtype.is_empty() {
                    "运行失败".to_string()
                } else {
                    subtype.to_string()
                }
            } else {
                summarize(text, 200)
            };
            out.push(StreamItem::Activity(Activity::error(
                format!("error-{}", self.seq),
                "运行失败",
                detail,
            )));
            if !text.is_empty() {
                out.push(StreamItem::Log(format!("{text}\n")));
            }
            out.push(StreamItem::Phase("运行失败".to_string()));
            return;
        }
        if !text.is_empty() {
            emit_final_text(&mut self.visible_text, text, out);
        }
        out.push(StreamItem::Phase("已完成".to_string()));
    }

    /// 分派一条 Qoder JSONL 事件。
    /// Dispatches one Qoder JSONL event.
    fn handle(&mut self, value: &Value, out: &mut Vec<StreamItem>) {
        match str_at(value, "type") {
            "system" => {
                if str_at(value, "subtype") == "init" {
                    let model = str_at(value, "model");
                    out.push(StreamItem::Phase(if model.is_empty() {
                        "会话已初始化".to_string()
                    } else {
                        format!("会话已初始化 · {model}")
                    }));
                }
            }
            "stream_event" => {
                let Some(event) = value.get("event") else {
                    return;
                };
                match str_at(event, "type") {
                    "message_start" => self.rollback_pending(out),
                    "content_block_delta" => {
                        let delta = event.get("delta").cloned().unwrap_or(Value::Null);
                        match str_at(&delta, "type") {
                            "text_delta" => {
                                let text = str_at(&delta, "text");
                                if !text.is_empty() {
                                    if self.pending_text.is_empty()
                                        && !self.visible_text.is_empty()
                                        && !self.visible_text.ends_with('\n')
                                    {
                                        out.push(StreamItem::Text("\n".to_string()));
                                        self.visible_text.push('\n');
                                    }
                                    self.pending_text.push_str(text);
                                    self.streamed_text += text.len();
                                    out.push(StreamItem::Text(text.to_string()));
                                    self.visible_text.push_str(text);
                                    out.push(StreamItem::Phase("正在生成回复…".to_string()));
                                }
                            }
                            "thinking_delta" => {
                                let text = str_at(&delta, "thinking");
                                if !text.is_empty() {
                                    self.pending_thinking.push_str(text);
                                    self.streamed_thinking += text.len();
                                    out.push(StreamItem::Thinking(text.to_string()));
                                    out.push(StreamItem::Phase("思考中…".to_string()));
                                }
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
            "assistant" => self.handle_assistant(value, out),
            "user" => self.handle_user(value, out),
            "result" => self.handle_result(value, out),
            "error" => {
                self.seq += 1;
                let error = value.get("error");
                let message = error
                    .map(|e| str_at(e, "message"))
                    .filter(|m| !m.is_empty())
                    .unwrap_or_else(|| str_at(value, "message"));
                out.push(StreamItem::Activity(Activity::error(
                    format!("error-{}", self.seq),
                    "运行错误",
                    if message.is_empty() {
                        "运行失败".to_string()
                    } else {
                        summarize(message, 200)
                    },
                )));
                if !message.is_empty() {
                    out.push(StreamItem::Log(format!("{message}\n")));
                }
                out.push(StreamItem::Phase("运行失败".to_string()));
            }
            "text" => {
                let text = str_at(value, "text");
                self.push_text(text, out);
            }
            "thinking" => {
                let mut text = str_at(value, "thinking");
                if text.is_empty() {
                    text = str_at(value, "text");
                }
                if !text.is_empty() {
                    out.push(StreamItem::Thinking(format_block(text)));
                }
            }
            "tool_use" => {
                let name = str_at(value, "name");
                let name = if name.is_empty() { "tool" } else { name };
                let mut id = str_at(value, "id").to_string();
                if id.is_empty() {
                    self.seq += 1;
                    id = format!("tool-{}", self.seq);
                }
                self.remember_tool(&id, name);
                let detail = value
                    .get("input")
                    .map(|input| value_summary(input, 160))
                    .unwrap_or_default();
                out.push(StreamItem::Activity(Activity::tool(
                    id,
                    name,
                    tool_detail(detail),
                    ActivityStatus::Running,
                )));
                out.push(StreamItem::Phase(format!("调用工具 {name}…")));
            }
            "tool_result" => {
                let failed = value
                    .get("is_error")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let content = value.get("content").cloned().unwrap_or(Value::Null);
                self.handle_tool_result(str_at(value, "tool_use_id"), failed, &content, out);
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
/// Decoder for Gemini CLI / Qwen Code `--output-format stream-json`: NDJSON with
/// `init` / `message` / `tool_use` / `tool_result` / `error` / `result` events.
#[derive(Default)]
struct GeminiParser {
    visible_text: String,
    pending_text: String,
    tool_names: BTreeMap<String, String>,
    seq: usize,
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
            "tool_use" => {
                let name = match str_at(value, "tool_name") {
                    "" => "tool",
                    other => other,
                };
                let id = match str_at(value, "tool_id") {
                    "" => {
                        self.seq += 1;
                        format!("gemini-tool-{}", self.seq)
                    }
                    other => other.to_string(),
                };
                self.tool_names.insert(id.clone(), name.to_string());
                let params = value.get("parameters").cloned().unwrap_or(Value::Null);
                let detail = summarize(&value_summary(&params, 400), 160);
                out.push(StreamItem::Activity(Activity::tool(
                    id,
                    name,
                    tool_detail(detail),
                    ActivityStatus::Running,
                )));
                out.push(StreamItem::Phase(format!("调用工具 {name}…")));
            }
            "tool_result" => {
                let id = str_at(value, "tool_id").to_string();
                let status = str_at(value, "status");
                let failed = status == "error" || status == "failed";
                let output = value
                    .get("output")
                    .or_else(|| value.get("error"))
                    .cloned()
                    .unwrap_or(Value::Null);
                let text = content_text(&output);
                let mut detail = summarize(&text, 160);
                if detail.is_empty() {
                    detail = if failed {
                        "（工具出错，无输出）".to_string()
                    } else {
                        "（无输出）".to_string()
                    };
                }
                let id = if id.is_empty() {
                    self.seq += 1;
                    format!("gemini-result-{}", self.seq)
                } else {
                    id
                };
                let name = self
                    .tool_names
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| "结果".to_string());
                out.push(StreamItem::Activity(Activity::tool(
                    id,
                    &name,
                    detail,
                    if failed {
                        ActivityStatus::Failed
                    } else {
                        ActivityStatus::Done
                    },
                )));
            }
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
                if self.visible_text.is_empty() {
                    if let Some(result) = value.get("result").and_then(Value::as_str) {
                        if !result.trim().is_empty() {
                            self.emit_text(result, out);
                        }
                    }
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
    dsh: DshParser,
    qoder: QoderParser,
    gemini: GeminiParser,
}

impl StreamDecoder {
    /// 为指定流格式创建流解码器。
    /// Creates a stream decoder for the given format.
    pub fn new(format: StreamFormat) -> Self {
        StreamDecoder {
            format,
            mode: if format == StreamFormat::Plain {
                Mode::Plain
            } else {
                Mode::Unknown
            },
            pending: String::new(),
            skip_line: false,
            skipped_bytes: 0,
            pi: PiParser::default(),
            dsh: DshParser::default(),
            qoder: QoderParser::default(),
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
        if self.mode == Mode::Unknown && self.pending.is_empty() && !self.skip_line {
            if let Some(first) = chunk.chars().find(|ch| !ch.is_whitespace()) {
                if first != '{' {
                    self.mode = Mode::Plain;
                    out.push(StreamItem::Text(chunk.to_string()));
                    return;
                }
            }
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
            StreamFormat::Dsh => self.dsh.handle(value, out),
            StreamFormat::Qoder => self.qoder.handle(value, out),
            StreamFormat::Gemini => self.gemini.handle(value, out),
            StreamFormat::Plain => {}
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
            let line = pending.trim_end_matches('\r').to_string();
            self.process_line(&line, false, out);
        }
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
