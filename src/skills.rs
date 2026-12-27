use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::config::{self, Provider, clip_chars};

pub const SKILLS_VERSION: u32 = 1;

const TRANSCRIPT_MAX_MESSAGE_CHARS: usize = 3_000;
const TRANSCRIPT_MAX_TOTAL_CHARS: usize = 20_000;
const MAX_SKILL_NAME_CHARS: usize = 40;
const MAX_SKILL_DESC_CHARS: usize = 240;
const MAX_SKILL_CONTENT_CHARS: usize = 20_000;
/// Caps for freshly distilled drafts. Kept deliberately small so every Skill stays
/// compact and token-frugal when injected into future prompts.
pub const DISTILL_MAX_NAME_CHARS: usize = 20;
pub const DISTILL_MAX_DESC_CHARS: usize = 60;
pub const DISTILL_MAX_CONTENT_CHARS: usize = 800;
const MAX_TOPIC_TERMS: usize = 24;
const MAX_LOCAL_STEPS: usize = 4;
const MAX_LOCAL_POINTS: usize = 4;

/// 默认的精炼来源标记（`local`）。
/// Default `refined_by` marker (`local`).
fn default_refined_by() -> String {
    "local".to_string()
}

/// A reusable instruction package distilled from a conversation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Skill {
    pub id: String,
    pub name: String,
    pub description: String,
    /// Markdown body with the reusable instructions.
    pub content: String,
    pub source_bot: String,
    pub provider: Provider,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub message_count: usize,
    #[serde(default)]
    pub enabled: bool,
    /// `cli` when refined by the bot's CLI, `local` for the deterministic fallback.
    #[serde(default = "default_refined_by")]
    pub refined_by: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SkillsFile {
    pub version: u32,
    #[serde(default)]
    pub skills: Vec<Skill>,
}

impl Default for SkillsFile {
    /// 默认的空凝练精华存储。
    /// Default empty skills store.
    fn default() -> Self {
        SkillsFile {
            version: SKILLS_VERSION,
            skills: Vec::new(),
        }
    }
}

/// 读取 `dir/skills.json`，缺失或损坏时回退默认值。
/// Loads `skills.json` from `dir`, falling back to defaults when missing or corrupt.
pub fn load_skills(dir: &Path) -> Result<SkillsFile, String> {
    let path = dir.join("skills.json");
    match fs::read_to_string(&path) {
        Ok(text) => {
            let mut parsed: SkillsFile = serde_json::from_str(&text)
                .map_err(|e| format!("解析 {} 失败：{e}", config::shorten_home(&path)))?;
            parsed.version = SKILLS_VERSION;
            for skill in &mut parsed.skills {
                if !matches!(skill.refined_by.as_str(), "cli" | "import") {
                    skill.refined_by = "local".to_string();
                }
                sanitize_skill(skill);
            }
            Ok(parsed)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(SkillsFile::default()),
        Err(e) => Err(format!("读取 {} 失败：{e}", config::shorten_home(&path))),
    }
}

/// 把凝练精华存储原子写入 `dir/skills.json`。
/// Saves the skills store atomically to `dir/skills.json`.
pub fn save_skills(dir: &Path, file: &SkillsFile) -> Result<(), String> {
    let data = serde_json::to_string_pretty(file).map_err(|e| format!("序列化 Skill 失败：{e}"))?;
    config::write_private_json(dir, "skills.json", &data)
}

/// One message handed to the skill distiller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranscriptMessage {
    pub is_user: bool,
    pub content: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillDraft {
    pub name: String,
    pub description: String,
    pub content: String,
}

/// 移除 NUL 字符并执行凝练精华字段的长度上限。
/// Removes NUL characters and enforces length limits on a skill.
pub fn sanitize_skill(skill: &mut Skill) {
    skill.name = clip_chars(&strip_nul(skill.name.trim()), MAX_SKILL_NAME_CHARS);
    if skill.name.is_empty() {
        skill.name = "对话精炼精华".to_string();
    }
    skill.description = clip_chars(&strip_nul(skill.description.trim()), MAX_SKILL_DESC_CHARS);
    if skill.description.is_empty() {
        skill.description = "由对话精炼生成的可复用凝练精华。".to_string();
    }
    skill.content = clip_chars(&strip_nul(skill.content.trim()), MAX_SKILL_CONTENT_CHARS);
    skill.source_bot = clip_chars(&strip_nul(skill.source_bot.trim()), MAX_SKILL_NAME_CHARS);
    if skill.source_bot.is_empty() {
        skill.source_bot = "未命名机器人".to_string();
    }
}

/// 移除字符串中的 NUL 字符。
/// Removes NUL characters from `text`.
fn strip_nul(text: &str) -> String {
    text.replace('\0', "")
}

/// 折叠空白为单行并截断到 `max_chars` 字符。
/// Collapses whitespace to a single line and clips to `max_chars`.
fn compact_one_line(text: &str, max_chars: usize) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    clip_chars(&joined, max_chars)
}

/// 把对话记录格式化为精炼用的纯文本。
/// Formats the conversation transcript as plain text for distillation.
fn format_transcript(messages: &[TranscriptMessage]) -> String {
    let mut out = String::new();
    let mut used = 0usize;
    for message in messages {
        let text = message.content.trim();
        if text.is_empty() {
            continue;
        }
        let speaker = if message.is_user { "用户" } else { "助手" };
        let clipped = clip_chars(&strip_nul(text), TRANSCRIPT_MAX_MESSAGE_CHARS);
        let entry = format!("[{speaker}]\n{clipped}\n\n");
        let chars = entry.chars().count();
        if used + chars > TRANSCRIPT_MAX_TOTAL_CHARS {
            let remaining = TRANSCRIPT_MAX_TOTAL_CHARS.saturating_sub(used);
            if remaining > 32 {
                out.push_str(&clip_chars(&entry, remaining));
            }
            out.push_str("\n…（对话过长，后续内容已省略）\n");
            break;
        }
        used += chars;
        out.push_str(&entry);
    }
    out.trim().to_string()
}

/// 生成发给机器人 CLI 的 Skill 精炼提示词。
/// Prompt sent to the bot's CLI to distill the whole conversation into a skill.
pub fn build_distill_prompt(
    bot_name: &str,
    provider: Provider,
    messages: &[TranscriptMessage],
) -> String {
    build_distill_prompt_inner(bot_name, provider, messages, messages.len())
}

/// 省 token 版凝练提示词：本地先保留起始主题与最近对话，再按字符预算裁剪。
/// Budgeted distillation prompt: locally keeps the opening topic and recent turns within a char cap.
pub fn build_distill_prompt_budgeted(
    bot_name: &str,
    provider: Provider,
    messages: &[TranscriptMessage],
) -> String {
    let trimmed = crate::budget::trim_transcript(
        messages,
        crate::budget::DISTILL_MAX_MESSAGES,
        crate::budget::DISTILL_MAX_CHARS,
    );
    build_distill_prompt_inner(bot_name, provider, &trimmed, messages.len())
}

fn build_distill_prompt_inner(
    bot_name: &str,
    provider: Provider,
    messages: &[TranscriptMessage],
    original_count: usize,
) -> String {
    let transcript = format_transcript(messages);
    let mut prompt = String::new();
    prompt.push_str("你是一个凝练精华提炼助手。请把下面用户与助手之间的对话（机器人「");
    prompt.push_str(bot_name);
    prompt.push_str("」，CLI：");
    prompt.push_str(provider.label());
    prompt.push_str("）精炼成一个精简、可复用的凝练精华（Skill）。\n\n");
    prompt.push_str("只输出一个 JSON 对象，不要输出 JSON 之外的任何文字。格式：\n");
    prompt.push_str("{\"name\":\"凝练精华名称（不超过 16 字）\",\"description\":\"一句话说明用途（不超过 50 字）\",\"content\":\"Markdown 正文（不超过 600 字）\"}\n\n");
    prompt.push_str("要求：\n");
    prompt.push_str(
        "1. 以对话最开始用户的请求为凝练精华主题，只提炼与这个主题直接相关的方法、结论和步骤；\n",
    );
    prompt.push_str("2. 剔除与起始主题无关的内容：寒暄、跑题、临时插入的其他问题、重复解释、过程日志与报错、未采用的方案都不要写入；\n");
    prompt.push_str("3. content 尽量精简以节省 token：只写「## 适用场景」（一句话）、「## 步骤」（不超过 5 条，每条一句话）、「## 要点」（不超过 3 条）；不复述对话、不编造、不写客套话和不必要的示例；\n");
    prompt.push_str("4. 使用简体中文；若后续消息与起始主题无关，直接忽略；\n");
    prompt.push_str(
        "5. 确保输出是合法 JSON（换行写成 \\n，引号正确转义），整个 JSON 尽量不超过 800 字。\n\n",
    );
    prompt.push_str(&format!(
        "对话如下（共 {} 条消息，已发送 {} 条）：\n",
        original_count,
        messages.len()
    ));
    prompt.push_str(&transcript);
    prompt.push('\n');
    prompt
}

/// 在文本中找到第一个括号平衡的顶层 JSON 对象。
/// Finds the first balanced top-level JSON object in `text`.
fn extract_json_object(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escape = false;
    for (index, byte) in bytes.iter().enumerate().skip(start) {
        if in_string {
            if escape {
                escape = false;
            } else if *byte == b'\\' {
                escape = true;
            } else if *byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match *byte {
            b'"' => in_string = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&text[start..=index]);
                }
            }
            _ => {}
        }
    }
    None
}

#[derive(Deserialize)]
struct RawDraft {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    content: Option<String>,
}

/// 把 CLI 输出解析为清洗后的凝练精华草稿（支持纯 JSON、围栏 JSON 或夹杂说明文字）。
/// Parses CLI output into a sanitized draft: plain JSON, fenced JSON, or JSON surrounded by explanatory text; `None` when unusable.
pub fn parse_skill_draft(output: &str) -> Option<SkillDraft> {
    let object = extract_json_object(output)?;
    let raw: RawDraft = serde_json::from_str(object).ok()?;
    let content = strip_nul(raw.content.unwrap_or_default().trim());
    let content = clip_chars(&content, DISTILL_MAX_CONTENT_CHARS);
    if content.trim().is_empty() {
        return None;
    }
    let mut name = strip_nul(raw.name.unwrap_or_default().trim());
    name = clip_chars(&name, DISTILL_MAX_NAME_CHARS);
    if name.is_empty() {
        name = "对话精炼精华".to_string();
    }
    let mut description = strip_nul(raw.description.unwrap_or_default().trim());
    description = clip_chars(&description, DISTILL_MAX_DESC_CHARS);
    if description.is_empty() {
        description = "由对话精炼生成的可复用凝练精华。".to_string();
    }
    Some(SkillDraft {
        name,
        description,
        content,
    })
}

/// 把列表行规范化为候选条目，不符合时返回 `None`。
/// Normalises a bullet / list line into a candidate item, or `None`.
fn bullet_candidate(line: &str, max_chars: usize) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut chars = trimmed.chars();
    let first = chars.next()?;
    let rest: String = chars.collect();
    let candidate = if matches!(first, '-' | '*' | '•' | '·') {
        rest.trim_start().to_string()
    } else if first.is_ascii_digit() {
        let mut digits_end = first.len_utf8();
        for (offset, ch) in rest.char_indices() {
            if ch.is_ascii_digit() {
                digits_end += ch.len_utf8();
            } else {
                let _ = offset;
                break;
            }
        }
        if digits_end >= trimmed.len() {
            return None;
        }
        let after = &trimmed[digits_end..];
        let marker = after.chars().next()?;
        if !matches!(marker, '.' | ')' | '、') {
            return None;
        }
        after[marker.len_utf8()..].trim_start().to_string()
    } else {
        return None;
    };
    if candidate.chars().count() < 6 {
        return None;
    }
    Some(compact_one_line(&candidate, max_chars))
}

const EN_STOPWORDS: &[&str] = &[
    "about", "after", "again", "all", "also", "and", "any", "are", "because", "been", "before",
    "being", "between", "both", "but", "can", "could", "did", "does", "doing", "done", "each",
    "few", "for", "from", "had", "has", "have", "help", "here", "hi", "hello", "how", "into",
    "its", "just", "let", "like", "make", "more", "most", "need", "not", "now", "off", "ok",
    "okay", "one", "only", "other", "our", "out", "over", "own", "please", "same", "should",
    "some", "such", "than", "that", "the", "their", "them", "then", "there", "these", "they",
    "this", "those", "through", "too", "under", "use", "used", "using", "very", "want", "was",
    "were", "what", "when", "where", "which", "while", "who", "why", "will", "with", "would",
    "you", "your", "yours", "thank", "thanks",
];

/// 判断字符是否为 CJK 汉字。
/// Whether the character is a CJK ideograph.
fn is_cjk(ch: char) -> bool {
    matches!(ch as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF)
}

/// 判断字符是否为中文停用词（的、了、是…）。
/// Whether the character is a common Chinese stop character.
fn is_cjk_stop(ch: char) -> bool {
    matches!(
        ch,
        '的' | '了'
            | '吗'
            | '呢'
            | '吧'
            | '啊'
            | '呀'
            | '哦'
            | '嗯'
            | '着'
            | '过'
            | '得'
            | '地'
            | '我'
            | '你'
            | '您'
            | '他'
            | '她'
            | '它'
            | '们'
            | '咱'
            | '这'
            | '那'
            | '哪'
            | '谁'
            | '什'
            | '么'
            | '怎'
            | '样'
            | '然'
            | '是'
            | '在'
            | '有'
            | '没'
            | '不'
            | '也'
            | '都'
            | '就'
            | '还'
            | '很'
            | '太'
            | '再'
            | '又'
            | '才'
            | '只'
            | '和'
            | '与'
            | '及'
            | '或'
            | '跟'
            | '而'
            | '但'
            | '却'
            | '因'
            | '为'
            | '所'
            | '以'
            | '于'
            | '之'
            | '其'
            | '把'
            | '被'
            | '让'
            | '给'
            | '对'
            | '向'
            | '从'
            | '到'
            | '按'
            | '要'
            | '会'
            | '能'
            | '可'
            | '应'
            | '该'
            | '想'
            | '需'
            | '请'
            | '帮'
            | '谢'
            | '一'
            | '个'
            | '些'
            | '种'
            | '次'
            | '并'
            | '出'
            | '来'
            | '去'
            | '先'
            | '等'
            | '若'
            | '则'
            | '如'
    )
}

#[derive(Default)]
struct TopicTerms {
    words: Vec<String>,
    bigrams: Vec<String>,
    chars: Vec<char>,
}

/// 把一个英文术语记录到主题词表。
/// Records one English term into the topic table.
fn push_english_word(word: &str, terms: &mut TopicTerms, cap: usize) {
    if word.chars().count() < 2
        || !word.chars().any(|ch| ch.is_ascii_alphabetic())
        || EN_STOPWORDS.contains(&word)
        || terms.words.iter().any(|existing| existing == word)
        || terms.words.len() >= cap
    {
        return;
    }
    terms.words.push(word.to_string());
}

/// 从文本中提取主题词（中文二元组 / 英文单词）。
/// Extracts topic terms (CJK bigrams / English words) from text.
fn extract_terms(text: &str, cap: usize) -> TopicTerms {
    let mut terms = TopicTerms::default();
    let mut word = String::new();
    let mut prev_cjk: Option<char> = None;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            word.push(ch.to_ascii_lowercase());
            prev_cjk = None;
            continue;
        }
        if !word.is_empty() {
            push_english_word(&word, &mut terms, cap);
            word.clear();
        }
        if is_cjk(ch) && !is_cjk_stop(ch) {
            if terms.chars.len() < cap && !terms.chars.contains(&ch) {
                terms.chars.push(ch);
            }
            if let Some(prev) = prev_cjk {
                let mut bigram = String::new();
                bigram.push(prev);
                bigram.push(ch);
                if terms.bigrams.len() < cap && !terms.bigrams.contains(&bigram) {
                    terms.bigrams.push(bigram);
                }
            }
            prev_cjk = Some(ch);
        } else {
            prev_cjk = None;
        }
    }
    if !word.is_empty() {
        push_english_word(&word, &mut terms, cap);
    }
    terms
}

/// Lightweight keyword profile of the conversation's opening request. Used by the
/// deterministic fallback to discard messages unrelated to the initial topic.
struct TopicFilter {
    terms: TopicTerms,
    active: bool,
}

impl TopicFilter {
    /// 从样本文本构建主题过滤器。
    /// Builds a topic filter from a text sample.
    fn from_text(text: &str) -> Self {
        let terms = extract_terms(text, MAX_TOPIC_TERMS);
        let active =
            !terms.words.is_empty() || !terms.bigrams.is_empty() || !terms.chars.is_empty();
        TopicFilter { terms, active }
    }

    /// 判断文本是否与过滤器共享任意主题词。
    /// Whether `text` shares any term with the filter.
    fn matches(&self, text: &str) -> bool {
        if !self.active {
            return true;
        }
        let other = extract_terms(text, usize::MAX);
        let word_hits = self
            .terms
            .words
            .iter()
            .filter(|word| other.words.iter().any(|other_word| other_word == *word))
            .count();
        if word_hits > 0 {
            return true;
        }
        let bigram_hits = self
            .terms
            .bigrams
            .iter()
            .filter(|bigram| {
                other
                    .bigrams
                    .iter()
                    .any(|other_bigram| other_bigram == *bigram)
            })
            .count();
        if bigram_hits > 0 {
            return true;
        }
        let char_hits = self
            .terms
            .chars
            .iter()
            .filter(|ch| other.chars.contains(*ch))
            .count();
        char_hits >= 2
    }
}

/// 确定性本地精炼（不调用外部进程），CLI 不可用、失败或输出无法解析时使用。
/// Deterministic local distillation used when the CLI is unavailable, fails, or returns output that cannot be parsed; never calls external processes.
pub fn local_distill(
    bot_name: &str,
    provider: Provider,
    messages: &[TranscriptMessage],
) -> SkillDraft {
    let user_positions: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, message)| message.is_user && !message.content.trim().is_empty())
        .map(|(index, _)| index)
        .collect();

    // Topic anchor: the earliest user message that yields usable keywords.
    let mut anchor_pos: Option<usize> = user_positions.first().copied();
    let mut filter = TopicFilter::from_text(
        anchor_pos
            .map(|index| messages[index].content.as_str())
            .unwrap_or(""),
    );
    for &position in &user_positions {
        let candidate = TopicFilter::from_text(messages[position].content.trim());
        if candidate.active {
            anchor_pos = Some(position);
            filter = candidate;
            break;
        }
    }
    let anchor_text = anchor_pos
        .map(|index| messages[index].content.trim())
        .filter(|text| !text.is_empty());

    let name = match anchor_text {
        Some(text) => {
            let snippet = compact_one_line(text, 14);
            if snippet.is_empty() {
                "对话精炼".to_string()
            } else {
                clip_chars(&format!("对话精炼：{snippet}"), DISTILL_MAX_NAME_CHARS)
            }
        }
        None => "对话精炼".to_string(),
    };

    let description = clip_chars(
        &format!(
            "从与「{bot_name}」的 {} 条对话消息（{}）中精炼生成的可复用凝练精华。",
            messages.len(),
            provider.label()
        ),
        DISTILL_MAX_DESC_CHARS,
    );

    let mut content = String::new();
    content.push_str("## 适用场景\n");
    match anchor_text {
        Some(text) => content.push_str(&format!("{}\n", compact_one_line(text, 80))),
        None => content.push_str("（对话中没有明确的用户请求）\n"),
    }

    // Follow-up user messages are kept as steps only when they stay on topic.
    let mut steps: Vec<String> = Vec::new();
    for &position in &user_positions {
        if Some(position) == anchor_pos {
            continue;
        }
        let text = messages[position].content.trim();
        if !filter.matches(text) {
            continue;
        }
        let compact = compact_one_line(text, 70);
        if compact.is_empty() || steps.contains(&compact) {
            continue;
        }
        steps.push(compact);
        if steps.len() >= MAX_LOCAL_STEPS {
            break;
        }
    }
    if !steps.is_empty() {
        content.push_str("\n## 步骤\n");
        for (index, step) in steps.iter().enumerate() {
            content.push_str(&format!("{}. {step}\n", index + 1));
        }
    }

    // Assistant points: direct replies to the anchor are always on topic; any later
    // reply must still share terms with the anchor, so off-topic chatter is dropped.
    let next_user_after_anchor = anchor_pos
        .map(|anchor| {
            messages
                .iter()
                .enumerate()
                .skip(anchor + 1)
                .find(|(_, message)| message.is_user)
                .map(|(index, _)| index)
                .unwrap_or(messages.len())
        })
        .unwrap_or(0);
    let mut points: Vec<String> = Vec::new();
    let mut saw_assistant = false;
    'assistant: for (index, message) in messages.iter().enumerate() {
        if message.is_user {
            continue;
        }
        let text = message.content.trim();
        if text.is_empty() {
            continue;
        }
        saw_assistant = true;
        let direct_reply = match anchor_pos {
            Some(anchor) => index > anchor && index < next_user_after_anchor,
            None => false,
        };
        if !direct_reply && !filter.matches(text) {
            continue;
        }
        let mut found_bullet = false;
        for line in text.lines() {
            if let Some(candidate) = bullet_candidate(line, 70) {
                found_bullet = true;
                if !points.contains(&candidate) {
                    points.push(candidate);
                    if points.len() >= MAX_LOCAL_POINTS {
                        break 'assistant;
                    }
                }
            }
        }
        if !found_bullet {
            let excerpt = compact_one_line(text, 70);
            if !excerpt.is_empty() && !points.contains(&excerpt) {
                points.push(excerpt);
                if points.len() >= MAX_LOCAL_POINTS {
                    break 'assistant;
                }
            }
        }
    }

    content.push_str("\n## 要点\n");
    if points.is_empty() {
        if saw_assistant {
            content.push_str("- 未找到与起始请求直接相关的助手要点。\n");
        } else {
            content.push_str("- 对话中暂无助手回复，可补充步骤与结论。\n");
        }
    } else {
        for point in &points {
            content.push_str(&format!("- {point}\n"));
        }
    }

    SkillDraft {
        name: clip_chars(&strip_nul(&name), DISTILL_MAX_NAME_CHARS),
        description: clip_chars(&strip_nul(&description), DISTILL_MAX_DESC_CHARS),
        content: clip_chars(&strip_nul(&content), DISTILL_MAX_CONTENT_CHARS),
    }
}

/// 从草稿构建一个持久化 Skill。
/// Builds a persisted skill from a draft.
pub fn make_skill(
    source_bot: &str,
    provider: Provider,
    messages: &[TranscriptMessage],
    draft: SkillDraft,
    refined_by: &str,
) -> Skill {
    let created_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let mut skill = Skill {
        id: config::new_session_id(),
        name: draft.name,
        description: draft.description,
        content: draft.content,
        source_bot: source_bot.to_string(),
        provider,
        created_at,
        message_count: messages.len(),
        enabled: false,
        refined_by: if refined_by == "cli" { "cli" } else { "local" }.to_string(),
    };
    sanitize_skill(&mut skill);
    skill
}

/// 为全部启用 Skill 生成注入到运行中的指令块（没有则 `None`）。
/// Instruction block injected into runs for all enabled skills, if any.
pub fn instruction_block(skills: &[Skill]) -> Option<String> {
    render_instruction_block(skills.iter().filter(|skill| skill.enabled))
}

/// 为当前对话勾选且启用的 Skill 生成指令块。
/// Instruction block injected into runs for the enabled skills the user picked for the current conversation.
pub fn instruction_block_for(skills: &[Skill], selected_ids: &[String]) -> Option<String> {
    render_instruction_block(
        skills
            .iter()
            .filter(|skill| skill.enabled && selected_ids.iter().any(|id| id == &skill.id)),
    )
}

/// 把选中的 Skill 渲染为合并后的指令文本。
/// Renders the combined instruction block for the chosen skills.
fn render_instruction_block<'a>(mut chosen: impl Iterator<Item = &'a Skill>) -> Option<String> {
    let mut block = String::new();
    let mut any = false;
    for skill in chosen.by_ref() {
        if !any {
            any = true;
            block.push_str("# 已启用的 Skills\n\n");
            block.push_str("以下为本机已启用且被选入当前对话的 Skills，按需参考；若与当前请求冲突，以当前请求为准。\n");
        }
        block.push_str(&format!("\n## {}\n\n", skill.name.trim()));
        if !skill.description.trim().is_empty() {
            block.push_str(skill.description.trim());
            block.push_str("\n\n");
        }
        block.push_str(skill.content.trim());
        block.push('\n');
    }
    if !any {
        return None;
    }
    Some(strip_nul(&block))
}

/// 返回 Skill 缓存目录（默认 `~/.isme/skill`，`ISME_SKILL_CACHE_DIR` 可覆盖）。
/// Cache directory where every known skill is materialised as `<slug>/SKILL.md`; defaults to `~/.isme/skill`, `ISME_SKILL_CACHE_DIR` overrides it for tests.
pub fn skill_cache_dir() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("ISME_SKILL_CACHE_DIR").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    let home = config::home_dir().ok_or_else(|| "无法确定 HOME 目录".to_string())?;
    Ok(home.join(".isme").join("skill"))
}

/// 把凝练精华名称清洗为安全的目录名片段。
/// Sanitises a skill name into a safe directory-name stem.
fn safe_dir_stem(name: &str) -> String {
    let mut out = String::new();
    for ch in name.trim().chars() {
        if ch.is_control()
            || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            || ch.is_whitespace()
        {
            if !out.ends_with('-') {
                out.push('-');
            }
        } else {
            out.push(ch);
        }
    }
    let trimmed = out.trim_matches('-').trim_matches('.');
    let clipped: String = trimmed.chars().take(32).collect();
    if clipped.is_empty() {
        "skill".to_string()
    } else {
        clipped
    }
}

/// 取 ID 的前 8 个安全字符。
/// First 8 safe characters of an id.
fn short_id(id: &str) -> String {
    let hex: String = id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(8)
        .collect();
    if hex.is_empty() {
        "local".to_string()
    } else {
        hex
    }
}

/// 返回凝练精华在缓存中使用的目录名。
/// Directory name used inside the cache for a skill.
pub fn cache_entry_name(skill: &Skill) -> String {
    format!("{}-{}", safe_dir_stem(&skill.name), short_id(&skill.id))
}

/// 把字符串格式化为 YAML 双引号标量。
/// Formats a string as a double-quoted YAML scalar.
fn yaml_scalar(text: &str) -> String {
    let single = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let escaped = single.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

/// 把 Skill 渲染为标准带 YAML frontmatter 的 `SKILL.md`。
/// Renders a skill as a standard `SKILL.md` with YAML frontmatter.
pub fn render_skill_markdown(skill: &Skill) -> String {
    format!(
        "---\nname: {}\ndescription: {}\n---\n\n{}\n",
        yaml_scalar(&skill.name),
        yaml_scalar(&skill.description),
        skill.content.trim()
    )
}

/// 把所有 Skill 写入缓存目录并清理不再对应的过期目录。
/// Writes every skill into the cache directory (default `~/.isme/skill`) and removes stale managed entries that no longer correspond to a skill.
pub fn sync_skill_cache(skills: &[Skill]) -> Result<PathBuf, String> {
    let root = skill_cache_dir()?;
    sync_skill_cache_at(&root, skills)?;
    Ok(root)
}

/// 在指定根目录下同步 Skill 缓存并清理过期条目。
/// Syncs the skill cache under `root`, pruning stale managed entries.
fn sync_skill_cache_at(root: &Path, skills: &[Skill]) -> Result<(), String> {
    fs::create_dir_all(root)
        .map_err(|e| format!("创建缓存目录 {} 失败：{e}", config::shorten_home(root)))?;
    let mut keep: HashSet<String> = HashSet::new();
    for skill in skills {
        let entry = cache_entry_name(skill);
        let dir = root.join(&entry);
        fs::create_dir_all(&dir)
            .map_err(|e| format!("创建凝练精华目录 {} 失败：{e}", config::shorten_home(&dir)))?;
        fs::write(dir.join("SKILL.md"), render_skill_markdown(skill)).map_err(|e| {
            format!(
                "写入 {} 失败：{e}",
                config::shorten_home(&dir.join("SKILL.md"))
            )
        })?;
        let _ = fs::write(dir.join(".isme-skill"), &skill.id);
        keep.insert(entry);
    }
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if keep.contains(&name) {
                continue;
            }
            // Only prune directories this app created, leaving anything else untouched.
            if path.join(".isme-skill").exists() {
                let _ = fs::remove_dir_all(&path);
            }
        }
    }
    Ok(())
}

/// 去掉 YAML 标量的引号并反转义。
/// Unquotes and unescapes a YAML scalar value.
fn unquote_yaml(value: &str) -> String {
    let v = value.trim();
    if v.len() >= 2 {
        let bytes = v.as_bytes();
        if (bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\'')
        {
            let inner = &v[1..v.len() - 1];
            return inner.replace("\\\"", "\"").replace("\\'", "'").to_string();
        }
    }
    v.to_string()
}

/// 把 `SKILL.md`（或普通 Markdown）解析为草稿：支持 frontmatter 的 `name` / `description`，否则从首个标题与段落推导。
/// Parses a `SKILL.md` (or plain markdown) file into a draft, using YAML frontmatter `name` / `description` or deriving them from the first heading and paragraph.
pub fn parse_skill_markdown(text: &str, fallback_name: &str) -> SkillDraft {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let body_text = normalized.trim();
    let mut name = String::new();
    let mut description = String::new();
    let mut content = body_text.to_string();
    if let Some(rest) = body_text.strip_prefix("---\n")
        && let Some(end) = rest.find("\n---")
    {
        let front = &rest[..end];
        let after = &rest[end + 4..];
        let after = after.strip_prefix('\n').unwrap_or(after);
        for line in front.lines() {
            if let Some((key, value)) = line.split_once(':') {
                match key.trim().to_ascii_lowercase().as_str() {
                    "name" => name = unquote_yaml(value),
                    "description" => description = unquote_yaml(value),
                    _ => {}
                }
            }
        }
        if !after.trim().is_empty() {
            content = after.trim().to_string();
        } else {
            content = rest[end + 4..].trim().to_string();
        }
    }
    if name.trim().is_empty() || description.trim().is_empty() {
        let mut first_para: Option<String> = None;
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("```") {
                if first_para.is_some() {
                    break;
                }
                continue;
            }
            if name.trim().is_empty()
                && let Some(heading) = trimmed.strip_prefix('#')
            {
                let heading = heading.trim_start_matches('#').trim();
                if !heading.is_empty() {
                    name = heading.to_string();
                }
            }
            if first_para.is_none() {
                first_para = Some(trimmed.to_string());
            }
        }
        if description.trim().is_empty() {
            description = first_para.unwrap_or_default();
        }
        if name.trim().is_empty() {
            // First markdown heading wins even when it was skipped above.
            for line in content.lines() {
                if let Some(heading) = line.trim().strip_prefix('#') {
                    let heading = heading.trim_start_matches('#').trim();
                    if !heading.is_empty() {
                        name = heading.to_string();
                        break;
                    }
                }
            }
        }
    }
    if name.trim().is_empty() {
        name = fallback_name.to_string();
    }
    if name.trim().is_empty() {
        name = "导入凝练精华".to_string();
    }
    let mut skill = Skill {
        id: config::new_session_id(),
        name,
        description,
        content,
        source_bot: fallback_name.to_string(),
        provider: Provider::Pi,
        created_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        message_count: 0,
        enabled: false,
        refined_by: "import".to_string(),
    };
    if skill.content.trim().is_empty() {
        skill.content = skill.description.clone();
    }
    sanitize_skill(&mut skill);
    SkillDraft {
        name: skill.name,
        description: skill.description,
        content: skill.content,
    }
}

/// 从单个导入文件构建 Skill，失败时返回 `None`。
/// Builds a skill from one imported markdown file, or `None` on failure.
fn imported_skill_from_file(path: &Path, fallback_name: &str, provider: Provider) -> Option<Skill> {
    let text = fs::read_to_string(path).ok()?;
    if text.trim().is_empty() {
        return None;
    }
    let draft = parse_skill_markdown(&text, fallback_name);
    let mut skill = Skill {
        id: config::new_session_id(),
        name: draft.name,
        description: draft.description,
        content: draft.content,
        source_bot: fallback_name.to_string(),
        provider,
        created_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        message_count: 0,
        enabled: false,
        refined_by: "import".to_string(),
    };
    sanitize_skill(&mut skill);
    Some(skill)
}

/// 导入一个或多个外部 `*.md` 凝练精华文件并解析为 Skill 列表。
/// Imports one or more external `*.md` skill files, parsing each with `parse_skill_markdown`.
pub fn import_skills_from_files(
    paths: &[PathBuf],
    provider: Provider,
) -> Result<Vec<Skill>, String> {
    if paths.is_empty() {
        return Err("未选择要导入的 Skill 文件".to_string());
    }
    let mut skills: Vec<Skill> = Vec::new();
    for path in paths {
        if !path.is_file() {
            return Err(format!("文件不存在：{}", config::shorten_home(path)));
        }
        let is_md = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("md"));
        if !is_md {
            return Err(format!(
                "仅支持导入 .md 文件：{}",
                config::shorten_home(path)
            ));
        }
        let fallback = path
            .file_stem()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| "导入凝练精华".to_string());
        match imported_skill_from_file(path, &fallback, provider) {
            Some(skill) => skills.push(skill),
            None => {
                return Err(format!(
                    "读取失败或文件内容为空：{}",
                    config::shorten_home(path)
                ));
            }
        }
    }
    Ok(skills)
}

/// 把 Unix 秒级时间戳格式化为 UTC `YYYY-MM-DD`。
/// Formats a Unix timestamp (seconds) as a UTC `YYYY-MM-DD` date without extra crates.
pub fn format_date(unix_secs: u64) -> String {
    let z = (unix_secs / 86_400) as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 验证截断遵守多字节字符边界。
    /// Checks that clipping respects multi-byte character boundaries.
    #[test]
    fn clip_respects_char_boundaries() {
        assert_eq!(clip_chars("你好世界", 3), "你好…");
        assert_eq!(clip_chars("abc", 10), "abc");
        assert_eq!(clip_chars("abc", 0), "");
    }

    /// 验证日期格式化与已知时间戳一致。
    /// Checks date formatting against known timestamps.
    #[test]
    fn format_date_matches_known_dates() {
        assert_eq!(format_date(0), "1970-01-01");
        assert_eq!(format_date(1_700_000_000), "2023-11-14");
    }

    /// 验证本地精炼会过滤无关轮次并保持精简。
    /// Checks that local distillation drops unrelated turns and stays compact.
    #[test]
    fn local_distill_drops_unrelated_turns_and_stays_compact() {
        let messages = vec![
            TranscriptMessage {
                is_user: true,
                content: "帮我整理发布步骤".to_string(),
            },
            TranscriptMessage {
                is_user: false,
                content: "1. 先运行完整测试\n2. 再打版本 tag".to_string(),
            },
            TranscriptMessage {
                is_user: true,
                content: "顺便问下明天天气怎么样".to_string(),
            },
            TranscriptMessage {
                is_user: false,
                content: "明天晴，气温 20 度。".to_string(),
            },
            TranscriptMessage {
                is_user: true,
                content: "帮我整理发布步骤的检查清单".to_string(),
            },
            TranscriptMessage {
                is_user: false,
                content: "发布前确认版本号与变更日志。".to_string(),
            },
        ];
        let draft = local_distill("Pi 助手", Provider::Pi, &messages);
        assert!(draft.content.contains("先运行完整测试"));
        assert!(draft.content.contains("发布前确认版本号与变更日志"));
        assert!(draft.content.contains("## 步骤"));
        assert!(!draft.content.contains("天气"));
        assert!(!draft.content.contains("气温"));
        assert!(!draft.content.contains("原始对话摘录"));
        assert!(draft.content.chars().count() <= DISTILL_MAX_CONTENT_CHARS);
        assert!(draft.name.chars().count() <= DISTILL_MAX_NAME_CHARS);
    }

    /// 验证 frontmatter 解析与凝练精华文件导入。
    /// Checks frontmatter parsing and skill file import.
    #[test]
    fn parse_frontmatter_and_import_files() {
        let root = std::env::temp_dir().join(format!("isme_skill_import_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let front_file = root.join("launch-check.md");
        fs::write(
            &front_file,
            "---\nname: \"发布检查\"\ndescription: 跑测试再打 tag\n---\n\n## 步骤\n1. 跑测试\n",
        )
        .unwrap();
        let plain_file = root.join("plain.md");
        fs::write(&plain_file, "# 周报整理\n\n把本周改动汇总成周报。\n").unwrap();
        let imported =
            import_skills_from_files(&[front_file.clone(), plain_file.clone()], Provider::Pi)
                .unwrap();
        assert_eq!(imported.len(), 2);
        let front = imported
            .iter()
            .find(|s| s.name == "发布检查")
            .expect("frontmatter skill");
        assert_eq!(front.description, "跑测试再打 tag");
        assert!(front.content.contains("跑测试"));
        assert_eq!(front.refined_by, "import");
        let plain = imported
            .iter()
            .find(|s| s.name == "周报整理")
            .expect("plain md skill");
        assert!(plain.content.contains("汇总成周报"));
        let rendered = render_skill_markdown(front);
        let reparsed = parse_skill_markdown(&rendered, "fallback");
        assert_eq!(reparsed.name, "发布检查");
        assert_eq!(reparsed.description, "跑测试再打 tag");
        let not_md = root.join("notes.txt");
        fs::write(&not_md, "hello").unwrap();
        assert!(import_skills_from_files(&[not_md], Provider::Pi).is_err());
        assert!(import_skills_from_files(std::slice::from_ref(&root), Provider::Pi).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    /// 验证指令块只包含勾选且启用的 Skill。
    /// Checks that the instruction block only includes chosen, enabled skills.
    #[test]
    fn selected_instruction_block_only_includes_chosen_enabled_skills() {
        let make = |id: &str, name: &str, enabled: bool| Skill {
            id: id.to_string(),
            name: name.to_string(),
            description: String::new(),
            content: format!("{name}正文"),
            source_bot: "外部导入".to_string(),
            provider: Provider::Pi,
            created_at: 0,
            message_count: 0,
            enabled,
            refined_by: "import".to_string(),
        };
        let a = make("a", "凝练精华甲", true);
        let b = make("b", "凝练精华乙", true);
        let c = make("c", "凝练精华丙", false);
        let all = vec![a, b, c];
        let only_b = instruction_block_for(&all, &["b".to_string()]).expect("selected block");
        assert!(only_b.contains("凝练精华乙正文"));
        assert!(!only_b.contains("凝练精华甲正文"));
        assert!(!only_b.contains("凝练精华丙正文"));
        assert!(instruction_block_for(&all, &["c".to_string()]).is_none());
        assert!(instruction_block_for(&all, &[]).is_none());
    }

    /// 验证缓存同步会写入当前 Skill 并清理过期目录。
    /// Checks that cache sync writes current skills and prunes stale directories.
    #[test]
    fn sync_cache_writes_and_prunes_managed_skill_dirs() {
        let root = std::env::temp_dir().join(format!("isme_skill_cache_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let mut skill = Skill {
            id: "abcdef123456".to_string(),
            name: "测试/凝练精华".to_string(),
            description: "说明".to_string(),
            content: "正文".to_string(),
            source_bot: "外部导入".to_string(),
            provider: Provider::Pi,
            created_at: 0,
            message_count: 0,
            enabled: true,
            refined_by: "import".to_string(),
        };
        sanitize_skill(&mut skill);
        sync_skill_cache_at(&root, std::slice::from_ref(&skill)).unwrap();
        let dir = root.join(cache_entry_name(&skill));
        let text = fs::read_to_string(dir.join("SKILL.md")).unwrap();
        assert!(text.contains("name: \"测试/凝练精华\""));
        assert!(text.contains("正文"));
        sync_skill_cache_at(&root, &[]).unwrap();
        assert!(!dir.exists());
        let _ = fs::remove_dir_all(&root);
    }

    /// 验证凝练精华草稿解析与紧凑字段截断。
    /// Checks draft parsing and compact field clipping.
    #[test]
    fn parse_skill_draft_clips_compact_fields() {
        let raw = format!(
            "{{\"name\":\"{}\",\"description\":\"{}\",\"content\":\"{}\"}}",
            "名".repeat(60),
            "述".repeat(200),
            "文".repeat(4_000)
        );
        let draft = parse_skill_draft(&raw).expect("draft");
        assert_eq!(draft.name.chars().count(), DISTILL_MAX_NAME_CHARS);
        assert_eq!(draft.description.chars().count(), DISTILL_MAX_DESC_CHARS);
        assert_eq!(draft.content.chars().count(), DISTILL_MAX_CONTENT_CHARS);
    }
}
