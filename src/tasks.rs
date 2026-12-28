//! 持久化任务队列与重启恢复：把用户、通知、定时与命令行任务纳入统一状态机。
//! Persistent task queue and restart recovery: a unified state machine for manual,
//! notification, scheduled and CLI-submitted tasks.

use crate::config;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Current schema version of tasks.json.
pub const TASKS_VERSION: u32 = 1;
/// Maximum number of retained task records.
pub const MAX_TASKS: usize = 500;
/// Maximum stored characters of one task prompt.
pub const MAX_PROMPT_CHARS: usize = 12_000;
/// Maximum stored characters of one task error message.
pub const MAX_ERROR_CHARS: usize = 2_000;
/// Maximum rule ids carried along a notification chain.
pub const MAX_CHAIN_RULES: usize = 16;
/// Maximum automatic retries for a failed task.
pub const MAX_RETRIES: u32 = 3;
/// File name inside the private configuration directory.
pub const TASKS_FILE_NAME: &str = "tasks.json";

/// Lifecycle state of one persisted task.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    /// Waiting for the target bot's run slot.
    #[default]
    Queued,
    /// Currently starting or running.
    Running,
    /// Finished with exit code 0.
    Done,
    /// Failed, stopped or killed.
    Failed,
    /// Cancelled by the user or shut down before completion.
    Cancelled,
}

impl TaskStatus {
    /// 返回任务状态的中文标签。
    /// Returns the Chinese label of a task status.
    pub fn label(self) -> &'static str {
        match self {
            TaskStatus::Queued => "排队中",
            TaskStatus::Running => "运行中",
            TaskStatus::Done => "已完成",
            TaskStatus::Failed => "失败",
            TaskStatus::Cancelled => "已取消",
        }
    }
}

/// Origin of one persisted task.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskSource {
    /// Submitted from the chat composer.
    #[default]
    Manual,
    /// Triggered by a completed-notification rule.
    Notify,
    /// Triggered by a schedule.
    Schedule,
    /// Submitted through the CLI subcommand / IPC bridge.
    Cli,
    /// Claimed from a group chat broadcast or @-mention.
    Group,
}

impl TaskSource {
    /// 返回任务来源的中文标签。
    /// Returns the Chinese label of a task source.
    pub fn label(self) -> &'static str {
        match self {
            TaskSource::Manual => "手动",
            TaskSource::Notify => "通知",
            TaskSource::Schedule => "定时",
            TaskSource::Cli => "命令行",
            TaskSource::Group => "群任务",
        }
    }
}

/// One persisted task record, keyed by a stable id.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TaskRecord {
    /// Stable unique identifier.
    #[serde(default)]
    pub id: String,
    /// Foreign key to BotConfig.id.
    #[serde(default)]
    pub bot_id: String,
    /// Human-readable bot name at enqueue time.
    #[serde(default)]
    pub bot_name: String,
    /// Task text to hand to the CLI.
    #[serde(default)]
    pub prompt: String,
    /// Speaker label recorded in the transcript and group chat log.
    #[serde(default)]
    pub speaker: String,
    /// Where this task came from.
    #[serde(default)]
    pub source: TaskSource,
    /// Current lifecycle state.
    #[serde(default)]
    pub status: TaskStatus,
    /// Notification rule ids already used along this chain.
    #[serde(default)]
    pub chain_used: Vec<String>,
    /// Unix seconds when the task was created.
    #[serde(default)]
    pub created_at: u64,
    /// Unix seconds when the task started running.
    #[serde(default)]
    pub started_at: Option<u64>,
    /// Unix seconds when the task reached a terminal state.
    #[serde(default)]
    pub finished_at: Option<u64>,
    /// Number of automatic retries already performed.
    #[serde(default)]
    pub retry_count: u32,
    /// Maximum automatic retries allowed for this task.
    #[serde(default = "default_max_retries")]
    pub max_retries: u32,
    /// Failure reason, if any.
    #[serde(default)]
    pub error: String,
    /// Checkpoint id captured before this task ran, if any.
    #[serde(default)]
    pub checkpoint_id: String,
}

/// 反序列化时默认自动重试次数。
/// Default automatic retry budget for deserialization.
fn default_max_retries() -> u32 {
    MAX_RETRIES
}

/// Root structure persisted to tasks.json.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TasksFile {
    /// Schema version.
    #[serde(default = "default_version")]
    pub version: u32,
    /// Task records ordered roughly by creation time.
    #[serde(default)]
    pub tasks: Vec<TaskRecord>,
}

/// 反序列化时默认结构版本号。
/// Default schema version for deserialization.
fn default_version() -> u32 {
    TASKS_VERSION
}

impl Default for TasksFile {
    /// 创建空的持久化任务文件。
    /// Creates an empty persisted task file.
    fn default() -> Self {
        Self {
            version: TASKS_VERSION,
            tasks: Vec::new(),
        }
    }
}

/// A queued notification restored from disk on startup.
#[derive(Clone, Debug)]
pub struct QueuedNotify {
    /// Id of the persisted task backing this notification.
    pub task_id: String,
    /// Target bot id.
    pub target_bot_id: String,
    /// Source bot name used as the speaker prefix.
    pub source_name: String,
    /// Expanded notification text.
    pub prompt: String,
    /// Rule ids already consumed along this chain.
    pub chain_used: Vec<String>,
}

/// Summary counts of task statuses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TaskCounts {
    /// Number of queued tasks.
    pub queued: usize,
    /// Number of running tasks.
    pub running: usize,
    /// Number of done tasks.
    pub done: usize,
    /// Number of failed tasks.
    pub failed: usize,
    /// Number of cancelled tasks.
    pub cancelled: usize,
}

/// 把 unix 秒格式化为本地「MM-DD HH:MM」摘要。
/// Formats a Unix timestamp as a local "MM-DD HH:MM" label.
pub fn format_time(secs: u64) -> String {
    let raw = secs as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&raw, &mut tm) }.is_null() {
        return String::new();
    }
    format!(
        "{:02}-{:02} {:02}:{:02}",
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min
    )
}

/// 返回当前 unix 秒数。
/// Returns the current Unix timestamp in seconds.
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// 返回 tasks.json 的完整路径。
/// Returns the full path of tasks.json.
pub fn tasks_path() -> Result<PathBuf, String> {
    Ok(config::config_dir()?.join(TASKS_FILE_NAME))
}

/// 从配置目录读取 tasks.json，损坏时回退为空且绝不覆盖原文件。
/// Loads tasks.json from the config directory, falling back to empty on errors.
pub fn load_tasks(dir: &Path) -> TasksFile {
    let path = dir.join(TASKS_FILE_NAME);
    let mut file = match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str::<TasksFile>(&text).unwrap_or_default(),
        Err(_) => TasksFile::default(),
    };
    sanitize(&mut file);
    file
}

/// 原子写入 tasks.json（0700 目录 + 0600 文件）。
/// Atomically writes tasks.json with private permissions.
pub fn save_tasks(dir: &Path, file: &TasksFile) -> Result<(), String> {
    let mut clean = file.clone();
    sanitize(&mut clean);
    let text = serde_json::to_string_pretty(&clean).map_err(|err| err.to_string())?;
    config::write_private_json(dir, TASKS_FILE_NAME, &text)
}

/// 移除某个机器人的全部任务记录（不限状态），返回被移除的任务 ID。
/// Removes every task record belonging to `bot_id` regardless of status and returns their ids.
pub fn remove_for_bot(file: &mut TasksFile, bot_id: &str) -> Vec<String> {
    let mut removed = Vec::new();
    file.tasks.retain(|task| {
        if task.bot_id == bot_id {
            removed.push(task.id.clone());
            false
        } else {
            true
        }
    });
    removed
}

/// 清洗任务文件：补齐 ID、恢复中断任务、去重、封顶长度与数量。
/// Sanitizes a task file: repairs ids, recovers interrupted runs, deduplicates and caps sizes.
pub fn sanitize(file: &mut TasksFile) {
    file.version = TASKS_VERSION;
    let now = unix_now();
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
        task.prompt = config::clip_chars(&task.prompt, MAX_PROMPT_CHARS);
        task.error = config::clip_chars(&task.error, MAX_ERROR_CHARS);
        task.speaker = config::clip_chars(&task.speaker, 256);
        task.bot_name = config::clip_chars(&task.bot_name, 120);
        task.checkpoint_id = config::clip_chars(&task.checkpoint_id, 120);
        task.chain_used = std::mem::take(&mut task.chain_used)
            .into_iter()
            .take(MAX_CHAIN_RULES)
            .collect();
        task.max_retries = task.max_retries.min(MAX_RETRIES);
        // A run interrupted by an app restart is put back into the queue so it
        // can be recovered on the next launch.
        if task.status == TaskStatus::Running {
            task.status = TaskStatus::Queued;
            task.started_at = None;
            task.error.clear();
        }
    }
    if file.tasks.len() > MAX_TASKS {
        // Keep the newest records, but never drop tasks that are still queued.
        let mut queued: Vec<TaskRecord> = Vec::new();
        let mut finished: Vec<TaskRecord> = Vec::new();
        for task in std::mem::take(&mut file.tasks) {
            if task.status == TaskStatus::Queued {
                queued.push(task);
            } else {
                finished.push(task);
            }
        }
        let keep_finished = MAX_TASKS.saturating_sub(queued.len());
        if finished.len() > keep_finished {
            finished.drain(..finished.len() - keep_finished);
        }
        file.tasks = queued;
        file.tasks.append(&mut finished);
        file.tasks.sort_by_key(|task| task.created_at);
    }
}

/// 新建任务请求的具名字段集合，避免长参数列表错位。
/// Named fields for enqueueing a task, avoiding positional argument mistakes.
pub struct NewTask {
    pub bot_id: String,
    pub bot_name: String,
    pub prompt: String,
    pub speaker: String,
    pub source: TaskSource,
    pub chain_used: Vec<String>,
    pub max_retries: u32,
}

/// 追加一条新任务并返回其副本。
/// Appends a new task and returns a copy of the inserted record.
pub fn enqueue(file: &mut TasksFile, req: NewTask) -> TaskRecord {
    let record = TaskRecord {
        id: config::new_session_id(),
        bot_id: req.bot_id,
        bot_name: req.bot_name,
        prompt: req.prompt,
        speaker: req.speaker,
        source: req.source,
        status: TaskStatus::Queued,
        chain_used: req.chain_used,
        created_at: unix_now(),
        started_at: None,
        finished_at: None,
        retry_count: 0,
        max_retries: req.max_retries.min(MAX_RETRIES),
        error: String::new(),
        checkpoint_id: String::new(),
    };
    file.tasks.push(record.clone());
    record
}

/// 将指定任务标记为运行中，成功时返回 true。
/// Marks a task as running; returns true when the transition succeeds.
pub fn start_by_id(file: &mut TasksFile, id: &str) -> bool {
    if let Some(task) = file.tasks.iter_mut().find(|task| task.id == id)
        && task.status == TaskStatus::Queued
    {
        task.status = TaskStatus::Running;
        task.started_at = Some(unix_now());
        task.error.clear();
        return true;
    }
    false
}

/// 将指定任务标记为终止状态并写入失败原因。
/// Marks a task as finished with the given terminal status and error text.
pub fn finish_by_id(file: &mut TasksFile, id: &str, status: TaskStatus, error: &str) -> bool {
    if let Some(task) = file.tasks.iter_mut().find(|task| task.id == id) {
        if status == TaskStatus::Queued || status == TaskStatus::Running {
            return false;
        }
        task.status = status;
        task.finished_at = Some(unix_now());
        task.error = config::clip_chars(error, MAX_ERROR_CHARS);
        return true;
    }
    false
}

/// 取消排队或运行中的任务。
/// Cancels a queued or running task.
pub fn cancel_by_id(file: &mut TasksFile, id: &str) -> bool {
    if let Some(task) = file.tasks.iter_mut().find(|task| task.id == id)
        && (task.status == TaskStatus::Queued || task.status == TaskStatus::Running)
    {
        task.status = TaskStatus::Cancelled;
        task.finished_at = Some(unix_now());
        return true;
    }
    false
}

/// 把失败或已取消的任务重新放回队列，并增加重试次数。
/// Requeues a failed or cancelled task and increments its retry count.
pub fn retry_by_id(file: &mut TasksFile, id: &str) -> bool {
    if let Some(task) = file.tasks.iter_mut().find(|task| task.id == id)
        && (task.status == TaskStatus::Failed || task.status == TaskStatus::Cancelled)
        && task.retry_count < task.max_retries
    {
        task.status = TaskStatus::Queued;
        task.retry_count += 1;
        task.started_at = None;
        task.finished_at = None;
        task.error.clear();
        return true;
    }
    false
}

/// 按 ID 移除一条任务记录。
/// Removes one task record by id.
pub fn remove_by_id(file: &mut TasksFile, id: &str) -> bool {
    let before = file.tasks.len();
    file.tasks.retain(|task| task.id != id);
    file.tasks.len() != before
}

/// 返回某机器人最早的一条排队任务。
/// Returns the earliest queued task for a bot.
pub fn next_queued_for_bot<'a>(file: &'a TasksFile, bot_id: &str) -> Option<&'a TaskRecord> {
    file.tasks
        .iter()
        .find(|task| task.status == TaskStatus::Queued && task.bot_id == bot_id)
}

/// 提取重启后需要恢复的通知任务（按创建顺序）。
/// Extracts queued notification tasks that must be restored after restart.
pub fn pending_notify_jobs(file: &TasksFile) -> Vec<QueuedNotify> {
    file.tasks
        .iter()
        .filter(|task| task.status == TaskStatus::Queued && task.source == TaskSource::Notify)
        .map(|task| QueuedNotify {
            task_id: task.id.clone(),
            target_bot_id: task.bot_id.clone(),
            source_name: task
                .speaker
                .strip_prefix("通知 · ")
                .unwrap_or(&task.speaker)
                .to_string(),
            prompt: task.prompt.clone(),
            chain_used: task.chain_used.clone(),
        })
        .collect()
}

/// 统计各状态的任务数量。
/// Counts tasks in each lifecycle state.
pub fn counts(file: &TasksFile) -> TaskCounts {
    let mut result = TaskCounts::default();
    for task in &file.tasks {
        match task.status {
            TaskStatus::Queued => result.queued += 1,
            TaskStatus::Running => result.running += 1,
            TaskStatus::Done => result.done += 1,
            TaskStatus::Failed => result.failed += 1,
            TaskStatus::Cancelled => result.cancelled += 1,
        }
    }
    result
}

/// 返回某机器人的排队任务数量。
/// Returns the number of queued tasks for a bot.
pub fn queued_count_for_bot(file: &TasksFile, bot_id: &str) -> usize {
    file.tasks
        .iter()
        .filter(|task| task.status == TaskStatus::Queued && task.bot_id == bot_id)
        .count()
}
