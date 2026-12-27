//! 本地 CLI token 消耗记录：优先解析 CLI 输出中的真实 usage，缺失时按文本长度估算。
//! Local CLI token usage tracking: parses real usage from CLI output when available,
//! falling back to text-length estimates otherwise.

use crate::config;
use crate::trigger;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

/// Current schema version of usage.json.
pub const USAGE_VERSION: u32 = 2;
/// File name inside the private configuration directory.
pub const USAGE_FILE_NAME: &str = "usage.json";
/// Number of days shown in the usage pop-up (one month).
pub const POPUP_DAYS: usize = 30;
/// Maximum number of days retained in usage.json; older records are cleared automatically.
pub const KEEP_DAYS: usize = POPUP_DAYS;
/// Maximum characters kept in one pending usage scanner line.
const SCANNER_LINE_CAP: usize = 16 * 1024;

/// One token usage observation from a CLI run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UsageSample {
    /// Input / prompt tokens.
    pub input_tokens: u64,
    /// Output / completion tokens.
    pub output_tokens: u64,
    /// True when derived from character counts instead of CLI-reported usage.
    pub estimated: bool,
}

impl UsageSample {
    /// 返回本次样本的总 token 数。
    /// Returns the total token count of this sample.
    pub fn total(self) -> u64 {
        self.input_tokens.saturating_add(self.output_tokens)
    }

    /// 按文本长度估算 token：中文与全角字符按 1 token，ASCII 每 4 字符约 1 token。
    /// Estimates tokens from text length: CJK/full-width chars count as 1 token,
    /// ASCII roughly 1 token per 4 characters.
    pub fn estimate(input_text: &str, output_text: &str) -> Self {
        let (input_cjk, input_ascii) = rough_chars(input_text);
        let (output_cjk, output_ascii) = rough_chars(output_text);
        Self {
            input_tokens: input_cjk + input_ascii.div_ceil(4),
            output_tokens: output_cjk + output_ascii.div_ceil(4),
            estimated: true,
        }
    }
}

/// 估算一段文本的 token 数，与 `UsageSample::estimate` 使用同一口径。
/// Estimates tokens for one text using the same rule as `UsageSample::estimate`.
pub fn estimate_tokens(text: &str) -> u64 {
    let (wide, narrow) = rough_chars(text);
    tokens_from_chars(wide, narrow)
}

/// 按宽字符/窄字符数量估算 token，供无需分配字符串的预检使用。
/// Estimates tokens from wide/narrow character counts without allocating a string.
pub fn tokens_from_chars(wide: u64, narrow: u64) -> u64 {
    wide.saturating_add(narrow.div_ceil(4))
}

/// 用真实 usage 校准系数估算一段文本的 token（ratio 为 1.0 时与 `estimate_tokens` 等价）。
/// Estimates tokens with a calibration ratio learned from real CLI usage (1.0 matches `estimate_tokens`).
pub fn estimate_tokens_calibrated(text: &str, ratio: f64) -> u64 {
    let (wide, narrow) = rough_chars(text);
    tokens_from_chars_calibrated(wide, narrow, ratio)
}

/// 按宽/窄字符数与校准系数估算 token。
/// Estimates tokens from wide/narrow character counts and a calibration ratio.
pub fn tokens_from_chars_calibrated(wide: u64, narrow: u64, ratio: f64) -> u64 {
    let base = tokens_from_chars(wide, narrow);
    if !ratio.is_finite() || ratio <= 1.0 {
        return base;
    }
    ((base as f64) * ratio).ceil() as u64
}

/// 真实 usage 校准窗口的最大样本权重（指数衰减，近似最近 20 次）。
/// Maximum sample weight for the calibration window (exponential decay, ~20 recent runs).
const CALIBRATION_MAX_WEIGHT: u64 = 20;

/// 基于真实样本的输入 token 校准数据。
/// Calibration state learned from real input-token observations.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Calibration {
    /// 估算基线 token 累计值。
    /// Cumulative baseline token estimate.
    #[serde(default)]
    pub baseline_tokens: u64,
    /// CLI 报告的真实输入 token 累计值。
    /// Cumulative real input tokens reported by the CLI.
    #[serde(default)]
    pub real_input_tokens: u64,
    /// 累计样本权重。
    /// Cumulative sample weight.
    #[serde(default)]
    pub samples: u64,
}

impl Calibration {
    /// 加入一条真实样本，超过窗口上限后整体衰减以淡出旧样本。
    /// Adds one real observation, decaying older samples once the window is full.
    pub fn push(&mut self, baseline_tokens: u64, real_input_tokens: u64) {
        if baseline_tokens == 0 || real_input_tokens == 0 {
            return;
        }
        if self.samples >= CALIBRATION_MAX_WEIGHT {
            self.baseline_tokens /= 2;
            self.real_input_tokens /= 2;
            self.samples = self.samples.div_ceil(2);
        }
        self.baseline_tokens = self
            .baseline_tokens
            .saturating_add(baseline_tokens.min(1_000_000));
        self.real_input_tokens = self
            .real_input_tokens
            .saturating_add(real_input_tokens.min(1_000_000));
        self.samples = self.samples.saturating_add(1);
    }

    /// 返回真实输入 token 与基线估算的比值；样本不足或异常时返回 None。
    /// Returns the real-to-baseline ratio, or None when there are too few or invalid samples.
    pub fn ratio(&self) -> Option<f64> {
        if self.samples < 3 || self.baseline_tokens == 0 || self.real_input_tokens == 0 {
            return None;
        }
        let raw = self.real_input_tokens as f64 / self.baseline_tokens as f64;
        (raw.is_finite() && (0.25..=3.0).contains(&raw)).then_some(raw)
    }
}

/// 根据账本中的真实样本返回当前估算校准系数；未校准时返回 1.0。
/// Returns the learned calibration ratio from the ledger, or 1.0 when uncalibrated.
pub fn calibration_ratio(file: &UsageFile) -> f64 {
    file.calibration.ratio().unwrap_or(1.0)
}

/// 统计中文/全角字符与其余字符数量。
/// Counts CJK/full-width characters and other characters separately.
pub fn rough_chars(text: &str) -> (u64, u64) {
    let mut wide = 0u64;
    let mut narrow = 0u64;
    for ch in text.chars() {
        if ('\u{2E80}'..='\u{9FFF}').contains(&ch)
            || ('\u{F900}'..='\u{FAFF}').contains(&ch)
            || ('\u{FF00}'..='\u{FFEF}').contains(&ch)
        {
            wide += 1;
        } else {
            narrow += 1;
        }
    }
    (wide, narrow)
}

/// 忽略 ASCII 大小写查找子串，避免预筛时分配小写副本。
/// Case-insensitive ASCII substring check without allocating a lowercased copy.
fn contains_ascii_ci(bytes: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    if bytes.len() < needle.len() {
        return false;
    }
    bytes
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}

/// 廉价预筛：所有受支持的 usage 字段都含 `token` 或 `usage`。
/// Cheap pre-filter: every supported usage key contains `token` or `usage`.
fn has_usage_hint(line: &str) -> bool {
    let bytes = line.as_bytes();
    contains_ascii_ci(bytes, b"token") || contains_ascii_ci(bytes, b"usage")
}

/// 从一行输出中提取真实 token 用量（支持 JSON 结构化输出与常见文本摘要）。
/// Extracts real token usage from one output line (JSON or common text summaries).
pub fn parse_usage_line(line: &str) -> Option<UsageSample> {
    let trimmed = line.trim();
    if trimmed.is_empty() || !has_usage_hint(trimmed) {
        return None;
    }
    if trimmed.starts_with('{')
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed)
        && let Some((input, output)) = find_usage(&value)
        && (input > 0 || output > 0)
    {
        return Some(UsageSample {
            input_tokens: input,
            output_tokens: output,
            estimated: false,
        });
    }
    parse_usage_text(trimmed)
}

/// 递归查找 JSON 中的 usage / result 对象并提取 token 数字。
/// Recursively locates a usage / result object and extracts token numbers.
fn find_usage(value: &serde_json::Value) -> Option<(u64, u64)> {
    let obj = value.as_object()?;
    for key in ["usage", "result", "message"] {
        if let Some(child) = obj.get(key)
            && let Some(found) = find_usage(child)
        {
            return Some(found);
        }
    }
    let input = [
        "input_tokens",
        "prompt_tokens",
        "inputTokens",
        "promptTokens",
    ]
    .iter()
    .find_map(|key| obj.get(*key).and_then(as_u64));
    let output = [
        "output_tokens",
        "completion_tokens",
        "outputTokens",
        "completionTokens",
    ]
    .iter()
    .find_map(|key| obj.get(*key).and_then(as_u64));
    if input.is_some() || output.is_some() {
        return Some((input.unwrap_or(0), output.unwrap_or(0)));
    }
    ["total_tokens", "totalTokens"]
        .iter()
        .find_map(|key| obj.get(*key).and_then(as_u64))
        .map(|total| (total, 0))
}

/// 把 JSON 数字或纯数字字符串转为 u64。
/// Converts a JSON number or numeric string to u64.
fn as_u64(value: &serde_json::Value) -> Option<u64> {
    value.as_u64().or_else(|| {
        value
            .as_str()
            .and_then(|text| text.trim().parse::<u64>().ok())
    })
}

/// 解析纯文本中的 token 摘要，例如 `input_tokens: 120 output_tokens: 34`。
/// Parses plain-text token summaries such as `input_tokens: 120 output_tokens: 34`.
fn parse_usage_text(line: &str) -> Option<UsageSample> {
    let lower = line.to_ascii_lowercase();
    let input = [
        "input_tokens:",
        "input_tokens=",
        "prompt_tokens:",
        "prompt_tokens=",
    ]
    .iter()
    .find_map(|key| number_after(&lower, key));
    let output = [
        "output_tokens:",
        "output_tokens=",
        "completion_tokens:",
        "completion_tokens=",
    ]
    .iter()
    .find_map(|key| number_after(&lower, key));
    if input.is_some() || output.is_some() {
        return Some(UsageSample {
            input_tokens: input.unwrap_or(0),
            output_tokens: output.unwrap_or(0),
            estimated: false,
        });
    }
    let total = ["total tokens:", "tokens used:", "total_tokens:"]
        .iter()
        .find_map(|key| number_after(&lower, key))?;
    Some(UsageSample {
        input_tokens: total,
        output_tokens: 0,
        estimated: false,
    })
}

/// 从关键字之后读取第一个非负整数。
/// Reads the first non-negative integer following a keyword.
fn number_after(text: &str, key: &str) -> Option<u64> {
    let start = text.find(key)? + key.len();
    let rest = text[start..].trim_start();
    let digits: String = rest
        .chars()
        .take_while(|ch| ch.is_ascii_digit() || *ch == ',')
        .filter(|ch| *ch != ',')
        .collect();
    digits.parse::<u64>().ok()
}

/// 流式输出中的 usage 扫描器：按行缓冲并返回最新一条真实样本。
/// Streaming usage scanner: buffers lines and returns the latest real sample.
#[derive(Default)]
pub struct UsageScanner {
    pending: String,
}

impl UsageScanner {
    /// 创建空扫描器。
    /// Creates an empty usage scanner.
    pub fn new() -> Self {
        Self::default()
    }

    /// 追加一段输出；若解析到真实 token 用量则返回该样本。
    /// Appends one output chunk; returns a sample when real token usage is found.
    pub fn push(&mut self, chunk: &str) -> Option<UsageSample> {
        self.pending.push_str(chunk);
        if self.pending.len() > SCANNER_LINE_CAP {
            let cut = self.pending.len() - SCANNER_LINE_CAP;
            let mut boundary = cut;
            while boundary < self.pending.len() && !self.pending.is_char_boundary(boundary) {
                boundary += 1;
            }
            self.pending = self.pending[boundary.min(self.pending.len())..].to_string();
        }
        let mut found = None;
        let mut consumed = 0usize;
        while let Some(rel) = self.pending[consumed..].find('\n') {
            let pos = consumed + rel;
            if let Some(sample) = parse_usage_line(&self.pending[..pos]) {
                found = Some(sample);
            }
            consumed = pos + 1;
        }
        if consumed > 0 {
            self.pending.drain(..consumed);
        }
        found
    }

    /// 结束扫描时检查剩余未换行的内容。
    /// Checks the remaining unterminated line when the stream ends.
    pub fn finish(&mut self) -> Option<UsageSample> {
        let rest = std::mem::take(&mut self.pending);
        parse_usage_line(&rest)
    }
}

/// 某个机器人某一天的 token 消耗汇总。
/// Token usage summary for one bot on one day.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BotDayUsage {
    /// 机器人显示名称。
    /// Bot display name.
    #[serde(default)]
    pub bot_name: String,
    /// CLI 提供者名称。
    /// CLI provider label.
    #[serde(default)]
    pub provider: String,
    /// 输入 token 数。
    /// Input token count.
    #[serde(default)]
    pub input_tokens: u64,
    /// 输出 token 数。
    /// Output token count.
    #[serde(default)]
    pub output_tokens: u64,
    /// 是否包含估算值（有真实样本时为 false）。
    /// Whether the record includes estimates (false once a real sample is seen).
    #[serde(default)]
    pub estimated: bool,
    /// 当天运行次数。
    /// Number of runs recorded that day.
    #[serde(default)]
    pub runs: u32,
    /// 内部辅助任务（凝练 / 合并 / 报告）的输入 token 数。
    /// Input tokens used by internal tasks (distill / merge / report).
    #[serde(default)]
    pub internal_input_tokens: u64,
    /// 内部辅助任务的输出 token 数。
    /// Output tokens used by internal tasks.
    #[serde(default)]
    pub internal_output_tokens: u64,
    /// 内部辅助任务运行次数。
    /// Number of internal runs recorded that day.
    #[serde(default)]
    pub internal_runs: u32,
}

impl BotDayUsage {
    /// 返回输入与输出 token 之和（不含内部任务）。
    /// Returns the sum of input and output tokens (excluding internal tasks).
    pub fn total(&self) -> u64 {
        self.input_tokens.saturating_add(self.output_tokens)
    }

    /// 返回内部任务 token 之和。
    /// Returns the token count used by internal tasks.
    pub fn internal_total(&self) -> u64 {
        self.internal_input_tokens
            .saturating_add(self.internal_output_tokens)
    }

    /// 返回含内部任务在内的总 token 数。
    /// Returns total tokens including internal tasks.
    pub fn grand_total(&self) -> u64 {
        self.total().saturating_add(self.internal_total())
    }

    /// 返回含内部任务在内的输入 token 数。
    /// Returns input tokens including internal tasks.
    pub fn input_with_internal(&self) -> u64 {
        self.input_tokens.saturating_add(self.internal_input_tokens)
    }

    /// 返回含内部任务在内的输出 token 数。
    /// Returns output tokens including internal tasks.
    pub fn output_with_internal(&self) -> u64 {
        self.output_tokens
            .saturating_add(self.internal_output_tokens)
    }
}

/// 某一天所有机器人的 token 消耗。
/// Token usage for all bots on one day.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DayUsage {
    /// 按机器人 id 聚合。
    /// Aggregated by bot id.
    #[serde(default)]
    pub bots: BTreeMap<String, BotDayUsage>,
}

impl DayUsage {
    /// 返回当天全部机器人的总 token 数。
    /// Returns the total tokens across all bots for that day.
    pub fn total(&self) -> u64 {
        self.bots
            .values()
            .fold(0u64, |sum, entry| sum.saturating_add(entry.total()))
    }

    /// 返回当天全部机器人含内部任务在内的总 token 数。
    /// Returns total tokens across all bots including internal tasks.
    pub fn grand_total(&self) -> u64 {
        self.bots
            .values()
            .fold(0u64, |sum, entry| sum.saturating_add(entry.grand_total()))
    }

    /// 当天是否存在估算值。
    /// Returns whether any part of the day is estimated.
    pub fn estimated(&self) -> bool {
        self.bots.values().any(|entry| entry.estimated)
    }
}

/// 持久化在 usage.json 中的消耗账本。
/// Usage ledger persisted in usage.json.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UsageFile {
    /// Schema version.
    #[serde(default = "default_version")]
    pub version: u32,
    /// 按 YYYY-MM-DD 索引的每日消耗。
    /// Daily usage indexed by YYYY-MM-DD.
    #[serde(default)]
    pub days: BTreeMap<String, DayUsage>,
    /// 基于真实样本的输入 token 校准状态。
    /// Calibration state learned from real input-token observations.
    #[serde(default)]
    pub calibration: Calibration,
}

/// 返回当前账本版本。
/// Returns the current ledger version.
fn default_version() -> u32 {
    USAGE_VERSION
}

impl Default for UsageFile {
    fn default() -> Self {
        Self {
            version: USAGE_VERSION,
            days: BTreeMap::new(),
            calibration: Calibration::default(),
        }
    }
}

/// 弹窗中一天方块的数据。
/// Data for one day cell in the usage pop-up.
#[derive(Clone, Debug)]
pub struct DayCell {
    /// YYYY-MM-DD。
    /// YYYY-MM-DD.
    pub date: String,
    /// 当日总 token 数。
    /// Total tokens for that day.
    pub total: u64,
    /// 是否包含估算值。
    /// Whether the day includes estimated usage.
    pub estimated: bool,
    /// 色阶：0 白、1 灰、2 绿、3 黄、4 红。
    /// Colour level: 0 white, 1 grey, 2 green, 3 yellow, 4 red.
    pub level: u8,
    /// 按机器人名称与 provider 聚合的当日明细。
    /// Per-bot breakdown for that day.
    pub bots: Vec<(String, String, u64)>,
    /// 其中内部辅助任务消耗的 token 数。
    /// Token count contributed by internal tasks.
    pub internal_total: u64,
}

impl UsageFile {
    /// 读取本机 usage.json；缺失或损坏时返回空账本。
    /// Loads usage.json; returns an empty ledger when missing or corrupt.
    pub fn load() -> Self {
        let Ok(dir) = config::config_dir() else {
            return Self::default();
        };
        let Ok(text) = std::fs::read_to_string(dir.join(USAGE_FILE_NAME)) else {
            return Self::default();
        };
        let mut file: Self = serde_json::from_str(&text).unwrap_or_default();
        file.version = USAGE_VERSION;
        // 启动时立即清空超过 1 个月的旧记录并写回磁盘。
        // Clear records older than one month at startup and persist right away.
        if file.prune() {
            let _ = file.save();
        }
        file
    }

    /// 原子写入本机 usage.json（目录 0700、文件 0600）。
    /// Atomically writes usage.json (dir 0700, file 0600).
    pub fn save(&mut self) -> Result<(), String> {
        let dir = config::config_dir()?;
        self.prune();
        let text = serde_json::to_string_pretty(&self).map_err(|err| err.to_string())?;
        config::write_private_json(&dir, USAGE_FILE_NAME, &text)
    }

    /// 记录一次运行消耗；真实样本会覆盖当天的估算标记。
    /// Records one run's usage; a real sample clears the estimated flag for that day/bot.
    pub fn record(
        &mut self,
        date: &str,
        bot_id: &str,
        bot_name: &str,
        provider: &str,
        sample: UsageSample,
    ) {
        if sample.total() == 0 || date.len() != 10 {
            return;
        }
        let entry = self
            .days
            .entry(date.to_string())
            .or_default()
            .bots
            .entry(config::clip_chars(bot_id, 120))
            .or_insert_with(|| BotDayUsage {
                bot_name: config::clip_chars(bot_name, 120),
                provider: config::clip_chars(provider, 80),
                estimated: sample.estimated,
                ..BotDayUsage::default()
            });
        entry.input_tokens = entry.input_tokens.saturating_add(sample.input_tokens);
        entry.output_tokens = entry.output_tokens.saturating_add(sample.output_tokens);
        entry.runs = entry.runs.saturating_add(1);
        if !sample.estimated {
            entry.estimated = false;
        }
        self.prune();
    }

    /// 记录一次内部辅助任务（凝练 / 记忆合并 / 展示自我报告）的消耗。
    /// Records one internal auxiliary task's token usage.
    pub fn record_internal(
        &mut self,
        date: &str,
        bot_id: &str,
        bot_name: &str,
        provider: &str,
        sample: UsageSample,
    ) {
        if sample.total() == 0 || date.len() != 10 {
            return;
        }
        let entry = self
            .days
            .entry(date.to_string())
            .or_default()
            .bots
            .entry(config::clip_chars(bot_id, 120))
            .or_insert_with(|| BotDayUsage {
                bot_name: config::clip_chars(bot_name, 120),
                provider: config::clip_chars(provider, 80),
                estimated: sample.estimated,
                ..BotDayUsage::default()
            });
        entry.internal_input_tokens = entry
            .internal_input_tokens
            .saturating_add(sample.input_tokens);
        entry.internal_output_tokens = entry
            .internal_output_tokens
            .saturating_add(sample.output_tokens);
        entry.internal_runs = entry.internal_runs.saturating_add(1);
        if !sample.estimated {
            entry.estimated = false;
        }
        self.prune();
    }

    /// 用一条真实 usage 样本更新输入 token 校准系数。
    /// Updates the input-token calibration ratio with one real usage sample.
    pub fn record_calibration(&mut self, baseline_tokens: u64, real_input_tokens: u64) {
        self.calibration.push(baseline_tokens, real_input_tokens);
    }

    /// 按每百万 token 单价估算今天的费用（含内部任务）。
    /// Estimates today's cost from per-million-token prices (including internal tasks).
    pub fn today_cost(&self, input_price: f64, output_price: f64) -> f64 {
        let Some(day) = self.days.get(&today_key()) else {
            return 0.0;
        };
        let input = day.bots.values().fold(0u64, |sum, entry| {
            sum.saturating_add(entry.input_with_internal())
        });
        let output = day.bots.values().fold(0u64, |sum, entry| {
            sum.saturating_add(entry.output_with_internal())
        });
        (input as f64 * input_price.max(0.0) + output as f64 * output_price.max(0.0)) / 1_000_000.0
    }

    /// 只保留最近 KEEP_DAYS（一个月）个本地自然日，超过自动清空；返回是否删除过记录。
    /// Keeps only the most recent KEEP_DAYS (one month) local calendar days and reports
    /// whether any record was dropped.
    pub fn prune(&mut self) -> bool {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let cutoff = date_key(now.saturating_sub(((KEEP_DAYS - 1) as u64) * 86_400));
        let before = self.days.len();
        self.days.retain(|day, _| day >= &cutoff);
        while self.days.len() > KEEP_DAYS {
            if let Some(first) = self.days.keys().next().cloned() {
                self.days.remove(&first);
            } else {
                break;
            }
        }
        self.days.len() != before
    }

    /// 生成最近 count 天的方块数据，按近 window 天最大值自动分档。
    /// Builds day cells for the last `count` days, scaling colours to the window maximum.
    pub fn recent_days(&self, count: usize) -> Vec<DayCell> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let mut cells = Vec::with_capacity(count);
        let mut all = Vec::with_capacity(count);
        for offset in (0..count).rev() {
            let secs = now.saturating_sub((offset as u64) * 86_400);
            let date = date_key(secs);
            let usage = self.days.get(&date);
            let total = usage.map(DayUsage::grand_total).unwrap_or(0);
            let internal_total = usage
                .map(|day| {
                    day.bots.values().fold(0u64, |sum, entry| {
                        sum.saturating_add(entry.internal_total())
                    })
                })
                .unwrap_or(0);
            let estimated = usage.map(DayUsage::estimated).unwrap_or(false);
            let mut bots: Vec<(String, String, u64)> = usage
                .map(|day| {
                    day.bots
                        .values()
                        .map(|entry| {
                            (
                                entry.bot_name.clone(),
                                entry.provider.clone(),
                                entry.grand_total(),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            bots.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
            all.push((date, total, estimated, internal_total, bots));
        }
        let max = all
            .iter()
            .map(|(_, total, _, _, _)| *total)
            .max()
            .unwrap_or(0);
        for (date, total, estimated, internal_total, bots) in all {
            let level = color_level(total, max);
            cells.push(DayCell {
                date,
                total,
                estimated,
                level,
                bots,
                internal_total,
            });
        }
        cells
    }

    /// 返回最近 count 天某个机器人的每日总 token 数。
    /// Returns per-day totals for one bot over the last `count` days.
    pub fn bot_daily_totals(&self, bot_id: &str, count: usize) -> Vec<DayCell> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let mut raw = Vec::with_capacity(count);
        for offset in (0..count).rev() {
            let secs = now.saturating_sub((offset as u64) * 86_400);
            let date = date_key(secs);
            let entry = self.days.get(&date).and_then(|day| day.bots.get(bot_id));
            let total = entry.map(BotDayUsage::grand_total).unwrap_or(0);
            let internal_total = entry.map(BotDayUsage::internal_total).unwrap_or(0);
            let estimated = entry.map(|e| e.estimated).unwrap_or(false);
            let bots = entry
                .map(|e| vec![(e.bot_name.clone(), e.provider.clone(), e.grand_total())])
                .unwrap_or_default();
            raw.push((date, total, estimated, internal_total, bots));
        }
        let max = raw
            .iter()
            .map(|(_, total, _, _, _)| *total)
            .max()
            .unwrap_or(0);
        raw.into_iter()
            .map(|(date, total, estimated, internal_total, bots)| DayCell {
                date,
                total,
                estimated,
                level: color_level(total, max),
                bots,
                internal_total,
            })
            .collect()
    }
}

/// 计算某一天在最近窗口中的色阶（0 白 / 1 灰 / 2 绿 / 3 黄 / 4 红）。
/// Computes the colour level (0 white / 1 grey / 2 green / 3 yellow / 4 red).
pub fn color_level(total: u64, max: u64) -> u8 {
    if total == 0 || max == 0 {
        return 0;
    }
    // 总消耗极小时按绝对数量分档，避免全部挤在红色。
    // For very small totals, use absolute steps so low usage still has contrast.
    if max < 4 {
        return total.min(4) as u8;
    }
    let ratio = total as f64 / max as f64;
    if ratio <= 0.25 {
        1
    } else if ratio <= 0.55 {
        2
    } else if ratio <= 0.80 {
        3
    } else {
        4
    }
}

/// 把 Unix 秒转为本地 YYYY-MM-DD。
/// Converts Unix seconds to local YYYY-MM-DD.
fn date_key(secs: u64) -> String {
    trigger::format_date(trigger::local_fields(secs))
}

/// 返回当前本地日期 YYYY-MM-DD。
/// Returns today's local date as YYYY-MM-DD.
pub fn today_key() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    date_key(secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_usage_from_json_and_text() {
        let json = r#"{"type":"result","usage":{"input_tokens":1200,"output_tokens":340}}"#;
        let sample = parse_usage_line(json).unwrap();
        assert_eq!(sample.total(), 1540);
        assert!(!sample.estimated);

        let openai = r#"{"usage":{"prompt_tokens":80,"completion_tokens":20}}"#;
        assert_eq!(parse_usage_line(openai).unwrap().total(), 100);

        let camel = r#"{"usage":{"inputTokens":10,"outputTokens":5}}"#;
        assert_eq!(parse_usage_line(camel).unwrap().total(), 15);

        let text = "input_tokens: 64 output_tokens: 16";
        assert_eq!(parse_usage_line(text).unwrap().total(), 80);

        // Context-window hints are not usage reports.
        assert_eq!(
            parse_usage_line(r#"{"tokensBefore":1000,"estimatedTokensAfter":1200}"#),
            None
        );
    }

    #[test]
    fn scanner_returns_latest_real_sample_across_chunks() {
        let mut scanner = UsageScanner::new();
        assert_eq!(
            scanner.push(
                "{\"type\":\"assistant\",\"usage\":{\"input_tokens\":10,\"output_tokens\":2}}\n"
            ),
            Some(UsageSample {
                input_tokens: 10,
                output_tokens: 2,
                estimated: false
            })
        );
        assert_eq!(scanner.push("noise\n"), None);
        assert_eq!(scanner.finish(), None);
    }

    #[test]
    fn estimate_and_color_levels_are_bounded() {
        let sample = UsageSample::estimate("你好abc", "ok");
        assert!(sample.estimated);
        assert_eq!(sample.input_tokens, 3);
        assert_eq!(sample.output_tokens, 1);
        assert_eq!(color_level(0, 1000), 0);
        assert_eq!(color_level(100, 1000), 1);
        assert_eq!(color_level(400, 1000), 2);
        assert_eq!(color_level(700, 1000), 3);
        assert_eq!(color_level(1000, 1000), 4);
    }

    #[test]
    fn ledger_records_and_prunes() {
        let mut file = UsageFile::default();
        let today = today_key();
        file.record(
            &today,
            "bot1",
            "小平",
            "Pi",
            UsageSample::estimate("abcd", "ef"),
        );
        file.record(
            &today,
            "bot1",
            "小平",
            "Pi",
            UsageSample {
                input_tokens: 10,
                output_tokens: 5,
                estimated: false,
            },
        );
        let day = file.days.get(&today).unwrap();
        assert_eq!(day.total(), 17);
        assert!(!day.estimated());
        let cells = file.recent_days(POPUP_DAYS);
        assert_eq!(cells.len(), POPUP_DAYS);
        assert_eq!(cells.last().unwrap().total, 17);
    }

    #[test]
    fn ledger_drops_records_older_than_one_month() {
        assert_eq!(KEEP_DAYS, POPUP_DAYS);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let stale = date_key(now.saturating_sub(40 * 86_400));
        let old = date_key(now.saturating_sub((KEEP_DAYS + 2) as u64 * 86_400));
        let recent = date_key(now.saturating_sub((KEEP_DAYS - 1) as u64 * 86_400));
        let today = today_key();
        let mut file = UsageFile::default();
        for day in [&stale, &old, &recent, &today] {
            file.days.insert(
                day.clone(),
                DayUsage {
                    bots: BTreeMap::from([(
                        "bot1".to_string(),
                        BotDayUsage {
                            input_tokens: 10,
                            output_tokens: 5,
                            ..BotDayUsage::default()
                        },
                    )]),
                },
            );
        }
        assert!(file.prune());
        assert!(!file.days.contains_key(&stale));
        assert!(!file.days.contains_key(&old));
        assert!(file.days.contains_key(&recent));
        assert!(file.days.contains_key(&today));
        assert!(!file.prune());
    }
}
