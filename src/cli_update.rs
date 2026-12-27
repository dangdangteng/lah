//! Local CLI update monitor.
//!
//! Probes the installed version of each configured CLI, queries the official
//! version source (npm registry, pip index, or the CLI's own `--check` command),
//! and executes the provider's upgrade command when the user clicks "更新".
//! Everything runs as short-lived local subprocesses: no extra crate, no daemon,
//! no database, and no implicit upgrade without an explicit click.

use std::cmp::Ordering;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use crate::config::{self, Provider};
use crate::runner;
use crate::runner::{augmented_path, strip_injected_env};

/// Timeout for a local `--version` probe.
const VERSION_PROBE_TIMEOUT: Duration = Duration::from_secs(8);
/// Timeout for a remote latest-version lookup.
const LATEST_LOOKUP_TIMEOUT: Duration = Duration::from_secs(20);
/// Timeout for an explicit upgrade command.
const UPGRADE_TIMEOUT: Duration = Duration::from_secs(600);

/// Where the latest published version of a CLI can be read from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VersionSource {
    /// `npm view <package> version`
    Npm(&'static str),
    /// `python3 -m pip index versions <package>`
    Pip(&'static str),
    /// `<resolved command> <args>` (e.g. `qoderclicn update --check`)
    CheckArgs(&'static str),
    /// No reliable public version source; do not claim an update is available.
    None,
}

/// One distinct CLI to monitor (deduplicated across bots).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateTarget {
    pub provider: Provider,
    pub command: String,
}

/// Result of checking one CLI for updates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateStatus {
    pub provider: Provider,
    pub command: String,
    /// Names of the bots that use this CLI (filled by the UI layer).
    pub bot_names: Vec<String>,
    /// Installed version parsed from `<command> --version`.
    pub local_version: Option<String>,
    /// Latest version reported by the provider's version source.
    pub latest_version: Option<String>,
    /// True only when both versions are known and latest > local.
    pub update_available: bool,
    /// Exact command executed when the user clicks "更新".
    pub update_command: String,
    /// Whether this provider supports automatic update checking.
    pub supported: bool,
    /// True once a check has completed (successfully or with an error).
    pub checked: bool,
    /// Reason a check could not complete, if any.
    pub error: Option<String>,
}

impl UpdateStatus {
    /// Creates a pending status for a target before its check completes.
    pub fn pending(target: &UpdateTarget) -> Self {
        UpdateStatus {
            provider: target.provider,
            command: target.command.clone(),
            bot_names: Vec::new(),
            local_version: None,
            latest_version: None,
            update_available: false,
            update_command: update_command(target.provider, &target.command),
            supported: version_source(target.provider) != VersionSource::None,
            checked: false,
            error: None,
        }
    }
}

/// 显式升级命令的执行结果（界面不展示命令与输出）。
/// Outcome of an explicit upgrade command (commands and output are not shown in the UI).
#[derive(Clone, Debug)]
pub struct UpgradeResult {
    pub success: bool,
}

/// Returns the official version source for a provider.
/// Providers without a reliable source are never marked as "update available".
pub fn version_source(provider: Provider) -> VersionSource {
    match provider {
        Provider::Pi => VersionSource::Npm("@earendil-works/pi-coding-agent"),
        Provider::Qoder => VersionSource::CheckArgs("update --check"),
        Provider::Claude => VersionSource::Npm("@anthropic-ai/claude-code"),
        Provider::WorkBuddy => VersionSource::Npm("@tencent-ai/codebuddy-code"),
        Provider::Codex => VersionSource::Npm("@openai/codex"),
        Provider::Gemini => VersionSource::Npm("@google/gemini-cli"),
        Provider::Qwen => VersionSource::Npm("@qwen-code/qwen-code"),
        Provider::OpenCode => VersionSource::Npm("@opencode/cli"),
        Provider::Aider => VersionSource::Pip("aider-chat"),
        Provider::Copilot => VersionSource::Npm("@github/copilot"),
        Provider::Crush => VersionSource::Npm("@charmland/crush"),
        Provider::Amp => VersionSource::Npm("@sourcegraph/amp"),
        Provider::Continue => VersionSource::Npm("@continuedev/cli"),
        Provider::Kimi
        | Provider::Cursor
        | Provider::Goose
        | Provider::Dsh
        | Provider::Custom
        | Provider::Leader => VersionSource::None,
    }
}

/// Returns the command used to upgrade a CLI when the user clicks "更新".
/// CLI-native upgrade commands are preferred; otherwise the official install
/// command is reused (re-running it upgrades in place).
pub fn update_command(provider: Provider, command: &str) -> String {
    let raw = command.trim();
    let cmd = if raw.is_empty() {
        provider.default_command()
    } else {
        raw.to_string()
    };
    let quoted = shell_quote(&cmd);
    match provider {
        Provider::Pi => format!("{quoted} update --self"),
        Provider::Qoder => format!("{quoted} update"),
        Provider::WorkBuddy => format!("{quoted} update"),
        Provider::OpenCode => format!("{quoted} upgrade"),
        Provider::Aider => "python3 -m pip install --upgrade aider-chat".to_string(),
        _ => provider.install_command().to_string(),
    }
}

/// Quotes a single shell token without going through a shell for argument parsing.
fn shell_quote(token: &str) -> String {
    if !token.is_empty()
        && !token.starts_with('-')
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | ':'))
    {
        return token.to_string();
    }
    format!("'{}'", token.replace('\'', "'\\''"))
}

/// Extracts the first dotted numeric version (optionally `v`-prefixed, optionally
/// with a prerelease/build suffix) from `text`.
pub fn parse_version(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            let candidate = text[start..i].trim_end_matches('.');
            let parts: Vec<&str> = candidate.split('.').collect();
            if (2..=4).contains(&parts.len())
                && parts
                    .iter()
                    .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
            {
                let mut version = candidate.to_string();
                if i < bytes.len() && matches!(bytes[i], b'-' | b'+') {
                    let mut j = i + 1;
                    while j < bytes.len()
                        && (bytes[j].is_ascii_alphanumeric()
                            || matches!(bytes[j], b'.' | b'-' | b'_'))
                    {
                        j += 1;
                    }
                    let suffix = &text[i..j];
                    if suffix.len() > 1
                        && suffix.chars().all(|c| {
                            c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+')
                        })
                    {
                        version.push_str(suffix);
                    }
                }
                return Some(version);
            }
            i = start + 1;
            continue;
        }
        i += 1;
    }
    None
}

/// Compares two dotted versions. Missing trailing segments are treated as zero;
/// a release version is newer than its prerelease (`1.2.0` > `1.2.0-rc.5`).
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let (a_core, a_pre) = split_prerelease(a);
    let (b_core, b_pre) = split_prerelease(b);
    let mut ap = a_core.split('.');
    let mut bp = b_core.split('.');
    loop {
        match (ap.next(), bp.next()) {
            (Some(x), Some(y)) => {
                let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(x), Ok(y)) => x.cmp(&y),
                    _ => x.cmp(y),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(x), None) => {
                if x.parse::<u64>().is_ok_and(|n| n > 0) {
                    return Ordering::Greater;
                }
            }
            (None, Some(y)) => {
                if y.parse::<u64>().is_ok_and(|n| n > 0) {
                    return Ordering::Less;
                }
            }
            (None, None) => break,
        }
    }
    match (a_pre, b_pre) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => x.cmp(y),
    }
}

fn split_prerelease(version: &str) -> (&str, Option<&str>) {
    match version.find(['-', '+']) {
        Some(index) => (&version[..index], Some(&version[index + 1..])),
        None => (version, None),
    }
}

/// Parses the version printed by a CLI's `--check` command.
/// Understands `Update available: 1.2.5 -> 1.2.6`, `Latest version: 1.2.6`
/// and generic `v1.2.6` output.
pub fn parse_check_output(text: &str) -> Option<String> {
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("up to date") || lower.contains("already latest") {
            return None;
        }
        if let Some(arrow) = line.find("->")
            && let Some(version) = parse_version(&line[arrow + 2..])
        {
            return Some(version);
        }
        if (lower.contains("latest")
            || lower.contains("available")
            || lower.contains("new version"))
            && let Some(version) = parse_version(line)
        {
            return Some(version);
        }
    }
    None
}

/// Parses the first available version from `pip index versions` output.
pub fn parse_pip_versions(text: &str) -> Option<String> {
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("available versions:")
            && let Some((_, rest)) = line.split_once(':')
        {
            return parse_version(rest);
        }
    }
    parse_version(text)
}

/// Runs `/bin/sh -c <command>` with a timeout, returning combined output.
fn run_shell(command: &str, timeout: Duration) -> Result<String, String> {
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c").arg(command);
    prepare(&mut cmd);
    run_capture(cmd, timeout)
}

/// Runs an executable directly with arguments (no shell interpolation).
fn run_program(program: &Path, args: &[&str], timeout: Duration) -> Result<String, String> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    prepare(&mut cmd);
    run_capture(cmd, timeout)
}

fn prepare(cmd: &mut Command) {
    cmd.current_dir(config::home_dir().unwrap_or_else(|| PathBuf::from(".")));
    cmd.env("PATH", augmented_path());
    strip_injected_env(cmd);
    cmd.stdin(Stdio::null());
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());
    cmd.process_group(0);
}

fn run_capture(mut cmd: Command, timeout: Duration) -> Result<String, String> {
    let mut child = cmd.spawn().map_err(|err| format!("启动命令失败：{err}"))?;
    let pid = child.id() as i32;
    // Drain both pipes concurrently while waiting: reading only after exit
    // deadlocks once a child fills the OS pipe buffer.
    let stdout_thread = child.stdout.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = pipe.read_to_end(&mut buf);
            buf
        })
    });
    let stderr_thread = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = pipe.read_to_end(&mut buf);
            buf
        })
    });
    let (tx, rx) = mpsc::channel();
    let wait_thread = std::thread::spawn(move || {
        let _ = tx.send(child.wait());
    });
    let status = match rx.recv_timeout(timeout) {
        Ok(Ok(status)) => status,
        Ok(Err(err)) => {
            let _ = wait_thread.join();
            return Err(format!("等待命令失败：{err}"));
        }
        Err(RecvTimeoutError::Timeout) => {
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
            return Err("命令执行超时".to_string());
        }
        Err(RecvTimeoutError::Disconnected) => {
            let _ = wait_thread.join();
            return Err("等待命令失败：等待线程已退出".to_string());
        }
    };
    let stdout = stdout_thread
        .map(|handle| handle.join().unwrap_or_default())
        .unwrap_or_default();
    let stderr = stderr_thread
        .map(|handle| handle.join().unwrap_or_default())
        .unwrap_or_default();
    let mut combined = String::from_utf8_lossy(&stdout).into_owned();
    let err_text = String::from_utf8_lossy(&stderr);
    if !err_text.trim().is_empty() {
        if !combined.is_empty() && !combined.ends_with('\n') {
            combined.push('\n');
        }
        combined.push_str(&err_text);
    }
    if !status.success() {
        return Err(format!(
            "命令退出码 {}：{}",
            status.code().unwrap_or(-1),
            tail_chars(combined.trim(), 240)
        ));
    }
    Ok(combined)
}

fn tail_chars(text: &str, max_chars: usize) -> String {
    let total = text.chars().count();
    if total <= max_chars {
        return text.to_string();
    }
    let skip = total - max_chars;
    let tail: String = text.chars().skip(skip).collect();
    format!("…{}", tail.trim_start())
}

/// Reads the installed version of a CLI by running `<resolved> --version`.
pub fn local_version(provider: Provider, command: &str) -> Result<Option<String>, String> {
    let path = runner::resolve_command(provider, command)?;
    let output = run_program(&path, &["--version"], VERSION_PROBE_TIMEOUT)?;
    // Prefer the first informative line so banners or Node notices cannot win.
    for line in output.lines().take(4) {
        if let Some(version) = parse_version(line) {
            return Ok(Some(version));
        }
    }
    Ok(parse_version(&output))
}

/// Queries the latest published version from the provider's official source.
pub fn latest_version(
    provider: Provider,
    command: &str,
    local: Option<&str>,
) -> Result<Option<String>, String> {
    match version_source(provider) {
        VersionSource::None => Err("该 CLI 暂不支持自动检查更新".to_string()),
        VersionSource::Npm(package) => {
            let output = run_shell(
                &format!("npm view {} version", shell_quote(package)),
                LATEST_LOOKUP_TIMEOUT,
            )?;
            Ok(parse_version(&output))
        }
        VersionSource::Pip(package) => {
            let output = run_shell(
                &format!("python3 -m pip index versions {}", shell_quote(package)),
                LATEST_LOOKUP_TIMEOUT,
            )?;
            Ok(parse_pip_versions(&output))
        }
        VersionSource::CheckArgs(args) => {
            let path = runner::resolve_command(provider, command)?;
            let mut parts = args.split_whitespace();
            let mut owned: Vec<String> = Vec::new();
            for part in parts.by_ref() {
                owned.push(part.to_string());
            }
            let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
            let output = run_program(&path, &refs, LATEST_LOOKUP_TIMEOUT)?;
            match parse_check_output(&output) {
                Some(version) => Ok(Some(version)),
                None => Ok(local.map(str::to_string)),
            }
        }
    }
}

/// Checks one CLI target and returns a complete `UpdateStatus`.
pub fn check_one(target: &UpdateTarget) -> UpdateStatus {
    let mut status = UpdateStatus::pending(target);
    if !status.supported {
        status.checked = true;
        status.error = Some("该 CLI 暂不支持自动检查更新".to_string());
        return status;
    }
    match local_version(target.provider, &target.command) {
        Ok(Some(local)) => {
            status.local_version = Some(local.clone());
            match latest_version(target.provider, &target.command, Some(&local)) {
                Ok(Some(latest)) => {
                    status.latest_version = Some(latest.clone());
                    status.update_available = compare_versions(&local, &latest) == Ordering::Less;
                    status.checked = true;
                }
                Ok(None) => {
                    status.checked = true;
                    status.error = Some("未能解析最新版本".to_string());
                }
                Err(err) => {
                    status.checked = true;
                    status.error = Some(err);
                }
            }
        }
        Ok(None) => {
            status.checked = true;
            status.error = Some("未能解析已安装版本".to_string());
        }
        Err(err) => {
            status.checked = true;
            status.error = Some(err);
        }
    }
    status
}

/// Deduplicates and checks a list of CLI targets sequentially.
/// Sequential execution keeps registry requests gentle and predictable.
pub fn check_targets(targets: &[UpdateTarget]) -> Vec<UpdateStatus> {
    let mut seen: Vec<(&Provider, &str)> = Vec::new();
    let mut results = Vec::new();
    for target in targets {
        let key = (&target.provider, target.command.trim());
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        results.push(check_one(target));
    }
    results
}

/// Executes the provider's upgrade command in the background.
pub fn run_upgrade(provider: Provider, command: &str) -> Result<UpgradeResult, String> {
    let upgrade = update_command(provider, command);
    if upgrade.trim().is_empty() {
        return Err("该 CLI 暂不支持自动更新，请参考官方文档手动升级。".to_string());
    }
    match run_shell(&upgrade, UPGRADE_TIMEOUT) {
        Ok(_) => Ok(UpgradeResult { success: true }),
        Err(_) => Ok(UpgradeResult { success: false }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_version_strings() {
        assert_eq!(parse_version("1.11.0"), Some("1.11.0".into()));
        assert_eq!(parse_version("opencode v2.6.7"), Some("2.6.7".into()));
        assert_eq!(parse_version("Qoder CLI CN 1.2.5"), Some("1.2.5".into()));
        assert_eq!(parse_version("2.191.9 (abc123)"), Some("2.191.9".into()));
        assert_eq!(parse_version("0.2.2-rc.5"), Some("0.2.2-rc.5".into()));
        assert_eq!(parse_version("no version here"), None);
    }

    #[test]
    fn compares_versions_numerically() {
        assert_eq!(compare_versions("1.2.5", "1.2.6"), Ordering::Less);
        assert_eq!(compare_versions("2.191.9", "2.192.0"), Ordering::Less);
        assert_eq!(compare_versions("1.10.0", "1.9.9"), Ordering::Greater);
        assert_eq!(compare_versions("1.2.0", "1.2.0-rc.5"), Ordering::Greater);
        assert_eq!(compare_versions("1.2", "1.2.0"), Ordering::Equal);
    }

    #[test]
    fn parses_check_and_pip_outputs() {
        let check = "Checking for updates...\nUpdate available: 1.2.5 -> 1.2.6\n";
        assert_eq!(parse_check_output(check), Some("1.2.6".into()));
        assert_eq!(parse_check_output("You are up to date"), None);
        let pip = "aider-chat (2025.03.21)\nAvailable versions: 0.80.1, 0.80.0, 0.79.0";
        assert_eq!(parse_pip_versions(pip), Some("0.80.1".into()));
    }

    #[test]
    fn builds_native_upgrade_commands() {
        assert_eq!(update_command(Provider::Pi, "pi"), "pi update --self");
        assert_eq!(
            update_command(Provider::Qoder, "qoderclicn"),
            "qoderclicn update"
        );
        assert_eq!(
            update_command(Provider::OpenCode, "opencode"),
            "opencode upgrade"
        );
        assert_eq!(
            update_command(Provider::WorkBuddy, "/Users/a/.local/bin/codebuddy"),
            "/Users/a/.local/bin/codebuddy update"
        );
        assert_eq!(version_source(Provider::Custom), VersionSource::None);
    }

    /// Manual live probe against installed CLIs (requires network for npm/pip).
    /// Run with: cargo test live_probe -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_probe() {
        let targets = vec![
            UpdateTarget {
                provider: Provider::Pi,
                command: "pi".into(),
            },
            UpdateTarget {
                provider: Provider::Qoder,
                command: "qoderclicn".into(),
            },
            UpdateTarget {
                provider: Provider::WorkBuddy,
                command: "codebuddy".into(),
            },
            UpdateTarget {
                provider: Provider::OpenCode,
                command: "opencode".into(),
            },
        ];
        for status in check_targets(&targets) {
            println!(
                "{}: local={:?} latest={:?} available={} error={:?}",
                status.provider.label(),
                status.local_version,
                status.latest_version,
                status.update_available,
                status.error
            );
        }
    }
}
