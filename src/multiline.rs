//! 轻量多行文本编辑器：用于长提示词弹窗，不依赖额外 crate。
//! Minimal multi-line text editor for long prompt dialogs, with no extra dependencies.

use gpui::{
    App, Context, FocusHandle, Focusable, KeyDownEvent, Modifiers, Render, SharedString, Window,
    div, prelude::*, px, rgb,
};

use crate::input;

/// 一个轻量的多行文本编辑实体。
/// A lightweight multi-line text input entity.
pub struct MultiLineEditor {
    focus_handle: FocusHandle,
    text: String,
    /// 光标字节偏移（始终位于 UTF-8 字符边界）。
    /// Caret byte offset (always on a UTF-8 character boundary).
    caret: usize,
    /// 是否处于全选状态（下一次输入替换全文）。
    /// Whether all text is selected (next input replaces everything).
    select_all: bool,
}

impl Focusable for MultiLineEditor {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl MultiLineEditor {
    /// 创建多行编辑器。
    /// Creates a multi-line editor.
    pub fn new(cx: &mut Context<Self>, initial: &str) -> Self {
        let text = initial.replace('\r', "");
        let caret = text.len();
        MultiLineEditor {
            focus_handle: cx.focus_handle(),
            text,
            caret,
            select_all: false,
        }
    }

    /// 返回当前文本。
    /// Returns the current text.
    pub fn text(&self) -> String {
        self.text.clone()
    }

    /// 返回焦点句柄。
    /// Returns the focus handle.
    pub fn focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    /// 插入一段文本（支持多行与全选替换），并限制总长度。
    /// Inserts text (including newlines), respecting full-selection and a length cap.
    fn insert(&mut self, value: &str, max_chars: usize) {
        if self.select_all {
            self.text.clear();
            self.caret = 0;
            self.select_all = false;
        }
        let rest: String = value
            .chars()
            .filter(|ch| *ch == '\n' || !ch.is_control())
            .collect();
        if self.text.chars().count() + rest.chars().count() > max_chars {
            return;
        }
        let caret = self.caret.min(self.text.len());
        self.text.insert_str(caret, &rest);
        self.caret = caret + rest.len();
    }

    /// 删除光标前的一个字符。
    /// Deletes the character before the caret.
    fn backspace(&mut self) {
        if self.select_all {
            self.text.clear();
            self.caret = 0;
            self.select_all = false;
            return;
        }
        let caret = self.caret.min(self.text.len());
        if let Some(pos) = self.text[..caret]
            .char_indices()
            .next_back()
            .map(|(i, _)| i)
        {
            self.text.drain(pos..caret);
            self.caret = pos;
        }
    }

    /// 删除光标后的一个字符。
    /// Deletes the character after the caret.
    fn delete_forward(&mut self) {
        if self.select_all {
            self.text.clear();
            self.caret = 0;
            self.select_all = false;
            return;
        }
        let caret = self.caret.min(self.text.len());
        if let Some(ch) = self.text[caret..].chars().next() {
            self.text.drain(caret..caret + ch.len_utf8());
        }
    }

    /// 按字符移动光标（`delta` 为字符数，负数为左）。
    /// Moves the caret by `delta` characters (negative moves left).
    fn move_caret(&mut self, delta: isize) {
        self.select_all = false;
        let caret = self.caret.min(self.text.len());
        if delta < 0 {
            let steps = delta.unsigned_abs();
            let mut pos = caret;
            for _ in 0..steps {
                match self.text[..pos].char_indices().next_back() {
                    Some((prev, _)) => pos = prev,
                    None => break,
                }
            }
            self.caret = pos;
        } else {
            let mut pos = caret;
            for _ in 0..delta as usize {
                match self.text[pos..].chars().next() {
                    Some(ch) => pos += ch.len_utf8(),
                    None => break,
                }
            }
            self.caret = pos;
        }
    }

    /// 处理键盘输入，返回是否已消费该事件。
    /// Handles a key press and returns whether it was consumed.
    fn handle_key(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
        max_chars: usize,
    ) -> bool {
        let key = event.keystroke.key.as_str();
        let mods: Modifiers = event.keystroke.modifiers;
        if key == "enter" {
            self.insert("\n", max_chars);
            cx.notify();
            return true;
        }
        if key == "backspace" {
            self.backspace();
            cx.notify();
            return true;
        }
        if key == "delete" {
            self.delete_forward();
            cx.notify();
            return true;
        }
        if key == "left" {
            self.move_caret(-1);
            cx.notify();
            return true;
        }
        if key == "right" {
            self.move_caret(1);
            cx.notify();
            return true;
        }
        if key == "cmd-a" || (mods.platform && key == "a") {
            self.select_all = true;
            cx.notify();
            return true;
        }
        if key == "cmd-v" || (mods.platform && key == "v") {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                self.insert(&text, max_chars);
                cx.notify();
            }
            return true;
        }
        // 由 GPUI 按键绑定分发的可打印字符（包括中文输入法提交）。
        // Printable characters dispatched by GPUI key bindings (including IME commits).
        if !mods.platform && !mods.control {
            if key.len() == 1 && !key.chars().next().is_some_and(char::is_control) {
                self.insert(key, max_chars);
                cx.notify();
                return true;
            }
            if key.chars().count() > 1 && key.chars().all(|ch| ch == '\n' || !ch.is_control()) {
                self.insert(key, max_chars);
                cx.notify();
                return true;
            }
        }
        false
    }
}

impl Render for MultiLineEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        let caret = self.caret.min(self.text.len());
        let lines: Vec<&str> = self.text.split('\n').collect();
        let mut col = div()
            .id("multiline-editor")
            .track_focus(&self.focus_handle)
            .flex()
            .flex_col()
            .gap(px(2.0))
            .w_full()
            .min_h(px(180.0))
            .max_h(px(360.0))
            .overflow_y_scroll()
            .px(px(12.0))
            .py(px(10.0))
            .rounded_lg()
            .border_1()
            .border_color(rgb(if focused {
                input::accent_color()
            } else {
                input::line_color()
            }))
            .bg(rgb(input::surface_color()))
            .text_size(px(13.0))
            .line_height(px(20.0))
            .text_color(rgb(input::text_color()))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_key(event, window, cx, 20_000);
            }));
        let mut offset = 0usize;
        for (index, line) in lines.iter().enumerate() {
            let end = offset + line.len();
            let display = if self.select_all {
                format!("【全选】{line}")
            } else if focused && caret >= offset && caret <= end {
                let local = caret - offset;
                format!("{}│{}", &line[..local], &line[local..])
            } else {
                (*line).to_string()
            };
            col = col.child(
                div()
                    .id(format!("multiline-row-{index}"))
                    .min_h(px(20.0))
                    .whitespace_nowrap()
                    .child(SharedString::from(display)),
            );
            offset = end + 1; // +1 for '\n'
        }
        col
    }
}
