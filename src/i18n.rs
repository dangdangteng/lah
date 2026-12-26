//! 界面国际化：中文 / 英文切换，中文原文作为键查英文词典。
//! UI internationalisation: Chinese / English switching with Chinese source strings as dictionary keys.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::i18n_en::EN_TABLE;

/// 当前是否英文界面（`false` 为中文）。
/// Whether the English UI is active (`false` means Chinese).
static ENGLISH: AtomicBool = AtomicBool::new(false);

/// 按语言代码切换界面语言：`en` 为英文，其余一律回到中文。
/// Switches the UI language by code: `en` selects English, anything else falls back to Chinese.
pub fn set_language(lang: &str) {
    ENGLISH.store(lang == "en", Ordering::Relaxed);
}

/// 当前界面是否英文。
/// Returns whether the UI is currently in English.
pub fn is_english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

/// 在英文词典里精确查找中文原文（词典按原文排序，二分查找）。
/// Looks up a Chinese source string in the English dictionary (sorted table, binary search).
fn lookup(zh: &str) -> Option<&'static str> {
    EN_TABLE
        .binary_search_by(|(key, _)| (*key).cmp(zh))
        .ok()
        .map(|index| EN_TABLE[index].1)
}

/// 翻译中文原文为当前界面语言：中文界面原样返回，英文界面查词典（缺失时回退中文）。
/// Translates a Chinese source string into the current UI language: unchanged in Chinese, dictionary lookup in English (falling back to Chinese when missing).
pub fn t(zh: &'static str) -> &'static str {
    if is_english() {
        lookup(zh).unwrap_or(zh)
    } else {
        zh
    }
}

/// 翻译运行时拼出的文本（如输入框占位符）：英文界面按整句精确匹配词典，未命中则原样返回。
/// Localises a runtime string (such as an input placeholder): exact dictionary match in English, otherwise returned unchanged.
pub fn localize(text: &str) -> String {
    if !is_english() {
        return text.to_string();
    }
    lookup(text)
        .map(str::to_string)
        .unwrap_or_else(|| text.to_string())
}

/// 翻译模板并渲染：英文界面把模板换成英文译文，再按占位符填入参数。
/// Translates a template and renders it: English swaps in the translated template, then fills the placeholders with arguments.
pub fn format_tr(template: &'static str, args: &[String]) -> String {
    render_template(t(template), args)
}

/// 把参数按顺序填入模板：`{}` 取下一个参数，`{n}` 取第 n 个参数，`{{` / `}}` 输出字面花括号；缺失的参数保留原占位符。
/// Fills arguments into a template: `{}` takes the next argument, `{n}` takes argument n, `{{` / `}}` emit literal braces; missing arguments keep their placeholder.
fn render_template(pattern: &str, args: &[String]) -> String {
    let mut out = String::with_capacity(pattern.len() + 16);
    let mut chars = pattern.chars().peekable();
    let mut next = 0usize;
    while let Some(ch) = chars.next() {
        match ch {
            '{' => {
                if chars.peek() == Some(&'{') {
                    chars.next();
                    out.push('{');
                    continue;
                }
                let mut spec = String::new();
                let mut closed = false;
                for inner in chars.by_ref() {
                    if inner == '}' {
                        closed = true;
                        break;
                    }
                    spec.push(inner);
                }
                if !closed {
                    out.push('{');
                    out.push_str(&spec);
                    continue;
                }
                let index = if spec.is_empty() {
                    let current = next;
                    next += 1;
                    Some(current)
                } else {
                    spec.trim().parse::<usize>().ok()
                };
                match index.and_then(|index| args.get(index)) {
                    Some(value) => out.push_str(value),
                    None => {
                        out.push('{');
                        out.push_str(&spec);
                        out.push('}');
                    }
                }
            }
            '}' => {
                if chars.peek() == Some(&'}') {
                    chars.next();
                }
                out.push('}');
            }
            other => out.push(other),
        }
    }
    out
}
