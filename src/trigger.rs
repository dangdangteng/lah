//! 定时任务与参数化任务模板：轻量 cron 与间隔触发，天然适配日报等重复任务。
//! Schedules and parameterized task templates: lightweight cron / interval triggers for recurring work.

use crate::config;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Current schema version of schedules.json.
pub const SCHEDULES_VERSION: u32 = 2;
/// File name inside the private configuration directory.
pub const SCHEDULES_FILE_NAME: &str = "schedules.json";
/// Maximum number of stored templates.
pub const MAX_TEMPLATES: usize = 100;
/// Maximum number of stored schedules.
pub const MAX_SCHEDULES: usize = 100;
/// Maximum characters of a template or schedule prompt.
pub const MAX_PROMPT_CHARS: usize = 12_000;
/// Minimum interval in minutes for `every:N` expressions.
pub const MIN_INTERVAL_MINUTES: u64 = 1;
/// Maximum interval in minutes for `every:N` expressions.
pub const MAX_INTERVAL_MINUTES: u64 = 60 * 24 * 30;

/// 不补跑应用关闭期间错过的 cron 触发（默认，沿用原行为）。
/// Skip cron firings missed while the app was closed (default legacy behaviour).
pub const CATCH_UP_SKIP: &str = "skip";
/// 补跑错过的最后一次 cron 触发。
/// Catch up the most recent missed cron firing.
pub const CATCH_UP_ONCE: &str = "once";
/// 补跑最多 5 次错过的 cron 触发（防堆积）。
/// Catch up up to 5 missed cron firings (bounded to avoid piling up).
pub const CATCH_UP_ALL: &str = "all";
/// 最多补跑的触发次数与回看窗口（7 天）。
/// Maximum catch-up firings and lookback window (7 days).
const MAX_CATCH_UP_RUNS: usize = 5;
const MAX_CATCH_UP_WINDOW_SECS: u64 = 7 * 86_400;

/// A reusable parameterized prompt template.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TaskTemplate {
    /// Stable unique identifier.
    #[serde(default)]
    pub id: String,
    /// Human-readable template name.
    #[serde(default)]
    pub name: String,
    /// Prompt body, supporting {date}, {yesterday}, {time}, {bot}.
    #[serde(default)]
    pub prompt: String,
    /// Whether this template is selectable by schedules.
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// Unix seconds when created.
    #[serde(default)]
    pub created_at: u64,
}

/// A schedule binding a bot to a cron/interval expression and a prompt or template.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Schedule {
    /// Stable unique identifier.
    #[serde(default)]
    pub id: String,
    /// Human-readable schedule name.
    #[serde(default)]
    pub name: String,
    /// Foreign key to BotConfig.id.
    #[serde(default)]
    pub bot_id: String,
    /// Optional template id; empty means use `prompt` directly.
    #[serde(default)]
    pub template_id: String,
    /// Inline prompt used when `template_id` is empty.
    #[serde(default)]
    pub prompt: String,
    /// Five-field cron (`min hour dom mon dow`) or `every:<minutes>`.
    #[serde(default)]
    pub cron: String,
    /// Whether this schedule is active.
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// Unix seconds of the last firing; zero means the schedule was never armed.
    #[serde(default)]
    pub last_fired: u64,
    /// Unix seconds when created.
    #[serde(default)]
    pub created_at: u64,
    /// 应用关闭期间错过 cron 触发时的补偿策略：`skip` / `once` / `all`。
    /// Catch-up policy for cron firings missed while the app was closed.
    #[serde(default = "default_catch_up")]
    pub catch_up: String,
}

/// 返回默认的错过触发补偿策略。
/// Returns the default catch-up policy.
fn default_catch_up() -> String {
    CATCH_UP_SKIP.to_string()
}

/// Root structure persisted to schedules.json.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SchedulesFile {
    /// Schema version.
    #[serde(default = "default_version")]
    pub version: u32,
    /// Reusable prompt templates.
    #[serde(default)]
    pub templates: Vec<TaskTemplate>,
    /// Configured schedules.
    #[serde(default)]
    pub schedules: Vec<Schedule>,
}

/// 反序列化时默认启用标记。
/// Default enabled flag for deserialization.
fn default_enabled() -> bool {
    true
}

/// 反序列化时默认结构版本号。
/// Default schema version for deserialization.
fn default_version() -> u32 {
    SCHEDULES_VERSION
}

impl Default for SchedulesFile {
    /// 创建空的定时任务配置。
    /// Creates an empty schedules file.
    fn default() -> Self {
        Self {
            version: SCHEDULES_VERSION,
            templates: Vec::new(),
            schedules: Vec::new(),
        }
    }
}

/// 本地时间字段（年、月、日、时、分、秒、周几）。
/// Local calendar fields used for cron matching.
#[derive(Clone, Copy, Debug)]
pub struct LocalFields {
    /// Four-digit year.
    pub year: i32,
    /// Month 1..=12.
    pub month: i32,
    /// Day of month 1..=31.
    pub day: i32,
    /// Hour 0..=23.
    pub hour: i32,
    /// Minute 0..=59.
    pub minute: i32,
    /// Second 0..=59.
    pub second: i32,
    /// Weekday 0..=6 (Monday = 0).
    pub weekday: i32,
}

/// 把 unix 秒解析为本地时间字段。
/// Converts Unix seconds into local calendar fields.
pub fn local_fields(secs: u64) -> LocalFields {
    let raw = secs as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&raw, &mut tm) }.is_null() {
        return LocalFields {
            year: 1970,
            month: 1,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
            weekday: 0,
        };
    }
    LocalFields {
        year: tm.tm_year + 1900,
        month: tm.tm_mon + 1,
        day: tm.tm_mday,
        hour: tm.tm_hour,
        minute: tm.tm_min,
        second: tm.tm_sec,
        weekday: (tm.tm_wday + 6) % 7,
    }
}

/// 把本地时间字段格式化为 YYYY-MM-DD。
/// Formats local calendar fields as YYYY-MM-DD.
pub fn format_date(fields: LocalFields) -> String {
    format!("{:04}-{:02}-{:02}", fields.year, fields.month, fields.day)
}

/// 把本地时间字段格式化为 HH:MM。
/// Formats local calendar fields as HH:MM.
pub fn format_clock(fields: LocalFields) -> String {
    format!("{:02}:{:02}", fields.hour, fields.minute)
}

/// 计算某一分钟的唯一键，用于避免同一分钟内重复触发。
/// Computes a unique key for a local minute to prevent duplicate firings.
pub fn minute_key(secs: u64) -> i64 {
    let f = local_fields(secs);
    ((f.year as i64) * 100_000_000)
        + ((f.month as i64) * 1_000_000)
        + ((f.day as i64) * 10_000)
        + ((f.hour as i64) * 100)
        + (f.minute as i64)
}

/// 返回 schedules.json 的完整路径。
/// Returns the full path of schedules.json.
pub fn schedules_path() -> Result<PathBuf, String> {
    Ok(config::config_dir()?.join(SCHEDULES_FILE_NAME))
}

/// 从配置目录读取 schedules.json，损坏时回退为空且不覆盖原文件。
/// Loads schedules.json from the config directory, falling back to empty on errors.
pub fn load_schedules(dir: &Path) -> SchedulesFile {
    let path = dir.join(SCHEDULES_FILE_NAME);
    let mut file = match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str::<SchedulesFile>(&text).unwrap_or_default(),
        Err(_) => SchedulesFile::default(),
    };
    sanitize(&mut file);
    file
}

/// 原子写入 schedules.json（0700 目录 + 0600 文件）。
/// Atomically writes schedules.json with private permissions.
pub fn save_schedules(dir: &Path, file: &SchedulesFile) -> Result<(), String> {
    let mut clean = file.clone();
    sanitize(&mut clean);
    let text = serde_json::to_string_pretty(&clean).map_err(|err| err.to_string())?;
    config::write_private_json(dir, SCHEDULES_FILE_NAME, &text)
}

/// 清洗模板与定时任务配置：补 ID、裁剪长度、归一 cron 与数量上限。
/// Sanitizes templates and schedules: repairs ids, caps lengths and counts.
pub fn sanitize(file: &mut SchedulesFile) {
    file.version = SCHEDULES_VERSION;
    let now = crate::tasks::unix_now();
    let mut ids = BTreeSet::new();
    for template in &mut file.templates {
        if template.id.trim().is_empty() || !ids.insert(template.id.clone()) {
            template.id = unique_id(&ids);
            ids.insert(template.id.clone());
        }
        template.name = config::clip_chars(template.name.trim(), 80);
        template.prompt = config::clip_chars(&template.prompt, MAX_PROMPT_CHARS);
        if template.created_at == 0 {
            template.created_at = now;
        }
    }
    file.templates.truncate(MAX_TEMPLATES);
    let template_ids: BTreeSet<String> = file
        .templates
        .iter()
        .filter(|item| item.enabled)
        .map(|item| item.id.clone())
        .collect();
    let mut schedule_ids = BTreeSet::new();
    for schedule in &mut file.schedules {
        if schedule.id.trim().is_empty() || !schedule_ids.insert(schedule.id.clone()) {
            schedule.id = unique_id(&schedule_ids);
            schedule_ids.insert(schedule.id.clone());
        }
        schedule.name = config::clip_chars(schedule.name.trim(), 80);
        schedule.bot_id = config::clip_chars(schedule.bot_id.trim(), 120);
        schedule.prompt = config::clip_chars(&schedule.prompt, MAX_PROMPT_CHARS);
        schedule.cron = config::clip_chars(schedule.cron.trim(), 80);
        schedule.catch_up = match schedule.catch_up.as_str() {
            CATCH_UP_ONCE => CATCH_UP_ONCE.to_string(),
            CATCH_UP_ALL => CATCH_UP_ALL.to_string(),
            _ => CATCH_UP_SKIP.to_string(),
        };
        if !schedule.template_id.is_empty() && !template_ids.contains(&schedule.template_id) {
            schedule.template_id.clear();
        }
        if schedule.created_at == 0 {
            schedule.created_at = now;
        }
    }
    file.schedules.truncate(MAX_SCHEDULES);
}

/// 生成一个不与已有 ID 冲突的新 ID。
/// Generates a fresh id that does not collide with existing ones.
fn unique_id(existing: &BTreeSet<String>) -> String {
    loop {
        let candidate = config::new_session_id();
        if !existing.contains(&candidate) {
            return candidate;
        }
    }
}

/// 校验 cron 或间隔表达式是否合法。
/// Validates a five-field cron expression or an `every:<minutes>` interval.
pub fn validate_cron(expr: &str) -> Result<(), String> {
    let expr = expr.trim();
    if expr.is_empty() {
        return Err("定时表达式不能为空".to_string());
    }
    if let Some(raw) = expr.strip_prefix("every:") {
        let minutes: u64 = raw
            .parse()
            .map_err(|_| "间隔格式应为 every:分钟数".to_string())?;
        if !(MIN_INTERVAL_MINUTES..=MAX_INTERVAL_MINUTES).contains(&minutes) {
            return Err("间隔分钟数超出允许范围（1–43200）".to_string());
        }
        return Ok(());
    }
    let parts: Vec<&str> = expr.split_whitespace().collect();
    if parts.len() != 5 {
        return Err("cron 需为 5 段：分 时 日 月 周".to_string());
    }
    let ranges = [(0, 59), (0, 23), (1, 31), (1, 12), (0, 6)];
    for (field, &(low, high)) in parts.iter().zip(ranges.iter()) {
        parse_cron_field(field, low, high)?;
    }
    Ok(())
}

/// 解析单个 cron 字段并校验取值范围。
/// Parses and validates a single cron field against its min/max bounds.
fn parse_cron_field(field: &str, low: i32, high: i32) -> Result<(), String> {
    for part in field.split(',') {
        if part.is_empty() {
            return Err("cron 字段含空项".to_string());
        }
        let (base, _step) = if let Some((left, right)) = part.split_once('/') {
            let step: i32 = right.parse().map_err(|_| "cron 步长非法".to_string())?;
            if step <= 0 {
                return Err("cron 步长必须大于 0".to_string());
            }
            (left, step)
        } else {
            (part, 1)
        };
        if base == "*" {
            continue;
        }
        let values: Vec<&str> = base.split('-').collect();
        if values.len() > 2 {
            return Err("cron 区间非法".to_string());
        }
        for value in &values {
            let parsed: i32 = value.parse().map_err(|_| "cron 数值非法".to_string())?;
            if parsed < low || parsed > high {
                return Err("cron 数值超出范围".to_string());
            }
        }
        if values.len() == 2
            && values[0].parse::<i32>().unwrap_or(0) > values[1].parse::<i32>().unwrap_or(0)
        {
            return Err("cron 区间起点不能大于终点".to_string());
        }
    }
    Ok(())
}

/// 判断某个值是否命中单个 cron 字段。
/// Checks whether a calendar value matches a single cron field.
fn field_matches(field: &str, value: i32, low: i32) -> bool {
    for part in field.split(',') {
        let (base, step) = if let Some((left, right)) = part.split_once('/') {
            (left, right.parse::<i32>().unwrap_or(1).max(1))
        } else {
            (part, 1)
        };
        if base == "*" {
            if (value - low) % step == 0 {
                return true;
            }
        } else if let Ok(exact) = base.parse::<i32>() {
            if exact == value {
                return true;
            }
        } else if let Some((start, end)) = base.split_once('-')
            && let (Ok(begin), Ok(finish)) = (start.parse::<i32>(), end.parse::<i32>())
            && value >= begin
            && value <= finish
            && (value - begin) % step == 0
        {
            return true;
        }
    }
    false
}

/// 判断五段 cron 是否命中给定的本地时间。
/// Checks whether a five-field cron expression matches the local calendar fields.
pub fn cron_matches(expr: &str, fields: LocalFields) -> bool {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    if parts.len() != 5 {
        return false;
    }
    field_matches(parts[0], fields.minute, 0)
        && field_matches(parts[1], fields.hour, 0)
        && field_matches(parts[2], fields.day, 1)
        && field_matches(parts[3], fields.month, 1)
        && field_matches(parts[4], fields.weekday, 0)
}

/// 判断某条定时任务在指定时刻是否到期。
/// Checks whether a schedule is due at the given Unix timestamp.
pub fn is_due(schedule: &Schedule, now_secs: u64) -> bool {
    if !schedule.enabled || schedule.last_fired == 0 || now_secs < schedule.last_fired {
        return false;
    }
    if minute_key(now_secs) == minute_key(schedule.last_fired) {
        return false;
    }
    let expr = schedule.cron.trim();
    if let Some(raw) = expr.strip_prefix("every:") {
        let minutes = raw.parse::<u64>().unwrap_or(0);
        return minutes > 0
            && now_secs.saturating_sub(schedule.last_fired) >= minutes.saturating_mul(60);
    }
    cron_matches(expr, local_fields(now_secs))
}

/// 展开模板占位符（{date} / {yesterday} / {time} / {bot}）。
/// Expands template placeholders ({date}, {yesterday}, {time}, {bot}).
pub fn render_prompt(text: &str, bot_name: &str, now_secs: u64) -> String {
    let now = local_fields(now_secs);
    let yesterday = local_fields(now_secs.saturating_sub(86_400));
    let rendered = text
        .replace("{date}", &format_date(now))
        .replace("{yesterday}", &format_date(yesterday))
        .replace("{time}", &format_clock(now))
        .replace("{bot}", bot_name);
    config::clip_chars(&rendered, MAX_PROMPT_CHARS)
}

/// 取定时任务实际使用的提示词模板正文。
/// Returns the effective prompt body of a schedule (template or inline).
fn schedule_body(file: &SchedulesFile, schedule: &Schedule) -> String {
    if schedule.template_id.is_empty() {
        schedule.prompt.clone()
    } else {
        file.templates
            .iter()
            .find(|item| item.id == schedule.template_id && item.enabled)
            .map(|item| item.prompt.clone())
            .unwrap_or_else(|| schedule.prompt.clone())
    }
}

/// 返回本轮到期的所有定时任务及其展开后的提示词。
/// Returns all due schedules together with their expanded prompt text.
pub fn due_schedules(
    file: &SchedulesFile,
    bot_name_for: impl Fn(&str) -> Option<String>,
    now_secs: u64,
) -> Vec<(String, String)> {
    let mut result = Vec::new();
    for schedule in &file.schedules {
        if !is_due(schedule, now_secs) {
            continue;
        }
        let Some(bot_name) = bot_name_for(&schedule.bot_id) else {
            continue;
        };
        let prompt = render_prompt(&schedule_body(file, schedule), &bot_name, now_secs);
        if !prompt.trim().is_empty() {
            result.push((schedule.id.clone(), prompt));
        }
    }
    result
}

/// 找出某条 cron 在 `(from_secs, to_secs]` 区间内错过的自然分钟（最多取末尾 limit 个）。
/// Returns the last `limit` cron-matching minute timestamps in `(from_secs, to_secs]`.
fn missed_cron_minutes(expr: &str, from_secs: u64, to_secs: u64, limit: usize) -> Vec<u64> {
    if limit == 0 || to_secs <= from_secs {
        return Vec::new();
    }
    let start = (from_secs / 60).saturating_mul(60).saturating_add(60);
    let end = from_secs
        .saturating_add(MAX_CATCH_UP_WINDOW_SECS)
        .min(to_secs);
    let mut hits = Vec::new();
    let mut cursor = start;
    while cursor <= end {
        if cron_matches(expr, local_fields(cursor)) {
            hits.push(cursor);
            if hits.len() > limit {
                hits.remove(0);
            }
        }
        cursor = match cursor.checked_add(60) {
            Some(next) => next,
            None => break,
        };
    }
    hits
}

/// 检查并补跑应用关闭期间错过的 cron 触发；返回 `(schedule_id, prompt, fired_at)`。
/// Returns catch-up firings missed while the app was closed, with their scheduled timestamps.
pub fn catch_up_schedules(
    file: &SchedulesFile,
    bot_name_for: impl Fn(&str) -> Option<String>,
    now_secs: u64,
) -> Vec<(String, String, u64)> {
    let mut result = Vec::new();
    for schedule in &file.schedules {
        if !schedule.enabled
            || schedule.last_fired == 0
            || schedule.last_fired >= now_secs
            || schedule.catch_up == CATCH_UP_SKIP
            || schedule.cron.trim().starts_with("every:")
        {
            continue;
        }
        let Some(bot_name) = bot_name_for(&schedule.bot_id) else {
            continue;
        };
        let limit = if schedule.catch_up == CATCH_UP_ALL {
            MAX_CATCH_UP_RUNS
        } else {
            1
        };
        let body = schedule_body(file, schedule);
        for fired_at in missed_cron_minutes(&schedule.cron, schedule.last_fired, now_secs, limit) {
            let prompt = render_prompt(&body, &bot_name, fired_at);
            if !prompt.trim().is_empty() {
                result.push((schedule.id.clone(), prompt, fired_at));
            }
        }
    }
    result
}

/// 记录一次定时任务触发时间。
/// Records the firing time of a schedule.
pub fn mark_fired(file: &mut SchedulesFile, id: &str, now_secs: u64) {
    if let Some(schedule) = file.schedules.iter_mut().find(|item| item.id == id) {
        schedule.last_fired = now_secs;
    }
}

/// 新建一条定时任务时把 last_fired 设为当前时间（下一周期才首次触发）。
/// Arms a new schedule at the current time so it fires on the next period.
pub fn arm_schedule(schedule: &mut Schedule, now_secs: u64) {
    schedule.last_fired = now_secs;
}
