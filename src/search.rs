//! 全局搜索辅助：轻量大小写不敏感匹配与命中摘要。
//! Lightweight helpers for global search matching and hit previews.

/// 一条搜索命中结果。
/// One search result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    /// 分组名称（对话 / 群聊 / 凝练精华 / 任务 / 思维沉淀 / 设置）。
    /// Section name (chat / group chat / skill / task / memory / settings).
    pub section: String,
    /// 命中标题。
    /// Hit title.
    pub title: String,
    /// 命中内容摘要。
    /// Short preview of the matched content.
    pub detail: String,
    /// 跳转目标编码（`bot:<id>` / `group:<id>` / `studio:<tab>` / `global`）。
    /// Encoded navigation target.
    pub target: String,
}

/// 单次搜索返回的最大命中数，避免界面膨胀。
/// Maximum number of hits returned per search.
pub const MAX_HITS: usize = 40;

/// 预处理后的搜索查询：复用同一查询匹配大量文本，避免每条消息重复转换查询大小写。
/// Prepared search query: reused across many texts so the needle is lowered only once.
pub struct Query {
    needle: String,
    /// 纯 ASCII 查询可走无分配字节比较。
    ascii: bool,
    /// 查询不含大小写字符（如纯中文 / 数字 / 标点）时直接做子串匹配。
    literal: bool,
}

impl Query {
    /// 归一化查询串；空白查询返回 `None`（不匹配任何内容）。
    /// Normalises a query; returns `None` for a blank query (matches nothing).
    pub fn new(query: &str) -> Option<Self> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return None;
        }
        let needle = trimmed.to_lowercase();
        let literal = trimmed
            .chars()
            .all(|ch| ch.to_lowercase().eq(ch.to_uppercase()));
        let ascii = needle.is_ascii();
        Some(Self {
            needle,
            ascii,
            literal,
        })
    }

    /// 大小写不敏感子串匹配。
    /// Case-insensitive substring match.
    pub fn matches(&self, text: &str) -> bool {
        if self.literal {
            return text.contains(self.needle.as_str());
        }
        if self.ascii {
            return contains_ascii_ignore_case(text.as_bytes(), self.needle.as_bytes());
        }
        text.to_lowercase().contains(self.needle.as_str())
    }
}

/// ASCII 大小写不敏感子串查找（needle 已小写且全为 ASCII）。
/// ASCII case-insensitive substring search for an already-lowercased ASCII needle.
fn contains_ascii_ignore_case(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    if haystack.len() < needle.len() {
        return false;
    }
    let first = needle[0];
    let mut start = 0usize;
    while start + needle.len() <= haystack.len() {
        match haystack[start..]
            .iter()
            .position(|b| b.eq_ignore_ascii_case(&first))
        {
            Some(offset) => {
                let pos = start + offset;
                if pos + needle.len() > haystack.len() {
                    return false;
                }
                if haystack[pos..pos + needle.len()]
                    .iter()
                    .zip(needle)
                    .all(|(a, b)| a.eq_ignore_ascii_case(b))
                {
                    return true;
                }
                start = pos + 1;
            }
            None => return false,
        }
    }
    false
}

/// 大小写不敏感子串匹配；空查询不匹配任何内容。
/// Case-insensitive substring match; an empty query matches nothing.
pub fn matches(query: &str, text: &str) -> bool {
    Query::new(query).is_some_and(|query| query.matches(text))
}

/// 把文本压成单行摘要并截取到指定字符数（单遍折叠空白，不创建中间集合）。
/// Flattens text into a single-line preview capped at `max` characters in one pass.
pub fn preview(text: &str, max: usize) -> String {
    let mut flat = String::with_capacity(text.len().min(512));
    let mut pending_space = false;
    for ch in text.chars() {
        let ch = if ch.is_control() { ' ' } else { ch };
        if ch.is_whitespace() {
            pending_space = !flat.is_empty();
        } else {
            if pending_space {
                flat.push(' ');
                pending_space = false;
            }
            flat.push(ch);
        }
    }
    if let Some((byte_index, _)) = flat.char_indices().nth(max) {
        let mut out = String::with_capacity(byte_index + '…'.len_utf8());
        out.push_str(&flat[..byte_index]);
        out.push('…');
        out
    } else {
        flat
    }
}
