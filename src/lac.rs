//! lac 控制中心后端：配置读写、TOML 校验、技能 / 会话 / 日志扫描与自管理命令执行。
//! lac control centre backend: config read/write, TOML validation, skill/session/log scanning and self-management command execution.
//!
//! 所有函数都是只依赖本地文件系统与 `lac` 子进程的纯逻辑，供工作台「lac」标签的界面层调用。
//! Every function is pure logic over the local filesystem and short-lived `lac` subprocesses, called by the workbench's lac tab.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::config::{self, Provider};
use crate::runner;

/// lac 可选的模型 Provider 列表（与 lac `ProviderKind` 一致）。
/// Model providers accepted by lac (matching lac's `ProviderKind`).
pub const PROVIDERS: [&str; 4] = ["openai", "anthropic", "ollama", "magpie"];
/// lac 可选审批策略。
/// Approval modes accepted by lac.
pub const APPROVALS: [&str; 3] = ["auto", "prompt", "strict"];
/// lac 可选日志级别。
/// Log levels accepted by lac.
pub const LOG_LEVELS: [&str; 4] = ["debug", "info", "warn", "error"];
/// lac 内置帮助主题（`lac help <topic>`；首个空串表示总览）。
/// Built-in help topics (`lac help <topic>`; the leading empty string is the overview).
pub const HELP_TOPICS: [&str; 14] = [
    "",
    "tools",
    "keys",
    "slash",
    "config",
    "security",
    "mcp",
    "sessions",
    "skills",
    "logs",
    "install",
    "uninstall",
    "doctor",
    "init",
];
/// lac 内置技能（编译进 lac 二进制，磁盘上没有对应文件）。
/// Built-in skills compiled into the lac binary (no file on disk).
pub const BUILTIN_SKILLS: [(&str, &str, &str); 6] = [
    (
        "commit",
        "检查改动并生成规范的提交信息，必要时执行提交",
        "提交/commit/写提交信息",
    ),
    (
        "review",
        "审查代码变更，按优先级列出真实缺陷与修复建议",
        "审查/review/看看有没有问题",
    ),
    (
        "debug",
        "复现、定位、最小修复并验证缺陷",
        "报错/失败/调试/修复 bug",
    ),
    (
        "test",
        "按项目风格补充测试并运行验证",
        "写测试/补测试/测试覆盖",
    ),
    (
        "plan",
        "多文件或复杂任务的拆解与执行计划",
        "规划/拆解/多步骤任务",
    ),
    (
        "docs",
        "编写或更新 README 与使用文档",
        "写文档/更新文档/README",
    ),
];
/// 读取配置文本的上限（足够覆盖全部配置，避免误读超大文件）。
/// Cap when reading a config file (covers full configs without loading huge files).
pub const CONFIG_MAX_BYTES: u64 = 1_048_576;
/// lac 管理命令默认超时。
/// Default timeout for lac management commands.
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
/// 会话列表/日志列表最多保留的条目数与读取上限。
/// Caps for session/transcript/log parsing.
pub const MAX_TRANSCRIPT_ENTRIES: usize = 200;
/// 单条日志摘要的最大字符数。
/// Maximum characters of one log entry summary.
pub const LOG_SUMMARY_CHARS: usize = 160;

/// lac 全局配置路径：`~/.lac/config/config.toml`。
/// Global lac config path: `~/.lac/config/config.toml`.
pub fn global_config_path(home: &Path) -> PathBuf {
    home.join(".lac/config/config.toml")
}

/// lac 会话目录：`~/.lac/sessions`。
/// lac sessions directory: `~/.lac/sessions`.
pub fn sessions_dir(home: &Path) -> PathBuf {
    home.join(".lac/sessions")
}

/// lac 全局技能目录：`~/.lac/config/skills`。
/// lac global skills directory: `~/.lac/config/skills`.
pub fn global_skills_dir(home: &Path) -> PathBuf {
    home.join(".lac/config/skills")
}

/// 项目级 lac 配置路径：`<workdir>/.lac/config.toml`。
/// Project-level lac config path: `<workdir>/.lac/config.toml`.
pub fn project_config_path(workdir: &Path) -> PathBuf {
    workdir.join(".lac/config.toml")
}

/// 检测 lac 可执行文件位置（复用 runner 的解析规则）。
/// Detects the lac executable (reusing the runner's resolution rules).
pub fn detect(command: &str) -> runner::CliDetection {
    runner::detect(Provider::Lac, command)
}

/// 解析上下文窗口文本（`128k` / `1m` / `128000`，支持下划线分隔）。
/// Parses a context-window text (`128k` / `1m` / `128000`, underscores allowed).
pub fn parse_context_window(input: &str) -> Option<u64> {
    let s = input.trim().to_ascii_lowercase().replace('_', "");
    if s.is_empty() {
        return None;
    }
    let (digits, multiplier) = if let Some(prefix) = s.strip_suffix('m') {
        (prefix, 1_000_000u64)
    } else if let Some(prefix) = s.strip_suffix('k') {
        (prefix, 1_000u64)
    } else {
        (s.as_str(), 1u64)
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let base: u64 = digits.parse().ok()?;
    let value = base.checked_mul(multiplier)?;
    (value > 0).then_some(value)
}

/// lac 全局配置的可编辑草稿（字段与 `~/.lac/config/config.toml` 的常用键对应）。
/// Editable draft of the global lac config (fields mirror common keys in `~/.lac/config/config.toml`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LacSettings {
    pub provider: String,
    pub model: String,
    pub base_url: String,
    pub api_key: String,
    pub context_window: String,
    pub max_turns: String,
    pub approval: String,
    pub max_output_tokens: String,
    pub temperature: String,
    pub workspace_only: bool,
    pub allowed_commands: Vec<String>,
    pub system_prompt: String,
    pub skills_enabled: bool,
    pub log_enabled: bool,
    pub log_level: String,
    pub log_dir: String,
    pub compact_enabled: bool,
    pub compact_soft_ratio: String,
    pub compact_hard_ratio: String,
    pub compact_keep_ratio: String,
}

impl Default for LacSettings {
    /// 返回与 lac 默认配置一致的草稿。
    /// Returns a draft matching lac's own defaults.
    fn default() -> Self {
        Self {
            provider: config::LAC_DEFAULT_PROVIDER.to_string(),
            model: String::new(),
            base_url: String::new(),
            api_key: String::new(),
            context_window: String::new(),
            max_turns: config::LAC_DEFAULT_MAX_TURNS.to_string(),
            approval: config::LAC_DEFAULT_APPROVAL.to_string(),
            max_output_tokens: "8192".to_string(),
            temperature: String::new(),
            workspace_only: true,
            allowed_commands: Vec::new(),
            system_prompt: String::new(),
            skills_enabled: true,
            log_enabled: true,
            log_level: "info".to_string(),
            log_dir: String::new(),
            compact_enabled: true,
            compact_soft_ratio: "0.65".to_string(),
            compact_hard_ratio: "0.8".to_string(),
            compact_keep_ratio: "0.5".to_string(),
        }
    }
}

/// 从配置文本解析可编辑草稿（缺失或非法的键回退到默认值）。
/// Parses the editable draft from config text (missing or invalid keys fall back to defaults).
pub fn parse_settings(text: &str) -> LacSettings {
    let mut s = LacSettings::default();
    if let Some(v) = config::parse_toml_root_string(text, "provider") {
        let p = v.trim().to_ascii_lowercase();
        if PROVIDERS.contains(&p.as_str()) {
            s.provider = p;
        }
    }
    if let Some(v) = config::parse_toml_root_string(text, "model") {
        s.model = v.trim().to_string();
    }
    if let Some(v) = config::parse_toml_root_string(text, "base_url") {
        s.base_url = v.trim().to_string();
    }
    if let Some(v) = config::parse_toml_root_string(text, "api_key") {
        s.api_key = v.trim().to_string();
    }
    if let Some(raw) = config::parse_toml_root_raw(text, "context_window") {
        let raw = raw.trim();
        if !raw.is_empty() {
            s.context_window = raw.to_string();
        }
    }
    if let Some(raw) = config::parse_toml_root_raw(text, "max_turns")
        && let Ok(n) = raw.trim().parse::<u32>()
        && n > 0
    {
        s.max_turns = n.to_string();
    }
    if let Some(v) = config::parse_toml_root_string(text, "approval") {
        let a = v.trim().to_ascii_lowercase();
        if APPROVALS.contains(&a.as_str()) {
            s.approval = a;
        }
    }
    if let Some(raw) = config::parse_toml_root_raw(text, "max_output_tokens")
        && let Ok(n) = raw.trim().parse::<u32>()
        && n > 0
    {
        s.max_output_tokens = n.to_string();
    }
    if let Some(raw) = config::parse_toml_root_raw(text, "temperature") {
        let raw = raw.trim();
        if raw.parse::<f32>().is_ok() {
            s.temperature = raw.to_string();
        }
    }
    if let Some(v) = parse_bool_text(text, "workspace_only") {
        s.workspace_only = v;
    }
    if let Some(raw) = config::parse_toml_root_raw(text, "allowed_commands") {
        s.allowed_commands = parse_toml_string_array(&raw);
    }
    if let Some(v) = config::parse_toml_root_string(text, "system_prompt") {
        s.system_prompt = v.trim().to_string();
    }
    if let Some(v) = parse_bool_text(text, "skills_enabled") {
        s.skills_enabled = v;
    }
    if let Some(v) = parse_bool_text(text, "log_enabled") {
        s.log_enabled = v;
    }
    if let Some(v) = config::parse_toml_root_string(text, "log_level") {
        let l = v.trim().to_ascii_lowercase();
        if LOG_LEVELS.contains(&l.as_str()) {
            s.log_level = l;
        }
    }
    if let Some(v) = config::parse_toml_root_string(text, "log_dir") {
        s.log_dir = v.trim().to_string();
    }
    if let Some(v) = parse_bool_section_text(text, "compact", "enabled") {
        s.compact_enabled = v;
    }
    if let Some(raw) = parse_toml_section_raw(text, "compact", "soft_ratio")
        && raw.trim().parse::<f64>().is_ok()
    {
        s.compact_soft_ratio = raw.trim().to_string();
    }
    if let Some(raw) = parse_toml_section_raw(text, "compact", "hard_ratio")
        && raw.trim().parse::<f64>().is_ok()
    {
        s.compact_hard_ratio = raw.trim().to_string();
    }
    if let Some(raw) = parse_toml_section_raw(text, "compact", "keep_ratio")
        && raw.trim().parse::<f64>().is_ok()
    {
        s.compact_keep_ratio = raw.trim().to_string();
    }
    s
}

/// 读取全局配置中的 `skill_dirs` 自定义技能目录列表。
/// Reads the `skill_dirs` custom skill directories from the global config.
pub fn skill_dirs_from_config(text: &str) -> Vec<String> {
    config::parse_toml_root_raw(text, "skill_dirs")
        .map(|raw| parse_toml_string_array(&raw))
        .unwrap_or_default()
}

/// 读取根级布尔键；缺失或非布尔返回 None。
/// Reads a root-level boolean key; returns None when missing or not a boolean.
fn parse_bool_text(text: &str, key: &str) -> Option<bool> {
    match config::parse_toml_root_raw(text, key)?.trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// 读取某个 section 下的布尔键；缺失或非布尔返回 None。
/// Reads a boolean key inside a section; returns None when missing or not a boolean.
fn parse_bool_section_text(text: &str, section: &str, key: &str) -> Option<bool> {
    match parse_toml_section_raw(text, section, key)?.trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// 解析 TOML 单行字符串数组（如 `["cargo test", "git diff"]`）为字符串列表。
/// Parses a single-line TOML string array (such as `["cargo test", "git diff"]`) into a list.
pub fn parse_toml_string_array(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    let inner = trimmed
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or("");
    let mut out = Vec::new();
    let mut chars = inner.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch == '"' {
            let mut literal = String::from("\"");
            chars.next();
            let mut escaped = false;
            for c in chars.by_ref() {
                literal.push(c);
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    break;
                }
            }
            if let Some(value) = config::parse_toml_string(&literal) {
                out.push(value);
            }
        } else if ch == '\'' {
            chars.next();
            let mut value = String::new();
            for c in chars.by_ref() {
                if c == '\'' {
                    break;
                }
                value.push(c);
            }
            out.push(value);
        } else {
            chars.next();
        }
    }
    out
}

/// 读取指定 section 下某个键的原始标量文本（去注释、未解析引号）。
/// Reads the raw scalar text of a key inside a section (comment stripped, quotes unparsed).
pub fn parse_toml_section_raw(text: &str, section: &str, key: &str) -> Option<String> {
    let mut current: Option<String> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            current = section_header_name(line).map(str::to_string);
            continue;
        }
        if current.as_deref() != Some(section) {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        if name.trim() == key {
            return Some(config::strip_toml_comment(value).trim().to_string());
        }
    }
    None
}

/// 返回一行的 section 名（`[compact]` → `Some("compact")`；注释与非表头行返回 None）。
/// Returns the section name of a line (`[compact]` → `Some("compact")`; comments and non-headers → None).
fn section_header_name(line: &str) -> Option<&str> {
    let trimmed = line.trim();
    if trimmed.starts_with('#') {
        return None;
    }
    let rest = trimmed.strip_prefix('[')?;
    if rest.starts_with('[') {
        return None;
    }
    let close = rest.find(']')?;
    let inner = rest[..close].trim();
    (!inner.is_empty()).then_some(inner)
}

/// 转义并引用 TOML 基本字符串。
/// Escapes and quotes a TOML basic string.
fn quote_toml(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// 校验并规范化单行文本字段（拒绝换行与控制字符）。
/// Validates and trims a single-line text field (rejects newlines and control characters).
fn clean_inline(value: &str, label: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.chars().any(char::is_control) {
        return Err(format!("{label}不能包含换行或控制字符"));
    }
    Ok(trimmed.to_string())
}

/// 解析正整数文本并返回规范化后的数字字符串。
/// Parses a positive integer text and returns its canonical digits.
fn parse_positive_number(value: &str, label: &str) -> Result<String, String> {
    let trimmed = value.trim();
    let n: u64 = trimmed
        .parse()
        .map_err(|_| format!("{label}必须是正整数"))?;
    if n == 0 {
        return Err(format!("{label}必须大于 0"));
    }
    Ok(n.to_string())
}

/// 校验 0..=1 的比例文本并原样返回。
/// Validates a 0..=1 ratio text and returns it unchanged.
fn parse_ratio(value: &str, label: &str) -> Result<String, String> {
    let trimmed = value.trim();
    let v: f64 = trimmed
        .parse()
        .map_err(|_| format!("{label}必须是 0 到 1 之间的小数"))?;
    if !v.is_finite() || !(0.0..=1.0).contains(&v) {
        return Err(format!("{label}必须在 0 到 1 之间"));
    }
    Ok(trimmed.to_string())
}

/// 把草稿写回配置文本：只更新相关键并保留其它配置、表与注释；返回校验后的完整文本。
/// Writes the draft back to config text, updating only relevant keys while keeping other settings, tables and comments; returns the validated text.
pub fn apply_settings(text: &str, settings: &LacSettings) -> Result<String, String> {
    let provider = clean_inline(&settings.provider, "Provider")?.to_ascii_lowercase();
    if !PROVIDERS.contains(&provider.as_str()) {
        return Err(format!("Provider 必须是 {}", PROVIDERS.join(" / ")));
    }
    let approval = clean_inline(&settings.approval, "审批策略")?.to_ascii_lowercase();
    if !APPROVALS.contains(&approval.as_str()) {
        return Err(format!("审批策略必须是 {}", APPROVALS.join(" / ")));
    }
    let log_level = clean_inline(&settings.log_level, "日志级别")?.to_ascii_lowercase();
    if !LOG_LEVELS.contains(&log_level.as_str()) {
        return Err(format!("日志级别必须是 {}", LOG_LEVELS.join(" / ")));
    }
    let max_turns = parse_positive_number(&settings.max_turns, "最大轮数")?;
    let max_output_tokens = parse_positive_number(&settings.max_output_tokens, "单次回复上限")?;
    let model = clean_inline(&settings.model, "模型")?;
    let base_url = clean_inline(&settings.base_url, "Base URL")?;
    let api_key = clean_inline(&settings.api_key, "API Key")?;
    let log_dir = clean_inline(&settings.log_dir, "日志目录")?;
    let system_prompt = clean_inline(&settings.system_prompt, "系统提示词")?;
    let context_window = {
        let raw = clean_inline(&settings.context_window, "上下文窗口")?;
        if raw.is_empty() {
            None
        } else {
            let value = parse_context_window(&raw).ok_or_else(|| {
                "上下文窗口格式应为数字，或带 k / m 后缀（如 128k、1m）".to_string()
            })?;
            Some(value.to_string())
        }
    };
    let temperature = {
        let raw = clean_inline(&settings.temperature, "温度")?;
        if raw.is_empty() {
            None
        } else {
            let value: f32 = raw
                .parse()
                .map_err(|_| "温度必须是数字（如 0.2）".to_string())?;
            if !value.is_finite() || !(0.0..=2.0).contains(&value) {
                return Err("温度必须在 0 到 2 之间".to_string());
            }
            Some(value.to_string())
        }
    };
    let soft = parse_ratio(&settings.compact_soft_ratio, "软提醒阈值")?;
    let hard = parse_ratio(&settings.compact_hard_ratio, "自动压缩阈值")?;
    let keep = parse_ratio(&settings.compact_keep_ratio, "保留比例")?;
    let soft_value: f64 = soft.parse().unwrap_or(0.0);
    let hard_value: f64 = hard.parse().unwrap_or(0.0);
    if soft_value > hard_value {
        return Err("软提醒阈值不能大于自动压缩阈值".to_string());
    }
    let mut commands = Vec::new();
    for raw in &settings.allowed_commands {
        let item = raw.trim();
        if item.is_empty() {
            continue;
        }
        if item.chars().any(char::is_control) {
            return Err("命令白名单不能包含换行或控制字符".to_string());
        }
        commands.push(item.to_string());
    }
    let allowed_commands = if commands.is_empty() {
        None
    } else {
        let items: Vec<String> = commands.iter().map(|c| quote_toml(c)).collect();
        Some(format!("[{}]", items.join(", ")))
    };
    let quoted_or_remove = |value: &str| -> Option<String> {
        if value.is_empty() {
            None
        } else {
            Some(quote_toml(value))
        }
    };
    let mut out = text.to_string();
    let mut set = |section: Option<&str>, key: &str, value: Option<String>| {
        out = set_toml_key(&out, section, key, value.as_deref());
    };
    set(None, "provider", Some(quote_toml(&provider)));
    set(None, "model", Some(quote_toml(&model)));
    set(None, "base_url", quoted_or_remove(&base_url));
    set(None, "api_key", quoted_or_remove(&api_key));
    set(None, "context_window", context_window);
    set(None, "max_turns", Some(max_turns));
    set(None, "approval", Some(quote_toml(&approval)));
    set(None, "max_output_tokens", Some(max_output_tokens));
    set(None, "temperature", temperature);
    set(
        None,
        "workspace_only",
        Some(settings.workspace_only.to_string()),
    );
    set(None, "allowed_commands", allowed_commands);
    set(None, "system_prompt", quoted_or_remove(&system_prompt));
    set(
        None,
        "skills_enabled",
        Some(settings.skills_enabled.to_string()),
    );
    set(None, "log_enabled", Some(settings.log_enabled.to_string()));
    set(None, "log_level", Some(quote_toml(&log_level)));
    set(None, "log_dir", quoted_or_remove(&log_dir));
    set(
        Some("compact"),
        "enabled",
        Some(settings.compact_enabled.to_string()),
    );
    set(Some("compact"), "soft_ratio", Some(soft));
    set(Some("compact"), "hard_ratio", Some(hard));
    set(Some("compact"), "keep_ratio", Some(keep));
    validate_toml(&out)?;
    Ok(out)
}

/// 在 TOML 文本中更新一个键（`value = None` 表示删除该键），保留其它行与注释。
/// Updates one key in TOML text (`value = None` removes it), keeping other lines and comments.
///
/// `section` 为 None 操作根级键（首个 `[section]` 之前）；为 Some 时操作对应 section 内的键，
/// 若该 section 不存在则追加到文末。
/// `section = None` targets root keys (before the first `[section]`); `Some` targets a key
/// inside that section, appending the section at the end when missing.
pub fn set_toml_key(text: &str, section: Option<&str>, key: &str, value: Option<&str>) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let bounds: Option<(usize, usize)> = match section {
        None => Some((0, root_block_end(&lines))),
        Some(name) => section_bounds(&lines, name),
    };
    let search = match bounds {
        Some((header, end)) => {
            let start = if section.is_none() { 0 } else { header + 1 };
            Some((start, end))
        }
        None => None,
    };
    if let Some((start, end)) = search
        && let Some(index) = (start..end).find(|&i| key_line(&lines[i], key))
    {
        match value {
            Some(v) => {
                let indent: String = lines[index]
                    .chars()
                    .take_while(|c| *c == ' ' || *c == '\t')
                    .collect();
                lines[index] = format!("{indent}{key} = {v}");
            }
            None => {
                lines.remove(index);
            }
        }
        return join_toml_lines(lines);
    }
    let Some(v) = value else {
        return join_toml_lines(lines);
    };
    match bounds {
        Some((header, end)) => {
            let start = if section.is_none() { 0 } else { header + 1 };
            let mut insert = end;
            while insert > start && lines[insert - 1].trim().is_empty() {
                insert -= 1;
            }
            lines.insert(insert, format!("{key} = {v}"));
        }
        None => {
            let name = section.unwrap_or_default();
            if !lines.is_empty() && !lines.last().is_some_and(|line| line.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(format!("[{name}]"));
            lines.push(format!("{key} = {v}"));
        }
    }
    join_toml_lines(lines)
}

/// 根级区块的结束下标（首个 `[section]` 行，或文件末尾）。
/// End index of the root block (first `[section]` line, or end of file).
fn root_block_end(lines: &[String]) -> usize {
    lines
        .iter()
        .position(|line| {
            let trimmed = line.trim();
            !trimmed.starts_with('#') && trimmed.starts_with('[')
        })
        .unwrap_or(lines.len())
}

/// 查找某个 section 的表头与区块结束下标 `(header_index, end_index)`。
/// Finds a section's header index and block end index `(header_index, end_index)`.
fn section_bounds(lines: &[String], section: &str) -> Option<(usize, usize)> {
    let header = lines
        .iter()
        .position(|line| section_header_name(line) == Some(section))?;
    let end = (header + 1..lines.len())
        .find(|&i| {
            let trimmed = lines[i].trim();
            !trimmed.starts_with('#') && trimmed.starts_with('[')
        })
        .unwrap_or(lines.len());
    Some((header, end))
}

/// 判断一行是否为指定键的赋值行。
/// Whether a line is an assignment for the given key.
fn key_line(line: &str, key: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('[') {
        return false;
    }
    let Some((name, _)) = trimmed.split_once('=') else {
        return false;
    };
    name.trim() == key
}

/// 把行列表拼回文本并保证以换行结尾。
/// Joins lines back into text, always ending with a newline.
fn join_toml_lines(lines: Vec<String>) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// 轻量 TOML 语法校验：检查表头、键名、引号与括号配平（支持多行数组与多行字符串）。
/// Lightweight TOML syntax validation: table headers, key names, quote and bracket balance (multi-line arrays and strings supported).
pub fn validate_toml(text: &str) -> Result<(), String> {
    let mut depth: i32 = 0;
    let mut triple: Option<char> = None;
    for (index, raw) in text.lines().enumerate() {
        let line_no = index + 1;
        let line = raw.trim();
        if triple.is_some() {
            scan_toml_fragment(raw, &mut depth, &mut triple)
                .map_err(|err| format!("第 {line_no} 行：{err}"))?;
            continue;
        }
        if depth > 0 {
            let stripped = raw.trim();
            if stripped.is_empty() || stripped.starts_with('#') {
                continue;
            }
            scan_toml_fragment(raw, &mut depth, &mut triple)
                .map_err(|err| format!("第 {line_no} 行：{err}"))?;
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            validate_toml_header(line).map_err(|err| format!("第 {line_no} 行：{err}"))?;
            continue;
        }
        let Some(eq) = find_toml_equals(line) else {
            return Err(format!(
                "第 {line_no} 行：缺少 `=`，无法识别为键值或 [表头]"
            ));
        };
        let key = line[..eq].trim();
        validate_toml_key(key).map_err(|err| format!("第 {line_no} 行：{err}"))?;
        let value = line[eq + 1..].trim();
        if value.is_empty() || value.starts_with('#') {
            return Err(format!("第 {line_no} 行：`{key}` 缺少值"));
        }
        scan_toml_fragment(&line[eq + 1..], &mut depth, &mut triple)
            .map_err(|err| format!("第 {line_no} 行：{err}"))?;
    }
    if triple.is_some() {
        return Err("多行字符串未闭合".to_string());
    }
    if depth != 0 {
        return Err("数组或内联表括号未闭合".to_string());
    }
    Ok(())
}

/// 校验 `[section]` / `[[array]]` 表头行。
/// Validates a `[section]` / `[[array]]` table header line.
fn validate_toml_header(line: &str) -> Result<(), String> {
    let content = config::strip_toml_comment(line).trim();
    let (open, close) = if content.starts_with("[[") {
        ("[[", "]]")
    } else {
        ("[", "]")
    };
    let Some(inner) = content
        .strip_prefix(open)
        .and_then(|value| value.strip_suffix(close))
    else {
        return Err("表头括号不匹配".to_string());
    };
    let inner = inner.trim();
    if inner.is_empty() {
        return Err("表头名称不能为空".to_string());
    }
    let ok = inner.chars().all(|c| {
        c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ' ' | '"' | '\'' | '[' | ']')
    });
    if !ok {
        return Err(format!("表头名称 `{inner}` 含非法字符"));
    }
    Ok(())
}

/// 校验键名（裸键或点分键）。
/// Validates a key name (bare or dotted key).
fn validate_toml_key(key: &str) -> Result<(), String> {
    if key.is_empty() {
        return Err("键名不能为空".to_string());
    }
    let ok = key
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ' ' | '"' | '\''));
    if !ok {
        return Err(format!("键名 `{key}` 含非法字符"));
    }
    Ok(())
}

/// 找到一行中引号之外第一个 `=` 的字节位置。
/// Finds the byte position of the first `=` outside quotes on a line.
fn find_toml_equals(line: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (index, ch) in line.char_indices() {
        match quote {
            Some('"') => {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    quote = None;
                }
            }
            Some(_) => {
                if ch == '\'' {
                    quote = None;
                }
            }
            None => {
                if ch == '"' || ch == '\'' {
                    quote = Some(ch);
                } else if ch == '#' {
                    return None;
                } else if ch == '=' {
                    return Some(index);
                }
            }
        }
    }
    None
}

/// 扫描一段 TOML 值文本，更新括号深度与多行字符串状态。
/// Scans a fragment of TOML value text, updating bracket depth and multi-line string state.
fn scan_toml_fragment(
    fragment: &str,
    depth: &mut i32,
    triple: &mut Option<char>,
) -> Result<(), String> {
    let chars: Vec<char> = fragment.chars().collect();
    let mut i = 0usize;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    while i < chars.len() {
        let ch = chars[i];
        if let Some(q) = *triple {
            if ch == '\\' && q == '"' {
                i += 2;
                continue;
            }
            if ch == q && i + 2 < chars.len() && chars[i + 1] == q && chars[i + 2] == q {
                *triple = None;
                i += 3;
                continue;
            }
            i += 1;
            continue;
        }
        if let Some(q) = quote {
            if q == '"' {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    quote = None;
                }
            } else if ch == '\'' {
                quote = None;
            }
            i += 1;
            continue;
        }
        // 三引号多行字符串。
        if (ch == '"' || ch == '\'')
            && i + 2 < chars.len()
            && chars[i + 1] == ch
            && chars[i + 2] == ch
        {
            *triple = Some(ch);
            i += 3;
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '#' => break,
            '[' | '{' => *depth += 1,
            ']' | '}' => {
                *depth -= 1;
                if *depth < 0 {
                    return Err("出现多余的右括号 `]` 或 `}`".to_string());
                }
            }
            _ => {}
        }
        i += 1;
    }
    if quote.is_some() {
        return Err("字符串未闭合".to_string());
    }
    Ok(())
}

/// 读取全局配置文本（文件不存在或超限返回 None）。
/// Reads the global config text (returns None when missing or oversized).
pub fn load_config_text(path: &Path) -> Option<String> {
    config::read_config_text(path, CONFIG_MAX_BYTES)
}

/// 校验并原子写入配置文本（同目录临时文件 + 重命名，权限 0600）。
/// Validates and atomically writes config text (same-dir temp file + rename, mode 0600).
pub fn save_config_text(path: &Path, text: &str) -> Result<(), String> {
    validate_toml(text)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| format!("创建目录失败：{err}"))?;
    }
    let temp = path.with_extension("toml.tmp");
    fs::write(&temp, text).map_err(|err| format!("写入临时文件失败：{err}"))?;
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&temp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&temp, path).map_err(|err| {
        let _ = fs::remove_file(&temp);
        format!("替换配置文件失败：{err}")
    })?;
    Ok(())
}

/// 截断文本到指定字符数（超出时追加省略号）。
/// Truncates text to the given character count (appends an ellipsis when longer).
pub fn truncate_chars(text: &str, max: usize) -> String {
    let mut out: String = text.chars().take(max).collect();
    if text.chars().count() > max {
        out.push('…');
    }
    out
}

// ---------- 会话管理 ----------

/// 一条 lac 历史会话的摘要信息。
/// Summary of one saved lac session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LacSession {
    pub id: String,
    pub created_at: String,
    pub workdir: String,
    pub model: String,
    pub messages: usize,
    pub preview: String,
    pub bytes: u64,
}

/// 会话对话记录里的一条消息。
/// One message inside a session transcript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LacTranscriptEntry {
    pub role: String,
    pub content: String,
    pub calls: Vec<String>,
}

/// 列出 `~/.lac/sessions` 下的历史会话（按创建时间倒序）。
/// Lists saved sessions under `~/.lac/sessions` (newest first).
pub fn list_sessions(home: &Path) -> Vec<LacSession> {
    let dir = sessions_dir(home);
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(&dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if id.is_empty() || id.contains('.') {
            continue;
        }
        if let Some(session) = read_session_info(&path, id) {
            out.push(session);
        }
    }
    out.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

/// 读取单个会话文件的摘要（缺少元信息的文件与 lac 一样被忽略）。
/// Reads one session file's summary (files without meta records are ignored, matching lac).
fn read_session_info(path: &Path, id: &str) -> Option<LacSession> {
    let bytes = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if bytes > 64 * 1024 * 1024 {
        return None;
    }
    let text = fs::read_to_string(path).ok()?;
    let mut created_at: Option<String> = None;
    let mut workdir = String::new();
    let mut model = String::new();
    let mut messages = 0usize;
    let mut preview = String::new();
    for line in text.lines() {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        match value.get("type").and_then(|v| v.as_str()) {
            Some("meta") => {
                created_at = value
                    .get("created_at")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                workdir = value
                    .get("workdir")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                model = value
                    .get("model")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
            }
            Some("message") => {
                messages += 1;
                if preview.is_empty()
                    && let Some(message) = value.get("message")
                    && message.get("role").and_then(|v| v.as_str()) == Some("user")
                {
                    let content = message
                        .get("content")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    preview = content
                        .lines()
                        .next()
                        .map(|line| truncate_chars(line.trim(), 70))
                        .unwrap_or_default();
                }
            }
            _ => {}
        }
    }
    Some(LacSession {
        id: id.to_string(),
        created_at: created_at?,
        workdir,
        model,
        messages,
        preview,
        bytes,
    })
}

/// 读取会话文件的完整对话记录（最多 `max_entries` 条）。
/// Reads the full transcript of a session file (up to `max_entries` entries).
pub fn read_session(path: &Path, max_entries: usize) -> Result<Vec<LacTranscriptEntry>, String> {
    let text = fs::read_to_string(path).map_err(|err| format!("读取会话失败：{err}"))?;
    let mut out = Vec::new();
    for line in text.lines() {
        if out.len() >= max_entries {
            break;
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if value.get("type").and_then(|v| v.as_str()) != Some("message") {
            continue;
        }
        let Some(message) = value.get("message") else {
            continue;
        };
        let role = message
            .get("role")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let content = message
            .get("content")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let mut calls = Vec::new();
        if let Some(items) = message.get("tool_calls").and_then(|v| v.as_array()) {
            for item in items {
                let name = item
                    .get("function")
                    .and_then(|f| f.get("name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("?");
                let args = item
                    .get("function")
                    .and_then(|f| f.get("arguments"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                calls.push(format!("{name}({})", truncate_chars(args, 200)));
            }
        }
        let fallback_name = message.get("name").and_then(|v| v.as_str());
        let content = if content.is_empty()
            && let Some(name) = fallback_name
        {
            format!("（{name}）")
        } else {
            content
        };
        out.push(LacTranscriptEntry {
            role,
            content,
            calls,
        });
    }
    Ok(out)
}

/// 校验会话 ID（禁止路径穿越）。
/// Validates a session id (rejects path traversal).
pub fn valid_session_id(id: &str) -> bool {
    !id.is_empty()
        && !id.contains('/')
        && !id.contains('\\')
        && !id.contains("..")
        && !id.chars().any(char::is_control)
}

/// 删除指定会话文件。
/// Deletes the given session file.
pub fn delete_session(home: &Path, id: &str) -> Result<(), String> {
    if !valid_session_id(id) {
        return Err("无效的会话 ID".to_string());
    }
    let path = sessions_dir(home).join(format!("{id}.jsonl"));
    if !path.is_file() {
        return Err(format!("会话 {id} 不存在"));
    }
    fs::remove_file(&path).map_err(|err| format!("删除会话失败：{err}"))
}

// ---------- 技能管理 ----------

/// lac 发现的一个技能。
/// One skill discovered by lac.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LacSkill {
    pub name: String,
    pub description: String,
    pub when: Option<String>,
    pub source: String,
    pub path: Option<PathBuf>,
    pub dir: Option<PathBuf>,
    pub body_chars: usize,
    pub builtin: bool,
}

/// 技能名校验（与 lac 一致：小写字母、数字、`-` 与 `_`，以字母或数字开头）。
/// Skill-name validation (same as lac: lowercase letters, digits, `-` and `_`, starting with a letter or digit).
pub fn valid_skill_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// 生成新技能模板（与 `lac skill new` 写入的内容一致）。
/// Builds the new-skill template (same content written by `lac skill new`).
pub fn skill_template(name: &str) -> String {
    format!(
        "---\nname: {name}\ndescription: 一句话说明这个技能解决什么问题（会出现在系统提示索引中，建议不超过 40 字）\nwhen: 触发场景或关键词（用 / 分隔）\n---\n\n# {name}\n\n## 何时使用\n\n- 描述适用任务；不适用时说明如何判断。\n\n## 步骤\n\n1. 先确认前提与相关文件。\n2. 按顺序执行并验证结果。\n\n## 输出要求\n\n- 汇报做了什么、验证结果与未解决的问题。\n"
    )
}

/// 扫描 lac 会发现的全部技能（内置 < 全局 < skill_dirs < 项目，同名后者覆盖前者）。
/// Scans every skill lac would discover (built-in < global < skill_dirs < project, later sources override earlier ones).
pub fn scan_skills(home: &Path, workdir: Option<&Path>, extra_dirs: &[String]) -> Vec<LacSkill> {
    let mut map: BTreeMap<String, LacSkill> = BTreeMap::new();
    for (name, description, when) in BUILTIN_SKILLS {
        map.insert(
            name.to_string(),
            LacSkill {
                name: name.to_string(),
                description: description.to_string(),
                when: Some(when.to_string()),
                source: "内置".to_string(),
                path: None,
                dir: None,
                body_chars: 0,
                builtin: true,
            },
        );
    }
    load_skill_dir(&global_skills_dir(home), "全局", &mut map);
    for raw in extra_dirs {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let dir = config::expand_lac_dir(home, workdir, trimmed);
        load_skill_dir(&dir, "自定义目录", &mut map);
    }
    if let Some(dir) = workdir {
        let mut ancestors: Vec<PathBuf> = Vec::new();
        let mut current = Some(dir);
        while let Some(path) = current {
            if path.as_os_str().is_empty() {
                break;
            }
            ancestors.push(path.to_path_buf());
            current = path.parent();
        }
        ancestors.reverse();
        for ancestor in ancestors {
            load_skill_dir(&ancestor.join(".lac/skills"), "项目", &mut map);
        }
    }
    map.into_values().collect()
}

/// 从一个技能目录加载技能到映射中（同名覆盖）。
/// Loads skills from one skill directory into the map (same name overrides earlier entries).
fn load_skill_dir(dir: &Path, source: &str, map: &mut BTreeMap<String, LacSkill>) {
    if !dir.is_dir() {
        return;
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    entries.sort();
    for path in entries {
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if file_name.starts_with('.') {
            continue;
        }
        let (md_path, default_name, resource_dir) = if path.is_dir() {
            let nested = path.join("SKILL.md");
            if !nested.is_file() {
                continue;
            }
            let Some(stem) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            (nested, stem.to_string(), Some(path.clone()))
        } else if path.extension().and_then(|e| e.to_str()) == Some("md") {
            let Some(stem) = path.file_stem().and_then(|n| n.to_str()) else {
                continue;
            };
            if stem.eq_ignore_ascii_case("readme") {
                continue;
            }
            (path.clone(), stem.to_string(), None)
        } else {
            continue;
        };
        let Ok(content) = fs::read_to_string(&md_path) else {
            continue;
        };
        let parsed = parse_skill_text(&content);
        let Some(name) = parsed.name.or_else(|| {
            let lower = default_name.to_ascii_lowercase();
            valid_skill_name(&lower).then_some(lower)
        }) else {
            continue;
        };
        if parsed.body.is_empty() {
            continue;
        }
        map.insert(
            name.clone(),
            LacSkill {
                name,
                description: parsed
                    .description
                    .unwrap_or_else(|| "（未填写描述）".to_string()),
                when: parsed.when,
                source: source.to_string(),
                path: Some(md_path),
                dir: resource_dir,
                body_chars: parsed.body.chars().count(),
                builtin: false,
            },
        );
    }
}

/// 技能文件的解析结果。
/// Parsed content of one skill file.
struct ParsedSkillText {
    name: Option<String>,
    description: Option<String>,
    when: Option<String>,
    body: String,
}

/// 解析技能文件（frontmatter + 正文）。
/// Parses a skill file (frontmatter plus body).
fn parse_skill_text(content: &str) -> ParsedSkillText {
    let (meta, rest) = split_frontmatter(content);
    let body = rest.trim_matches(['\n', '\r']).trim_end().to_string();
    let description = meta
        .get("description")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            body.lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .map(|line| line.trim_start_matches('#').trim().to_string())
                .filter(|line| !line.is_empty())
        });
    let name = meta
        .get("name")
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| valid_skill_name(s));
    let when = meta
        .get("when")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    ParsedSkillText {
        name,
        description,
        when,
        body,
    }
}

/// 拆出 frontmatter 键值与剩余正文（没有合法头时返回空映射与全文）。
/// Splits the frontmatter key/value map and remaining body (no valid header yields an empty map and the whole text).
fn split_frontmatter(content: &str) -> (BTreeMap<String, String>, &str) {
    let text = content.strip_prefix('\u{feff}').unwrap_or(content);
    let mut map = BTreeMap::new();
    let Some(first_nl) = text.find('\n') else {
        return (map, content);
    };
    if text[..first_nl].trim() != "---" {
        return (map, content);
    }
    let mut rest = &text[first_nl + 1..];
    loop {
        let Some(nl) = rest.find('\n') else {
            return (BTreeMap::new(), content);
        };
        let line = &rest[..nl];
        rest = &rest[nl + 1..];
        let trimmed = line.trim();
        if trimmed == "---" || trimmed == "..." {
            return (map, rest);
        }
        if let Some((key, value)) = line.split_once(':') {
            let key = key.trim().to_ascii_lowercase();
            if key.is_empty() {
                continue;
            }
            let value = value.trim();
            let value = value
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
                .unwrap_or(value)
                .trim()
                .to_string();
            map.insert(key, value);
        }
    }
}

/// 新建技能模板；返回写入的 `SKILL.md` 路径。
/// Creates a new skill template; returns the written `SKILL.md` path.
pub fn create_skill(
    home: &Path,
    workdir: &Path,
    name: &str,
    global: bool,
    force: bool,
) -> Result<PathBuf, String> {
    let name = name.trim().to_ascii_lowercase();
    if !valid_skill_name(&name) {
        return Err("技能名非法：仅允许小写字母、数字、- 与 _，且以字母或数字开头".to_string());
    }
    let root = if global {
        home.join(".lac/config")
    } else {
        if workdir.as_os_str().is_empty() {
            return Err("未指定工作目录，无法创建项目技能".to_string());
        }
        workdir.join(".lac")
    };
    let dir = root.join("skills").join(&name);
    let path = dir.join("SKILL.md");
    if path.exists() && !force {
        return Err(format!(
            "{} 已存在；删除旧技能或勾选「覆盖」后再试",
            path.display()
        ));
    }
    fs::create_dir_all(&dir).map_err(|err| format!("创建目录失败：{err}"))?;
    fs::write(&path, skill_template(&name)).map_err(|err| format!("写入技能文件失败：{err}"))?;
    Ok(path)
}

/// 读取自定义技能文件全文（内置技能没有磁盘文件，返回 None）。
/// Reads the full text of a custom skill file (built-in skills have no file and return None).
pub fn read_skill_file(skill: &LacSkill) -> Option<String> {
    let path = skill.path.as_ref()?;
    config::read_config_text(path, CONFIG_MAX_BYTES)
}

/// 删除自定义技能（内置技能或没有文件信息的技能会被拒绝）。
/// Deletes a custom skill (built-in skills or skills without file info are refused).
pub fn delete_skill(skill: &LacSkill) -> Result<(), String> {
    if skill.builtin {
        return Err("内置技能不可删除".to_string());
    }
    if let Some(dir) = &skill.dir {
        if !dir.components().any(|c| c.as_os_str() == "skills") {
            return Err("技能路径不在 skills 目录内，已拒绝删除".to_string());
        }
        fs::remove_dir_all(dir).map_err(|err| format!("删除技能目录失败：{err}"))
    } else if let Some(path) = &skill.path {
        if !path.components().any(|c| c.as_os_str() == "skills") {
            return Err("技能路径不在 skills 目录内，已拒绝删除".to_string());
        }
        fs::remove_file(path).map_err(|err| format!("删除技能文件失败：{err}"))
    } else {
        Err("该技能没有可删除的文件".to_string())
    }
}

// ---------- 日志管理 ----------

/// 一条解析后的 lac 日志记录。
/// One parsed lac log record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LacLogEntry {
    pub ts: String,
    pub level: String,
    pub event: String,
    pub session: String,
    pub summary: String,
}

/// 日志目录的汇总信息。
/// Summary of the log directories.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct LacLogSummary {
    pub dirs: Vec<PathBuf>,
    pub files: usize,
    pub bytes: u64,
}

/// 列出所有日志目录下匹配 `lac-*.jsonl` 的文件（按目录顺序、文件名升序）。
/// Lists `lac-*.jsonl` files in every log directory (directory order, file name ascending).
fn log_files(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        let mut dir_files: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_file()
                    && path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("lac-") && n.ends_with(".jsonl"))
            })
            .collect();
        dir_files.sort();
        files.extend(dir_files);
    }
    files
}

/// 汇总日志目录中的文件数量与总字节数。
/// Summarizes the file count and total bytes of the log directories.
pub fn log_summary(dirs: &[PathBuf]) -> LacLogSummary {
    let files = log_files(dirs);
    let bytes = files
        .iter()
        .filter_map(|path| fs::metadata(path).ok())
        .map(|meta| meta.len())
        .sum();
    LacLogSummary {
        dirs: dirs.to_vec(),
        files: files.len(),
        bytes,
    }
}

/// 读取日志并按级别 / 会话筛选，返回最后 `limit` 条（`limit = 0` 返回全部）。
/// Reads logs filtered by level/session, returning the last `limit` entries (`limit = 0` returns all).
pub fn read_logs(
    dirs: &[PathBuf],
    limit: usize,
    errors_only: bool,
    session: Option<&str>,
) -> Vec<LacLogEntry> {
    let mut entries = Vec::new();
    for path in log_files(dirs) {
        let Some(text) = config::read_config_text(&path, 64 * 1024 * 1024) else {
            continue;
        };
        for line in text.lines() {
            let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            let level = value
                .get("level")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if errors_only
                && !matches!(
                    level.to_ascii_lowercase().as_str(),
                    "warn" | "warning" | "error"
                )
            {
                continue;
            }
            let session_id = value
                .get("session")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if let Some(filter) = session
                && !filter.trim().is_empty()
                && session_id != filter.trim()
            {
                continue;
            }
            let data = value
                .get("data")
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            let summary = summarize_log_data(&data);
            entries.push(LacLogEntry {
                ts: value
                    .get("ts")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                level,
                event: value
                    .get("event")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                session: session_id,
                summary,
            });
        }
    }
    if limit > 0 && entries.len() > limit {
        entries.drain(..entries.len() - limit);
    }
    entries
}

/// 把日志的 `data` 字段压成一行摘要。
/// Flattens a log record's `data` field into a one-line summary.
fn summarize_log_data(data: &serde_json::Value) -> String {
    let text = match data {
        serde_json::Value::Null => String::new(),
        serde_json::Value::Object(map) => {
            if map.is_empty() {
                String::new()
            } else {
                map.iter()
                    .map(|(key, value)| {
                        let value = match value {
                            serde_json::Value::String(s) => s.clone(),
                            other => other.to_string(),
                        };
                        format!("{key}={value}")
                    })
                    .collect::<Vec<_>>()
                    .join(" · ")
            }
        }
        other => other.to_string(),
    };
    truncate_chars(&text, LOG_SUMMARY_CHARS)
}

/// 清空所有日志文件，返回删除的文件数。
/// Clears all log files and returns how many were removed.
pub fn clear_logs(dirs: &[PathBuf]) -> Result<usize, String> {
    let files = log_files(dirs);
    let mut removed = 0usize;
    for path in files {
        if fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    Ok(removed)
}

// ---------- 自管理命令 ----------

/// 一条 lac 命令的执行结果。
/// Result of one lac command run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LacCommandResult {
    pub success: bool,
    pub code: Option<i32>,
    pub output: String,
}

/// 带超时执行一条 lac 子命令（stdin 关闭、合并 stdout / stderr、`NO_COLOR=1`）。
/// Runs one lac subcommand with a timeout (stdin closed, stdout/stderr merged, `NO_COLOR=1`).
pub fn run_lac(
    exe: &Path,
    args: &[&str],
    cwd: Option<&Path>,
    timeout: Duration,
) -> Result<LacCommandResult, String> {
    let mut command = Command::new(exe);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("NO_COLOR", "1");
    if let Some(dir) = cwd
        && dir.is_dir()
    {
        command.current_dir(dir);
    }
    let mut child = command
        .spawn()
        .map_err(|err| format!("无法启动 {}：{err}", exe.display()))?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout_thread = std::thread::spawn(move || read_capped(stdout_pipe, 512 * 1024));
    let stderr_thread = std::thread::spawn(move || read_capped(stderr_pipe, 256 * 1024));
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("命令执行超时（{} 秒）", timeout.as_secs()));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(err) => return Err(format!("等待命令结束失败：{err}")),
        }
    };
    let stdout = stdout_thread.join().unwrap_or_default();
    let stderr = stderr_thread.join().unwrap_or_default();
    let mut output = String::from_utf8_lossy(&stdout).trim_end().to_string();
    let err_text = String::from_utf8_lossy(&stderr).trim_end().to_string();
    if !err_text.is_empty() {
        if !output.is_empty() {
            output.push('\n');
        }
        output.push_str(&err_text);
    }
    Ok(LacCommandResult {
        success: status.success(),
        code: status.code(),
        output,
    })
}

/// 读取管道到上限后继续排空（避免子进程写满管道阻塞）。
/// Reads a pipe up to a cap and keeps draining (so the child never blocks on a full pipe).
fn read_capped<R: Read>(pipe: Option<R>, cap: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let Some(mut pipe) = pipe else {
        return out;
    };
    let mut buf = [0u8; 8192];
    loop {
        match pipe.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if out.len() < cap {
                    let take = n.min(cap - out.len());
                    out.extend_from_slice(&buf[..take]);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 测试用临时目录（测试结束自动清理）。
    /// Temporary directory for tests (removed when dropped).
    struct TempDir(PathBuf);

    impl TempDir {
        /// 创建唯一临时目录。
        /// Creates a unique temporary directory.
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "isme-lac-test-{tag}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ));
            fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        /// 递归删除临时目录。
        /// Recursively removes the temporary directory.
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn settings_round_trip_preserves_unrelated_keys_and_comments() {
        let original = "# 顶部注释\nprovider = \"openai\"\nmodel = \"gpt-4o\"\n# 自定义键\ncustom_flag = true\n\n[compact]\nenabled = true\nsoft_ratio = 0.65\n\n[mcp.example]\ncommand = \"npx\"\n";
        let mut draft = parse_settings(original);
        assert_eq!(draft.provider, "openai");
        assert_eq!(draft.model, "gpt-4o");
        assert_eq!(draft.compact_soft_ratio, "0.65");
        draft.provider = "magpie".to_string();
        draft.model = "group/freeauto".to_string();
        draft.context_window = "1m".to_string();
        draft.compact_soft_ratio = "0.6".to_string();
        draft.allowed_commands = vec!["cargo test".to_string(), "git diff".to_string()];
        let updated = apply_settings(original, &draft).unwrap();
        assert!(updated.contains("# 顶部注释"));
        assert!(updated.contains("custom_flag = true"));
        assert!(updated.contains("provider = \"magpie\""));
        assert!(updated.contains("context_window = 1000000"));
        assert!(updated.contains("soft_ratio = 0.6"));
        assert!(updated.contains("allowed_commands = [\"cargo test\", \"git diff\"]"));
        assert!(updated.contains("[mcp.example]"));
        assert!(updated.contains("command = \"npx\""));
        let reparsed = parse_settings(&updated);
        assert_eq!(reparsed.provider, "magpie");
        assert_eq!(reparsed.model, "group/freeauto");
        assert_eq!(reparsed.allowed_commands.len(), 2);
        assert_eq!(parse_context_window("128k"), Some(128_000));
        assert_eq!(parse_context_window("1m"), Some(1_000_000));
        assert_eq!(parse_context_window("128_000"), Some(128_000));
        assert_eq!(parse_context_window("abc"), None);
    }

    #[test]
    fn set_toml_key_removes_and_appends_sections() {
        let text = "provider = \"openai\"\n# 结束\n";
        let removed = set_toml_key(text, None, "provider", None);
        assert!(!removed.contains("provider"));
        assert!(removed.contains("# 结束"));
        let appended = set_toml_key(
            "provider = \"openai\"\n",
            Some("compact"),
            "enabled",
            Some("false"),
        );
        assert!(appended.contains("[compact]\nenabled = false"));
        let inserted = set_toml_key(
            "a = 1\n\n[compact]\nenabled = true\n\n[other]\nx = 1\n",
            Some("compact"),
            "soft_ratio",
            Some("0.7"),
        );
        assert!(inserted.contains("[compact]\nenabled = true\nsoft_ratio = 0.7\n\n[other]"));
        let root_insert =
            set_toml_key("a = 1\n\n[compact]\nenabled = true\n", None, "b", Some("2"));
        assert!(root_insert.starts_with("a = 1\nb = 2\n\n[compact]"));
    }

    #[test]
    fn validate_toml_accepts_common_configs_and_rejects_broken_lines() {
        let sample = "# c\nprovider = \"openai\"\nallowed_commands = [\"a\", \"b\"]\n\n[compact]\nenabled = true\n\n[mcp.example]\ncommand = \"npx\"\nargs = [\n  \"-y\",\n  \"pkg\",\n]\n";
        assert!(validate_toml(sample).is_ok());
        assert!(validate_toml("provider = \"openai\"\nbroken line\n").is_err());
        assert!(validate_toml("provider = \"openai\n").is_err());
        assert!(validate_toml("allowed = [\"a\", \"b\"\n").is_err());
        assert!(validate_toml("[bad").is_err());
        assert!(validate_toml("key = \n").is_err());
    }

    #[test]
    fn skills_scan_create_and_delete_round_trip() {
        let tmp = TempDir::new("skills");
        let home = tmp.0.join("home");
        let workdir = tmp.0.join("proj");
        fs::create_dir_all(&workdir).unwrap();
        let created = create_skill(&home, &workdir, "deploy-check", false, false).unwrap();
        assert!(created.is_file());
        assert!(create_skill(&home, &workdir, "deploy-check", false, false).is_err());
        assert!(create_skill(&home, &workdir, "Bad Name", false, false).is_err());
        let skills = scan_skills(&home, Some(&workdir), &[]);
        assert!(skills.iter().any(|s| s.name == "commit" && s.builtin));
        let custom = skills.iter().find(|s| s.name == "deploy-check").unwrap();
        assert_eq!(custom.source, "项目");
        assert!(!custom.builtin);
        assert!(
            read_skill_file(custom)
                .unwrap()
                .contains("name: deploy-check")
        );
        delete_skill(custom).unwrap();
        assert!(!created.exists());
        // 同名全局技能可被项目技能覆盖。
        create_skill(&home, &workdir, "deploy-check", true, false).unwrap();
        let skills = scan_skills(&home, Some(&workdir), &[]);
        assert!(
            skills
                .iter()
                .find(|s| s.name == "deploy-check")
                .is_some_and(|s| s.source == "全局")
        );
    }

    #[test]
    fn sessions_and_logs_scan_filter_and_clear() {
        let tmp = TempDir::new("data");
        let home = tmp.0.join("home");
        let sessions = sessions_dir(&home);
        fs::create_dir_all(&sessions).unwrap();
        fs::write(
            sessions.join("20260101-100000-abcd.jsonl"),
            "{\"type\":\"meta\",\"id\":\"20260101-100000-abcd\",\"created_at\":\"2026-01-01T10:00:00\",\"workdir\":\"/tmp/p\",\"model\":\"gpt-4o\"}\n{\"type\":\"message\",\"message\":{\"role\":\"user\",\"content\":\"hello world\\nsecond line\"}}\n{\"type\":\"message\",\"message\":{\"role\":\"assistant\",\"content\":\"\",\"tool_calls\":[{\"id\":\"1\",\"function\":{\"name\":\"read_file\",\"arguments\":\"{\\\"path\\\":\\\"a.rs\\\"}\"}}]}}\n",
        )
        .unwrap();
        let list = list_sessions(&home);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].messages, 2);
        assert_eq!(list[0].preview, "hello world");
        let transcript = read_session(
            &sessions.join("20260101-100000-abcd.jsonl"),
            MAX_TRANSCRIPT_ENTRIES,
        )
        .unwrap();
        assert_eq!(transcript.len(), 2);
        assert_eq!(transcript[1].calls.len(), 1);
        assert!(delete_session(&home, "20260101-100000-abcd").is_ok());
        assert!(list_sessions(&home).is_empty());

        let log_dir = tmp.0.join("log");
        fs::create_dir_all(&log_dir).unwrap();
        fs::write(
            log_dir.join("lac-2026-01-01.jsonl"),
            "{\"ts\":\"2026-01-01T10:00:00\",\"level\":\"info\",\"event\":\"app.start\",\"data\":{\"version\":\"1.0.29\"}}\n{\"ts\":\"2026-01-01T10:00:01\",\"level\":\"error\",\"event\":\"llm.error\",\"session\":\"s1\",\"data\":{\"error\":\"boom\"}}\n",
        )
        .unwrap();
        let summary = log_summary(std::slice::from_ref(&log_dir));
        assert_eq!(summary.files, 1);
        assert!(summary.bytes > 0);
        assert_eq!(
            read_logs(std::slice::from_ref(&log_dir), 10, false, None).len(),
            2
        );
        let errors = read_logs(std::slice::from_ref(&log_dir), 10, true, None);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].event, "llm.error");
        assert_eq!(
            read_logs(std::slice::from_ref(&log_dir), 10, false, Some("s1")).len(),
            1
        );
        assert_eq!(clear_logs(std::slice::from_ref(&log_dir)).unwrap(), 1);
        assert_eq!(log_summary(std::slice::from_ref(&log_dir)).files, 0);
    }

    #[test]
    fn run_lac_captures_output_and_times_out() {
        let tmp = TempDir::new("run");
        let script = tmp.0.join("fake-lac.sh");
        fs::write(
            &script,
            "#!/bin/sh\nif [ \"$1\" = \"sleep\" ]; then sleep 5; fi\necho \"out:$1\"\necho \"err:$2\" >&2\n",
        )
        .unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let ok = run_lac(&script, &["doctor", "x"], None, Duration::from_secs(3)).unwrap();
        assert!(ok.success);
        assert!(ok.output.contains("out:doctor"));
        assert!(ok.output.contains("err:x"));
        let timed = run_lac(&script, &["sleep"], None, Duration::from_millis(150));
        assert!(timed.is_err());
    }
}
