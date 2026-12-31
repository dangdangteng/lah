//! 轻量 Markdown 块解析：用于对话区低内存渲染，不引入第三方依赖。
//! Minimal Markdown block parser for low-memory chat rendering, with no new dependencies.

/// 单条消息最多解析的块数，防止超长输出拖慢界面。
/// Maximum number of blocks parsed per message to keep rendering bounded.
pub const MAX_BLOCKS: usize = 240;
/// 单个代码块最多保留的字符数。
/// Maximum characters kept in one code block.
pub const MAX_CODE_CHARS: usize = 16_000;

/// 一个 Markdown 块。
/// One Markdown block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// 标题（level 1–6）与正文。
    /// Heading level (1-6) and text.
    Heading { level: usize, text: String },
    /// 无序 / 有序列表项。
    /// Bullet or numbered list item.
    Bullet(String),
    /// 引用行。
    /// Blockquote line.
    Quote(String),
    /// 围栏代码块内容。
    /// Fenced code block body.
    Code(String),
    /// 水平分隔线。
    /// Horizontal rule.
    Rule,
    /// 普通段落。
    /// Plain paragraph.
    Paragraph(String),
}

/// 把一段 Markdown 文本解析为有界块列表。
/// Parses Markdown text into a bounded list of blocks.
pub fn parse(text: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut paragraph = String::new();
    let mut code = String::new();
    let mut in_code = false;
    let mut fence = "";

    let flush_paragraph = |blocks: &mut Vec<Block>, paragraph: &mut String| {
        let trimmed = paragraph.trim();
        if !trimmed.is_empty() {
            blocks.push(Block::Paragraph(trimmed.to_string()));
        }
        paragraph.clear();
    };

    for raw in text.lines() {
        if blocks.len() >= MAX_BLOCKS {
            break;
        }
        let line = raw.trim_end();
        let trimmed = line.trim();
        if !in_code && (trimmed.starts_with("```") || trimmed.starts_with("~~~")) {
            flush_paragraph(&mut blocks, &mut paragraph);
            in_code = true;
            fence = if trimmed.starts_with("```") {
                "```"
            } else {
                "~~~"
            };
            continue;
        }
        if in_code {
            if trimmed.starts_with(fence) {
                blocks.push(Block::Code(code.trim_end_matches('\n').to_string()));
                code.clear();
                in_code = false;
                fence = "";
            } else if code.len() < MAX_CODE_CHARS {
                if !code.is_empty() {
                    code.push('\n');
                }
                code.push_str(line);
            }
            continue;
        }
        if trimmed.is_empty() {
            flush_paragraph(&mut blocks, &mut paragraph);
            continue;
        }
        let heading = trimmed.trim_start_matches('#');
        let heading_level = trimmed.len() - heading.len();
        if (1..=6).contains(&heading_level) && heading.starts_with(' ') {
            flush_paragraph(&mut blocks, &mut paragraph);
            blocks.push(Block::Heading {
                level: heading_level,
                text: heading.trim().to_string(),
            });
        } else if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            flush_paragraph(&mut blocks, &mut paragraph);
            blocks.push(Block::Rule);
        } else if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            flush_paragraph(&mut blocks, &mut paragraph);
            blocks.push(Block::Bullet(rest.trim().to_string()));
        } else if let Some(rest) = trimmed.strip_prefix("> ") {
            flush_paragraph(&mut blocks, &mut paragraph);
            blocks.push(Block::Quote(rest.trim().to_string()));
        } else {
            if !paragraph.is_empty() {
                paragraph.push('\n');
            }
            paragraph.push_str(trimmed);
        }
    }
    if in_code && !code.is_empty() {
        blocks.push(Block::Code(code.trim_end_matches('\n').to_string()));
    }
    flush_paragraph(&mut blocks, &mut paragraph);
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_headings_lists_quotes_code_and_rules() {
        let text = "# 标题\n\n- 第一项\n* 第二项\n1. 普通段落\n\n> 引用\n\n---\n\n```rust\nfn main() {}\n```\n\n结尾段落";
        let blocks = parse(text);
        assert_eq!(
            blocks[0],
            Block::Heading {
                level: 1,
                text: "标题".into()
            }
        );
        assert_eq!(blocks[1], Block::Bullet("第一项".into()));
        assert_eq!(blocks[2], Block::Bullet("第二项".into()));
        assert!(blocks.contains(&Block::Quote("引用".into())));
        assert!(blocks.contains(&Block::Rule));
        assert!(blocks.contains(&Block::Code("fn main() {}".into())));
        assert_eq!(blocks.last(), Some(&Block::Paragraph("结尾段落".into())));
        assert!(parse(&"长行\n".repeat(1000)).len() <= MAX_BLOCKS);
    }
}
