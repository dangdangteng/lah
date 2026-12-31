//! 展示自我报告：按天选择时间范围，收集该范围内的记忆与群聊对话记录，
//! 生成提示词并把报告保存到 `~/.isme/report/sb/boss/<时间范围>.md`。

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// 单次生成展示自我报告时随提示词附上的材料总量上限。
/// Maximum total bytes of source materials attached to one boss-report prompt.
pub const MAX_BOSS_INPUT_BYTES: usize = 160 * 1024;
/// 单份材料文件允许读取的最大字节数。
/// Maximum bytes read from one material file.
pub const MAX_MATERIAL_FILE_BYTES: u64 = 512 * 1024;
/// 报告预览最多读取的字节数。
/// Maximum bytes read for one report preview.
pub const MAX_REPORT_READ_BYTES: u64 = 512 * 1024;
/// 报告文件名允许的最大字符数。
/// Maximum characters allowed in a report file name.
pub const MAX_REPORT_NAME_CHARS: usize = 80;

/// 一个公历日期（只到天），可用于日历选择与时间范围比较。
/// A calendar date (day precision) used by the picker and range comparisons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl Date {
    /// 校验年月日并构造日期，非法日期返回 `None`。
    /// Builds a date after validating year, month and day, returning `None` when invalid.
    pub fn new(year: i32, month: u32, day: u32) -> Option<Date> {
        if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) {
            return None;
        }
        if day == 0 || day > days_in_month(year, month) {
            return None;
        }
        Some(Date { year, month, day })
    }

    /// 解析 `YYYY-MM-DD` 文本，格式或日期非法时返回 `None`。
    /// Parses a `YYYY-MM-DD` string, returning `None` when malformed or invalid.
    pub fn parse_dash(text: &str) -> Option<Date> {
        let bytes = text.as_bytes();
        if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
            return None;
        }
        if !bytes[..4].iter().all(u8::is_ascii_digit)
            || !bytes[5..7].iter().all(u8::is_ascii_digit)
            || !bytes[8..10].iter().all(u8::is_ascii_digit)
        {
            return None;
        }
        let year: i32 = text[0..4].parse().ok()?;
        let month: u32 = text[5..7].parse().ok()?;
        let day: u32 = text[8..10].parse().ok()?;
        Date::new(year, month, day)
    }

    /// 解析 `YYYYMMDD` 日期目录名，非法时返回 `None`。
    /// Parses a compact `YYYYMMDD` date folder name, returning `None` when invalid.
    pub fn parse_compact(text: &str) -> Option<Date> {
        let bytes = text.as_bytes();
        if bytes.len() != 8 || !bytes.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let year: i32 = text[0..4].parse().ok()?;
        let month: u32 = text[4..6].parse().ok()?;
        let day: u32 = text[6..8].parse().ok()?;
        Date::new(year, month, day)
    }

    /// 返回 `YYYY-MM-DD` 文本。
    /// Formats the date as `YYYY-MM-DD`.
    pub fn dash(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// 返回 `YYYY-MM-DD` 与另一日期组成的范围标签（单日只显示一个日期）。
    /// Formats a range label with the other date, using one date when both are equal.
    pub fn range_label(&self, end: Date) -> String {
        if *self == end {
            self.dash()
        } else {
            format!("{} ~ {}", self.dash(), end.dash())
        }
    }

    /// 返回本地今天的日期。
    /// Returns today's local date.
    pub fn today() -> Date {
        let (stamp, _) = crate::memory::now_stamp();
        Date::parse_dash(stamp.get(0..10).unwrap_or("")).unwrap_or(Date {
            year: 1970,
            month: 1,
            day: 1,
        })
    }

    /// 返回自 1970-01-01 起的天数（用于计算星期与相差天数）。
    /// Days since 1970-01-01, used for weekday and day-distance calculations.
    fn ordinal(&self) -> i64 {
        let year = i64::from(self.year);
        let month = i64::from(self.month);
        let day = i64::from(self.day);
        let y = if month <= 2 { year - 1 } else { year };
        let era = if y >= 0 { y } else { y - 399 } / 400;
        let yoe = y - era * 400;
        let mp = (month + 9) % 12;
        let doy = (153 * mp + 2) / 5 + day - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// 返回星期序号（周一为 0，周日为 6）。
    /// Weekday index with Monday as 0 and Sunday as 6.
    pub fn weekday_monday0(&self) -> u32 {
        ((self.ordinal() + 3).rem_euclid(7)) as u32
    }

    /// 返回从另一日期到本日期相差的天数（本日期更早时为负数）。
    /// Number of days from other to self (negative when self is earlier).
    pub fn days_since(&self, other: Date) -> i64 {
        self.ordinal() - other.ordinal()
    }
}

/// 判断公历年份是否为闰年。
/// Whether a Gregorian year is a leap year.
pub fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// 返回某年某月的天数（1–31）。
/// Number of days in the given year and month (1–31).
pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// 把年月平移指定月数并返回新的 `(年, 月)`。
/// Shifts a year/month by delta months and returns the new `(year, month)`.
pub fn shift_month(year: i32, month: u32, delta: i32) -> (i32, u32) {
    let base = year * 12 + (month as i32 - 1) + delta;
    let new_year = base.div_euclid(12);
    let new_month = (base.rem_euclid(12) + 1) as u32;
    (new_year, new_month)
}

/// 生成某年某月的日历格（固定 42 格：首格前的空位为 `None`，周一开头）。
/// Builds the 42 calendar cells for a month (leading blanks are `None`, weeks start on Monday).
pub fn calendar_cells(year: i32, month: u32) -> Vec<Option<Date>> {
    let mut cells: Vec<Option<Date>> = Vec::with_capacity(42);
    let first = Date::new(year, month, 1).unwrap_or(Date {
        year,
        month,
        day: 1,
    });
    let lead = first.weekday_monday0() as usize;
    for _ in 0..lead {
        cells.push(None);
    }
    for day in 1..=days_in_month(year, month) {
        cells.push(Date::new(year, month, day));
    }
    while cells.len() < 42 {
        cells.push(None);
    }
    cells
}

/// 解析报告根目录（默认 `~/.isme/report`，`ISME_REPORT_DIR` 可覆盖）。
/// Resolves the report root (`~/.isme/report`); `ISME_REPORT_DIR` overrides it.
pub fn report_root() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("ISME_REPORT_DIR")
        && !dir.is_empty()
    {
        return Ok(PathBuf::from(dir));
    }
    crate::config::home_dir()
        .map(|home| home.join(".isme").join("report"))
        .ok_or_else(|| "无法确定 HOME 目录".to_string())
}

/// 返回展示自我报告目录 `<report root>/sb/boss`。
/// Returns the 展示自我 report folder `<report root>/sb/boss`.
pub fn boss_report_dir() -> Result<PathBuf, String> {
    Ok(report_root()?.join("sb").join("boss"))
}

/// 按时间范围生成报告文件名（单日 `YYYY-MM-DD.md`，跨日 `YYYY-MM-DD_YYYY-MM-DD.md`）。
/// Builds the report file name for a day range (single day `YYYY-MM-DD.md`, range `YYYY-MM-DD_YYYY-MM-DD.md`).
pub fn report_file_name(start: Date, end: Date) -> String {
    if start == end {
        format!("{}.md", start.dash())
    } else {
        format!("{}_{}.md", start.dash(), end.dash())
    }
}

/// 校验报告文件名：必须以 `.md` 结尾，允许中英文、数字、空格与常见符号，拒绝隐藏名、`..`、路径分隔符、`:`、控制字符与超长名称。
/// Validates a report file name: `.md` suffix, allowing CJK, letters, digits, spaces and common symbols while rejecting hidden names, `..`, path separators, `:`, control characters and overlong names.
pub fn is_valid_report_name(name: &str) -> bool {
    if name.is_empty()
        || name != name.trim()
        || name.chars().count() > MAX_REPORT_NAME_CHARS
        || !name.ends_with(".md")
    {
        return false;
    }
    if name.starts_with('.') || name.contains("..") {
        return false;
    }
    name.chars()
        .all(|ch| !ch.is_control() && !matches!(ch, '/' | '\\' | ':'))
}

/// 规范化用户输入的报告名称：去掉首尾空白并自动补 `.md` 后缀，再校验合法性。
/// Normalizes a user-entered report name: trims whitespace, appends `.md` and validates it.
pub fn normalize_report_name(input: &str) -> Result<String, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("请先填写报告名称".to_string());
    }
    let base = trimmed
        .strip_suffix(".md")
        .or_else(|| trimmed.strip_suffix(".MD"))
        .unwrap_or(trimmed)
        .trim_end();
    if base.is_empty() {
        return Err("报告名称不能为空".to_string());
    }
    if base.starts_with('.') {
        return Err("报告名称不能以点开头".to_string());
    }
    if base.contains("..") {
        return Err("报告名称不能包含 ..".to_string());
    }
    if base.contains('/') || base.contains('\\') || base.contains(':') {
        return Err("报告名称不能包含 /、\\ 或 :".to_string());
    }
    if base.chars().any(char::is_control) {
        return Err("报告名称不能包含控制字符".to_string());
    }
    let base_count = base.chars().count();
    if base_count + 3 > MAX_REPORT_NAME_CHARS {
        return Err(format!(
            "报告名称过长（最多 {} 个字符，不含 .md）",
            MAX_REPORT_NAME_CHARS - 3
        ));
    }
    let name = format!("{base}.md");
    if !is_valid_report_name(&name) {
        return Err("报告文件名不合法".to_string());
    }
    Ok(name)
}

/// 在目标目录中挑选不重复的报告文件名：重名时在名称后追加数字（如 `名称2.md`）。
/// Picks a non-colliding report file name in `dir`, appending a number (e.g. `name2.md`) when taken.
pub fn unique_report_name(dir: &Path, desired: &str) -> Result<String, String> {
    let desired = normalize_report_name(desired)?;
    if fs::symlink_metadata(dir.join(&desired)).is_err() {
        return Ok(desired);
    }
    let base = desired.strip_suffix(".md").unwrap_or(&desired);
    for index in 2..=9999u32 {
        let candidate = format!("{base}{index}.md");
        if candidate.chars().count() > MAX_REPORT_NAME_CHARS {
            break;
        }
        if fs::symlink_metadata(dir.join(&candidate)).is_err() {
            return Ok(candidate);
        }
    }
    Err(format!("同名报告过多，无法为「{base}」生成不重复的文件名"))
}

/// 创建报告目录（0700）并写入 `0600` 的报告文件；同名文件会被覆盖。
/// Creates the report folder (0700) and writes a `0600` report file, overwriting an existing file of the same name.
pub fn write_report(dir: &Path, name: &str, content: &str) -> Result<PathBuf, String> {
    let name = name.trim();
    if !is_valid_report_name(name) {
        return Err("报告文件名不合法".to_string());
    }
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|e| format!("创建报告目录失败：{e}"))?;
    let path = dir.join(name);
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(0o600);
    let mut file = options
        .open(&path)
        .map_err(|e| format!("打开报告文件失败：{e}"))?;
    file.write_all(content.as_bytes())
        .map_err(|e| format!("写入报告文件失败：{e}"))?;
    file.sync_all()
        .map_err(|e| format!("同步报告文件失败：{e}"))?;
    Ok(path)
}

/// 列出报告目录中的 `.md` 报告文件名（最新文件名在前，忽略隐藏项与符号链接）。
/// Lists `.md` report file names in the folder (newest first, skipping hidden entries and symlinks).
pub fn list_reports(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || !is_valid_report_name(&name) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        names.push(name);
    }
    names.sort_unstable();
    names.reverse();
    names
}

/// 读取一份报告内容（最多 512 KiB，超限时截断并追加提示；非法文件名或缺失返回错误）。
/// Reads one report (up to 512 KiB, truncated with a notice); invalid names or missing files error.
pub fn read_report(dir: &Path, name: &str) -> Result<String, String> {
    if !is_valid_report_name(name) {
        return Err("报告文件名不合法".to_string());
    }
    let path = dir.join(name);
    let meta = fs::symlink_metadata(&path).map_err(|_| "报告文件不存在或已被移动".to_string())?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("报告文件不存在或已被移动".to_string());
    }
    let mut file = fs::File::open(&path).map_err(|e| format!("打开报告文件失败：{e}"))?;
    let mut bytes: Vec<u8> = Vec::new();
    Read::by_ref(&mut file)
        .take(MAX_REPORT_READ_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("读取报告文件失败：{e}"))?;
    let truncated = bytes.len() as u64 > MAX_REPORT_READ_BYTES;
    if truncated {
        bytes.truncate(MAX_REPORT_READ_BYTES as usize);
    }
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if truncated {
        text.push_str("\n\n（报告内容过长，预览已截断）");
    }
    Ok(text)
}

/// 一条报告历史记录：文件名、完整路径、字节大小与修改时间（本地时间 `YYYY-MM-DD HH:MM`）。
/// One report history entry: name, full path, byte size and modified local time (`YYYY-MM-DD HH:MM`).
#[derive(Clone, Debug)]
pub struct ReportEntry {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub modified: Option<String>,
}

/// 把 Unix 秒格式化为本地时间 `YYYY-MM-DD HH:MM`，失败返回 `None`。
/// Formats Unix seconds as local `YYYY-MM-DD HH:MM`, returning `None` on failure.
fn format_unix_local(secs: i64) -> Option<String> {
    let timestamp = secs as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ok = unsafe { !libc::localtime_r(&timestamp, &mut tm).is_null() };
    if !ok {
        return None;
    }
    Some(format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min
    ))
}

/// 列出报告目录中的报告条目（最新文件名在前），附带完整路径、大小与修改时间。
/// Lists report entries in the folder (newest name first) with full path, size and modified time.
pub fn report_entries(dir: &Path) -> Vec<ReportEntry> {
    list_reports(dir)
        .into_iter()
        .filter_map(|name| {
            let path = dir.join(&name);
            let meta = fs::symlink_metadata(&path).ok()?;
            if meta.file_type().is_symlink() || !meta.is_file() {
                return None;
            }
            let modified = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .and_then(|duration| format_unix_local(duration.as_secs() as i64));
            Some(ReportEntry {
                name,
                path,
                size: meta.len(),
                modified,
            })
        })
        .collect()
}

/// 删除一份报告：校验文件名后只移除报告目录内的普通 `.md` 文件（拒绝符号链接与目录）。
/// Deletes one report: validates the name and removes only a regular `.md` file inside the report folder (rejecting symlinks and directories).
pub fn delete_report(dir: &Path, name: &str) -> Result<(), String> {
    if !is_valid_report_name(name) {
        return Err("报告文件名不合法".to_string());
    }
    let path = dir.join(name);
    let meta = fs::symlink_metadata(&path).map_err(|_| "报告文件不存在或已被移动".to_string())?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("只能删除报告目录中的普通报告文件".to_string());
    }
    fs::remove_file(&path).map_err(|e| format!("删除报告文件失败：{e}"))
}

/// 从文件名中扫描第一个 `YYYY-MM-DD` 日期（用于兼容旧版直接放在机器人文件夹下的记忆）。
/// Scans a file name for the first `YYYY-MM-DD` date (for legacy memories stored directly under a bot folder).
fn find_date_in_name(name: &str) -> Option<Date> {
    let bytes = name.as_bytes();
    if bytes.len() < 10 {
        return None;
    }
    for start in 0..=bytes.len() - 10 {
        let end = start + 10;
        // 按字节扫描时起点 / 终点可能落在多字节字符（如中文「号」「助手」）中间；
        // 只接受字符边界，避免切片 panic（release 下 panic=abort 会直接退出应用）。
        if !name.is_char_boundary(start) || !name.is_char_boundary(end) {
            continue;
        }
        let prev_ok = start == 0 || !bytes[start - 1].is_ascii_digit();
        let next_ok = end == bytes.len() || !bytes[end].is_ascii_digit();
        if prev_ok
            && next_ok
            && let Some(date) = Date::parse_dash(&name[start..end])
        {
            return Some(date);
        }
    }
    None
}

/// 读取一个普通文件的文本内容（不跟随符号链接、忽略隐藏项、超过 512 KiB 或非 UTF-8 时跳过）。
/// Reads one regular file as text (no symlinks, skips hidden files, >512 KiB or non-UTF-8).
fn read_material_file(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    if name.starts_with('.') {
        return None;
    }
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_MATERIAL_FILE_BYTES {
        return None;
    }
    fs::read_to_string(path).ok()
}

/// 按月 / 日期筛选群聊对话记录中的 `## YYYY-MM-DD HH:MM:SS · 发言者` 块，只保留范围内日期。
/// Filters `## YYYY-MM-DD HH:MM:SS · speaker` blocks of a group transcript to dates inside the range.
pub fn filter_chat_entries_in_range(text: &str, start: Date, end: Date) -> String {
    let mut prefix = String::new();
    let mut kept = String::new();
    let mut current: Option<(Option<Date>, String)> = None;
    let flush = |current: &mut Option<(Option<Date>, String)>, kept: &mut String| {
        if let Some((date, block)) = current.take()
            && date.is_some_and(|date| date >= start && date <= end)
        {
            kept.push_str(&block);
            kept.push('\n');
        }
    };
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("## ") {
            flush(&mut current, &mut kept);
            let date = Date::parse_dash(rest.get(0..10).unwrap_or(""));
            current = Some((date, format!("{line}\n")));
        } else if let Some((_, block)) = current.as_mut() {
            block.push_str(line);
            block.push('\n');
        } else {
            prefix.push_str(line);
            prefix.push('\n');
        }
    }
    flush(&mut current, &mut kept);
    if kept.trim().is_empty() {
        String::new()
    } else {
        let prefix = prefix.trim_end();
        if prefix.is_empty() {
            kept.trim().to_string()
        } else {
            format!("{prefix}\n\n{}", kept.trim())
        }
    }
}

/// 待选思维沉淀文件候选（`~/.isme/memory` 下的全部普通文件，不区分机器人与文件类型）。
/// A memory file candidate: every regular file under `~/.isme/memory`, regardless of bot or type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryCandidate {
    /// 相对思维沉淀根目录的路径键（唯一，用于勾选状态）。
    pub key: String,
    /// 文件所在绝对路径。
    pub path: PathBuf,
    /// 文件归属日期（依次取自路径中的日期目录 / 文件名日期 / 文件修改时间）。
    pub date: Date,
}

/// 构造候选文件的相对路径键：相对根目录的 `/` 分隔路径，失败时退回完整路径字符串。
/// Builds a candidate's relative key (slash separated path from root), falling back to the full path.
fn candidate_key(memory_root: &Path, path: &Path) -> String {
    path.strip_prefix(memory_root)
        .ok()
        .map(|rel| {
            rel.components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/")
        })
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// 把 Unix 秒数按本地时区转为日期。
/// Converts Unix seconds into a local-time calendar date.
fn date_from_unix(secs: i64) -> Option<Date> {
    let timestamp = secs as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ok = unsafe { !libc::localtime_r(&timestamp, &mut tm).is_null() };
    if !ok {
        return None;
    }
    let month = u32::try_from(tm.tm_mon + 1).ok()?;
    let day = u32::try_from(tm.tm_mday).ok()?;
    Date::new(tm.tm_year + 1900, month, day)
}

/// 从相对路径推导文件日期：优先日期目录（`YYYYMMDD`）或路径中的 `YYYY-MM-DD`，否则用修改时间。
/// Derives a file date from its relative path (compact date folder or `YYYY-MM-DD`), else mtime.
fn candidate_date(rel: &Path, path: &Path) -> Date {
    for component in rel.components() {
        let name = component.as_os_str().to_string_lossy();
        if let Some(date) = Date::parse_compact(&name) {
            return date;
        }
        if let Some(date) = find_date_in_name(&name) {
            return date;
        }
    }
    let modified = fs::symlink_metadata(path)
        .ok()
        .and_then(|meta| meta.modified().ok());
    if let Some(time) = modified
        && let Ok(duration) = time.duration_since(std::time::UNIX_EPOCH)
        && let Some(date) = date_from_unix(duration.as_secs() as i64)
    {
        return date;
    }
    Date::today()
}

/// 递归列出 `~/.isme/memory` 下的全部普通文件（跳过隐藏项与符号链接），不区分机器人与文件类型。
/// Recursively lists every regular file under `~/.isme/memory` (skipping hidden entries and symlinks), regardless of bot or type.
pub fn collect_memory_candidates(memory_root: &Path) -> Vec<MemoryCandidate> {
    let mut out: Vec<MemoryCandidate> = Vec::new();
    collect_memory_files_recursive(memory_root, memory_root, 0, &mut out);
    out.sort_by(|a, b| a.key.cmp(&b.key));
    out
}

/// 递归遍历目录收集普通文件；深度超过上限即停止，避免异常目录树拖慢界面。
/// Recursively walks directories collecting regular files; stops beyond the depth cap.
fn collect_memory_files_recursive(
    memory_root: &Path,
    dir: &Path,
    depth: usize,
    out: &mut Vec<MemoryCandidate>,
) {
    const MAX_DEPTH: usize = 12;
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            collect_memory_files_recursive(memory_root, &path, depth + 1, out);
        } else if meta.is_file() {
            let rel = path
                .strip_prefix(memory_root)
                .map(Path::to_path_buf)
                .unwrap_or_else(|_| path.clone());
            let date = candidate_date(&rel, &path);
            out.push(MemoryCandidate {
                key: candidate_key(memory_root, &path),
                path,
                date,
            });
        }
    }
}

/// 收集报告材料：被勾选（`selected` 为 `None` 时为全部）的思维沉淀文件原文直接作为材料，
/// 不做任何合并或写回操作，再追加时间范围内的群聊对话记录。
/// Collects report materials: selected memory files are used as-is without merging or writing,
/// followed by chat transcripts filtered to the selected range.
pub fn collect_boss_materials(
    memory_root: &Path,
    chat_root: &Path,
    start: Date,
    end: Date,
    selected: Option<&std::collections::BTreeSet<String>>,
) -> Result<Vec<(String, String)>, String> {
    let mut materials: Vec<(String, String)> = Vec::new();
    for candidate in collect_memory_candidates(memory_root) {
        if selected.is_some_and(|set| !set.contains(&candidate.key)) {
            continue;
        }
        let Some(text) = read_material_file(&candidate.path) else {
            continue;
        };
        if text.trim().is_empty() {
            continue;
        }
        materials.push((format!("思维沉淀 · {}", candidate.key), text));
    }
    if let Ok(chats) = fs::read_dir(chat_root) {
        for entry in chats.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || !name.ends_with(".md") {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.is_file() {
                continue;
            }
            let Ok(text) = fs::read_to_string(entry.path()) else {
                continue;
            };
            let filtered = filter_chat_entries_in_range(&text, start, end);
            if filtered.is_empty() {
                continue;
            }
            let label = name.strip_suffix(".md").unwrap_or(&name);
            materials.push((format!("群聊对话 · {label}"), filtered));
        }
    }
    materials.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(materials)
}

/// 构造展示自我报告的提示词：时间范围 + 材料（总量超过 160 KiB 时跳过超额材料并注明）。
/// Builds the boss-report prompt with the range and materials; skips extras over the 160 KiB budget.
pub fn build_boss_prompt(
    bot_name: &str,
    start: Date,
    end: Date,
    materials: &[(String, String)],
) -> Result<String, String> {
    if materials.is_empty() {
        return Err(format!(
            "所选时间范围（{}）内没有找到记忆或群聊对话记录，无法生成报告。",
            start.range_label(end)
        ));
    }
    let bot_name = bot_name.trim();
    let bot_name = if bot_name.is_empty() {
        "展示自我"
    } else {
        bot_name
    };
    let range = start.range_label(end);
    let days = end.days_since(start).max(0) + 1;
    let mut remaining = MAX_BOSS_INPUT_BYTES;
    let mut chosen: Vec<(&str, &str)> = Vec::new();
    let mut skipped: Vec<&str> = Vec::new();
    for (label, text) in materials {
        let trimmed = text.trim();
        if trimmed.len() <= remaining {
            remaining -= trimmed.len();
            chosen.push((label.as_str(), trimmed));
        } else {
            skipped.push(label.as_str());
        }
    }
    if chosen.is_empty() {
        let limit_kb = MAX_BOSS_INPUT_BYTES / 1024;
        return Err(format!(
            "所选时间范围内的记录合计超过 {limit_kb} KB，无法生成报告；请缩小时间范围后重试。"
        ));
    }
    let mut out = String::new();
    out.push_str(&format!(
        "你是机器人「{bot_name}」的「展示自我」报告助手。请根据下面 {} 份来自 {range} 的工作记录，写一份给老板看的 Markdown 格式「展示自我报告」。\n\n",
        chosen.len()
    ));
    out.push_str(&format!("时间范围：{range}（含首尾，共 {days} 天）\n\n"));
    out.push_str("通用要求：\n");
    out.push_str("1. 只输出报告正文（Markdown，可从一级标题“# 展示自我报告”开始，或用“## ”分节），不要任何开场白、解释或确认语。\n");
    out.push_str(
        "2. 不要用代码围栏包裹整篇结果；只使用材料中已有的信息，不要编造数据、进度或结论。\n",
    );
    out.push_str("3. 面向老板汇报：结论先行，突出已完成成果、关键数据、风险与阻塞、下一步计划，语言简洁专业。\n");
    out.push_str("4. 涉及不同日期的工作按时间顺序整理，并尽量标明来源机器人或群聊。\n\n");
    for (order, (label, text)) in chosen.into_iter().enumerate() {
        out.push_str(&format!("## 材料 {}：{}\n\n", order + 1, label));
        let marker = crate::memory::fence_for(text);
        out.push_str(&format!("{marker}markdown\n"));
        if text.is_empty() {
            out.push_str("（空）\n");
        } else {
            out.push_str(text);
            out.push('\n');
        }
        out.push_str(&marker);
        out.push_str("\n\n");
    }
    if !skipped.is_empty() {
        out.push_str(&format!(
            "> 说明：单次上限为 {} KB，另有 {} 份材料未附上：{}。\n",
            MAX_BOSS_INPUT_BYTES / 1024,
            skipped.len(),
            skipped.join("；")
        ));
    }
    Ok(out)
}

/// 渲染最终保存的展示自我报告文档：标题、时间范围、生成时间、材料数与机器人正文。
/// Renders the saved boss report document: title, range, generated time, material count and the bot's body.
pub fn render_boss_report_document(
    start: Date,
    end: Date,
    generated_at: &str,
    material_count: usize,
    body: &str,
) -> String {
    let range = start.range_label(end);
    let generated_at = generated_at.trim();
    let mut out = String::new();
    out.push_str(&format!("# 展示自我报告 · {range}\n\n"));
    out.push_str(&format!(
        "> 由 IsMe「展示自我」模块生成；时间范围：{range}（含首尾）；生成时间：{generated_at}；使用材料：{material_count} 份。\n\n"
    ));
    out.push_str("---\n\n");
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

    /// 校验日期解析、格式化、星期与月历格。
    /// Verifies date parsing, formatting, weekday and calendar cells.
    #[test]
    fn dates_parse_format_and_weekday() {
        let date = Date::new(2026, 12, 25).unwrap();
        assert_eq!(date.dash(), "2026-12-25");
        assert_eq!(Date::parse_dash("2026-12-25"), Some(date));
        assert_eq!(Date::parse_compact("20261225"), Some(date));
        assert!(Date::parse_compact("20260230").is_none());
        assert!(Date::new(2026, 2, 29).is_none());
        assert!(Date::new(2024, 2, 29).is_some());
        assert_eq!(Date::new(1970, 1, 1).unwrap().weekday_monday0(), 3);
        assert_eq!(Date::new(2000, 1, 1).unwrap().weekday_monday0(), 5);
        assert_eq!(Date::new(2026, 12, 25).unwrap().weekday_monday0(), 4);
        assert_eq!(
            Date::new(2026, 12, 25)
                .unwrap()
                .days_since(Date::new(2026, 12, 1).unwrap()),
            24
        );
        assert_eq!(shift_month(2026, 12, 1), (2027, 1));
        assert_eq!(shift_month(2026, 1, -1), (2025, 12));
        let cells = calendar_cells(2026, 12);
        assert_eq!(cells.len(), 42);
        assert_eq!(cells.iter().flatten().count(), 31);
        assert_eq!(days_in_month(2024, 2), 29);
    }

    /// 校验报告文件名生成与非法文件名拒绝。
    /// Verifies report file naming and rejection of invalid names.
    #[test]
    fn report_names_follow_the_day_range() {
        let day = Date::new(2026, 12, 25).unwrap();
        let start = Date::new(2026, 12, 1).unwrap();
        assert_eq!(report_file_name(day, day), "2026-12-25.md");
        assert_eq!(report_file_name(start, day), "2026-12-01_2026-12-25.md");
        assert!(is_valid_report_name("2026-12-25.md"));
        assert!(is_valid_report_name("2026-12-01_2026-12-25.md"));
        assert!(is_valid_report_name("年度复盘.md"));
        assert!(is_valid_report_name("Weekly Report 2026-12.md"));
        assert!(!is_valid_report_name("../secret.md"));
        assert!(!is_valid_report_name("a/b.md"));
        assert!(!is_valid_report_name("a\\b.md"));
        assert!(!is_valid_report_name("a:b.md"));
        assert!(!is_valid_report_name("note.txt"));
        assert!(!is_valid_report_name(".hidden.md"));
        assert_eq!(normalize_report_name(" 年度复盘 ").unwrap(), "年度复盘.md");
        assert_eq!(normalize_report_name("年度复盘.md").unwrap(), "年度复盘.md");
        assert_eq!(normalize_report_name("年度复盘.MD").unwrap(), "年度复盘.md");
        assert!(normalize_report_name("").is_err());
        assert!(normalize_report_name("  ").is_err());
        assert!(normalize_report_name("../x").is_err());
        assert!(normalize_report_name(".md").is_err());
        assert!(normalize_report_name("a/b").is_err());
    }

    /// 校验重名报告会在名称后追加数字且跳过已占用编号。
    /// Verifies duplicate report names get a numeric suffix, skipping taken numbers.
    #[test]
    fn unique_report_names_append_numbers() {
        let dir =
            std::env::temp_dir().join(format!("isme-report-unique-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(unique_report_name(&dir, "年度复盘").unwrap(), "年度复盘.md");
        fs::write(dir.join("年度复盘.md"), "x").unwrap();
        assert_eq!(
            unique_report_name(&dir, "年度复盘").unwrap(),
            "年度复盘2.md"
        );
        fs::write(dir.join("年度复盘2.md"), "x").unwrap();
        assert_eq!(
            unique_report_name(&dir, "年度复盘.md").unwrap(),
            "年度复盘3.md"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// 校验候选列表覆盖全部机器人与任意类型文件，且日期优先取自路径。
    /// Verifies candidates cover every bot and any file type, with dates taken from the path.
    #[test]
    fn candidates_cover_all_memory_files() {
        let root = std::env::temp_dir().join(format!("isme-report-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("机器人A/20261225")).unwrap();
        fs::create_dir_all(root.join("机器人B")).unwrap();
        fs::write(root.join("机器人A/20261225/a.md"), "x").unwrap();
        fs::write(root.join("机器人A/20261225/data.json"), "{}").unwrap();
        fs::write(root.join("机器人B/note.txt"), "hi").unwrap();
        fs::write(root.join("机器人B/.hidden.md"), "x").unwrap();
        let list = collect_memory_candidates(&root);
        let keys: Vec<&str> = list.iter().map(|item| item.key.as_str()).collect();
        assert_eq!(keys.len(), 3);
        assert!(keys.contains(&"机器人A/20261225/a.md"));
        assert!(keys.contains(&"机器人A/20261225/data.json"));
        assert!(keys.contains(&"机器人B/note.txt"));
        let dated = list
            .iter()
            .find(|item| item.key == "机器人A/20261225/a.md")
            .unwrap();
        assert_eq!(dated.date, Date::new(2026, 12, 25).unwrap());
        let _ = fs::remove_dir_all(&root);
    }

    /// 校验多字节中文文件名（如「测试 1 号_2026-12-28_17-47-27.md」）不会因按字节切片越界 panic，
    /// 并且仍能正确解析其中的日期。
    /// Verifies multibyte Chinese file names such as 测试 1 号_2026-12-28_17-47-27.md
    /// never panic on byte slicing and still yield the embedded date.
    #[test]
    fn find_date_in_multibyte_names() {
        let date = Date::new(2026, 12, 28).unwrap();
        assert_eq!(
            find_date_in_name("测试 1 号_2026-12-28_17-47-27.md"),
            Some(date)
        );
        assert_eq!(
            find_date_in_name("小国_2026-12-29_11-44-25.md"),
            Some(Date::new(2026, 12, 29).unwrap())
        );
        assert_eq!(
            find_date_in_name("Pi 助手_2026-12-29_13-46-29.md"),
            Some(Date::new(2026, 12, 29).unwrap())
        );
        assert_eq!(find_date_in_name("纯中文文件名没有日期.md"), None);
        assert_eq!(find_date_in_name("号号号号号号号"), None);
        assert_eq!(find_date_in_name("1234567890号"), None);
        assert_eq!(find_date_in_name("a号2026-12-28号.md"), Some(date));
    }

    /// 校验包含多字节文件名的候选扫描不会 panic，且日期仍从路径中读取。
    /// Verifies scanning candidates with multibyte names does not panic and still reads dates.
    #[test]
    fn candidates_with_multibyte_names_do_not_panic() {
        let root =
            std::env::temp_dir().join(format!("isme-report-multibyte-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("测试 1 号/20261228")).unwrap();
        fs::create_dir_all(root.join("Pi 助手")).unwrap();
        fs::write(
            root.join("测试 1 号/20261228/测试 1 号_2026-12-28_17-47-27.md"),
            "x",
        )
        .unwrap();
        fs::write(root.join("Pi 助手/助手记录_2026-12-29.md"), "x").unwrap();
        let list = collect_memory_candidates(&root);
        assert_eq!(list.len(), 2);
        let first = list
            .iter()
            .find(|item| item.key.contains("测试 1 号"))
            .unwrap();
        assert_eq!(first.date, Date::new(2026, 12, 28).unwrap());
        let second = list
            .iter()
            .find(|item| item.key.contains("Pi 助手"))
            .unwrap();
        assert_eq!(second.date, Date::new(2026, 12, 29).unwrap());
        let _ = fs::remove_dir_all(&root);
    }

    /// 校验群聊对话按日期过滤与提示词预算跳过说明。
    /// Verifies chat-entry date filtering and the prompt budget notice.
    #[test]
    fn chat_filter_prompt_and_budget() {
        let text = "# 研发组\n\n## 2026-12-01 10:00:00 · 用户\n旧任务\n\n## 2026-12-25 09:30:00 · 用户\n新任务\n";
        let start = Date::new(2026, 12, 20).unwrap();
        let end = Date::new(2026, 12, 25).unwrap();
        let filtered = filter_chat_entries_in_range(text, start, end);
        assert!(filtered.contains("新任务"));
        assert!(!filtered.contains("旧任务"));
        let materials = vec![
            ("思维沉淀 · A/20261225/a.md".to_string(), "进展".to_string()),
            (
                "思维沉淀 · A/20261225/b.md".to_string(),
                "x".repeat(200 * 1024),
            ),
        ];
        let prompt = build_boss_prompt("展示自我", start, end, &materials).unwrap();
        assert!(prompt.contains("突出已完成成果"));
        assert!(prompt.contains("2026-12-20 ~ 2026-12-25"));
        assert!(prompt.contains("另有 1 份材料未附上"));
        let huge = vec![("超大".to_string(), "x".repeat(MAX_BOSS_INPUT_BYTES + 10))];
        assert!(build_boss_prompt("展示自我", start, end, &huge).is_err());
        assert!(build_boss_prompt("展示自我", start, end, &[]).is_err());
        let doc = render_boss_report_document(start, end, "2026-12-25 17:00:00", 1, "# 汇报\n");
        assert!(doc.contains("展示自我报告 · 2026-12-20 ~ 2026-12-25"));
    }
}
