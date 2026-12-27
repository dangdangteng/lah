//! Workspace inspection for the project progress pane.
//!
//! Before a task starts, [`capture`] records the working directory's file tree
//! and a bounded in-memory baseline of text file contents. While and after the
//! run, [`refresh`] rescans the directory, ranks changed files and produces a
//! unified diff for the selected (or top-ranked) file. Everything here is
//! synchronous and pure filesystem work; callers run it on a background thread.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use crate::{config, highlight};

/// Maximum entries shown in the directory tree (files and folders together).
/// Tree display is capped independently of file scanning, so a large tree never
/// hides changed files from the task's file record.
pub const MAX_TREE_NODES: usize = 2500;
/// Maximum directory nesting shown in the tree below the root.
pub const MAX_DEPTH: usize = 7;
/// Safety cap on filesystem recursion depth; deeper paths are not scanned.
/// Far above real-world macOS path lengths, kept to bound stack usage.
pub const MAX_SCAN_DEPTH: usize = 64;
/// Total baseline text bytes kept in memory for one run.
pub const MAX_BASELINE_TEXT_BYTES: usize = 3 * 1024 * 1024;
/// Per-file size limit for baseline / current text comparison.
pub const MAX_FILE_TEXT_BYTES: usize = 192 * 1024;
/// Unified diff lines kept for display per file.
pub const MAX_DIFF_LINES: usize = 600;
/// Highlighted source lines kept in memory for one opened file.
pub const MAX_CONTENT_LINES: usize = 4000;
/// Approximate width of one Menlo 10.5px monospace column.
pub const CONTENT_CHAR_PX: f32 = 6.3;
/// Line-number gutter width in the file viewer.
pub const CONTENT_GUTTER_PX: f32 = 46.0;
/// LCS table cell budget; larger middles fall back to a coarse whole-block diff.
pub const MAX_LCS_CELLS: usize = 500_000;
/// Maximum directory entries inspected during one workspace scan. Keeps a
/// giant directory (for example the home folder) from stalling the scan.
pub const MAX_SCAN_ENTRIES: usize = 12_000;
/// Wall-clock budget for one workspace scan; exceeding it truncates the scan.
pub const MAX_SCAN_DURATION: Duration = Duration::from_millis(250);

/// Directory names never walked.
const IGNORE_DIRS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "node_modules",
    "target",
    "dist",
    "build",
    ".next",
    ".nuxt",
    ".turbo",
    ".cache",
    ".parcel-cache",
    "vendor",
    "__pycache__",
    ".venv",
    "venv",
    ".idea",
    ".vscode",
    "Pods",
    "DerivedData",
    ".dart_tool",
    ".gradle",
    ".mypy_cache",
    ".pytest_cache",
];

/// File names never captured, listed or diffed.
const IGNORE_FILES: &[&str] = &[".DS_Store", "Thumbs.db"];

/// Heavy system/tool directories skipped only when the workspace root is the
/// user's home folder, so the default `~` workspace stays fast and readable.
const HOME_IGNORE_DIRS: &[&str] = &[
    "Library",
    "Applications",
    "Movies",
    "Music",
    "Pictures",
    "Public",
    ".cargo",
    ".rustup",
    ".Trash",
    ".npm",
    ".pnpm-store",
    ".yarn",
    ".bun",
    ".deno",
    ".gradle",
    ".m2",
    ".local",
    ".workbuddy",
    ".nvm",
    ".rbenv",
    ".pyenv",
];

/// One row of the flattened, preorder directory tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeNode {
    /// Path relative to the workspace root, `/` separated.
    pub path: String,
    pub name: String,
    pub depth: usize,
    pub is_dir: bool,
}

/// Cheap change-detection metadata of one file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileMeta {
    pub size: u64,
    pub secs: u64,
    pub nanos: u32,
}

impl FileMeta {
    /// 从文件系统元数据提取大小与修改时间。
    /// Builds file metadata (size and modified time) from a filesystem `Metadata`.
    fn of(meta: &fs::Metadata) -> Self {
        let (secs, nanos) = meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|d| (d.as_secs(), d.subsec_nanos()))
            .unwrap_or((0, 0));
        FileMeta {
            size: meta.len(),
            secs,
            nanos,
        }
    }
}

/// Baseline record of one file captured when a task started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BaselineFile {
    pub meta: FileMeta,
    /// Text content at capture time; `None` for binaries, oversized files,
    /// secret-looking files, or files beyond the text budget.
    pub text: Option<String>,
}

/// Bounded pre-run snapshot of the workspace.
#[derive(Clone, Debug, Default)]
pub struct Baseline {
    pub files: BTreeMap<String, BaselineFile>,
}

/// Result of walking the directory tree.
#[derive(Clone, Debug, Default)]
pub struct Scan {
    pub tree: Vec<TreeNode>,
    /// `(relative path, metadata)` of every scanned regular file, tree order.
    pub files: Vec<(String, FileMeta)>,
    /// True when the displayed tree was capped (files are still scanned fully).
    pub truncated: bool,
    /// True when recursion hit [`MAX_SCAN_DEPTH`] and some files were skipped.
    pub scan_truncated: bool,
    pub error: Option<String>,
}

/// Baseline plus the tree as it looked at capture time.
#[derive(Clone, Debug, Default)]
pub struct Capture {
    pub baseline: Baseline,
    pub tree: Vec<TreeNode>,
    pub truncated: bool,
    pub scan_truncated: bool,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Modified,
    Added,
    Deleted,
}

impl ChangeKind {
    /// 返回改动类型的单字符徽标。
    /// Returns the single-character badge for this change kind.
    pub fn badge(self) -> &'static str {
        match self {
            ChangeKind::Modified => "M",
            ChangeKind::Added => "A",
            ChangeKind::Deleted => "D",
        }
    }
}

/// One changed file with its line counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    pub kind: ChangeKind,
    pub adds: u32,
    pub dels: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffLineKind {
    Context,
    Add,
    Delete,
    Hunk,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub old_no: Option<u32>,
    pub new_no: Option<u32>,
    pub text: String,
}

/// Unified diff of one file, capped at the display limit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileDiff {
    pub lines: Vec<DiffLine>,
    pub adds: u32,
    pub dels: u32,
    /// True when `lines` was clipped to the display limit.
    pub truncated: bool,
    /// Explains why no text diff is available (binary, too large, coarse fallback).
    pub note: Option<String>,
}

/// The diff currently shown in the diff column. `kind` is `None` when the
/// selected file has no change relative to the task baseline.
#[derive(Clone, Debug)]
pub struct DisplayDiff {
    pub path: String,
    pub kind: Option<ChangeKind>,
    pub diff: FileDiff,
}

/// Syntax-highlighted file content opened by double-clicking a tree row.
#[derive(Clone, Debug)]
pub struct FileContent {
    pub path: String,
    pub language: highlight::Language,
    /// One vector of tokens per displayed line (shared with the highlight cache).
    pub lines: Arc<Vec<Vec<highlight::Token>>>,
    /// Total lines in the source file before truncation.
    pub total_lines: usize,
    pub note: Option<String>,
}

/// 字符在等宽字体下占用的列数（CJK / emoji 记为 2）。
/// Display width in monospace columns (CJK / emoji count as two).
fn char_columns(ch: char) -> usize {
    if ch == '\t' {
        return 2;
    }
    let cp = ch as u32;
    if (0x1100..=0x115F).contains(&cp)
        || (0x2E80..=0xA4CF).contains(&cp)
        || (0xAC00..=0xD7A3).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
        || (0xFE10..=0xFE19).contains(&cp)
        || (0xFE30..=0xFE6F).contains(&cp)
        || (0xFF00..=0xFF60).contains(&cp)
        || (0xFFE0..=0xFFE6).contains(&cp)
        || (0x1F300..=0x1F9FF).contains(&cp)
        || (0x20000..=0x3FFFD).contains(&cp)
    {
        2
    } else {
        1
    }
}

impl FileContent {
    /// 估算完整显示最长一行所需的像素宽度。
    /// Approximate pixel width needed to show the longest line without clipping.
    pub fn display_width(&self) -> f32 {
        let cols = self
            .lines
            .iter()
            .map(|tokens| {
                tokens
                    .iter()
                    .map(|t| t.text.chars().map(char_columns).sum::<usize>())
                    .sum::<usize>()
            })
            .max()
            .unwrap_or(0);
        CONTENT_GUTTER_PX + cols as f32 * CONTENT_CHAR_PX + 16.0
    }
}

/// Outcome of one background refresh.
#[derive(Clone, Debug, Default)]
pub struct Refresh {
    pub tree: Vec<TreeNode>,
    pub tree_truncated: bool,
    pub error: Option<String>,
    /// All changed files, ranked by churn, kind, then path.
    pub changes: Vec<FileChange>,
    /// True when recursion hit [`MAX_SCAN_DEPTH`] and some files were skipped.
    pub scan_truncated: bool,
    /// Diff for the selected file if it still changed, otherwise for the top one.
    pub display: Option<DisplayDiff>,
    /// True when a selection was requested but that file is no longer changed.
    pub selected_missing: bool,
}

/// 判断文件名是否像密钥或凭证文件。
/// Whether the file name looks like a secret / credential file.
fn is_secret_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == ".env"
        || lower.starts_with(".env.")
        || lower.ends_with(".pem")
        || lower.ends_with(".key")
        || lower.ends_with(".p12")
        || lower == ".npmrc"
        || lower == ".netrc"
        || lower == "id_rsa"
        || lower == "id_ed25519"
        || lower == ".credentials"
        || lower.starts_with(".credentials.")
        || lower == "credentials.json"
}

/// 判断目录名是否在扫描时跳过。
/// Whether the directory name is ignored while scanning.
fn ignored_dir(name: &str) -> bool {
    IGNORE_DIRS.contains(&name)
}

/// 判断文件名是否在扫描时跳过。
/// Whether the file name is ignored while scanning.
fn ignored_file(name: &str) -> bool {
    IGNORE_FILES.contains(&name)
}

/// 读取路径元数据并转为 `FileMeta`，失败返回 `None`。
/// Reads `FileMeta` for a path, or `None` when stat fails.
fn meta_of(path: &Path) -> Option<FileMeta> {
    fs::metadata(path)
        .ok()
        .filter(|m| m.is_file())
        .map(|m| FileMeta::of(&m))
}

/// 读取不超过上限的 UTF-8 文本；缺失、过大、敏感、二进制或非 UTF-8 均返回 `None`。
/// Reads up to `MAX_FILE_TEXT_BYTES` of UTF-8 text; rejects missing, oversized, secret-looking, binary or non-UTF-8 files.
fn read_text_capped(abs: &Path, name: &str) -> Option<String> {
    if is_secret_name(name) {
        return None;
    }
    let meta = fs::metadata(abs).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_TEXT_BYTES as u64 {
        return None;
    }
    let bytes = fs::read(abs).ok()?;
    if bytes.len() > MAX_FILE_TEXT_BYTES || bytes.contains(&0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// Work budget shared by one scan; stops runaway walks of huge directories.
struct WalkBudget {
    visited: usize,
    started: Instant,
    /// True when the scanned root is the user's home directory.
    home_root: bool,
}

impl WalkBudget {
    /// 为给定根目录创建一个新的扫描预算。
    /// Creates a fresh scan budget for the given root.
    fn new(root: &Path) -> Self {
        let home_root = std::env::var_os("HOME")
            .map(|home| Path::new(&home) == root)
            .unwrap_or(false);
        WalkBudget {
            visited: 0,
            started: Instant::now(),
            home_root,
        }
    }

    /// 记录一次条目检查，预算耗尽时返回 `true` 表示应停止扫描。
    /// Records one inspected entry; returns true when the scan must stop.
    fn tick(&mut self, out: &mut Scan) -> bool {
        self.visited += 1;
        if self.visited >= MAX_SCAN_ENTRIES {
            out.scan_truncated = true;
            return true;
        }
        // Checking the clock is relatively costly; sample it periodically.
        if self.visited.is_multiple_of(64) && self.started.elapsed() >= MAX_SCAN_DURATION {
            out.scan_truncated = true;
            return true;
        }
        false
    }
}

/// 递归遍历目录树，并应用深度、数量与预算上限。
/// Recursively walks the directory tree under `abs`, applying depth, count and budget caps.
fn walk(
    abs: &Path,
    rel: &str,
    depth: usize,
    keep: &HashSet<String>,
    budget: &mut WalkBudget,
    out: &mut Scan,
) {
    // Tree display and file scanning are intentionally decoupled: cap the tree
    // for UI/memory reasons, but keep walking so every changed file is recorded.
    // Paths in `keep` (changed files and their ancestors) always stay visible.
    if depth >= MAX_SCAN_DEPTH {
        out.scan_truncated = true;
        return;
    }
    if out.scan_truncated {
        return;
    }
    let read = match fs::read_dir(abs) {
        Ok(reader) => reader,
        Err(error) => {
            if depth == 0 {
                out.error = Some(format!("无法读取工作目录：{error}"));
            }
            return;
        }
    };
    // Precompute lowercase sort keys once per entry instead of allocating two
    // Strings on every comparator call during sort.
    let mut entries: Vec<(String, String, bool)> = Vec::new();
    for entry in read.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let is_dir = file_type.is_dir();
        if !is_dir && !file_type.is_file() {
            continue;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if is_dir {
            if ignored_dir(name) {
                continue;
            }
            if budget.home_root && depth == 0 && HOME_IGNORE_DIRS.contains(&name) {
                continue;
            }
        } else if ignored_file(name) {
            continue;
        }
        entries.push((name.to_string(), name.to_lowercase(), is_dir));
    }
    entries.sort_by(|a, b| {
        b.2.cmp(&a.2)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.0.cmp(&b.0))
    });
    for (name, _, is_dir) in entries {
        if budget.tick(out) {
            return;
        }
        let child_rel = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        let tree_open =
            keep.contains(&child_rel) || (out.tree.len() < MAX_TREE_NODES && depth < MAX_DEPTH);
        if !tree_open {
            out.truncated = true;
        }
        let child_abs = abs.join(&name);
        if is_dir {
            if tree_open {
                out.tree.push(TreeNode {
                    path: child_rel.clone(),
                    name,
                    depth,
                    is_dir: true,
                });
            }
            walk(&child_abs, &child_rel, depth + 1, keep, budget, out);
        } else if let Some(meta) = meta_of(&child_abs) {
            if tree_open {
                out.tree.push(TreeNode {
                    path: child_rel.clone(),
                    name,
                    depth,
                    is_dir: false,
                });
            }
            out.files.push((child_rel, meta));
        }
    }
}

/// 扫描工作区并返回上限内的扁平化目录树。
/// Walks `root` and returns the flattened directory tree within the caps.
pub fn scan(root: &Path) -> Scan {
    scan_with_keep(root, &HashSet::new())
}

/// 与 `scan` 相同，但始终保留 `keep` 中的路径及其祖先（即使超出常规上限）。
/// Same as `scan`, but always includes paths in `keep` (and their ancestors) even beyond the normal caps.
pub fn scan_with_keep(root: &Path, keep: &HashSet<String>) -> Scan {
    let mut out = Scan::default();
    match fs::metadata(root) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            out.error = Some("工作目录不是文件夹".to_string());
            return out;
        }
        Err(error) => {
            out.error = Some(format!("无法读取工作目录：{error}"));
            return out;
        }
    }
    let mut budget = WalkBudget::new(root);
    walk(root, "", 0, keep, &mut budget, &mut out);
    out
}

/// 捕获运行前基线：目录树、文件元数据与有界文本内容。
/// Captures the pre-run baseline: tree, file metadata and bounded text contents.
pub fn capture(root: &Path) -> Capture {
    let scanned = scan(root);
    let mut files = BTreeMap::new();
    let mut used = 0usize;
    for (rel, meta) in &scanned.files {
        let mut text = None;
        if meta.size <= MAX_FILE_TEXT_BYTES as u64 {
            let abs = root.join(rel);
            let name = rel.rsplit('/').next().unwrap_or(rel);
            if let Some(content) = read_text_capped(&abs, name)
                && used + content.len() <= MAX_BASELINE_TEXT_BYTES
            {
                used += content.len();
                text = Some(content);
            }
        }
        files.insert(rel.clone(), BaselineFile { meta: *meta, text });
    }
    Capture {
        baseline: Baseline { files },
        tree: scanned.tree,
        truncated: scanned.truncated,
        scan_truncated: scanned.scan_truncated,
        error: scanned.error,
    }
}

/// 返回折叠目录后仍可见的节点下标。
/// Indices of `tree` visible while `collapsed` directories are folded.
pub fn tree_view(tree: &[TreeNode], collapsed: &HashSet<String>) -> Vec<usize> {
    let mut visible = Vec::with_capacity(tree.len());
    let mut hide_below: Option<usize> = None;
    for (index, node) in tree.iter().enumerate() {
        if let Some(depth) = hide_below {
            if node.depth > depth {
                continue;
            }
            hide_below = None;
        }
        visible.push(index);
        if node.is_dir && collapsed.contains(&node.path) {
            hide_below = Some(node.depth);
        }
    }
    visible
}

// ---------- Diff ----------

/// 按 diff 语义拆分文本行：末尾换行不产生空行，CRLF 去回车。
/// Splits text the way `diff` sees it: no extra trailing empty line and CRLF line endings are normalised.
fn split_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<&str> = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    if text.ends_with('\n') {
        lines.pop();
    }
    lines
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Equal,
    Delete,
    Insert,
}

/// 粗粒度回退：把整个中间块替换为一次删除加一次插入。
/// Coarse fallback: replaces the whole middle block with one delete plus one insert.
fn coarse_ops(old_len: usize, new_len: usize) -> Vec<Op> {
    let mut ops = Vec::with_capacity(old_len + new_len);
    ops.extend(std::iter::repeat_n(Op::Delete, old_len));
    ops.extend(std::iter::repeat_n(Op::Insert, new_len));
    ops
}

/// 对中间部分计算 LCS 编辑脚本；表超出上限时返回 `None`。
/// LCS edit script for the middles, or `None` when the table would exceed the cap.
fn lcs_ops(old: &[&str], new: &[&str]) -> Option<Vec<Op>> {
    let n = old.len();
    let m = new.len();
    if n == 0 || m == 0 {
        return Some(coarse_ops(n, m));
    }
    if (n + 1).saturating_mul(m + 1) > MAX_LCS_CELLS {
        return None;
    }
    let width = m + 1;
    // dp[i * width + j] = LCS length of old[i..] and new[j..].
    let mut dp = vec![0u32; (n + 1) * width];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i * width + j] = if old[i] == new[j] {
                dp[(i + 1) * width + j + 1] + 1
            } else {
                dp[(i + 1) * width + j].max(dp[i * width + j + 1])
            };
        }
    }
    let mut ops = Vec::with_capacity(n + m);
    let (mut i, mut j) = (0usize, 0usize);
    while i < n && j < m {
        if old[i] == new[j] {
            ops.push(Op::Equal);
            i += 1;
            j += 1;
        } else if dp[(i + 1) * width + j] >= dp[i * width + j + 1] {
            ops.push(Op::Delete);
            i += 1;
        } else {
            ops.push(Op::Insert);
            j += 1;
        }
    }
    while i < n {
        ops.push(Op::Delete);
        i += 1;
    }
    while j < m {
        ops.push(Op::Insert);
        j += 1;
    }
    Some(ops)
}

/// 只统计整份文本的增删行数，不构造展示行与 hunk；用于工作区刷新时的变更计数。
/// Counts added/deleted lines without building display hunks or diff lines.
pub fn diff_counts(old: &str, new: &str) -> (u32, u32) {
    let old_lines = split_lines(old);
    let new_lines = split_lines(new);
    let mut prefix = 0usize;
    let limit = old_lines.len().min(new_lines.len());
    while prefix < limit && old_lines[prefix] == new_lines[prefix] {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while suffix < old_lines.len() - prefix
        && suffix < new_lines.len() - prefix
        && old_lines[old_lines.len() - 1 - suffix] == new_lines[new_lines.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let old_mid = &old_lines[prefix..old_lines.len() - suffix];
    let new_mid = &new_lines[prefix..new_lines.len() - suffix];
    let ops = lcs_ops(old_mid, new_mid).unwrap_or_else(|| coarse_ops(old_mid.len(), new_mid.len()));
    (
        ops.iter().filter(|op| **op == Op::Insert).count() as u32,
        ops.iter().filter(|op| **op == Op::Delete).count() as u32,
    )
}

/// 生成 3 行上下文的统一 diff（合并 hunk）；`adds` / `dels` 始终统计整个文件，即使展示行被 `max_lines` 截断。
/// Builds a unified diff (3 context lines, merged hunks); `adds` / `dels` count the whole file even when `max_lines` clips the display.
pub fn diff_texts(old: &str, new: &str, max_lines: usize) -> FileDiff {
    let old_lines = split_lines(old);
    let new_lines = split_lines(new);
    let mut prefix = 0usize;
    let limit = old_lines.len().min(new_lines.len());
    while prefix < limit && old_lines[prefix] == new_lines[prefix] {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while suffix < old_lines.len() - prefix
        && suffix < new_lines.len() - prefix
        && old_lines[old_lines.len() - 1 - suffix] == new_lines[new_lines.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let old_mid = &old_lines[prefix..old_lines.len() - suffix];
    let new_mid = &new_lines[prefix..new_lines.len() - suffix];

    let mut result = FileDiff::default();
    if old_mid.is_empty() && new_mid.is_empty() {
        return result;
    }
    let (mid_ops, coarse) = match lcs_ops(old_mid, new_mid) {
        Some(ops) => (ops, false),
        None => (coarse_ops(old_mid.len(), new_mid.len()), true),
    };
    if coarse {
        result.note = Some("文件差异过大，已按整段替换生成 diff".to_string());
    }

    // Rebuild the full op stream: prefix equals, mid ops, suffix equals.
    let mut kinds: Vec<Op> = Vec::with_capacity(prefix + mid_ops.len() + suffix);
    kinds.extend(std::iter::repeat_n(Op::Equal, prefix));
    kinds.extend(mid_ops);
    kinds.extend(std::iter::repeat_n(Op::Equal, suffix));

    let mut change_indices: Vec<usize> = Vec::new();
    for (index, op) in kinds.iter().enumerate() {
        if *op != Op::Equal {
            change_indices.push(index);
        }
    }
    result.adds = kinds.iter().filter(|op| **op == Op::Insert).count() as u32;
    result.dels = kinds.iter().filter(|op| **op == Op::Delete).count() as u32;
    if change_indices.is_empty() {
        return result;
    }

    // Group changes into hunks with three lines of context.
    const CONTEXT: usize = 3;
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for &change in &change_indices {
        let start = change.saturating_sub(CONTEXT);
        let end = (change + 1 + CONTEXT).min(kinds.len());
        match ranges.last_mut() {
            Some((_, last_end)) if start <= *last_end => {
                if end > *last_end {
                    *last_end = end;
                }
            }
            _ => ranges.push((start, end)),
        }
    }

    let mut old_no = 0u32;
    let mut new_no = 0u32;
    let mut cursor = 0usize; // next op index whose counters are not yet advanced
    'outer: for (start, end) in ranges {
        // Advance global counters up to the hunk start.
        while cursor < start {
            match kinds[cursor] {
                Op::Equal => {
                    old_no += 1;
                    new_no += 1;
                }
                Op::Delete => old_no += 1,
                Op::Insert => new_no += 1,
            }
            cursor += 1;
        }
        // Line numbers at hunk start (before applying the hunk's ops).
        let old_before = old_no;
        let new_before = new_no;
        let mut old_count = 0u32;
        let mut new_count = 0u32;
        for op in &kinds[start..end] {
            match op {
                Op::Equal => {
                    old_count += 1;
                    new_count += 1;
                }
                Op::Delete => old_count += 1,
                Op::Insert => new_count += 1,
            }
        }
        let old_start = if old_count == 0 {
            old_before
        } else {
            old_before + 1
        };
        let new_start = if new_count == 0 {
            new_before
        } else {
            new_before + 1
        };
        if result.lines.len() >= max_lines {
            result.truncated = true;
            break;
        }
        result.lines.push(DiffLine {
            kind: DiffLineKind::Hunk,
            old_no: None,
            new_no: None,
            text: format!("@@ -{old_start},{old_count} +{new_start},{new_count} @@"),
        });
        for op in &kinds[start..end] {
            let line = match op {
                Op::Equal => {
                    old_no += 1;
                    new_no += 1;
                    DiffLine {
                        kind: DiffLineKind::Context,
                        old_no: Some(old_no),
                        new_no: Some(new_no),
                        text: old_lines[(old_no - 1) as usize].to_string(),
                    }
                }
                Op::Delete => {
                    old_no += 1;
                    DiffLine {
                        kind: DiffLineKind::Delete,
                        old_no: Some(old_no),
                        new_no: None,
                        text: old_lines[(old_no - 1) as usize].to_string(),
                    }
                }
                Op::Insert => {
                    new_no += 1;
                    DiffLine {
                        kind: DiffLineKind::Add,
                        old_no: None,
                        new_no: Some(new_no),
                        text: new_lines[(new_no - 1) as usize].to_string(),
                    }
                }
            };
            if result.lines.len() >= max_lines {
                result.truncated = true;
                break 'outer;
            }
            result.lines.push(line);
        }
        cursor = end;
    }
    result
}

/// 解释为何没有可展示的文本 diff（基线文本缺失或不可读）。
/// Explains why no text diff is shown when the baseline text is unavailable or unreadable.
fn missing_text_note(kind: ChangeKind) -> String {
    match kind {
        ChangeKind::Modified => {
            "未保存该文件的基线文本（二进制、过大、敏感文件或超出预算），无法比较内容".to_string()
        }
        ChangeKind::Added => "新文件为二进制、过大或敏感文件，无法展示文本 diff".to_string(),
        ChangeKind::Deleted => {
            "已删除文件的基线文本不可用（二进制、过大、敏感文件或超出预算）".to_string()
        }
    }
}

/// 计算单条改动相对基线的 diff。
/// Computes the diff of one change against the baseline.
pub fn change_diff(root: &Path, baseline: &Baseline, change: &FileChange) -> FileDiff {
    let abs = root.join(&change.path);
    let name = change.path.rsplit('/').next().unwrap_or(&change.path);
    match change.kind {
        ChangeKind::Added => match read_text_capped(&abs, name) {
            Some(new_text) => diff_texts("", &new_text, MAX_DIFF_LINES),
            None => FileDiff {
                note: Some(missing_text_note(ChangeKind::Added)),
                ..Default::default()
            },
        },
        ChangeKind::Deleted => match baseline
            .files
            .get(&change.path)
            .and_then(|f| f.text.as_deref())
        {
            Some(old_text) => diff_texts(old_text, "", MAX_DIFF_LINES),
            None => FileDiff {
                note: Some(missing_text_note(ChangeKind::Deleted)),
                ..Default::default()
            },
        },
        ChangeKind::Modified => {
            let old_text = baseline
                .files
                .get(&change.path)
                .and_then(|f| f.text.as_deref());
            let new_text = read_text_capped(&abs, name);
            match (old_text, new_text) {
                (Some(old_text), Some(new_text)) => diff_texts(old_text, &new_text, MAX_DIFF_LINES),
                _ => FileDiff {
                    note: Some(missing_text_note(ChangeKind::Modified)),
                    ..Default::default()
                },
            }
        }
    }
}

/// 计算任意文件相对任务基线的视图；文件未变时 `kind` 为 `None`。
/// Computes the current view of any file relative to the task baseline; `kind` is `None` when unchanged.
pub fn file_view(root: &Path, baseline: &Baseline, path: &str) -> DisplayDiff {
    let base = baseline.files.get(path);
    let abs = root.join(path);
    let meta = meta_of(&abs);
    let name = path.rsplit('/').next().unwrap_or(path);
    let new_text = meta
        .filter(|m| m.size <= MAX_FILE_TEXT_BYTES as u64)
        .and_then(|_| read_text_capped(&abs, name));
    let old_text = base.and_then(|f| f.text.as_deref());

    let unchanged = match (base, meta) {
        (None, None) => true,
        (Some(base), Some(meta)) if base.meta == meta => true,
        (Some(_), Some(_)) => {
            matches!((old_text, new_text.as_deref()), (Some(old), Some(new)) if old == new)
        }
        _ => false,
    };
    if unchanged {
        return DisplayDiff {
            path: path.to_string(),
            kind: None,
            diff: FileDiff {
                note: Some("该文件相对任务基线无变化".to_string()),
                ..Default::default()
            },
        };
    }

    let kind = match (base, meta) {
        (None, Some(_)) => ChangeKind::Added,
        (Some(_), None) => ChangeKind::Deleted,
        _ => ChangeKind::Modified,
    };
    let diff = match kind {
        ChangeKind::Added => match new_text.as_deref() {
            Some(text) => diff_texts("", text, MAX_DIFF_LINES),
            None => FileDiff {
                note: Some(missing_text_note(ChangeKind::Added)),
                ..Default::default()
            },
        },
        ChangeKind::Deleted => match old_text {
            Some(text) => diff_texts(text, "", MAX_DIFF_LINES),
            None => FileDiff {
                note: Some(missing_text_note(ChangeKind::Deleted)),
                ..Default::default()
            },
        },
        ChangeKind::Modified => match (old_text, new_text.as_deref()) {
            (Some(old), Some(new)) => diff_texts(old, new, MAX_DIFF_LINES),
            _ => FileDiff {
                note: Some(missing_text_note(ChangeKind::Modified)),
                ..Default::default()
            },
        },
    };
    DisplayDiff {
        path: path.to_string(),
        kind: Some(kind),
        diff,
    }
}

/// 读取并按路径语言高亮一个文件的当前内容，用于文件查看器。
/// Reads and syntax-highlights one file from `root` for the file viewer.
pub fn read_file_content(root: &Path, path: &str) -> FileContent {
    let language = highlight::detect_language(path);
    let name = path.rsplit('/').next().unwrap_or(path);
    let mut out = FileContent {
        path: path.to_string(),
        language,
        lines: Arc::new(Vec::new()),
        total_lines: 0,
        note: None,
    };
    if is_secret_name(name) {
        out.note = Some("出于安全考虑，不展示敏感文件的内容".to_string());
        return out;
    }
    let Some(text) = read_text_capped(&root.join(path), name) else {
        out.note = Some("文件不存在、为二进制文件，或超过可读大小上限".to_string());
        return out;
    };
    let all_lines: Vec<&str> = text.split('\n').collect();
    out.total_lines = all_lines.len();
    let shown = &all_lines[..all_lines.len().min(MAX_CONTENT_LINES)];
    out.lines = highlight::highlight_cached(path, &shown.join("\n"));
    if all_lines.len() > MAX_CONTENT_LINES {
        out.note = Some(format!(
            "文件较长，仅显示前 {} 行（共 {} 行）",
            MAX_CONTENT_LINES,
            all_lines.len()
        ));
    }
    out
}

/// 改动类型的排序权重（修改优先于新增、新增优先于删除）。
/// Sorting weight for a change kind (modified before added before deleted).
fn kind_order(kind: ChangeKind) -> u8 {
    match kind {
        ChangeKind::Modified => 0,
        ChangeKind::Added => 1,
        ChangeKind::Deleted => 2,
    }
}

/// 改动默认排序键：变更行数总和倒序、类型权重、路径。
/// Default ranking key for changes: total changed lines desc, kind weight, then path.
fn rank_key(change: &FileChange) -> (std::cmp::Reverse<u32>, u8, String) {
    (
        std::cmp::Reverse(change.adds.saturating_add(change.dels)),
        kind_order(change.kind),
        change.path.clone(),
    )
}

/// 重新扫描工作区并相对基线计算改动；`selected` 仍存在且已变更时保留用户手动选择。
/// Rescans the workspace and computes changes relative to `baseline`, keeping `selected` while that file is still changed.
pub fn refresh(root: &Path, baseline: &Baseline, selected: Option<&str>) -> Refresh {
    let scanned = scan(root);
    let mut out = Refresh {
        tree: scanned.tree,
        tree_truncated: scanned.truncated,
        scan_truncated: scanned.scan_truncated,
        error: scanned.error,
        ..Default::default()
    };
    if out.error.is_some() {
        return out;
    }
    let current: BTreeMap<String, FileMeta> = scanned.files.into_iter().collect();

    let mut all: Vec<FileChange> = Vec::new();
    for (path, base) in &baseline.files {
        match current.get(path) {
            None => {
                // Removed lines count toward churn when the baseline kept the text.
                let dels = base
                    .text
                    .as_deref()
                    .map(|old| diff_counts(old, "").1)
                    .unwrap_or(0);
                all.push(FileChange {
                    path: path.clone(),
                    kind: ChangeKind::Deleted,
                    adds: 0,
                    dels,
                });
            }
            Some(meta) if meta == &base.meta => {}
            Some(meta) => {
                let abs = root.join(path);
                let name = path.rsplit('/').next().unwrap_or(path);
                let new_text = if meta.size <= MAX_FILE_TEXT_BYTES as u64 {
                    read_text_capped(&abs, name)
                } else {
                    None
                };
                match (&base.text, new_text) {
                    (Some(old_text), Some(new_text)) => {
                        if old_text != &new_text {
                            let (adds, dels) = diff_counts(old_text, &new_text);
                            if adds > 0 || dels > 0 {
                                all.push(FileChange {
                                    path: path.clone(),
                                    kind: ChangeKind::Modified,
                                    adds,
                                    dels,
                                });
                            }
                        }
                    }
                    // No comparable text: metadata change is all we can report.
                    _ => all.push(FileChange {
                        path: path.clone(),
                        kind: ChangeKind::Modified,
                        adds: 0,
                        dels: 0,
                    }),
                }
            }
        }
    }
    for (path, meta) in &current {
        if baseline.files.contains_key(path) {
            continue;
        }
        let abs = root.join(path);
        let name = path.rsplit('/').next().unwrap_or(path);
        let (adds, dels) = if meta.size <= MAX_FILE_TEXT_BYTES as u64 {
            match read_text_capped(&abs, name) {
                Some(new_text) => (diff_counts("", &new_text).0, 0),
                None => (0, 0),
            }
        } else {
            (0, 0)
        };
        all.push(FileChange {
            path: path.clone(),
            kind: ChangeKind::Added,
            adds,
            dels,
        });
    }

    all.sort_by_key(rank_key);

    // Every changed file must be clickable in the tree, even beyond the normal
    // node/depth display caps. Rescan with those paths pinned only when needed.
    let visible: HashSet<String> = out.tree.iter().map(|node| node.path.clone()).collect();
    let missing: Vec<&str> = all
        .iter()
        .map(|change| change.path.as_str())
        .filter(|path| !visible.contains(*path))
        .collect();
    if !missing.is_empty() {
        let mut keep = HashSet::new();
        for path in missing {
            let segments: Vec<&str> = path.split('/').collect();
            for count in 1..=segments.len() {
                keep.insert(segments[..count].join("/"));
            }
        }
        let rescanned = scan_with_keep(root, &keep);
        out.tree = rescanned.tree;
        out.tree_truncated = rescanned.truncated;
        out.scan_truncated = rescanned.scan_truncated;
    }

    match selected {
        Some(path) => {
            out.selected_missing = !all.iter().any(|change| change.path == path);
            out.display = Some(file_view(root, baseline, path));
        }
        None => {
            if let Some(change) = all.first() {
                out.display = Some(file_view(root, baseline, &change.path));
            }
        }
    }
    out.changes = all;
    out
}

/// Maximum character length of a newly created workspace directory name.
/// 新建工作空间目录名的最大字符数。
pub const MAX_WORKSPACE_NAME_CHARS: usize = 80;

/// 校验名称并在指定父目录下创建一个空的工作空间目录。
/// Validates the name and creates an empty workspace directory under the given parent.
pub fn create_workspace_dir(parent: &str, name: &str) -> Result<PathBuf, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("请填写新工作空间名称".to_string());
    }
    if name.chars().count() > MAX_WORKSPACE_NAME_CHARS {
        return Err(format!("名称不能超过 {} 个字符", MAX_WORKSPACE_NAME_CHARS));
    }
    if name.starts_with('.') {
        return Err("名称不能以点号开头（隐藏目录）".to_string());
    }
    if name.chars().any(|c| matches!(c, '/' | '\\' | ':' | '\0')) {
        return Err("名称不能包含路径分隔符或冒号".to_string());
    }
    let raw_parent = parent.trim();
    if raw_parent.is_empty() {
        return Err("请填写父目录".to_string());
    }
    let parent_path = config::expand_tilde(raw_parent)?;
    if !parent_path.is_absolute() {
        return Err("父目录必须是绝对路径（可用 ~/ 开头）".to_string());
    }
    if !parent_path.is_dir() {
        return Err(format!(
            "父目录不存在或不是文件夹：{}",
            parent_path.display()
        ));
    }
    let target = parent_path.join(name);
    if target.exists() || fs::symlink_metadata(&target).is_ok() {
        return Err(format!("目录已存在：{}", target.display()));
    }
    fs::create_dir(&target).map_err(|err| format!("创建工作空间目录失败：{}", err))?;
    Ok(target)
}
