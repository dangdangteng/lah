//! 配置与数据备份包：轻量二进制格式，导出 / 导入本机 IsMe 配置。
//! Lightweight archive format for exporting and importing local IsMe configuration.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::{checkpoint, config};

/// 备份包魔数（含换行，便于按行读取）。
/// Archive magic header (with newline for line-based reading).
pub const MAGIC: &[u8] = b"ISMEBAK1\n";
/// 备份包格式版本号。
/// Archive format version.
pub const BACKUP_VERSION: u32 = 1;
/// 备份包最多条目数。
/// Maximum number of entries in an archive.
pub const MAX_ENTRIES: usize = 20_000;
/// 单文件最大字节数（32 MiB）。
/// Maximum size of one entry (32 MiB).
pub const MAX_ENTRY_BYTES: u64 = 32 * 1024 * 1024;
/// 备份包总大小上限（512 MiB）。
/// Maximum total archive size (512 MiB).
pub const MAX_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
/// 导入前自动保留的旧配置快照数量。
/// Number of pre-import snapshots retained.
const MAX_SNAPSHOTS: usize = 10;

/// 导出内容选项。
/// Options controlling what is included in an export.
#[derive(Clone, Copy, Debug, Default)]
pub struct BackupOptions {
    /// 是否包含思维沉淀目录。
    /// Include the 思维沉淀 directory.
    pub include_memory: bool,
    /// 是否包含展示自我报告目录。
    /// Include the boss report directory.
    pub include_reports: bool,
    /// 是否包含任务前检查点快照目录。
    /// Include pre-task checkpoint snapshots.
    pub include_checkpoints: bool,
}

/// 一次导出或导入的统计结果。
/// Summary of one export or import operation.
#[derive(Clone, Copy, Debug, Default)]
pub struct BackupSummary {
    /// 处理的文件数。
    /// Number of files processed.
    pub files: usize,
    /// 处理的字节数。
    /// Number of bytes processed.
    pub bytes: u64,
}

/// 备份包清单中的单个条目。
/// One entry in the archive manifest.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackupEntry {
    /// 相对配置目录的路径，统一使用 `/` 分隔。
    /// Path relative to the config directory, using `/` separators.
    pub path: String,
    /// 原始字节数。
    /// Raw byte length.
    pub size: u64,
    /// FNV-1a 64 位内容校验值。
    /// FNV-1a 64-bit content checksum.
    pub hash: u64,
}

/// 备份包清单。
/// Archive manifest.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Manifest {
    /// 格式版本。
    /// Format version.
    pub version: u32,
    /// 全部条目。
    /// All entries.
    pub entries: Vec<BackupEntry>,
}

/// 校验备份包内的相对路径，拒绝穿越与非法字符。
/// Validates an archive-relative path, rejecting traversal and illegal characters.
pub fn validate_rel(rel: &str) -> Result<(), String> {
    if rel.is_empty() || rel.len() > 512 {
        return Err("备份条目路径长度非法".to_string());
    }
    if rel.starts_with('/') || rel.contains('\\') || rel.contains('\0') {
        return Err("备份条目路径非法".to_string());
    }
    if rel.chars().any(|ch| ch.is_control()) {
        return Err("备份条目路径含控制字符".to_string());
    }
    let parts: Vec<&str> = rel.split('/').collect();
    if parts
        .iter()
        .any(|part| part.is_empty() || *part == "." || *part == "..")
    {
        return Err("备份条目路径含非法段".to_string());
    }
    let allowed_roots = ["skill", "chat", "memory", "report", "checkpoint"];
    if parts.len() > 1 && !allowed_roots.contains(&parts[0]) {
        return Err("备份条目位于不允许的目录".to_string());
    }
    Ok(())
}

/// 返回生成时间戳（本地时间 `YYYYMMDDHHMMSS`）。
/// Returns a local timestamp formatted as `YYYYMMDDHHMMSS`.
fn stamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let fields = crate::trigger::local_fields(secs);
    format!(
        "{:04}{:02}{:02}{:02}{:02}{:02}",
        fields.year, fields.month, fields.day, fields.hour, fields.minute, fields.second
    )
}

/// 返回默认导出路径（`~/Downloads/isme-backup-<时间戳>.ismebak`）。
/// Returns the default export path under Downloads (or HOME when Downloads is missing).
pub fn default_export_path() -> Result<PathBuf, String> {
    let home = config::home_dir().ok_or_else(|| "无法确定 HOME 目录".to_string())?;
    let downloads = home.join("Downloads");
    let dir = if downloads.is_dir() { downloads } else { home };
    Ok(dir.join(format!("isme-backup-{}.ismebak", stamp())))
}

/// 以私有权限原子写入文件，避免半写文件。
/// Atomically writes a file with private permissions.
fn write_private_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)
            .map_err(|err| format!("创建目录失败：{err}"))?;
    }
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|err| format!("写入临时文件失败：{err}"))?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|err| format!("写入文件失败：{err}"))?;
    drop(file);
    fs::rename(&tmp, path).map_err(|err| {
        let _ = fs::remove_file(&tmp);
        format!("替换文件失败：{err}")
    })
}

/// 递归收集某个允许子目录下的普通文件（跳过隐藏项与符号链接）。
/// Recursively collects regular files under an allowed subdirectory.
fn collect_dir(
    root: &Path,
    sub: &str,
    max_depth: usize,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), String> {
    let start = root.join(sub);
    if !start.is_dir() {
        return Ok(());
    }
    fn walk(
        dir: &Path,
        rel: &str,
        depth: usize,
        max_depth: usize,
        out: &mut Vec<(String, PathBuf)>,
    ) -> Result<(), String> {
        if depth > max_depth || out.len() >= MAX_ENTRIES {
            return Ok(());
        }
        let entries = fs::read_dir(dir).map_err(|err| format!("读取目录失败：{err}"))?;
        let mut paths: Vec<PathBuf> = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || path.symlink_metadata().is_err() {
                continue;
            }
            paths.push(path);
        }
        paths.sort();
        for path in paths {
            if out.len() >= MAX_ENTRIES {
                break;
            }
            let meta = match path.symlink_metadata() {
                Ok(meta) => meta,
                Err(_) => continue,
            };
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let child_rel = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            if meta.file_type().is_dir() {
                walk(&path, &child_rel, depth + 1, max_depth, out)?;
            } else if meta.file_type().is_file() {
                validate_rel(&child_rel)?;
                out.push((child_rel, path));
            }
        }
        Ok(())
    }
    walk(&start, sub, 0, max_depth, out)
}

/// 收集需要导出的全部文件，按相对路径排序。
/// Collects all files to export, sorted by relative path.
fn collect_entries(root: &Path, options: BackupOptions) -> Result<Vec<(String, PathBuf)>, String> {
    let mut out = Vec::new();
    let top = fs::read_dir(root).map_err(|err| format!("读取配置目录失败：{err}"))?;
    for entry in top.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".json") || name.starts_with('.') {
            continue;
        }
        if let Ok(meta) = path.symlink_metadata()
            && meta.file_type().is_file()
        {
            out.push((name, path));
        }
    }
    collect_dir(root, "skill", 6, &mut out)?;
    collect_dir(root, "chat", 4, &mut out)?;
    if options.include_memory {
        collect_dir(root, "memory", 8, &mut out)?;
    }
    if options.include_reports {
        collect_dir(root, "report", 8, &mut out)?;
    }
    if options.include_checkpoints {
        collect_dir(root, "checkpoint", 6, &mut out)?;
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out.dedup_by(|a, b| a.0 == b.0);
    Ok(out)
}

/// 导出配置包到指定路径，返回写入的文件数与字节数。
/// Exports a configuration archive to `dest`, returning file and byte counts.
pub fn export_backup(
    root: &Path,
    dest: &Path,
    options: BackupOptions,
) -> Result<BackupSummary, String> {
    let collected = collect_entries(root, options)?;
    let mut manifest = Manifest {
        version: BACKUP_VERSION,
        entries: Vec::with_capacity(collected.len()),
    };
    let mut total = 0u64;
    for (rel, path) in &collected {
        let bytes = fs::read(path).map_err(|err| format!("读取 {rel} 失败：{err}"))?;
        let size = bytes.len() as u64;
        if size > MAX_ENTRY_BYTES {
            return Err(format!("文件 {rel} 超过单文件上限（32 MiB）"));
        }
        total = total.saturating_add(size);
        if total > MAX_TOTAL_BYTES {
            return Err("导出内容超过备份包总上限（512 MiB）".to_string());
        }
        manifest.entries.push(BackupEntry {
            path: rel.clone(),
            size,
            hash: checkpoint::hash_bytes(&bytes),
        });
    }
    let manifest_line = serde_json::to_string(&manifest).map_err(|err| err.to_string())?;
    let parent = dest.parent().unwrap_or_else(|| Path::new("."));
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(parent)
        .map_err(|err| format!("创建导出目录失败：{err}"))?;
    let tmp = dest.with_extension(format!("tmp-{}", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|err| format!("创建备份包失败：{err}"))?;
    let write_result = (|| -> Result<(), String> {
        file.write_all(MAGIC)
            .and_then(|()| file.write_all(manifest_line.as_bytes()))
            .and_then(|()| file.write_all(b"\n"))
            .map_err(|err| format!("写入备份头失败：{err}"))?;
        for (_, path) in &collected {
            let bytes = fs::read(path).map_err(|err| format!("读取文件失败：{err}"))?;
            file.write_all(&bytes)
                .map_err(|err| format!("写入备份内容失败：{err}"))?;
        }
        file.sync_all()
            .map_err(|err| format!("刷新备份包失败：{err}"))
    })();
    drop(file);
    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    fs::rename(&tmp, dest).map_err(|err| {
        let _ = fs::remove_file(&tmp);
        format!("保存备份包失败：{err}")
    })?;
    Ok(BackupSummary {
        files: collected.len(),
        bytes: total,
    })
}

/// 读取并解析备份包头部与清单，返回清单及数据区起始偏移。
/// Reads the archive header and manifest, returning the manifest and data offset.
fn read_manifest(file: &mut File) -> Result<(Manifest, u64), String> {
    let mut reader = BufReader::new(file);
    let mut magic = String::new();
    reader
        .read_line(&mut magic)
        .map_err(|err| format!("读取备份包失败：{err}"))?;
    if magic.as_bytes() != MAGIC {
        return Err("不是有效的 IsMe 备份包（魔数不匹配）".to_string());
    }
    let mut line = String::new();
    let read = reader
        .read_line(&mut line)
        .map_err(|err| format!("读取备份清单失败：{err}"))?;
    if read == 0 || line.len() > 4 * 1024 * 1024 {
        return Err("备份清单为空或过大".to_string());
    }
    let manifest: Manifest =
        serde_json::from_str(line.trim()).map_err(|err| format!("解析备份清单失败：{err}"))?;
    if manifest.version != BACKUP_VERSION {
        return Err(format!("不支持的备份包版本：{}", manifest.version));
    }
    if manifest.entries.len() > MAX_ENTRIES {
        return Err("备份包条目数超过上限".to_string());
    }
    for entry in &manifest.entries {
        validate_rel(&entry.path)?;
        if entry.size > MAX_ENTRY_BYTES {
            return Err(format!("备份条目 {} 超过单文件上限", entry.path));
        }
    }
    let offset = magic.len() as u64 + line.len() as u64;
    Ok((manifest, offset))
}

/// 流式计算 FNV-1a 64 位哈希，与 `checkpoint::hash_bytes` 口径一致。
/// Computes the FNV-1a 64-bit hash over a stream, matching `checkpoint::hash_bytes`.
fn hash_stream<R: Read>(reader: &mut R, size: u64) -> Result<u64, String> {
    let mut hash: u64 = 0xcbf29ce484222325;
    let mut buf = vec![0u8; 64 * 1024];
    let mut remaining = size;
    while remaining > 0 {
        let want = remaining.min(buf.len() as u64) as usize;
        reader
            .read_exact(&mut buf[..want])
            .map_err(|_| "备份包内容不完整".to_string())?;
        for byte in &buf[..want] {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        remaining -= want as u64;
    }
    Ok(hash)
}

/// 一遍流式校验备份包内所有条目的大小与哈希，防止坏包部分写入。
/// Streams through all entries to verify sizes and checksums before writing anything.
fn verify_archive(file: &mut File, manifest: &Manifest, offset: u64) -> Result<(), String> {
    file.seek(std::io::SeekFrom::Start(offset))
        .map_err(|err| format!("定位备份内容失败：{err}"))?;
    let mut reader = BufReader::new(file);
    let mut total = 0u64;
    for entry in &manifest.entries {
        let hash = hash_stream(&mut reader, entry.size)
            .map_err(|_| format!("备份包内容不完整：{}", entry.path))?;
        if hash != entry.hash {
            return Err(format!("备份包内容校验失败：{}", entry.path));
        }
        total = total.saturating_add(entry.size);
        if total > MAX_TOTAL_BYTES {
            return Err("备份包总大小超过上限".to_string());
        }
    }
    Ok(())
}

/// 导入前把现有顶层配置 JSON 保存到 `backup/<时间戳>/`，便于回滚。
/// Copies top-level JSON config into `backup/<timestamp>/` before importing.
fn snapshot_before_import(root: &Path) -> Result<(), String> {
    let backup_root = root.join("backup");
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&backup_root)
        .map_err(|err| format!("创建备份快照目录失败：{err}"))?;
    let target = backup_root.join(stamp());
    DirBuilder::new()
        .mode(0o700)
        .create(&target)
        .map_err(|err| format!("创建备份快照失败：{err}"))?;
    let entries = fs::read_dir(root).map_err(|err| err.to_string())?;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".json")
            && let Ok(meta) = path.symlink_metadata()
            && meta.file_type().is_file()
            && let Ok(bytes) = fs::read(&path)
        {
            write_private_atomic(&target.join(name), &bytes)?;
        }
    }
    // 清理过旧快照，避免备份本身无限增长。
    let mut snapshots: Vec<PathBuf> = fs::read_dir(&backup_root)
        .map(|items| {
            items
                .flatten()
                .map(|item| item.path())
                .filter(|path| path.is_dir())
                .collect()
        })
        .unwrap_or_default();
    snapshots.sort();
    while snapshots.len() > MAX_SNAPSHOTS {
        let old = snapshots.remove(0);
        let _ = fs::remove_dir_all(&old);
    }
    Ok(())
}

/// 校验并导入备份包，覆盖同名配置与数据文件（不清空未包含的文件）。
/// Verifies and imports an archive, overwriting matching files without deleting others.
pub fn import_backup(archive: &Path, root: &Path) -> Result<BackupSummary, String> {
    let mut file = File::open(archive).map_err(|err| format!("打开备份包失败：{err}"))?;
    let (manifest, offset) = read_manifest(&mut file)?;
    verify_archive(&mut file, &manifest, offset)?;
    snapshot_before_import(root)?;
    let mut reader = BufReader::new(file);
    reader
        .seek(std::io::SeekFrom::Start(offset))
        .map_err(|err| format!("定位备份内容失败：{err}"))?;
    let mut buf = vec![0u8; 64 * 1024];
    for entry in &manifest.entries {
        let mut remaining = entry.size;
        let mut content = Vec::with_capacity(entry.size as usize);
        while remaining > 0 {
            let want = remaining.min(buf.len() as u64) as usize;
            reader
                .read_exact(&mut buf[..want])
                .map_err(|_| format!("读取备份内容失败：{}", entry.path))?;
            content.extend_from_slice(&buf[..want]);
            remaining -= want as u64;
        }
        let dest = root.join(&entry.path);
        write_private_atomic(&dest, &content)?;
        #[cfg(unix)]
        {
            let _ = fs::set_permissions(&dest, fs::Permissions::from_mode(0o600));
        }
    }
    let bytes = manifest
        .entries
        .iter()
        .fold(0u64, |sum, e| sum.saturating_add(e.size));
    Ok(BackupSummary {
        files: manifest.entries.len(),
        bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_import_roundtrip_and_reject_corruption() {
        let root = std::env::temp_dir().join(format!("isme-backup-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("skill")).unwrap();
        fs::write(root.join("bots.json"), r#"{"version":10,"bots":[]}"#).unwrap();
        fs::write(root.join("skill/SKILL.md"), "# hello").unwrap();
        let archive = root.join("out.ismebak");
        let summary = export_backup(&root, &archive, BackupOptions::default()).unwrap();
        assert_eq!(summary.files, 2);

        let restore = root.join("restore");
        fs::create_dir_all(&restore).unwrap();
        let imported = import_backup(&archive, &restore).unwrap();
        assert_eq!(imported.files, 2);
        assert_eq!(
            fs::read_to_string(restore.join("bots.json")).unwrap(),
            r#"{"version":10,"bots":[]}"#
        );
        assert_eq!(
            fs::read_to_string(restore.join("skill/SKILL.md")).unwrap(),
            "# hello"
        );
        assert!(restore.join("backup").is_dir());

        let mut bytes = fs::read(&archive).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        let corrupt = root.join("corrupt.ismebak");
        fs::write(&corrupt, &bytes).unwrap();
        let before = fs::read_to_string(restore.join("bots.json")).unwrap();
        assert!(import_backup(&corrupt, &restore).is_err());
        assert_eq!(
            fs::read_to_string(restore.join("bots.json")).unwrap(),
            before
        );

        assert!(validate_rel("../escape.json").is_err());
        assert!(validate_rel("unknown/dir.json").is_err());
        assert!(validate_rel("skill/SKILL.md").is_ok());
        let _ = fs::remove_dir_all(&root);
    }
}
