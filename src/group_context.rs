//! 群聊思维沉淀：把每轮任务的完整记忆持续追加到
//! `~/.isme/memory/<群聊名>/<群聊名>.md`，只增不减，不记录聊天信息。
//! Group memory warehouse: appends each run's complete memory record to
//! `~/.isme/memory/<group>/<group>.md`, append-only, never storing chat messages.

use crate::{config, memory};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// 注入任务时最多读取的最近条目数（仅限制注入预算，不裁剪沉淀文件）。
/// Maximum number of recent entries injected into a task (injection budget only).
pub const MAX_RECENT_ENTRIES: usize = 12;
/// 注入上下文的最大字符数（仅限制注入预算，不裁剪沉淀文件）。
/// Maximum character budget of the injected context block (injection budget only).
pub const MAX_CONTEXT_CHARS: usize = 6000;
/// 注入时单条上下文的最大字符数（仅限制注入预算，不裁剪沉淀文件）。
/// Maximum characters per entry when injecting (injection budget only).
pub const MAX_ENTRY_CHARS: usize = 2500;
/// 从沉淀文件尾部读取的最大字节数，使持续增长的文件注入开销保持恒定。
/// Maximum bytes read from the tail so injection stays constant-time as the file grows.
pub const TAIL_READ_BYTES: u64 = 512 * 1024;
/// Markdown 条目二级标题前缀（用于条目展示）。
/// Markdown entry heading prefix used for entry headings.
pub const ENTRY_PREFIX: &str = "## [";
/// 条目唯一锚点（用于分块解析，避免记忆正文中内嵌的标题被误判为边界）。
/// Unique entry anchor used for chunk splitting so embedded headings in memory text are never mistaken for boundaries.
pub const ENTRY_MARKER: &str = "<!-- isme:group-memory-entry -->";

/// 一条群聊思维沉淀条目：某轮任务的完整记忆记录。
/// One append-only entry holding a single run's complete memory record.
#[derive(Clone, Debug)]
pub struct ContextEntry {
    /// Unix 秒时间戳。
    /// Unix seconds of this entry.
    pub at: u64,
    /// 执行任务机器人的名称。
    /// Name of the bot that executed the task.
    pub name: String,
    /// 状态标签（完成 / 失败 / 已取消）。
    /// Status label (done / failed / cancelled).
    pub status: String,
    /// 本轮思维沉淀的完整 Markdown 全文，不截断、不摘要。
    /// Complete Markdown of this run's memory record, never truncated or summarized.
    pub memory: String,
}

impl ContextEntry {
    /// 构造一条完整任务记忆条目。
    /// Builds one complete task memory entry.
    pub fn memory(at: u64, name: &str, status: &str, memory: &str) -> Self {
        Self {
            at,
            name: name.to_string(),
            status: status.to_string(),
            memory: memory.to_string(),
        }
    }
}

/// 返回共享上下文根目录（默认 `~/.isme/memory`，`ISME_GROUPCHAT_DIR` / `ISME_MEMORY_DIR` 可覆盖）。
/// Returns the shared context root (`~/.isme/memory`, overridable by ISME_GROUPCHAT_DIR or ISME_MEMORY_DIR).
pub fn groupchat_dir() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("ISME_GROUPCHAT_DIR")
        && !dir.is_empty()
    {
        return Ok(PathBuf::from(dir));
    }
    memory::memory_dir()
}

/// 校验群聊名并返回对应的群聊思维沉淀文件路径（`<root>/<群名>/<群名>.md`）。
/// Validates the group name and resolves its append-only memory Markdown path.
pub fn context_path(root: &Path, group_name: &str) -> Result<PathBuf, String> {
    let name = config::validate_group_name(group_name, &[])?;
    Ok(root.join(&name).join(format!("{name}.md")))
}

/// 生成结构化 Markdown 文件头。
/// Builds the structured Markdown file header.
fn file_header(group_name: &str) -> String {
    format!(
        "# 群聊思维沉淀 · {group_name}\n\n> IsMe 群聊思维沉淀：每轮任务结束后追加该轮完整记忆，只增不减，不记录聊天信息。\n\n"
    )
}

/// 将一条完整记忆渲染成固定小节顺序的结构化 Markdown，不截断原文。
/// Renders one complete memory record into structured Markdown without truncation.
pub fn render_entry(entry: &ContextEntry) -> String {
    let at = config::format_local_time(entry.at);
    let body = entry.memory.trim();
    let body = if body.is_empty() {
        "（本轮无记忆内容）"
    } else {
        body
    };
    let body = body.replace(ENTRY_MARKER, "<!-- isme:group-memory-entry-escaped -->");
    format!(
        "{ENTRY_MARKER}\n{ENTRY_PREFIX}{at}] 机器人 · {} · {}\n\n{body}\n\n",
        entry.name.trim(),
        entry.status.trim()
    )
}

/// 按唯一锚点把尾部文本拆成条目原文切片（借用尾部字符串，不复制正文），跳过内嵌的标题文本。
/// Splits a tail chunk into borrowed raw entry slices by the unique anchor, ignoring embedded headings.
fn split_entries(text: &str) -> Vec<&str> {
    let mut parts = text.split(ENTRY_MARKER);
    let _header = parts.next().unwrap_or_default();
    parts
        .map(str::trim)
        .filter(|part| part.starts_with(ENTRY_PREFIX))
        .collect()
}

/// 只读取文件尾部的完整条目，避免文件持续增长时全量读入内存。
/// Reads only complete entries from the file tail to keep memory bounded.
fn read_recent_tail(path: &Path) -> Result<String, String> {
    let Ok(mut file) = fs::File::open(path) else {
        return Ok(String::new());
    };
    let len = file.metadata().map(|meta| meta.len()).unwrap_or(0);
    let start = len.saturating_sub(TAIL_READ_BYTES);
    file.seek(SeekFrom::Start(start))
        .map_err(|err| format!("读取群聊思维沉淀失败：{err}"))?;
    let mut buf = Vec::new();
    file.take(TAIL_READ_BYTES)
        .read_to_end(&mut buf)
        .map_err(|err| format!("读取群聊思维沉淀失败：{err}"))?;
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if start > 0
        && let Some(pos) = text.find('\n')
    {
        text = text[pos + 1..].to_string();
    }
    // Only start from a complete anchor boundary so a partial tail entry is skipped.
    let Some(pos) = text.find(ENTRY_MARKER) else {
        return Ok(String::new());
    };
    Ok(text[pos..].to_string())
}

/// 向群聊思维沉淀文件追加一条完整记忆条目，永不裁剪或覆盖旧内容。
/// Appends one complete memory entry to the group memory file, never compacting or overwriting.
pub fn append_entry(root: &Path, group_name: &str, entry: &ContextEntry) -> Result<(), String> {
    let path = context_path(root, group_name)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| format!("创建群聊思维沉淀目录失败：{err}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }
    let need_header = !path.exists() || fs::metadata(&path).map(|m| m.len() == 0).unwrap_or(true);
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    {
        let mut handle = options
            .open(&path)
            .map_err(|err| format!("打开群聊思维沉淀失败：{err}"))?;
        if need_header {
            handle
                .write_all(file_header(group_name).as_bytes())
                .map_err(|err| format!("写入群聊思维沉淀失败：{err}"))?;
        }
        handle
            .write_all(render_entry(entry).as_bytes())
            .map_err(|err| format!("写入群聊思维沉淀失败：{err}"))?;
        handle
            .sync_all()
            .map_err(|err| format!("同步群聊思维沉淀失败：{err}"))?;
    }
    Ok(())
}

/// 读取最近若干条群聊思维沉淀并渲染成可注入 prompt 的有限参考块。
/// 这里只限制注入预算，沉淀文件本身始终只增不减。
/// Reads recent memory entries into a bounded prompt block; the file itself is never trimmed.
pub fn recent_context_block(root: &Path, group_name: &str) -> Result<String, String> {
    let path = context_path(root, group_name)?;
    let tail = read_recent_tail(&path)?;
    let entries = split_entries(&tail);
    let mut chosen: Vec<String> = Vec::new();
    let mut used = 0usize;
    for raw in entries.iter().rev() {
        // Demote line-leading `## [` headings so embedded headings never look like
        // top-level entries once this injected block enters a later memory record.
        let mut demoted = String::with_capacity(raw.len() + 16);
        for (index, line) in raw.lines().enumerate() {
            if index > 0 {
                demoted.push('\n');
            }
            match line.strip_prefix(ENTRY_PREFIX) {
                Some(rest) => {
                    demoted.push_str("### [");
                    demoted.push_str(rest);
                }
                None => demoted.push_str(line),
            }
        }
        let clipped = config::clip_chars(&demoted, MAX_ENTRY_CHARS);
        let chars = clipped.chars().count();
        if used + chars > MAX_CONTEXT_CHARS && !chosen.is_empty() {
            break;
        }
        used += chars;
        chosen.push(clipped);
        if chosen.len() >= MAX_RECENT_ENTRIES {
            break;
        }
    }
    if chosen.is_empty() {
        return Ok(String::new());
    }
    chosen.reverse();
    let mut out = format!(
        "## 群聊思维沉淀（~/.isme/memory/{}/{}.md，最近 {} 条）\n\n",
        group_name,
        group_name,
        chosen.len()
    );
    for entry in chosen {
        out.push_str(&entry);
        out.push('\n');
    }
    Ok(out)
}

/// memory_reads.json 结构版本。
/// Schema version of memory_reads.json.
pub const MEMORY_READS_VERSION: u32 = 1;
/// 群聊机器人思维沉淀读取计数文件名（位于私有配置目录）。
/// File name of the per-bot group memory read state inside the private config directory.
pub const MEMORY_READS_FILE_NAME: &str = "memory_reads.json";

/// 单个机器人于某个群聊内的思维沉淀读取计数。
/// Per-bot, per-group memory read counter and last read timestamp.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotMemoryRead {
    /// 上次读取后该机器人在本群累计完成的对话轮数。
    /// Completed group turns of this bot since its last memory read.
    #[serde(default)]
    pub rounds: u32,
    /// 上次读取思维沉淀文件的 Unix 秒（0 表示尚未读取）。
    /// Unix seconds of the last memory read (0 means never read).
    #[serde(default)]
    pub last_read_at: u64,
}

/// 每个群聊内各机器人的思维沉淀读取计数表：group_id -> bot_id -> 计数。
/// Per-group, per-bot memory read states persisted in memory_reads.json.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MemoryReadStates {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub states: BTreeMap<String, BTreeMap<String, BotMemoryRead>>,
}

impl MemoryReadStates {
    /// 判断某个机器人在该群聊本次派发前是否应读取思维沉淀文件。
    /// 从未读取、累计轮数达到上限，或距上次读取达到时间上限时返回 true。
    /// Whether this bot should read the group memory file before dispatch.
    pub fn should_read(
        &self,
        group_id: &str,
        bot_id: &str,
        now: u64,
        rounds_limit: u32,
        interval_secs: u64,
    ) -> bool {
        if group_id.is_empty() || bot_id.is_empty() {
            return false;
        }
        let rounds_limit = rounds_limit.max(1);
        let interval_secs = interval_secs.max(1);
        match self.states.get(group_id).and_then(|bots| bots.get(bot_id)) {
            None => true,
            Some(state) => {
                state.last_read_at == 0
                    || state.rounds >= rounds_limit
                    || now.saturating_sub(state.last_read_at) >= interval_secs
            }
        }
    }

    /// 记录某机器人刚读取了思维沉淀：该群计数归零并刷新读取时间。
    /// Marks a bot as having just read the memory file, resetting its round counter to 0.
    pub fn mark_read(&mut self, group_id: &str, bot_id: &str, now: u64) {
        if group_id.is_empty() || bot_id.is_empty() {
            return;
        }
        self.states.entry(group_id.to_string()).or_default().insert(
            bot_id.to_string(),
            BotMemoryRead {
                rounds: 0,
                last_read_at: now,
            },
        );
    }

    /// 记录某机器人在该群聊完成了一轮对话，累计计数加一。
    /// Increments the completed-turn counter of one bot in one group.
    pub fn note_round(&mut self, group_id: &str, bot_id: &str) {
        if group_id.is_empty() || bot_id.is_empty() {
            return;
        }
        let state = self
            .states
            .entry(group_id.to_string())
            .or_default()
            .entry(bot_id.to_string())
            .or_default();
        state.rounds = state.rounds.saturating_add(1);
    }

    /// 返回某机器人在该群聊的读取计数（不存在时返回 None）。
    /// Returns the stored read state of one bot in one group.
    pub fn state(&self, group_id: &str, bot_id: &str) -> Option<&BotMemoryRead> {
        self.states.get(group_id).and_then(|bots| bots.get(bot_id))
    }

    /// 删除群聊时清理其下全部机器人的计数。
    /// Drops all bot counters of a deleted group.
    pub fn remove_group(&mut self, group_id: &str) {
        self.states.remove(group_id);
    }

    /// 删除机器人时清理其在所有群聊内的计数。
    /// Drops a deleted bot's counters across all groups.
    pub fn remove_bot(&mut self, bot_id: &str) {
        for bots in self.states.values_mut() {
            bots.remove(bot_id);
        }
        self.states.retain(|_, bots| !bots.is_empty());
    }

    /// 规范化计数表：补齐版本号并清理空键。
    /// Normalizes the state map by filling the version and dropping blank keys.
    pub fn sanitize(&mut self) {
        self.version = MEMORY_READS_VERSION;
        self.states.retain(|group_id, bots| {
            bots.retain(|bot_id, _| !bot_id.trim().is_empty());
            !group_id.trim().is_empty() && !bots.is_empty()
        });
    }
}

/// 读取 memory_reads.json；缺失或损坏时回退为空表。
/// Loads memory_reads.json from the private config directory, falling back to empty.
pub fn load_memory_reads(dir: &Path) -> MemoryReadStates {
    let path = dir.join(MEMORY_READS_FILE_NAME);
    let mut states = match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str::<MemoryReadStates>(&text).unwrap_or_default(),
        Err(_) => MemoryReadStates::default(),
    };
    states.sanitize();
    states
}

/// 原子写入 memory_reads.json（0700 目录 + 0600 文件）。
/// Atomically writes memory_reads.json (0700 directory + 0600 file).
pub fn save_memory_reads(dir: &Path, states: &MemoryReadStates) -> Result<(), String> {
    let mut clean = states.clone();
    clean.sanitize();
    let text = serde_json::to_string_pretty(&clean).map_err(|err| err.to_string())?;
    config::write_private_json(dir, MEMORY_READS_FILE_NAME, &text)
}

/// 删除某个群聊的思维沉淀文件。
/// Deletes the append-only memory file of one group chat.
pub fn delete_context(root: &Path, group_name: &str) -> Result<(), String> {
    let path = context_path(root, group_name)?;
    match fs::remove_file(&path) {
        Ok(()) => {
            if let Some(parent) = path.parent() {
                let _ = fs::remove_dir(parent);
            }
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("删除群聊思维沉淀失败：{err}")),
    }
}
