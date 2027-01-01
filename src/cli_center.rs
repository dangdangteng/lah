//! CLI 控制中心纯逻辑：Pi / Codex / Gemini 的配置、技能扩展、会话与日志管理。
//! Pure logic of the CLI control centre: config, skills/extensions, sessions and logs for Pi, Codex and Gemini.
//!
//! 三个 CLI 的全部状态都在各自的数据目录下：
//! - Pi：`~/.pi/agent`（settings.json、skills、sessions、logs，可用 `PI_CODING_AGENT_DIR` 改道）；
//! - Codex：`~/.codex`（config.toml、skills、prompts、sessions、log，可用 `CODEX_HOME` 改道）；
//! - Gemini：`~/.gemini`（settings.json、extensions、tmp/<hash>/chats）。
//!
//! 配置保存只更新相关键（TOML 复用 `lac::set_toml_key`，JSON 按路径逐键写入并保留键顺序），
//! 先校验后原子写入（临时文件 0600 + rename）。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use serde_json::{Map, Value};

use crate::config::{self, Provider};
use crate::i18n;
use crate::lac;

/// 本模块内的本地化格式化宏（转发 `i18n::format_tr`）。
/// Local localisation formatting macro for this module (forwards to `i18n::format_tr`).
macro_rules! ctrf {
    ($fmt:literal $(, $arg:expr)* $(,)?) => {{
        let __i18n_args: Vec<String> = vec![$(format!("{}", $arg)),*];
        i18n::format_tr($fmt, &__i18n_args)
    }};
}

/// 配置管理命令的超时时间（与 lac 控制中心一致）。
/// Timeout for management commands (same as the lac control centre).
pub const COMMAND_TIMEOUT: Duration = lac::COMMAND_TIMEOUT;
/// 安装命令的超时时间（npm 安装与安装脚本可能较慢）。
/// Timeout for install commands (npm installs and install scripts can be slow).
pub const INSTALL_TIMEOUT: Duration = Duration::from_secs(300);
/// 配置文件读取上限。
/// Read cap for config files.
const CONFIG_MAX_BYTES: u64 = 1_048_576;
/// 会话文件读取上限。
/// Read cap for session files.
const SESSION_MAX_BYTES: u64 = 64 * 1024 * 1024;
/// 会话列表最多条数。
/// Maximum number of listed sessions.
const MAX_SESSION_FILES: usize = 200;
/// 会话记录最多展示条数。
/// Maximum number of transcript entries shown.
const MAX_TRANSCRIPT_ENTRIES: usize = 200;
/// 会话预览截断长度。
/// Preview truncation length.
const PREVIEW_CHARS: usize = 160;
/// 日志尾部读取字节数。
/// Tail bytes read from a log file.
const LOG_TAIL_BYTES: usize = 48 * 1024;

/// CLI 控制中心覆盖的三个 CLI。
/// The three CLIs covered by the CLI control centre.
pub const CLI_KINDS: [Provider; 3] = [Provider::Pi, Provider::Codex, Provider::Gemini];

/// 配置字段类型。
/// Kind of a config field.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    /// 自由文本。
    /// Free-form text.
    Text,
    /// 非负整数。
    /// Non-negative integer.
    Number,
    /// 在固定选项列表中循环切换。
    /// Cycles through a fixed option list.
    Cycle(&'static [&'static str]),
    /// 布尔开关。
    /// Boolean toggle.
    Bool,
}

/// 一个配置字段的定义（JSON 点路径或 Codex 的 TOML 根级键）。
/// Definition of one config field (dotted JSON path, or a Codex TOML root key).
pub struct FieldDef {
    /// JSON 点路径（Pi / Gemini）；Codex 忽略此值。
    /// Dotted JSON path (Pi / Gemini); ignored for Codex.
    pub path: &'static [&'static str],
    /// Codex 的 TOML 根级键；Pi / Gemini 忽略此值。
    /// Codex TOML root key; ignored for Pi / Gemini.
    pub key: &'static str,
    /// 字段中文名（词典键）。
    /// Chinese field label (dictionary key).
    pub label: &'static str,
    /// 输入框占位提示。
    /// Input placeholder.
    pub placeholder: &'static str,
    /// 字段说明（词典键）。
    /// Field hint (dictionary key).
    pub hint: &'static str,
    /// 字段类型。
    /// Field kind.
    pub kind: FieldKind,
}

/// Codex（TOML config.toml 根级键）的配置字段。
/// Config fields for Codex (TOML config.toml root keys).
const CODEX_FIELDS: &[FieldDef] = &[
    FieldDef {
        path: &[],
        key: "model",
        label: "模型",
        placeholder: "如 gpt-5.1-codex；留空用默认",
        hint: "Codex 使用的主模型；留空使用官方默认。",
        kind: FieldKind::Text,
    },
    FieldDef {
        path: &[],
        key: "model_provider",
        label: "模型提供方",
        placeholder: "如 openai 或 [model_providers] 中的 id",
        hint: "从 [model_providers] 中选择的提供方 id；留空使用 openai。",
        kind: FieldKind::Text,
    },
    FieldDef {
        path: &[],
        key: "approval_policy",
        label: "审批策略",
        placeholder: "",
        hint: "命令执行前的审批策略；点击循环切换。",
        kind: FieldKind::Cycle(&["untrusted", "on-failure", "on-request", "never"]),
    },
    FieldDef {
        path: &[],
        key: "sandbox_mode",
        label: "沙盒模式",
        placeholder: "",
        hint: "工具调用的文件系统 / 网络沙盒；点击循环切换。",
        kind: FieldKind::Cycle(&["read-only", "workspace-write", "danger-full-access"]),
    },
    FieldDef {
        path: &[],
        key: "model_reasoning_effort",
        label: "推理深度",
        placeholder: "",
        hint: "支持的模型的推理深度；点击循环切换。",
        kind: FieldKind::Cycle(&["minimal", "low", "medium", "high", "xhigh"]),
    },
    FieldDef {
        path: &[],
        key: "model_verbosity",
        label: "回复详略",
        placeholder: "",
        hint: "GPT-5 系列回复长度（Responses API）；点击循环切换。",
        kind: FieldKind::Cycle(&["low", "medium", "high"]),
    },
    FieldDef {
        path: &[],
        key: "model_context_window",
        label: "上下文窗口",
        placeholder: "如 128000；留空自动推断",
        hint: "当前模型可用的上下文 token 数；留空按模型自动推断。",
        kind: FieldKind::Number,
    },
    FieldDef {
        path: &[],
        key: "model_max_output_tokens",
        label: "单次回复上限",
        placeholder: "如 8192；留空用默认",
        hint: "单次回复的最大输出 token 数；留空使用默认。",
        kind: FieldKind::Number,
    },
    FieldDef {
        path: &[],
        key: "personality",
        label: "性格风格",
        placeholder: "",
        hint: "内置沟通风格；点击循环切换。",
        kind: FieldKind::Cycle(&["none", "friendly", "pragmatic"]),
    },
    FieldDef {
        path: &[],
        key: "web_search",
        label: "网页搜索",
        placeholder: "",
        hint: "网页搜索模式；点击循环切换。",
        kind: FieldKind::Cycle(&["disabled", "cached", "indexed", "live"]),
    },
    FieldDef {
        path: &[],
        key: "file_opener",
        label: "引用打开器",
        placeholder: "",
        hint: "点击文件引用时使用的 URI 方案；点击循环切换。",
        kind: FieldKind::Cycle(&["vscode", "vscode-insiders", "cursor", "windsurf", "none"]),
    },
    FieldDef {
        path: &[],
        key: "disable_response_storage",
        label: "禁用响应存储",
        placeholder: "",
        hint: "ZDR 账号需开启；开启后请求不留存响应。",
        kind: FieldKind::Bool,
    },
    FieldDef {
        path: &[],
        key: "hide_agent_reasoning",
        label: "隐藏推理过程",
        placeholder: "",
        hint: "隐藏内部推理事件。",
        kind: FieldKind::Bool,
    },
    FieldDef {
        path: &[],
        key: "show_raw_agent_reasoning",
        label: "显示原始推理",
        placeholder: "",
        hint: "在可用时显示原始思维链事件。",
        kind: FieldKind::Bool,
    },
    FieldDef {
        path: &[],
        key: "check_for_update_on_startup",
        label: "启动检查更新",
        placeholder: "",
        hint: "启动时检查新版本。",
        kind: FieldKind::Bool,
    },
];

/// Gemini（JSON settings.json 点路径）的配置字段。
/// Config fields for Gemini (dotted paths in JSON settings.json).
const GEMINI_FIELDS: &[FieldDef] = &[
    FieldDef {
        path: &["model", "name"],
        key: "",
        label: "模型",
        placeholder: "如 gemini-2.5-pro",
        hint: "主模型名称；留空使用默认。",
        kind: FieldKind::Text,
    },
    FieldDef {
        path: &["model", "maxSessionTurns"],
        key: "",
        label: "单会话轮数上限",
        placeholder: "如 100；-1 表示不限制",
        hint: "单个会话允许的最大轮数。",
        kind: FieldKind::Number,
    },
    FieldDef {
        path: &["general", "defaultApprovalMode"],
        key: "",
        label: "默认审批模式",
        placeholder: "",
        hint: "工具执行的默认审批模式；YOLO 只能通过命令行启用。",
        kind: FieldKind::Cycle(&["default", "auto_edit", "plan"]),
    },
    FieldDef {
        path: &["general", "checkpointing", "enabled"],
        key: "",
        label: "检查点",
        placeholder: "",
        hint: "写文件前自动创建可 /restore 恢复的快照。",
        kind: FieldKind::Bool,
    },
    FieldDef {
        path: &["general", "vimMode"],
        key: "",
        label: "Vim 键位",
        placeholder: "",
        hint: "输入框使用 Vim 键位。",
        kind: FieldKind::Bool,
    },
    FieldDef {
        path: &["general", "enableAutoUpdate"],
        key: "",
        label: "自动更新",
        placeholder: "",
        hint: "自动检查并安装新版本。",
        kind: FieldKind::Bool,
    },
    FieldDef {
        path: &["general", "enableNotifications"],
        key: "",
        label: "终端通知",
        placeholder: "",
        hint: "需要操作或会话完成时发送终端通知。",
        kind: FieldKind::Bool,
    },
    FieldDef {
        path: &["general", "maxAttempts"],
        key: "",
        label: "请求重试次数",
        placeholder: "上限 10",
        hint: "主模型请求的最大尝试次数（≤ 10）。",
        kind: FieldKind::Number,
    },
    FieldDef {
        path: &["ui", "hideBanner"],
        key: "",
        label: "隐藏横幅",
        placeholder: "",
        hint: "隐藏启动横幅。",
        kind: FieldKind::Bool,
    },
    FieldDef {
        path: &["ui", "hideTips"],
        key: "",
        label: "隐藏提示",
        placeholder: "",
        hint: "隐藏界面小贴士。",
        kind: FieldKind::Bool,
    },
    FieldDef {
        path: &["ui", "showLineNumbers"],
        key: "",
        label: "显示行号",
        placeholder: "",
        hint: "对话中显示行号。",
        kind: FieldKind::Bool,
    },
    FieldDef {
        path: &["output", "format"],
        key: "",
        label: "输出格式",
        placeholder: "",
        hint: "非交互模式输出格式；点击循环切换。",
        kind: FieldKind::Cycle(&["text", "json"]),
    },
    FieldDef {
        path: &["privacy", "usageStatisticsEnabled"],
        key: "",
        label: "使用统计",
        placeholder: "",
        hint: "允许收集匿名使用统计。",
        kind: FieldKind::Bool,
    },
];

/// Pi（JSON settings.json 点路径）的配置字段。
/// Config fields for Pi (dotted paths in JSON settings.json).
const PI_FIELDS: &[FieldDef] = &[
    FieldDef {
        path: &["defaultProvider"],
        key: "",
        label: "默认提供方",
        placeholder: "如 anthropic / openai",
        hint: "会话启动时的默认模型提供方；留空用内置默认。",
        kind: FieldKind::Text,
    },
    FieldDef {
        path: &["defaultModel"],
        key: "",
        label: "默认模型",
        placeholder: "如 claude-sonnet-4-5",
        hint: "默认模型 id；留空跟随提供方默认。",
        kind: FieldKind::Text,
    },
    FieldDef {
        path: &["defaultThinkingLevel"],
        key: "",
        label: "默认思考等级",
        placeholder: "",
        hint: "默认推理等级；点击循环切换。",
        kind: FieldKind::Cycle(&["off", "minimal", "low", "medium", "high", "xhigh", "max"]),
    },
    FieldDef {
        path: &["theme"],
        key: "",
        label: "主题",
        placeholder: "如 dark-plus；留空用默认",
        hint: "TUI 主题名称。",
        kind: FieldKind::Text,
    },
    FieldDef {
        path: &["httpProxy"],
        key: "",
        label: "HTTP 代理",
        placeholder: "如 http://127.0.0.1:7890",
        hint: "仅全局设置生效；留空不使用代理。",
        kind: FieldKind::Text,
    },
    FieldDef {
        path: &["enableSkillCommands"],
        key: "",
        label: "技能命令补全",
        placeholder: "",
        hint: "把 /skill:名称 加入命令补全列表。",
        kind: FieldKind::Bool,
    },
];

/// 返回某个 CLI 的配置字段定义列表。
/// Returns the config field definitions of one CLI.
pub fn fields(provider: Provider) -> &'static [FieldDef] {
    match provider {
        Provider::Pi => PI_FIELDS,
        Provider::Codex => CODEX_FIELDS,
        _ => GEMINI_FIELDS,
    }
}

/// CLI 是否使用 JSON 配置（Pi / Gemini）；Codex 使用 TOML。
/// Whether the CLI uses a JSON config (Pi / Gemini); Codex uses TOML.
pub fn is_json(provider: Provider) -> bool {
    !matches!(provider, Provider::Codex)
}

/// 该 CLI 的数据目录（支持 `PI_CODING_AGENT_DIR` / `CODEX_HOME` 环境变量改道）。
/// The CLI's data directory (honouring the `PI_CODING_AGENT_DIR` / `CODEX_HOME` overrides).
pub fn agent_dir(home: &Path, provider: Provider) -> PathBuf {
    match provider {
        Provider::Pi => std::env::var("PI_CODING_AGENT_DIR")
            .ok()
            .and_then(|raw| config::expand_tilde(&raw).ok())
            .unwrap_or_else(|| home.join(".pi/agent")),
        Provider::Codex => std::env::var("CODEX_HOME")
            .ok()
            .and_then(|raw| config::expand_tilde(&raw).ok())
            .unwrap_or_else(|| home.join(".codex")),
        _ => home.join(".gemini"),
    }
}

/// 该 CLI 的主配置文件路径。
/// Path of the CLI's main config file.
pub fn config_path(home: &Path, provider: Provider) -> PathBuf {
    let dir = agent_dir(home, provider);
    match provider {
        Provider::Codex => dir.join("config.toml"),
        _ => dir.join("settings.json"),
    }
}

// ---------- 设置读取与写入 ----------

/// 解析配置文本为与 `fields(provider)` 对齐的值列表（缺失键为空串）。
/// Parses config text into values aligned with `fields(provider)` (missing keys are blank).
pub fn parse_settings(provider: Provider, text: &str) -> Vec<String> {
    fields(provider)
        .iter()
        .map(|field| {
            if is_json(provider) {
                read_json_path(text, field.path)
            } else {
                match config::parse_toml_root_raw(text, field.key) {
                    Some(raw) => strip_toml_value(&raw),
                    None => String::new(),
                }
            }
        })
        .collect()
}

/// 读取 JSON 点路径下的值并转为字符串（缺失为空串，布尔转 true / false）。
/// Reads a dotted JSON path into a string (blank when missing; booleans as true / false).
fn read_json_path(text: &str, path: &[&str]) -> String {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return String::new();
    };
    let mut current = &value;
    for key in path {
        match current.get(key) {
            Some(next) => current = next,
            None => return String::new(),
        }
    }
    match current {
        Value::String(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}

/// 去掉 TOML 裸值两侧的引号（值已去注释，仅需处理字符串引号）。
/// Strips surrounding quotes from a raw TOML value (comments already stripped).
fn strip_toml_value(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        trimmed[1..trimmed.len() - 1].to_string()
    } else {
        trimmed.to_string()
    }
}

/// 应用配置值并返回新文本（空串表示删除该键，保留其它键与注释 / 键顺序）。
/// Applies settings and returns the new text (blank removes the key; other keys, comments and key order are kept).
pub fn apply_settings(provider: Provider, text: &str, values: &[String]) -> Result<String, String> {
    let defs = fields(provider);
    if values.len() != defs.len() {
        return Err(i18n::t("配置值与字段数量不一致。").to_string());
    }
    if is_json(provider) {
        apply_json_settings(text, defs, values)
    } else {
        apply_toml_settings(text, defs, values)
    }
}

/// 应用 Codex 的 TOML 配置值。
/// Applies Codex TOML config values.
fn apply_toml_settings(text: &str, defs: &[FieldDef], values: &[String]) -> Result<String, String> {
    let mut out = text.to_string();
    for (field, raw) in defs.iter().zip(values) {
        let value = clean_inline(raw)?;
        let encoded = match field.kind {
            FieldKind::Text => {
                if value.is_empty() {
                    None
                } else {
                    Some(quote_toml(&value))
                }
            }
            FieldKind::Number => {
                if value.is_empty() {
                    None
                } else {
                    Some(parse_positive_number(&value, field.label)?)
                }
            }
            FieldKind::Cycle(options) => {
                if value.is_empty() {
                    None
                } else {
                    let lowered = value.to_ascii_lowercase();
                    if !options.contains(&lowered.as_str()) {
                        return Err(ctrf!(
                            "{} 必须是 {} 之一。",
                            field.label,
                            options.join(" / ")
                        ));
                    }
                    Some(quote_toml(&lowered))
                }
            }
            FieldKind::Bool => {
                if value.is_empty() {
                    None
                } else {
                    Some(match value.as_str() {
                        "true" => "true".to_string(),
                        "false" => "false".to_string(),
                        _ => {
                            return Err(ctrf!("{} 必须是 true 或 false。", field.label));
                        }
                    })
                }
            }
        };
        out = lac::set_toml_key(&out, None, field.key, encoded.as_deref());
    }
    lac::validate_toml(&out)?;
    Ok(out)
}

/// 应用 Pi / Gemini 的 JSON 配置值。
/// Applies Pi / Gemini JSON config values.
fn apply_json_settings(text: &str, defs: &[FieldDef], values: &[String]) -> Result<String, String> {
    let mut root: Value = serde_json::from_str(if text.trim().is_empty() { "{}" } else { text })
        .map_err(|err| ctrf!("JSON 解析失败：{}", err))?;
    if !root.is_object() {
        return Err(i18n::t("配置根节点必须是 JSON 对象。").to_string());
    }
    for (field, raw) in defs.iter().zip(values) {
        let value = clean_inline(raw)?;
        let encoded = match field.kind {
            FieldKind::Text => {
                if value.is_empty() {
                    None
                } else {
                    Some(Value::String(value))
                }
            }
            FieldKind::Number => {
                if value.is_empty() {
                    None
                } else {
                    Some(json_number(&parse_positive_number(&value, field.label)?))
                }
            }
            FieldKind::Cycle(options) => {
                if value.is_empty() {
                    None
                } else {
                    let lowered = value.to_ascii_lowercase();
                    if !options.contains(&lowered.as_str()) {
                        return Err(ctrf!(
                            "{} 必须是 {} 之一。",
                            field.label,
                            options.join(" / ")
                        ));
                    }
                    Some(Value::String(lowered))
                }
            }
            FieldKind::Bool => {
                if value.is_empty() {
                    None
                } else {
                    Some(Value::Bool(value == "true"))
                }
            }
        };
        set_json_path(&mut root, field.path, encoded);
    }
    let mut out = serde_json::to_string_pretty(&root).map_err(|err| err.to_string())?;
    out.push('\n');
    Ok(out)
}

/// 解析一个非负整数字符串。
/// Parses a non-negative integer string.
fn parse_positive_number(value: &str, label: &str) -> Result<String, String> {
    value
        .parse::<u64>()
        .map(|number| number.to_string())
        .map_err(|_| ctrf!("{} 必须是不小于 0 的整数。", label))
}

/// 把十进制字符串转为 JSON 数字（优先整数）。
/// Converts a decimal string into a JSON number (integer preferred).
fn json_number(text: &str) -> Value {
    if let Ok(int_value) = text.parse::<i64>() {
        Value::from(int_value)
    } else {
        text.parse::<f64>()
            .map(Value::from)
            .unwrap_or(Value::from(0))
    }
}

/// 在 JSON 根对象上按点路径设置或删除一个键（按需创建中间对象）。
/// Sets or removes one key at a dotted path on the JSON root (creating intermediate objects as needed).
fn set_json_path(root: &mut Value, path: &[&str], value: Option<Value>) {
    if path.is_empty() {
        return;
    }
    if !root.is_object() {
        *root = Value::Object(Map::new());
    }
    let mut current = root;
    for key in &path[..path.len() - 1] {
        if !current.get(*key).is_some_and(Value::is_object) {
            current
                .as_object_mut()
                .expect("checked object")
                .insert((*key).to_string(), Value::Object(Map::new()));
        }
        current = current.get_mut(*key).expect("created above when missing");
    }
    let last = path[path.len() - 1];
    let map = current.as_object_mut().expect("object at leaf parent");
    match value {
        Some(value) => {
            map.insert(last.to_string(), value);
        }
        None => {
            map.remove(last);
        }
    }
}

/// 校验配置文本语法（Codex 为 TOML 轻量校验，Pi / Gemini 为 JSON 解析）。
/// Validates config text syntax (light TOML check for Codex; JSON parse for Pi / Gemini).
pub fn validate_config(provider: Provider, text: &str) -> Result<(), String> {
    if is_json(provider) {
        if text.trim().is_empty() {
            return Ok(());
        }
        serde_json::from_str::<Value>(text)
            .map(|_| ())
            .map_err(|err| ctrf!("JSON 解析失败：{}", err))
    } else {
        lac::validate_toml(text)
    }
}

/// 读取 CLI 配置文本（缺失返回 None）。
/// Reads the CLI config text (None when missing).
pub fn load_config(home: &Path, provider: Provider) -> Option<String> {
    config::read_config_text(&config_path(home, provider), CONFIG_MAX_BYTES)
}

/// 校验并原子保存 CLI 配置（临时文件 0600 + rename），返回写入路径。
/// Validates and atomically saves the CLI config (0600 temp file + rename); returns the written path.
pub fn save_config(home: &Path, provider: Provider, text: &str) -> Result<PathBuf, String> {
    validate_config(provider, text)?;
    let path = config_path(home, provider);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| ctrf!("创建配置目录失败：{}", err))?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    fs::write(&tmp, text).map_err(|err| ctrf!("写入临时文件失败：{}", err))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, &path).map_err(|err| ctrf!("替换配置文件失败：{}", err))?;
    Ok(path)
}

/// 清理行内文本：去掉首尾空白并拒绝换行 / 控制字符。
/// Cleans an inline value: trims and rejects newlines / control characters.
fn clean_inline(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.chars().any(char::is_control) {
        return Err(i18n::t("配置值不能包含换行或控制字符。").to_string());
    }
    Ok(trimmed.to_string())
}

/// 把字符串编码为合法的 TOML 字符串字面量。
/// Encodes a string as a valid TOML string literal.
fn quote_toml(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

// ---------- 环境与命令 ----------

/// 一条环境自检按钮对应的命令。
/// One environment button and its command.
pub struct EnvCommand {
    /// 按钮与结果标题（词典键）。
    /// Button label and result title (dictionary key).
    pub title: &'static str,
    /// 命令参数。
    /// Command arguments.
    pub args: &'static [&'static str],
}

/// 返回某个 CLI 的环境自检命令列表。
/// Returns the environment commands of one CLI.
pub fn env_commands(provider: Provider) -> &'static [EnvCommand] {
    match provider {
        Provider::Pi => &[
            EnvCommand {
                title: "版本检查",
                args: &["--version"],
            },
            EnvCommand {
                title: "环境自检",
                args: &["doctor"],
            },
        ],
        _ => &[
            EnvCommand {
                title: "版本检查",
                args: &["--version"],
            },
            EnvCommand {
                title: "查看帮助",
                args: &["--help"],
            },
        ],
    }
}

/// 返回该 CLI 的安装命令文本（来自 config::Provider::install_command）。
/// Returns the CLI's install command text (from config::Provider::install_command).
pub fn install_command(provider: Provider) -> &'static str {
    provider.install_command()
}

/// 通过 shell 执行安装命令（用户点击触发；5 分钟超时）。
/// Runs the install command through a shell (user-triggered; 5 minute timeout).
pub fn run_install(provider: Provider) -> Result<lac::LacCommandResult, String> {
    let command = install_command(provider);
    if command.is_empty() {
        return Err(i18n::t("该 CLI 没有配置安装命令。").to_string());
    }
    lac::run_lac(
        Path::new("/bin/sh"),
        &["-c", command],
        None,
        INSTALL_TIMEOUT,
    )
}

/// 执行一条该 CLI 的管理命令（30 秒超时）。
/// Runs one management command of the CLI (30 second timeout).
pub fn run_command(exe: &Path, args: &[&str]) -> Result<lac::LacCommandResult, String> {
    lac::run_lac(exe, args, None, COMMAND_TIMEOUT)
}

// ---------- 技能与扩展 ----------

/// 一个技能 / 提示词 / 扩展条目。
/// One skill / prompt / extension entry.
#[derive(Clone)]
pub struct CliExt {
    /// 名称（技能 frontmatter name、提示词文件名或扩展清单 name）。
    /// Name (skill frontmatter name, prompt file stem or extension manifest name).
    pub name: String,
    /// 描述（可为空）。
    /// Description (may be empty).
    pub description: String,
    /// 条目类型（技能 / 提示词 / 扩展）。
    /// Entry kind (skill / prompt / extension).
    pub kind: &'static str,
    /// 主文件路径（SKILL.md、提示词 md 或 gemini-extension.json）。
    /// Main file path (SKILL.md, prompt md or gemini-extension.json).
    pub path: PathBuf,
    /// 所属目录（技能 / 扩展目录；提示词与主文件相同）。
    /// Owning directory (skill / extension dir; same as the file for prompts).
    pub dir: PathBuf,
}

/// 扫描该 CLI 的技能与扩展目录。
/// Scans the CLI's skill and extension directories.
pub fn scan_exts(home: &Path, provider: Provider) -> Vec<CliExt> {
    let dir = agent_dir(home, provider);
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut prompts: Option<PathBuf> = None;
    match provider {
        Provider::Pi => {
            roots.push(dir.join("skills"));
            roots.push(home.join(".agents/skills"));
        }
        Provider::Codex => {
            roots.push(dir.join("skills"));
            roots.push(home.join(".agents/skills"));
            prompts = Some(dir.join("prompts"));
        }
        _ => {
            roots.push(dir.join("extensions"));
        }
    }
    let mut out: Vec<CliExt> = Vec::new();
    let mut pi_root_md = provider == Provider::Pi;
    for root in &roots {
        let is_pi_root = pi_root_md;
        pi_root_md = false;
        let Ok(entries) = fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            if path.is_dir() {
                let skill_file = path.join("SKILL.md");
                if !skill_file.is_file() {
                    continue;
                }
                let (skill_name, description) = parse_skill_file(&skill_file);
                out.push(CliExt {
                    name: if skill_name.is_empty() {
                        name
                    } else {
                        skill_name
                    },
                    description,
                    kind: "技能",
                    path: skill_file,
                    dir: path,
                });
            } else if is_pi_root && path.is_file() {
                // Pi 的全局技能根目录支持根级单个 .md 文件作为一个技能。
                // Pi's global skill root also accepts single top-level .md files as skills.
                let (skill_name, description) = parse_skill_file(&path);
                out.push(CliExt {
                    name: if skill_name.is_empty() {
                        name
                    } else {
                        skill_name
                    },
                    description,
                    kind: "技能",
                    path: path.clone(),
                    dir: path,
                });
            }
        }
    }
    if let Some(prompts_dir) = prompts
        && let Ok(entries) = fs::read_dir(prompts_dir)
    {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || !name.to_ascii_lowercase().ends_with(".md") {
                continue;
            }
            if !path.is_file() {
                continue;
            }
            let (_, description) = parse_skill_file(&path);
            let stem = name.strip_suffix(".md").unwrap_or(&name).to_string();
            out.push(CliExt {
                name: stem,
                description,
                kind: "提示词",
                path: path.clone(),
                dir: path,
            });
        }
    }
    if provider == Provider::Gemini {
        out.sort_by(|a, b| a.name.cmp(&b.name));
    } else {
        out.sort_by(|a, b| a.kind.cmp(b.kind).then(a.name.cmp(&b.name)));
    }
    out.dedup_by(|a, b| a.path == b.path);
    out
}

/// 解析 SKILL.md / 提示词 frontmatter 的 name 与 description。
/// Parses the frontmatter name and description of a SKILL.md / prompt file.
fn parse_skill_file(path: &Path) -> (String, String) {
    let Ok(text) = fs::read_to_string(path) else {
        return (String::new(), String::new());
    };
    let mut name = String::new();
    let mut description = String::new();
    let mut checked = false;
    for line in text.lines() {
        if !checked {
            if line.trim() == "---" {
                checked = true;
            } else {
                break;
            }
            continue;
        }
        if line.trim() == "---" {
            break;
        }
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("name:") {
            name = rest.trim().trim_matches('"').to_string();
        } else if let Some(rest) = trimmed.strip_prefix("description:") {
            description = rest.trim().trim_matches('"').to_string();
        }
    }
    (name, description)
}

/// 读取条目正文（技能读 SKILL.md，扩展读 gemini-extension.json，提示词读文件本身）。
/// Reads the entry content (SKILL.md for skills, gemini-extension.json for extensions, the file for prompts).
pub fn read_ext(ext: &CliExt) -> Option<String> {
    config::read_config_text(&ext.path, CONFIG_MAX_BYTES)
}

/// 删除自定义条目（路径必须位于 skills / prompts / extensions 目录之下）。
/// Deletes a custom entry (the path must live under skills / prompts / extensions).
pub fn delete_ext(ext: &CliExt) -> Result<(), String> {
    let allowed = ext.path.components().any(|component| {
        let name = component.as_os_str().to_string_lossy().to_ascii_lowercase();
        matches!(name.as_str(), "skills" | "prompts" | "extensions")
    });
    if !allowed {
        return Err(i18n::t("只能删除 skills / prompts / extensions 目录下的条目。").to_string());
    }
    let target = if ext.dir == ext.path {
        ext.path.clone()
    } else {
        ext.dir.clone()
    };
    if target.is_dir() {
        fs::remove_dir_all(&target).map_err(|err| ctrf!("删除失败：{}", err))
    } else {
        fs::remove_file(&target).map_err(|err| ctrf!("删除失败：{}", err))
    }
}

// ---------- 历史会话 ----------

/// 一个历史会话文件。
/// One historical session file.
#[derive(Clone)]
pub struct CliSession {
    /// 会话 id（文件名去掉扩展名）。
    /// Session id (file stem).
    pub id: String,
    /// 所属项目（工作目录 / 项目哈希目录名）。
    /// Owning project (workdir or project hash dir name).
    pub project: String,
    /// 文件大小（字节）。
    /// File size in bytes.
    pub size: u64,
    /// 修改时间（Unix 秒）。
    /// Modified time (Unix seconds).
    pub modified: u64,
    /// 首条用户消息摘要。
    /// Preview of the first user message.
    pub preview: String,
    /// 文件路径。
    /// File path.
    pub path: PathBuf,
}

/// 一条会话对话记录。
/// One transcript entry.
#[derive(Clone)]
pub struct CliTranscriptEntry {
    /// 角色（user / assistant / tool / shell 等）。
    /// Role (user / assistant / tool / shell etc.).
    pub role: String,
    /// 正文。
    /// Content.
    pub content: String,
    /// 工具调用摘要列表。
    /// Tool call summaries.
    pub calls: Vec<String>,
}

/// 列出该 CLI 的历史会话（按修改时间倒序，最多 200 条）。
/// Lists the CLI's sessions (newest first, capped at 200).
pub fn list_sessions(home: &Path, provider: Provider) -> Vec<CliSession> {
    let dir = agent_dir(home, provider);
    let mut files: Vec<(PathBuf, u64, u64, String)> = Vec::new();
    match provider {
        Provider::Pi => {
            let root = dir.join("sessions");
            if let Ok(entries) = fs::read_dir(&root) {
                for entry in entries.flatten() {
                    let project_dir = entry.path();
                    if !project_dir.is_dir() {
                        continue;
                    }
                    let project = entry.file_name().to_string_lossy().to_string();
                    let mut local: Vec<(PathBuf, u64, u64, String)> = Vec::new();
                    collect_session_files(&project_dir, 1, &mut local, "jsonl");
                    for (path, size, modified, _) in local {
                        files.push((path, size, modified, project.clone()));
                    }
                }
            }
        }
        Provider::Codex => {
            collect_session_files(&dir.join("sessions"), 4, &mut files, "jsonl");
        }
        _ => {
            let tmp = dir.join("tmp");
            if let Ok(entries) = fs::read_dir(&tmp) {
                for entry in entries.flatten() {
                    let hash_dir = entry.path();
                    if !hash_dir.is_dir() {
                        continue;
                    }
                    let project = entry.file_name().to_string_lossy().to_string();
                    let mut local: Vec<(PathBuf, u64, u64, String)> = Vec::new();
                    collect_session_files(&hash_dir.join("chats"), 3, &mut local, "jsonl");
                    for (path, size, modified, _) in local {
                        files.push((path, size, modified, project.clone()));
                    }
                }
            }
        }
    }
    files.sort_by(|a, b| b.2.cmp(&a.2).then(b.1.cmp(&a.1)));
    files
        .into_iter()
        .take(MAX_SESSION_FILES)
        .map(|(path, size, modified, project)| {
            let id = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().to_string())
                .unwrap_or_default();
            let preview = session_preview(provider, &path);
            CliSession {
                id,
                project,
                size,
                modified,
                preview,
                path,
            }
        })
        .collect()
}

/// 递归收集会话文件（限制深度与数量）。
/// Recursively collects session files (depth and count capped).
fn collect_session_files(
    dir: &Path,
    depth: usize,
    out: &mut Vec<(PathBuf, u64, u64, String)>,
    extension: &str,
) {
    if depth == 0 || out.len() >= MAX_SESSION_FILES * 2 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_session_files(&path, depth - 1, out, extension);
        } else if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
        {
            let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
            let modified = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|delta| delta.as_secs())
                .unwrap_or(0);
            out.push((path, size, modified, String::new()));
        }
    }
}

/// 解析会话文件首条用户消息作为预览。
/// Extracts the first user message of a session file as its preview.
fn session_preview(provider: Provider, path: &Path) -> String {
    let Ok(text) = fs::read_to_string(path) else {
        return String::new();
    };
    for line in text.lines().take(200) {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if let Some(entry) = transcript_from_line(provider, &value) {
            let content = entry.content.trim().to_string();
            if !content.is_empty() && entry.role == "user" {
                return lac::truncate_chars(&content, PREVIEW_CHARS);
            }
        }
    }
    String::new()
}

/// 读取一个会话文件的对话记录（最多 200 条）。
/// Reads the transcript of one session file (capped at 200 entries).
pub fn read_session(provider: Provider, path: &Path) -> Vec<CliTranscriptEntry> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in text.lines() {
        if out.len() >= MAX_TRANSCRIPT_ENTRIES {
            break;
        }
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if let Some(entry) = transcript_from_line(provider, &value) {
            out.push(entry);
        }
    }
    out
}

/// 把一行 JSONL 转为对话记录条目（按 CLI 格式分派）。
/// Converts one JSONL line into a transcript entry (dispatched per CLI format).
fn transcript_from_line(provider: Provider, value: &Value) -> Option<CliTranscriptEntry> {
    match provider {
        Provider::Pi => pi_transcript(value),
        Provider::Codex => codex_transcript(value),
        _ => gemini_transcript(value),
    }
}

/// 解析 Pi 会话行（type = message / bashExecution）。
/// Parses a Pi session line (type = message / bashExecution).
fn pi_transcript(value: &Value) -> Option<CliTranscriptEntry> {
    let kind = value.get("type")?.as_str()?;
    match kind {
        "message" => {
            let message = value.get("message")?;
            let role = message.get("role")?.as_str()?.to_string();
            let role = match role.as_str() {
                "toolResult" => "tool".to_string(),
                other => other.to_string(),
            };
            let mut content = String::new();
            let mut calls = Vec::new();
            match message.get("content") {
                Some(Value::String(text)) => content = text.clone(),
                Some(Value::Array(blocks)) => {
                    for block in blocks {
                        match block.get("type").and_then(Value::as_str) {
                            Some("text") => {
                                if let Some(text) = block.get("text").and_then(Value::as_str) {
                                    if !content.is_empty() {
                                        content.push('\n');
                                    }
                                    content.push_str(text);
                                }
                            }
                            Some("toolCall") => {
                                let name =
                                    block.get("name").and_then(Value::as_str).unwrap_or("tool");
                                calls.push(name.to_string());
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
            Some(CliTranscriptEntry {
                role,
                content,
                calls,
            })
        }
        "bashExecution" => Some(CliTranscriptEntry {
            role: "shell".to_string(),
            content: value
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            calls: Vec::new(),
        }),
        _ => None,
    }
}

/// 解析 Codex 会话行（event_msg 的用户 / 助手消息与 response_item 的函数调用）。
/// Parses a Codex session line (event_msg user / agent messages and response_item function calls).
fn codex_transcript(value: &Value) -> Option<CliTranscriptEntry> {
    let kind = value.get("type")?.as_str()?;
    let payload = value.get("payload")?;
    match kind {
        "event_msg" => {
            let event = payload.get("type")?.as_str()?;
            match event {
                "user_message" => Some(CliTranscriptEntry {
                    role: "user".to_string(),
                    content: payload
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    calls: Vec::new(),
                }),
                "agent_message" => Some(CliTranscriptEntry {
                    role: "assistant".to_string(),
                    content: payload
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    calls: Vec::new(),
                }),
                _ => None,
            }
        }
        "response_item" => {
            let item = payload.get("type")?.as_str()?;
            if item == "function_call" {
                let name = payload
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("tool");
                let args = payload
                    .get("arguments")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                Some(CliTranscriptEntry {
                    role: "tool".to_string(),
                    content: lac::truncate_chars(&format!("{name}({args})"), PREVIEW_CHARS),
                    calls: Vec::new(),
                })
            } else if item == "message" {
                let role = payload
                    .get("role")
                    .and_then(Value::as_str)
                    .unwrap_or("user")
                    .to_string();
                let content = flatten_json_text(payload.get("content"));
                Some(CliTranscriptEntry {
                    role,
                    content,
                    calls: Vec::new(),
                })
            } else {
                None
            }
        }
        _ => None,
    }
}

/// 解析 Gemini 会话行（含 role 的对象；文本取 text 或展平 content）。
/// Parses a Gemini session line (objects with a role; text from `text` or flattened `content`).
fn gemini_transcript(value: &Value) -> Option<CliTranscriptEntry> {
    let role = value.get("role").and_then(Value::as_str)?;
    let content = if let Some(text) = value.get("text").and_then(Value::as_str) {
        text.to_string()
    } else {
        let flattened = flatten_json_text(value.get("content"));
        if flattened.is_empty() {
            flatten_json_text(value.get("parts"))
        } else {
            flattened
        }
    };
    Some(CliTranscriptEntry {
        role: match role {
            "model" => "assistant".to_string(),
            other => other.to_string(),
        },
        content,
        calls: Vec::new(),
    })
}

/// 递归展平 JSON 结构中的全部 text 字段。
/// Recursively flattens every `text` field inside a JSON structure.
fn flatten_json_text(value: Option<&Value>) -> String {
    let Some(value) = value else {
        return String::new();
    };
    match value {
        Value::String(text) => text.clone(),
        Value::Array(items) => items
            .iter()
            .filter_map(|item| {
                let text = flatten_json_text(Some(item));
                if text.is_empty() { None } else { Some(text) }
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Object(map) => {
            if let Some(text) = map.get("text").and_then(Value::as_str) {
                text.to_string()
            } else {
                map.values()
                    .filter_map(|item| {
                        let text = flatten_json_text(Some(item));
                        if text.is_empty() { None } else { Some(text) }
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
        _ => String::new(),
    }
}

/// 删除一个会话文件（路径必须位于 sessions / chats 目录之下）。
/// Deletes one session file (the path must live under sessions / chats).
pub fn delete_session(path: &Path) -> Result<(), String> {
    let allowed = path.components().any(|component| {
        let name = component.as_os_str().to_string_lossy().to_ascii_lowercase();
        matches!(name.as_str(), "sessions" | "chats")
    });
    if !allowed || !path.is_file() {
        return Err(i18n::t("只能删除 sessions / chats 目录下的会话文件。").to_string());
    }
    fs::remove_file(path).map_err(|err| ctrf!("删除失败：{}", err))
}

// ---------- 运行日志 ----------

/// 一个日志文件条目。
/// One log file entry.
#[derive(Clone)]
pub struct CliLogFile {
    /// 文件名。
    /// File name.
    pub name: String,
    /// 文件路径。
    /// File path.
    pub path: PathBuf,
    /// 文件大小（字节）。
    /// File size in bytes.
    pub size: u64,
}

/// 日志目录汇总。
/// Log directory summary.
#[derive(Default)]
pub struct CliLogSummary {
    /// 日志目录（无可写日志目录时为空）。
    /// Log directory (empty when the CLI has none).
    pub dir: String,
    /// 文件数量。
    /// File count.
    pub files: usize,
    /// 总字节数。
    /// Total bytes.
    pub bytes: u64,
    /// 该 CLI 是否有固定日志目录。
    /// Whether the CLI has a fixed log directory.
    pub available: bool,
}

/// 返回该 CLI 的日志目录（Pi 为 logs，Codex 为 log，Gemini 无固定目录）。
/// Returns the CLI's log directory (Pi: logs, Codex: log, Gemini: none).
pub fn log_dir(home: &Path, provider: Provider) -> Option<PathBuf> {
    let dir = agent_dir(home, provider);
    match provider {
        Provider::Pi => Some(dir.join("logs")),
        Provider::Codex => Some(dir.join("log")),
        _ => None,
    }
}

/// 汇总该 CLI 的日志文件。
/// Summarizes the CLI's log files.
pub fn log_summary(home: &Path, provider: Provider) -> CliLogSummary {
    let Some(dir) = log_dir(home, provider) else {
        return CliLogSummary::default();
    };
    let files = log_files(&dir);
    let bytes = files.iter().map(|file| file.size).sum();
    CliLogSummary {
        dir: dir.display().to_string(),
        files: files.len(),
        bytes,
        available: true,
    }
}

/// 列出日志目录中的 .log / .jsonl 文件（按修改时间倒序）。
/// Lists .log / .jsonl files in the log dir (newest first).
fn log_files(dir: &Path) -> Vec<CliLogFile> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<(PathBuf, u64, u64)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.ends_with(".log") && !name.ends_with(".jsonl") {
            continue;
        }
        let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
        let modified = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|delta| delta.as_secs())
            .unwrap_or(0);
        out.push((path, size, modified));
    }
    out.sort_by_key(|entry| std::cmp::Reverse(entry.2));
    out.into_iter()
        .take(50)
        .map(|(path, size, _)| CliLogFile {
            name: path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default(),
            path,
            size,
        })
        .collect()
}

/// 列出该 CLI 的日志文件。
/// Lists the CLI's log files.
pub fn list_log_files(home: &Path, provider: Provider) -> Vec<CliLogFile> {
    match log_dir(home, provider) {
        Some(dir) => log_files(&dir),
        None => Vec::new(),
    }
}

/// 读取日志文件尾部（最多 48 KiB）。
/// Reads the tail of a log file (up to 48 KiB).
pub fn read_log_tail(path: &Path) -> String {
    let Ok(meta) = fs::metadata(path) else {
        return String::new();
    };
    if meta.len() > SESSION_MAX_BYTES {
        return String::new();
    }
    let Ok(text) = fs::read_to_string(path) else {
        return String::new();
    };
    if text.len() > LOG_TAIL_BYTES {
        let mut start = text.len() - LOG_TAIL_BYTES;
        while start < text.len() && !text.is_char_boundary(start) {
            start += 1;
        }
        return format!("…（已截断，仅显示尾部）\n{}", &text[start..]);
    }
    text
}

/// 清空该 CLI 的日志文件（删除目录内全部 .log / .jsonl），返回删除数量。
/// Clears the CLI's log files (removes all .log / .jsonl in the dir); returns the count.
pub fn clear_logs(home: &Path, provider: Provider) -> Result<usize, String> {
    let Some(dir) = log_dir(home, provider) else {
        return Ok(0);
    };
    let mut removed = 0;
    for file in log_files(&dir) {
        match fs::remove_file(&file.path) {
            Ok(()) => removed += 1,
            Err(err) => return Err(ctrf!("删除 {} 失败：{}", file.path.display(), err)),
        }
    }
    Ok(removed)
}

/// 把字节数格式化为易读大小（B / KB / MB）。
/// Formats a byte count as a human-readable size (B / KB / MB).
pub fn human_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

/// 把 Unix 秒格式化为本地时间文本（用于会话列表）。
/// Formats Unix seconds as local time text (for session lists).
pub fn format_time(unix: u64) -> String {
    if unix == 0 {
        return String::new();
    }
    let Some(offset) = time_offset_secs() else {
        return String::new();
    };
    let secs = unix as i64 + offset;
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let (hour, minute, second) = (rest / 3600, (rest % 3600) / 60, rest % 60);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
}

/// 读取本地时区相对 UTC 的偏移秒数。
/// Reads the local timezone offset from UTC in seconds.
fn time_offset_secs() -> Option<i64> {
    // 通过 shell `date +%z` 获取偏移会引入子进程依赖；这里用当前时间与 UTC 的差值估算不可行，
    // 改为直接读取 TZ 环境变量不可靠，因此退化为返回 None（显示原始秒数不可取，采用本地 date 命令）。
    let output = std::process::Command::new("date")
        .arg("+%z")
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if !(text.len() == 5 && (text.starts_with('+') || text.starts_with('-'))) {
        return None;
    }
    let hours: i64 = text[1..3].parse().ok()?;
    let minutes: i64 = text[3..5].parse().ok()?;
    let sign = if text.starts_with('-') { -1 } else { 1 };
    Some(sign * (hours * 3600 + minutes * 60))
}

/// 把自 1970-01-01 起的天数转换为 (年, 月, 日)。
/// Converts days since 1970-01-01 into (year, month, day).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((if m <= 2 { y + 1 } else { y }), m, d)
}

// ---------- 测试 ----------

#[cfg(test)]
mod tests {
    use super::*;

    /// 构造临时目录。
    /// Creates a temporary directory.
    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("isme-cli-center-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn json_settings_round_trip_preserves_keys_and_order() {
        let text = "{\n  \"general\": { \"vimMode\": false, \"keepMe\": 1 },\n  \"model\": { \"name\": \"gemini-2.5-pro\" },\n  \"custom\": true\n}\n";
        let parsed = parse_settings(Provider::Gemini, text);
        let defs = fields(Provider::Gemini);
        assert_eq!(parsed.len(), defs.len());
        assert_eq!(parsed[0], "gemini-2.5-pro");
        assert_eq!(parsed[4], "false");
        let mut values = parsed.clone();
        values[3] = "true".to_string();
        values[1] = "100".to_string();
        values[2] = "auto_edit".to_string();
        let out = apply_settings(Provider::Gemini, text, &values).unwrap();
        let root: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            root["general"]["checkpointing"]["enabled"],
            Value::Bool(true)
        );
        assert_eq!(root["general"]["keepMe"], Value::from(1));
        assert_eq!(root["model"]["maxSessionTurns"], Value::from(100));
        assert_eq!(root["general"]["defaultApprovalMode"], "auto_edit");
        assert_eq!(root["custom"], Value::Bool(true));
        let keys: Vec<&String> = root.as_object().unwrap().keys().collect();
        assert_eq!(keys[0], "general");
        assert_eq!(keys[1], "model");
        assert_eq!(keys[2], "custom");
        // 空串删除键。
        // Blank removes the key.
        values[0] = String::new();
        let out = apply_settings(Provider::Gemini, &out, &values).unwrap();
        let root: Value = serde_json::from_str(&out).unwrap();
        assert!(root["model"].get("name").is_none());
    }

    #[test]
    fn codex_toml_round_trip_preserves_comments_and_validates() {
        let text = "# codex config\nmodel = \"gpt-5.1-codex\"\n# keep\n\n[sandbox_workspace_write]\nnetwork_access = false\n";
        let parsed = parse_settings(Provider::Codex, text);
        assert_eq!(parsed[0], "gpt-5.1-codex");
        assert_eq!(parsed[2], "");
        let mut values = parsed.clone();
        values[2] = "never".to_string();
        values[3] = "workspace-write".to_string();
        values[6] = "200000".to_string();
        values[11] = "true".to_string();
        let out = apply_settings(Provider::Codex, text, &values).unwrap();
        assert!(out.contains("# codex config"));
        assert!(out.contains("# keep"));
        assert!(out.contains("approval_policy = \"never\""));
        assert!(out.contains("sandbox_mode = \"workspace-write\""));
        assert!(out.contains("model_context_window = 200000"));
        assert!(out.contains("disable_response_storage = true"));
        assert!(out.contains("[sandbox_workspace_write]"));
        // 非法枚举被拒绝。
        // Invalid enum values are rejected.
        values[2] = "sometimes".to_string();
        assert!(apply_settings(Provider::Codex, text, &values).is_err());
        values[2] = "never".to_string();
        values[6] = "abc".to_string();
        assert!(apply_settings(Provider::Codex, text, &values).is_err());
    }

    #[test]
    fn config_validate_and_save_round_trip() {
        let home = temp_dir("config");
        let text = "{\"model\": {\"name\": \"m1\"}}";
        let path = save_config(&home, Provider::Gemini, text).unwrap();
        assert_eq!(path, config_path(&home, Provider::Gemini));
        assert_eq!(load_config(&home, Provider::Gemini).as_deref(), Some(text));
        // 坏 JSON 被拒绝。
        // Broken JSON is rejected.
        assert!(save_config(&home, Provider::Gemini, "{oops").is_err());
        let toml_path = save_config(&home, Provider::Codex, "model = \"m\"\n").unwrap();
        assert!(toml_path.ends_with("config.toml"));
        assert!(save_config(&home, Provider::Codex, "model =\n").is_err());
    }

    #[test]
    fn exts_scan_read_and_delete() {
        let home = temp_dir("exts");
        let skills = home.join(".pi/agent/skills");
        fs::create_dir_all(skills.join("deploy-check")).unwrap();
        fs::write(
            skills.join("deploy-check/SKILL.md"),
            "---\nname: deploy-check\ndescription: 检查部署状态\n---\n\n# 正文\n",
        )
        .unwrap();
        let builtin = home.join(".agents/skills/.system/cache");
        fs::create_dir_all(&builtin).unwrap();
        let exts = scan_exts(&home, Provider::Pi);
        assert_eq!(exts.len(), 1);
        assert_eq!(exts[0].name, "deploy-check");
        assert!(exts[0].description.contains("部署"));
        assert!(read_ext(&exts[0]).unwrap().contains("正文"));
        // prompts 仅对 Codex 扫描。
        // Prompts are scanned for Codex only.
        let codex_prompts = home.join(".codex/prompts");
        fs::create_dir_all(&codex_prompts).unwrap();
        fs::write(
            codex_prompts.join("draftpr.md"),
            "---\ndescription: 起草 PR\n---\n\n内容\n",
        )
        .unwrap();
        let exts = scan_exts(&home, Provider::Codex);
        assert!(
            exts.iter()
                .any(|ext| ext.name == "draftpr" && ext.kind == "提示词")
        );
        delete_ext(&exts[0]).unwrap();
        assert!(!exts[0].path.exists());
    }

    #[test]
    fn sessions_scan_parse_and_delete() {
        let home = temp_dir("sessions");
        let dir = home.join(".pi/agent/sessions/--Users-alice-demo--");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("2026-01-02T03-04-05-000Z_abcd1234.jsonl");
        fs::write(
            &file,
            "{\"type\":\"session\",\"id\":\"s1\",\"cwd\":\"/Users/alice/demo\"}\n\
             {\"type\":\"message\",\"message\":{\"role\":\"user\",\"content\":\"帮我修 bug\"}}\n\
             {\"type\":\"message\",\"message\":{\"role\":\"assistant\",\"content\":[{\"type\":\"text\",\"text\":\"好的\"},{\"type\":\"toolCall\",\"id\":\"1\",\"name\":\"read\"}]}}\n",
        )
        .unwrap();
        let sessions = list_sessions(&home, Provider::Pi);
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].project, "--Users-alice-demo--");
        assert!(sessions[0].preview.contains("帮我修 bug"));
        let entries = read_session(Provider::Pi, &sessions[0].path);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].role, "user");
        assert_eq!(entries[1].calls, vec!["read".to_string()]);
        delete_session(&sessions[0].path).unwrap();
        assert!(!file.exists());
        // Codex 会话按日期分层。
        // Codex sessions nest by date.
        let codex_dir = home.join(".codex/sessions/2026/05/28");
        fs::create_dir_all(&codex_dir).unwrap();
        fs::write(
            codex_dir.join("rollout-x.jsonl"),
            "{\"timestamp\":\"t\",\"type\":\"event_msg\",\"payload\":{\"type\":\"user_message\",\"message\":\"hi\"}}\n\
             {\"type\":\"event_msg\",\"payload\":{\"type\":\"agent_message\",\"message\":\"hello\"}}\n",
        )
        .unwrap();
        let sessions = list_sessions(&home, Provider::Codex);
        assert_eq!(sessions.len(), 1);
        let entries = read_session(Provider::Codex, &sessions[0].path);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].role, "assistant");
    }

    #[test]
    fn logs_summary_clear_and_tail() {
        let home = temp_dir("logs");
        let dir = home.join(".codex/log");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("codex-tui.log"), "line1\nline2\n").unwrap();
        let summary = log_summary(&home, Provider::Codex);
        assert!(summary.available);
        assert_eq!(summary.files, 1);
        let files = list_log_files(&home, Provider::Codex);
        assert_eq!(files.len(), 1);
        assert!(read_log_tail(&files[0].path).contains("line2"));
        assert_eq!(clear_logs(&home, Provider::Codex).unwrap(), 1);
        assert!(list_log_files(&home, Provider::Codex).is_empty());
        // Gemini 无固定日志目录。
        // Gemini has no fixed log directory.
        assert!(!log_summary(&home, Provider::Gemini).available);
        assert_eq!(clear_logs(&home, Provider::Gemini).unwrap(), 0);
    }
}
