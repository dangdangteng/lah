use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::thread;
use std::time::Duration;

use async_channel::{Receiver, Sender, unbounded};

use crate::config::{self, BotConfig, Provider};
use crate::stream::{Activity, StreamDecoder, StreamFormat, StreamItem};

/// Upper bound for stdout forwarded to the UI per run. Large enough for normal
/// CLI answers, small enough that a runaway process cannot exhaust memory.
pub const STDOUT_CAP: usize = 512 * 1024;
/// Upper bound for stderr diagnostics kept per run.
pub const STDERR_CAP: usize = 64 * 1024;
/// Upper bound for reasoning text forwarded to the UI per run.
pub const THINKING_CAP: usize = 128 * 1024;
/// Raw structured stdout bytes read per run before parsing stops.
pub const STRUCTURED_RAW_CAP: usize = 8 * 1024 * 1024;
/// Diagnostic lines decoded from a structured stream are capped separately.
pub const STRUCTURED_LOG_CAP: usize = 16 * 1024;

const BUNDLED_DSH: &str =
    "/Applications/DeepSeek Harness.app/Contents/Resources/runtime/cli/bin/dsh";

#[derive(Clone, Debug)]
pub struct CliDetection {
    pub found: bool,
    pub resolved: Option<PathBuf>,
    pub detail: String,
}

/// 探测指定 CLI 是否可用并返回检测结果。
/// Probes whether the given CLI is available and returns the detection result.
pub fn detect(provider: Provider, command: &str) -> CliDetection {
    match resolve_command(provider, command) {
        Ok(path) => CliDetection {
            found: true,
            resolved: Some(path.clone()),
            detail: path.display().to_string(),
        },
        Err(err) => CliDetection {
            found: false,
            resolved: None,
            detail: err,
        },
    }
}

/// 检测一个已配置机器人的 CLI：远程机器人直接视为就绪并给出目标主机，本地机器人探测可执行文件。
/// Detection for a configured bot: remote (SSH) bots report ready with the target host, local bots probe the local executable.
pub fn detect_bot(bot: &BotConfig) -> CliDetection {
    if bot.provider.is_leader() {
        return CliDetection {
            found: true,
            resolved: None,
            detail: "分组记录 · 不连接 CLI".to_string(),
        };
    }
    if bot.is_remote() {
        return CliDetection {
            found: true,
            resolved: None,
            detail: format!("SSH · {}", bot.ssh_host.trim()),
        };
    }
    detect(bot.provider, &bot.command)
}

/// 判断路径是否为存在的可执行文件。
/// Whether `path` is an existing executable file.
fn is_executable_file(path: &Path) -> bool {
    match std::fs::metadata(path) {
        Ok(meta) => meta.is_file() && (meta.permissions().mode() & 0o111 != 0),
        Err(_) => false,
    }
}

/// 返回常见 CLI 安装位置的额外搜索目录。
/// Extra directories searched for CLIs (common install locations).
fn extra_path_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = config::home_dir() {
        dirs.push(home.join(".pi/agent/bin"));
        dirs.push(home.join(".local/bin"));
        dirs.push(home.join("bin"));
        dirs.push(home.join(".qoder-cn/bin"));
        dirs.push(home.join(".claude/local"));
        dirs.push(home.join(".opencode/bin"));
        dirs.push(home.join(".kimi/bin"));
        dirs.push(home.join(".cursor/bin"));
    }
    dirs.push(PathBuf::from("/opt/homebrew/bin"));
    dirs.push(PathBuf::from("/usr/local/bin"));
    dirs.push(PathBuf::from("/opt/local/bin"));
    dirs
}

/// Marker present in directories injected by the IDE/agent sandbox runtime.
const SANDBOX_SHIM_MARKER: &str = "sandbox-center-runtime-kit";

/// 返回进程 `PATH` 环境变量中列出的目录。
/// Directories listed in the process `PATH` environment variable.
fn env_path_dirs() -> Vec<PathBuf> {
    match std::env::var_os("PATH") {
        Some(path) => std::env::split_paths(&path)
            .filter(|p| !p.as_os_str().is_empty())
            // Drop sandbox shim directories (brokered-bin, safe-bin): their
            // wrappers talk to a broker session that is already closed.
            .filter(|p| !p.to_string_lossy().contains(SANDBOX_SHIM_MARKER))
            .collect(),
        None => Vec::new(),
    }
}

/// 返回合并后的搜索路径：进程 `PATH` 加上常见安装位置。
/// Merged search path: the process `PATH` plus well-known CLI install locations.
pub fn augmented_path_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for dir in extra_path_dirs().into_iter().chain(env_path_dirs()) {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// 把搜索目录拼成 `PATH` 字符串。
/// Joins the augmented search directories into one `PATH` string.
pub fn augmented_path() -> String {
    let dirs = augmented_path_dirs();
    match std::env::join_paths(&dirs) {
        Ok(joined) => joined.to_string_lossy().into_owned(),
        Err(_) => dirs
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(":"),
    }
}

/// 一键安装输出摘要保留的最大字符数。
/// Maximum number of characters kept in a one-click install output summary.
pub const INSTALL_OUTPUT_CHARS: usize = 4000;

/// 一次 CLI 一键安装命令的执行结果。
/// Result of running a one-click CLI install command.
#[derive(Clone, Debug)]
pub struct InstallResult {
    pub success: bool,
    pub code: Option<i32>,
    pub output: String,
}

/// 保留文本末尾最多 `max_chars` 个字符（用于安装输出摘要）。
/// Keeps at most the last `max_chars` characters of text (for the install output summary).
fn tail_chars(text: &str, max_chars: usize) -> String {
    let total = text.chars().count();
    if total <= max_chars {
        return text.to_string();
    }
    let skip = total - max_chars;
    let tail: String = text.chars().skip(skip).collect();
    format!("…{}", tail.trim_start())
}

/// 在后台执行指定 CLI 的官方安装命令并返回退出状态与输出摘要。
/// Runs the provider's official install command in the background and returns its exit status and output summary.
pub fn install_cli(provider: Provider) -> Result<InstallResult, String> {
    let command = provider.install_command();
    if command.trim().is_empty() {
        return Err(format!(
            "{} 暂不支持一键安装，请参考安装说明手动安装。",
            provider.label()
        ));
    }
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c").arg(command);
    cmd.current_dir(config::home_dir().unwrap_or_else(|| PathBuf::from(".")));
    cmd.env("PATH", augmented_path());
    strip_injected_env(&mut cmd);
    cmd.stdin(Stdio::null());
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());
    cmd.process_group(0);
    let raw = cmd
        .output()
        .map_err(|err| format!("启动安装命令失败：{err}"))?;
    let stdout = String::from_utf8_lossy(&raw.stdout);
    let stderr = String::from_utf8_lossy(&raw.stderr);
    let mut combined = String::new();
    combined.push_str(&stdout);
    if !stderr.trim().is_empty() {
        if !combined.is_empty() && !combined.ends_with('\n') {
            combined.push('\n');
        }
        combined.push_str(&stderr);
    }
    let mut cleaner = Cleaner::default();
    let cleaned = cleaner.clean(&combined);
    let summary = tail_chars(cleaned.trim(), INSTALL_OUTPUT_CHARS);
    Ok(InstallResult {
        success: raw.status.success(),
        code: raw.status.code(),
        output: summary,
    })
}

/// 在增强后的搜索路径中解析 CLI 可执行文件。
/// Resolves the CLI executable in the augmented search path.
pub fn resolve_command(provider: Provider, command: &str) -> Result<PathBuf, String> {
    let raw = command.trim();
    if raw.is_empty() {
        return Err("未填写命令".to_string());
    }
    let expanded = config::expand_tilde(raw)?;
    if raw.contains('/') {
        let path = if expanded.is_absolute() {
            expanded
        } else {
            std::env::current_dir()
                .map_err(|e| format!("无法解析相对路径：{e}"))?
                .join(expanded)
        };
        if is_executable_file(&path) {
            return Ok(path);
        }
        return Err(format!("不可执行或不存在：{}", config::shorten_home(&path)));
    }

    let mut names = vec![raw.to_string()];
    if provider == Provider::Qoder {
        if raw == "qoderclicn" {
            names.push("qodercn".to_string());
        } else if raw == "qodercn" {
            names.push("qoderclicn".to_string());
        }
    }
    if provider == Provider::Cursor {
        if raw == "cursor-agent" {
            names.push("agent".to_string());
        } else if raw == "agent" {
            names.push("cursor-agent".to_string());
        }
    }
    if provider == Provider::WorkBuddy {
        if raw == "codebuddy" {
            names.push("cbc".to_string());
        } else if raw == "cbc" {
            names.push("codebuddy".to_string());
        }
    }

    let dirs = augmented_path_dirs();
    for name in &names {
        for dir in &dirs {
            let candidate = dir.join(name);
            if is_executable_file(&candidate) {
                return Ok(candidate);
            }
        }
    }

    if provider == Provider::Dsh && raw == "dsh" {
        let bundled = PathBuf::from(BUNDLED_DSH);
        if is_executable_file(&bundled) {
            return Ok(bundled);
        }
    }

    Err(format!(
        "未在 PATH 中找到 `{raw}`（已检查 ~/.pi/agent/bin、~/.local/bin、~/bin、~/.qoder-cn/bin、/opt/homebrew/bin、/usr/local/bin、/opt/local/bin 与当前 PATH）"
    ))
}

/// 用 shell 风格引号切分单行附加参数串。
/// Splits a single-line extra-arguments string using shell-like quoting.
pub fn split_args(input: &str) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;
    let mut chars = input.chars();

    while let Some(ch) = chars.next() {
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                } else if ch == '\\' && q == '"' {
                    match chars.next() {
                        Some(next) => current.push(next),
                        None => return Err("双引号内的转义不完整".to_string()),
                    }
                } else {
                    current.push(ch);
                }
            }
            None => {
                if ch == '\'' || ch == '"' {
                    quote = Some(ch);
                    in_token = true;
                } else if ch == '\\' {
                    match chars.next() {
                        Some(next) => {
                            current.push(next);
                            in_token = true;
                        }
                        None => return Err("额外参数末尾存在未完成的转义".to_string()),
                    }
                } else if ch.is_whitespace() {
                    if in_token {
                        args.push(std::mem::take(&mut current));
                        in_token = false;
                    }
                } else {
                    current.push(ch);
                    in_token = true;
                }
            }
        }
    }
    if quote.is_some() {
        return Err("额外参数中存在未闭合的引号".to_string());
    }
    if in_token {
        args.push(current);
    }
    Ok(args)
}

/// 判断字符串是否为合法的环境变量名。
/// Whether `key` is a valid environment variable name.
fn valid_env_key(key: &str) -> bool {
    let mut chars = key.chars();
    match chars.next() {
        Some(ch) if ch.is_ascii_alphabetic() || ch == '_' => {}
        _ => return false,
    }
    chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

/// 解析 `KEY=VALUE; KEY2=VALUE2` 形式的环境变量串。
/// Parses `KEY=VALUE; KEY2=VALUE2` into key / value pairs.
pub fn parse_env(input: &str) -> Result<Vec<(String, String)>, String> {
    let mut envs = Vec::new();
    for (index, part) in input.split(';').enumerate() {
        let segment = part.trim();
        if segment.is_empty() {
            continue;
        }
        let Some((key, value)) = segment.split_once('=') else {
            return Err(format!(
                "环境变量第 {} 项缺少 '='（格式：KEY=VALUE; KEY2=VALUE2）",
                index + 1
            ));
        };
        let key = key.trim();
        if !valid_env_key(key) {
            return Err(format!(
                "环境变量名 `{key}` 不合法（仅支持字母、数字、下划线，且不能以数字开头）"
            ));
        }
        let value = value.trim();
        if value.contains('\0') {
            return Err(format!("环境变量 `{key}` 的值包含非法空字符"));
        }
        envs.push((key.to_string(), value.to_string()));
    }
    Ok(envs)
}

/// 规范化逗号分隔列表（去空白与空项）。
/// Normalises a comma-separated list (trims and drops empty items).
fn normalize_comma_list(input: &str) -> String {
    input
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(",")
}

/// 校验远程执行所需的 SSH 设置。
/// Validates SSH settings when the bot is configured for remote execution.
fn validate_remote(bot: &BotConfig) -> Result<(), String> {
    let host = bot.ssh_host.trim();
    if host.len() > 255 {
        return Err("SSH 主机过长（最多 255 个字符）".to_string());
    }
    if host.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(
            "SSH 主机格式不合法：请填写 user@host 或 ~/.ssh/config 中的别名（不能包含空白）"
                .to_string(),
        );
    }
    if host.starts_with('-') {
        return Err("SSH 主机不能以 `-` 开头".to_string());
    }
    let port = bot.ssh_port.trim();
    if !port.is_empty() {
        match port.parse::<u16>() {
            Ok(value) if value > 0 => {}
            _ => return Err("SSH 端口需为 1–65535 的整数".to_string()),
        }
    }
    let key = bot.ssh_key.trim();
    if !key.is_empty() {
        config::expand_tilde(key)?;
        if key.chars().any(|c| c.is_control()) {
            return Err("SSH 私钥路径包含非法控制字符".to_string());
        }
    }
    split_args(&bot.ssh_extra_args)?;
    let cwd = bot.cwd.trim();
    if cwd.is_empty() {
        return Err("远程工作目录不能为空".to_string());
    }
    if cwd.chars().any(|c| c.is_control()) {
        return Err("远程工作目录包含非法控制字符".to_string());
    }
    if bot.command.trim().is_empty() {
        return Err("远程命令不能为空".to_string());
    }
    if bot.command.chars().any(|c| c.is_control() || c == '\0') {
        return Err("远程命令包含非法控制字符".to_string());
    }
    Ok(())
}

/// 启动进程前校验机器人的全部可验证项。
/// Checks everything that can be validated before a process is spawned.
pub fn validate_bot(bot: &BotConfig) -> Result<(), String> {
    if bot.provider.is_leader() {
        return Err("Leader 机器人不连接 CLI，只记录分组对话".to_string());
    }
    let remote = bot.is_remote();
    if remote {
        validate_remote(bot)?;
    } else {
        let cwd = config::expand_tilde(&bot.cwd)?;
        if !cwd.is_dir() {
            return Err(format!("工作目录不存在或不是文件夹：{}", bot.cwd.trim()));
        }
    }
    parse_env(&bot.env)?;
    split_args(&bot.extra_args)?;

    if bot.provider == Provider::Custom {
        let spec = crate::custom_cli::find_spec(&bot.custom_cli_id)
            .ok_or_else(|| "未找到对应的自定义 CLI 声明".to_string())?;
        crate::custom_cli::validate_spec(&spec)?;
        if !bot.thinking.trim().is_empty() {
            return Err("自定义 CLI 不支持推理强度预设".to_string());
        }
        if !bot.permission_mode.trim().is_empty() || !bot.approval_policy.trim().is_empty() {
            return Err("自定义 CLI 不支持权限模式与审批策略".to_string());
        }
        if !spec.supports_model && !bot.model.trim().is_empty() {
            return Err("该自定义 CLI 未启用模型参数".to_string());
        }
        if !spec.supports_system_prompt && !bot.system_prompt.trim().is_empty() {
            return Err("该自定义 CLI 未启用系统提示词参数".to_string());
        }
        if !spec.supports_max_turns && !bot.max_turns.trim().is_empty() {
            return Err("该自定义 CLI 未启用最大轮数参数".to_string());
        }
        return Ok(());
    }

    let thinking = bot.thinking.trim();
    if !thinking.is_empty() && !bot.provider.thinking_levels().contains(&thinking) {
        return Err(format!(
            "{} 不支持推理强度 `{thinking}`",
            bot.provider.label()
        ));
    }
    let permission = bot.permission_mode.trim();
    if !permission.is_empty() && !bot.provider.permission_modes().contains(&permission) {
        return Err(format!(
            "{} 不支持权限模式 `{permission}`",
            bot.provider.label()
        ));
    }
    let approval = bot.approval_policy.trim();
    if !approval.is_empty() && !bot.provider.approval_policies().contains(&approval) {
        return Err(format!(
            "{} 不支持审批策略 `{approval}`",
            bot.provider.label()
        ));
    }
    if !["default", "read_only", "no_tools", "custom"].contains(&bot.tools_preset.as_str()) {
        return Err(format!("未知的工具预设 `{}`", bot.tools_preset));
    }

    let max_turns = bot.max_turns.trim();
    if !max_turns.is_empty() {
        if !bot.provider.supports_max_turns() {
            return Err(format!("{} 不支持“最大轮数”设置。", bot.provider.label()));
        }
        match max_turns.parse::<u32>() {
            Ok(n) if (1..=1000).contains(&n) => {}
            _ => return Err("最大轮数需为 1–1000 的整数".to_string()),
        }
    }

    for (label, value) in [
        ("命令", &bot.command),
        ("模型", &bot.model),
        ("推理强度", &bot.thinking),
        ("权限模式", &bot.permission_mode),
        ("审批策略", &bot.approval_policy),
        ("允许工具", &bot.tools_allow),
        ("禁止工具", &bot.tools_deny),
        ("系统提示词", &bot.system_prompt),
        ("角色", &bot.role),
        ("最大轮数", &bot.max_turns),
        ("额外参数", &bot.extra_args),
    ] {
        if value.contains('\0') {
            return Err(format!("{label} 包含非法空字符"));
        }
    }
    Ok(())
}

/// Remote execution details: the CLI runs on another host through SSH.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteSpec {
    /// Remote working directory as typed (supports `~`).
    pub cwd: String,
    /// Remote CLI argv: program followed by arguments (prompt excluded).
    pub argv: Vec<String>,
    /// Environment variables applied on the remote host via `env`.
    pub envs: Vec<(String, String)>,
    /// Append the task prompt as the last remote argument.
    pub prompt_arg: bool,
}

#[derive(Clone, Debug)]
pub struct Invocation {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// When true, the prompt is appended as the final argument (after `--`).
    pub prompt_arg: bool,
    /// When true, the prompt is written to the child's stdin instead.
    pub stdin_prompt: bool,
    pub cwd: PathBuf,
    pub envs: Vec<(String, String)>,
    /// How stdout is decoded. `Plain` keeps the raw passthrough pump.
    pub stream: StreamFormat,
    /// When set, `program`/`args` invoke `ssh` and the CLI runs remotely;
    /// `cwd`/`envs` describe the remote side and local process env stays clean.
    pub remote: Option<RemoteSpec>,
    /// Per-run timeout in seconds; zero means unlimited.
    pub timeout_secs: u64,
}

/// 按机器人配置构建结构化 CLI 调用。
/// Builds the structured CLI invocation for a bot.
pub fn build_invocation(bot: &BotConfig) -> Result<Invocation, String> {
    build_invocation_inner(bot, true)
}

/// 构建纯文本 stdout 的调用，供内部提示（Skill 精炼）自行解析原始答复。
/// Builds an invocation whose stdout stays plain text, used by internal prompts (skill distillation) that parse the raw answer themselves.
pub fn build_invocation_plain(bot: &BotConfig) -> Result<Invocation, String> {
    build_invocation_inner(bot, false)
}

/// 合并设置的全局环境变量与机器人自身环境变量（重名时机器人优先）。
/// Combines the Global Settings global environment variables with a bot's own env (`KEY=VALUE; KEY2=VALUE2`); the bot's value wins on duplicate keys.
pub fn merge_env(global_env: &str, bot_env: &str) -> Result<String, String> {
    let mut merged: Vec<(String, String)> = Vec::new();
    for source in [global_env, bot_env] {
        for (key, value) in parse_env(source)? {
            if let Some(slot) = merged.iter_mut().find(|(existing, _)| *existing == key) {
                slot.1 = value;
            } else {
                merged.push((key, value));
            }
        }
    }
    Ok(merged
        .into_iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join("; "))
}

/// 解析用于校验与单次运行的有效配置：本地机器人空 `cwd` 跟随设置默认项目目录，全局环境变量合并到机器人环境变量之下。
/// Resolves the effective bot config for validation and one run: a local bot with an empty `cwd` follows the Global Settings default project directory, and global env vars are merged under the bot's own env.
pub fn effective_bot(bot: &BotConfig, global: &config::GlobalFile) -> Result<BotConfig, String> {
    let mut out = bot.clone();
    if !out.is_remote() && out.cwd.trim().is_empty() {
        let fallback = global.default_cwd.trim();
        out.cwd = if fallback.is_empty() {
            config::default_cwd()
        } else {
            fallback.to_string()
        };
    }
    out.env = merge_env(&global.global_env, &out.env)?;
    Ok(out)
}

/// 在写入 `global.json` 前校验设置。
/// Validates the Global Settings before it is written to `global.json`.
pub fn validate_global(global: &config::GlobalFile) -> Result<(), String> {
    let cwd = global.default_cwd.trim();
    if cwd.is_empty() {
        return Err("默认项目目录不能为空".to_string());
    }
    if cwd.chars().any(|c| c.is_control()) {
        return Err("默认项目目录包含非法控制字符".to_string());
    }
    let path = config::expand_tilde(cwd)?;
    if !path.is_dir() {
        return Err(format!("默认项目目录不存在或不是文件夹：{cwd}"));
    }
    parse_env(&global.global_env)?;
    Ok(())
}

/// 共享调用构建器：按 provider 装配程序、参数、提示传递方式与流格式。
/// Shared invocation builder: assembles program, arguments, prompt delivery and stream format per provider.
/// 按声明式模板展开自定义 CLI 的参数（提示词始终由调用方经参数或 stdin 传入）。
/// Expands a custom CLI argument template; the prompt is always appended by the caller.
fn build_custom_args(
    bot: &BotConfig,
    spec: &crate::custom_cli::CustomCliSpec,
    extra: &[String],
) -> Result<(Vec<String>, bool, bool), String> {
    let model = bot.model.trim();
    let system_prompt = bot.system_prompt.trim();
    let max_turns = bot.max_turns.trim();
    let mut args = Vec::new();
    let mut saw_extra = false;
    for token in split_args(&spec.args_template)? {
        match token.as_str() {
            "{prompt}" => {}
            "{model}" => {
                if spec.supports_model && !model.is_empty() {
                    if !spec.model_flag.trim().is_empty() {
                        args.push(spec.model_flag.trim().to_string());
                    }
                    args.push(model.to_string());
                }
            }
            "{system}" => {
                if spec.supports_system_prompt && !system_prompt.is_empty() {
                    if !spec.system_prompt_flag.trim().is_empty() {
                        args.push(spec.system_prompt_flag.trim().to_string());
                    }
                    args.push(system_prompt.to_string());
                }
            }
            "{max_turns}" => {
                if spec.supports_max_turns && !max_turns.is_empty() {
                    if !spec.max_turns_flag.trim().is_empty() {
                        args.push(spec.max_turns_flag.trim().to_string());
                    }
                    args.push(max_turns.to_string());
                }
            }
            "{extra_args}" => {
                saw_extra = true;
                args.extend(extra.iter().cloned());
            }
            _ => args.push(token),
        }
    }
    if !saw_extra {
        args.extend(extra.iter().cloned());
    }
    if spec.prompt_mode == crate::custom_cli::PromptMode::Stdin {
        Ok((args, false, true))
    } else {
        Ok((args, true, false))
    }
}

fn build_invocation_inner(bot: &BotConfig, structured: bool) -> Result<Invocation, String> {
    validate_bot(bot)?;
    let remote = bot.is_remote();
    let program = if remote {
        // The remote command is resolved by the remote shell, not locally.
        PathBuf::from(bot.command.trim())
    } else {
        resolve_command(bot.provider, &bot.command).map_err(|err| {
            format!(
                "无法启动 {}：{err}。可按安装指引安装，或在“设置”里修改命令/绝对路径。",
                bot.provider.label()
            )
        })?
    };
    let cwd = if remote {
        PathBuf::from(bot.cwd.trim())
    } else {
        config::expand_tilde(&bot.cwd)?
    };
    let envs = parse_env(&bot.env)?;
    let extra = split_args(&bot.extra_args)?;
    let model = bot.model.trim();
    let thinking = bot.thinking.trim();
    let permission = bot.permission_mode.trim();
    let approval = bot.approval_policy.trim();
    let system_prompt = bot.system_prompt.trim();
    let max_turns = bot.max_turns.trim();

    let mut args: Vec<String> = Vec::new();
    let mut prompt_arg = false;
    let mut stdin_prompt = false;

    match bot.provider {
        Provider::Pi => {
            // Every task is an isolated one-shot run: never resume CLI history.
            args.push("--no-session".to_string());
            if !model.is_empty() {
                args.push("--model".to_string());
                args.push(model.to_string());
            }
            if !thinking.is_empty() {
                args.push("--thinking".to_string());
                args.push(thinking.to_string());
            }
            if !system_prompt.is_empty() {
                args.push("--append-system-prompt".to_string());
                args.push(system_prompt.to_string());
            }
            match bot.tools_preset.as_str() {
                "read_only" => {
                    args.push("--tools".to_string());
                    args.push("read,grep,find,ls".to_string());
                }
                "no_tools" => args.push("--no-tools".to_string()),
                "custom" => {
                    let allow = normalize_comma_list(&bot.tools_allow);
                    let deny = normalize_comma_list(&bot.tools_deny);
                    if !allow.is_empty() {
                        args.push("--tools".to_string());
                        args.push(allow);
                    }
                    if !deny.is_empty() {
                        args.push("--exclude-tools".to_string());
                        args.push(deny);
                    }
                }
                _ => {}
            }
            if bot.approve_project {
                args.push("--approve".to_string());
            }
            args.extend(extra);
            if structured {
                args.push("--mode".to_string());
                args.push("json".to_string());
            }
            args.push("-p".to_string());
            args.push("--".to_string());
            prompt_arg = true;
        }
        Provider::Qoder => {
            // `--tools` accepts several values, so it must be terminated by `-p` or `--`.
            if structured {
                args.push("--output-format".to_string());
                args.push("stream-json".to_string());
            }
            match bot.tools_preset.as_str() {
                "read_only" => {
                    args.push("--tools".to_string());
                    args.push("Read,Grep,Glob".to_string());
                    args.push("--allowed-tools".to_string());
                    args.push("Read,Grep,Glob".to_string());
                }
                "no_tools" => {
                    args.push("--tools".to_string());
                    args.push(String::new());
                }
                "custom" => {
                    let allow = bot.tools_allow.trim();
                    let deny = bot.tools_deny.trim();
                    if !allow.is_empty() {
                        args.push("--allowed-tools".to_string());
                        args.push(allow.to_string());
                    }
                    if !deny.is_empty() {
                        args.push("--disallowed-tools".to_string());
                        args.push(deny.to_string());
                    }
                }
                _ => {}
            }
            if !model.is_empty() {
                args.push("--model".to_string());
                args.push(model.to_string());
            }
            if !thinking.is_empty() {
                args.push("--reasoning-effort".to_string());
                args.push(thinking.to_string());
            }
            if !permission.is_empty() {
                args.push("--permission-mode".to_string());
                args.push(permission.to_string());
            }
            if !system_prompt.is_empty() {
                args.push("--append-system-prompt".to_string());
                args.push(system_prompt.to_string());
            }
            if !max_turns.is_empty() {
                args.push("--max-turns".to_string());
                args.push(max_turns.to_string());
            }
            args.push("--no-session-persistence".to_string());
            args.extend(extra);
            args.push("-p".to_string());
            args.push("--".to_string());
            prompt_arg = true;
        }
        Provider::Dsh => {
            args.push("--profile".to_string());
            args.push("headless".to_string());
            if structured {
                args.push("--json".to_string());
            }
            if !permission.is_empty() {
                args.push("--permission-mode".to_string());
                args.push(permission.to_string());
            }
            if !approval.is_empty() {
                args.push("--approval-policy".to_string());
                args.push(approval.to_string());
            }
            args.extend(extra);
            stdin_prompt = true;
        }
        Provider::WorkBuddy => {
            if structured {
                args.push("--output-format".to_string());
                args.push("stream-json".to_string());
                args.push("--verbose".to_string());
                args.push("--include-partial-messages".to_string());
            }
            if !model.is_empty() {
                args.push("--model".to_string());
                args.push(model.to_string());
            }
            if !permission.is_empty() {
                args.push("--permission-mode".to_string());
                args.push(permission.to_string());
            }
            match bot.tools_preset.as_str() {
                "read_only" => {
                    args.push("--allowedTools".to_string());
                    args.push("Read,Grep,Glob".to_string());
                }
                "no_tools" => {
                    args.push("--tools".to_string());
                    args.push(String::new());
                }
                "custom" => {
                    let allow = bot.tools_allow.trim();
                    let deny = bot.tools_deny.trim();
                    if !allow.is_empty() {
                        args.push("--allowedTools".to_string());
                        args.push(allow.to_string());
                    }
                    if !deny.is_empty() {
                        args.push("--disallowedTools".to_string());
                        args.push(deny.to_string());
                    }
                }
                _ => {}
            }
            if !system_prompt.is_empty() {
                args.push("--append-system-prompt".to_string());
                args.push(system_prompt.to_string());
            }
            if !max_turns.is_empty() {
                args.push("--max-turns".to_string());
                args.push(max_turns.to_string());
            }
            args.push("--no-session-persistence".to_string());
            args.extend(extra);
            args.push("-p".to_string());
            prompt_arg = true;
        }
        Provider::Claude => {
            if structured {
                args.push("--output-format".to_string());
                args.push("stream-json".to_string());
                args.push("--verbose".to_string());
                args.push("--include-partial-messages".to_string());
            }
            if !model.is_empty() {
                args.push("--model".to_string());
                args.push(model.to_string());
            }
            if !thinking.is_empty() {
                args.push("--effort".to_string());
                args.push(thinking.to_string());
            }
            if !permission.is_empty() {
                args.push("--permission-mode".to_string());
                args.push(permission.to_string());
            }
            match bot.tools_preset.as_str() {
                "read_only" => {
                    args.push("--allowedTools".to_string());
                    args.push("Read,Grep,Glob".to_string());
                }
                "no_tools" => {
                    args.push("--tools".to_string());
                    args.push(String::new());
                }
                "custom" => {
                    let allow = bot.tools_allow.trim();
                    let deny = bot.tools_deny.trim();
                    if !allow.is_empty() {
                        args.push("--allowedTools".to_string());
                        args.push(allow.to_string());
                    }
                    if !deny.is_empty() {
                        args.push("--disallowedTools".to_string());
                        args.push(deny.to_string());
                    }
                }
                _ => {}
            }
            if !system_prompt.is_empty() {
                args.push("--append-system-prompt".to_string());
                args.push(system_prompt.to_string());
            }
            if !max_turns.is_empty() {
                args.push("--max-turns".to_string());
                args.push(max_turns.to_string());
            }
            args.push("--no-session-persistence".to_string());
            args.extend(extra);
            args.push("-p".to_string());
            stdin_prompt = true;
        }
        Provider::Codex => {
            args.push("exec".to_string());
            if !model.is_empty() {
                args.push("--model".to_string());
                args.push(model.to_string());
            }
            if !permission.is_empty() {
                args.push("--sandbox".to_string());
                args.push(permission.to_string());
            }
            args.push("--skip-git-repo-check".to_string());
            args.extend(extra);
            args.push("-".to_string());
            stdin_prompt = true;
        }
        Provider::Gemini => {
            if structured {
                args.push("--output-format".to_string());
                args.push("stream-json".to_string());
            }
            if !model.is_empty() {
                args.push("--model".to_string());
                args.push(model.to_string());
            }
            if !permission.is_empty() {
                args.push("--approval-mode".to_string());
                args.push(permission.to_string());
            }
            args.extend(extra);
            args.push("-p".to_string());
            prompt_arg = true;
        }
        Provider::Qwen => {
            if structured {
                args.push("--output-format".to_string());
                args.push("stream-json".to_string());
            }
            if !model.is_empty() {
                args.push("--model".to_string());
                args.push(model.to_string());
            }
            if !permission.is_empty() {
                args.push("--approval-mode".to_string());
                args.push(permission.to_string());
            }
            if !system_prompt.is_empty() {
                args.push("--append-system-prompt".to_string());
                args.push(system_prompt.to_string());
            }
            if !max_turns.is_empty() {
                args.push("--max-session-turns".to_string());
                args.push(max_turns.to_string());
            }
            args.extend(extra);
            args.push("-p".to_string());
            prompt_arg = true;
        }
        Provider::Kimi => {
            args.push("-p".to_string());
            args.push("--stdin".to_string());
            if !model.is_empty() {
                args.push("-m".to_string());
                args.push(model.to_string());
            }
            args.extend(extra);
            stdin_prompt = true;
        }
        Provider::OpenCode => {
            args.push("run".to_string());
            if !model.is_empty() {
                args.push("--model".to_string());
                args.push(model.to_string());
            }
            args.extend(extra);
            prompt_arg = true;
        }
        Provider::Aider => {
            args.push("--yes-always".to_string());
            args.push("--no-pretty".to_string());
            if !model.is_empty() {
                args.push("--model".to_string());
                args.push(model.to_string());
            }
            args.extend(extra);
            args.push("--message".to_string());
            prompt_arg = true;
        }
        Provider::Cursor => {
            args.push("-p".to_string());
            args.push("--trust".to_string());
            if !model.is_empty() {
                args.push("--model".to_string());
                args.push(model.to_string());
            }
            match permission {
                "plan" => {
                    args.push("--mode".to_string());
                    args.push("plan".to_string());
                }
                "ask" => {
                    args.push("--mode".to_string());
                    args.push("ask".to_string());
                }
                "force" => args.push("--force".to_string()),
                _ => {}
            }
            args.extend(extra);
            prompt_arg = true;
        }
        Provider::Copilot => {
            args.push("-s".to_string());
            args.push("--no-ask-user".to_string());
            if !model.is_empty() {
                args.push("--model".to_string());
                args.push(model.to_string());
            }
            if !thinking.is_empty() {
                args.push("--reasoning-effort".to_string());
                args.push(thinking.to_string());
            }
            match permission {
                "allow_all_tools" => args.push("--allow-all-tools".to_string()),
                "assisted_approval" => args.push("--assisted-approval".to_string()),
                _ => {}
            }
            args.extend(extra);
            args.push("-p".to_string());
            prompt_arg = true;
        }
        Provider::Goose => {
            args.push("run".to_string());
            args.push("-q".to_string());
            if !model.is_empty() {
                args.push("--model".to_string());
                args.push(model.to_string());
            }
            if !system_prompt.is_empty() {
                args.push("--system".to_string());
                args.push(system_prompt.to_string());
            }
            if !max_turns.is_empty() {
                args.push("--max-turns".to_string());
                args.push(max_turns.to_string());
            }
            args.extend(extra);
            args.push("-t".to_string());
            prompt_arg = true;
        }
        Provider::Crush => {
            args.push("run".to_string());
            args.push("-q".to_string());
            if !model.is_empty() {
                args.push("--model".to_string());
                args.push(model.to_string());
            }
            args.extend(extra);
            prompt_arg = true;
        }
        Provider::Amp => {
            args.push("--execute".to_string());
            if structured {
                args.push("--stream-json".to_string());
            }
            if !model.is_empty() {
                args.push("--model".to_string());
                args.push(model.to_string());
            }
            args.extend(extra);
            prompt_arg = true;
        }
        Provider::Continue => {
            if !model.is_empty() {
                args.push("--model".to_string());
                args.push(model.to_string());
            }
            args.extend(extra);
            args.push("-p".to_string());
            prompt_arg = true;
        }
        Provider::Custom => {
            let spec = crate::custom_cli::find_spec(&bot.custom_cli_id)
                .ok_or_else(|| "未找到对应的自定义 CLI 声明".to_string())?;
            let (custom_args, custom_prompt_arg, custom_stdin) =
                build_custom_args(bot, &spec, &extra)?;
            args = custom_args;
            prompt_arg = custom_prompt_arg;
            stdin_prompt = custom_stdin;
        }
        Provider::Leader => {
            return Err("Leader 机器人不连接 CLI，只记录分组对话".to_string());
        }
    }

    let stream = if structured {
        match bot.provider {
            Provider::Pi => StreamFormat::Pi,
            Provider::Qoder => StreamFormat::Qoder,
            Provider::Dsh => StreamFormat::Dsh,
            Provider::Claude | Provider::WorkBuddy | Provider::Amp => StreamFormat::Qoder,
            Provider::Gemini | Provider::Qwen => StreamFormat::Gemini,
            _ => StreamFormat::Plain,
        }
    } else {
        StreamFormat::Plain
    };

    if remote {
        return wrap_remote_invocation(bot, &args, prompt_arg, stdin_prompt, envs, stream);
    }

    Ok(Invocation {
        program,
        args,
        prompt_arg,
        stdin_prompt,
        cwd,
        envs,
        stream,
        remote: None,
        timeout_secs: bot.timeout_secs,
    })
}

/// 定位用于访问远程主机的本地 `ssh` 客户端。
/// Locates the local `ssh` client used to reach remote hosts.
fn resolve_ssh() -> PathBuf {
    for dir in augmented_path_dirs() {
        let candidate = dir.join("ssh");
        if is_executable_file(&candidate) {
            return candidate;
        }
    }
    PathBuf::from("/usr/bin/ssh")
}

/// 把 CLI 调用包装成 `ssh [选项] 目标 <远程命令>`。
/// Wraps a CLI invocation into `ssh [options] target <remote command>`.
fn wrap_remote_invocation(
    bot: &BotConfig,
    args: &[String],
    prompt_arg: bool,
    stdin_prompt: bool,
    envs: Vec<(String, String)>,
    stream: StreamFormat,
) -> Result<Invocation, String> {
    let mut ssh_args: Vec<String> = vec![
        "-T".to_string(),
        "-o".to_string(),
        "BatchMode=yes".to_string(),
        "-o".to_string(),
        "ConnectTimeout=15".to_string(),
        "-o".to_string(),
        "ServerAliveInterval=30".to_string(),
        "-o".to_string(),
        "ServerAliveCountMax=3".to_string(),
        "-o".to_string(),
        "StrictHostKeyChecking=accept-new".to_string(),
    ];
    let port = bot.ssh_port.trim();
    if !port.is_empty() {
        ssh_args.push("-p".to_string());
        ssh_args.push(port.to_string());
    }
    let key = bot.ssh_key.trim();
    if !key.is_empty() {
        let expanded = config::expand_tilde(key)?;
        ssh_args.push("-i".to_string());
        ssh_args.push(expanded.to_string_lossy().into_owned());
    }
    for extra in split_args(&bot.ssh_extra_args)? {
        ssh_args.push(extra);
    }
    ssh_args.push(bot.ssh_host.trim().to_string());

    let mut argv: Vec<String> = Vec::with_capacity(args.len() + 1);
    argv.push(bot.command.trim().to_string());
    argv.extend(args.iter().cloned());

    Ok(Invocation {
        program: resolve_ssh(),
        args: ssh_args,
        prompt_arg: false,
        stdin_prompt,
        cwd: config::home_dir().unwrap_or_else(|| PathBuf::from(".")),
        envs: Vec::new(),
        stream,
        remote: Some(RemoteSpec {
            cwd: bot.cwd.trim().to_string(),
            argv,
            envs,
            prompt_arg,
        }),
        timeout_secs: bot.timeout_secs,
    })
}

/// 对远程 shell 做 POSIX 单引号转义（安全 token 原样通过）。
/// POSIX single-quote for the remote shell; safe tokens pass through untouched.
fn shell_single_quote(value: &str) -> String {
    if value.is_empty() {
        return "''".to_string();
    }
    let safe = value.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || matches!(c, '-' | '_' | '.' | '/' | ':' | '@' | '%' | '+' | '=' | ',')
    });
    if safe {
        value.to_string()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

/// 为远程路径加引号，同时保留开头的 `~` 可在远端展开。
/// Quotes a remote path while keeping a leading `~` expandable remotely.
fn remote_path_expr(value: &str) -> String {
    let value = value.trim();
    if value == "~" {
        return "~".to_string();
    }
    if let Some(rest) = value.strip_prefix("~/") {
        if rest.is_empty() {
            return "~".to_string();
        }
        return format!("~/{}", shell_single_quote(rest));
    }
    shell_single_quote(value)
}

/// 生成在远程主机上执行的命令：`cd <cwd> && env ... <program> <args> [prompt]`。
/// Builds the shell command executed on the remote host: `cd <cwd> && env [NO_COLOR=1] [K=V ...] <program> <args...> [prompt]`.
pub fn remote_command_line(spec: &RemoteSpec, prompt: Option<&str>) -> String {
    let mut line = format!("cd {}", remote_path_expr(&spec.cwd));
    line.push_str(" && env");
    if !spec.envs.iter().any(|(key, _)| key == "NO_COLOR") {
        line.push_str(" NO_COLOR=1");
    }
    for (key, value) in &spec.envs {
        line.push(' ');
        line.push_str(&shell_single_quote(&format!("{key}={value}")));
    }
    for (index, part) in spec.argv.iter().enumerate() {
        line.push(' ');
        if index == 0 {
            line.push_str(&remote_path_expr(part));
        } else {
            line.push_str(&shell_single_quote(part));
        }
    }
    if spec.prompt_arg
        && let Some(prompt) = prompt
    {
        line.push(' ');
        line.push_str(&shell_single_quote(prompt));
    }
    line
}

pub struct RunControl {
    pid: i32,
    stop_requested: AtomicBool,
    /// 0 = running, 1 = user stopped, 2 = timed out.
    stop_reason: AtomicU8,
    exited: AtomicBool,
}

impl RunControl {
    /// 为已启动的进程组创建运行控制句柄。
    /// Creates a run control handle for the spawned process group.
    fn new(pid: i32) -> Self {
        RunControl {
            pid,
            stop_requested: AtomicBool::new(false),
            stop_reason: AtomicU8::new(0),
            exited: AtomicBool::new(false),
        }
    }

    /// 请求整个进程组停止，必要时升级为 SIGKILL。
    /// Asks the whole process group to stop; escalates to SIGKILL when needed.
    pub fn stop(self: &Arc<Self>) {
        if self.exited.load(Ordering::SeqCst) {
            return;
        }
        if self.stop_requested.swap(true, Ordering::SeqCst) {
            return;
        }
        self.stop_reason.store(1, Ordering::SeqCst);
        unsafe {
            libc::kill(-self.pid, libc::SIGTERM);
        }
        let control = Arc::clone(self);
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(1500));
            if !control.exited.load(Ordering::SeqCst) {
                unsafe {
                    libc::kill(-control.pid, libc::SIGKILL);
                }
            }
        });
    }

    /// 超时触发：立即杀掉进程组并标记为超时（区别于用户停止）。
    /// Kills the process group on timeout and marks the reason as timeout.
    fn kill_for_timeout(&self) {
        if self.exited.load(Ordering::SeqCst) {
            return;
        }
        if !self.stop_requested.swap(true, Ordering::SeqCst) {
            self.stop_reason.store(2, Ordering::SeqCst);
            unsafe {
                libc::kill(-self.pid, libc::SIGKILL);
            }
        }
    }

    /// 应用关闭时使用：立即杀死子进程，绝不遗留后台进程。
    /// Used when the app is closing: never leave a child process behind.
    pub fn kill_now(&self) {
        if self.exited.load(Ordering::SeqCst) {
            return;
        }
        self.stop_requested.store(true, Ordering::SeqCst);
        let _ = self
            .stop_reason
            .compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst);
        unsafe {
            libc::kill(-self.pid, libc::SIGKILL);
        }
    }
}

#[derive(Debug)]
pub enum RunEvent {
    Stdout(String),
    /// Reasoning text for the thinking-process panel.
    Thinking(String),
    /// Retract the most recently streamed answer / reasoning bytes (retried attempt).
    Rollback {
        text_bytes: usize,
        thinking_bytes: usize,
    },
    /// What the model or CLI is doing right now.
    Phase(String),
    /// Tool call or notice update for the thinking-process panel.
    Activity(Activity),
    Stderr(String),
    /// Real token usage reported by the CLI output (not emitted for estimates).
    Usage(crate::usage::UsageSample),
    Finished {
        code: Option<i32>,
        signal: Option<i32>,
        cancelled: bool,
        /// True when the run was killed by the per-bot timeout.
        timed_out: bool,
        stdout_truncated: bool,
        stderr_truncated: bool,
    },
}

#[derive(Default)]
pub struct Utf8Decoder {
    pending: Vec<u8>,
}

impl Utf8Decoder {
    /// 流式 UTF-8 解码：追加字节并返回当前可完整解码的文本。
    /// Streaming UTF-8 decoder: appends bytes and returns the decodable prefix.
    pub fn push(&mut self, bytes: &[u8]) -> String {
        // Fast path: a complete UTF-8 chunk with no leftover bytes needs no
        // intermediate Vec allocation or copy.
        if self.pending.is_empty()
            && let Ok(text) = std::str::from_utf8(bytes)
        {
            return text.to_string();
        }
        let mut data = std::mem::take(&mut self.pending);
        data.extend_from_slice(bytes);
        let mut out = String::new();
        let mut rest: &[u8] = &data;
        loop {
            match std::str::from_utf8(rest) {
                Ok(text) => {
                    out.push_str(text);
                    break;
                }
                Err(err) => {
                    let valid = err.valid_up_to();
                    if valid > 0
                        && let Ok(text) = std::str::from_utf8(&rest[..valid])
                    {
                        out.push_str(text);
                    }
                    match err.error_len() {
                        Some(len) => {
                            out.push('\u{FFFD}');
                            rest = &rest[valid + len..];
                        }
                        None => {
                            self.pending = rest[valid..].to_vec();
                            break;
                        }
                    }
                }
            }
        }
        if self.pending.len() > 16 * 1024 {
            out.push_str(&String::from_utf8_lossy(&self.pending));
            self.pending.clear();
        }
        out
    }

    /// 流结束时冲刷不完整的残留字节。
    /// Flushes any dangling incomplete bytes at end of stream.
    pub fn finish(&mut self) -> String {
        if self.pending.is_empty() {
            String::new()
        } else {
            let tail = std::mem::take(&mut self.pending);
            String::from_utf8_lossy(&tail).into_owned()
        }
    }
}

#[derive(Default, PartialEq, Eq)]
enum CleanState {
    #[default]
    Normal,
    Esc,
    Csi,
    Osc,
    OscEsc,
}

/// Strips ANSI escape sequences and control characters while keeping newlines.
/// A bare `\r` becomes a newline; `\r\n` collapses into a single newline.
#[derive(Default)]
pub struct Cleaner {
    state: CleanState,
    last_was_cr: bool,
}

impl Cleaner {
    /// 清理输出文本中的 ANSI 转义序列与终端控制内容，并规整回车换行。
    /// Cleans output text of ANSI escapes and terminal control content, normalising carriage returns.
    pub fn clean(&mut self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let bytes = text.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            // Fast path: copy printable ASCII runs in one shot instead of
            // decoding and pushing every character individually.
            if self.state == CleanState::Normal && !self.last_was_cr {
                let start = i;
                while i < bytes.len() && (0x20..0x7F).contains(&bytes[i]) {
                    i += 1;
                }
                if i > start {
                    out.push_str(&text[start..i]);
                    continue;
                }
            }
            let ch = text[i..].chars().next().unwrap_or('\u{FFFD}');
            i += ch.len_utf8();
            match self.state {
                CleanState::Normal => {
                    if ch == '\u{1b}' {
                        self.state = CleanState::Esc;
                        continue;
                    }
                    if ch == '\r' {
                        out.push('\n');
                        self.last_was_cr = true;
                        continue;
                    }
                    if ch == '\n' {
                        if self.last_was_cr {
                            self.last_was_cr = false;
                            continue;
                        }
                        out.push('\n');
                        continue;
                    }
                    self.last_was_cr = false;
                    if ch == '\t' {
                        out.push_str("  ");
                        continue;
                    }
                    if ch.is_control() {
                        continue;
                    }
                    out.push(ch);
                }
                CleanState::Esc => {
                    self.last_was_cr = false;
                    self.state = match ch {
                        '[' => CleanState::Csi,
                        ']' => CleanState::Osc,
                        _ => CleanState::Normal,
                    };
                }
                CleanState::Csi => {
                    self.last_was_cr = false;
                    if ch.is_ascii() && ('@'..='~').contains(&ch) {
                        self.state = CleanState::Normal;
                    }
                }
                CleanState::Osc => {
                    self.last_was_cr = false;
                    if ch == '\u{07}' {
                        self.state = CleanState::Normal;
                    } else if ch == '\u{1b}' {
                        self.state = CleanState::OscEsc;
                    }
                }
                CleanState::OscEsc => {
                    self.last_was_cr = false;
                    if ch == '\\' {
                        self.state = CleanState::Normal;
                    } else if ch != '\u{1b}' {
                        self.state = CleanState::Osc;
                    }
                }
            }
        }
        out
    }

    /// 结束清理器并重置内部状态（当前实现返回空串）。
    /// Finishes the cleaner and resets its state (currently returns an empty string).
    pub fn finish(&mut self) -> String {
        self.state = CleanState::Normal;
        self.last_was_cr = false;
        String::new()
    }
}

struct Pump {
    decoder: Utf8Decoder,
    cleaner: Cleaner,
    sent: usize,
    truncated: bool,
}

impl Pump {
    /// 为单个输出流创建一个空的转发状态。
    /// Creates an empty forwarding state for one output stream.
    fn new() -> Self {
        Pump {
            decoder: Utf8Decoder::default(),
            cleaner: Cleaner::default(),
            sent: 0,
            truncated: false,
        }
    }

    /// 把清理后的文本按上限转发为运行事件，返回接收端是否仍然存在。
    /// Forwards cleaned text as capped run events; returns false when the receiver hung up.
    fn forward(&mut self, text: &str, stdout: bool, cap: usize, tx: &Sender<RunEvent>) -> bool {
        if text.is_empty() {
            return true;
        }
        let remaining = cap.saturating_sub(self.sent);
        if remaining == 0 {
            self.truncated = true;
            return true;
        }
        let piece: String = if text.len() > remaining {
            self.truncated = true;
            let mut end = remaining;
            while end > 0 && !text.is_char_boundary(end) {
                end -= 1;
            }
            text[..end].to_string()
        } else {
            text.to_string()
        };
        if piece.is_empty() {
            return true;
        }
        self.sent += piece.len();
        let event = if stdout {
            RunEvent::Stdout(piece)
        } else {
            RunEvent::Stderr(piece)
        };
        tx.try_send(event).is_ok()
    }
}

/// 扫描输出块中的真实 token 用量并发送事件，返回接收端是否存活。
/// Scans one output chunk for real token usage and emits an event.
fn emit_usage(
    scanner: &mut crate::usage::UsageScanner,
    chunk: &str,
    tx: &Sender<RunEvent>,
) -> bool {
    match scanner.push(chunk) {
        Some(sample) => tx.try_send(RunEvent::Usage(sample)).is_ok(),
        None => true,
    }
}

/// 启动线程读取一个输出流并转发清理后的事件。
/// Spawns a thread that reads one stream and forwards cleaned events.
fn spawn_pump<R: Read + Send + 'static>(
    mut reader: R,
    stdout: bool,
    cap: usize,
    tx: Sender<RunEvent>,
) -> thread::JoinHandle<bool> {
    thread::spawn(move || {
        let mut pump = Pump::new();
        let mut usage = crate::usage::UsageScanner::new();
        let mut buf = [0u8; 8192];
        let mut receiver_open = true;
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if !receiver_open {
                        continue;
                    }
                    let decoded = pump.decoder.push(&buf[..n]);
                    let cleaned = pump.cleaner.clean(&decoded);
                    if stdout && !emit_usage(&mut usage, &cleaned, &tx) {
                        receiver_open = false;
                    }
                    if !pump.forward(&cleaned, stdout, cap, &tx) {
                        receiver_open = false;
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        if receiver_open {
            let tail = pump.decoder.finish();
            let cleaned = pump.cleaner.clean(&tail);
            if stdout {
                let _ = emit_usage(&mut usage, &cleaned, &tx);
            }
            let _ = pump.forward(&cleaned, stdout, cap, &tx);
            let cleaned = pump.cleaner.finish();
            if stdout {
                let _ = emit_usage(&mut usage, &cleaned, &tx);
            }
            let _ = pump.forward(&cleaned, stdout, cap, &tx);
            if stdout && let Some(sample) = usage.finish() {
                let _ = tx.try_send(RunEvent::Usage(sample));
            }
        }
        pump.truncated
    })
}

/// Caps applied to decoded structured items before they reach the UI.
struct StructuredState {
    text_sent: usize,
    thinking_sent: usize,
    log_sent: usize,
    truncated: bool,
}

impl StructuredState {
    /// 创建全新的结构化流状态。
    /// Creates a fresh structured-stream state.
    fn new() -> Self {
        StructuredState {
            text_sent: 0,
            thinking_sent: 0,
            log_sent: 0,
            truncated: false,
        }
    }

    /// 转发一条有上限的字符串事件，返回接收端是否仍然连接。
    /// Forwards one capped string as `event`; returns false when the receiver hung up.
    fn push_capped(
        sent: &mut usize,
        cap: usize,
        mut text: String,
        truncated: Option<&mut bool>,
        event: impl Fn(String) -> RunEvent,
        tx: &Sender<RunEvent>,
    ) -> bool {
        if text.is_empty() {
            return true;
        }
        let remaining = cap.saturating_sub(*sent);
        if remaining == 0 {
            if let Some(flag) = truncated {
                *flag = true;
            }
            return true;
        }
        if text.len() > remaining {
            if let Some(flag) = truncated {
                *flag = true;
            }
            let mut end = remaining;
            while end > 0 && !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
        }
        if text.is_empty() {
            return true;
        }
        *sent += text.len();
        tx.try_send(event(text)).is_ok()
    }

    /// 把一批解码出的流条目按各自上限转发为运行事件。
    /// Forwards decoded stream items as capped run events.
    fn forward(&mut self, items: &mut Vec<StreamItem>, tx: &Sender<RunEvent>) -> bool {
        for item in items.drain(..) {
            let ok = match item {
                StreamItem::Text(text) => {
                    let truncated = &mut self.truncated;
                    Self::push_capped(
                        &mut self.text_sent,
                        STDOUT_CAP,
                        text,
                        Some(truncated),
                        RunEvent::Stdout,
                        tx,
                    )
                }
                StreamItem::Thinking(text) => Self::push_capped(
                    &mut self.thinking_sent,
                    THINKING_CAP,
                    text,
                    None,
                    RunEvent::Thinking,
                    tx,
                ),
                StreamItem::Rollback {
                    text_bytes,
                    thinking_bytes,
                } => {
                    let tb = text_bytes.min(self.text_sent);
                    let kb = thinking_bytes.min(self.thinking_sent);
                    self.text_sent -= tb;
                    self.thinking_sent -= kb;
                    if tb == 0 && kb == 0 {
                        true
                    } else {
                        tx.try_send(RunEvent::Rollback {
                            text_bytes: tb,
                            thinking_bytes: kb,
                        })
                        .is_ok()
                    }
                }
                StreamItem::Phase(phase) => tx.try_send(RunEvent::Phase(phase)).is_ok(),
                StreamItem::Activity(activity) => tx.try_send(RunEvent::Activity(activity)).is_ok(),
                StreamItem::Log(text) => Self::push_capped(
                    &mut self.log_sent,
                    STRUCTURED_LOG_CAP,
                    text,
                    None,
                    RunEvent::Stderr,
                    tx,
                ),
            };
            if !ok {
                return false;
            }
        }
        true
    }
}

/// 结构化 stdout 泵：UTF-8 解码、ANSI 清理、JSONL 解码与有界转发。
/// Pumps structured stdout: UTF-8 decode, ANSI clean, JSONL decode and bounded forwarding.
fn spawn_structured_pump<R: Read + Send + 'static>(
    mut reader: R,
    format: StreamFormat,
    tx: Sender<RunEvent>,
) -> thread::JoinHandle<bool> {
    thread::spawn(move || {
        let mut utf8 = Utf8Decoder::default();
        let mut cleaner = Cleaner::default();
        let mut decoder = StreamDecoder::new(format);
        let mut state = StructuredState::new();
        let mut usage = crate::usage::UsageScanner::new();
        let mut raw_seen = 0usize;
        let mut note_sent = false;
        let mut receiver_open = true;
        let mut buf = [0u8; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if !receiver_open {
                        continue;
                    }
                    let allowed = STRUCTURED_RAW_CAP.saturating_sub(raw_seen).min(n);
                    raw_seen += n;
                    if raw_seen > STRUCTURED_RAW_CAP {
                        state.truncated = true;
                        if !note_sent {
                            note_sent = true;
                            let note = format!(
                                "（输出超过 {} MB，后续内容已忽略）\n",
                                STRUCTURED_RAW_CAP / (1024 * 1024)
                            );
                            if tx.try_send(RunEvent::Stderr(note)).is_err() {
                                receiver_open = false;
                                continue;
                            }
                        }
                    }
                    if allowed == 0 {
                        continue;
                    }
                    let decoded = utf8.push(&buf[..allowed]);
                    let cleaned = cleaner.clean(&decoded);
                    if !emit_usage(&mut usage, &cleaned, &tx) {
                        receiver_open = false;
                    }
                    let mut items = Vec::new();
                    decoder.push(&cleaned, &mut items);
                    if !state.forward(&mut items, &tx) {
                        receiver_open = false;
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        if receiver_open {
            let tail = utf8.finish();
            let cleaned = cleaner.clean(&tail);
            let _ = emit_usage(&mut usage, &cleaned, &tx);
            let mut items = Vec::new();
            decoder.push(&cleaned, &mut items);
            let end = cleaner.finish();
            let _ = emit_usage(&mut usage, &end, &tx);
            decoder.push(&end, &mut items);
            decoder.finish(&mut items);
            let _ = state.forward(&mut items, &tx);
            if let Some(sample) = usage.finish() {
                let _ = tx.try_send(RunEvent::Usage(sample));
            }
        }
        state.truncated
    })
}

/// 移除从宿主进程继承的沙箱环境变量（`NODE_OPTIONS`、`BASH_ENV`、`PYTHONPATH`、`CODEBUDDY_*` 等）。
/// Removes sandbox-runtime variables inherited from the host process (`NODE_OPTIONS`, `BASH_ENV`, `PYTHONPATH`, `CODEBUDDY_*` …).
pub(crate) fn strip_injected_env(cmd: &mut Command) {
    for (key, value) in std::env::vars_os() {
        let name = key.to_string_lossy();
        let injected = name.starts_with("CODEBUDDY_")
            || (matches!(
                name.as_ref(),
                "NODE_OPTIONS" | "BASH_ENV" | "PYTHONPATH" | "PYTHONSTARTUP" | "NODE_PATH"
            ) && value.to_string_lossy().contains(SANDBOX_SHIM_MARKER));
        if injected {
            cmd.env_remove(&key);
        }
    }
}

/// 在独立进程组中启动 CLI 并流式输出清理后的事件；`Finished` 始终是该次运行的最后一条事件。
/// Spawns the CLI in its own process group and streams cleaned output events; `Finished` is always the last event emitted for the run.
pub fn spawn_run(
    invocation: &Invocation,
    prompt: &str,
) -> Result<(Receiver<RunEvent>, Arc<RunControl>), String> {
    if invocation.prompt_arg && prompt.contains('\0') {
        return Err("任务内容包含非法空字符".to_string());
    }
    if invocation.stdin_prompt && prompt.is_empty() {
        return Err("任务内容为空".to_string());
    }

    let remote_line = invocation
        .remote
        .as_ref()
        .map(|spec| remote_command_line(spec, if spec.prompt_arg { Some(prompt) } else { None }));
    let mut cmd = Command::new(&invocation.program);
    strip_injected_env(&mut cmd);
    cmd.args(&invocation.args);
    if let Some(line) = &remote_line {
        cmd.arg(line);
    } else if invocation.prompt_arg {
        cmd.arg(prompt);
    }
    if invocation.remote.is_some() {
        // The local ssh client can start from the home directory; the remote
        // shell handles `cd` and the environment itself.
        cmd.current_dir(config::home_dir().unwrap_or_else(|| PathBuf::from(".")));
    } else {
        cmd.current_dir(&invocation.cwd);
    }
    cmd.env("PATH", augmented_path());
    let user_sets_no_color = invocation.envs.iter().any(|(key, _)| key == "NO_COLOR");
    if !user_sets_no_color {
        cmd.env("NO_COLOR", "1");
    }
    for (key, value) in &invocation.envs {
        cmd.env(key, value);
    }
    cmd.stdin(if invocation.stdin_prompt {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());
    cmd.process_group(0);

    let mut child = cmd.spawn().map_err(|err| {
        format!(
            "启动 `{}` 失败：{err}",
            config::shorten_home(&invocation.program)
        )
    })?;
    let pid = child.id() as i32;
    let control = Arc::new(RunControl::new(pid));
    let (tx, rx) = unbounded::<RunEvent>();

    let stdin_handle = if invocation.stdin_prompt {
        child.stdin.take().map(|mut stdin| {
            let mut data = prompt.as_bytes().to_vec();
            if !data.ends_with(b"\n") {
                data.push(b'\n');
            }
            thread::spawn(move || {
                let _ = stdin.write_all(&data);
                let _ = stdin.flush();
                // Dropping `stdin` closes the pipe so the CLI sees EOF.
            })
        })
    } else {
        None
    };

    let stdout_handle = child.stdout.take().map(|stdout| {
        if invocation.stream == StreamFormat::Plain {
            spawn_pump(stdout, true, STDOUT_CAP, tx.clone())
        } else {
            spawn_structured_pump(stdout, invocation.stream, tx.clone())
        }
    });
    let stderr_handle = child
        .stderr
        .take()
        .map(|stderr| spawn_pump(stderr, false, STDERR_CAP, tx.clone()));

    if invocation.timeout_secs > 0 {
        let control_timeout = Arc::clone(&control);
        let steps = invocation.timeout_secs.saturating_mul(5);
        thread::spawn(move || {
            for _ in 0..steps {
                thread::sleep(Duration::from_millis(200));
                if control_timeout.exited.load(Ordering::SeqCst) {
                    return;
                }
            }
            if !control_timeout.exited.load(Ordering::SeqCst) {
                control_timeout.kill_for_timeout();
            }
        });
    }

    let tx_finish = tx.clone();
    let control_finish = Arc::clone(&control);
    thread::spawn(move || {
        let status = child.wait();
        if let Some(handle) = stdin_handle {
            let _ = handle.join();
        }
        let stdout_truncated = stdout_handle
            .map(|handle| handle.join().unwrap_or(false))
            .unwrap_or(false);
        let stderr_truncated = stderr_handle
            .map(|handle| handle.join().unwrap_or(false))
            .unwrap_or(false);
        control_finish.exited.store(true, Ordering::SeqCst);
        let (code, signal) = match status {
            Ok(st) => (st.code(), st.signal()),
            Err(_) => (None, None),
        };
        let reason = control_finish.stop_reason.load(Ordering::SeqCst);
        let cancelled = reason == 1;
        let timed_out = reason == 2;
        let _ = tx_finish.try_send(RunEvent::Finished {
            code,
            signal,
            cancelled,
            timed_out,
            stdout_truncated,
            stderr_truncated,
        });
    });

    drop(tx);
    Ok((rx, control))
}
