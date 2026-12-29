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

/// 大小写不敏感子串匹配；空查询不匹配任何内容。
/// Case-insensitive substring match; an empty query matches nothing.
pub fn matches(query: &str, text: &str) -> bool {
    let query = query.trim();
    if query.is_empty() {
        return false;
    }
    text.to_lowercase().contains(&query.to_lowercase())
}

/// 把文本压成单行摘要并截取到指定字符数。
/// Flattens text into a single-line preview capped at `max` characters.
pub fn preview(text: &str, max: usize) -> String {
    let flat: String = text
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    let trimmed = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    if trimmed.chars().count() <= max {
        return trimmed;
    }
    let out: String = trimmed.chars().take(max).collect();
    format!("{out}…")
}
