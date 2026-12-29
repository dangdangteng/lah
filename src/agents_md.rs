//! 机器人生命周期结束前的项目 `AGENTS.md` 精炼。
//! Read-only project snapshot + AI prompt + validated write (with backup) for
//! creating or compressing `AGENTS.md` before a bot is retired.

use std::fs;
use std::path::{Path, PathBuf};

/// 项目级 AI 协作说明文件名。
/// Project-level AI instruction file name.
pub const AGENTS_FILE: &str = "AGENTS.md";
/// 生成的 `AGENTS.md` 最大字节数，避免把臃肿文档写回项目。
/// Maximum size of the generated `AGENTS.md`.
pub const MAX_AGENTS_BYTES: usize = 64 * 1024;
/// 注入提示词的项目快照上限。
/// Maximum size of the project snapshot embedded in the prompt.
pub const MAX_SNAPSHOT_BYTES: usize = 64 * 1024;
const MAX_SNAPSHOT_FILES: usize = 16;
const MAX_TREE_ENTRIES: usize = 120;
const MAX_MANIFEST_BYTES: usize = 10 * 1024;
const MAX_SNAPSHOT_DEPTH: usize = 3;

const IGNORED_DIRS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "node_modules",
    "target",
    "dist",
    "build",
    ".venv",
    "venv",
    "__pycache__",
    ".idea",
    ".vscode",
    ".next",
    ".cache",
    "vendor",
    "Pods",
];

const MANIFEST_NAMES: &[&str] = &[
    "AGENTS.md",
    "CLAUDE.md",
    "README.md",
    "README",
    "Cargo.toml",
    "package.json",
    "pyproject.toml",
    "requirements.txt",
    "go.mod",
    "pom.xml",
    "build.gradle",
    "Makefile",
    "CMakeLists.txt",
    ".gitignore",
];

/// 只读采集工作目录快照：目录树 + 关键清单/文档片段，供 AI 按项目实际结构完善 `AGENTS.md`。
/// Collects a bounded read-only snapshot of the workspace for the refinement prompt.
pub fn project_snapshot(cwd: &Path) -> String {
    if !cwd.is_dir() {
        return String::new();
    }
    let mut tree: Vec<(usize, String)> = Vec::new();
    collect_tree(cwd, cwd, 0, &mut tree);
    tree.sort_by(|a, b| a.1.cmp(&b.1));
    let mut out = String::new();
    out.push_str("## 目录结构（最多 3 层）\n");
    for (depth, rel) in tree.iter().take(MAX_TREE_ENTRIES) {
        out.push_str(&"  ".repeat(*depth));
        out.push_str(rel);
        out.push('\n');
    }
    if tree.len() > MAX_TREE_ENTRIES {
        out.push_str(&format!(
            "（其余 {} 项省略）\n",
            tree.len() - MAX_TREE_ENTRIES
        ));
    }

    out.push_str("\n## 关键文件片段\n");
    let mut budget = MAX_SNAPSHOT_BYTES.saturating_sub(out.len());
    let mut used = 0;
    for name in MANIFEST_NAMES {
        if used >= MAX_SNAPSHOT_FILES || budget < 256 {
            break;
        }
        let path = cwd.join(name);
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() || meta.len() > MAX_MANIFEST_BYTES as u64 * 4 {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        if bytes.contains(&0) {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        let take = text.len().min(MAX_MANIFEST_BYTES).min(budget);
        let slice = truncate_at_char_boundary(&text, take);
        out.push_str(&format!("\n### {name}\n\n{slice}\n"));
        budget = budget.saturating_sub(slice.len());
        used += 1;
    }
    truncate_at_char_boundary(&out, MAX_SNAPSHOT_BYTES).to_string()
}

/// 递归收集目录树（限制深度，跳过忽略目录与隐藏项）。
/// Recursively collects the directory tree with depth and ignore rules.
fn collect_tree(root: &Path, dir: &Path, depth: usize, out: &mut Vec<(usize, String)>) {
    if depth > MAX_SNAPSHOT_DEPTH || out.len() >= MAX_TREE_ENTRIES * 2 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut names: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if path.is_dir() {
                !IGNORED_DIRS.contains(&name) && !name.starts_with('.')
            } else {
                !name.starts_with('.') || name == ".gitignore"
            }
        })
        .collect();
    names.sort();
    for path in names {
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let is_dir = path.is_dir();
        out.push((depth, if is_dir { format!("{rel}/") } else { rel }));
        if is_dir {
            collect_tree(root, &path, depth + 1, out);
        }
    }
}

/// 在 UTF-8 字符边界安全截断字符串。
/// Truncates a string safely on a UTF-8 character boundary.
fn truncate_at_char_boundary(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// 构造「新建 / 压缩精炼 `AGENTS.md`」的提示词。
/// Builds the AI prompt for creating or compressing a project's `AGENTS.md`.
pub fn build_prompt(cwd: &Path, snapshot: &str, existing: Option<&str>) -> String {
    let cwd_text = cwd.to_string_lossy();
    let mut prompt = String::new();
    prompt.push_str(
        "你是项目工程文档精炼器。请基于下面的项目快照，为该项目输出一份完整、高信息密度、可直接被 AI 使用的 AGENTS.md 正文。\n\n",
    );
    prompt.push_str(&format!("项目目录：{cwd_text}\n\n"));
    match existing {
        None => prompt.push_str(
            "当前项目没有 AGENTS.md：请创建一份，并根据项目快照补齐技术栈、目录结构、构建/测试/运行命令、编码与协作规范、关键约束等实用信息。\n\n",
        ),
        Some(_) => prompt.push_str(
            "当前项目已有 AGENTS.md：请在完整保留关键约束、命令、架构、规范与注意事项的前提下压缩精炼，删除重复、冗长、空泛或过时内容，让文档更短、更易读，从而提升 AI 处理性能。\n\n",
        ),
    }
    if let Some(text) = existing {
        prompt.push_str("## 现有 AGENTS.md\n\n");
        prompt.push_str(truncate_at_char_boundary(text, MAX_AGENTS_BYTES));
        prompt.push_str("\n\n");
    }
    if !snapshot.is_empty() {
        prompt.push_str("## 项目快照（只读）\n\n");
        prompt.push_str(snapshot);
        prompt.push_str("\n\n");
    }
    prompt.push_str(
        "要求：\n\
         1. 建议结构：项目概览 / 技术栈 / 目录结构 / 常用命令 / 编码与协作规范 / 注意事项。\n\
         2. 只输出最终 AGENTS.md 的 Markdown 正文，不要解释、不要代码围栏、不要前后缀。\n\
         3. 严格依据快照中的真实文件与命令；不得虚构命令、依赖或目录，无法确认的条目直接省略。\n\
         4. 优先保留可执行事实与安全约束，删除套话与重复描述，篇幅尽量精炼（通常不超过 150 行）。\n",
    );
    prompt
}

/// 远程机器人使用的提示词：由具备文件权限的远程 CLI 自行检查并写入 `AGENTS.md`。
/// Prompt for remote bots, where the CLI inspects and writes `AGENTS.md` on the remote host.
pub fn build_remote_prompt(cwd: &Path, existing: bool) -> String {
    let cwd_text = cwd.to_string_lossy();
    let action = if existing {
        "已存在 AGENTS.md：请在保留全部关键约束、命令、架构、规范的前提下压缩精炼并覆盖写回，去除重复与冗长内容以提升 AI 处理性能。"
    } else {
        "没有 AGENTS.md：请根据项目实际结构创建一份，补齐技术栈、目录结构、构建/测试/运行命令、编码与协作规范。"
    };
    format!(
        "请在工作目录 {cwd_text} 完成以下一次性工程文档任务：{action}\n\
         只修改该目录下的 AGENTS.md，不要改动其他文件；严格依据真实文件与命令，不要虚构。\n\
         完成后只回复一行 DONE。",
    )
}

/// 清理并校验 AI 返回的 `AGENTS.md` 正文。
/// Strips wrapping fences and validates the generated `AGENTS.md` body.
pub fn clean_output(stdout: &str) -> String {
    let mut body = stdout.trim();
    if let Some(rest) = body
        .strip_prefix("```markdown")
        .or_else(|| body.strip_prefix("```md"))
        .or_else(|| body.strip_prefix("```MARKDOWN"))
        .or_else(|| body.strip_prefix("```"))
    {
        let rest = rest.trim_start_matches('\n');
        let end = rest.find("```").unwrap_or(rest.len());
        body = rest[..end].trim();
    }
    if body.is_empty() || body.len() > MAX_AGENTS_BYTES {
        return String::new();
    }
    if !body.chars().any(char::is_alphanumeric) {
        return String::new();
    }
    format!("{body}\n")
}

/// 备份旧 `AGENTS.md` 到配置目录，避免精炼后无法回退。
/// Backs up the existing `AGENTS.md` into the config directory before overwriting.
pub fn backup_existing(
    cwd: &Path,
    backup_dir: &Path,
    stamp: &str,
) -> Result<Option<PathBuf>, String> {
    let target = cwd.join(AGENTS_FILE);
    if !target.is_file() {
        return Ok(None);
    }
    fs::create_dir_all(backup_dir).map_err(|err| format!("创建备份目录失败：{err}"))?;
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in cwd.to_string_lossy().as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let dest = backup_dir.join(format!("{stamp}_{hash:016x}_{AGENTS_FILE}"));
    fs::copy(&target, &dest).map_err(|err| format!("备份 AGENTS.md 失败：{err}"))?;
    Ok(Some(dest))
}

/// 将校验后的正文写入项目的 `AGENTS.md`（临时文件 + 原子重命名）。
/// Writes validated content to the project's `AGENTS.md` via temp file + rename.
pub fn write_agents_md(cwd: &Path, content: &str) -> Result<PathBuf, String> {
    let body = clean_output(content);
    if body.is_empty() {
        return Err("AI 未返回有效的 AGENTS.md 内容".to_string());
    }
    if !cwd.is_dir() {
        return Err(format!("工作目录不存在：{}", cwd.display()));
    }
    let target = cwd.join(AGENTS_FILE);
    let tmp = cwd.join(format!(".AGENTS.md.lah-{}.tmp", std::process::id()));
    fs::write(&tmp, body.as_bytes()).map_err(|err| format!("写入 AGENTS.md 失败：{err}"))?;
    if let Err(err) = fs::rename(&tmp, &target) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("替换 AGENTS.md 失败：{err}"));
    }
    Ok(target)
}

/// 读取项目现有的 `AGENTS.md`（超过上限时返回错误，避免把巨型文件塞进提示词）。
/// Reads the existing `AGENTS.md` when present and within the size cap.
pub fn read_existing(cwd: &Path) -> Result<Option<String>, String> {
    let path = cwd.join(AGENTS_FILE);
    if !path.exists() {
        return Ok(None);
    }
    let meta = fs::metadata(&path).map_err(|err| format!("读取 AGENTS.md 元数据失败：{err}"))?;
    if meta.len() > MAX_AGENTS_BYTES as u64 {
        return Err(format!(
            "AGENTS.md 超过 {} KiB，跳过精炼",
            MAX_AGENTS_BYTES / 1024
        ));
    }
    let bytes = fs::read(&path).map_err(|err| format!("读取 AGENTS.md 失败：{err}"))?;
    if bytes.contains(&0) {
        return Err("AGENTS.md 包含非法空字符".to_string());
    }
    Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 验证快照跳过 .git 并限制体积。
    /// Checks that the snapshot skips .git and stays bounded.
    #[test]
    fn project_snapshot_skips_ignored_dirs_and_caps_size() {
        let dir = std::env::temp_dir().join(format!("lah-agents-snap-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join(".git/config"), "secret").unwrap();
        fs::write(dir.join("src/main.rs"), "fn main() {}").unwrap();
        fs::write(dir.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
        fs::write(dir.join("AGENTS.md"), "# Demo\nRun cargo test\n").unwrap();
        let snap = project_snapshot(&dir);
        assert!(snap.contains("src/main.rs"));
        assert!(snap.contains("Cargo.toml"));
        assert!(snap.contains("# Demo"));
        assert!(!snap.contains(".git/config"));
        assert!(snap.len() <= MAX_SNAPSHOT_BYTES);
        let _ = fs::remove_dir_all(&dir);
    }

    /// 验证新建与压缩提示词区分清晰。
    /// Checks that create and compress prompts are distinct.
    #[test]
    fn build_prompt_distinguishes_create_and_compress() {
        let cwd = Path::new("/tmp/demo");
        let created = build_prompt(cwd, "## 目录结构\n", None);
        assert!(created.contains("没有 AGENTS.md"));
        assert!(created.contains("请创建一份"));
        assert!(!created.contains("## 现有 AGENTS.md"));

        let compressed = build_prompt(cwd, "## 目录结构\n", Some("# 旧文档\n冗长内容\n"));
        assert!(compressed.contains("已有 AGENTS.md"));
        assert!(compressed.contains("压缩精炼"));
        assert!(compressed.contains("# 旧文档"));
        assert!(compressed.contains("不要代码围栏"));

        let remote = build_remote_prompt(cwd, true);
        assert!(remote.contains("压缩精炼"));
        assert!(remote.contains("不要改动其他文件"));
    }

    /// 验证输出清理会剥离围栏并拒绝无效内容。
    /// Checks that output cleaning strips fences and rejects invalid answers.
    #[test]
    fn clean_output_strips_fence_and_rejects_invalid() {
        assert_eq!(
            clean_output("```markdown\n# 项目说明\n\n- 规则\n```\n"),
            "# 项目说明\n\n- 规则\n"
        );
        assert_eq!(clean_output("# 直接正文\n"), "# 直接正文\n");
        assert!(clean_output("").is_empty());
        assert!(clean_output("```\n```").is_empty());
        assert!(clean_output(&"长".repeat(MAX_AGENTS_BYTES + 1)).is_empty());
    }

    /// 验证写回、备份与读取的完整往返。
    /// Checks the write, backup and read round-trip.
    #[test]
    fn write_agents_md_and_backup_round_trip() {
        let dir = std::env::temp_dir().join(format!("lah-agents-write-{}", std::process::id()));
        let backup_dir = dir.join("backup");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("AGENTS.md"), "# 旧版说明\n").unwrap();
        let backup = backup_existing(&dir, &backup_dir, "20261229_120000")
            .unwrap()
            .unwrap();
        assert_eq!(fs::read_to_string(&backup).unwrap(), "# 旧版说明\n");
        let written = write_agents_md(&dir, "```markdown\n# 精炼说明\n\n- 命令\n```").unwrap();
        assert_eq!(written, dir.join("AGENTS.md"));
        assert_eq!(
            fs::read_to_string(&written).unwrap(),
            "# 精炼说明\n\n- 命令\n"
        );
        assert_eq!(
            read_existing(&dir).unwrap().as_deref(),
            Some("# 精炼说明\n\n- 命令\n")
        );
        assert!(write_agents_md(&dir, "   ").is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
