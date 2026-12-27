//! 省 Token 策略：请求前预算预估与闸门、精简上下文、成本档位、重复提交去重与内部任务裁剪。
//! Token-frugal request policies: budget estimation/gating, lean context, cost presets,
//! duplicate submit suppression and internal-task transcript trimming.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::{self, BotConfig, GlobalFile, Provider};
use crate::i18n;
use crate::skills::{self, Skill, TranscriptMessage};
use crate::usage::{self, UsageFile};

/// 推荐配置里的单请求输入预算（tokens）。
/// Suggested maximum input tokens per request in the recommended preset.
pub const RECOMMENDED_MAX_INPUT_TOKENS: u64 = 60_000;
/// 重复提交去重的时间窗口（秒）。
/// Time window in seconds for duplicate submit suppression.
pub const DEDUPE_WINDOW_SECS: u64 = 5;
/// 内存中保留的最近提交记录条数上限。
/// Maximum number of recent submissions kept in memory.
pub const MAX_RECENT_SUBMITS: usize = 32;
/// 凝练精华本地裁剪后的最大消息条数。
/// Maximum transcript messages kept for skill distillation.
pub const DISTILL_MAX_MESSAGES: usize = 20;
/// 凝练精华本地裁剪后的最大字符数。
/// Maximum transcript characters kept for skill distillation.
pub const DISTILL_MAX_CHARS: usize = 24_000;
/// 精简上下文中每份记忆文件注入的摘要字符数。
/// Excerpt characters injected per memory file in lean context mode.
pub const MEMORY_EXCERPT_CHARS: usize = 1_200;
/// 精简 Skills 清单中每份 Skill 的一句话用途上限。
/// Description characters kept per Skill in the lean manifest.
pub const SKILL_MANIFEST_DESC_CHARS: usize = 60;

/// 一次请求发送前的输入 token 预估拆分。
/// Pre-flight input token estimate split by context source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PromptBudget {
    /// 角色、系统提示词等固定前缀。
    /// Persona / system prompt fixed prefix.
    pub fixed: u64,
    /// 注入的 Skills 文本。
    /// Injected Skills text.
    pub skills: u64,
    /// 注入的思维沉淀记忆。
    /// Injected memory files.
    pub memory: u64,
    /// 本轮任务文本。
    /// Current task text.
    pub task: u64,
}

impl PromptBudget {
    /// 返回预估输入 token 总数。
    /// Returns the total estimated input tokens.
    pub fn total(self) -> u64 {
        self.fixed
            .saturating_add(self.skills)
            .saturating_add(self.memory)
            .saturating_add(self.task)
    }

    /// 格式化为输入区展示的一行摘要。
    /// Formats a one-line summary shown near the composer.
    pub fn summary(self) -> String {
        i18n::format_tr(
            "预估输入 ~{} tokens（固定 {} · Skills {} · 记忆 {} · 任务 {}）",
            &[
                self.total().to_string(),
                self.fixed.to_string(),
                self.skills.to_string(),
                self.memory.to_string(),
                self.task.to_string(),
            ],
        )
    }
}

/// 生成请求前预算拆分：记忆按字节/字符数估算，避免每次重绘读取全文。
/// Builds the pre-flight budget split; memory is estimated from byte size so renders stay cheap.
pub fn estimate_prompt(
    fixed: &str,
    skills_text: &str,
    memory_bytes: usize,
    task: &str,
) -> PromptBudget {
    estimate_prompt_calibrated(fixed, skills_text, memory_bytes, task, 1.0)
}

/// 带真实 usage 校准系数的请求前预算拆分。
/// Builds the pre-flight budget split using a calibration ratio learned from real usage.
pub fn estimate_prompt_calibrated(
    fixed: &str,
    skills_text: &str,
    memory_bytes: usize,
    task: &str,
    ratio: f64,
) -> PromptBudget {
    let (wide, narrow) = usage::rough_chars(fixed);
    let fixed_tokens = usage::tokens_from_chars_calibrated(wide, narrow, ratio);
    let (wide, narrow) = usage::rough_chars(skills_text);
    let skills_tokens = usage::tokens_from_chars_calibrated(wide, narrow, ratio);
    // 中英混排记忆按每 2 字节约 1 字符、每字符最多 1 token 保守估计。
    // Conservatively estimates mixed CJK/ASCII memory as one char per two bytes and one token per char.
    let memory_chars = (memory_bytes / 2) as u64;
    let memory_tokens = usage::tokens_from_chars_calibrated(memory_chars, 0, ratio);
    PromptBudget {
        fixed: fixed_tokens,
        skills: skills_tokens,
        memory: memory_tokens,
        task: usage::estimate_tokens_calibrated(task, ratio),
    }
}

/// 返回今日已累计消耗的 token 总数（含内部辅助任务）。
/// Returns the total tokens consumed today, including internal tasks.
pub fn today_total(usage_file: &UsageFile) -> u64 {
    usage_file
        .days
        .get(&usage::today_key())
        .map(usage::DayUsage::grand_total)
        .unwrap_or(0)
}

/// 检查单请求输入预算；上限为 0 表示不限制。
/// Checks the per-request input budget; zero means unlimited.
pub fn check_manual_budget(global: &GlobalFile, budget: PromptBudget) -> Result<(), String> {
    let total = budget.total();
    let limit = global.max_request_input_tokens;
    if limit > 0 && total > limit {
        return Err(i18n::format_tr(
            "本轮预估输入 {} tokens，超过单请求上限 {}；请精简 Skill/记忆或在设置中调整预算。",
            &[total.to_string(), limit.to_string()],
        ));
    }
    Ok(())
}

/// 检查自动触发（定时、任务队列、通知）的预算：单请求上限 + 每日总预算。
/// Checks automatic triggers (schedules, queue, notifications) against both budgets.
pub fn check_auto_budget(
    global: &GlobalFile,
    usage_file: &UsageFile,
    budget: PromptBudget,
) -> Result<(), String> {
    check_manual_budget(global, budget)?;
    let daily = global.daily_budget_tokens;
    if daily > 0 {
        let used = today_total(usage_file);
        let total = budget.total();
        if used.saturating_add(total) > daily {
            return Err(i18n::format_tr(
                "今日已用 {} tokens，加上本次 {} 将超过每日预算 {}，已跳过自动触发。",
                &[used.to_string(), total.to_string(), daily.to_string()],
            ));
        }
    }
    Ok(())
}

/// 检查自动触发的每日费用预算（¥）；0 表示不限制。
/// Checks the daily cost budget (¥) for automatic triggers; zero means unlimited.
pub fn check_auto_cost_budget(global: &GlobalFile, usage_file: &UsageFile) -> Result<(), String> {
    let limit = global.daily_cost_budget;
    if limit <= 0.0 {
        return Ok(());
    }
    let used = usage_file.today_cost(
        global.input_price_per_million,
        global.output_price_per_million,
    );
    if used > limit {
        return Err(i18n::format_tr(
            "今日已估算花费 ¥{:.2}，超过每日费用预算 ¥{:.2}，已跳过自动触发。",
            &[format!("{used:.2}"), format!("{limit:.2}")],
        ));
    }
    Ok(())
}

/// 把精简上下文策略写入全局设置（推荐配置的一部分）。
/// Applies the recommended token-saving defaults to global settings.
pub fn apply_recommended(global: &mut GlobalFile) {
    global.lean_context = true;
    global.dedupe_requests = true;
    global.max_request_input_tokens = RECOMMENDED_MAX_INPUT_TOKENS;
}

/// 生成精简 Skills 清单：仅注入名称、一句话用途与缓存文件路径，正文按需读取。
/// Builds a lean Skills manifest: names, one-line descriptions and cache paths; bodies are read on demand.
pub fn skill_manifest_block(skills: &[Skill], selected_ids: &[String]) -> Option<String> {
    let chosen: Vec<&Skill> = skills
        .iter()
        .filter(|skill| skill.enabled && selected_ids.iter().any(|id| id == &skill.id))
        .collect();
    if chosen.is_empty() {
        return None;
    }
    let root = skills::skill_cache_dir()
        .unwrap_or_else(|_| config::home_dir().unwrap_or_default().join(".isme/skill"));
    let mut out = String::new();
    out.push_str("# 已启用的 Skills（按需加载）\n\n");
    out.push_str("以下为本机已启用且被选入当前对话的 Skills；仅在需要时按给出的路径读取 SKILL.md 全文，不要预先整段加载。\n\n");
    for skill in chosen {
        let desc = skill.description.trim();
        let desc: String = desc.chars().take(SKILL_MANIFEST_DESC_CHARS).collect();
        let path = root.join(skills::cache_entry_name(skill)).join("SKILL.md");
        let display = config::shorten_home(&path);
        out.push_str(&format!(
            "- {}：{}（{}）\n",
            skill.name.trim(),
            desc,
            display
        ));
    }
    Some(out.replace('\0', ""))
}

/// 成本档位标识：省 / 均衡 / 强。
/// Cost preset identifiers: frugal / balanced / strong.
pub const COST_PRESET_FRUGAL: &str = "frugal";
pub const COST_PRESET_BALANCED: &str = "balanced";
pub const COST_PRESET_STRONG: &str = "strong";

/// 返回某档位在该 CLI 支持的推理强度中的取值；没有推理强度参数时返回空。
/// Returns the reasoning-effort value for a preset; empty when the CLI has no such levels.
pub fn preset_thinking(provider: Provider, preset: &str) -> &'static str {
    let levels = provider.thinking_levels();
    if levels.is_empty() {
        return "";
    }
    match preset {
        COST_PRESET_FRUGAL => levels[0],
        COST_PRESET_BALANCED => levels[(levels.len() - 1) / 2],
        COST_PRESET_STRONG => levels[levels.len() - 1],
        _ => "",
    }
}

/// 返回某档位对应的最大轮数；空表示不限制。
/// Returns the max-turns value for a preset; empty means unlimited.
pub fn preset_max_turns(preset: &str) -> &'static str {
    match preset {
        COST_PRESET_FRUGAL => "8",
        COST_PRESET_BALANCED => "25",
        COST_PRESET_STRONG => "",
        _ => "",
    }
}

/// 将成本档位应用到机器人草稿的推理强度与最大轮数字段。
/// Applies a cost preset to a bot's reasoning-effort and max-turns fields.
pub fn apply_cost_preset(bot: &mut BotConfig, preset: &str) -> bool {
    if !matches!(
        preset,
        COST_PRESET_FRUGAL | COST_PRESET_BALANCED | COST_PRESET_STRONG
    ) {
        return false;
    }
    bot.thinking = preset_thinking(bot.provider, preset).to_string();
    bot.max_turns = preset_max_turns(preset).to_string();
    true
}

/// 一条最近提交记录，用于短时间重复提交去重。
/// One recent submission used for short-window duplicate suppression.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentSubmit {
    pub bot_id: String,
    pub prompt: String,
    pub cwd: String,
    pub at: u64,
}

/// 当前 Unix 秒数。
/// Current Unix timestamp in seconds.
pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 判断本次提交是否与窗口内最近一次提交完全相同。
/// Returns true when the submission duplicates the most recent one within the window.
pub fn is_duplicate(
    recent: &[RecentSubmit],
    bot_id: &str,
    prompt: &str,
    cwd: &str,
    now: u64,
    window_secs: u64,
) -> bool {
    recent.iter().rev().any(|entry| {
        entry.at + window_secs >= now
            && entry.bot_id == bot_id
            && entry.prompt == prompt
            && entry.cwd == cwd
    })
}

/// 记录一次提交并清理过期记录，保持列表有界。
/// Records a submission, pruning expired entries and capping the list length.
pub fn push_recent(
    recent: &mut Vec<RecentSubmit>,
    entry: RecentSubmit,
    now: u64,
    window_secs: u64,
) {
    recent.retain(|item| item.at + window_secs >= now);
    recent.push(entry);
    if recent.len() > MAX_RECENT_SUBMITS {
        let excess = recent.len() - MAX_RECENT_SUBMITS;
        recent.drain(..excess);
    }
}

/// 为凝练精华裁剪对话：保留首条用户消息（起始主题）与最近若干条，并按字符预算截断。
/// Trims a transcript for distillation: keeps the first user message (topic) plus recent turns
/// within a character budget.
pub fn trim_transcript(
    messages: &[TranscriptMessage],
    max_messages: usize,
    max_chars: usize,
) -> Vec<TranscriptMessage> {
    if messages.is_empty() || max_messages == 0 || max_chars == 0 {
        return Vec::new();
    }
    if messages.len() <= max_messages {
        return clip_to_chars(&messages[..messages.len().min(max_messages)], max_chars);
    }
    // 首条用户消息定义主题，末尾保留最近对话，中间用占位说明替代。
    // The first user message defines the topic; keep recent turns and an omission marker.
    let first = messages.iter().position(|msg| msg.is_user).unwrap_or(0);
    let keep_tail = max_messages
        .saturating_sub(1)
        .min(messages.len() - first - 1);
    let tail_start = messages.len() - keep_tail;
    let mut selected: Vec<TranscriptMessage> = Vec::with_capacity(keep_tail + 2);
    selected.push(messages[first].clone());
    if tail_start > first + 1 {
        selected.push(TranscriptMessage {
            is_user: false,
            content: format!(
                "…（中间省略 {} 条消息，以节省 token）…",
                tail_start - first - 1
            ),
        });
    }
    if tail_start > first {
        selected.extend_from_slice(&messages[tail_start..]);
    }
    clip_to_chars(&selected, max_chars)
}

fn clip_to_chars(messages: &[TranscriptMessage], max_chars: usize) -> Vec<TranscriptMessage> {
    let mut out = Vec::with_capacity(messages.len());
    let mut used = 0usize;
    for msg in messages {
        let remaining = max_chars.saturating_sub(used);
        if remaining == 0 {
            break;
        }
        if msg.content.chars().count() <= remaining {
            used += msg.content.chars().count();
            out.push(msg.clone());
        } else {
            let content: String = msg.content.chars().take(remaining).collect();
            out.push(TranscriptMessage {
                is_user: msg.is_user,
                content: format!("{content}…"),
            });
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimate_prompt_splits_sources() {
        let b = estimate_prompt("角色", "# Skill\n正文", 4_000, "做一件事");
        assert_eq!(b.fixed, 2);
        assert!(b.skills > 0 && b.memory > 0 && b.task > 0);
        assert_eq!(b.total(), b.fixed + b.skills + b.memory + b.task);
        assert!(b.summary().contains("预估输入"));
    }

    #[test]
    fn budget_gates_manual_and_auto() {
        let mut g = GlobalFile {
            max_request_input_tokens: 5,
            ..Default::default()
        };
        let budget = PromptBudget {
            fixed: 2,
            skills: 2,
            memory: 2,
            task: 2,
        };
        assert!(check_manual_budget(&g, budget).is_err());
        g.max_request_input_tokens = 0;
        assert!(check_manual_budget(&g, budget).is_ok());
        g.daily_budget_tokens = 10;
        let mut usage_file = UsageFile::default();
        usage_file.record(
            &usage::today_key(),
            "b1",
            "B1",
            "Pi",
            usage::UsageSample {
                input_tokens: 8,
                output_tokens: 0,
                estimated: false,
            },
        );
        assert!(check_auto_budget(&g, &usage_file, budget).is_err());
        g.daily_budget_tokens = 100;
        assert!(check_auto_budget(&g, &usage_file, budget).is_ok());
    }

    #[test]
    fn cost_presets_and_dedupe_work() {
        let mut bot = BotConfig::default_for(Provider::Pi);
        assert!(apply_cost_preset(&mut bot, COST_PRESET_FRUGAL));
        assert_eq!(bot.thinking, "off");
        assert_eq!(bot.max_turns, "8");
        assert!(apply_cost_preset(&mut bot, COST_PRESET_BALANCED));
        assert_eq!(bot.thinking, "medium");
        assert_eq!(bot.max_turns, "25");
        assert!(apply_cost_preset(&mut bot, COST_PRESET_STRONG));
        assert_eq!(bot.thinking, "max");
        assert_eq!(bot.max_turns, "");
        assert!(!apply_cost_preset(&mut bot, "invalid"));

        let mut recent = Vec::new();
        push_recent(
            &mut recent,
            RecentSubmit {
                bot_id: "b1".into(),
                prompt: "hi".into(),
                cwd: "/tmp".into(),
                at: 100,
            },
            100,
            DEDUPE_WINDOW_SECS,
        );
        assert!(is_duplicate(
            &recent,
            "b1",
            "hi",
            "/tmp",
            103,
            DEDUPE_WINDOW_SECS
        ));
        assert!(!is_duplicate(
            &recent,
            "b1",
            "hi",
            "/tmp",
            106,
            DEDUPE_WINDOW_SECS
        ));
        assert!(!is_duplicate(
            &recent,
            "b2",
            "hi",
            "/tmp",
            103,
            DEDUPE_WINDOW_SECS
        ));
    }

    #[test]
    fn trim_transcript_keeps_topic_and_tail() {
        let messages: Vec<TranscriptMessage> = (0..40)
            .map(|i| TranscriptMessage {
                is_user: i % 2 == 0,
                content: format!("第 {i} 条消息内容"),
            })
            .collect();
        let trimmed = trim_transcript(&messages, 6, 10_000);
        assert!(trimmed.len() <= 7);
        assert_eq!(trimmed[0].content, "第 0 条消息内容");
        assert!(trimmed.iter().any(|m| m.content.contains("中间省略")));
        assert_eq!(trimmed.last().unwrap().content, "第 39 条消息内容");
    }
}
