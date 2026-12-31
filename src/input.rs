use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use gpui::{
    App, Bounds, ClipboardEntry, ClipboardItem, Context, CursorStyle, Element, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    GlobalElementId, Image, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PaintQuad, Pixels, Point, Render, ShapedLine, SharedString, Style, TextRun,
    UTF16Selection, UnderlineStyle, Window, actions, div, fill, point, prelude::*, px, relative,
    rgb, size,
};

/// 输入框回车回调类型。
/// Type of the callback invoked when Enter is pressed in a text input.
pub type EnterCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// 剪贴板中的非文本内容（图片与复制的文件路径）。
/// Non-text clipboard content: images and copied file paths.
#[derive(Clone, Debug, Default)]
pub struct PastedMedia {
    pub images: Vec<Image>,
    pub paths: Vec<PathBuf>,
}

impl PastedMedia {
    /// 是否包含可处理的图片或文件路径。
    /// Whether there is any image or file path to handle.
    pub fn is_empty(&self) -> bool {
        self.images.is_empty() && self.paths.is_empty()
    }

    /// 从剪贴板条目中提取图片与外部文件路径。
    /// Extracts images and external file paths from clipboard entries.
    pub fn from_entries(entries: &[ClipboardEntry]) -> Self {
        let mut media = Self::default();
        for entry in entries {
            match entry {
                ClipboardEntry::Image(image) => media.images.push(image.clone()),
                ClipboardEntry::ExternalPaths(paths) => {
                    media.paths.extend(paths.0.iter().cloned());
                }
                ClipboardEntry::String(_) => {}
            }
        }
        media
    }
}

/// 输入框粘贴媒体回调类型（由宿主决定是否当作附件处理）。
/// Callback invoked when pasting media into an input (host decides whether to attach it).
pub type PasteCallback = Rc<dyn Fn(PastedMedia, &mut Window, &mut App)>;

const FONT_SIZE: f32 = 14.0;
const LINE_HEIGHT: f32 = 22.0;

static TEXT: AtomicU32 = AtomicU32::new(0x102236);
static PLACEHOLDER: AtomicU32 = AtomicU32::new(0x7C93A8);
static SURFACE: AtomicU32 = AtomicU32::new(0xFFFFFF);
static LINE: AtomicU32 = AtomicU32::new(0xCFDFEE);
static ACCENT: AtomicU32 = AtomicU32::new(0x6A3FD6);

/// 同步输入框配色与当前主题调色板（默认与黎明曙光主题一致）。
/// Syncs the input widget colors with the active theme palette.
pub fn set_theme_colors(text: u32, placeholder: u32, surface: u32, line: u32, accent: u32) {
    TEXT.store(text, Ordering::Relaxed);
    PLACEHOLDER.store(placeholder, Ordering::Relaxed);
    SURFACE.store(surface, Ordering::Relaxed);
    LINE.store(line, Ordering::Relaxed);
    ACCENT.store(accent, Ordering::Relaxed);
}

/// 当前主题下的输入文字颜色。
/// Input text color for the active theme.
pub fn text_color() -> u32 {
    TEXT.load(Ordering::Relaxed)
}

/// 当前主题下的占位符颜色。
/// Placeholder color for the active theme.
fn placeholder_color() -> u32 {
    PLACEHOLDER.load(Ordering::Relaxed)
}

/// 当前主题下的输入框底色。
/// Input background color for the active theme.
pub fn surface_color() -> u32 {
    SURFACE.load(Ordering::Relaxed)
}

/// 当前主题下的输入框边框颜色。
/// Input border color for the active theme.
pub fn line_color() -> u32 {
    LINE.load(Ordering::Relaxed)
}

/// 当前主题下的强调色（聚焦边框、光标与选区）。
/// Accent color for the active theme (focus border, caret and selection).
pub fn accent_color() -> u32 {
    ACCENT.load(Ordering::Relaxed)
}

actions!(
    text_input,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        ShowCharacterPalette,
        Paste,
        Cut,
        Copy,
        Enter
    ]
);

/// 注册文本输入框的按键绑定。
/// Registers key bindings for the text input widget.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, None),
        KeyBinding::new("delete", Delete, None),
        KeyBinding::new("left", Left, None),
        KeyBinding::new("right", Right, None),
        KeyBinding::new("shift-left", SelectLeft, None),
        KeyBinding::new("shift-right", SelectRight, None),
        KeyBinding::new("cmd-a", SelectAll, None),
        KeyBinding::new("cmd-v", Paste, None),
        KeyBinding::new("cmd-c", Copy, None),
        KeyBinding::new("cmd-x", Cut, None),
        KeyBinding::new("home", Home, None),
        KeyBinding::new("cmd-left", Home, None),
        KeyBinding::new("end", End, None),
        KeyBinding::new("cmd-right", End, None),
        KeyBinding::new("ctrl-cmd-space", ShowCharacterPalette, None),
        KeyBinding::new("enter", Enter, None),
    ]);
}

#[derive(Clone, Copy, Debug)]
pub enum InputEvent {
    Changed,
}

/// 把输入清洗为单行文本（去换行与控制字符）。
/// Cleans input into a single line without newlines or control characters.
fn clean_single_line(text: &str) -> String {
    text.replace(['\n', '\r', '\t'], " ")
}

pub struct TextInput {
    focus_handle: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    /// 行为日志里标识该输入框的字段名（默认取占位说明）。
    /// Field label used in action logs (defaults to the placeholder text).
    log_label: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    last_scroll_x: Pixels,
    is_selecting: bool,
    on_enter: Option<EnterCallback>,
    on_paste: Option<PasteCallback>,
}

impl EventEmitter<InputEvent> for TextInput {}

impl TextInput {
    /// 创建一个文本输入组件。
    /// Creates a text input widget.
    pub fn new(
        cx: &mut Context<Self>,
        placeholder: impl Into<SharedString>,
        initial: impl Into<SharedString>,
    ) -> Self {
        let initial: SharedString = initial.into();
        let content = clean_single_line(&initial);
        let cursor = content.len();
        let placeholder: SharedString = placeholder.into();
        let log_label = placeholder.clone();
        TextInput {
            focus_handle: cx.focus_handle(),
            content: content.into(),
            placeholder,
            log_label,
            selected_range: cursor..cursor,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            last_scroll_x: px(0.0),
            is_selecting: false,
            on_enter: None,
            on_paste: None,
        }
    }

    /// 返回当前文本。
    /// Returns the current text.
    pub fn text(&self) -> &str {
        &self.content
    }

    /// 返回输入框的焦点句柄。
    /// Returns the widget's focus handle.
    pub fn focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    /// 该输入框是否为可能含凭据的敏感字段（如环境变量），日志仅记录脱敏占位。
    /// Whether this field may hold credentials (such as env vars); its log content is masked.
    fn is_sensitive(&self) -> bool {
        let label = self.log_label.as_ref();
        let lower = label.to_ascii_lowercase();
        label.contains("KEY=VALUE")
            || label.contains("密钥")
            || label.contains("密码")
            || lower.contains("token")
            || lower.contains("key")
            || lower.contains("secret")
            || lower.contains("password")
    }

    /// 把一次用户编辑写入本次启动日志（字段标签 + 截断为单行的内容，敏感字段脱敏）。
    /// Logs one user edit to the launch log (field label and one-line bounded content; sensitive fields masked).
    fn log_edit(&self, op: &str, value: &str) {
        let logged = if self.is_sensitive() {
            "<已脱敏>".to_string()
        } else {
            crate::action_summary(value)
        };
        crate::log_action(&format!(
            "输入框{op}（字段={} 内容={}）",
            self.log_label, logged
        ));
    }

    /// 设置按下回车时调用的回调。
    /// Sets the callback invoked when Enter is pressed.
    pub fn set_on_enter(&mut self, callback: EnterCallback) {
        self.on_enter = Some(callback);
    }

    /// 设置粘贴图片 / 文件时的回调；设置后，剪贴板含图片或文件路径时优先交给宿主管辖，
    /// 不再把文件路径当作纯文本插入。
    /// Sets the callback for pasted images / files; when present, media in the clipboard is
    /// forwarded to the host instead of inserting file paths as plain text.
    pub fn set_on_paste(&mut self, callback: PasteCallback) {
        self.on_paste = Some(callback);
    }

    /// 替换文本、把光标移到末尾并请求重绘。
    /// Replaces the text, moves the cursor to the end and notifies.
    pub fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let cleaned = clean_single_line(text);
        let cursor = cleaned.len();
        self.content = cleaned.into();
        self.selected_range = cursor..cursor;
        self.selection_reversed = false;
        self.marked_range = None;
        self.last_layout = None;
        self.last_bounds = None;
        self.last_scroll_x = px(0.0);
        self.is_selecting = false;
        window.notify_text_input_changed(&self.focus_handle);
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    /// 左方向键：光标左移一个字符。
    /// Handles Left: moves the cursor one character left.
    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), window, cx);
        } else {
            self.move_to(self.selected_range.start, window, cx)
        }
    }

    /// 右方向键：光标右移一个字符。
    /// Handles Right: moves the cursor one character right.
    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), window, cx);
        } else {
            self.move_to(self.selected_range.end, window, cx)
        }
    }

    /// Shift+左：向左扩展选区。
    /// Handles SelectLeft: extends the selection one character left.
    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), window, cx);
    }

    /// Shift+右：向右扩展选区。
    /// Handles SelectRight: extends the selection one character right.
    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), window, cx);
    }

    /// 全选全部文本。
    /// Handles SelectAll: selects the whole text.
    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx)
    }

    /// Home：光标移到开头。
    /// Handles Home: moves the cursor to the start.
    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
    }

    /// End：光标移到末尾。
    /// Handles End: moves the cursor to the end.
    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), window, cx);
    }

    /// Enter：触发 on_enter 回调。
    /// Handles Enter: invokes the on_enter callback.
    fn enter(&mut self, _: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        self.log_edit("回车", &self.content);
        if let Some(callback) = self.on_enter.clone() {
            // Defer without leasing this input again, so the callback can
            // safely read and clear it from the parent view.
            let window_handle = window.window_handle();
            cx.defer(move |cx| {
                let _ = window_handle.update(cx, |_, window, cx| callback(window, cx));
            });
        }
    }

    /// 退格：删除选区或光标前一个字符。
    /// Handles Backspace: deletes the selection or one character before the cursor.
    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let prev = self.previous_boundary(self.cursor_offset());
            if self.cursor_offset() == prev {
                window.play_system_bell();
                return;
            }
            self.select_to(prev, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    /// Delete：删除选区或光标后一个字符。
    /// Handles Delete: deletes the selection or one character after the cursor.
    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let next = self.next_boundary(self.cursor_offset());
            if self.cursor_offset() == next {
                window.play_system_bell();
                return;
            }
            self.select_to(next, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    /// 鼠标按下：开始拖选并定位光标。
    /// Handles mouse down: starts drag selection and places the cursor.
    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        crate::log_action(&format!("点击输入框（字段={}）", self.log_label));
        self.is_selecting = true;
        window.request_virtual_keyboard();
        window.focus(&self.focus_handle, cx);
        if event.modifiers.shift {
            self.select_to(self.index_for_mouse_position(event.position), window, cx);
        } else {
            self.move_to(self.index_for_mouse_position(event.position), window, cx)
        }
    }

    /// 鼠标抬起：结束拖选。
    /// Handles mouse up: ends drag selection.
    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    /// 鼠标拖动：扩展选区。
    /// Handles mouse move: extends the selection while dragging.
    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), window, cx);
        }
    }

    /// 唤起系统字符面板。
    /// Handles ShowCharacterPalette: opens the system character palette.
    fn show_character_palette(
        &mut self,
        _: &ShowCharacterPalette,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        window.show_character_palette();
    }

    /// 粘贴剪贴板内容：图片与复制的文件交给宿主回调，其余文本按普通文本插入。
    /// Handles Paste: images and copied files go to the host callback; text is inserted normally.
    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        if let Some(callback) = self.on_paste.clone() {
            let media = PastedMedia::from_entries(item.entries());
            if !media.is_empty() {
                self.log_edit(
                    "粘贴媒体",
                    &format!(
                        "{} 张图片 / {} 个文件",
                        media.images.len(),
                        media.paths.len()
                    ),
                );
                let window_handle = window.window_handle();
                cx.defer(move |cx| {
                    let _ = window_handle.update(cx, |_, window, cx| callback(media, window, cx));
                });
                return;
            }
        }
        if let Some(text) = item.text() {
            let cleaned = clean_single_line(&text);
            self.log_edit("粘贴", &cleaned);
            self.replace_text_in_range(None, &cleaned, window, cx);
        }
    }

    /// 复制选中的文本。
    /// Handles Copy: writes selected text to the clipboard.
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            let selected = self.content[self.selected_range.clone()].to_string();
            cx.write_to_clipboard(ClipboardItem::new_string(selected.clone()));
            self.log_edit("复制", &selected);
        }
    }

    /// 剪切选中的文本。
    /// Handles Cut: copies the selection and removes it.
    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            let selected = self.content[self.selected_range.clone()].to_string();
            cx.write_to_clipboard(ClipboardItem::new_string(selected.clone()));
            self.log_edit("剪切", &selected);
            self.replace_text_in_range(None, "", window, cx)
        }
    }

    /// 把光标移到指定字节偏移并清除选区。
    /// Moves the cursor to a byte offset and clears the selection.
    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        let offset = offset.min(self.content.len());
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    /// 返回当前光标的字节偏移。
    /// Returns the cursor offset in bytes.
    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    /// 把鼠标位置映射为文本字节索引。
    /// Maps a mouse position to a byte offset in the text.
    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return 0;
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        let local_x = position.x - bounds.left() + self.last_scroll_x;
        line.closest_index_for_x(local_x)
    }

    /// 把选区扩展到指定偏移。
    /// Extends the selection to the given offset.
    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        let offset = offset.min(self.content.len());
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        };
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    /// UTF-16 偏移转 UTF-8 字节偏移。
    /// Converts a UTF-16 offset to a UTF-8 byte offset.
    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;

        for ch in self.content.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }

        utf8_offset
    }

    /// UTF-8 字节偏移转 UTF-16 偏移。
    /// Converts a UTF-8 byte offset to a UTF-16 offset.
    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;

        for ch in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }

        utf16_offset
    }

    /// 字节范围转 UTF-16 范围。
    /// Converts a byte range to a UTF-16 range.
    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    /// UTF-16 范围转字节范围。
    /// Converts a UTF-16 range to a byte range.
    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }

    /// 返回指定偏移之前的前一个字符边界。
    /// The previous character boundary before offset.
    fn previous_boundary(&self, offset: usize) -> usize {
        let mut offset = offset.min(self.content.len());
        while offset > 0 && !self.content.is_char_boundary(offset) {
            offset -= 1;
        }
        self.content[..offset]
            .char_indices()
            .next_back()
            .map(|(idx, _)| idx)
            .unwrap_or(0)
    }

    /// 返回指定偏移之后的下一个字符边界。
    /// The next character boundary after offset.
    fn next_boundary(&self, offset: usize) -> usize {
        let len = self.content.len();
        let mut offset = offset.min(len);
        while offset < len && !self.content.is_char_boundary(offset) {
            offset += 1;
        }
        self.content[offset..]
            .chars()
            .next()
            .map(|ch| offset + ch.len_utf8())
            .unwrap_or(len)
    }
}

impl EntityInputHandler for TextInput {
    /// EntityInputHandler：返回 UTF-16 范围内的文本。
    /// EntityInputHandler: returns the text inside a UTF-16 range.
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    /// EntityInputHandler：返回当前选区。
    /// EntityInputHandler: returns the current UTF-16 selection.
    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    /// EntityInputHandler：应用输入法给出的选区。
    /// EntityInputHandler: applies a UTF-16 selection from the input method.
    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = self.range_from_utf16(&range_utf16);
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    /// EntityInputHandler：返回文本的 UTF-16 长度。
    /// EntityInputHandler: returns the text length in UTF-16 units.
    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    /// EntityInputHandler：返回输入法组合文本范围。
    /// EntityInputHandler: returns the marked (IME composition) range.
    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    /// EntityInputHandler：清除输入法组合标记。
    /// EntityInputHandler: clears the IME marked range.
    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let committed = self.marked_range.take().is_some();
        if committed {
            self.log_edit("提交输入法内容", &self.content);
        }
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    /// EntityInputHandler：用新文本替换指定范围。
    /// EntityInputHandler: replaces a UTF-16 range with new text.
    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        let cursor = range.start + new_text.len();
        self.selected_range = cursor..cursor;
        self.selection_reversed = false;
        self.marked_range.take();
        window.notify_text_input_changed(&self.focus_handle);
        self.log_edit("编辑", &self.content);
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    /// EntityInputHandler：替换范围并把新文本标记为输入法组合。
    /// EntityInputHandler: replaces a range and marks the new text as IME composition.
    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        if !new_text.is_empty() {
            self.marked_range = Some(range.start..range.start + new_text.len());
        } else {
            self.marked_range = None;
        }
        let insertion_start_utf16 = self.offset_to_utf16(range.start);
        let inserted_length_utf16 = new_text.encode_utf16().count();
        self.selected_range = new_selected_range_utf16
            .map(|selected| {
                self.range_from_utf16(
                    &(insertion_start_utf16 + selected.start.min(inserted_length_utf16)
                        ..insertion_start_utf16 + selected.end.min(inserted_length_utf16)),
                )
            })
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());
        self.selection_reversed = false;

        window.notify_text_input_changed(&self.focus_handle);
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    /// EntityInputHandler：返回某范围的屏幕矩形。
    /// EntityInputHandler: returns screen bounds for a UTF-16 range.
    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let last_layout = self.last_layout.as_ref()?;
        if last_layout.text != self.content {
            return None;
        }
        let range = self.range_from_utf16(&range_utf16);
        let origin_x = bounds.left() - self.last_scroll_x;
        Some(Bounds::from_corners(
            point(
                origin_x + last_layout.x_for_index(range.start),
                bounds.top(),
            ),
            point(
                origin_x + last_layout.x_for_index(range.end),
                bounds.bottom(),
            ),
        ))
    }

    /// EntityInputHandler：返回选区各段的屏幕矩形。
    /// EntityInputHandler: returns selection rectangles for a UTF-16 range.
    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range_utf16, bounds, window, cx)
            .into_iter()
            .collect()
    }

    /// EntityInputHandler：把屏幕点映射为 UTF-16 字符索引。
    /// EntityInputHandler: maps a screen point to a UTF-16 character index.
    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&point)?;
        let last_layout = self.last_layout.as_ref()?;
        if last_layout.text != self.content {
            return None;
        }
        let utf8_index = last_layout.closest_index_for_x(line_point.x + self.last_scroll_x);
        Some(self.offset_to_utf16(utf8_index))
    }
}

struct TextElement {
    input: Entity<TextInput>,
}

struct PrepaintState {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
    scroll_x: Pixels,
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    /// Element：不提供显式元素 ID。
    /// Element: returns no explicit element id.
    fn id(&self) -> Option<ElementId> {
        None
    }

    /// Element：返回用于布局诊断的源码位置。
    /// Element: returns the source location for layout diagnostics.
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    /// Element：请求文本布局并返回布局 ID。
    /// Element: requests layout for the text and returns the layout id.
    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = px(LINE_HEIGHT).into();
        (window.request_layout(style, [], cx), ())
    }

    /// Element：预处理并缓存字形布局。
    /// Element: prepares the text layout and caches shaped glyphs.
    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let content = input.content.clone();
        let selected_range = input.selected_range.clone();
        let cursor = input.cursor_offset();
        let mut style = window.text_style();
        let current_text = text_color();
        style.color = rgb(current_text).into();
        style.font_size = px(FONT_SIZE).into();
        style.line_height = px(LINE_HEIGHT).into();

        let (display_text, text_color) = if content.is_empty() {
            (
                SharedString::from(crate::i18n::localize(input.placeholder.as_ref())),
                rgb(placeholder_color()).into(),
            )
        } else {
            (content.clone(), rgb(current_text).into())
        };

        let run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = if let Some(marked_range) = input.marked_range.as_ref() {
            vec![
                TextRun {
                    len: marked_range.start,
                    ..run.clone()
                },
                TextRun {
                    len: marked_range.end - marked_range.start,
                    underline: Some(UnderlineStyle {
                        color: Some(run.color),
                        thickness: px(1.0),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: display_text.len() - marked_range.end,
                    ..run
                },
            ]
            .into_iter()
            .filter(|run| run.len > 0)
            .collect()
        } else {
            vec![run]
        };

        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(display_text, font_size, &runs, None);

        let cursor_pos = line.x_for_index(cursor);
        let width = bounds.size.width;
        let focused = input.focus_handle.is_focused(window);
        let scroll_x = if !focused || content.is_empty() || width <= px(0.0) {
            px(0.0)
        } else {
            let previous = input.last_scroll_x;
            let mut sx = previous;
            if cursor_pos < sx + px(2.0) {
                sx = cursor_pos - px(2.0);
            } else if cursor_pos + px(2.0) > sx + width {
                sx = cursor_pos + px(2.0) - width;
            }
            let max_scroll = (line.width() + px(8.0) - width).max(px(0.0));
            sx.max(px(0.0)).min(max_scroll)
        };

        let origin_x = bounds.left() - scroll_x;
        let selection = if selected_range.is_empty() {
            None
        } else {
            Some(fill(
                Bounds::from_corners(
                    point(
                        origin_x + line.x_for_index(selected_range.start),
                        bounds.top(),
                    ),
                    point(
                        origin_x + line.x_for_index(selected_range.end),
                        bounds.bottom(),
                    ),
                ),
                rgb(accent_color()).opacity(0.22),
            ))
        };
        let cursor = if selected_range.is_empty() {
            Some(fill(
                Bounds::new(
                    point(origin_x + cursor_pos, bounds.top()),
                    size(px(2.0), px(LINE_HEIGHT)),
                ),
                rgb(accent_color()),
            ))
        } else {
            None
        };

        PrepaintState {
            line: Some(line),
            cursor,
            selection,
            scroll_x,
        }
    }

    /// Element：绘制文本、选区高亮与输入法下划线。
    /// Element: paints the text, selection highlight and IME underline.
    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        if let Some(selection) = prepaint.selection.take() {
            window.paint_quad(selection);
        }
        let scroll_x = prepaint.scroll_x;
        if let Some(line) = prepaint.line.take() {
            let _ = line.paint(
                point(bounds.left() - scroll_x, bounds.top()),
                px(LINE_HEIGHT),
                gpui::TextAlign::Left,
                None,
                window,
                cx,
            );
            if focus_handle.is_focused(window)
                && let Some(cursor) = prepaint.cursor.take()
            {
                window.paint_quad(cursor);
            }
            self.input.update(cx, |input, _cx| {
                input.last_layout = Some(line);
                input.last_bounds = Some(bounds);
                input.last_scroll_x = scroll_x;
            });
        }
    }
}

impl Render for TextInput {
    /// Render：绘制输入框（边框、文本与占位符）。
    /// Render: draws the input widget (border, text and placeholder).
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        let border = if focused {
            rgb(accent_color())
        } else {
            rgb(line_color())
        };
        div()
            .flex()
            .items_center()
            .w_full()
            .min_w_0()
            .px(px(14.))
            .py(px(11.))
            .rounded_xl()
            .border_1()
            .border_color(border)
            .bg(rgb(surface_color()))
            .shadow_xs()
            .when(focused, |el| {
                el.shadow(vec![gpui::BoxShadow {
                    color: rgb(accent_color()).opacity(0.18).into(),
                    offset: point(px(0.0), px(0.0)),
                    blur_radius: px(0.0),
                    spread_radius: px(3.0),
                    inset: false,
                }])
            })
            .key_context("TextInput")
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::show_character_palette))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::enter))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .child(TextElement { input: cx.entity() }),
            )
    }
}

impl Focusable for TextInput {
    /// Focusable：返回焦点句柄。
    /// Focusable: returns the focus handle.
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
