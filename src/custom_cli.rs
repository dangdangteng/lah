//! 声明式自定义 CLI 适配器：无需改 Rust 代码即可接入任意非交互 CLI。
//! Declarative custom CLI adapter: attach any non-interactive CLI without editing Rust code.

use crate::config;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;

/// Current schema version of custom_clis.json.
pub const CUSTOM_CLIS_VERSION: u32 = 1;
/// File name inside the private configuration directory.
pub const CUSTOM_CLIS_FILE_NAME: &str = "custom_clis.json";
/// Maximum number of custom CLI specifications.
pub const MAX_SPECS: usize = 30;
/// Maximum command length.
pub const MAX_COMMAND_CHARS: usize = 512;
/// Maximum argument template length.
pub const MAX_TEMPLATE_CHARS: usize = 2_000;

/// How the task prompt is delivered to a custom CLI.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptMode {
    /// Append the prompt as the last positional argument.
    #[default]
    Arg,
    /// Write the prompt to stdin and close the pipe.
    Stdin,
}

/// One declarative custom CLI definition.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CustomCliSpec {
    /// Stable unique identifier.
    #[serde(default)]
    pub id: String,
    /// Human-readable name shown on the create page.
    #[serde(default)]
    pub name: String,
    /// Executable path or command name.
    #[serde(default)]
    pub command: String,
    /// Argument template supporting {model}, {system}, {max_turns}, {extra_args}, {prompt}.
    #[serde(default)]
    pub args_template: String,
    /// Whether the prompt is passed as an argument or via stdin.
    #[serde(default)]
    pub prompt_mode: PromptMode,
    /// Flag preceding the model value, e.g. --model.
    #[serde(default)]
    pub model_flag: String,
    /// Flag preceding the system prompt, e.g. --append-system-prompt.
    #[serde(default)]
    pub system_prompt_flag: String,
    /// Flag preceding the max-turns value, e.g. --max-turns.
    #[serde(default)]
    pub max_turns_flag: String,
    /// Whether the bot's model field is enabled for this CLI.
    #[serde(default)]
    pub supports_model: bool,
    /// Whether the bot's system prompt field is enabled for this CLI.
    #[serde(default)]
    pub supports_system_prompt: bool,
    /// Whether the bot's max-turns field is enabled for this CLI.
    #[serde(default)]
    pub supports_max_turns: bool,
    /// Unix seconds when created.
    #[serde(default)]
    pub created_at: u64,
}

/// Root structure persisted to custom_clis.json.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CustomClisFile {
    /// Schema version.
    #[serde(default = "default_version")]
    pub version: u32,
    /// Declared CLI specifications.
    #[serde(default)]
    pub specs: Vec<CustomCliSpec>,
}

/// 反序列化时默认结构版本号。
/// Default schema version for deserialization.
fn default_version() -> u32 {
    CUSTOM_CLIS_VERSION
}

impl Default for CustomClisFile {
    /// 创建空的自定义 CLI 列表。
    /// Creates an empty custom CLI list.
    fn default() -> Self {
        Self {
            version: CUSTOM_CLIS_VERSION,
            specs: Vec::new(),
        }
    }
}

/// 返回 custom_clis.json 的完整路径。
/// Returns the full path of custom_clis.json.
pub fn custom_clis_path() -> Result<std::path::PathBuf, String> {
    Ok(config::config_dir()?.join(CUSTOM_CLIS_FILE_NAME))
}

/// 从配置目录读取 custom_clis.json，损坏时回退为空且不覆盖原文件。
/// Loads custom_clis.json from the config directory, falling back to empty on errors.
pub fn load_custom_clis(dir: &Path) -> CustomClisFile {
    let path = dir.join(CUSTOM_CLIS_FILE_NAME);
    let mut file = match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str::<CustomClisFile>(&text).unwrap_or_default(),
        Err(_) => CustomClisFile::default(),
    };
    sanitize(&mut file);
    file
}

/// 原子写入 custom_clis.json（0700 目录 + 0600 文件）。
/// Atomically writes custom_clis.json with private permissions.
pub fn save_custom_clis(dir: &Path, file: &CustomClisFile) -> Result<(), String> {
    let mut clean = file.clone();
    sanitize(&mut clean);
    let text = serde_json::to_string_pretty(&clean).map_err(|err| err.to_string())?;
    config::write_private_json(dir, CUSTOM_CLIS_FILE_NAME, &text)
}

/// 清洗自定义 CLI 列表：补 ID、裁剪长度、去重与数量上限。
/// Sanitizes custom CLI specs: repairs ids, caps lengths, deduplicates and limits count.
pub fn sanitize(file: &mut CustomClisFile) {
    file.version = CUSTOM_CLIS_VERSION;
    let mut ids = BTreeSet::new();
    for spec in &mut file.specs {
        if spec.id.trim().is_empty() || !ids.insert(spec.id.clone()) {
            loop {
                let candidate = config::new_session_id();
                if ids.insert(candidate.clone()) {
                    spec.id = candidate;
                    break;
                }
            }
        }
        spec.name = config::clip_chars(spec.name.trim(), 80);
        spec.command = config::clip_chars(spec.command.trim(), MAX_COMMAND_CHARS);
        spec.args_template = config::clip_chars(spec.args_template.trim(), MAX_TEMPLATE_CHARS);
        spec.model_flag = config::clip_chars(spec.model_flag.trim(), 80);
        spec.system_prompt_flag = config::clip_chars(spec.system_prompt_flag.trim(), 80);
        spec.max_turns_flag = config::clip_chars(spec.max_turns_flag.trim(), 80);
        if spec.created_at == 0 {
            spec.created_at = crate::tasks::unix_now();
        }
    }
    file.specs.truncate(MAX_SPECS);
}

/// 校验一条自定义 CLI 声明是否合法。
/// Validates one custom CLI specification.
pub fn validate_spec(spec: &CustomCliSpec) -> Result<(), String> {
    if spec.name.trim().is_empty() {
        return Err("自定义 CLI 名称不能为空".to_string());
    }
    if spec.command.trim().is_empty() {
        return Err("自定义 CLI 命令不能为空".to_string());
    }
    if spec.command.chars().any(|ch| ch.is_control()) {
        return Err("自定义 CLI 命令不能包含控制字符".to_string());
    }
    if spec.args_template.chars().any(|ch| ch.is_control()) {
        return Err("参数模板不能包含控制字符".to_string());
    }
    for flag in [
        &spec.model_flag,
        &spec.system_prompt_flag,
        &spec.max_turns_flag,
    ] {
        if flag.chars().any(|ch| ch.is_control()) {
            return Err("参数标志不能包含控制字符".to_string());
        }
    }
    Ok(())
}

/// 按 ID 查找一条自定义 CLI 声明（读取磁盘上的轻量配置）。
/// Looks up a custom CLI specification by id from the private config directory.
pub fn find_spec(id: &str) -> Option<CustomCliSpec> {
    if id.trim().is_empty() {
        return None;
    }
    let dir = config::config_dir().ok()?;
    let file = load_custom_clis(&dir);
    file.specs.into_iter().find(|spec| spec.id == id)
}
