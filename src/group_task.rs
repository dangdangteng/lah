//! 机器人聊天群的任务广播、@定向派活与空闲抢单调度。
//! Group chat task broadcast, @-mention dispatch and idle-bot claim scheduling.
//!
//! 所有派活决策在应用内完成，零额外 CLI 调用与模型开销；每条消息只由一个空闲机器人领取，
//! 忙碌机器人不参与，多条消息可并行被不同空闲机器人执行。
//! All claim decisions happen inside the app: no extra CLI calls or model tokens.
//! Each message is claimed by exactly one idle bot; busy bots never participate.

use crate::config;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Current schema version of group_tasks.json.
pub const GROUP_TASKS_VERSION: u32 = 1;
/// File name inside the private configuration directory.
pub const GROUP_TASKS_FILE_NAME: &str = "group_tasks.json";
/// Maximum number of retained group task records.
pub const MAX_GROUP_TASKS: usize = 200;
/// Maximum stored characters of one group message.
pub const MAX_GROUP_MESSAGE_CHARS: usize = 12_000;
/// Maximum characters of the result summary posted back to the group.
pub const DONE_SUMMARY_CHARS: usize = 160;
/// Maximum characters of the failure summary posted back to the group.
pub const FAIL_SUMMARY_CHARS: usize = 120;
/// Bot's acknowledgement posted when it claims a group message.
/// 机器人接单时在群里回复的确认文案。
pub const CLAIM_REPLY: &str = "收到";

/// Lifecycle state of one group task.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupTaskStatus {
    /// Waiting for an idle member to claim it.
    #[default]
    Queued,
    /// Claimed by one bot and backed by a running task record.
    Claimed,
    /// Completed and replied in the group transcript.
    Done,
    /// Failed or stopped; replied in the group transcript.
    Failed,
    /// Cancelled by the user or because the group/bot disappeared.
    Cancelled,
}

/// How a message was addressed to the group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupTaskSource {
    /// Broadcast to any idle member of the group.
    #[default]
    Broadcast,
    /// Addressed to one named member with `@名字`.
    Mention,
}

/// One message posted into a group chat and dispatched to a bot.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GroupTask {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub group_id: String,
    #[serde(default)]
    pub group_name: String,
    /// Original message as posted in the group transcript.
    #[serde(default)]
    pub message: String,
    /// Task text handed to the CLI (with the leading `@name` stripped).
    #[serde(default)]
    pub prompt: String,
    /// Speaker name recorded with the original message.
    #[serde(default)]
    pub speaker: String,
    #[serde(default)]
    pub source: GroupTaskSource,
    #[serde(default)]
    pub status: GroupTaskStatus,
    /// Non-empty only for `@name` directed tasks.
    #[serde(default)]
    pub target_bot_id: String,
    #[serde(default)]
    pub target_bot_name: String,
    /// Bot that won the claim.
    #[serde(default)]
    pub claimed_bot_id: String,
    #[serde(default)]
    pub claimed_bot_name: String,
    /// Foreign key to tasks.json (`TaskRecord.id`).
    #[serde(default)]
    pub linked_task_id: String,
    /// Short summary posted back to the group on completion.
    #[serde(default)]
    pub result_summary: String,
    /// Auto-dialogue chain id; empty for ordinary user group messages.
    #[serde(default)]
    pub chain_id: String,
    /// Turn number inside the auto-dialogue chain (0 for ordinary messages).
    #[serde(default)]
    pub chain_round: u32,
    /// Bot excluded from claiming an autonomous continuation (the previous speaker).
    #[serde(default)]
    pub exclude_bot_id: String,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub claimed_at: Option<u64>,
    #[serde(default)]
    pub finished_at: Option<u64>,
}

/// Persisted queue of group tasks.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GroupTasksFile {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub tasks: Vec<GroupTask>,
}

impl Default for GroupTasksFile {
    fn default() -> Self {
        Self {
            version: GROUP_TASKS_VERSION,
            tasks: Vec::new(),
        }
    }
}

/// 移除与指定机器人或已删除任务关联的群任务记录。
/// Removes group tasks targeting/claimed by a deleted bot or linked to removed task ids.
pub fn remove_for_bot_and_tasks(
    file: &mut GroupTasksFile,
    bot_id: &str,
    removed_task_ids: &BTreeSet<String>,
) {
    file.tasks.retain(|job| {
        job.target_bot_id != bot_id
            && job.claimed_bot_id != bot_id
            && !removed_task_ids.contains(&job.linked_task_id)
    });
}

/// Snapshot of one group member's availability used for claim decisions.
#[derive(Clone, Debug)]
pub struct Claimant {
    pub bot_id: String,
    pub bot_name: String,
    /// True when the bot is running, preparing, or distilling a Skill.
    pub busy: bool,
}

/// Request to post a new group task.
#[derive(Default)]
pub struct NewGroupTask {
    pub group_id: String,
    pub group_name: String,
    /// Original message as posted in the group transcript.
    pub message: String,
    /// Task text handed to the CLI (with the leading `@name` stripped).
    pub prompt: String,
    pub speaker: String,
    pub target_bot_id: String,
    pub target_bot_name: String,
    /// Optional auto-dialogue chain id.
    pub chain_id: String,
    /// Turn number inside the auto-dialogue chain.
    pub chain_round: u32,
    /// Bot excluded from claiming an autonomous continuation.
    pub exclude_bot_id: String,
}

/// Compresses whitespace and clips a result to a short single-line summary.
/// Returns an empty string when `text` has no visible content.
/// 构造写进群聊记录的完整完成 / 失败回复：保留换行与 Markdown 原文，不做 160 字摘要截断。
/// Builds the full completion/failure reply posted to the group transcript, preserving newlines and Markdown.
pub fn completion_reply(done: bool, answer: &str) -> String {
    let full = answer.trim();
    if full.is_empty() {
        return if done {
            crate::i18n::t("执行完毕").to_string()
        } else {
            crate::i18n::t("执行失败").to_string()
        };
    }
    // 仅受群聊单条记录 20,000 字符上限约束，与 `append_group_chat` 的截断保持一致。
    let full = config::clip_chars(full, config::MAX_CHAT_ENTRY_CHARS.saturating_sub(8));
    if done {
        crate::i18n::format_tr("执行完毕 · {}", &[full])
    } else {
        crate::i18n::format_tr("执行失败 · {}", &[full])
    }
}

pub fn short_summary(text: &str, limit: usize) -> String {
    if limit == 0 {
        return String::new();
    }
    let mut flat = String::with_capacity(text.len().min(256));
    for word in text.split_whitespace() {
        if !flat.is_empty() {
            flat.push(' ');
        }
        flat.push_str(word);
    }
    if flat.is_empty() {
        return String::new();
    }
    config::clip_chars(&flat, limit)
}

/// Parses the first `@name` mention in `message` against group `members`.
/// Returns `(task_prompt, mentioned_member)`; unknown mentions are ignored and
/// the entire message stays a broadcast task.
pub fn parse_mention(
    message: &str,
    members: &[(String, String)],
) -> (String, Option<(String, String)>) {
    let bytes = message.as_bytes();
    // Longest name first so `@小王爷` wins over `@小王`; sort once per call instead of per `@`.
    let mut ordered: Vec<&(String, String)> = members
        .iter()
        .filter(|(_, name)| !name.is_empty())
        .collect();
    ordered.sort_by_key(|a| std::cmp::Reverse(a.1.chars().count()));
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'@' {
            i += 1;
            continue;
        }
        let start = i + 1;
        for (bot_id, name) in &ordered {
            if name.is_empty() || !message[start..].starts_with(name.as_str()) {
                continue;
            }
            let end = start + name.len();
            let boundary_ok = message[end..]
                .chars()
                .next()
                .is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
            if !boundary_ok {
                continue;
            }
            let mut prompt = String::with_capacity(message.len() - name.len() - 1);
            prompt.push_str(&message[..i]);
            prompt.push_str(message[end..].trim_start());
            return (
                prompt.trim().to_string(),
                Some((bot_id.clone(), name.clone())),
            );
        }
        i += 1;
    }
    (message.trim().to_string(), None)
}

/// Picks an idle claimant for a broadcast or `@name` directed task.
/// Directed tasks only match the named bot and stay queued while it is busy.
pub fn pick_claimant(members: &[Claimant], target_bot_id: &str, cursor: usize) -> Option<usize> {
    pick_claimant_excluding(members, target_bot_id, "", cursor)
}

/// Picks an idle claimant while refusing `exclude_bot_id` (the previous speaker in a chain).
/// 选择空闲接单者，并排除自动对话链路中的上一位发言机器人。
pub fn pick_claimant_excluding(
    members: &[Claimant],
    target_bot_id: &str,
    exclude_bot_id: &str,
    cursor: usize,
) -> Option<usize> {
    if members.is_empty() {
        return None;
    }
    if !target_bot_id.trim().is_empty() {
        return members
            .iter()
            .position(|m| m.bot_id == target_bot_id && !m.busy && m.bot_id != exclude_bot_id);
    }
    let len = members.len();
    for offset in 0..len {
        let idx = (cursor + offset) % len;
        if !members[idx].busy && members[idx].bot_id != exclude_bot_id {
            return Some(idx);
        }
    }
    None
}

/// Enqueues a new group task, sanitizing fields and capping retained records.
pub fn enqueue(file: &mut GroupTasksFile, req: NewGroupTask) -> GroupTask {
    let now = crate::tasks::unix_now();
    let message = config::clip_chars(req.message.trim(), MAX_GROUP_MESSAGE_CHARS);
    let prompt = config::clip_chars(&req.prompt, MAX_GROUP_MESSAGE_CHARS);
    let record = GroupTask {
        id: config::new_session_id(),
        group_id: config::clip_chars(req.group_id.trim(), 120),
        group_name: config::clip_chars(req.group_name.trim(), 120),
        message,
        prompt,
        speaker: config::clip_chars(req.speaker.trim(), 80),
        source: if req.target_bot_id.trim().is_empty() {
            GroupTaskSource::Broadcast
        } else {
            GroupTaskSource::Mention
        },
        status: GroupTaskStatus::Queued,
        target_bot_id: req.target_bot_id.trim().to_string(),
        target_bot_name: config::clip_chars(req.target_bot_name.trim(), 120),
        claimed_bot_id: String::new(),
        claimed_bot_name: String::new(),
        linked_task_id: String::new(),
        result_summary: String::new(),
        chain_id: config::clip_chars(req.chain_id.trim(), 120),
        chain_round: req.chain_round,
        exclude_bot_id: config::clip_chars(req.exclude_bot_id.trim(), 120),
        created_at: now,
        claimed_at: None,
        finished_at: None,
    };
    file.tasks.push(record.clone());
    sanitize(file);
    record
}

/// Normalizes ids, caps field lengths, and keeps queued/claimed records first.
pub fn sanitize(file: &mut GroupTasksFile) {
    file.version = GROUP_TASKS_VERSION;
    let now = crate::tasks::unix_now();
    let mut seen = BTreeSet::new();
    for task in &mut file.tasks {
        if task.id.trim().is_empty() || !seen.insert(task.id.clone()) {
            loop {
                let candidate = config::new_session_id();
                if seen.insert(candidate.clone()) {
                    task.id = candidate;
                    break;
                }
            }
        }
        if task.created_at == 0 {
            task.created_at = now;
        }
        task.group_id = config::clip_chars(task.group_id.trim(), 120);
        task.group_name = config::clip_chars(task.group_name.trim(), 120);
        task.speaker = config::clip_chars(task.speaker.trim(), 80);
        task.message = config::clip_chars(task.message.trim(), MAX_GROUP_MESSAGE_CHARS);
        task.prompt = config::clip_chars(task.prompt.trim(), MAX_GROUP_MESSAGE_CHARS);
        task.target_bot_id = config::clip_chars(task.target_bot_id.trim(), 120);
        task.target_bot_name = config::clip_chars(task.target_bot_name.trim(), 120);
        task.claimed_bot_id = config::clip_chars(task.claimed_bot_id.trim(), 120);
        task.claimed_bot_name = config::clip_chars(task.claimed_bot_name.trim(), 120);
        task.linked_task_id = config::clip_chars(task.linked_task_id.trim(), 120);
        task.result_summary = config::clip_chars(task.result_summary.trim(), DONE_SUMMARY_CHARS);
        task.chain_id = config::clip_chars(task.chain_id.trim(), 120);
        task.exclude_bot_id = config::clip_chars(task.exclude_bot_id.trim(), 120);
        if task.target_bot_id.is_empty() {
            task.source = GroupTaskSource::Broadcast;
        } else {
            task.source = GroupTaskSource::Mention;
        }
        if task.status == GroupTaskStatus::Queued {
            task.claimed_bot_id.clear();
            task.claimed_bot_name.clear();
            task.linked_task_id.clear();
            task.claimed_at = None;
        }
    }
    let mut pending = Vec::new();
    let mut finished = Vec::new();
    for task in std::mem::take(&mut file.tasks) {
        if matches!(
            task.status,
            GroupTaskStatus::Queued | GroupTaskStatus::Claimed
        ) {
            pending.push(task);
        } else {
            finished.push(task);
        }
    }
    let keep_finished = MAX_GROUP_TASKS.saturating_sub(pending.len());
    if finished.len() > keep_finished {
        finished.drain(..finished.len() - keep_finished);
    }
    file.tasks = pending;
    file.tasks.append(&mut finished);
}

/// Loads group_tasks.json from the private config directory; corrupt files
/// fall back to empty without overwriting the original.
pub fn load(dir: &Path) -> GroupTasksFile {
    let path = dir.join(GROUP_TASKS_FILE_NAME);
    let mut file = match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str::<GroupTasksFile>(&text).unwrap_or_default(),
        Err(_) => GroupTasksFile::default(),
    };
    sanitize(&mut file);
    file
}

/// Atomically writes group_tasks.json (0700 directory + 0600 file).
pub fn save(dir: &Path, file: &GroupTasksFile) -> Result<(), String> {
    let mut clean = file.clone();
    sanitize(&mut clean);
    let text = serde_json::to_string_pretty(&clean).map_err(|err| err.to_string())?;
    config::write_private_json(dir, GROUP_TASKS_FILE_NAME, &text)
}

/// Counts ready ("w") and executing ("r") bots per group in one pass over members.
/// `members` yields `(group_id, busy)`; bots whose group is unknown are ignored.
/// 一次遍历按群统计就绪（w）与执行中（r）的机器人数量。
pub fn group_bot_counts<'a, I>(
    group_ids: impl IntoIterator<Item = &'a str>,
    members: I,
) -> BTreeMap<String, (usize, usize)>
where
    I: IntoIterator<Item = (&'a str, bool)>,
{
    let mut by_group: BTreeMap<&str, (usize, usize)> = group_ids
        .into_iter()
        .map(|group_id| (group_id, (0usize, 0usize)))
        .collect();
    for (group_id, busy) in members {
        if let Some(counts) = by_group.get_mut(group_id) {
            if busy {
                counts.1 += 1;
            } else {
                counts.0 += 1;
            }
        }
    }
    by_group
        .into_iter()
        .map(|(group_id, counts)| (group_id.to_string(), counts))
        .collect()
}

// ---------- 每个「我」独立的执行任务队列 ----------

/// Current schema version of me_queues.json.
pub const ME_QUEUE_VERSION: u32 = 1;
/// File name inside the private configuration directory.
pub const ME_QUEUE_FILE_NAME: &str = "me_queues.json";
/// Maximum unexecuted messages kept for each "Me" identity.
/// 每个「我」的独立执行队列上限。
pub const ME_QUEUE_LIMIT: usize = 1000;
/// Maximum characters of the queue preview shown in the UI.
pub const ME_QUEUE_PREVIEW_CHARS: usize = 90;
/// Maximum queue entries rendered in the settings modal.
pub const ME_QUEUE_DISPLAY_LIMIT: usize = 200;
/// Base retry backoff in seconds when a queued message cannot be dispatched yet.
pub const ME_RETRY_BASE_SECS: u64 = 5;
/// Maximum retry backoff in seconds.
pub const ME_RETRY_MAX_SECS: u64 = 60;

/// One message sent by "Me" that has not yet been started by a bot.
/// 「我」发出的、尚未被机器人开始执行的消息。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MeQueuedItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub me_role_id: String,
    #[serde(default)]
    pub group_id: String,
    #[serde(default)]
    pub group_name: String,
    /// Original message as recorded in the group transcript.
    #[serde(default)]
    pub message: String,
    /// Task text handed to the CLI (with the leading `@name` stripped).
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub speaker: String,
    #[serde(default)]
    pub target_bot_id: String,
    #[serde(default)]
    pub target_bot_name: String,
    /// Non-empty while handed to `group_tasks.json`, awaiting a bot claim.
    #[serde(default)]
    pub linked_group_task_id: String,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub dispatched_at: Option<u64>,
    /// Earliest unix second at which the next dispatch attempt is allowed.
    #[serde(default)]
    pub retry_at: Option<u64>,
    #[serde(default)]
    pub attempts: u32,
    /// Auto-dialogue chain id associated with this queued user message.
    #[serde(default)]
    pub chain_id: String,
    /// Turn number inside the auto-dialogue chain (0 for the user's first message).
    #[serde(default)]
    pub chain_round: u32,
}

/// Persisted unexecuted queues keyed by "Me" identity id.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MeQueuesFile {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub items: Vec<MeQueuedItem>,
}

/// Request to enqueue one "Me" message into its dedicated execution queue.
#[derive(Default)]
pub struct NewMeQueueItem {
    pub me_role_id: String,
    pub group_id: String,
    pub group_name: String,
    pub message: String,
    pub prompt: String,
    pub speaker: String,
    pub target_bot_id: String,
    pub target_bot_name: String,
    /// Optional auto-dialogue chain id.
    pub chain_id: String,
    /// Turn number inside the auto-dialogue chain.
    pub chain_round: u32,
}

/// Returns the retry backoff in seconds for an attempt count.
pub fn me_retry_backoff_secs(attempts: u32) -> u64 {
    ME_RETRY_BASE_SECS
        .saturating_mul(attempts.max(1) as u64)
        .min(ME_RETRY_MAX_SECS)
}

/// Enqueues one "Me" message; rejects when that "Me" already holds `ME_QUEUE_LIMIT` items.
pub fn enqueue_me_item(
    file: &mut MeQueuesFile,
    req: NewMeQueueItem,
) -> Result<MeQueuedItem, String> {
    sanitize_me_queues(file);
    let count = file
        .items
        .iter()
        .filter(|item| item.me_role_id == req.me_role_id)
        .count();
    if count >= ME_QUEUE_LIMIT {
        return Err(crate::i18n::format_tr(
            "「我」的执行队列已满（{}）",
            &[ME_QUEUE_LIMIT.to_string()],
        ));
    }
    let now = crate::tasks::unix_now();
    let item = MeQueuedItem {
        id: config::new_session_id(),
        me_role_id: config::clip_chars(req.me_role_id.trim(), 120),
        group_id: config::clip_chars(req.group_id.trim(), 120),
        group_name: config::clip_chars(req.group_name.trim(), 120),
        message: config::clip_chars(req.message.trim(), MAX_GROUP_MESSAGE_CHARS),
        prompt: config::clip_chars(req.prompt.trim(), MAX_GROUP_MESSAGE_CHARS),
        speaker: config::clip_chars(req.speaker.trim(), 80),
        target_bot_id: config::clip_chars(req.target_bot_id.trim(), 120),
        target_bot_name: config::clip_chars(req.target_bot_name.trim(), 120),
        linked_group_task_id: String::new(),
        created_at: now,
        dispatched_at: None,
        retry_at: None,
        attempts: 0,
        chain_id: config::clip_chars(req.chain_id.trim(), 120),
        chain_round: req.chain_round,
    };
    file.items.push(item.clone());
    Ok(item)
}

/// Normalizes ids, field lengths, FIFO order and the per-"Me" 1000 item cap.
pub fn sanitize_me_queues(file: &mut MeQueuesFile) {
    file.version = ME_QUEUE_VERSION;
    let now = crate::tasks::unix_now();
    let mut seen = BTreeSet::new();
    let mut per_role: BTreeMap<String, usize> = BTreeMap::new();
    let items = std::mem::take(&mut file.items);
    // 保持追加顺序即 FIFO，不按 id 重排，避免同一秒内多条消息乱序。
    // Preserve append order (FIFO); never reorder by id within the same second.
    let mut retained = Vec::with_capacity(items.len());
    for mut item in items {
        if item.id.trim().is_empty() || !seen.insert(item.id.clone()) {
            loop {
                let candidate = config::new_session_id();
                if seen.insert(candidate.clone()) {
                    item.id = candidate;
                    break;
                }
            }
        }
        if item.created_at == 0 {
            item.created_at = now;
        }
        item.me_role_id = config::clip_chars(item.me_role_id.trim(), 120);
        item.group_id = config::clip_chars(item.group_id.trim(), 120);
        item.group_name = config::clip_chars(item.group_name.trim(), 120);
        item.speaker = config::clip_chars(item.speaker.trim(), 80);
        item.message = config::clip_chars(item.message.trim(), MAX_GROUP_MESSAGE_CHARS);
        item.prompt = config::clip_chars(item.prompt.trim(), MAX_GROUP_MESSAGE_CHARS);
        item.target_bot_id = config::clip_chars(item.target_bot_id.trim(), 120);
        item.target_bot_name = config::clip_chars(item.target_bot_name.trim(), 120);
        item.chain_id = config::clip_chars(item.chain_id.trim(), 120);
        if item.me_role_id.is_empty() {
            continue;
        }
        let count = per_role.entry(item.me_role_id.clone()).or_default();
        if *count >= ME_QUEUE_LIMIT {
            continue;
        }
        *count += 1;
        retained.push(item);
    }
    file.items = retained;
}

/// Loads me_queues.json from the private configuration directory.
pub fn load_me_queues(dir: &Path) -> MeQueuesFile {
    let path = dir.join(ME_QUEUE_FILE_NAME);
    let mut file = match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str::<MeQueuesFile>(&text).unwrap_or_default(),
        Err(_) => MeQueuesFile::default(),
    };
    sanitize_me_queues(&mut file);
    file
}

/// Atomically writes me_queues.json (0700 directory + 0600 file).
pub fn save_me_queues(dir: &Path, file: &MeQueuesFile) -> Result<(), String> {
    let mut clean = file.clone();
    sanitize_me_queues(&mut clean);
    let text = serde_json::to_string_pretty(&clean).map_err(|err| err.to_string())?;
    config::write_private_json(dir, ME_QUEUE_FILE_NAME, &text)
}

/// All unexecuted items of one "Me" identity in FIFO order.
pub fn pending_for_role<'a>(file: &'a MeQueuesFile, me_role_id: &str) -> Vec<&'a MeQueuedItem> {
    file.items
        .iter()
        .filter(|item| item.me_role_id == me_role_id)
        .collect()
}

/// Removes one unexecuted item by id and returns it (for linked group task cleanup).
pub fn remove_me_item(file: &mut MeQueuesFile, item_id: &str) -> Option<MeQueuedItem> {
    let pos = file.items.iter().position(|item| item.id == item_id)?;
    Some(file.items.remove(pos))
}

/// Removes all unexecuted items belonging to a deleted group.
pub fn remove_me_items_for_group(file: &mut MeQueuesFile, group_id: &str) {
    file.items.retain(|item| item.group_id != group_id);
}

/// Returns the unexecuted item linked to `group_task_id`, if any.
pub fn me_item_by_group_task<'a>(
    file: &'a MeQueuesFile,
    group_task_id: &str,
) -> Option<&'a MeQueuedItem> {
    file.items
        .iter()
        .find(|item| item.linked_group_task_id == group_task_id)
}

/// Removes the item once a bot has started executing its linked group task.
pub fn complete_me_item_for_group_task(file: &mut MeQueuesFile, group_task_id: &str) {
    file.items
        .retain(|item| item.linked_group_task_id != group_task_id);
}

/// Reverts a failed/cancelled dispatch back to Pending with a backoff so it will be retried.
pub fn release_me_item_for_group_task(file: &mut MeQueuesFile, group_task_id: &str) {
    let now = crate::tasks::unix_now();
    if let Some(item) = file
        .items
        .iter_mut()
        .find(|item| item.linked_group_task_id == group_task_id)
    {
        item.linked_group_task_id.clear();
        item.dispatched_at = None;
        item.attempts = item.attempts.saturating_add(1);
        item.retry_at = Some(now + me_retry_backoff_secs(item.attempts));
    }
}
