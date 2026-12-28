//! 任务前轻量文件快照与一键回滚，附带 Git 状态感知（不修改 Git 历史）。
//! Lightweight pre-task file snapshots with one-click rollback and read-only Git awareness.

use crate::config;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

/// Current schema version of checkpoints.json.
pub const CHECKPOINTS_VERSION: u32 = 1;
/// File name inside the private configuration directory.
pub const CHECKPOINTS_FILE_NAME: &str = "checkpoints.json";
/// Maximum number of backed-up files per checkpoint.
pub const MAX_SNAPSHOT_FILES: usize = 200;
/// Total byte budget of one checkpoint snapshot.
pub const MAX_SNAPSHOT_BYTES: usize = 4 * 1024 * 1024;
/// Maximum size of a single backed-up file.
pub const MAX_FILE_BYTES: usize = 256 * 1024;
/// Maximum retained checkpoints.
pub const MAX_CHECKPOINTS: usize = 60;
/// Heavy or irrelevant directories skipped while walking the workspace.
pub const SKIP_DIRS: &[&str] = &[
    ".git",
    ".cargo",
    ".npm",
    ".cache",
    ".venv",
    "target",
    "node_modules",
    "dist",
    "Library",
    "Applications",
    "__pycache__",
];

/// One backed-up file stored inside the checkpoint directory.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SnapshotFile {
    /// Workspace-relative path with forward slashes.
    #[serde(default)]
    pub rel: String,
    /// Byte size of the original file.
    #[serde(default)]
    pub size: u64,
    /// FNV-1a hash of the original content.
    #[serde(default)]
    pub hash: u64,
}

/// Metadata of a pre-task checkpoint.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Checkpoint {
    /// Stable unique identifier (also the snapshot folder name).
    #[serde(default)]
    pub id: String,
    /// Foreign key to BotConfig.id.
    #[serde(default)]
    pub bot_id: String,
    /// Human-readable bot name at capture time.
    #[serde(default)]
    pub bot_name: String,
    /// Absolute workspace root captured.
    #[serde(default)]
    pub root: String,
    /// Reason (task prompt summary).
    #[serde(default)]
    pub reason: String,
    /// Unix seconds when captured.
    #[serde(default)]
    pub created_at: u64,
    /// Git HEAD commit, empty when not in a git repository.
    #[serde(default)]
    pub git_head: String,
    /// Git branch name, empty when not in a git repository.
    #[serde(default)]
    pub git_branch: String,
    /// Whether `git status --porcelain` reported uncommitted changes.
    #[serde(default)]
    pub git_dirty: bool,
    /// Backed-up files.
    #[serde(default)]
    pub files: Vec<SnapshotFile>,
    /// Workspace-relative paths that differ from the snapshot after the task.
    #[serde(default)]
    pub changed: Vec<String>,
    /// Unix seconds when rollback was performed, if any.
    #[serde(default)]
    pub rolled_back_at: Option<u64>,
}

/// Root structure persisted to checkpoints.json.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CheckpointsFile {
    /// Schema version.
    #[serde(default = "default_version")]
    pub version: u32,
    /// Retained checkpoint metadata.
    #[serde(default)]
    pub checkpoints: Vec<Checkpoint>,
}

/// 反序列化时默认结构版本号。
/// Default schema version for deserialization.
fn default_version() -> u32 {
    CHECKPOINTS_VERSION
}

impl Default for CheckpointsFile {
    /// 创建空的检查点集合。
    /// Creates an empty checkpoints file.
    fn default() -> Self {
        Self {
            version: CHECKPOINTS_VERSION,
            checkpoints: Vec::new(),
        }
    }
}

/// 返回检查点快照根目录（`ISME_CHECKPOINT_DIR` 可覆盖）。
/// Returns the checkpoint snapshot root directory (overridable by ISME_CHECKPOINT_DIR).
pub fn snapshot_root() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("ISME_CHECKPOINT_DIR") {
        return Ok(PathBuf::from(dir));
    }
    Ok(config::config_dir()?.join("checkpoint"))
}

/// 返回 checkpoints.json 的完整路径。
/// Returns the full path of checkpoints.json.
pub fn checkpoints_path() -> Result<PathBuf, String> {
    Ok(config::config_dir()?.join(CHECKPOINTS_FILE_NAME))
}

/// 从配置目录读取 checkpoints.json，损坏时回退为空且不覆盖原文件。
/// Loads checkpoints.json from the config directory, falling back to empty on errors.
pub fn load_checkpoints(dir: &Path) -> CheckpointsFile {
    let path = dir.join(CHECKPOINTS_FILE_NAME);
    let mut file = match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str::<CheckpointsFile>(&text).unwrap_or_default(),
        Err(_) => CheckpointsFile::default(),
    };
    sanitize(&mut file);
    file
}

/// 原子写入 checkpoints.json（0700 目录 + 0600 文件）。
/// Atomically writes checkpoints.json with private permissions.
pub fn save_checkpoints(dir: &Path, file: &CheckpointsFile) -> Result<(), String> {
    let mut clean = file.clone();
    sanitize(&mut clean);
    let text = serde_json::to_string_pretty(&clean).map_err(|err| err.to_string())?;
    config::write_private_json(dir, CHECKPOINTS_FILE_NAME, &text)
}

/// 清洗检查点元数据：补 ID、裁剪长度与保留最近若干条。
/// Sanitizes checkpoint metadata: repairs ids, caps lengths and retains recent records.
pub fn sanitize(file: &mut CheckpointsFile) {
    file.version = CHECKPOINTS_VERSION;
    let mut ids = BTreeSet::new();
    for checkpoint in &mut file.checkpoints {
        if checkpoint.id.trim().is_empty() || !ids.insert(checkpoint.id.clone()) {
            loop {
                let candidate = config::new_session_id();
                if ids.insert(candidate.clone()) {
                    checkpoint.id = candidate;
                    break;
                }
            }
        }
        checkpoint.bot_id = config::clip_chars(&checkpoint.bot_id, 120);
        checkpoint.bot_name = config::clip_chars(&checkpoint.bot_name, 120);
        checkpoint.root = config::clip_chars(&checkpoint.root, 1024);
        checkpoint.reason = config::clip_chars(&checkpoint.reason, 200);
        checkpoint.git_head = config::clip_chars(&checkpoint.git_head, 120);
        checkpoint.git_branch = config::clip_chars(&checkpoint.git_branch, 120);
    }
    if file.checkpoints.len() > MAX_CHECKPOINTS {
        let excess = file.checkpoints.len() - MAX_CHECKPOINTS;
        file.checkpoints.drain(..excess);
    }
}

/// 计算字节内容的 FNV-1a 64 位哈希。
/// Computes the FNV-1a 64-bit hash of a byte slice.
pub fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// 判断文件是否为可备份的文本内容（前 8 KiB 不含 NUL 字节）。
/// Checks whether a file looks like text by scanning its first 8 KiB for NUL bytes.
fn is_text(bytes: &[u8]) -> bool {
    let sample = &bytes[..bytes.len().min(8192)];
    !sample.contains(&0)
}

/// 校验相对路径安全：拒绝绝对路径、父目录穿越、隐藏段与控制字符。
/// Validates a workspace-relative path: rejects absolute paths, traversal, hidden segments and control chars.
pub fn safe_rel(rel: &str) -> bool {
    if rel.is_empty() || rel.len() > 1024 || rel.contains('\\') {
        return false;
    }
    if rel.chars().any(|ch| ch.is_control()) {
        return false;
    }
    let path = Path::new(rel);
    if path.is_absolute() {
        return false;
    }
    path.components().all(|component| match component {
        Component::Normal(part) => {
            let name = part.to_string_lossy();
            !name.starts_with('.') && !name.contains(':')
        }
        _ => false,
    })
}

/// 只读采集 Git 仓库的 HEAD、分支与是否脏工作区。
/// Reads Git HEAD, branch and dirty status without modifying the repository.
fn git_status(root: &Path) -> (String, String, bool) {
    let head = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .unwrap_or_default();
    if head.is_empty() {
        return (String::new(), String::new(), false);
    }
    let branch = Command::new("git")
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .unwrap_or_default();
    let dirty = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| !out.stdout.is_empty())
        .unwrap_or(false);
    (head, branch, dirty)
}

/// 递归收集工作区中符合预算的普通文本文件。
/// Collects regular text files inside the workspace within the snapshot budget.
fn collect_files(root: &Path, files: &mut Vec<(String, Vec<u8>)>, total_bytes: &mut usize) {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if files.len() >= MAX_SNAPSHOT_FILES || *total_bytes >= MAX_SNAPSHOT_BYTES {
            break;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut child_dirs: Vec<PathBuf> = Vec::new();
        let mut child_files: Vec<PathBuf> = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                if !SKIP_DIRS.contains(&name.as_str()) {
                    child_dirs.push(path);
                }
            } else if file_type.is_file() {
                child_files.push(path);
            }
        }
        child_files.sort();
        for path in child_files {
            if files.len() >= MAX_SNAPSHOT_FILES || *total_bytes >= MAX_SNAPSHOT_BYTES {
                break;
            }
            let Ok(meta) = fs::metadata(&path) else {
                continue;
            };
            if meta.len() as usize > MAX_FILE_BYTES {
                continue;
            }
            let Ok(handle) = fs::File::open(&path) else {
                continue;
            };
            let mut bytes = Vec::new();
            if handle
                .take(MAX_FILE_BYTES as u64)
                .read_to_end(&mut bytes)
                .is_err()
            {
                continue;
            }
            if !is_text(&bytes) {
                continue;
            }
            let Ok(rel_path) = path.strip_prefix(root) else {
                continue;
            };
            let rel = rel_path.to_string_lossy().replace('\\', "/");
            if !safe_rel(&rel) {
                continue;
            }
            *total_bytes += bytes.len();
            files.push((rel, bytes));
        }
        stack.extend(child_dirs.into_iter().rev());
    }
}

/// 在任务开始前捕获工作区快照，返回检查点元数据。
/// Captures a pre-task workspace snapshot and returns its metadata.
pub fn capture(
    root: &Path,
    bot_id: &str,
    bot_name: &str,
    reason: &str,
) -> Result<Checkpoint, String> {
    if !root.is_dir() {
        return Err("工作目录不存在".to_string());
    }
    let root = root
        .canonicalize()
        .map_err(|err| format!("解析工作目录失败：{err}"))?;
    let id = config::new_session_id();
    let dir = snapshot_root()?.join(&id);
    let files_dir = dir.join("files");
    fs::create_dir_all(&files_dir).map_err(|err| format!("创建检查点目录失败：{err}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
        let _ = fs::set_permissions(&files_dir, fs::Permissions::from_mode(0o700));
    }
    let mut collected: Vec<(String, Vec<u8>)> = Vec::new();
    let mut total = 0usize;
    collect_files(&root, &mut collected, &mut total);
    let mut entries = Vec::new();
    for (rel, bytes) in collected {
        let hash = hash_bytes(&bytes);
        let size = bytes.len() as u64;
        let target = files_dir.join(&rel);
        if let Some(parent) = target.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if target.symlink_metadata().is_ok() {
            continue;
        }
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        if let Ok(mut handle) = options.open(&target) {
            use std::io::Write;
            if handle.write_all(&bytes).is_ok() {
                entries.push(SnapshotFile { rel, size, hash });
            }
            let _ = handle.sync_all();
        }
    }
    let (git_head, git_branch, git_dirty) = git_status(&root);
    Ok(Checkpoint {
        id,
        bot_id: bot_id.to_string(),
        bot_name: bot_name.to_string(),
        root: root.to_string_lossy().into_owned(),
        reason: config::clip_chars(reason, 200),
        created_at: crate::tasks::unix_now(),
        git_head,
        git_branch,
        git_dirty,
        files: entries,
        changed: Vec::new(),
        rolled_back_at: None,
    })
}

/// 快照文件在磁盘上的完整路径。
/// Returns the on-disk path of one backed-up file.
fn snapshot_file_path(checkpoint_id: &str, rel: &str) -> Result<PathBuf, String> {
    if !safe_rel(checkpoint_id) || !safe_rel(rel) {
        return Err("非法检查点路径".to_string());
    }
    Ok(snapshot_root()?.join(checkpoint_id).join("files").join(rel))
}

/// 对比任务前后工作区，记录发生变化的相对路径。
/// Compares the workspace against the snapshot and records changed relative paths.
pub fn refresh_changes(checkpoint: &mut Checkpoint) -> usize {
    let Ok(root) = PathBuf::from(&checkpoint.root).canonicalize() else {
        return 0;
    };
    let mut changed = Vec::new();
    for entry in &checkpoint.files {
        let current = root.join(&entry.rel);
        let bytes = match fs::read(&current) {
            Ok(bytes) => bytes,
            Err(_) => {
                changed.push(format!("已删除：{}", entry.rel));
                continue;
            }
        };
        if hash_bytes(&bytes) != entry.hash {
            changed.push(format!("已修改：{}", entry.rel));
        }
    }
    checkpoint.changed = changed;
    checkpoint.changed.len()
}

/// 将检查点中备份的文件恢复到工作区（不删除任务期间新增的文件）。
/// Restores backed-up files into the workspace without deleting newly created files.
pub fn rollback(checkpoint: &mut Checkpoint) -> Result<usize, String> {
    let root = PathBuf::from(&checkpoint.root)
        .canonicalize()
        .map_err(|err| format!("无法定位工作目录：{err}"))?;
    let mut restored = 0usize;
    for entry in &checkpoint.files {
        let current = root.join(&entry.rel);
        if current.symlink_metadata().is_ok()
            && let Ok(bytes) = fs::read(&current)
            && hash_bytes(&bytes) == entry.hash
        {
            continue;
        }
        let backup = snapshot_file_path(&checkpoint.id, &entry.rel)?;
        let bytes = fs::read(&backup).map_err(|err| format!("读取快照失败：{err}"))?;
        if let Some(parent) = current.parent() {
            fs::create_dir_all(parent).map_err(|err| format!("创建目录失败：{err}"))?;
        }
        if current.symlink_metadata().is_ok() {
            fs::remove_file(&current).map_err(|err| format!("替换文件失败：{err}"))?;
        }
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut handle = options
            .open(&current)
            .map_err(|err| format!("写入回滚文件失败：{err}"))?;
        use std::io::Write;
        handle
            .write_all(&bytes)
            .map_err(|err| format!("写入回滚文件失败：{err}"))?;
        handle
            .sync_all()
            .map_err(|err| format!("同步回滚文件失败：{err}"))?;
        restored += 1;
    }
    checkpoint.rolled_back_at = Some(crate::tasks::unix_now());
    refresh_changes(checkpoint);
    Ok(restored)
}

/// 删除一个检查点及其快照目录。
/// Removes one checkpoint and its snapshot directory.
pub fn delete_checkpoint(checkpoint: &Checkpoint) -> Result<(), String> {
    if !safe_rel(&checkpoint.id) {
        return Err("非法检查点 ID".to_string());
    }
    let dir = snapshot_root()?.join(&checkpoint.id);
    if dir.is_dir() {
        #[cfg(unix)]
        {
            if fs::symlink_metadata(&dir)
                .map(|meta| meta.file_type().is_symlink())
                .unwrap_or(false)
            {
                return Err("拒绝删除符号链接目录".to_string());
            }
        }
        fs::remove_dir_all(&dir).map_err(|err| format!("删除检查点目录失败：{err}"))?;
    }
    Ok(())
}

/// 删除某个机器人的全部检查点元数据及对应快照目录，返回被删 ID 与快照删除错误。
/// Removes all checkpoints owned by a bot along with their snapshot directories.
pub fn remove_for_bot(file: &mut CheckpointsFile, bot_id: &str) -> (Vec<String>, Vec<String>) {
    let mut removed = Vec::new();
    let mut errors = Vec::new();
    let mut keep = Vec::with_capacity(file.checkpoints.len());
    for item in std::mem::take(&mut file.checkpoints) {
        if item.bot_id == bot_id {
            let id = item.id.clone();
            if let Err(err) = delete_checkpoint(&item) {
                errors.push(err);
            }
            removed.push(id);
        } else {
            keep.push(item);
        }
    }
    file.checkpoints = keep;
    (removed, errors)
}
