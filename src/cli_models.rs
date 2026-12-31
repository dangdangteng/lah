//! Dynamic model discovery from each AI CLI's own local commands.
//!
//! The settings model dropdown never hardcodes a model catalog: models are
//! discovered at runtime by asking the configured CLI itself (`--list-models`,
//! `models`, or the `--model` help text) and by scanning local CLI config files
//! (`config::configured_models`). All probes are short-lived local subprocesses
//! with a strict timeout; failures are silent and never block the UI.

use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use crate::config::{self, Provider};
use crate::runner::{augmented_path, strip_injected_env};

/// Timeout for one local model-list probe.
const PROBE_TIMEOUT: Duration = Duration::from_secs(8);
/// Maximum number of model identifiers kept from one probe.
const MAX_PROBED_MODELS: usize = 2000;
/// Maximum stdout/stderr bytes read from one probe.
const MAX_PROBE_OUTPUT_BYTES: usize = 4 * 1024 * 1024;

/// How to interpret a probe command's output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ParseMode {
    /// A dedicated list command: one model id per line (or in the first column).
    List,
    /// `--help` output: read the parenthesised "Currently supported: (...)" list.
    HelpSupported,
    /// `lac doctor` output: read the effective model line (`✓ 模型 <model>`).
    LacDoctor,
}

type ProbeStep = (&'static [&'static str], ParseMode);

/// Candidate probe commands, tried in order until one yields models.
/// An empty slice means the provider exposes no model list.
fn probe_steps(provider: Provider) -> &'static [ProbeStep] {
    match provider {
        Provider::Pi => &[
            (&["--list-models"], ParseMode::List),
            (&["--help"], ParseMode::HelpSupported),
        ],
        Provider::Qoder => &[
            (&["--list-models"], ParseMode::List),
            (&["--help"], ParseMode::HelpSupported),
        ],
        Provider::OpenCode => &[
            (&["models"], ParseMode::List),
            (&["--help"], ParseMode::HelpSupported),
        ],
        Provider::Lac => &[(&["doctor"], ParseMode::LacDoctor)],
        Provider::WorkBuddy
        | Provider::Claude
        | Provider::Codex
        | Provider::Gemini
        | Provider::Qwen
        | Provider::Kimi => &[(&["--help"], ParseMode::HelpSupported)],
        Provider::Dsh | Provider::Custom | Provider::Legacy => &[],
    }
}

/// 返回指定 CLI 动态提供的模型列表；不写死任何模型 ID，失败时静默返回空列表。
/// Returns the model list reported by the CLI itself; never hardcoded, silent on failure.
pub fn probe(provider: Provider, command: &str, cwd: Option<&Path>) -> Vec<String> {
    let program = command.trim();
    if program.is_empty() || !provider.supports_model() {
        return Vec::new();
    }
    let steps = probe_steps(provider);
    let mut out = Vec::new();
    for (args, mode) in steps {
        let Some(text) = run_capture(program, args, cwd) else {
            continue;
        };
        let models = parse_output(&text, *mode);
        if !models.is_empty() {
            out = models;
            break;
        }
    }
    out
}

/// 解析探测输出，纯函数以便离线测试。
/// Parses probe output; pure so it can be unit-tested without running real CLIs.
pub(crate) fn parse_output(text: &str, mode: ParseMode) -> Vec<String> {
    match mode {
        ParseMode::List => parse_list(text),
        ParseMode::HelpSupported => parse_supported_list(text),
        ParseMode::LacDoctor => parse_lac_doctor_model(text),
    }
}

/// 从 `lac doctor` 输出里读取当前生效的模型（`✓ 模型         group/freeauto`）。
/// Extracts the effective model from `lac doctor` output.
fn parse_lac_doctor_model(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed
            .strip_prefix("✓ 模型")
            .or_else(|| trimmed.strip_prefix("· 模型"))
        else {
            continue;
        };
        if let Some(model) = rest.split_whitespace().next() {
            push_model(&mut out, model);
        }
    }
    out
}

/// 从 `--help` 的 `Currently supported: (a, b, c)` 中提取模型 ID。
/// Extracts ids from a parenthesised "Currently supported" help line.
fn parse_supported_list(text: &str) -> Vec<String> {
    let Some(pos) = text.find("Currently supported:") else {
        return Vec::new();
    };
    let rest = &text[pos + "Currently supported:".len()..];
    let Some(open) = rest.find('(') else {
        return Vec::new();
    };
    let after_open = &rest[open + 1..];
    let Some(close) = after_open.find(')') else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for part in after_open[..close].split(',') {
        push_model(&mut out, part);
    }
    out
}

/// 从专用列表命令输出逐行提取模型 ID（逗号/空白/竖线分隔时取首列）。
/// Extracts one model id per line from a dedicated list command's output.
fn parse_list(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('-') || line.starts_with('#') {
            continue;
        }
        // Strip a leading Markdown table cell separator.
        let line = line.trim_start_matches('|').trim();
        let fields: Vec<&str> = line
            .split(['|', '\t', ' ', ','])
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect();
        let Some(token) = fields.first().copied() else {
            continue;
        };
        if is_header(token) {
            continue;
        }
        // A prose line (e.g. "Not logged in. Run ...") is not a model row:
        // only accept its first word when it looks like a model identifier.
        let is_table = line.contains('|') || line.contains('\t');
        if fields.len() > 1
            && !is_table
            && !token
                .chars()
                .any(|c| c.is_ascii_digit() || matches!(c, '/' | '-' | '.' | '_' | ':'))
        {
            continue;
        }
        push_model(&mut out, token);
    }
    out
}

/// 识别列表输出的表头，避免把 `MODEL` / `ID` 之类当成模型。
/// Recognises common column headers in list output.
fn is_header(token: &str) -> bool {
    matches!(
        token.to_ascii_lowercase().as_str(),
        "model"
            | "models"
            | "id"
            | "model id"
            | "name"
            | "provider"
            | "provider/model"
            | "available models"
            | "model name"
    )
}

/// 校验并去重一个模型标识；与 `config::ModelCollector` 保持一致。
/// Validates and deduplicates one model identifier.
fn push_model(out: &mut Vec<String>, raw: &str) {
    if out.len() >= MAX_PROBED_MODELS {
        return;
    }
    let model = raw.trim();
    if model.is_empty()
        || model.len() > 200
        || !model
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | ':' | '@'))
        || !model.chars().any(|c| c.is_ascii_alphanumeric())
    {
        return;
    }
    if !out.iter().any(|existing| existing == model) {
        out.push(model.to_string());
    }
}

/// 在无 shell 插值的前提下运行短时探测命令，超时则杀掉整个进程组。
/// Runs a probe command without shell interpolation, killing the process group on timeout.
fn run_capture(program: &str, args: &[&str], cwd: Option<&Path>) -> Option<String> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    let home = config::home_dir();
    cmd.current_dir(
        cwd.filter(|p| p.is_dir())
            .unwrap_or_else(|| home.as_deref().unwrap_or(Path::new("."))),
    );
    cmd.env("PATH", augmented_path());
    strip_injected_env(&mut cmd);
    cmd.stdin(Stdio::null());
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());
    cmd.process_group(0);
    let mut child = cmd.spawn().ok()?;
    let pid = child.id() as i32;
    // Drain both pipes concurrently while waiting: reading only after exit
    // deadlocks once a child fills the OS pipe buffer.
    let stdout_thread = child.stdout.take().map(|pipe| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = pipe
                .take(MAX_PROBE_OUTPUT_BYTES as u64)
                .read_to_end(&mut buf);
            buf
        })
    });
    let stderr_thread = child.stderr.take().map(|pipe| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = pipe
                .take(MAX_PROBE_OUTPUT_BYTES as u64)
                .read_to_end(&mut buf);
            buf
        })
    });
    let (tx, rx) = mpsc::channel();
    let wait_thread = std::thread::spawn(move || {
        let _ = tx.send(child.wait());
    });
    let status = match rx.recv_timeout(PROBE_TIMEOUT) {
        Ok(Ok(status)) => status,
        _ => {
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
            let _ = wait_thread.join();
            if let Some(handle) = stdout_thread {
                let _ = handle.join();
            }
            if let Some(handle) = stderr_thread {
                let _ = handle.join();
            }
            return None;
        }
    };
    let stdout = stdout_thread
        .map(|handle| handle.join().unwrap_or_default())
        .unwrap_or_default();
    let stderr = stderr_thread
        .map(|handle| handle.join().unwrap_or_default())
        .unwrap_or_default();
    if !status.success() {
        return None;
    }
    let mut text = String::from_utf8_lossy(&stdout).into_owned();
    if text.trim().is_empty() {
        text = String::from_utf8_lossy(&stderr).into_owned();
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_supported_list_extracts_and_deduplicates() {
        let help = "  --model <model>  Model for the current session. \
            Currently supported: (hy4std, hy4.1-flash, deepseek-v4-pro, hy4std, custom-local:zhipu/glm-5.3)\n";
        assert_eq!(
            parse_supported_list(help),
            vec![
                "hy4std",
                "hy4.1-flash",
                "deepseek-v4-pro",
                "custom-local:zhipu/glm-5.3"
            ]
        );
    }

    #[test]
    fn parse_list_reads_first_column_and_skips_headers() {
        let list = "MODEL  DESCRIPTION\n\
            -------------------------\n\
            anthropic/claude-sonnet-4-5  Sonnet\n\
            | openai/gpt-5.4 | GPT |\n\
            -bad-option  flag\n\
            # comment\n";
        assert_eq!(
            parse_list(list),
            vec!["anthropic/claude-sonnet-4-5", "openai/gpt-5.4"]
        );
    }

    #[test]
    fn parse_rejects_invalid_or_empty_output() {
        assert!(parse_supported_list("no model list here").is_empty());
        assert!(parse_list("Not logged in. Run `qoderclicn login`").is_empty());
        assert!(parse_output("Currently supported: (a b c)", ParseMode::HelpSupported).is_empty());
    }

    #[test]
    fn parse_lac_doctor_reads_effective_model() {
        let doctor = "模型\n  ✓ Provider     magpie\n  ✓ 模型         group/freeauto\n  · 端点 http://127.0.0.1:3425/v1\n";
        assert_eq!(
            parse_lac_doctor_model(doctor),
            vec!["group/freeauto".to_string()]
        );
        assert!(parse_lac_doctor_model("  · 模型         未设置（按 provider 默认）").is_empty());
        assert!(parse_lac_doctor_model("no model line").is_empty());
    }

    #[test]
    fn probe_steps_cover_every_model_capable_cli() {
        for provider in Provider::ALL {
            assert_eq!(
                provider.supports_model(),
                !probe_steps(provider).is_empty(),
                "{provider:?} probe steps must match supports_model"
            );
        }
        assert!(probe_steps(Provider::Dsh).is_empty());
        assert!(probe_steps(Provider::Custom).is_empty());
    }
}
