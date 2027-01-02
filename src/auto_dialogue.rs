//! 群聊自动对话：按群显式开启，机器人自主接力与 `@成员名` 互相派活，并产生实时进度事件。
//! Group auto-dialogue: opt-in per group, bots continue a bounded chain and delegate via `@name`, emitting live progress events.
//!
//! 所有接力都由应用内状态机驱动，不新增后台模型调用；轮数、预算与失败都会终止链路，
//! 进度事件只写入本模块与群聊记录，绝不冒充「我」发言或自动触发入站队列。
//! All hand-offs are driven by an in-app state machine with no extra model calls; round limits,
//! budgets and failures stop the chain, and progress never impersonates "Me" or feeds the inbound queue.

use crate::{config, coordination, group_task};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Version of `auto_dialogue.json`.
pub const AUTO_DIALOGUE_VERSION: u32 = 1;
/// File name inside the private configuration directory.
pub const AUTO_DIALOGUE_FILE_NAME: &str = "auto_dialogue.json";
/// Default maximum autonomous turns per user-initiated chain.
pub const DEFAULT_MAX_ROUNDS: u32 = 8;
/// Lower bound of the per-group max rounds setting.
pub const MIN_MAX_ROUNDS: u32 = 1;
/// Upper bound of the per-group max rounds setting.
pub const MAX_MAX_ROUNDS: u32 = 20;
/// Maximum number of retained chains.
pub const MAX_CHAINS: usize = 32;
/// Maximum number of retained progress events.
pub const MAX_EVENTS: usize = 200;
/// Maximum characters of the chain topic.
pub const MAX_TOPIC_CHARS: usize = 4000;
/// Maximum characters of one progress detail.
pub const MAX_DETAIL_CHARS: usize = 300;
/// Speaker label used when progress is mirrored into the group transcript.
pub const PROGRESS_SPEAKER: &str = "进度播报";

/// Lifecycle state of one autonomous dialogue chain.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoChainStatus {
    /// Bots are still continuing the chain.
    #[default]
    Running,
    /// The chain finished normally or reached its round limit.
    Done,
    /// Stopped explicitly by the user or because settings changed.
    Stopped,
    /// Stopped by a budget gate or a run failure.
    Exhausted,
}

/// Kind of a progress event emitted by the state machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoEventKind {
    /// User started a new autonomous chain.
    #[default]
    Started,
    /// An idle bot claimed the queued step.
    Claimed,
    /// A bot explicitly delegated to another member with `@name`.
    Delegated,
    /// A bot continued the conversation without naming a successor.
    Continued,
    /// A step completed successfully.
    Finished,
    /// A step failed or was blocked by a budget gate.
    Failed,
    /// The user stopped the chain.
    Stopped,
    /// The chain reached its configured round limit.
    Exhausted,
}

/// Per-group opt-in settings for autonomous bot dialogue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupAutoConfig {
    /// Whether bots continue conversations and delegate to each other in this group.
    #[serde(default)]
    pub enabled: bool,
    /// Maximum chained autonomous turns per user message.
    #[serde(default = "default_max_rounds")]
    pub max_rounds: u32,
    /// Whether concise progress lines are mirrored into the group transcript.
    #[serde(default = "default_progress_sync")]
    pub progress_sync: bool,
}

impl Default for GroupAutoConfig {
    /// Default settings: disabled, 8 rounds, progress mirrored to the transcript.
    /// 默认设置：关闭自动对话、最多 8 轮、进度同步到群聊记录。
    fn default() -> Self {
        Self {
            enabled: false,
            max_rounds: DEFAULT_MAX_ROUNDS,
            progress_sync: true,
        }
    }
}

fn default_max_rounds() -> u32 {
    DEFAULT_MAX_ROUNDS
}

fn default_progress_sync() -> bool {
    true
}

/// Normalizes the configured maximum number of autonomous rounds.
/// 规范化单条自动对话链路的最大轮数。
pub fn clean_max_rounds(value: u32) -> u32 {
    if value == 0 {
        DEFAULT_MAX_ROUNDS
    } else {
        value.clamp(MIN_MAX_ROUNDS, MAX_MAX_ROUNDS)
    }
}

/// One bounded chain of autonomous bot turns started by a user message.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AutoChain {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub group_id: String,
    #[serde(default)]
    pub group_name: String,
    /// Original user message that started the chain.
    #[serde(default)]
    pub topic: String,
    #[serde(default = "default_max_rounds")]
    pub max_rounds: u32,
    /// Number of autonomous steps already spawned (excluding the user's message).
    #[serde(default)]
    pub rounds: u32,
    #[serde(default)]
    pub started_at: u64,
    #[serde(default)]
    pub updated_at: u64,
    #[serde(default)]
    pub last_bot_id: String,
    #[serde(default)]
    pub last_bot_name: String,
    #[serde(default)]
    pub last_summary: String,
    #[serde(default)]
    pub status: AutoChainStatus,
}

/// One timestamped progress update shown in the live progress strip and transcript.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AutoProgressEvent {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub group_id: String,
    #[serde(default)]
    pub chain_id: String,
    #[serde(default)]
    pub at: u64,
    #[serde(default)]
    pub kind: AutoEventKind,
    #[serde(default)]
    pub bot_name: String,
    #[serde(default)]
    pub detail: String,
}

/// Persisted state of per-group settings, chains and progress events.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AutoDialogueFile {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub groups: BTreeMap<String, GroupAutoConfig>,
    #[serde(default)]
    pub chains: Vec<AutoChain>,
    #[serde(default)]
    pub events: Vec<AutoProgressEvent>,
}

/// A delegation extracted from a bot's completion reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delegation {
    pub target_bot_id: String,
    pub target_bot_name: String,
    pub prompt: String,
}

/// Returns the per-group auto-dialogue settings, falling back to defaults.
/// 读取某群的自动对话设置，缺省返回默认值。
pub fn config_for(file: &AutoDialogueFile, group_id: &str) -> GroupAutoConfig {
    file.groups.get(group_id).cloned().unwrap_or_default()
}

/// Updates the per-group auto-dialogue settings with normalized bounds.
/// 写入某群的自动对话设置并规范化轮数上限。
pub fn set_config(file: &mut AutoDialogueFile, group_id: &str, cfg: GroupAutoConfig) {
    let clean = GroupAutoConfig {
        enabled: cfg.enabled,
        max_rounds: clean_max_rounds(cfg.max_rounds),
        progress_sync: cfg.progress_sync,
    };
    file.groups.insert(group_id.to_string(), clean);
}

/// Returns the currently running chain for `group_id`, if any.
/// 返回某群当前仍在运行的自动对话链路。
pub fn active_chain<'a>(file: &'a AutoDialogueFile, group_id: &str) -> Option<&'a AutoChain> {
    file.chains
        .iter()
        .find(|chain| chain.group_id == group_id && chain.status == AutoChainStatus::Running)
}

/// Appends one bounded progress event to `file`.
/// 向状态文件追加一条有界进度事件。
pub fn push_event(
    file: &mut AutoDialogueFile,
    group_id: &str,
    chain_id: &str,
    kind: AutoEventKind,
    bot_name: &str,
    detail: &str,
    now: u64,
) {
    let event = AutoProgressEvent {
        id: config::new_session_id(),
        group_id: config::clip_chars(group_id.trim(), 120),
        chain_id: chain_id.to_string(),
        at: now,
        kind,
        bot_name: config::clip_chars(bot_name.trim(), 80),
        detail: config::clip_chars(detail.trim(), MAX_DETAIL_CHARS),
    };
    file.events.push(event);
    if file.events.len() > MAX_EVENTS {
        let excess = file.events.len() - MAX_EVENTS;
        file.events.drain(..excess);
    }
}

/// Stops any running chain in a group and starts a fresh one from the user's message.
/// 停止同群已有的运行链路，并以用户消息为起点创建新链路。
pub fn start_chain(
    file: &mut AutoDialogueFile,
    group: &config::Group,
    topic: &str,
    now: u64,
) -> Option<AutoChain> {
    let cfg = config_for(file, &group.id);
    if !cfg.enabled {
        return None;
    }
    stop_group(file, &group.id, now);
    let chain = AutoChain {
        id: config::new_session_id(),
        group_id: group.id.clone(),
        group_name: group.name.clone(),
        topic: config::clip_chars(topic.trim(), MAX_TOPIC_CHARS),
        max_rounds: cfg.max_rounds,
        rounds: 0,
        started_at: now,
        updated_at: now,
        last_bot_id: String::new(),
        last_bot_name: String::new(),
        last_summary: String::new(),
        status: AutoChainStatus::Running,
    };
    file.chains.push(chain.clone());
    if file.chains.len() > MAX_CHAINS {
        let excess = file.chains.len() - MAX_CHAINS;
        file.chains.drain(..excess);
    }
    Some(chain)
}

/// Returns the progress event kind matching a terminal chain status.
/// 返回链路终态对应的进度事件类型。
pub fn event_kind_for_status(status: AutoChainStatus) -> AutoEventKind {
    match status {
        AutoChainStatus::Running => AutoEventKind::Started,
        AutoChainStatus::Done => AutoEventKind::Finished,
        AutoChainStatus::Stopped => AutoEventKind::Stopped,
        AutoChainStatus::Exhausted => AutoEventKind::Exhausted,
    }
}

/// Marks the given chain finished, stopped or exhausted without emitting an event.
/// 将链路标记为完成、停止或耗尽（事件由调用方统一记录）。
pub fn finish_chain(
    file: &mut AutoDialogueFile,
    chain_id: &str,
    status: AutoChainStatus,
    now: u64,
) {
    let Some(chain) = file.chains.iter_mut().find(|chain| chain.id == chain_id) else {
        return;
    };
    if chain.status != AutoChainStatus::Running {
        return;
    }
    chain.status = status;
    chain.updated_at = now;
}

/// Stops every running chain in a group, returning their ids for task cancellation.
/// 停止某群全部运行中的链路，返回其 ID 以便取消关联排队任务。
pub fn stop_group(file: &mut AutoDialogueFile, group_id: &str, now: u64) -> Vec<String> {
    let ids: Vec<String> = file
        .chains
        .iter()
        .filter(|chain| chain.group_id == group_id && chain.status == AutoChainStatus::Running)
        .map(|chain| chain.id.clone())
        .collect();
    for id in &ids {
        finish_chain(file, id, AutoChainStatus::Stopped, now);
    }
    ids
}

/// Removes all settings, chains and progress events belonging to a deleted group.
/// 删除某群的全部自动对话设置、链路与进度事件。
pub fn remove_group(file: &mut AutoDialogueFile, group_id: &str) {
    file.groups.remove(group_id);
    file.chains.retain(|chain| chain.group_id != group_id);
    file.events.retain(|event| event.group_id != group_id);
}

/// Clears the last-speaker reference of deleted bots so chains do not point to stale ids.
/// 清除已删除机器人的最近发言引用，避免链路指向失效 ID。
pub fn remove_bot(file: &mut AutoDialogueFile, bot_id: &str) {
    for chain in &mut file.chains {
        if chain.last_bot_id == bot_id {
            chain.last_bot_id.clear();
            chain.last_bot_name.clear();
        }
    }
}

/// Extracts an `@name` delegation from a bot reply, ignoring self-mentions.
/// 从机器人回复中解析 `@成员名` 派活，忽略指向自己的提及。
pub fn parse_delegation(
    answer: &str,
    members: &[(String, String)],
    exclude_bot_id: &str,
) -> Option<Delegation> {
    let (prompt, mention) = group_task::parse_mention(answer, members);
    let (target_bot_id, target_bot_name) = mention?;
    if target_bot_id == exclude_bot_id {
        return None;
    }
    Some(Delegation {
        target_bot_id,
        target_bot_name,
        prompt,
    })
}

/// Builds the prompt handed to the next bot when no explicit `@name` delegation was made.
/// 在无显式 `@成员名` 派活时，构造交给下一位机器人的接力提示词。
pub fn continuation_prompt(chain: &AutoChain, answer: &str) -> String {
    let summary = group_task::short_summary(answer, 600);
    let topic = if chain.topic.is_empty() {
        String::new()
    } else {
        format!(
            "原始任务：{}\n\n",
            config::clip_chars(&chain.topic, MAX_TOPIC_CHARS)
        )
    };
    let previous = if summary.is_empty() {
        String::new()
    } else {
        format!(
            "上一位成员「{}」的进展：{}\n\n",
            config::clip_chars(&chain.last_bot_name, 80),
            summary
        )
    };
    let prompt = format!(
        "{topic}{previous}请继续推进该任务，给出具体可执行的下一步结果；如需其他成员协助，请在回复中写 `@成员名` 并说明派给他的具体工作。",
    );
    config::clip_chars(prompt.trim(), group_task::MAX_GROUP_MESSAGE_CHARS)
}

/// Renders one concise line for mirroring a progress event into the group transcript.
/// 将一条进度事件渲染为同步到群聊记录的简短文本。
pub fn format_progress_line(event: &AutoProgressEvent, chain: Option<&AutoChain>) -> String {
    let round = chain
        .filter(|chain| chain.rounds > 0)
        .map(|chain| format!("第 {}/{} 轮", chain.rounds, chain.max_rounds))
        .unwrap_or_default();
    let head = match event.kind {
        AutoEventKind::Started => crate::i18n::t("自动对话启动"),
        AutoEventKind::Claimed => crate::i18n::t("接单执行"),
        AutoEventKind::Delegated => crate::i18n::t("派活"),
        AutoEventKind::Continued => crate::i18n::t("接力继续"),
        AutoEventKind::Finished => crate::i18n::t("本轮完成"),
        AutoEventKind::Failed => crate::i18n::t("本轮失败"),
        AutoEventKind::Stopped => crate::i18n::t("自动对话已停止"),
        AutoEventKind::Exhausted => crate::i18n::t("自动对话结束"),
    }
    .to_string();
    let mut parts = vec!["进度同步".to_string(), head];
    if !round.is_empty() {
        parts.push(round);
    }
    if !event.bot_name.is_empty() {
        parts.push(event.bot_name.clone());
    }
    if !event.detail.is_empty() {
        parts.push(config::clip_chars(
            event.detail.trim(),
            coordination::MAX_DETAIL_CHARS,
        ));
    }
    parts.join(" · ")
}

/// Normalizes field lengths, bounds and retention limits before persistence.
/// 落盘前规范化字段长度、数值边界与保留条数。
pub fn sanitize(file: &mut AutoDialogueFile) {
    file.version = AUTO_DIALOGUE_VERSION;
    file.groups.retain(|id, _| !id.trim().is_empty());
    for cfg in file.groups.values_mut() {
        cfg.max_rounds = clean_max_rounds(cfg.max_rounds);
    }
    let mut seen = BTreeSet::new();
    for chain in &mut file.chains {
        if chain.id.trim().is_empty() || !seen.insert(chain.id.clone()) {
            chain.id = config::new_session_id();
            seen.insert(chain.id.clone());
        }
        chain.group_id = config::clip_chars(chain.group_id.trim(), 120);
        chain.group_name = config::clip_chars(chain.group_name.trim(), 120);
        chain.topic = config::clip_chars(chain.topic.trim(), MAX_TOPIC_CHARS);
        chain.max_rounds = clean_max_rounds(chain.max_rounds);
        chain.last_bot_id = config::clip_chars(chain.last_bot_id.trim(), 120);
        chain.last_bot_name = config::clip_chars(chain.last_bot_name.trim(), 80);
        chain.last_summary = config::clip_chars(chain.last_summary.trim(), MAX_DETAIL_CHARS);
    }
    if file.chains.len() > MAX_CHAINS {
        let excess = file.chains.len() - MAX_CHAINS;
        file.chains.drain(..excess);
    }
    let mut seen_events = BTreeSet::new();
    file.events
        .retain(|event| seen_events.insert(event.id.clone()));
    if file.events.len() > MAX_EVENTS {
        let excess = file.events.len() - MAX_EVENTS;
        file.events.drain(..excess);
    }
}

/// Loads `auto_dialogue.json` from the private config directory, falling back to empty on errors.
/// 从私有配置目录读取 `auto_dialogue.json`，损坏时回退为空且不覆盖原文件。
pub fn load(dir: &Path) -> AutoDialogueFile {
    let mut file = std::fs::read_to_string(dir.join(AUTO_DIALOGUE_FILE_NAME))
        .ok()
        .and_then(|text| serde_json::from_str::<AutoDialogueFile>(&text).ok())
        .unwrap_or_default();
    sanitize(&mut file);
    file
}

/// Atomically writes `auto_dialogue.json` with private permissions.
/// 以私有权限原子写入 `auto_dialogue.json`。
pub fn save(dir: &Path, file: &AutoDialogueFile) -> Result<(), String> {
    let mut clean = file.clone();
    sanitize(&mut clean);
    let text = serde_json::to_string_pretty(&clean).map_err(|err| err.to_string())?;
    config::write_private_json(dir, AUTO_DIALOGUE_FILE_NAME, &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verifies that clean_max_rounds clamps invalid values to the documented range.
    /// 验证 max_rounds 规范化会夹取非法值到规定区间。
    #[test]
    fn test_clean_max_rounds() {
        assert_eq!(clean_max_rounds(0), DEFAULT_MAX_ROUNDS);
        assert_eq!(clean_max_rounds(3), 3);
        assert_eq!(clean_max_rounds(999), MAX_MAX_ROUNDS);
    }

    /// Verifies `@name` delegation extraction and self-mention rejection.
    /// 验证 `@成员名` 派活解析与自我提及过滤。
    #[test]
    fn test_parse_delegation() {
        let members = vec![
            ("b1".to_string(), "甲".to_string()),
            ("b2".to_string(), "乙".to_string()),
        ];
        let delegation = parse_delegation("@乙 请检查测试", &members, "b1").unwrap();
        assert_eq!(delegation.target_bot_id, "b2");
        assert_eq!(delegation.prompt, "请检查测试");
        assert!(parse_delegation("@甲 自己来", &members, "b1").is_none());
        assert!(parse_delegation("没有提及", &members, "b1").is_none());
    }

    /// Verifies that starting a chain respects the opt-in flag and stops any previous chain.
    /// 验证启动链路遵循开关并自动停止同群旧链路。
    #[test]
    fn test_start_chain_replaces_previous() {
        let mut file = AutoDialogueFile::default();
        let group = config::Group {
            id: "g1".to_string(),
            name: "研发".to_string(),
            created_at: 1,
            memory_rounds: config::DEFAULT_GROUP_MEMORY_ROUNDS,
            memory_interval_secs: config::DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
        };
        assert!(start_chain(&mut file, &group, "先做方案", 100).is_none());
        set_config(
            &mut file,
            &group.id,
            GroupAutoConfig {
                enabled: true,
                max_rounds: 4,
                progress_sync: true,
            },
        );
        let first = start_chain(&mut file, &group, "先做方案", 101).unwrap();
        assert_eq!(first.max_rounds, 4);
        let second = start_chain(&mut file, &group, "改做重构", 102).unwrap();
        assert_ne!(first.id, second.id);
        assert_eq!(active_chain(&file, &group.id).unwrap().id, second.id);
        assert_eq!(file.chains[0].status, AutoChainStatus::Stopped);
    }

    /// Verifies that progress lines include round numbers, speaker and detail.
    /// 验证进度文本包含轮次、发言者与详情。
    #[test]
    fn test_format_progress_line() {
        let event = AutoProgressEvent {
            id: "e1".to_string(),
            group_id: "g1".to_string(),
            chain_id: "c1".to_string(),
            at: 1,
            kind: AutoEventKind::Delegated,
            bot_name: "甲".to_string(),
            detail: "派活给乙".to_string(),
        };
        let chain = AutoChain {
            id: "c1".to_string(),
            group_id: "g1".to_string(),
            group_name: "研发".to_string(),
            topic: "主题".to_string(),
            max_rounds: 8,
            rounds: 2,
            started_at: 1,
            updated_at: 1,
            last_bot_id: "b1".to_string(),
            last_bot_name: "甲".to_string(),
            last_summary: String::new(),
            status: AutoChainStatus::Running,
        };
        let line = format_progress_line(&event, Some(&chain));
        assert!(line.contains("第 2/8 轮"));
        assert!(line.contains("派活"));
        assert!(line.contains("乙"));
    }
}
