//! 思维沉淀：每轮任务结束后把完整工程上下文写入
//! `~/.isme/memory/<机器人名称>/<日期 yyyyMMdd>/<机器人名称>_<创建时间>.md`，
//! 并提供只读的文件夹浏览、文件预览与「对话前把所选记忆喂给 AI」的文本构建。

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Maximum entries returned for one folder level in the 思维沉淀 browser.
pub const MAX_MEMORY_ENTRIES: usize = 500;
/// Maximum bytes read for a single memory preview.
pub const MAX_MEMORY_PREVIEW_BYTES: usize = 512 * 1024;
/// Maximum total bytes of memory content sent to a bot for one merge.
pub const MAX_MERGE_INPUT_BYTES: usize = 160 * 1024;
/// Maximum total bytes of memory content fed to a bot in one chat turn.
pub const MAX_CHAT_MEMORY_BYTES: usize = 160 * 1024;
/// Maximum characters kept from a bot name when used as a folder / file prefix.
pub const MAX_MEMORY_NAME_CHARS: usize = 80;

/// 解析记忆根目录（默认 `~/.isme/memory`，`ISME_MEMORY_DIR` 可覆盖）。
/// Resolves the memory root (`~/.isme/memory`); `ISME_MEMORY_DIR` overrides it.
pub fn memory_dir() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("ISME_MEMORY_DIR")
        && !dir.is_empty()
    {
        return Ok(PathBuf::from(dir));
    }
    crate::config::home_dir()
        .map(|home| home.join(".isme").join("memory"))
        .ok_or_else(|| "无法确定 HOME 目录".to_string())
}

/// 把机器人名称清洗为安全的文件夹 / 文件名前缀。
/// Sanitises a bot name into one safe folder / file-name prefix.
pub fn folder_name(bot_name: &str) -> String {
    let mut out = String::new();
    for ch in bot_name.trim().chars() {
        if ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    let cleaned = out
        .trim()
        .trim_matches('.')
        .trim()
        .chars()
        .take(MAX_MEMORY_NAME_CHARS)
        .collect::<String>();
    let cleaned = cleaned.trim().trim_matches('.').trim().to_string();
    if cleaned.is_empty() {
        "机器人".to_string()
    } else {
        cleaned
    }
}

/// 生成记忆记录文件名 `<机器人名称>_<创建时间>.md`。
/// Builds the memory record file name `<bot>_<created>.md`.
pub fn record_file_name(bot_name: &str, stamp: &str) -> String {
    format!("{}_{}.md", folder_name(bot_name), stamp)
}

/// 从创建时间戳中取日期文件夹名（`YYYY-MM-DD_HH-MM-SS` → `YYYYMMDD`），无法识别时回退「未知日期」。
/// Derives the `YYYYMMDD` date folder from a creation stamp (`YYYY-MM-DD_HH-MM-SS`), falling back to `未知日期`.
pub fn date_folder(stamp: &str) -> String {
    let stamp = stamp.trim();
    let bytes = stamp.as_bytes();
    let shaped = bytes.len() >= 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[8..10].iter().all(u8::is_ascii_digit);
    if shaped {
        format!("{}{}{}", &stamp[0..4], &stamp[5..7], &stamp[8..10])
    } else {
        "未知日期".to_string()
    }
}

/// 把本地时间拆成文件用时间戳与可读时间。
/// Formats a local `tm` into the file-safe stamp and the human-readable time.
fn stamps_from_tm(tm: &libc::tm) -> (String, String) {
    let year = tm.tm_year + 1900;
    let month = tm.tm_mon + 1;
    let day = tm.tm_mday;
    let hour = tm.tm_hour;
    let minute = tm.tm_min;
    let second = tm.tm_sec;
    (
        format!("{year:04}-{month:02}-{day:02}_{hour:02}-{minute:02}-{second:02}"),
        format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}"),
    )
}

/// 返回当前本地时间的（文件时间戳，可读时间）。
/// Current local time as `(file-safe stamp, human-readable time)`.
pub fn now_stamp() -> (String, String) {
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut tm).is_null() {
            let secs = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            return (format!("{secs}"), format!("{secs}"));
        }
        stamps_from_tm(&tm)
    }
}

/// One Skill that was active for this run.
#[derive(Clone, Debug, Default)]
pub struct MemorySkill {
    pub name: String,
    pub description: String,
    pub content: String,
}

/// One entry of the run's thinking / tool-call process.
#[derive(Clone, Debug, Default)]
pub struct MemoryStep {
    pub kind: String,
    pub title: String,
    pub text: String,
    pub status: String,
}

/// One changed file detected against the workspace baseline.
#[derive(Clone, Debug, Default)]
pub struct MemoryChange {
    pub badge: String,
    pub path: String,
    pub adds: u32,
    pub dels: u32,
}

/// Complete context of one finished run, rendered into a memory Markdown file.
#[derive(Clone, Debug, Default)]
pub struct MemoryRecord {
    pub bot_name: String,
    pub provider: String,
    pub model: String,
    pub thinking: String,
    pub role: String,
    pub system_prompt: String,
    pub workspace: String,
    pub remote: String,
    pub command: String,
    pub args: Vec<String>,
    pub prompt_arg: bool,
    pub stdin_prompt: bool,
    pub trigger: String,
    pub status: String,
    pub detail: String,
    pub duration: String,
    pub started_at: String,
    pub user_input: String,
    pub effective_task: String,
    /// 用户本轮选择喂给 AI 的思维沉淀文件相对路径（`<机器人文件夹>/<日期>/<文件>.md`）。
    pub memory_refs: Vec<String>,
    pub skills: Vec<MemorySkill>,
    pub permission_mode: String,
    pub approval_policy: String,
    pub tools_preset: String,
    pub tools_allow: String,
    pub tools_deny: String,
    pub max_turns: String,
    pub extra_args: String,
    pub result: String,
    pub stderr_tail: String,
    pub steps: Vec<MemoryStep>,
    pub changes: Vec<MemoryChange>,
    pub changes_note: String,
}

/// 按文本中最长的连续反引号生成不会冲突的代码围栏。
/// Returns a backtick fence long enough for the longest backtick run in `text`.
pub fn fence_for(text: &str) -> String {
    let mut longest = 0usize;
    let mut run = 0usize;
    for ch in text.chars() {
        if ch == '`' {
            run += 1;
            if run > longest {
                longest = run;
            }
        } else {
            run = 0;
        }
    }
    "`".repeat((longest + 1).max(3))
}

/// 向输出追加一个带动态围栏的代码块。
/// Appends a fenced code block using a collision-free fence.
fn code_block(out: &mut String, lang: &str, text: &str) {
    let trimmed = text.trim_matches('\n');
    let marker = fence_for(trimmed);
    out.push_str(&format!("{marker}{lang}\n"));
    if trimmed.trim().is_empty() {
        out.push_str("（空）\n");
    } else {
        out.push_str(trimmed.trim_end());
        out.push('\n');
    }
    out.push_str(&marker);
    out.push('\n');
}

/// 向输出追加一行 `- 标签：值`，值为空时使用占位文案。
/// Appends one `- label: value` line, using `empty` when the value is blank.
fn field_line(out: &mut String, label: &str, value: &str, empty: &str) {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        out.push_str(&format!("- {label}：{empty}\n"));
    } else {
        out.push_str(&format!("- {label}：{}\n", trimmed.replace('\n', " ")));
    }
}

/// 为展示用途给命令行参数加上必要的 shell 引号 / 转义。
/// Quotes an argument for display in a shell-like command line.
fn shell_display_arg(arg: &str) -> String {
    if arg.is_empty() {
        return "''".to_string();
    }
    let needs_quote = arg.chars().any(|c| {
        c.is_whitespace()
            || matches!(
                c,
                '"' | '\'' | '`' | '$' | '\\' | ';' | '&' | '|' | '<' | '>' | '(' | ')' | '*'
            )
    });
    if needs_quote {
        format!("\"{}\"", arg.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        arg.to_string()
    }
}

/// 把一条 `MemoryRecord` 渲染成八节完整的记忆 Markdown。
/// Renders the complete eight-section memory Markdown for one finished run.
pub fn render_markdown(record: &MemoryRecord) -> String {
    let mut out = String::new();
    let bot_name = record.bot_name.trim();
    let bot_name = if bot_name.is_empty() {
        "机器人"
    } else {
        bot_name
    };

    out.push_str(&format!(
        "# 记忆 · {bot_name} · {}\n\n",
        record.started_at.trim()
    ));
    out.push_str(
        "> IsMe「思维沉淀」自动生成：完整记录本轮任务使用的机器人配置、任务输入、执行结果、思考与工具调用过程以及改动文件。阅读本文件即可复现本轮内容。\n\n",
    );

    out.push_str("## 一、任务概览\n");
    out.push_str(&format!(
        "- 机器人：{bot_name}（{}）\n",
        if record.provider.trim().is_empty() {
            "未知 CLI"
        } else {
            record.provider.trim()
        }
    ));
    field_line(&mut out, "触发方式", &record.trigger, "用户输入");
    field_line(&mut out, "开始时间", &record.started_at, "未知");
    let status_line = match (record.status.trim(), record.detail.trim()) {
        ("", "") => "未知".to_string(),
        (status, "") => status.to_string(),
        ("", detail) => detail.to_string(),
        (status, detail) => format!("{status}（{detail}）"),
    };
    out.push_str(&format!("- 执行状态：{status_line}\n"));
    field_line(&mut out, "耗时", &record.duration, "未知");
    field_line(&mut out, "工作目录", &record.workspace, "默认目录");
    field_line(&mut out, "远程主机", &record.remote, "本机");
    out.push('\n');

    out.push_str("## 二、用户原始输入\n\n");
    code_block(&mut out, "text", &record.user_input);
    out.push('\n');

    out.push_str("## 三、实际发给 CLI 的任务文本\n\n");
    if !record.memory_refs.is_empty() {
        out.push_str(&format!(
            "本轮对话前，用户从思维沉淀勾选并喂给 AI 了 {} 份记忆：\n\n",
            record.memory_refs.len()
        ));
        for rel in &record.memory_refs {
            out.push_str(&format!("- `{}`\n", rel.trim()));
        }
        out.push('\n');
    }
    if record.effective_task.trim() == record.user_input.trim() {
        out.push_str("与用户原始输入一致（本轮没有额外的角色 / 系统提示词 / Skill 前缀）。\n\n");
    } else if record.memory_refs.is_empty() {
        out.push_str(
            "该 CLI 不支持系统提示词参数，角色、系统提示词与 Skill 指令已附加在任务文本前：\n\n",
        );
        code_block(&mut out, "text", &record.effective_task);
        out.push('\n');
    } else {
        out.push_str("实际任务文本与用户原始输入不同（附加了角色 / 系统提示词 / Skill 前缀或喂给 AI 的记忆内容）：\n\n");
        code_block(&mut out, "text", &record.effective_task);
        out.push('\n');
    }

    out.push_str("## 四、机器人配置（复现前提）\n");
    field_line(&mut out, "CLI", &record.provider, "未知 CLI");
    field_line(&mut out, "模型", &record.model, "默认模型");
    field_line(&mut out, "推理强度", &record.thinking, "默认");
    field_line(&mut out, "角色", &record.role, "未设置");
    field_line(&mut out, "系统提示词", &record.system_prompt, "未设置");
    field_line(
        &mut out,
        "权限模式",
        &record.permission_mode,
        "不适用 / 默认",
    );
    field_line(
        &mut out,
        "审批策略",
        &record.approval_policy,
        "不适用 / 默认",
    );
    field_line(&mut out, "工具预设", &record.tools_preset, "默认");
    field_line(&mut out, "允许工具", &record.tools_allow, "无");
    field_line(&mut out, "禁止工具", &record.tools_deny, "无");
    field_line(&mut out, "最大轮数", &record.max_turns, "不限制");
    field_line(&mut out, "额外参数", &record.extra_args, "无");
    field_line(&mut out, "CLI 命令", &record.command, "未知");
    if record.args.is_empty() {
        out.push_str("- CLI 参数：（无）\n");
    } else {
        let rendered = record
            .args
            .iter()
            .map(|arg| shell_display_arg(arg))
            .collect::<Vec<_>>()
            .join(" ");
        out.push_str(&format!("- CLI 参数：`{rendered}`\n"));
    }
    let prompt_transport = if record.prompt_arg {
        "作为最后一个参数传入"
    } else if record.stdin_prompt {
        "写入标准输入（stdin）"
    } else {
        "按该 CLI 的默认方式传入"
    };
    out.push_str(&format!("- 任务文本传入方式：{prompt_transport}\n\n"));

    out.push_str(&format!(
        "### 本轮生效 Skill（{} 个）\n\n",
        record.skills.len()
    ));
    if record.skills.is_empty() {
        out.push_str("本轮未注入任何 Skill。\n\n");
    } else {
        for skill in &record.skills {
            out.push_str(&format!("#### Skill：{}\n\n", skill.name.trim()));
            field_line(&mut out, "说明", &skill.description, "无");
            out.push('\n');
            code_block(&mut out, "text", &skill.content);
            out.push('\n');
        }
    }

    out.push_str("## 五、本轮结果\n\n");
    out.push_str("### 最终答复\n\n");
    code_block(&mut out, "text", &record.result);
    out.push('\n');
    if !record.stderr_tail.trim().is_empty() {
        out.push_str("### 错误输出末尾\n\n");
        code_block(&mut out, "text", &record.stderr_tail);
        out.push('\n');
    }

    out.push_str("## 六、思考与工具调用过程\n\n");
    if record.steps.is_empty() {
        out.push_str("本轮未捕获到思考或工具调用记录。\n\n");
    } else {
        for (index, step) in record.steps.iter().enumerate() {
            let kind = if step.kind.trim().is_empty() {
                "过程"
            } else {
                step.kind.trim()
            };
            let title = step.title.trim();
            let status = step.status.trim();
            let mut heading = format!("### 过程 {} · {}", index + 1, kind);
            if !title.is_empty() && title != kind {
                heading.push_str(&format!("：{title}"));
            }
            if !status.is_empty() {
                heading.push_str(&format!("（{status}）"));
            }
            out.push_str(&heading);
            out.push_str("\n\n");
            if step.text.trim().is_empty() {
                out.push_str("（无文本明细）\n\n");
            } else {
                code_block(&mut out, "text", &step.text);
                out.push('\n');
            }
        }
    }

    out.push_str("## 七、本轮改动文件\n\n");
    if record.changes.is_empty() {
        let note = record.changes_note.trim();
        if note.is_empty() {
            out.push_str("未捕获到本轮改动文件。\n\n");
        } else {
            out.push_str(note);
            out.push_str("\n\n");
        }
    } else {
        out.push_str(&format!(
            "相对于本轮开始时的项目基线，共有 {} 个文件发生改动：\n\n",
            record.changes.len()
        ));
        for change in &record.changes {
            out.push_str(&format!(
                "- `{}` `{}`（+{} -{}）\n",
                change.badge.trim(),
                change.path.trim(),
                change.adds,
                change.dels
            ));
        }
        out.push('\n');
    }

    out.push_str("## 八、复现指引\n\n");
    out.push_str(&format!(
        "1. 准备机器人：在 IsMe 中新建或使用一个「{}」机器人，按上方「机器人配置」填写模型、角色、系统提示词、Skill 与权限/工具选项。\n",
        record.provider.trim()
    ));
    out.push_str(&format!(
        "2. 工作目录：`{}`{}。\n",
        if record.workspace.trim().is_empty() {
            "默认项目目录"
        } else {
            record.workspace.trim()
        },
        if record.remote.trim().is_empty() {
            String::new()
        } else {
            format!("（通过 SSH 主机 `{}` 远程执行）", record.remote.trim())
        }
    ));
    out.push_str(
        "3. 发送任务：把「用户原始输入」发送给该机器人；若「实际发给 CLI 的任务文本」与输入不同，请确保 CLI 收到的文本与它一致（或直接按上方 CLI 命令与参数执行，并按标注的方式传入任务文本）。\n",
    );
    out.push_str(
        "4. 核对结果：对照「本轮结果」「思考与工具调用过程」与「本轮改动文件」检查复现结果是否一致。\n",
    );
    out
}

/// 创建 `<root>/<机器人名称>/<日期 yyyyMMdd>/`（0700）并以 0600、`create_new` 写入 `<机器人名称>_<创建时间>.md`；同秒重名追加 `-2`…`-99`，绝不覆盖。
/// Creates `<root>/<bot>/<date yyyyMMdd>/` (0700) and writes a brand-new `0600` file; appends `-2`…`-99` on clashes so nothing is overwritten.
fn write_memory_file(
    root: &Path,
    label: &str,
    stamp: &str,
    content: &str,
) -> Result<PathBuf, String> {
    let stamp = stamp.trim();
    let stamp = if stamp.is_empty() {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        format!("{secs}")
    } else {
        stamp.to_string()
    };
    let folder_label = folder_name(label);
    let date_label = date_folder(&stamp);
    let folder = root.join(&folder_label).join(&date_label);
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&folder)
        .map_err(|e| format!("创建记忆目录失败：{e}"))?;
    let base = format!("{folder_label}_{stamp}.md");
    for attempt in 1..=99 {
        let name = if attempt == 1 {
            base.clone()
        } else {
            let stem = base.strip_suffix(".md").unwrap_or(&base);
            format!("{stem}-{attempt}.md")
        };
        let path = folder.join(&name);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true).mode(0o600);
        match options.open(&path) {
            Ok(mut file) => {
                file.write_all(content.as_bytes())
                    .map_err(|e| format!("写入记忆文件失败：{e}"))?;
                file.sync_all()
                    .map_err(|e| format!("同步记忆文件失败：{e}"))?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("写入记忆文件失败：{e}")),
        }
    }
    Err("同一创建时间下的记忆文件过多，写入失败".to_string())
}

/// 写入一条记忆记录（`<root>/<机器人名称>/<日期>/<机器人名称>_<创建时间>.md`），永不覆盖已有文件。
/// Writes one memory record under `<root>/<bot>/<date>/<bot>_<created>.md`, never overwriting an existing record.
pub fn write_record(root: &Path, record: &MemoryRecord, stamp: &str) -> Result<PathBuf, String> {
    let markdown = render_markdown(record);
    write_memory_file(root, &record.bot_name, stamp, &markdown)
}

/// 以与 `write_record` 相同的私有、不覆盖规则写入一份合并后的记忆。
/// Writes a merged memory document using the same private, never-overwrite rules as `write_record`.
pub fn write_merged(
    root: &Path,
    folder_label: &str,
    stamp: &str,
    markdown: &str,
) -> Result<PathBuf, String> {
    write_memory_file(root, folder_label, stamp, markdown)
}

/// One folder or memory file shown in the 思维沉淀 browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    /// Path relative to the memory root, `/` separated.
    pub rel: String,
    pub is_dir: bool,
    pub size: u64,
    /// Number of `.md` files in a folder's subtree, counting directly inside or under date folders (0 for files).
    pub count: usize,
}

/// 校验并规范化记忆相对路径，拒绝绝对路径、`..`、隐藏段、反斜杠与控制字符。
/// Validates a memory-relative path, rejecting absolute paths, `..`, hidden segments, backslashes and control characters.
pub fn sanitize_rel(rel: &str) -> Result<String, String> {
    let trimmed = rel.trim().trim_matches('/');
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > 1200 {
        return Err("记忆路径过长".to_string());
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in trimmed.split('/') {
        if part.is_empty() || part == "." || part == ".." || part.starts_with('.') {
            return Err("非法的记忆路径".to_string());
        }
        if part
            .chars()
            .any(|c| c.is_control() || c == '\\' || c == '\0')
        {
            return Err("非法的记忆路径".to_string());
        }
        parts.push(part);
    }
    Ok(parts.join("/"))
}

/// 统计一个记忆文件夹子树里的 `.md` 文件数量（跳过隐藏项与符号链接，最多统计 500 份，递归深度有限）。
/// Counts `.md` files in a memory folder subtree, skipping hidden entries and symlinks, capped at 500 and a bounded depth.
fn count_markdown_files(dir: &Path, depth: usize) -> usize {
    if depth == 0 {
        return 0;
    }
    let mut count = 0usize;
    let Ok(reader) = fs::read_dir(dir) else {
        return 0;
    };
    for item in reader.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let Ok(file_type) = item.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            count += count_markdown_files(&item.path(), depth - 1);
        } else if file_type.is_file() && name.to_ascii_lowercase().ends_with(".md") {
            count += 1;
        }
        if count >= MAX_MEMORY_ENTRIES {
            return MAX_MEMORY_ENTRIES;
        }
    }
    count
}

/// 列出记忆中的某一层：子文件夹在前、`.md` 文件按名称倒序（新记录在前）；根目录缺失时返回空列表。
/// Lists one memory folder level: sub-folders first, then `.md` files newest-name first; a missing root lists as empty.
pub fn list_dir(root: &Path, rel: &str) -> Result<Vec<Entry>, String> {
    let rel = sanitize_rel(rel)?;
    let dir = if rel.is_empty() {
        root.to_path_buf()
    } else {
        root.join(&rel)
    };
    if rel.is_empty() && !dir.exists() {
        return Ok(Vec::new());
    }
    let reader = fs::read_dir(&dir).map_err(|e| format!("读取记忆目录失败：{e}"))?;
    let mut dirs: Vec<Entry> = Vec::new();
    let mut files: Vec<Entry> = Vec::new();
    for item in reader.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let Ok(file_type) = item.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let child_rel = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        if file_type.is_dir() {
            let count = count_markdown_files(&item.path(), 4);
            dirs.push(Entry {
                name,
                rel: child_rel,
                is_dir: true,
                size: 0,
                count,
            });
        } else if file_type.is_file() && name.to_ascii_lowercase().ends_with(".md") {
            let size = item.metadata().map(|meta| meta.len()).unwrap_or(0);
            files.push(Entry {
                name,
                rel: child_rel,
                is_dir: false,
                size,
                count: 0,
            });
        }
    }
    dirs.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
    files.sort_by(|a, b| b.name.cmp(&a.name));
    dirs.extend(files);
    dirs.truncate(MAX_MEMORY_ENTRIES);
    Ok(dirs)
}

/// 读取一份 `.md` 记忆用于预览，上限 512 KiB 并在字符边界截断，返回 `(文本, 是否截断)`。
/// Reads a `.md` memory file for preview, capped at 512 KiB and truncated on a char boundary; returns `(text, truncated)`.
pub fn read_file(root: &Path, rel: &str) -> Result<(String, bool), String> {
    let rel = sanitize_rel(rel)?;
    if rel.is_empty() || !rel.to_ascii_lowercase().ends_with(".md") {
        return Err("只能预览 .md 记忆文件".to_string());
    }
    let path = root.join(&rel);
    let meta = fs::symlink_metadata(&path).map_err(|_| "记忆文件不存在或已被移动".to_string())?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("记忆文件不存在或已被移动".to_string());
    }
    let file = fs::File::open(&path).map_err(|e| format!("打开记忆文件失败：{e}"))?;
    let mut buf = Vec::new();
    let mut reader = file.take(MAX_MEMORY_PREVIEW_BYTES as u64 + 1);
    reader
        .read_to_end(&mut buf)
        .map_err(|e| format!("读取记忆文件失败：{e}"))?;
    let truncated = buf.len() > MAX_MEMORY_PREVIEW_BYTES;
    if truncated {
        buf.truncate(MAX_MEMORY_PREVIEW_BYTES);
        // Never cut a multi-byte UTF-8 character in half.
        let mut end = buf.len();
        let mut back = 0;
        while end > 0 && back < 4 && std::str::from_utf8(&buf[..end]).is_err() {
            end -= 1;
            back += 1;
        }
        buf.truncate(end);
    }
    let text = String::from_utf8_lossy(&buf).into_owned();
    Ok((text, truncated))
}

/// 读取用户勾选的记忆文件并拼成可前置到本轮任务文本的参考块；单份超过 512 KiB 或合计超过 160 KiB 时返回错误。
/// Builds the reference block prepended to a chat turn from the checked memory files; rejects files over 512 KiB or totals over 160 KiB.
pub fn build_chat_memory_block(root: &Path, rels: &[String]) -> Result<String, String> {
    if rels.is_empty() {
        return Ok(String::new());
    }
    let mut loaded: Vec<(&str, String)> = Vec::with_capacity(rels.len());
    let mut total = 0usize;
    for rel in rels {
        let rel = rel.trim();
        let name = rel.rsplit('/').next().unwrap_or(rel);
        match read_file(root, rel) {
            Ok((_, true)) => {
                return Err(format!(
                    "记忆「{name}」超过 512 KB，无法完整喂给 AI；请改选较小的记忆文件。"
                ));
            }
            Ok((text, false)) => {
                total += text.len();
                if total > MAX_CHAT_MEMORY_BYTES {
                    let total_kb = total.div_ceil(1024);
                    let limit_kb = MAX_CHAT_MEMORY_BYTES / 1024;
                    return Err(format!(
                        "所选记忆内容合计约 {total_kb} KB，超过单次喂给 AI 的上限 {limit_kb} KB；请减少选择数量。"
                    ));
                }
                loaded.push((rel, text));
            }
            Err(err) => return Err(format!("读取记忆「{name}」失败：{err}")),
        }
    }
    let mut out = String::new();
    out.push_str(&format!(
        "## 思维沉淀参考（用户选择喂给 AI 的 {} 份记忆）\n\n",
        loaded.len()
    ));
    out.push_str(
        "以下是用户在对话前从「思维沉淀」勾选、允许喂给你的历史记忆，仅作为本轮任务的参考上下文；与本轮任务无关的内容可以忽略。\n\n",
    );
    for (index, (rel, text)) in loaded.iter().enumerate() {
        out.push_str(&format!("### 记忆 {}：{}\n\n", index + 1, rel));
        let trimmed = text.trim();
        let marker = fence_for(trimmed);
        out.push_str(&format!("{marker}markdown\n"));
        if trimmed.is_empty() {
            out.push_str("（空）\n");
        } else {
            out.push_str(trimmed.trim_end());
            out.push('\n');
        }
        out.push_str(&marker);
        out.push_str("\n\n");
    }
    Ok(out.trim_end().to_string())
}

/// 估算勾选记忆文件在精简/全量模式下注入的字节数，只做 stat 不读全文。
/// Estimates injected bytes for checked memory files without reading full contents.
pub fn estimate_chat_memory_bytes(root: &Path, rels: &[String], lean: bool) -> usize {
    let cap = if lean {
        crate::budget::MEMORY_EXCERPT_CHARS * 3
    } else {
        MAX_CHAT_MEMORY_BYTES
    };
    let mut total = 0usize;
    for rel in rels {
        let rel = rel.trim();
        if rel.is_empty() {
            continue;
        }
        if let Ok(meta) = std::fs::metadata(root.join(rel))
            && meta.is_file()
        {
            total = total.saturating_add((meta.len() as usize).min(cap));
        }
    }
    total.min(MAX_CHAT_MEMORY_BYTES)
}

/// 精简上下文模式下构建记忆摘要块：每份只取前若干字符并附绝对路径，供 CLI 按需读取全文。
/// Builds a lean memory excerpt block with file paths so the CLI can read full files on demand.
pub fn build_chat_memory_excerpt_block(
    root: &Path,
    rels: &[String],
    max_chars: usize,
) -> Result<String, String> {
    if rels.is_empty() {
        return Ok(String::new());
    }
    let mut loaded: Vec<(String, String, String)> = Vec::with_capacity(rels.len());
    for rel in rels {
        let rel = rel.trim();
        let name = rel.rsplit('/').next().unwrap_or(rel);
        match read_file(root, rel) {
            Ok((_, true)) => {
                return Err(format!(
                    "记忆「{name}」超过 512 KB，无法完整参与摘要；请改选较小的记忆文件。"
                ));
            }
            Ok((text, false)) => {
                let excerpt = excerpt_head(&text, max_chars);
                let abs = root.join(rel).to_string_lossy().into_owned();
                loaded.push((rel.to_string(), excerpt, abs));
            }
            Err(err) => return Err(format!("读取记忆「{name}」失败：{err}")),
        }
    }
    let mut out = String::new();
    out.push_str(&format!(
        "## 思维沉淀参考（{} 份记忆摘要，按需读取全文）\n\n",
        loaded.len()
    ));
    out.push_str("以下是用户勾选的历史记忆摘要；仅在本轮任务确实需要细节时，按给出的绝对路径自行读取完整文件。\n\n");
    for (index, (rel, excerpt, abs)) in loaded.iter().enumerate() {
        out.push_str(&format!("### 记忆 {}：{}\n\n", index + 1, rel));
        out.push_str(excerpt);
        out.push_str(&format!("\n\n完整文件：{}\n\n", abs));
    }
    Ok(out.trim_end().to_string())
}

fn excerpt_head(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    for line in text.lines() {
        let line_chars = line.chars().count();
        if count + line_chars > max_chars {
            let remain = max_chars.saturating_sub(count);
            if remain > 0 {
                let clipped: String = line.chars().take(remain).collect();
                out.push_str(&clipped);
                out.push_str("…\n");
            }
            break;
        }
        out.push_str(line);
        out.push('\n');
        count += line_chars + 1;
    }
    if out.is_empty() && !text.is_empty() {
        let clipped: String = text.chars().take(max_chars).collect();
        out.push_str(&clipped);
        out.push('…');
    }
    out.trim_end().to_string()
}

/// 删除一份 `.md` 记忆文件，拒绝路径穿越、非 Markdown、目录与符号链接。
/// Deletes one plain `.md` memory file, rejecting traversal paths, non-markdown files, folders and symlinks.
pub fn remove_file(root: &Path, rel: &str) -> Result<(), String> {
    let rel = sanitize_rel(rel)?;
    if rel.is_empty() || !rel.to_ascii_lowercase().ends_with(".md") {
        return Err("只能删除 .md 记忆文件".to_string());
    }
    let path = root.join(&rel);
    let meta = fs::symlink_metadata(&path).map_err(|_| "记忆文件不存在或已被移动".to_string())?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("只能删除 .md 记忆文件".to_string());
    }
    fs::remove_file(&path).map_err(|e| format!("删除记忆文件失败：{e}"))
}

/// 删除思维沉淀根目录下的任意普通文件（不限于 `.md`，用于展示自我候选列表的逐条删除）。
/// Deletes any regular file under the memory root (not limited to `.md`, for per-row deletion in the boss candidate list).
pub fn remove_path(root: &Path, rel: &str) -> Result<(), String> {
    let rel = sanitize_rel(rel)?;
    if rel.is_empty() {
        return Err("文件路径不能为空".to_string());
    }
    let path = root.join(&rel);
    let meta = fs::symlink_metadata(&path).map_err(|_| "文件不存在或已被移动".to_string())?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("只能删除思维沉淀中的普通文件".to_string());
    }
    fs::remove_file(&path).map_err(|e| format!("删除思维沉淀文件失败：{e}"))
}

/// 判断思维沉淀中的某个文件夹是否为空（跳过符号链接，内容任意一项即视为非空）。
/// Checks whether a folder under the memory root is empty (symlinks rejected, any entry counts as non-empty).
pub fn dir_is_empty(root: &Path, rel: &str) -> Result<bool, String> {
    let rel = sanitize_rel(rel)?;
    if rel.is_empty() {
        return Err("不能删除思维沉淀根目录".to_string());
    }
    let path = root.join(&rel);
    let meta = fs::symlink_metadata(&path).map_err(|_| "文件夹不存在或已被移动".to_string())?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err("只能删除思维沉淀中的空文件夹".to_string());
    }
    let mut reader = fs::read_dir(&path).map_err(|e| format!("读取思维沉淀文件夹失败：{e}"))?;
    Ok(reader.next().is_none())
}

/// 删除思维沉淀中的一个空文件夹；非空文件夹、符号链接、普通文件与根目录都会被拒绝。
/// Deletes one empty folder under the memory root; non-empty folders, symlinks, files and the root are rejected.
pub fn remove_empty_dir(root: &Path, rel: &str) -> Result<(), String> {
    let rel = sanitize_rel(rel)?;
    if rel.is_empty() {
        return Err("不能删除思维沉淀根目录".to_string());
    }
    let path = root.join(&rel);
    let meta = fs::symlink_metadata(&path).map_err(|_| "文件夹不存在或已被移动".to_string())?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err("只能删除思维沉淀中的空文件夹".to_string());
    }
    let mut reader = fs::read_dir(&path).map_err(|e| format!("读取思维沉淀文件夹失败：{e}"))?;
    if reader.next().is_some() {
        return Err("只能删除空文件夹，请先删除其中的文件".to_string());
    }
    fs::remove_dir(&path).map_err(|e| format!("删除思维沉淀文件夹失败：{e}"))
}

/// 删除文件或空文件夹后，自下而上清理变空的父文件夹（不会删除 `root` 本身），返回被清理的相对路径。
/// After deleting a file or empty folder, removes now-empty parent folders bottom-up (never `root` itself), returning their relative paths.
pub fn prune_empty_dirs(root: &Path, rel: &str) -> Vec<String> {
    let Ok(clean) = sanitize_rel(rel) else {
        return Vec::new();
    };
    let mut removed = Vec::new();
    let mut current = clean.as_str();
    while let Some((parent, _)) = current.rsplit_once('/') {
        if parent.is_empty() {
            break;
        }
        let path = root.join(parent);
        let Ok(meta) = fs::symlink_metadata(&path) else {
            break;
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            break;
        }
        let Ok(mut reader) = fs::read_dir(&path) else {
            break;
        };
        if reader.next().is_some() {
            break;
        }
        if fs::remove_dir(&path).is_err() {
            break;
        }
        removed.push(parent.to_string());
        current = parent;
    }
    removed
}

/// How several selected memory files are merged by the folder's bot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeMode {
    /// Keeps every fact and detail; only de-duplicates headings and structure.
    Lossless,
    /// Condenses the memories into the essentials needed to reproduce the work.
    Compact,
}

impl MergeMode {
    /// 返回该合并方式的中文显示名称。
    /// The Chinese display name of this merge mode.
    pub fn label(self) -> &'static str {
        match self {
            MergeMode::Lossless => "无损合并",
            MergeMode::Compact => "压缩合并",
        }
    }

    /// 返回该合并方式的单行说明文案。
    /// The one-line explanation shown for this merge mode.
    pub fn note(self) -> &'static str {
        match self {
            MergeMode::Lossless => "完整保留全部细节",
            MergeMode::Compact => "提炼要点、压缩篇幅",
        }
    }

    /// 返回发给合并机器人的方式指令片段。
    /// The instruction fragment sent to the merging bot for this mode.
    fn instruction(self) -> &'static str {
        match self {
            MergeMode::Lossless => {
                "无损合并：完整保留每份记忆的全部信息与细节——任务目标、用户输入、实际任务文本、机器人配置（CLI、模型、角色、系统提示词、Skill、权限与参数）、结果与报错、思考与工具调用过程、改动文件路径与行数、复现步骤。不得省略、概括或改写任何路径、命令、参数、数字、代码与报错文本；可以做的只有去掉重复的章节标题、按时间先后重新编排并统一标题层级。"
            }
            MergeMode::Compact => {
                "压缩合并：提炼出一份精简但仍可复现的记忆——保留每份记忆的任务目标、关键决策与原因、实际执行的命令与参数、最终结果、改动文件、未解决的问题与失败原因；删除重复内容、冗长的思考与过程细节、无关输出。整体篇幅尽量压缩到原始内容的三分之一以内；路径、命令、代码与报错保持原文。"
            }
        }
    }
}

/// 构造多份记忆的合并提示词（按从早到晚排列来源），总输入超过 160 KiB 时返回错误。
/// Builds the prompt for merging several memories ordered oldest first; rejects inputs over the 160 KiB budget.
pub fn build_merge_prompt(
    bot_name: &str,
    mode: MergeMode,
    sources: &[(String, String)],
) -> Result<String, String> {
    build_merge_prompt_with_custom(bot_name, mode, sources, "")
}

/// 构造带自定义提示词的合并提示词：自定义提示词非空时替代内置合并方式说明，为空时保持内置说明。
/// Builds the merge prompt with a custom prompt: non-empty custom text replaces the built-in mode instruction.
pub fn build_merge_prompt_with_custom(
    bot_name: &str,
    mode: MergeMode,
    sources: &[(String, String)],
    custom_prompt: &str,
) -> Result<String, String> {
    let bot_name = bot_name.trim();
    let bot_name = if bot_name.is_empty() {
        "机器人"
    } else {
        bot_name
    };
    let total: usize = sources.iter().map(|(_, text)| text.len()).sum();
    if total > MAX_MERGE_INPUT_BYTES {
        let total_kb = total.div_ceil(1024);
        let limit_kb = MAX_MERGE_INPUT_BYTES / 1024;
        return Err(format!(
            "所选记忆内容合计约 {total_kb} KB，超过单次合并上限 {limit_kb} KB；请减少选择数量后分批合并。"
        ));
    }
    let mut out = String::new();
    out.push_str(&format!(
        "你是机器人「{bot_name}」的工程记忆整理助手。下面是归属于该机器人的 {} 份记忆文件，请把它们合并为一份 Markdown 记忆文档。\n\n",
        sources.len()
    ));
    let custom = custom_prompt.trim();
    if custom.is_empty() {
        out.push_str(&format!("合并方式：{}\n\n", mode.instruction()));
    } else {
        out.push_str(&format!("合并方式：{}\n\n", mode.label()));
        out.push_str(&format!("自定义合并要求（用户提示词）：\n{custom}\n\n"));
    }
    out.push_str("通用要求：\n");
    out.push_str("1. 只输出合并后的 Markdown 正文，不要任何开场白、解释或确认语。\n");
    out.push_str("2. 不要用代码围栏包裹整篇结果，也不要写一级标题（不要以 “# ” 开头），从二级标题 “## ” 开始组织。\n");
    out.push_str("3. 只使用原始记忆里已有的信息，不要编造；每份记忆的来源与时间要能对应上。\n");
    out.push_str("4. 按时间从早到晚组织各份记忆的内容。\n\n");
    for (index, (name, text)) in sources.iter().enumerate() {
        out.push_str(&format!("## 原始记忆 {}：{}\n\n", index + 1, name.trim()));
        let trimmed = text.trim();
        let marker = fence_for(trimmed);
        out.push_str(&format!("{marker}markdown\n"));
        if trimmed.is_empty() {
            out.push_str("（空）\n");
        } else {
            out.push_str(trimmed.trim_end());
            out.push('\n');
        }
        out.push_str(&marker);
        out.push_str("\n\n");
    }
    Ok(out)
}

/// 去掉包住整段回复的外层 Markdown 代码围栏。
/// Strips a wrapping Markdown code fence around a bot's whole answer.
pub fn strip_wrapping_fence(text: &str) -> String {
    let trimmed = text.trim();
    let lines: Vec<&str> = trimmed.lines().collect();
    if lines.len() >= 2 {
        let first = lines[0].trim();
        let last = lines[lines.len() - 1].trim();
        let open_len = first.chars().take_while(|c| *c == '`').count();
        if open_len >= 3 {
            let info = &first[open_len..];
            let info_ok = info
                .trim()
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            let close_len = last.chars().take_while(|c| *c == '`').count();
            let close_ok = close_len >= open_len && last[close_len..].trim().is_empty();
            if info_ok && close_ok {
                return lines[1..lines.len() - 1].join("\n").trim().to_string();
            }
        }
    }
    trimmed.to_string()
}

/// 渲染合并记忆文档：标题、合并说明与机器人正文。
/// Renders a merged memory document: title, merge notes and the bot's body.
pub fn render_merge_document(
    bot_name: &str,
    mode: MergeMode,
    source_names: &[String],
    body: &str,
    created_at: &str,
) -> String {
    let bot_name = bot_name.trim();
    let bot_name = if bot_name.is_empty() {
        "机器人"
    } else {
        bot_name
    };
    let created_at = created_at.trim();
    let mut out = String::new();
    out.push_str(&format!("# 记忆 · {bot_name} · {created_at}\n\n"));
    out.push_str(&format!(
        "> IsMe「思维沉淀」合并生成：由机器人「{bot_name}」以「{}」方式合并 {} 份记忆，阅读本文件即可复现其中内容。\n\n",
        mode.label(),
        source_names.len()
    ));
    out.push_str("## 合并说明\n");
    out.push_str(&format!(
        "- 合并方式：{}（{}）\n",
        mode.label(),
        mode.note()
    ));
    out.push_str(&format!("- 合并时间：{created_at}\n"));
    out.push_str(&format!(
        "- 来源记忆（{} 份，按时间从早到晚）：\n",
        source_names.len()
    ));
    for name in source_names {
        out.push_str(&format!("  - `{}`\n", name.trim()));
    }
    out.push_str("\n---\n\n");
    let body = body.trim();
    if body.is_empty() {
        out.push_str("（机器人返回了空内容）\n");
    } else {
        out.push_str(body);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 为单元测试创建一个唯一的临时根目录。
    /// Creates a unique temporary root directory for a memory test.
    fn temp_root(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!(
            "isme-memory-test-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    /// 为单元测试构造一份字段齐全的样例记忆记录。
    /// Builds a fully populated sample record for the memory unit tests.
    fn sample_record() -> MemoryRecord {
        MemoryRecord {
            bot_name: "研发助手".to_string(),
            provider: "Pi".to_string(),
            model: "sonnet".to_string(),
            role: "资深 Rust 工程师".to_string(),
            system_prompt: "只报严重问题".to_string(),
            workspace: "/tmp/project".to_string(),
            command: "pi".to_string(),
            args: vec![
                "--no-session".to_string(),
                "--model".to_string(),
                "sonnet".to_string(),
            ],
            prompt_arg: true,
            trigger: "用户输入".to_string(),
            status: "完成".to_string(),
            detail: "完成 · 3.2s".to_string(),
            duration: "3.2s".to_string(),
            started_at: "2026-12-25 15:05:12".to_string(),
            user_input: "修复登录崩溃".to_string(),
            effective_task: "修复登录崩溃".to_string(),
            skills: vec![MemorySkill {
                name: "代码审查".to_string(),
                description: "检查严重缺陷".to_string(),
                content: "只输出严重问题".to_string(),
            }],
            result: "已修复并补充测试".to_string(),
            steps: vec![MemoryStep {
                kind: "工具".to_string(),
                title: "Bash".to_string(),
                text: "cargo test".to_string(),
                status: "完成".to_string(),
            }],
            changes: vec![MemoryChange {
                badge: "M".to_string(),
                path: "src/login.rs".to_string(),
                adds: 12,
                dels: 3,
            }],
            ..Default::default()
        }
    }

    /// 验证 `folder_name` 保留普通名称、清洗非法字符并为空名回退。
    /// Checks that `folder_name` keeps ordinary names, sanitises unsafe characters and falls back for empty names.
    #[test]
    fn folder_name_sanitizes_and_falls_back() {
        assert_eq!(folder_name("研发助手"), "研发助手");
        assert_eq!(folder_name("  研发/助手:A  "), "研发_助手_A");
        assert_eq!(folder_name(".."), "机器人");
        assert_eq!(folder_name("   "), "机器人");
        let long = "长".repeat(MAX_MEMORY_NAME_CHARS + 10);
        assert_eq!(folder_name(&long).chars().count(), MAX_MEMORY_NAME_CHARS);
        assert_eq!(
            record_file_name("研发助手", "2026-12-25_15-05-12"),
            "研发助手_2026-12-25_15-05-12.md"
        );
    }

    /// 验证时间戳格式化为文件用与展示用两种形式，并派生出 yyyyMMdd 日期文件夹。
    /// Checks that timestamps format into both the file-safe and display forms and derive a yyyyMMdd date folder.
    #[test]
    fn stamps_format_file_and_display_time() {
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        tm.tm_year = 126;
        tm.tm_mon = 11;
        tm.tm_mday = 25;
        tm.tm_hour = 15;
        tm.tm_min = 5;
        tm.tm_sec = 12;
        let (stamp, display) = stamps_from_tm(&tm);
        assert_eq!(stamp, "2026-12-25_15-05-12");
        assert_eq!(display, "2026-12-25 15:05:12");
        assert_eq!(date_folder(&stamp), "20261225");
        assert_eq!(date_folder("2026-01-02"), "20260102");
        assert_eq!(date_folder("not-a-stamp"), "未知日期");
        assert_eq!(date_folder(""), "未知日期");
    }

    /// 验证渲染出的 Markdown 包含复现所需的全部上下文。
    /// Checks that the rendered Markdown contains every context needed for reproduction.
    #[test]
    fn render_markdown_contains_full_context() {
        let mut record = sample_record();
        record.result = "包含 ``` 围栏的输出".to_string();
        record.memory_refs = vec!["研发助手/20261225/研发助手_2026-12-25_15-05-12.md".to_string()];
        let text = render_markdown(&record);
        assert!(text.starts_with("# 记忆 · 研发助手 · 2026-12-25 15:05:12"));
        assert!(text.contains("## 二、用户原始输入"));
        assert!(text.contains("修复登录崩溃"));
        assert!(text.contains("资深 Rust 工程师"));
        assert!(text.contains("只报严重问题"));
        assert!(text.contains("代码审查"));
        assert!(text.contains("只输出严重问题"));
        assert!(text.contains("包含 ``` 围栏的输出"));
        assert!(text.contains("- `M` `src/login.rs`（+12 -3）"));
        assert!(text.contains("## 八、复现指引"));
        assert!(text.contains("喂给 AI 了 1 份记忆"));
        assert!(text.contains("`研发助手/20261225/研发助手_2026-12-25_15-05-12.md`"));
        // Longer fence keeps embedded triple backticks intact.
        assert!(text.contains("````text\n包含 ``` 围栏的输出\n````"));
    }

    /// 验证写入采用 0700 / 0600 私有权限且同秒重名以 `-2.md` 避让。
    /// Checks that records are written with 0700 / 0600 permissions and same-second clashes land on `-2.md`.
    #[test]
    fn write_record_creates_private_files_and_avoids_clash() {
        let root = temp_root("write");
        let record = sample_record();
        let first = write_record(&root, &record, "2026-12-25_15-05-12").unwrap();
        let second = write_record(&root, &record, "2026-12-25_15-05-12").unwrap();
        assert_eq!(
            first,
            root.join("研发助手")
                .join("20261225")
                .join("研发助手_2026-12-25_15-05-12.md")
        );
        assert_eq!(
            second,
            root.join("研发助手")
                .join("20261225")
                .join("研发助手_2026-12-25_15-05-12-2.md")
        );
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(root.join("研发助手"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o700
            );
            assert_eq!(
                fs::metadata(root.join("研发助手").join("20261225"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o700
            );
            assert_eq!(
                fs::metadata(&first).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let text = fs::read_to_string(&first).unwrap();
        assert!(text.contains("修复登录崩溃"));
        assert!(text.contains("已修复并补充测试"));
        let _ = fs::remove_dir_all(&root);
    }

    /// 验证按「机器人 / 日期 / 文件」浏览、拒绝路径穿越与非 `.md` 文件并截断大文件。
    /// Checks browsing by bot/date/file, traversal rejection, non-`.md` rejection and oversized-file truncation.
    #[test]
    fn list_dir_and_read_file_enforce_safety() {
        let root = temp_root("browse");
        let folder = root.join("研发助手");
        let today = folder.join("20261225");
        fs::create_dir_all(&today).unwrap();
        fs::create_dir_all(folder.join("20261224")).unwrap();
        fs::create_dir_all(folder.join("子目录")).unwrap();
        fs::write(
            today.join("研发助手_2026-12-25_15-05-12.md"),
            "# 记忆\n内容",
        )
        .unwrap();
        fs::write(
            folder
                .join("20261224")
                .join("研发助手_2026-12-24_10-00-00.md"),
            "# 旧记忆",
        )
        .unwrap();
        fs::write(today.join("notes.txt"), "ignore").unwrap();
        fs::write(today.join(".hidden.md"), "ignore").unwrap();
        fs::write(folder.join("子目录").join("子.md"), "# 子").unwrap();
        fs::write(folder.join("研发助手_旧版.md"), "# 旧版").unwrap();

        let root_entries = list_dir(&root, "").unwrap();
        assert_eq!(root_entries.len(), 1);
        assert!(root_entries[0].is_dir);
        assert_eq!(root_entries[0].name, "研发助手");
        assert_eq!(root_entries[0].count, 4);

        let entries = list_dir(&root, "研发助手").unwrap();
        let dir_names: Vec<_> = entries
            .iter()
            .filter(|entry| entry.is_dir)
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(dir_names, vec!["20261224", "20261225", "子目录"]);
        let file_names: Vec<_> = entries
            .iter()
            .filter(|entry| !entry.is_dir)
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(file_names, vec!["研发助手_旧版.md"]);
        assert_eq!(
            entries
                .iter()
                .find(|entry| entry.name == "20261225")
                .map(|entry| entry.count),
            Some(1)
        );

        let date_entries = list_dir(&root, "研发助手/20261225").unwrap();
        assert_eq!(date_entries.len(), 1);
        assert_eq!(date_entries[0].name, "研发助手_2026-12-25_15-05-12.md");
        assert_eq!(
            date_entries[0].rel,
            "研发助手/20261225/研发助手_2026-12-25_15-05-12.md"
        );

        assert!(list_dir(&root, "../evil").is_err());
        assert!(sanitize_rel("研发助手/../..").is_err());
        assert!(read_file(&root, "../evil.md").is_err());
        assert!(read_file(&root, "研发助手/20261225/notes.txt").is_err());
        let (text, truncated) =
            read_file(&root, "研发助手/20261225/研发助手_2026-12-25_15-05-12.md").unwrap();
        assert_eq!(text, "# 记忆\n内容");
        assert!(!truncated);

        let big = "字".repeat(MAX_MEMORY_PREVIEW_BYTES);
        fs::write(today.join("大文件.md"), &big).unwrap();
        let (shown, truncated) = read_file(&root, "研发助手/20261225/大文件.md").unwrap();
        assert!(truncated);
        assert!(shown.chars().count() <= MAX_MEMORY_PREVIEW_BYTES / 3);

        let _ = fs::remove_dir_all(&root);
    }

    /// 验证两种合并方式的提示词、来源围栏与 160 KiB 上限。
    /// Checks the merge prompt for both modes, the source fences and the 160 KiB budget.
    #[test]
    fn merge_prompt_carries_mode_sources_and_budget() {
        assert_eq!(MergeMode::Lossless.label(), "无损合并");
        assert_eq!(MergeMode::Compact.label(), "压缩合并");
        let sources = vec![
            (
                "研发助手_2026-12-25_15-05-12.md".to_string(),
                "# 记忆\n第一轮内容 ``` 代码".to_string(),
            ),
            (
                "研发助手_2026-12-25_16-00-00.md".to_string(),
                "第二轮内容".to_string(),
            ),
        ];
        let lossless = build_merge_prompt("研发助手", MergeMode::Lossless, &sources).unwrap();
        let compact = build_merge_prompt("研发助手", MergeMode::Compact, &sources).unwrap();
        assert!(lossless.contains("无损合并"));
        assert!(lossless.contains("完整保留"));
        assert!(compact.contains("压缩合并"));
        assert!(compact.contains("三分之一"));
        assert_ne!(lossless, compact);
        for prompt in [&lossless, &compact] {
            assert!(prompt.contains("研发助手"));
            assert!(prompt.contains("研发助手_2026-12-25_15-05-12.md"));
            assert!(prompt.contains("研发助手_2026-12-25_16-00-00.md"));
            assert!(prompt.contains("第二轮内容"));
            assert!(prompt.contains("第一轮内容 ``` 代码"));
            // Embedded triple backticks force a longer fence.
            assert!(prompt.contains("````markdown\n"));
            assert!(prompt.contains("2 份记忆"));
        }

        let huge = vec![("big.md".to_string(), "x".repeat(MAX_MERGE_INPUT_BYTES + 1))];
        let err = build_merge_prompt("研发助手", MergeMode::Lossless, &huge).unwrap_err();
        assert!(err.contains("超过单次合并上限"));
    }

    /// 验证合并文档头部、外层围栏剥离、0600 权限与同秒不覆盖。
    /// Checks the merged document header, wrapping-fence stripping, 0600 permissions and clash-safe writes.
    #[test]
    fn merge_document_and_write_merged_are_private_and_unique() {
        assert_eq!(
            strip_wrapping_fence("```markdown\n## 内容\n正文\n```"),
            "## 内容\n正文"
        );
        assert_eq!(strip_wrapping_fence("  ## 直接正文  "), "## 直接正文");
        let names = vec![
            "研发助手_2026-12-25_15-05-12.md".to_string(),
            "研发助手_2026-12-25_16-00-00.md".to_string(),
        ];
        let doc = render_merge_document(
            "研发助手",
            MergeMode::Compact,
            &names,
            "## 合并后正文\n第一轮与第二轮",
            "2026-12-25 16:10:00",
        );
        assert!(doc.starts_with("# 记忆 · 研发助手 · 2026-12-25 16:10:00"));
        assert!(doc.contains("压缩合并"));
        assert!(doc.contains("研发助手_2026-12-25_15-05-12.md"));
        assert!(doc.contains("研发助手_2026-12-25_16-00-00.md"));
        assert!(doc.contains("## 合并后正文"));

        let root = temp_root("merge");
        let first = write_merged(&root, "研发助手", "2026-12-25_16-10-00", &doc).unwrap();
        let second = write_merged(&root, "研发助手", "2026-12-25_16-10-00", &doc).unwrap();
        assert_eq!(
            first,
            root.join("研发助手")
                .join("20261225")
                .join("研发助手_2026-12-25_16-10-00.md")
        );
        assert_eq!(
            second,
            root.join("研发助手")
                .join("20261225")
                .join("研发助手_2026-12-25_16-10-00-2.md")
        );
        assert_eq!(fs::read_to_string(&first).unwrap(), doc);
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&first).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let _ = fs::remove_dir_all(&root);
    }

    /// 验证删除只接受普通 `.md` 文件（含日期子目录内的文件，拒绝目录、穿越与非 Markdown）。
    /// Checks that deletion only removes plain `.md` files (including inside date folder), rejecting folders, traversal and other files.
    #[test]
    fn remove_file_only_deletes_plain_markdown() {
        let root = temp_root("remove");
        let folder = root.join("研发助手");
        let today = folder.join("20261225");
        fs::create_dir_all(today.join("子目录")).unwrap();
        fs::write(today.join("a.md"), "# A").unwrap();
        fs::write(today.join("notes.txt"), "keep").unwrap();
        assert!(remove_file(&root, "研发助手/20261225/a.md").is_ok());
        assert!(!today.join("a.md").exists());
        assert!(remove_file(&root, "研发助手/20261225/a.md").is_err());
        assert!(remove_file(&root, "研发助手/20261225/notes.txt").is_err());
        assert!(remove_file(&root, "../evil.md").is_err());
        assert!(remove_file(&root, "研发助手/20261225/子目录").is_err());
        assert!(today.join("notes.txt").exists());
        let _ = fs::remove_dir_all(&root);
    }

    /// 校验空文件夹删除与空目录清理：只删空文件夹，拒绝非空、文件、根目录与穿越路径，并自下而上清理空父目录。
    /// Verifies empty-folder deletion and pruning: only empty folders go, non-empty/files/root/traversal are rejected, and empty parents are pruned bottom-up.
    #[test]
    fn remove_empty_dir_only_deletes_empty_folders() {
        let root = temp_root("rmdir");
        let bot = root.join("研发助手");
        let day = bot.join("20261225");
        fs::create_dir_all(&day).unwrap();
        assert!(dir_is_empty(&root, "研发助手/20261225").unwrap());
        assert!(remove_empty_dir(&root, "研发助手/20261225").is_ok());
        assert!(!day.exists());
        assert!(remove_empty_dir(&root, "").is_err());
        assert!(remove_empty_dir(&root, "../evil").is_err());
        fs::write(bot.join("a.md"), "# A").unwrap();
        assert!(!dir_is_empty(&root, "研发助手").unwrap());
        assert!(remove_empty_dir(&root, "研发助手").is_err());
        assert!(remove_empty_dir(&root, "研发助手/a.md").is_err());
        // A non-empty folder must survive pruning.
        assert!(prune_empty_dirs(&root, "研发助手/a.md").is_empty());
        assert!(root.join("研发助手").is_dir());
        let deep = bot.join("20261226");
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("b.md"), "# B").unwrap();
        assert!(remove_path(&root, "研发助手/a.md").is_ok());
        assert!(prune_empty_dirs(&root, "研发助手/a.md").is_empty());
        assert!(root.join("研发助手").is_dir());
        assert!(remove_path(&root, "研发助手/20261226/b.md").is_ok());
        let pruned = prune_empty_dirs(&root, "研发助手/20261226/b.md");
        assert_eq!(
            pruned,
            vec!["研发助手/20261226".to_string(), "研发助手".to_string()]
        );
        assert!(!bot.exists());
        let _ = fs::remove_dir_all(&root);
    }

    /// 验证对话喂给 AI 的记忆块按勾选顺序包含文件路径与全文，并拒绝缺失文件、超大文件与超过 160 KiB 的合计。
    /// Checks the chat memory block includes selected paths and full text in order, rejecting missing files, oversized files and totals over 160 KiB.
    #[test]
    fn chat_memory_block_feeds_selected_files_safely() {
        let root = temp_root("chat");
        let folder = root.join("研发助手").join("20261225");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("a.md"), "# 第一份\n正文 A").unwrap();
        fs::write(folder.join("b.md"), "# 第二份 ``` 围栏\n正文 B").unwrap();
        let rels = vec![
            "研发助手/20261225/a.md".to_string(),
            "研发助手/20261225/b.md".to_string(),
        ];
        let block = build_chat_memory_block(&root, &rels).unwrap();
        assert!(block.starts_with("## 思维沉淀参考（用户选择喂给 AI 的 2 份记忆）"));
        assert!(block.contains("### 记忆 1：研发助手/20261225/a.md"));
        assert!(block.contains("正文 A"));
        assert!(block.contains("### 记忆 2：研发助手/20261225/b.md"));
        assert!(block.contains("正文 B"));
        assert!(block.find("正文 A").unwrap() < block.find("正文 B").unwrap());
        // Embedded triple backticks force a longer fence.
        assert!(block.contains("````markdown\n"));
        assert_eq!(build_chat_memory_block(&root, &[]).unwrap(), "");

        let missing = build_chat_memory_block(&root, &["研发助手/20261225/missing.md".to_string()]);
        assert!(missing.is_err());
        assert!(build_chat_memory_block(&root, &["../evil.md".to_string()]).is_err());

        fs::write(
            folder.join("huge.md"),
            "x".repeat(MAX_CHAT_MEMORY_BYTES + 1),
        )
        .unwrap();
        let huge = build_chat_memory_block(&root, &["研发助手/20261225/huge.md".to_string()]);
        assert!(huge.unwrap_err().contains("超过单次喂给 AI 的上限"));
        let _ = fs::remove_dir_all(&root);
    }

    /// 校验自定义合并提示词会替代内置合并方式说明，空提示词保持内置说明。
    /// Verifies a custom merge prompt replaces the built-in mode instruction while an empty one keeps it.
    #[test]
    fn merge_prompt_uses_custom_prompt() {
        let sources = vec![("a.md".to_string(), "# 记忆 A\n内容".to_string())];
        let default = build_merge_prompt("研发助手", MergeMode::Lossless, &sources).unwrap();
        assert!(default.contains("无损合并：完整保留每份记忆的全部信息与细节"));
        let custom = build_merge_prompt_with_custom(
            "研发助手",
            MergeMode::Compact,
            &sources,
            "  只保留结论与风险  ",
        )
        .unwrap();
        assert!(custom.contains("自定义合并要求（用户提示词）：\n只保留结论与风险"));
        assert!(!custom.contains("压缩合并：提炼出一份精简但仍可复现的记忆"));
    }
}
