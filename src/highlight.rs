//! Lightweight, dependency-free syntax highlighting for the file viewer.
//!
//! Keeps the release binary small (no `syntect` / `tree-sitter` grammar tables)
//! while giving readable colors for the languages most often seen in a coding
//! agent's workspace.

use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Plain,
    Comment,
    String,
    Keyword,
    Number,
    Type,
    Function,
    Macro,
    Punctuation,
    Heading,
}

impl TokenKind {
    /// 返回该词法类型在黎明曙光 / 星空跃迁 / 彩虹国度主题下对应的颜色值。
    /// Returns the colour value for this token kind in the active palette.
    pub fn color(self, theme: crate::config::Theme) -> u32 {
        match theme {
            // QuestUI 晨曦堡：深棕底上的羊皮纸正文与蓝 / 橙状态色（色盲友好）。
            crate::config::Theme::Dawn => match self {
                TokenKind::Plain => 0xF2E4CE,
                TokenKind::Comment => 0x8C745C,
                TokenKind::String => crate::questui::OKABE_BLUE,
                TokenKind::Keyword => crate::questui::OKABE_VERMILION,
                TokenKind::Number => 0xE69F00,
                TokenKind::Type => 0x8AC9F2,
                TokenKind::Function => 0xE8B94A,
                TokenKind::Macro => crate::questui::GOLD_DEEP,
                TokenKind::Punctuation => crate::questui::MUTED,
                TokenKind::Heading => 0xF0D9A8,
            },
            // QuestUI 秘境紫金：皇家紫与鎏金高亮。
            crate::config::Theme::Warp => match self {
                TokenKind::Plain => 0xF0E2F2,
                TokenKind::Comment => 0x8E7488,
                TokenKind::String => 0x86D9A8,
                TokenKind::Keyword => 0xCA92E8,
                TokenKind::Number => 0xEAB308,
                TokenKind::Type => crate::questui::ARCANE_VIOLET,
                TokenKind::Function => 0xF2CF82,
                TokenKind::Macro => 0xE08CA8,
                TokenKind::Punctuation => 0xC2A9B5,
                TokenKind::Heading => crate::questui::GOLD_BRIGHT,
            },
            // QuestUI 黄金王国：鎏金、琥珀、翡翠、天青与紫晶。
            crate::config::Theme::Rainbow => match self {
                TokenKind::Plain => crate::questui::PARCHMENT,
                TokenKind::Comment => 0x8C745C,
                TokenKind::String => 0x86D9A8,
                TokenKind::Keyword => 0xE8B94A,
                TokenKind::Number => 0xD97706,
                TokenKind::Type => crate::questui::OKABE_BLUE,
                TokenKind::Function => crate::questui::GOLD,
                TokenKind::Macro => 0xC084FC,
                TokenKind::Punctuation => crate::questui::MUTED,
                TokenKind::Heading => crate::questui::GOLD_BRIGHT,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub text: String,
    pub kind: TokenKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Rust,
    JavaScript,
    Python,
    Go,
    C,
    Json,
    Toml,
    Yaml,
    Markdown,
    Html,
    Css,
    Shell,
    Sql,
    Plain,
}

impl Language {
    /// 返回该语言的展示名称。
    /// Returns the display name of this language.
    pub fn label(self) -> &'static str {
        match self {
            Language::Rust => "Rust",
            Language::JavaScript => "JavaScript",
            Language::Python => "Python",
            Language::Go => "Go",
            Language::C => "C / C++",
            Language::Json => "JSON",
            Language::Toml => "TOML",
            Language::Yaml => "YAML",
            Language::Markdown => "Markdown",
            Language::Html => "HTML / XML",
            Language::Css => "CSS",
            Language::Shell => "Shell",
            Language::Sql => "SQL",
            Language::Plain => "纯文本",
        }
    }

    /// 返回该语言的单行注释前缀，不支持时为 `None`。
    /// Returns the single-line comment prefix, or `None` when unsupported.
    fn line_comment(self) -> Option<&'static str> {
        match self {
            Language::Rust | Language::JavaScript | Language::Go | Language::C => Some("//"),
            Language::Python | Language::Toml | Language::Yaml | Language::Shell => Some("#"),
            Language::Sql => Some("--"),
            Language::Html => Some("<!--"),
            Language::Css => Some("/*"),
            _ => None,
        }
    }

    /// 返回块注释的起止标记，不支持时为 `None`。
    /// Returns the start / end markers of block comments, if any.
    fn block_comment(self) -> Option<(&'static str, &'static str)> {
        match self {
            Language::Rust | Language::JavaScript | Language::Go | Language::C | Language::Css => {
                Some(("/*", "*/"))
            }
            Language::Html => Some(("<!--", "-->")),
            _ => None,
        }
    }

    /// 该语言是否识别反引号字符串。
    /// Whether backtick strings are recognised for this language.
    fn backtick_string(self) -> bool {
        matches!(
            self,
            Language::JavaScript | Language::Rust | Language::Shell
        )
    }

    /// 返回该语言需要高亮的关键字列表。
    /// Keyword list highlighted for this language.
    fn keywords(self) -> &'static [&'static str] {
        match self {
            Language::Rust => &[
                "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else",
                "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match",
                "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct",
                "super", "trait", "true", "type", "unsafe", "use", "where", "while",
            ],
            Language::JavaScript => &[
                "as",
                "async",
                "await",
                "break",
                "case",
                "catch",
                "class",
                "const",
                "continue",
                "default",
                "delete",
                "do",
                "else",
                "enum",
                "export",
                "extends",
                "false",
                "finally",
                "for",
                "from",
                "function",
                "if",
                "implements",
                "import",
                "in",
                "instanceof",
                "interface",
                "let",
                "new",
                "null",
                "of",
                "private",
                "protected",
                "public",
                "readonly",
                "return",
                "static",
                "super",
                "switch",
                "this",
                "throw",
                "true",
                "try",
                "typeof",
                "undefined",
                "var",
                "void",
                "while",
                "yield",
            ],
            Language::Python => &[
                "and", "as", "assert", "async", "await", "break", "case", "class", "continue",
                "def", "del", "elif", "else", "except", "False", "finally", "for", "from",
                "global", "if", "import", "in", "is", "lambda", "match", "None", "nonlocal", "not",
                "or", "pass", "raise", "return", "True", "try", "while", "with", "yield",
            ],
            Language::Go => &[
                "break",
                "case",
                "chan",
                "const",
                "continue",
                "default",
                "defer",
                "else",
                "fallthrough",
                "false",
                "for",
                "func",
                "go",
                "goto",
                "if",
                "import",
                "interface",
                "map",
                "nil",
                "package",
                "range",
                "return",
                "select",
                "struct",
                "switch",
                "true",
                "type",
                "var",
            ],
            Language::C => &[
                "auto",
                "break",
                "case",
                "class",
                "const",
                "continue",
                "default",
                "delete",
                "do",
                "double",
                "else",
                "enum",
                "extern",
                "false",
                "float",
                "for",
                "goto",
                "if",
                "inline",
                "int",
                "long",
                "namespace",
                "new",
                "nullptr",
                "private",
                "protected",
                "public",
                "register",
                "return",
                "short",
                "signed",
                "sizeof",
                "static",
                "struct",
                "switch",
                "template",
                "true",
                "typedef",
                "typename",
                "union",
                "unsigned",
                "using",
                "virtual",
                "void",
                "volatile",
                "while",
            ],
            Language::Sql => &[
                "SELECT",
                "FROM",
                "WHERE",
                "INSERT",
                "INTO",
                "VALUES",
                "UPDATE",
                "SET",
                "DELETE",
                "CREATE",
                "TABLE",
                "DROP",
                "ALTER",
                "JOIN",
                "LEFT",
                "RIGHT",
                "INNER",
                "OUTER",
                "ON",
                "GROUP",
                "BY",
                "ORDER",
                "HAVING",
                "LIMIT",
                "AS",
                "AND",
                "OR",
                "NOT",
                "NULL",
                "PRIMARY",
                "KEY",
                "FOREIGN",
                "REFERENCES",
                "select",
                "from",
                "where",
                "insert",
                "into",
                "values",
                "update",
                "set",
                "delete",
                "create",
                "table",
                "join",
                "on",
                "and",
                "or",
                "not",
                "null",
            ],
            Language::Shell => &[
                "case", "cd", "do", "done", "echo", "elif", "else", "esac", "exit", "export", "fi",
                "for", "function", "if", "in", "local", "readonly", "return", "set", "then",
                "trap", "unset", "while",
            ],
            Language::Json => &["true", "false", "null"],
            Language::Toml => &["true", "false"],
            _ => &[],
        }
    }

    /// 返回该语言需要高亮的内置类型名列表。
    /// Built-in type name list highlighted for this language.
    fn types(self) -> &'static [&'static str] {
        match self {
            Language::Rust => &[
                "bool", "box", "char", "f32", "f64", "i8", "i16", "i32", "i64", "i128", "isize",
                "str", "String", "u8", "u16", "u32", "u64", "u128", "usize", "Vec", "Option",
                "Result", "Box", "Arc", "Rc", "HashMap", "BTreeMap", "HashSet", "Ordering",
            ],
            Language::JavaScript => &[
                "any", "boolean", "never", "number", "object", "string", "symbol", "unknown",
                "void", "Array", "Map", "Promise", "Record", "Set",
            ],
            Language::Python => &[
                "bool", "bytes", "dict", "float", "int", "list", "object", "set", "str", "tuple",
                "Any", "Optional", "Self",
            ],
            Language::Go => &[
                "bool",
                "byte",
                "complex64",
                "complex128",
                "error",
                "float32",
                "float64",
                "int",
                "int8",
                "int16",
                "int32",
                "int64",
                "rune",
                "string",
                "uint",
                "uint8",
                "uint16",
                "uint32",
                "uint64",
                "uintptr",
                "any",
            ],
            Language::C => &[
                "bool", "char", "double", "float", "int", "int8_t", "int16_t", "int32_t",
                "int64_t", "long", "short", "size_t", "uint8_t", "uint16_t", "uint32_t",
                "uint64_t", "unsigned", "void", "wchar_t",
            ],
            _ => &[],
        }
    }
}

/// 按文件扩展名或文件名推断语言，无法识别时回退为纯文本。
/// Detects the language from the file extension or name, defaulting to plain text.
pub fn detect_language(path: &str) -> Language {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let ext = name.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
    match ext {
        "rs" => Language::Rust,
        "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" => Language::JavaScript,
        "py" | "pyi" => Language::Python,
        "go" => Language::Go,
        "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" => Language::C,
        "json" | "jsonc" => Language::Json,
        "toml" => Language::Toml,
        "yaml" | "yml" => Language::Yaml,
        "md" | "markdown" | "mdx" => Language::Markdown,
        "html" | "htm" | "xml" | "svg" | "plist" => Language::Html,
        "css" | "scss" | "less" => Language::Css,
        "sh" | "bash" | "zsh" | "fish" => Language::Shell,
        "sql" => Language::Sql,
        _ => match name.as_str() {
            "cargo.toml" | "makefile" | "dockerfile" => Language::Toml,
            ".gitignore" | ".env.example" => Language::Shell,
            _ => Language::Plain,
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Block {
    None,
    Comment(&'static str),
    TripleDouble,
    TripleSingle,
    MarkdownFence,
}

/// Lexer state carried across lines so multi-line comments and strings highlight.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LexState {
    block: Block,
}

impl Default for Block {
    /// 默认词法状态：不在块注释内。
    /// Default lexer state: not inside a block comment.
    fn default() -> Self {
        Block::None
    }
}

/// 仅当文本非空时追加一个词法单元。
/// Appends a token, skipping empty text.
fn push(out: &mut Vec<Token>, text: &str, kind: TokenKind) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut()
        && last.kind == kind
    {
        last.text.push_str(text);
        return;
    }
    out.push(Token {
        text: text.to_string(),
        kind,
    });
}

/// 判断字符是否可作为标识符或数字的一部分。
/// Whether the character can be part of an identifier / number.
fn is_word_char(ch: char) -> bool {
    ch == '_' || ch.is_alphanumeric()
}

/// 返回 `from` 之后第一个非空白字符。
/// Returns the first non-space character at or after `from`.
fn next_nonspace(line: &str, from: usize) -> Option<char> {
    line[from..].chars().find(|c| !c.is_whitespace())
}

/// 对单行文本做词法切分，并推进跨行状态（块注释等）。
/// Tokenises a single line, advancing `state` for multi-line constructs.
pub fn tokenize_line(line: &str, lang: Language, state: &mut LexState) -> Vec<Token> {
    let mut out = Vec::new();
    // Track a byte offset directly instead of collecting char_indices into a
    // Vec on every line.
    let mut i = 0usize;

    while i < line.len() {
        let byte = i;
        let ch = line[byte..].chars().next().unwrap_or('\u{FFFD}');
        let ch_len = ch.len_utf8();

        match state.block {
            Block::Comment(close) => {
                if line[byte..].starts_with(close) {
                    push(
                        &mut out,
                        &line[byte..byte + close.len()],
                        TokenKind::Comment,
                    );
                    i += close.len();
                    state.block = Block::None;
                } else {
                    push(&mut out, &line[byte..byte + ch_len], TokenKind::Comment);
                    i += ch_len;
                }
                continue;
            }
            Block::TripleDouble | Block::TripleSingle => {
                let close = if state.block == Block::TripleDouble {
                    "\"\"\""
                } else {
                    "'''"
                };
                if line[byte..].starts_with(close) {
                    push(&mut out, &line[byte..byte + close.len()], TokenKind::String);
                    i += 3;
                    state.block = Block::None;
                } else {
                    push(&mut out, &line[byte..byte + ch_len], TokenKind::String);
                    i += ch_len;
                }
                continue;
            }
            Block::MarkdownFence => {
                if line[byte..].starts_with("```") {
                    push(&mut out, &line[byte..byte + 3], TokenKind::Comment);
                    i += 3;
                    state.block = Block::None;
                } else {
                    push(&mut out, &line[byte..byte + ch_len], TokenKind::Comment);
                    i += ch_len;
                }
                continue;
            }
            Block::None => {}
        }

        if lang == Language::Markdown {
            if byte == 0 && ch == '#' {
                push(&mut out, line, TokenKind::Heading);
                break;
            }
            if line[byte..].starts_with("```") {
                push(&mut out, &line[byte..byte + 3], TokenKind::Comment);
                state.block = Block::MarkdownFence;
                i += 3;
                continue;
            }
        }

        if let Some(comment) = lang.line_comment()
            && line[byte..].starts_with(comment)
        {
            push(&mut out, &line[byte..], TokenKind::Comment);
            break;
        }
        if let Some((open, close)) = lang.block_comment()
            && line[byte..].starts_with(open)
        {
            push(&mut out, &line[byte..byte + open.len()], TokenKind::Comment);
            state.block = Block::Comment(close);
            i += open.len();
            continue;
        }
        if lang == Language::Python
            && (line[byte..].starts_with("\"\"\"") || line[byte..].starts_with("'''"))
        {
            let triple = if line[byte..].starts_with("\"\"\"") {
                "\"\"\""
            } else {
                "'''"
            };
            push(&mut out, triple, TokenKind::String);
            state.block = if triple == "\"\"\"" {
                Block::TripleDouble
            } else {
                Block::TripleSingle
            };
            i += 3;
            continue;
        }

        if ch == '"' || ch == '\'' || (ch == '`' && lang.backtick_string()) {
            let bytes = line.as_bytes();
            let mut end = byte + 1;
            while end < bytes.len() {
                if bytes[end] == b'\\' {
                    end = (end + 2).min(bytes.len());
                    continue;
                }
                if bytes[end] as char == ch {
                    end += 1;
                    break;
                }
                end += 1;
            }
            push(&mut out, &line[byte..end], TokenKind::String);
            i = end;
            continue;
        }

        if ch.is_ascii_digit()
            || (ch == '.'
                && line[i + ch_len..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_digit()))
        {
            let mut end = byte + ch_len;
            while end < line.len() {
                let c = line[end..].chars().next().unwrap();
                if c.is_ascii_alphanumeric() || c == '_' || c == '.' {
                    end += c.len_utf8();
                } else {
                    break;
                }
            }
            push(&mut out, &line[byte..end], TokenKind::Number);
            i = end;
            continue;
        }

        if is_word_char(ch) {
            let mut end = byte + ch_len;
            while end < line.len() {
                let c = line[end..].chars().next().unwrap();
                if is_word_char(c) {
                    end += c.len_utf8();
                } else {
                    break;
                }
            }
            let is_macro = lang == Language::Rust && line[end..].starts_with('!');
            if is_macro {
                end += 1;
            }
            let word = &line[byte..end];
            let kind = if is_macro {
                TokenKind::Macro
            } else if lang.keywords().contains(&word) {
                TokenKind::Keyword
            } else if lang.types().contains(&word)
                || (matches!(lang, Language::Json | Language::Yaml | Language::Toml)
                    && matches!(next_nonspace(line, end), Some(':' | '=')))
            {
                TokenKind::Type
            } else if next_nonspace(line, end) == Some('(') {
                TokenKind::Function
            } else if word.chars().next().is_some_and(|c| c.is_uppercase()) {
                TokenKind::Type
            } else {
                TokenKind::Plain
            };
            push(&mut out, word, kind);
            i = end;
            continue;
        }

        if ch == '#' && lang == Language::Rust {
            push(&mut out, "#", TokenKind::Macro);
        } else if ch == '@' && lang == Language::Python {
            push(&mut out, "@", TokenKind::Macro);
        } else if ch.is_ascii_punctuation() {
            push(&mut out, &line[byte..byte + 1], TokenKind::Punctuation);
        } else {
            push(&mut out, &line[byte..byte + ch_len], TokenKind::Plain);
        }
        i += ch_len;
    }

    out
}

/// 按路径对应的语言把整段文本高亮成逐行 token 列表。
/// Highlights `text` for `path`, returning one token list per line.
pub fn highlight(path: &str, text: &str) -> Vec<Vec<Token>> {
    let lang = detect_language(path);
    let mut state = LexState::default();
    text.split('\n')
        .map(|line| tokenize_line(line.trim_end_matches('\r'), lang, &mut state))
        .collect()
}

/// Only cache the most recently highlighted file, bounded by size, so periodic
/// workspace refreshes avoid re-tokenising unchanged content without growing
/// memory without limit.
type HighlightCache = (String, String, Arc<Vec<Vec<Token>>>);
static HIGHLIGHT_CACHE: Mutex<Option<HighlightCache>> = Mutex::new(None);
const MAX_CACHED_HIGHLIGHT_BYTES: usize = 512 * 1024;

/// Highlights `text` with a one-entry content cache; returns a shared result.
pub fn highlight_cached(path: &str, text: &str) -> Arc<Vec<Vec<Token>>> {
    let cacheable = text.len() <= MAX_CACHED_HIGHLIGHT_BYTES;
    if cacheable {
        let guard = HIGHLIGHT_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((cached_path, cached_text, tokens)) = guard.as_ref()
            && cached_path == path
            && cached_text == text
        {
            return Arc::clone(tokens);
        }
    }
    let tokens = Arc::new(highlight(path, text));
    if cacheable {
        let mut guard = HIGHLIGHT_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some((path.to_string(), text.to_string(), Arc::clone(&tokens)));
    }
    tokens
}
