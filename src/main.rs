mod backup;
mod budget;
mod checkpoint;
mod cli_update;
mod config;
mod custom_cli;
mod group_context;
mod group_task;
mod highlight;
mod i18n;
mod i18n_en;
mod input;
mod ipc;
mod markdown;
mod memory;
mod menubar;
mod multiline;
mod project;
mod report;
mod runner;
mod search;
mod selftest;
mod skills;
mod stream;
mod tasks;
mod trigger;
mod usage;
mod webhook;

/// 本地化格式化宏：按当前语言把中文模板翻译成英文（中文界面原样），再按顺序填入 `{}` 占位符参数。
/// Localised formatting macro: translates the Chinese template for the active language (unchanged in Chinese), then fills `{}` placeholders with the arguments in order.
macro_rules! trf {
    ($fmt:literal $(, $arg:expr)* $(,)?) => {{
        let __i18n_args: Vec<String> = vec![$(format!("{}", $arg)),*];
        i18n::format_tr($fmt, &__i18n_args)
    }};
}

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};

use gpui::prelude::*;
use gpui::{
    ActivationPolicy, App, Background, Bounds, BoxShadow, ClickEvent, ClipboardItem, Context, Div,
    Entity, FocusHandle, FontWeight, Image, ImageFormat, IntoElement, KeyBinding, KeyDownEvent,
    Menu, MenuItem, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PathPromptOptions, QuitMode, Render, ScrollHandle, ScrollStrategy, SharedString, Stateful,
    Subscription, TitlebarOptions, UniformListScrollHandle, Window, WindowAppearance, WindowBounds,
    WindowOptions, actions, div, img, linear_color_stop, linear_gradient, point, px, relative, rgb,
    rgba, size, uniform_list,
};
use gpui_platform::application;

use cli_update::{UpdateStatus, UpdateTarget};
use config::{
    AVATAR_COLORS, BotConfig, BotsFile, CARTOON_AVATARS, CONFIG_VERSION, Group, HISTORIES_VERSION,
    HistoriesFile, MeRole, NotifyRule, Provider, StoredMessage, THINKING_VERSION, ThinkingFile,
    normalize_avatar_style,
};
use input::{InputEvent, TextInput};
use report::Date;
use runner::{CliDetection, RunControl, RunEvent};
use skills::Skill;
use stream::{Activity, ActivityKind, ActivityStatus};

/// 校验 `Cargo.toml` 版本号是否合法：必须为三段式且每段都在 `0`–`25` 内（满 `25` 进位），否则编译期直接报错。
/// Validates the `Cargo.toml` version at compile time: three dot-separated segments, each within `0`–`25` (base-26 carry), failing the build otherwise.
const fn assert_valid_version(version: &str) -> bool {
    let bytes = version.as_bytes();
    let mut index = 0usize;
    let mut dots = 0usize;
    let mut digits = 0usize;
    let mut value = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'.' {
            if digits == 0 || digits > 2 {
                return false;
            }
            dots += 1;
            digits = 0;
            value = 0;
        } else if byte.is_ascii_digit() {
            value = value * 10 + (byte - b'0') as usize;
            if value > 25 {
                return false;
            }
            digits += 1;
        } else {
            return false;
        }
        index += 1;
    }
    dots == 2 && digits > 0 && digits <= 2 && value <= 25
}

/// 编译期版本号断言：出现 `2.8.26` 这类越界段会直接导致编译失败。
/// Compile-time version assertion: out-of-range segments such as `2.8.26` fail the build.
const _: () = assert!(
    assert_valid_version(env!("CARGO_PKG_VERSION")),
    "Cargo.toml 版本号非法：每段必须在 0–25 之间（满 25 需向高位进位，例如 2.8.25 -> 2.9.0）"
);

// Three runtime palettes: a warm sunrise colour-blind-friendly theme, a deep
// teal-indigo aurora starfield, and a pearl-lilac prism rainbow theme.
// Access colours through `pal()`.
#[derive(Clone, Copy)]
struct Palette {
    paper: u32,
    surface: u32,
    sidebar: u32,
    soft: u32,
    ink: u32,
    ink_hover: u32,
    muted: u32,
    faint: u32,
    line: u32,
    line_soft: u32,
    accent: u32,
    amber: u32,
    amber_ink: u32,
    amber_soft: u32,
    warn_line: u32,
    warn_ink: u32,
    danger: u32,
    danger_line: u32,
    danger_soft: u32,
    danger_hover: u32,
    accent_hover: u32,
    accent_soft: u32,
    accent_ink: u32,
    user_bubble: u32,
    user_text: u32,
    code_bg: u32,
    code_text: u32,
    disabled_bg: u32,
    brand_bg: u32,
    ok_soft: u32,
    ok_line: u32,
    avatar_text: u32,
    thought_ink: u32,
    toggle_off: u32,
    knob: u32,
    shadow: u32,
    dawn: bool,
    warp: bool,
    rainbow: bool,
}

/// 黎明曙光主题（色盲友好）：暖象牙晨曦底与 Okabe-Ito 深蓝 / 焦橙状态色，
/// 以蓝/橙而非红/绿区分状态，高对比、低眩光，纯静态无额外动画开销。
/// Dawn theme (colour-vision-deficiency friendly): warm ivory sunrise canvas with
/// Okabe-Ito deep blue / burnt orange state colours, zero animation.
const DAWN_PALETTE: Palette = Palette {
    paper: 0xFFF8EE,
    surface: 0xFFFEFA,
    sidebar: 0xF7EBD9,
    soft: 0xF2E4D0,
    ink: 0x1B2A3A,
    ink_hover: 0x2E4358,
    muted: 0x556777,
    faint: 0x8593A0,
    line: 0xE7D5BC,
    line_soft: 0xF3E7D5,
    accent: 0x0066A8,
    accent_hover: 0x005189,
    accent_soft: 0xDDEFFA,
    accent_ink: 0xFFFFFF,
    amber: 0xA85C00,
    amber_ink: 0x7A4400,
    amber_soft: 0xFFF0D6,
    warn_line: 0xEAC484,
    warn_ink: 0x6B4200,
    danger: 0xC45600,
    danger_line: 0xEBAE88,
    danger_soft: 0xFFE7D4,
    danger_hover: 0xD96100,
    user_bubble: 0xD9EDF8,
    user_text: 0x0B3B5E,
    code_bg: 0xF9F1E3,
    code_text: 0x1E2E3E,
    disabled_bg: 0xEDE2D2,
    brand_bg: 0xE0EFFA,
    ok_soft: 0xDDEFFA,
    ok_line: 0x88C0E8,
    avatar_text: 0xFFFFFF,
    thought_ink: 0x465B6B,
    toggle_off: 0xCED8DE,
    knob: 0xFFFFFF,
    shadow: 0x5A4326,
    dawn: true,
    warp: false,
    rainbow: false,
};

/// 星空跃迁主题：深青靛空底、极光青与星云紫层次与跃迁光轨，纯静态无额外动画开销。
/// Starfield warp theme: deep teal-indigo canvas, aurora aqua nebula layers and violet warp trails.
const WARP_PALETTE: Palette = Palette {
    paper: 0x050C18,
    surface: 0x0B1626,
    sidebar: 0x040A15,
    soft: 0x12293D,
    ink: 0xE6F7F5,
    ink_hover: 0xFFFFFF,
    muted: 0x9AB8C4,
    faint: 0x678795,
    line: 0x1E3A4D,
    line_soft: 0x132738,
    accent: 0x6CE3D8,
    accent_hover: 0x9CF2E9,
    accent_soft: 0x123C41,
    accent_ink: 0x03191A,
    amber: 0xF2BE73,
    amber_ink: 0xFFD9A0,
    amber_soft: 0x2E251D,
    warn_line: 0x524332,
    warn_ink: 0xE8D0AA,
    danger: 0xFF8296,
    danger_line: 0x5C2E3E,
    danger_soft: 0x361C28,
    danger_hover: 0xFFA3B2,
    user_bubble: 0x15394A,
    user_text: 0xDCF8F5,
    code_bg: 0x040C15,
    code_text: 0xC9E6E4,
    disabled_bg: 0x172B3A,
    brand_bg: 0x123244,
    ok_soft: 0x123A3D,
    ok_line: 0x246A6C,
    avatar_text: 0xFFFFFF,
    thought_ink: 0xB2CED4,
    toggle_off: 0x244050,
    knob: 0xE6F7F5,
    shadow: 0x01060C,
    dawn: false,
    warp: true,
    rainbow: false,
};

/// 彩虹国度主题：珠光淡紫底、鸢尾紫强调与宝石七彩柔光带，纯静态无额外动画开销。
/// Rainbow realm theme: pearl-lilac canvas, iris-violet accents and jewel-tone static rainbow ribbons.
const RAINBOW_PALETTE: Palette = Palette {
    paper: 0xF7F6FF,
    surface: 0xFFFFFF,
    sidebar: 0xF0EDFC,
    soft: 0xE6E1F7,
    ink: 0x1F1833,
    ink_hover: 0x382A56,
    muted: 0x5F5478,
    faint: 0x8D82A4,
    line: 0xDCD3F0,
    line_soft: 0xECE6F8,
    accent: 0x6A3FD6,
    accent_hover: 0x8055EB,
    accent_soft: 0xEFE8FF,
    accent_ink: 0xFFFFFF,
    amber: 0xB36A14,
    amber_ink: 0x7E490A,
    amber_soft: 0xFFF2DC,
    warn_line: 0xEBC999,
    warn_ink: 0x6E491B,
    danger: 0xC93D70,
    danger_line: 0xEFAEC6,
    danger_soft: 0xFFE8F0,
    danger_hover: 0xDC4F83,
    user_bubble: 0xE9E0FF,
    user_text: 0x2C1A56,
    code_bg: 0xF5F2FE,
    code_text: 0x2E2545,
    disabled_bg: 0xE8E2F2,
    brand_bg: 0xECE5FF,
    ok_soft: 0xDCF6E9,
    ok_line: 0x9CE0C3,
    avatar_text: 0xFFFFFF,
    thought_ink: 0x4E4266,
    toggle_off: 0xD2C9E6,
    knob: 0xFFFFFF,
    shadow: 0x3E256E,
    dawn: false,
    warp: false,
    rainbow: true,
};

static ACTIVE_THEME: AtomicU8 = AtomicU8::new(2);

fn theme_index(theme: config::Theme) -> u8 {
    match theme {
        config::Theme::Dawn => 0,
        config::Theme::Warp => 1,
        config::Theme::Rainbow => 2,
    }
}

/// 返回当前生效的主题。
/// Returns the active theme.
fn current_theme() -> config::Theme {
    match ACTIVE_THEME.load(Ordering::Relaxed) {
        0 => config::Theme::Dawn,
        1 => config::Theme::Warp,
        _ => config::Theme::Rainbow,
    }
}

/// 返回指定主题对应的调色板。
/// Returns the palette for a given theme.
fn palette_for(theme: config::Theme) -> &'static Palette {
    match theme {
        config::Theme::Dawn => &DAWN_PALETTE,
        config::Theme::Warp => &WARP_PALETTE,
        config::Theme::Rainbow => &RAINBOW_PALETTE,
    }
}

/// 返回当前主题的调色板。
/// Returns the palette for the active theme.
fn pal() -> &'static Palette {
    palette_for(current_theme())
}

/// 切换全局主题并重绘窗口。
/// Switches the active theme and repaints open windows.
fn set_theme_global(theme: config::Theme) {
    ACTIVE_THEME.store(theme_index(theme), Ordering::Relaxed);
    input::set_theme_colors(
        pal().ink,
        pal().faint,
        pal().surface,
        pal().line,
        pal().accent,
    );
}

/// 构建柔和的分层阴影（贴边细影 + 大范围环境影），用于卡片、浮层、气泡与输入区。
/// Builds a soft layered shadow (tight contact + wide ambient) for cards, popovers, bubbles and inputs.
fn soft_shadow(alpha: f32, blur: f32, y: f32) -> Vec<BoxShadow> {
    let ambient: gpui::Hsla = rgb(pal().shadow).opacity(alpha).into();
    let contact: gpui::Hsla = rgb(pal().shadow).opacity(alpha * 0.55).into();
    vec![
        BoxShadow {
            color: ambient,
            offset: point(px(0.0), px(y)),
            blur_radius: px(blur),
            spread_radius: px(-2.0),
            inset: false,
        },
        BoxShadow {
            color: contact,
            offset: point(px(0.0), px(1.0)),
            blur_radius: px(2.0),
            spread_radius: px(0.0),
            inset: false,
        },
    ]
}

/// 返回主题主色渐变背景（左上到右下），用于品牌标识与主按钮的现代质感。
/// Returns the accent gradient background (top-left to bottom-right) for brand marks and primary buttons.
fn accent_gradient() -> Background {
    let (from, to) = match current_theme() {
        config::Theme::Dawn => (0x56B4E9, 0x0066A8),
        config::Theme::Warp => (0x6CE3D8, 0x9B8CFF),
        config::Theme::Rainbow => (0x6A3FD6, 0xEE5C7C),
    };
    linear_gradient(
        135.0,
        linear_color_stop(rgb(from), 0.0),
        linear_color_stop(rgb(to), 1.0),
    )
}

/// 星云渐变背景：极光青蓝过渡到暗夜靛紫，仅用于静态装饰。
/// Static nebula gradient: aurora teal fading into midnight violet-indigo.
fn warp_nebula_gradient() -> Background {
    linear_gradient(
        135.0,
        linear_color_stop(rgb(0x15465A), 0.0),
        linear_color_stop(rgb(0x0A0E2A), 1.0),
    )
}

/// 静态星点坐标（横向比例、纵向比例、边长、不透明度）。
/// Fixed star coordinates (x ratio, y ratio, size, opacity).
const WARP_STARS: [(f32, f32, f32, f32); 16] = [
    (0.04, 0.16, 1.5, 0.62),
    (0.11, 0.54, 2.5, 0.88),
    (0.19, 0.28, 1.5, 0.55),
    (0.27, 0.82, 2.0, 0.72),
    (0.33, 0.11, 2.5, 0.9),
    (0.41, 0.63, 1.5, 0.5),
    (0.49, 0.37, 2.0, 0.82),
    (0.56, 0.88, 1.5, 0.48),
    (0.63, 0.21, 2.5, 0.86),
    (0.71, 0.58, 1.5, 0.64),
    (0.78, 0.32, 2.0, 0.78),
    (0.85, 0.74, 2.5, 0.92),
    (0.92, 0.14, 1.5, 0.58),
    (0.15, 0.92, 2.0, 0.7),
    (0.52, 0.72, 1.5, 0.52),
    (0.88, 0.9, 2.0, 0.66),
];

/// 渲染静态星云底纹：星点与两条极光跃迁光轨，仅用固定坐标绘制，无定时器与常驻动画。
/// Renders a static starfield with two aurora warp trails; no timers or ongoing animation.
fn warp_starfield(id: &'static str) -> impl IntoElement {
    let mut layer = div()
        .id(id)
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .bg(warp_nebula_gradient())
        .overflow_hidden();
    for (index, &(x, y, size, alpha)) in WARP_STARS.iter().enumerate() {
        let star_color = match index % 3 {
            0 => 0xE6F7F5,
            1 => 0x6CE3D8,
            _ => 0xC9B8FF,
        };
        layer = layer.child(
            div()
                .absolute()
                .left(relative(x))
                .top(relative(y))
                .size(px(size))
                .rounded_full()
                .bg(rgb(star_color).opacity(alpha)),
        );
    }
    layer
        .child(
            div()
                .absolute()
                .top(relative(0.38))
                .left(relative(0.03))
                .w(relative(0.94))
                .h(px(1.0))
                .bg(rgb(0x6CE3D8).opacity(0.46)),
        )
        .child(
            div()
                .absolute()
                .top(relative(0.68))
                .left(relative(0.14))
                .w(relative(0.76))
                .h(px(1.0))
                .bg(rgb(0xB79BFF).opacity(0.36)),
        )
}

/// 黎明曙光静态晨光带色值：Okabe-Ito 色盲友好色板，按夜紫→天蓝→金黄→焦橙的日出顺序排列。
/// Static dawn horizon stops from the colour-blind-friendly Okabe-Ito palette in sunrise order.
const DAWN_STOPS: [u32; 6] = [0xCC79A7, 0x0072B2, 0x56B4E9, 0xF0E442, 0xE69F00, 0xD55E00];

/// 渲染静态黎明晨光带：六段 Okabe-Ito 色块，无定时器与常驻动画。
/// Renders a static dawn horizon ribbon with six Okabe-Ito colour bands; no timers or animation.
fn dawn_horizon(id: &'static str) -> impl IntoElement {
    let mut band = div()
        .id(id)
        .relative()
        .flex()
        .w_full()
        .h_full()
        .overflow_hidden();
    for &color in &DAWN_STOPS {
        band = band.child(div().flex_1().h_full().bg(rgb(color).opacity(0.9)));
    }
    band
}

/// 彩虹国度七色柔光带色值（玫红、橘、暖金、翡翠、天青、鸢尾、兰紫）。
/// Static rainbow ribbon stops (rose, tangerine, sun, jade, sky, iris, orchid).
const RAINBOW_STOPS: [u32; 7] = [
    0xEE5C7C, 0xF59A50, 0xF0CE4E, 0x4EC99B, 0x49B6EB, 0x7368E8, 0xD975D6,
];

/// 渲染静态彩虹光带：七段宝石柔色与低透明度柔光斑，无定时器与常驻动画。
/// Renders a static rainbow ribbon with jewel-tone colour bands and light blooms; no timers or ongoing animation.
fn rainbow_ribbon(id: &'static str) -> impl IntoElement {
    let mut band = div()
        .id(id)
        .relative()
        .flex()
        .w_full()
        .h_full()
        .overflow_hidden();
    for &color in &RAINBOW_STOPS {
        band = band.child(div().flex_1().h_full().bg(rgb(color).opacity(0.82)));
    }
    band.child(
        div()
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .bg(rgb(0xFFFFFF).opacity(0.14)),
    )
    .child(
        div()
            .absolute()
            .left(relative(0.12))
            .top(relative(0.2))
            .size(px(24.0))
            .rounded_full()
            .bg(rgb(0xFFFFFF).opacity(0.36)),
    )
    .child(
        div()
            .absolute()
            .left(relative(0.58))
            .top(relative(0.3))
            .size(px(20.0))
            .rounded_full()
            .bg(rgb(0xFFFFFF).opacity(0.28)),
    )
}

/// 把主题应用到窗口外观（背景等）。
/// Applies a theme to the open window appearance.
fn apply_window_theme(theme: config::Theme, cx: &App) {
    set_theme_global(theme);
    cx.set_window_appearance(Some(match theme {
        config::Theme::Dawn | config::Theme::Rainbow => WindowAppearance::Light,
        config::Theme::Warp => WindowAppearance::Dark,
    }));
}

/// 按设置显示或隐藏 macOS Dock 图标。
/// Shows or hides the macOS Dock icon according to the setting.
fn apply_dock_policy(hide: bool, cx: &mut App) {
    cx.set_activation_policy(if hide {
        ActivationPolicy::Accessory
    } else {
        ActivationPolicy::Regular
    });
}

/// 构建 macOS 顶部原生应用菜单，文案随当前语言变化。
/// Builds the native macOS application menu, respecting the active UI language.
fn app_menus(hide_dock_icon: bool) -> Vec<Menu> {
    let dock_label = if hide_dock_icon {
        i18n::t("显示 Dock 图标")
    } else {
        i18n::t("隐藏 Dock 图标")
    };
    vec![
        Menu::new("IsMe").items([
            MenuItem::action(dock_label, ToggleDockIcon),
            MenuItem::separator(),
            MenuItem::action(i18n::t("退出 IsMe"), QuitApp),
        ]),
        Menu::new(i18n::t("对话")).items([
            MenuItem::action(i18n::t("打开对话"), OpenChatView),
            MenuItem::action(i18n::t("打开工作台"), OpenStudio),
            MenuItem::separator(),
            MenuItem::action(i18n::t("全局搜索"), ToggleSearch),
            MenuItem::action(i18n::t("导出对话"), ExportChat),
            MenuItem::action(i18n::t("设置"), OpenSettings),
        ]),
    ]
}

/// 按菜单动作顺序生成状态栏下拉菜单文案。
/// Builds status-bar menu labels in the order of `MENU_ACTIONS`.
fn menubar_labels(hide_dock_icon: bool) -> Vec<String> {
    menubar::MENU_ACTIONS
        .iter()
        .map(|action| {
            let label = match action {
                menubar::MenuAction::Chat => i18n::t("打开对话"),
                menubar::MenuAction::Studio => i18n::t("打开工作台"),
                menubar::MenuAction::Search => i18n::t("全局搜索"),
                menubar::MenuAction::ExportChat => i18n::t("导出对话"),
                menubar::MenuAction::Settings => i18n::t("设置"),
                menubar::MenuAction::ToggleDockIcon => {
                    if hide_dock_icon {
                        i18n::t("显示 Dock 图标")
                    } else {
                        i18n::t("隐藏 Dock 图标")
                    }
                }
                menubar::MenuAction::Quit => i18n::t("退出 IsMe"),
            };
            label.to_string()
        })
        .collect()
}

const DIRTY_STATUS: &str = "有未保存的修改，点击“保存配置”写入 bots.json。";
const HISTORY_MAX_MESSAGES: usize = 30;
const HISTORY_MAX_BYTES: usize = 1024 * 1024;

// Project progress pane and thinking panel limits.
const TREE_ROW_H: f32 = 22.0;
const CONTENT_ROW_H: f32 = 18.0;
const SIDEBAR_W: f32 = 236.0;
const SIDEBAR_MIN_W: f32 = 180.0;
const SIDEBAR_MAX_W: f32 = 420.0;
const RAIL_W: f32 = 56.0;
const TREE_COL_W: f32 = 260.0;
const TREE_MIN_W: f32 = 160.0;
const TREE_MAX_W: f32 = 560.0;
/// Hit area of the draggable divider between resizable panels.
const RESIZE_HANDLE: f32 = 6.0;
/// Right-hand column (thinking + dialog + CLI output) takes one third of the window.
const CHAT_SIDE_FRACTION: f32 = 1.0 / 3.0;
const CHAT_SIDE_MIN_W: f32 = 360.0;
const CHAT_SIDE_MIN_FRACTION: f32 = 0.18;
const CHAT_SIDE_MAX_FRACTION: f32 = 0.6;
/// Thinking panel height as a fraction of the window; the dialog below fills the rest.
const THINK_DEFAULT_FRACTION: f32 = 0.45;
const THINK_MIN_FRACTION: f32 = 0.2;
const THINK_MAX_FRACTION: f32 = 0.75;
/// The thinking panel starts collapsed; click its header to expand.
const THINKING_OPEN_BY_DEFAULT: bool = false;
/// Thinking entries are kept in full until the user clears them explicitly.
const WORKSPACE_POLL_MS: u64 = 700;
/// 群聊机器人就绪/执行状态（w/r）与「我」执行队列的轮询间隔。
/// Poll interval for group bot w/r status counts and "Me" execution queues.
const GROUP_STATUS_POLL_MS: u64 = 200;

actions!(
    isme,
    [
        QuitApp,
        SelectPrevBot,
        SelectNextBot,
        ExportChat,
        OpenSettings,
        ToggleSearch,
        ToggleDockIcon,
        OpenStudio,
        OpenChatView
    ]
);

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Chat,
    GroupChat,
    Settings,
    Create,
    CreateGroup,
    Studio,
    Global,
}

/// 合并窗口内的五个标签：凝练精华、展示自我、任务队列、CLI 更新与思维沉淀。
/// Tabs inside the combined studio window: skills, showcase, tasks, CLI updates and memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StudioTab {
    Skills,
    Boss,
    Tasks,
    CliUpdates,
    Memory,
}

impl StudioTab {
    /// 标签的中文名称，用于界面与英文词典键。
    /// Chinese label of the tab, used in UI and as the English dictionary key.
    fn label(self) -> &'static str {
        match self {
            StudioTab::Skills => i18n::t("凝练精华"),
            StudioTab::Boss => i18n::t("展示自我"),
            StudioTab::Tasks => i18n::t("任务队列"),
            StudioTab::CliUpdates => i18n::t("CLI 更新"),
            StudioTab::Memory => i18n::t("思维沉淀"),
        }
    }

    /// 标签按钮的稳定界面 ID。
    /// Stable UI element ID of the tab button.
    fn id(self) -> &'static str {
        match self {
            StudioTab::Skills => "studio-tab-skills",
            StudioTab::Boss => "studio-tab-boss",
            StudioTab::Tasks => "studio-tab-tasks",
            StudioTab::CliUpdates => "studio-tab-cli-updates",
            StudioTab::Memory => "studio-tab-memory",
        }
    }
}

impl View {
    /// 返回视图的中文名称，用于用户行为日志。
    /// Returns the view's Chinese name used in user-action logs.
    fn label(self) -> &'static str {
        match self {
            View::Chat => i18n::t("对话"),
            View::GroupChat => i18n::t("群聊"),
            View::Settings => i18n::t("机器人设置"),
            View::Create => i18n::t("新建机器人"),
            View::CreateGroup => i18n::t("创建群聊"),
            View::Studio => i18n::t("工作台"),
            View::Global => i18n::t("设置"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    User,
    Assistant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RunStatus {
    Done,
    Running,
    Stopping,
    Failed,
    Cancelled,
}

#[derive(Clone)]
struct Message {
    role: Role,
    content: String,
    log: String,
    status: RunStatus,
    detail: String,
    truncated: bool,
    log_truncated: bool,
    /// Unix seconds: user message send time or bot reply time.
    timestamp: Option<u64>,
}

impl Message {
    /// 构造一条用户消息（记录发送时间）。
    /// Builds a user message with its send time.
    fn user(content: String) -> Self {
        Message {
            role: Role::User,
            content,
            log: String::new(),
            status: RunStatus::Done,
            detail: String::new(),
            truncated: false,
            log_truncated: false,
            timestamp: Some(tasks::unix_now()),
        }
    }

    /// 构造一条运行中的助手占位消息（回复时间待完成写入）。
    /// Builds a placeholder assistant message in the running state.
    fn assistant_running() -> Self {
        Message {
            role: Role::Assistant,
            content: String::new(),
            log: String::new(),
            status: RunStatus::Running,
            detail: i18n::t("运行中…").to_string(),
            truncated: false,
            log_truncated: false,
            timestamp: None,
        }
    }

    /// 构造一条已完成的助手消息（带耗时等详情与回复时间）。
    /// Builds a finished assistant message with detail text and reply time.
    fn assistant_done(content: String, detail: &str) -> Self {
        Message {
            role: Role::Assistant,
            content,
            log: String::new(),
            status: RunStatus::Done,
            detail: detail.to_string(),
            truncated: false,
            log_truncated: false,
            timestamp: Some(tasks::unix_now()),
        }
    }

    /// 返回本地可读的发送 / 回复时间（未记录时为空串）。
    /// Returns the local send / reply time label, empty when unknown.
    fn time_label(&self) -> String {
        self.timestamp
            .map(config::format_local_time)
            .unwrap_or_default()
    }

    /// 估算消息占用的字节数（用于历史裁剪）。
    /// Estimates the message size in bytes for history trimming.
    fn bytes(&self) -> usize {
        self.content.len() + self.log.len() + self.detail.len()
    }

    /// 把消息转为持久化结构。
    /// Converts the message into its stored form.
    fn to_stored(&self) -> StoredMessage {
        StoredMessage {
            role: match self.role {
                Role::User => "user",
                Role::Assistant => "assistant",
            }
            .to_string(),
            content: self.content.clone(),
            log: self.log.clone(),
            status: match self.status {
                RunStatus::Done => "done",
                RunStatus::Running => "running",
                RunStatus::Stopping => "stopping",
                RunStatus::Failed => "failed",
                RunStatus::Cancelled => "cancelled",
            }
            .to_string(),
            detail: self.detail.clone(),
            truncated: self.truncated,
            log_truncated: self.log_truncated,
            timestamp: self.timestamp,
        }
    }

    /// 从持久化结构恢复消息。
    /// Restores a message from its stored form.
    fn from_stored(stored: StoredMessage) -> Self {
        let role = if stored.role == "user" {
            Role::User
        } else {
            Role::Assistant
        };
        // Runs that were still in flight when the app quit can never resume.
        let status = match stored.status.as_str() {
            "done" => RunStatus::Done,
            "cancelled" => RunStatus::Cancelled,
            "running" | "stopping" => {
                return Message {
                    role,
                    content: stored.content,
                    log: stored.log,
                    status: RunStatus::Failed,
                    detail: i18n::t("已中断 · 上次运行未完成").to_string(),
                    truncated: stored.truncated,
                    log_truncated: stored.log_truncated,
                    timestamp: stored.timestamp,
                };
            }
            _ => RunStatus::Failed,
        };
        Message {
            role,
            content: stored.content,
            log: stored.log,
            status,
            detail: stored.detail,
            truncated: stored.truncated,
            log_truncated: stored.log_truncated,
            timestamp: stored.timestamp,
        }
    }
}

/// 把消息历史转换为精炼用的对话记录。
/// Converts message history into transcript messages for skill distillation.
fn transcript_messages(history: &[Message]) -> Vec<skills::TranscriptMessage> {
    history
        .iter()
        .filter_map(|message| {
            let content = message.content.trim();
            if content.is_empty() {
                return None;
            }
            Some(skills::TranscriptMessage {
                is_user: message.role == Role::User,
                content: content.to_string(),
            })
        })
        .collect()
}

/// 把一条警告追加到配置警告位。
/// Appends a warning to the config-warning slot.
fn append_warning(target: &mut Option<String>, message: String) {
    match target {
        Some(existing) => {
            if !existing.contains(&message) {
                existing.push('；');
                existing.push_str(&message);
            }
        }
        None => *target = Some(message),
    }
}

struct DistillJob {
    control: Arc<RunControl>,
}

impl Drop for DistillJob {
    /// 精炼任务结束时杀死其子进程。
    /// Kills the distillation process when the job ends or the app exits.
    fn drop(&mut self) {
        // Never leave a distillation process behind when the app exits or the job ends.
        self.control.kill_now();
    }
}

/// One in-flight "merge selected memories with the folder's bot" job.
struct MemoryMergeJob {
    seq: u64,
    /// Bot folder receiving the merged memory (`<memory root>/<folder>/`).
    folder: String,
    mode: memory::MergeMode,
    /// Source file names in merge order (oldest first).
    sources: Vec<String>,
    control: Arc<RunControl>,
}

impl Drop for MemoryMergeJob {
    /// 记忆合并任务结束时杀死其子进程。
    /// Kills the memory-merge process when the job ends.
    fn drop(&mut self) {
        self.control.kill_now();
    }
}

/// 一次进行中的展示自我报告生成任务。
/// One in-flight 展示自我 report generation job.
struct BossReportJob {
    seq: u64,
    control: Arc<RunControl>,
    /// 启动时确定的报告文件名（重名时完成写入前再追加数字）。
    /// Report file name chosen at start (renamed with a number before writing if taken).
    report_name: String,
}

impl Drop for BossReportJob {
    /// 报告生成任务结束时杀死其子进程。
    /// Kills the report-generation process when the job ends.
    fn drop(&mut self) {
        self.control.kill_now();
    }
}

/// 展示自我候选文件日期筛选下拉菜单的类型（年 / 月）。
/// Which date-filter dropdown (year / month) is open for boss candidate files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BossFilterMenu {
    Year,
    Month,
}

impl BossFilterMenu {
    /// 返回该筛选下拉框的界面 ID 前缀。
    /// Returns the UI id prefix shared by this filter's trigger and menu.
    fn id_prefix(self) -> &'static str {
        match self {
            BossFilterMenu::Year => "boss-filter-year",
            BossFilterMenu::Month => "boss-filter-month",
        }
    }
}

/// One bot folder group of memories shown in the composer's shared memory picker.
struct ChatMemoryBot {
    /// Bot folder name under the memory root (shared by every bot's composer).
    folder: String,
    /// Date folders inside that bot folder, newest first.
    dates: Vec<ChatMemoryDate>,
}

/// One date folder group of memory files shown in the composer's shared memory picker.
struct ChatMemoryDate {
    /// Date folder name under a bot's memory folder (`YYYYMMDD` or a legacy name).
    date: String,
    /// Memory files inside that date folder, newest first.
    files: Vec<ChatMemoryFile>,
}

/// One selectable memory file in the composer's memory picker.
#[derive(Clone, Debug, Default)]
struct ChatMemoryFile {
    /// File name shown in the picker.
    name: String,
    /// Path relative to the memory root (`<bot>/<date>/<file>.md`).
    rel: String,
}

/// Data captured when a run starts and written into the 思维沉淀 when it ends.
#[derive(Clone)]
struct MemoryRun {
    /// File-safe creation time (`YYYY-MM-DD_HH-MM-SS`).
    stamp: String,
    /// Human readable creation time (`YYYY-MM-DD HH:MM:SS`).
    started_at: String,
    /// Effective bot configuration used for this run, before persona / Skill
    /// injection (so the record keeps the original role / system prompt).
    bot: BotConfig,
    command: String,
    args: Vec<String>,
    prompt_arg: bool,
    stdin_prompt: bool,
    /// The task text actually handed to the CLI (may carry the persona prefix).
    effective_task: String,
    /// Skills active for this run, with their instruction bodies.
    skills: Vec<memory::MemorySkill>,
    /// Memory-root-relative paths the user chose to feed to the AI for this run.
    memory_refs: Vec<String>,
    trigger: String,
}

struct ActiveRun {
    msg_idx: usize,
    control: Arc<RunControl>,
    started: Instant,
    /// Ids of notification rules already used along this chain (cycle guard).
    chain_used: Vec<String>,
    /// Id of the persisted task backing this run, if any.
    task_id: String,
    /// Id of the pre-task checkpoint, if any.
    checkpoint_id: String,
    /// 本次运行解析到的真实 token 用量（若有）。
    /// Real token usage parsed from this run's CLI output, if any.
    usage: Option<usage::UsageSample>,
    /// 实际发给 CLI 的任务文本，用于无真实 usage 时估算输入 token。
    /// Effective prompt sent to the CLI, used to estimate input tokens when no real usage exists.
    usage_prompt: String,
    /// Context snapshot for the 思维沉淀 record written when the run finishes.
    memory: MemoryRun,
}

impl Drop for ActiveRun {
    /// 运行句柄释放时杀死整个子进程组。
    /// Kills the running child process group when the run handle drops.
    fn drop(&mut self) {
        // Never leave a child process behind when the run is replaced or the app exits.
        self.control.kill_now();
    }
}

/// A submission whose workspace snapshot is still being captured off-thread.
struct PreparingRun {
    /// Ids of notification rules already used along this chain (cycle guard).
    chain_used: Vec<String>,
    /// Id of the persisted task backing this run, if any.
    task_id: String,
    /// Context snapshot handed to the resulting [`ActiveRun`].
    memory: MemoryRun,
}

/// 一次 CLI 运行提交的具名字段集合，避免长参数列表错位。
/// Named fields describing one CLI run submission, avoiding positional mistakes.
struct RunSubmission {
    prompt: String,
    speaker: String,
    chain_used: Vec<String>,
    memory_refs: Vec<String>,
    task_id: Option<String>,
    /// 群聊思维沉淀最近摘要（仅群任务注入）。
    /// Bounded recent shared group context (injected for group tasks only).
    group_context: String,
}

/// 后台快照与 CLI 启动完成后的提交结果。
/// Outcome of the background workspace snapshot and CLI spawn.
struct SubmitOutcome {
    prompt: String,
    speaker: String,
    root: PathBuf,
    remote_host: Option<String>,
    snap: Option<checkpoint::Checkpoint>,
    capture: project::Capture,
    spawned: Result<(async_channel::Receiver<RunEvent>, Arc<RunControl>), String>,
}

/// 一次性 CLI 调用的标准输出与退出状态。
/// Stdout and exit status of a one-shot CLI call.
struct CliOutcome {
    stdout: String,
    outcome: Option<(Option<i32>, bool)>,
}

/// Skill 精炼结果的元信息。
/// Metadata attached to a refined Skill.
struct SkillRefine<'a> {
    draft: skills::SkillDraft,
    refined_by: &'a str,
    suffix: &'a str,
}

/// A notification waiting for its target bot's run slot to become free.
#[derive(Clone)]
struct NotifyJob {
    /// Id of the persisted task backing this notification.
    task_id: String,
    target_bot_id: String,
    source_name: String,
    prompt: String,
    /// Rule ids used so far, including the edge that produced this job.
    chain_used: Vec<String>,
}

/// Kind of one thinking-panel entry.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ThinkKind {
    /// Divider marking the start of one run.
    Run,
    Thought,
    Tool,
    Notice,
    Error,
}

impl ThinkKind {
    /// 返回思考条目类型的存储字符串。
    /// Returns the stored string form of the kind.
    fn as_str(self) -> &'static str {
        match self {
            ThinkKind::Run => "run",
            ThinkKind::Thought => "thought",
            ThinkKind::Tool => "tool",
            ThinkKind::Notice => "notice",
            ThinkKind::Error => "error",
        }
    }

    /// 从存储字符串解析思考条目类型。
    /// Parses a kind from its stored string, defaulting to text.
    fn from_str(raw: &str) -> ThinkKind {
        match raw {
            "run" => ThinkKind::Run,
            "tool" => ThinkKind::Tool,
            "notice" => ThinkKind::Notice,
            "error" => ThinkKind::Error,
            _ => ThinkKind::Thought,
        }
    }
}

/// One line item in the thinking-process panel.
#[derive(Clone)]
struct ThinkEntry {
    /// Upsert key for tool / notice / error entries; `None` for thought text.
    id: Option<String>,
    kind: ThinkKind,
    title: String,
    text: String,
    status: Option<ActivityStatus>,
}

impl ThinkEntry {
    /// 把思考条目转为持久化形式。
    /// Converts the entry into its stored form.
    fn to_stored(&self) -> config::StoredThinkEntry {
        config::StoredThinkEntry {
            id: self.id.clone(),
            kind: self.kind.as_str().to_string(),
            title: self.title.clone(),
            text: self.text.clone(),
            status: match self.status {
                Some(ActivityStatus::Running) => "running",
                Some(ActivityStatus::Done) => "done",
                Some(ActivityStatus::Failed) => "failed",
                None => "",
            }
            .to_string(),
        }
    }

    /// 从持久化形式恢复思考条目。
    /// Restores an entry from its stored form.
    fn from_stored(stored: &config::StoredThinkEntry) -> Self {
        ThinkEntry {
            id: stored.id.clone(),
            kind: ThinkKind::from_str(&stored.kind),
            title: stored.title.clone(),
            text: stored.text.clone(),
            status: match stored.status.as_str() {
                "running" => Some(ActivityStatus::Running),
                "done" => Some(ActivityStatus::Done),
                "failed" => Some(ActivityStatus::Failed),
                _ => None,
            },
        }
    }
}

/// 返回单条思考条目的纯文本（用于复制）。
/// Plain-text form of one entry for the clipboard.
fn think_entry_text(entry: &ThinkEntry) -> String {
    match entry.kind {
        ThinkKind::Run => {
            if entry.title.is_empty() {
                String::new()
            } else {
                format!("—— {} ——", entry.title)
            }
        }
        ThinkKind::Thought => entry.text.clone(),
        ThinkKind::Tool | ThinkKind::Notice | ThinkKind::Error => {
            if entry.text.is_empty() {
                entry.title.clone()
            } else {
                format!("{}\n{}", entry.title, entry.text)
            }
        }
    }
}

/// 返回整段思考日志的纯文本（用于复制）。
/// Plain-text form of the whole thinking log for the clipboard.
fn thinking_export_text(entries: &[ThinkEntry]) -> String {
    entries
        .iter()
        .map(think_entry_text)
        .filter(|piece| !piece.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Live reasoning / tool timeline of one bot, accumulated across runs until cleared.
struct ThinkState {
    entries: Vec<ThinkEntry>,
    phase: String,
    running: bool,
    duration: Option<Duration>,
    /// Whether new reasoning text continues the last thought entry.
    open_thought: bool,
}

impl ThinkState {
    /// 创建空的思考面板状态。
    /// Creates an empty thinking-panel state.
    fn new() -> Self {
        ThinkState {
            entries: Vec::new(),
            phase: String::new(),
            running: false,
            duration: None,
            open_thought: false,
        }
    }

    /// 把思考状态转为持久化日志。
    /// Converts the thinking state into its stored form.
    fn to_stored(&self) -> config::StoredThinkLog {
        config::StoredThinkLog {
            entries: self.entries.iter().map(ThinkEntry::to_stored).collect(),
            phase: self.phase.clone(),
            duration_ms: self.duration.map(|d| d.as_millis() as u64),
        }
    }

    /// 从持久化日志恢复思考状态。
    /// Restores the thinking state from stored data.
    fn from_stored(stored: &config::StoredThinkLog) -> Self {
        ThinkState {
            entries: stored.entries.iter().map(ThinkEntry::from_stored).collect(),
            phase: stored.phase.clone(),
            running: false,
            duration: stored.duration_ms.map(Duration::from_millis),
            open_thought: false,
        }
    }

    /// 标记新一轮运行开始（保留此前记录）。
    /// Marks the start of a new run, keeping all earlier records intact.
    fn start_run(&mut self) {
        self.open_thought = false;
        self.phase = i18n::t("正在启动…").to_string();
        self.running = true;
        self.duration = None;
        let seq = self
            .entries
            .iter()
            .filter(|e| e.kind == ThinkKind::Run)
            .count()
            + 1;
        self.entries.push(ThinkEntry {
            id: None,
            kind: ThinkKind::Run,
            title: trf!("第 {} 次运行 · {}", seq, clock_hms()),
            text: String::new(),
            status: None,
        });
    }

    /// 追加流式推理文本，延续当前思考块。
    /// Appends streamed reasoning text, continuing the open thought block.
    fn append_thought(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if self.open_thought
            && let Some(last) = self.entries.last_mut()
            && last.kind == ThinkKind::Thought
            && last.id.is_none()
        {
            last.text.push_str(text);
            return;
        }
        let raw = text.trim_start_matches('\n');
        if raw.trim().is_empty() {
            return;
        }
        self.entries.push(ThinkEntry {
            id: None,
            kind: ThinkKind::Thought,
            title: i18n::t("思考").to_string(),
            text: raw.to_string(),
            status: None,
        });
        self.open_thought = true;
    }

    /// 结束当前思考块，使后续推理另起一块。
    /// Closes the current thought block so the next reasoning text starts a new one.
    fn close_thought(&mut self) {
        self.open_thought = false;
    }

    /// 回退最近流式输出的思考字节（重试场景）。
    /// Retracts the most recently streamed reasoning bytes after a retried attempt.
    fn rollback_thought(&mut self, bytes: usize) {
        let mut remaining = bytes;
        while remaining > 0 {
            let Some(last) = self.entries.last_mut() else {
                break;
            };
            if last.kind != ThinkKind::Thought || last.id.is_some() {
                break;
            }
            if last.text.len() <= remaining {
                remaining -= last.text.len();
                self.entries.pop();
            } else {
                let mut cut = last.text.len() - remaining;
                while cut < last.text.len() && !last.text.is_char_boundary(cut) {
                    cut += 1;
                }
                last.text.truncate(cut);
                remaining = 0;
            }
        }
    }

    /// 按 id 插入或更新一条工具 / 提示活动。
    /// Inserts or updates a tool / notice activity by id.
    fn upsert_activity(&mut self, activity: Activity) {
        let kind = match activity.kind {
            ActivityKind::Tool => ThinkKind::Tool,
            ActivityKind::Notice => ThinkKind::Notice,
            ActivityKind::Error => ThinkKind::Error,
        };
        let text = activity.detail;
        self.close_thought();
        if let Some(existing) = self
            .entries
            .iter_mut()
            .find(|entry| entry.id.as_deref() == Some(activity.id.as_str()))
        {
            // Keep the concrete tool name when a bare "结果" update arrives.
            if !(activity.title == "工具 · 结果" && existing.title != "工具 · 结果") {
                existing.title = activity.title;
            }
            existing.text = text;
            existing.status = Some(activity.status);
            return;
        }
        self.entries.push(ThinkEntry {
            id: Some(activity.id),
            kind,
            title: activity.title,
            text,
            status: Some(activity.status),
        });
    }

    /// 结束本轮思考并记录耗时。
    /// Closes the run and records its duration.
    fn finish(&mut self, duration: Duration) {
        self.running = false;
        self.duration = Some(duration);
        self.close_thought();
    }

    /// 本轮（最后一个分割条之后）是否产生了内容。
    /// Whether the current run (entries after the last run divider) produced anything.
    fn current_run_has_detail(&self) -> bool {
        let count = self
            .entries
            .iter()
            .rev()
            .take_while(|entry| entry.kind != ThinkKind::Run)
            .count();
        count > 0
    }

    /// 追加一条运行失败原因的说明。
    /// Adds an error entry explaining why the run failed without any output.
    fn push_run_error(&mut self, text: String) {
        self.close_thought();
        self.entries.push(ThinkEntry {
            id: None,
            kind: ThinkKind::Error,
            title: i18n::t("运行失败").to_string(),
            text,
            status: Some(ActivityStatus::Failed),
        });
    }
}

/// Project progress pane state for the selected bot's workspace.
#[derive(Default)]
struct WorkspaceState {
    bot: usize,
    root: PathBuf,
    tree: Vec<project::TreeNode>,
    /// Indices of `tree` visible under `collapsed`.
    tree_view: Vec<usize>,
    tree_truncated: bool,
    scan_truncated: bool,
    scan_error: Option<String>,
    baseline: Option<Arc<project::Baseline>>,
    changes: Vec<project::FileChange>,
    change_map: BTreeMap<String, project::FileChange>,
    /// Path of the currently opened file in the content viewer.
    content_path: Option<String>,
    /// Syntax-highlighted contents of the opened file.
    content: Option<project::FileContent>,
    collapsed: HashSet<String>,
    updated_at: Option<String>,
    /// SSH host when the selected bot runs remotely; the project pane then
    /// shows a remote notice instead of scanning the local filesystem.
    remote: Option<String>,
}

/// Cached Markdown contents of the open group's `~/.isme/chat/<group>.md`.
struct GroupChatView {
    group_id: String,
    group_name: String,
    path: Option<PathBuf>,
    text: String,
    /// 解析后的消息列表缓存，避免每次重绘都重新解析整份 Markdown。
    messages: Vec<(String, String, String)>,
    /// 记录文件指纹（修改时间纳秒 + 字节长度），供 200ms 轮询跳过未变化文件的读取。
    stamp: Option<(u128, u64)>,
    truncated: bool,
    error: Option<String>,
}

/// 判定群聊视口离开底部的容差（像素）。
/// Distance tolerance for treating the group transcript as pinned to the bottom.
const GROUP_CHAT_BOTTOM_TOLERANCE: f32 = 2.0;

/// 计算群聊视口距离底部的像素差（贴底时为 0）。
/// Returns how far the group transcript viewport is above the bottom (0 when pinned).
fn group_chat_gap_to_bottom(offset_y: f32, max_y: f32) -> f32 {
    // 贴底时 offset_y == -max_y；向上滚动后 offset_y 变大，与最大偏移之差即离底像素。
    (offset_y + max_y).max(0.0)
}

/// 读取群聊记录文件的轻量指纹（修改时间纳秒 + 字节长度），用于轮询去重。
/// Lightweight metadata stamp (mtime nanos + byte length) used to skip unchanged transcript reads.
fn transcript_file_stamp(path: &Path) -> Option<(u128, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((modified.as_nanos(), meta.len()))
}

/// Cached preview of one file opened in the 思维沉淀 browser.
struct MemoryPreview {
    rel: String,
    name: String,
    text: String,
    truncated: bool,
    error: Option<String>,
}

/// 返回当前本地时间的 HH:MM:SS。
/// HH:MM:SS local time for the updated-at stamp.
fn clock_hms() -> String {
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut tm).is_null() {
            return String::new();
        }
        format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec)
    }
}

/// 解析机器人的工作目录（空 cwd 跟随设置默认目录）。
/// Resolves the working directory a bot runs in; an empty cwd follows the Global Settings default project directory.
fn bot_root(bot: &BotConfig, default_dir: &str) -> PathBuf {
    let raw = if bot.cwd.trim().is_empty() {
        let fallback = default_dir.trim();
        if fallback.is_empty() {
            config::default_cwd()
        } else {
            fallback.to_string()
        }
    } else {
        bot.cwd.trim().to_string()
    };
    config::expand_tilde(&raw).unwrap_or_else(|_| PathBuf::from(raw))
}

/// 解析本次运行的有效工作目录（手动选择优先）。
/// Resolves the effective workspace directory for a run: a manually chosen directory overrides the bot's configured cwd.
fn workspace_dir_for(bot: &BotConfig, override_dir: Option<&Path>, default_dir: &str) -> PathBuf {
    override_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(|| bot_root(bot, default_dir))
}

/// Inputs of the 设置 page (global defaults, not tied to any bot).
struct GlobalFields {
    default_cwd: Entity<TextInput>,
    global_env: Entity<TextInput>,
    merge_lossless_prompt: Entity<TextInput>,
    merge_compact_prompt: Entity<TextInput>,
    max_request_input_tokens: Entity<TextInput>,
    daily_budget_tokens: Entity<TextInput>,
    input_price_per_million: Entity<TextInput>,
    output_price_per_million: Entity<TextInput>,
    daily_cost_budget: Entity<TextInput>,
}

impl GlobalFields {
    /// 返回设置表单的全部文本输入框。
    /// All text inputs in the global settings form.
    fn all(&self) -> [&Entity<TextInput>; 9] {
        [
            &self.default_cwd,
            &self.global_env,
            &self.merge_lossless_prompt,
            &self.merge_compact_prompt,
            &self.max_request_input_tokens,
            &self.daily_budget_tokens,
            &self.input_price_per_million,
            &self.output_price_per_million,
            &self.daily_cost_budget,
        ]
    }
}

/// 创建设置表单的输入框集合。
/// Creates the text inputs for the global settings page.
fn new_global_fields(cx: &mut Context<LightAgent>) -> GlobalFields {
    GlobalFields {
        default_cwd: make_input(cx, "~/Projects", ""),
        global_env: make_input(cx, "KEY=VALUE; OTHER=...", ""),
        merge_lossless_prompt: make_input(cx, "可选：无损合并提示词；留空使用内置无损合并要求", ""),
        merge_compact_prompt: make_input(cx, "可选：压缩合并提示词；留空使用内置压缩合并要求", ""),
        max_request_input_tokens: make_input(cx, "0", ""),
        daily_budget_tokens: make_input(cx, "0", ""),
        input_price_per_million: make_input(cx, "例如：3.0", ""),
        output_price_per_million: make_input(cx, "例如：15.0", ""),
        daily_cost_budget: make_input(cx, "0 表示不限制", ""),
    }
}

/// 侧栏群聊条目框尺寸参数：紧凑 / 标准 / 宽松三档。
/// Sidebar group box metrics for the compact / standard / relaxed presets.
#[derive(Clone, Copy)]
struct GroupBoxMetrics {
    pad_x: f32,
    pad_y: f32,
    gap: f32,
    font: f32,
    action: f32,
    action_font: f32,
    chip_px: f32,
    chip_py: f32,
    chip_font: f32,
}

/// 返回指定群聊框大小代码对应的尺寸参数（未知值按标准处理）。
/// Returns the sidebar group box metrics for a size code (unknown values fall back to standard).
fn group_box_metrics(size: &str) -> GroupBoxMetrics {
    match config::normalize_group_box_size(size).as_str() {
        "compact" => GroupBoxMetrics {
            pad_x: 5.0,
            pad_y: 4.0,
            gap: 5.0,
            font: 10.5,
            action: 18.0,
            action_font: 11.0,
            chip_px: 5.0,
            chip_py: 1.0,
            chip_font: 9.0,
        },
        "relaxed" => GroupBoxMetrics {
            pad_x: 10.0,
            pad_y: 10.0,
            gap: 8.0,
            font: 12.5,
            action: 24.0,
            action_font: 13.0,
            chip_px: 8.0,
            chip_py: 4.0,
            chip_font: 10.5,
        },
        _ => GroupBoxMetrics {
            pad_x: 6.0,
            pad_y: 6.0,
            gap: 6.0,
            font: 11.5,
            action: 20.0,
            action_font: 12.0,
            chip_px: 6.0,
            chip_py: 2.0,
            chip_font: 9.5,
        },
    }
}

/// 渲染设置页的群聊框大小选择行（紧凑 / 标准 / 宽松，立即生效并写入 ui.json）。
/// Group box size picker shown on the Settings page (compact / standard / relaxed; applies immediately and saves to ui.json).
fn group_box_size_options_row(active_size: &str, cx: &mut Context<LightAgent>) -> Div {
    let active = config::normalize_group_box_size(active_size);
    let mut row = div().flex().items_center().gap(px(10.0));
    for (value, id, title, subtitle) in [
        (
            "compact",
            "group-box-compact",
            i18n::t("紧凑"),
            i18n::t("群聊框更紧凑，侧栏可容纳更多群聊"),
        ),
        (
            "standard",
            "group-box-standard",
            i18n::t("标准"),
            i18n::t("默认群聊框大小"),
        ),
        (
            "relaxed",
            "group-box-relaxed",
            i18n::t("宽松"),
            i18n::t("群聊框更大，点击区域更舒适"),
        ),
    ] {
        let selected = active == value;
        let option_card = div()
            .id(id)
            .flex()
            .flex_col()
            .gap(px(3.0))
            .flex_1()
            .min_w_0()
            .px(px(14.0))
            .py(px(10.0))
            .rounded_xl()
            .border_1()
            .border_color(rgb(if selected { pal().accent } else { pal().line }))
            .bg(rgb(if selected {
                pal().ok_soft
            } else {
                pal().surface
            }))
            .cursor_pointer()
            .hover(|style| style.border_color(rgb(pal().accent)))
            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                this.choose_group_box_size(value, cx)
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(if selected { pal().accent } else { pal().ink }))
                            .child(title),
                    )
                    .when(selected, |card| {
                        card.child(
                            div()
                                .text_size(px(10.5))
                                .text_color(rgb(pal().accent))
                                .child(i18n::t("当前使用")),
                        )
                    }),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .line_height(px(16.0))
                    .text_color(rgb(pal().muted))
                    .child(subtitle),
            );
        row = row.child(option_card);
    }
    row
}

/// 渲染设置页的主题选择行。
/// Theme picker shown on the Global Settings page (theme is stored globally in ui.json).
fn theme_options_row(active_theme: config::Theme, cx: &mut Context<LightAgent>) -> Div {
    let mut row = div().flex().items_center().gap(px(10.0));
    for (option, title, subtitle) in [
        (
            config::Theme::Dawn,
            i18n::t("黎明曙光"),
            i18n::t("色盲友好蓝橙配色，不依赖红绿区分状态，静态无动画开销"),
        ),
        (
            config::Theme::Warp,
            i18n::t("星空跃迁"),
            i18n::t("深青极光与星云跃迁，静态无动画开销"),
        ),
        (
            config::Theme::Rainbow,
            i18n::t("彩虹国度"),
            i18n::t("珠光淡紫与宝石七彩，静态无动画开销"),
        ),
    ] {
        let active = active_theme == option;
        let mut option_card = div()
            .id(match option {
                config::Theme::Dawn => "theme-dawn",
                config::Theme::Warp => "theme-warp",
                config::Theme::Rainbow => "theme-rainbow",
            })
            .flex()
            .flex_col()
            .gap(px(3.0))
            .flex_1()
            .min_w_0()
            .px(px(14.0))
            .py(px(10.0))
            .rounded_xl()
            .border_1()
            .border_color(rgb(if active { pal().accent } else { pal().line }))
            .bg(rgb(if active { pal().ok_soft } else { pal().surface }))
            .cursor_pointer()
            .hover(|style| style.border_color(rgb(pal().accent)))
            .on_click(
                cx.listener(move |this, _: &ClickEvent, _window, cx| this.choose_theme(option, cx)),
            );
        if option == config::Theme::Dawn {
            option_card = option_card.child(
                div()
                    .relative()
                    .w_full()
                    .h(px(34.0))
                    .mb(px(4.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(0xCFDFEE))
                    .overflow_hidden()
                    .child(dawn_horizon("theme-dawn-preview")),
            );
        } else if option == config::Theme::Warp {
            option_card = option_card.child(
                div()
                    .relative()
                    .w_full()
                    .h(px(34.0))
                    .mb(px(4.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(0x3C4B85))
                    .overflow_hidden()
                    .child(warp_starfield("theme-warp-preview")),
            );
        } else if option == config::Theme::Rainbow {
            option_card = option_card.child(
                div()
                    .relative()
                    .w_full()
                    .h(px(34.0))
                    .mb(px(4.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(0xE3D9F0))
                    .overflow_hidden()
                    .child(rainbow_ribbon("theme-rainbow-preview")),
            );
        }
        option_card = option_card
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(if active { pal().accent } else { pal().ink }))
                            .child(title),
                    )
                    .when(active, |row| {
                        row.child(
                            div()
                                .text_size(px(10.5))
                                .text_color(rgb(pal().accent))
                                .child(i18n::t("当前使用")),
                        )
                    }),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .line_height(px(16.0))
                    .text_color(rgb(pal().muted))
                    .child(subtitle),
            );
        row = row.child(option_card);
    }
    row
}

/// 渲染设置页的语言选择行（中文 / English，选中的是待保存草稿，点击“保存语言”后于下次重启生效）。
/// Language picker shown on the Settings page (中文 / English; the selection is a draft saved by “Save language” and applied on the next restart).
fn language_options_row(
    active_lang: &str,
    saved_lang: &str,
    selected_lang: &str,
    cx: &mut Context<LightAgent>,
) -> Div {
    let mut row = div().flex().items_center().gap(px(10.0));
    for (code, title, subtitle) in [
        ("zh", i18n::t("中文"), i18n::t("简体中文界面")),
        ("en", "English", "English interface"),
    ] {
        let active = active_lang == code;
        let selected = selected_lang == code;
        let saved = saved_lang == code;
        let badge = if active {
            Some(i18n::t("当前使用"))
        } else if selected && !saved {
            Some(i18n::t("待保存"))
        } else if saved && !active {
            Some(i18n::t("下次重启生效"))
        } else {
            None
        };
        let option_card =
            div()
                .id(match code {
                    "en" => "lang-en",
                    _ => "lang-zh",
                })
                .flex()
                .flex_col()
                .gap(px(3.0))
                .flex_1()
                .min_w_0()
                .px(px(14.0))
                .py(px(10.0))
                .rounded_xl()
                .border_1()
                .border_color(rgb(if selected { pal().accent } else { pal().line }))
                .bg(rgb(if selected {
                    pal().ok_soft
                } else {
                    pal().surface
                }))
                .cursor_pointer()
                .hover(|style| style.border_color(rgb(pal().accent)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.choose_language(code, cx)
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(if selected { pal().accent } else { pal().ink }))
                                .child(title),
                        )
                        .when_some(badge, |row, badge| {
                            row.child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(rgb(pal().accent))
                                    .child(badge),
                            )
                        }),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .line_height(px(16.0))
                        .text_color(rgb(pal().muted))
                        .child(subtitle),
                );
        row = row.child(option_card);
    }
    row
}

/// 返回界面语言代码对应的显示名称（`zh` → 中文，`en` → English）。
/// Returns the display name for a UI language code (`zh` → 中文, `en` → English).
fn language_label(lang: &str) -> &'static str {
    if lang == "en" {
        "English"
    } else {
        i18n::t("中文")
    }
}

struct SettingsFields {
    name: Entity<TextInput>,
    avatar: Entity<TextInput>,
    command: Entity<TextInput>,
    cwd: Entity<TextInput>,
    env: Entity<TextInput>,
    extra_args: Entity<TextInput>,
    tools_allow: Entity<TextInput>,
    tools_deny: Entity<TextInput>,
    system_prompt: Entity<TextInput>,
    role: Entity<TextInput>,
    max_turns: Entity<TextInput>,
    timeout_secs: Entity<TextInput>,
    ssh_host: Entity<TextInput>,
    ssh_port: Entity<TextInput>,
    ssh_key: Entity<TextInput>,
    ssh_extra_args: Entity<TextInput>,
}

impl SettingsFields {
    /// 返回机器人设置表单的全部 16 个输入框。
    /// All text inputs in the bot settings form.
    fn all(&self) -> [&Entity<TextInput>; 16] {
        [
            &self.name,
            &self.avatar,
            &self.command,
            &self.cwd,
            &self.env,
            &self.extra_args,
            &self.tools_allow,
            &self.tools_deny,
            &self.system_prompt,
            &self.role,
            &self.max_turns,
            &self.timeout_secs,
            &self.ssh_host,
            &self.ssh_port,
            &self.ssh_key,
            &self.ssh_extra_args,
        ]
    }
}

/// Dividers between the panels whose sizes can be dragged by hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResizeTarget {
    Sidebar,
    Tree,
    ChatSide,
    Thinking,
}

impl ResizeTarget {
    /// 该分割条是否横向拖动调整宽度。
    /// Whether this divider resizes width (the thinking divider resizes height).
    fn is_vertical(self) -> bool {
        !matches!(self, ResizeTarget::Thinking)
    }

    /// 返回分割条用于持久化尺寸的 key。
    /// Stable key used to persist the resized size.
    fn key(self) -> &'static str {
        match self {
            ResizeTarget::Sidebar => "sidebar",
            ResizeTarget::Tree => "tree",
            ResizeTarget::ChatSide => "chat-side",
            ResizeTarget::Thinking => "thinking",
        }
    }
}

/// Snapshot taken when a divider drag begins.
#[derive(Clone, Copy, Debug)]
struct ResizeDrag {
    target: ResizeTarget,
    start_x: f32,
    start_y: f32,
    start_value: f32,
}

/// 一次 CLI 一键安装任务的运行状态与输出摘要。
/// Running state and output summary of one CLI one-click install job.
#[derive(Clone)]
struct CliInstallJob {
    provider: Provider,
    running: bool,
    success: bool,
    code: Option<i32>,
    error: Option<String>,
    output: String,
}

/// 一次 CLI 版本升级任务的运行状态（界面不展示命令与输出）。
/// Running state of one CLI upgrade job (commands and output are not shown in the UI).
#[derive(Clone)]
struct CliUpdateJob {
    provider: Provider,
    running: bool,
}

/// 消耗弹窗的统计范围（全部合计或指定机器人）。
/// 多行编辑弹窗的目标字段。
/// Target field for the multi-line editor overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MultilineTarget {
    /// 当前机器人草稿的追加系统提示词。
    /// Current bot draft's appended system prompt.
    BotSystemPrompt,
    /// 无损合并的自定义提示词。
    /// Custom prompt for lossless memory merging.
    GlobalMergeLossless,
    /// 压缩合并的自定义提示词。
    /// Custom prompt for compact memory merging.
    GlobalMergeCompact,
    /// 定时任务表单的任务提示词。
    /// Prompt for the new schedule form.
    SchedulePrompt,
}

/// Scope of the usage pop-up (all CLI usage or one bot).
#[derive(Clone, Debug, PartialEq, Eq)]
enum UsageScope {
    /// 全部机器人合计。
    /// Total across all bots.
    All,
    /// 单个机器人（按 bot.id 索引）。
    /// Single bot (keyed by bot.id).
    Bot(String),
}

struct LightAgent {
    bots: Vec<BotConfig>,
    statuses: Vec<CliDetection>,
    create_statuses: Vec<CliDetection>,
    selected: usize,
    view: View,
    histories: Vec<Vec<Message>>,
    /// Per-bot running tasks; each bot owns an independent conversation slot.
    active: Vec<Option<ActiveRun>>,
    /// Per-bot submissions whose workspace snapshot is still being captured.
    preparing: Vec<Option<PreparingRun>>,
    /// Per-bot Skill distillation jobs; each bot distills independently.
    distill: Vec<Option<DistillJob>>,
    prompt_input: Entity<TextInput>,
    /// Per-bot transcript scroll handles keyed by bot id, so every bot's dialog
    /// keeps its own scroll position and no event can move another bot's view.
    transcript_scrolls: HashMap<String, ScrollHandle>,
    /// Per-bot thinking-panel scroll handles keyed by bot id.
    thinking_scrolls: HashMap<String, ScrollHandle>,
    /// Per-bot composer drafts keyed by bot id; the shared input widget only
    /// ever shows the selected bot's own text.
    composer_drafts: HashMap<String, String>,
    settings_scroll: ScrollHandle,
    draft: BotConfig,
    fields: SettingsFields,
    /// Whether the per-CLI model dropdown is expanded on the settings page.
    model_menu_open: bool,
    /// Dedicated scroll state for the model dropdown's own scroll viewport, so
    /// the list scrolls independently of the settings page behind it.
    model_scroll: ScrollHandle,
    /// Extra model identifiers read from the CLI's local config files (custom
    /// providers / locally configured models), refreshed when entering settings.
    model_options: Vec<String>,
    settings_status: String,
    settings_error: bool,
    /// Bot index pending a two-step delete confirmation, if any.
    delete_armed: Option<usize>,
    /// Named WeChat-style chat groups; each group has a Markdown transcript.
    groups: Vec<Group>,
    /// One lightweight "Me" identity per group chat, with webhook settings.
    me_roles: Vec<MeRole>,
    /// Whether the "Me" settings modal is open on the group chat page.
    me_role_settings_open: bool,
    /// Display name input for the currently open group's "Me".
    me_name_input: Entity<TextInput>,
    /// Webhook URL input for the currently open group's "Me".
    me_webhook_url_input: Entity<TextInput>,
    /// Group name input on the create page.
    group_name_input: Entity<TextInput>,
    /// Group id chosen for newly created CLI bots (`None` = ungrouped).
    create_group_target: Option<String>,
    /// Group id pending a two-step delete confirmation.
    group_delete_armed: Option<String>,
    /// Rendered Markdown transcript of the currently open group chat.
    group_chat_view: Option<GroupChatView>,
    group_chat_scroll: ScrollHandle,
    /// 群聊是否自动跟随最新消息（贴底）。用户拖动滚动条 / 上滚后置为 false 并显示回到底部箭头。
    /// Whether the group transcript follows the latest message; paused when the user scrolls away.
    group_chat_follow: bool,
    /// 是否刚请求过程序化滚底，等待 GPUI 下一帧应用后清除，避免误判为用户滚动。
    /// Set after a programmatic scroll-to-bottom request until the next layout applies it.
    group_chat_scroll_pending: bool,
    /// 刚刚复制过的群聊消息键（群聊 id | 时间 | 发言人 | 字数），用于把按钮文案切换为「已复制」。
    /// Key of the last copied group message, used to show the "Copied" state on that bubble.
    group_chat_copied: Option<String>,
    create_group_error: Option<String>,
    create_group_notice: Option<String>,
    /// Configured notification edges (multi-node self-dialogue), persisted in bots.json.
    notify_rules: Vec<NotifyRule>,
    /// Outgoing rules of the bot being edited on the settings page (draft copy).
    notify_draft: Vec<NotifyRule>,
    /// Template inputs aligned with `notify_draft`.
    notify_inputs: Vec<Entity<TextInput>>,
    /// Trigger-condition keyword inputs aligned with `notify_draft`.
    notify_trigger_inputs: Vec<Entity<TextInput>>,
    /// Stop-condition keyword inputs aligned with `notify_draft`.
    notify_stop_inputs: Vec<Entity<TextInput>>,
    /// Whether the group management modal is open on the group chat page.
    group_manage_open: bool,
    /// Round threshold input inside the group management modal.
    group_memory_rounds_input: Entity<TextInput>,
    /// Interval (seconds) input inside the group management modal.
    group_memory_secs_input: Entity<TextInput>,
    group_manage_notice: Option<String>,
    group_manage_error: Option<String>,
    /// Per-bot, per-group memory read counters persisted in memory_reads.json.
    memory_reads: group_context::MemoryReadStates,
    /// Index of the notification rule whose target dropdown is expanded.
    notify_target_menu: Option<usize>,
    /// Pending notification-triggered runs, dispatched one at a time when idle.
    notify_queue: VecDeque<NotifyJob>,
    /// Persisted group-chat task pool: broadcast messages and @-mention jobs.
    group_tasks: group_task::GroupTasksFile,
    /// Per-"Me" persistent execution queues of unexecuted messages (max 1000 each).
    me_queues: group_task::MeQueuesFile,
    /// Queue item id awaiting a second click before deletion.
    me_queue_delete_armed: Option<String>,
    /// Cached 200ms poll of (ready "w", executing "r") bot counts per group.
    group_status_counts: BTreeMap<String, (usize, usize)>,
    /// Round-robin cursor used when idle group members claim a broadcast task.
    group_claim_cursor: usize,
    /// Persisted task queue shared by manual, notification, schedule and CLI tasks.
    tasks: tasks::TasksFile,
    /// Persisted prompt templates and cron/interval schedules.
    schedules: trigger::SchedulesFile,
    /// Form inputs for adding templates and schedules on the task queue page.
    schedule_name_input: Entity<TextInput>,
    schedule_cron_input: Entity<TextInput>,
    schedule_prompt_input: Entity<TextInput>,
    /// Draft bot index and template index for new schedules.
    schedule_draft_bot: usize,
    schedule_draft_template: usize,
    /// Catch-up policy used for newly created schedules (`skip` / `once` / `all`).
    schedule_draft_catch_up: String,
    /// Pre-task workspace snapshots and rollback metadata.
    checkpoints: checkpoint::CheckpointsFile,
    /// Checkpoint id awaiting a second click before rollback.
    checkpoint_armed: Option<String>,
    /// Checkpoint id awaiting a second click before deletion.
    checkpoint_delete_armed: Option<String>,
    /// Declarative custom CLI specifications and creation form inputs.
    custom_clis: custom_cli::CustomClisFile,
    custom_name_input: Entity<TextInput>,
    custom_command_input: Entity<TextInput>,
    custom_template_input: Entity<TextInput>,
    custom_model_flag_input: Entity<TextInput>,
    custom_prompt_stdin: bool,
    custom_supports_model: bool,
    custom_supports_system_prompt: bool,
    custom_supports_max_turns: bool,
    /// Receiver of local IPC requests from CLI subcommands.
    ipc_rx: Option<async_channel::Receiver<ipc::IpcEnvelope>>,
    /// Receiver of authenticated inbound webhook messages for "Me" identities.
    inbound_rx: Option<async_channel::Receiver<webhook::InboundMessage>>,
    skills: Vec<Skill>,
    skills_scroll: ScrollHandle,
    skills_status: String,
    skills_error: bool,
    skill_delete_armed: Option<String>,
    /// Selected visual theme (light white/gray or dark charcoal).
    theme: config::Theme,
    /// 当前窗口正在使用的界面语言代码：`zh` 或 `en`（启动时从 ui.json 读取，保存语言不立即改变它）。
    /// UI language code used by the current window: `zh` or `en` (loaded from ui.json at startup; saving does not switch it at runtime).
    ui_lang: String,
    /// 已保存到 ui.json、将在下次重启生效的界面语言代码。
    /// UI language code persisted in ui.json that takes effect on the next restart.
    ui_lang_saved: String,
    /// 设置页语言卡片中当前选中的草稿语言代码（点击“保存语言”后写入 ui.json）。
    /// Draft language code selected in the Settings language card (written to ui.json by “Save language”).
    ui_lang_draft: String,
    /// 侧栏群聊条目框大小：`compact` / `standard` / `relaxed`，保存在本机 ui.json。
    /// Sidebar group box size (`compact` / `standard` / `relaxed`), persisted in ui.json.
    group_box_size: String,
    /// 设置: global defaults (default project directory + global env vars).
    global: config::GlobalFile,
    global_fields: GlobalFields,
    global_scroll: ScrollHandle,
    global_status: String,
    global_error: bool,
    /// 设置页「备份与迁移」的输入与选项。
    /// Inputs and options for the backup and restore card on the Settings page.
    backup_export_path: Entity<TextInput>,
    backup_import_path: Entity<TextInput>,
    backup_include_memory: bool,
    backup_include_reports: bool,
    backup_include_checkpoints: bool,
    backup_status: String,
    backup_error: bool,
    backup_armed: bool,
    /// 设置「无损合并」草稿选中的 Skill id（保存设置时写入 global.json）。
    /// Draft skill ids for lossless merging on the Global Settings page.
    global_merge_lossless_skills: BTreeSet<String>,
    /// 设置「压缩合并」草稿选中的 Skill id（保存设置时写入 global.json）。
    /// Draft skill ids for compact merging on the Global Settings page.
    global_merge_compact_skills: BTreeSet<String>,
    /// Enabled skill IDs switched off in the composer for each bot's current
    /// conversation. Missing IDs are treated as selected, so newly enabled
    /// skills participate by default.
    chat_skill_off: Vec<BTreeSet<String>>,
    /// 各机器人独立的「对话记忆喂给 AI」开关，按 bot.id 索引（仅内存，不写入 bots.json）。
    /// Per-bot "feed memories to the AI" switches keyed by bot id (memory only).
    chat_memory_on: BTreeMap<String, bool>,
    /// 各机器人独立勾选的记忆文件相对路径，按 bot.id 索引（仅内存，不写入 bots.json）。
    /// Per-bot checked memory paths keyed by bot id (memory only).
    chat_memory_checked: BTreeMap<String, BTreeSet<String>>,
    /// 输入区记忆选择面板中列出的共享思维沉淀机器人 / 日期文件夹与文件（所有机器人共用同一份内容树）。
    /// Shared Memory Warehouse tree (bot folders, date folders, files) shown in the composer picker for every bot.
    chat_memory_tree: Vec<ChatMemoryBot>,
    /// 各机器人独立的记忆选择面板展开状态，按 bot.id 索引（仅内存的界面态）。
    /// Per-bot expanded state of the composer's memory picker keyed by bot id (memory-only UI state).
    chat_memory_open: BTreeMap<String, bool>,
    /// 输入区记忆选择面板的滚动位置。
    /// Scroll position of the composer's memory picker panel.
    chat_memory_scroll: ScrollHandle,
    config_warning: Option<String>,
    banner_copied: bool,
    /// 当前或最近一次 CLI 一键安装任务（仅内存，同时用于聊天页安装横幅与创建页反馈）。
    /// Current or most recent CLI one-click install job (memory only; shown in the chat install banner and create page).
    install_job: Option<CliInstallJob>,
    /// 已配置机器人所用 CLI 的版本检查结果。
    /// Latest-version check results for CLIs used by configured bots.
    cli_updates: Vec<UpdateStatus>,
    cli_update_checking: bool,
    cli_update_checked_at: Option<u64>,
    /// 当前或最近一次 CLI 版本升级任务（仅内存）。
    /// Current or most recent CLI upgrade job (memory only).
    cli_update_job: Option<CliUpdateJob>,
    /// 按日持久化的 CLI token 消耗账本。
    /// Persisted daily CLI token usage ledger.
    usage: usage::UsageFile,
    /// 短时间重复提交去重记录（仅内存）。
    /// In-memory recent submissions used for duplicate suppression.
    recent_submits: Vec<budget::RecentSubmit>,
    /// 打开的消耗小弹窗及其统计范围（仅内存）。
    /// Open usage pop-up and its scope (memory only).
    usage_popover: Option<UsageScope>,
    /// 全局搜索浮层状态。
    /// Global search overlay state.
    search_open: bool,
    search_input: Entity<TextInput>,
    search_hits: Vec<search::SearchHit>,
    /// 多行提示词编辑弹窗状态。
    /// Multi-line prompt editor overlay state.
    multiline_editor: Option<Entity<multiline::MultiLineEditor>>,
    multiline_target: Option<MultilineTarget>,
    /// 缓存弹窗当前范围的 30 天方块数据，避免每次重绘重算与克隆。
    /// Cached 30-day cells for the open pop-up scope, avoiding recomputation on every render.
    usage_popover_cells: Vec<usage::DayCell>,
    /// 消耗弹窗中当前选中的日期（YYYY-MM-DD）。
    /// Currently selected day in the usage pop-up.
    usage_selected_day: Option<String>,
    composer_error: Option<String>,
    composer_notice: Option<String>,
    /// 最近一次成功导出的对话文件路径，用于直接打开导出路径。
    /// Path of the most recently exported chat file, used to open the export location.
    last_export_path: Option<PathBuf>,
    /// Bot index whose "generate a Skill before clearing?" choice card is open.
    clear_choice: Option<usize>,
    /// 思维沉淀 browser state: open folder (`""` = memory root) and its entries.
    memory_dir: String,
    memory_entries: Vec<memory::Entry>,
    /// Relative path of the memory file currently previewed.
    memory_selected: Option<String>,
    memory_preview: Option<MemoryPreview>,
    memory_status: String,
    memory_error: bool,
    memory_scroll: ScrollHandle,
    memory_preview_scroll: ScrollHandle,
    /// Relative paths of the `.md` files checked in the current memory folder.
    memory_checked: Vec<String>,
    /// True after the first click on "删除所选": the next click really deletes.
    memory_delete_armed: bool,
    /// 待确认删除的空文件夹相对路径（思维沉淀浏览页，两步确认）。
    /// Relative path of an empty folder awaiting delete confirmation in the memory browser (two-step).
    memory_folder_delete_armed: Option<String>,
    /// Running merge job (uses the folder's bot CLI in the background).
    memory_merge: Option<MemoryMergeJob>,
    memory_merge_seq: u64,
    /// 展示自我模块配置（独立 boss.json，不影响 bots.json）。
    /// 展示自我 module config persisted independently in boss.json.
    boss: config::BossFile,
    /// 设置页当前是否正在编辑展示自我模块机器人（保存到 boss.json）。
    /// Whether the settings page is currently editing the 展示自我 module bot (saved to boss.json).
    settings_boss: bool,
    /// 日历当前显示的年月（年, 月）。
    /// Year and month currently shown by the calendar picker.
    boss_month: (i32, u32),
    boss_range_start: Option<Date>,
    boss_range_end: Option<Date>,
    boss_status: String,
    boss_error: bool,
    boss_run: Option<BossReportJob>,
    boss_run_seq: u64,
    boss_reports: Vec<String>,
    boss_preview: Option<(String, String)>,
    /// 待确认删除的报告文件名（两步确认：首次点击待确认，再次点击执行删除）。
    /// Report file name awaiting delete confirmation (two-step confirmation).
    boss_report_delete_armed: Option<String>,
    /// 待确认删除的思维沉淀候选文件键（相对 `~/.isme/memory` 的路径，两步确认）。
    /// Candidate memory file key awaiting delete confirmation (two-step confirmation).
    boss_candidate_delete_armed: Option<String>,
    /// `~/.isme/memory` 下的全部思维沉淀候选文件（不区分机器人与文件类型）。
    /// Every memory file under `~/.isme/memory` as a candidate (any bot, any file type).
    boss_candidates: Vec<report::MemoryCandidate>,
    /// 勾选的候选文件键（相对思维沉淀根目录的路径）。
    /// Checked candidate keys (paths relative to the memory root).
    boss_checked: BTreeSet<String>,
    boss_scroll: ScrollHandle,
    boss_candidates_scroll: ScrollHandle,
    /// 思维沉淀文件列表是否展开（下拉框展开态）。
    /// Whether the candidate memory list dropdown is expanded.
    boss_files_open: bool,
    /// 展示自我报告名称输入框（留空时使用时间范围命名）。
    /// Report name input for 展示自我 (falls back to the date range when blank).
    boss_report_name_input: Entity<TextInput>,
    /// 思维沉淀文件日期筛选：年 / 月（`None` 表示该级不限）。
    /// Date filters (year / month) for candidate memory files, `None` means any.
    boss_filter_year: Option<i32>,
    boss_filter_month: Option<u32>,
    /// 当前展开的日期筛选下拉菜单。
    /// Which date-filter dropdown menu is currently open.
    boss_filter_menu: Option<BossFilterMenu>,
    /// 合并窗口当前标签（仅当前会话内存态，返回对话后保留）。
    /// Active tab of the combined studio window (memory only, preserved on return to chat).
    studio_tab: StudioTab,
    sidebar_collapsed: bool,
    /// Thinking-process logs keyed by bot id; kept until cleared by the user.
    thinking: BTreeMap<String, ThinkState>,
    /// Which copy button last succeeded: `"all"` or an entry index.
    thinking_copied: Option<String>,
    /// `(bot index, message index)` of the last user message copied to clipboard.
    user_copied: Option<(usize, usize)>,
    /// `(bot index, message index)` of the last assistant reply copied to clipboard.
    assistant_copied: Option<(usize, usize)>,
    /// `(bot index, message index)` of the last assistant stderr / error log copied to clipboard.
    assistant_log_copied: Option<(usize, usize)>,
    workspace: WorkspaceState,
    workspace_generation: u64,
    workspace_inflight: Option<u64>,
    workspace_refresh_pending: bool,
    workspace_watch: u64,
    tree_scroll: UniformListScrollHandle,
    diff_scroll: UniformListScrollHandle,
    /// Horizontal scroll of the syntax-highlighted file content viewer.
    content_x_scroll: ScrollHandle,
    /// Manually chosen workspace directory `(bot_index, dir)` for the current
    /// session; overrides the bot's configured cwd without touching bots.json.
    workspace_override: Option<(usize, PathBuf)>,
    /// Whether the inline "new workspace" form is expanded in the project pane.
    workspace_create_open: bool,
    /// Parent directory input for the inline new workspace form.
    workspace_parent_input: Entity<TextInput>,
    /// Directory name input for the inline new workspace form.
    workspace_name_input: Entity<TextInput>,
    /// Validation / creation error shown inside the new workspace form.
    workspace_create_error: Option<String>,
    /// Last tree row click, used to detect double-clicks even when GPUI resets
    /// the native click count after a single-click re-render.
    last_tree_click: Option<(String, Instant)>,
    /// Expanded sidebar width in px (draggable).
    sidebar_w: f32,
    /// Directory tree column width in px (draggable).
    tree_w: f32,
    /// Right-hand column width as a fraction of the window (draggable).
    chat_side_frac: f32,
    /// Thinking panel height as a fraction of the window (draggable).
    think_frac: f32,
    /// Whether the thinking / tool history panel is expanded (collapsed by default).
    thinking_open: bool,
    /// Divider currently being dragged, if any.
    resize_drag: Option<ResizeDrag>,
    _subs: Vec<Subscription>,
}

/// 创建一个带占位符与初始文本的受控输入框。
/// Creates a subscribed text input with placeholder and initial text.
fn make_input(cx: &mut Context<LightAgent>, placeholder: &str, initial: &str) -> Entity<TextInput> {
    let placeholder = placeholder.to_string();
    let initial = initial.to_string();
    cx.new(|cx| TextInput::new(cx, placeholder, initial))
}

/// 创建机器人设置页的输入框集合。
/// Creates the text inputs for the bot settings page.
fn new_settings_fields(cx: &mut Context<LightAgent>) -> SettingsFields {
    SettingsFields {
        name: make_input(cx, "例如：我的 Pi 助手", ""),
        avatar: make_input(cx, "1–2 个字符", ""),
        command: make_input(cx, "可执行文件或 PATH 中的命令名", ""),
        cwd: make_input(cx, "留空跟随设置默认目录", ""),
        env: make_input(cx, "KEY=VALUE; OTHER=...", ""),
        extra_args: make_input(cx, "例如：--verbose --foo \"bar baz\"", ""),
        tools_allow: make_input(cx, "逗号分隔的允许工具/规则", ""),
        tools_deny: make_input(cx, "逗号分隔的排除工具/规则", ""),
        system_prompt: make_input(cx, "例如：请始终用中文回答", ""),
        role: make_input(cx, "例如：资深前端工程师 / 严谨的代码审查员", ""),
        max_turns: make_input(cx, "1–1000", ""),
        timeout_secs: make_input(cx, "0 表示不限制；例如 600", ""),
        ssh_host: make_input(cx, "user@host 或 ~/.ssh/config 别名", ""),
        ssh_port: make_input(cx, "22", ""),
        ssh_key: make_input(cx, "例如：~/.ssh/id_ed25519", ""),
        ssh_extra_args: make_input(cx, "例如：-J jump-host -4", ""),
    }
}

/// 下一帧聚焦指定的焦点句柄。
/// Focuses the given handle on the next frame.
fn defer_focus(handle: FocusHandle, window: &mut Window, cx: &mut Context<LightAgent>) {
    cx.defer_in(window, move |_this, window, cx| {
        window.focus(&handle, cx);
    });
}

/// 读取输入框当前文本。
/// Reads the current text of an input entity.
fn read_field(input: &Entity<TextInput>, cx: &App) -> String {
    input.read(cx).text().trim().to_string()
}

/// 读取一个非负整数设置字段；空字符串按 0（不限制）处理。
/// Reads a non-negative integer setting; blank means 0 (unlimited).
fn read_u64_field(input: &Entity<TextInput>, cx: &App, label: &str) -> Result<u64, String> {
    let text = read_field(input, cx);
    if text.is_empty() {
        return Ok(0);
    }
    text.parse::<u64>()
        .map_err(|_| trf!("{} 必须是不小于 0 的整数（0 表示不限制）。", label))
}

/// 读取一个非负小数设置字段；空字符串按 0（不启用）处理。
/// Reads a non-negative decimal setting; blank means 0 (disabled).
fn read_f64_field(input: &Entity<TextInput>, cx: &App, label: &str) -> Result<f64, String> {
    let text = read_field(input, cx);
    if text.is_empty() {
        return Ok(0.0);
    }
    match text.parse::<f64>() {
        Ok(value) if value.is_finite() && value >= 0.0 => Ok(value.min(1_000_000.0)),
        _ => Err(trf!("{} 必须是不小于 0 的数字。", label)),
    }
}

/// 格式化费用设置字段：0 显示为空，非 0 去掉多余的尾随零。
/// Formats a price setting field: blank for zero, otherwise trims trailing zeros.
fn format_price_field(value: f64) -> String {
    if value <= 0.0 || !value.is_finite() {
        return String::new();
    }
    let text = format!("{value:.4}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// 把一段用户输入压成单行摘要（最多 80 个字符），用于行为日志避免换行与超长内容。
/// Flattens user-entered text into a one-line summary (at most 80 chars) for action logs.
fn action_summary(text: &str) -> String {
    let single: String = text
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    let trimmed = single.trim();
    if trimmed.chars().count() <= 80 {
        trimmed.to_string()
    } else {
        format!("{}…", trimmed.chars().take(80).collect::<String>())
    }
}

/// 把修饰键状态拼成 `cmd+ctrl+alt+shift+fn` 形式的可读文本，无修饰键时返回「无」。
/// Formats modifier state as readable `cmd+ctrl+alt+shift+fn` text, or 无 when none are held.
fn modifiers_label(modifiers: &Modifiers) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if modifiers.platform {
        parts.push("cmd");
    }
    if modifiers.control {
        parts.push("ctrl");
    }
    if modifiers.alt {
        parts.push("alt");
    }
    if modifiers.shift {
        parts.push("shift");
    }
    if modifiers.function {
        parts.push("fn");
    }
    if parts.is_empty() {
        "无".to_string()
    } else {
        parts.join("+")
    }
}

impl LightAgent {
    /// 把一条用户行为连同当前视图与选中机器人写入启动日志。
    /// Logs one user action together with the current view and selected bot.
    fn user_action(&self, action: impl AsRef<str>) {
        let bot = self
            .bots
            .get(self.selected)
            .map(|bot| bot.name.as_str())
            .unwrap_or(i18n::t("无"));
        log_action(&format!(
            "{}（视图={} 机器人={bot}）",
            action.as_ref(),
            self.view.label()
        ));
    }

    /// 全局捕获阶段记录每次鼠标按下（按钮、坐标、点击次数与修饰键）。
    /// Capture-phase logger for every mouse press (button, position, click count, modifiers).
    fn log_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        let button = match event.button {
            MouseButton::Left => "左键",
            MouseButton::Right => "右键",
            MouseButton::Middle => "中键",
            _ => "其他",
        };
        self.user_action(format!(
            "鼠标按下 按钮={button} 位置=({:.0},{:.0}) 次数={} 修饰={}",
            f32::from(event.position.x),
            f32::from(event.position.y),
            event.click_count,
            modifiers_label(&event.modifiers)
        ));
    }

    /// 全局捕获阶段记录每次按键（键名、修饰键与是否长按）。
    /// Capture-phase logger for every key press (key, modifiers, held state).
    fn log_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        let mods = modifiers_label(&event.keystroke.modifiers);
        self.user_action(format!(
            "按键 {}（修饰={mods} 长按={}）",
            event.keystroke.key,
            if event.is_held { "是" } else { "否" }
        ));
    }

    /// 初始化应用状态（配置、历史、设置与主题）。
    /// Initialises the application state, loading config, histories and settings.
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let dir = config::config_dir();
        let ui_prefs = dir
            .as_ref()
            .map(|dir| config::load_ui(dir))
            .unwrap_or_default();
        let theme = ui_prefs.theme;
        let ui_lang = ui_prefs.lang;
        let ui_lang_saved = ui_lang.clone();
        let ui_lang_draft = ui_lang.clone();
        let group_box_size = ui_prefs.group_box_size;
        i18n::set_language(&ui_lang);
        let (file, mut config_warning) = match &dir {
            Ok(dir) => {
                let legacy = if config::config_dir_overridden() {
                    None
                } else {
                    config::legacy_config_dir()
                };
                config::load_or_migrate(dir, legacy.as_deref())
            }
            Err(err) => (
                config::default_state(),
                Some(trf!("无法定位配置目录：{}", err)),
            ),
        };
        let file = config::normalize(file);
        let bots = file.bots;
        let groups = file.groups;
        let me_roles = file.me_roles;
        let notify_rules = file.notify_rules;
        let selected = file.selected.min(bots.len().saturating_sub(1));
        let statuses: Vec<CliDetection> = bots.iter().map(runner::detect_bot).collect();
        let create_statuses: Vec<CliDetection> = Provider::ALL
            .iter()
            .map(|provider| runner::detect(*provider, &provider.default_command()))
            .collect();

        let mut histories: Vec<Vec<Message>> = vec![Vec::new(); bots.len()];
        let mut skills: Vec<Skill> = Vec::new();
        let mut thinking: BTreeMap<String, ThinkState> = BTreeMap::new();
        if let Ok(dir) = &dir {
            match config::load_histories(dir) {
                Ok(stored) => {
                    for (index, bot) in bots.iter().enumerate() {
                        if let Some(messages) = stored.histories.get(&bot.id) {
                            let mut restored: Vec<Message> =
                                messages.iter().cloned().map(Message::from_stored).collect();
                            Self::trim_history(&mut restored, 0);
                            histories[index] = restored;
                        }
                    }
                }
                Err(err) => append_warning(&mut config_warning, trf!("读取对话记录失败：{}", err)),
            }
            match skills::load_skills(dir) {
                Ok(stored) => {
                    skills = stored.skills;
                    if let Err(err) = skills::sync_skill_cache(&skills) {
                        append_warning(&mut config_warning, trf!("同步 Skill 缓存失败：{}", err));
                    }
                }
                Err(err) => append_warning(&mut config_warning, trf!("读取 Skill 失败：{}", err)),
            }
            match config::load_thinking(dir) {
                Ok(stored) => {
                    for bot in &bots {
                        if let Some(log) = stored.bots.get(&bot.id) {
                            let state = ThinkState::from_stored(log);
                            if !state.entries.is_empty() || !state.phase.is_empty() {
                                thinking.insert(bot.id.clone(), state);
                            }
                        }
                    }
                }
                Err(err) => {
                    append_warning(&mut config_warning, trf!("读取思考记录失败：{}", err));
                }
            }
        }

        let prompt_input = make_input(cx, "输入任务，交给当前机器人执行；Enter 发送", "");
        let weak = cx.weak_entity();
        prompt_input.update(cx, |input, _| {
            input.set_on_enter(Rc::new(move |window, cx| {
                let _ = weak.update(cx, |this, cx| this.submit_prompt(window, cx));
            }));
        });

        let group_name_input = make_input(cx, "输入唯一的群聊名称，例如：研发组", "");
        let boss_report_name_input =
            make_input(cx, "报告名称（留空用日期范围），例如：年度复盘", "");
        let schedule_name_input = make_input(cx, "模板或定时任务名称", "");
        let schedule_cron_input = make_input(cx, "定时表达式，例如 0 9 * * * 或 every:60", "");
        let schedule_prompt_input =
            make_input(cx, "任务提示词（支持 {date} {yesterday} {time} {bot}）", "");
        let custom_name_input = make_input(cx, "自定义 CLI 名称", "");
        let custom_command_input = make_input(cx, "可执行命令或绝对路径", "");
        let custom_template_input = make_input(
            cx,
            "参数模板，例如 -p --model {model}",
            "-p --model {model}",
        );
        let custom_model_flag_input = make_input(cx, "模型参数标志（如 --model）", "--model");
        let workspace_parent_input = make_input(cx, "父目录（支持 ~/，需已存在）", "");
        let workspace_name_input = make_input(cx, "新工作空间名称", "");
        let fields = new_settings_fields(cx);
        let global_fields = new_global_fields(cx);
        let search_input = make_input(cx, "搜索对话、群聊、凝练精华、任务与思维沉淀…", "");
        let me_name_input = make_input(cx, "我的显示名（默认「我」）", "");
        let me_webhook_url_input = make_input(cx, "https://example.com/webhook（留空不发送）", "");
        let group_memory_rounds_input =
            make_input(cx, "单机器人累计多少轮对话读取一次，默认 15", "");
        let group_memory_secs_input =
            make_input(cx, "距上次读取多少秒后再次读取，默认 3600（1 小时）", "");
        let mut subs: Vec<Subscription> = Vec::new();
        for input in [
            &me_name_input,
            &me_webhook_url_input,
            &group_memory_rounds_input,
            &group_memory_secs_input,
        ] {
            subs.push(cx.subscribe(
                input,
                |_this, _entity: Entity<TextInput>, _event: &InputEvent, cx| cx.notify(),
            ));
        }
        subs.push(cx.subscribe(
            &search_input,
            |this, _entity: Entity<TextInput>, _event: &InputEvent, cx| {
                this.refresh_search_hits_with_cx(cx);
                cx.notify();
            },
        ));
        subs.push(cx.subscribe(
            &group_name_input,
            |_this, _entity: Entity<TextInput>, _event: &InputEvent, cx| cx.notify(),
        ));
        subs.push(cx.subscribe(
            &boss_report_name_input,
            |_this, _entity: Entity<TextInput>, _event: &InputEvent, cx| cx.notify(),
        ));
        for input in [
            &schedule_name_input,
            &schedule_cron_input,
            &schedule_prompt_input,
            &custom_name_input,
            &custom_command_input,
            &custom_template_input,
            &custom_model_flag_input,
            &workspace_parent_input,
            &workspace_name_input,
        ] {
            subs.push(cx.subscribe(
                input,
                |_this, _entity: Entity<TextInput>, _event: &InputEvent, cx| cx.notify(),
            ));
        }
        subs.push(cx.subscribe(
            &prompt_input,
            |_this, _entity: Entity<TextInput>, _event: &InputEvent, cx| cx.notify(),
        ));

        let mut handles: Vec<FocusHandle> = vec![
            prompt_input.read(cx).focus_handle(),
            schedule_name_input.read(cx).focus_handle(),
            schedule_cron_input.read(cx).focus_handle(),
            schedule_prompt_input.read(cx).focus_handle(),
            custom_name_input.read(cx).focus_handle(),
            custom_command_input.read(cx).focus_handle(),
            custom_template_input.read(cx).focus_handle(),
            custom_model_flag_input.read(cx).focus_handle(),
            workspace_parent_input.read(cx).focus_handle(),
            workspace_name_input.read(cx).focus_handle(),
        ];
        for input in fields.all() {
            handles.push(input.read(cx).focus_handle());
        }
        for input in global_fields.all() {
            handles.push(input.read(cx).focus_handle());
        }
        for handle in &handles {
            subs.push(cx.on_focus_in(handle, window, |_this, _window, cx| cx.notify()));
            subs.push(cx.on_blur(handle, window, |_this, _window, cx| cx.notify()));
        }
        // Re-render remote hints as the SSH host field is typed.
        subs.push(cx.subscribe(
            &fields.ssh_host,
            |_this, _entity: Entity<TextInput>, _event: &InputEvent, cx| cx.notify(),
        ));
        // 设置 inputs re-render their page as the user types.
        for input in global_fields.all() {
            subs.push(cx.subscribe(
                input,
                |_this, _entity: Entity<TextInput>, _event: &InputEvent, cx| cx.notify(),
            ));
        }

        let draft = bots
            .get(selected)
            .cloned()
            .unwrap_or_else(|| BotConfig::default_for(Provider::Pi));
        let global = dir
            .as_ref()
            .map(|dir| config::load_global(dir))
            .unwrap_or_default();
        let boss = dir
            .as_ref()
            .map(|dir| config::load_boss(dir))
            .unwrap_or_default();
        let mut tasks = dir
            .as_ref()
            .map(|dir| tasks::load_tasks(dir))
            .unwrap_or_default();
        let mut group_tasks = dir
            .as_ref()
            .map(|dir| group_task::load(dir))
            .unwrap_or_default();
        let me_queues = dir
            .as_ref()
            .map(|dir| group_task::load_me_queues(dir))
            .unwrap_or_default();
        let memory_reads = dir
            .as_ref()
            .map(|dir| group_context::load_memory_reads(dir))
            .unwrap_or_default();
        for job in &mut group_tasks.tasks {
            if job.status != group_task::GroupTaskStatus::Claimed {
                continue;
            }
            let still_active = !job.linked_task_id.is_empty()
                && tasks.tasks.iter().any(|item| {
                    item.id == job.linked_task_id
                        && matches!(
                            item.status,
                            tasks::TaskStatus::Queued | tasks::TaskStatus::Running
                        )
                });
            if still_active {
                continue;
            }
            if !job.linked_task_id.is_empty() {
                tasks::finish_by_id(
                    &mut tasks,
                    &job.linked_task_id,
                    tasks::TaskStatus::Cancelled,
                    "应用重启后重新派发群任务",
                );
            }
            job.status = group_task::GroupTaskStatus::Queued;
            job.claimed_bot_id.clear();
            job.claimed_bot_name.clear();
            job.linked_task_id.clear();
            job.claimed_at = None;
        }
        let mut schedules = dir
            .as_ref()
            .map(|dir| trigger::load_schedules(dir))
            .unwrap_or_default();
        let checkpoints = dir
            .as_ref()
            .map(|dir| checkpoint::load_checkpoints(dir))
            .unwrap_or_default();
        let custom_clis = dir
            .as_ref()
            .map(|dir| custom_cli::load_custom_clis(dir))
            .unwrap_or_default();
        let now_secs = tasks::unix_now();
        for schedule in &mut schedules.schedules {
            if schedule.last_fired == 0 {
                trigger::arm_schedule(schedule, now_secs);
            }
        }
        if let Ok(dir) = &dir
            && let Err(err) = trigger::save_schedules(dir, &schedules)
        {
            append_warning(&mut config_warning, trf!("保存定时任务失败：{}", err));
        }
        // Restore queued notification edges from tasks.json so a notification
        // chain survives an app restart instead of being silently dropped.
        let notify_queue: VecDeque<NotifyJob> = tasks::pending_notify_jobs(&tasks)
            .into_iter()
            .map(|job| NotifyJob {
                task_id: job.task_id,
                target_bot_id: job.target_bot_id,
                source_name: job.source_name,
                prompt: job.prompt,
                chain_used: job.chain_used,
            })
            .collect();
        if let Ok(dir) = &dir
            && let Err(err) = tasks::save_tasks(dir, &tasks)
        {
            append_warning(&mut config_warning, trf!("保存任务队列失败：{}", err));
        }
        set_theme_global(theme);
        let chat_skill_off = vec![BTreeSet::new(); bots.len()];
        // One independent scroll handle per bot: the pending `scroll_to_bottom`
        // makes the first visit start at the latest message, while later visits
        // restore that bot's own saved offset.
        let transcript_scrolls: HashMap<String, ScrollHandle> = bots
            .iter()
            .map(|bot| {
                let handle = ScrollHandle::new();
                handle.scroll_to_bottom();
                (bot.id.clone(), handle)
            })
            .collect();
        let thinking_scrolls: HashMap<String, ScrollHandle> = bots
            .iter()
            .map(|bot| {
                let handle = ScrollHandle::new();
                handle.scroll_to_bottom();
                (bot.id.clone(), handle)
            })
            .collect();
        let ipc_rx = match ipc::start_listener() {
            Ok(rx) => Some(rx),
            Err(err) => {
                append_warning(&mut config_warning, trf!("启动本机 IPC 失败：{}", err));
                None
            }
        };
        let inbound_rx = match webhook::start_inbound_listener() {
            Ok(rx) => Some(rx),
            Err(err) => {
                append_warning(
                    &mut config_warning,
                    trf!("启动「我」入站 Webhook 失败：{}", err),
                );
                None
            }
        };
        let slot_count = bots.len();
        let mut agent = LightAgent {
            bots,
            statuses,
            create_statuses,
            selected,
            view: View::Chat,
            histories,
            active: (0..slot_count).map(|_| None).collect(),
            preparing: (0..slot_count).map(|_| None).collect(),
            distill: (0..slot_count).map(|_| None).collect(),
            prompt_input,
            transcript_scrolls,
            thinking_scrolls,
            composer_drafts: HashMap::new(),
            settings_scroll: ScrollHandle::new(),
            draft,
            fields,
            model_menu_open: false,
            model_scroll: ScrollHandle::new(),
            model_options: Vec::new(),
            settings_status: String::new(),
            settings_error: false,
            delete_armed: None,
            groups,
            me_roles,
            me_role_settings_open: false,
            me_name_input,
            me_webhook_url_input,
            group_name_input,
            create_group_target: None,
            group_delete_armed: None,
            group_chat_view: None,
            group_chat_scroll: ScrollHandle::new(),
            group_chat_follow: true,
            group_chat_scroll_pending: false,
            group_chat_copied: None,
            create_group_error: None,
            create_group_notice: None,
            notify_rules,
            notify_draft: Vec::new(),
            notify_inputs: Vec::new(),
            notify_trigger_inputs: Vec::new(),
            notify_stop_inputs: Vec::new(),
            group_manage_open: false,
            group_memory_rounds_input,
            group_memory_secs_input,
            group_manage_notice: None,
            group_manage_error: None,
            memory_reads,
            notify_target_menu: None,
            notify_queue,
            group_tasks,
            me_queues,
            me_queue_delete_armed: None,
            group_status_counts: BTreeMap::new(),
            group_claim_cursor: 0,
            tasks,
            schedules,
            schedule_name_input,
            schedule_cron_input,
            schedule_prompt_input,
            schedule_draft_bot: 0,
            schedule_draft_template: 0,
            schedule_draft_catch_up: trigger::CATCH_UP_SKIP.to_string(),
            checkpoints,
            checkpoint_armed: None,
            checkpoint_delete_armed: None,
            custom_clis,
            custom_name_input,
            custom_command_input,
            custom_template_input,
            custom_model_flag_input,
            custom_prompt_stdin: false,
            custom_supports_model: true,
            custom_supports_system_prompt: false,
            custom_supports_max_turns: false,
            ipc_rx,
            inbound_rx,
            skills,
            skills_scroll: ScrollHandle::new(),
            skills_status: String::new(),
            skills_error: false,
            skill_delete_armed: None,
            theme,
            ui_lang,
            ui_lang_saved,
            ui_lang_draft,
            group_box_size,
            global,
            global_fields,
            global_scroll: ScrollHandle::new(),
            global_status: String::new(),
            global_error: false,
            backup_export_path: make_input(
                cx,
                i18n::t("留空则导出到 ~/Downloads/isme-backup-<时间>.ismebak"),
                "",
            ),
            backup_import_path: make_input(cx, "选择要导入的 .ismebak 备份包路径", ""),
            backup_include_memory: false,
            backup_include_reports: false,
            backup_include_checkpoints: false,
            backup_status: String::new(),
            backup_error: false,
            backup_armed: false,
            global_merge_lossless_skills: BTreeSet::new(),
            global_merge_compact_skills: BTreeSet::new(),
            chat_skill_off,
            chat_memory_on: BTreeMap::new(),
            chat_memory_checked: BTreeMap::new(),
            chat_memory_tree: Vec::new(),
            chat_memory_open: BTreeMap::new(),
            chat_memory_scroll: ScrollHandle::new(),
            config_warning,
            banner_copied: false,
            install_job: None,
            cli_updates: Vec::new(),
            cli_update_checking: false,
            cli_update_checked_at: None,
            cli_update_job: None,
            usage: usage::UsageFile::load(),
            recent_submits: Vec::new(),
            usage_popover: None,
            search_open: false,
            search_input,
            search_hits: Vec::new(),
            multiline_editor: None,
            multiline_target: None,
            usage_popover_cells: Vec::new(),
            usage_selected_day: None,
            composer_error: None,
            composer_notice: None,
            last_export_path: None,
            clear_choice: None,
            memory_dir: String::new(),
            memory_entries: Vec::new(),
            memory_selected: None,
            memory_preview: None,
            memory_status: String::new(),
            memory_error: false,
            memory_scroll: ScrollHandle::new(),
            memory_preview_scroll: ScrollHandle::new(),
            memory_checked: Vec::new(),
            memory_delete_armed: false,
            memory_folder_delete_armed: None,
            memory_merge: None,
            memory_merge_seq: 0,
            boss,
            settings_boss: false,
            boss_month: (0, 0),
            boss_range_start: None,
            boss_range_end: None,
            boss_status: String::new(),
            boss_error: false,
            boss_run: None,
            boss_run_seq: 0,
            boss_reports: Vec::new(),
            boss_preview: None,
            boss_report_delete_armed: None,
            boss_candidate_delete_armed: None,
            boss_scroll: ScrollHandle::new(),
            boss_candidates: Vec::new(),
            boss_checked: BTreeSet::new(),
            boss_candidates_scroll: ScrollHandle::new(),
            boss_files_open: true,
            boss_report_name_input,
            boss_filter_year: None,
            boss_filter_month: None,
            boss_filter_menu: None,
            studio_tab: StudioTab::Skills,
            sidebar_collapsed: false,
            thinking,
            thinking_copied: None,
            user_copied: None,
            assistant_copied: None,
            assistant_log_copied: None,
            workspace: WorkspaceState::default(),
            workspace_generation: 0,
            workspace_inflight: None,
            workspace_refresh_pending: false,
            workspace_watch: 0,
            tree_scroll: UniformListScrollHandle::new(),
            diff_scroll: UniformListScrollHandle::new(),
            content_x_scroll: ScrollHandle::new(),
            workspace_override: None,
            workspace_create_open: false,
            workspace_parent_input,
            workspace_name_input,
            workspace_create_error: None,
            last_tree_click: None,
            sidebar_w: SIDEBAR_W,
            tree_w: TREE_COL_W,
            chat_side_frac: CHAT_SIDE_FRACTION,
            think_frac: THINK_DEFAULT_FRACTION,
            thinking_open: THINKING_OPEN_BY_DEFAULT,
            resize_drag: None,
            _subs: subs,
        };
        agent.group_status_counts = agent.compute_group_status_counts();
        agent.reset_workspace_for_selected(cx);
        agent.pump_persisted_tasks(cx);
        agent.pump_notify_queue(cx);
        agent.pump_me_queues(cx);
        agent.pump_group_tasks(cx);
        agent.start_group_status_watch(cx);
        agent.start_schedule_watch(cx);
        agent.start_cli_update_check(cx);
        agent.start_ipc_loop(cx);
        agent.start_inbound_webhook_loop(cx);
        agent
    }

    /// 生成待保存的机器人配置快照。
    /// Builds the bots file snapshot for saving.
    fn snapshot(&self) -> BotsFile {
        BotsFile {
            version: CONFIG_VERSION,
            bots: self.bots.clone(),
            groups: self.groups.clone(),
            me_roles: self.me_roles.clone(),
            notify_rules: self.notify_rules.clone(),
            selected: self.selected,
        }
    }

    /// 重新检测所有机器人的 CLI 状态。
    /// Re-detects the CLI status of every bot.
    fn refresh_statuses(&mut self) {
        self.statuses = self.bots.iter().map(runner::detect_bot).collect();
        self.refresh_create_statuses();
    }

    /// 重新检测创建页的 CLI 可用性。
    /// Re-detects CLI availability for the create page.
    fn refresh_create_statuses(&mut self) {
        self.create_statuses = Provider::ALL
            .iter()
            .map(|provider| runner::detect(*provider, &provider.default_command()))
            .collect();
    }

    /// 聚焦聊天输入框。
    /// Focuses the chat composer.
    fn focus_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bots.is_empty() || !matches!(self.view, View::Chat | View::GroupChat) {
            return;
        }
        let handle = self.prompt_input.read(cx).focus_handle();
        window.focus(&handle, cx);
    }

    /// 标记状态已变更并安排重绘。
    /// Marks state as dirty and schedules a repaint.
    fn mark_dirty(&mut self, cx: &mut Context<Self>) {
        self.delete_armed = None;
        let dirty = i18n::t(DIRTY_STATUS);
        if self.settings_status != dirty {
            self.settings_status = dirty.to_string();
            self.settings_error = false;
        }
        cx.notify();
    }

    // ---------- Workspace / thinking panel ----------

    /// 重建项目树的可见行。
    /// Rebuilds the visible rows of the project tree.
    fn rebuild_tree_view(&mut self) {
        self.workspace.tree_view =
            project::tree_view(&self.workspace.tree, &self.workspace.collapsed);
    }

    /// 返回机器人有效工作目录（含手动覆盖）。
    /// Effective workspace directory for bot_index, honouring a manual override.
    fn workspace_dir(&self, bot_index: usize) -> PathBuf {
        let override_dir = self
            .workspace_override
            .as_ref()
            .filter(|(index, _)| *index == bot_index)
            .map(|(_, path)| path.as_path());
        workspace_dir_for(
            &self.bots[bot_index],
            override_dir,
            &self.global.default_cwd,
        )
    }

    /// 返回应用设置全局默认值后的机器人配置。
    /// Bot config with the Global Settings global defaults applied (empty cwd follows the default project directory and global env is merged under the bot's env).
    fn effective_bot(&self, bot: &BotConfig) -> Result<BotConfig, String> {
        runner::effective_bot(bot, &self.global)
    }

    /// 打开目录选择器选择 AI 工作目录。
    /// Opens the native folder picker to choose the AI's workspace directory.
    fn prompt_workspace_dir(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("打开选择工作目录对话框");
        if self.bot_busy(self.selected) {
            self.composer_error =
                Some(i18n::t("当前机器人有任务正在运行，请先停止后再切换工作空间。").to_string());
            self.composer_notice = None;
            cx.notify();
            return;
        }
        if self
            .bots
            .get(self.selected)
            .is_some_and(|bot| bot.is_remote())
        {
            self.composer_error = Some(
                i18n::t("该机器人通过 SSH 在远程主机运行，请在“设置”里修改远程工作目录。")
                    .to_string(),
            );
            self.composer_notice = None;
            cx.notify();
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(i18n::t("选择 AI 工作空间").into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| this.set_workspace_dir(path, cx));
            }
        })
        .detach();
    }

    /// 应用选择或新建的工作目录，并写入该机器人的 cwd 配置。
    /// Applies a chosen or newly created directory and persists it as the bot's cwd.
    fn set_workspace_dir(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.user_action(format!("切换工作目录为 {}", config::shorten_home(&path)));
        if self.bot_busy(self.selected) {
            self.composer_error =
                Some(i18n::t("当前机器人有任务正在运行，请先停止后再切换工作空间。").to_string());
            cx.notify();
            return;
        }
        if self
            .bots
            .get(self.selected)
            .is_some_and(|bot| bot.is_remote())
        {
            self.composer_error = Some(
                i18n::t("该机器人通过 SSH 在远程主机运行，请在“设置”里修改远程工作目录。")
                    .to_string(),
            );
            cx.notify();
            return;
        }
        if !path.is_dir() {
            self.composer_error = Some(trf!("所选目录不存在或不可访问：{}", path.display()));
            cx.notify();
            return;
        }
        let bot_index = self.selected;
        let Some(bot) = self.bots.get_mut(bot_index) else {
            cx.notify();
            return;
        };
        bot.cwd = path.to_string_lossy().into_owned();
        let bot_name = bot.name.clone();
        self.workspace_override = None;
        let saved = config::config_dir().and_then(|dir| config::save_to(&dir, &self.snapshot()));
        self.composer_error = match saved {
            Ok(()) => None,
            Err(err) => Some(trf!("工作目录已切换，但保存到 bots.json 失败：{}", err)),
        };
        self.composer_notice = Some(trf!(
            "工作空间已设为 {} 并绑定到「{}」，重启后仍保留。",
            config::shorten_home(&path),
            bot_name
        ));
        self.reset_workspace_for_selected(cx);
    }

    /// 清除机器人自定义工作目录，恢复跟随全局默认项目目录。
    /// Clears the bot's custom cwd and returns to the Global Settings default project directory.
    fn restore_workspace_dir(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("恢复机器人默认工作目录");
        if self.bot_busy(self.selected) {
            self.composer_error =
                Some(i18n::t("当前机器人有任务正在运行，请先停止后再切换工作空间。").to_string());
            cx.notify();
            return;
        }
        self.workspace_override = None;
        let mut changed = false;
        if let Some(bot) = self.bots.get_mut(self.selected)
            && !bot.cwd.trim().is_empty()
        {
            bot.cwd.clear();
            changed = true;
        }
        let saved = if changed {
            config::config_dir().and_then(|dir| config::save_to(&dir, &self.snapshot()))
        } else {
            Ok(())
        };
        self.composer_error = match saved {
            Ok(()) => None,
            Err(err) => Some(trf!("已恢复默认工作目录，但保存到 bots.json 失败：{}", err)),
        };
        let default_dir = if self.global.default_cwd.trim().is_empty() {
            config::default_cwd()
        } else {
            self.global.default_cwd.clone()
        };
        self.composer_notice = Some(trf!(
            "已恢复默认工作空间（{}）。",
            config::shorten_home(&config::expand_tilde(&default_dir).unwrap_or_default())
        ));
        self.reset_workspace_for_selected(cx);
    }

    /// 展开或收起「新建工作空间」表单，展开时预填当前工作目录的父目录。
    /// Toggles the inline new-workspace form, pre-filling the parent of the current workspace on open.
    fn toggle_workspace_create(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action(if self.workspace_create_open {
            "收起新建工作空间表单"
        } else {
            "展开新建工作空间表单"
        });
        if self.workspace_create_open {
            self.workspace_create_open = false;
            self.workspace_create_error = None;
            cx.notify();
            return;
        }
        if self.bot_busy(self.selected) {
            self.composer_error =
                Some(i18n::t("当前机器人有任务正在运行，请先停止后再切换工作空间。").to_string());
            cx.notify();
            return;
        }
        if self
            .bots
            .get(self.selected)
            .is_some_and(|bot| bot.is_remote())
        {
            self.composer_error = Some(
                i18n::t("该机器人通过 SSH 在远程主机运行，请在“设置”里修改远程工作目录。")
                    .to_string(),
            );
            cx.notify();
            return;
        }
        let fallback = if self.global.default_cwd.trim().is_empty() {
            config::default_cwd()
        } else {
            self.global.default_cwd.clone()
        };
        let parent = self
            .workspace
            .root
            .parent()
            .filter(|path| path.is_dir())
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or(fallback);
        self.workspace_parent_input
            .update(cx, |input, cx| input.set_text(&parent, window, cx));
        self.workspace_name_input
            .update(cx, |input, cx| input.set_text("", window, cx));
        self.workspace_create_error = None;
        self.workspace_create_open = true;
        cx.notify();
    }

    /// 打开目录选择器，为新建工作空间选择父目录。
    /// Opens the folder picker to choose the parent directory of a new workspace.
    fn prompt_workspace_parent(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("选择新建工作空间的父目录");
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(i18n::t("选择新工作空间的父目录").into()),
        });
        let this = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                if let Ok(Ok(Some(paths))) = rx.await
                    && let Some(path) = paths.into_iter().next()
                {
                    let text = path.to_string_lossy().into_owned();
                    let _ = cx.update(|window, cx| {
                        this.update(cx, |this, cx| {
                            this.workspace_parent_input
                                .update(cx, |input, cx| input.set_text(&text, window, cx));
                            this.workspace_create_error = None;
                            cx.notify();
                        })
                    });
                }
            })
            .detach();
    }

    /// 在父目录下创建空目录并绑定到当前机器人，同时持久化到 bots.json。
    /// Creates an empty directory under the parent, binds it to the selected bot and persists bots.json.
    fn confirm_workspace_create(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("创建并切换工作空间");
        if self.bot_busy(self.selected) {
            self.composer_error =
                Some(i18n::t("当前机器人有任务正在运行，请先停止后再切换工作空间。").to_string());
            cx.notify();
            return;
        }
        if self
            .bots
            .get(self.selected)
            .is_some_and(|bot| bot.is_remote())
        {
            self.composer_error = Some(
                i18n::t("该机器人通过 SSH 在远程主机运行，请在“设置”里修改远程工作目录。")
                    .to_string(),
            );
            cx.notify();
            return;
        }
        let parent = self.workspace_parent_input.read(cx).text().to_string();
        let name = self.workspace_name_input.read(cx).text().to_string();
        match project::create_workspace_dir(&parent, &name) {
            Ok(path) => {
                self.workspace_create_open = false;
                self.workspace_create_error = None;
                self.set_workspace_dir(path, cx);
            }
            Err(err) => {
                self.workspace_create_error = Some(err);
                cx.notify();
            }
        }
    }

    /// 把项目面板与思考面板指向选中机器人的工作区。
    /// Points the project pane and thinking panel at the selected bot's workspace; without a baseline it only scans in the background.
    fn reset_workspace_for_selected(&mut self, cx: &mut Context<Self>) {
        self.workspace_generation = self.workspace_generation.wrapping_add(1);
        self.workspace_inflight = None;
        self.workspace_refresh_pending = false;
        let Some(bot) = self.bots.get(self.selected) else {
            self.workspace = WorkspaceState::default();
            return;
        };
        let bot_index = self.selected;
        if bot.is_remote() {
            let host = bot.ssh_host.trim().to_string();
            let remote_cwd = PathBuf::from(bot.cwd.trim());
            let same_place = self.workspace.bot == bot_index
                && self.workspace.remote.as_deref() == Some(host.as_str())
                && self.workspace.root == remote_cwd;
            let collapsed = if same_place {
                std::mem::take(&mut self.workspace.collapsed)
            } else {
                HashSet::new()
            };
            self.workspace = WorkspaceState {
                bot: bot_index,
                root: remote_cwd,
                collapsed,
                remote: Some(host),
                ..Default::default()
            };
            self.thinking_copied = None;
            self.tree_scroll = UniformListScrollHandle::new();
            self.diff_scroll = UniformListScrollHandle::new();
            self.content_x_scroll = ScrollHandle::new();
            return;
        }
        let root = self.workspace_dir(bot_index);
        let same_place = self.workspace.bot == bot_index
            && self.workspace.root == root
            && self.workspace.remote.is_none();
        let collapsed = if same_place {
            std::mem::take(&mut self.workspace.collapsed)
        } else {
            HashSet::new()
        };
        self.workspace = WorkspaceState {
            bot: bot_index,
            root: root.clone(),
            collapsed,
            ..Default::default()
        };
        self.thinking_copied = None;
        self.tree_scroll = UniformListScrollHandle::new();
        self.diff_scroll = UniformListScrollHandle::new();
        self.content_x_scroll = ScrollHandle::new();

        let generation = self.workspace_generation;
        let scan_root = root;
        let task = cx.background_spawn(async move { project::scan(&scan_root) });
        cx.spawn(async move |this, cx| {
            let scan = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.workspace_generation == generation
                    && this.workspace.bot == bot_index
                    && this.workspace.baseline.is_none()
                {
                    this.workspace.tree = scan.tree;
                    this.workspace.tree_truncated = scan.truncated;
                    this.workspace.scan_error = scan.error;
                    this.rebuild_tree_view();
                    cx.notify();
                }
            });
        })
        .detach();
        // Re-entering a bot whose run is still active resumes live polling.
        if self.bot_running(bot_index) {
            self.start_workspace_watch(bot_index, cx);
        }
    }

    /// 在后台线程按基线重算改动（已有刷新进行中则跳过）。
    /// Recomputes changes against the stored baseline on a background thread; skipped while another refresh is in flight.
    fn spawn_workspace_refresh(&mut self, bot_index: usize, cx: &mut Context<Self>) -> bool {
        if self.workspace.bot != bot_index
            || self.workspace.remote.is_some()
            || self.workspace.baseline.is_none()
        {
            return false;
        }
        if self.workspace_inflight.is_some() {
            self.workspace_refresh_pending = true;
            return true;
        }
        let Some(baseline) = self.workspace.baseline.clone() else {
            return false;
        };
        self.workspace_refresh_pending = false;
        self.workspace_generation = self.workspace_generation.wrapping_add(1);
        let generation = self.workspace_generation;
        self.workspace_inflight = Some(generation);
        let root = self.workspace.root.clone();
        let content_path = self.workspace.content_path.clone();
        let task = cx.background_spawn(async move {
            let refresh = project::refresh(&root, &baseline, None);
            let content = content_path
                .as_deref()
                .map(|path| project::read_file_content(&root, path));
            (refresh, content)
        });
        cx.spawn(async move |this, cx| {
            let (refresh, content) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.apply_workspace_refresh(bot_index, generation, refresh, content, cx)
            });
        })
        .detach();
        true
    }

    /// 应用后台工作区刷新结果。
    /// Applies a background workspace refresh result to the UI state.
    fn apply_workspace_refresh(
        &mut self,
        bot_index: usize,
        generation: u64,
        refresh: project::Refresh,
        content: Option<project::FileContent>,
        cx: &mut Context<Self>,
    ) {
        if self.workspace_inflight != Some(generation) {
            return;
        }
        self.workspace_inflight = None;
        if self.workspace.bot == bot_index && self.workspace_generation == generation {
            if let Some(error) = refresh.error {
                self.workspace.scan_error = Some(error);
                self.workspace.updated_at = Some(clock_hms());
                cx.notify();
            } else {
                self.workspace.tree = refresh.tree;
                self.workspace.tree_truncated = refresh.tree_truncated;
                self.workspace.scan_truncated = refresh.scan_truncated;
                self.workspace.scan_error = None;
                self.workspace.change_map = refresh
                    .changes
                    .iter()
                    .map(|change| (change.path.clone(), change.clone()))
                    .collect();
                self.workspace.changes = refresh.changes;
                if content.is_some() {
                    self.workspace.content = content;
                }
                self.workspace.updated_at = Some(clock_hms());
                self.rebuild_tree_view();
                cx.notify();
            }
        }
        if self.workspace_refresh_pending && self.workspace.bot == bot_index {
            self.workspace_refresh_pending = false;
            let _ = self.spawn_workspace_refresh(bot_index, cx);
        }
    }

    /// 运行期间轮询工作区。
    /// Polls the workspace while a run of bot_index is active.
    fn start_workspace_watch(&mut self, bot_index: usize, cx: &mut Context<Self>) {
        self.workspace_watch = self.workspace_watch.wrapping_add(1);
        let watch_id = self.workspace_watch;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(WORKSPACE_POLL_MS))
                    .await;
                let keep = this
                    .update(cx, |this, cx| {
                        if this.workspace_watch != watch_id || !this.bot_running(bot_index) {
                            return false;
                        }
                        if this.workspace.bot == bot_index && this.workspace.baseline.is_some() {
                            let _ = this.spawn_workspace_refresh(bot_index, cx);
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();
    }

    /// 折叠侧栏，切换为窄条。
    /// Collapses the sidebar into the narrow rail.
    fn collapse_sidebar(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("收起侧栏");
        self.sidebar_collapsed = true;
        cx.notify();
    }

    /// 展开侧栏。
    /// Expands the sidebar from the rail.
    fn expand_sidebar(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("展开侧栏");
        self.sidebar_collapsed = false;
        cx.notify();
    }

    /// 折叠或展开项目树中的一个目录。
    /// Folds or unfolds one directory in the tree.
    fn toggle_tree_dir(&mut self, path: String, cx: &mut Context<Self>) {
        if !self.workspace.collapsed.remove(&path) {
            self.workspace.collapsed.insert(path);
        }
        self.rebuild_tree_view();
        cx.notify();
    }

    /// 水平微调文件查看器的滚动位置。
    /// Nudges the file viewer horizontally (positive delta scrolls right).
    fn nudge_content_x(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.user_action(if delta < 0.0 {
            i18n::t("文件内容向左滚动")
        } else {
            i18n::t("文件内容向右滚动")
        });
        let current = self.content_x_scroll.offset().x.as_f32();
        let max = self.content_x_scroll.max_offset().x.as_f32().max(0.0);
        let next = (current - delta).clamp(-max, 0.0);
        self.content_x_scroll.set_offset(point(px(next), px(0.0)));
        cx.notify();
    }

    /// 在右侧查看器中打开文件的当前内容并高亮。
    /// Opens a file's current contents with syntax highlighting in the right-hand viewer.
    fn open_tree_file_content(&mut self, path: String, cx: &mut Context<Self>) {
        let content = project::read_file_content(&self.workspace.root, &path);
        self.workspace.content_path = Some(path);
        self.workspace.content = Some(content);
        self.content_x_scroll.set_offset(point(px(0.0), px(0.0)));
        self.diff_scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    /// 处理项目树一行的点击（目录折叠 / 文件打开）。
    /// Handles a click on a tree row: folders fold or unfold, files open their highlighted contents.
    fn handle_tree_click(
        &mut self,
        path: String,
        is_dir: bool,
        event: &ClickEvent,
        cx: &mut Context<Self>,
    ) {
        self.user_action(format!(
            "点击项目树{}：{path}",
            if is_dir {
                i18n::t("目录")
            } else {
                i18n::t("文件")
            }
        ));
        resize_log(&format!("tree click path={path} is_dir={is_dir}"));
        if is_dir {
            let double_click = event.click_count() >= 2
                || self.last_tree_click.as_ref().is_some_and(|(last, at)| {
                    last == &path && at.elapsed() < Duration::from_millis(400)
                });
            if double_click {
                self.workspace.collapsed.remove(&path);
                self.last_tree_click = None;
                self.rebuild_tree_view();
                cx.notify();
            } else {
                self.last_tree_click = Some((path.clone(), Instant::now()));
                self.toggle_tree_dir(path, cx);
            }
            return;
        }
        self.last_tree_click = None;
        self.open_tree_file_content(path, cx);
    }

    // ---------- Chat actions ----------

    /// 构造历史持久化文件。
    /// Builds the histories file from the in-memory message lists.
    fn build_histories_file(&self) -> HistoriesFile {
        let mut histories: BTreeMap<String, Vec<StoredMessage>> = BTreeMap::new();
        for (index, bot) in self.bots.iter().enumerate() {
            if let Some(history) = self.histories.get(index) {
                if history.is_empty() {
                    continue;
                }
                histories.insert(
                    bot.id.clone(),
                    history.iter().map(Message::to_stored).collect(),
                );
            }
        }
        HistoriesFile {
            version: HISTORIES_VERSION,
            histories,
        }
    }

    /// 把所有机器人的消息历史写入 histories.json。
    /// Persists every bot's message history to histories.json.
    fn persist_histories(&mut self) {
        let Ok(dir) = config::config_dir() else {
            return;
        };
        if let Err(err) = config::save_histories(&dir, &self.build_histories_file()) {
            append_warning(&mut self.config_warning, trf!("保存对话记录失败：{}", err));
        }
    }

    /// 把所有机器人的思考日志写入 thinking.json。
    /// Writes every bot's thinking log to thinking.json.
    fn persist_thinking(&mut self) {
        let Ok(dir) = config::config_dir() else {
            return;
        };
        let bots: BTreeMap<String, config::StoredThinkLog> = self
            .thinking
            .iter()
            .filter(|(_, state)| !state.entries.is_empty())
            .map(|(id, state)| (id.clone(), state.to_stored()))
            .collect();
        let file = ThinkingFile {
            version: THINKING_VERSION,
            bots,
        };
        if let Err(err) = config::save_thinking(&dir, &file) {
            append_warning(&mut self.config_warning, trf!("保存思考记录失败：{}", err));
        }
    }

    /// 把持久化任务队列写入 tasks.json。
    /// Persists the task queue to tasks.json.
    fn persist_tasks(&mut self) {
        let Ok(dir) = config::config_dir() else {
            return;
        };
        if let Err(err) = tasks::save_tasks(&dir, &self.tasks) {
            append_warning(&mut self.config_warning, trf!("保存任务队列失败：{}", err));
        }
    }

    fn persist_group_tasks(&mut self) {
        let Ok(dir) = config::config_dir() else {
            return;
        };
        if let Err(err) = group_task::save(&dir, &self.group_tasks) {
            append_warning(&mut self.config_warning, trf!("保存群任务失败：{}", err));
        }
    }

    fn persist_memory_reads(&mut self) {
        let Ok(dir) = config::config_dir() else {
            return;
        };
        if let Err(err) = group_context::save_memory_reads(&dir, &self.memory_reads) {
            append_warning(
                &mut self.config_warning,
                trf!("保存群聊思维沉淀读取计数失败：{}", err),
            );
        }
    }

    fn persist_me_queues(&mut self) {
        let Ok(dir) = config::config_dir() else {
            return;
        };
        if let Err(err) = group_task::save_me_queues(&dir, &self.me_queues) {
            append_warning(
                &mut self.config_warning,
                trf!("保存「我」执行队列失败：{}", err),
            );
        }
    }

    /// 统计每个群聊内就绪（w）与执行中（r）的机器人数，供 200ms 轮询缓存。
    /// Computes cached (ready, executing) bot counts for each group.
    fn compute_group_status_counts(&self) -> BTreeMap<String, (usize, usize)> {
        group_task::group_bot_counts(
            self.groups.iter().map(|group| group.id.as_str()),
            self.bots
                .iter()
                .enumerate()
                .map(|(index, bot)| (bot.group_id.as_str(), self.bot_busy(index))),
        )
    }

    /// 每 200ms 轮询一次群内机器人 w/r 状态与「我」的执行队列，确保未执行消息最终被派发。
    /// Polls group bot w/r status every 200ms and pumps "Me" execution queues.
    fn start_group_status_watch(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(GROUP_STATUS_POLL_MS))
                    .await;
                let keep = this
                    .update(cx, |this, cx| {
                        let next = this.compute_group_status_counts();
                        if next != this.group_status_counts {
                            this.group_status_counts = next;
                            cx.notify();
                        }
                        this.poll_group_chat_freshness(cx);
                        this.pump_me_queues(cx);
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();
    }

    /// 启动持久化队列中非通知类的排队任务（手动、定时、命令行）。
    /// Starts queued non-notification tasks (manual, scheduled, CLI) whose bot is idle.
    fn pump_persisted_tasks(&mut self, cx: &mut Context<Self>) {
        let pending: Vec<(String, usize, String, String, Vec<String>)> = self
            .tasks
            .tasks
            .iter()
            .filter(|task| {
                task.status == tasks::TaskStatus::Queued
                    && !matches!(
                        task.source,
                        tasks::TaskSource::Notify | tasks::TaskSource::Group
                    )
            })
            .filter_map(|task| {
                let index = self.bots.iter().position(|bot| bot.id == task.bot_id)?;
                let speaker = if task.source == tasks::TaskSource::Schedule {
                    "定时".to_string()
                } else {
                    task.speaker.clone()
                };
                Some((
                    task.id.clone(),
                    index,
                    task.prompt.clone(),
                    speaker,
                    task.chain_used.clone(),
                ))
            })
            .collect();
        for (task_id, index, prompt, speaker, chain_used) in pending {
            if self.bot_busy(index) {
                continue;
            }
            let estimate = self.estimate_run_budget(index, &prompt, &[]);
            if let Err(err) = budget::check_auto_budget(&self.global, &self.usage, estimate)
                .and_then(|()| budget::check_auto_cost_budget(&self.global, &self.usage))
            {
                tasks::finish_by_id(
                    &mut self.tasks,
                    &task_id,
                    tasks::TaskStatus::Cancelled,
                    &err,
                );
                self.persist_tasks();
                continue;
            }
            if let Err(err) = self.launch_run(
                index,
                RunSubmission {
                    prompt,
                    speaker,
                    chain_used,
                    memory_refs: Vec::new(),
                    task_id: Some(task_id.clone()),
                    group_context: String::new(),
                },
                cx,
            ) {
                tasks::finish_by_id(&mut self.tasks, &task_id, tasks::TaskStatus::Failed, &err);
                self.persist_tasks();
            }
        }
    }

    /// 把模板与定时任务写入 schedules.json。
    /// Persists templates and schedules to schedules.json.
    fn persist_schedules(&mut self) {
        let Ok(dir) = config::config_dir() else {
            return;
        };
        if let Err(err) = trigger::save_schedules(&dir, &self.schedules) {
            append_warning(&mut self.config_warning, trf!("保存定时任务失败：{}", err));
        }
    }

    /// 把检查点元数据写入 checkpoints.json。
    /// Persists checkpoint metadata to checkpoints.json.
    fn persist_checkpoints(&mut self) {
        let Ok(dir) = config::config_dir() else {
            return;
        };
        if let Err(err) = checkpoint::save_checkpoints(&dir, &self.checkpoints) {
            append_warning(&mut self.config_warning, trf!("保存检查点失败：{}", err));
        }
    }

    /// 两步确认后把某个检查点备份的文件恢复到工作区。
    /// Restores a checkpoint's backed-up files after a two-step confirmation.
    fn task_rollback(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.checkpoint_armed.as_deref() != Some(id) {
            self.checkpoint_armed = Some(id.to_string());
            self.checkpoint_delete_armed = None;
            cx.notify();
            return;
        }
        self.checkpoint_armed = None;
        let Some(index) = self
            .checkpoints
            .checkpoints
            .iter()
            .position(|item| item.id == id)
        else {
            return;
        };
        match checkpoint::rollback(&mut self.checkpoints.checkpoints[index]) {
            Ok(count) => {
                self.config_warning = Some(trf!("已回滚 {} 个文件到任务前状态。", count));
                self.persist_checkpoints();
                let root = PathBuf::from(&self.checkpoints.checkpoints[index].root);
                if self.workspace.root == root {
                    let _ = self.spawn_workspace_refresh(self.selected, cx);
                }
            }
            Err(err) => append_warning(&mut self.config_warning, trf!("回滚失败：{}", err)),
        }
        cx.notify();
    }

    /// 两步确认后删除一条检查点及其快照目录。
    /// Deletes one checkpoint and its snapshot directory after two-step confirmation.
    fn task_delete_checkpoint(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.checkpoint_delete_armed.as_deref() != Some(id) {
            self.checkpoint_delete_armed = Some(id.to_string());
            self.checkpoint_armed = None;
            cx.notify();
            return;
        }
        self.checkpoint_delete_armed = None;
        let Some(index) = self
            .checkpoints
            .checkpoints
            .iter()
            .position(|item| item.id == id)
        else {
            return;
        };
        let item = self.checkpoints.checkpoints.remove(index);
        if let Err(err) = checkpoint::delete_checkpoint(&item) {
            append_warning(
                &mut self.config_warning,
                trf!("删除检查点快照失败：{}", err),
            );
        }
        self.persist_checkpoints();
        cx.notify();
    }

    /// 启动后台定时任务检查器，每 20 秒扫描一次到期任务。
    /// Starts the background schedule watcher, checking for due schedules every 20 seconds.
    fn start_schedule_watch(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(20))
                    .await;
                let keep = this
                    .update(cx, |this, cx| {
                        this.check_due_schedules(cx);
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();
    }

    /// 启动本机 IPC 请求循环，把子命令交给 GPU 线程执行。
    /// Starts the local IPC request loop, dispatching subcommands on the GPU thread.
    fn start_ipc_loop(&mut self, cx: &mut Context<Self>) {
        let Some(rx) = self.ipc_rx.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            while let Ok(envelope) = rx.recv().await {
                let reply = this
                    .update(cx, |this, cx| this.handle_ipc_request(envelope.request, cx))
                    .unwrap_or_else(|_| ipc::IpcResponse {
                        ok: false,
                        message: "应用正在退出".to_string(),
                    });
                let _ = envelope.reply_tx.send(reply).await;
            }
        })
        .detach();
    }

    /// 启动「我」的入站 webhook 消息循环，把外部消息交给 GPU 线程派发。
    /// Starts the inbound webhook message loop, dispatching external messages on the GPU thread.
    fn start_inbound_webhook_loop(&mut self, cx: &mut Context<Self>) {
        let Some(rx) = self.inbound_rx.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            while let Ok(message) = rx.recv().await {
                let _ = this.update(cx, |this, cx| this.handle_inbound_webhook(message, cx));
            }
        })
        .detach();
    }

    /// 把一条已通过令牌校验的入站 webhook 消息以「我」身份写入对应群聊并触发抢单。
    /// Posts an authenticated inbound webhook message as "Me" into its group and queues it for bots.
    fn handle_inbound_webhook(&mut self, message: webhook::InboundMessage, cx: &mut Context<Self>) {
        let Some(role) = self
            .me_roles
            .iter()
            .find(|role| role.id == message.me_role_id && role.inbound_enabled)
            .cloned()
        else {
            return;
        };
        let Some(group) = self.group_for_id(&role.group_id).cloned() else {
            return;
        };
        let source = if message.from.is_empty() {
            String::new()
        } else {
            format!("（来源：{}）", message.from)
        };
        self.dispatch_group_message_as_me(&group, message.message, "", Vec::new(), cx);
        if self
            .group_chat_view
            .as_ref()
            .is_some_and(|view| view.group_id == group.id)
        {
            self.composer_notice = Some(trf!(
                "已接收入站 Webhook 消息{}，等待空闲机器人接单",
                source
            ));
        }
        cx.notify();
    }

    /// 执行一条来自 CLI 子命令的 IPC 请求。
    /// Handles one IPC request coming from a CLI subcommand.
    fn handle_ipc_request(
        &mut self,
        request: ipc::IpcRequest,
        cx: &mut Context<Self>,
    ) -> ipc::IpcResponse {
        let reply = |ok: bool, message: String| ipc::IpcResponse { ok, message };
        match request.command.as_str() {
            "ping" => reply(true, "pong · IsMe 在线".to_string()),
            "list" => {
                let names: Vec<String> = self
                    .bots
                    .iter()
                    .map(|bot| format!("{} ({})", bot.name, bot.provider.label()))
                    .collect();
                reply(
                    true,
                    if names.is_empty() {
                        "暂无机器人".to_string()
                    } else {
                        names.join("\n")
                    },
                )
            }
            "status" => {
                let counts = tasks::counts(&self.tasks);
                reply(
                    true,
                    format!(
                        "排队 {} · 运行中 {} · 已完成 {} · 失败 {} · 已取消 {}",
                        counts.queued, counts.running, counts.done, counts.failed, counts.cancelled
                    ),
                )
            }
            "cancel" => {
                if request.task_id.trim().is_empty() {
                    return reply(false, "缺少任务 ID".to_string());
                }
                let cancellable = self.tasks.tasks.iter().any(|task| {
                    task.id == request.task_id
                        && matches!(
                            task.status,
                            tasks::TaskStatus::Queued | tasks::TaskStatus::Running
                        )
                });
                if cancellable {
                    self.task_cancel(&request.task_id, cx);
                    reply(true, format!("已取消任务 {}", request.task_id))
                } else {
                    reply(false, format!("未找到可取消的任务 {}", request.task_id))
                }
            }
            "run" => {
                let prompt = request.prompt.trim().to_string();
                if prompt.is_empty() {
                    return reply(false, "任务内容不能为空".to_string());
                }
                let Some(index) = self
                    .bots
                    .iter()
                    .position(|bot| bot.id == request.bot || bot.name == request.bot)
                else {
                    return reply(false, format!("未找到机器人「{}」", request.bot));
                };
                let record = tasks::enqueue(
                    &mut self.tasks,
                    tasks::NewTask {
                        bot_id: self.bots[index].id.clone(),
                        bot_name: self.bots[index].name.clone(),
                        prompt,
                        speaker: "命令行".to_string(),
                        source: tasks::TaskSource::Cli,
                        chain_used: Vec::new(),
                        max_retries: 0,
                    },
                );
                self.persist_tasks();
                if self.bot_busy(index) {
                    return reply(true, format!("已加入队列：{}", record.id));
                }
                match self.launch_run(
                    index,
                    RunSubmission {
                        prompt: record.prompt.clone(),
                        speaker: "命令行".to_string(),
                        chain_used: Vec::new(),
                        memory_refs: Vec::new(),
                        task_id: Some(record.id.clone()),
                        group_context: String::new(),
                    },
                    cx,
                ) {
                    Ok(()) => reply(true, format!("已提交任务：{}", record.id)),
                    Err(err) => {
                        tasks::finish_by_id(
                            &mut self.tasks,
                            &record.id,
                            tasks::TaskStatus::Failed,
                            &err,
                        );
                        self.persist_tasks();
                        reply(false, err)
                    }
                }
            }
            other => reply(false, format!("未知命令：{other}")),
        }
    }

    /// 检查并执行所有到期的定时任务。
    /// Checks and dispatches every due schedule.
    fn check_due_schedules(&mut self, cx: &mut Context<Self>) {
        let now = tasks::unix_now();
        let bot_name_for = |bot_id: &str| {
            self.bots
                .iter()
                .find(|bot| bot.id == bot_id)
                .map(|bot| bot.name.clone())
        };
        let catch_ups = trigger::catch_up_schedules(&self.schedules, bot_name_for, now);
        let due = trigger::due_schedules(&self.schedules, bot_name_for, now);
        let bot_ids: std::collections::HashMap<String, String> = self
            .schedules
            .schedules
            .iter()
            .map(|schedule| (schedule.id.clone(), schedule.bot_id.clone()))
            .collect();
        let mut fired = std::collections::BTreeSet::new();
        let due_count = catch_ups.len() + due.len();
        for (schedule_id, prompt, _) in catch_ups {
            let Some(bot_id) = bot_ids.get(&schedule_id).cloned() else {
                continue;
            };
            trigger::mark_fired(&mut self.schedules, &schedule_id, now);
            fired.insert(schedule_id);
            self.dispatch_schedule(&bot_id, prompt, cx);
        }
        for (schedule_id, prompt) in due {
            if fired.contains(&schedule_id) {
                continue;
            }
            let Some(bot_id) = bot_ids.get(&schedule_id).cloned() else {
                continue;
            };
            trigger::mark_fired(&mut self.schedules, &schedule_id, now);
            self.dispatch_schedule(&bot_id, prompt, cx);
        }
        if due_count > 0 {
            self.persist_schedules();
            self.pump_persisted_tasks(cx);
        }
    }

    /// 把一次定时触发放入持久化队列并尽可能立即启动。
    /// Enqueues a schedule firing into the persistent queue and launches it when idle.
    fn dispatch_schedule(&mut self, bot_id: &str, prompt: String, cx: &mut Context<Self>) {
        let Some(index) = self.bots.iter().position(|bot| bot.id == bot_id) else {
            return;
        };
        let estimate = self.estimate_run_budget(index, &prompt, &[]);
        if let Err(err) = budget::check_auto_budget(&self.global, &self.usage, estimate)
            .and_then(|()| budget::check_auto_cost_budget(&self.global, &self.usage))
        {
            self.composer_notice = Some(err);
            cx.notify();
            return;
        }
        let record = tasks::enqueue(
            &mut self.tasks,
            tasks::NewTask {
                bot_id: bot_id.to_string(),
                bot_name: self.bots[index].name.clone(),
                prompt,
                speaker: "定时".to_string(),
                source: tasks::TaskSource::Schedule,
                chain_used: Vec::new(),
                max_retries: 0,
            },
        );
        self.persist_tasks();
        if !self.bot_busy(index) {
            let _ = self.launch_run(
                index,
                RunSubmission {
                    prompt: record.prompt.clone(),
                    speaker: "定时".to_string(),
                    chain_used: Vec::new(),
                    memory_refs: Vec::new(),
                    task_id: Some(record.id.clone()),
                    group_context: String::new(),
                },
                cx,
            );
        }
    }

    /// 从表单新增一条参数化任务模板。
    /// Adds a parameterized prompt template from the form inputs.
    fn add_template(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.schedule_name_input.read(cx).text().trim().to_string();
        let prompt = self
            .schedule_prompt_input
            .read(cx)
            .text()
            .trim()
            .to_string();
        if name.is_empty() || prompt.is_empty() {
            self.config_warning = Some("模板名称与提示词均不能为空。".to_string());
            cx.notify();
            return;
        }
        self.schedules.templates.push(trigger::TaskTemplate {
            id: config::new_session_id(),
            name: config::clip_chars(&name, 80),
            prompt: config::clip_chars(&prompt, trigger::MAX_PROMPT_CHARS),
            enabled: true,
            created_at: tasks::unix_now(),
        });
        self.persist_schedules();
        self.schedule_name_input
            .update(cx, |input, cx| input.set_text("", window, cx));
        self.schedule_prompt_input
            .update(cx, |input, cx| input.set_text("", window, cx));
        self.config_warning = None;
        cx.notify();
    }

    /// 切换一条模板的启用状态。
    /// Toggles whether a template is enabled.
    fn toggle_template(&mut self, id: &str) {
        if let Some(item) = self
            .schedules
            .templates
            .iter_mut()
            .find(|item| item.id == id)
        {
            item.enabled = !item.enabled;
            self.persist_schedules();
        }
    }

    /// 删除一条模板，并清空引用它的定时任务模板绑定。
    /// Deletes a template and clears references to it from schedules.
    fn remove_template(&mut self, id: &str) {
        self.schedules.templates.retain(|item| item.id != id);
        for schedule in &mut self.schedules.schedules {
            if schedule.template_id == id {
                schedule.template_id.clear();
            }
        }
        self.persist_schedules();
    }

    /// 从表单新增一条定时任务。
    /// Adds a schedule from the form inputs.
    fn add_schedule(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.schedule_name_input.read(cx).text().trim().to_string();
        let cron = self.schedule_cron_input.read(cx).text().trim().to_string();
        let prompt = self
            .schedule_prompt_input
            .read(cx)
            .text()
            .trim()
            .to_string();
        if let Err(err) = trigger::validate_cron(&cron) {
            self.config_warning = Some(err);
            cx.notify();
            return;
        }
        let bot = self.bots.get(self.schedule_draft_bot).cloned();
        let Some(bot) = bot else {
            self.config_warning = Some("请选择一个可执行任务的机器人。".to_string());
            cx.notify();
            return;
        };
        let template_id = self
            .schedules
            .templates
            .get(self.schedule_draft_template)
            .filter(|item| item.enabled)
            .map(|item| item.id.clone())
            .unwrap_or_default();
        if template_id.is_empty() && prompt.is_empty() {
            self.config_warning = Some("请选择模板或填写任务提示词。".to_string());
            cx.notify();
            return;
        }
        let mut schedule = trigger::Schedule {
            id: config::new_session_id(),
            name: config::clip_chars(if name.is_empty() { &bot.name } else { &name }, 80),
            bot_id: bot.id.clone(),
            template_id,
            prompt: config::clip_chars(&prompt, trigger::MAX_PROMPT_CHARS),
            cron,
            enabled: true,
            last_fired: 0,
            created_at: tasks::unix_now(),
            catch_up: self.schedule_draft_catch_up.clone(),
        };
        trigger::arm_schedule(&mut schedule, tasks::unix_now());
        self.schedules.schedules.push(schedule);
        self.persist_schedules();
        self.schedule_name_input
            .update(cx, |input, cx| input.set_text("", window, cx));
        self.schedule_cron_input
            .update(cx, |input, cx| input.set_text("", window, cx));
        self.schedule_prompt_input
            .update(cx, |input, cx| input.set_text("", window, cx));
        self.config_warning = None;
        cx.notify();
    }

    /// 返回错过触发补偿策略的界面文案。
    /// Returns the UI label for a catch-up policy.
    fn catch_up_label(policy: &str) -> String {
        match policy {
            trigger::CATCH_UP_ONCE => i18n::t("补最近一次").to_string(),
            trigger::CATCH_UP_ALL => i18n::t("补最多 5 次").to_string(),
            _ => i18n::t("不补跑").to_string(),
        }
    }

    /// 循环切换新建草稿或已有定时任务的错过触发补偿策略。
    /// Cycles the catch-up policy for the new-schedule draft or an existing schedule.
    fn cycle_schedule_catch_up(&mut self, id: Option<&str>) {
        let next = |current: &str| match current {
            trigger::CATCH_UP_SKIP => trigger::CATCH_UP_ONCE,
            trigger::CATCH_UP_ONCE => trigger::CATCH_UP_ALL,
            _ => trigger::CATCH_UP_SKIP,
        };
        match id {
            None => {
                self.schedule_draft_catch_up = next(&self.schedule_draft_catch_up).to_string();
            }
            Some(id) => {
                if let Some(schedule) = self
                    .schedules
                    .schedules
                    .iter_mut()
                    .find(|item| item.id == id)
                {
                    let value = next(&schedule.catch_up).to_string();
                    schedule.catch_up = value;
                    self.persist_schedules();
                }
            }
        }
    }

    /// 切换一条定时任务的启用状态。
    /// Toggles whether a schedule is enabled.
    fn toggle_schedule(&mut self, id: &str) {
        if let Some(item) = self
            .schedules
            .schedules
            .iter_mut()
            .find(|item| item.id == id)
        {
            item.enabled = !item.enabled;
            if item.enabled {
                item.last_fired = tasks::unix_now();
            }
            self.persist_schedules();
        }
    }

    /// 删除一条定时任务。
    /// Deletes one schedule.
    fn remove_schedule(&mut self, id: &str) {
        self.schedules.schedules.retain(|item| item.id != id);
        self.persist_schedules();
    }

    /// 立即手动触发一条定时任务（不影响其 cron 周期）。
    /// Fires one schedule immediately without changing its cron period.
    fn fire_schedule_now(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(schedule) = self
            .schedules
            .schedules
            .iter()
            .find(|item| item.id == id)
            .cloned()
        else {
            return;
        };
        let Some(bot) = self.bots.iter().find(|bot| bot.id == schedule.bot_id) else {
            return;
        };
        let body = if schedule.template_id.is_empty() {
            schedule.prompt.clone()
        } else {
            self.schedules
                .templates
                .iter()
                .find(|item| item.id == schedule.template_id && item.enabled)
                .map(|item| item.prompt.clone())
                .unwrap_or_else(|| schedule.prompt.clone())
        };
        let prompt = trigger::render_prompt(&body, &bot.name, tasks::unix_now());
        if prompt.trim().is_empty() {
            return;
        }
        trigger::mark_fired(&mut self.schedules, id, tasks::unix_now());
        self.persist_schedules();
        self.dispatch_schedule(&schedule.bot_id, prompt, cx);
    }

    /// 点击标题栏展开或收起思考过程面板。
    /// Toggles the thinking / tool history panel from its header.
    fn toggle_thinking(&mut self, cx: &mut Context<Self>) {
        self.thinking_open = !self.thinking_open;
        self.user_action(if self.thinking_open {
            "展开思考过程"
        } else {
            "收起思考过程"
        });
        cx.notify();
    }

    /// 复制当前机器人的全部思考日志到剪贴板。
    /// Copies the whole thinking log of the selected bot to the clipboard.
    fn copy_thinking(&mut self, cx: &mut Context<Self>) {
        self.user_action("复制思考过程");
        let Some(think) = self
            .bots
            .get(self.selected)
            .and_then(|bot| self.thinking.get(&bot.id))
        else {
            return;
        };
        let text = thinking_export_text(&think.entries);
        if text.trim().is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.thinking_copied = Some("all".to_string());
        cx.notify();
    }

    /// 复制一条思考面板条目到剪贴板。
    /// Copies one thinking-panel entry to the clipboard.
    fn copy_thinking_entry(&mut self, index: usize, cx: &mut Context<Self>) {
        self.user_action(format!("复制思考记录第 {} 条", index + 1));
        let Some(text) = self
            .bots
            .get(self.selected)
            .and_then(|bot| self.thinking.get(&bot.id))
            .and_then(|think| think.entries.get(index))
            .map(think_entry_text)
        else {
            return;
        };
        if text.trim().is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.thinking_copied = Some(index.to_string());
        cx.notify();
    }

    /// 复制选中机器人的一条用户消息。
    /// Copies one user message of the selected bot to the clipboard.
    /// 把当前机器人的对话导出为 Markdown 文件（私有权限，不覆盖同名文件）。
    /// Exports the selected bot's conversation as a private Markdown file without overwriting.
    fn export_current_chat(&mut self, cx: &mut Context<Self>) {
        self.user_action("导出当前机器人对话");
        let Some(bot) = self.bots.get(self.selected).cloned() else {
            return;
        };
        let history = self
            .histories
            .get(self.selected)
            .cloned()
            .unwrap_or_default();
        if history.is_empty() {
            self.composer_notice = Some(i18n::t("当前对话为空，无需导出。").to_string());
            cx.notify();
            return;
        }
        let dir = match config::config_dir() {
            Ok(dir) => dir.join("export"),
            Err(err) => {
                self.composer_notice = Some(trf!("导出失败：{}", err));
                cx.notify();
                return;
            }
        };
        let (stamp, _) = memory::now_stamp();
        let name = format!("{}_{}.md", memory::folder_name(&bot.name), stamp);
        let path = dir.join(&name);
        let mut md = format!(
            "# {} 对话导出\n\n- CLI：{}\n- 模型：{}\n- 消息数：{}\n\n",
            bot.name,
            bot.provider.label(),
            if bot.model.trim().is_empty() {
                i18n::t("CLI 默认").to_string()
            } else {
                bot.model.clone()
            },
            history.len()
        );
        for (index, message) in history.iter().enumerate() {
            let speaker = match message.role {
                Role::User => i18n::t("用户").to_string(),
                Role::Assistant => bot.name.clone(),
            };
            let label = if message.detail.is_empty() {
                speaker
            } else {
                format!("{speaker}（{}）", message.detail)
            };
            let time = message.time_label();
            if time.is_empty() {
                md.push_str(&format!("## {} · {}\n\n", index + 1, label));
            } else {
                md.push_str(&format!("## {} · {} · {}\n\n", index + 1, time, label));
            }
            if message.content.trim().is_empty() {
                md.push_str("(没有文本输出)\n\n");
            } else {
                md.push_str(&message.content);
                md.push_str("\n\n");
            }
            if !message.log.is_empty() {
                md.push_str("> stderr / 日志：\n\n```\n");
                md.push_str(&message.log);
                md.push_str("\n```\n\n");
            }
        }
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        let write = (|| -> Result<(), String> {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&dir)
                .map_err(|err| format!("创建导出目录失败：{err}"))?;
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true).mode(0o600);
            let mut file = options
                .open(&path)
                .map_err(|err| format!("创建导出文件失败：{err}"))?;
            use std::io::Write;
            file.write_all(md.as_bytes())
                .map_err(|err| format!("写入导出文件失败：{err}"))
        })();
        match write {
            Ok(()) => {
                self.composer_notice = Some(trf!("已导出对话到 {}", config::shorten_home(&path)));
                self.composer_error = None;
                self.last_export_path = Some(path);
            }
            Err(err) => {
                self.composer_error = Some(trf!("导出失败：{}", err));
            }
        }
        cx.notify();
    }

    /// 在系统文件管理器中打开最近导出的对话路径（文件不存在时降级到导出目录）。
    /// Opens the last exported chat file in Finder, falling back to the export folder.
    fn open_export_path(&mut self, cx: &mut Context<Self>) {
        let target = self
            .last_export_path
            .clone()
            .filter(|path| path.exists())
            .or_else(|| {
                config::config_dir()
                    .ok()
                    .map(|dir| dir.join("export"))
                    .filter(|dir| dir.exists())
            });
        let Some(target) = target else {
            self.composer_notice =
                Some(i18n::t("尚未导出对话，请先点击「导出对话」。").to_string());
            self.composer_error = None;
            cx.notify();
            return;
        };
        self.user_action(format!("打开导出路径：{}", config::shorten_home(&target)));
        let mut command = std::process::Command::new("open");
        if target.is_file() {
            command.arg("-R");
        }
        match command.arg(&target).spawn() {
            Ok(_) => {
                self.composer_notice =
                    Some(trf!("已打开导出路径 {}", config::shorten_home(&target)));
                self.composer_error = None;
            }
            Err(err) => {
                self.composer_error = Some(trf!("打开导出路径失败：{}", err));
            }
        }
        cx.notify();
    }

    fn copy_user_message(&mut self, index: usize, cx: &mut Context<Self>) {
        self.user_action(format!("复制用户消息第 {} 条", index + 1));
        let Some(text) = self
            .histories
            .get(self.selected)
            .and_then(|history| history.get(index))
            .map(|message| message.content.clone())
        else {
            return;
        };
        if text.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.user_copied = Some((self.selected, index));
        cx.notify();
    }

    /// 复制当前选中机器人的一条机器人回复（原文 Markdown）。
    /// Copies one assistant reply (raw Markdown) of the selected bot to the clipboard.
    fn copy_assistant_message(&mut self, index: usize, cx: &mut Context<Self>) {
        self.user_action(format!("复制机器人回复第 {} 条", index + 1));
        let Some(text) = self
            .histories
            .get(self.selected)
            .and_then(|history| history.get(index))
            .map(|message| message.content.clone())
        else {
            return;
        };
        if text.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.assistant_copied = Some((self.selected, index));
        cx.notify();
    }

    /// 复制一条机器人回复的错误日志（stderr）全文到剪贴板。
    /// Copies the full stderr / error log of one assistant reply to the clipboard.
    fn copy_assistant_log(&mut self, index: usize, cx: &mut Context<Self>) {
        self.user_action(format!("复制机器人错误日志第 {} 条", index + 1));
        let Some(text) = self
            .histories
            .get(self.selected)
            .and_then(|history| history.get(index))
            .map(|message| message.log.clone())
        else {
            return;
        };
        if text.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.assistant_log_copied = Some((self.selected, index));
        cx.notify();
    }

    /// 保存输入框当前草稿到正在离开的机器人。
    /// Stores the shared composer's current text under the bot being left so each bot keeps its own draft.
    fn composer_draft_key(&self) -> Option<String> {
        match self.view {
            View::GroupChat => self
                .group_chat_view
                .as_ref()
                .map(|view| format!("group:{}", view.group_id)),
            _ => self.bots.get(self.selected).map(|bot| bot.id.clone()),
        }
    }

    fn save_composer_draft(&mut self, cx: &App) {
        let Some(id) = self.composer_draft_key() else {
            return;
        };
        let text = self.prompt_input.read(cx).text().to_string();
        if text.is_empty() {
            self.composer_drafts.remove(&id);
        } else {
            self.composer_drafts.insert(id, text);
        }
    }

    /// 载入当前对话或群聊的草稿到输入框。
    /// Loads the active chat or group draft into the shared composer widget.
    fn load_composer_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self
            .composer_draft_key()
            .and_then(|key| self.composer_drafts.get(&key))
            .cloned()
            .unwrap_or_default();
        self.prompt_input
            .update(cx, |input, cx| input.set_text(&text, window, cx));
    }

    /// 把某个机器人的对话记录滚到底部。
    /// Scrolls one bot's own transcript to the bottom; other bots are untouched.
    fn scroll_transcript_for(&self, bot_index: usize) {
        if let Some(handle) = self
            .bots
            .get(bot_index)
            .and_then(|bot| self.transcript_scrolls.get(&bot.id))
        {
            handle.scroll_to_bottom();
        }
    }

    /// 把某个机器人的思考面板滚到底部。
    /// Scrolls one bot's own thinking panel to the bottom; other bots are untouched.
    fn scroll_thinking_for(&self, bot_index: usize) {
        if let Some(handle) = self
            .bots
            .get(bot_index)
            .and_then(|bot| self.thinking_scrolls.get(&bot.id))
        {
            handle.scroll_to_bottom();
        }
    }

    /// 判断指定机器人是否有任务正在运行。
    /// Whether the bot at bot_index currently has a running task.
    fn bot_running(&self, bot_index: usize) -> bool {
        self.active
            .get(bot_index)
            .is_some_and(|slot| slot.is_some())
    }

    /// 判断指定机器人是否处于运行、启动准备或 Skill 精炼中。
    /// Whether the bot at bot_index is running, preparing or distilling a Skill.
    fn bot_busy(&self, bot_index: usize) -> bool {
        self.bot_running(bot_index)
            || self
                .preparing
                .get(bot_index)
                .is_some_and(|slot| slot.is_some())
            || self
                .distill
                .get(bot_index)
                .is_some_and(|slot| slot.is_some())
    }

    /// 判断是否有任意机器人正在精炼 Skill。
    /// Whether any bot is currently distilling a Skill.
    fn any_distilling(&self) -> bool {
        self.distill.iter().any(|slot| slot.is_some())
    }

    /// 判断指定群聊内是否有机器人处于运行、启动准备或精炼中。
    /// Whether any bot in the given group is running, preparing or distilling.
    fn group_busy(&self, group_id: &str) -> bool {
        self.bots
            .iter()
            .enumerate()
            .any(|(index, bot)| bot.group_id == group_id && self.bot_busy(index))
    }

    /// 清空选中机器人的思考日志。
    /// Clears the selected bot's thinking log.
    fn clear_thinking(&mut self, cx: &mut Context<Self>) {
        self.user_action("清空思考过程");
        let Some(bot_id) = self.bots.get(self.selected).map(|bot| bot.id.clone()) else {
            return;
        };
        let Some(think) = self.thinking.get_mut(&bot_id) else {
            return;
        };
        think.entries.clear();
        think.open_thought = false;
        think.duration = None;
        let running = think.running;
        if !running {
            think.phase.clear();
        }
        if !running {
            self.thinking.remove(&bot_id);
        }
        self.thinking_copied = None;
        self.persist_thinking();
        cx.notify();
    }

    /// 提交输入框内容：群聊走抢单派活，单聊启动一次机器人运行。
    /// Handles the composer submit: group chat queues a claimable task, single chat launches a run.
    fn submit_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.view == View::GroupChat {
            let Some(group_id) = self
                .group_chat_view
                .as_ref()
                .map(|view| view.group_id.clone())
            else {
                return;
            };
            let prompt = self.prompt_input.read(cx).text().trim().to_string();
            if prompt.is_empty() {
                return;
            }
            self.user_action(format!(
                "群聊发送消息（{} 字）：{}",
                prompt.chars().count(),
                action_summary(&prompt)
            ));
            self.submit_group_message(&group_id, prompt, window, cx);
            return;
        }
        if self.view != View::Chat || self.bots.is_empty() || self.bot_busy(self.selected) {
            return;
        }
        let prompt = self.prompt_input.read(cx).text().trim().to_string();
        if prompt.is_empty() {
            return;
        }
        self.user_action(format!(
            "发送消息（{} 字）：{}",
            prompt.chars().count(),
            action_summary(&prompt)
        ));
        let bot_index = self.selected;
        let cwd = self
            .effective_bot(&self.bots[bot_index])
            .map(|bot| bot.cwd)
            .unwrap_or_default();
        let now = budget::now_secs();
        if self.global.dedupe_requests
            && budget::is_duplicate(
                &self.recent_submits,
                &self.bots[bot_index].id,
                &prompt,
                &cwd,
                now,
                budget::DEDUPE_WINDOW_SECS,
            )
        {
            self.composer_notice =
                Some(i18n::t("与上一次提交完全相同且间隔很短，已跳过重复请求。").to_string());
            cx.notify();
            return;
        }
        let memory_refs = self.selected_chat_memory_refs(bot_index);
        let bot_id = self.bots[bot_index].id.clone();
        let recent_prompt = prompt.clone();
        match self.launch_run(
            bot_index,
            RunSubmission {
                prompt,
                speaker: "用户".to_string(),
                chain_used: Vec::new(),
                memory_refs,
                task_id: None,
                group_context: String::new(),
            },
            cx,
        ) {
            Ok(()) => {
                budget::push_recent(
                    &mut self.recent_submits,
                    budget::RecentSubmit {
                        bot_id,
                        prompt: recent_prompt,
                        cwd,
                        at: budget::now_secs(),
                    },
                    now,
                    budget::DEDUPE_WINDOW_SECS,
                );
                self.prompt_input
                    .update(cx, |input, cx| input.set_text("", window, cx));
                let sent_id = self.bots[bot_index].id.clone();
                self.composer_drafts.remove(&sent_id);
                self.composer_error = None;
                self.composer_notice = None;
                if self.clear_choice == Some(bot_index) {
                    self.clear_choice = None;
                }
                cx.notify();
            }
            Err(err) => {
                self.composer_error = Some(err);
                cx.notify();
            }
        }
    }

    /// 估算某机器人一次请求的输入 token 拆分，供输入区提示与发送前闸门共用。
    /// Estimates the input token breakdown for one bot run, shared by the composer hint and pre-flight gate.
    fn estimate_run_budget(
        &self,
        bot_index: usize,
        prompt: &str,
        memory_refs: &[String],
    ) -> budget::PromptBudget {
        let ratio = usage::calibration_ratio(&self.usage);
        let Some(bot) = self.bots.get(bot_index) else {
            return budget::PromptBudget {
                task: usage::estimate_tokens_calibrated(prompt, ratio),
                ..Default::default()
            };
        };
        let fixed = config::compose_persona_prompt(&bot.role, &bot.system_prompt);
        let selected = self.selected_chat_skill_ids(bot_index);
        let skills_text = if self.global.lean_context {
            budget::skill_manifest_block(&self.skills, &selected)
        } else {
            skills::instruction_block_for(&self.skills, &selected)
        }
        .unwrap_or_default();
        let memory_bytes = memory::memory_dir()
            .map(|root| {
                memory::estimate_chat_memory_bytes(&root, memory_refs, self.global.lean_context)
            })
            .unwrap_or(0);
        budget::estimate_prompt_calibrated(&fixed, &skills_text, memory_bytes, prompt, ratio)
    }

    /// 记录一次内部辅助任务（凝练 / 记忆合并 / 展示自我报告）的 token 消耗。
    /// Records token usage for one internal auxiliary task.
    fn record_internal_usage(
        &mut self,
        bot: &BotConfig,
        sample: Option<usage::UsageSample>,
        prompt: &str,
        output: &str,
    ) {
        let sample = sample.unwrap_or_else(|| usage::UsageSample::estimate(prompt, output));
        self.usage.record_internal(
            &usage::today_key(),
            &bot.id,
            &bot.name,
            bot.provider.label(),
            sample,
        );
        self.persist_usage();
        if self.usage_popover.is_some() {
            self.refresh_usage_cells();
        }
    }

    /// 返回内部辅助任务使用的机器人配置；未指定时沿用传入机器人。
    /// Returns the bot config for internal tasks, falling back to the given bot.
    fn internal_bot_for(&self, fallback: &BotConfig) -> BotConfig {
        let id = self.global.internal_bot_id.trim();
        if id.is_empty() {
            return fallback.clone();
        }
        self.bots
            .iter()
            .find(|bot| bot.id == id)
            .cloned()
            .unwrap_or_else(|| fallback.clone())
    }

    /// 校验并启动一次 CLI 运行（用户提交与通知触发共用）。
    /// Validates and starts a CLI run for bot_index; shared by composer submissions and notification-triggered runs.
    fn launch_run(
        &mut self,
        bot_index: usize,
        req: RunSubmission,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let RunSubmission {
            prompt,
            speaker,
            chain_used,
            memory_refs,
            task_id,
            group_context,
        } = req;
        if bot_index >= self.bots.len() {
            return Err(i18n::t("目标机器人不可执行任务").to_string());
        }
        if self.bot_busy(bot_index) {
            return Err(i18n::t("该机器人有任务正在运行，请先等待结束。").to_string());
        }
        let estimated_input = if group_context.is_empty() {
            prompt.clone()
        } else {
            format!("{group_context}\n\n---\n\n{prompt}")
        };
        let budget = self.estimate_run_budget(bot_index, &estimated_input, &memory_refs);
        budget::check_manual_budget(&self.global, budget)?;
        let task_id = match task_id {
            Some(id) if self.tasks.tasks.iter().any(|task| task.id == id) => id,
            _ => {
                let bot = &self.bots[bot_index];
                tasks::enqueue(
                    &mut self.tasks,
                    tasks::NewTask {
                        bot_id: bot.id.clone(),
                        bot_name: bot.name.clone(),
                        prompt: prompt.clone(),
                        speaker: speaker.clone(),
                        source: tasks::TaskSource::Manual,
                        chain_used: chain_used.clone(),
                        max_retries: tasks::MAX_RETRIES,
                    },
                )
                .id
            }
        };
        self.persist_tasks();
        // Apply 设置's global defaults to this run's clone only: an empty cwd
        // follows the default project directory and global env vars are merged
        // under the bot's own env (bot value wins). Stored bots are untouched.
        let mut bot = self.effective_bot(&self.bots[bot_index])?;
        let remote_host = if bot.is_remote() {
            Some(bot.ssh_host.trim().to_string())
        } else {
            None
        };
        if let Some((index, path)) = &self.workspace_override
            && *index == bot_index
            && remote_host.is_none()
        {
            bot.cwd = path.to_string_lossy().into_owned();
        }
        // Each bot binds its own role, system prompt and Skill selection.
        // Skills stay in memory here (not persisted into bots.json) beyond the
        // ids bound in the bot's settings.
        let selected_skills = self.selected_chat_skill_ids(bot_index);
        // Snapshot the original per-bot settings for the 思维沉淀 record before
        // the persona / Skill text is merged into the system prompt below.
        let memory_bot = bot.clone();
        let persona = config::compose_persona_prompt(&bot.role, &bot.system_prompt);
        let skill_block = if self.global.lean_context {
            budget::skill_manifest_block(&self.skills, &selected_skills)
        } else {
            skills::instruction_block_for(&self.skills, &selected_skills)
        };
        // Memory files the user checked in the composer are read up front so
        // unreadable or oversized selections fail before anything is spawned.
        let memory_block = if memory_refs.is_empty() {
            String::new()
        } else {
            let root = memory::memory_dir()?;
            if self.global.lean_context {
                memory::build_chat_memory_excerpt_block(
                    &root,
                    &memory_refs,
                    budget::MEMORY_EXCERPT_CHARS,
                )?
            } else {
                memory::build_chat_memory_block(&root, &memory_refs)?
            }
        };
        let mut run_prompt = prompt.clone();
        if bot.provider.supports_system_prompt() {
            let mut system = persona;
            if let Some(block) = skill_block {
                if system.is_empty() {
                    system = block;
                } else {
                    system = format!("{system}\n\n{block}");
                }
            }
            bot.system_prompt = system;
        } else {
            let mut prefix = persona;
            if let Some(block) = skill_block {
                if !prefix.is_empty() {
                    prefix.push_str("\n\n");
                }
                prefix.push_str(&block);
            }
            if !prefix.is_empty() {
                // CLIs without a system-prompt flag get role/prompt/Skills
                // prepended to the task text.
                run_prompt = format!("{prefix}\n\n---\n\n{prompt}");
            }
        }
        if !memory_block.is_empty() {
            // Selected 思维沉淀 files are prepended for every CLI so the bot
            // sees them as reference context regardless of system-prompt support.
            run_prompt = format!("{memory_block}\n\n---\n\n{run_prompt}");
        }
        if !group_context.trim().is_empty() {
            // Shared group chat context is prepended for every group member so
            // all bots in the same group see the same recent task context.
            run_prompt = format!("{group_context}\n\n---\n\n{run_prompt}");
        }
        let invocation = runner::build_invocation(&bot)?;
        // Capturing the workspace baseline walks the local working directory,
        // which may be the whole home folder. Do it on a background thread
        // together with spawning the CLI so sending never blocks the UI.
        // Remote (SSH) bots run elsewhere, so local scanning is skipped.
        let workspace_root = match &remote_host {
            Some(_) => PathBuf::from(bot.cwd.trim()),
            None => invocation.cwd.clone(),
        };
        // Snapshot everything the 思维沉淀 record needs while this run starts.
        let (stamp, started_at) = memory::now_stamp();
        let memory_skills: Vec<memory::MemorySkill> = self
            .skills
            .iter()
            .filter(|skill| selected_skills.iter().any(|id| id == &skill.id))
            .map(|skill| memory::MemorySkill {
                name: skill.name.clone(),
                description: skill.description.clone(),
                content: skill.content.clone(),
            })
            .collect();
        let trigger = if speaker == "用户" {
            i18n::t("用户输入").to_string()
        } else if speaker == "定时" {
            i18n::t("定时触发").to_string()
        } else if speaker == "命令行" {
            i18n::t("命令行触发").to_string()
        } else if let Some(source) = speaker.strip_prefix("通知 · ") {
            trf!("通知触发（来自机器人「{}」）", source)
        } else if let Some(source) = speaker.strip_prefix("群任务 · ") {
            trf!("群任务触发（来自「{}」）", source)
        } else {
            trf!("通知触发（{}）", speaker)
        };
        let (command, args, prompt_arg, stdin_prompt) = match &invocation.remote {
            Some(remote) => {
                let mut argv = remote.argv.iter();
                let program = argv
                    .next()
                    .cloned()
                    .unwrap_or_else(|| memory_bot.command.trim().to_string());
                (
                    program,
                    argv.cloned().collect::<Vec<_>>(),
                    remote.prompt_arg,
                    invocation.stdin_prompt,
                )
            }
            None => (
                invocation.program.to_string_lossy().into_owned(),
                invocation.args.clone(),
                invocation.prompt_arg,
                invocation.stdin_prompt,
            ),
        };
        let memory_run = MemoryRun {
            stamp,
            started_at,
            bot: memory_bot,
            command,
            args,
            prompt_arg,
            stdin_prompt,
            effective_task: run_prompt.clone(),
            skills: memory_skills,
            memory_refs,
            trigger,
        };
        let checkpoint_bot_id = self.bots[bot_index].id.clone();
        let checkpoint_bot_name = self.bots[bot_index].name.clone();
        let checkpoint_reason = prompt.clone();
        if let Some(slot) = self.preparing.get_mut(bot_index) {
            *slot = Some(PreparingRun {
                chain_used,
                task_id: task_id.clone(),
                memory: memory_run,
            });
        }
        cx.notify();

        let capture_root = invocation.cwd.clone();
        let skip_capture = remote_host.is_some();
        let task = cx.background_spawn(async move {
            // Capture the pre-task snapshot before spawning the CLI so rollback
            // can restore the exact original file contents.
            let snap = if skip_capture {
                None
            } else {
                checkpoint::capture(
                    &capture_root,
                    &checkpoint_bot_id,
                    &checkpoint_bot_name,
                    &checkpoint_reason,
                )
                .ok()
            };
            let capture = if skip_capture {
                project::Capture {
                    baseline: project::Baseline::default(),
                    tree: Vec::new(),
                    truncated: false,
                    scan_truncated: false,
                    error: None,
                }
            } else {
                project::capture(&capture_root)
            };
            let spawned = runner::spawn_run(&invocation, &run_prompt);
            (snap, capture, spawned)
        });
        cx.spawn(async move |this, cx| {
            let (snap, capture, spawned) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.finish_submit(
                    bot_index,
                    SubmitOutcome {
                        prompt,
                        speaker,
                        root: workspace_root,
                        remote_host,
                        snap,
                        capture,
                        spawned,
                    },
                    cx,
                )
            });
        })
        .detach();
        Ok(())
    }

    /// 后台快照与 CLI 启动就绪后完成提交并创建运行状态。
    /// Completes a submission once the background snapshot and CLI spawn finish.
    fn finish_submit(&mut self, bot_index: usize, outcome: SubmitOutcome, cx: &mut Context<Self>) {
        let SubmitOutcome {
            prompt,
            speaker,
            root,
            remote_host,
            snap,
            capture,
            spawned,
        } = outcome;
        let Some(preparing) = self
            .preparing
            .get_mut(bot_index)
            .and_then(|slot| slot.take())
        else {
            if let Ok((_, control)) = spawned {
                control.kill_now();
            }
            return;
        };
        if bot_index >= self.bots.len() {
            if let Ok((_, control)) = spawned {
                control.kill_now();
            }
            return;
        }
        let (rx, control) = match spawned {
            Ok(pair) => pair,
            Err(err) => {
                tasks::finish_by_id(
                    &mut self.tasks,
                    &preparing.task_id,
                    tasks::TaskStatus::Failed,
                    &err,
                );
                self.persist_tasks();
                if speaker == "用户" {
                    if bot_index == self.selected {
                        self.composer_error = Some(err);
                    } else {
                        // The user switched bots while this submission was
                        // preparing: record the failure in this bot's own
                        // transcript instead of showing it on another bot.
                        self.push_failed_prompt(bot_index, prompt, trf!("任务未能启动：{}", err));
                    }
                } else {
                    self.push_failed_prompt(bot_index, prompt, trf!("通知任务未能启动：{}", err));
                    self.pump_notify_queue(cx);
                }
                cx.notify();
                return;
            }
        };

        let msg_idx = {
            let history = &mut self.histories[bot_index];
            Self::trim_history(history, 2);
            let idx = history.len() + 1;
            history.push(Message::user(prompt.clone()));
            history.push(Message::assistant_running());
            idx
        };
        // Group tasks already recorded the user's message once when it was
        // posted; the claiming bot replies "收到" instead of echoing it.
        if !speaker.starts_with("群任务 · ") {
            self.record_group_chat(bot_index, &speaker, &prompt);
        }
        let checkpoint_id = match snap {
            Some(mut item) => {
                let id = item.id.clone();
                item.changed = Vec::new();
                self.checkpoints.checkpoints.push(item);
                self.persist_checkpoints();
                id
            }
            None => String::new(),
        };
        if let Some(task) = self
            .tasks
            .tasks
            .iter_mut()
            .find(|task| task.id == preparing.task_id)
        {
            task.checkpoint_id = checkpoint_id.clone();
        }
        tasks::start_by_id(&mut self.tasks, &preparing.task_id);
        self.persist_tasks();
        if let Some(slot) = self.active.get_mut(bot_index) {
            *slot = Some(ActiveRun {
                msg_idx,
                control,
                started: Instant::now(),
                chain_used: preparing.chain_used,
                task_id: preparing.task_id.clone(),
                checkpoint_id,
                usage: None,
                usage_prompt: preparing.memory.effective_task.clone(),
                memory: preparing.memory,
            });
        }
        // A notification-triggered run for a bot the user is not viewing must
        // not hijack the project pane of the currently selected bot.
        let follow_workspace = bot_index == self.selected;
        if follow_workspace {
            let is_remote = remote_host.is_some();
            let same_place = self.workspace.bot == bot_index
                && self.workspace.root == root
                && self.workspace.remote == remote_host;
            let collapsed = if same_place {
                std::mem::take(&mut self.workspace.collapsed)
            } else {
                HashSet::new()
            };
            self.workspace_generation = self.workspace_generation.wrapping_add(1);
            self.workspace_inflight = None;
            self.workspace_refresh_pending = false;
            self.workspace = WorkspaceState {
                bot: bot_index,
                root,
                remote: remote_host,
                tree: capture.tree,
                tree_view: Vec::new(),
                tree_truncated: capture.truncated,
                scan_truncated: capture.scan_truncated,
                scan_error: capture.error,
                baseline: if is_remote {
                    None
                } else {
                    Some(Arc::new(capture.baseline))
                },
                collapsed,
                ..Default::default()
            };
            self.rebuild_tree_view();
            self.tree_scroll = UniformListScrollHandle::new();
            self.diff_scroll = UniformListScrollHandle::new();
            self.content_x_scroll = ScrollHandle::new();
            if !is_remote {
                self.start_workspace_watch(bot_index, cx);
            }
        }
        let bot_id = self.bots[bot_index].id.clone();
        // Only this bot's own dialog / thinking view scrolls with its run; a
        // background run never moves the dialog the user is currently viewing.
        self.scroll_transcript_for(bot_index);
        self.scroll_thinking_for(bot_index);
        if follow_workspace {
            self.thinking_copied = None;
        }
        self.thinking
            .entry(bot_id)
            .or_insert_with(ThinkState::new)
            .start_run();
        self.persist_histories();
        cx.notify();

        cx.spawn(async move |this, cx| {
            // Coalesce queued stream events into one UI update / notify per
            // batch: high-frequency CLI output otherwise rebuilds the whole
            // view tree for every 8 KB chunk.
            let mut batch = Vec::with_capacity(32);
            'events: loop {
                let first = match rx.recv().await {
                    Ok(event) => event,
                    Err(_) => break,
                };
                batch.push(first);
                let mut finished = matches!(batch[0], RunEvent::Finished { .. });
                while !finished && batch.len() < 64 {
                    match rx.try_recv() {
                        Ok(event) => {
                            finished = matches!(event, RunEvent::Finished { .. });
                            batch.push(event);
                        }
                        Err(_) => break,
                    }
                }
                let ok = this
                    .update(cx, |this, cx| {
                        for event in batch.drain(..) {
                            this.handle_run_event(bot_index, msg_idx, event, cx);
                        }
                        this.scroll_thinking_for(bot_index);
                        this.scroll_transcript_for(bot_index);
                        cx.notify();
                    })
                    .is_ok();
                if finished || !ok {
                    break 'events;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.finish_missing_active(bot_index, msg_idx, cx)
            });
        })
        .detach();
    }

    /// 裁剪消息历史到大小预算内，保留最近的若干条。
    /// Trims a history vector down to the size budget, keeping the newest messages.
    fn trim_history(history: &mut Vec<Message>, reserve: usize) {
        while history.len() + reserve > HISTORY_MAX_MESSAGES {
            history.remove(0);
        }
        let budget = HISTORY_MAX_BYTES.saturating_sub(256 * 1024);
        let mut total: usize = history.iter().map(Message::bytes).sum();
        while total > budget && history.len() > 1 {
            let removed = history.remove(0);
            total = total.saturating_sub(removed.bytes());
        }
    }

    /// 处理一条运行事件（文本、思考、工具、完成等）。
    /// Handles one run event (text, thinking, activity, finished) for a bot.
    fn handle_run_event(
        &mut self,
        bot_index: usize,
        msg_idx: usize,
        event: RunEvent,
        cx: &mut Context<Self>,
    ) {
        let elapsed = self
            .active
            .get(bot_index)
            .and_then(|slot| slot.as_ref())
            .filter(|active| active.msg_idx == msg_idx)
            .map(|active| active.started.elapsed());
        let bot_id = self.bots.get(bot_index).map(|bot| bot.id.clone());
        let mut finished = false;
        let mut failure: Option<String> = None;
        {
            let Some(message) = self
                .histories
                .get_mut(bot_index)
                .and_then(|history| history.get_mut(msg_idx))
            else {
                return;
            };
            match event {
                RunEvent::Stdout(text) => {
                    append_capped(
                        &mut message.content,
                        &text,
                        runner::STDOUT_CAP,
                        &mut message.truncated,
                    );
                    if let Some(think) = bot_id.as_ref().and_then(|id| self.thinking.get_mut(id))
                        && !text.trim().is_empty()
                    {
                        think.close_thought();
                    }
                }
                RunEvent::Thinking(text) => {
                    if let Some(think) = bot_id.as_ref().and_then(|id| self.thinking.get_mut(id)) {
                        think.append_thought(&text);
                    }
                }
                RunEvent::Rollback {
                    text_bytes,
                    thinking_bytes,
                } => {
                    if text_bytes > 0 {
                        rollback_bytes(&mut message.content, text_bytes);
                    }
                    if thinking_bytes > 0
                        && let Some(think) =
                            bot_id.as_ref().and_then(|id| self.thinking.get_mut(id))
                    {
                        think.rollback_thought(thinking_bytes);
                    }
                }
                RunEvent::Phase(phase) => {
                    if let Some(think) = bot_id.as_ref().and_then(|id| self.thinking.get_mut(id)) {
                        think.phase = phase;
                    }
                }
                RunEvent::Activity(activity) => {
                    if let Some(think) = bot_id.as_ref().and_then(|id| self.thinking.get_mut(id)) {
                        think.upsert_activity(activity);
                    }
                }
                RunEvent::Stderr(text) => {
                    append_capped(
                        &mut message.log,
                        &text,
                        runner::STDERR_CAP,
                        &mut message.log_truncated,
                    );
                }
                RunEvent::Usage(sample) => {
                    if let Some(active) = self
                        .active
                        .get_mut(bot_index)
                        .and_then(|slot| slot.as_mut())
                        .filter(|active| active.msg_idx == msg_idx)
                    {
                        active.usage = Some(sample);
                    }
                }
                RunEvent::Finished {
                    code,
                    signal,
                    cancelled,
                    timed_out,
                    stdout_truncated,
                    stderr_truncated,
                } => {
                    finished = true;
                    message.timestamp = Some(tasks::unix_now());
                    if stdout_truncated {
                        message.truncated = true;
                    }
                    if stderr_truncated {
                        message.log_truncated = true;
                    }
                    let duration = format_duration(elapsed.unwrap_or_default());
                    if timed_out {
                        let limit = self
                            .bots
                            .get(bot_index)
                            .map(|bot| bot.timeout_secs)
                            .unwrap_or(0);
                        message.status = RunStatus::Failed;
                        message.detail = trf!("超时（{} 秒）· {}", limit, duration);
                    } else if cancelled {
                        message.status = RunStatus::Cancelled;
                        message.detail = trf!("已停止 · {}", duration);
                    } else if code == Some(0) {
                        message.status = RunStatus::Done;
                        message.detail = trf!("完成 · {}", duration);
                    } else if let Some(code) = code {
                        message.status = RunStatus::Failed;
                        message.detail = trf!("失败 · 退出码 {} · {}", code, duration);
                    } else if let Some(signal) = signal {
                        message.status = RunStatus::Failed;
                        message.detail = trf!("失败 · 被信号 {} 终止 · {}", signal, duration);
                    } else {
                        message.status = RunStatus::Failed;
                        message.detail = trf!("失败 · 未知退出状态 · {}", duration);
                    }
                    if message.status == RunStatus::Failed {
                        let tail = tail_summary(&message.log, 400);
                        failure = Some(if tail.is_empty() {
                            message.detail.clone()
                        } else {
                            tail
                        });
                    }
                }
            }
        }
        if finished {
            let done = self
                .histories
                .get(bot_index)
                .and_then(|history| history.get(msg_idx))
                .map(|message| message.status == RunStatus::Done)
                .unwrap_or(false);
            let chain_used = self
                .active
                .get(bot_index)
                .and_then(|slot| slot.as_ref())
                .filter(|active| active.msg_idx == msg_idx)
                .map(|active| active.chain_used.clone())
                .unwrap_or_default();
            let active_task_id = self
                .active
                .get(bot_index)
                .and_then(|slot| slot.as_ref())
                .filter(|active| active.msg_idx == msg_idx)
                .map(|active| active.task_id.clone())
                .unwrap_or_default();
            let active_checkpoint_id = self
                .active
                .get(bot_index)
                .and_then(|slot| slot.as_ref())
                .filter(|active| active.msg_idx == msg_idx)
                .map(|active| active.checkpoint_id.clone())
                .unwrap_or_default();
            let active_memory = self
                .active
                .get(bot_index)
                .and_then(|slot| slot.as_ref())
                .filter(|active| active.msg_idx == msg_idx)
                .map(|active| active.memory.clone());
            if let Some(think) = bot_id.as_ref().and_then(|id| self.thinking.get_mut(id)) {
                think.finish(elapsed.unwrap_or_default());
                if let Some(reason) = failure.clone()
                    && !think.current_run_has_detail()
                {
                    think.push_run_error(reason);
                }
            }
            // 记录本次 CLI 的 token 消耗：优先真实 usage，缺失时按任务文本与答复估算。
            // Record this run's token usage: prefer real usage, fall back to text estimates.
            if let Some(active) = self
                .active
                .get(bot_index)
                .and_then(|slot| slot.as_ref())
                .filter(|active| active.msg_idx == msg_idx)
            {
                let answer = self
                    .histories
                    .get(bot_index)
                    .and_then(|history| history.get(msg_idx))
                    .map(|message| message.content.as_str())
                    .unwrap_or("");
                let sample = active
                    .usage
                    .unwrap_or_else(|| usage::UsageSample::estimate(&active.usage_prompt, answer));
                let baseline = usage::estimate_tokens(&active.usage_prompt);
                if let Some(bot) = self.bots.get(bot_index) {
                    if !sample.estimated && sample.input_tokens > 0 {
                        self.usage.record_calibration(baseline, sample.input_tokens);
                    }
                    self.usage.record(
                        &usage::today_key(),
                        &bot.id,
                        &bot.name,
                        bot.provider.label(),
                        sample,
                    );
                    self.persist_usage();
                    if self.usage_popover.is_some() {
                        self.refresh_usage_cells();
                    }
                }
            }
            if let Some(slot) = self.active.get_mut(bot_index)
                && slot
                    .as_ref()
                    .is_some_and(|active| active.msg_idx == msg_idx)
            {
                *slot = None;
            }
            if let Some(speaker) = self.bots.get(bot_index).map(|bot| bot.name.clone()) {
                let answer = self
                    .histories
                    .get(bot_index)
                    .and_then(|history| history.get(msg_idx))
                    .map(|message| {
                        if message.content.trim().is_empty() {
                            format!("[{}]", message.detail)
                        } else {
                            message.content.clone()
                        }
                    })
                    .unwrap_or_default();
                let is_group_task = !active_task_id.is_empty()
                    && self.group_tasks.tasks.iter().any(|job| {
                        job.status == group_task::GroupTaskStatus::Claimed
                            && job.linked_task_id == active_task_id
                    });
                if is_group_task {
                    if done || failure.is_some() {
                        let detail = if done {
                            self.histories
                                .get(bot_index)
                                .and_then(|history| history.get(msg_idx))
                                .map(|m| m.content.clone())
                                .unwrap_or_default()
                        } else {
                            failure.clone().unwrap_or_default()
                        };
                        self.finish_group_task_reply(&active_task_id, done, &detail);
                    } else if let Some(job) = self.group_tasks.tasks.iter_mut().find(|job| {
                        job.status == group_task::GroupTaskStatus::Claimed
                            && job.linked_task_id == active_task_id
                    }) {
                        job.status = group_task::GroupTaskStatus::Cancelled;
                        job.finished_at = Some(tasks::unix_now());
                        self.persist_group_tasks();
                    }
                } else {
                    self.record_group_chat(bot_index, &speaker, &answer);
                }
            }
            // 思维沉淀：每轮任务结束（完成 / 失败 / 取消）都写入一份完整的工程上下文。
            let memory_written =
                self.write_memory_record(bot_index, msg_idx, active_memory, elapsed);
            if memory_written.is_some()
                && self.view == View::Studio
                && self.studio_tab == StudioTab::Memory
            {
                self.reload_memory(cx);
            }
            // 群聊思维沉淀：群任务每轮结束后追加该轮完整记忆，只增不减、不记录聊天信息。
            if let Some(markdown) = memory_written
                && !active_task_id.is_empty()
            {
                self.append_group_memory(&active_task_id, &markdown);
            }
            if !active_checkpoint_id.is_empty()
                && let Some(item) = self
                    .checkpoints
                    .checkpoints
                    .iter_mut()
                    .find(|item| item.id == active_checkpoint_id)
            {
                let had_changes = !item.changed.is_empty();
                let changed = checkpoint::refresh_changes(item);
                if changed > 0 || had_changes {
                    self.persist_checkpoints();
                }
            }
            if !active_task_id.is_empty() {
                let (status, error) = if done {
                    (tasks::TaskStatus::Done, String::new())
                } else {
                    (
                        tasks::TaskStatus::Failed,
                        failure
                            .clone()
                            .unwrap_or_else(|| i18n::t("运行失败").to_string()),
                    )
                };
                if tasks::finish_by_id(&mut self.tasks, &active_task_id, status, &error) {
                    self.persist_tasks();
                }
            }
            if done {
                // Successful completion fans out to every enabled outgoing
                // notification rule that has not fired yet in this chain.
                self.enqueue_notify_for(bot_index, msg_idx, chain_used, cx);
            }
            self.persist_histories();
            self.persist_thinking();
            self.pump_persisted_tasks(cx);
            // One last refresh so the pane settles on the final workspace state.
            if self.workspace.bot == bot_index && self.workspace.remote.is_none() {
                let _ = self.spawn_workspace_refresh(bot_index, cx);
            }
            self.pump_notify_queue(cx);
            self.pump_group_tasks(cx);
        }
        // Scrolling and `cx.notify()` are performed once per event batch by
        // the caller, so only this bot's own handles move and no other bot's
        // view is disturbed.
    }

    /// 输出通道意外关闭时清理该次运行。
    /// Cleans up a run whose event channel closed unexpectedly.
    fn finish_missing_active(&mut self, bot_index: usize, msg_idx: usize, cx: &mut Context<Self>) {
        let is_current = self
            .active
            .get(bot_index)
            .and_then(|slot| slot.as_ref())
            .is_some_and(|active| active.msg_idx == msg_idx);
        if !is_current {
            return;
        }
        let elapsed = self
            .active
            .get(bot_index)
            .and_then(|slot| slot.as_ref())
            .map(|active| active.started.elapsed())
            .unwrap_or_default();
        let active_memory = self
            .active
            .get(bot_index)
            .and_then(|slot| slot.as_ref())
            .map(|active| active.memory.clone());
        let active_task_id = self
            .active
            .get(bot_index)
            .and_then(|slot| slot.as_ref())
            .map(|active| active.task_id.clone())
            .unwrap_or_default();
        if let Some(slot) = self.active.get_mut(bot_index) {
            *slot = None;
        }
        if let Some(message) = self
            .histories
            .get_mut(bot_index)
            .and_then(|history| history.get_mut(msg_idx))
            && matches!(message.status, RunStatus::Running | RunStatus::Stopping)
        {
            message.status = RunStatus::Failed;
            message.detail = i18n::t("失败 · 输出通道意外关闭").to_string();
            message.timestamp = Some(tasks::unix_now());
        }
        if !active_task_id.is_empty() {
            tasks::finish_by_id(
                &mut self.tasks,
                &active_task_id,
                tasks::TaskStatus::Failed,
                "输出通道意外关闭",
            );
            self.persist_tasks();
        }
        let bot_id = self.bots.get(bot_index).map(|bot| bot.id.clone());
        if let Some(think) = bot_id.as_ref().and_then(|id| self.thinking.get_mut(id))
            && think.running
        {
            think.finish(elapsed);
            think.phase = i18n::t("输出通道意外关闭").to_string();
        }
        if let Some(speaker) = self.bots.get(bot_index).map(|bot| bot.name.clone()) {
            let answer = self
                .histories
                .get(bot_index)
                .and_then(|history| history.get(msg_idx))
                .map(|message| {
                    if message.content.trim().is_empty() {
                        i18n::t("[输出通道意外关闭]").to_string()
                    } else {
                        message.content.clone()
                    }
                })
                .unwrap_or_default();
            let is_group_task = !active_task_id.is_empty()
                && self.group_tasks.tasks.iter().any(|job| {
                    job.status == group_task::GroupTaskStatus::Claimed
                        && job.linked_task_id == active_task_id
                });
            if is_group_task {
                self.finish_group_task_reply(&active_task_id, false, &answer);
            } else {
                self.record_group_chat(bot_index, &speaker, &answer);
            }
        }
        // 输出通道意外关闭同样落一份记忆，方便事后回看这一轮发生了什么。
        let memory_written =
            self.write_memory_record(bot_index, msg_idx, active_memory, Some(elapsed));
        if memory_written.is_some()
            && self.view == View::Studio
            && self.studio_tab == StudioTab::Memory
        {
            self.reload_memory(cx);
        }
        if let Some(markdown) = memory_written
            && !active_task_id.is_empty()
        {
            self.append_group_memory(&active_task_id, &markdown);
        }
        self.persist_histories();
        self.persist_thinking();
        if self.workspace.bot == bot_index && self.workspace.remote.is_none() {
            let _ = self.spawn_workspace_refresh(bot_index, cx);
        }
        self.scroll_thinking_for(bot_index);
        self.scroll_transcript_for(bot_index);
        self.pump_persisted_tasks(cx);
        self.pump_notify_queue(cx);
        self.pump_group_tasks(cx);
        cx.notify();
    }

    /// 把本轮完整上下文写入思维沉淀，成功时返回完整记忆 Markdown 供群聊思维沉淀追加。
    /// Writes this run's complete context into the Memory Warehouse and returns its Markdown on success.
    fn write_memory_record(
        &mut self,
        bot_index: usize,
        msg_idx: usize,
        pending: Option<MemoryRun>,
        elapsed: Option<Duration>,
    ) -> Option<String> {
        let pending = pending?;
        let message = self
            .histories
            .get(bot_index)
            .and_then(|history| history.get(msg_idx))?;
        let status = match message.status {
            RunStatus::Done => i18n::t("完成"),
            RunStatus::Failed => i18n::t("失败"),
            RunStatus::Cancelled => i18n::t("已取消"),
            RunStatus::Running | RunStatus::Stopping => i18n::t("未完成"),
        };
        let detail = message.detail.clone();
        let result = if message.content.trim().is_empty() {
            format!("[{}]", message.detail)
        } else {
            message.content.clone()
        };
        let stderr_tail = if message.status == RunStatus::Failed {
            tail_summary(&message.log, 4000)
        } else {
            String::new()
        };
        let user_input = msg_idx
            .checked_sub(1)
            .and_then(|index| self.histories.get(bot_index)?.get(index))
            .map(|message| message.content.clone())
            .unwrap_or_default();
        let steps: Vec<memory::MemoryStep> = self
            .thinking
            .get(&pending.bot.id)
            .map(|think| {
                // Only the entries of this run: everything after the last Run divider.
                let start = think
                    .entries
                    .iter()
                    .rposition(|entry| entry.kind == ThinkKind::Run)
                    .map(|index| index + 1)
                    .unwrap_or(0);
                think.entries[start..]
                    .iter()
                    .map(|entry| memory::MemoryStep {
                        kind: match entry.kind {
                            ThinkKind::Thought => i18n::t("思考"),
                            ThinkKind::Tool => i18n::t("工具"),
                            ThinkKind::Notice => i18n::t("提示"),
                            ThinkKind::Error => i18n::t("错误"),
                            ThinkKind::Run => i18n::t("运行"),
                        }
                        .to_string(),
                        title: entry.title.clone(),
                        text: entry.text.clone(),
                        status: match entry.status {
                            Some(ActivityStatus::Running) => i18n::t("运行中"),
                            Some(ActivityStatus::Done) => i18n::t("完成"),
                            Some(ActivityStatus::Failed) => i18n::t("失败"),
                            None => "",
                        }
                        .to_string(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let is_remote = pending.bot.is_remote();
        let (changes, changes_note) =
            if !is_remote && self.workspace.bot == bot_index && self.workspace.baseline.is_some() {
                (
                    self.workspace
                        .changes
                        .iter()
                        .map(|change| memory::MemoryChange {
                            badge: change.kind.badge().to_string(),
                            path: change.path.clone(),
                            adds: change.adds,
                            dels: change.dels,
                        })
                        .collect(),
                    String::new(),
                )
            } else if is_remote {
                (
                    Vec::new(),
                    i18n::t("远程（SSH）任务不扫描本机工作区，未记录改动文件。").to_string(),
                )
            } else {
                (
                    Vec::new(),
                    i18n::t("没有可用的项目改动快照（后台运行或项目基线尚未刷新时会出现此情况）。")
                        .to_string(),
                )
            };
        let record = memory::MemoryRecord {
            bot_name: pending.bot.name.clone(),
            provider: pending.bot.provider.label().to_string(),
            model: pending.bot.model.clone(),
            thinking: pending.bot.thinking.clone(),
            role: pending.bot.role.clone(),
            system_prompt: pending.bot.system_prompt.clone(),
            workspace: pending.bot.cwd.clone(),
            remote: pending.bot.ssh_host.clone(),
            command: pending.command,
            args: pending.args,
            prompt_arg: pending.prompt_arg,
            stdin_prompt: pending.stdin_prompt,
            trigger: pending.trigger,
            status: status.to_string(),
            detail,
            duration: format_duration(elapsed.unwrap_or_default()),
            started_at: pending.started_at,
            user_input,
            effective_task: pending.effective_task,
            memory_refs: pending.memory_refs,
            skills: pending.skills,
            permission_mode: pending.bot.permission_mode.clone(),
            approval_policy: pending.bot.approval_policy.clone(),
            tools_preset: pending.bot.tools_preset.clone(),
            tools_allow: pending.bot.tools_allow.clone(),
            tools_deny: pending.bot.tools_deny.clone(),
            max_turns: pending.bot.max_turns.clone(),
            extra_args: pending.bot.extra_args.clone(),
            result,
            stderr_tail,
            steps,
            changes,
            changes_note,
        };
        let markdown = memory::render_markdown(&record);
        match memory::memory_dir()
            .and_then(|root| memory::write_record(&root, &record, &pending.stamp))
        {
            Ok(_) => Some(markdown),
            Err(err) => {
                append_warning(&mut self.config_warning, trf!("写入思维沉淀失败：{}", err));
                None
            }
        }
    }

    /// 把本轮完整记忆追加到对应群聊思维沉淀文件（只增不减、不记录聊天信息）。
    /// Appends this run's complete memory to its group memory file (append-only, no chat lines).
    fn append_group_memory(&mut self, linked_task_id: &str, markdown: &str) {
        let Some(job) = self
            .group_tasks
            .tasks
            .iter()
            .find(|job| job.linked_task_id == linked_task_id)
            .cloned()
        else {
            return;
        };
        let status = match job.status {
            group_task::GroupTaskStatus::Done => "完成",
            group_task::GroupTaskStatus::Failed => "失败",
            _ => "已取消",
        };
        self.record_group_memory_in(
            &job.group_name,
            group_context::ContextEntry::memory(
                tasks::unix_now(),
                &job.claimed_bot_name,
                status,
                markdown,
            ),
        );
        // 本轮群聊通话结束：该接单机器人在本群的累计轮数加一，供周期读取计数。
        if !job.claimed_bot_id.is_empty() {
            self.memory_reads
                .note_round(&job.group_id, &job.claimed_bot_id);
            self.persist_memory_reads();
        }
    }

    /// 请求取消当前正在进行的运行。
    /// Requests cancellation of the active run.
    fn stop_run(&mut self, cx: &mut Context<Self>) {
        self.user_action("停止当前运行");
        let bot_index = self.selected;
        let Some((msg_idx, control)) = self
            .active
            .get(bot_index)
            .and_then(|slot| slot.as_ref())
            .map(|active| (active.msg_idx, active.control.clone()))
        else {
            return;
        };
        control.stop();
        if let Some(message) = self
            .histories
            .get_mut(bot_index)
            .and_then(|history| history.get_mut(msg_idx))
            && message.status == RunStatus::Running
        {
            message.status = RunStatus::Stopping;
            message.detail = i18n::t("正在停止…").to_string();
        }
        cx.notify();
    }

    /// 切换到上一个机器人（上方向键）。
    /// Cycles to the previous bot (Up arrow shortcut).
    fn select_prev_bot(&mut self, _: &SelectPrevBot, window: &mut Window, cx: &mut Context<Self>) {
        self.step_bot(-1, window, cx);
    }

    /// 切换到下一个机器人（下方向键）。
    /// Cycles to the next bot (Down arrow shortcut).
    fn select_next_bot(&mut self, _: &SelectNextBot, window: &mut Window, cx: &mut Context<Self>) {
        self.step_bot(1, window, cx);
    }

    /// 快捷键：导出当前机器人对话（Cmd+Shift+E）。
    /// Shortcut: export the current bot's conversation (Cmd+Shift+E).
    fn export_chat_action(&mut self, _: &ExportChat, _window: &mut Window, cx: &mut Context<Self>) {
        self.export_current_chat(cx);
    }

    /// 快捷键：打开全局设置（Cmd+,）。
    /// Shortcut: open global settings (Cmd+,).
    fn open_settings_action(
        &mut self,
        _: &OpenSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.enter_global_settings(window, cx);
    }

    /// 快捷键：打开全局搜索（Cmd+K）。
    /// Shortcut: open global search (Cmd+K).
    fn toggle_search_action(
        &mut self,
        _: &ToggleSearch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_search_popover(window, cx);
    }

    /// 按偏移切换选中的机器人并同步界面。
    /// Selects another bot by offset and syncs the UI.
    fn step_bot(&mut self, delta: i32, window: &mut Window, cx: &mut Context<Self>) {
        if self.view != View::Chat || self.bots.len() < 2 {
            return;
        }
        let len = self.bots.len() as i32;
        let next = (self.selected as i32 + delta).rem_euclid(len) as usize;
        if next != self.selected {
            self.select_bot(next, window, cx);
        }
    }

    /// 选中指定机器人（切换工作区、草稿与视图）。
    /// Selects the bot at index, switching workspace, drafts and views.
    fn select_bot(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.user_action(format!(
            "切换到机器人「{}」",
            self.bots
                .get(index)
                .map(|bot| bot.name.as_str())
                .unwrap_or("未知")
        ));
        if index >= self.bots.len() {
            return;
        }
        if self.selected != index || self.view != View::Chat {
            let changed = self.selected != index;
            let switched = changed || self.workspace.bot != index || self.bots.is_empty();
            if changed {
                // Keep the draft typed for the bot being left, then show the
                // newly selected bot's own draft in the composer.
                self.save_composer_draft(cx);
                self.workspace_create_open = false;
                self.workspace_create_error = None;
            }
            self.selected = index;
            self.view = View::Chat;
            self.banner_copied = false;
            self.composer_error = None;
            self.composer_notice = None;
            if self
                .bots
                .get(index)
                .is_some_and(|bot| self.memory_open_for(&bot.id))
            {
                self.refresh_chat_memory_tree();
            }
            // `clear_choice` belongs to its bot and stays pending there; the
            // card is only rendered while that bot is selected.
            self.settings_status.clear();
            self.settings_error = false;
            self.global_status.clear();
            self.global_error = false;
            self.delete_armed = None;
            self.thinking_copied = None;
            self.user_copied = None;
            self.assistant_copied = None;
            self.assistant_log_copied = None;
            if changed {
                self.load_composer_draft(window, cx);
            }
            if switched {
                self.reset_workspace_for_selected(cx);
            }
            // Each bot keeps its own transcript / thinking scroll handles, so
            // switching restores that bot's own position instead of forcing a
            // shared offset on every dialog.
            cx.notify();
        }
        let handle = self.prompt_input.read(cx).focus_handle();
        defer_focus(handle, window, cx);
    }

    /// 不生成 Skill 直接清空对话的收尾。
    /// Finishes clearing a bot's conversation without generating a skill.
    fn finish_clear_without_skill(&mut self, bot_index: usize, cx: &mut Context<Self>) {
        if let Some(history) = self.histories.get_mut(bot_index) {
            history.clear();
        }
        self.reset_chat_skills(bot_index);
        self.user_copied = None;
        self.assistant_copied = None;
        self.assistant_log_copied = None;
        if let Some(bot) = self.bots.get(bot_index)
            && let Some(handle) = self.transcript_scrolls.get(&bot.id)
        {
            handle.set_offset(point(px(0.0), px(0.0)));
        }
        self.composer_error = None;
        self.persist_histories();
        let _ = cx;
    }

    /// 构建干净的只读一次性调用，仅用于 Skill 精炼。
    /// Builds a clean, read-only, one-shot invocation used only for skill distillation.
    fn build_distill_invocation(&self, bot: &BotConfig) -> Result<runner::Invocation, String> {
        let base = self.internal_bot_for(bot);
        let mut temp = self.effective_bot(&base)?;
        temp.system_prompt.clear();
        temp.role.clear();
        temp.skill_ids = None;
        temp.approve_project = false;
        match temp.provider {
            Provider::Pi | Provider::Qoder | Provider::Claude | Provider::WorkBuddy => {
                temp.tools_preset = "no_tools".to_string();
                temp.tools_allow.clear();
                temp.tools_deny.clear();
            }
            Provider::Dsh => {
                temp.permission_mode = "read-only".to_string();
                temp.approval_policy = "never".to_string();
            }
            Provider::Codex => temp.permission_mode = "read-only".to_string(),
            Provider::Gemini | Provider::Qwen => temp.permission_mode = "plan".to_string(),
            Provider::Cursor => temp.permission_mode = "ask".to_string(),
            _ => {}
        }
        runner::build_invocation_plain(&temp)
    }

    /// 点击清空对话：先询问是否精炼 Skill。
    /// Header button Clear conversation · Generate Skill: asks first whether to distill a Skill.
    fn request_clear_history(&mut self, cx: &mut Context<Self>) {
        self.user_action("点击清空对话");
        if self.bots.is_empty() || self.bot_busy(self.selected) {
            return;
        }
        let bot_index = self.selected;
        if self.histories[bot_index].is_empty() {
            return;
        }
        self.composer_error = None;
        self.composer_notice = None;
        self.banner_copied = false;
        self.clear_choice = Some(bot_index);
        cx.notify();
    }

    /// 不生成 Skill 直接清空对话。
    /// Clears the conversation without creating a skill (Do not generate, clear directly).
    fn clear_without_skill(&mut self, cx: &mut Context<Self>) {
        self.user_action("清空对话（不生成 Skill）");
        if self.bots.is_empty() {
            return;
        }
        let Some(bot_index) = self.clear_choice.take() else {
            return;
        };
        if bot_index != self.selected
            || self.bot_busy(bot_index)
            || self.histories[bot_index].is_empty()
        {
            return;
        }
        self.banner_copied = false;
        self.finish_clear_without_skill(bot_index, cx);
        self.composer_notice = Some(i18n::t("已直接清空对话，未生成 Skill。").to_string());
        cx.notify();
    }

    /// 收起清空对话选择卡。
    /// Hides the clear-conversation choice card.
    fn cancel_clear_choice(&mut self, cx: &mut Context<Self>) {
        self.user_action("取消清空对话");
        if self.clear_choice.take().is_some() {
            cx.notify();
        }
    }

    /// 精炼 Skill 并清空对话（CLI 失败时回退本地精炼）。
    /// Generate Skill and clear: distills the conversation into a compact skill then clears it, falling back to local distillation when the CLI fails.
    fn confirm_distill(&mut self, cx: &mut Context<Self>) {
        self.user_action("生成 Skill 并清空对话");
        if self.bots.is_empty() {
            return;
        }
        let Some(bot_index) = self.clear_choice.take() else {
            return;
        };
        if bot_index != self.selected
            || self.bot_busy(bot_index)
            || self.histories[bot_index].is_empty()
        {
            return;
        }
        let messages = transcript_messages(&self.histories[bot_index]);
        let bot = self.bots[bot_index].clone();
        self.composer_error = None;
        self.composer_notice = None;
        self.banner_copied = false;
        if messages.is_empty() {
            self.finish_clear_without_skill(bot_index, cx);
            self.composer_notice =
                Some(i18n::t("对话中没有可精炼的文本内容，已直接清空对话。").to_string());
            cx.notify();
            return;
        }
        let prompt = skills::build_distill_prompt_budgeted(&bot.name, bot.provider, &messages);
        let started = self
            .build_distill_invocation(&bot)
            .and_then(|invocation| runner::spawn_run(&invocation, &prompt));
        match started {
            Ok((rx, control)) => {
                if let Some(slot) = self.distill.get_mut(bot_index) {
                    *slot = Some(DistillJob { control });
                }
                cx.notify();
                let executor = self.internal_bot_for(&bot);
                let usage_prompt = prompt.clone();
                cx.spawn(async move |this, cx| {
                    let mut stdout = String::new();
                    let mut stdout_truncated = false;
                    let mut outcome: Option<(Option<i32>, bool)> = None;
                    let mut usage_sample = None;
                    while let Ok(event) = rx.recv().await {
                        match event {
                            RunEvent::Stdout(text) => append_capped(
                                &mut stdout,
                                &text,
                                runner::STDOUT_CAP,
                                &mut stdout_truncated,
                            ),
                            RunEvent::Stderr(_) => {}
                            RunEvent::Usage(sample) => usage_sample = Some(sample),
                            RunEvent::Thinking(_)
                            | RunEvent::Rollback { .. }
                            | RunEvent::Phase(_)
                            | RunEvent::Activity(_) => {}
                            RunEvent::Finished {
                                code, cancelled, ..
                            } => {
                                outcome = Some((code, cancelled));
                                break;
                            }
                        }
                    }
                    let _ = stdout_truncated;
                    let _ = this.update(cx, |this, cx| {
                        this.record_internal_usage(&executor, usage_sample, &usage_prompt, &stdout);
                        this.finish_distill(
                            bot_index,
                            bot,
                            messages,
                            CliOutcome { stdout, outcome },
                            cx,
                        )
                    });
                })
                .detach();
            }
            Err(_) => {
                // CLI unavailable or not runnable: distill locally right away.
                let draft = skills::local_distill(&bot.name, bot.provider, &messages);
                self.finalize_skill(
                    bot_index,
                    &bot,
                    &messages,
                    SkillRefine {
                        draft,
                        refined_by: "local",
                        suffix: i18n::t("（本地精炼：CLI 不可用）"),
                    },
                    cx,
                );
            }
        }
    }

    /// 精炼结束回调：解析输出并在必要时降级本地精炼。
    /// Finishes distillation: parses CLI output or falls back to local distillation.
    fn finish_distill(
        &mut self,
        bot_index: usize,
        bot: BotConfig,
        messages: Vec<skills::TranscriptMessage>,
        cli: CliOutcome,
        cx: &mut Context<Self>,
    ) {
        let CliOutcome { stdout, outcome } = cli;
        if let Some(slot) = self.distill.get_mut(bot_index) {
            *slot = None;
        }
        match outcome {
            Some((_, true)) => {
                if bot_index == self.selected {
                    self.composer_notice =
                        Some(i18n::t("已取消生成 Skill，对话已保留。").to_string());
                }
                cx.notify();
            }
            Some((Some(0), false)) => {
                if let Some(draft) = skills::parse_skill_draft(&stdout) {
                    self.finalize_skill(
                        bot_index,
                        &bot,
                        &messages,
                        SkillRefine {
                            draft,
                            refined_by: "cli",
                            suffix: "",
                        },
                        cx,
                    );
                } else {
                    let draft = skills::local_distill(&bot.name, bot.provider, &messages);
                    self.finalize_skill(
                        bot_index,
                        &bot,
                        &messages,
                        SkillRefine {
                            draft,
                            refined_by: "local",
                            suffix: i18n::t("（本地精炼：CLI 输出无法解析）"),
                        },
                        cx,
                    );
                }
            }
            _ => {
                let draft = skills::local_distill(&bot.name, bot.provider, &messages);
                self.finalize_skill(
                    bot_index,
                    &bot,
                    &messages,
                    SkillRefine {
                        draft,
                        refined_by: "local",
                        suffix: i18n::t("（本地精炼：CLI 精炼失败）"),
                    },
                    cx,
                );
            }
        }
    }

    /// 生成并保存精炼出的 Skill，然后清空对话。
    /// Creates and persists the distilled skill, then clears the conversation.
    fn finalize_skill(
        &mut self,
        bot_index: usize,
        bot: &BotConfig,
        messages: &[skills::TranscriptMessage],
        refine: SkillRefine<'_>,
        cx: &mut Context<Self>,
    ) {
        let SkillRefine {
            draft,
            refined_by,
            suffix,
        } = refine;
        let skill = skills::make_skill(&bot.name, bot.provider, messages, draft, refined_by);
        let skill_name = skill.name.clone();
        self.skills.push(skill);
        self.skill_delete_armed = None;
        self.persist_skills(Some(trf!("已保存 Skill「{}」到 skills.json。", skill_name)));
        if let Some(history) = self.histories.get_mut(bot_index) {
            history.clear();
        }
        self.reset_chat_skills(bot_index);
        if let Some(handle) = self.transcript_scrolls.get(&bot.id) {
            handle.set_offset(point(px(0.0), px(0.0)));
        }
        self.user_copied = None;
        self.assistant_copied = None;
        self.assistant_log_copied = None;
        // Completion notices belong to the bot whose conversation was distilled;
        // never show them in another bot's composer after a switch.
        if self.selected == bot_index {
            self.composer_error = None;
            self.composer_notice = Some(trf!(
                "已将「{}」的 {} 条对话消息精炼为 Skill「{}」{}，可在左侧“凝练精华”页管理。",
                bot.name,
                messages.len(),
                skill_name,
                suffix
            ));
        }
        self.persist_histories();
        cx.notify();
    }

    /// 取消进行中的 Skill 精炼。
    /// Cancels the in-flight skill distillation.
    fn cancel_distill(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("取消生成 Skill");
        let Some(control) = self
            .distill
            .get(self.selected)
            .and_then(|slot| slot.as_ref())
            .map(|job| job.control.clone())
        else {
            return;
        };
        control.stop();
        self.composer_notice = Some(i18n::t("正在停止 Skill 精炼；原对话会保留。").to_string());
        cx.notify();
    }

    /// 重新检测 CLI 状态。
    /// Re-detects CLI tool status.
    fn redetect(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("重新检测 CLI");
        self.refresh_statuses();
        self.banner_copied = false;
        cx.notify();
    }

    /// 复制安装命令到剪贴板。
    /// Copies the CLI install command to the clipboard.
    fn copy_install_command(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("复制 CLI 安装命令");
        let Some(bot) = self.bots.get(self.selected) else {
            return;
        };
        let command = bot.provider.install_command();
        if command.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(command.to_string()));
        self.banner_copied = true;
        cx.notify();
    }

    /// 启动指定 CLI 的一键安装：后台执行官方安装命令，完成后自动重新检测所有 CLI 状态。
    /// Starts one-click installation for a CLI: runs the official install command in the background and re-detects every CLI when it finishes.
    fn start_cli_install(&mut self, provider: Provider, cx: &mut Context<Self>) {
        let command = provider.install_command();
        if command.trim().is_empty() || self.install_job.as_ref().is_some_and(|job| job.running) {
            return;
        }
        self.user_action(format!("一键安装 CLI：{}（{}）", provider.label(), command));
        self.install_job = Some(CliInstallJob {
            provider,
            running: true,
            success: false,
            code: None,
            error: None,
            output: String::new(),
        });
        self.banner_copied = false;
        cx.notify();
        let task = cx.background_spawn(async move { runner::install_cli(provider) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| this.finish_cli_install(provider, result, cx));
        })
        .detach();
    }

    /// 处理一键安装完成的结果：更新安装任务状态并自动重新检测 CLI。
    /// Handles the finished one-click install: updates the job state and automatically re-detects CLIs.
    fn finish_cli_install(
        &mut self,
        provider: Provider,
        result: Result<runner::InstallResult, String>,
        cx: &mut Context<Self>,
    ) {
        self.refresh_statuses();
        self.install_job = Some(match result {
            Ok(done) => CliInstallJob {
                provider,
                running: false,
                success: done.success,
                code: done.code,
                error: None,
                output: done.output,
            },
            Err(err) => CliInstallJob {
                provider,
                running: false,
                success: false,
                code: None,
                error: Some(err),
                output: String::new(),
            },
        });
        cx.notify();
    }

    // ---------- CLI 版本更新监控 ----------

    /// 收集已配置机器人使用的本地 CLI（去重），供启动检查与更新页使用。
    /// Collects distinct local CLIs used by configured bots.
    fn cli_update_targets(&self) -> Vec<UpdateTarget> {
        let mut targets: Vec<UpdateTarget> = Vec::new();
        for bot in &self.bots {
            if bot.is_remote() {
                continue;
            }
            if matches!(bot.provider, Provider::Custom | Provider::Dsh) {
                continue;
            }
            let command = bot.command.trim();
            if command.is_empty() {
                continue;
            }
            let target = UpdateTarget {
                provider: bot.provider,
                command: command.to_string(),
            };
            if !targets.contains(&target) {
                targets.push(target);
            }
        }
        targets
    }

    /// 返回某个 CLI 是否存在可用更新（用于机器人卡片角标）。
    /// Returns whether an update is available for the given CLI (for bot badges).
    fn cli_update_available_for(&self, provider: Provider, command: &str) -> bool {
        self.cli_updates.iter().any(|status| {
            status.update_available
                && status.provider == provider
                && status.command.trim() == command.trim()
        })
    }

    /// 返回可更新的 CLI 数量（用于侧栏入口徽标）。
    /// Returns the number of CLIs with an available update.
    fn cli_update_available_count(&self) -> usize {
        self.cli_updates
            .iter()
            .filter(|status| status.update_available)
            .count()
    }

    /// 启动后台版本检查：启动时自动触发，也可在更新页手动刷新。
    /// Starts background version checking on startup or on explicit refresh.
    fn start_cli_update_check(&mut self, cx: &mut Context<Self>) {
        let targets = self.cli_update_targets();
        if targets.is_empty() || self.cli_update_checking {
            return;
        }
        self.cli_update_checking = true;
        self.cli_updates = targets.iter().map(UpdateStatus::pending).collect();
        cx.notify();
        let task = cx.background_spawn(async move { cli_update::check_targets(&targets) });
        cx.spawn(async move |this, cx| {
            let results = task.await;
            let _ = this.update(cx, |this, cx| this.finish_cli_update_check(results, cx));
        })
        .detach();
    }

    /// 回填版本检查结果，并关联使用各 CLI 的机器人名称。
    /// Merges version check results and attaches the bot names using each CLI.
    fn finish_cli_update_check(&mut self, results: Vec<UpdateStatus>, cx: &mut Context<Self>) {
        let mut results = results;
        for status in &mut results {
            for bot in &self.bots {
                if bot.provider == status.provider
                    && bot.command.trim() == status.command.trim()
                    && !status.bot_names.contains(&bot.name)
                {
                    status.bot_names.push(bot.name.clone());
                }
            }
        }
        self.cli_updates = results;
        self.cli_update_checking = false;
        self.cli_update_checked_at = Some(tasks::unix_now());
        cx.notify();
    }

    /// 打开合并工作台的 CLI 更新标签。
    /// Opens the CLI updates tab of the combined studio window.
    fn open_cli_updates(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.enter_studio(StudioTab::CliUpdates, cx);
    }

    /// 点击「更新」按钮：后台执行对应 CLI 的升级命令。
    /// Clicks the "更新" button: runs the CLI's upgrade command in the background.
    fn start_cli_upgrade(&mut self, provider: Provider, command: String, cx: &mut Context<Self>) {
        if self.cli_update_job.as_ref().is_some_and(|job| job.running)
            || cli_update::version_source(provider) == cli_update::VersionSource::None
        {
            return;
        }
        self.user_action(format!(
            "更新 CLI：{}（{}）",
            provider.label(),
            cli_update::update_command(provider, &command)
        ));
        self.cli_update_job = Some(CliUpdateJob {
            provider,
            running: true,
        });
        cx.notify();
        let run_command = command.clone();
        let task =
            cx.background_spawn(async move { cli_update::run_upgrade(provider, &run_command) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.finish_cli_upgrade(provider, command, result, cx)
            });
        })
        .detach();
    }

    /// 升级完成后刷新检测状态并重新检查该 CLI 的版本。
    /// After an upgrade, refreshes detection and re-checks that CLI's version.
    fn finish_cli_upgrade(
        &mut self,
        provider: Provider,
        command: String,
        result: Result<cli_update::UpgradeResult, String>,
        cx: &mut Context<Self>,
    ) {
        let success = match result {
            Ok(done) => done.success,
            Err(_) => false,
        };
        // 仅在启动日志记录成败，界面不展示升级命令与执行输出。
        // Only log success/failure to the startup log; keep commands and output out of the UI.
        startup_log(&format!(
            "CLI 升级结束：{} · {}",
            provider.label(),
            if success { "成功" } else { "失败" }
        ));
        self.cli_update_job = None;
        self.refresh_statuses();
        cx.notify();
        let target = UpdateTarget { provider, command };
        let task = cx.background_spawn(async move { cli_update::check_one(&target) });
        cx.spawn(async move |this, cx| {
            let status = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(entry) = this.cli_updates.iter_mut().find(|entry| {
                    entry.provider == status.provider && entry.command == status.command
                }) {
                    let names = std::mem::take(&mut entry.bot_names);
                    *entry = status;
                    entry.bot_names = names;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 切换启动自动检查 CLI 更新的开关并持久化到 global.json。
    /// Toggles startup CLI update checking and persists it to global.json.
    fn toggle_auto_cli_update_check(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("切换启动自动检查 CLI 更新");
        self.global.auto_cli_update_check = !self.global.auto_cli_update_check;
        if let Ok(dir) = config::config_dir() {
            match config::save_global(&dir, &mut self.global) {
                Ok(()) => {
                    self.global_status = if self.global.auto_cli_update_check {
                        i18n::t("已开启启动自动检查 CLI 更新。").to_string()
                    } else {
                        i18n::t("已关闭启动自动检查 CLI 更新。").to_string()
                    };
                    self.global_error = false;
                }
                Err(err) => {
                    self.global_status = trf!("保存设置失败：{}", err);
                    self.global_error = true;
                }
            }
        }
        cx.notify();
    }

    /// 持久化即时生效的省 Token 全局开关。
    /// Persists an immediately applied token-saving global toggle.
    fn persist_global_toggle(&mut self, action: &str, status: String) {
        self.user_action(action);
        match config::config_dir().and_then(|dir| config::save_global(&dir, &mut self.global)) {
            Ok(()) => {
                self.global_status = status;
                self.global_error = false;
            }
            Err(err) => {
                self.global_status = trf!("保存设置失败：{}", err);
                self.global_error = true;
            }
        }
    }

    fn toggle_lean_context(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.global.lean_context = !self.global.lean_context;
        let status = if self.global.lean_context {
            i18n::t("已开启精简上下文：Skills 只注入清单与路径，记忆只注入摘要。").to_string()
        } else {
            i18n::t("已关闭精简上下文：Skills 与记忆按全文注入。").to_string()
        };
        self.persist_global_toggle("切换精简上下文", status);
        cx.notify();
    }

    fn toggle_dedupe_requests(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.global.dedupe_requests = !self.global.dedupe_requests;
        let status = if self.global.dedupe_requests {
            trf!(
                "已开启重复提交去重（{} 秒内相同提交不重复执行）。",
                budget::DEDUPE_WINDOW_SECS
            )
        } else {
            i18n::t("已关闭重复提交去重。").to_string()
        };
        self.persist_global_toggle("切换重复提交去重", status);
        cx.notify();
    }

    fn apply_recommended_budget(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("应用省 Token 推荐配置");
        budget::apply_recommended(&mut self.global);
        let max_input = self.global.max_request_input_tokens.to_string();
        self.global_fields
            .max_request_input_tokens
            .update(cx, |input, cx| input.set_text(&max_input, window, cx));
        self.persist_global_toggle(
            "应用省 Token 推荐配置",
            trf!(
                "已开启精简上下文、重复提交去重，并将单请求输入预算设为 {} tokens。",
                max_input
            ),
        );
        cx.notify();
    }

    fn cycle_internal_bot(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("切换内部任务机器人");
        let ids: Vec<String> = self.bots.iter().map(|bot| bot.id.clone()).collect();
        let next = if self.global.internal_bot_id.is_empty() {
            ids.first().cloned().unwrap_or_default()
        } else {
            match ids.iter().position(|id| id == &self.global.internal_bot_id) {
                Some(index) if index + 1 < ids.len() => ids[index + 1].clone(),
                _ => String::new(),
            }
        };
        self.global.internal_bot_id = next.clone();
        let status = if next.is_empty() {
            i18n::t("内部任务将沿用当前机器人。").to_string()
        } else {
            let name = self
                .bots
                .iter()
                .find(|bot| bot.id == next)
                .map(|bot| bot.name.clone())
                .unwrap_or_else(|| next.clone());
            trf!("内部任务（凝练精华、记忆合并）将使用机器人「{}」。", name)
        };
        self.persist_global_toggle("切换内部任务机器人", status);
        cx.notify();
    }

    // ---------- CLI token 消耗 ----------

    /// 持久化每日 token 消耗账本到 usage.json。
    /// Persists the daily token usage ledger to usage.json.
    fn persist_usage(&mut self) {
        if let Err(err) = self.usage.save() {
            append_warning(
                &mut self.config_warning,
                trf!("保存 token 消耗失败：{}", err),
            );
        }
    }

    /// 打开消耗小弹窗：从侧栏点击时定位到该机器人，从聊天页头部点击时默认看全部合计。
    /// Opens the usage pop-up: scoped to a bot from the sidebar, or all bots from chat header.
    /// 收集对话、凝练精华与任务中的搜索命中。
    /// Collects search hits across chat histories, skills and tasks.
    fn collect_search_hits(
        bots: &[BotConfig],
        histories: &[Vec<Message>],
        groups: &[Group],
        group_chat: Option<&GroupChatView>,
        skills: &[Skill],
        tasks: &tasks::TasksFile,
        query: &str,
    ) -> Vec<search::SearchHit> {
        let mut hits = Vec::new();
        if !search::matches(query, query) {
            return hits;
        }
        for (index, history) in histories.iter().enumerate() {
            let Some(bot) = bots.get(index) else { continue };
            for message in history {
                if hits.len() >= search::MAX_HITS {
                    return hits;
                }
                if search::matches(query, &message.content) {
                    let role = match message.role {
                        Role::User => i18n::t("用户").to_string(),
                        Role::Assistant => i18n::t("助手").to_string(),
                    };
                    hits.push(search::SearchHit {
                        section: i18n::t("对话").to_string(),
                        title: format!("{} · {}", bot.name, role),
                        detail: search::preview(&message.content, 100),
                        target: format!("bot:{}", bot.id),
                    });
                }
            }
        }
        for group in groups {
            if hits.len() >= search::MAX_HITS {
                return hits;
            }
            let cached = group_chat.filter(|view| view.group_id == group.id);
            let parsed_messages;
            let messages: &[(String, String, String)] = if let Some(view) = cached {
                &view.messages
            } else {
                let Ok(root) = config::chat_dir() else {
                    continue;
                };
                let Ok((text, _)) = config::read_group_chat(&root, &group.name) else {
                    continue;
                };
                parsed_messages = Self::parse_group_messages(&text);
                &parsed_messages
            };
            let preview_last = messages
                .iter()
                .rev()
                .map(|(_, _, body)| body.as_str())
                .find(|body| !body.trim().is_empty());
            if search::matches(query, &group.name) {
                hits.push(search::SearchHit {
                    section: i18n::t("群聊").to_string(),
                    title: group.name.clone(),
                    detail: preview_last
                        .map(|body| search::preview(body, 100))
                        .unwrap_or_else(|| i18n::t("群聊").to_string()),
                    target: format!("group:{}", group.id),
                });
            }
            for (_, speaker, body) in messages {
                if hits.len() >= search::MAX_HITS {
                    return hits;
                }
                if search::matches(query, body) || search::matches(query, speaker) {
                    hits.push(search::SearchHit {
                        section: i18n::t("群聊").to_string(),
                        title: format!("{} · {}", group.name, speaker),
                        detail: search::preview(body, 100),
                        target: format!("group:{}", group.id),
                    });
                }
            }
        }
        for skill in skills {
            if hits.len() >= search::MAX_HITS {
                return hits;
            }
            let haystack = format!("{}\n{}\n{}", skill.name, skill.description, skill.content);
            if search::matches(query, &haystack) {
                hits.push(search::SearchHit {
                    section: i18n::t("凝练精华").to_string(),
                    title: skill.name.clone(),
                    detail: search::preview(&skill.description, 100),
                    target: "studio:skills".to_string(),
                });
            }
        }
        for task in tasks.tasks.iter().rev() {
            if hits.len() >= search::MAX_HITS {
                return hits;
            }
            let haystack = format!("{}\n{}\n{}", task.prompt, task.bot_name, task.error);
            if search::matches(query, &haystack) {
                hits.push(search::SearchHit {
                    section: i18n::t("任务").to_string(),
                    title: format!("{} · {}", task.bot_name, task.source.label()),
                    detail: search::preview(&task.prompt, 100),
                    target: "studio:tasks".to_string(),
                });
            }
        }
        if search::matches(query, "设置 settings 备份 费用 预算")
            || search::matches(query, i18n::t("设置"))
        {
            hits.push(search::SearchHit {
                section: i18n::t("设置").to_string(),
                title: i18n::t("全局设置与省 Token 策略").to_string(),
                detail: i18n::t("主题、语言、默认目录、预算、费用与备份迁移").to_string(),
                target: "global".to_string(),
            });
        }
        hits
    }

    /// 打开或关闭全局搜索浮层。
    /// Toggles the global search overlay.
    fn toggle_search_popover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("切换全局搜索");
        self.search_open = !self.search_open;
        if self.search_open {
            self.usage_popover = None;
            self.refresh_search_hits_with_cx(cx);
            let handle = self.search_input.read(cx).focus_handle();
            defer_focus(handle, window, cx);
        } else {
            self.search_input
                .update(cx, |input, cx| input.set_text("", window, cx));
            self.search_hits.clear();
        }
        cx.notify();
    }

    /// 用当前 App 上下文刷新搜索命中（输入框订阅回调专用）。
    /// Refreshes search hits with an App context for input subscriptions.
    fn refresh_search_hits_with_cx(&mut self, cx: &App) {
        let query = self.search_input.read(cx).text().to_string();
        self.search_hits = Self::collect_search_hits(
            &self.bots,
            &self.histories,
            &self.groups,
            self.group_chat_view.as_ref(),
            &self.skills,
            &self.tasks,
            &query,
        );
    }

    /// 关闭全局搜索浮层。
    /// Closes the global search overlay.
    fn close_search_popover(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search_open = false;
        self.search_input
            .update(cx, |input, cx| input.set_text("", window, cx));
        self.search_hits.clear();
        cx.notify();
    }

    /// 应用一条搜索命中并跳转到对应页面。
    /// Applies one search hit and navigates to its target.
    fn apply_search_hit(&mut self, target: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.search_open = false;
        self.search_input
            .update(cx, |input, cx| input.set_text("", window, cx));
        self.search_hits.clear();
        if let Some(id) = target.strip_prefix("bot:")
            && let Some(index) = self.bots.iter().position(|bot| bot.id == id)
        {
            self.view = View::Chat;
            self.select_bot(index, window, cx);
        } else if let Some(id) = target.strip_prefix("group:") {
            self.open_group_chat(id, window, cx);
        } else if let Some(tab) = target.strip_prefix("studio:") {
            let tab = match tab {
                "skills" => StudioTab::Skills,
                "boss" => StudioTab::Boss,
                "tasks" => StudioTab::Tasks,
                "cli-updates" => StudioTab::CliUpdates,
                "memory" => StudioTab::Memory,
                _ => StudioTab::Skills,
            };
            self.enter_studio(tab, cx);
        } else if target == "global" {
            self.enter_global_settings(window, cx);
        }
        cx.notify();
    }

    fn open_usage_popover(&mut self, bot_id: Option<String>, cx: &mut Context<Self>) {
        self.user_action("查看 CLI token 消耗");
        // 应用长期不重启时，打开弹窗也顺带清空超过 1 个月的旧记录。
        // Also clear records older than one month when opening the pop-up in long-running sessions.
        if self.usage.prune() {
            self.persist_usage();
        }
        self.usage_popover = Some(match bot_id {
            Some(id) => UsageScope::Bot(id),
            None => UsageScope::All,
        });
        self.refresh_usage_cells();
        self.usage_selected_day = Some(usage::today_key());
        cx.notify();
    }

    /// 重算消耗弹窗当前范围的 30 天数据。
    /// Recomputes the 30-day cells for the current pop-up scope.
    fn refresh_usage_cells(&mut self) {
        self.usage_popover_cells = match self.usage_popover.as_ref() {
            Some(UsageScope::All) => self.usage.recent_days(usage::POPUP_DAYS),
            Some(UsageScope::Bot(bot_id)) => self.usage.bot_daily_totals(bot_id, usage::POPUP_DAYS),
            None => Vec::new(),
        };
    }

    /// 关闭消耗小弹窗。
    /// Closes the usage pop-up.
    fn close_usage_popover(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("关闭 CLI token 消耗弹窗");
        self.usage_popover = None;
        self.usage_popover_cells.clear();
        self.usage_selected_day = None;
        cx.notify();
    }

    /// 切换消耗弹窗的统计范围（全部合计 / 单个机器人）。
    /// Switches the usage pop-up scope (all bots / one bot).
    fn switch_usage_scope(&mut self, scope: UsageScope, cx: &mut Context<Self>) {
        self.user_action(match &scope {
            UsageScope::All => "切换到全部 CLI 消耗",
            UsageScope::Bot(_) => "切换到单个机器人消耗",
        });
        self.usage_popover = Some(scope);
        self.refresh_usage_cells();
        cx.notify();
    }

    /// 选中消耗弹窗中的某一天以查看详情。
    /// Selects one day in the usage pop-up to show details.
    fn select_usage_day(&mut self, date: String, cx: &mut Context<Self>) {
        self.usage_selected_day = Some(date);
        cx.notify();
    }

    // ---------- Groups & group chat logging ----------

    /// 返回机器人所属的群聊。
    /// Returns the group that owns the bot at bot_index.
    fn group_for_bot(&self, bot_index: usize) -> Option<&Group> {
        let group_id = self.bots.get(bot_index)?.group_id.as_str();
        if group_id.is_empty() {
            return None;
        }
        self.groups.iter().find(|group| group.id == group_id)
    }

    /// 按 id 查找群聊。
    /// Looks up a group by its id.
    fn group_for_id(&self, group_id: &str) -> Option<&Group> {
        self.groups.iter().find(|group| group.id == group_id)
    }

    /// 把一条发言追加到所属群聊的记录文件。
    /// Appends one turn to the owning group's ~/.isme/chat/<name>.md.
    fn record_group_chat(&mut self, bot_index: usize, speaker: &str, content: &str) {
        let Some(group) = self.group_for_bot(bot_index).cloned() else {
            return;
        };
        self.record_group_chat_in(&group.id, &group.name, speaker, content);
    }

    /// 按群聊 id 追加一条发言（群任务派活与完成回复共用）。
    /// Appends one turn to a group transcript by id (used by group task dispatch and replies).
    fn record_group_chat_in(
        &mut self,
        group_id: &str,
        group_name: &str,
        speaker: &str,
        content: &str,
    ) {
        let root = match config::chat_dir() {
            Ok(root) => root,
            Err(err) => {
                append_warning(
                    &mut self.config_warning,
                    trf!("定位群聊记录目录失败：{}", err),
                );
                return;
            }
        };
        if let Err(err) = config::append_group_chat(&root, group_name, speaker, content) {
            append_warning(&mut self.config_warning, trf!("写入群聊记录失败：{}", err));
        }
        self.refresh_group_chat_view_if_current(group_id);
    }

    /// 按群聊名追加一条完整任务记忆到 `~/.isme/memory/<群名>/<群名>.md`（只增不减）。
    /// Appends one complete task memory entry to `~/.isme/memory/<group>/<group>.md` (append-only).
    fn record_group_memory_in(&mut self, group_name: &str, entry: group_context::ContextEntry) {
        match group_context::groupchat_dir() {
            Ok(root) => {
                if let Err(err) = group_context::append_entry(&root, group_name, &entry) {
                    append_warning(
                        &mut self.config_warning,
                        trf!("写入群聊思维沉淀失败：{}", err),
                    );
                }
            }
            Err(err) => append_warning(
                &mut self.config_warning,
                trf!("定位群聊思维沉淀目录失败：{}", err),
            ),
        }
    }

    // ---------- 机器人聊天群：广播、@派活与空闲抢单 ----------

    /// 把「我」发出的消息放入该「我」专属执行队列（上限 1000），再由队列保证派发执行。
    /// Queues one "Me" message into its dedicated execution queue (max 1000) for guaranteed dispatch.
    fn enqueue_me_message(
        &mut self,
        mut req: group_task::NewMeQueueItem,
        cx: &mut Context<Self>,
    ) -> bool {
        let role_id = match config::me_role_for_group(&self.me_roles, &req.group_id) {
            Some(role) => role.id.clone(),
            None => {
                let role = config::make_me_role(&req.group_id);
                let id = role.id.clone();
                self.me_roles.push(role);
                self.persist_me_roles();
                id
            }
        };
        req.me_role_id = role_id;
        req.speaker = config::ME_ROLE_NAME.to_string();
        match group_task::enqueue_me_item(&mut self.me_queues, req) {
            Ok(_) => {
                self.persist_me_queues();
                self.pump_me_queues(cx);
                true
            }
            Err(err) => {
                self.composer_error = Some(err.clone());
                append_warning(
                    &mut self.config_warning,
                    trf!("「我」的执行队列入队失败：{}", err),
                );
                cx.notify();
                false
            }
        }
    }

    /// 把「我」队列中未执行的消息按 FIFO 投入群任务池，并在有就绪机器人时立即抢单。
    /// Dispatches pending "Me" queue items in FIFO order into the group task pool.
    fn pump_me_queues(&mut self, cx: &mut Context<Self>) {
        if self.me_queues.items.is_empty() {
            return;
        }
        let now = tasks::unix_now();
        let live_ids: HashSet<String> = self
            .group_tasks
            .tasks
            .iter()
            .filter(|job| {
                matches!(
                    job.status,
                    group_task::GroupTaskStatus::Queued | group_task::GroupTaskStatus::Claimed
                )
            })
            .map(|job| job.id.clone())
            .collect();
        let mut changed = false;
        // 重启或取消导致关联群任务消失时，退回待派发并按退避重试，保证最终执行。
        for item in &mut self.me_queues.items {
            if !item.linked_group_task_id.is_empty()
                && !live_ids.contains(&item.linked_group_task_id)
            {
                item.linked_group_task_id.clear();
                item.dispatched_at = None;
                item.attempts = item.attempts.saturating_add(1);
                item.retry_at = Some(now + group_task::me_retry_backoff_secs(item.attempts));
                changed = true;
            }
        }
        let indices: Vec<usize> = self
            .me_queues
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                item.linked_group_task_id.is_empty() && item.retry_at.is_none_or(|at| now >= at)
            })
            .map(|(index, _)| index)
            .collect();
        for idx in indices {
            let Some(group) = self
                .group_for_id(&self.me_queues.items[idx].group_id)
                .cloned()
            else {
                continue;
            };
            let has_ready = self
                .bots
                .iter()
                .enumerate()
                .any(|(bot_index, bot)| bot.group_id == group.id && !self.bot_busy(bot_index));
            if !has_ready {
                continue;
            }
            let item = self.me_queues.items[idx].clone();
            let job = group_task::enqueue(
                &mut self.group_tasks,
                group_task::NewGroupTask {
                    group_id: group.id.clone(),
                    group_name: group.name.clone(),
                    message: item.message,
                    prompt: item.prompt,
                    speaker: item.speaker,
                    target_bot_id: item.target_bot_id,
                    target_bot_name: item.target_bot_name,
                    chain_used: item.chain_used,
                    exclude_bot_id: item.exclude_bot_id,
                },
            );
            self.me_queues.items[idx].linked_group_task_id = job.id;
            self.me_queues.items[idx].dispatched_at = Some(now);
            changed = true;
        }
        if changed {
            self.persist_me_queues();
            self.persist_group_tasks();
            self.pump_group_tasks(cx);
            cx.notify();
        }
    }

    /// 二次确认删除「我」队列中的一条未执行消息；若已派发则同步取消关联群任务。
    /// Arms or confirms deletion of one pending "Me" queue item.
    fn arm_delete_me_queue_item(&mut self, item_id: String, cx: &mut Context<Self>) {
        if self.me_queue_delete_armed.as_deref() == Some(item_id.as_str()) {
            if let Some(removed) = group_task::remove_me_item(&mut self.me_queues, &item_id) {
                if !removed.linked_group_task_id.is_empty() {
                    if let Some(job) = self
                        .group_tasks
                        .tasks
                        .iter_mut()
                        .find(|job| job.id == removed.linked_group_task_id)
                        && job.status == group_task::GroupTaskStatus::Queued
                    {
                        job.status = group_task::GroupTaskStatus::Cancelled;
                        job.finished_at = Some(tasks::unix_now());
                    }
                    self.persist_group_tasks();
                }
                self.persist_me_queues();
            }
            self.me_queue_delete_armed = None;
        } else {
            self.me_queue_delete_armed = Some(item_id);
        }
        cx.notify();
    }

    /// 把用户在群聊输入的消息写入群记录，并投入群任务池等待空闲机器人接单。
    /// Records the user's message in the group transcript and queues it for idle bots.
    fn submit_group_message(
        &mut self,
        group_id: &str,
        prompt: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_composer_draft(cx);
        let Some(group) = self.groups.iter().find(|g| g.id == group_id).cloned() else {
            return;
        };
        let members: Vec<(String, String)> = self
            .bots
            .iter()
            .filter(|bot| bot.group_id == group.id)
            .map(|bot| (bot.id.clone(), bot.name.clone()))
            .collect();
        let (task_prompt, mention) = group_task::parse_mention(&prompt, &members);
        let (target_bot_id, target_bot_name) = mention.unwrap_or_default();
        let has_unknown_mention = target_bot_id.is_empty() && prompt.contains('@');
        self.record_group_chat_in(&group.id, &group.name, config::ME_ROLE_NAME, &prompt);
        let receipt = if members.is_empty() {
            i18n::t("群内暂无可执行机器人，消息已记录。").to_string()
        } else {
            let base = if target_bot_id.is_empty() {
                i18n::t("已发到群里，等待空闲机器人接单").to_string()
            } else {
                trf!("已定向派给 {}", target_bot_name)
            };
            if has_unknown_mention {
                format!("{} · {}", base, i18n::t("未找到群内机器人，已按广播派活"))
            } else {
                base
            }
        };
        self.enqueue_me_message(
            group_task::NewMeQueueItem {
                me_role_id: String::new(),
                group_id: group.id.clone(),
                group_name: group.name.clone(),
                message: prompt,
                prompt: task_prompt,
                speaker: config::ME_ROLE_NAME.to_string(),
                target_bot_id,
                target_bot_name,
                chain_used: Vec::new(),
                exclude_bot_id: String::new(),
            },
            cx,
        );
        self.finish_group_composer(window, cx);
        self.composer_notice = Some(receipt);
        cx.notify();
    }

    /// 把机器人转发给本群「我」的消息按用户消息派发到群聊，供其他空闲机器人抢单执行。
    /// Dispatches a bot-to-"Me" forwarded message as a user group message for idle bots to claim.
    fn dispatch_group_message_as_me(
        &mut self,
        group: &config::Group,
        prompt: String,
        exclude_bot_id: &str,
        chain_used: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        if prompt.trim().is_empty() {
            return;
        }
        self.record_group_chat_in(&group.id, &group.name, config::ME_ROLE_NAME, &prompt);
        let has_other_members = self
            .bots
            .iter()
            .any(|bot| bot.group_id == group.id && bot.id != exclude_bot_id);
        if !has_other_members {
            return;
        }
        let members: Vec<(String, String)> = self
            .bots
            .iter()
            .filter(|bot| bot.group_id == group.id)
            .map(|bot| (bot.id.clone(), bot.name.clone()))
            .collect();
        let Some((task_prompt, target_bot_id, target_bot_name)) =
            group_task::prepare_forwarded_message(&prompt, &members, exclude_bot_id)
        else {
            return;
        };
        let mut chain_used = chain_used;
        chain_used.truncate(config::NOTIFY_MAX_CHAIN);
        self.enqueue_me_message(
            group_task::NewMeQueueItem {
                me_role_id: String::new(),
                group_id: group.id.clone(),
                group_name: group.name.clone(),
                message: prompt,
                prompt: task_prompt,
                speaker: config::ME_ROLE_NAME.to_string(),
                target_bot_id,
                target_bot_name,
                chain_used,
                exclude_bot_id: exclude_bot_id.to_string(),
            },
            cx,
        );
    }

    /// 清空群聊输入框并移除群聊草稿。
    /// Clears the group composer and its saved draft.
    fn finish_group_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt_input
            .update(cx, |input, cx| input.set_text("", window, cx));
        if let Some(key) = self.composer_draft_key() {
            self.composer_drafts.remove(&key);
        }
        self.composer_error = None;
        self.composer_notice = None;
    }

    /// 为群任务池中的排队消息寻找空闲成员并启动 CLI 运行。
    /// Claims queued group messages for idle bots and launches their CLI runs.
    fn pump_group_tasks(&mut self, cx: &mut Context<Self>) {
        if self.group_tasks.tasks.is_empty() {
            return;
        }
        let mut cursor = self.group_claim_cursor;
        let mut changed = false;
        let mut idx = 0;
        while idx < self.group_tasks.tasks.len() {
            if self.group_tasks.tasks[idx].status != group_task::GroupTaskStatus::Queued {
                idx += 1;
                continue;
            }
            let job = self.group_tasks.tasks[idx].clone();
            let Some(group) = self.group_for_id(&job.group_id).cloned() else {
                self.group_tasks.tasks[idx].status = group_task::GroupTaskStatus::Cancelled;
                self.group_tasks.tasks[idx].finished_at = Some(tasks::unix_now());
                group_task::release_me_item_for_group_task(&mut self.me_queues, &job.id);
                changed = true;
                idx += 1;
                continue;
            };
            let members: Vec<group_task::Claimant> = self
                .bots
                .iter()
                .enumerate()
                .filter(|(_, bot)| bot.group_id == group.id)
                .map(|(bot_index, bot)| group_task::Claimant {
                    bot_id: bot.id.clone(),
                    bot_name: bot.name.clone(),
                    busy: self.bot_busy(bot_index),
                })
                .collect();
            let Some(chosen) = group_task::pick_claimant_excluding(
                &members,
                &job.target_bot_id,
                cursor,
                &job.exclude_bot_id,
            ) else {
                idx += 1;
                continue;
            };
            cursor = cursor.wrapping_add(1);
            let bot_index = self
                .bots
                .iter()
                .position(|bot| bot.id == members[chosen].bot_id);
            let Some(bot_index) = bot_index else {
                idx += 1;
                continue;
            };
            let bot_id = members[chosen].bot_id.clone();
            let bot_name = members[chosen].bot_name.clone();
            let prompt = job.prompt.clone();
            let speaker = format!("群任务 · {}", job.speaker);
            // 单机器人周期读取：累计达到群聊配置的轮次，或距上次读取达到时间阈值时读取一次；
            // 读取成功后该机器人在本群的计数归零并重新统计。
            let now = tasks::unix_now();
            let memory_due = self.memory_reads.should_read(
                &group.id,
                &bot_id,
                now,
                group.memory_rounds,
                group.memory_interval_secs,
            );
            let group_context_text = if memory_due {
                group_context::groupchat_dir()
                    .ok()
                    .and_then(|root| group_context::recent_context_block(&root, &group.name).ok())
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let estimated_input = if group_context_text.is_empty() {
                prompt.clone()
            } else {
                format!("{group_context_text}\n\n---\n\n{prompt}")
            };
            let estimate = self.estimate_run_budget(bot_index, &estimated_input, &[]);
            if let Err(err) = budget::check_auto_budget(&self.global, &self.usage, estimate)
                .and_then(|()| budget::check_auto_cost_budget(&self.global, &self.usage))
            {
                self.group_tasks.tasks[idx].status = group_task::GroupTaskStatus::Failed;
                self.group_tasks.tasks[idx].result_summary =
                    config::clip_chars(&err, group_task::FAIL_SUMMARY_CHARS);
                self.group_tasks.tasks[idx].finished_at = Some(tasks::unix_now());
                if group_task::me_item_by_group_task(&self.me_queues, &job.id).is_some() {
                    // 「我」的队列项退避重试，避免预算恢复后消息丢失或反复刷屏。
                    group_task::release_me_item_for_group_task(&mut self.me_queues, &job.id);
                } else {
                    self.record_group_chat_in(
                        &group.id,
                        &group.name,
                        &bot_name,
                        &trf!("执行失败 · {}", err),
                    );
                }
                changed = true;
                idx += 1;
                continue;
            }
            let record = tasks::enqueue(
                &mut self.tasks,
                tasks::NewTask {
                    bot_id: bot_id.clone(),
                    bot_name: bot_name.clone(),
                    prompt: prompt.clone(),
                    speaker: speaker.clone(),
                    source: tasks::TaskSource::Group,
                    chain_used: job.chain_used.clone(),
                    max_retries: 0,
                },
            );
            match self.launch_run(
                bot_index,
                RunSubmission {
                    prompt,
                    speaker,
                    chain_used: job.chain_used,
                    memory_refs: Vec::new(),
                    task_id: Some(record.id.clone()),
                    group_context: group_context_text,
                },
                cx,
            ) {
                Ok(()) => {
                    self.group_tasks.tasks[idx].status = group_task::GroupTaskStatus::Claimed;
                    self.group_tasks.tasks[idx].claimed_bot_id = bot_id;
                    self.record_group_chat_in(
                        &group.id,
                        &group.name,
                        &bot_name,
                        i18n::t(group_task::CLAIM_REPLY),
                    );
                    self.group_tasks.tasks[idx].claimed_bot_name = bot_name;
                    self.group_tasks.tasks[idx].linked_task_id = record.id;
                    self.group_tasks.tasks[idx].claimed_at = Some(tasks::unix_now());
                    if memory_due && !self.group_tasks.tasks[idx].claimed_bot_id.is_empty() {
                        let claimed_id = self.group_tasks.tasks[idx].claimed_bot_id.clone();
                        self.memory_reads.mark_read(&group.id, &claimed_id, now);
                        self.persist_memory_reads();
                    }
                    // 机器人已接单执行，从「我」的未执行队列移除。
                    group_task::complete_me_item_for_group_task(&mut self.me_queues, &job.id);
                }
                Err(err) => {
                    tasks::finish_by_id(
                        &mut self.tasks,
                        &record.id,
                        tasks::TaskStatus::Failed,
                        &err,
                    );
                    self.group_tasks.tasks[idx].status = group_task::GroupTaskStatus::Failed;
                    self.group_tasks.tasks[idx].result_summary =
                        config::clip_chars(&err, group_task::FAIL_SUMMARY_CHARS);
                    self.group_tasks.tasks[idx].finished_at = Some(tasks::unix_now());
                    if group_task::me_item_by_group_task(&self.me_queues, &job.id).is_some() {
                        group_task::release_me_item_for_group_task(&mut self.me_queues, &job.id);
                    } else {
                        self.record_group_chat_in(
                            &group.id,
                            &group.name,
                            &bot_name,
                            &trf!("执行失败 · {}", err),
                        );
                    }
                }
            }
            changed = true;
            idx += 1;
        }
        self.group_claim_cursor = cursor;
        if changed {
            self.persist_tasks();
            self.persist_group_tasks();
            self.persist_me_queues();
        }
    }

    /// 群任务结束时在群里回复「执行完毕」或「执行失败」并附结果短摘要。
    /// 完整记忆另由 `append_group_memory` 追加到群聊思维沉淀，不写聊天话术。
    /// Posts a completion/failure reply with a short result summary to the group transcript.
    fn finish_group_task_reply(&mut self, linked_task_id: &str, done: bool, answer: &str) {
        let Some(pos) = self.group_tasks.tasks.iter().position(|job| {
            job.status == group_task::GroupTaskStatus::Claimed
                && job.linked_task_id == linked_task_id
        }) else {
            return;
        };
        let job = self.group_tasks.tasks[pos].clone();
        let limit = if done {
            group_task::DONE_SUMMARY_CHARS
        } else {
            group_task::FAIL_SUMMARY_CHARS
        };
        let summary = group_task::short_summary(answer, limit);
        // 群里展示完整结果（保留换行与 Markdown）；`result_summary` 只存短摘要用于元数据。
        let reply = group_task::completion_reply(done, answer);
        self.group_tasks.tasks[pos].status = if done {
            group_task::GroupTaskStatus::Done
        } else {
            group_task::GroupTaskStatus::Failed
        };
        self.group_tasks.tasks[pos].result_summary = summary;
        self.group_tasks.tasks[pos].finished_at = Some(tasks::unix_now());
        self.record_group_chat_in(
            &job.group_id,
            &job.group_name,
            &job.claimed_bot_name,
            &reply,
        );
        self.persist_group_tasks();
        group_task::complete_me_item_for_group_task(&mut self.me_queues, &job.id);
        self.persist_me_queues();
        // 转发给「我」只由该机器人自己在「完成后通知（自我对话）」里绑定的规则触发
        // （enqueue_notify_for 按 from_bot_id 匹配），不再根据回复文本自动转发。
    }

    // ---------- 机器人通知 / 自我对话 ----------

    /// 返回可作为通知目标的其他机器人与各群聊的「我」。
    /// Other bots (excluding source_id) and group "Me" identities that can receive notifications.
    fn notify_target_options(&self, source_id: &str) -> Vec<(String, String)> {
        let mut options: Vec<(String, String)> = self
            .bots
            .iter()
            .filter(|bot| bot.id != source_id)
            .map(|bot| (bot.id.clone(), bot.name.clone()))
            .collect();
        for role in &self.me_roles {
            let role_name = config::clean_me_role_name(&role.name);
            let group_name = self
                .groups
                .iter()
                .find(|group| group.id == role.group_id)
                .map(|group| format!("{} · {}", group.name, role_name))
                .unwrap_or(role_name);
            options.push((role.id.clone(), group_name));
        }
        options
    }

    /// 判断目标 ID 是否指向「我」而非机器人。
    /// Checks whether a target ID refers to a "Me" identity instead of a bot.
    fn is_me_role_target(&self, id: &str) -> bool {
        self.me_roles.iter().any(|role| role.id == id)
    }

    /// 创建通知模板输入框并订阅变更。
    /// Builds a subscribed template input for the notification rule editor.
    fn make_notify_input(
        &mut self,
        initial: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextInput> {
        let input = make_input(
            cx,
            "通知话术，支持 {from} {to} {task} {result} {detail}",
            initial,
        );
        let handle = input.read(cx).focus_handle();
        self._subs.push(cx.subscribe(
            &input,
            |_this, _entity: Entity<TextInput>, _event: &InputEvent, cx| cx.notify(),
        ));
        self._subs
            .push(cx.on_focus_in(&handle, window, |_this, _window, cx| cx.notify()));
        self._subs
            .push(cx.on_blur(&handle, window, |_this, _window, cx| cx.notify()));
        input
    }

    /// 创建触发 / 停止条件输入框并订阅变更。
    /// Builds a subscribed input for a rule's trigger / stop keywords.
    fn make_notify_keyword_input(
        &mut self,
        placeholder: &str,
        initial: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextInput> {
        let input = make_input(cx, placeholder, initial);
        let handle = input.read(cx).focus_handle();
        self._subs.push(cx.subscribe(
            &input,
            |_this, _entity: Entity<TextInput>, _event: &InputEvent, cx| cx.notify(),
        ));
        self._subs
            .push(cx.on_focus_in(&handle, window, |_this, _window, cx| cx.notify()));
        self._subs
            .push(cx.on_blur(&handle, window, |_this, _window, cx| cx.notify()));
        input
    }

    /// 把选中机器人的通知规则装入编辑区。
    /// Loads the selected bot's outgoing rules into the settings editor.
    fn sync_notify_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.notify_target_menu = None;
        if self.bots.is_empty() {
            self.notify_draft.clear();
            self.notify_inputs.clear();
            self.notify_trigger_inputs.clear();
            self.notify_stop_inputs.clear();
            return;
        }
        let source_id = self.bots[self.selected].id.clone();
        self.notify_draft = self
            .notify_rules
            .iter()
            .filter(|rule| rule.from_bot_id == source_id)
            .cloned()
            .collect();
        self.notify_inputs.clear();
        self.notify_trigger_inputs.clear();
        self.notify_stop_inputs.clear();
        let templates: Vec<String> = self
            .notify_draft
            .iter()
            .map(|rule| rule.template.clone())
            .collect();
        let triggers: Vec<String> = self
            .notify_draft
            .iter()
            .map(|rule| rule.trigger_keyword.clone())
            .collect();
        let stops: Vec<String> = self
            .notify_draft
            .iter()
            .map(|rule| rule.stop_keyword.clone())
            .collect();
        for template in templates {
            let input = self.make_notify_input(&template, window, cx);
            self.notify_inputs.push(input);
        }
        for trigger in triggers {
            let input = self.make_notify_keyword_input(
                "命中任一关键词才通知，例如：通过（多个用 | 分隔）",
                &trigger,
                window,
                cx,
            );
            self.notify_trigger_inputs.push(input);
        }
        for stop in stops {
            let input = self.make_notify_keyword_input(
                "本次拦截关键词，例如：通过（多个用 | 分隔）",
                &stop,
                window,
                cx,
            );
            self.notify_stop_inputs.push(input);
        }
    }

    /// 把编辑区内容写回通知规则并刷新输入框。
    /// Writes the notification editor back into notify_rules and refreshes the inputs with sanitized text.
    fn commit_notify_rules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let source_id = self.draft.id.clone();
        if source_id.trim().is_empty() {
            return;
        }
        let mut fresh: Vec<NotifyRule> = Vec::new();
        let mut seen_targets: HashSet<String> = HashSet::new();
        for (index, rule) in self.notify_draft.iter().enumerate() {
            let target_id = if !rule.to_me_id.trim().is_empty() {
                rule.to_me_id.trim().to_string()
            } else {
                rule.to_bot_id.trim().to_string()
            };
            if target_id.is_empty() || target_id == source_id {
                continue;
            }
            let is_me = self.is_me_role_target(&target_id);
            let target_ok = is_me || self.bots.iter().any(|bot| bot.id == target_id);
            if !target_ok || !seen_targets.insert(target_id.clone()) {
                continue;
            }
            let raw = self
                .notify_inputs
                .get(index)
                .map(|input| input.read(cx).text().trim().to_string())
                .unwrap_or_else(|| rule.template.clone());
            let raw_trigger = self
                .notify_trigger_inputs
                .get(index)
                .map(|input| input.read(cx).text().trim().to_string())
                .unwrap_or_else(|| rule.trigger_keyword.clone());
            let raw_stop = self
                .notify_stop_inputs
                .get(index)
                .map(|input| input.read(cx).text().trim().to_string())
                .unwrap_or_else(|| rule.stop_keyword.clone());
            fresh.push(NotifyRule {
                id: rule.id.clone(),
                from_bot_id: source_id.clone(),
                to_bot_id: if is_me {
                    String::new()
                } else {
                    target_id.clone()
                },
                to_me_id: if is_me { target_id } else { String::new() },
                template: config::sanitize_notify_template(&raw),
                enabled: rule.enabled,
                trigger_keyword: config::sanitize_notify_trigger(&raw_trigger),
                stop_keyword: config::sanitize_notify_stop(&raw_stop),
            });
        }
        self.notify_rules
            .retain(|rule| rule.from_bot_id != source_id);
        self.notify_rules.extend(fresh.iter().cloned());
        self.notify_draft = fresh;
        self.notify_target_menu = None;
        self.notify_inputs.truncate(self.notify_draft.len());
        self.notify_trigger_inputs.truncate(self.notify_draft.len());
        self.notify_stop_inputs.truncate(self.notify_draft.len());
        let templates: Vec<String> = self
            .notify_draft
            .iter()
            .map(|rule| rule.template.clone())
            .collect();
        let triggers: Vec<String> = self
            .notify_draft
            .iter()
            .map(|rule| rule.trigger_keyword.clone())
            .collect();
        let stops: Vec<String> = self
            .notify_draft
            .iter()
            .map(|rule| rule.stop_keyword.clone())
            .collect();
        for (index, template) in templates.into_iter().enumerate() {
            if let Some(input) = self.notify_inputs.get(index) {
                input.update(cx, |input, cx| input.set_text(&template, window, cx));
            }
        }
        for (index, trigger) in triggers.into_iter().enumerate() {
            if let Some(input) = self.notify_trigger_inputs.get(index) {
                input.update(cx, |input, cx| input.set_text(&trigger, window, cx));
            }
        }
        for (index, stop) in stops.into_iter().enumerate() {
            if let Some(input) = self.notify_stop_inputs.get(index) {
                input.update(cx, |input, cx| input.set_text(&stop, window, cx));
            }
        }
    }

    /// 返回某条草稿规则可选的通知目标（排除自身与其他规则已占用的目标）。
    /// Returns the available target options for one draft notification rule.
    fn notify_target_choices(&self, index: usize) -> Vec<(String, String)> {
        let Some(rule) = self.notify_draft.get(index) else {
            return Vec::new();
        };
        let used: HashSet<String> = self
            .notify_draft
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index)
            .map(|(_, item)| {
                if !item.to_me_id.is_empty() {
                    item.to_me_id.clone()
                } else {
                    item.to_bot_id.clone()
                }
            })
            .collect();
        self.notify_target_options(&rule.from_bot_id)
            .into_iter()
            .filter(|(id, _)| !used.contains(id))
            .collect()
    }

    /// 展开或收起某条通知规则的目标下拉菜单。
    /// Toggles the target dropdown for one draft notification rule.
    fn toggle_notify_target_menu(&mut self, index: usize, cx: &mut Context<Self>) {
        self.notify_target_menu = if self.notify_target_menu == Some(index) {
            None
        } else {
            Some(index)
        };
        cx.notify();
    }

    /// 从下拉菜单中选择某条通知规则的目标。
    /// Selects the target for one draft notification rule from its dropdown.
    fn select_notify_target(&mut self, index: usize, target_id: String, cx: &mut Context<Self>) {
        if !self
            .notify_target_choices(index)
            .iter()
            .any(|(id, _)| *id == target_id)
        {
            return;
        }
        let is_me = self.is_me_role_target(&target_id);
        if let Some(rule) = self.notify_draft.get_mut(index) {
            rule.to_bot_id = if is_me {
                String::new()
            } else {
                target_id.clone()
            };
            rule.to_me_id = if is_me { target_id } else { String::new() };
        }
        self.notify_target_menu = None;
        self.mark_dirty(cx);
    }

    /// 新增一条草稿通知规则。
    /// Appends a new draft notification rule.
    fn add_notify_rule(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.bots.is_empty() {
            return;
        }
        let source_id = self.draft.id.clone();
        let used: Vec<String> = self
            .notify_draft
            .iter()
            .map(|rule| {
                if !rule.to_me_id.is_empty() {
                    rule.to_me_id.clone()
                } else {
                    rule.to_bot_id.clone()
                }
            })
            .collect();
        let Some((target_id, _)) = self
            .notify_target_options(&source_id)
            .into_iter()
            .find(|(id, _)| !used.contains(id))
        else {
            self.settings_status =
                i18n::t("没有可添加的通知目标：需要另一个机器人，且同一目标不能重复添加。")
                    .to_string();
            self.settings_error = true;
            cx.notify();
            return;
        };
        let is_me = self.is_me_role_target(&target_id);
        let template = config::default_notify_template();
        let input = self.make_notify_input(&template, window, cx);
        let trigger_input = self.make_notify_keyword_input(
            "命中任一关键词才通知，例如：通过（多个用 | 分隔）",
            "",
            window,
            cx,
        );
        let stop_input = self.make_notify_keyword_input(
            "本次拦截关键词，例如：通过（多个用 | 分隔）",
            "",
            window,
            cx,
        );
        self.notify_draft.push(NotifyRule {
            id: config::new_session_id(),
            from_bot_id: source_id,
            to_bot_id: if is_me {
                String::new()
            } else {
                target_id.clone()
            },
            to_me_id: if is_me { target_id } else { String::new() },
            template,
            enabled: true,
            trigger_keyword: String::new(),
            stop_keyword: String::new(),
        });
        self.notify_inputs.push(input);
        self.notify_trigger_inputs.push(trigger_input);
        self.notify_stop_inputs.push(stop_input);
        self.notify_target_menu = None;
        self.mark_dirty(cx);
    }

    /// 删除指定下标的通知规则。
    /// Removes the notification rule at index.
    fn remove_notify_rule(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.notify_draft.len() {
            return;
        }
        self.notify_target_menu = None;
        self.notify_draft.remove(index);
        if index < self.notify_inputs.len() {
            self.notify_inputs.remove(index);
        }
        if index < self.notify_trigger_inputs.len() {
            self.notify_trigger_inputs.remove(index);
        }
        if index < self.notify_stop_inputs.len() {
            self.notify_stop_inputs.remove(index);
        }
        self.mark_dirty(cx);
    }

    /// 切换通知规则的启用状态。
    /// Toggles whether the notification rule at index is enabled.
    fn toggle_notify_rule(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(rule) = self.notify_draft.get_mut(index) else {
            return;
        };
        rule.enabled = !rule.enabled;
        self.mark_dirty(cx);
    }

    /// 启动失败时补写一对失败的用户 / 助手消息。
    /// Appends a failed user / assistant pair when a prompt could not be launched.
    fn push_failed_prompt(&mut self, bot_index: usize, prompt: String, detail: String) {
        let Some(history) = self.histories.get_mut(bot_index) else {
            return;
        };
        Self::trim_history(history, 2);
        history.push(Message::user(prompt));
        let mut message = Message::assistant_done(detail.clone(), &detail);
        message.status = RunStatus::Failed;
        history.push(message);
        self.persist_histories();
    }

    /// 机器人成功完成后按规则排队后续通知。
    /// Queues follow-up notifications after bot_index finished successfully.
    fn enqueue_notify_for(
        &mut self,
        bot_index: usize,
        msg_idx: usize,
        chain_used: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        if chain_used.len() >= config::NOTIFY_MAX_CHAIN {
            return;
        }
        let Some(source) = self.bots.get(bot_index) else {
            return;
        };
        let source_id = source.id.clone();
        let source_name = source.name.clone();
        let task = if msg_idx > 0 {
            self.histories
                .get(bot_index)
                .and_then(|history| history.get(msg_idx - 1))
                .map(|message| message.content.clone())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let Some(message) = self
            .histories
            .get(bot_index)
            .and_then(|history| history.get(msg_idx))
        else {
            return;
        };
        let result = if message.content.trim().is_empty() {
            format!("[{}]", message.detail)
        } else {
            message.content.clone()
        };
        let detail = message.detail.clone();
        let rules: Vec<NotifyRule> = self
            .notify_rules
            .iter()
            .filter(|rule| {
                rule.enabled
                    && rule.from_bot_id == source_id
                    && !chain_used.contains(&rule.id)
                    && (!rule.to_bot_id.trim().is_empty() || !rule.to_me_id.trim().is_empty())
            })
            .cloned()
            .collect();
        // Rules whose stop condition matched: skip only this single
        // notification; the rule stays enabled so later runs are judged again
        // on their own results.
        let mut stopped: Vec<(String, String)> = Vec::new();
        let mut untriggered: Vec<(String, String)> = Vec::new();
        for rule in rules {
            if !rule.to_me_id.trim().is_empty() {
                let Some(role) = self
                    .me_roles
                    .iter()
                    .find(|role| role.id == rule.to_me_id)
                    .cloned()
                else {
                    continue;
                };
                if let Some(keyword) = config::match_notify_stop(&rule.stop_keyword, &result) {
                    stopped.push((role.name.clone(), keyword));
                    continue;
                }
                if !config::notify_trigger_matches(&rule.trigger_keyword, &result) {
                    untriggered.push((role.name.clone(), rule.trigger_keyword.clone()));
                    continue;
                }
                let Some(group) = self
                    .groups
                    .iter()
                    .find(|group| group.id == role.group_id)
                    .cloned()
                else {
                    continue;
                };
                let prompt = config::render_notify_message(
                    &rule.template,
                    &source_name,
                    &role.name,
                    &task,
                    &result,
                    &detail,
                );
                if prompt.trim().is_empty() {
                    continue;
                }
                let mut chain = chain_used.clone();
                chain.push(rule.id.clone());
                if chain.len() <= config::NOTIFY_MAX_CHAIN {
                    self.dispatch_group_message_as_me(
                        &group,
                        prompt.clone(),
                        &source_id,
                        chain,
                        cx,
                    );
                }
                if role.webhook_enabled && !role.webhook_url.trim().is_empty() {
                    let payload = webhook::build_payload(
                        &role.id,
                        &group.id,
                        &group.name,
                        &source_name,
                        &task,
                        &result,
                        &prompt,
                    );
                    webhook::send_async(&role.webhook_url, payload);
                }
                continue;
            }
            let Some(target) = self.bots.iter().find(|bot| bot.id == rule.to_bot_id) else {
                continue;
            };
            if target.id == source_id {
                continue;
            }
            if let Some(keyword) = config::match_notify_stop(&rule.stop_keyword, &result) {
                stopped.push((target.name.clone(), keyword));
                continue;
            }
            if !config::notify_trigger_matches(&rule.trigger_keyword, &result) {
                untriggered.push((target.name.clone(), rule.trigger_keyword.clone()));
                continue;
            }
            let prompt = config::render_notify_message(
                &rule.template,
                &source_name,
                &target.name,
                &task,
                &result,
                &detail,
            );
            if prompt.trim().is_empty() {
                continue;
            }
            let mut used = chain_used.clone();
            used.push(rule.id.clone());
            let record = tasks::enqueue(
                &mut self.tasks,
                tasks::NewTask {
                    bot_id: target.id.clone(),
                    bot_name: target.name.clone(),
                    prompt: prompt.clone(),
                    speaker: format!("通知 · {}", source_name),
                    source: tasks::TaskSource::Notify,
                    chain_used: used.clone(),
                    max_retries: 0,
                },
            );
            self.notify_queue.push_back(NotifyJob {
                task_id: record.id,
                target_bot_id: target.id.clone(),
                source_name: source_name.clone(),
                prompt,
                chain_used: used,
            });
        }
        if !self.notify_queue.is_empty() {
            self.persist_tasks();
        }
        if !stopped.is_empty() {
            let notes: Vec<String> = stopped
                .iter()
                .map(|(target_name, keyword)| {
                    trf!("「{} → {}」命中停止关键词「{}」，本次不通知该目标（规则保持启用，后续对话仍按规则判断）", source_name, target_name, keyword)
                })
                .collect();
            let message = trf!("本次通知已跳过：{}", notes.join("；"));
            if bot_index == self.selected {
                self.composer_notice = Some(message.clone());
            }
            append_warning(&mut self.config_warning, message);
        }
        if !untriggered.is_empty() {
            let notes: Vec<String> = untriggered
                .iter()
                .map(|(target_name, keywords)| {
                    trf!(
                        "「{} → {}」未命中触发条件「{}」，本次不通知（规则保持启用）",
                        source_name,
                        target_name,
                        keywords
                    )
                })
                .collect();
            let message = trf!("本次通知未触发：{}", notes.join("；"));
            if bot_index == self.selected {
                self.composer_notice = Some(message.clone());
            }
            append_warning(&mut self.config_warning, message);
        }
    }

    /// 为当前空闲的目标机器人启动下一条排队的通知（各机器人可并行独立运行）。
    /// Starts the next queued notification for any idle target bot (bots run independently).
    fn pump_notify_queue(&mut self, cx: &mut Context<Self>) {
        let mut cursor = 0;
        while cursor < self.notify_queue.len() {
            let Some(index) = self
                .bots
                .iter()
                .position(|bot| bot.id == self.notify_queue[cursor].target_bot_id)
            else {
                let Some(front) = self.notify_queue.remove(cursor) else {
                    break;
                };
                tasks::finish_by_id(
                    &mut self.tasks,
                    &front.task_id,
                    tasks::TaskStatus::Failed,
                    "目标机器人不存在",
                );
                self.persist_tasks();
                continue;
            };
            if self.bot_busy(index) {
                cursor += 1;
                continue;
            }
            let Some(job) = self.notify_queue.remove(cursor) else {
                break;
            };
            if self.clear_choice == Some(index) {
                self.clear_choice = None;
            }
            let speaker = format!("通知 · {}", job.source_name);
            if let Err(err) = self.launch_run(
                index,
                RunSubmission {
                    prompt: job.prompt.clone(),
                    speaker,
                    chain_used: job.chain_used.clone(),
                    memory_refs: Vec::new(),
                    task_id: Some(job.task_id.clone()),
                    group_context: String::new(),
                },
                cx,
            ) {
                tasks::finish_by_id(
                    &mut self.tasks,
                    &job.task_id,
                    tasks::TaskStatus::Failed,
                    &err,
                );
                self.persist_tasks();
                self.push_failed_prompt(index, job.prompt, trf!("通知任务未能启动：{}", err));
            }
        }
        cx.notify();
    }

    /// 打开指定群聊的微信群聊页并加载其 Markdown 记录。
    /// Opens the WeChat-style group chat for a group and loads its transcript.
    /// 把当前群聊「我」的名称与 webhook 地址装入设置弹窗输入框。
    /// Loads the current group's "Me" fields into the settings modal inputs.
    fn sync_me_role_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(role) = self
            .group_chat_view
            .as_ref()
            .and_then(|view| config::me_role_for_group(&self.me_roles, &view.group_id))
            .cloned()
        {
            let name = config::clean_me_role_name(&role.name);
            let url = role.webhook_url.clone();
            self.me_name_input
                .update(cx, |input, cx| input.set_text(&name, window, cx));
            self.me_webhook_url_input
                .update(cx, |input, cx| input.set_text(&url, window, cx));
        }
    }

    /// 打开或关闭当前群聊「我」的设置弹窗。
    /// Opens or closes the settings modal for the current group's "Me".
    fn toggle_me_role_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.me_role_settings_open = !self.me_role_settings_open;
        if self.me_role_settings_open {
            self.sync_me_role_inputs(window, cx);
        }
        cx.notify();
    }

    /// 关闭「我」设置弹窗。
    /// Closes the "Me" settings modal.
    fn close_me_role_settings(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.me_role_settings_open = false;
        self.me_queue_delete_armed = None;
        cx.notify();
    }

    /// 切换当前群聊「我」是否支持 webhook。
    /// Toggles webhook support for the current group's "Me".
    fn toggle_me_webhook(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(group_id) = self
            .group_chat_view
            .as_ref()
            .map(|view| view.group_id.clone())
        else {
            return;
        };
        let Some(role) = self
            .me_roles
            .iter_mut()
            .find(|role| role.group_id == group_id)
        else {
            return;
        };
        if !role.webhook_enabled {
            let raw = self.me_webhook_url_input.read(cx).text().trim().to_string();
            match config::validate_webhook_url(&raw) {
                Ok(url) if !url.is_empty() => {
                    role.webhook_url = url;
                    role.webhook_enabled = true;
                }
                _ => {
                    self.composer_error = Some(
                        i18n::t(
                            "请先填写有效的 webhook 地址（http:// 或 https://），再开启 webhook。",
                        )
                        .to_string(),
                    );
                    cx.notify();
                    return;
                }
            }
        } else {
            role.webhook_enabled = false;
        }
        self.composer_error = None;
        self.persist_me_roles();
        cx.notify();
    }

    /// 切换当前群聊「我」是否允许通过本机入站 webhook 接收外部消息。
    /// Toggles inbound webhook reception for the current group's "Me".
    fn toggle_me_inbound_webhook(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(group_id) = self
            .group_chat_view
            .as_ref()
            .map(|view| view.group_id.clone())
        else {
            return;
        };
        let Some(role) = self
            .me_roles
            .iter_mut()
            .find(|role| role.group_id == group_id)
        else {
            return;
        };
        role.inbound_enabled = !role.inbound_enabled;
        self.composer_error = None;
        self.persist_me_roles();
        cx.notify();
    }

    /// 重置当前群聊「我」的入站 webhook 令牌，使旧地址立即失效。
    /// Regenerates the inbound webhook token for the current group's "Me".
    fn reset_me_inbound_token(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(group_id) = self
            .group_chat_view
            .as_ref()
            .map(|view| view.group_id.clone())
        else {
            return;
        };
        let Some(role) = self
            .me_roles
            .iter_mut()
            .find(|role| role.group_id == group_id)
        else {
            return;
        };
        role.inbound_token = config::clean_inbound_token("");
        self.persist_me_roles();
        self.composer_notice = Some(i18n::t("已重置入站 Webhook 令牌。").to_string());
        cx.notify();
    }

    /// 复制当前群聊「我」的入站 webhook 地址到剪贴板。
    /// Copies the inbound webhook URL of the current group's "Me" to the clipboard.
    fn copy_me_inbound_url(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(role) = self
            .group_chat_view
            .as_ref()
            .and_then(|view| config::me_role_for_group(&self.me_roles, &view.group_id))
        else {
            return;
        };
        let url = config::me_inbound_url(webhook::inbound_port(), role);
        cx.write_to_clipboard(ClipboardItem::new_string(url));
        self.composer_notice = Some(i18n::t("已复制入站 Webhook 地址。").to_string());
        cx.notify();
    }

    /// 保存当前群聊「我」的显示名与 webhook 地址并关闭弹窗。
    /// Saves the current group's "Me" name and webhook URL, then closes the modal.
    fn save_me_role_settings(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(group_id) = self
            .group_chat_view
            .as_ref()
            .map(|view| view.group_id.clone())
        else {
            return;
        };
        let name = config::clean_me_role_name(self.me_name_input.read(cx).text());
        let raw = self.me_webhook_url_input.read(cx).text().trim().to_string();
        let url = match config::validate_webhook_url(&raw) {
            Ok(url) => url,
            Err(err) => {
                self.composer_error = Some(err);
                cx.notify();
                return;
            }
        };
        let Some(role) = self
            .me_roles
            .iter_mut()
            .find(|role| role.group_id == group_id)
        else {
            return;
        };
        role.name = name;
        role.webhook_url = url;
        if role.webhook_url.is_empty() {
            role.webhook_enabled = false;
        }
        self.persist_me_roles();
        self.me_role_settings_open = false;
        self.composer_error = None;
        self.composer_notice = Some(i18n::t("已保存「我」的设置。").to_string());
        cx.notify();
    }

    /// 持久化「我」配置到 bots.json。
    /// Persists "Me" settings into bots.json.
    fn persist_me_roles(&mut self) {
        let result = config::config_dir().and_then(|dir| config::save_to(&dir, &self.snapshot()));
        if let Err(err) = result {
            append_warning(
                &mut self.config_warning,
                trf!("保存「我」配置失败：{}", err),
            );
        }
    }

    fn open_group_chat(&mut self, group_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.groups.iter().find(|g| g.id == group_id).cloned() else {
            return;
        };
        self.user_action(format!("打开群聊「{}」", group.name));
        self.save_composer_draft(cx);
        self.view = View::GroupChat;
        self.clear_choice = None;
        self.composer_error = None;
        self.composer_notice = None;
        self.group_chat_follow = true;
        self.group_chat_scroll_pending = false;
        self.group_chat_copied = None;
        self.load_group_chat(&group, true);
        self.me_role_settings_open = false;
        self.group_manage_open = false;
        self.group_manage_notice = None;
        self.group_manage_error = None;
        self.sync_me_role_inputs(window, cx);
        self.load_composer_draft(window, cx);
        self.focus_prompt(window, cx);
        cx.notify();
    }

    /// 从群聊成员条点击机器人：保存当前群聊草稿并切换到该机器人的对话页。
    /// Opens the chat dialog of one group member from the member strip, saving the group draft first.
    fn open_bot_chat_from_group(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index >= self.bots.len() {
            return;
        }
        self.save_composer_draft(cx);
        self.select_bot(index, window, cx);
        self.load_composer_draft(window, cx);
        self.focus_prompt(window, cx);
    }

    /// 加载群聊记录缓存。
    /// Loads the cached Markdown transcript for a group.
    fn load_group_chat(&mut self, group: &Group, scroll_bottom: bool) {
        let (path, text, truncated, error) = match config::chat_dir() {
            Ok(root) => {
                let path = config::group_chat_path(&root, &group.name).ok();
                match config::read_group_chat(&root, &group.name) {
                    Ok((text, truncated)) => (path, text, truncated, None),
                    Err(err) => (path, String::new(), false, Some(err)),
                }
            }
            Err(err) => (None, String::new(), false, Some(err)),
        };
        let stamp = path.as_deref().and_then(transcript_file_stamp);
        let messages = if error.is_none() {
            Self::parse_group_messages(&text)
        } else {
            Vec::new()
        };
        self.group_chat_view = Some(GroupChatView {
            group_id: group.id.clone(),
            group_name: group.name.clone(),
            path,
            text,
            messages,
            stamp,
            truncated,
            error,
        });
        if scroll_bottom {
            self.group_chat_scroll_pending = true;
            self.group_chat_scroll.scroll_to_bottom();
        }
    }

    /// 群聊成员写入时刷新正在展示的群聊记录；自动跟随时锁定到最新消息，否则保持用户当前位置。
    /// Keeps the displayed transcript fresh and pinned to the latest message.
    fn refresh_group_chat_view_if_current(&mut self, group_id: &str) {
        let current = self
            .group_chat_view
            .as_ref()
            .is_some_and(|view| view.group_id == group_id);
        if current && let Some(group) = self.groups.iter().find(|g| g.id == group_id).cloned() {
            let follow = self.group_chat_follow;
            self.load_group_chat(&group, follow);
        }
    }

    /// 200ms 轮询群聊记录文件：先用文件指纹跳过未变化的读取；内容有变化立即刷新，自动跟随时滚到底部；
    /// 用户拖动滚动条 / 上滚后暂停强制贴底并显示回到底部箭头，点击箭头恢复跟随。
    /// Polls the group transcript every 200ms via a metadata stamp; auto-scrolls only while following and pauses when the user scrolls away.
    fn poll_group_chat_freshness(&mut self, cx: &mut Context<Self>) {
        if self.view != View::GroupChat {
            return;
        }
        let Some(view) = self.group_chat_view.as_ref() else {
            return;
        };
        let stamp = view.path.as_deref().and_then(transcript_file_stamp);
        let unchanged = stamp == view.stamp;
        // 先检测用户是否已拖动滚动条 / 上滚离开底部，再决定本轮是否刷底，避免与用户滚动打架。
        self.pin_group_chat_bottom(cx);
        if unchanged {
            return;
        }
        let Some(view) = self.group_chat_view.as_ref() else {
            return;
        };
        let group_id = view.group_id.clone();
        let Some(group) = self
            .groups
            .iter()
            .find(|group| group.id == group_id)
            .cloned()
        else {
            return;
        };
        let Ok(root) = config::chat_dir() else {
            return;
        };
        let (text, truncated, error) = match config::read_group_chat(&root, &group.name) {
            Ok((text, truncated)) => (text, truncated, None),
            Err(err) => (String::new(), false, Some(err)),
        };
        let changed = self.group_chat_view.as_ref().is_some_and(|view| {
            view.text != text || view.truncated != truncated || view.error != error
        });
        if changed {
            let messages = if error.is_none() {
                Self::parse_group_messages(&text)
            } else {
                Vec::new()
            };
            self.group_chat_view = Some(GroupChatView {
                group_id: group.id.clone(),
                group_name: group.name.clone(),
                path: config::group_chat_path(&root, &group.name).ok(),
                text,
                messages,
                stamp,
                truncated,
                error,
            });
            if self.group_chat_follow {
                self.group_chat_scroll_pending = true;
                self.group_chat_scroll.scroll_to_bottom();
            }
            cx.notify();
            return;
        }
        // 文件已变但展示内容一致（例如截断区间外的变化）：只更新指纹并保持贴底。
        if let Some(view) = self.group_chat_view.as_mut() {
            view.stamp = stamp;
        }
        self.pin_group_chat_bottom(cx);
    }

    /// 自动跟随时检测用户是否拖动滚动条 / 上滚离开底部；离开则关闭强制贴底并显示回到底部箭头。
    /// Detects when the user scrolls away from the bottom while following and pauses auto-scroll.
    fn pin_group_chat_bottom(&mut self, cx: &mut Context<Self>) {
        if !self.group_chat_follow {
            return;
        }
        let offset = self.group_chat_scroll.offset();
        let max_offset = self.group_chat_scroll.max_offset();
        let gap = group_chat_gap_to_bottom(offset.y.to_f64() as f32, max_offset.y.to_f64() as f32);
        let at_bottom = max_offset.y <= px(1.0) || gap <= GROUP_CHAT_BOTTOM_TOLERANCE;
        if self.group_chat_scroll_pending {
            // 程序化滚底在下一帧才生效：等真正贴底后再清除，期间不视为用户滚动。
            if at_bottom {
                self.group_chat_scroll_pending = false;
            }
            return;
        }
        if !at_bottom {
            self.group_chat_follow = false;
            cx.notify();
        }
    }

    /// 复制一条群聊消息（含机器人完整回复）到剪贴板。
    /// Copies one group chat message (including full bot replies) to the clipboard.
    fn copy_group_message(&mut self, key: String, text: String, cx: &mut Context<Self>) {
        if text.is_empty() {
            return;
        }
        self.user_action("复制群聊消息");
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.group_chat_copied = Some(key);
        cx.notify();
    }

    /// 点击回到底部箭头：恢复自动跟随并滚到最新消息。
    /// Restores auto-follow and scrolls the group transcript to the latest message.
    fn jump_group_chat_to_bottom(&mut self, cx: &mut Context<Self>) {
        self.user_action("群聊回到底部并恢复自动跟随");
        self.group_chat_follow = true;
        self.group_chat_scroll_pending = true;
        self.group_chat_scroll.scroll_to_bottom();
        cx.notify();
    }

    /// 用系统默认应用打开群聊记录文件。
    /// Opens the group transcript file with the system default application.
    fn open_group_chat_externally(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("在外部打开群聊记录");
        let Some(path) = self
            .group_chat_view
            .as_ref()
            .and_then(|view| view.path.clone())
        else {
            return;
        };
        if !path.exists() {
            self.composer_notice =
                Some(i18n::t("记录文件尚未创建，发送第一条消息后会自动生成。").to_string());
            cx.notify();
            return;
        }
        match std::process::Command::new("open").arg(&path).spawn() {
            Ok(_) => {
                self.composer_notice = Some(trf!("已用系统默认应用打开 {}", path.display()));
            }
            Err(err) => self.composer_error = Some(trf!("打开记录文件失败：{}", err)),
        }
        cx.notify();
    }

    /// 创建唯一命名的微信群聊，不生成伪机器人。
    /// Creates a uniquely named group chat without creating any pseudo-bot.
    fn create_group(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.user_action(format!(
            "创建群聊：{}",
            action_summary(self.group_name_input.read(cx).text())
        ));
        let raw = self.group_name_input.read(cx).text().trim().to_string();
        let name = match config::validate_group_name(&raw, &self.groups) {
            Ok(name) => name,
            Err(err) => {
                self.create_group_error = Some(err);
                self.create_group_notice = None;
                cx.notify();
                return;
            }
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let group_id = config::new_session_id();
        let group = Group {
            id: group_id.clone(),
            name: name.clone(),
            created_at: now,
            memory_rounds: config::DEFAULT_GROUP_MEMORY_ROUNDS,
            memory_interval_secs: config::DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
        };
        self.save_composer_draft(cx);
        self.groups.push(group.clone());
        self.me_roles.push(config::make_me_role(&group_id));
        self.group_name_input
            .update(cx, |input, cx| input.set_text("", window, cx));
        self.create_group_error = None;
        self.create_group_notice = Some(trf!(
            "已创建群聊「{}」；对话记录到 ~/.isme/chat/{}.md，思维沉淀记录到 ~/.isme/memory/{}/{}.md。",
            name,
            name,
            name,
            name
        ));
        self.composer_error = None;
        self.composer_notice = None;
        self.view = View::GroupChat;
        self.load_group_chat(&group, true);
        self.load_composer_draft(window, cx);
        match config::config_dir().and_then(|dir| config::save_to(&dir, &self.snapshot())) {
            Ok(()) => self.config_warning = None,
            Err(err) => append_warning(&mut self.config_warning, trf!("保存新群聊失败：{}", err)),
        }
        self.focus_prompt(window, cx);
        cx.notify();
    }

    /// 群聊删除的两步确认开关。
    /// Two-step delete arm / disarm for a group.
    fn toggle_delete_group(
        &mut self,
        group_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action(format!(
            "删除群聊 {group_id}（{}）",
            if self.group_delete_armed.as_deref() == Some(group_id.as_str()) {
                i18n::t("确认")
            } else {
                i18n::t("待确认")
            }
        ));
        if self.group_busy(&group_id) {
            self.group_delete_armed = None;
            self.composer_error = Some(
                i18n::t("群聊内有任务正在运行或精炼，请先停止并等待结束后再删除群聊。").to_string(),
            );
            cx.notify();
            return;
        }
        let Some(group) = self.group_for_id(&group_id).cloned() else {
            return;
        };
        if self.group_delete_armed.as_deref() != Some(group_id.as_str()) {
            self.group_delete_armed = Some(group_id);
            self.composer_error = Some(trf!(
                "再次点击群聊「{}」的删除按钮，将移除该群聊、~/.isme/chat/{}.md 与 ~/.isme/memory/{}/{}.md；群内机器人会保留并回到「未加入群聊」。",
                group.name,
                group.name,
                group.name,
                group.name
            ));
            cx.notify();
            return;
        }
        self.delete_group(&group, window, cx);
    }

    /// 删除群聊与记录文件；成员机器人保留并回到「未加入群聊」。
    /// Deletes the group chat and its transcript; member bots stay intact and return to "no group".
    fn delete_group(&mut self, group: &Group, window: &mut Window, cx: &mut Context<Self>) {
        if self.group_busy(&group.id) {
            return;
        }
        let root = match config::chat_dir() {
            Ok(root) => root,
            Err(err) => {
                self.composer_error = Some(trf!("定位群聊记录目录失败：{}", err));
                return;
            }
        };
        if let Err(err) = config::delete_group_chat(&root, &group.name) {
            append_warning(
                &mut self.config_warning,
                trf!("删除群聊记录文件失败：{}", err),
            );
        }
        match group_context::groupchat_dir() {
            Ok(context_root) => {
                if let Err(err) = group_context::delete_context(&context_root, &group.name) {
                    append_warning(
                        &mut self.config_warning,
                        trf!("删除群聊思维沉淀失败：{}", err),
                    );
                }
            }
            Err(err) => append_warning(
                &mut self.config_warning,
                trf!("定位群聊思维沉淀目录失败：{}", err),
            ),
        }
        self.save_composer_draft(cx);
        let mut released = 0usize;
        for bot in &mut self.bots {
            if bot.group_id == group.id {
                bot.group_id.clear();
                released += 1;
            }
        }
        self.groups.retain(|item| item.id != group.id);
        self.me_roles.retain(|role| role.group_id != group.id);
        group_task::remove_me_items_for_group(&mut self.me_queues, &group.id);
        self.persist_me_queues();
        let live_me_ids: HashSet<String> =
            self.me_roles.iter().map(|role| role.id.clone()).collect();
        self.notify_rules
            .retain(|rule| rule.to_me_id.is_empty() || live_me_ids.contains(&rule.to_me_id));
        let now = tasks::unix_now();
        for job in &mut self.group_tasks.tasks {
            if job.group_id == group.id
                && matches!(
                    job.status,
                    group_task::GroupTaskStatus::Queued | group_task::GroupTaskStatus::Claimed
                )
            {
                job.status = group_task::GroupTaskStatus::Cancelled;
                job.finished_at = Some(now);
            }
        }
        self.persist_group_tasks();
        if self.create_group_target.as_deref() == Some(group.id.as_str()) {
            self.create_group_target = None;
        }
        self.memory_reads.remove_group(&group.id);
        self.persist_memory_reads();
        self.group_manage_open = false;
        self.group_manage_notice = None;
        self.group_manage_error = None;
        if self
            .group_chat_view
            .as_ref()
            .is_some_and(|view| view.group_id == group.id)
        {
            self.group_chat_view = None;
        }
        self.group_delete_armed = None;
        self.delete_armed = None;
        self.selected = self.selected.min(self.bots.len().saturating_sub(1));
        self.load_composer_draft(window, cx);
        self.view = View::Chat;
        self.composer_error = None;
        self.composer_notice = Some(trf!(
            "已删除群聊「{}」、~/.isme/chat/{}.md 与 ~/.isme/memory/{}/{}.md；{} 位机器人已回到「未加入群聊」。",
            group.name,
            group.name,
            group.name,
            group.name,
            released
        ));
        self.clear_choice = None;
        self.reset_workspace_for_selected(cx);
        match config::config_dir().and_then(|dir| config::save_to(&dir, &self.snapshot())) {
            Ok(()) => {}
            Err(err) => {
                append_warning(
                    &mut self.config_warning,
                    trf!("删除群聊后保存失败：{}", err),
                );
            }
        }
        cx.notify();
    }

    // ---------- Bot creation & deletion ----------

    /// 打开创建机器人页。
    /// Opens the create-bot page.
    fn open_create(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("打开新建机器人页");
        self.enter_create(window, cx);
    }

    /// 打开独立创建群聊页。
    /// Opens the standalone create-group page.
    fn open_create_group(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("打开创建群聊页");
        self.enter_create_group(cx);
    }

    /// 进入独立创建群聊页并重置表单反馈。
    /// Enters the standalone create-group page and resets form feedback.
    fn enter_create_group(&mut self, cx: &mut Context<Self>) {
        self.view = View::CreateGroup;
        self.create_group_error = None;
        self.create_group_notice = None;
        self.clear_choice = None;
        self.group_delete_armed = None;
        self.settings_status.clear();
        self.settings_error = false;
        self.delete_armed = None;
        cx.notify();
    }

    /// 关闭独立创建群聊页并返回对话。
    /// Closes the standalone create-group page and returns to chat.
    fn close_create_group(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("关闭创建群聊页");
        self.leave_create_group(window, cx);
    }

    /// 清理创建群聊页状态并返回对话。
    /// Resets the create-group page state and returns to chat.
    fn leave_create_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.view = View::Chat;
        self.create_group_error = None;
        self.create_group_notice = None;
        self.composer_notice = None;
        if !self.bots.is_empty() {
            let handle = self.prompt_input.read(cx).focus_handle();
            defer_focus(handle, window, cx);
        }
        cx.notify();
    }

    /// 打开群聊管理弹窗：查看绑定机器人并调整思维沉淀读取轮次与时间。
    /// Opens the group management modal (bound bots and memory read thresholds).
    fn open_group_manage(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self
            .group_chat_view
            .as_ref()
            .and_then(|view| self.groups.iter().find(|g| g.id == view.group_id))
            .cloned()
        else {
            return;
        };
        self.user_action(format!("查看群聊管理「{}」", group.name));
        self.me_role_settings_open = false;
        self.group_manage_notice = None;
        self.group_manage_error = None;
        self.group_memory_rounds_input.update(cx, |input, cx| {
            input.set_text(&group.memory_rounds.to_string(), window, cx)
        });
        self.group_memory_secs_input.update(cx, |input, cx| {
            input.set_text(&group.memory_interval_secs.to_string(), window, cx)
        });
        self.group_manage_open = true;
        cx.notify();
    }

    /// 关闭群聊管理弹窗。
    /// Closes the group management modal.
    fn close_group_manage(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.group_manage_open = false;
        self.group_manage_notice = None;
        self.group_manage_error = None;
        cx.notify();
    }

    /// 保存群聊管理中的思维沉淀读取轮次与时间阈值。
    /// Saves the per-group memory read round threshold and interval.
    fn save_group_manage(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(group_id) = self
            .group_chat_view
            .as_ref()
            .map(|view| view.group_id.clone())
        else {
            return;
        };
        let rounds_raw = self
            .group_memory_rounds_input
            .read(cx)
            .text()
            .trim()
            .to_string();
        let secs_raw = self
            .group_memory_secs_input
            .read(cx)
            .text()
            .trim()
            .to_string();
        let rounds = match rounds_raw.parse::<u32>() {
            Ok(value)
                if (config::MIN_GROUP_MEMORY_ROUNDS..=config::MAX_GROUP_MEMORY_ROUNDS)
                    .contains(&value) =>
            {
                value
            }
            _ => {
                self.group_manage_error = Some(trf!(
                    "轮次需为 {}–{} 的整数",
                    config::MIN_GROUP_MEMORY_ROUNDS,
                    config::MAX_GROUP_MEMORY_ROUNDS
                ));
                self.group_manage_notice = None;
                cx.notify();
                return;
            }
        };
        let secs = match secs_raw.parse::<u64>() {
            Ok(value)
                if (config::MIN_GROUP_MEMORY_INTERVAL_SECS
                    ..=config::MAX_GROUP_MEMORY_INTERVAL_SECS)
                    .contains(&value) =>
            {
                value
            }
            _ => {
                self.group_manage_error = Some(trf!(
                    "时间（秒）需为 {}–{} 的整数",
                    config::MIN_GROUP_MEMORY_INTERVAL_SECS,
                    config::MAX_GROUP_MEMORY_INTERVAL_SECS
                ));
                self.group_manage_notice = None;
                cx.notify();
                return;
            }
        };
        let Some(group) = self.groups.iter_mut().find(|group| group.id == group_id) else {
            return;
        };
        group.memory_rounds = rounds;
        group.memory_interval_secs = secs;
        match config::config_dir().and_then(|dir| config::save_to(&dir, &self.snapshot())) {
            Ok(()) => {
                self.group_manage_error = None;
                self.group_manage_notice = Some(trf!(
                    "已保存：单机器人每 {} 轮对话或每 {} 秒读取一次思维沉淀记忆。",
                    rounds,
                    secs
                ));
            }
            Err(err) => {
                self.group_manage_error = Some(trf!("保存群聊设置失败：{}", err));
                self.group_manage_notice = None;
            }
        }
        cx.notify();
    }

    /// 在群聊管理中打开某个绑定机器人的设置页。
    /// Opens a bound bot's settings page from the group management modal.
    fn manage_open_bot_settings(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.group_manage_open = false;
        self.open_settings_for(index, window, cx);
    }

    /// 将某个机器人移出当前群聊（回到「未加入群聊」）。
    /// Unbinds a bot from the current group chat.
    fn unbind_bot_from_group(
        &mut self,
        bot_id: String,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.bots.iter().position(|bot| bot.id == bot_id) else {
            return;
        };
        if self.bot_busy(index) {
            self.group_manage_error =
                Some(i18n::t("该机器人正在执行任务，请等待结束后再移出群聊。").to_string());
            self.group_manage_notice = None;
            cx.notify();
            return;
        }
        let name = self.bots[index].name.clone();
        self.bots[index].group_id.clear();
        self.user_action(format!("将机器人「{}」移出群聊", name));
        match config::config_dir().and_then(|dir| config::save_to(&dir, &self.snapshot())) {
            Ok(()) => {
                self.group_manage_error = None;
                self.group_manage_notice = Some(trf!(
                    "已将「{}」移出群聊，可在侧栏「未加入群聊」中找到。",
                    name
                ));
            }
            Err(err) => {
                self.group_manage_error = Some(trf!("移出群聊后保存失败：{}", err));
                self.group_manage_notice = None;
            }
        }
        cx.notify();
    }

    /// 在指定群聊下打开创建页。
    /// Opens the create-bot page with a preselected group.
    fn open_create_for_group(
        &mut self,
        group_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action(format!("在群聊下新建机器人（{group_id}）"));
        self.enter_create(window, cx);
        self.create_group_target = Some(group_id.to_string());
        cx.notify();
    }

    /// 进入创建页并重置表单。
    /// Enters the create-bot page and resets its form.
    fn enter_create(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_create_statuses();
        self.view = View::Create;
        self.composer_error = None;
        self.composer_notice = None;
        self.clear_choice = None;
        self.group_delete_armed = None;
        self.settings_status.clear();
        self.settings_error = false;
        self.delete_armed = None;
        if self
            .create_group_target
            .as_deref()
            .is_some_and(|id| !self.groups.iter().any(|group| group.id == id))
        {
            self.create_group_target = None;
        }
        cx.notify();
    }

    /// 离开创建页。
    /// Leaves the create-bot page.
    fn close_create(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("关闭新建机器人页");
        self.leave_create(window, cx);
    }

    /// 清理创建页状态。
    /// Resets the create-page form state.
    fn leave_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.view = View::Chat;
        self.composer_notice = None;
        if !self.bots.is_empty() {
            let handle = self.prompt_input.read(cx).focus_handle();
            defer_focus(handle, window, cx);
        }
        cx.notify();
    }

    /// 为所选 CLI 创建机器人，立即保存并打开其设置页。
    /// Creates a new bot for the chosen CLI, persists it immediately and opens its settings page.
    fn create_bot(&mut self, provider: Provider, window: &mut Window, cx: &mut Context<Self>) {
        self.create_bot_with_spec(provider, None, window, cx);
    }

    /// 创建机器人；自定义 CLI 时绑定对应的声明 ID 与命令。
    /// Creates a bot, binding the custom CLI id and command when applicable.
    fn create_bot_with_spec(
        &mut self,
        provider: Provider,
        custom_spec: Option<&custom_cli::CustomCliSpec>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action(format!("创建机器人（{}）", provider.label()));
        let mut bot = BotConfig::default_for(provider);
        if let Some(spec) = custom_spec {
            bot.custom_cli_id = spec.id.clone();
            bot.command = spec.command.clone();
            let mut candidate = spec.name.clone();
            let mut suffix = 2;
            while self
                .bots
                .iter()
                .any(|item| item.name.to_lowercase() == candidate.to_lowercase())
            {
                candidate = format!("{} {}", spec.name, suffix);
                suffix += 1;
            }
            bot.name = candidate;
        } else {
            bot.name = config::unique_default_name(&self.bots, provider);
        }
        bot.group_id = self.create_group_target.clone().unwrap_or_default();
        let index = self.bots.len();
        self.save_composer_draft(cx);
        self.statuses
            .push(runner::detect(bot.provider, &bot.command));
        let bot_id = bot.id.clone();
        self.bots.push(bot);
        self.histories.push(Vec::new());
        self.active.push(None);
        self.preparing.push(None);
        self.distill.push(None);
        self.chat_skill_off.push(BTreeSet::new());
        let transcript_handle = ScrollHandle::new();
        transcript_handle.scroll_to_bottom();
        self.transcript_scrolls
            .insert(bot_id.clone(), transcript_handle);
        let thinking_handle = ScrollHandle::new();
        thinking_handle.scroll_to_bottom();
        self.thinking_scrolls.insert(bot_id, thinking_handle);
        self.selected = index;
        self.load_composer_draft(window, cx);
        self.banner_copied = false;
        self.composer_error = None;
        self.reset_workspace_for_selected(cx);
        self.enter_settings(window, cx);
        let saved = config::config_dir().and_then(|dir| config::save_to(&dir, &self.snapshot()));
        match saved {
            Ok(()) => {
                self.config_warning = None;
                self.settings_status =
                    i18n::t("已创建机器人并保存到 bots.json；可按需修改后再次保存。").to_string();
                self.settings_error = false;
            }
            Err(err) => {
                self.config_warning = Some(trf!("新机器人未能写入磁盘：{}", err));
                self.settings_status = trf!("机器人已在当前会话创建，但保存到磁盘失败：{}", err);
                self.settings_error = true;
            }
        }
        self.refresh_statuses();
        cx.notify();
    }

    /// 把自定义 CLI 声明写入 custom_clis.json。
    /// Persists custom CLI specifications to custom_clis.json.
    fn persist_custom_clis(&mut self) {
        let Ok(dir) = config::config_dir() else {
            return;
        };
        if let Err(err) = custom_cli::save_custom_clis(&dir, &self.custom_clis) {
            append_warning(
                &mut self.config_warning,
                trf!("保存自定义 CLI 失败：{}", err),
            );
        }
    }

    /// 从创建页表单新增一条自定义 CLI 声明。
    /// Adds a custom CLI specification from the create page form.
    fn add_custom_cli(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.custom_name_input.read(cx).text().trim().to_string();
        let command = self.custom_command_input.read(cx).text().trim().to_string();
        let template = self
            .custom_template_input
            .read(cx)
            .text()
            .trim()
            .to_string();
        let model_flag = self
            .custom_model_flag_input
            .read(cx)
            .text()
            .trim()
            .to_string();
        let spec = custom_cli::CustomCliSpec {
            id: config::new_session_id(),
            name,
            command,
            args_template: template,
            prompt_mode: if self.custom_prompt_stdin {
                custom_cli::PromptMode::Stdin
            } else {
                custom_cli::PromptMode::Arg
            },
            model_flag: if self.custom_supports_model {
                model_flag
            } else {
                String::new()
            },
            system_prompt_flag: "--append-system-prompt".to_string(),
            max_turns_flag: "--max-turns".to_string(),
            supports_model: self.custom_supports_model,
            supports_system_prompt: self.custom_supports_system_prompt,
            supports_max_turns: self.custom_supports_max_turns,
            created_at: tasks::unix_now(),
        };
        if let Err(err) = custom_cli::validate_spec(&spec) {
            self.config_warning = Some(err);
            cx.notify();
            return;
        }
        if let Err(err) = runner::split_args(&spec.args_template) {
            self.config_warning = Some(trf!("参数模板格式错误：{}", err));
            cx.notify();
            return;
        }
        self.custom_clis.specs.push(spec);
        self.persist_custom_clis();
        self.custom_name_input
            .update(cx, |input, cx| input.set_text("", window, cx));
        self.custom_command_input
            .update(cx, |input, cx| input.set_text("", window, cx));
        self.config_warning = None;
        cx.notify();
    }

    /// 删除一条自定义 CLI 声明。
    /// Removes one custom CLI specification.
    fn remove_custom_cli(&mut self, id: &str) {
        self.custom_clis.specs.retain(|spec| spec.id != id);
        self.persist_custom_clis();
    }

    /// 基于一条自定义 CLI 声明创建机器人。
    /// Creates a bot backed by a custom CLI specification.
    fn create_custom_bot(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(spec) = self
            .custom_clis
            .specs
            .iter()
            .find(|item| item.id == id)
            .cloned()
        else {
            return;
        };
        self.create_bot_with_spec(Provider::Custom, Some(&spec), window, cx);
    }

    /// 侧栏删除按钮：启动两步删除。
    /// Sidebar delete button: starts the two-step delete for the selected bot.
    fn request_delete_bot(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_delete(None, window, cx);
    }

    /// 侧栏与设置页共用的两步删除逻辑。
    /// Two-step delete shared by the sidebar button and the settings footer.
    fn toggle_delete(
        &mut self,
        target: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delete_log_index = target.unwrap_or(self.selected);
        let delete_log_armed = self.delete_armed == Some(delete_log_index);
        self.user_action(format!(
            "删除机器人「{}」（{}）",
            self.bots
                .get(delete_log_index)
                .map(|bot| bot.name.as_str())
                .unwrap_or("无"),
            if delete_log_armed {
                i18n::t("确认")
            } else {
                i18n::t("待确认")
            }
        ));
        let from_sidebar = target.is_some();
        let index = target.unwrap_or(self.selected);
        if self.bots.is_empty() || index >= self.bots.len() {
            return;
        }
        if self.bot_busy(index) {
            self.delete_armed = None;
            let busy_running = self.active.get(index).is_some_and(|slot| slot.is_some())
                || self.preparing.get(index).is_some_and(|slot| slot.is_some());
            let reason = if busy_running {
                i18n::t("该机器人有任务正在运行，请先停止并等待结束后再删除机器人。")
            } else {
                i18n::t("该机器人正在把对话精炼为 Skill，请等待完成或取消后再删除机器人。")
            };
            self.settings_status = reason.to_string();
            self.settings_error = true;
            if from_sidebar {
                self.composer_error = Some(reason.to_string());
            }
            cx.notify();
            return;
        }
        if self.delete_armed != Some(index) {
            self.delete_armed = Some(index);
            let prompt = trf!(
                "再次点击“{}”将移除「{}」、它的聊天记录、任务队列中的所有相关任务以及检查点与回滚快照。",
                if from_sidebar {
                    i18n::t("确认")
                } else {
                    i18n::t("确认删除")
                },
                self.bots[index].name
            );
            self.settings_status = prompt.clone();
            self.settings_error = true;
            if from_sidebar {
                self.composer_error = Some(prompt);
            }
            cx.notify();
            return;
        }
        self.delete_selected_bot(index, window, cx);
    }

    /// 删除机器人及其历史、思考、通知规则、全部相关任务与检查点快照。
    /// Removes the bot, its histories, thinking, notification rules, related tasks and checkpoints.
    fn delete_selected_bot(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.bots.is_empty() {
            return;
        }
        let index = index.min(self.bots.len() - 1);
        if self.bot_busy(index) {
            return;
        }
        self.save_composer_draft(cx);
        let removed_id = self.bots.remove(index).id;
        self.notify_rules
            .retain(|rule| rule.from_bot_id != removed_id && rule.to_bot_id != removed_id);
        let removed_task_ids: std::collections::BTreeSet<String> =
            tasks::remove_for_bot(&mut self.tasks, &removed_id)
                .into_iter()
                .collect();
        self.notify_queue.retain(|job| {
            job.target_bot_id != removed_id && !removed_task_ids.contains(&job.task_id)
        });
        group_task::remove_for_bot_and_tasks(&mut self.group_tasks, &removed_id, &removed_task_ids);
        self.memory_reads.remove_bot(&removed_id);
        self.persist_memory_reads();
        self.schedules
            .schedules
            .retain(|schedule| schedule.bot_id != removed_id);
        self.schedule_draft_bot = self
            .schedule_draft_bot
            .min(self.bots.len().saturating_sub(1));
        let (removed_checkpoint_ids, checkpoint_errors) =
            checkpoint::remove_for_bot(&mut self.checkpoints, &removed_id);
        if !removed_checkpoint_ids.is_empty() {
            let removed_checkpoints: std::collections::BTreeSet<String> =
                removed_checkpoint_ids.into_iter().collect();
            if self
                .checkpoint_armed
                .as_deref()
                .is_some_and(|id| removed_checkpoints.contains(id))
            {
                self.checkpoint_armed = None;
            }
            if self
                .checkpoint_delete_armed
                .as_deref()
                .is_some_and(|id| removed_checkpoints.contains(id))
            {
                self.checkpoint_delete_armed = None;
            }
            self.persist_checkpoints();
        }
        self.persist_tasks();
        self.persist_group_tasks();
        self.persist_schedules();
        self.chat_memory_on.remove(&removed_id);
        self.chat_memory_checked.remove(&removed_id);
        self.chat_memory_open.remove(&removed_id);
        self.thinking.remove(&removed_id);
        self.transcript_scrolls.remove(&removed_id);
        self.thinking_scrolls.remove(&removed_id);
        self.composer_drafts.remove(&removed_id);
        self.thinking_copied = None;
        self.user_copied = None;
        self.assistant_copied = None;
        self.assistant_log_copied = None;
        self.statuses.remove(index);
        self.histories.remove(index);
        self.active.remove(index);
        self.preparing.remove(index);
        self.distill.remove(index);
        if index < self.chat_skill_off.len() {
            self.chat_skill_off.remove(index);
        }
        self.selected = if self.bots.is_empty() {
            0
        } else {
            index.min(self.bots.len() - 1)
        };
        self.workspace_override = match self.workspace_override.take() {
            Some((idx, _path)) if idx == index => None,
            Some((idx, path)) if idx > index => Some((idx - 1, path)),
            other => other,
        };
        self.delete_armed = None;
        self.settings_status.clear();
        self.settings_error = false;
        self.banner_copied = false;
        self.composer_error = None;
        self.composer_notice = None;
        self.clear_choice = None;
        self.load_composer_draft(window, cx);
        self.view = View::Chat;
        self.reset_workspace_for_selected(cx);
        let saved = config::config_dir().and_then(|dir| config::save_to(&dir, &self.snapshot()));
        match saved {
            Ok(()) => {
                self.config_warning = None;
            }
            Err(err) => {
                self.config_warning = Some(trf!("删除机器人后写入磁盘失败：{}", err));
                self.composer_error = Some(trf!("已删除机器人，但保存到磁盘失败：{}", err));
            }
        }
        for err in checkpoint_errors {
            append_warning(
                &mut self.config_warning,
                trf!("删除检查点快照失败：{}", err),
            );
        }
        self.persist_histories();
        self.persist_thinking();
        self.refresh_statuses();
        if !self.bots.is_empty() {
            let handle = self.prompt_input.read(cx).focus_handle();
            defer_focus(handle, window, cx);
        }
        cx.notify();
    }

    // ---------- Settings actions ----------

    /// 把选中机器人的字段同步到设置表单。
    /// Loads the selected bot's fields into the settings form inputs.
    fn sync_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.draft.clone();
        let timeout_text = draft.timeout_secs.to_string();
        let pairs: [(&Entity<TextInput>, &str); 16] = [
            (&self.fields.name, &draft.name),
            (&self.fields.avatar, &draft.avatar),
            (&self.fields.command, &draft.command),
            (&self.fields.cwd, &draft.cwd),
            (&self.fields.env, &draft.env),
            (&self.fields.extra_args, &draft.extra_args),
            (&self.fields.tools_allow, &draft.tools_allow),
            (&self.fields.tools_deny, &draft.tools_deny),
            (&self.fields.system_prompt, &draft.system_prompt),
            (&self.fields.role, &draft.role),
            (&self.fields.max_turns, &draft.max_turns),
            (&self.fields.timeout_secs, &timeout_text),
            (&self.fields.ssh_host, &draft.ssh_host),
            (&self.fields.ssh_port, &draft.ssh_port),
            (&self.fields.ssh_key, &draft.ssh_key),
            (&self.fields.ssh_extra_args, &draft.ssh_extra_args),
        ];
        for (input, value) in pairs {
            input.update(cx, |input, cx| input.set_text(value, window, cx));
        }
    }

    /// 打开指定机器人的设置页（头像入口）。
    /// Opens the settings page for the bot at index (used by avatars in the sidebar, rail and chat header).
    fn open_settings_for(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.user_action(format!(
            "打开机器人「{}」设置",
            self.bots
                .get(index)
                .map(|bot| bot.name.as_str())
                .unwrap_or("未知")
        ));
        if index >= self.bots.len() {
            return;
        }
        self.select_bot(index, window, cx);
        self.enter_settings(window, cx);
    }

    /// 进入设置页并准备草稿状态。
    /// Enters the settings view and prepares the draft state.
    fn enter_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bots.is_empty() {
            return;
        }
        self.settings_boss = false;
        self.selected = self.selected.min(self.bots.len() - 1);
        self.draft = self.bots[self.selected].clone();
        self.model_menu_open = false;
        self.model_scroll.set_offset(point(px(0.0), px(0.0)));
        self.refresh_model_options();
        self.sync_fields(window, cx);
        self.sync_notify_draft(window, cx);
        self.view = View::Settings;
        self.settings_status.clear();
        self.settings_error = false;
        self.delete_armed = None;
        self.composer_error = None;
        self.clear_choice = None;
        self.settings_scroll.set_offset(point(px(0.0), px(0.0)));
        self.composer_notice = None;
        let handle = self.fields.name.read(cx).focus_handle();
        defer_focus(handle, window, cx);
        cx.notify();
    }

    /// 关闭设置页（不保存）。
    /// Leaves the settings view without applying the draft.
    fn close_settings(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("关闭机器人设置");
        self.leave_settings(window, cx);
    }

    /// 清理设置页状态并返回聊天。
    /// Resets settings-page state and returns to chat.
    fn leave_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_boss {
            self.settings_boss = false;
            self.enter_boss(window, cx);
            return;
        }
        self.view = View::Chat;
        self.model_menu_open = false;
        self.settings_status.clear();
        self.settings_error = false;
        self.delete_armed = None;
        self.composer_notice = None;
        self.clear_choice = None;
        if !self.bots.is_empty() {
            let handle = self.prompt_input.read(cx).focus_handle();
            defer_focus(handle, window, cx);
        }
        cx.notify();
    }

    /// 把设置草稿重置为机器人已保存配置。
    /// Resets the settings draft back to the saved bot config.
    fn reset_settings(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("重置机器人设置为默认值");
        self.restore_defaults(window, cx);
    }

    /// 把设置表单填入默认值。
    /// Fills the settings form with default values.
    fn restore_defaults(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_boss {
            let mut draft = BotConfig::default_for(self.draft.provider);
            draft.name = i18n::t("展示自我").to_string();
            draft.id = if self.draft.id.trim().is_empty() {
                config::new_session_id()
            } else {
                self.draft.id.clone()
            };
            draft.skill_ids = Some(Vec::new());
            self.draft = draft;
            self.model_menu_open = false;
            self.refresh_model_options();
            self.sync_fields(window, cx);
            self.settings_status =
                i18n::t("已填入默认值，点击“保存模块机器人”后生效。").to_string();
            self.settings_error = false;
            self.delete_armed = None;
            cx.notify();
            return;
        }
        if self.bots.is_empty() {
            return;
        }
        let provider = self.bots[self.selected].provider;
        let mut draft = BotConfig::default_for(provider);
        // Keep the stable id so resetting defaults never orphans persisted history.
        draft.id = self.bots[self.selected].id.clone();
        // Keep the group membership so resetting defaults never moves the bot out.
        draft.group_id = self.bots[self.selected].group_id.clone();
        self.draft = draft;
        self.model_menu_open = false;
        self.sync_fields(window, cx);
        self.settings_status = i18n::t("已填入默认值，点击“保存配置”后生效。").to_string();
        self.settings_error = false;
        self.delete_armed = None;
        cx.notify();
    }

    /// 把表单输入写回设置草稿。
    /// Copies the form inputs into the bot settings draft.
    fn hydrate_draft_from_fields(&mut self, cx: &App) {
        let name = read_field(&self.fields.name, cx);
        let avatar = read_field(&self.fields.avatar, cx);
        let command = read_field(&self.fields.command, cx);
        let cwd = read_field(&self.fields.cwd, cx);
        let env = read_field(&self.fields.env, cx);
        let extra_args = read_field(&self.fields.extra_args, cx);
        let tools_allow = read_field(&self.fields.tools_allow, cx);
        let tools_deny = read_field(&self.fields.tools_deny, cx);
        let system_prompt = read_field(&self.fields.system_prompt, cx);
        let role = read_field(&self.fields.role, cx);
        let max_turns = read_field(&self.fields.max_turns, cx);
        let timeout_secs = read_field(&self.fields.timeout_secs, cx);
        let ssh_host = read_field(&self.fields.ssh_host, cx);
        let ssh_port = read_field(&self.fields.ssh_port, cx);
        let ssh_key = read_field(&self.fields.ssh_key, cx);
        let ssh_extra_args = read_field(&self.fields.ssh_extra_args, cx);

        self.draft.name = name;
        self.draft.avatar = avatar;
        self.draft.command = command;
        self.draft.cwd = cwd;
        self.draft.env = env;
        self.draft.extra_args = extra_args;
        self.draft.tools_allow = tools_allow;
        self.draft.tools_deny = tools_deny;
        self.draft.system_prompt = system_prompt;
        self.draft.role = role;
        self.draft.max_turns = max_turns;
        self.draft.timeout_secs = timeout_secs
            .parse::<u64>()
            .unwrap_or(0)
            .min(config::MAX_BOT_TIMEOUT_SECS);
        self.draft.ssh_host = ssh_host;
        self.draft.ssh_port = ssh_port;
        self.draft.ssh_key = ssh_key;
        self.draft.ssh_extra_args = ssh_extra_args;
        self.draft.model = self.draft.model.trim().to_string();
        self.draft.thinking = self.draft.thinking.trim().to_string();
        self.draft.permission_mode = self.draft.permission_mode.trim().to_string();
        self.draft.approval_policy = self.draft.approval_policy.trim().to_string();
    }

    /// 设置页保存按钮入口。
    /// Save button handler for the settings page.
    fn save_settings(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.user_action(if self.settings_boss {
            i18n::t("保存展示自我设置")
        } else {
            i18n::t("保存机器人设置")
        });
        self.commit_settings(window, cx);
    }

    /// 校验并提交设置草稿，写入配置文件。
    /// Validates and commits the settings draft, saving the config file.
    fn commit_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_boss {
            self.commit_boss_settings(window, cx);
            return;
        }
        if self.bots.is_empty() {
            return;
        }
        self.delete_armed = None;
        self.hydrate_draft_from_fields(cx);
        let provider = self.draft.provider;
        if self.draft.name.is_empty() {
            self.draft.name = provider.default_name().to_string();
        }
        self.draft.name = match config::validate_bot_name(
            &self.draft.name,
            &self.bots,
            Some(self.bots[self.selected].id.as_str()),
        ) {
            Ok(name) => name,
            Err(err) => {
                self.settings_status = trf!("无法保存：{}", err);
                self.settings_error = true;
                cx.notify();
                return;
            }
        };
        let avatar: String = self.draft.avatar.chars().take(2).collect();
        self.draft.avatar = if avatar.is_empty() {
            provider.default_avatar().to_string()
        } else {
            avatar
        };
        if self.draft.avatar_color >= AVATAR_COLORS.len() {
            self.draft.avatar_color = provider.default_color();
        }
        self.draft.avatar_style = normalize_avatar_style(&self.draft.avatar_style);
        if self.draft.command.is_empty() {
            self.draft.command = provider.default_command();
        }
        // An empty cwd is kept empty: it follows 设置's default project directory.
        if self.draft.tools_preset.is_empty() {
            self.draft.tools_preset = "default".to_string();
        }
        // Validate the effective config: an empty local cwd resolves to the
        // global default project directory and global env is merged in.
        let checked = match self.effective_bot(&self.draft) {
            Ok(bot) => bot,
            Err(err) => {
                self.settings_status = trf!("无法保存：{}", err);
                self.settings_error = true;
                cx.notify();
                return;
            }
        };
        if let Err(err) = runner::validate_bot(&checked) {
            self.settings_status = trf!("无法保存：{}", err);
            self.settings_error = true;
            cx.notify();
            return;
        }
        if self.draft.id.trim().is_empty() {
            self.draft.id = self.bots[self.selected].id.clone();
            if self.draft.id.trim().is_empty() {
                self.draft.id = config::new_session_id();
            }
        }
        let previous_group = self.bots[self.selected].group_id.clone();
        let target_group = self.draft.group_id.clone();
        if let Err(err) = config::reassign_bot_group(&mut self.draft, &target_group, &self.groups) {
            self.settings_status = trf!("无法调整所属群聊：{}", err);
            self.settings_error = true;
            cx.notify();
            return;
        }
        let group_changed = previous_group != self.draft.group_id;
        let index = self.selected;
        self.bots[index] = self.draft.clone();
        self.commit_notify_rules(window, cx);
        self.sync_fields(window, cx);
        let saved = config::config_dir().and_then(|dir| config::save_to(&dir, &self.snapshot()));
        let saved_ok = match saved {
            Ok(()) => {
                self.config_warning = None;
                self.settings_status = if group_changed {
                    i18n::t("已保存到磁盘，并已调整所属群聊。").to_string()
                } else {
                    i18n::t("已保存到磁盘，并已重新检测 CLI。").to_string()
                };
                self.settings_error = false;
                true
            }
            Err(err) => {
                self.settings_status = trf!("已更新当前会话，但保存到磁盘失败：{}", err);
                self.settings_error = true;
                false
            }
        };
        self.refresh_statuses();
        self.banner_copied = false;
        if !self.bot_busy(index) {
            let saved_bot = &self.bots[index];
            let root = bot_root(saved_bot, &self.global.default_cwd);
            let remote_host = if saved_bot.is_remote() {
                Some(saved_bot.ssh_host.trim().to_string())
            } else {
                None
            };
            if self.workspace.bot != index
                || self.workspace.root != root
                || self.workspace.remote != remote_host
            {
                self.reset_workspace_for_selected(cx);
            }
        }
        if saved_ok {
            // 保存成功后自动返回对话（展示自我模块机器人则返回工作台）。
            // Return to chat automatically after a successful save (boss bot returns to studio).
            self.leave_settings(window, cx);
        } else {
            cx.notify();
        }
    }

    /// 在机器人设置页选择所属群聊（草稿，保存后生效）。
    /// Selects the bot's group in the settings draft (persisted on save).
    fn choose_settings_group(&mut self, group_id: &str, cx: &mut Context<Self>) {
        self.user_action(if group_id.is_empty() {
            i18n::t("机器人设置：不加入群聊").to_string()
        } else {
            trf!("机器人设置：选择群聊 {}", group_id)
        });
        if let Err(err) = config::reassign_bot_group(&mut self.draft, group_id, &self.groups) {
            self.settings_status = trf!("无法调整所属群聊：{}", err);
            self.settings_error = true;
        } else {
            self.settings_status.clear();
            self.settings_error = false;
        }
        cx.notify();
    }

    /// 重新读取正在编辑机器人对应 CLI 的本地模型配置。
    /// Re-reads models configured in the CLI's local config files for the bot being edited.
    fn refresh_model_options(&mut self) {
        if self.draft.is_remote() {
            self.model_options.clear();
            return;
        }
        let root = bot_root(&self.draft, &self.global.default_cwd);
        self.model_options = config::configured_models(self.draft.provider, Some(root.as_path()));
    }

    /// 展开或收起模型下拉菜单。
    /// Toggles the model dropdown.
    fn toggle_model_menu(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action(if self.model_menu_open {
            i18n::t("收起模型菜单")
        } else {
            i18n::t("展开模型菜单")
        });
        self.model_menu_open = !self.model_menu_open;
        if self.model_menu_open {
            self.model_scroll.set_offset(point(px(0.0), px(0.0)));
            self.refresh_model_options();
        }
        cx.notify();
    }

    /// 从下拉中选择模型。
    /// Selects a model from the dropdown.
    fn choose_model(&mut self, model: String, cx: &mut Context<Self>) {
        self.user_action(format!("选择模型：{model}"));
        self.draft.model = model;
        self.model_menu_open = false;
        self.mark_dirty(cx);
    }

    /// 应用成本档位预设到当前机器人草稿。
    /// Applies a cost preset to the current bot draft.
    fn apply_cost_preset(
        &mut self,
        preset: &'static str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("应用成本档位");
        if budget::apply_cost_preset(&mut self.draft, preset) {
            self.mark_dirty(cx);
        }
    }

    /// 循环切换思考强度。
    /// Cycles the reasoning-effort level.
    fn cycle_thinking(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("切换思考强度");
        let mut options: Vec<&str> = vec![""];
        options.extend_from_slice(self.draft.provider.thinking_levels());
        self.draft.thinking = next_cycle(&self.draft.thinking, &options);
        self.mark_dirty(cx);
    }

    /// 循环切换权限模式。
    /// Cycles the permission mode.
    fn cycle_permission(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("切换权限模式");
        let mut options: Vec<&str> = vec![""];
        options.extend_from_slice(self.draft.provider.permission_modes());
        self.draft.permission_mode = next_cycle(&self.draft.permission_mode, &options);
        self.mark_dirty(cx);
    }

    /// 循环切换审批策略。
    /// Cycles the approval policy.
    fn cycle_approval(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("切换审批模式");
        if self.draft.provider != Provider::Dsh {
            return;
        }
        self.draft.approval_policy = next_cycle(&self.draft.approval_policy, &["", "ask", "never"]);
        self.mark_dirty(cx);
    }

    /// 循环切换工具预设。
    /// Cycles the tools preset.
    fn cycle_tools_preset(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("切换工具预设");
        if self.draft.provider == Provider::Dsh {
            return;
        }
        self.draft.tools_preset = next_cycle(
            &self.draft.tools_preset,
            &["default", "read_only", "no_tools", "custom"],
        );
        self.mark_dirty(cx);
    }

    /// 切换「自动批准项目」开关。
    /// Toggles the approve-project flag.
    fn toggle_approve_project(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("切换信任项目开关");
        if self.draft.provider != Provider::Pi {
            return;
        }
        self.draft.approve_project = !self.draft.approve_project;
        self.mark_dirty(cx);
    }

    /// 选择并持久化侧栏群聊框大小（紧凑 / 标准 / 宽松），立即生效。
    /// Selects and persists the sidebar group box size (compact / standard / relaxed) with immediate effect.
    fn choose_group_box_size(&mut self, size: &str, cx: &mut Context<Self>) {
        let size = config::normalize_group_box_size(size);
        self.user_action(format!("切换群聊框大小：{}", size));
        if self.group_box_size == size {
            return;
        }
        let previous = std::mem::replace(&mut self.group_box_size, size);
        if !self.save_ui_prefs() {
            self.group_box_size = previous;
        }
        cx.notify();
    }

    /// 选择并持久化全局主题。
    /// Selects and persists the global theme.
    fn choose_theme(&mut self, theme: config::Theme, cx: &mut Context<Self>) {
        self.user_action(format!("切换主题：{:?}", theme));
        if self.theme == theme {
            return;
        }
        self.theme = theme;
        apply_window_theme(theme, cx);
        self.save_ui_prefs();
        cx.notify();
    }

    /// 在设置页语言卡片中选择界面语言草稿（仅更新选择，点击“保存语言”后写入 ui.json 并在下次重启生效）。
    /// Selects a draft UI language in the Settings language card (updates the selection only; “Save language” persists it and it applies on the next restart).
    fn choose_language(&mut self, lang: &str, cx: &mut Context<Self>) {
        let lang = config::normalize_lang(lang);
        self.user_action(format!("选择语言：{}", lang));
        if self.ui_lang_draft == lang {
            return;
        }
        self.ui_lang_draft = lang;
        cx.notify();
    }

    /// 把语言卡片中选中的语言保存到本机 ui.json，下次重启应用时自动生效；当前窗口保持现有语言。
    /// Saves the selected language in the language card to ui.json; it applies automatically on the next restart while the current window keeps its language.
    fn save_language(&mut self, cx: &mut Context<Self>) {
        let next = config::normalize_lang(&self.ui_lang_draft);
        self.user_action(format!("保存语言：{}", next));
        if self.ui_lang_saved == next {
            cx.notify();
            return;
        }
        let previous = self.ui_lang_saved.clone();
        self.ui_lang_saved = next;
        if !self.save_ui_prefs() {
            self.ui_lang_saved = previous;
        }
        cx.notify();
    }

    /// 把当前主题与已保存的界面语言写入本机 ui.json；失败时写入顶部提示并返回 false。
    /// Writes the active theme and persisted UI language to ui.json; returns false and records a top banner warning on failure.
    fn save_ui_prefs(&mut self) -> bool {
        let Ok(dir) = config::config_dir() else {
            return false;
        };
        match config::save_ui(
            &dir,
            &config::UiFile {
                version: config::UI_VERSION,
                theme: self.theme,
                lang: self.ui_lang_saved.clone(),
                group_box_size: self.group_box_size.clone(),
            },
        ) {
            Ok(()) => true,
            Err(err) => {
                self.config_warning = Some(trf!("保存界面设置失败：{}", err));
                false
            }
        }
    }

    /// 选择草稿机器人的头像配色。
    /// Selects the avatar colour index for the draft bot.
    fn choose_avatar_color(&mut self, index: usize, cx: &mut Context<Self>) {
        self.user_action(format!("选择头像颜色 #{}", index + 1));
        if index < AVATAR_COLORS.len() {
            self.draft.avatar_color = index;
            self.mark_dirty(cx);
        }
    }

    /// 选择草稿机器人的头像样式：空字符串为文字头像，`cow` 牛头、`horse` 马头卡通头像。
    /// Selects the avatar style for the draft bot: empty for text, `cow` / `horse` for the cartoon heads.
    fn choose_avatar_style(&mut self, style: &str, cx: &mut Context<Self>) {
        let style = normalize_avatar_style(style);
        let label = CARTOON_AVATARS
            .iter()
            .find(|(key, _)| *key == style.as_str())
            .map(|(_, name)| *name)
            .unwrap_or(i18n::t("文字"));
        self.user_action(format!("选择头像样式：{label}"));
        self.draft.avatar_style = style;
        self.mark_dirty(cx);
    }

    // ---------- 设置（全局默认值） ----------

    /// 把设置载入全局表单。
    /// Loads global settings into the global form inputs.
    fn sync_global_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let default_cwd = self.global.default_cwd.clone();
        let global_env = self.global.global_env.clone();
        let lossless_prompt = self.global.merge_lossless_prompt.clone();
        let compact_prompt = self.global.merge_compact_prompt.clone();
        let max_input = self.global.max_request_input_tokens.to_string();
        let daily_budget = self.global.daily_budget_tokens.to_string();
        let input_price = format_price_field(self.global.input_price_per_million);
        let output_price = format_price_field(self.global.output_price_per_million);
        let cost_budget = format_price_field(self.global.daily_cost_budget);
        self.global_fields
            .default_cwd
            .update(cx, |input, cx| input.set_text(&default_cwd, window, cx));
        self.global_fields
            .global_env
            .update(cx, |input, cx| input.set_text(&global_env, window, cx));
        self.global_fields
            .merge_lossless_prompt
            .update(cx, |input, cx| input.set_text(&lossless_prompt, window, cx));
        self.global_fields
            .merge_compact_prompt
            .update(cx, |input, cx| input.set_text(&compact_prompt, window, cx));
        self.global_fields
            .max_request_input_tokens
            .update(cx, |input, cx| input.set_text(&max_input, window, cx));
        self.global_fields
            .daily_budget_tokens
            .update(cx, |input, cx| input.set_text(&daily_budget, window, cx));
        self.global_fields
            .input_price_per_million
            .update(cx, |input, cx| input.set_text(&input_price, window, cx));
        self.global_fields
            .output_price_per_million
            .update(cx, |input, cx| input.set_text(&output_price, window, cx));
        self.global_fields
            .daily_cost_budget
            .update(cx, |input, cx| input.set_text(&cost_budget, window, cx));
        self.global_merge_lossless_skills =
            self.global.merge_lossless_skills.iter().cloned().collect();
        self.global_merge_compact_skills =
            self.global.merge_compact_skills.iter().cloned().collect();
    }

    /// 翻转设置草稿中某种合并方式选中的 Skill（保存设置后生效）。
    /// Toggles a draft skill for one merge mode on the Global Settings page (applied on save).
    fn toggle_global_merge_skill(
        &mut self,
        mode: memory::MergeMode,
        skill_id: &str,
        cx: &mut Context<Self>,
    ) {
        self.user_action(format!(
            "切换设置合并提示词（{}）技能选择：{skill_id}",
            match mode {
                memory::MergeMode::Lossless => i18n::t("无损"),
                memory::MergeMode::Compact => i18n::t("压缩"),
            }
        ));
        let set = match mode {
            memory::MergeMode::Lossless => &mut self.global_merge_lossless_skills,
            memory::MergeMode::Compact => &mut self.global_merge_compact_skills,
        };
        if !set.remove(skill_id) {
            set.insert(skill_id.to_string());
        }
        self.global_status =
            i18n::t("已修改合并提示词 / Skill 选择，点击“保存设置”后生效。").to_string();
        self.global_error = false;
        cx.notify();
    }

    /// 打开设置页。
    /// Opens the global settings page.
    fn open_global_settings(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("打开设置");
        self.enter_global_settings(window, cx);
    }

    /// 进入设置视图并同步表单。
    /// Enters the global settings view and syncs its fields.
    fn enter_global_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.view = View::Global;
        self.global_status.clear();
        self.global_error = false;
        self.composer_error = None;
        self.composer_notice = None;
        self.clear_choice = None;
        self.model_menu_open = false;
        self.delete_armed = None;
        self.sync_global_fields(window, cx);
        self.global_scroll.set_offset(point(px(0.0), px(0.0)));
        let handle = self.global_fields.default_cwd.read(cx).focus_handle();
        defer_focus(handle, window, cx);
        cx.notify();
    }

    /// 切换备份包内容选项（思维沉淀 / 报告 / 检查点快照）。
    /// Toggles one optional backup content flag.
    fn toggle_backup_option(&mut self, which: &'static str, cx: &mut Context<Self>) {
        match which {
            "memory" => self.backup_include_memory = !self.backup_include_memory,
            "reports" => self.backup_include_reports = !self.backup_include_reports,
            "checkpoints" => self.backup_include_checkpoints = !self.backup_include_checkpoints,
            _ => {}
        }
        self.backup_armed = false;
        cx.notify();
    }

    /// 导出当前配置与数据到备份包。
    /// Exports the current configuration and data to an archive.
    fn export_backup_now(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("导出配置备份");
        let dir = match config::config_dir() {
            Ok(dir) => dir,
            Err(err) => {
                self.backup_status = err;
                self.backup_error = true;
                cx.notify();
                return;
            }
        };
        let raw = read_field(&self.backup_export_path, cx);
        let dest = if raw.is_empty() {
            match backup::default_export_path() {
                Ok(path) => path,
                Err(err) => {
                    self.backup_status = err;
                    self.backup_error = true;
                    cx.notify();
                    return;
                }
            }
        } else {
            match config::expand_tilde(&raw) {
                Ok(path) => path,
                Err(err) => {
                    self.backup_status = err;
                    self.backup_error = true;
                    cx.notify();
                    return;
                }
            }
        };
        let options = backup::BackupOptions {
            include_memory: self.backup_include_memory,
            include_reports: self.backup_include_reports,
            include_checkpoints: self.backup_include_checkpoints,
        };
        match backup::export_backup(&dir, &dest, options) {
            Ok(summary) => {
                self.backup_status = trf!(
                    "已导出 {} 个文件（{} 字节）到 {}",
                    summary.files,
                    summary.bytes,
                    dest.display()
                );
                self.backup_error = false;
                self.backup_export_path
                    .update(cx, |input, cx| input.set_text("", window, cx));
            }
            Err(err) => {
                self.backup_status = trf!("导出失败：{}", err);
                self.backup_error = true;
            }
        }
        cx.notify();
    }

    /// 两步确认后导入备份包并覆盖同名配置与数据文件。
    /// Imports an archive after two-step confirmation, overwriting matching files.
    fn import_backup_now(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("导入配置备份");
        if !self.backup_armed {
            self.backup_armed = true;
            self.backup_status = i18n::t(
                "再次点击「确认导入」将覆盖同名配置与数据文件；现有顶层配置会自动留一份快照。",
            )
            .to_string();
            self.backup_error = false;
            cx.notify();
            return;
        }
        self.backup_armed = false;
        let raw = read_field(&self.backup_import_path, cx);
        let archive = match config::expand_tilde(&raw) {
            Ok(path) if !raw.is_empty() => path,
            _ => {
                self.backup_status = i18n::t("请先填写 .ismebak 备份包路径。").to_string();
                self.backup_error = true;
                cx.notify();
                return;
            }
        };
        let dir = match config::config_dir() {
            Ok(dir) => dir,
            Err(err) => {
                self.backup_status = err;
                self.backup_error = true;
                cx.notify();
                return;
            }
        };
        match backup::import_backup(&archive, &dir) {
            Ok(summary) => {
                self.backup_status = trf!(
                    "已导入 {} 个文件（{} 字节）；重启应用后完整生效。",
                    summary.files,
                    summary.bytes
                );
                self.backup_error = false;
                self.backup_import_path
                    .update(cx, |input, cx| input.set_text("", window, cx));
            }
            Err(err) => {
                self.backup_status = trf!("导入失败：{}", err);
                self.backup_error = true;
            }
        }
        cx.notify();
    }

    /// 在系统文件管理器中打开启动日志目录 `~/.isme/log`。
    /// Opens the startup log directory `~/.isme/log` in the system file manager.
    fn open_log_dir(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("打开日志目录");
        let Some(dir) = startup_log_dir() else {
            self.global_status = i18n::t("无法定位日志目录。").to_string();
            self.global_error = true;
            cx.notify();
            return;
        };
        if !dir.exists() {
            use std::os::unix::fs::DirBuilderExt;
            if let Err(err) = std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&dir)
            {
                self.global_status = trf!("创建日志目录失败：{}", err);
                self.global_error = true;
                cx.notify();
                return;
            }
        }
        match std::process::Command::new("open").arg(&dir).spawn() {
            Ok(_) => {
                self.global_status = trf!("已打开日志目录 {}", config::shorten_home(&dir));
                self.global_error = false;
            }
            Err(err) => {
                self.global_status = trf!("打开日志目录失败：{}", err);
                self.global_error = true;
            }
        }
        cx.notify();
    }

    /// 关闭设置页。
    /// Leaves the global settings view.
    fn close_global_settings(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("关闭设置");
        self.leave_global_settings(window, cx);
    }

    /// 清理设置状态并返回聊天。
    /// Resets global-settings state and returns to chat.
    fn leave_global_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.view = View::Chat;
        self.global_status.clear();
        self.global_error = false;
        self.composer_notice = None;
        self.clear_choice = None;
        if !self.bots.is_empty() {
            let handle = self.prompt_input.read(cx).focus_handle();
            defer_focus(handle, window, cx);
        }
        cx.notify();
    }

    /// 把设置表单填为内置默认值（需点保存生效）。
    /// Fills the Global Settings form with built-in defaults; click Save Global Settings to apply.
    fn reset_global_settings(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("重置设置为默认值");
        let defaults = config::GlobalFile::default();
        let default_cwd = defaults.default_cwd;
        let global_env = defaults.global_env;
        self.global_fields
            .default_cwd
            .update(cx, |input, cx| input.set_text(&default_cwd, window, cx));
        self.global_fields
            .global_env
            .update(cx, |input, cx| input.set_text(&global_env, window, cx));
        self.global_fields
            .merge_lossless_prompt
            .update(cx, |input, cx| input.set_text("", window, cx));
        self.global_fields
            .merge_compact_prompt
            .update(cx, |input, cx| input.set_text("", window, cx));
        self.global_fields
            .max_request_input_tokens
            .update(cx, |input, cx| input.set_text("0", window, cx));
        self.global_fields
            .daily_budget_tokens
            .update(cx, |input, cx| input.set_text("0", window, cx));
        self.global_fields
            .input_price_per_million
            .update(cx, |input, cx| input.set_text("", window, cx));
        self.global_fields
            .output_price_per_million
            .update(cx, |input, cx| input.set_text("", window, cx));
        self.global_fields
            .daily_cost_budget
            .update(cx, |input, cx| input.set_text("", window, cx));
        self.global_merge_lossless_skills.clear();
        self.global_merge_compact_skills.clear();
        self.global_status = i18n::t("已填入默认值，点击“保存设置”后生效。").to_string();
        self.global_error = false;
        cx.notify();
    }

    /// 校验并保存设置，应用主题与默认值。
    /// Validates and saves global settings, applying the theme and defaults.
    fn save_global_settings(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("保存设置");
        let input_price = match read_f64_field(
            &self.global_fields.input_price_per_million,
            cx,
            i18n::t("输入单价"),
        ) {
            Ok(value) => value,
            Err(err) => {
                self.global_status = err;
                self.global_error = true;
                cx.notify();
                return;
            }
        };
        let output_price = match read_f64_field(
            &self.global_fields.output_price_per_million,
            cx,
            i18n::t("输出单价"),
        ) {
            Ok(value) => value,
            Err(err) => {
                self.global_status = err;
                self.global_error = true;
                cx.notify();
                return;
            }
        };
        let cost_budget = match read_f64_field(
            &self.global_fields.daily_cost_budget,
            cx,
            i18n::t("每日费用预算"),
        ) {
            Ok(value) => value,
            Err(err) => {
                self.global_status = err;
                self.global_error = true;
                cx.notify();
                return;
            }
        };
        let mut next = config::GlobalFile {
            version: config::GLOBAL_VERSION,
            default_cwd: read_field(&self.global_fields.default_cwd, cx),
            global_env: read_field(&self.global_fields.global_env, cx),
            merge_lossless_prompt: read_field(&self.global_fields.merge_lossless_prompt, cx),
            merge_compact_prompt: read_field(&self.global_fields.merge_compact_prompt, cx),
            merge_lossless_skills: self.global_merge_lossless_skills.iter().cloned().collect(),
            merge_compact_skills: self.global_merge_compact_skills.iter().cloned().collect(),
            auto_cli_update_check: self.global.auto_cli_update_check,
            lean_context: self.global.lean_context,
            max_request_input_tokens: match read_u64_field(
                &self.global_fields.max_request_input_tokens,
                cx,
                "单请求输入预算",
            ) {
                Ok(value) => value,
                Err(err) => {
                    self.global_status = err;
                    self.global_error = true;
                    cx.notify();
                    return;
                }
            },
            daily_budget_tokens: match read_u64_field(
                &self.global_fields.daily_budget_tokens,
                cx,
                "每日总预算",
            ) {
                Ok(value) => value,
                Err(err) => {
                    self.global_status = err;
                    self.global_error = true;
                    cx.notify();
                    return;
                }
            },
            internal_bot_id: self.global.internal_bot_id.clone(),
            dedupe_requests: self.global.dedupe_requests,
            input_price_per_million: input_price,
            output_price_per_million: output_price,
            daily_cost_budget: cost_budget,
            hide_dock_icon: self.global.hide_dock_icon,
        };
        if next.default_cwd.is_empty() {
            next.default_cwd = config::default_cwd();
        }
        if let Err(err) = runner::validate_global(&next) {
            self.global_status = trf!("无法保存：{}", err);
            self.global_error = true;
            cx.notify();
            return;
        }
        let saved = config::config_dir().and_then(|dir| config::save_global(&dir, &mut next));
        match saved {
            Ok(()) => {
                self.global = next;
                self.config_warning = None;
                self.global_status = i18n::t("已保存设置到 global.json。").to_string();
                self.global_error = false;
                apply_dock_policy(self.global.hide_dock_icon, cx);
                self.refresh_menus(cx);
            }
            Err(err) => {
                self.global = next;
                self.global_status = trf!("已更新当前会话，但保存到磁盘失败：{}", err);
                self.global_error = true;
            }
        }
        self.sync_global_fields(window, cx);
        // Local bots with an empty cwd follow the default project directory, so
        // the project pane rescans when it changes. Runs in flight keep theirs.
        if !self.bot_busy(self.selected)
            && let Some(bot) = self.bots.get(self.selected)
        {
            let follows = !bot.is_remote() && bot.cwd.trim().is_empty();
            if follows {
                let root = bot_root(bot, &self.global.default_cwd);
                if self.workspace.bot != self.selected || self.workspace.root != root {
                    self.reset_workspace_for_selected(cx);
                }
            }
        }
        cx.notify();
    }

    // ---------- Skill management actions ----------

    /// 保存凝练精华列表并同步缓存目录。
    /// Persists the skill list and syncs the cache directory.
    fn persist_skills(&mut self, ok_status: Option<String>) -> bool {
        let saved = config::config_dir().and_then(|dir| {
            skills::save_skills(
                &dir,
                &skills::SkillsFile {
                    version: skills::SKILLS_VERSION,
                    skills: self.skills.clone(),
                },
            )
        });
        match saved {
            Ok(()) => match skills::sync_skill_cache(&self.skills) {
                Ok(cache) => {
                    self.skills_error = false;
                    if let Some(status) = ok_status {
                        self.skills_status =
                            trf!("{} 缓存：{}", status, config::shorten_home(&cache));
                    }
                    true
                }
                Err(err) => {
                    self.skills_error = true;
                    self.skills_status = trf!("已保存 skills.json，但同步 Skill 缓存失败：{}", err);
                    append_warning(
                        &mut self.config_warning,
                        trf!("同步 Skill 缓存失败：{}", err),
                    );
                    false
                }
            },
            Err(err) => {
                self.skills_error = true;
                self.skills_status = trf!("已更新当前会话，但保存 skills.json 失败：{}", err);
                append_warning(&mut self.config_warning, trf!("保存 Skill 失败：{}", err));
                false
            }
        }
    }

    /// 打开侧栏合并工作台入口，保留上次标签。
    /// Opens the combined studio entry in the sidebar, preserving the last tab.
    fn open_studio(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("打开工作台");
        self.enter_studio(self.studio_tab, cx);
    }

    /// 进入合并工作台的指定标签，按需重置对应标签状态并刷新数据。
    /// Enters the combined studio on the given tab, resetting state and reloading data.
    fn enter_studio(&mut self, tab: StudioTab, cx: &mut Context<Self>) {
        self.view = View::Studio;
        self.studio_tab = tab;
        self.clear_studio_arms();
        self.composer_error = None;
        self.composer_notice = None;
        self.clear_choice = None;
        self.delete_armed = None;
        self.model_menu_open = false;
        match tab {
            StudioTab::Skills => {
                self.skills_scroll.set_offset(point(px(0.0), px(0.0)));
            }
            StudioTab::Boss => {
                self.load_boss_view_data(cx);
            }
            StudioTab::CliUpdates => {
                if self.global.auto_cli_update_check
                    && self.cli_update_checked_at.is_none()
                    && !self.cli_update_checking
                {
                    self.start_cli_update_check(cx);
                }
            }
            StudioTab::Tasks => {}
            StudioTab::Memory => {
                self.memory_dir.clear();
                self.memory_selected = None;
                self.memory_preview = None;
                self.memory_checked.clear();
                self.memory_scroll.set_offset(point(px(0.0), px(0.0)));
                self.memory_preview_scroll
                    .set_offset(point(px(0.0), px(0.0)));
                self.reload_memory(cx);
            }
        }
        cx.notify();
    }

    /// 清除合并窗口内各标签的两步确认状态与临时提示。
    /// Clears two-step confirmation arms and transient messages across all studio tabs.
    fn clear_studio_arms(&mut self) {
        self.skill_delete_armed = None;
        self.skills_status.clear();
        self.skills_error = false;
        self.boss_report_delete_armed = None;
        self.boss_candidate_delete_armed = None;
        self.boss_status.clear();
        self.boss_error = false;
        self.memory_status.clear();
        self.memory_error = false;
        self.memory_delete_armed = false;
        self.memory_folder_delete_armed = None;
        self.checkpoint_armed = None;
        self.checkpoint_delete_armed = None;
    }

    /// 返回对话：直接切回聊天页，不收拢工作台窗口。
    /// Returns to chat directly without retracting the studio window.
    fn return_to_chat(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("返回对话");
        self.show_chat_view(cx);
    }

    /// 切回聊天视图并清理工作台临时状态。
    /// Switches to the chat view and clears transient studio state.
    fn show_chat_view(&mut self, cx: &mut Context<Self>) {
        self.view = View::Chat;
        self.clear_studio_arms();
        self.clear_choice = None;
        cx.notify();
    }

    /// 注册原生应用菜单与状态栏图标，并订阅状态栏菜单动作。
    /// Installs the native application menu and status-bar icon, then subscribes to menu actions.
    fn start_menubar(&mut self, cx: &mut Context<Self>) {
        let rx = menubar::subscribe();
        self.refresh_menus(cx);
        if let Err(err) = menubar::install(&menubar_labels(self.global.hide_dock_icon)) {
            startup_log(&format!("安装状态栏图标失败：{err}"));
        }
        cx.spawn(async move |this, cx| {
            while let Ok(action) = rx.recv().await {
                let _ = this.update(cx, |this, cx| this.handle_menubar_action(action, cx));
            }
        })
        .detach();
    }

    /// 刷新原生应用菜单与状态栏菜单文案。
    /// Refreshes native application and status-bar menu labels.
    fn refresh_menus(&self, cx: &App) {
        cx.set_menus(app_menus(self.global.hide_dock_icon));
        menubar::refresh(&menubar_labels(self.global.hide_dock_icon));
    }

    /// 立即应用并持久化 Dock 图标显隐设置。
    /// Applies and persists the Dock icon visibility setting immediately.
    fn apply_hide_dock_icon(&mut self, hide: bool, cx: &mut Context<Self>) {
        if self.global.hide_dock_icon == hide {
            return;
        }
        self.global.hide_dock_icon = hide;
        apply_dock_policy(hide, cx);
        self.refresh_menus(cx);
        let status = if hide {
            i18n::t("已隐藏 Dock 图标，可通过顶部状态栏小图标访问应用。").to_string()
        } else {
            i18n::t("已显示 Dock 图标。").to_string()
        };
        self.persist_global_toggle(
            if hide {
                "隐藏 Dock 图标"
            } else {
                "显示 Dock 图标"
            },
            status,
        );
        cx.notify();
    }

    /// 处理状态栏下拉菜单触发的动作。
    /// Handles actions triggered from the status-bar drop-down menu.
    fn handle_menubar_action(&mut self, action: menubar::MenuAction, cx: &mut Context<Self>) {
        self.user_action(format!("状态栏菜单：{action:?}"));
        match action {
            menubar::MenuAction::Chat => self.show_chat_view(cx),
            menubar::MenuAction::Studio => self.enter_studio(self.studio_tab, cx),
            menubar::MenuAction::Search => cx.dispatch_action(&ToggleSearch),
            menubar::MenuAction::ExportChat => self.export_current_chat(cx),
            menubar::MenuAction::Settings => cx.dispatch_action(&OpenSettings),
            menubar::MenuAction::ToggleDockIcon => {
                let hide = !self.global.hide_dock_icon;
                self.apply_hide_dock_icon(hide, cx);
            }
            menubar::MenuAction::Quit => cx.quit(),
        }
    }

    /// 原生菜单动作：切换 Dock 图标显隐。
    /// Native menu action: toggles Dock icon visibility.
    fn toggle_dock_icon_action(
        &mut self,
        _: &ToggleDockIcon,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hide = !self.global.hide_dock_icon;
        self.apply_hide_dock_icon(hide, cx);
    }

    /// 原生菜单动作：打开工作台。
    /// Native menu action: opens the studio workbench.
    fn open_studio_action(&mut self, _: &OpenStudio, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("菜单打开工作台");
        self.enter_studio(self.studio_tab, cx);
    }

    /// 原生菜单动作：打开对话。
    /// Native menu action: opens the chat view.
    fn open_chat_view_action(
        &mut self,
        _: &OpenChatView,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("菜单打开对话");
        self.show_chat_view(cx);
    }

    /// 切换合并工作台内的标签；切到展示自我 / 思维沉淀 / CLI 更新时按需刷新数据。
    /// Switches the studio tab, reloading data when entering Boss, Memory or CLI updates.
    fn toggle_studio_tab(&mut self, tab: StudioTab, cx: &mut Context<Self>) {
        self.user_action(match tab {
            StudioTab::Skills => "切换凝练精华标签",
            StudioTab::Boss => "切换展示自我标签",
            StudioTab::Tasks => "切换任务队列标签",
            StudioTab::CliUpdates => "切换 CLI 更新标签",
            StudioTab::Memory => "切换思维沉淀标签",
        });
        self.enter_studio(tab, cx);
    }

    // ---------- 思维沉淀（每轮工程上下文） ----------

    /// 取消一条排队或运行中的持久化任务。
    /// Cancels a queued or running persisted task.
    fn task_cancel(&mut self, id: &str, cx: &mut Context<Self>) {
        let running_index = self
            .active
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|active| active.task_id == id));
        if let Some(index) = running_index {
            if let Some(active) = self.active.get(index).and_then(|slot| slot.as_ref()) {
                active.control.stop();
            }
            if let Some(slot) = self.active.get_mut(index) {
                *slot = None;
            }
            if let Some(message) = self
                .histories
                .get_mut(index)
                .and_then(|history| history.last_mut())
                && matches!(message.status, RunStatus::Running | RunStatus::Stopping)
            {
                message.status = RunStatus::Cancelled;
                message.detail = i18n::t("已取消").to_string();
            }
            self.persist_histories();
        }
        if tasks::cancel_by_id(&mut self.tasks, id) {
            for job in &mut self.group_tasks.tasks {
                if job.linked_task_id == id
                    && matches!(
                        job.status,
                        group_task::GroupTaskStatus::Queued | group_task::GroupTaskStatus::Claimed
                    )
                {
                    job.status = group_task::GroupTaskStatus::Cancelled;
                    job.finished_at = Some(tasks::unix_now());
                }
            }
            self.persist_group_tasks();
            self.persist_tasks();
            self.pump_notify_queue(cx);
            self.pump_persisted_tasks(cx);
            self.pump_group_tasks(cx);
            cx.notify();
        }
    }

    /// 把失败或已取消的任务重新放回队列。
    /// Requeues a failed or cancelled task.
    fn task_retry(&mut self, id: &str, cx: &mut Context<Self>) {
        let is_group = self
            .tasks
            .tasks
            .iter()
            .find(|task| task.id == id)
            .is_some_and(|task| task.source == tasks::TaskSource::Group);
        if tasks::retry_by_id(&mut self.tasks, id) {
            if is_group {
                for job in &mut self.group_tasks.tasks {
                    if job.linked_task_id == id
                        && matches!(
                            job.status,
                            group_task::GroupTaskStatus::Done
                                | group_task::GroupTaskStatus::Failed
                                | group_task::GroupTaskStatus::Cancelled
                        )
                    {
                        job.status = group_task::GroupTaskStatus::Queued;
                        job.claimed_bot_id.clear();
                        job.claimed_bot_name.clear();
                        job.linked_task_id.clear();
                        job.claimed_at = None;
                        job.result_summary.clear();
                    }
                }
                self.persist_group_tasks();
                self.pump_group_tasks(cx);
            } else {
                self.pump_persisted_tasks(cx);
            }
            self.persist_tasks();
            cx.notify();
        }
    }

    /// 移除一条已终止的任务记录。
    /// Removes one terminal task record.
    fn task_remove(&mut self, id: &str, cx: &mut Context<Self>) {
        if tasks::remove_by_id(&mut self.tasks, id) {
            self.persist_tasks();
            cx.notify();
        }
    }

    /// 清空所有已结束的任务记录。
    /// Clears all terminal task records.
    fn task_clear_finished(&mut self) {
        self.tasks.tasks.retain(|task| {
            matches!(
                task.status,
                tasks::TaskStatus::Queued | tasks::TaskStatus::Running
            )
        });
        self.persist_tasks();
    }

    /// 刷新按钮：重读当前记忆文件夹。
    /// Refresh button: re-reads the current memory folder.
    fn refresh_memory(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("刷新思维沉淀");
        self.reload_memory(cx);
    }

    /// 重读当前记忆目录与正在预览的文件。
    /// Re-reads the open memory folder and (when present) the previewed file.
    fn reload_memory(&mut self, cx: &mut Context<Self>) {
        let rel = self.memory_dir.clone();
        let loaded = memory::memory_dir().and_then(|root| {
            let entries = memory::list_dir(&root, &rel)?;
            Ok((root, entries))
        });
        match loaded {
            Ok((root, entries)) => {
                self.memory_entries = entries;
                self.memory_error = false;
                self.memory_checked.retain(|rel| {
                    self.memory_entries
                        .iter()
                        .any(|entry| !entry.is_dir && &entry.rel == rel)
                });
                if self.memory_checked.is_empty() {
                    self.memory_delete_armed = false;
                }
                if let Some(selected) = self.memory_selected.clone() {
                    let still_listed = self
                        .memory_entries
                        .iter()
                        .any(|entry| !entry.is_dir && entry.rel == selected);
                    if still_listed {
                        self.load_memory_preview(&root, &selected);
                    } else {
                        self.memory_selected = None;
                        self.memory_preview = None;
                    }
                }
            }
            Err(err) => {
                self.memory_entries.clear();
                self.memory_selected = None;
                self.memory_preview = None;
                self.memory_checked.clear();
                self.memory_delete_armed = false;
                self.memory_folder_delete_armed = None;
                self.memory_status = err;
                self.memory_error = true;
            }
        }
        cx.notify();
    }

    /// 把一份记忆文件载入预览区。
    /// Loads one memory file into the preview pane.
    fn load_memory_preview(&mut self, root: &Path, rel: &str) {
        let name = rel.rsplit('/').next().unwrap_or(rel).to_string();
        self.memory_preview = Some(match memory::read_file(root, rel) {
            Ok((text, truncated)) => MemoryPreview {
                rel: rel.to_string(),
                name,
                text,
                truncated,
                error: None,
            },
            Err(err) => MemoryPreview {
                rel: rel.to_string(),
                name,
                text: String::new(),
                truncated: false,
                error: Some(err),
            },
        });
    }

    /// 跳转到记忆根目录下的指定相对目录。
    /// Navigates the Memory Warehouse browser to a folder relative to the memory root (empty string returns to the root layer).
    fn navigate_memory(&mut self, rel: &str, cx: &mut Context<Self>) {
        self.user_action(format!(
            "切换思维沉淀目录：{}",
            if rel.is_empty() {
                i18n::t("根目录")
            } else {
                rel
            }
        ));
        match memory::sanitize_rel(rel) {
            Ok(clean) => {
                self.memory_dir = clean;
                self.memory_selected = None;
                self.memory_preview = None;
                self.memory_status.clear();
                self.memory_error = false;
                self.memory_checked.clear();
                self.memory_delete_armed = false;
                self.memory_folder_delete_armed = None;
                self.memory_scroll.set_offset(point(px(0.0), px(0.0)));
                self.memory_preview_scroll
                    .set_offset(point(px(0.0), px(0.0)));
                self.reload_memory(cx);
            }
            Err(err) => {
                self.memory_status = err;
                self.memory_error = true;
                cx.notify();
            }
        }
    }

    /// 进入一个记忆子文件夹。
    /// Enters a memory sub-folder.
    fn open_memory_folder(&mut self, rel: String, cx: &mut Context<Self>) {
        self.user_action(format!("打开思维沉淀文件夹：{rel}"));
        self.navigate_memory(&rel, cx);
    }

    /// 选中一份记忆文件并加载预览。
    /// Selects a memory file and loads its preview.
    fn open_memory_file(&mut self, rel: String, cx: &mut Context<Self>) {
        self.user_action(format!("预览思维沉淀文件：{rel}"));
        let root = match memory::memory_dir() {
            Ok(root) => root,
            Err(err) => {
                self.memory_status = err;
                self.memory_error = true;
                cx.notify();
                return;
            }
        };
        self.memory_selected = Some(rel.clone());
        self.memory_status.clear();
        self.memory_error = false;
        self.load_memory_preview(&root, &rel);
        self.memory_preview_scroll
            .set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }

    /// 复制预览区全文到剪贴板。
    /// Copies the previewed memory text to the clipboard.
    fn copy_memory_preview(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("复制记忆预览内容");
        let Some(preview) = self.memory_preview.as_ref() else {
            return;
        };
        if preview.error.is_some() || preview.text.is_empty() {
            return;
        }
        let text = preview.text.clone();
        let truncated = preview.truncated;
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.memory_status = if truncated {
            i18n::t("已复制当前预览内容（文件较大，仅复制了开头部分）。").to_string()
        } else {
            i18n::t("已复制本份记忆全文。").to_string()
        };
        self.memory_error = false;
        cx.notify();
    }

    /// 查找与当前记忆文件夹同名的机器人。
    /// Bot configured for the open memory folder that writes and merges memories.
    fn memory_folder_bot(&self, folder: &str) -> Option<usize> {
        if folder.is_empty() {
            return None;
        }
        self.bots
            .iter()
            .position(|bot| memory::folder_name(&bot.name) == folder)
    }

    /// 返回当前打开的机器人文件夹名。
    /// First path segment of the open memory folder (None at the memory root).
    fn memory_current_folder(&self) -> Option<String> {
        let first = self.memory_dir.split('/').next().unwrap_or("");
        if first.is_empty() {
            None
        } else {
            Some(first.to_string())
        }
    }

    /// 返回当前文件夹内 .md 记忆的数量。
    /// Number of .md memory files in the open folder.
    fn memory_file_count(&self) -> usize {
        self.memory_entries
            .iter()
            .filter(|entry| !entry.is_dir)
            .count()
    }

    /// 当前文件夹是否全部勾选。
    /// Whether every memory file in the open folder is checked.
    fn memory_all_checked(&self) -> bool {
        let files = self.memory_file_count();
        files > 0 && self.memory_checked.len() >= files
    }

    /// 勾选或取消勾选一份记忆文件。
    /// Toggles the checkbox of one memory file.
    fn toggle_memory_check(&mut self, rel: String, cx: &mut Context<Self>) {
        self.user_action(format!("勾选/取消记忆文件：{rel}"));
        if let Some(pos) = self.memory_checked.iter().position(|item| item == &rel) {
            self.memory_checked.remove(pos);
        } else {
            self.memory_checked.push(rel);
        }
        if self.memory_delete_armed || self.memory_folder_delete_armed.is_some() {
            self.memory_delete_armed = false;
            self.memory_folder_delete_armed = None;
            self.memory_status.clear();
            self.memory_error = false;
        }
        cx.notify();
    }

    /// 全选或取消全选当前文件夹的记忆文件。
    /// Selects or clears all memory files in the open folder.
    fn toggle_all_memory(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("全选/取消全选当前文件夹的记忆文件");
        if self.memory_all_checked() {
            self.memory_checked.clear();
        } else {
            self.memory_checked = self
                .memory_entries
                .iter()
                .filter(|entry| !entry.is_dir)
                .map(|entry| entry.rel.clone())
                .collect();
        }
        if self.memory_delete_armed || self.memory_folder_delete_armed.is_some() {
            self.memory_delete_armed = false;
            self.memory_folder_delete_armed = None;
            self.memory_status.clear();
            self.memory_error = false;
        }
        cx.notify();
    }

    /// 「删除所选」两步确认：首次点击待确认，再次点击执行删除。
    /// Delete selected: first click arms the action, the second deletes the checked .md files.
    fn click_delete_memory(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action(format!(
            "删除所选记忆文件（{}）",
            if self.memory_delete_armed {
                i18n::t("确认")
            } else {
                i18n::t("待确认")
            }
        ));
        if self.memory_merge.is_some() {
            self.memory_status =
                i18n::t("正在合并记忆，请等待合并完成或先取消合并后再删除。").to_string();
            self.memory_error = true;
            cx.notify();
            return;
        }
        let count = self.memory_checked.len();
        if count == 0 {
            self.memory_status = i18n::t("请先勾选要删除的记忆文件。").to_string();
            self.memory_error = true;
            self.memory_delete_armed = false;
            cx.notify();
            return;
        }
        if !self.memory_delete_armed {
            self.memory_delete_armed = true;
            self.memory_status = trf!(
                "再点一次确认删除所选的 {} 份记忆（删除后无法恢复）。",
                count
            );
            self.memory_error = false;
            cx.notify();
            return;
        }
        self.delete_checked_memory(cx);
    }

    /// 删除勾选的记忆文件并刷新列表。
    /// Deletes the checked memory files and refreshes the list.
    fn delete_checked_memory(&mut self, cx: &mut Context<Self>) {
        self.memory_delete_armed = false;
        let root = match memory::memory_dir() {
            Ok(root) => root,
            Err(err) => {
                self.memory_status = err;
                self.memory_error = true;
                cx.notify();
                return;
            }
        };
        let targets = self.memory_checked.clone();
        let mut removed = 0usize;
        let mut pruned: Vec<String> = Vec::new();
        let mut failures = Vec::new();
        for rel in &targets {
            match memory::remove_file(&root, rel) {
                Ok(()) => {
                    removed += 1;
                    for dir in memory::prune_empty_dirs(&root, rel) {
                        if !pruned.contains(&dir) {
                            pruned.push(dir);
                        }
                    }
                }
                Err(err) => failures.push(format!("{rel}：{err}")),
            }
        }
        self.memory_checked.clear();
        self.memory_folder_delete_armed = None;
        self.clamp_memory_dir(&root);
        if let Some(selected) = self.memory_selected.clone()
            && targets.iter().any(|rel| rel == &selected)
        {
            self.memory_selected = None;
            self.memory_preview = None;
        }
        // Deleted memories must not stay queued as chat attachments for any bot.
        for set in self.chat_memory_checked.values_mut() {
            for rel in &targets {
                set.remove(rel);
            }
        }
        if self
            .bots
            .get(self.selected)
            .is_some_and(|bot| self.memory_open_for(&bot.id))
        {
            self.refresh_chat_memory_tree();
        }
        self.reload_memory(cx);
        if failures.is_empty() {
            self.memory_status = trf!("已删除 {} 份记忆。", removed);
            if !pruned.is_empty() {
                self.memory_status.push_str(&trf!(
                    "同时清理了 {} 个空文件夹：{}。",
                    pruned.len(),
                    pruned.join("、")
                ));
            }
            self.memory_error = false;
        } else {
            self.memory_status = trf!(
                "已删除 {} 份，{} 份删除失败：{}",
                removed,
                failures.len(),
                failures.join("；")
            );
            if !pruned.is_empty() {
                self.memory_status.push_str(&trf!(
                    "（已清理 {} 个空文件夹：{}）",
                    pruned.len(),
                    pruned.join("、")
                ));
            }
            self.memory_error = true;
        }
        cx.notify();
    }

    /// 删除文件或空文件夹后，把当前浏览目录回退到仍然存在的最深祖先文件夹。
    /// After deleting files or folders, moves the open memory folder back to the deepest existing ancestor.
    fn clamp_memory_dir(&mut self, root: &Path) {
        while !self.memory_dir.is_empty() && !root.join(&self.memory_dir).is_dir() {
            self.memory_dir = match self.memory_dir.rsplit_once('/') {
                Some((parent, _)) => parent.to_string(),
                None => String::new(),
            };
            self.memory_selected = None;
            self.memory_preview = None;
            self.memory_checked.clear();
            self.memory_delete_armed = false;
            self.memory_folder_delete_armed = None;
        }
    }

    /// 删除空文件夹的两步确认：第一次点击待确认，再次点击才真正删除；非空文件夹会直接拒绝。
    /// Two-step empty-folder deletion: the first click arms it, the second deletes it; non-empty folders are rejected up front.
    fn click_delete_memory_folder(
        &mut self,
        rel: String,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action(format!(
            "删除空文件夹 {rel}（{}）",
            if self.memory_folder_delete_armed.as_deref() == Some(rel.as_str()) {
                i18n::t("确认")
            } else {
                i18n::t("待确认")
            }
        ));
        if self.memory_merge.is_some() {
            self.memory_status =
                i18n::t("正在合并记忆，请等待合并完成或先取消合并后再删除。").to_string();
            self.memory_error = true;
            self.memory_folder_delete_armed = None;
            cx.notify();
            return;
        }
        let root = match memory::memory_dir() {
            Ok(root) => root,
            Err(err) => {
                self.memory_status = err;
                self.memory_error = true;
                self.memory_folder_delete_armed = None;
                cx.notify();
                return;
            }
        };
        match memory::dir_is_empty(&root, &rel) {
            Ok(true) => {}
            Ok(false) => {
                self.memory_folder_delete_armed = None;
                self.memory_status = trf!("文件夹「{}」不是空文件夹，请先删除其中的文件。", rel);
                self.memory_error = true;
                cx.notify();
                return;
            }
            Err(err) => {
                self.memory_folder_delete_armed = None;
                self.memory_status = err;
                self.memory_error = true;
                cx.notify();
                return;
            }
        }
        if self.memory_folder_delete_armed.as_deref() != Some(rel.as_str()) {
            self.memory_folder_delete_armed = Some(rel.clone());
            self.memory_delete_armed = false;
            self.memory_status = trf!("再点一次确认删除空文件夹「{}」（删除后无法恢复）。", rel);
            self.memory_error = false;
            cx.notify();
            return;
        }
        self.delete_memory_folder(&rel, cx);
    }

    /// 删除一个空文件夹，自动清理变空的父目录并刷新思维沉淀列表。
    /// Deletes one empty folder, prunes now-empty parents and refreshes the memory browser.
    fn delete_memory_folder(&mut self, rel: &str, cx: &mut Context<Self>) {
        self.memory_folder_delete_armed = None;
        let root = match memory::memory_dir() {
            Ok(root) => root,
            Err(err) => {
                self.memory_status = err;
                self.memory_error = true;
                cx.notify();
                return;
            }
        };
        match memory::remove_empty_dir(&root, rel) {
            Ok(()) => {
                for dir in memory::prune_empty_dirs(&root, rel) {
                    if !self.chat_memory_checked.is_empty() {
                        let prefix = format!("{dir}/");
                        for set in self.chat_memory_checked.values_mut() {
                            set.retain(|item| !item.starts_with(&prefix));
                        }
                    }
                }
                self.clamp_memory_dir(&root);
                self.memory_status = trf!("已删除空文件夹「{}」。", rel);
                self.memory_error = false;
                if self
                    .bots
                    .get(self.selected)
                    .is_some_and(|bot| self.memory_open_for(&bot.id))
                {
                    self.refresh_chat_memory_tree();
                }
            }
            Err(err) => {
                self.memory_status = trf!("删除文件夹「{}」失败：{}", rel, err);
                self.memory_error = true;
            }
        }
        self.reload_memory(cx);
        cx.notify();
    }

    /// 启动无损合并。
    /// Starts a lossless merge of the checked memories.
    fn merge_memory_lossless(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("无损合并所选记忆");
        self.start_memory_merge(memory::MergeMode::Lossless, cx);
    }

    /// 启动压缩合并。
    /// Starts a compact merge of the checked memories.
    fn merge_memory_compact(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("压缩合并所选记忆");
        self.start_memory_merge(memory::MergeMode::Compact, cx);
    }

    /// 校验并用文件夹对应的机器人在后台合并勾选的记忆。
    /// Starts merging the checked memories with the folder's own bot in the background; finish_memory_merge writes the merged file.
    fn start_memory_merge(&mut self, mode: memory::MergeMode, cx: &mut Context<Self>) {
        if self.memory_merge.is_some() {
            self.memory_status =
                i18n::t("已有合并任务正在进行，请等待完成或先取消合并。").to_string();
            self.memory_error = true;
            cx.notify();
            return;
        }
        let Some(folder) = self.memory_current_folder() else {
            self.memory_status =
                i18n::t("请先进入某个机器人的记忆文件夹，再勾选至少 2 份记忆进行合并。")
                    .to_string();
            self.memory_error = true;
            cx.notify();
            return;
        };
        let Some(bot_index) = self.memory_folder_bot(&folder) else {
            self.memory_status = trf!(
                "找不到与文件夹「{}」同名的机器人，这些记忆不支持合并（仍可勾选删除）。",
                folder
            );
            self.memory_error = true;
            cx.notify();
            return;
        };
        if self.memory_checked.len() < 2 {
            self.memory_status = i18n::t("请至少勾选 2 份记忆文件再合并。").to_string();
            self.memory_error = true;
            cx.notify();
            return;
        }
        let root = match memory::memory_dir() {
            Ok(root) => root,
            Err(err) => {
                self.memory_status = err;
                self.memory_error = true;
                cx.notify();
                return;
            }
        };
        // Oldest first: memory file names end with the creation time.
        let mut rels = self.memory_checked.clone();
        rels.sort();
        let mut sources: Vec<(String, String)> = Vec::new();
        for rel in &rels {
            let name = rel.rsplit('/').next().unwrap_or(rel).to_string();
            match memory::read_file(&root, rel) {
                Ok((text, false)) => sources.push((name, text)),
                Ok((_, true)) => {
                    self.memory_status = trf!(
                        "记忆「{}」超过 512 KB，无法完整参与合并；请减少选择后再试。",
                        name
                    );
                    self.memory_error = true;
                    cx.notify();
                    return;
                }
                Err(err) => {
                    self.memory_status = trf!("读取记忆「{}」失败：{}", name, err);
                    self.memory_error = true;
                    cx.notify();
                    return;
                }
            }
        }
        let bot = self.bots[bot_index].clone();
        // 设置可分别给无损合并 / 压缩合并配置自定义提示词与附加 Skill。
        let custom_prompt = match mode {
            memory::MergeMode::Lossless => self.global.merge_lossless_prompt.clone(),
            memory::MergeMode::Compact => self.global.merge_compact_prompt.clone(),
        };
        let mut prompt =
            match memory::build_merge_prompt_with_custom(&bot.name, mode, &sources, &custom_prompt)
            {
                Ok(prompt) => prompt,
                Err(err) => {
                    self.memory_status = err;
                    self.memory_error = true;
                    cx.notify();
                    return;
                }
            };
        let merge_skill_ids: Vec<String> = match mode {
            memory::MergeMode::Lossless => self.global.merge_lossless_skills.clone(),
            memory::MergeMode::Compact => self.global.merge_compact_skills.clone(),
        };
        if let Some(block) = skills::instruction_block_for(&self.skills, &merge_skill_ids) {
            prompt = format!("{block}\n\n---\n\n{prompt}");
        }
        let started = self
            .build_distill_invocation(&bot)
            .and_then(|invocation| runner::spawn_run(&invocation, &prompt));
        let (rx, control) = match started {
            Ok(pair) => pair,
            Err(err) => {
                self.memory_status = trf!("无法启动机器人「{}」进行合并：{}", bot.name, err);
                self.memory_error = true;
                cx.notify();
                return;
            }
        };
        self.memory_merge_seq += 1;
        let seq = self.memory_merge_seq;
        self.memory_delete_armed = false;
        self.memory_merge = Some(MemoryMergeJob {
            seq,
            folder,
            mode,
            sources: sources.iter().map(|(name, _)| name.clone()).collect(),
            control,
        });
        let executor = self.internal_bot_for(&bot);
        let usage_bot = executor.clone();
        let usage_prompt = prompt.clone();
        self.memory_status = trf!(
            "正在用机器人「{}」{} {} 份记忆…",
            executor.name,
            mode.label(),
            sources.len()
        );
        self.memory_error = false;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let mut stdout = String::new();
            let mut stdout_truncated = false;
            let mut outcome: Option<(Option<i32>, bool)> = None;
            let mut usage_sample = None;
            while let Ok(event) = rx.recv().await {
                match event {
                    RunEvent::Stdout(text) => append_capped(
                        &mut stdout,
                        &text,
                        runner::STDOUT_CAP,
                        &mut stdout_truncated,
                    ),
                    RunEvent::Stderr(_) => {}
                    RunEvent::Usage(sample) => usage_sample = Some(sample),
                    RunEvent::Thinking(_)
                    | RunEvent::Rollback { .. }
                    | RunEvent::Phase(_)
                    | RunEvent::Activity(_) => {}
                    RunEvent::Finished {
                        code, cancelled, ..
                    } => {
                        outcome = Some((code, cancelled));
                        break;
                    }
                }
            }
            let _ = stdout_truncated;
            let _ = this.update(cx, |this, cx| {
                this.record_internal_usage(&usage_bot, usage_sample, &usage_prompt, &stdout);
                this.finish_memory_merge(seq, bot, CliOutcome { stdout, outcome }, cx)
            });
        })
        .detach();
    }

    /// 取消进行中的记忆合并。
    /// Cancels the in-flight memory merge.
    fn cancel_memory_merge(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("取消合并记忆");
        let Some(job) = self.memory_merge.take() else {
            return;
        };
        job.control.stop();
        self.memory_status = i18n::t("已取消合并，未生成新的记忆文件。").to_string();
        self.memory_error = false;
        cx.notify();
        // `job` drops here and kills any remaining process.
    }

    /// 合并完成回调：校验输出、写入合并文件并刷新预览。
    /// Finishes a memory merge: validates output, writes the merged file and refreshes the preview.
    fn finish_memory_merge(
        &mut self,
        seq: u64,
        bot: BotConfig,
        cli: CliOutcome,
        cx: &mut Context<Self>,
    ) {
        let CliOutcome { stdout, outcome } = cli;
        if self.memory_merge.as_ref().map(|job| job.seq) != Some(seq) {
            return;
        }
        let Some(job) = self.memory_merge.take() else {
            return;
        };
        let ok = matches!(outcome, Some((Some(0), false)));
        if !ok {
            let cancelled = matches!(outcome, Some((_, true)));
            self.memory_status = if cancelled {
                i18n::t("已取消合并，未生成新的记忆文件。").to_string()
            } else {
                trf!(
                    "{}失败：机器人没有正常返回结果，未生成新的记忆文件。",
                    job.mode.label()
                )
            };
            self.memory_error = !cancelled;
            cx.notify();
            return;
        }
        let body = memory::strip_wrapping_fence(&stdout);
        if body.is_empty() {
            self.memory_status = trf!(
                "{}失败：机器人没有返回内容，未生成新的记忆文件。",
                job.mode.label()
            );
            self.memory_error = true;
            cx.notify();
            return;
        }
        let root = match memory::memory_dir() {
            Ok(root) => root,
            Err(err) => {
                self.memory_status = err;
                self.memory_error = true;
                cx.notify();
                return;
            }
        };
        let (stamp, created_at) = memory::now_stamp();
        let document =
            memory::render_merge_document(&bot.name, job.mode, &job.sources, &body, &created_at);
        match memory::write_merged(&root, &job.folder, &stamp, &document) {
            Ok(path) => {
                let file_name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let rel = path
                    .strip_prefix(&root)
                    .map(|value| value.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_else(|_| format!("{}/{}", job.folder, file_name));
                let parent = rel
                    .rsplit_once('/')
                    .map(|(dir, _)| dir.to_string())
                    .unwrap_or_default();
                self.memory_checked.clear();
                self.memory_delete_armed = false;
                if self.view == View::Studio && self.studio_tab == StudioTab::Memory {
                    if self.memory_dir == parent {
                        self.memory_selected = Some(rel.clone());
                        self.memory_preview_scroll
                            .set_offset(point(px(0.0), px(0.0)));
                    }
                    self.reload_memory(cx);
                }
                self.memory_status = trf!(
                    "{}完成：已生成「{}」，来源 {} 份记忆仍保留，可按需勾选后删除。",
                    job.mode.label(),
                    rel,
                    job.sources.len()
                );
                self.memory_error = false;
                cx.notify();
            }
            Err(err) => {
                self.memory_status = trf!("写入合并记忆失败：{}", err);
                self.memory_error = true;
                cx.notify();
            }
        }
    }

    // ---------- 展示自我 module ----------

    /// 返回展示自我模块的草稿机器人：优先已保存的模块配置，否则默认 Claude Code 并命名为「展示自我」。
    /// Returns the 展示自我 draft bot: the saved module bot, or a default Claude Code bot named 展示自我.
    fn boss_draft_bot(&self) -> BotConfig {
        self.boss.bot.clone().unwrap_or_else(|| {
            let mut bot = BotConfig::default_for(Provider::Claude);
            bot.name = i18n::t("展示自我").to_string();
            bot.skill_ids = Some(Vec::new());
            bot
        })
    }

    /// 刷新 `~/.isme/memory` 下的全部思维沉淀候选文件（不区分机器人与文件类型）；
    /// `reset_selection` 为真时全选候选，否则只保留仍存在的已勾选项。
    /// Refreshes every candidate file under `~/.isme/memory` (any bot, any type);
    /// `reset_selection` selects them all, otherwise only existing checked keys are kept.
    fn refresh_boss_candidates(&mut self, reset_selection: bool) {
        self.boss_filter_year = None;
        self.boss_filter_month = None;
        self.boss_filter_menu = None;
        self.boss_candidate_delete_armed = None;
        let Ok(root) = memory::memory_dir() else {
            self.boss_candidates.clear();
            self.boss_checked.clear();
            return;
        };
        self.boss_candidates = report::collect_memory_candidates(&root);
        let keys: BTreeSet<String> = self
            .boss_candidates
            .iter()
            .map(|candidate| candidate.key.clone())
            .collect();
        if reset_selection {
            self.boss_checked = keys;
        } else {
            self.boss_checked.retain(|key| keys.contains(key));
        }
        self.boss_candidates_scroll
            .set_offset(point(px(0.0), px(0.0)));
    }

    /// 切换单个思维沉淀文件的勾选状态。
    /// Toggles the checked state of one candidate memory file.
    fn toggle_boss_candidate(&mut self, key: String, cx: &mut Context<Self>) {
        self.user_action(format!("勾选/取消展示自我候选文件：{key}"));
        if !self.boss_checked.remove(&key) {
            self.boss_checked.insert(key);
        }
        self.boss_candidate_delete_armed = None;
        self.boss_status.clear();
        self.boss_error = false;
        cx.notify();
    }

    /// 删除候选思维沉淀文件的两步确认：首次点击待确认，再次点击才真正删除文件。
    /// Two-step candidate memory deletion: the first click arms it, the second deletes the file.
    fn click_delete_boss_candidate(
        &mut self,
        key: String,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action(format!(
            "删除候选文件 {key}（{}）",
            if self.boss_candidate_delete_armed.as_deref() == Some(key.as_str()) {
                i18n::t("确认")
            } else {
                i18n::t("待确认")
            }
        ));
        if self.boss_run.is_some() {
            self.boss_status =
                i18n::t("正在生成展示自我报告，请等待完成或先取消生成后再删除思维沉淀文件。")
                    .to_string();
            self.boss_error = true;
            self.boss_candidate_delete_armed = None;
            cx.notify();
            return;
        }
        if self.boss_candidate_delete_armed.as_deref() != Some(key.as_str()) {
            self.boss_candidate_delete_armed = Some(key.clone());
            self.boss_status = trf!(
                "再点一次确认删除思维沉淀文件「{}」（删除后无法恢复）。",
                key
            );
            self.boss_error = false;
            cx.notify();
            return;
        }
        self.delete_boss_candidate(&key, cx);
    }

    /// 删除一份候选思维沉淀文件，同步勾选、列表与记忆页预览状态。
    /// Deletes one candidate memory file and syncs checked keys, the list and memory page preview state.
    fn delete_boss_candidate(&mut self, key: &str, cx: &mut Context<Self>) {
        self.boss_candidate_delete_armed = None;
        let root = match memory::memory_dir() {
            Ok(root) => root,
            Err(err) => {
                self.boss_status = err;
                self.boss_error = true;
                cx.notify();
                return;
            }
        };
        match memory::remove_path(&root, key) {
            Ok(()) => {
                let shown = config::shorten_home(&root.join(key));
                self.boss_checked.remove(key);
                self.boss_candidates
                    .retain(|candidate| candidate.key != key);
                if self.memory_selected.as_deref() == Some(key) {
                    self.memory_selected = None;
                    self.memory_preview = None;
                }
                self.memory_checked.retain(|item| item != key);
                for set in self.chat_memory_checked.values_mut() {
                    set.remove(key);
                }
                let pruned = memory::prune_empty_dirs(&root, key);
                if !pruned.is_empty() {
                    for dir in &pruned {
                        let prefix = format!("{dir}/");
                        for set in self.chat_memory_checked.values_mut() {
                            set.retain(|item| !item.starts_with(&prefix));
                        }
                    }
                    self.clamp_memory_dir(&root);
                }
                self.boss_status = trf!("已删除思维沉淀文件：{}。", shown);
                if !pruned.is_empty() {
                    self.boss_status.push_str(&trf!(
                        "已同时清理 {} 个空文件夹：{}。",
                        pruned.len(),
                        pruned.join("、")
                    ));
                }
                self.boss_error = false;
            }
            Err(err) => {
                self.boss_status = trf!("删除思维沉淀文件「{}」失败：{}", key, err);
                self.boss_error = true;
            }
        }
        cx.notify();
    }

    /// 在系统文件管理器中打开某个展示自我候选文件所在的目录。
    /// Opens the containing directory of one boss candidate file in the system file manager.
    fn open_boss_candidate_dir(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.user_action(format!("在访达打开目录：{}", config::shorten_home(&path)));
        let dir = match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
            _ => PathBuf::from("."),
        };
        if !dir.exists() {
            self.boss_status = trf!("目录不存在：{}", config::shorten_home(&dir));
            self.boss_error = true;
            cx.notify();
            return;
        }
        match std::process::Command::new("open").arg(&dir).spawn() {
            Ok(_) => {
                self.boss_status = trf!("已打开目录 {}", config::shorten_home(&dir));
                self.boss_error = false;
            }
            Err(err) => {
                self.boss_status = trf!("打开目录失败：{}", err);
                self.boss_error = true;
            }
        }
        cx.notify();
    }

    /// 全选或取消全选当前筛选可见的思维沉淀文件。
    /// Selects all or clears the selection of the currently visible candidate memory files.
    fn toggle_all_boss_candidates(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("全选/取消全选展示自我候选文件");
        let keys: BTreeSet<String> = self
            .boss_candidates
            .iter()
            .filter(|candidate| self.boss_candidate_matches_filter(candidate))
            .map(|candidate| candidate.key.clone())
            .collect();
        if !keys.is_empty() && keys.iter().all(|key| self.boss_checked.contains(key)) {
            for key in &keys {
                self.boss_checked.remove(key);
            }
        } else {
            for key in keys {
                self.boss_checked.insert(key);
            }
        }
        self.boss_status.clear();
        self.boss_error = false;
        cx.notify();
    }

    /// 判断候选文件是否满足当前年 / 月筛选条件。
    /// Whether a candidate passes the active year / month filters.
    fn boss_candidate_matches_filter(&self, candidate: &report::MemoryCandidate) -> bool {
        let date = candidate.date;
        self.boss_filter_year.is_none_or(|year| date.year == year)
            && self
                .boss_filter_month
                .is_none_or(|month| date.month == month)
    }

    /// 展开或收起思维沉淀文件列表（下拉框）。
    /// Expands or collapses the candidate memory list dropdown.
    fn toggle_boss_files_open(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action(if self.boss_files_open {
            i18n::t("收起候选文件列表")
        } else {
            i18n::t("展开候选文件列表")
        });
        self.boss_files_open = !self.boss_files_open;
        if !self.boss_files_open {
            self.boss_filter_menu = None;
        }
        cx.notify();
    }

    /// 展开或收起思维沉淀文件的某个日期筛选下拉菜单。
    /// Toggles one date-filter dropdown menu for candidate memory files.
    fn toggle_boss_filter_menu(&mut self, kind: BossFilterMenu, cx: &mut Context<Self>) {
        self.user_action(format!(
            "切换展示自我筛选菜单：{}",
            match kind {
                BossFilterMenu::Year => i18n::t("年"),
                BossFilterMenu::Month => i18n::t("月"),
            }
        ));
        self.boss_filter_menu = if self.boss_filter_menu == Some(kind) {
            None
        } else {
            Some(kind)
        };
        cx.notify();
    }

    /// 设置日期筛选值（`None` 表示该级不限）。
    /// Applies a date-filter value (`None` clears it).
    fn choose_boss_filter(
        &mut self,
        kind: BossFilterMenu,
        value: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        self.user_action(format!(
            "选择展示自我筛选：{} = {}",
            match kind {
                BossFilterMenu::Year => i18n::t("年"),
                BossFilterMenu::Month => i18n::t("月"),
            },
            value
                .map(|v| v.to_string())
                .unwrap_or_else(|| i18n::t("不限").to_string())
        ));
        match kind {
            BossFilterMenu::Year => self.boss_filter_year = value.map(|item| item as i32),
            BossFilterMenu::Month => self.boss_filter_month = value.map(|item| item as u32),
        }
        self.boss_filter_menu = None;
        cx.notify();
    }

    /// 进入合并窗口的展示自我标签：同步模块机器人草稿、默认选中今天并加载已有报告列表与预览。
    /// Enters the combined studio window on the Boss tab: selects today and loads reports.
    fn enter_boss(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.enter_studio(StudioTab::Boss, cx);
    }

    /// 加载展示自我标签的日历默认范围、候选文件与报告列表预览。
    /// Loads the Boss tab's default date range, memory candidates and report preview.
    fn load_boss_view_data(&mut self, _cx: &mut Context<Self>) {
        let today = Date::today();
        self.boss_month = (today.year, today.month);
        self.boss_range_start = Some(today);
        self.boss_range_end = Some(today);
        self.refresh_boss_candidates(true);
        let dir = report::boss_report_dir().ok();
        self.boss_reports = dir
            .as_ref()
            .map(|dir| report::list_reports(dir))
            .unwrap_or_default();
        self.boss_preview = dir.as_ref().and_then(|dir| {
            let name = self.boss_reports.first()?.clone();
            let text = report::read_report(dir, &name).ok()?;
            Some((name, text))
        });
        self.boss_scroll.set_offset(point(px(0.0), px(0.0)));
    }

    /// 打开完整机器人设置页编辑展示自我模块机器人（保存到 boss.json，不写入 bots.json）。
    /// Opens the full bot settings page to edit the 展示自我 module bot (saved to boss.json only).
    fn open_boss_settings(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("打开展示自我设置");
        let mut bot = self.boss_draft_bot();
        if bot.id.trim().is_empty() {
            bot.id = config::new_session_id();
        }
        self.draft = bot;
        self.settings_boss = true;
        self.model_menu_open = false;
        self.model_scroll.set_offset(point(px(0.0), px(0.0)));
        self.refresh_model_options();
        self.sync_fields(window, cx);
        self.view = View::Settings;
        self.settings_status.clear();
        self.settings_error = false;
        self.delete_armed = None;
        self.composer_error = None;
        self.clear_choice = None;
        self.settings_scroll.set_offset(point(px(0.0), px(0.0)));
        self.composer_notice = None;
        let handle = self.fields.name.read(cx).focus_handle();
        defer_focus(handle, window, cx);
        cx.notify();
    }

    /// 在展示自我模块设置页切换模块机器人的 CLI，并填入该 CLI 的默认命令。
    /// Switches the module bot's CLI inside the settings page and fills its default command.
    fn select_settings_boss_provider(
        &mut self,
        provider: Provider,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action(format!("选择展示自我 CLI：{}", provider.label()));
        self.draft.provider = provider;
        let command = provider.default_command().to_string();
        self.draft.command = command.clone();
        self.fields
            .command
            .update(cx, |input, cx| input.set_text(&command, window, cx));
        self.refresh_model_options();
        self.settings_status = trf!("已选择 CLI：{}（保存后生效）", provider.label());
        self.settings_error = false;
        cx.notify();
    }

    /// 校验并保存展示自我模块机器人到独立的 boss.json（不写入 bots.json）。
    /// Validates and saves the 展示自我 module bot into boss.json without touching bots.json.
    fn commit_boss_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_armed = None;
        self.hydrate_draft_from_fields(cx);
        let provider = self.draft.provider;
        if self.draft.name.is_empty() {
            self.draft.name = i18n::t("展示自我").to_string();
        }
        let avatar: String = self.draft.avatar.chars().take(2).collect();
        self.draft.avatar = if avatar.is_empty() {
            provider.default_avatar().to_string()
        } else {
            avatar
        };
        if self.draft.avatar_color >= AVATAR_COLORS.len() {
            self.draft.avatar_color = provider.default_color();
        }
        self.draft.avatar_style = normalize_avatar_style(&self.draft.avatar_style);
        if self.draft.command.is_empty() {
            self.draft.command = provider.default_command();
        }
        if self.draft.tools_preset.is_empty() {
            self.draft.tools_preset = "default".to_string();
        }
        self.draft.skill_ids = Some(self.draft.skill_ids.clone().unwrap_or_default());
        if self.draft.id.trim().is_empty() {
            self.draft.id = config::new_session_id();
        }
        let effective = match runner::effective_bot(&self.draft, &self.global) {
            Ok(effective) => effective,
            Err(err) => {
                self.settings_status = trf!("无法保存：{}", err);
                self.settings_error = true;
                cx.notify();
                return;
            }
        };
        if let Err(err) = runner::validate_bot(&effective) {
            self.settings_status = trf!("无法保存：{}", err);
            self.settings_error = true;
            cx.notify();
            return;
        }
        let mut next = config::BossFile {
            version: config::BOSS_VERSION,
            bot: Some(self.draft.clone()),
        };
        config::sanitize_boss_in_place(&mut next);
        self.boss = next.clone();
        let saved_ok = match config::config_dir().and_then(|dir| config::save_boss(&dir, &mut next))
        {
            Ok(()) => {
                self.settings_status =
                    i18n::t("已保存展示自我模块机器人配置到 boss.json（独立于 bots.json）。")
                        .to_string();
                self.settings_error = false;
                true
            }
            Err(err) => {
                self.settings_status = trf!("已更新当前会话，但保存到磁盘失败：{}", err);
                self.settings_error = true;
                false
            }
        };
        self.sync_fields(window, cx);
        self.banner_copied = false;
        if saved_ok {
            // 保存成功后自动离开设置页（展示自我模块机器人返回工作台）。
            // Leave settings automatically after a successful save (boss bot returns to studio).
            self.leave_settings(window, cx);
        } else {
            cx.notify();
        }
    }

    /// 日历切换到上一个月。
    /// Moves the calendar to the previous month.
    fn boss_prev_month(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("展示自我日历：上一月");
        self.shift_boss_month(-1, cx);
    }

    /// 日历切换到下一个月。
    /// Moves the calendar to the next month.
    fn boss_next_month(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("展示自我日历：下一月");
        self.shift_boss_month(1, cx);
    }

    /// 把日历显示的月份平移若干月。
    /// Shifts the calendar's visible month by the given number of months.
    fn shift_boss_month(&mut self, delta: i32, cx: &mut Context<Self>) {
        let (year, month) = if self.boss_month.0 == 0 {
            let today = Date::today();
            (today.year, today.month)
        } else {
            self.boss_month
        };
        self.boss_month = report::shift_month(year, month, delta);
        cx.notify();
    }

    /// 把日历跳回今天并把时间范围重置为今天单日。
    /// Jumps the calendar to today and resets the range to the single day of today.
    fn boss_select_today(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("展示自我日历：回到今天");
        let today = Date::today();
        self.boss_month = (today.year, today.month);
        self.boss_range_start = Some(today);
        self.boss_range_end = Some(today);
        cx.notify();
    }

    /// 在日历上点击一天：首次或已选双日时重新开始，起止都已选时形成 / 调整时间范围。
    /// Handles a calendar day click: starts a new range or extends / resets the selected range.
    fn boss_pick_day(&mut self, date: Date, cx: &mut Context<Self>) {
        self.user_action(format!(
            "展示自我日历：选择 {}-{:02}-{:02}",
            date.year, date.month, date.day
        ));
        match (self.boss_range_start, self.boss_range_end) {
            (Some(start), Some(end)) if start == end => {
                if date >= start {
                    self.boss_range_end = Some(date);
                } else {
                    self.boss_range_start = Some(date);
                    self.boss_range_end = Some(start);
                }
            }
            (Some(start), Some(end)) if date < start => {
                self.boss_range_start = Some(date);
                self.boss_range_end = Some(end);
            }
            _ => {
                self.boss_range_start = Some(date);
                self.boss_range_end = Some(date);
            }
        }
        cx.notify();
    }

    /// 启动展示自我报告生成：校验日期范围、报告名称与模块机器人，收集材料并调用模块机器人 CLI。
    /// Starts generating a 展示自我 report: validates range, report name and bot, collects materials and spawns the CLI.
    fn start_boss_report(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.user_action(format!("开始生成展示自我报告（名称={}）", {
            let text = self.boss_report_name_input.read(cx).text().to_string();
            if text.trim().is_empty() {
                i18n::t("留空").to_string()
            } else {
                action_summary(&text)
            }
        }));
        if self.boss_run.is_some() {
            self.boss_status =
                i18n::t("已有展示自我报告正在生成中，请等待完成或先取消。").to_string();
            self.boss_error = true;
            cx.notify();
            return;
        }
        let (Some(first), Some(second)) = (self.boss_range_start, self.boss_range_end) else {
            self.boss_status =
                i18n::t("请先在日历中选择时间（单击选单日，再点另一天选起止范围）。").to_string();
            self.boss_error = true;
            cx.notify();
            return;
        };
        let (start, end) = if first <= second {
            (first, second)
        } else {
            (second, first)
        };
        let raw_name = read_field(&self.boss_report_name_input, cx);
        let desired_name = if raw_name.is_empty() {
            report::report_file_name(start, end)
        } else {
            match report::normalize_report_name(&raw_name) {
                Ok(name) => name,
                Err(err) => {
                    self.boss_status = err;
                    self.boss_error = true;
                    cx.notify();
                    return;
                }
            }
        };
        if self.boss_checked.is_empty() {
            self.boss_status =
                i18n::t("请先在思维沉淀列表中勾选至少一份要作为报告材料的文件。").to_string();
            self.boss_error = true;
            cx.notify();
            return;
        }
        let selected = self.boss_checked.clone();
        let Some(bot) = self.boss.bot.clone() else {
            self.boss_status = i18n::t("请先在上方配置并保存展示自我模块的机器人。").to_string();
            self.boss_error = true;
            cx.notify();
            return;
        };
        let memory_root = match memory::memory_dir() {
            Ok(root) => root,
            Err(err) => {
                self.boss_status = err;
                self.boss_error = true;
                cx.notify();
                return;
            }
        };
        let chat_root = match config::chat_dir() {
            Ok(root) => root,
            Err(err) => {
                self.boss_status = err;
                self.boss_error = true;
                cx.notify();
                return;
            }
        };
        let materials = match report::collect_boss_materials(
            &memory_root,
            &chat_root,
            start,
            end,
            Some(&selected),
        ) {
            Ok(materials) => materials,
            Err(err) => {
                self.boss_status = err;
                self.boss_error = true;
                cx.notify();
                return;
            }
        };
        let bot_name = if bot.name.trim().is_empty() {
            i18n::t("展示自我").to_string()
        } else {
            bot.name.trim().to_string()
        };
        let prompt_body = match report::build_boss_prompt(&bot_name, start, end, &materials) {
            Ok(prompt) => prompt,
            Err(err) => {
                self.boss_status = err;
                self.boss_error = true;
                cx.notify();
                return;
            }
        };
        let persona = config::compose_persona_prompt(&bot.role, &bot.system_prompt);
        let skill_ids: Vec<String> = bot.skill_ids.clone().unwrap_or_default();
        let skill_block = skills::instruction_block_for(&self.skills, &skill_ids);
        let mut full_prompt = String::new();
        if !persona.trim().is_empty() {
            full_prompt.push_str(persona.trim());
            full_prompt.push_str("\n\n");
        }
        if let Some(block) = skill_block {
            full_prompt.push_str(block.trim());
            full_prompt.push_str("\n\n");
        }
        full_prompt.push_str(&prompt_body);
        let invocation = match self.build_distill_invocation(&bot) {
            Ok(invocation) => invocation,
            Err(err) => {
                self.boss_status = trf!("无法启动展示自我机器人：{}", err);
                self.boss_error = true;
                cx.notify();
                return;
            }
        };
        let (rx, control) = match runner::spawn_run(&invocation, &full_prompt) {
            Ok(pair) => pair,
            Err(err) => {
                self.boss_status = trf!("无法启动展示自我机器人「{}」：{}", bot_name, err);
                self.boss_error = true;
                cx.notify();
                return;
            }
        };
        self.boss_run_seq += 1;
        let seq = self.boss_run_seq;
        let material_count = materials.len();
        self.boss_run = Some(BossReportJob {
            seq,
            control,
            report_name: desired_name.clone(),
        });
        self.boss_report_name_input
            .update(cx, |input, cx| input.set_text("", window, cx));
        self.boss_status = trf!(
            "正在用机器人「{}」生成 {} 的展示自我报告（报告：{}，材料 {} 份）…",
            bot_name,
            start.range_label(end),
            desired_name,
            material_count
        );
        self.boss_error = false;
        cx.notify();
        let usage_bot = self.internal_bot_for(&bot);
        let usage_prompt = full_prompt.clone();
        cx.spawn(async move |this, cx| {
            let mut stdout = String::new();
            let mut stdout_truncated = false;
            let mut outcome: Option<(Option<i32>, bool)> = None;
            let mut usage_sample = None;
            while let Ok(event) = rx.recv().await {
                match event {
                    RunEvent::Stdout(text) => append_capped(
                        &mut stdout,
                        &text,
                        runner::STDOUT_CAP,
                        &mut stdout_truncated,
                    ),
                    RunEvent::Stderr(_) => {}
                    RunEvent::Usage(sample) => usage_sample = Some(sample),
                    RunEvent::Thinking(_)
                    | RunEvent::Rollback { .. }
                    | RunEvent::Phase(_)
                    | RunEvent::Activity(_) => {}
                    RunEvent::Finished {
                        code, cancelled, ..
                    } => {
                        outcome = Some((code, cancelled));
                        break;
                    }
                }
            }
            let _ = stdout_truncated;
            let _ = this.update(cx, |this, cx| {
                this.record_internal_usage(&usage_bot, usage_sample, &usage_prompt, &stdout);
                this.finish_boss_report(
                    seq,
                    start,
                    end,
                    material_count,
                    CliOutcome { stdout, outcome },
                    cx,
                )
            });
        })
        .detach();
    }

    /// 取消进行中的展示自我报告生成。
    /// Cancels the in-flight 展示自我 report generation.
    fn cancel_boss_report(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("取消生成展示自我报告");
        let Some(job) = self.boss_run.take() else {
            return;
        };
        job.control.stop();
        self.boss_status = i18n::t("已取消生成展示自我报告，未写入报告文件。").to_string();
        self.boss_error = false;
        cx.notify();
        // `job` drops here and kills any remaining process.
    }

    /// 报告生成完成回调：校验输出、按用户指定的名称（重名时追加数字）写入 `~/.isme/report/sb/boss/<名称>.md`。
    /// Finishes report generation: validates output and writes `~/.isme/report/sb/boss/<name>.md` using the chosen name (with a numeric suffix on collision).
    fn finish_boss_report(
        &mut self,
        seq: u64,
        start: Date,
        end: Date,
        material_count: usize,
        cli: CliOutcome,
        cx: &mut Context<Self>,
    ) {
        let CliOutcome { stdout, outcome } = cli;
        if self.boss_run.as_ref().map(|job| job.seq) != Some(seq) {
            return;
        }
        let Some(job) = self.boss_run.take() else {
            return;
        };
        let desired_name = job.report_name.clone();
        let ok = matches!(outcome, Some((Some(0), false)));
        if !ok {
            let cancelled = matches!(outcome, Some((_, true)));
            self.boss_status = if cancelled {
                i18n::t("已取消生成展示自我报告，未写入报告文件。").to_string()
            } else {
                i18n::t("生成展示自我报告失败：机器人没有正常返回结果，未生成报告文件。")
                    .to_string()
            };
            self.boss_error = !cancelled;
            cx.notify();
            return;
        }
        let body = memory::strip_wrapping_fence(&stdout);
        if body.is_empty() {
            self.boss_status =
                i18n::t("生成展示自我报告失败：机器人没有返回内容，未生成报告文件。").to_string();
            self.boss_error = true;
            cx.notify();
            return;
        }
        let dir = match report::boss_report_dir() {
            Ok(dir) => dir,
            Err(err) => {
                self.boss_status = err;
                self.boss_error = true;
                cx.notify();
                return;
            }
        };
        let (_, generated_at) = memory::now_stamp();
        let document =
            report::render_boss_report_document(start, end, &generated_at, material_count, &body);
        // 写入前按启动时确定的名称挑选不重复文件名（重名自动追加数字），避免覆盖已有报告。
        let file_name = match report::unique_report_name(&dir, &desired_name) {
            Ok(name) => name,
            Err(err) => {
                self.boss_status = trf!(
                    "写入展示自我报告失败：{}（目标文件名：{}）",
                    err,
                    desired_name
                );
                self.boss_error = true;
                cx.notify();
                return;
            }
        };
        match report::write_report(&dir, &file_name, &document) {
            Ok(path) => {
                let shown = config::shorten_home(&path);
                self.boss_reports = report::list_reports(&dir);
                self.boss_preview = Some((file_name, document));
                self.boss_status = trf!(
                    "已生成报告：{}（时间范围 {}，使用材料 {} 份）。",
                    shown,
                    start.range_label(end),
                    material_count
                );
                self.boss_error = false;
            }
            Err(err) => {
                self.boss_status =
                    trf!("写入展示自我报告失败：{}（目标文件名：{}）", err, file_name);
                self.boss_error = true;
            }
        }
        cx.notify();
    }

    /// 在展示自我页面打开一份已有报告进行预览。
    /// Loads an existing report into the page preview.
    fn open_boss_report(&mut self, name: String, cx: &mut Context<Self>) {
        self.user_action(format!("预览展示自我报告：{name}"));
        self.boss_report_delete_armed = None;
        let Ok(dir) = report::boss_report_dir() else {
            return;
        };
        match report::read_report(&dir, &name) {
            Ok(text) => {
                self.boss_preview = Some((name, text));
                self.boss_error = false;
            }
            Err(err) => {
                self.boss_status = err;
                self.boss_error = true;
            }
        }
        cx.notify();
    }

    /// 删除报告的两步确认：首次点击待确认，再次点击才真正删除文件。
    /// Two-step report deletion: the first click arms it, the second deletes the file.
    fn click_delete_boss_report(
        &mut self,
        name: String,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action(format!(
            "删除展示自我报告 {name}（{}）",
            if self.boss_report_delete_armed.as_deref() == Some(name.as_str()) {
                i18n::t("确认")
            } else {
                i18n::t("待确认")
            }
        ));
        if self.boss_report_delete_armed.as_deref() != Some(name.as_str()) {
            self.boss_report_delete_armed = Some(name.clone());
            self.boss_status = trf!("再点一次确认删除报告「{}」（删除后无法恢复）。", name);
            self.boss_error = false;
            cx.notify();
            return;
        }
        self.delete_boss_report(&name, cx);
    }

    /// 删除指定报告文件，刷新列表并同步预览与状态提示。
    /// Deletes one report file, refreshes the list and syncs the preview and status.
    fn delete_boss_report(&mut self, name: &str, cx: &mut Context<Self>) {
        self.boss_report_delete_armed = None;
        let Ok(dir) = report::boss_report_dir() else {
            self.boss_status = i18n::t("无法定位报告目录").to_string();
            self.boss_error = true;
            cx.notify();
            return;
        };
        match report::delete_report(&dir, name) {
            Ok(()) => {
                self.boss_reports = report::list_reports(&dir);
                if self
                    .boss_preview
                    .as_ref()
                    .is_some_and(|(current, _)| current == name)
                {
                    self.boss_preview = self.boss_reports.first().and_then(|next| {
                        report::read_report(&dir, next)
                            .ok()
                            .map(|t| (next.clone(), t))
                    });
                }
                self.boss_status = trf!("已删除报告「{}」。", name);
                self.boss_error = false;
            }
            Err(err) => {
                self.boss_reports = report::list_reports(&dir);
                self.boss_status = trf!("删除报告「{}」失败：{}", name, err);
                self.boss_error = true;
            }
        }
        cx.notify();
    }

    /// 打开文件选择器导入外部凝练精华定义。
    /// Opens a file picker to import external *.md skill definitions.
    fn prompt_import_skills(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("导入技能");
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(i18n::t("选择要导入的 Skill 文件（*.md）").into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let paths: Vec<PathBuf> = paths.into_iter().collect();
                if !paths.is_empty() {
                    let _ = this.update(cx, |this, cx| this.import_skills_from_files(paths, cx));
                }
            }
        })
        .detach();
    }

    /// 读取所选凝练精华文件并合并进凝练精华库，随后同步缓存。
    /// Reads the selected *.md skill files, merges them into the skill library and syncs the cache.
    fn import_skills_from_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.user_action(format!("导入技能文件：{} 个", paths.len()));
        let provider = self
            .bots
            .get(self.selected)
            .map(|bot| bot.provider)
            .unwrap_or(Provider::Pi);
        match skills::import_skills_from_files(&paths, provider) {
            Ok(imported) if imported.is_empty() => {
                self.skills_error = true;
                self.skills_status = i18n::t("所选文件中没有可导入的 Skill 内容。").to_string();
                cx.notify();
            }
            Ok(imported) => {
                let mut ids = Vec::new();
                let mut added = 0usize;
                let mut updated = 0usize;
                for skill in imported {
                    let existing = self
                        .skills
                        .iter_mut()
                        .find(|item| item.name.trim() == skill.name.trim());
                    if let Some(target) = existing {
                        target.description = skill.description.clone();
                        target.content = skill.content.clone();
                        target.source_bot = skill.source_bot.clone();
                        target.refined_by = "import".to_string();
                        target.provider = skill.provider;
                        updated += 1;
                        ids.push(target.name.clone());
                    } else {
                        added += 1;
                        ids.push(skill.name.clone());
                        self.skills.push(skill);
                    }
                }
                self.skill_delete_armed = None;
                let source = if paths.len() == 1 {
                    config::shorten_home(&paths[0])
                } else {
                    trf!("{} 个 .md 文件", paths.len())
                };
                let status = trf!(
                    "已从 {} 导入 {} 个 Skill（新增 {}、更新 {}）：{}。",
                    source,
                    added + updated,
                    added,
                    updated,
                    ids.join("、")
                );
                self.persist_skills(Some(status));
                cx.notify();
            }
            Err(err) => {
                self.skills_error = true;
                self.skills_status = trf!("导入 Skill 失败：{}", err);
                cx.notify();
            }
        }
    }

    /// 判断凝练精华是否显式绑定到指定机器人。
    /// Whether skill_id is explicitly bound to the bot at bot_index.
    fn skill_bound_for(bot_index: usize, skill_id: &str, bots: &[BotConfig]) -> bool {
        bots.get(bot_index)
            .and_then(|bot| bot.skill_ids.as_deref())
            .is_none_or(|ids| ids.iter().any(|id| id.as_str() == skill_id))
    }

    /// 返回本次对话中勾选且启用的 Skill id。
    /// Enabled skill ids selected for the bot's current conversation.
    fn selected_chat_skill_ids(&self, bot_index: usize) -> Vec<String> {
        let off = self.chat_skill_off.get(bot_index);
        self.skills
            .iter()
            .filter(|skill| skill.enabled)
            .filter(|skill| Self::skill_bound_for(bot_index, &skill.id, &self.bots))
            .filter(|skill| off.is_none_or(|set| !set.contains(&skill.id)))
            .map(|skill| skill.id.clone())
            .collect()
    }

    /// 切换某个已绑定 Skill 是否参与当前对话。
    /// Toggles whether an enabled, bound skill participates in the current bot's chat.
    fn toggle_chat_skill(&mut self, id: &str, cx: &mut Context<Self>) {
        self.user_action(format!("切换对话技能：{id}"));
        if !self
            .skills
            .iter()
            .any(|skill| skill.enabled && skill.id == id)
        {
            return;
        }
        if !Self::skill_bound_for(self.selected, id, &self.bots) {
            return;
        }
        let index = self.selected;
        if self.chat_skill_off.len() <= index {
            self.chat_skill_off.resize_with(index + 1, BTreeSet::new);
        }
        let off = &mut self.chat_skill_off[index];
        if !off.remove(id) {
            off.insert(id.to_string());
        }
        self.composer_error = None;
        self.composer_notice = None;
        cx.notify();
    }

    /// 返回设置草稿的有效 Skill 绑定列表。
    /// Effective skill ids for the settings draft; None means follow every globally enabled skill.
    fn draft_bound_skill_ids(&self) -> Vec<String> {
        if let Some(ids) = &self.draft.skill_ids {
            return ids.clone();
        }
        self.skills
            .iter()
            .filter(|skill| skill.enabled)
            .map(|skill| skill.id.clone())
            .collect()
    }

    /// 切换设置草稿中的一个 Skill 绑定。
    /// Toggles one skill binding on the settings draft, turning an implicit follow-global draft into an explicit list on first click.
    fn toggle_draft_skill(&mut self, id: &str, cx: &mut Context<Self>) {
        self.user_action(format!("切换新建机器人技能：{id}"));
        if !self.skills.iter().any(|skill| skill.id == id) {
            return;
        }
        let mut ids = self.draft_bound_skill_ids();
        if let Some(position) = ids.iter().position(|existing| existing.as_str() == id) {
            ids.remove(position);
        } else if ids.len() < config::BOT_MAX_BOUND_SKILLS {
            ids.push(id.to_string());
        }
        self.draft.skill_ids = Some(ids);
        self.mark_dirty(cx);
    }

    /// 把草稿的 Skill 绑定恢复为跟随全局启用。
    /// Resets the draft's skill binding to follow every globally enabled skill.
    fn reset_draft_skills(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("重置新建机器人的技能选择");
        if self.draft.skill_ids.is_none() {
            return;
        }
        self.draft.skill_ids = None;
        self.mark_dirty(cx);
    }

    /// 清空对话时清除对话级 Skill 勾选。
    /// Clears per-conversation skill opt-outs when the chat is cleared.
    fn reset_chat_skills(&mut self, bot_index: usize) {
        if let Some(off) = self.chat_skill_off.get_mut(bot_index) {
            off.clear();
        }
    }

    /// 重新读取思维沉淀（共享内容）中全部机器人的机器人 / 日期文件夹与文件，并剔除各机器人勾选中已不存在的路径。
    /// Reloads the shared Memory Warehouse tree and prunes missing paths from every bot's own checks.
    fn refresh_chat_memory_tree(&mut self) {
        self.chat_memory_tree.clear();
        let Ok(root) = memory::memory_dir() else {
            return;
        };
        let Ok(entries) = memory::list_dir(&root, "") else {
            return;
        };
        // 文件创建时间（取不到时退回修改时间，再退回 0），用于整体按创建时间倒序排列。
        let created_key = |rel: &str| -> u128 {
            std::fs::metadata(root.join(rel))
                .ok()
                .and_then(|meta| meta.created().or_else(|_| meta.modified()).ok())
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|dur| dur.as_nanos())
                .unwrap_or(0)
        };
        let mut bots: Vec<(ChatMemoryBot, u128)> = Vec::new();
        for entry in entries.into_iter().filter(|entry| entry.is_dir) {
            let Ok(date_entries) = memory::list_dir(&root, &entry.rel) else {
                continue;
            };
            let mut dates: Vec<(ChatMemoryDate, u128)> = Vec::new();
            for date in date_entries.into_iter().filter(|date| date.is_dir) {
                let Ok(files) = memory::list_dir(&root, &date.rel) else {
                    continue;
                };
                let mut files: Vec<(ChatMemoryFile, u128)> = files
                    .into_iter()
                    .filter(|file| !file.is_dir)
                    .map(|file| {
                        let created = created_key(&file.rel);
                        (
                            ChatMemoryFile {
                                name: file.name,
                                rel: file.rel,
                            },
                            created,
                        )
                    })
                    .collect();
                files.sort_by(|a, b| {
                    b.1.cmp(&a.1)
                        .then_with(|| b.0.name.cmp(&a.0.name))
                        .then_with(|| a.0.rel.cmp(&b.0.rel))
                });
                let newest = files.iter().map(|(_, created)| *created).max().unwrap_or(0);
                let files: Vec<ChatMemoryFile> = files.into_iter().map(|(file, _)| file).collect();
                if files.is_empty() {
                    continue;
                }
                dates.push((
                    ChatMemoryDate {
                        date: date.name,
                        files,
                    },
                    newest,
                ));
            }
            if dates.is_empty() {
                continue;
            }
            dates.sort_by(|a, b| {
                b.1.cmp(&a.1)
                    .then_with(|| b.0.date.cmp(&a.0.date))
                    .then_with(|| a.0.date.cmp(&b.0.date))
            });
            let newest = dates.iter().map(|(_, created)| *created).max().unwrap_or(0);
            let dates: Vec<ChatMemoryDate> = dates.into_iter().map(|(date, _)| date).collect();
            bots.push((
                ChatMemoryBot {
                    folder: entry.name,
                    dates,
                },
                newest,
            ));
        }
        bots.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| a.0.folder.cmp(&b.0.folder).reverse())
        });
        let bots: Vec<ChatMemoryBot> = bots.into_iter().map(|(bot, _)| bot).collect();
        let known: BTreeSet<String> = bots
            .iter()
            .flat_map(|bot| {
                bot.dates
                    .iter()
                    .flat_map(|date| date.files.iter().map(|file| file.rel.clone()))
            })
            .collect();
        for set in self.chat_memory_checked.values_mut() {
            set.retain(|rel| known.contains(rel));
        }
        self.chat_memory_tree = bots;
    }

    /// 开关当前机器人独立的「喂给 AI 记忆」；开启时自动展开记忆选择面板。
    /// Toggles the selected bot's own "feed memories to the AI" switch; enabling also opens the picker.
    fn toggle_chat_memory_on(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("切换「对话记忆喂给 AI」开关");
        let Some(bot_id) = self.bots.get(self.selected).map(|bot| bot.id.clone()) else {
            return;
        };
        let next = !self.memory_on_for(&bot_id);
        if next {
            self.chat_memory_open.insert(bot_id.clone(), true);
            self.chat_memory_scroll.set_offset(point(px(0.0), px(0.0)));
            self.refresh_chat_memory_tree();
        }
        self.chat_memory_on.insert(bot_id, next);
        self.composer_error = None;
        cx.notify();
    }

    /// 展开或收起当前机器人自己的记忆选择面板（面板列出共享思维沉淀，展开态与勾选均按机器人各自独立）。
    /// Expands or collapses the selected bot's own memory picker (shared tree, per-bot expanded state and checks).
    fn toggle_chat_memory_picker(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("展开/收起对话记忆选择面板");
        let Some(bot_id) = self.bots.get(self.selected).map(|bot| bot.id.clone()) else {
            return;
        };
        let next = !self.memory_open_for(&bot_id);
        self.chat_memory_open.insert(bot_id, next);
        if next {
            self.chat_memory_scroll.set_offset(point(px(0.0), px(0.0)));
            self.refresh_chat_memory_tree();
        }
        cx.notify();
    }

    /// 判断指定机器人是否开启了「喂给 AI 记忆」（按 bot.id 读取，缺省关闭）。
    /// Whether the bot with the given id has "feed memories to the AI" switched on.
    fn memory_on_for(&self, bot_id: &str) -> bool {
        self.chat_memory_on.get(bot_id).copied().unwrap_or(false)
    }

    /// 判断指定机器人的记忆选择面板是否展开（按 bot.id 读取，缺省收起）。
    /// Whether the memory picker panel is expanded for the bot with the given id.
    fn memory_open_for(&self, bot_id: &str) -> bool {
        self.chat_memory_open.get(bot_id).copied().unwrap_or(false)
    }

    /// 为当前机器人勾选或取消一份要喂给 AI 的记忆文件；首次勾选会自动开启该机器人的「喂给 AI」。
    /// Checks or unchecks one memory file for the selected bot only; checking also enables feeding for it.
    fn toggle_chat_memory_file(&mut self, rel: String, cx: &mut Context<Self>) {
        self.user_action(format!("勾选/取消对话记忆文件：{rel}"));
        let Some(bot_id) = self.bots.get(self.selected).map(|bot| bot.id.clone()) else {
            return;
        };
        let will_check = !self
            .chat_memory_checked
            .get(&bot_id)
            .is_some_and(|set| set.contains(&rel));
        if will_check {
            self.chat_memory_checked
                .entry(bot_id.clone())
                .or_default()
                .insert(rel);
            self.chat_memory_on.insert(bot_id, true);
        } else if let Some(set) = self.chat_memory_checked.get_mut(&bot_id) {
            set.remove(&rel);
        }
        self.composer_error = None;
        cx.notify();
    }

    /// 为当前机器人整日全选或取消某个记忆机器人日期文件夹下的全部文件；只影响当前机器人。
    /// Checks or unchecks one date folder's files for the selected bot only.
    fn toggle_chat_memory_date(
        &mut self,
        memory_bot_index: usize,
        date_index: usize,
        cx: &mut Context<Self>,
    ) {
        self.user_action(format!(
            "勾选/取消对话记忆日期分组（第 {} 个机器人来源 / 第 {} 个日期）",
            memory_bot_index + 1,
            date_index + 1
        ));
        let Some(bot_id) = self.bots.get(self.selected).map(|bot| bot.id.clone()) else {
            return;
        };
        let Some(files) = self
            .chat_memory_tree
            .get(memory_bot_index)
            .and_then(|group| group.dates.get(date_index))
            .map(|group| group.files.clone())
        else {
            return;
        };
        if files.is_empty() {
            return;
        }
        let all_on = self
            .chat_memory_checked
            .get(&bot_id)
            .is_some_and(|set| files.iter().all(|file| set.contains(&file.rel)));
        {
            let set = self.chat_memory_checked.entry(bot_id.clone()).or_default();
            for file in &files {
                if all_on {
                    set.remove(&file.rel);
                } else {
                    set.insert(file.rel.clone());
                }
            }
        }
        if !all_on {
            self.chat_memory_on.insert(bot_id, true);
        }
        self.composer_error = None;
        cx.notify();
    }

    /// 关闭当前机器人的「喂给 AI」并清空该机器人自己的记忆勾选，不影响其它机器人。
    /// Turns feeding off and clears the selected bot's own memory checks without touching other bots.
    fn clear_chat_memory(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.user_action("清空对话记忆选择");
        let Some(bot_id) = self.bots.get(self.selected).map(|bot| bot.id.clone()) else {
            return;
        };
        if let Some(set) = self.chat_memory_checked.get_mut(&bot_id) {
            set.clear();
        }
        self.chat_memory_on.insert(bot_id, false);
        self.composer_error = None;
        cx.notify();
    }

    /// 返回指定机器人本轮将喂给 AI 的记忆文件相对路径（读取该机器人自己的开关与勾选，按路径排序）。
    /// Memory paths the given bot feeds to the AI this turn from its own switch and checks (sorted).
    fn selected_chat_memory_refs(&self, bot_index: usize) -> Vec<String> {
        let Some(bot) = self.bots.get(bot_index) else {
            return Vec::new();
        };
        if !self.memory_on_for(&bot.id) {
            return Vec::new();
        }
        self.chat_memory_checked
            .get(&bot.id)
            .map(|set| set.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// 启用或停用一个 Skill。
    /// Enables or disables one skill.
    fn toggle_skill_enabled(&mut self, id: &str, cx: &mut Context<Self>) {
        self.user_action(format!("启用/停用技能：{id}"));
        let Some(index) = self.skills.iter().position(|skill| skill.id == id) else {
            return;
        };
        self.skills[index].enabled = !self.skills[index].enabled;
        let enabled = self.skills[index].enabled;
        let name = self.skills[index].name.clone();
        self.skill_delete_armed = None;
        let status = if enabled {
            trf!(
                "已启用 Skill「{}」：可在机器人设置中绑定给具体机器人，也可在对话框的「对话 Skill」中临时选择。",
                name
            )
        } else {
            trf!("已停用 Skill「{}」：所有机器人对话都不会再使用它。", name)
        };
        self.persist_skills(Some(status));
        cx.notify();
    }

    /// 复制某个 Skill 的正文到剪贴板。
    /// Copies a skill's content to the clipboard.
    fn copy_skill_content(&mut self, id: &str, cx: &mut Context<Self>) {
        self.user_action(format!("复制技能内容：{id}"));
        let Some(skill) = self.skills.iter().find(|skill| skill.id == id) else {
            return;
        };
        let name = skill.name.clone();
        let content = skill.content.clone();
        cx.write_to_clipboard(ClipboardItem::new_string(content));
        self.skill_delete_armed = None;
        self.skills_error = false;
        self.skills_status = trf!("已复制 Skill「{}」的内容。", name);
        cx.notify();
    }

    /// 删除 Skill 的两步确认。
    /// Two-step confirmation for deleting a skill.
    fn request_delete_skill(&mut self, id: &str, cx: &mut Context<Self>) {
        self.user_action(format!("删除技能：{id}"));
        let Some(position) = self.skills.iter().position(|skill| skill.id == id) else {
            return;
        };
        if self.skill_delete_armed.as_deref() != Some(id) {
            self.skill_delete_armed = Some(id.to_string());
            let name = self.skills[position].name.clone();
            self.skills_error = false;
            self.skills_status = trf!("再次点击“确认删除”将移除 Skill「{}」。", name);
            cx.notify();
            return;
        }
        let skill = self.skills.remove(position);
        self.skill_delete_armed = None;
        self.persist_skills(Some(trf!("已删除 Skill「{}」。", skill.name)));
        cx.notify();
    }

    // ---------- Rendering helpers ----------

    /// 返回设置页展示的头像预览文本。
    /// Avatar preview glyph shown in the settings form.
    fn avatar_preview(&self, cx: &App) -> String {
        let typed: String = self
            .fields
            .avatar
            .read(cx)
            .text()
            .trim()
            .chars()
            .take(2)
            .collect();
        if typed.is_empty() {
            self.draft.provider.default_avatar().to_string()
        } else {
            typed
        }
    }

    // ---------- Chat view ----------

    /// 渲染侧栏唯一的「工作台」入口（合并凝练精华、展示自我、任务队列、CLI 更新与思维沉淀）。
    /// Sidebar entry for the unified studio workbench (skills, showcase, tasks, CLI updates and memory).
    fn render_studio_nav(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let active = self.view == View::Studio;
        let distilling = self.any_distilling();
        let available = self.cli_update_available_count();
        let (summary, tint, soft) = if distilling {
            (
                i18n::t("正在精炼对话…").to_string(),
                pal().amber,
                pal().amber_soft,
            )
        } else if self.cli_update_checking {
            (
                i18n::t("正在检查 CLI 版本…").to_string(),
                pal().accent,
                pal().accent_soft,
            )
        } else if available > 0 {
            (
                trf!("{} 个 CLI 可更新", available),
                pal().amber,
                pal().amber_soft,
            )
        } else {
            (
                i18n::t("凝练精华 · 展示自我 · 任务队列 · CLI 更新 · 思维沉淀").to_string(),
                pal().accent,
                pal().accent_soft,
            )
        };
        div()
            .id("open-studio")
            .flex()
            .items_center()
            .gap(px(10.0))
            .w_full()
            .px(px(8.0))
            .py(px(8.0))
            .mb(px(6.0))
            .rounded_xl()
            .cursor_pointer()
            .bg(if active {
                rgb(soft)
            } else {
                rgb(pal().sidebar)
            })
            .hover(move |style| {
                if active {
                    style.bg(rgb(soft))
                } else {
                    style.bg(rgb(pal().soft))
                }
            })
            .on_click(cx.listener(Self::open_studio))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .size(px(28.0))
                    .rounded_lg()
                    .bg(rgb(if active { tint } else { pal().soft }))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(if active { pal().accent_ink } else { tint }))
                    .child(i18n::t("台")),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(if active { tint } else { pal().ink }))
                            .truncate()
                            .child(i18n::t("工作台")),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgb(if available > 0 || distilling {
                                tint
                            } else {
                                pal().muted
                            }))
                            .truncate()
                            .child(summary),
                    ),
            )
    }

    /// 渲染侧栏「思维沉淀」入口。
    /// 渲染一张侧栏机器人卡片（群聊与未加入群聊共用）。
    /// One sidebar bot card, used by both grouped and ungrouped sections.
    fn bot_sidebar_row(&self, index: usize, cx: &mut Context<Self>) -> Div {
        let bot = &self.bots[index];
        let bot_id = bot.id.clone();
        let selected = index == self.selected;
        let status = &self.statuses[index];
        let running = self.bot_running(index);
        let update_ready = self.cli_update_available_for(bot.provider, &bot.command);
        let (dot, state) = if running {
            (pal().amber, i18n::t("运行中…"))
        } else if status.found {
            (pal().accent, i18n::t("已就绪"))
        } else {
            (pal().danger, i18n::t("未安装"))
        };
        let card = div()
            .id(format!("bot-{index}"))
            .flex()
            .items_center()
            .gap(px(10.0))
            .flex_1()
            .min_w_0()
            .px(px(8.0))
            .py(px(8.0))
            .rounded_xl()
            .cursor_pointer()
            .bg(if selected {
                rgb(pal().surface)
            } else {
                rgb(pal().sidebar)
            })
            .border_1()
            .border_color(if selected {
                rgb(pal().line)
            } else {
                rgb(pal().sidebar)
            })
            .hover(move |style| {
                if selected {
                    style.bg(rgb(pal().surface)).border_color(rgb(pal().line))
                } else {
                    style.bg(rgb(pal().soft)).border_color(rgb(pal().soft))
                }
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.select_bot(index, window, cx)
            }))
            .child(
                div()
                    .id(format!("bot-settings-{index}"))
                    .relative()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .p(px(2.0))
                    .rounded_xl()
                    .cursor_pointer()
                    .hover(move |style| style.bg(rgb(pal().soft)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.open_settings_for(index, window, cx);
                    }))
                    .child(bot_avatar_tile(bot, 34.0, 15.0))
                    .child(
                        div()
                            .absolute()
                            .right_0()
                            .bottom_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(13.0))
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(pal().line))
                            .bg(rgb(pal().surface))
                            .text_size(px(8.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(pal().muted))
                            .child(i18n::t("设")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(pal().ink))
                            .truncate()
                            .child(bot.name.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(div().size(px(5.0)).rounded_full().bg(rgb(dot)))
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(rgb(pal().muted))
                                    .truncate()
                                    .child(format!("{} · {}", bot.provider.label(), state)),
                            )
                            .when(update_ready, |this| {
                                this.child(
                                    div()
                                        .id(format!("bot-update-badge-{index}"))
                                        .px(px(5.0))
                                        .py(px(1.0))
                                        .rounded_full()
                                        .border_1()
                                        .border_color(rgb(pal().amber))
                                        .bg(rgb(pal().amber_soft))
                                        .text_size(px(9.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(pal().amber_ink))
                                        .cursor_pointer()
                                        .on_click(cx.listener(
                                            |this, _: &ClickEvent, _window, cx| {
                                                cx.stop_propagation();
                                                this.user_action("打开 CLI 更新");
                                                this.enter_studio(StudioTab::CliUpdates, cx);
                                                cx.notify();
                                            },
                                        ))
                                        .child(i18n::t("可更新")),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .id(format!("usage-bot-{index}"))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(22.0))
                    .flex_shrink_0()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(pal().line_soft))
                    .bg(rgb(pal().surface))
                    .text_size(px(9.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(pal().muted))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(pal().soft)).text_color(rgb(pal().ink)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                        this.open_usage_popover(Some(bot_id.clone()), cx);
                    }))
                    .child(i18n::t("耗")),
            );
        div().flex().items_center().w_full().mb(px(4.0)).child(card)
    }

    /// 渲染展开状态的侧栏。
    /// Renders the expanded sidebar (brand, groups, bots, nav entries).
    fn render_sidebar(&self, cx: &mut Context<Self>) -> Div {
        if self.sidebar_collapsed {
            return self.render_sidebar_rail(cx);
        }
        let mut sidebar = div()
            .flex()
            .flex_col()
            .w(px(self.sidebar_w))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(pal().sidebar))
            .border_r_1()
            .border_color(rgb(pal().line_soft))
            .px(px(12.0))
            .pt(px(16.0))
            .pb(px(12.0))
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(6.0))
                    .pb(px(18.0))
                    .when(pal().dawn, |this| {
                        this.child(
                            div()
                                .absolute()
                                .left_0()
                                .bottom_0()
                                .w_full()
                                .h(px(4.0))
                                .rounded_full()
                                .overflow_hidden()
                                .child(dawn_horizon("sidebar-dawn-bar")),
                        )
                    })
                    .when(pal().warp, |this| {
                        this.rounded_xl()
                            .overflow_hidden()
                            .child(warp_starfield("sidebar-warp-stars"))
                    })
                    .when(pal().rainbow, |this| {
                        this.child(
                            div()
                                .absolute()
                                .left_0()
                                .bottom_0()
                                .w_full()
                                .h(px(4.0))
                                .rounded_full()
                                .overflow_hidden()
                                .child(rainbow_ribbon("sidebar-rainbow-bar")),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(34.0))
                                    .flex_shrink_0()
                                    .rounded_xl()
                                    .bg(accent_gradient())
                                    .shadow(soft_shadow(0.24, 12.0, 4.0))
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(pal().accent_ink))
                                    .child("I"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_size(px(15.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("IsMe"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(rgb(pal().muted))
                                            .child(i18n::t("机器革命者")),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("collapse-sidebar")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(24.0))
                            .flex_shrink_0()
                            .rounded_lg()
                            .border_1()
                            .border_color(rgb(pal().line))
                            .bg(rgb(pal().sidebar))
                            .text_size(px(13.0))
                            .text_color(rgb(pal().muted))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(pal().soft)).text_color(rgb(pal().ink)))
                            .on_click(cx.listener(Self::collapse_sidebar))
                            .child("«"),
                    ),
            )
            .child(
                div()
                    .px(px(6.0))
                    .pb(px(8.0))
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(pal().faint))
                    .child(if self.bots.is_empty() {
                        i18n::t("机器人").to_string()
                    } else {
                        trf!("机器人 · {}", self.bots.len())
                    }),
            );

        let mut list = div()
            .id("bot-list")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll();
        let mut sections = div().flex().flex_col().w_full();
        for group in &self.groups {
            let group_id = group.id.clone();
            let name = group.name.clone();
            let armed = self.group_delete_armed.as_deref() == Some(group_id.as_str());
            let active = self.view == View::GroupChat
                && self
                    .group_chat_view
                    .as_ref()
                    .is_some_and(|view| view.group_id == group.id);
            let counts = self
                .group_status_counts
                .get(&group.id)
                .copied()
                .unwrap_or((0, 0));
            let count = self
                .bots
                .iter()
                .filter(|bot| bot.group_id == group.id)
                .count();
            let open_id = group_id.clone();
            let metrics = group_box_metrics(&self.group_box_size);
            // 选中群聊的底色随主题变化（accent_soft 在各主题下分别为淡蓝 / 深青 / 淡紫，不使用纯白 surface）。
            let header = div()
                .id(format!("group-header-{group_id}"))
                .flex()
                .items_center()
                .gap(px(metrics.gap))
                .w_full()
                .px(px(metrics.pad_x))
                .py(px(metrics.pad_y))
                .mb(px(2.0))
                .rounded_lg()
                .border_1()
                .border_color(rgb(if active {
                    pal().accent
                } else {
                    pal().line_soft
                }))
                .bg(rgb(if active {
                    pal().accent_soft
                } else {
                    pal().sidebar
                }))
                .child(
                    div()
                        .id(format!("group-chat-open-{group_id}"))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .cursor_pointer()
                        .text_size(px(metrics.font))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(if active { pal().accent } else { pal().muted }))
                        .hover(|style| style.text_color(rgb(pal().accent)))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.open_group_chat(&open_id, window, cx);
                        }))
                        .child(format!(
                            "{name} · {count} · w {} / r {}",
                            counts.0, counts.1
                        )),
                )
                .child({
                    let add_id = group_id.clone();
                    div()
                        .id(format!("group-add-bot-{group_id}"))
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(metrics.action))
                        .rounded_lg()
                        .cursor_pointer()
                        .text_size(px(metrics.action_font))
                        .text_color(rgb(pal().accent))
                        .hover(|style| style.bg(rgb(pal().soft)))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.open_create_for_group(&add_id, window, cx);
                        }))
                        .child("＋")
                })
                .child(
                    div()
                        .id(format!("group-delete-{group_id}"))
                        .flex()
                        .items_center()
                        .justify_center()
                        .px(px(metrics.chip_px))
                        .py(px(metrics.chip_py))
                        .rounded_lg()
                        .cursor_pointer()
                        .border_1()
                        .border_color(rgb(if armed { pal().danger } else { pal().line }))
                        .bg(rgb(if armed {
                            pal().danger_soft
                        } else if active {
                            pal().accent_soft
                        } else {
                            pal().sidebar
                        }))
                        .text_size(px(metrics.chip_font))
                        .text_color(rgb(pal().danger))
                        .hover(|style| style.bg(rgb(pal().danger_soft)))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.toggle_delete_group(group_id.clone(), window, cx);
                        }))
                        .child(if armed {
                            i18n::t("确认删除")
                        } else {
                            i18n::t("删除")
                        }),
                );
            sections = sections.child(header);
        }
        let ungrouped: Vec<usize> = self
            .bots
            .iter()
            .enumerate()
            .filter(|(_, bot)| bot.group_id.is_empty())
            .map(|(index, _)| index)
            .collect();
        if !ungrouped.is_empty() {
            sections = sections.child(
                div()
                    .px(px(6.0))
                    .pt(px(8.0))
                    .pb(px(4.0))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(pal().faint))
                    .child(i18n::t("未加入群聊")),
            );
            for index in ungrouped {
                sections = sections.child(self.bot_sidebar_row(index, cx));
            }
        }
        list = list.child(sections);

        if self.bots.is_empty() {
            list = list.child(
                div()
                    .px(px(6.0))
                    .pb(px(10.0))
                    .text_size(px(11.5))
                    .line_height(px(17.0))
                    .text_color(rgb(pal().muted))
                    .child(i18n::t(
                        "还没有机器人。点击下方按钮，可先创建群聊，或选择 CLI 创建机器人。",
                    )),
            );
        }
        list = list
            .child(
                div()
                    .id("new-bot")
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.0))
                    .w_full()
                    .py(px(9.0))
                    .mb(px(6.0))
                    .rounded_xl()
                    .border_1()
                    .border_color(rgb(pal().ok_line))
                    .bg(rgb(pal().accent_soft))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(pal().accent))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(pal().ok_soft)).border_color(rgb(pal().accent)))
                    .on_click(cx.listener(Self::open_create))
                    .child(i18n::t("＋ 新建机器人")),
            )
            .child(
                div()
                    .id("new-group")
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.0))
                    .w_full()
                    .py(px(9.0))
                    .mb(px(6.0))
                    .rounded_xl()
                    .border_1()
                    .border_color(rgb(pal().line))
                    .bg(rgb(pal().soft))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(pal().ink))
                    .cursor_pointer()
                    .hover(|style| {
                        style
                            .bg(rgb(pal().brand_bg))
                            .border_color(rgb(pal().accent))
                    })
                    .on_click(cx.listener(Self::open_create_group))
                    .child(i18n::t("＋ 创建群聊")),
            );
        sidebar = sidebar.child(list);
        sidebar = sidebar.child(self.render_studio_nav(cx));
        sidebar.child(
            div()
                .border_t_1()
                .border_color(rgb(pal().line_soft))
                .pt(px(10.0))
                .px(px(4.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(rgb(pal().faint))
                                .child(concat!("v", env!("CARGO_PKG_VERSION"))),
                        )
                        .child(
                            btn_subtle(div().id("open-global-search").child(i18n::t("搜索")))
                                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.toggle_search_popover(window, cx)
                                })),
                        )
                        .child(
                            btn_subtle(div().id("open-global-settings").child(i18n::t("设置")))
                                .on_click(cx.listener(Self::open_global_settings)),
                        ),
                )
                .child(
                    div()
                        .px(px(10.0))
                        .text_size(px(10.5))
                        .text_color(rgb(pal().faint))
                        .truncate()
                        .child(i18n::t("bots.json · 记录 ~/.isme/chat")),
                ),
        )
    }

    /// 渲染折叠状态的侧栏窄条。
    /// Renders the collapsed sidebar rail (brand, bot avatars, key actions).
    fn render_sidebar_rail(&self, cx: &mut Context<Self>) -> Div {
        let rail_button = |id: &'static str, label: &'static str, active: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .size(px(34.0))
                .flex_shrink_0()
                .rounded_xl()
                .border_1()
                .border_color(if active {
                    rgb(pal().line)
                } else {
                    rgb(pal().line_soft)
                })
                .bg(if active {
                    rgb(pal().surface)
                } else {
                    rgb(pal().sidebar)
                })
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(if active { pal().ink } else { pal().muted }))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(pal().soft)).text_color(rgb(pal().ink)))
                .child(label)
        };
        let mut rail = div()
            .flex()
            .flex_col()
            .items_center()
            .w(px(RAIL_W))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(pal().sidebar))
            .border_r_1()
            .border_color(rgb(pal().line))
            .pt(px(14.0))
            .pb(px(12.0))
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(32.0))
                    .rounded_xl()
                    .bg(rgb(pal().brand_bg))
                    .border_1()
                    .border_color(rgb(pal().line))
                    .child(div().size(px(8.0)).rounded_full().bg(rgb(pal().amber))),
            )
            .child(
                rail_button("expand-sidebar", "»", false)
                    .on_click(cx.listener(Self::expand_sidebar)),
            )
            .child(
                div()
                    .w(px(26.0))
                    .h(px(1.0))
                    .bg(rgb(pal().line_soft))
                    .my(px(2.0)),
            );

        let mut bots = div()
            .id("bot-rail")
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.0))
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll();
        for (index, bot) in self.bots.iter().enumerate() {
            let selected = index == self.selected;
            let running = self.bot_running(index);
            let border = if running {
                rgb(pal().amber)
            } else if selected {
                rgb(pal().line)
            } else {
                rgb(pal().sidebar)
            };
            let mini_bg = if selected {
                rgb(pal().surface)
            } else {
                rgb(pal().sidebar)
            };
            bots = bots.child(
                div()
                    .id(("bot-mini", index))
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(40.0))
                    .flex_shrink_0()
                    .rounded_xl()
                    .cursor_pointer()
                    .border_1()
                    .border_color(border)
                    .bg(mini_bg)
                    .hover(move |style| style.bg(rgb(pal().soft)).border_color(rgb(pal().line)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.open_settings_for(index, window, cx);
                    }))
                    .child(bot_avatar_tile(bot, 30.0, 14.0))
                    .when(
                        self.cli_update_available_for(bot.provider, &bot.command),
                        |this| {
                            this.child(
                                div()
                                    .absolute()
                                    .top(px(1.0))
                                    .right(px(1.0))
                                    .size(px(9.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(rgb(pal().sidebar))
                                    .bg(rgb(pal().amber)),
                            )
                        },
                    )
                    .child(
                        div()
                            .absolute()
                            .right(px(1.0))
                            .bottom(px(1.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(12.0))
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(pal().line))
                            .bg(rgb(pal().surface))
                            .text_size(px(7.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(pal().muted))
                            .child(i18n::t("设")),
                    ),
            );
        }
        bots = bots.child(
            div()
                .id("new-bot-mini")
                .flex()
                .items_center()
                .justify_center()
                .size(px(34.0))
                .flex_shrink_0()
                .rounded_xl()
                .border_1()
                .border_color(rgb(pal().line))
                .bg(rgb(pal().sidebar))
                .text_size(px(15.0))
                .text_color(rgb(pal().ink))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(pal().soft)))
                .on_click(cx.listener(Self::open_create))
                .child("＋"),
        );
        rail = rail.child(bots);
        rail = rail.child(
            rail_button("open-studio-mini", i18n::t("台"), self.view == View::Studio)
                .on_click(cx.listener(Self::open_studio)),
        );
        rail = rail.child(
            rail_button("open-global-search-mini", i18n::t("搜"), self.search_open).on_click(
                cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.toggle_search_popover(window, cx)
                }),
            ),
        );
        rail.child(
            rail_button(
                "open-global-settings-mini",
                i18n::t("总"),
                self.view == View::Global,
            )
            .on_click(cx.listener(Self::open_global_settings)),
        )
    }

    /// 渲染无机器人时的欢迎页。
    /// Renders the welcome page shown when no bot exists.
    fn render_welcome(&self, cx: &mut Context<Self>) -> Div {
        let brand = div()
            .flex()
            .items_center()
            .justify_center()
            .size(px(64.0))
            .rounded_2xl()
            .bg(accent_gradient())
            .shadow(soft_shadow(0.26, 24.0, 10.0))
            .text_size(px(30.0))
            .font_weight(FontWeight::BOLD)
            .text_color(rgb(pal().accent_ink))
            .child("I");
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(rgb(pal().paper))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .justify_center()
                    .px(px(24.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(14.0))
                            .w_full()
                            .max_w(px(580.0))
                            .px(px(38.0))
                            .py(px(36.0))
                            .rounded_2xl()
                            .border_1()
                            .border_color(rgb(pal().line_soft))
                            .bg(rgb(pal().surface))
                            .shadow(soft_shadow(0.07, 36.0, 14.0))
                            .when(pal().dawn, |this| {
                                this.child(
                                    div()
                                        .relative()
                                        .w_full()
                                        .h(px(40.0))
                                        .mb(px(6.0))
                                        .rounded_xl()
                                        .overflow_hidden()
                                        .border_1()
                                        .border_color(rgb(0xCFDFEE))
                                        .child(dawn_horizon("welcome-dawn-ribbon")),
                                )
                            })
                            .when(pal().warp, |this| {
                                this.child(
                                    div()
                                        .relative()
                                        .w_full()
                                        .h(px(96.0))
                                        .mb(px(6.0))
                                        .rounded_xl()
                                        .overflow_hidden()
                                        .border_1()
                                        .border_color(rgb(0x3C4B85))
                                        .child(warp_starfield("welcome-warp-stars")),
                                )
                            })
                            .when(pal().rainbow, |this| {
                                this.child(
                                    div()
                                        .relative()
                                        .w_full()
                                        .h(px(40.0))
                                        .mb(px(6.0))
                                        .rounded_xl()
                                        .overflow_hidden()
                                        .border_1()
                                        .border_color(rgb(0xE3D9F0))
                                        .child(rainbow_ribbon("welcome-rainbow-ribbon")),
                                )
                            })
                            .child(brand)
                            .child(
                                div()
                                    .text_size(px(24.0))
                                    .font_weight(FontWeight::BOLD)
                                    .child(i18n::t("创建你的第一个机器人")),
                            )
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .line_height(px(22.0))
                                    .text_color(rgb(pal().muted))
                                    .text_center()
                                    .child(
                                        i18n::t("IsMe 不会预置机器人。点击“新建机器人”，选择这个机器人要调用的 CLI（Claude Code、WorkBuddy CLI、Codex、Gemini、Qwen、Kimi 等），创建后再按需配置名称、模型、权限与系统提示词。"),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(10.0))
                                    .child(
                                        btn_primary(
                                            div().id("new-bot-empty").child(i18n::t("＋ 新建机器人")),
                                        )
                                        .on_click(cx.listener(Self::open_create)),
                                    )
                                    .child(
                                        btn_ghost(
                                            div()
                                                .id("create-group-empty")
                                                .child(i18n::t("＋ 创建群聊")),
                                        )
                                        .on_click(cx.listener(Self::open_create_group)),
                                    ),
                            ),
                    ),
            )
    }

    /// 渲染声明式自定义 CLI 管理卡片。
    /// Renders the declarative custom CLI management card.
    fn render_custom_cli_card(&self, cx: &mut Context<Self>) -> Div {
        let mut card = section_card(
            "自定义 CLI（声明式接入）",
            "无需改 Rust 代码即可接入任意非交互 CLI；{model} / {system} / {max_turns} / {extra_args} 在为空时自动省略，{prompt} 标记任务文本追加位置。",
        );
        card = card
            .child(field_block(
                "CLI 名称",
                self.custom_name_input.clone(),
                "例如：My Local CLI",
            ))
            .child(field_block(
                "可执行命令",
                self.custom_command_input.clone(),
                "命令名或绝对路径（远程机器人按远端 PATH 解析）",
            ))
            .child(field_block(
                "参数模板",
                self.custom_template_input.clone(),
                "例如 -p --model {model} {prompt}",
            ))
            .child(field_block(
                "模型参数标志",
                self.custom_model_flag_input.clone(),
                "例如 --model 或 -m；留空则只插入模型值",
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        btn_ghost(div().id("custom-toggle-stdin").child(
                            if self.custom_prompt_stdin {
                                "提示词：stdin（已选）"
                            } else {
                                "提示词：参数（点击切 stdin）"
                            },
                        ))
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, _window, cx| {
                                this.custom_prompt_stdin = !this.custom_prompt_stdin;
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        btn_ghost(div().id("custom-toggle-model").child(
                            if self.custom_supports_model {
                                "模型：已启用"
                            } else {
                                "模型：未启用"
                            },
                        ))
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, _window, cx| {
                                this.custom_supports_model = !this.custom_supports_model;
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        btn_ghost(div().id("custom-toggle-system").child(
                            if self.custom_supports_system_prompt {
                                "系统提示词：已启用"
                            } else {
                                "系统提示词：未启用"
                            },
                        ))
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, _window, cx| {
                                this.custom_supports_system_prompt =
                                    !this.custom_supports_system_prompt;
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        btn_ghost(div().id("custom-toggle-max-turns").child(
                            if self.custom_supports_max_turns {
                                "最大轮数：已启用"
                            } else {
                                "最大轮数：未启用"
                            },
                        ))
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, _window, cx| {
                                this.custom_supports_max_turns = !this.custom_supports_max_turns;
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        btn_subtle(div().id("add-custom-cli").child(i18n::t("＋ 保存声明")))
                            .on_click(cx.listener(Self::add_custom_cli)),
                    ),
            );

        let mut rows = div().flex().flex_col().gap(px(6.0)).w_full();
        if self.custom_clis.specs.is_empty() {
            rows = rows.child(hint_para(i18n::t("尚未声明自定义 CLI。")));
        }
        for spec in &self.custom_clis.specs {
            let create_id = spec.id.clone();
            let remove_id = spec.id.clone();
            let mode = match spec.prompt_mode {
                custom_cli::PromptMode::Arg => "参数",
                custom_cli::PromptMode::Stdin => "stdin",
            };
            rows = rows.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .w_full()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded_lg()
                    .bg(rgb(pal().soft))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(pal().ink))
                                    .child(spec.name.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .truncate()
                                    .text_size(px(11.0))
                                    .text_color(rgb(pal().muted))
                                    .child(format!(
                                        "{} · {} · {}",
                                        spec.command, spec.args_template, mode
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                btn_subtle(
                                    div()
                                        .id(format!("create-custom-bot-{create_id}"))
                                        .child(i18n::t("创建机器人")),
                                )
                                .on_click(cx.listener(
                                    move |this, _: &ClickEvent, window, cx| {
                                        this.create_custom_bot(&create_id, window, cx);
                                    },
                                )),
                            )
                            .child(
                                btn_ghost(
                                    div()
                                        .id(format!("remove-custom-cli-{remove_id}"))
                                        .child(i18n::t("删除声明")),
                                )
                                .on_click(cx.listener(
                                    move |this, _: &ClickEvent, _window, cx| {
                                        this.remove_custom_cli(&remove_id);
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            );
        }
        card.child(rows)
    }

    /// 渲染独立创建群聊页。
    /// Renders the standalone create-group page.
    fn render_create_group(&self, cx: &mut Context<Self>) -> Div {
        let back = btn_ghost(div().id("close-create-group").child(i18n::t("← 返回")))
            .on_click(cx.listener(Self::close_create_group));
        let header = div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .px(px(24.0))
            .py(px(12.0))
            .border_b_1()
            .border_color(rgb(pal().line_soft))
            .bg(rgb(pal().paper))
            .child(back)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(i18n::t("创建群聊")),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(pal().muted))
                            .truncate()
                            .child(i18n::t(
                                "独立创建微信群聊，创建后自动进入群聊页；与新建机器人互不共享。",
                            )),
                    ),
            );
        let feedback = if let Some(err) = &self.create_group_error {
            div()
                .text_size(px(11.5))
                .text_color(rgb(pal().danger))
                .child(err.clone())
        } else if let Some(notice) = &self.create_group_notice {
            div()
                .text_size(px(11.5))
                .text_color(rgb(pal().accent))
                .child(notice.clone())
        } else {
            div()
                .text_size(px(11.5))
                .text_color(rgb(pal().muted))
                .child(i18n::t("群聊名称必须唯一；创建群聊即建立一个微信群聊，群内对话写入 ~/.isme/chat/「群聊名称.md」。"))
        };
        let card = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .w_full()
            .p(px(20.0))
            .rounded_xl()
            .border_1()
            .border_color(rgb(pal().line))
            .bg(rgb(pal().surface))
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(i18n::t("群聊名称")),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded_lg()
                            .border_1()
                            .border_color(rgb(pal().line))
                            .bg(rgb(pal().paper))
                            .child(self.group_name_input.clone()),
                    )
                    .child(
                        btn_primary(div().id("create-group").child(i18n::t("创建群聊")))
                            .on_click(cx.listener(Self::create_group)),
                    ),
            )
            .child(feedback)
            .child(hint_para(
                i18n::t("每个群聊自动创建「我」身份，群聊对话记录到 ~/.isme/chat/<群名>.md，思维沉淀追加到 ~/.isme/memory/<群名>/<群名>.md；创建后可从群成员条「＋」添加机器人，或在新建机器人页选择所属群聊。"),
            ));
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(rgb(pal().paper))
            .child(header)
            .child(
                div()
                    .id("create-group-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(24.0))
                    .child(card),
            )
    }

    /// 渲染创建机器人页。
    /// Renders the create-bot page.
    fn render_create(&self, cx: &mut Context<Self>) -> Div {
        let back = btn_ghost(div().id("close-create").child(i18n::t("← 返回")))
            .on_click(cx.listener(Self::close_create));
        let header = div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .px(px(24.0))
            .py(px(12.0))
            .border_b_1()
            .border_color(rgb(pal().line_soft))
            .bg(rgb(pal().paper))
            .child(back)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(i18n::t("新建机器人")),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(pal().muted))
                            .truncate()
                            .child(i18n::t(
                                "选择要调用的 CLI 并指定所属群聊；也可稍后在机器人设置中调整群聊。",
                            )),
                    ),
            );

        // Target group chat picker for the new bot (independent from group creation).
        let mut group_chips = div().flex().flex_wrap().items_center().gap(px(6.0));
        {
            let none_active = self.create_group_target.is_none();
            group_chips = group_chips.child(
                div()
                    .id("select-create-group-none")
                    .flex()
                    .items_center()
                    .px(px(9.0))
                    .py(px(4.0))
                    .rounded_full()
                    .cursor_pointer()
                    .border_1()
                    .border_color(rgb(if none_active {
                        pal().accent
                    } else {
                        pal().line
                    }))
                    .bg(rgb(if none_active {
                        pal().brand_bg
                    } else {
                        pal().paper
                    }))
                    .text_size(px(11.0))
                    .text_color(rgb(if none_active {
                        pal().accent
                    } else {
                        pal().muted
                    }))
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.user_action("新建机器人：不加入群聊");
                        this.create_group_target = None;
                        cx.notify();
                    }))
                    .child(i18n::t("不加入群聊")),
            );
            for group in &self.groups {
                let group_id = group.id.clone();
                let active = self.create_group_target.as_deref() == Some(group_id.as_str());
                group_chips = group_chips.child(
                    div()
                        .id(format!("select-create-group-{group_id}"))
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .px(px(9.0))
                        .py(px(4.0))
                        .rounded_full()
                        .cursor_pointer()
                        .border_1()
                        .border_color(rgb(if active { pal().accent } else { pal().line }))
                        .bg(rgb(if active { pal().brand_bg } else { pal().paper }))
                        .text_size(px(11.0))
                        .text_color(rgb(if active { pal().accent } else { pal().muted }))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            let choosing =
                                this.create_group_target.as_deref() != Some(group_id.as_str());
                            this.user_action(if choosing {
                                trf!("新建机器人：选择群聊 {}", group_id)
                            } else {
                                i18n::t("新建机器人：取消选择群聊").to_string()
                            });
                            if choosing {
                                this.create_group_target = Some(group_id.clone());
                            } else {
                                this.create_group_target = None;
                            }
                            cx.notify();
                        }))
                        .child(group.name.clone()),
                );
            }
        }
        let group_card = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .w_full()
            .p(px(16.0))
            .rounded_xl()
            .border_1()
            .border_color(rgb(pal().line))
            .bg(rgb(pal().surface))
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(i18n::t("新机器人所属群聊")),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(rgb(pal().muted))
                    .child(i18n::t("可在独立的「创建群聊」页先建群，再在这里选择；也可稍后在机器人设置中调整群聊。")),
            )
            .child(group_chips);

        let target_label = self
            .create_group_target
            .as_deref()
            .and_then(|id| self.group_for_id(id))
            .map(|group| trf!("归入「{}」", group.name));
        let mut cards = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .w_full()
            .child(self.render_custom_cli_card(cx));
        for (index, provider) in Provider::ALL.iter().enumerate() {
            let provider = *provider;
            let status = &self.create_statuses[index];
            let default_cmd = provider.default_command();
            let install_command = provider.install_command();
            let (state_line, state_color) = if status.found {
                let shown = status
                    .resolved
                    .as_ref()
                    .map(|path| config::shorten_home(path))
                    .unwrap_or_else(|| status.detail.clone());
                (
                    trf!("默认命令：{} · 已检测到 {}", default_cmd, shown),
                    pal().muted,
                )
            } else if !install_command.is_empty() {
                (
                    trf!(
                        "默认命令：{} · 未检测到；可点击“一键安装”，或先创建后在聊天页查看安装指引",
                        default_cmd
                    ),
                    pal().faint,
                )
            } else {
                (
                    trf!(
                        "默认命令：{} · 未检测到；仍可先创建，聊天页会显示安装指引",
                        default_cmd
                    ),
                    pal().faint,
                )
            };
            let mut card = div()
                .flex()
                .items_center()
                .gap(px(14.0))
                .w_full()
                .p(px(16.0))
                .rounded_xl()
                .border_1()
                .border_color(rgb(pal().line))
                .bg(rgb(pal().surface))
                .child(avatar_tile(
                    provider.default_avatar(),
                    provider.default_color(),
                    40.0,
                    15.0,
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(provider.label()),
                                )
                                .child(status_pill(
                                    if status.found {
                                        StatusTone::Ready
                                    } else {
                                        StatusTone::Error
                                    },
                                    if status.found {
                                        i18n::t("已就绪")
                                    } else {
                                        i18n::t("未安装")
                                    },
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(pal().muted))
                                .child(provider.usage_line()),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(rgb(state_color))
                                .truncate()
                                .child(state_line),
                        ),
                );
            if !status.found && !install_command.is_empty() {
                let running_here = self
                    .install_job
                    .as_ref()
                    .is_some_and(|job| job.running && job.provider == provider);
                let any_running = self.install_job.as_ref().is_some_and(|job| job.running);
                let install_label = if running_here {
                    i18n::t("安装中…")
                } else {
                    i18n::t("一键安装")
                };
                let mut install_button = btn_ghost(
                    div()
                        .id(format!("install-cli-{index}"))
                        .child(install_label),
                );
                if any_running {
                    install_button = install_button.opacity(0.5);
                } else {
                    install_button = install_button.on_click(cx.listener(
                        move |this, _: &ClickEvent, _window, cx| {
                            this.start_cli_install(provider, cx)
                        },
                    ));
                }
                card = card.child(install_button);
            }
            card = card.child(
                btn_primary(
                    div()
                        .id(format!("create-bot-{index}"))
                        .child(i18n::t("创建")),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.create_bot(provider, window, cx)
                })),
            );
            cards = cards.child(card);
        }

        let mut body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(group_card);
        if let Some(job) = &self.install_job {
            body = body.child(install_job_feedback(job));
        }
        let body = body
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(i18n::t("选择 CLI 创建机器人")),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(if target_label.is_some() {
                                pal().accent
                            } else {
                                pal().muted
                            }))
                            .child(target_label.unwrap_or_else(|| i18n::t("当前：不加入群聊").to_string())),
                    ),
            )
            .child(cards)
            .child(hint_para(
                i18n::t("每个机器人绑定一种 CLI；可以创建多个机器人（同一个 CLI 也可以创建多个），分别配置名称、模型、权限、角色与系统提示词。"),
            ))
            .child(hint_para(
                i18n::t("创建后会立即写入本机 bots.json，并打开该机器人的设置页；名称、头像、命令等都可以在那里修改。"),
            ));
        let scroll = div()
            .id("create-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .child(
                div().w_full().flex().justify_center().child(
                    div()
                        .w_full()
                        .max_w(px(860.0))
                        .px(px(24.0))
                        .py(px(20.0))
                        .child(body),
                ),
            );

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(rgb(pal().paper))
            .child(header)
            .child(scroll)
    }

    // ---------- Draggable panel dividers ----------

    /// 开始拖拽指定的分割条。
    /// Starts dragging the divider for target.
    fn begin_resize(
        &mut self,
        target: ResizeTarget,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        self.user_action(format!("开始拖动调整面板：{}", target.key()));
        resize_log(&format!(
            "begin {target:?} at ({:.1},{:.1})",
            f32::from(event.position.x),
            f32::from(event.position.y)
        ));
        if event.button != MouseButton::Left {
            return;
        }
        let start_value = match target {
            ResizeTarget::Sidebar => self.sidebar_w,
            ResizeTarget::Tree => self.tree_w,
            ResizeTarget::ChatSide => self.chat_side_frac,
            ResizeTarget::Thinking => self.think_frac,
        };
        self.resize_drag = Some(ResizeDrag {
            target,
            start_x: f32::from(event.position.x),
            start_y: f32::from(event.position.y),
            start_value,
        });
        cx.notify();
    }

    /// 拖拽分割条过程中更新尺寸。
    /// Applies pointer movement while a divider is being dragged.
    fn drag_resize(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.resize_drag else {
            return;
        };
        let viewport = window.viewport_size();
        let win_w = f32::from(viewport.width).max(1.0);
        let win_h = f32::from(viewport.height).max(1.0);
        let dx = f32::from(event.position.x) - drag.start_x;
        let dy = f32::from(event.position.y) - drag.start_y;
        match drag.target {
            ResizeTarget::Sidebar => {
                self.sidebar_w = (drag.start_value + dx).clamp(SIDEBAR_MIN_W, SIDEBAR_MAX_W);
            }
            ResizeTarget::Tree => {
                self.tree_w = (drag.start_value + dx).clamp(TREE_MIN_W, TREE_MAX_W);
            }
            ResizeTarget::ChatSide => {
                // The column is anchored to the right edge: dragging left widens it.
                let min_frac = (CHAT_SIDE_MIN_W / win_w).max(CHAT_SIDE_MIN_FRACTION);
                let max_frac = CHAT_SIDE_MAX_FRACTION.max(min_frac);
                self.chat_side_frac = (drag.start_value - dx / win_w).clamp(min_frac, max_frac);
            }
            ResizeTarget::Thinking => {
                // The thinking panel sits above the dialog: dragging down makes it taller.
                self.think_frac =
                    (drag.start_value + dy / win_h).clamp(THINK_MIN_FRACTION, THINK_MAX_FRACTION);
            }
        }
        cx.notify();
    }

    /// 松开鼠标时结束拖拽并保存尺寸。
    /// Releases the divider drag on mouse up.
    fn end_resize(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.resize_drag.is_some() {
            self.user_action("结束拖动调整面板");
        }
        resize_log(&format!(
            "end at ({:.1},{:.1})",
            f32::from(event.position.x),
            f32::from(event.position.y)
        ));
        if self.resize_drag.take().is_some() {
            cx.notify();
        }
    }

    /// 兜底：在遮罩上再次点击以结束丢失 mouse-up 的拖拽。
    /// Safety net: a fresh click on the overlay ends a drag whose mouse-up was lost.
    fn abort_resize(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.resize_drag.is_some() {
            self.user_action("取消拖动调整面板");
        }
        resize_log("abort");
        if self.resize_drag.take().is_some() {
            cx.notify();
        }
    }

    /// 渲染面板间可拖拽的细分分割条。
    /// Thin draggable divider placed between two resizable panels.
    fn resize_handle(&self, target: ResizeTarget, cx: &mut Context<Self>) -> Stateful<Div> {
        let active = self.resize_drag.is_some_and(|drag| drag.target == target);
        let line_color = if active { pal().amber } else { pal().line };
        let id = format!("resize-{}", target.key());
        let on_down = cx.listener(
            move |this: &mut LightAgent, event: &MouseDownEvent, _window, cx| {
                this.begin_resize(target, event, cx);
            },
        );
        if target.is_vertical() {
            let handle = div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .w(px(RESIZE_HANDLE))
                .h_full()
                .cursor_col_resize()
                .hover(|style| style.bg(rgb(pal().soft)))
                .on_mouse_down(MouseButton::Left, on_down)
                .child(div().w(px(1.0)).h_full().bg(rgb(line_color)));
            if active {
                handle.bg(rgb(pal().soft))
            } else {
                handle
            }
        } else {
            let handle = div()
                .id(id)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .w_full()
                .h(px(RESIZE_HANDLE))
                .cursor_row_resize()
                .hover(|style| style.bg(rgb(pal().soft)))
                .on_mouse_down(MouseButton::Left, on_down)
                .child(div().h(px(1.0)).w_full().bg(rgb(line_color)));
            if active {
                handle.bg(rgb(pal().soft))
            } else {
                handle
            }
        }
    }

    /// 渲染右侧思考 / 工具历史面板。
    /// Right-side panel: full reasoning / tool history of the selected bot.
    fn render_thinking_panel(&self, cx: &mut Context<Self>) -> Div {
        let think = self
            .bots
            .get(self.selected)
            .and_then(|bot| self.thinking.get(&bot.id));
        // Every bot's thinking panel has its own scroll handle.
        let thinking_scroll = self
            .bots
            .get(self.selected)
            .and_then(|bot| self.thinking_scrolls.get(&bot.id))
            .cloned()
            .unwrap_or_default();
        let running = think.map(|think| think.running).unwrap_or(false);
        let (dot, status_label) = if running {
            (pal().amber, i18n::t("实时"))
        } else if think.is_some() {
            (pal().accent, i18n::t("已完成"))
        } else {
            (pal().faint, i18n::t("空闲"))
        };
        let has_entries = think
            .map(|think| !think.entries.is_empty())
            .unwrap_or(false);
        let copied_all = self.thinking_copied.as_deref() == Some("all");
        let phase = match think {
            Some(think) if !think.phase.is_empty() => think.phase.clone(),
            Some(_) => "—".to_string(),
            None => i18n::t("等待任务…").to_string(),
        };
        let mut phase_row = div().flex().items_center().gap(px(6.0)).child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(10.5))
                .text_color(rgb(pal().faint))
                .truncate()
                .child(phase),
        );
        if let Some(duration) = think.and_then(|think| think.duration) {
            phase_row = phase_row.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(10.0))
                    .text_color(rgb(pal().faint))
                    .child(trf!("耗时 {}", format_duration(duration))),
            );
        }
        let open = self.thinking_open;
        let mut header_actions = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .flex_shrink_0()
            .child(div().size(px(6.0)).rounded_full().bg(rgb(dot)))
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(rgb(pal().muted))
                    .child(status_label),
            );
        if has_entries && open {
            header_actions =
                header_actions
                    .child(
                        div()
                            .id("thinking-copy")
                            .flex_shrink_0()
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(rgb(pal().line))
                            .bg(rgb(pal().surface))
                            .text_size(px(10.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(pal().muted))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(pal().soft)).text_color(rgb(pal().ink)))
                            .child(if copied_all {
                                i18n::t("已复制")
                            } else {
                                i18n::t("复制")
                            })
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.copy_thinking(cx)
                            })),
                    )
                    .child(
                        div()
                            .id("thinking-clear")
                            .flex_shrink_0()
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(rgb(pal().line))
                            .bg(rgb(pal().surface))
                            .text_size(px(10.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(pal().muted))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(pal().soft)).text_color(rgb(pal().ink)))
                            .child(i18n::t("清除"))
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.clear_thinking(cx)
                            })),
                    );
        }
        let toggle = div()
            .id("thinking-toggle")
            .flex()
            .items_center()
            .gap(px(6.0))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(pal().soft)))
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| this.toggle_thinking(cx)))
            .child(
                div()
                    .text_size(px(10.0))
                    .text_color(rgb(pal().accent))
                    .child(if open { "▾" } else { "▸" }),
            )
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(pal().ink))
                    .child(i18n::t("思考过程")),
            )
            .child(
                div()
                    .text_size(px(10.0))
                    .text_color(rgb(pal().faint))
                    .child(if open {
                        i18n::t("点击收起")
                    } else {
                        i18n::t("点击展开")
                    }),
            );
        let header_row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(toggle)
            .child(header_actions);
        if !open {
            return div()
                .flex()
                .flex_col()
                .w_full()
                .flex_shrink_0()
                .px(px(14.0))
                .py(px(10.0))
                .border_b_1()
                .border_color(rgb(pal().line_soft))
                .child(header_row);
        }
        let header = div()
            .flex()
            .flex_col()
            .gap(px(5.0))
            .flex_shrink_0()
            .px(px(14.0))
            .pt(px(13.0))
            .pb(px(10.0))
            .border_b_1()
            .border_color(rgb(pal().line_soft))
            .child(header_row)
            .child(phase_row);

        let placeholder = |title: &'static str, hint: &'static str| {
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .py(px(8.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(pal().muted))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .line_height(px(16.0))
                        .text_color(rgb(pal().faint))
                        .child(hint),
                )
        };

        let mut inner = div().flex().flex_col().gap(px(8.0)).w_full();
        match think {
            None => {
                inner = inner.child(placeholder(
                    i18n::t("还没有运行记录"),
                    i18n::t("发送任务后，这里会实时显示思考内容、工具调用与当前阶段。"),
                ));
            }
            Some(think) if think.entries.is_empty() && think.running => {
                inner = inner.child(placeholder(
                    i18n::t("等待模型输出…"),
                    i18n::t("已启动，正在等待 CLI 返回思考或工具事件。"),
                ));
            }
            Some(think) if think.entries.is_empty() => {
                inner = inner.child(placeholder(
                    i18n::t("没有详细记录"),
                    i18n::t("本次运行没有返回思考或工具事件，回答见右侧对话区。"),
                ));
            }
            Some(think) => {
                for (idx, entry) in think.entries.iter().enumerate() {
                    let copied = self.thinking_copied.as_deref() == Some(idx.to_string().as_str());
                    match entry.kind {
                        ThinkKind::Run => {
                            inner = inner.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .pt(px(2.0))
                                    .child(div().flex_1().h(px(1.0)).bg(rgb(pal().line_soft)))
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(px(9.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(pal().faint))
                                            .child(entry.title.clone()),
                                    )
                                    .child(div().flex_1().h(px(1.0)).bg(rgb(pal().line_soft))),
                            );
                        }
                        ThinkKind::Thought => {
                            inner = inner.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.0))
                                    .pl(px(8.0))
                                    .border_l_2()
                                    .border_color(rgb(pal().line))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .child(
                                                div()
                                                    .size(px(4.0))
                                                    .rounded_full()
                                                    .bg(rgb(pal().faint)),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_size(px(10.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(rgb(pal().faint))
                                                    .child(entry.title.clone()),
                                            )
                                            .child(
                                                div()
                                                    .id(format!("thinking-entry-copy-{idx}"))
                                                    .flex_shrink_0()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(4.0))
                                                    .text_size(px(9.5))
                                                    .text_color(rgb(pal().faint))
                                                    .cursor_pointer()
                                                    .hover(|style| {
                                                        style
                                                            .bg(rgb(pal().soft))
                                                            .text_color(rgb(pal().ink))
                                                    })
                                                    .child(if copied {
                                                        i18n::t("已复制")
                                                    } else {
                                                        i18n::t("复制")
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _: &ClickEvent, _window, cx| {
                                                            this.copy_thinking_entry(idx, cx)
                                                        },
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .line_height(px(17.0))
                                            .text_color(rgb(pal().thought_ink))
                                            .child(entry.text.clone()),
                                    ),
                            );
                        }
                        ThinkKind::Tool | ThinkKind::Notice | ThinkKind::Error => {
                            let (dot_color, border) = match entry.kind {
                                ThinkKind::Error => (pal().danger, pal().danger_line),
                                _ => match entry.status.unwrap_or(ActivityStatus::Done) {
                                    ActivityStatus::Running => (pal().amber, pal().warn_line),
                                    ActivityStatus::Done => (pal().accent, pal().line),
                                    ActivityStatus::Failed => (pal().danger, pal().danger_line),
                                },
                            };
                            let mut card = div()
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .px(px(9.0))
                                .py(px(7.0))
                                .rounded_lg()
                                .bg(rgb(pal().surface))
                                .border_1()
                                .border_color(rgb(border))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div().size(px(6.0)).rounded_full().bg(rgb(dot_color)),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(rgb(pal().ink))
                                                .truncate()
                                                .child(entry.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .id(format!("thinking-entry-copy-{idx}"))
                                                .flex_shrink_0()
                                                .px(px(5.0))
                                                .py(px(1.0))
                                                .rounded(px(4.0))
                                                .text_size(px(9.5))
                                                .text_color(rgb(pal().faint))
                                                .cursor_pointer()
                                                .hover(|style| {
                                                    style
                                                        .bg(rgb(pal().soft))
                                                        .text_color(rgb(pal().ink))
                                                })
                                                .child(if copied {
                                                    i18n::t("已复制")
                                                } else {
                                                    i18n::t("复制")
                                                })
                                                .on_click(cx.listener(
                                                    move |this, _: &ClickEvent, _window, cx| {
                                                        this.copy_thinking_entry(idx, cx)
                                                    },
                                                )),
                                        ),
                                );
                            if !entry.text.is_empty() {
                                card = card.child(
                                    div()
                                        .text_size(px(10.5))
                                        .line_height(px(15.0))
                                        .text_color(rgb(pal().muted))
                                        .child(entry.text.clone()),
                                );
                            }
                            inner = inner.child(card);
                        }
                    }
                }
                if !think.running && !think.current_run_has_detail() {
                    inner = inner.child(
                        div()
                            .text_size(px(10.5))
                            .line_height(px(15.0))
                            .text_color(rgb(pal().faint))
                            .child(i18n::t(
                                "本次运行没有返回思考或工具记录，回答与错误日志见右侧对话区。",
                            )),
                    );
                }
            }
        }

        let body = div()
            .id("thinking-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&thinking_scroll)
            .px(px(12.0))
            .py(px(10.0))
            .child(inner);

        div()
            .flex()
            .flex_col()
            .w_full()
            .h(relative(self.think_frac))
            .flex_shrink_0()
            .min_h_0()
            .child(header)
            .child(body)
            .child(
                div()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(rgb(pal().line_soft))
                    .px(px(12.0))
                    .py(px(8.0))
                    .text_size(px(10.0))
                    .line_height(px(14.0))
                    .text_color(rgb(pal().faint))
                    .child(i18n::t(
                        "完整保留所有思考与工具记录，直到点击“清除”；支持一键复制。",
                    )),
            )
    }

    /// 仅把规范消息头 `## YYYY-MM-DD HH:MM:SS · 发言人` 视作新一轮发言。
    /// 机器人转发内容常含 `## 标题` 等 Markdown 标题，不能据此切分消息。
    fn is_group_message_header(line: &str) -> bool {
        let Some(rest) = line.strip_prefix("## ") else {
            return false;
        };
        let Some((time, speaker)) = rest.split_once(" · ") else {
            return false;
        };
        let bytes = time.as_bytes();
        bytes.len() == 19
            && bytes[4] == b'-'
            && bytes[7] == b'-'
            && bytes[10] == b' '
            && bytes[13] == b':'
            && bytes[16] == b':'
            && [0, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17, 18]
                .iter()
                .all(|&idx| bytes[idx].is_ascii_digit())
            && !speaker.trim().is_empty()
    }

    /// 把群聊 Markdown 记录解析为（时间、发言人、正文）消息列表。
    /// Parses the group Markdown transcript into (timestamp, speaker, body) turns.
    fn parse_group_messages(text: &str) -> Vec<(String, String, String)> {
        let mut messages = Vec::new();
        let mut current: Option<(String, String, String)> = None;
        for line in text.lines() {
            if Self::is_group_message_header(line) {
                if let Some(prev) = current.take() {
                    messages.push(prev);
                }
                let header = &line[3..];
                let (timestamp, speaker) = match header.split_once(" · ") {
                    Some((time, name)) => (time.to_string(), name.to_string()),
                    None => (String::new(), header.to_string()),
                };
                current = Some((timestamp, speaker, String::new()));
            } else if line.starts_with("# ") && current.is_none() {
                // 文件首行的 `# <群名>` 标题，跳过。
            } else if let Some((_, _, body)) = current.as_mut() {
                if !body.is_empty() {
                    body.push('\n');
                }
                body.push_str(line);
            }
        }
        if let Some(prev) = current.take() {
            messages.push(prev);
        }
        messages
    }

    /// 渲染微信群聊页：成员、消息气泡与群内输入框。
    /// Renders the WeChat-style group chat: members, message bubbles and composer.
    fn render_group_chat(&self, cx: &mut Context<Self>) -> Div {
        let Some(view) = self.group_chat_view.as_ref() else {
            return div().flex_1().h_full().bg(rgb(pal().paper));
        };
        let group_id = view.group_id.clone();
        let group_name = view.group_name.clone();
        let full_path = view
            .path
            .as_ref()
            .map(|path| config::shorten_home(path))
            .unwrap_or_else(|| format!("~/.isme/chat/{}.md", group_name));
        let members: Vec<usize> = self
            .bots
            .iter()
            .enumerate()
            .filter(|(_, bot)| bot.group_id == group_id)
            .map(|(index, _)| index)
            .collect();
        let counts = self
            .group_status_counts
            .get(&group_id)
            .copied()
            .unwrap_or((0, 0));
        let task_label = trf!("w {} / r {}", counts.0, counts.1);
        let header = div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .px(px(20.0))
            .py(px(12.0))
            .border_b_1()
            .border_color(rgb(pal().line_soft))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(format!("{} · {} 位成员", group_name, members.len())),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgb(pal().muted))
                            .truncate()
                            .child(full_path.clone()),
                    ),
            )
            .child(status_pill(
                if counts.1 > 0 {
                    StatusTone::Busy
                } else {
                    StatusTone::Ready
                },
                &task_label,
            ))
            .child(
                btn_subtle(div().id("group-chat-manage").child(i18n::t("查看群聊管理")))
                    .on_click(cx.listener(Self::open_group_manage)),
            )
            .child(
                btn_subtle(div().id("group-chat-open").child(i18n::t("聊天文件打开")))
                    .on_click(cx.listener(Self::open_group_chat_externally)),
            );
        let member_strip = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(20.0))
            .py(px(8.0))
            .border_b_1()
            .border_color(rgb(pal().line_soft))
            .child(
                div()
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(pal().faint))
                    .child(i18n::t("群成员")),
            )
            .child({
                let mut row = div().flex().items_center().gap(px(6.0)).flex_wrap();
                if let Some(role) = config::me_role_for_group(&self.me_roles, &group_id) {
                    row = row.child(
                        div()
                            .id("group-me-role")
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(if role.webhook_enabled {
                                pal().accent
                            } else {
                                pal().line
                            }))
                            .bg(rgb(if role.webhook_enabled {
                                pal().accent_soft
                            } else {
                                pal().surface
                            }))
                            .cursor_pointer()
                            .hover(|style| style.border_color(rgb(pal().accent)))
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.toggle_me_role_settings(window, cx)
                            }))
                            .child(div().size(px(8.0)).rounded_full().bg(rgb(
                                if role.webhook_enabled || role.inbound_enabled {
                                    0x22A559
                                } else {
                                    0xF0B429
                                },
                            )))
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(pal().accent))
                                    .child(config::clean_me_role_name(&role.name)),
                            ),
                    );
                }
                for index in members {
                    let bot = &self.bots[index];
                    row = row.child(
                        div()
                            .id(format!("group-member-{index}"))
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .px(px(7.0))
                            .py(px(3.0))
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(pal().line_soft))
                            .bg(rgb(pal().surface))
                            .cursor_pointer()
                            .hover(|style| style.border_color(rgb(pal().accent)))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.open_bot_chat_from_group(index, window, cx)
                            }))
                            .child(bot_avatar_tile(bot, 18.0, 9.0))
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(rgb(pal().ink))
                                    .child(bot.name.clone()),
                            ),
                    );
                }
                row
            });
        let mut body = div()
            .id("group-chat-doc")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_y_scroll()
            .track_scroll(&self.group_chat_scroll)
            .px(px(20.0))
            .py(px(16.0));
        if let Some(error) = &view.error {
            body = body.child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(pal().danger))
                    .child(error.clone()),
            );
        } else {
            if view.truncated {
                body = body.child(
                    div()
                        .flex_shrink_0()
                        .mb(px(10.0))
                        .px(px(12.0))
                        .py(px(6.0))
                        .rounded_lg()
                        .bg(rgb(pal().amber_soft))
                        .text_size(px(10.5))
                        .text_color(rgb(pal().warn_ink))
                        .child(i18n::t(
                            "记录文件较大，仅展示最近部分内容；点击「聊天文件打开」查看完整文件。",
                        )),
                );
            }
            let messages = &view.messages;
            if messages.is_empty() {
                body = body.child(
                    div().flex_1().flex().items_center().justify_center().child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rgb(pal().faint))
                            .child(i18n::t(
                                "群里还没有消息，发一条试试；@机器人名 可定向派活。",
                            )),
                    ),
                );
            } else {
                for (timestamp, speaker, content) in messages {
                    // 群聊内「我」与用户输入同权同源；旧记录中的「用户」「我的角色」也归一显示为「我」。
                    // "Me" and the user share one identity; legacy "用户"/"我的角色" entries render as "Me" too.
                    let mine = speaker == config::ME_ROLE_NAME
                        || speaker == "用户"
                        || speaker == "我的角色";
                    let raw_speaker = speaker.clone();
                    let speaker = if mine {
                        i18n::t(config::ME_ROLE_NAME).to_string()
                    } else {
                        speaker.clone()
                    };
                    let copy_key = format!(
                        "{group_id}|{timestamp}|{raw_speaker}|{}",
                        content.chars().count()
                    );
                    let copied = self.group_chat_copied.as_deref() == Some(copy_key.as_str());
                    let copy_text = content.clone();
                    let copy_cx_key = copy_key.clone();
                    let mut bubble = div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .max_w(px(560.0))
                        .px(px(12.0))
                        .py(px(8.0))
                        .rounded_xl()
                        .border_1()
                        .border_color(if mine {
                            rgb(pal().accent)
                        } else {
                            rgb(pal().line_soft)
                        })
                        .bg(if mine {
                            rgb(pal().accent_soft)
                        } else {
                            rgb(pal().surface)
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .text_size(px(10.5))
                                .text_color(rgb(pal().muted))
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(if mine {
                                            pal().accent
                                        } else {
                                            pal().ink
                                        }))
                                        .child(speaker.clone()),
                                )
                                .child(timestamp.clone())
                                .child(
                                    div()
                                        .id(format!("group-copy-{copy_key}"))
                                        .ml(px(4.0))
                                        .flex_shrink_0()
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .rounded(px(5.0))
                                        .border_1()
                                        .border_color(rgb(pal().line))
                                        .bg(rgb(pal().surface))
                                        .text_size(px(9.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(if copied {
                                            pal().accent
                                        } else {
                                            pal().muted
                                        }))
                                        .cursor_pointer()
                                        .hover(|style| {
                                            style.bg(rgb(pal().soft)).text_color(rgb(pal().ink))
                                        })
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, _window, cx| {
                                                this.copy_group_message(
                                                    copy_cx_key.clone(),
                                                    copy_text.clone(),
                                                    cx,
                                                )
                                            },
                                        ))
                                        .child(if copied {
                                            i18n::t("已复制")
                                        } else {
                                            i18n::t("复制")
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .line_height(px(19.0))
                                .text_color(rgb(pal().ink))
                                .child(content.clone()),
                        );
                    let _ = &mut bubble;
                    body = body.child(
                        div()
                            .flex()
                            .w_full()
                            .when(mine, |this| this.justify_end())
                            .when(!mine, |this| this.justify_start())
                            .mb(px(10.0))
                            .child(bubble),
                    );
                }
            }
        }
        let mut body_wrap = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(body);
        if !self.group_chat_follow {
            // 用户拖动过滚动条：暂停强制贴底，在聊天框底部显示向下箭头以恢复自动跟随。
            body_wrap = body_wrap.child(
                div()
                    .absolute()
                    .bottom(px(14.0))
                    .left_0()
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .id("group-chat-jump-bottom")
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .px(px(12.0))
                            .py(px(6.0))
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(pal().accent))
                            .bg(rgb(pal().surface))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(pal().accent))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(pal().accent_soft)))
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.jump_group_chat_to_bottom(cx)
                            }))
                            .child("↓")
                            .child(i18n::t("回到底部")),
                    ),
            );
        }
        let draft_empty = self.prompt_input.read(cx).text().trim().is_empty();
        let composer = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .px(px(20.0))
            .py(px(12.0))
            .border_t_1()
            .border_color(rgb(pal().line_soft))
            .bg(rgb(pal().paper))
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(rgb(pal().faint))
                    .child(i18n::t(
                        "Enter 发送到群里 · 空闲机器人竞争接单，执行完毕后在群里回复；@机器人名 可定向派活",
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(self.prompt_input.clone())
                    .child({
                        let base = div()
                            .id("send-prompt")
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .h(px(44.0))
                            .px(px(20.0))
                            .rounded_xl()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(pal().accent_ink));
                        if draft_empty {
                            base.bg(rgb(pal().disabled_bg)).child(i18n::t("发送"))
                        } else {
                            base.bg(accent_gradient())
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(pal().accent_hover)))
                                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.submit_prompt(window, cx)
                                }))
                                .child(i18n::t("发送"))
                        }
                    }),
            );
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(rgb(pal().paper))
            .child(header)
            .child(member_strip)
            .child(body_wrap)
            .child(composer)
    }

    /// 渲染聊天主视图（含分栏与分隔条）。
    /// Renders the chat view with its panes and dividers.
    fn render_chat(&self, cx: &mut Context<Self>) -> Div {
        let bot = &self.bots[self.selected];
        let status = &self.statuses[self.selected];
        let history = &self.histories[self.selected];
        let mut col = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(rgb(pal().paper));
        col = col.child(self.render_chat_header(bot, status, cx));
        if self.clear_choice == Some(self.selected) && !self.bot_busy(self.selected) {
            col = col.child(self.render_clear_choice(bot, cx));
        }
        if !status.found {
            col = col.child(self.render_install_banner(bot, status, cx));
        }
        col = col.child(self.render_project_pane(cx));

        // Right-hand column: collapsible thinking header on top, dialog + CLI output below,
        // composer at the bottom; width defaults to one third, draggable.
        let mut side = div()
            .flex()
            .flex_col()
            .w(relative(self.chat_side_frac))
            .min_w(px(CHAT_SIDE_MIN_W))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(pal().sidebar))
            .child(self.render_thinking_panel(cx));
        if self.thinking_open {
            side = side.child(self.resize_handle(ResizeTarget::Thinking, cx));
        }
        side = side
            .child(self.render_transcript(bot, history, cx))
            .child(self.render_composer(bot, cx));

        div()
            .flex()
            .flex_row()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(col)
            .child(self.resize_handle(ResizeTarget::ChatSide, cx))
            .child(side)
    }

    /// 渲染中间的项目面板（目录树、改动排行与 diff）。
    /// Center project pane: directory tree, change ranking and unified diff.
    fn render_project_pane(&self, cx: &mut Context<Self>) -> Div {
        let ws = &self.workspace;
        if let Some(host) = &ws.remote {
            let header = div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .h(px(36.0))
                .flex_shrink_0()
                .px(px(14.0))
                .border_b_1()
                .border_color(rgb(pal().line_soft))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(pal().ink))
                        .child(i18n::t("项目进度")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(rgb(pal().faint))
                                .truncate()
                                .child(format!("SSH · {host}")),
                        )
                        .child(tag_chip(i18n::t("远程执行"), pal().accent)),
                )
                .child(status_pill(StatusTone::Busy, i18n::t("本地不扫描")));
            let body = div()
                .flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(8.0))
                        .max_w(px(470.0))
                        .px(px(24.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(pal().ink))
                                .text_center()
                                .child(trf!("通过 SSH 在 {} 上运行", host)),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .line_height(px(18.0))
                                .text_color(rgb(pal().muted))
                                .text_center()
                                .child(trf!("远程工作目录：{}", ws.root.display())),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .line_height(px(17.0))
                                .text_color(rgb(pal().faint))
                                .text_center()
                                .child(
                                    i18n::t("远程机器人不扫描本机工作区，因此这里不显示目录树、改动统计与文件内容；右侧仍会完整显示任务输出与思考过程。如需修改远程目录，请到“设置 → 运行环境 → 工作目录”。"),
                                ),
                        ),
                );
            return div()
                .flex()
                .flex_col()
                .w_full()
                .flex_1()
                .min_h_0()
                .bg(rgb(pal().paper))
                .child(header)
                .child(body);
        }
        let running = self.bot_running(self.selected);
        let tracking = ws.baseline.is_some();

        let mut header = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(px(36.0))
            .flex_shrink_0()
            .px(px(14.0))
            .border_b_1()
            .border_color(rgb(pal().line_soft))
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(pal().ink))
                    .child(i18n::t("项目进度")),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgb(pal().faint))
                            .truncate()
                            .child(config::shorten_home(&ws.root)),
                    )
                    .child(
                        if self
                            .workspace_override
                            .as_ref()
                            .is_some_and(|(index, _)| *index == self.selected)
                            || self
                                .bots
                                .get(self.selected)
                                .is_some_and(|bot| !bot.cwd.trim().is_empty())
                        {
                            tag_chip(i18n::t("自定义目录"), pal().accent)
                        } else {
                            div()
                        },
                    ),
            );
        if tracking {
            let (tone, label) = if running {
                (StatusTone::Busy, i18n::t("实时跟踪中"))
            } else {
                (StatusTone::Ready, i18n::t("基线已记录"))
            };
            header = header.child(status_pill(tone, label)).child(
                div()
                    .flex_shrink_0()
                    .text_size(px(11.0))
                    .text_color(rgb(pal().muted))
                    .child(trf!("改动 {} 项", ws.change_map.len())),
            );
        }
        if let Some(stamp) = &ws.updated_at {
            header = header.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(10.5))
                    .text_color(rgb(pal().faint))
                    .child(trf!("更新于 {}", stamp)),
            );
        }

        let custom_workspace = self
            .workspace_override
            .as_ref()
            .is_some_and(|(index, _)| *index == self.selected)
            || self
                .bots
                .get(self.selected)
                .is_some_and(|bot| !bot.cwd.trim().is_empty());

        // ----- Directory tree column -----
        let mut tree_header = div()
            .flex()
            .items_center()
            .gap(px(5.0))
            .px(px(10.0))
            .pt(px(7.0))
            .pb(px(5.0))
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(pal().faint))
                    .child(i18n::t("目录结构")),
            )
            .child(div().flex_1().min_w_0())
            .child(
                div()
                    .id("choose-workspace-dir")
                    .flex_shrink_0()
                    .px(px(5.0))
                    .py(px(2.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(pal().line))
                    .bg(rgb(pal().surface))
                    .text_size(px(9.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(pal().ink))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(pal().soft)))
                    .on_click(cx.listener(Self::prompt_workspace_dir))
                    .child(i18n::t("选择目录")),
            )
            .child(
                div()
                    .id("new-workspace-dir")
                    .flex_shrink_0()
                    .px(px(5.0))
                    .py(px(2.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(if self.workspace_create_open {
                        rgb(pal().accent)
                    } else {
                        rgb(pal().line)
                    })
                    .bg(if self.workspace_create_open {
                        rgb(pal().accent_soft)
                    } else {
                        rgb(pal().surface)
                    })
                    .text_size(px(9.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if self.workspace_create_open {
                        rgb(pal().accent)
                    } else {
                        rgb(pal().ink)
                    })
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(pal().soft)))
                    .on_click(cx.listener(Self::toggle_workspace_create))
                    .child(i18n::t("新建空间")),
            );
        if custom_workspace {
            tree_header = tree_header.child(
                div()
                    .id("restore-workspace-dir")
                    .flex_shrink_0()
                    .px(px(5.0))
                    .py(px(2.0))
                    .rounded_lg()
                    .text_size(px(9.5))
                    .text_color(rgb(pal().faint))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(pal().soft)).text_color(rgb(pal().ink)))
                    .on_click(cx.listener(Self::restore_workspace_dir))
                    .child(i18n::t("恢复")),
            );
        }
        let mut tree_col = div()
            .flex()
            .flex_col()
            .w(px(self.tree_w))
            .h_full()
            .flex_shrink_0()
            .min_w_0()
            .child(tree_header);
        if let Some(error) = &ws.scan_error {
            tree_col = tree_col.child(pane_note(error.clone()));
        } else if ws.tree.is_empty() {
            tree_col = tree_col.child(pane_note(i18n::t("（工作目录为空）")));
        } else {
            let tree_list = uniform_list(
                "project-tree",
                ws.tree_view.len(),
                cx.processor(
                    |this: &mut LightAgent,
                     range: Range<usize>,
                     _window: &mut Window,
                     cx: &mut Context<LightAgent>|
                     -> Vec<Stateful<Div>> {
                        let mut rows = Vec::with_capacity(range.len());
                        for row_ix in range {
                            let Some(&node_ix) = this.workspace.tree_view.get(row_ix) else {
                                continue;
                            };
                            let Some(node) = this.workspace.tree.get(node_ix) else {
                                continue;
                            };
                            let path = node.path.clone();
                            let name = node.name.clone();
                            let depth = node.depth;
                            let is_dir = node.is_dir;
                            let collapsed = is_dir && this.workspace.collapsed.contains(&path);
                            let change = this.workspace.change_map.get(&path).cloned();
                            let displayed = this
                                .workspace
                                .content
                                .as_ref()
                                .map(|content| content.path == path)
                                .unwrap_or(false);
                            let mut row = div()
                                .id(format!("tree-row:{path}:{is_dir}"))
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .w_full()
                                .h(px(TREE_ROW_H))
                                .pl(px(8.0 + depth as f32 * 12.0))
                                .pr(px(6.0))
                                .overflow_hidden()
                                .rounded(px(4.0))
                                .bg(rgb(if displayed {
                                    pal().surface
                                } else {
                                    pal().paper
                                }))
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(pal().soft)))
                                .on_click(cx.listener(
                                    move |this, event: &ClickEvent, _window, cx| {
                                        this.handle_tree_click(path.clone(), is_dir, event, cx);
                                    },
                                ));
                            if is_dir {
                                row = row
                                    .child(
                                        div()
                                            .w(px(10.0))
                                            .flex_shrink_0()
                                            .text_size(px(9.0))
                                            .text_color(rgb(pal().faint))
                                            .child(if collapsed { "▸" } else { "▾" }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(if displayed {
                                                pal().ink
                                            } else {
                                                pal().muted
                                            }))
                                            .truncate()
                                            .child(name),
                                    );
                            } else {
                                row = row.child(div().w(px(10.0)).flex_shrink_0()).child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(11.5))
                                        .text_color(rgb(pal().ink))
                                        .truncate()
                                        .child(name),
                                );
                                if let Some(change) = change {
                                    row = row
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_size(px(9.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(change_color(change.kind)))
                                                .child(change.kind.badge()),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .font_family("Menlo")
                                                .text_size(px(9.0))
                                                .text_color(rgb(if change.adds > 0 {
                                                    pal().accent
                                                } else {
                                                    pal().faint
                                                }))
                                                .child(format!("+{}", change.adds)),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .font_family("Menlo")
                                                .text_size(px(9.0))
                                                .text_color(rgb(if change.dels > 0 {
                                                    pal().danger
                                                } else {
                                                    pal().faint
                                                }))
                                                .child(format!("−{}", change.dels)),
                                        );
                                }
                            }
                            rows.push(row);
                        }
                        rows
                    },
                ),
            )
            .track_scroll(&self.tree_scroll)
            .flex_1()
            .min_h_0()
            .w_full();
            tree_col = tree_col.child(tree_list);
            if ws.tree_truncated {
                tree_col = tree_col.child(
                    div()
                        .flex_shrink_0()
                        .px(px(10.0))
                        .py(px(4.0))
                        .text_size(px(10.0))
                        .text_color(rgb(pal().faint))
                        .child(trf!(
                            "（目录树仅显示前 {} 项，变更文件仍会自动显示）",
                            project::MAX_TREE_NODES
                        )),
                );
            }
        }

        if ws.scan_truncated {
            tree_col = tree_col.child(
                div()
                    .flex_shrink_0()
                    .px(px(10.0))
                    .py(px(4.0))
                    .text_size(px(10.0))
                    .text_color(rgb(pal().amber_ink))
                    .child(i18n::t(
                        "目录扫描达到条目 / 耗时上限，部分深层文件未显示；可缩小工作目录后刷新。",
                    )),
            );
        }

        // ----- Right-hand file content viewer -----
        let mut diff_col = div().flex().flex_col().flex_1().min_w_0().h_full();
        diff_col = diff_col.child(
            div()
                .flex()
                .items_center()
                .gap(px(5.0))
                .h(px(30.0))
                .flex_shrink_0()
                .px(px(10.0))
                .border_b_1()
                .border_color(rgb(pal().line_soft))
                .child(
                    div()
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(pal().faint))
                        .child(i18n::t("文件内容")),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .text_size(px(10.0))
                        .text_color(rgb(pal().faint))
                        .child(i18n::t(
                            "单击 / 双击打开文件 · 横滑 / Shift+滚轮 / ←→ 横向滚动",
                        )),
                ),
        );

        if let Some(content) = &ws.content {
            let mut content_header = div()
                .flex()
                .items_center()
                .gap(px(7.0))
                .h(px(30.0))
                .flex_shrink_0()
                .px(px(12.0))
                .border_b_1()
                .border_color(rgb(pal().line_soft))
                .child(tag_chip(content.language.label(), pal().accent))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(pal().ink))
                        .truncate()
                        .child(content.path.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(2.0))
                        .flex_shrink_0()
                        .child(
                            div()
                                .id("content-scroll-left")
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(20.0))
                                .rounded_lg()
                                .cursor_pointer()
                                .text_size(px(11.0))
                                .text_color(rgb(pal().muted))
                                .hover(|style| style.bg(rgb(pal().soft)).text_color(rgb(pal().ink)))
                                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.nudge_content_x(-160.0, cx);
                                }))
                                .child("←"),
                        )
                        .child(
                            div()
                                .id("content-scroll-right")
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(20.0))
                                .rounded_lg()
                                .cursor_pointer()
                                .text_size(px(11.0))
                                .text_color(rgb(pal().muted))
                                .hover(|style| style.bg(rgb(pal().soft)).text_color(rgb(pal().ink)))
                                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.nudge_content_x(160.0, cx);
                                }))
                                .child("→"),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .font_family("Menlo")
                        .text_size(px(10.5))
                        .text_color(rgb(pal().faint))
                        .child(trf!("{} 行", content.total_lines)),
                );
            if let Some(change) = ws.change_map.get(&content.path) {
                content_header = content_header.child(kind_chip(change.kind));
            }
            diff_col = diff_col.child(content_header);
            if let Some(note) = &content.note {
                diff_col = diff_col.child(
                    div()
                        .flex_shrink_0()
                        .px(px(12.0))
                        .py(px(5.0))
                        .bg(rgb(pal().amber_soft))
                        .text_size(px(11.0))
                        .text_color(rgb(pal().warn_ink))
                        .child(note.clone()),
                );
            }
            if !content.lines.is_empty() {
                let content_list = uniform_list(
                    format!("project-content-{}", content.path),
                    content.lines.len(),
                    cx.processor(
                        |this: &mut LightAgent,
                         range: Range<usize>,
                         _window: &mut Window,
                         _cx: &mut Context<LightAgent>|
                         -> Vec<Stateful<Div>> {
                            let mut rows = Vec::with_capacity(range.len());
                            let Some(content) = this.workspace.content.as_ref() else {
                                return rows;
                            };
                            for line_ix in range {
                                let Some(tokens) = content.lines.get(line_ix) else {
                                    continue;
                                };
                                let mut row = div()
                                    .id(("content-row", line_ix))
                                    .flex()
                                    .items_center()
                                    .w_full()
                                    .h(px(CONTENT_ROW_H))
                                    .bg(rgb(pal().paper))
                                    .font_family("Menlo")
                                    .text_size(px(10.5))
                                    .child(
                                        div()
                                            .w(px(project::CONTENT_GUTTER_PX - 8.0))
                                            .flex_shrink_0()
                                            .pr(px(8.0))
                                            .text_right()
                                            .text_size(px(9.5))
                                            .text_color(rgb(pal().faint))
                                            .child((line_ix + 1).to_string()),
                                    )
                                    .child(div().w(px(8.0)).flex_shrink_0());
                                for token in tokens {
                                    row = row.child(
                                        div()
                                            .flex_shrink_0()
                                            .whitespace_nowrap()
                                            .text_color(rgb(token.kind.color(current_theme())))
                                            .child(token.text.replace('\t', "  ")),
                                    );
                                }
                                rows.push(row);
                            }
                            rows
                        },
                    ),
                )
                .track_scroll(&self.diff_scroll)
                .flex_1()
                .min_h_0()
                .w_full();
                let content_x = div()
                    .id("project-content-x")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .track_scroll(&self.content_x_scroll)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_shrink_0()
                            .w(px(content.display_width()))
                            .h_full()
                            .child(content_list),
                    );
                diff_col = diff_col.child(content_x);
            }
        } else {
            diff_col = diff_col.child(pane_note(i18n::t(
                "单击或双击目录树中的文件，打开并高亮展示文件内容",
            )));
        }

        let workspace_create_bar = if self.workspace_create_open {
            Some(
                div()
                    .id("workspace-create-bar")
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .flex_shrink_0()
                    .px(px(12.0))
                    .py(px(10.0))
                    .border_b_1()
                    .border_color(rgb(pal().line_soft))
                    .bg(rgb(pal().surface))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(pal().ink))
                                    .child(i18n::t("新建工作空间")),
                            )
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(rgb(pal().muted))
                                    .child(i18n::t(
                                        "只创建空目录，不写入任何文件；创建后自动绑定到当前机器人",
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(self.workspace_parent_input.clone()),
                            )
                            .child(
                                btn_ghost(
                                    div().id("browse-workspace-parent").child(i18n::t("浏览…")),
                                )
                                .on_click(cx.listener(Self::prompt_workspace_parent)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(self.workspace_name_input.clone()),
                            )
                            .child(
                                btn_primary(
                                    div()
                                        .id("create-workspace-confirm")
                                        .child(i18n::t("创建并切换")),
                                )
                                .on_click(cx.listener(Self::confirm_workspace_create)),
                            )
                            .child(
                                btn_ghost(
                                    div().id("create-workspace-cancel").child(i18n::t("取消")),
                                )
                                .on_click(cx.listener(Self::toggle_workspace_create)),
                            ),
                    )
                    .when_some(self.workspace_create_error.clone(), |this, err| {
                        this.child(
                            div()
                                .text_size(px(10.5))
                                .text_color(rgb(pal().danger))
                                .child(err),
                        )
                    }),
            )
        } else {
            None
        };

        let body = div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(tree_col)
            .child(self.resize_handle(ResizeTarget::Tree, cx))
            .child(diff_col);

        let mut root = div()
            .flex()
            .flex_col()
            .w_full()
            .flex_1()
            .min_h_0()
            .bg(rgb(pal().paper))
            .child(header);
        if let Some(bar) = workspace_create_bar {
            root = root.child(bar);
        }
        root.child(body)
    }

    /// 渲染聊天页头部。
    /// Renders the chat header (bot identity, status pill, actions).
    fn render_chat_header(
        &self,
        bot: &BotConfig,
        status: &CliDetection,
        cx: &mut Context<Self>,
    ) -> Div {
        let running = self.bot_running(self.selected);
        let distilling = self
            .distill
            .get(self.selected)
            .is_some_and(|slot| slot.is_some());
        let settings_index = self.selected;
        let (tone, label) = if running {
            (StatusTone::Busy, i18n::t("运行中"))
        } else if distilling {
            (StatusTone::Busy, i18n::t("精炼中"))
        } else if status.found {
            (StatusTone::Ready, i18n::t("已就绪"))
        } else {
            (StatusTone::Error, i18n::t("未安装"))
        };
        let subtitle = if status.found {
            let shown = status
                .resolved
                .as_ref()
                .map(|path| config::shorten_home(path))
                .unwrap_or_else(|| status.detail.clone());
            format!("{} · {}", bot.provider.label(), shown)
        } else {
            trf!("{} · 未检测到可执行文件", bot.provider.label())
        };
        let clear_enabled =
            !self.bot_busy(self.selected) && !self.histories[self.selected].is_empty();
        let clear_label = if distilling {
            i18n::t("正在精炼 Skill…")
        } else {
            i18n::t("Skill 凝练")
        };
        let clear = btn_ghost(div().id("clear-history").child(clear_label));
        let clear = if clear_enabled {
            clear.on_click(
                cx.listener(|this, _: &ClickEvent, _window, cx| this.request_clear_history(cx)),
            )
        } else {
            clear.opacity(0.45)
        };
        let mut header_actions = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .flex_shrink_0()
            .child(status_pill(tone, label));
        if self.cli_update_available_for(bot.provider, &bot.command) {
            header_actions = header_actions.child(
                div()
                    .id("chat-cli-update-badge")
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(pal().amber))
                    .bg(rgb(pal().amber_soft))
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(pal().amber_ink))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.user_action("打开 CLI 更新");
                        this.enter_studio(StudioTab::CliUpdates, cx);
                        cx.notify();
                    }))
                    .child(i18n::t("可更新")),
            );
        }
        header_actions = header_actions.child(
            btn_ghost(div().id("chat-export").child(i18n::t("导出对话"))).on_click(
                cx.listener(|this, _: &ClickEvent, _window, cx| this.export_current_chat(cx)),
            ),
        );
        header_actions = header_actions.child(clear);
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .px(px(24.0))
            .py(px(16.0))
            .border_b_1()
            .border_color(rgb(pal().line_soft))
            .bg(rgb(pal().paper))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .id("chat-bot-settings")
                            .relative()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .justify_center()
                            .p(px(2.0))
                            .rounded_xl()
                            .cursor_pointer()
                            .hover(move |style| style.bg(rgb(pal().soft)))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.open_settings_for(settings_index, window, cx);
                            }))
                            .child(bot_avatar_tile(bot, 36.0, 16.0))
                            .child(
                                div()
                                    .absolute()
                                    .right_0()
                                    .bottom_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(14.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(rgb(pal().line))
                                    .bg(rgb(pal().surface))
                                    .text_size(px(8.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(pal().muted))
                                    .child(i18n::t("设")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(bot.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(rgb(pal().muted))
                                    .truncate()
                                    .child(subtitle),
                            ),
                    ),
            )
            .child(header_actions)
    }

    /// 渲染点击清空对话后显示的选择卡。
    /// Choice card shown below the chat header after clicking Clear conversation · Generate Skill.
    fn render_clear_choice(&self, bot: &BotConfig, cx: &mut Context<Self>) -> Div {
        let count = self.histories[self.selected].len();
        div()
            .mx(px(24.0))
            .mt(px(14.0))
            .p(px(14.0))
            .rounded_xl()
            .border_1()
            .border_color(rgb(pal().warn_line))
            .bg(rgb(pal().amber_soft))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().size(px(8.0)).rounded_full().bg(rgb(pal().amber)))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(i18n::t("清空这段对话前，是否生成 Skill？")),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(pal().muted))
                            .child(trf!("共 {} 条消息", count)),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .line_height(px(18.0))
                    .text_color(rgb(pal().warn_ink))
                    .child(trf!("生成 Skill：以只读方式调用一次 {}，只提炼与最开始请求相关的精简要点（省 token），完成后清空对话并保存到 skills.json；也可以不生成，直接清空。", bot.provider.label())),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .pt(px(2.0))
                    .child(
                        btn_subtle(div().id("cancel-clear-choice").child(i18n::t("取消"))).on_click(
                            cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.cancel_clear_choice(cx)
                            }),
                        ),
                    )
                    .child(
                        btn_ghost(div().id("confirm-clear-only").child(i18n::t("不生成，直接清空")))
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.clear_without_skill(cx)
                            })),
                    )
                    .child(
                        btn_primary(div().id("confirm-distill").child(i18n::t("生成 Skill 并清空")))
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.confirm_distill(cx)
                            })),
                    ),
            )
    }

    /// 渲染 CLI 未安装提示横幅。
    /// Banner shown when the bot's CLI is missing, with the install command, copy button and one-click install button.
    fn render_install_banner(
        &self,
        bot: &BotConfig,
        status: &CliDetection,
        cx: &mut Context<Self>,
    ) -> Div {
        let provider = bot.provider;
        let install_command = provider.install_command();
        let docs_url = provider.docs_url();
        let mut card = div()
            .mx(px(24.0))
            .mt(px(14.0))
            .p(px(14.0))
            .rounded_xl()
            .border_1()
            .border_color(rgb(pal().warn_line))
            .bg(rgb(pal().amber_soft))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().size(px(8.0)).rounded_full().bg(rgb(pal().danger)))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(trf!("尚未检测到 {}", provider.label())),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(pal().muted))
                            .child(trf!("当前命令：{}", bot.command)),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .line_height(px(18.0))
                    .text_color(rgb(pal().warn_ink))
                    .child(provider.install_hint()),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(17.0))
                    .text_color(rgb(pal().muted))
                    .child(trf!("检测结果：{}", status.detail)),
            );
        if !install_command.is_empty() {
            let running_here = self
                .install_job
                .as_ref()
                .is_some_and(|job| job.running && job.provider == provider);
            let any_running = self.install_job.as_ref().is_some_and(|job| job.running);
            let install_label = if running_here {
                i18n::t("安装中…")
            } else {
                i18n::t("一键安装")
            };
            let mut install_button = btn_primary(div().id("install-cli").child(install_label));
            if any_running {
                install_button = install_button.opacity(0.5);
            } else {
                install_button = install_button.on_click(cx.listener(
                    move |this, _: &ClickEvent, _window, cx| this.start_cli_install(provider, cx),
                ));
            }
            let copy_label = if self.banner_copied {
                i18n::t("已复制")
            } else {
                i18n::t("复制命令")
            };
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .pl(px(12.0))
                    .pr(px(8.0))
                    .py(px(8.0))
                    .rounded_lg()
                    .bg(rgb(pal().code_bg))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .font_family("Menlo")
                            .text_size(px(12.0))
                            .text_color(rgb(pal().code_text))
                            .whitespace_nowrap()
                            .child(install_command),
                    )
                    .child(
                        div()
                            .id("copy-install-cmd")
                            .flex_shrink_0()
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded_lg()
                            .bg(rgb(pal().soft))
                            .text_color(rgb(pal().code_text))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(pal().line)))
                            .on_click(cx.listener(Self::copy_install_command))
                            .child(copy_label),
                    )
                    .child(install_button),
            );
        }
        if let Some(job) = self
            .install_job
            .as_ref()
            .filter(|job| job.provider == provider)
        {
            card = card.child(install_job_feedback(job));
        }
        if !docs_url.is_empty() {
            card = card.child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(pal().muted))
                    .child(trf!("官方文档：{}", docs_url)),
            );
        }
        card.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .pt(px(2.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(11.0))
                        .line_height(px(15.0))
                        .text_color(rgb(pal().faint))
                        .child(i18n::t(
                            "点击“一键安装”会自动执行上方安装命令（无需手动复制），完成后自动重新检测；也可以复制命令到终端手动执行。",
                        )),
                )
                .child(
                    div()
                        .id("redetect")
                        .flex_shrink_0()
                        .px(px(11.0))
                        .py(px(6.0))
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(pal().warn_line))
                        .bg(rgb(pal().surface))
                        .text_color(rgb(pal().ink))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(pal().soft)))
                        .on_click(cx.listener(Self::redetect))
                        .child(i18n::t("重新检测")),
                ),
        )
    }

    /// 渲染当前机器人的消息记录列表。
    /// Renders the message transcript of the selected bot.
    fn render_transcript(
        &self,
        bot: &BotConfig,
        history: &[Message],
        cx: &mut Context<Self>,
    ) -> Div {
        let content = if history.is_empty() {
            div()
                .w_full()
                .flex()
                .justify_center()
                .child(self.render_empty_state(bot))
        } else {
            let mut list = div()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .w_full()
                .max_w(px(860.0))
                .px(px(16.0))
                .py(px(16.0));
            for (index, message) in history.iter().enumerate() {
                list = list.child(self.render_message(bot, index, message, cx));
            }
            div().w_full().flex().justify_center().child(list)
        };
        // Each bot's transcript is tracked by that bot's own scroll handle.
        let transcript_scroll = self
            .transcript_scrolls
            .get(&bot.id)
            .cloned()
            .unwrap_or_default();
        let clear_enabled = !self.bot_busy(self.selected) && !history.is_empty();
        let mut clear_button = div()
            .id("transcript-clear")
            .flex_shrink_0()
            .px(px(7.0))
            .py(px(2.0))
            .rounded(px(5.0))
            .border_1()
            .border_color(rgb(pal().line))
            .bg(rgb(pal().surface))
            .text_size(px(10.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(pal().muted))
            .child(i18n::t("清除"));
        if clear_enabled {
            clear_button = clear_button
                .cursor_pointer()
                .hover(|style| style.bg(rgb(pal().soft)).text_color(rgb(pal().ink)))
                .on_click(
                    cx.listener(|this, _: &ClickEvent, _window, cx| this.request_clear_history(cx)),
                );
        } else {
            clear_button = clear_button.opacity(0.45);
        }
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .flex_shrink_0()
            .w_full()
            .px(px(14.0))
            .pt(px(12.0))
            .pb(px(8.0))
            .border_b_1()
            .border_color(rgb(pal().line_soft))
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(pal().ink))
                    .child(i18n::t("对话")),
            )
            .child(clear_button);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(header)
            .child(
                div()
                    .id("transcript")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .track_scroll(&transcript_scroll)
                    .child(content),
            )
    }

    /// 渲染对话为空时的占位说明。
    /// Empty-state placeholder shown before the first message.
    fn render_empty_state(&self, bot: &BotConfig) -> Div {
        let status = &self.statuses[self.selected];
        let mut col = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(12.0))
            .max_w(px(if bot.is_remote() { 340.0 } else { 460.0 }))
            .py(px(56.0))
            .px(px(24.0))
            .child(bot_avatar_tile(bot, 52.0, 22.0))
            .child(
                div()
                    .text_size(px(17.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_center()
                    .child(trf!("和「{}」开始对话", bot.name)),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .line_height(px(19.0))
                    .text_color(rgb(pal().muted))
                    .text_center()
                    .child(if bot.is_remote() {
                        trf!("输入任务后，IsMe 会通过 SSH 在远程主机 {} 上调用 {} 并实时显示输出。", bot.ssh_host.trim(), bot.provider.label())
                    } else {
                        trf!("输入任务后，IsMe 会在本机以非交互方式调用 {}，并在此实时显示纯文本输出。", bot.provider.label())
                    }),
            );
        if status.found {
            let shown = status
                .resolved
                .as_ref()
                .map(|path| config::shorten_home(path))
                .unwrap_or_else(|| status.detail.clone());
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(pal().line))
                    .bg(rgb(pal().surface))
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgb(pal().faint))
                            .child(if bot.is_remote() {
                                i18n::t("远程执行")
                            } else {
                                i18n::t("已检测到")
                            }),
                    )
                    .child(
                        div()
                            .font_family("Menlo")
                            .text_size(px(11.0))
                            .text_color(rgb(pal().muted))
                            .truncate()
                            .child(shown),
                    ),
            );
        } else {
            col = col.child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(pal().danger))
                    .text_center()
                    .child(i18n::t("尚未检测到可执行文件，请先参考上方安装指引。")),
            );
        }
        col.child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(rgb(pal().line))
                        .bg(rgb(pal().surface))
                        .text_size(px(10.5))
                        .text_color(rgb(pal().muted))
                        .child("Enter"),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(rgb(pal().faint))
                        .child(i18n::t("发送任务")),
                ),
        )
    }

    /// 渲染单条消息气泡（含复制与状态详情）。
    /// Renders one message bubble with copy actions and status details.
    /// 把 Markdown 文本按块渲染为低内存 GPUI 视图。
    /// Renders Markdown text block-by-block into lightweight GPUI views.
    fn markdown_render(text: &str) -> Div {
        use markdown::Block;
        let mut col = div().flex().flex_col().gap(px(6.0)).w_full();
        for block in markdown::parse(text) {
            col = match block {
                Block::Heading { level, text } => {
                    let size = match level {
                        1 => 17.0,
                        2 => 15.5,
                        _ => 14.0,
                    };
                    col.child(
                        div()
                            .text_size(px(size))
                            .line_height(px(size + 6.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(pal().ink))
                            .child(text),
                    )
                }
                Block::Bullet(text) => col.child(
                    div()
                        .flex()
                        .gap(px(7.0))
                        .w_full()
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(rgb(pal().accent))
                                .child("•"),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(rgb(pal().ink))
                                .child(text),
                        ),
                ),
                Block::Quote(text) => col.child(
                    div()
                        .pl(px(10.0))
                        .border_l_2()
                        .border_color(rgb(pal().accent))
                        .text_color(rgb(pal().muted))
                        .child(text),
                ),
                Block::Code(text) => col.child(
                    div()
                        .w_full()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded_lg()
                        .bg(rgb(pal().soft))
                        .border_1()
                        .border_color(rgb(pal().line_soft))
                        .font_family("Menlo")
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .text_color(rgb(pal().ink))
                        .child(text),
                ),
                Block::Rule => col.child(div().h(px(1.0)).w_full().bg(rgb(pal().line_soft))),
                Block::Paragraph(text) => col.child(div().text_color(rgb(pal().ink)).child(text)),
            };
        }
        col
    }

    fn render_message(
        &self,
        bot: &BotConfig,
        index: usize,
        message: &Message,
        cx: &mut Context<Self>,
    ) -> Div {
        match message.role {
            Role::User => {
                let copied = self.user_copied == Some((self.selected, index));
                let time_label = message.time_label();
                let mut user_col = div().flex().flex_col().items_end().gap(px(4.0)).w_full();
                if !time_label.is_empty() {
                    user_col = user_col.child(
                        div()
                            .text_size(px(10.0))
                            .text_color(rgb(pal().faint))
                            .child(time_label),
                    );
                }
                user_col
                    .child(
                        div()
                            .max_w(px(620.0))
                            .px(px(15.0))
                            .py(px(10.0))
                            .rounded_2xl()
                            .rounded_br_sm()
                            .bg(rgb(pal().user_bubble))
                            .shadow(soft_shadow(0.07, 12.0, 3.0))
                            .text_color(rgb(pal().user_text))
                            .text_size(px(14.0))
                            .line_height(px(21.0))
                            .overflow_hidden()
                            .child(message.content.clone()),
                    )
                    .child(
                        div()
                            .id(format!("copy-user-{index}"))
                            .flex_shrink_0()
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(rgb(pal().line))
                            .bg(rgb(pal().surface))
                            .text_size(px(10.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(if copied { pal().accent } else { pal().muted }))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(pal().soft)).text_color(rgb(pal().ink)))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.copy_user_message(index, cx)
                            }))
                            .child(if copied {
                                i18n::t("已复制")
                            } else {
                                i18n::t("复制")
                            }),
                    )
            }
            Role::Assistant => {
                let (meta_color, meta_text) = match message.status {
                    RunStatus::Running => (pal().amber_ink, i18n::t("运行中…").to_string()),
                    RunStatus::Stopping => (pal().amber_ink, i18n::t("正在停止…").to_string()),
                    RunStatus::Failed => (pal().danger, message.detail.clone()),
                    RunStatus::Done => (pal().muted, message.detail.clone()),
                    RunStatus::Cancelled => (pal().muted, message.detail.clone()),
                };
                let border = if message.status == RunStatus::Failed {
                    rgb(pal().danger_line)
                } else {
                    rgb(pal().line_soft)
                };
                let placeholder = match message.status {
                    RunStatus::Running => i18n::t("正在等待输出…"),
                    RunStatus::Stopping => i18n::t("正在停止…"),
                    _ => i18n::t("(没有文本输出)"),
                };
                let reply_copied = self.assistant_copied == Some((self.selected, index));
                let log_copied = self.assistant_log_copied == Some((self.selected, index));
                let mut bubble = div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .flex_1()
                    .min_w_0()
                    .px(px(16.0))
                    .py(px(13.0))
                    .rounded_2xl()
                    .rounded_bl_sm()
                    .bg(rgb(pal().surface))
                    .border_1()
                    .border_color(border)
                    .shadow(soft_shadow(0.05, 18.0, 5.0))
                    .overflow_hidden();
                if message.content.is_empty() {
                    bubble = bubble.child(
                        div()
                            .text_size(px(13.0))
                            .text_color(rgb(pal().faint))
                            .child(placeholder),
                    );
                } else {
                    bubble = bubble.child(Self::markdown_render(&message.content));
                }
                if !message.log.is_empty() {
                    bubble = bubble.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .px(px(10.0))
                            .py(px(8.0))
                            .rounded_lg()
                            .bg(rgb(pal().amber_soft))
                            .border_1()
                            .border_color(rgb(pal().warn_line))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .font_family("Menlo")
                                            .text_size(px(10.5))
                                            .text_color(rgb(pal().amber_ink))
                                            .child("stderr"),
                                    )
                                    .child(
                                        div()
                                            .id(format!("copy-assistant-log-{index}"))
                                            .flex_shrink_0()
                                            .px(px(7.0))
                                            .py(px(2.0))
                                            .rounded(px(5.0))
                                            .border_1()
                                            .border_color(rgb(pal().warn_line))
                                            .bg(rgb(pal().surface))
                                            .text_size(px(10.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(if log_copied {
                                                pal().accent
                                            } else {
                                                pal().amber_ink
                                            }))
                                            .cursor_pointer()
                                            .hover(|style| style.bg(rgb(pal().soft)))
                                            .on_click(cx.listener(
                                                move |this, _: &ClickEvent, _window, cx| {
                                                    this.copy_assistant_log(index, cx)
                                                },
                                            ))
                                            .child(if log_copied {
                                                i18n::t("已复制")
                                            } else {
                                                i18n::t("复制")
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family("Menlo")
                                    .text_size(px(11.5))
                                    .line_height(px(17.0))
                                    .text_color(rgb(pal().warn_ink))
                                    .child(message.log.clone()),
                            ),
                    );
                }
                if message.truncated || message.log_truncated {
                    let mut note = String::new();
                    if message.truncated {
                        note.push_str(i18n::t("stdout 过长，仅保留前 512 KB。"));
                    }
                    if message.log_truncated {
                        if !note.is_empty() {
                            note.push(' ');
                        }
                        note.push_str(i18n::t("stderr 过长，仅保留前 64 KB。"));
                    }
                    bubble = bubble.child(
                        div()
                            .text_size(px(11.0))
                            .text_color(rgb(pal().faint))
                            .child(note),
                    );
                }
                div()
                    .flex()
                    .items_start()
                    .gap(px(10.0))
                    .w_full()
                    .child(bot_avatar_tile(bot, 28.0, 13.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(bot.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(rgb(meta_color))
                                            .child(meta_text),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.0))
                                            .text_color(rgb(pal().faint))
                                            .child(message.time_label()),
                                    )
                                    .when(!message.content.is_empty(), |row| {
                                        row.child(
                                            div()
                                                .id(format!("copy-assistant-{index}"))
                                                .flex_shrink_0()
                                                .px(px(7.0))
                                                .py(px(2.0))
                                                .rounded(px(5.0))
                                                .border_1()
                                                .border_color(rgb(pal().line))
                                                .bg(rgb(pal().surface))
                                                .text_size(px(10.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(rgb(if reply_copied {
                                                    pal().accent
                                                } else {
                                                    pal().muted
                                                }))
                                                .cursor_pointer()
                                                .hover(|style| {
                                                    style
                                                        .bg(rgb(pal().soft))
                                                        .text_color(rgb(pal().ink))
                                                })
                                                .on_click(cx.listener(
                                                    move |this, _: &ClickEvent, _window, cx| {
                                                        this.copy_assistant_message(index, cx)
                                                    },
                                                ))
                                                .child(if reply_copied {
                                                    i18n::t("已复制")
                                                } else {
                                                    i18n::t("复制")
                                                }),
                                        )
                                    }),
                            )
                            .child(bubble),
                    )
            }
        }
    }

    /// 渲染输入区（输入框、Skill 勾选与发送 / 停止按钮）。
    /// Renders the composer: text input, skill chips and submit / stop buttons.
    fn render_composer(&self, bot: &BotConfig, cx: &mut Context<Self>) -> Div {
        let draft = self.prompt_input.read(cx).text().to_string();
        let draft_empty = draft.trim().is_empty();
        let bot_running = self.bot_running(self.selected);
        let preparing_this = self
            .preparing
            .get(self.selected)
            .is_some_and(|slot| slot.is_some());
        let distilling_this = self
            .distill
            .get(self.selected)
            .is_some_and(|slot| slot.is_some());
        let bot_busy = self.bot_busy(self.selected);
        let action = if bot_running {
            div()
                .id("stop-run")
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .h(px(44.0))
                .px(px(18.0))
                .rounded_xl()
                .bg(rgb(pal().danger))
                .shadow(soft_shadow(0.18, 12.0, 4.0))
                .text_color(rgb(pal().paper))
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .hover(|style| style.bg(rgb(pal().danger_hover)))
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| this.stop_run(cx)))
                .child(i18n::t("停止"))
        } else if distilling_this {
            div()
                .id("cancel-distill")
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .h(px(44.0))
                .px(px(18.0))
                .rounded_xl()
                .border_1()
                .border_color(rgb(pal().warn_line))
                .bg(rgb(pal().amber_soft))
                .text_color(rgb(pal().amber_ink))
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .hover(|style| style.bg(rgb(pal().soft)))
                .on_click(cx.listener(Self::cancel_distill))
                .child(i18n::t("取消精炼"))
        } else {
            let can_send = !bot_busy && !draft_empty;
            let base = div()
                .id("send-prompt")
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .h(px(44.0))
                .px(px(20.0))
                .rounded_xl()
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(pal().accent_ink));
            if can_send {
                base.bg(accent_gradient())
                    .shadow(soft_shadow(0.2, 12.0, 4.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(pal().accent_hover)))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.submit_prompt(window, cx)
                    }))
                    .child(i18n::t("发送"))
            } else {
                base.bg(rgb(pal().disabled_bg))
                    .text_color(rgb(pal().faint))
                    .child(i18n::t("发送"))
            }
        };
        let has_enabled_skills = self.skills.iter().any(|skill| skill.enabled);
        let enabled_skills: Vec<&Skill> = self
            .skills
            .iter()
            .filter(|skill| {
                skill.enabled && Self::skill_bound_for(self.selected, &skill.id, &self.bots)
            })
            .collect();
        let selected_skill_ids = self.selected_chat_skill_ids(self.selected);
        let selected_skill_count = selected_skill_ids.len();
        let selected_memory_refs = self.selected_chat_memory_refs(self.selected);
        let selected_memory_count = selected_memory_refs.len();
        let memory_on = self.memory_on_for(&bot.id);
        let current_memory_checked: BTreeSet<String> = self
            .chat_memory_checked
            .get(&bot.id)
            .cloned()
            .unwrap_or_default();
        let memory_open = self.memory_open_for(&bot.id);
        let (hint, hint_color) = if bot_running {
            (
                i18n::t("任务运行中：输出会实时显示在上方，可点击“停止”终止整个进程组；切换到其他机器人可继续独立对话。").to_string(),
                pal().muted,
            )
        } else if preparing_this {
            (
                i18n::t("正在准备启动当前机器人的任务…").to_string(),
                pal().muted,
            )
        } else if distilling_this {
            (
                i18n::t("正在将当前机器人的对话精炼为 Skill，完成后会自动清空该对话；可点击“取消精炼”中止并保留原对话。").to_string(),
                pal().muted,
            )
        } else if !self.statuses[self.selected].found {
            (
                trf!(
                    "尚未检测到 {}；可先发送查看具体错误，或按上方指引安装后点击“重新检测”。",
                    bot.provider.label()
                ),
                pal().faint,
            )
        } else {
            let mut text = if bot.is_remote() {
                trf!(
                    "Enter 发送 · 由 {} 通过 SSH 在远程主机 {} 执行；输出会清理 ANSI 控制符，最长保留 512 KB",
                    bot.provider.label(),
                    bot.ssh_host.trim()
                )
            } else {
                trf!(
                    "Enter 发送 · 由 {} 在本机以非交互方式执行；输出会清理 ANSI 控制符，最长保留 512 KB",
                    bot.provider.label()
                )
            };
            if !enabled_skills.is_empty() {
                if selected_skill_count > 0 {
                    text.push_str(&trf!(" · 本次对话使用 {} 个 Skill", selected_skill_count));
                } else {
                    text.push_str(i18n::t(" · 本次对话未选择 Skill"));
                }
            }
            if memory_on && selected_memory_count > 0 {
                text.push_str(&trf!(" · 本次对话喂给 AI {} 份记忆", selected_memory_count));
            }
            (text, pal().faint)
        };
        let model_text = if bot.provider.supports_model() {
            let configured = bot.model.trim();
            if configured.is_empty() {
                trf!("{} 默认（未传 --model）", bot.provider.label())
            } else {
                configured.to_string()
            }
        } else {
            trf!("{} 默认（模型由 CLI 自行管理）", bot.provider.label())
        };
        let model_row = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .w_full()
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(rgb(pal().faint))
                    .child(i18n::t("当前模型")),
            )
            .child(
                div()
                    .id("composer-model")
                    .px(px(8.0))
                    .py(px(2.0))
                    .rounded(px(5.0))
                    .border_1()
                    .border_color(rgb(pal().line))
                    .bg(rgb(pal().surface))
                    .text_size(px(10.5))
                    .text_color(rgb(pal().muted))
                    .child(model_text),
            );
        let budget_row = {
            let refs: &[String] = if memory_on {
                &selected_memory_refs
            } else {
                &[]
            };
            let estimate = self.estimate_run_budget(self.selected, &draft, refs);
            let over = self.global.max_request_input_tokens > 0
                && estimate.total() > self.global.max_request_input_tokens;
            div().flex().items_center().gap(px(6.0)).w_full().child(
                div()
                    .id("composer-budget")
                    .px(px(8.0))
                    .py(px(2.0))
                    .rounded(px(5.0))
                    .bg(rgb(if over {
                        pal().danger_soft
                    } else {
                        pal().surface
                    }))
                    .text_size(px(10.5))
                    .text_color(rgb(if over { pal().danger } else { pal().faint }))
                    .child(estimate.summary()),
            )
        };
        let mut center = div()
            .w_full()
            .max_w(px(860.0))
            .px(px(16.0))
            .flex()
            .flex_col()
            .gap(px(8.0));
        center = center.child(budget_row);
        if let Some(err) = &self.composer_error {
            center = center.child(
                div()
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded_lg()
                    .bg(rgb(pal().danger_soft))
                    .border_1()
                    .border_color(rgb(pal().danger_line))
                    .text_size(px(12.0))
                    .line_height(px(18.0))
                    .text_color(rgb(pal().danger))
                    .child(err.clone()),
            );
        }
        if let Some(notice) = &self.composer_notice {
            let mut notice_row = div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .px(px(12.0))
                .py(px(8.0))
                .rounded_lg()
                .bg(rgb(pal().ok_soft))
                .border_1()
                .border_color(rgb(pal().ok_line))
                .text_size(px(12.0))
                .line_height(px(18.0))
                .text_color(rgb(pal().accent))
                .child(div().flex_1().min_w_0().child(notice.clone()));
            if self.last_export_path.is_some() {
                notice_row = notice_row.child(
                    btn_ghost(div().id("chat-export-open-path").child(i18n::t("打开路径")))
                        .py(px(2.0))
                        .flex_shrink_0()
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.open_export_path(cx);
                        })),
                );
            }
            center = center.child(notice_row);
        }
        let mut skill_picker = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .w_full()
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(rgb(pal().faint))
                    .child(i18n::t("对话 Skill（本机器人独立）")),
            );
        if enabled_skills.is_empty() {
            skill_picker = skill_picker.child(
                div()
                    .text_size(px(10.5))
                    .text_color(rgb(pal().faint))
                    .child(if has_enabled_skills {
                        i18n::t("当前机器人未绑定可用 Skill（可在机器人设置中绑定）")
                    } else {
                        i18n::t("暂无已启用的 Skill（可在左侧「凝练精华」页启用）")
                    }),
            );
        } else {
            for skill in &enabled_skills {
                let selected = selected_skill_ids.iter().any(|id| id == &skill.id);
                let id = skill.id.clone();
                let chip = div()
                    .id(format!("composer-skill-{id}"))
                    .flex()
                    .items_center()
                    .px(px(8.0))
                    .py(px(3.0))
                    .rounded_lg()
                    .border_1()
                    .text_size(px(11.0))
                    .line_height(px(15.0))
                    .cursor_pointer()
                    .child(skill.name.trim().to_string())
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.toggle_chat_skill(&id, cx)
                    }));
                let chip = if selected {
                    chip.bg(rgb(pal().ok_soft))
                        .border_color(rgb(pal().ok_line))
                        .text_color(rgb(pal().accent))
                        .hover(|style| style.bg(rgb(pal().soft)))
                } else {
                    chip.bg(rgb(pal().sidebar))
                        .border_color(rgb(pal().line))
                        .text_color(rgb(pal().muted))
                        .hover(|style| {
                            style
                                .border_color(rgb(pal().faint))
                                .text_color(rgb(pal().ink))
                        })
                };
                skill_picker = skill_picker.child(chip);
            }
            skill_picker = skill_picker.child(
                div()
                    .text_size(px(10.0))
                    .text_color(rgb(pal().faint))
                    .child(trf!(
                        "已选 {}/{}",
                        selected_skill_count,
                        enabled_skills.len()
                    )),
            );
        }
        let mut memory_row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .w_full()
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(rgb(pal().faint))
                    .child(i18n::t("对话记忆（本机器人独立）")),
            );
        let memory_toggle_base = div()
            .id("composer-memory-toggle")
            .flex()
            .items_center()
            .px(px(8.0))
            .py(px(3.0))
            .rounded_lg()
            .border_1()
            .text_size(px(11.0))
            .line_height(px(15.0))
            .cursor_pointer()
            .child(if memory_on {
                i18n::t("喂给 AI：开")
            } else {
                i18n::t("喂给 AI：关")
            })
            .on_click(cx.listener(Self::toggle_chat_memory_on));
        let memory_toggle = if memory_on {
            memory_toggle_base
                .bg(rgb(pal().ok_soft))
                .border_color(rgb(pal().ok_line))
                .text_color(rgb(pal().accent))
                .hover(|style| style.bg(rgb(pal().soft)))
        } else {
            memory_toggle_base
                .bg(rgb(pal().sidebar))
                .border_color(rgb(pal().line))
                .text_color(rgb(pal().muted))
                .hover(|style| {
                    style
                        .border_color(rgb(pal().faint))
                        .text_color(rgb(pal().ink))
                })
        };
        memory_row = memory_row.child(memory_toggle).child(
            btn_ghost(div().id("composer-memory-picker").child(if memory_open {
                i18n::t("收起记忆选择")
            } else {
                i18n::t("选择记忆…")
            }))
            .on_click(cx.listener(Self::toggle_chat_memory_picker)),
        );
        if selected_memory_count > 0 {
            memory_row = memory_row
                .child(
                    div()
                        .text_size(px(10.0))
                        .text_color(rgb(pal().muted))
                        .child(trf!("已选 {} 份", selected_memory_count)),
                )
                .child(
                    btn_ghost(
                        div()
                            .id("composer-memory-clear")
                            .child(i18n::t("清空记忆选择")),
                    )
                    .on_click(cx.listener(Self::clear_chat_memory)),
                );
        } else {
            memory_row = memory_row.child(
                div()
                    .text_size(px(10.0))
                    .text_color(rgb(pal().faint))
                    .child(if memory_open {
                        i18n::t("勾选要喂给 AI 的机器人、日期与文件（只作用于当前机器人，其它机器人互不影响）；未勾选任何文件时不会注入")
                    } else {
                        i18n::t("可选：把思维沉淀里任一机器人的某个日期、某份文件喂给当前机器人的 AI（各机器人独立选择）")
                    }),
            );
        }
        let mut memory_panel: Option<Stateful<Div>> = None;
        if memory_open {
            let mut panel = div()
                .id("composer-memory-panel")
                .flex()
                .flex_col()
                .gap(px(6.0))
                .w_full()
                .max_h(px(200.0))
                .overflow_y_scroll()
                .track_scroll(&self.chat_memory_scroll)
                .p(px(10.0))
                .rounded_xl()
                .border_1()
                .border_color(rgb(pal().line_soft))
                .bg(rgb(pal().paper));
            if self.chat_memory_tree.is_empty() {
                panel = panel.child(
                    div()
                        .text_size(px(11.0))
                        .line_height(px(16.0))
                        .text_color(rgb(pal().muted))
                        .child(i18n::t(
                            "思维沉淀里还没有任何机器人的记忆文件；完成一轮任务后会自动生成。",
                        )),
                );
            } else {
                for (bot_index, bot_group) in self.chat_memory_tree.iter().enumerate() {
                    panel = panel.child(
                        div()
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(pal().muted))
                            .child(trf!("机器人 · {}", bot_group.folder)),
                    );
                    for (date_index, group) in bot_group.dates.iter().enumerate() {
                        let all_on = !group.files.is_empty()
                            && group
                                .files
                                .iter()
                                .all(|file| current_memory_checked.contains(&file.rel));
                        panel = panel.child(
                            div()
                                .id(format!("composer-memory-date-{bot_index}-{date_index}"))
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    this.toggle_chat_memory_date(bot_index, date_index, cx)
                                }))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(pal().ink))
                                        .child(trf!(
                                            "{} · {} 份",
                                            format_chat_memory_date(&group.date),
                                            group.files.len()
                                        )),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.0))
                                        .text_color(rgb(pal().faint))
                                        .child(if all_on {
                                            i18n::t("取消本日")
                                        } else {
                                            i18n::t("全选本日")
                                        }),
                                ),
                        );
                        for (file_index, file) in group.files.iter().enumerate() {
                            let checked = current_memory_checked.contains(&file.rel);
                            let rel = file.rel.clone();
                            panel = panel.child(
                                div()
                                    .id(format!(
                                        "composer-memory-file-{bot_index}-{date_index}-{file_index}"
                                    ))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .pl(px(8.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(pal().soft)))
                                    .on_click(cx.listener(
                                        move |this, _: &ClickEvent, _window, cx| {
                                            this.toggle_chat_memory_file(rel.clone(), cx)
                                        },
                                    ))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .flex_shrink_0()
                                            .size(px(12.0))
                                            .rounded(px(3.0))
                                            .border_1()
                                            .border_color(rgb(if checked {
                                                pal().accent
                                            } else {
                                                pal().line
                                            }))
                                            .bg(rgb(if checked {
                                                pal().accent
                                            } else {
                                                pal().surface
                                            }))
                                            .text_size(px(9.0))
                                            .text_color(rgb(pal().surface))
                                            .child(if checked { "✓" } else { "" }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(rgb(if checked {
                                                pal().ink
                                            } else {
                                                pal().muted
                                            }))
                                            .truncate()
                                            .child(file.name.clone()),
                                    ),
                            );
                        }
                    }
                }
            }
            memory_panel = Some(panel);
        }
        center = center.child(skill_picker).child(memory_row);
        if let Some(panel) = memory_panel {
            center = center.child(panel);
        }
        center = center
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .w_full()
                    .child(div().flex_1().min_w_0().child(self.prompt_input.clone()))
                    .child(action),
            )
            .child(model_row)
            .child(
                div()
                    .text_size(px(11.0))
                    .line_height(px(16.0))
                    .text_color(rgb(hint_color))
                    .child(hint),
            );
        div()
            .border_t_1()
            .border_color(rgb(pal().line_soft))
            .bg(rgb(pal().paper))
            .pt(px(14.0))
            .pb(px(16.0))
            .child(div().w_full().flex().justify_center().child(center))
    }

    // ---------- 工作台合并窗口 ----------

    /// 合并窗口当前标签的简短摘要（用于头部）。
    /// Short summary of the active studio tab (header).
    fn studio_summary(&self) -> String {
        match self.studio_tab {
            StudioTab::Skills => {
                if self.any_distilling() {
                    return i18n::t("正在精炼对话…").to_string();
                }
                let enabled = self.skills.iter().filter(|skill| skill.enabled).count();
                if self.skills.is_empty() {
                    i18n::t("暂无 Skill").to_string()
                } else {
                    trf!("{} 个 Skill · {} 启用", self.skills.len(), enabled)
                }
            }
            StudioTab::Boss => trf!("展示自我 · {} 份报告", self.boss_reports.len()),
            StudioTab::Tasks => {
                let counts = tasks::counts(&self.tasks);
                trf!("排队 {} · 运行中 {}", counts.queued, counts.running)
            }
            StudioTab::CliUpdates => {
                if self.cli_update_checking {
                    i18n::t("正在检查 CLI 版本…").to_string()
                } else {
                    let available = self.cli_update_available_count();
                    if available > 0 {
                        trf!("{} 个 CLI 可更新", available)
                    } else {
                        i18n::t("启动自动检查已配置 CLI 的版本").to_string()
                    }
                }
            }
            StudioTab::Memory => trf!(
                "思维沉淀 · {} 个条目",
                self.memory_entries
                    .iter()
                    .filter(|entry| !entry.is_dir)
                    .count()
            ),
        }
    }

    /// 渲染合并工作台：统一头部（返回对话 + 五标签）与当前标签内容。
    /// Renders the combined studio window: unified header (back to chat + five tabs) and active tab body.
    fn render_studio(&self, cx: &mut Context<Self>) -> Div {
        let summary = self.studio_summary();
        let tab_button = |tab: StudioTab| {
            let active = self.studio_tab == tab;
            btn_ghost(div().id(tab.id()).child(tab.label()).on_click(cx.listener(
                move |this, _: &ClickEvent, _window, cx| {
                    this.toggle_studio_tab(tab, cx);
                },
            )))
            .bg(rgb(if active {
                pal().accent_soft
            } else {
                pal().surface
            }))
            .text_color(rgb(if active { pal().accent } else { pal().muted }))
            .font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            })
        };

        let mut top_row = div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .px(px(24.0))
            .pt(px(10.0))
            .child(
                btn_ghost(div().id("studio-retract").child(i18n::t("← 返回对话")))
                    .on_click(cx.listener(Self::return_to_chat)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(i18n::t("工作台")),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(pal().muted))
                            .truncate()
                            .child(summary),
                    ),
            );
        match self.studio_tab {
            StudioTab::Skills => {
                top_row = top_row.child(
                    btn_ghost(div().id("import-skills").child(i18n::t("导入凝练精华")))
                        .on_click(cx.listener(Self::prompt_import_skills)),
                );
            }
            StudioTab::Memory => {
                top_row = top_row.child(
                    btn_ghost(div().id("refresh-memory").child(i18n::t("刷新")))
                        .on_click(cx.listener(Self::refresh_memory)),
                );
            }
            _ => {}
        }
        let tabs_row = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(6.0))
            .px(px(24.0))
            .py(px(10.0))
            .child(tab_button(StudioTab::Skills))
            .child(tab_button(StudioTab::Boss))
            .child(tab_button(StudioTab::Tasks))
            .child(tab_button(StudioTab::CliUpdates))
            .child(tab_button(StudioTab::Memory));
        let header = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .border_b_1()
            .border_color(rgb(pal().line_soft))
            .bg(rgb(pal().paper))
            .child(top_row)
            .child(tabs_row);

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .bg(rgb(pal().paper))
            .child(header)
            .child(match self.studio_tab {
                StudioTab::Skills => self.render_skills(cx).into_any_element(),
                StudioTab::Boss => self.render_boss(cx).into_any_element(),
                StudioTab::Tasks => self.render_tasks(cx).into_any_element(),
                StudioTab::CliUpdates => self.render_cli_updates(cx).into_any_element(),
                StudioTab::Memory => self.render_memory(cx).into_any_element(),
            })
    }

    /// 渲染 CLI token 消耗小弹窗：最近 30 天每日方块与当日明细。
    /// Renders the CLI token usage pop-up: daily squares for the last 30 days and day details.
    fn render_usage_popover(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let scope = self.usage_popover.as_ref()?;
        let cells = &self.usage_popover_cells;
        let total = cells
            .iter()
            .fold(0u64, |sum, cell| sum.saturating_add(cell.total));
        let selected = self
            .usage_selected_day
            .as_deref()
            .and_then(|date| cells.iter().find(|cell| cell.date == date))
            .or_else(|| cells.last());

        let mut scope_row = div().flex().items_center().gap(px(6.0)).flex_wrap();
        let scope_button = |id: String, label: String, target: UsageScope, active: bool| {
            div()
                .id(id)
                .px(px(8.0))
                .py(px(4.0))
                .rounded_lg()
                .border_1()
                .border_color(rgb(if active {
                    pal().accent
                } else {
                    pal().line_soft
                }))
                .bg(rgb(if active {
                    pal().accent_soft
                } else {
                    pal().surface
                }))
                .text_size(px(10.5))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(rgb(if active { pal().accent } else { pal().muted }))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(pal().soft)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.switch_usage_scope(target.clone(), cx);
                }))
                .child(label)
        };
        scope_row = scope_row.child(scope_button(
            "usage-scope-all".to_string(),
            i18n::t("全部合计").to_string(),
            UsageScope::All,
            matches!(scope, UsageScope::All),
        ));
        for bot in &self.bots {
            let active = matches!(scope, UsageScope::Bot(id) if id == &bot.id);
            scope_row = scope_row.child(scope_button(
                format!("usage-scope-{}", bot.id),
                bot.name.clone(),
                UsageScope::Bot(bot.id.clone()),
                active,
            ));
        }

        let mut grid = div().flex().flex_col().gap(px(6.0));
        for line in cells.chunks(7) {
            let mut row = div().flex().gap(px(6.0));
            for cell in line {
                let date = cell.date.clone();
                let is_selected = selected.is_some_and(|item| item.date == cell.date);
                let day_num = cell.date.rsplit('-').next().unwrap_or("");
                let ink = match cell.level {
                    0 => pal().muted,
                    4 => 0xFFFFFF,
                    _ => 0x141A17,
                };
                row = row.child(
                    div()
                        .id(format!("usage-day-{}", cell.date))
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(28.0))
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(if is_selected {
                            pal().accent
                        } else {
                            pal().line
                        }))
                        .bg(rgb(usage_level_color(cell.level)))
                        .text_size(px(9.0))
                        .font_weight(if is_selected {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(rgb(ink))
                        .cursor_pointer()
                        .hover(|style| style.border_color(rgb(pal().accent)))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.select_usage_day(date.clone(), cx);
                        }))
                        .child(day_num.to_string()),
                );
            }
            grid = grid.child(row);
        }

        let mut legend = div().flex().items_center().gap(px(4.0));
        for level in 0..=4 {
            legend = legend.child(
                div()
                    .size(px(10.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(pal().line))
                    .bg(rgb(usage_level_color(level))),
            );
        }
        legend = legend.child(
            div()
                .ml(px(4.0))
                .text_size(px(10.0))
                .text_color(rgb(pal().faint))
                .child(i18n::t("少 → 多")),
        );

        let mut detail = div().flex().flex_col().gap(px(4.0));
        match selected {
            Some(cell) if cell.total > 0 => {
                let mut head = div().flex().items_center().gap(px(6.0)).child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(pal().ink))
                        .child(trf!(
                            "{} · {} tokens",
                            cell.date,
                            format_token_count(cell.total)
                        )),
                );
                if cell.estimated {
                    head = head.child(
                        div()
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded_lg()
                            .bg(rgb(pal().soft))
                            .text_size(px(9.5))
                            .text_color(rgb(pal().muted))
                            .child(i18n::t("估算")),
                    );
                }
                detail = detail.child(head);
                for (name, provider, tokens) in &cell.bots {
                    detail = detail.child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgb(pal().muted))
                            .child(trf!(
                                "{} · {} · {} tokens",
                                name,
                                provider,
                                format_token_count(*tokens)
                            )),
                    );
                }
                if cell.internal_total > 0 {
                    detail = detail.child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgb(pal().accent))
                            .child(trf!(
                                "其中内部任务 {} tokens",
                                format_token_count(cell.internal_total)
                            )),
                    );
                }
                if self.global.input_price_per_million > 0.0
                    || self.global.output_price_per_million > 0.0
                {
                    let day_cost = self
                        .usage
                        .days
                        .get(&cell.date)
                        .map(|day| {
                            let input = day.bots.values().fold(0u64, |sum, entry| {
                                sum.saturating_add(entry.input_with_internal())
                            });
                            let output = day.bots.values().fold(0u64, |sum, entry| {
                                sum.saturating_add(entry.output_with_internal())
                            });
                            (input as f64 * self.global.input_price_per_million
                                + output as f64 * self.global.output_price_per_million)
                                / 1_000_000.0
                        })
                        .unwrap_or(0.0);
                    detail = detail.child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgb(pal().muted))
                            .child(trf!("估算费用 {}", format!("¥{day_cost:.2}"))),
                    );
                }
            }
            Some(cell) => {
                detail = detail.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(pal().muted))
                        .child(trf!("{} · 当日无消耗", cell.date)),
                );
            }
            None => {
                detail = detail.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(pal().muted))
                        .child(i18n::t("暂无数据")),
                );
            }
        }

        let card = div()
            .id("usage-popover")
            .flex()
            .flex_col()
            .gap(px(12.0))
            .w(px(460.0))
            .max_h(px(620.0))
            .overflow_y_scroll()
            .p(px(20.0))
            .rounded_2xl()
            .border_1()
            .border_color(rgb(pal().line))
            .bg(rgb(pal().paper))
            .shadow(soft_shadow(0.28, 24.0, 6.0))
            .on_click(cx.listener(|_: &mut Self, _: &ClickEvent, _window, cx| {
                cx.stop_propagation();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(i18n::t("CLI Token 消耗")),
                    )
                    .child(
                        btn_ghost(div().id("usage-close").child("×"))
                            .on_click(cx.listener(Self::close_usage_popover)),
                    ),
            )
            .child(scope_row)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(11.0))
                    .text_color(rgb(pal().muted))
                    .child(trf!(
                        "近 {} 天共 {} tokens",
                        usage::POPUP_DAYS,
                        format_token_count(total)
                    ))
                    .child(legend),
            )
            .child(grid)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .p(px(10.0))
                    .rounded_xl()
                    .border_1()
                    .border_color(rgb(pal().line_soft))
                    .bg(rgb(pal().surface))
                    .child(detail),
            )
            .child(
                div()
                    .text_size(px(10.0))
                    .line_height(px(14.0))
                    .text_color(rgb(pal().faint))
                    .child(i18n::t(
                        "优先记录 CLI 报告的真实用量，缺失时按文本长度估算；数据保存在 usage.json。",
                    )),
            );

        Some(
            div()
                .id("usage-popover-overlay")
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x0F172A66))
                .on_click(cx.listener(Self::close_usage_popover))
                .child(card),
        )
    }

    /// 打开多行提示词编辑弹窗。
    /// Opens the multi-line prompt editor overlay.
    fn open_multiline_editor(
        &mut self,
        target: MultilineTarget,
        initial: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.user_action("打开多行提示词编辑");
        self.search_open = false;
        self.usage_popover = None;
        let editor = cx.new(|cx| multiline::MultiLineEditor::new(cx, initial));
        let handle = editor.read(cx).focus_handle();
        self.multiline_editor = Some(editor);
        self.multiline_target = Some(target);
        defer_focus(handle, window, cx);
        cx.notify();
    }

    /// 关闭多行提示词编辑弹窗。
    /// Closes the multi-line prompt editor overlay.
    fn close_multiline_editor(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.multiline_editor = None;
        self.multiline_target = None;
        let handle = self.prompt_input.read(cx).focus_handle();
        defer_focus(handle, window, cx);
        cx.notify();
    }

    /// 把多行编辑结果写回目标字段（仍需点击所在页面的「保存」生效）。
    /// Writes the multi-line editor result back to the target field.
    fn commit_multiline_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.multiline_editor.clone() else {
            return;
        };
        let text = editor.read(cx).text();
        match self.multiline_target {
            Some(MultilineTarget::BotSystemPrompt) => {
                self.draft.system_prompt = text.clone();
                self.fields
                    .system_prompt
                    .update(cx, |input, cx| input.set_text(&text, window, cx));
            }
            Some(MultilineTarget::GlobalMergeLossless) => {
                self.global_fields
                    .merge_lossless_prompt
                    .update(cx, |input, cx| input.set_text(&text, window, cx));
            }
            Some(MultilineTarget::GlobalMergeCompact) => {
                self.global_fields
                    .merge_compact_prompt
                    .update(cx, |input, cx| input.set_text(&text, window, cx));
            }
            Some(MultilineTarget::SchedulePrompt) => {
                self.schedule_prompt_input
                    .update(cx, |input, cx| input.set_text(&text, window, cx));
            }
            None => {}
        }
        self.multiline_editor = None;
        self.multiline_target = None;
        self.composer_notice =
            Some(i18n::t("已填入多行文本，点击所在页面的「保存」后生效。").to_string());
        cx.notify();
    }

    /// 带「多行编辑」入口的表单字段块。
    /// Renders a form field with a multi-line editor trigger.
    fn field_block_multiline(
        &self,
        label: &'static str,
        input: Entity<TextInput>,
        hint: impl Into<SharedString>,
        target: MultilineTarget,
        button_id: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        let hint: SharedString = hint.into();
        let input_for_click = input.clone();
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .w_full()
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .child(label),
            )
            .child(
                btn_subtle(div().id(button_id).child(i18n::t("多行编辑"))).on_click(cx.listener(
                    move |this, _: &ClickEvent, window, cx| {
                        let initial = input_for_click.read(cx).text().to_string();
                        this.open_multiline_editor(target, &initial, window, cx);
                    },
                )),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .w_full()
            .min_w_0()
            .child(header)
            .child(input)
            .when(!hint.is_empty(), |element| {
                element.child(
                    div()
                        .text_size(px(11.5))
                        .line_height(px(17.0))
                        .text_color(rgb(pal().muted))
                        .child(hint),
                )
            })
    }

    /// 渲染多行提示词编辑浮层。
    /// Renders the multi-line prompt editor overlay.
    fn render_multiline_overlay(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let editor = self.multiline_editor.clone()?;
        let card = div()
            .id("multiline-overlay-card")
            .flex()
            .flex_col()
            .gap(px(12.0))
            .w(px(640.0))
            .p(px(20.0))
            .rounded_2xl()
            .border_1()
            .border_color(rgb(pal().line))
            .bg(rgb(pal().paper))
            .shadow(soft_shadow(0.28, 24.0, 6.0))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter" && event.keystroke.modifiers.platform {
                    this.commit_multiline_editor(window, cx);
                }
            }))
            .on_click(cx.listener(|_: &mut Self, _: &ClickEvent, _window, cx| {
                cx.stop_propagation();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(i18n::t("多行编辑")),
                    )
                    .child(
                        btn_ghost(div().id("multiline-close").child("×"))
                            .on_click(cx.listener(Self::close_multiline_editor)),
                    ),
            )
            .child(hint_para(i18n::t(
                "Enter 换行，Cmd+Enter 或点「完成」写入表单；粘贴多行文本可直接保留换行。",
            )))
            .child(editor)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        btn_subtle(div().id("multiline-cancel").child(i18n::t("取消")))
                            .on_click(cx.listener(Self::close_multiline_editor)),
                    )
                    .child(
                        btn_primary(div().id("multiline-commit").child(i18n::t("完成"))).on_click(
                            cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.commit_multiline_editor(window, cx)
                            }),
                        ),
                    ),
            );
        Some(
            div()
                .id("multiline-overlay")
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x0F172A66))
                .on_click(cx.listener(Self::close_multiline_editor))
                .child(card),
        )
    }

    /// 渲染群聊管理弹窗：绑定机器人列表与思维沉淀读取规则。
    /// Renders the group management modal (bound bots and memory read rules).
    fn render_group_manage_modal(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if !self.group_manage_open {
            return None;
        }
        let view = self.group_chat_view.as_ref()?;
        let group = self
            .groups
            .iter()
            .find(|group| group.id == view.group_id)?
            .clone();
        let group_id = group.id.clone();
        let group_name = group.name.clone();
        let members: Vec<usize> = self
            .bots
            .iter()
            .enumerate()
            .filter(|(_, bot)| bot.group_id == group_id)
            .map(|(index, _)| index)
            .collect();
        let member_count = members.len();
        let mut rows = div().flex().flex_col().gap(px(6.0)).w_full();
        if members.is_empty() {
            rows = rows.child(
                div()
                    .text_size(px(11.0))
                    .text_color(rgb(pal().faint))
                    .child(i18n::t("群聊暂未绑定机器人")),
            );
        } else {
            for index in members {
                let bot = &self.bots[index];
                let bot_id = bot.id.clone();
                let remove_id = bot_id.clone();
                let busy = self.bot_busy(index);
                let state_label = if busy {
                    i18n::t("执行中")
                } else {
                    i18n::t("就绪")
                };
                let read = self.memory_reads.state(&group_id, &bot_id);
                let (rounds, last) = read
                    .map(|state| (state.rounds, state.last_read_at))
                    .unwrap_or((0, 0));
                let last_label = if last == 0 {
                    i18n::t("尚未读取").to_string()
                } else {
                    trf!("上次读取 {}", config::format_local_time(last))
                };
                rows = rows.child(
                    div()
                        .id(format!("group-manage-bot-{bot_id}"))
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .w_full()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(pal().line_soft))
                        .bg(rgb(pal().surface))
                        .child(bot_avatar_tile(bot, 28.0, 12.0))
                        .child(
                            div()
                                .flex()
                                .flex_1()
                                .min_w(px(0.0))
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(pal().ink))
                                                .truncate()
                                                .child(bot.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.0))
                                                .text_color(rgb(pal().muted))
                                                .child(format!(
                                                    "{} · {}",
                                                    bot.provider.label(),
                                                    state_label
                                                )),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .text_size(px(10.0))
                                        .text_color(rgb(pal().muted))
                                        .child(trf!(
                                            "本群累计 {} / {} 轮",
                                            rounds,
                                            group.memory_rounds
                                        ))
                                        .child(last_label),
                                ),
                        )
                        .child(
                            btn_subtle(
                                div()
                                    .id(format!("group-manage-bot-settings-{bot_id}"))
                                    .child(i18n::t("设置")),
                            )
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, window, cx| {
                                    this.manage_open_bot_settings(index, window, cx);
                                },
                            )),
                        )
                        .child(
                            btn_subtle(
                                div()
                                    .id(format!("group-manage-bot-remove-{bot_id}"))
                                    .child(i18n::t("移出群聊")),
                            )
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, window, cx| {
                                    this.unbind_bot_from_group(remove_id.clone(), window, cx);
                                },
                            )),
                        ),
                );
            }
        }
        let add_group_id = group_id.clone();
        let card = div()
            .id("group-manage-card")
            .flex()
            .flex_col()
            .gap(px(12.0))
            .w(px(600.0))
            .max_h(px(720.0))
            .overflow_y_scroll()
            .p(px(20.0))
            .rounded_2xl()
            .border_1()
            .border_color(rgb(pal().line))
            .bg(rgb(pal().paper))
            .shadow(soft_shadow(0.28, 24.0, 6.0))
            .on_click(cx.listener(|_: &mut Self, _: &ClickEvent, _window, cx| {
                cx.stop_propagation();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(trf!("群聊管理 · {}", group_name)),
                    )
                    .child(
                        btn_ghost(div().id("group-manage-close").child("×"))
                            .on_click(cx.listener(Self::close_group_manage)),
                    ),
            )
            .child(hint_para(i18n::t(
                "群聊机器人已移入聊天内展示；这里可查看绑定了哪些机器人，并调整思维沉淀读取周期。",
            )))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(pal().ink))
                            .child(trf!("绑定机器人（{}）", member_count)),
                    )
                    .child(rows)
                    .child(
                        btn_subtle(
                            div()
                                .id("group-manage-add-bot")
                                .child(i18n::t("＋ 新建并绑定机器人")),
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.group_manage_open = false;
                            this.open_create_for_group(&add_group_id, window, cx);
                        })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(pal().ink))
                            .child(i18n::t("思维沉淀读取规则")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_1()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(rgb(pal().muted))
                                            .child(i18n::t("轮次（默认 15）")),
                                    )
                                    .child(self.group_memory_rounds_input.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_1()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(rgb(pal().muted))
                                            .child(i18n::t("时间（秒，默认 3600 = 1 小时）")),
                                    )
                                    .child(self.group_memory_secs_input.clone()),
                            ),
                    )
                    .child(hint_para(i18n::t(
                        "群聊内每个机器人独立计数：累计满设定轮次，或距上次读取达到设定秒数时，在下次派发任务时读取一次 ~/.isme/memory/<群名>/<群名>.md；读取后该机器人本群计数归零并重新统计。",
                    )))
                    .child(
                        btn_primary(
                            div()
                                .id("group-manage-save")
                                .child(i18n::t("保存群聊设置")),
                        )
                        .on_click(cx.listener(Self::save_group_manage)),
                    ),
            )
            .when_some(self.group_manage_error.clone(), |this, err| {
                this.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(rgb(pal().danger))
                        .child(err),
                )
            })
            .when_some(self.group_manage_notice.clone(), |this, notice| {
                this.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(rgb(pal().accent))
                        .child(notice),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .child(
                        btn_subtle(div().id("group-manage-cancel").child(i18n::t("关闭")))
                            .on_click(cx.listener(Self::close_group_manage)),
                    ),
            );
        Some(
            div()
                .id("group-manage-overlay")
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x0F172A66))
                .on_click(cx.listener(Self::close_group_manage))
                .child(card),
        )
    }

    /// 渲染「我」身份设置弹窗（名称与 Webhook）。
    /// Renders the "Me" identity settings modal (name and webhook).
    fn render_me_role_modal(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if !self.me_role_settings_open {
            return None;
        }
        let role_name = self
            .group_chat_view
            .as_ref()
            .and_then(|view| config::me_role_for_group(&self.me_roles, &view.group_id))
            .map(|role| config::clean_me_role_name(&role.name))
            .unwrap_or_else(|| i18n::t(config::ME_ROLE_NAME).to_string());
        let enabled = self
            .group_chat_view
            .as_ref()
            .and_then(|view| config::me_role_for_group(&self.me_roles, &view.group_id))
            .is_some_and(|role| role.webhook_enabled);
        let inbound_enabled = self
            .group_chat_view
            .as_ref()
            .and_then(|view| config::me_role_for_group(&self.me_roles, &view.group_id))
            .is_some_and(|role| role.inbound_enabled);
        let inbound_url = self
            .group_chat_view
            .as_ref()
            .and_then(|view| config::me_role_for_group(&self.me_roles, &view.group_id))
            .map(|role| config::me_inbound_url(webhook::inbound_port(), role))
            .unwrap_or_default();
        let role_id = self
            .group_chat_view
            .as_ref()
            .and_then(|view| config::me_role_for_group(&self.me_roles, &view.group_id))
            .map(|role| role.id.clone())
            .unwrap_or_default();
        let pending = if role_id.is_empty() {
            Vec::new()
        } else {
            group_task::pending_for_role(&self.me_queues, &role_id)
        };
        let mut queue_rows = div().flex().flex_col().gap(px(4.0)).w_full();
        if pending.is_empty() {
            queue_rows = queue_rows.child(
                div()
                    .text_size(px(10.5))
                    .text_color(rgb(pal().faint))
                    .child(i18n::t("队列中暂无未执行的消息")),
            );
        } else {
            for item in pending.iter().take(group_task::ME_QUEUE_DISPLAY_LIMIT) {
                let item_id = item.id.clone();
                let armed = self.me_queue_delete_armed.as_deref() == Some(item.id.as_str());
                let preview =
                    group_task::short_summary(&item.message, group_task::ME_QUEUE_PREVIEW_CHARS);
                let state = if item.linked_group_task_id.is_empty() {
                    i18n::t("待派发")
                } else {
                    i18n::t("已派发待接单")
                };
                queue_rows = queue_rows.child(
                    div()
                        .id(format!("me-queue-item-{}", item.id))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .w_full()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(pal().line_soft))
                        .bg(rgb(pal().surface))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(pal().ink))
                                        .truncate()
                                        .child(preview),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .text_size(px(9.5))
                                        .text_color(rgb(pal().muted))
                                        .child(tasks::format_time(item.created_at))
                                        .child(state)
                                        .when(!item.target_bot_name.is_empty(), |this| {
                                            this.child(format!("@{}", item.target_bot_name))
                                        }),
                                ),
                        )
                        .child(
                            btn_subtle(div().id(format!("me-queue-delete-{}", item.id)).child(
                                if armed {
                                    i18n::t("确认删除")
                                } else {
                                    i18n::t("删除")
                                },
                            ))
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, _window, cx| {
                                    this.arm_delete_me_queue_item(item_id.clone(), cx);
                                },
                            )),
                        ),
                );
            }
            if pending.len() > group_task::ME_QUEUE_DISPLAY_LIMIT {
                queue_rows = queue_rows.child(
                    div()
                        .text_size(px(10.0))
                        .text_color(rgb(pal().faint))
                        .child(trf!(
                            "仅显示前 {} 条，共 {} 条未执行消息",
                            group_task::ME_QUEUE_DISPLAY_LIMIT,
                            pending.len()
                        )),
                );
            }
        }
        let card = div()
            .id("me-role-modal-card")
            .flex()
            .flex_col()
            .gap(px(12.0))
            .w(px(560.0))
            .max_h(px(700.0))
            .overflow_y_scroll()
            .p(px(20.0))
            .rounded_2xl()
            .border_1()
            .border_color(rgb(pal().line))
            .bg(rgb(pal().paper))
            .shadow(soft_shadow(0.28, 24.0, 6.0))
            .on_click(cx.listener(|_: &mut Self, _: &ClickEvent, _window, cx| {
                cx.stop_propagation();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(trf!("设置「{}」", role_name)),
                    )
                    .child(
                        btn_ghost(div().id("me-role-close").child("×"))
                            .on_click(cx.listener(Self::close_me_role_settings)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(pal().ink))
                            .child(i18n::t("名称")),
                    )
                    .child(self.me_name_input.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(pal().ink))
                            .child(i18n::t("Webhook 地址")),
                    )
                    .child(self.me_webhook_url_input.clone())
                    .child(
                        div()
                            .id("me-webhook-toggle")
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded_lg()
                            .border_1()
                            .border_color(rgb(if enabled {
                                pal().accent
                            } else {
                                pal().line
                            }))
                            .bg(rgb(if enabled {
                                pal().ok_soft
                            } else {
                                pal().surface
                            }))
                            .cursor_pointer()
                            .hover(|style| style.border_color(rgb(pal().accent)))
                            .on_click(cx.listener(Self::toggle_me_webhook))
                            .child(toggle_visual(enabled))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(if enabled {
                                        pal().accent
                                    } else {
                                        pal().muted
                                    }))
                                    .child(if enabled {
                                        i18n::t("支持 Webhook")
                                    } else {
                                        i18n::t("不支持 Webhook")
                                    }),
                            ),
                    )
                    .child(hint_para(i18n::t(
                        "开启后，推送给本「我」的消息会以 JSON POST 到该地址；命中停止关键字则不转发也不发送 webhook。",
                    ))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(pal().ink))
                            .child(i18n::t("接收 Webhook（入站）")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .px(px(10.0))
                                    .py(px(6.0))
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(rgb(pal().line))
                                    .bg(rgb(pal().code_bg))
                                    .truncate()
                                    .text_size(px(10.5))
                                    .text_color(rgb(pal().code_text))
                                    .child(inbound_url.clone()),
                            )
                            .child(
                                btn_subtle(div().id("me-inbound-copy").child(i18n::t("复制地址")))
                                    .on_click(cx.listener(Self::copy_me_inbound_url)),
                            )
                            .child(
                                btn_subtle(div().id("me-inbound-reset").child(i18n::t("重置令牌")))
                                    .on_click(cx.listener(Self::reset_me_inbound_token)),
                            ),
                    )
                    .child(
                        div()
                            .id("me-inbound-toggle")
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded_lg()
                            .border_1()
                            .border_color(rgb(if inbound_enabled {
                                pal().accent
                            } else {
                                pal().line
                            }))
                            .bg(rgb(if inbound_enabled {
                                pal().ok_soft
                            } else {
                                pal().surface
                            }))
                            .cursor_pointer()
                            .hover(|style| style.border_color(rgb(pal().accent)))
                            .on_click(cx.listener(Self::toggle_me_inbound_webhook))
                            .child(toggle_visual(inbound_enabled))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(if inbound_enabled {
                                        pal().accent
                                    } else {
                                        pal().muted
                                    }))
                                    .child(if inbound_enabled {
                                        i18n::t("允许接收 Webhook")
                                    } else {
                                        i18n::t("不允许接收 Webhook")
                                    }),
                            ),
                    )
                    .child(hint_para(i18n::t(
                        "开启后，外部系统向该本机地址 POST JSON（message/content/text，可选 from/title）或纯文本，即等同「我」发言写入群聊并触发空闲机器人接单；仅监听 127.0.0.1，须携带 token 查询参数或 X-IsMe-Token 请求头。",
                    ))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(pal().ink))
                            .child(trf!(
                                "执行队列（未执行 {} / {}）",
                                pending.len(),
                                group_task::ME_QUEUE_LIMIT
                            )),
                    )
                    .child(hint_para(i18n::t(
                        "「我」发出的每条消息都会进入独立队列，确保由机器人执行；未执行的数据可在下方查看并逐条删除。",
                    )))
                    .child(
                        div()
                            .id("me-queue-scroll")
                            .max_h(px(200.0))
                            .overflow_y_scroll()
                            .child(queue_rows),
                    ),
            )
            .when_some(self.composer_error.clone(), |this, err| {
                this.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(rgb(pal().danger))
                        .child(err),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        btn_subtle(div().id("me-role-cancel").child(i18n::t("取消")))
                            .on_click(cx.listener(Self::close_me_role_settings)),
                    )
                    .child(
                        btn_primary(
                            div()
                                .id("me-role-save")
                                .child(i18n::t("保存设置")),
                        )
                        .on_click(cx.listener(Self::save_me_role_settings)),
                    ),
            );
        Some(
            div()
                .id("me-role-overlay")
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x0F172A66))
                .on_click(cx.listener(Self::close_me_role_settings))
                .child(card),
        )
    }

    /// 渲染全局搜索浮层。
    /// Renders the global search overlay.
    fn render_search_popover(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if !self.search_open {
            return None;
        }
        let mut list = div().flex().flex_col().gap(px(4.0)).w_full();
        if self.search_hits.is_empty() {
            list = list.child(
                div()
                    .px(px(10.0))
                    .py(px(8.0))
                    .text_size(px(12.0))
                    .text_color(rgb(pal().faint))
                    .child(i18n::t(
                        "输入关键词以搜索对话、群聊、凝练精华、任务与全局设置。",
                    )),
            );
        }
        for (index, hit) in self.search_hits.iter().enumerate() {
            let target = hit.target.clone();
            list = list.child(
                div()
                    .id(format!("search-hit-{index}"))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .w_full()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded_lg()
                    .bg(rgb(pal().soft))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(pal().accent_soft)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.apply_search_hit(&target, window, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(pal().accent))
                                    .child(hit.section.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(pal().ink))
                                    .child(hit.title.clone()),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgb(pal().muted))
                            .child(hit.detail.clone()),
                    ),
            );
        }
        let card = div()
            .id("search-popover")
            .flex()
            .flex_col()
            .gap(px(10.0))
            .w(px(520.0))
            .max_h(px(560.0))
            .p(px(18.0))
            .rounded_2xl()
            .border_1()
            .border_color(rgb(pal().line))
            .bg(rgb(pal().paper))
            .shadow(soft_shadow(0.28, 24.0, 6.0))
            .on_click(cx.listener(|_: &mut Self, _: &ClickEvent, _window, cx| {
                cx.stop_propagation();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(i18n::t("全局搜索")),
                    )
                    .child(
                        btn_ghost(div().id("search-close").child("×"))
                            .on_click(cx.listener(Self::close_search_popover)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .w_full()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(pal().accent))
                    .bg(rgb(pal().surface))
                    .child(self.search_input.clone()),
            )
            .child(
                div()
                    .id("search-results-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .child(list),
            );
        Some(
            div()
                .id("search-popover-overlay")
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x0F172A66))
                .on_click(cx.listener(Self::close_search_popover))
                .child(card),
        )
    }

    // ---------- Skills view ----------

    /// 渲染 Skill 管理页。
    /// Renders the skill manager page.
    fn render_skills(&self, cx: &mut Context<Self>) -> Div {
        let enabled_count = self.skills.iter().filter(|skill| skill.enabled).count();
        let mut body = div().flex().flex_col().gap(px(12.0)).w_full();
        if self.skills.is_empty() {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.0))
                    .w_full()
                    .p(px(28.0))
                    .rounded_xl()
                    .border_1()
                    .border_color(rgb(pal().line))
                    .bg(rgb(pal().surface))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(i18n::t("还没有 Skill")),
                    )
                    .child(
                        div()
                            .max_w(px(580.0))
                            .text_center()
                            .text_size(px(12.0))
                            .line_height(px(19.0))
                            .text_color(rgb(pal().muted))
                            .child(
                                i18n::t("在聊天页点击“Skill 凝练”后，可以选择“生成 Skill 并清空”（先以只读方式调用当前机器人绑定的 CLI，只提炼与最开始请求相关的精简要点；CLI 不可用、失败或输出无法解析时自动改用本地规则精炼），也可以选择“不生成，直接清空”。此外，点击右上角“导入凝练精华”可选择外部 `*.md` 凝练精华文件导入（支持 YAML frontmatter 的 name / description，缺省时取文件名与首个标题）。所有 Skill 会保存到本机 skills.json，并同步写入 ~/.isme/skill 下的 SKILL.md。"),
                            ),
                    )
                    .child(
                        div()
                            .max_w(px(580.0))
                            .text_center()
                            .text_size(px(11.5))
                            .line_height(px(18.0))
                            .text_color(rgb(pal().faint))
                            .child(
                                i18n::t("新建的 Skill 默认不启用；在这里开启后，可在机器人设置中绑定给具体机器人，也可在对话框的「对话 Skill」中临时选择是否用于当前对话。"),
                            ),
                    ),
            );
        }

        for (index, skill) in self.skills.iter().enumerate() {
            let armed = self.skill_delete_armed.as_deref() == Some(skill.id.as_str());
            let toggle_arg = skill.id.clone();
            let copy_arg = skill.id.clone();
            let delete_arg = skill.id.clone();
            let first = skill
                .name
                .trim()
                .chars()
                .next()
                .map(|ch| ch.to_string())
                .unwrap_or_else(|| "S".to_string());
            let origin = match skill.refined_by.as_str() {
                "cli" => i18n::t("CLI 精炼"),
                "import" => i18n::t("外部导入"),
                _ => i18n::t("本地精炼"),
            };
            let meta = if skill.refined_by == "import" {
                trf!(
                    "来源：{} · {} · {}",
                    skill.source_bot,
                    origin,
                    skills::format_date(skill.created_at)
                )
            } else {
                trf!(
                    "来源：{} · {} · {} 条消息 · {} · {}",
                    skill.source_bot,
                    skill.provider.label(),
                    skill.message_count,
                    origin,
                    skills::format_date(skill.created_at)
                )
            };
            let card = div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .w_full()
                .p(px(18.0))
                .rounded_2xl()
                .border_1()
                .border_color(rgb(if skill.enabled {
                    pal().ok_line
                } else {
                    pal().line_soft
                }))
                .bg(rgb(pal().surface))
                .shadow(soft_shadow(0.05, 20.0, 6.0))
                .overflow_hidden()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .w_full()
                        .child(avatar_tile(&first, index % AVATAR_COLORS.len(), 34.0, 13.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(pal().ink))
                                        .truncate()
                                        .child(skill.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(rgb(pal().muted))
                                        .truncate()
                                        .child(meta),
                                ),
                        )
                        .child(
                            div()
                                .id(format!("toggle-skill-{}", skill.id))
                                .flex()
                                .items_center()
                                .gap(px(7.0))
                                .flex_shrink_0()
                                .px(px(9.0))
                                .py(px(5.0))
                                .rounded_lg()
                                .border_1()
                                .border_color(rgb(if skill.enabled {
                                    pal().ok_line
                                } else {
                                    pal().line
                                }))
                                .bg(rgb(if skill.enabled {
                                    pal().ok_soft
                                } else {
                                    pal().paper
                                }))
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(if skill.enabled {
                                    pal().accent
                                } else {
                                    pal().muted
                                }))
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(pal().soft)))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    this.toggle_skill_enabled(&toggle_arg, cx)
                                }))
                                .child(toggle_visual(skill.enabled))
                                .child(if skill.enabled {
                                    i18n::t("已启用")
                                } else {
                                    i18n::t("未启用")
                                }),
                        )
                        .child(
                            btn_ghost(
                                div()
                                    .id(format!("copy-skill-{}", skill.id))
                                    .child(i18n::t("复制")),
                            )
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, _window, cx| {
                                    this.copy_skill_content(&copy_arg, cx)
                                },
                            )),
                        )
                        .child(
                            btn_ghost(div().id(format!("delete-skill-{}", skill.id)).child(
                                if armed {
                                    i18n::t("确认删除")
                                } else {
                                    i18n::t("删除")
                                },
                            ))
                            .text_color(rgb(pal().danger))
                            .border_color(rgb(if armed { pal().danger } else { pal().line }))
                            .bg(rgb(if armed {
                                pal().danger_soft
                            } else {
                                pal().surface
                            }))
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, _window, cx| {
                                    this.request_delete_skill(&delete_arg, cx)
                                },
                            )),
                        ),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .text_color(rgb(pal().ink))
                        .child(skill.description.clone()),
                )
                .child(
                    div()
                        .w_full()
                        .p(px(12.0))
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(pal().line_soft))
                        .bg(rgb(pal().paper))
                        .text_size(px(12.0))
                        .line_height(px(18.5))
                        .text_color(rgb(pal().ink))
                        .child(skill.content.clone()),
                );
            body = body.child(card);
        }

        let scroll = div()
            .id("skills-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.skills_scroll)
            .child(
                div().w_full().flex().justify_center().child(
                    div()
                        .w_full()
                        .max_w(px(860.0))
                        .px(px(24.0))
                        .py(px(20.0))
                        .child(body),
                ),
            );

        let status_color = if self.skills_error {
            pal().danger
        } else if self.skills_status.is_empty() {
            pal().muted
        } else {
            pal().accent
        };
        let status_text = if self.skills_status.is_empty() {
            i18n::t("启用的 Skill 会出现在对话框的「对话 Skill」中，可按需勾选用于当前对话；启用、停用、删除与导入会立即写入 skills.json 并同步到 ~/.isme/skill。")
                .to_string()
        } else {
            self.skills_status.clone()
        };
        let skills_path = config::config_dir()
            .map(|dir| config::shorten_home(&dir.join("skills.json")))
            .unwrap_or_else(|_| i18n::t("无法定位配置目录").to_string());
        let cache_path = skills::skill_cache_dir()
            .map(|dir| config::shorten_home(&dir))
            .unwrap_or_else(|_| "~/.isme/skill".to_string());
        let mut left = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(16.0))
                    .text_color(rgb(status_color))
                    .child(status_text),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(rgb(pal().faint))
                    .truncate()
                    .child(trf!("配置文件：{} · 缓存目录：{}", skills_path, cache_path)),
            );
        if let Some(warning) = &self.config_warning {
            left = left.child(
                div()
                    .text_size(px(10.5))
                    .line_height(px(15.0))
                    .text_color(rgb(pal().danger))
                    .child(warning.clone()),
            );
        }
        let footer = div()
            .border_t_1()
            .border_color(rgb(pal().line_soft))
            .bg(rgb(pal().paper))
            .py(px(12.0))
            .child(
                div().w_full().flex().justify_center().child(
                    div()
                        .w_full()
                        .max_w(px(860.0))
                        .px(px(24.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(16.0))
                        .child(left)
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(pal().muted))
                                .child(trf!("已启用 {} / 共 {}", enabled_count, self.skills.len())),
                        ),
                ),
            );

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(rgb(pal().paper))
            .child(scroll)
            .child(footer)
    }

    // ---------- Settings view ----------

    /// 渲染机器人设置页。
    /// Renders the bot settings page.
    fn render_settings(&self, cx: &mut Context<Self>) -> Div {
        let provider = self.draft.provider;
        let preview_avatar = self.avatar_preview(cx);
        let remote_host = self.fields.ssh_host.read(cx).text().trim().to_string();
        let is_remote = !remote_host.is_empty();
        let default_project_dir = if self.global.default_cwd.trim().is_empty() {
            config::default_cwd()
        } else {
            self.global.default_cwd.trim().to_string()
        };

        let back = btn_ghost(div().id("close-settings").child(i18n::t("← 返回对话")))
            .on_click(cx.listener(Self::close_settings));
        let header = div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .px(px(24.0))
            .py(px(12.0))
            .border_b_1()
            .border_color(rgb(pal().line_soft))
            .bg(rgb(pal().paper))
            .child(back)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if self.settings_boss {
                                i18n::t("展示自我 · 模块机器人配置")
                            } else {
                                i18n::t("机器人设置")
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(pal().muted))
                            .truncate()
                            .child(format!("{} · {}", provider.label(), provider.usage_line())),
                    ),
            );

        let mut body = div().flex().flex_col().gap(px(14.0)).w_full();
        if self.settings_boss {
            let mut chips = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .w_full();
            for (index, &provider) in Provider::ALL.iter().enumerate() {
                let active = self.draft.provider == provider;
                let chip = div()
                    .id(format!("boss-settings-provider-{index}"))
                    .px(px(8.0))
                    .py(px(3.0))
                    .rounded_lg()
                    .border_1()
                    .text_size(px(11.0))
                    .line_height(px(15.0))
                    .cursor_pointer()
                    .child(provider.label().to_string())
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.select_settings_boss_provider(provider, window, cx)
                    }));
                let chip = if active {
                    chip.bg(rgb(pal().ok_soft))
                        .border_color(rgb(pal().ok_line))
                        .text_color(rgb(pal().accent))
                } else {
                    chip.bg(rgb(pal().surface))
                        .border_color(rgb(pal().line))
                        .text_color(rgb(pal().muted))
                        .hover(|style| {
                            style
                                .border_color(rgb(pal().faint))
                                .text_color(rgb(pal().ink))
                        })
                };
                chips = chips.child(chip);
            }
            body = body.child(
                section_card(
                    i18n::t("模块机器人 CLI"),
                    i18n::t("与聊天页机器人配置完全一致，仅保存在独立的 boss.json，只在本模块使用，不出现在聊天页、群聊、通知或其它应用中。"),
                )
                .child(chips),
            );
        }

        // ---- Group membership ----
        if !self.settings_boss {
            let current = self.draft.group_id.as_str();
            let mut group_chips = div().flex().flex_wrap().items_center().gap(px(6.0));
            let none_active = current.is_empty();
            group_chips = group_chips.child(
                div()
                    .id("settings-group-none")
                    .flex()
                    .items_center()
                    .px(px(9.0))
                    .py(px(4.0))
                    .rounded_full()
                    .cursor_pointer()
                    .border_1()
                    .border_color(rgb(if none_active {
                        pal().accent
                    } else {
                        pal().line
                    }))
                    .bg(rgb(if none_active {
                        pal().brand_bg
                    } else {
                        pal().paper
                    }))
                    .text_size(px(11.0))
                    .text_color(rgb(if none_active {
                        pal().accent
                    } else {
                        pal().muted
                    }))
                    .hover(|style| style.border_color(rgb(pal().accent)))
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.choose_settings_group("", cx)
                    }))
                    .child(i18n::t("不加入群聊")),
            );
            for group in &self.groups {
                let group_id = group.id.clone();
                let active = current == group_id;
                group_chips = group_chips.child(
                    div()
                        .id(format!("settings-group-{group_id}"))
                        .flex()
                        .items_center()
                        .px(px(9.0))
                        .py(px(4.0))
                        .rounded_full()
                        .cursor_pointer()
                        .border_1()
                        .border_color(rgb(if active { pal().accent } else { pal().line }))
                        .bg(rgb(if active { pal().brand_bg } else { pal().paper }))
                        .text_size(px(11.0))
                        .text_color(rgb(if active { pal().accent } else { pal().muted }))
                        .hover(|style| style.border_color(rgb(pal().accent)))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.choose_settings_group(&group_id, cx)
                        }))
                        .child(group.name.clone()),
                );
            }
            body = body.child(
                section_card(
                    i18n::t("所属群聊"),
                    i18n::t("可把现有机器人调整到任意群聊，或移回「不加入群聊」；保存后生效。"),
                )
                .child(group_chips),
            );
        }

        // ---- Identity ----
        let text_avatar = self.draft.avatar_style.is_empty();
        let mut identity = section_card(
            i18n::t("身份"),
            i18n::t("名称和头像仅用于本机界面展示，不会传给 CLI；头像可选文字，或苦兮兮打工牛马卡通头像。"),
        )
        .child(
            div()
                .flex()
                .items_end()
                .gap(px(12.0))
                .child(div().flex_1().min_w_0().child(field_block(
                    i18n::t("名称"),
                    self.fields.name.clone(),
                    "",
                )))
                .when(text_avatar, |row| {
                    row.child(div().w(px(160.0)).child(field_block(
                        i18n::t("头像（1–2 个字符）"),
                        self.fields.avatar.clone(),
                        "",
                    )))
                })
                .when(!text_avatar, |row| {
                    let name = CARTOON_AVATARS
                        .iter()
                        .find(|(key, _)| *key == self.draft.avatar_style.as_str())
                        .map(|(_, name)| *name)
                        .unwrap_or(i18n::t("卡通"));
                    row.child(
                        div()
                            .w(px(160.0))
                            .h(px(36.0))
                            .flex()
                            .items_center()
                            .px(px(12.0))
                            .rounded_lg()
                            .bg(rgb(pal().accent_soft))
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(pal().accent))
                            .child(trf!("{}卡通头像", name)),
                    )
                }),
        );
        {
            let mut swatches = div().flex().items_center().gap(px(8.0));
            for (index, color) in AVATAR_COLORS.iter().enumerate() {
                let selected = self.draft.avatar_color == index;
                let mut swatch = div()
                    .id(format!("avatar-color-{index}"))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(22.0))
                    .rounded_full()
                    .bg(rgb(*color))
                    .cursor_pointer()
                    .border_2()
                    .border_color(if selected {
                        rgb(pal().ink)
                    } else {
                        rgb(pal().line)
                    })
                    .hover(move |style| style.border_color(rgb(pal().ink_hover)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.choose_avatar_color(index, cx)
                    }));
                if selected {
                    swatch = swatch.child(div().size(px(6.0)).rounded_full().bg(rgb(0xFFFFFF)));
                }
                swatches = swatches.child(swatch);
            }
            let mut style_options = div().flex().items_center().gap(px(8.0));
            let text_option =
                div()
                    .id("avatar-style-text")
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .h(px(34.0))
                    .pl(px(6.0))
                    .pr(px(12.0))
                    .rounded_xl()
                    .border_1()
                    .border_color(if text_avatar {
                        rgb(pal().accent)
                    } else {
                        rgb(pal().line)
                    })
                    .bg(if text_avatar {
                        rgb(pal().accent_soft)
                    } else {
                        rgb(pal().surface)
                    })
                    .cursor_pointer()
                    .hover(|style| style.border_color(rgb(pal().accent)))
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.choose_avatar_style("", cx)
                    }))
                    .child(avatar_tile(
                        &preview_avatar,
                        self.draft.avatar_color,
                        22.0,
                        10.0,
                    ))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(if text_avatar {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if text_avatar {
                                rgb(pal().accent)
                            } else {
                                rgb(pal().muted)
                            })
                            .child(i18n::t("文字")),
                    );
            style_options = style_options.child(text_option);
            for (key, name) in CARTOON_AVATARS {
                let selected = self.draft.avatar_style == key;
                let style_key = key.to_string();
                let mut option = div()
                    .id(format!("avatar-style-{key}"))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .h(px(34.0))
                    .pl(px(4.0))
                    .pr(px(12.0))
                    .rounded_xl()
                    .border_1()
                    .border_color(if selected {
                        rgb(pal().accent)
                    } else {
                        rgb(pal().line)
                    })
                    .bg(if selected {
                        rgb(pal().accent_soft)
                    } else {
                        rgb(pal().surface)
                    })
                    .cursor_pointer()
                    .hover(|style| style.border_color(rgb(pal().accent)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.choose_avatar_style(&style_key, cx)
                    }));
                if let Some((image, bg)) = cartoon_avatar_image(key) {
                    option = option.child(cartoon_avatar_tile(image, bg, 26.0));
                }
                option = option.child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(if selected {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if selected {
                            rgb(pal().accent)
                        } else {
                            rgb(pal().muted)
                        })
                        .child(name),
                );
                style_options = style_options.child(option);
            }
            let detail = if text_avatar {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(pal().muted))
                            .child(i18n::t("头像配色")),
                    )
                    .child(swatches)
            } else {
                div()
                    .flex()
                    .items_center()
                    .text_size(px(11.5))
                    .text_color(rgb(pal().muted))
                    .child(i18n::t(
                        "苦兮兮打工牛马：黑眼圈、挂汗珠、撇嘴，一整个忙到生无可恋。",
                    ))
            };
            identity = identity.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(bot_avatar_tile(&self.draft, 48.0, 18.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(rgb(pal().muted))
                                            .child(i18n::t("头像样式")),
                                    )
                                    .child(style_options),
                            )
                            .child(detail),
                    ),
            );
        }

        body = body.child(identity);

        // ---- SSH remote execution ----
        body = body.child(
            section_card(
                i18n::t("SSH 远程执行"),
                i18n::t("填写远程主机后，CLI 会通过系统 ssh 在远程主机上运行；留空则在本机运行。"),
            )
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(12.0))
                    .child(
                        div().flex_1().min_w_0().child(field_block(
                            i18n::t("远程主机（SSH）"),
                            self.fields.ssh_host.clone(),
                            i18n::t("user@host，或 ~/.ssh/config 中定义的别名；留空表示本机运行。"),
                        )),
                    )
                    .child(div().w(px(150.0)).child(field_block(
                        i18n::t("SSH 端口（可选）"),
                        self.fields.ssh_port.clone(),
                        i18n::t("留空默认 22。"),
                    ))),
            )
            .child(
                div()
                    .flex()
                    .gap(px(12.0))
                    .child(div().flex_1().min_w_0().child(field_block(
                        i18n::t("私钥文件（可选）"),
                        self.fields.ssh_key.clone(),
                        i18n::t("传给 ssh -i，支持 ~/ 开头；留空使用 ssh-agent 或 ~/.ssh/config。"),
                    )))
                    .child(div().flex_1().min_w_0().child(field_block(
                        i18n::t("SSH 额外参数（可选）"),
                        self.fields.ssh_extra_args.clone(),
                        i18n::t("按空格切分后追加到 ssh，例如：-J jump-host -4。"),
                    ))),
            )
            .child(hint_para(
                i18n::t("远程模式下，命令、工作目录与环境变量都在远程主机上生效，本机无需安装该 CLI。请提前配置免密登录（密钥或 ssh-agent）；ssh 以非交互批处理方式连接，首次连接会自动记录主机指纹，连接超时 15 秒、每 30 秒发送保活。也可以在远程主机的 shell 配置里预先导出所需环境变量。"),
            )),
        );

        // ---- Runtime environment ----
        body = body.child(
            section_card(
                i18n::t("运行环境"),
                if is_remote {
                    i18n::t("CLI 通过 SSH 在远程主机上运行；以下命令、工作目录与环境变量均作用于远程主机。")
                } else {
                    i18n::t("CLI 在本机以非交互子进程运行，输出只在本机显示。")
                },
            )
            .child(field_block(
                i18n::t("命令或路径"),
                self.fields.command.clone(),
                if is_remote {
                    i18n::t("远程主机上的命令名或绝对路径（留空使用默认命令）；由远程 shell 解析。")
                } else {
                    i18n::t("留空自动使用默认命令；可填可执行文件的绝对路径或 PATH 中的命令名。")
                },
            ))
            .child(field_block(
                i18n::t("工作目录"),
                self.fields.cwd.clone(),
                if is_remote {
                    i18n::t("远程主机上的工作目录，支持 ~/ 开头；任务会在该目录下执行（远程机器人需填写）。")
                        .to_string()
                } else {
                    trf!("CLI 的工作目录，支持 ~/ 开头；留空则跟随设置默认目录（当前：{}）。", default_project_dir)
                },
            ))
            .child(field_block(
                i18n::t("环境变量"),
                self.fields.env.clone(),
                if is_remote {
                    i18n::t("分号分隔：KEY=VALUE; KEY2=VALUE2。明文保存在本机 bots.json 并经 ssh 注入远程进程；设置里的全局环境变量会叠加，同名以这里为准。")
                        .to_string()
                } else {
                    i18n::t("分号分隔：KEY=VALUE; KEY2=VALUE2。会以明文保存在本机 bots.json；设置里的全局环境变量会叠加，同名以这里为准。")
                        .to_string()
                },
            ))
            .child(field_block(
                i18n::t("额外参数"),
                self.fields.extra_args.clone(),
                i18n::t("按空格切分并追加到 CLI 原始参数，支持单双引号。"),
            )),
        );

        // ---- Model & reasoning ----
        if !provider.supports_model() {
            body = body.child(
                section_card(i18n::t("模型、推理与工具"), i18n::t("该 CLI headless 模式不支持这些命令行参数。"))
                    .child(hint_para(
                        i18n::t("该 CLI 的 headless 模式只提供权限预设与审批策略等选项；模型、推理强度与工具过滤需要在其自身配置中管理。角色、系统提示词与 Skill 仍可在下方「角色、提示词与 Skill」中独立设置（该 CLI 没有系统提示词参数时会附加在任务文本前）。"),
                    )),
            );
        } else {
            let thinking_label = if self.draft.thinking.is_empty() {
                i18n::t("CLI 默认").to_string()
            } else {
                self.draft.thinking.clone()
            };
            let configured_note = if self.draft.is_remote() {
                i18n::t("（远程机器人仅显示内置目录）")
            } else {
                i18n::t("以及 CLI 本地配置的模型（自定义 provider / 本地模型）")
            };
            let model_hint = match provider {
                Provider::Pi => trf!(
                    "从下方选择该 CLI 支持的模型{}，传给 --model（支持 provider/id）；留空不传。",
                    configured_note
                ),
                Provider::Kimi => trf!(
                    "从下方选择该 CLI 支持的模型{}，传给 -m（--model）；留空使用 CLI 配置的默认模型。",
                    configured_note
                ),
                _ => trf!(
                    "从下方选择该 CLI 支持的模型{}，传给 --model；留空不传。",
                    configured_note
                ),
            };
            let thinking_subtitle = match provider {
                Provider::Pi => i18n::t("点击循环切换 --thinking；为空时不传该参数。"),
                Provider::Claude => i18n::t("点击循环切换 --effort；为空时不传该参数。"),
                Provider::Copilot => i18n::t("点击循环切换 --reasoning-effort；为空时不传该参数。"),
                _ => i18n::t("点击循环切换 --reasoning-effort；为空时不传该参数。"),
            };
            let current_model = self.draft.model.trim().to_string();
            let current_model_label: SharedString = if current_model.is_empty() {
                i18n::t("CLI 默认（不传 --model）").into()
            } else {
                current_model.clone().into()
            };
            let mut model_block = div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .w_full()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .child(i18n::t("模型")),
                )
                .child(
                    div()
                        .id("model-dropdown")
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .w_full()
                        .px(px(12.0))
                        .py(px(9.0))
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(pal().line))
                        .bg(rgb(pal().surface))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(pal().soft)))
                        .on_click(cx.listener(Self::toggle_model_menu))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .child(current_model_label),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(11.0))
                                .text_color(rgb(pal().muted))
                                .child(if self.model_menu_open {
                                    i18n::t("▴ 收起")
                                } else {
                                    i18n::t("▾ 选择模型")
                                }),
                        ),
                )
                .child(hint_para(model_hint));
            if self.model_menu_open {
                // First entry clears the model; the CLI's built-in catalog
                // follows, then models read from the CLI's own local config
                // files (custom providers / locally hosted models); a
                // previously saved value outside both lists stays selectable.
                let mut options: Vec<(String, String)> = vec![(
                    String::new(),
                    i18n::t("CLI 默认（不传 --model）").to_string(),
                )];
                for model in provider.models() {
                    options.push(((*model).to_string(), (*model).to_string()));
                }
                for model in &self.model_options {
                    if !provider.models().contains(&model.as_str())
                        && !options.iter().any(|(value, _)| value == model)
                    {
                        options.push((model.clone(), trf!("{}（CLI 配置）", model)));
                    }
                }
                if !current_model.is_empty()
                    && !options.iter().any(|(value, _)| value == &current_model)
                {
                    options.push((current_model.clone(), trf!("{}（当前配置）", current_model)));
                }
                let mut menu = div()
                    .id("model-menu")
                    .flex()
                    .flex_col()
                    .w_full()
                    .min_h_0()
                    .max_h(px(320.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(pal().line))
                    .bg(rgb(pal().surface))
                    .overflow_y_scroll()
                    .track_scroll(&self.model_scroll)
                    // The list is its own scroll viewport: wheel / trackpad
                    // events over it scroll only the list, never the settings
                    // page behind it.
                    .on_scroll(|_, _, cx| cx.stop_propagation());
                for (index, (value, label)) in options.into_iter().enumerate() {
                    let selected = value == current_model;
                    let value_for_click = value.clone();
                    let mut row = div()
                        .id(format!("model-option-{index}"))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .w_full()
                        .px(px(12.0))
                        .py(px(8.0))
                        .cursor_pointer()
                        .text_size(px(12.0))
                        .text_color(if selected {
                            rgb(pal().accent)
                        } else {
                            rgb(pal().ink)
                        })
                        .when(selected, |row| {
                            row.bg(rgb(pal().paper)).font_weight(FontWeight::SEMIBOLD)
                        })
                        .hover(|style| style.bg(rgb(pal().soft)))
                        .child(div().min_w_0().child(label))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.choose_model(value_for_click.clone(), cx)
                        }));
                    if selected {
                        row = row.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(11.0))
                                .text_color(rgb(pal().accent))
                                .child("✓"),
                        );
                    }
                    menu = menu.child(row);
                }
                model_block = model_block.child(menu);
            }
            let mut model_card = section_card(
                i18n::t("模型与推理"),
                i18n::t("从各 CLI 支持的模型与 CLI 本地配置的模型中选择；留空表示不传对应参数，沿用 CLI 自身默认值。"),
            )
            .child(model_block);
            if !provider.thinking_levels().is_empty() {
                model_card = model_card.child(
                    cycle_row(
                        div().id("cycle-thinking"),
                        i18n::t("推理强度"),
                        thinking_subtitle,
                        thinking_label,
                    )
                    .on_click(cx.listener(Self::cycle_thinking)),
                );
            }
            model_card = model_card.child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(rgb(pal().faint))
                                .child(i18n::t("成本档位")),
                        )
                        .child(
                            btn_subtle(
                                div()
                                    .id("cost-preset-frugal")
                                    .child(i18n::t("省")),
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.apply_cost_preset(budget::COST_PRESET_FRUGAL, window, cx)
                            })),
                        )
                        .child(
                            btn_subtle(
                                div()
                                    .id("cost-preset-balanced")
                                    .child(i18n::t("均衡")),
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.apply_cost_preset(budget::COST_PRESET_BALANCED, window, cx)
                            })),
                        )
                        .child(
                            btn_subtle(
                                div()
                                    .id("cost-preset-strong")
                                    .child(i18n::t("强")),
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.apply_cost_preset(budget::COST_PRESET_STRONG, window, cx)
                            })),
                        )
                        .child(hint_para(i18n::t(
                            "一键填入推理强度与最大轮数：省（低推理、8 轮）、均衡（中推理、25 轮）、强（高推理、不限轮数）；保存后生效。",
                        ))),
                );
            model_card = model_card.child(field_block(
                i18n::t("单任务超时（秒）"),
                self.fields.timeout_secs.clone(),
                i18n::t("0 表示不限制；超时后自动终止进程组并记为失败，可由任务队列重试。"),
            ));
            body = body.child(model_card);
        }

        // ---- Permissions & tools ----
        let mut perms = section_card(
            i18n::t("权限与工具"),
            match provider {
                Provider::Pi => i18n::t("对应 Pi 的命令行参数，保存后在下一次调用时生效。"),
                Provider::Qoder => i18n::t(
                    "对应 Qoder CLI 的权限模式与工具规则，默认 accept_edits 为官方推荐的 headless 模式。",
                ),
                Provider::Dsh => i18n::t(
                    "DSH headless 通过 --permission-mode 与 --approval-policy 控制权限；不支持 --tools。",
                ),
                _ => i18n::t("对应所选 CLI 的权限、审批与工具参数；留空表示沿用 CLI 自身默认值。"),
            },
        );
        let mut has_perms = false;
        if provider == Provider::Pi {
            perms = perms.child(
                toggle_row(
                    div().id("toggle-approve"),
                    i18n::t("信任项目本地配置"),
                    i18n::t("开启后传入 --approve，信任当前目录的项目级配置与资源。"),
                    self.draft.approve_project,
                )
                .on_click(cx.listener(Self::toggle_approve_project)),
            );
            has_perms = true;
        }
        if !provider.permission_modes().is_empty() {
            let title = if provider == Provider::Dsh {
                i18n::t("权限预设")
            } else {
                i18n::t("权限模式")
            };
            perms = perms
                .child(
                    cycle_row(
                        div().id("cycle-permission"),
                        title,
                        i18n::t("点击循环切换权限参数；为空时不传该参数。"),
                        mode_label(&self.draft.permission_mode),
                    )
                    .on_click(cx.listener(Self::cycle_permission)),
                )
                .child(hint_para(permission_desc(
                    provider,
                    &self.draft.permission_mode,
                )));
            has_perms = true;
        }
        if !provider.approval_policies().is_empty() {
            perms = perms.child(
                cycle_row(
                    div().id("cycle-approval"),
                    i18n::t("审批策略"),
                    i18n::t("点击循环切换 --approval-policy；为空时不传该参数。"),
                    mode_label(&self.draft.approval_policy),
                )
                .on_click(cx.listener(Self::cycle_approval)),
            );
            has_perms = true;
        }
        if provider.supports_tools_preset() {
            perms = perms
                .child(
                    cycle_row(
                        div().id("cycle-tools"),
                        i18n::t("工具预设"),
                        i18n::t("点击循环切换；默认不传工具参数。"),
                        tools_label(&self.draft.tools_preset),
                    )
                    .on_click(cx.listener(Self::cycle_tools_preset)),
                )
                .child(hint_para(tools_preset_desc(
                    provider,
                    &self.draft.tools_preset,
                )));
            if self.draft.tools_preset == "custom" {
                let (allow_label, deny_label) = match provider {
                    Provider::Pi => (
                        i18n::t("允许的工具（--tools）"),
                        i18n::t("排除的工具（--exclude-tools）"),
                    ),
                    Provider::Claude | Provider::WorkBuddy => (
                        i18n::t("允许工具（--allowedTools）"),
                        i18n::t("拒绝工具（--disallowedTools）"),
                    ),
                    _ => (
                        i18n::t("允许规则（--allowed-tools）"),
                        i18n::t("拒绝规则（--disallowed-tools）"),
                    ),
                };
                let allow_hint = match provider {
                    Provider::Pi => i18n::t("逗号分隔，例如 read,bash,codemod；留空不传。"),
                    Provider::Claude | Provider::WorkBuddy => {
                        i18n::t("规则随 CLI 原样传入，例如 Read,Edit,Bash(git status)；留空不传。")
                    }
                    _ => {
                        i18n::t("规则随 CLI 原样传入，例如 Read,Grep,Bash(git status)；留空不传。")
                    }
                };
                let deny_hint = match provider {
                    Provider::Pi => i18n::t("逗号分隔，例如 write,bash；留空不传。"),
                    _ => i18n::t("例如 Bash(rm),Write；留空不传。"),
                };
                perms = perms.child(
                    div()
                        .flex()
                        .gap(px(12.0))
                        .child(div().flex_1().min_w_0().child(field_block(
                            allow_label,
                            self.fields.tools_allow.clone(),
                            allow_hint,
                        )))
                        .child(div().flex_1().min_w_0().child(field_block(
                            deny_label,
                            self.fields.tools_deny.clone(),
                            deny_hint,
                        ))),
                );
            }
            has_perms = true;
        }
        if has_perms {
            body = body.child(perms);
        }

        if !self.settings_boss {
            // ---- 完成后通知（自我对话） ----
            let mut notify = section_card(
            i18n::t("完成后通知（自我对话）"),
            i18n::t("本机器人成功完成任务后，自动按配置通知其他机器人并启动它们的下一轮任务，或把结果转发给绑定的群聊「我」；机器人链路可配置成 A→B、B→A、B→C。"),
        )
        .child(hint_para(
            i18n::t("通知话术支持占位符：{from} 来源机器人、{to} 目标机器人或「我」、{task} 本次任务、{result} 执行结果、{detail} 完成状态；留空使用默认话术。只通知成功完成的任务，同一通知链里已触发过的规则不会再次触发（避免 A↔B 无限循环）；「恢复默认」不会清除通知配置。"),
        ))
        .child(hint_para(
            i18n::t("触发条件（可选）：留空时来源机器人每次成功完成都会通知；填写后只有本次执行结果命中任一关键词（多个用 | 分隔）才会触发对话或转发给「我」（例如填「通过」，只有结果出现「通过」才通知目标）。关键词按子串匹配且不区分大小写，「未通过」「不通过」「无法通过」等否定表述不会触发「通过」；规则保持启用，每次执行按当次结果重新判断。"),
        ))
        .child(hint_para(
            i18n::t("停止条件（可选）：来源机器人本次执行结果包含任一关键词时（多个用 | 分隔），视为触发停止——只跳过本次通知，不通知该目标（例如 B→A 填「通过」，B 通过的这次就不通知 A）；绑定「我」时同样生效，命中关键字不转发也不发送 webhook；规则保持启用，之后其他对话仍按规则判断。关键词按子串匹配且不区分大小写，「未通过」「不通过」「无法通过」等否定表述不会触发「通过」。停止条件优先于触发条件。"),
        ));
            let target_count = self.notify_target_options(&self.draft.id).len();
            if target_count == 0 {
                notify = notify.child(hint_para(i18n::t(
                    "需要另一个机器人或群聊「我」，才能配置通知目标。",
                )));
            }
            for (index, rule) in self.notify_draft.iter().enumerate() {
                let target_id = if !rule.to_me_id.is_empty() {
                    rule.to_me_id.as_str()
                } else {
                    rule.to_bot_id.as_str()
                };
                let target_name = self
                    .notify_target_options(&self.draft.id)
                    .into_iter()
                    .find(|(id, _)| id == target_id)
                    .map(|(_, label)| label)
                    .unwrap_or_else(|| i18n::t("（未选择目标）").to_string());
                let enabled = rule.enabled;
                let target_menu_open = self.notify_target_menu == Some(index);
                let target_choices = self.notify_target_choices(index);
                let mut row = div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .w_full()
                    .min_w_0()
                    .p(px(12.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(pal().line_soft))
                    .bg(rgb(pal().paper));
                let controls = div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .w_full()
                    .min_w_0()
                    .child(
                        div()
                            .id(("notify-target", index))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .flex_1()
                            .min_w_0()
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded_lg()
                            .border_1()
                            .border_color(rgb(if target_menu_open {
                                pal().accent
                            } else {
                                pal().line
                            }))
                            .bg(rgb(pal().surface))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(pal().soft)))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.toggle_notify_target_menu(index, cx)
                            }))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(11.0))
                                    .text_color(rgb(pal().muted))
                                    .child(i18n::t("通知 →")),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(target_name),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(10.5))
                                    .text_color(rgb(pal().muted))
                                    .child(if target_menu_open { "▴" } else { "▾" }),
                            ),
                    )
                    .child(
                        div()
                            .id(("notify-toggle", index))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .flex_shrink_0()
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded_lg()
                            .border_1()
                            .border_color(rgb(if enabled { pal().accent } else { pal().line }))
                            .bg(rgb(if enabled {
                                pal().ok_soft
                            } else {
                                pal().surface
                            }))
                            .cursor_pointer()
                            .hover(|style| style.border_color(rgb(pal().accent)))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.toggle_notify_rule(index, cx)
                            }))
                            .child(toggle_visual(enabled))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(if enabled {
                                        pal().accent
                                    } else {
                                        pal().muted
                                    }))
                                    .child(if enabled {
                                        i18n::t("已启用")
                                    } else {
                                        i18n::t("已停用")
                                    }),
                            ),
                    )
                    .child(
                        btn_ghost(div().id(("notify-remove", index)).child(i18n::t("移除")))
                            .text_color(rgb(pal().danger))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.remove_notify_rule(index, cx)
                            })),
                    );
                row = row.child(controls);
                if target_menu_open {
                    let mut menu = div()
                        .id(("notify-target-menu", index))
                        .flex()
                        .flex_col()
                        .w_full()
                        .max_h(px(220.0))
                        .overflow_y_scroll()
                        .on_scroll(|_, _, cx| cx.stop_propagation())
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(pal().line))
                        .bg(rgb(pal().surface));
                    for (option_index, (option_id, option_label)) in
                        target_choices.into_iter().enumerate()
                    {
                        let selected = option_id == target_id;
                        let click_id = option_id.clone();
                        menu = menu.child(
                            div()
                                .id(format!("notify-target-option-{index}-{option_index}"))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(6.0))
                                .w_full()
                                .px(px(10.0))
                                .py(px(6.0))
                                .cursor_pointer()
                                .text_size(px(12.0))
                                .text_color(if selected {
                                    rgb(pal().accent)
                                } else {
                                    rgb(pal().ink)
                                })
                                .when(selected, |item| {
                                    item.bg(rgb(pal().paper)).font_weight(FontWeight::SEMIBOLD)
                                })
                                .hover(|style| style.bg(rgb(pal().soft)))
                                .child(div().min_w_0().truncate().child(option_label))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(10.0))
                                        .text_color(rgb(pal().accent))
                                        .child(if selected { "✓" } else { "" }),
                                )
                                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    this.select_notify_target(index, click_id.clone(), cx)
                                })),
                        );
                    }
                    row = row.child(menu);
                }
                if let Some(input) = self.notify_inputs.get(index) {
                    row = row.child(field_block(
                        i18n::t("通知话术"),
                        input.clone(),
                        i18n::t(
                            "支持 {from} / {to} / {task} / {result} / {detail}；留空使用默认话术。",
                        ),
                    ));
                }
                if let Some(input) = self.notify_trigger_inputs.get(index) {
                    row = row.child(field_block(
                        i18n::t("触发条件（可选）"),
                        input.clone(),
                        i18n::t("只有来源机器人输出命中任一关键词时才通知该目标；多个用 | 分隔，留空表示每次成功完成都通知；「未通过」「不通过」等否定表述不会触发「通过」。"),
                    ));
                }
                if let Some(input) = self.notify_stop_inputs.get(index) {
                    row = row.child(field_block(
                    i18n::t("停止条件（可选）"),
                    input.clone(),
                    i18n::t("来源机器人输出命中任一关键词时只拦截本次：本次不通知该目标，规则仍保持启用，其他对话继续按规则判断；多个用 | 分隔，留空不拦截；「未通过」「不通过」等否定表述不会触发「通过」。优先于触发条件。"),
                ));
                }
                notify = notify.child(row);
            }
            if self.notify_draft.is_empty() && target_count > 0 {
                notify = notify.child(hint_para(i18n::t(
                    "尚未配置通知：当前机器人完成后不会通知其他机器人。",
                )));
            }
            if target_count > 0 {
                notify = notify.child(
                    btn_ghost(div().id("add-notify").child(i18n::t("＋ 添加通知目标")))
                        .on_click(cx.listener(Self::add_notify_rule)),
                );
            }
            body = body.child(notify);
        }

        // ---- Role, system prompt, bound skills & limits ----
        {
            let prompt_hint = if provider.supports_system_prompt() {
                match provider {
                    Provider::Goose => i18n::t("传给 --system；直接填写文本，留空不传。"),
                    _ => i18n::t("传给 --append-system-prompt；直接填写文本，留空不传。"),
                }
            } else {
                i18n::t(
                    "该 CLI 没有独立的系统提示词参数，这段内容会附加在每次任务文本前；留空不附加。",
                )
            };
            let mut persona = section_card(
                i18n::t("角色、提示词与 Skill"),
                i18n::t("每个机器人独立绑定自己的角色、系统提示词与 Skill，只对该机器人的对话生效。"),
            )
            .child(field_block(
                i18n::t("角色（可选）"),
                self.fields.role.clone(),
                i18n::t("例如：资深前端工程师 / 严谨的代码审查员；会和系统提示词一起生效（CLI 不支持系统提示词时附加在任务文本前），留空不附加。"),
            ))
            .child(self.field_block_multiline(
                i18n::t("追加系统提示词（可选）"),
                self.fields.system_prompt.clone(),
                prompt_hint,
                MultilineTarget::BotSystemPrompt,
                "edit-bot-system-prompt",
                cx,
            ));

            let mut bind_header = div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .w_full()
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .child(i18n::t("绑定 Skill")),
                );
            if self.draft.skill_ids.is_some() {
                bind_header = bind_header.child(
                    btn_ghost(
                        div()
                            .id("reset-draft-skills")
                            .child(i18n::t("恢复跟随全局")),
                    )
                    .on_click(cx.listener(Self::reset_draft_skills)),
                );
            }
            persona = persona.child(bind_header);
            if self.skills.is_empty() {
                persona = persona.child(hint_para(i18n::t(
                    "尚未创建 Skill（可在左侧「凝练精华」页导入或精炼）。",
                )));
            } else {
                let bound_ids = self.draft_bound_skill_ids();
                let mut chips = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .w_full();
                for skill in &self.skills {
                    let bound = bound_ids.iter().any(|id| id.as_str() == skill.id.as_str());
                    let skill_id = skill.id.clone();
                    let mut label = skill.name.trim().to_string();
                    if !skill.enabled {
                        label.push_str(i18n::t("（全局未启用）"));
                    }
                    let chip = div()
                        .id(format!("settings-skill-{}", skill.id))
                        .flex()
                        .items_center()
                        .px(px(9.0))
                        .py(px(4.0))
                        .rounded_lg()
                        .border_1()
                        .text_size(px(11.5))
                        .line_height(px(16.0))
                        .cursor_pointer()
                        .child(label)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.toggle_draft_skill(&skill_id, cx)
                        }));
                    let chip = if bound {
                        chip.bg(rgb(pal().ok_soft))
                            .border_color(rgb(pal().ok_line))
                            .text_color(rgb(pal().accent))
                            .hover(|style| style.bg(rgb(pal().soft)))
                    } else {
                        chip.bg(rgb(pal().sidebar))
                            .border_color(rgb(pal().line))
                            .text_color(rgb(pal().muted))
                            .hover(|style| {
                                style
                                    .border_color(rgb(pal().faint))
                                    .text_color(rgb(pal().ink))
                            })
                    };
                    chips = chips.child(chip);
                }
                persona = persona.child(chips);
                persona = persona.child(hint_para(if self.draft.skill_ids.is_none() {
                    i18n::t("当前未单独绑定：默认跟随全局已启用的 Skill（上面勾选的就是当前生效范围）；点击任意 Skill 改为仅绑定所选，保存后对该机器人长期生效。")
                } else {
                    i18n::t("仅勾选的 Skill 会绑定到该机器人（全局已停用或在对话中临时取消的 Skill 不会生效）；点击「恢复跟随全局」可清除单独绑定。")
                }));
                persona = persona.child(hint_para(
                    i18n::t("每个机器人各自保存绑定；对话输入区的「对话 Skill」可临时取消本次对话要用的 Skill，不会改设置。"),
                ));
            }
            if provider.supports_max_turns() {
                let flag = match provider {
                    Provider::Qwen => "--max-session-turns",
                    _ => "--max-turns",
                };
                persona = persona.child(field_block(
                    i18n::t("最大轮数"),
                    self.fields.max_turns.clone(),
                    trf!("传给 {}，范围 1–1000；留空不限制。", flag),
                ));
            }
            body = body.child(persona);
        }

        let scroll = div()
            .id("settings-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.settings_scroll)
            .child(
                div().w_full().flex().justify_center().child(
                    div()
                        .w_full()
                        .max_w(px(860.0))
                        .px(px(24.0))
                        .py(px(20.0))
                        .child(body),
                ),
            );

        // ---- Footer ----
        let status_color = if self.settings_error {
            pal().danger
        } else if self.settings_status.is_empty() {
            pal().muted
        } else {
            pal().accent
        };
        let status_text = if self.settings_status.is_empty() {
            if self.settings_boss {
                i18n::t("修改后点击“保存模块机器人”写入本机 boss.json（不写入 bots.json）。")
                    .to_string()
            } else {
                i18n::t("修改后点击“保存配置”写入本机 bots.json。").to_string()
            }
        } else {
            self.settings_status.clone()
        };
        let config_path = if self.settings_boss {
            config::config_dir()
                .map(|dir| config::shorten_home(&dir.join("boss.json")))
                .unwrap_or_else(|_| i18n::t("无法定位配置目录").to_string())
        } else {
            config::config_file_path()
                .map(|path| config::shorten_home(&path))
                .unwrap_or_else(|| i18n::t("无法定位配置目录").to_string())
        };
        let mut left = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(16.0))
                    .text_color(rgb(status_color))
                    .child(status_text),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(rgb(pal().faint))
                    .truncate()
                    .child(trf!("配置文件：{}", config_path)),
            );
        if let Some(warning) = &self.config_warning {
            left = left.child(
                div()
                    .text_size(px(10.5))
                    .line_height(px(15.0))
                    .text_color(rgb(pal().danger))
                    .child(warning.clone()),
            );
        }
        let mut actions = div().flex().items_center().gap(px(8.0)).flex_shrink_0();
        if !self.settings_boss {
            actions = actions
                .child(
                    btn_ghost(div().id("delete-bot").child(
                        if self.delete_armed == Some(self.selected) {
                            i18n::t("确认删除")
                        } else {
                            i18n::t("删除机器人")
                        },
                    ))
                    .text_color(rgb(pal().danger))
                    .border_color(rgb(if self.delete_armed == Some(self.selected) {
                        pal().danger
                    } else {
                        pal().line
                    }))
                    .bg(rgb(if self.delete_armed == Some(self.selected) {
                        pal().danger_soft
                    } else {
                        pal().surface
                    }))
                    .on_click(cx.listener(Self::request_delete_bot)),
                )
                .child(
                    btn_ghost(div().id("reset-settings").child(i18n::t("恢复默认")))
                        .on_click(cx.listener(Self::reset_settings)),
                );
        }
        if self.settings_boss {
            actions = actions.child(
                btn_ghost(div().id("reset-settings").child(i18n::t("恢复默认")))
                    .on_click(cx.listener(Self::reset_settings)),
            );
        }
        actions = actions.child(
            btn_primary(div().id("save-settings").child(if self.settings_boss {
                i18n::t("保存模块机器人")
            } else {
                i18n::t("保存配置")
            }))
            .on_click(cx.listener(Self::save_settings)),
        );
        let footer = div()
            .border_t_1()
            .border_color(rgb(pal().line_soft))
            .bg(rgb(pal().paper))
            .py(px(12.0))
            .child(
                div().w_full().flex().justify_center().child(
                    div()
                        .w_full()
                        .max_w(px(860.0))
                        .px(px(24.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(16.0))
                        .child(left)
                        .child(actions),
                ),
            );

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(rgb(pal().paper))
            .child(header)
            .child(scroll)
            .child(footer)
    }

    // ---------- 任务队列 view ----------

    /// 渲染持久化任务队列页（状态统计、任务列表与取消/重试/移除操作）。
    /// Renders the persisted task queue page (status summary, task list and cancel/retry/remove actions).
    fn render_tasks(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let counts = tasks::counts(&self.tasks);
        let file_display = tasks::tasks_path()
            .map(|path| config::shorten_home(&path))
            .unwrap_or_else(|_| "tasks.json".to_string());
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .w_full()
            .child(hint_para(trf!(
                "持久化到 {}；排队中的通知与定时任务在重启后会自动恢复。",
                file_display
            )))
            .child(
                section_card(
                    "任务概览",
                    "所有机器人共享一份持久化任务队列；运行中任务退出后会自动重新排队。",
                )
                .child(hint_para(format!(
                    "排队 {} · 运行中 {} · 已完成 {} · 失败 {} · 已取消 {}",
                    counts.queued, counts.running, counts.done, counts.failed, counts.cancelled
                )))
                .child(
                    btn_subtle(
                        div()
                            .id("clear-finished-tasks")
                            .child(i18n::t("清空已结束记录")),
                    )
                    .on_click(cx.listener(
                        |this, _: &ClickEvent, _window, cx| {
                            this.task_clear_finished();
                            cx.notify();
                        },
                    )),
                ),
            );

        let mut list = div().flex().flex_col().gap(px(8.0)).w_full();
        for task in self.tasks.tasks.iter().rev().take(100) {
            let id = task.id.clone();
            let cancel_id = id.clone();
            let retry_id = id.clone();
            let remove_id = id.clone();
            let tone = match task.status {
                tasks::TaskStatus::Queued | tasks::TaskStatus::Running => StatusTone::Busy,
                tasks::TaskStatus::Done => StatusTone::Ready,
                tasks::TaskStatus::Failed | tasks::TaskStatus::Cancelled => StatusTone::Error,
            };
            let when = tasks::format_time(task.created_at);
            let summary = config::clip_chars(&task.prompt, 160);
            let mut row = div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .w_full()
                .px(px(12.0))
                .py(px(10.0))
                .rounded_2xl()
                .bg(rgb(pal().surface))
                .border_1()
                .border_color(rgb(pal().line_soft))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .w_full()
                        .child(status_pill(tone, task.status.label()))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(rgb(pal().muted))
                                .child(task.source.label()),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(pal().ink))
                                .child(task.bot_name.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(11.0))
                                .text_color(rgb(pal().faint))
                                .child(when),
                        ),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(rgb(pal().ink))
                        .child(summary),
                );
            if !task.error.is_empty() {
                row = row.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(rgb(pal().danger))
                        .child(config::clip_chars(&task.error, 200)),
                );
            }
            let mut actions = div().flex().items_center().gap(px(8.0));
            if matches!(
                task.status,
                tasks::TaskStatus::Queued | tasks::TaskStatus::Running
            ) {
                actions = actions.child(
                    btn_ghost(div().id(format!("task-cancel-{id}")).child(i18n::t("取消")))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.task_cancel(&cancel_id, cx);
                        })),
                );
            } else {
                if (task.status == tasks::TaskStatus::Failed
                    || task.status == tasks::TaskStatus::Cancelled)
                    && task.retry_count < task.max_retries
                {
                    actions = actions.child(
                        btn_ghost(div().id(format!("task-retry-{id}")).child(i18n::t("重试")))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.task_retry(&retry_id, cx);
                            })),
                    );
                }
                actions = actions.child(
                    btn_ghost(div().id(format!("task-remove-{id}")).child(i18n::t("移除")))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.task_remove(&remove_id, cx);
                        })),
                );
            }
            list = list.child(row.child(actions));
        }
        body = body
            .child(self.render_schedule_cards(cx))
            .child(self.render_checkpoint_card(cx))
            .child(list);

        div()
            .id("tasks-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .child(
                div().w_full().flex().justify_center().child(
                    div()
                        .w_full()
                        .max_w(px(860.0))
                        .px(px(24.0))
                        .py(px(20.0))
                        .child(body),
                ),
            )
    }

    /// 渲染 CLI 更新页：版本检查结果与一键更新按钮（不展示升级命令与输出）。
    /// Renders the CLI update page with version results and upgrade buttons (no commands or output).
    fn render_cli_updates(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let auto_text = if self.global.auto_cli_update_check {
            i18n::t("启动自动检查：已开启")
        } else {
            i18n::t("启动自动检查：已关闭")
        };
        let checked_text = match self.cli_update_checked_at {
            Some(ts) => trf!("上次检查：{}", tasks::format_time(ts)),
            None => i18n::t("尚未完成检查").to_string(),
        };
        let mut body = div().flex().flex_col().gap(px(12.0)).w_full();
        body = body
            .child(hint_para(trf!(
                "监控已配置机器人使用的本地 CLI：{}。通过官方版本源核对已安装版本，点击「更新」即可升级。",
                auto_text
            )))
            .child(
                section_card(
                    i18n::t("版本检查"),
                    i18n::t("已配置机器人所用本地 CLI 的版本核对结果。"),
                )
                .child(hint_para(checked_text))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child({
                            let label = if self.cli_update_checking {
                                i18n::t("检查中…")
                            } else {
                                i18n::t("重新检查")
                            };
                            let button = btn_primary(div().id("recheck-cli-updates").child(label));
                            if self.cli_update_checking {
                                button.opacity(0.5)
                            } else {
                                button.on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.start_cli_update_check(cx);
                                }))
                            }
                        })
                        .child(
                            btn_subtle(
                                div()
                                    .id("toggle-auto-cli-update-check")
                                    .child(if self.global.auto_cli_update_check {
                                        i18n::t("关闭启动自动检查")
                                    } else {
                                        i18n::t("开启启动自动检查")
                                    }),
                            )
                            .on_click(cx.listener(Self::toggle_auto_cli_update_check)),
                        ),
                ),
            );

        let mut list = div().flex().flex_col().gap(px(8.0)).w_full();
        if self.cli_updates.is_empty() {
            list = list.child(section_card(
                i18n::t("暂无可检查的 CLI"),
                i18n::t("为机器人配置本地 CLI 后，启动时会自动检查其版本。"),
            ));
        }
        for status in &self.cli_updates {
            let provider = status.provider;
            let command = status.command.clone();
            let key = cli_update_id(provider, &command);
            let (tone, label) = if !status.supported {
                (StatusTone::Busy, i18n::t("暂不支持检查"))
            } else if !status.checked || self.cli_update_checking {
                (StatusTone::Busy, i18n::t("检查中"))
            } else if status.update_available {
                (StatusTone::Busy, i18n::t("可更新"))
            } else if status.error.is_some() {
                (StatusTone::Error, i18n::t("检查失败"))
            } else {
                (StatusTone::Ready, i18n::t("已是最新"))
            };
            let version_line = match (&status.local_version, &status.latest_version) {
                (Some(local), Some(latest)) => {
                    trf!("已安装 {} · 最新 {}", local, latest)
                }
                (Some(local), None) => trf!("已安装 {} · 未获取最新版本", local),
                _ => status
                    .error
                    .clone()
                    .unwrap_or_else(|| i18n::t("等待版本信息…").to_string()),
            };
            let mut actions = div().flex().items_center().gap(px(8.0));
            if status.update_available {
                let running = self
                    .cli_update_job
                    .as_ref()
                    .is_some_and(|job| job.running && job.provider == provider);
                let any_running = self.cli_update_job.as_ref().is_some_and(|job| job.running);
                let button =
                    btn_primary(div().id(format!("upgrade-cli-{key}")).child(if running {
                        i18n::t("更新中…")
                    } else {
                        i18n::t("更新")
                    }));
                actions = actions.child(if any_running {
                    button.opacity(0.5)
                } else {
                    button.on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.start_cli_upgrade(provider, command.clone(), cx);
                    }))
                });
            }
            let card = div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .w_full()
                .px(px(14.0))
                .py(px(12.0))
                .rounded_2xl()
                .border_1()
                .border_color(rgb(if status.update_available {
                    pal().warn_line
                } else {
                    pal().line_soft
                }))
                .bg(rgb(if status.update_available {
                    pal().amber_soft
                } else {
                    pal().surface
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(pal().ink))
                                .child(provider.label()),
                        )
                        .child(status_pill(tone, label))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(11.0))
                                .text_color(rgb(pal().muted))
                                .truncate()
                                .child(if status.bot_names.is_empty() {
                                    status.command.clone()
                                } else {
                                    format!("{} · {}", status.bot_names.join("、"), status.command)
                                }),
                        )
                        .child(actions),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(if status.update_available {
                            pal().warn_ink
                        } else {
                            pal().muted
                        }))
                        .child(version_line),
                );
            list = list.child(card);
        }
        body = body.child(list);

        div()
            .id("cli-updates-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .child(
                div().w_full().flex().justify_center().child(
                    div()
                        .w_full()
                        .max_w(px(860.0))
                        .px(px(24.0))
                        .py(px(20.0))
                        .child(body),
                ),
            )
    }

    /// 渲染任务模板与定时触发器的管理卡片。
    /// Renders the task template and schedule management cards.
    fn render_schedule_cards(&self, cx: &mut Context<Self>) -> Div {
        let mut card = section_card(
            "任务模板与定时触发",
            "模板支持 {date} / {yesterday} / {time} / {bot} 占位符；cron 为「分 时 日 月 周」，或填 every:分钟数。",
        );
        card = card
            .child(field_block(
                "模板 / 任务名称",
                self.schedule_name_input.clone(),
                "模板名称；创建定时任务时留空则使用机器人名。",
            ))
            .child(field_block(
                "定时表达式",
                self.schedule_cron_input.clone(),
                "例如：0 9 * * * 表示每天 9:00；every:60 表示每 60 分钟。",
            ))
            .child(self.field_block_multiline(
                "任务提示词",
                self.schedule_prompt_input.clone(),
                "可填写带占位符的提示词，或选择已有模板。",
                MultilineTarget::SchedulePrompt,
                "edit-schedule-prompt",
                cx,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .w_full()
                    .child(
                        btn_subtle(
                            div()
                                .id("add-task-template")
                                .child(i18n::t("＋ 保存为模板")),
                        )
                        .on_click(cx.listener(Self::add_template)),
                    )
                    .child(
                        btn_subtle(div().id("add-schedule").child(i18n::t("＋ 添加定时任务")))
                            .on_click(cx.listener(Self::add_schedule)),
                    ),
            );

        let mut template_rows = div().flex().flex_col().gap(px(6.0)).w_full();
        if self.schedules.templates.is_empty() {
            template_rows = template_rows.child(hint_para(i18n::t("暂无任务模板。")));
        }
        for template in &self.schedules.templates {
            let id = template.id.clone();
            let toggle_id = id.clone();
            let remove_id = id.clone();
            template_rows = template_rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .w_full()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded_lg()
                    .bg(rgb(pal().soft))
                    .child(status_pill(
                        if template.enabled {
                            StatusTone::Ready
                        } else {
                            StatusTone::Error
                        },
                        if template.enabled { "启用" } else { "停用" },
                    ))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(pal().ink))
                            .child(template.name.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_size(px(11.0))
                            .text_color(rgb(pal().muted))
                            .child(config::clip_chars(&template.prompt, 80)),
                    )
                    .child(
                        btn_ghost(
                            div()
                                .id(format!("toggle-template-{toggle_id}"))
                                .child(i18n::t("切换")),
                        )
                        .on_click(cx.listener(
                            move |this, _: &ClickEvent, _window, cx| {
                                this.toggle_template(&toggle_id);
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        btn_ghost(
                            div()
                                .id(format!("remove-template-{remove_id}"))
                                .child(i18n::t("删除")),
                        )
                        .on_click(cx.listener(
                            move |this, _: &ClickEvent, _window, cx| {
                                this.remove_template(&remove_id);
                                cx.notify();
                            },
                        )),
                    ),
            );
        }
        card = card.child(hint_para("任务模板")).child(template_rows);

        let bot_name = self
            .bots
            .get(self.schedule_draft_bot)
            .map(|bot| bot.name.clone())
            .unwrap_or_else(|| i18n::t("未选择机器人").to_string());
        let template_name = self
            .schedules
            .templates
            .get(self.schedule_draft_template)
            .map(|item| item.name.clone())
            .unwrap_or_else(|| i18n::t("不使用模板（用上方提示词）").to_string());
        let draft_selector = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(8.0))
            .child(
                btn_ghost(
                    div()
                        .id("schedule-draft-bot")
                        .child(trf!("目标机器人：{}（点击切换）", bot_name)),
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    if !this.bots.is_empty() {
                        this.schedule_draft_bot = (this.schedule_draft_bot + 1) % this.bots.len();
                    }
                    cx.notify();
                })),
            )
            .child(
                btn_ghost(
                    div()
                        .id("schedule-draft-template")
                        .child(trf!("模板：{}（点击切换）", template_name)),
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    let len = this.schedules.templates.len() + 1;
                    this.schedule_draft_template = (this.schedule_draft_template + 1) % len;
                    cx.notify();
                })),
            )
            .child(
                btn_ghost(div().id("schedule-draft-catch-up").child(trf!(
                    "错过补偿：{}（点击切换）",
                    Self::catch_up_label(&self.schedule_draft_catch_up)
                )))
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.cycle_schedule_catch_up(None);
                    cx.notify();
                })),
            );
        card = card.child(hint_para("新建定时任务")).child(draft_selector);

        let mut schedule_rows = div().flex().flex_col().gap(px(6.0)).w_full();
        if self.schedules.schedules.is_empty() {
            schedule_rows = schedule_rows.child(hint_para(i18n::t("暂无定时任务。")));
        }
        for schedule in &self.schedules.schedules {
            let id = schedule.id.clone();
            let toggle_id = id.clone();
            let remove_id = id.clone();
            let fire_id = id.clone();
            let catch_id = id.clone();
            let bot_name = self
                .bots
                .iter()
                .find(|bot| bot.id == schedule.bot_id)
                .map(|bot| bot.name.clone())
                .unwrap_or_else(|| "已删除机器人".to_string());
            let last = if schedule.last_fired == 0 {
                "尚未触发".to_string()
            } else {
                tasks::format_time(schedule.last_fired)
            };
            schedule_rows = schedule_rows.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .w_full()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded_lg()
                    .bg(rgb(pal().soft))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .w_full()
                            .child(status_pill(
                                if schedule.enabled {
                                    StatusTone::Ready
                                } else {
                                    StatusTone::Error
                                },
                                schedule.name.as_str(),
                            ))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(rgb(pal().muted))
                                    .child(format!(
                                        "{} · {} · 上次 {last}",
                                        bot_name, schedule.cron
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                btn_ghost(div().id(format!("toggle-schedule-{toggle_id}")).child(
                                    if schedule.enabled {
                                        i18n::t("停用")
                                    } else {
                                        i18n::t("启用")
                                    },
                                ))
                                .on_click(cx.listener(
                                    move |this, _: &ClickEvent, _window, cx| {
                                        this.toggle_schedule(&toggle_id);
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                btn_ghost(
                                    div()
                                        .id(format!("schedule-catch-up-{id}"))
                                        .child(Self::catch_up_label(&schedule.catch_up)),
                                )
                                .on_click(cx.listener(
                                    move |this, _: &ClickEvent, _window, cx| {
                                        this.cycle_schedule_catch_up(Some(&catch_id));
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                btn_ghost(
                                    div()
                                        .id(format!("fire-schedule-{fire_id}"))
                                        .child(i18n::t("立即执行")),
                                )
                                .on_click(cx.listener(
                                    move |this, _: &ClickEvent, _window, cx| {
                                        this.fire_schedule_now(&fire_id, cx);
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                btn_ghost(
                                    div()
                                        .id(format!("remove-schedule-{remove_id}"))
                                        .child(i18n::t("删除")),
                                )
                                .on_click(cx.listener(
                                    move |this, _: &ClickEvent, _window, cx| {
                                        this.remove_schedule(&remove_id);
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            );
        }
        card.child(hint_para("定时任务")).child(schedule_rows)
    }

    /// 渲染任务前检查点与一键回滚卡片。
    /// Renders the pre-task checkpoint and one-click rollback card.
    fn render_checkpoint_card(&self, cx: &mut Context<Self>) -> Div {
        let card = section_card(
            "检查点与一键回滚",
            "每次本机任务启动前自动备份工作区文本文件（最多 200 个 / 4 MiB，跳过重型目录）；回滚恢复任务前已备份的文件内容，不会删除任务中新增的文件。",
        );
        let mut rows = div().flex().flex_col().gap(px(6.0)).w_full();
        if self.checkpoints.checkpoints.is_empty() {
            rows = rows.child(hint_para(i18n::t("暂无检查点。")));
        }
        for item in self.checkpoints.checkpoints.iter().rev().take(40) {
            let id = item.id.clone();
            let rollback_id = id.clone();
            let delete_id = id.clone();
            let armed_rollback = self.checkpoint_armed.as_deref() == Some(id.as_str());
            let armed_delete = self.checkpoint_delete_armed.as_deref() == Some(id.as_str());
            let git = if item.git_branch.is_empty() {
                String::new()
            } else {
                format!(
                    " · Git {}@{}",
                    item.git_branch,
                    config::clip_chars(&item.git_head, 8)
                )
            };
            let status = if item.rolled_back_at.is_some() {
                "已回滚"
            } else if item.changed.is_empty() {
                "无改动"
            } else {
                "有改动"
            };
            let tone = if item.rolled_back_at.is_some() || item.changed.is_empty() {
                StatusTone::Ready
            } else {
                StatusTone::Busy
            };
            rows = rows.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .w_full()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded_lg()
                    .bg(rgb(pal().soft))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .w_full()
                            .child(status_pill(tone, status))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(pal().ink))
                                    .child(item.bot_name.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .truncate()
                                    .text_size(px(11.0))
                                    .text_color(rgb(pal().muted))
                                    .child(format!(
                                        "{} · {} 个备份 · {} 项变化{git}",
                                        tasks::format_time(item.created_at),
                                        item.files.len(),
                                        item.changed.len()
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                btn_ghost(
                                    div()
                                        .id(format!("checkpoint-rollback-{rollback_id}"))
                                        .child(if armed_rollback {
                                            format!("确认回滚 {} 项", item.changed.len())
                                        } else {
                                            "回滚到任务前".to_string()
                                        }),
                                )
                                .on_click(cx.listener(
                                    move |this, _: &ClickEvent, _window, cx| {
                                        this.task_rollback(&rollback_id, cx);
                                    },
                                )),
                            )
                            .child(
                                btn_ghost(
                                    div().id(format!("checkpoint-delete-{delete_id}")).child(
                                        if armed_delete {
                                            i18n::t("确认删除")
                                        } else {
                                            i18n::t("删除检查点")
                                        },
                                    ),
                                )
                                .on_click(cx.listener(
                                    move |this, _: &ClickEvent, _window, cx| {
                                        this.task_delete_checkpoint(&delete_id, cx);
                                    },
                                )),
                            ),
                    ),
            );
        }
        card.child(rows)
    }

    // ---------- 思维沉淀 view ----------

    /// 渲染思维沉淀页（文件夹列表、多选工具条与预览）。
    /// Renders the Memory Warehouse page (folder list, multi-select toolbar and preview).
    fn render_memory(&self, cx: &mut Context<Self>) -> Div {
        let root_label = memory::memory_dir()
            .map(|root| config::shorten_home(&root))
            .unwrap_or_else(|_| "~/.isme/memory".to_string());
        let hint = hint_para(trf!(
            "每轮任务结束后自动记录完整工程上下文，阅读即可复现；存储位置：{}/<机器人名称>/<日期 yyyyMMdd>/<机器人名称>_<创建时间>.md；空文件夹可点右侧「删除」两步确认清理",
            root_label
        ));

        // 面包屑：打开时默认位于 `memory` 根层，之后逐层进入文件夹。
        let mut crumbs: Vec<(String, String)> = vec![("memory".to_string(), String::new())];
        if !self.memory_dir.is_empty() {
            let mut prefix = String::new();
            for part in self.memory_dir.split('/') {
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(part);
                crumbs.push((part.to_string(), prefix.clone()));
            }
        }
        let mut crumb_row = div().flex().items_center().flex_wrap().gap(px(2.0));
        for (index, (label, rel)) in crumbs.iter().enumerate() {
            if index > 0 {
                crumb_row = crumb_row.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(rgb(pal().faint))
                        .child("/"),
                );
            }
            let current = index + 1 == crumbs.len();
            let rel = rel.clone();
            crumb_row = crumb_row.child(
                div()
                    .id(format!("memory-crumb-{index}"))
                    .px(px(5.0))
                    .py(px(2.0))
                    .rounded_lg()
                    .text_size(px(11.5))
                    .font_weight(if current {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(rgb(if current { pal().ink } else { pal().muted }))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(pal().soft)).text_color(rgb(pal().ink)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.navigate_memory(&rel, cx);
                    }))
                    .child(label.to_string()),
            );
        }

        let mut list = div()
            .id("memory-list")
            .flex()
            .flex_col()
            .gap(px(4.0))
            .flex_1()
            .min_h_0()
            .w_full()
            .px(px(10.0))
            .pb(px(10.0))
            .overflow_y_scroll()
            .track_scroll(&self.memory_scroll);
        if self.memory_error {
            list = list.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .w_full()
                    .mt(px(8.0))
                    .p(px(12.0))
                    .rounded_xl()
                    .border_1()
                    .border_color(rgb(pal().danger_line))
                    .bg(rgb(pal().danger_soft))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(pal().danger))
                            .child(i18n::t("读取记忆目录失败")),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .line_height(px(17.0))
                            .text_color(rgb(pal().danger))
                            .child(self.memory_status.clone()),
                    ),
            );
        } else if self.memory_entries.is_empty() {
            let (heading, detail) = if self.memory_dir.is_empty() {
                (
                    i18n::t("还没有记忆记录"),
                    i18n::t(
                        "任意机器人完成一轮任务后，会在这里自动生成 机器人名称/日期/机器人名称_创建时间.md，完整记录本轮工程上下文。任务运行期间也可以随时回来查看历史。",
                    ),
                )
            } else {
                (
                    i18n::t("这个文件夹里还没有记忆文件"),
                    i18n::t(
                        "当前文件夹为空，可点右侧「删除」两步确认删除它；也可返回上一层继续浏览其他文件夹，或稍后点击右上角「刷新」。",
                    ),
                )
            };
            list = list.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .w_full()
                    .mt(px(8.0))
                    .p(px(14.0))
                    .rounded_xl()
                    .border_1()
                    .border_color(rgb(pal().line_soft))
                    .bg(rgb(pal().paper))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(heading),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .line_height(px(17.0))
                            .text_color(rgb(pal().muted))
                            .child(detail),
                    ),
            );
        }
        for (index, entry) in self.memory_entries.iter().enumerate() {
            let is_dir = entry.is_dir;
            let selected = !is_dir && self.memory_selected.as_deref() == Some(entry.rel.as_str());
            let checked = !is_dir && self.memory_checked.iter().any(|rel| rel == &entry.rel);
            let folder_delete_armed =
                is_dir && self.memory_folder_delete_armed.as_deref() == Some(entry.rel.as_str());
            let folder_rel = entry.rel.clone();
            let rel = entry.rel.clone();
            let meta = if is_dir {
                trf!("文件夹 · {} 份记忆", entry.count)
            } else {
                trf!("记忆文件 · {}", format_memory_size(entry.size))
            };
            let (badge, badge_bg, badge_fg) = if is_dir {
                (i18n::t("夹"), pal().ok_soft, pal().accent)
            } else {
                ("MD", pal().soft, pal().muted)
            };
            let mut row = div()
                .id(("memory-entry", index))
                .flex()
                .items_center()
                .gap(px(10.0))
                .w_full()
                .px(px(10.0))
                .py(px(8.0))
                .rounded_xl()
                .border_1()
                .border_color(rgb(if selected {
                    pal().accent
                } else {
                    pal().line_soft
                }))
                .bg(rgb(if selected {
                    pal().ok_soft
                } else {
                    pal().surface
                }))
                .hover(|style| style.border_color(rgb(pal().accent)));
            if !is_dir {
                let check_rel = rel.clone();
                row = row.child(
                    div()
                        .id(("memory-check", index))
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .size(px(16.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(rgb(if checked { pal().accent } else { pal().line }))
                        .bg(rgb(if checked { pal().accent } else { pal().surface }))
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(pal().surface))
                        .cursor_pointer()
                        .child(if checked { "✓" } else { "" })
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.toggle_memory_check(check_rel.clone(), cx);
                        })),
                );
            }
            row = row.child(
                div()
                    .id(("memory-open", index))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .flex_1()
                    .min_w_0()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        if is_dir {
                            this.open_memory_folder(rel.clone(), cx);
                        } else {
                            this.open_memory_file(rel.clone(), cx);
                        }
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .size(px(30.0))
                            .rounded_lg()
                            .bg(rgb(badge_bg))
                            .text_size(px(9.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(badge_fg))
                            .child(badge),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(1.0))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(pal().ink))
                                    .truncate()
                                    .child(entry.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(rgb(pal().muted))
                                    .truncate()
                                    .child(meta),
                            ),
                    ),
            );
            if is_dir {
                let delete_rel = folder_rel.clone();
                let delete_btn = if folder_delete_armed {
                    div()
                        .id(("memory-folder-delete", index))
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .px(px(7.0))
                        .py(px(3.0))
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(pal().danger_line))
                        .bg(rgb(pal().danger_soft))
                        .text_color(rgb(pal().danger))
                        .text_size(px(11.0))
                        .line_height(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(pal().danger_line)))
                        .child(i18n::t("确认删除"))
                        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                            cx.stop_propagation();
                            this.click_delete_memory_folder(delete_rel.clone(), event, window, cx)
                        }))
                } else {
                    div()
                        .id(("memory-folder-delete", index))
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .px(px(6.0))
                        .py(px(3.0))
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(pal().line))
                        .bg(rgb(pal().surface))
                        .text_color(rgb(pal().muted))
                        .text_size(px(11.0))
                        .line_height(px(15.0))
                        .cursor_pointer()
                        .hover(|style| {
                            style
                                .border_color(rgb(pal().danger_line))
                                .bg(rgb(pal().danger_soft))
                                .text_color(rgb(pal().danger))
                        })
                        .child(i18n::t("删除"))
                        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                            cx.stop_propagation();
                            this.click_delete_memory_folder(delete_rel.clone(), event, window, cx)
                        }))
                };
                row = row.child(delete_btn);
            }
            list = list.child(row);
        }

        let left_col = div()
            .flex()
            .flex_col()
            .w(px(330.0))
            .flex_shrink_0()
            .min_h_0()
            .rounded_2xl()
            .border_1()
            .border_color(rgb(pal().line_soft))
            .bg(rgb(pal().surface))
            .shadow(soft_shadow(0.05, 20.0, 6.0))
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .flex_shrink_0()
                    .px(px(12.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(rgb(pal().line_soft))
                    .child(crumb_row),
            )
            .child(list);

        let mut pane = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .rounded_2xl()
            .border_1()
            .border_color(rgb(pal().line_soft))
            .bg(rgb(pal().surface))
            .shadow(soft_shadow(0.05, 20.0, 6.0))
            .overflow_hidden();
        match &self.memory_preview {
            None => {
                pane = pane.child(
                    div()
                        .flex()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(8.0))
                                .max_w(px(460.0))
                                .px(px(24.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(i18n::t("选择左侧的记忆文件预览")),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .line_height(px(17.0))
                                        .text_color(rgb(pal().muted))
                                        .text_center()
                                        .child(
                                            i18n::t("每份记忆完整记录了该轮机器人的角色、系统提示词、Skill、工作目录、任务输入、结果、思考与工具调用过程以及改动文件，方便 AI 直接阅读并复现。"),
                                        ),
                                ),
                        ),
                );
            }
            Some(preview) => {
                let head = div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .flex_shrink_0()
                    .px(px(16.0))
                    .py(px(10.0))
                    .border_b_1()
                    .border_color(rgb(pal().line_soft))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(1.0))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(pal().ink))
                                    .truncate()
                                    .child(preview.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(rgb(pal().muted))
                                    .truncate()
                                    .child(format!("{root_label}/{}", preview.rel)),
                            ),
                    )
                    .child(
                        btn_ghost(div().id("copy-memory-preview").child(i18n::t("复制全文")))
                            .on_click(cx.listener(Self::copy_memory_preview)),
                    );
                if preview.truncated {
                    pane = pane.child(
                        div()
                            .flex_shrink_0()
                            .px(px(16.0))
                            .py(px(6.0))
                            .bg(rgb(pal().amber_soft))
                            .text_size(px(11.0))
                            .text_color(rgb(pal().warn_ink))
                            .child(i18n::t("记忆文件较大，仅预览开头部分；可点击「复制全文」复制当前预览内容。")),
                    );
                }
                let content = if let Some(err) = &preview.error {
                    div()
                        .id("memory-preview-error")
                        .flex()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(rgb(pal().danger))
                                .child(err.clone()),
                        )
                } else if preview.text.trim().is_empty() {
                    div()
                        .id("memory-preview-empty")
                        .flex()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(rgb(pal().muted))
                                .child(i18n::t("（这个记忆文件是空的）")),
                        )
                } else {
                    div()
                        .id("memory-preview-scroll")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.memory_preview_scroll)
                        .child(memory_markdown_view(&preview.text))
                };
                pane = pane.child(head).child(content);
            }
        }

        let status_color = if self.memory_error {
            pal().danger
        } else if self.memory_status.is_empty() {
            pal().muted
        } else {
            pal().accent
        };
        let status_text = if self.memory_status.is_empty() {
            i18n::t("每轮任务结束（完成、失败或取消）都会自动写入一份完整记忆；记忆文件保存在 ~/.isme/memory/<机器人名称>/<日期 yyyyMMdd>/<机器人名称>_<创建时间>.md；在对话输入区可勾选这里的记忆喂给 AI，仓库内文件本身只读展示。").to_string()
        } else {
            self.memory_status.clone()
        };
        let footer = div()
            .flex_shrink_0()
            .border_t_1()
            .border_color(rgb(pal().line_soft))
            .bg(rgb(pal().paper))
            .px(px(24.0))
            .py(px(10.0))
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(16.0))
                    .text_color(rgb(status_color))
                    .child(status_text),
            );

        // 多选操作条：只有在进入某个机器人的记忆文件夹后才出现。
        let toolbar = self.memory_current_folder().map(|folder| {
            let file_count = self.memory_file_count();
            let checked = self.memory_checked.len();
            let bot_index = self.memory_folder_bot(&folder);
            let merging = self.memory_merge.is_some();
            let info = match bot_index {
                Some(index) => trf!(
                    "机器人「{}」· 已选 {} / {} 份记忆",
                    self.bots[index].name,
                    checked,
                    file_count
                ),
                None => {
                    trf!(
                        "文件夹「{}」找不到同名机器人，记忆不支持合并（仍可勾选删除）",
                        folder
                    )
                }
            };
            let mut bar = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .flex_shrink_0()
                .px(px(24.0))
                .py(px(8.0))
                .border_b_1()
                .border_color(rgb(pal().line_soft))
                .bg(rgb(pal().paper))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(11.5))
                        .text_color(rgb(if bot_index.is_some() {
                            pal().muted
                        } else {
                            pal().danger
                        }))
                        .truncate()
                        .child(info),
                );
            bar = bar.child(
                btn_ghost(
                    div()
                        .id("check-all-memory")
                        .child(if self.memory_all_checked() {
                            i18n::t("取消全选")
                        } else {
                            i18n::t("全选")
                        }),
                )
                .on_click(cx.listener(Self::toggle_all_memory)),
            );
            let merge_opacity = if bot_index.is_some() && !merging {
                1.0
            } else {
                0.45
            };
            bar = bar
                .child(
                    btn_ghost(div().id("merge-lossless").child(i18n::t("无损合并")))
                        .opacity(merge_opacity)
                        .on_click(cx.listener(Self::merge_memory_lossless)),
                )
                .child(
                    btn_ghost(div().id("merge-compact").child(i18n::t("压缩合并")))
                        .opacity(merge_opacity)
                        .on_click(cx.listener(Self::merge_memory_compact)),
                );
            if merging {
                bar = bar.child(
                    btn_ghost(div().id("cancel-memory-merge").child(i18n::t("取消合并")))
                        .on_click(cx.listener(Self::cancel_memory_merge)),
                );
            }
            let delete_btn = if self.memory_delete_armed && checked > 0 {
                div()
                    .id("delete-memory")
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(11.0))
                    .py(px(6.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(pal().danger_line))
                    .bg(rgb(pal().danger_soft))
                    .text_color(rgb(pal().danger))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(pal().danger_line)))
                    .child(trf!("确认删除 {} 份", checked))
                    .on_click(cx.listener(Self::click_delete_memory))
            } else {
                btn_ghost(div().id("delete-memory").child(if checked > 0 {
                    trf!("删除所选（{}）", checked)
                } else {
                    i18n::t("删除所选").to_string()
                }))
                .on_click(cx.listener(Self::click_delete_memory))
            };
            bar.child(delete_btn)
        });

        let mut root = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .bg(rgb(pal().paper))
            .child(div().flex_shrink_0().px(px(24.0)).pt(px(8.0)).child(hint));
        if let Some(toolbar) = toolbar {
            root = root.child(toolbar);
        }
        root.child(
            div()
                .flex()
                .flex_row()
                .gap(px(14.0))
                .flex_1()
                .min_h_0()
                .w_full()
                .px(px(24.0))
                .py(px(16.0))
                .child(left_col)
                .child(pane),
        )
        .child(footer)
    }

    /// 渲染展示自我模块页面：模块机器人配置、按天日历与报告生成、报告历史与预览。
    /// Renders the 展示自我 page: module bot config, day calendar with generation, report history and preview.
    fn render_boss(&self, cx: &mut Context<Self>) -> Div {
        let mut body = div().flex().flex_col().gap(px(14.0)).w_full();
        if !self.boss_status.is_empty() {
            body = body.child(
                div()
                    .w_full()
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(if self.boss_error {
                        pal().danger_line
                    } else {
                        pal().ok_line
                    }))
                    .bg(rgb(if self.boss_error {
                        pal().danger_soft
                    } else {
                        pal().ok_soft
                    }))
                    .text_size(px(11.5))
                    .line_height(px(16.0))
                    .text_color(rgb(if self.boss_error {
                        pal().danger
                    } else {
                        pal().accent
                    }))
                    .child(self.boss_status.clone()),
            );
        }

        // ---- Module bot configuration (boss.json, edited via the full bot settings page) ----
        let bot_card = match &self.boss.bot {
            Some(bot) => {
                let model = if bot.model.trim().is_empty() {
                    i18n::t("CLI 默认模型").to_string()
                } else {
                    bot.model.trim().to_string()
                };
                let bound_ids = bot.skill_ids.clone().unwrap_or_default();
                let skill_names: Vec<String> = self
                    .skills
                    .iter()
                    .filter(|skill| skill.enabled && bound_ids.iter().any(|id| id == &skill.id))
                    .map(|skill| skill.name.clone())
                    .collect();
                let skill_count = skill_names.len();
                let skill_line = if skill_names.is_empty() {
                    i18n::t("未绑定已启用的 Skill").to_string()
                } else {
                    trf!("已启用 Skill：{}", skill_names.join("、"))
                };
                let role_display = if bot.role.trim().is_empty() {
                    i18n::t("未设置").to_string()
                } else {
                    bot.role.trim().to_string()
                };
                let prompt_display = if bot.system_prompt.trim().is_empty() {
                    i18n::t("未设置").to_string()
                } else {
                    trf!("已设置（{} 字）", bot.system_prompt.trim().chars().count())
                };
                let cwd_display = if bot.cwd.trim().is_empty() {
                    trf!("跟随设置（{}）", self.global.default_cwd)
                } else {
                    bot.cwd.trim().to_string()
                };
                let running = self.boss_run.is_some();
                let detected = runner::detect_bot(bot);
                let (tone, status_label) = if running {
                    (StatusTone::Busy, i18n::t("生成报告中").to_string())
                } else if detected.found {
                    (StatusTone::Ready, i18n::t("已就绪").to_string())
                } else {
                    (StatusTone::Error, i18n::t("未检测到可执行文件").to_string())
                };
                let cwd_line = trf!("工作目录：{}", cwd_display);
                div()
                    .id("boss-bot-card")
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .w_full()
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded_xl()
                    .border_1()
                    .border_color(rgb(pal().line))
                    .bg(rgb(pal().surface))
                    .child(
                        div()
                            .id("boss-bot-settings")
                            .relative()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .justify_center()
                            .p(px(2.0))
                            .rounded_xl()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(pal().soft)))
                            .on_click(cx.listener(Self::open_boss_settings))
                            .child(bot_avatar_tile(bot, 40.0, 18.0))
                            .child(
                                div()
                                    .absolute()
                                    .right_0()
                                    .bottom_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(15.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(rgb(pal().line))
                                    .bg(rgb(pal().surface))
                                    .text_size(px(8.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(pal().muted))
                                    .child(i18n::t("设")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_size(px(14.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .truncate()
                                            .child(bot.name.clone()),
                                    )
                                    .child(status_pill(tone, &status_label)),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(rgb(pal().muted))
                                    .truncate()
                                    .child(trf!(
                                        "{} · {} · 绑定 Skill {} 个",
                                        bot.provider.label(),
                                        model,
                                        skill_count
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(rgb(pal().faint))
                                    .truncate()
                                    .child(trf!(
                                        "角色：{} · 系统提示词：{} · {}",
                                        role_display,
                                        prompt_display,
                                        cwd_line
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(rgb(pal().faint))
                                    .truncate()
                                    .child(skill_line),
                            ),
                    )
                    .into_any_element()
            }
            None => hint_para(i18n::t(
                "尚未配置模块机器人：点击下方按钮进入与聊天页机器人一致的完整配置页。",
            ))
            .into_any_element(),
        };
        let mut config_card = section_card(
            i18n::t("模块机器人配置"),
            i18n::t("展示自我模块独立配置一个机器人，保存在 boss.json，不写入 bots.json，也不影响聊天页的其它机器人与其它应用；配置项与聊天页机器人设置完全一致（CLI、模型、角色、系统提示词、工具、SSH、Skill 等）。"),
        )
        .child(bot_card);
        if self.boss.bot.is_none() {
            config_card = config_card.child(
                btn_primary(div().id("edit-boss-bot").child(i18n::t("配置模块机器人")))
                    .on_click(cx.listener(Self::open_boss_settings)),
            );
        } else {
            config_card = config_card.child(hint_para(i18n::t(
                "点击机器人头像或「设」角标可再次进入完整设置页修改模块机器人配置。",
            )));
        }

        // ---- Calendar picker: day-precision range ----
        let today = Date::today();
        let (year, month) = if self.boss_month.0 == 0 {
            (today.year, today.month)
        } else {
            self.boss_month
        };
        let range_start = self.boss_range_start;
        let range_end = self.boss_range_end;
        let mut calendar = section_card(
            i18n::t("选择时间范围（按天）"),
            i18n::t(
                "单击某天选单日；已选单日时再点之后的某天形成起止范围；再点之前的某天会从那天重新开始。时间精确到天、含首尾两天。",
            ),
        );
        calendar = calendar.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .w_full()
                .child(
                    btn_ghost(div().id("boss-prev-month").child(i18n::t("‹ 上月")))
                        .on_click(cx.listener(Self::boss_prev_month)),
                )
                .child(
                    div().flex_1().flex().justify_center().child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(trf!("{} 年 {} 月", year, format!("{:02}", month))),
                    ),
                )
                .child(
                    btn_ghost(div().id("boss-next-month").child(i18n::t("下月 ›")))
                        .on_click(cx.listener(Self::boss_next_month)),
                )
                .child(
                    btn_subtle(div().id("boss-today").child(i18n::t("今天")))
                        .on_click(cx.listener(Self::boss_select_today)),
                ),
        );
        let mut week_header = div().flex().w_full();
        for label in [
            i18n::t("一"),
            i18n::t("二"),
            i18n::t("三"),
            i18n::t("四"),
            i18n::t("五"),
            i18n::t("六"),
            i18n::t("日"),
        ] {
            week_header = week_header.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .justify_center()
                    .py(px(2.0))
                    .text_size(px(10.5))
                    .text_color(rgb(pal().faint))
                    .child(label),
            );
        }
        calendar = calendar.child(week_header);
        let cells = report::calendar_cells(year, month);
        for (week_index, chunk) in cells.chunks(7).enumerate() {
            let mut week_row = div().flex().w_full();
            for (col, cell) in chunk.iter().enumerate() {
                let cell_el: Stateful<Div> = match cell {
                    None => div()
                        .id(format!("boss-day-empty-{week_index}-{col}"))
                        .flex_1()
                        .min_w_0()
                        .h(px(32.0)),
                    Some(date) => {
                        let date = *date;
                        let is_start = range_start == Some(date);
                        let is_end = range_end == Some(date);
                        let in_range = matches!(
                            (range_start, range_end),
                            (Some(start), Some(end)) if date >= start && date <= end
                        );
                        let is_today = date == today;
                        let selected = is_start || is_end;
                        let mut base = div()
                            .id(format!("boss-day-{}", date.dash()))
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .h(px(32.0))
                            .items_center()
                            .justify_center()
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(if selected {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::MEDIUM
                                    })
                                    .text_color(rgb(if selected {
                                        pal().surface
                                    } else if in_range {
                                        pal().ink
                                    } else {
                                        pal().muted
                                    }))
                                    .child(format!("{}", date.day)),
                            );
                        base = if selected {
                            base.bg(rgb(pal().accent))
                        } else if in_range {
                            base.bg(rgb(pal().ok_soft))
                        } else if is_today {
                            base.bg(rgb(pal().soft))
                        } else {
                            base
                        };
                        base.hover(|style| style.bg(rgb(pal().soft)))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.boss_pick_day(date, cx)
                            }))
                    }
                };
                week_row = week_row.child(cell_el);
            }
            calendar = calendar.child(week_row);
        }
        let range_summary = match (range_start, range_end) {
            (Some(first), Some(second)) => {
                let (start, end) = if first <= second {
                    (first, second)
                } else {
                    (second, first)
                };
                trf!(
                    "已选时间范围：{}（{} 天，含首尾）",
                    start.range_label(end),
                    end.days_since(start) + 1
                )
            }
            _ => i18n::t("尚未选择时间：请在日历上点击一天（单击选单日，再点另一天选起止范围）。")
                .to_string(),
        };
        if self.boss_candidates.is_empty() {
            calendar = calendar.child(hint_para(
                i18n::t("~/.isme/memory 下没有可用的思维沉淀文件（只能依据群聊对话记录生成，或先写入思维沉淀）。"),
            ));
        } else {
            let visible_indices: Vec<usize> = self
                .boss_candidates
                .iter()
                .enumerate()
                .filter(|(_, candidate)| self.boss_candidate_matches_filter(candidate))
                .map(|(index, _)| index)
                .collect();
            let checked_count = self
                .boss_candidates
                .iter()
                .filter(|candidate| self.boss_checked.contains(&candidate.key))
                .count();
            let all_visible_checked = !visible_indices.is_empty()
                && visible_indices.iter().all(|index| {
                    self.boss_checked
                        .contains(&self.boss_candidates[*index].key)
                });
            let mut header_row = div().flex().items_center().gap(px(8.0)).w_full().child(
                div()
                    .id("boss-files-toggle")
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .flex_1()
                    .min_w_0()
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded_lg()
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(pal().soft)))
                    .on_click(cx.listener(Self::toggle_boss_files_open))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(11.0))
                            .text_color(rgb(pal().muted))
                            .child(if self.boss_files_open { "▾" } else { "▸" }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child(trf!(
                                "思维沉淀文件（已选 {} / {} · 当前显示 {}）",
                                checked_count,
                                self.boss_candidates.len(),
                                visible_indices.len()
                            )),
                    ),
            );
            if self.boss_files_open {
                header_row =
                    header_row.child(
                        btn_subtle(div().id("boss-check-all-files").child(
                            if all_visible_checked {
                                i18n::t("取消全选")
                            } else {
                                i18n::t("全选")
                            },
                        ))
                        .on_click(cx.listener(Self::toggle_all_boss_candidates)),
                    );
            }
            let mut panel = div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .w_full()
                .child(header_row);
            if self.boss_files_open {
                let year_options: Vec<(Option<i64>, String)> = {
                    let mut years: Vec<i32> = self
                        .boss_candidates
                        .iter()
                        .map(|candidate| candidate.date.year)
                        .collect::<BTreeSet<_>>()
                        .into_iter()
                        .collect();
                    years.reverse();
                    let mut options: Vec<(Option<i64>, String)> =
                        vec![(None, i18n::t("全部年份").to_string())];
                    for year in years {
                        options.push((Some(i64::from(year)), trf!("{} 年", year)));
                    }
                    options
                };
                let month_options: Vec<(Option<i64>, String)> = {
                    let mut options = vec![(None, i18n::t("全部月份").to_string())];
                    for month in 1..=12u32 {
                        options.push((
                            Some(i64::from(month)),
                            trf!("{} 月", format!("{:02}", month)),
                        ));
                    }
                    options
                };
                let year_label = self
                    .boss_filter_year
                    .map(|year| trf!("{} 年", year))
                    .unwrap_or_else(|| i18n::t("全部年份").to_string());
                let month_label = self
                    .boss_filter_month
                    .map(|month| trf!("{} 月", format!("{:02}", month)))
                    .unwrap_or_else(|| i18n::t("全部月份").to_string());
                let filters_row = div()
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .w_full()
                    .child(boss_filter_select(
                        BossFilterMenu::Year,
                        i18n::t("年筛选"),
                        year_label,
                        self.boss_filter_year.map(i64::from),
                        year_options,
                        self.boss_filter_menu,
                        cx,
                    ))
                    .child(boss_filter_select(
                        BossFilterMenu::Month,
                        i18n::t("月筛选"),
                        month_label,
                        self.boss_filter_month.map(i64::from),
                        month_options,
                        self.boss_filter_menu,
                        cx,
                    ));
                panel = panel.child(filters_row);
                if visible_indices.is_empty() {
                    panel = panel.child(hint_para(i18n::t(
                        "当前年 / 月筛选条件下没有匹配的思维沉淀文件。",
                    )));
                } else {
                    let mut list = div()
                        .id("boss-files-list")
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .w_full()
                        .max_h(px(200.0))
                        .overflow_y_scroll()
                        .track_scroll(&self.boss_candidates_scroll)
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded_xl()
                        .border_1()
                        .border_color(rgb(pal().line_soft))
                        .bg(rgb(pal().paper));
                    for index in visible_indices {
                        let candidate = &self.boss_candidates[index];
                        let checked = self.boss_checked.contains(&candidate.key);
                        let key = candidate.key.clone();
                        let candidate_delete_armed = self
                            .boss_candidate_delete_armed
                            .as_deref()
                            .is_some_and(|armed| armed == candidate.key.as_str());
                        let mut row = div()
                            .id(format!("boss-file-{index}"))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .w_full()
                            .px(px(6.0))
                            .py(px(3.0))
                            .rounded_lg()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(pal().soft)))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.toggle_boss_candidate(key.clone(), cx)
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .size(px(12.0))
                                    .rounded(px(3.0))
                                    .border_1()
                                    .border_color(rgb(if checked {
                                        pal().accent
                                    } else {
                                        pal().line
                                    }))
                                    .bg(rgb(if checked { pal().accent } else { pal().surface }))
                                    .text_size(px(9.0))
                                    .text_color(rgb(pal().surface))
                                    .child(if checked { "✓" } else { "" }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(11.0))
                                    .text_color(rgb(if checked { pal().ink } else { pal().muted }))
                                    .child(config::shorten_home(&candidate.path)),
                            );
                        let dir_path = candidate.path.clone();
                        row = row.child(
                            div()
                                .id(format!("boss-file-open-{index}"))
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .px(px(6.0))
                                .py(px(2.0))
                                .rounded_lg()
                                .border_1()
                                .border_color(rgb(pal().line))
                                .bg(rgb(pal().surface))
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(pal().soft)))
                                .text_size(px(10.0))
                                .text_color(rgb(pal().muted))
                                .child(i18n::t("打开路径"))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    cx.stop_propagation();
                                    this.open_boss_candidate_dir(dir_path.clone(), cx);
                                })),
                        );
                        let delete_key = candidate.key.clone();
                        let delete_btn = if candidate_delete_armed {
                            div()
                                .id(format!("boss-file-delete-{index}"))
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .px(px(6.0))
                                .py(px(2.0))
                                .rounded_lg()
                                .border_1()
                                .border_color(rgb(pal().danger_line))
                                .bg(rgb(pal().danger_soft))
                                .text_color(rgb(pal().danger))
                                .text_size(px(10.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(pal().danger_line)))
                                .child(i18n::t("确认删除"))
                                .on_click(cx.listener(
                                    move |this, event: &ClickEvent, window, cx| {
                                        cx.stop_propagation();
                                        this.click_delete_boss_candidate(
                                            delete_key.clone(),
                                            event,
                                            window,
                                            cx,
                                        )
                                    },
                                ))
                        } else {
                            div()
                                .id(format!("boss-file-delete-{index}"))
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .px(px(6.0))
                                .py(px(2.0))
                                .rounded_lg()
                                .border_1()
                                .border_color(rgb(pal().line))
                                .bg(rgb(pal().surface))
                                .cursor_pointer()
                                .hover(|style| {
                                    style
                                        .border_color(rgb(pal().danger_line))
                                        .bg(rgb(pal().danger_soft))
                                        .text_color(rgb(pal().danger))
                                })
                                .text_size(px(10.0))
                                .text_color(rgb(pal().muted))
                                .child(i18n::t("删除"))
                                .on_click(cx.listener(
                                    move |this, event: &ClickEvent, window, cx| {
                                        cx.stop_propagation();
                                        this.click_delete_boss_candidate(
                                            delete_key.clone(),
                                            event,
                                            window,
                                            cx,
                                        )
                                    },
                                ))
                        };
                        row = row.child(delete_btn);
                        list = list.child(row);
                    }
                    panel = panel.child(list);
                }
            }
            calendar = calendar.child(panel);
        }
        let running = self.boss_run.is_some();
        let mut controls = div().flex().items_center().gap(px(8.0)).w_full().child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .child(range_summary),
        );
        controls = controls.child(
            div()
                .w(px(240.0))
                .flex_shrink_0()
                .px(px(10.0))
                .py(px(6.0))
                .rounded_lg()
                .border_1()
                .border_color(rgb(pal().line))
                .bg(rgb(pal().paper))
                .child(self.boss_report_name_input.clone()),
        );
        if running {
            controls = controls.child(
                btn_ghost(div().id("boss-cancel").child(i18n::t("取消生成")))
                    .on_click(cx.listener(Self::cancel_boss_report)),
            );
        } else {
            controls = controls.child(
                btn_primary(div().id("boss-generate").child(i18n::t("生成展示自我报告")))
                    .on_click(cx.listener(Self::start_boss_report)),
            );
        }
        calendar = calendar
            .child(controls)
            .child(hint_para(
                i18n::t("报告名称可在生成前自行填写（例如 年度复盘，保存为 年度复盘.md）；留空则使用时间范围（单日 2026-12-25.md，跨日 2026-12-01_2026-12-25.md）。若同名文件已存在，会自动在名称后追加数字（如 年度复盘2.md）。报告保存到 ~/.isme/report/sb/boss。"),
            ))
            .child(hint_para(
                i18n::t("材料来源：上方勾选的 ~/.isme/memory 全部文件（不区分机器人与文件类型，直接作为材料、不做文件合并）与所选日期内的群聊对话记录（按条目日期）；每行可「打开路径」或「删除」（需再次确认，删除后无法恢复）。没有任何材料时会提示并且不启动生成。"),
            ));
        if running {
            calendar = calendar.child(hint_para(i18n::t(
                "生成中：可点击“取消生成”中止；完成前不会写入报告文件。",
            )));
        }

        // ---- Report history and preview ----
        let report_dir = report::boss_report_dir().ok();
        let report_entries = report_dir
            .as_ref()
            .map(|dir| report::report_entries(dir))
            .unwrap_or_default();
        let mut reports_card = section_card(
            i18n::t("报告历史与预览"),
            i18n::t(
                "保存在 ~/.isme/report/sb/boss 下的 Markdown 报告（最新在前）；点击一行可预览，点「删除」并再次确认即可删除该报告文件。",
            ),
        );
        if report_entries.is_empty() {
            reports_card = reports_card.child(hint_para(i18n::t("还没有生成过报告。")));
        } else {
            let mut list = div()
                .id("boss-report-list")
                .flex()
                .flex_col()
                .gap(px(4.0))
                .w_full();
            for entry in &report_entries {
                let name = &entry.name;
                let active = self
                    .boss_preview
                    .as_ref()
                    .is_some_and(|(current, _)| current == name);
                let delete_armed = self.boss_report_delete_armed.as_deref() == Some(name.as_str());
                let name_value = name.clone();
                let mut detail = format!(
                    "{} · {}",
                    config::shorten_home(&entry.path),
                    format_memory_size(entry.size)
                );
                if let Some(modified) = &entry.modified {
                    detail.push_str(&trf!(" · 修改于 {}", modified));
                }
                let delete_value = name.clone();
                let delete_btn = if delete_armed {
                    div()
                        .id(format!("boss-report-delete-{name}"))
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .px(px(7.0))
                        .py(px(3.0))
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(pal().danger_line))
                        .bg(rgb(pal().danger_soft))
                        .text_color(rgb(pal().danger))
                        .text_size(px(11.0))
                        .line_height(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(pal().danger_line)))
                        .child(i18n::t("确认删除"))
                        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                            cx.stop_propagation();
                            this.click_delete_boss_report(delete_value.clone(), event, window, cx)
                        }))
                } else {
                    div()
                        .id(format!("boss-report-delete-{name}"))
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .px(px(6.0))
                        .py(px(3.0))
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(pal().line))
                        .bg(rgb(pal().surface))
                        .text_color(rgb(pal().muted))
                        .text_size(px(11.0))
                        .line_height(px(15.0))
                        .cursor_pointer()
                        .hover(|style| {
                            style
                                .border_color(rgb(pal().danger_line))
                                .bg(rgb(pal().danger_soft))
                                .text_color(rgb(pal().danger))
                        })
                        .child(i18n::t("删除"))
                        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                            cx.stop_propagation();
                            this.click_delete_boss_report(delete_value.clone(), event, window, cx)
                        }))
                };
                let row = div()
                    .id(format!("boss-report-{name}"))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .w_full()
                    .px(px(10.0))
                    .py(px(7.0))
                    .rounded_xl()
                    .border_1()
                    .border_color(rgb(if active {
                        pal().ok_line
                    } else {
                        pal().line_soft
                    }))
                    .bg(rgb(if active { pal().ok_soft } else { pal().paper }))
                    .cursor_pointer()
                    .hover(|style| style.border_color(rgb(pal().faint)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.open_boss_report(name_value.clone(), cx)
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(if active {
                                                pal().accent
                                            } else {
                                                pal().ink
                                            }))
                                            .child(name.clone()),
                                    )
                                    .when(active, |line| {
                                        line.child(
                                            div()
                                                .flex_shrink_0()
                                                .px(px(5.0))
                                                .py(px(1.0))
                                                .rounded(px(4.0))
                                                .bg(rgb(pal().surface))
                                                .border_1()
                                                .border_color(rgb(pal().ok_line))
                                                .text_size(px(9.5))
                                                .line_height(px(13.0))
                                                .text_color(rgb(pal().accent))
                                                .child(i18n::t("当前预览")),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(10.5))
                                    .line_height(px(15.0))
                                    .text_color(rgb(pal().muted))
                                    .child(detail),
                            ),
                    )
                    .child(delete_btn);
                list = list.child(row);
            }
            reports_card = reports_card.child(list);
        }
        if let Some((name, text)) = &self.boss_preview {
            let delete_armed = self.boss_report_delete_armed.as_deref() == Some(name.as_str());
            let delete_value = name.clone();
            let preview_delete_btn = if delete_armed {
                div()
                    .id("boss-preview-delete")
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(7.0))
                    .py(px(2.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(pal().danger_line))
                    .bg(rgb(pal().danger_soft))
                    .text_color(rgb(pal().danger))
                    .text_size(px(11.0))
                    .line_height(px(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(pal().danger_line)))
                    .child(i18n::t("确认删除"))
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        this.click_delete_boss_report(delete_value.clone(), event, window, cx)
                    }))
            } else {
                div()
                    .id("boss-preview-delete")
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(pal().line))
                    .bg(rgb(pal().surface))
                    .text_color(rgb(pal().muted))
                    .text_size(px(11.0))
                    .line_height(px(15.0))
                    .cursor_pointer()
                    .hover(|style| {
                        style
                            .border_color(rgb(pal().danger_line))
                            .bg(rgb(pal().danger_soft))
                            .text_color(rgb(pal().danger))
                    })
                    .child(i18n::t("删除报告"))
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        this.click_delete_boss_report(delete_value.clone(), event, window, cx)
                    }))
            };
            reports_card = reports_card
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(1.0))
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(rgb(pal().muted))
                                        .child(trf!("当前预览：{}", name)),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(10.5))
                                        .line_height(px(15.0))
                                        .text_color(rgb(pal().faint))
                                        .child(
                                            report_dir
                                                .as_ref()
                                                .map(|dir| config::shorten_home(&dir.join(name)))
                                                .unwrap_or_else(|| name.clone()),
                                        ),
                                ),
                        )
                        .child(preview_delete_btn),
                )
                .child(
                    div()
                        .id("boss-preview")
                        .w_full()
                        .px(px(14.0))
                        .py(px(12.0))
                        .rounded_xl()
                        .border_1()
                        .border_color(rgb(pal().line_soft))
                        .bg(rgb(pal().paper))
                        .child(memory_markdown_view(text)),
                );
        }

        body = body.child(config_card).child(calendar).child(reports_card);
        let scroll = div()
            .id("boss-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.boss_scroll)
            .child(
                div().w_full().flex().justify_center().child(
                    div()
                        .w_full()
                        .max_w(px(960.0))
                        .px(px(24.0))
                        .py(px(20.0))
                        .child(body),
                ),
            );

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(rgb(pal().paper))
            .child(scroll)
    }

    /// 渲染设置中某种合并方式的已启用 Skill 勾选行。
    /// Renders the enabled-skill toggle row for one merge mode on the Global Settings page.
    fn render_global_merge_skill_row(
        &self,
        mode: memory::MergeMode,
        selected: &BTreeSet<String>,
        cx: &mut Context<Self>,
    ) -> Div {
        let enabled: Vec<&Skill> = self.skills.iter().filter(|skill| skill.enabled).collect();
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .w_full()
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(rgb(pal().faint))
                    .child(trf!("附加 Skill（{}）", mode.label())),
            );
        if enabled.is_empty() {
            return row.child(
                div()
                    .text_size(px(10.5))
                    .text_color(rgb(pal().faint))
                    .child(i18n::t("暂无已启用的 Skill（可在左侧「凝练精华」页启用）")),
            );
        }
        let prefix = match mode {
            memory::MergeMode::Lossless => "global-merge-lossless-skill",
            memory::MergeMode::Compact => "global-merge-compact-skill",
        };
        for skill in &enabled {
            let active = selected.contains(&skill.id);
            let id = skill.id.clone();
            let chip = div()
                .id(format!("{prefix}-{id}"))
                .flex()
                .items_center()
                .px(px(8.0))
                .py(px(3.0))
                .rounded_lg()
                .border_1()
                .text_size(px(11.0))
                .line_height(px(15.0))
                .cursor_pointer()
                .child(skill.name.trim().to_string())
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.toggle_global_merge_skill(mode, &id, cx)
                }));
            let chip = if active {
                chip.bg(rgb(pal().ok_soft))
                    .border_color(rgb(pal().ok_line))
                    .text_color(rgb(pal().accent))
            } else {
                chip.bg(rgb(pal().surface))
                    .border_color(rgb(pal().line))
                    .text_color(rgb(pal().muted))
                    .hover(|style| {
                        style
                            .border_color(rgb(pal().faint))
                            .text_color(rgb(pal().ink))
                    })
            };
            row = row.child(chip);
        }
        row.child(
            div()
                .text_size(px(10.0))
                .text_color(rgb(pal().faint))
                .child(trf!("已选 {}/{}", selected.len(), enabled.len())),
        )
    }

    /// 渲染设置页。
    /// Renders the global settings page.
    fn render_global_settings(&self, cx: &mut Context<Self>) -> Div {
        let back = btn_ghost(
            div()
                .id("close-global-settings")
                .child(i18n::t("← 返回对话")),
        )
        .on_click(cx.listener(Self::close_global_settings));
        let header = div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .px(px(24.0))
            .py(px(12.0))
            .border_b_1()
            .border_color(rgb(pal().line_soft))
            .bg(rgb(pal().paper))
            .child(back)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(i18n::t("设置")),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(pal().muted))
                            .truncate()
                            .child(
                                i18n::t("全局默认值与全局环境变量；每个机器人自己的设置仍绑定在各机器人上。"),
                            ),
                    ),
            );

        let default_dir = if self.global.default_cwd.trim().is_empty() {
            config::default_cwd()
        } else {
            self.global.default_cwd.trim().to_string()
        };
        let expanded_dir = config::expand_tilde(&default_dir)
            .map(|path| config::shorten_home(&path))
            .unwrap_or_else(|_| default_dir.clone());

        let mut body = div().flex().flex_col().gap(px(14.0)).w_full();

        let cli_update_note = if self.cli_update_checking {
            i18n::t("正在检查 CLI 版本…").to_string()
        } else if self.cli_update_available_count() > 0 {
            trf!("{} 个 CLI 可更新", self.cli_update_available_count())
        } else {
            i18n::t("已配置 CLI 均为最新版本或暂不支持自动检查。").to_string()
        };
        body = body.child(
            section_card(
                i18n::t("CLI 更新检查"),
                i18n::t("应用启动时后台检查已配置机器人所用 CLI 的版本；发现新版本时，在侧栏与机器人卡片显示「可更新」角标。"),
            )
            .child(hint_para(cli_update_note))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        btn_subtle(
                            div()
                                .id("global-toggle-auto-cli-update-check")
                                .child(if self.global.auto_cli_update_check {
                                    i18n::t("关闭启动自动检查")
                                } else {
                                    i18n::t("开启启动自动检查")
                                }),
                        )
                        .on_click(cx.listener(Self::toggle_auto_cli_update_check)),
                    )
                    .child(
                        btn_primary(
                            div()
                                .id("global-open-cli-updates")
                                .child(i18n::t("查看 CLI 更新")),
                        )
                        .on_click(cx.listener(Self::open_cli_updates)),
                    ),
            ),
        );

        let internal_bot_name = if self.global.internal_bot_id.trim().is_empty() {
            i18n::t("沿用当前机器人").to_string()
        } else {
            self.bots
                .iter()
                .find(|bot| bot.id == self.global.internal_bot_id.trim())
                .map(|bot| bot.name.clone())
                .unwrap_or_else(|| i18n::t("沿用当前机器人").to_string())
        };
        let today_used = budget::today_total(&self.usage);
        let today_cost = self.usage.today_cost(
            self.global.input_price_per_million,
            self.global.output_price_per_million,
        );
        let today_internal = self
            .usage
            .days
            .get(&usage::today_key())
            .map(|day| {
                day.bots.values().fold(0u64, |sum, entry| {
                    sum.saturating_add(entry.internal_total())
                })
            })
            .unwrap_or(0);
        body = body.child(
            section_card(
                i18n::t("省 Token 策略"),
                i18n::t("在请求发出前精简上下文、预估输入并拦截超额自动触发；所有开关默认关闭，不影响原有行为。"),
            )
            .child(hint_para(trf!(
                "今日已消耗 {} tokens（含内部任务 {}，含估算值）。",
                today_used,
                today_internal
            )))
            .when(
                self.global.input_price_per_million > 0.0
                    || self.global.output_price_per_million > 0.0,
                |card| {
                    card.child(hint_para(trf!(
                        "今日估算费用 {}。",
                        format!("¥{today_cost:.2}")
                    )))
                },
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        btn_primary(
                            div()
                                .id("global-apply-recommended-budget")
                                .child(i18n::t("一键开启推荐配置")),
                        )
                        .on_click(cx.listener(Self::apply_recommended_budget)),
                    )
                    .child(
                        btn_subtle(
                            div()
                                .id("global-cycle-internal-bot")
                                .child(trf!("内部任务机器人：{}", internal_bot_name)),
                        )
                        .on_click(cx.listener(Self::cycle_internal_bot)),
                    ),
            )
            .child(
                toggle_row(
                    div().id("global-toggle-lean-context"),
                    i18n::t("精简上下文（省最多）"),
                    i18n::t("Skills 只注入名称、一句话用途与缓存路径，记忆只注入摘要与绝对路径；CLI 需要时自行读取全文。"),
                    self.global.lean_context,
                )
                .on_click(cx.listener(Self::toggle_lean_context)),
            )
            .child(
                toggle_row(
                    div().id("global-toggle-dedupe-requests"),
                    i18n::t("重复提交去重"),
                    trf!(
                        "{} 秒内同一机器人、同一任务与同一工作目录的完全相同提交不重复执行。",
                        budget::DEDUPE_WINDOW_SECS
                    ),
                    self.global.dedupe_requests,
                )
                .on_click(cx.listener(Self::toggle_dedupe_requests)),
            )
            .child(field_block(
                i18n::t("单请求输入预算（tokens）"),
                self.global_fields.max_request_input_tokens.clone(),
                i18n::t("0 表示不限制；超过上限的请求会在发送前被拦截，输入区会显示预估拆分。"),
            ))
            .child(field_block(
                i18n::t("每日总预算（tokens）"),
                self.global_fields.daily_budget_tokens.clone(),
                i18n::t("0 表示不限制；仅拦截定时、任务队列与通知等自动触发，人工请求不受此上限阻断。"),
            ))
            .child(field_block(
                i18n::t("输入单价（¥ / 百万 tokens）"),
                self.global_fields.input_price_per_million.clone(),
                i18n::t("留空或 0 表示不统计费用；填写后在消耗弹窗与设置页展示今日估算花费。"),
            ))
            .child(field_block(
                i18n::t("输出单价（¥ / 百万 tokens）"),
                self.global_fields.output_price_per_million.clone(),
                i18n::t("按输出 token 计费的单价；与输入单价一起用于估算费用。"),
            ))
            .child(field_block(
                i18n::t("每日费用预算（¥）"),
                self.global_fields.daily_cost_budget.clone(),
                i18n::t("0 表示不限制；仅拦截定时、任务队列与通知等自动触发，人工请求不受此上限阻断。"),
            ))
            .child(hint_para(i18n::t(
                "内部任务机器人用于凝练精华与思维沉淀合并；推荐搭配低成本模型，并已自动限制对话轮次与长度。",
            ))),
        );

        body = body.child(
            section_card(
                i18n::t("Dock 与菜单栏"),
                i18n::t("顶部状态栏常驻小图标与菜单工具栏；隐藏 Dock 图标后立即生效并保存到本机 global.json，仍可从顶部菜单栏打开对话、工作台与设置。"),
            )
            .child(hint_para(if self.global.hide_dock_icon {
                i18n::t("当前已隐藏 Dock 图标，使用顶部状态栏小图标访问应用。")
            } else {
                i18n::t("当前显示 Dock 图标，顶部状态栏小图标同时可用。")
            }))
            .child(
                div().flex().items_center().gap(px(8.0)).child(
                    btn_subtle(
                        div()
                            .id("global-toggle-hide-dock-icon")
                            .child(if self.global.hide_dock_icon {
                                i18n::t("显示 Dock 图标")
                            } else {
                                i18n::t("隐藏 Dock 图标")
                            }),
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.apply_hide_dock_icon(!this.global.hide_dock_icon, cx);
                    })),
                ),
            ),
        );

        body = body.child(
            section_card(
                i18n::t("外观主题"),
                i18n::t("全局界面配色，立即生效并保存到本机 ui.json；不属于任何单个机器人。"),
            )
            .child(theme_options_row(self.theme, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(pal().ink))
                            .child(i18n::t("群聊框大小")),
                    )
                    .child(hint_para(i18n::t(
                        "调整侧栏群聊条目框的大小，立即生效并保存到本机 ui.json；选中的群聊底色随当前主题变化。",
                    )))
                    .child(group_box_size_options_row(&self.group_box_size, cx)),
            ),
        );

        let lang_note = if self.ui_lang_draft != self.ui_lang_saved {
            trf!(
                "已选择 {}，点击“保存语言”后写入本机 ui.json，下次重启应用时生效。",
                language_label(&self.ui_lang_draft)
            )
        } else if self.ui_lang_saved != self.ui_lang {
            trf!(
                "已保存 {}，下次重启应用时自动生效（当前界面仍为{}）。",
                language_label(&self.ui_lang_saved),
                language_label(&self.ui_lang)
            )
        } else {
            trf!(
                "当前界面语言：{}。选择其它语言并点击“保存语言”后，下次重启应用时自动生效。",
                language_label(&self.ui_lang)
            )
        };
        let language_dirty = self.ui_lang_draft != self.ui_lang_saved;
        let save_lang_button = btn_primary(div().id("save-language").child(i18n::t("保存语言")));
        let save_lang_button = if language_dirty {
            save_lang_button
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| this.save_language(cx)))
        } else {
            save_lang_button.opacity(0.45)
        };
        body = body.child(
            section_card(
                i18n::t("语言 / Language"),
                i18n::t("选择界面语言后点击“保存语言”，保存到本机 ui.json 并在下次重启应用时自动生效；当前界面保持现有语言不变。"),
            )
            .child(language_options_row(
                &self.ui_lang,
                &self.ui_lang_saved,
                &self.ui_lang_draft,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(hint_para(lang_note))
                    .child(save_lang_button),
            ),
        );

        body = body.child(
            section_card(
                i18n::t("默认项目目录"),
                i18n::t("「项目进度」面板的默认工作目录，适用于新建机器人以及工作目录留空的机器人。"),
            )
            .child(field_block(
                i18n::t("默认项目目录"),
                self.global_fields.default_cwd.clone(),
                i18n::t("支持 ~/ 开头。机器人设置里的工作目录留空即跟随这里；单独填写过目录的机器人绑定自己的目录，不受这里影响。"),
            ))
            .child(hint_para(trf!("当前生效：{}（解析为 {}）", default_dir, expanded_dir))),
        );

        body = body.child(
            section_card(
                i18n::t("全局环境变量"),
                i18n::t("注入到所有机器人启动的 CLI 进程；机器人在自己设置里定义的同名变量优先。"),
            )
            .child(field_block(
                i18n::t("全局环境变量"),
                self.global_fields.global_env.clone(),
                i18n::t("分号分隔：KEY=VALUE; KEY2=VALUE2。以明文保存在本机 global.json。"),
            ))
            .child(hint_para(
                i18n::t("例：HTTPS_PROXY=http://127.0.0.1:7890; NO_COLOR=1。机器人自己的“环境变量”里定义同名变量时会覆盖这里的值；本机与 SSH 远程机器人都会注入。"),
            )),
        );

        body = body.child(
            section_card(
                i18n::t("记忆合并提示词与 Skill"),
                i18n::t("分别配置思维沉淀「无损合并」与「压缩合并」的自定义提示词和额外注入的 Skill；留空提示词时使用内置合并要求。随设置保存到 global.json。"),
            )
            .child(self.field_block_multiline(
                i18n::t("无损合并提示词（可选）"),
                self.global_fields.merge_lossless_prompt.clone(),
                i18n::t("填写后替代内置的无损合并要求（仍保留通用格式要求与来源记忆打包）；留空使用内置说明。"),
                MultilineTarget::GlobalMergeLossless,
                "edit-global-merge-lossless",
                cx,
            ))
            .child(self.render_global_merge_skill_row(
                memory::MergeMode::Lossless,
                &self.global_merge_lossless_skills,
                cx,
            ))
            .child(self.field_block_multiline(
                i18n::t("压缩合并提示词（可选）"),
                self.global_fields.merge_compact_prompt.clone(),
                i18n::t("填写后替代内置的压缩合并要求（仍保留通用格式要求与来源记忆打包）；留空使用内置说明。"),
                MultilineTarget::GlobalMergeCompact,
                "edit-global-merge-compact",
                cx,
            ))
            .child(self.render_global_merge_skill_row(
                memory::MergeMode::Compact,
                &self.global_merge_compact_skills,
                cx,
            ))
            .child(hint_para(
                i18n::t("合并时只注入这里勾选且当前已启用的 Skill；合并前请在「凝练精华」页启用对应 Skill。"),
            )),
        );

        body = body.child(
            section_card(
                i18n::t("备份与迁移"),
                i18n::t("导出配置与数据为 .ismebak 备份包（含校验码），可拷贝到新机器后导入恢复；导入前自动为现有顶层配置留存快照。"),
            )
            .child(field_block(
                i18n::t("导出路径"),
                self.backup_export_path.clone(),
                i18n::t("留空使用 ~/Downloads/isme-backup-<时间戳>.ismebak；也可填写自定义路径。"),
            ))
            .child(
                toggle_row(
                    div().id("backup-include-memory"),
                    i18n::t("包含思维沉淀"),
                    i18n::t("包含 ~/.isme/memory 下全部记忆文件；默认关闭以保持备份包小巧。"),
                    self.backup_include_memory,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.toggle_backup_option("memory", cx)
                })),
            )
            .child(
                toggle_row(
                    div().id("backup-include-reports"),
                    i18n::t("包含展示自我报告"),
                    i18n::t("包含 ~/.isme/report 下的历史报告文件。"),
                    self.backup_include_reports,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.toggle_backup_option("reports", cx)
                })),
            )
            .child(
                toggle_row(
                    div().id("backup-include-checkpoints"),
                    i18n::t("包含任务检查点快照"),
                    i18n::t("包含任务前工作区文件快照，用于导入后继续回滚。"),
                    self.backup_include_checkpoints,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.toggle_backup_option("checkpoints", cx)
                })),
            )
            .child(
                div().flex().items_center().gap(px(8.0)).w_full().child(
                    btn_primary(div().id("backup-export").child(i18n::t("导出备份")))
                        .on_click(cx.listener(Self::export_backup_now)),
                ),
            )
            .child(field_block(
                i18n::t("导入备份包路径"),
                self.backup_import_path.clone(),
                i18n::t("填写 .ismebak 文件路径后点击导入，需二次确认。"),
            ))
            .child(
                div().flex().items_center().gap(px(8.0)).w_full().child(
                    btn_subtle(
                        div()
                            .id("backup-import")
                            .child(if self.backup_armed {
                                i18n::t("确认导入")
                            } else {
                                i18n::t("导入并恢复")
                            }),
                    )
                    .on_click(cx.listener(Self::import_backup_now)),
                ),
            )
            .when(!self.backup_status.is_empty(), |card| {
                card.child(hint_para(trf!(
                    "备份状态：{}",
                    self.backup_status.clone()
                )))
            }),
        );

        let log_dir_display = startup_log_dir()
            .map(|dir| config::shorten_home(&dir))
            .unwrap_or_else(|| i18n::t("无法定位日志目录").to_string());
        let current_log_display = startup_log_path()
            .map(config::shorten_home)
            .unwrap_or_else(|| i18n::t("尚未创建（启动时自动生成）").to_string());
        body = body.child(
            section_card(
                i18n::t("启动日志"),
                i18n::t("每次启动都会在日志目录新建一个 isme_yyyyMMddHHmmss.log：记录启动过程、panic，以及每一条用户操作（鼠标按下、按键、输入框编辑摘要与各页面功能操作）；环境变量等敏感字段内容会自动脱敏。"),
            )
            .child(hint_para(trf!("日志目录：{}", log_dir_display)))
            .child(hint_para(trf!("本次启动日志：{}", current_log_display)))
            .child(
                div().flex().items_center().gap(px(8.0)).w_full().child(
                    btn_subtle(div().id("open-log-dir").child(i18n::t("打开日志目录")))
                        .on_click(cx.listener(Self::open_log_dir)),
                ),
            ),
        );

        let scroll = div()
            .id("global-settings-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.global_scroll)
            .child(
                div().w_full().flex().justify_center().child(
                    div()
                        .w_full()
                        .max_w(px(860.0))
                        .px(px(24.0))
                        .py(px(20.0))
                        .child(body),
                ),
            );

        let status_color = if self.global_error {
            pal().danger
        } else if self.global_status.is_empty() {
            pal().muted
        } else {
            pal().accent
        };
        let status_text = if self.global_status.is_empty() {
            i18n::t("修改后点击“保存设置”写入本机 global.json。").to_string()
        } else {
            self.global_status.clone()
        };
        let global_path = config::config_dir()
            .map(|dir| config::shorten_home(&dir.join("global.json")))
            .unwrap_or_else(|_| i18n::t("无法定位配置目录").to_string());
        let left = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(16.0))
                    .text_color(rgb(status_color))
                    .child(status_text),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(rgb(pal().faint))
                    .truncate()
                    .child(trf!("配置文件：{}", global_path)),
            );
        let actions = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .flex_shrink_0()
            .child(
                btn_ghost(div().id("reset-global-settings").child(i18n::t("恢复默认")))
                    .on_click(cx.listener(Self::reset_global_settings)),
            )
            .child(
                btn_primary(div().id("save-global-settings").child(i18n::t("保存设置")))
                    .on_click(cx.listener(Self::save_global_settings)),
            );
        let footer = div()
            .border_t_1()
            .border_color(rgb(pal().line_soft))
            .bg(rgb(pal().paper))
            .py(px(12.0))
            .child(
                div().w_full().flex().justify_center().child(
                    div()
                        .w_full()
                        .max_w(px(860.0))
                        .px(px(24.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(16.0))
                        .child(left)
                        .child(actions),
                ),
            );

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(rgb(pal().paper))
            .child(header)
            .child(scroll)
            .child(footer)
    }
}

impl Render for LightAgent {
    /// GPUI 根视图：按当前视图分发渲染。
    /// GPUI root render: dispatches to the active view.
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sidebar = self.render_sidebar(cx);
        let main = match self.view {
            View::Chat if self.bots.is_empty() => self.render_welcome(cx),
            View::Chat => self.render_chat(cx),
            View::GroupChat => self.render_group_chat(cx),
            View::Settings if self.bots.is_empty() => self.render_welcome(cx),
            View::Settings => self.render_settings(cx),
            View::Create => self.render_create(cx),
            View::CreateGroup => self.render_create_group(cx),
            View::Studio => self.render_studio(cx),
            View::Global => self.render_global_settings(cx),
        };
        let mut root = div()
            .id("app-root")
            .relative()
            .flex()
            .flex_row()
            .size_full()
            .bg(rgb(pal().paper))
            .text_color(rgb(pal().ink))
            .capture_any_mouse_down(cx.listener(Self::log_mouse_down))
            .capture_key_down(cx.listener(Self::log_key_down))
            .on_action(cx.listener(Self::select_prev_bot))
            .on_action(cx.listener(Self::select_next_bot))
            .on_action(cx.listener(Self::export_chat_action))
            .on_action(cx.listener(Self::open_settings_action))
            .on_action(cx.listener(Self::toggle_search_action))
            .on_action(cx.listener(Self::toggle_dock_icon_action))
            .on_action(cx.listener(Self::open_studio_action))
            .on_action(cx.listener(Self::open_chat_view_action))
            .child(sidebar);
        if !self.sidebar_collapsed {
            root = root.child(self.resize_handle(ResizeTarget::Sidebar, cx));
        }
        root = root.child(main);
        if let Some(popover) = self.render_usage_popover(cx) {
            root = root.child(popover);
        }
        if let Some(popover) = self.render_search_popover(cx) {
            root = root.child(popover);
        }
        if let Some(popover) = self.render_multiline_overlay(cx) {
            root = root.child(popover);
        }
        if let Some(modal) = self.render_me_role_modal(cx) {
            root = root.child(modal);
        }
        if let Some(modal) = self.render_group_manage_modal(cx) {
            root = root.child(modal);
        }
        if let Some(drag) = self.resize_drag {
            // While dragging, a full-window invisible layer tracks the pointer so
            // resizing keeps working even when it leaves the thin divider.
            let overlay = div()
                .id("resize-overlay")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .on_mouse_down(MouseButton::Left, cx.listener(Self::abort_resize))
                .on_mouse_move(cx.listener(Self::drag_resize))
                .on_mouse_up(MouseButton::Left, cx.listener(Self::end_resize))
                .on_mouse_up_out(MouseButton::Left, cx.listener(Self::end_resize));
            let overlay = if drag.target.is_vertical() {
                overlay.cursor_col_resize()
            } else {
                overlay.cursor_row_resize()
            };
            root = root.child(overlay);
        }
        root
    }
}

/// 打开 ISME_DEBUG_RESIZE 时把尺寸日志追加到 /tmp/isme_resize.log。
/// When ISME_DEBUG_RESIZE is set, appends pane-resize lines to /tmp/isme_resize.log.
fn resize_log(line: &str) {
    if std::env::var_os("ISME_DEBUG_RESIZE").is_some() {
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open("/tmp/isme_resize.log")
        {
            let _ = writeln!(file, "{line}");
        }
    }
}

/// 返回改动类型对应的徽标颜色。
/// Colour for a change kind's badge (modified amber, added accent, deleted danger).
fn change_color(kind: project::ChangeKind) -> u32 {
    match kind {
        project::ChangeKind::Modified => pal().amber,
        project::ChangeKind::Added => pal().accent,
        project::ChangeKind::Deleted => pal().danger,
    }
}

/// 渲染项目面板列内的小号居中占位说明。
/// Small centered placeholder note used inside the project pane columns.
/// 返回消耗色阶对应的颜色：白（无消耗）/ 灰 / 绿 / 黄 / 红递增。
/// Returns the colour for a usage level: white (none) / grey / green / yellow / red.
fn usage_level_color(level: u8) -> u32 {
    match level {
        1 => 0x9CA3AF,
        2 => 0x22C55E,
        3 => 0xF59E0B,
        4 => 0xEF4444,
        _ => 0xFFFFFF,
    }
}

/// 把 token 数格式化为带千分位的文本。
/// Formats a token count with thousands separators.
fn format_token_count(value: u64) -> String {
    let text = value.to_string();
    let len = text.len();
    let mut out = String::with_capacity(len + len / 3);
    for (idx, ch) in text.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// 渲染项目面板列内的小号居中占位说明。
/// Small centered placeholder note used inside the project pane columns.
fn pane_note(text: impl Into<SharedString>) -> Div {
    div()
        .px(px(12.0))
        .py(px(10.0))
        .text_size(px(11.0))
        .line_height(px(16.0))
        .text_color(rgb(pal().faint))
        .child(text.into())
}

/// 渲染小号标签胶囊（如「默认 · 排行最上」）。
/// Small pill tag such as Default · Top ranked.
fn tag_chip(text: &str, color: u32) -> Div {
    div()
        .flex_shrink_0()
        .px(px(7.0))
        .py(px(2.0))
        .rounded_full()
        .border_1()
        .border_color(rgb(pal().line))
        .bg(rgb(pal().surface))
        .text_size(px(9.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(color))
        .child(text.to_string())
}

/// 渲染改动类型的方形 M / A / D 徽标。
/// Square M / A / D badge for a change kind.
fn kind_chip(kind: project::ChangeKind) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .size(px(17.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(rgb(change_color(kind)))
        .bg(rgb(pal().surface))
        .text_size(px(10.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(change_color(kind)))
        .child(kind.badge())
}

/// 从字符串末尾按字符边界回退若干字节。
/// Removes up to bytes from the end of target, staying on a char boundary.
fn rollback_bytes(target: &mut String, bytes: usize) {
    if bytes == 0 || target.is_empty() {
        return;
    }
    let mut cut = target.len().saturating_sub(bytes);
    while cut < target.len() && !target.is_char_boundary(cut) {
        cut += 1;
    }
    target.truncate(cut);
}

/// 取日志末尾若干字符的摘要（用于错误摘要）。
/// Last max characters of a log, trimmed, for compact error summaries.
fn tail_summary(text: &str, max: usize) -> String {
    let trimmed = text.trim();
    let count = trimmed.chars().count();
    if count <= max {
        return trimmed.to_string();
    }
    let skip = count - max;
    let tail: String = trimmed.chars().skip(skip).collect();
    format!("…{}", tail.trim_start())
}

/// 按上限把文本追加到目标串并标记是否截断。
/// Appends chunk to target up to cap bytes, setting truncated when clipped.
fn append_capped(target: &mut String, chunk: &str, cap: usize, truncated: &mut bool) {
    if chunk.is_empty() {
        return;
    }
    if target.len() >= cap {
        *truncated = true;
        return;
    }
    let remaining = cap - target.len();
    if chunk.len() <= remaining {
        target.push_str(chunk);
    } else {
        let mut end = remaining;
        while end > 0 && !chunk.is_char_boundary(end) {
            end -= 1;
        }
        target.push_str(&chunk[..end]);
        *truncated = true;
    }
}

/// 把耗时格式化为 3.2s 或 N分M秒。
/// Formats a duration as 3.2s or N min M s.
fn format_duration(duration: Duration) -> String {
    let seconds = duration.as_secs_f64();
    if seconds < 60.0 {
        format!("{seconds:.1}s")
    } else {
        let total = duration.as_secs();
        trf!("{}分{}秒", total / 60, total % 60)
    }
}

/// 返回选项列表中 current 的下一个（循环）。
/// Returns the next option after current, wrapping around.
fn next_cycle(current: &str, options: &[&str]) -> String {
    if options.is_empty() {
        return String::new();
    }
    match options.iter().position(|option| *option == current) {
        Some(index) => options[(index + 1) % options.len()].to_string(),
        None => options[0].to_string(),
    }
}

/// 返回模式值的展示标签（空值显示 CLI 默认）。
/// Display label for a mode value; empty means CLI default.
fn mode_label(value: &str) -> String {
    if value.is_empty() {
        i18n::t("CLI 默认").to_string()
    } else {
        value.to_string()
    }
}

/// 返回工具预设的中文标签。
/// Chinese label for a tools preset.
fn tools_label(preset: &str) -> &'static str {
    match preset {
        "read_only" => i18n::t("只读工具"),
        "no_tools" => i18n::t("禁用工具"),
        "custom" => i18n::t("自定义规则"),
        _ => i18n::t("默认"),
    }
}

/// 返回指定 CLI 下工具预设的说明文案。
/// Returns the description of a tools preset for the given provider.
fn tools_preset_desc(provider: Provider, preset: &str) -> &'static str {
    match provider {
        Provider::Pi => match preset {
            "read_only" => i18n::t("Pi：传入 --tools read,grep,find,ls，仅保留只读工具。"),
            "no_tools" => i18n::t("Pi：传入 --no-tools，禁用全部内置、扩展、自定义与 MCP 工具。"),
            "custom" => i18n::t("Pi：自定义列表分别对应 --tools 与 --exclude-tools。"),
            _ => i18n::t("Pi：不传工具参数，沿用 Pi 自身默认工具（read、bash、edit、write 等）。"),
        },
        Provider::Qoder => match preset {
            "read_only" => {
                i18n::t("Qoder：传入 --tools Read,Grep,Glob 与 --allowed-tools Read,Grep,Glob。")
            }
            "no_tools" => i18n::t("Qoder：传入 --tools \"\"，禁用全部工具。"),
            "custom" => {
                i18n::t("Qoder：自定义规则分别传入 --allowed-tools 与 --disallowed-tools。")
            }
            _ => i18n::t("Qoder：不传工具参数，沿用 Qoder 默认工具集。"),
        },
        Provider::Claude => match preset {
            "read_only" => i18n::t("Claude：传入 --allowedTools Read,Grep,Glob，仅保留只读工具。"),
            "no_tools" => i18n::t("Claude：传入 --tools \"\"，禁用全部内置工具。"),
            "custom" => i18n::t("Claude：自定义规则分别传入 --allowedTools 与 --disallowedTools。"),
            _ => i18n::t("Claude：不传工具参数，沿用 Claude Code 默认工具集。"),
        },
        Provider::WorkBuddy => match preset {
            "read_only" => {
                i18n::t("WorkBuddy：传入 --allowedTools Read,Grep,Glob，仅保留只读工具。")
            }
            "no_tools" => i18n::t("WorkBuddy：传入 --tools \"\"，禁用全部内置工具。"),
            "custom" => {
                i18n::t("WorkBuddy：自定义规则分别传入 --allowedTools 与 --disallowedTools。")
            }
            _ => i18n::t("WorkBuddy：不传工具参数，沿用 WorkBuddy CLI 默认工具集。"),
        },
        _ => i18n::t("该 CLI 不支持通过 IsMe 设置工具过滤参数。"),
    }
}

/// 返回指定 CLI 下权限模式的说明文案。
/// Returns the description of a permission mode for the given provider.
fn permission_desc(provider: Provider, mode: &str) -> &'static str {
    match provider {
        Provider::Qoder => qoder_permission_desc(mode),
        Provider::Dsh => dsh_permission_desc(mode),
        Provider::Claude => match mode {
            "default" => i18n::t("default：常规权限流程；无交互时未批准的敏感操作会被拒绝。"),
            "acceptEdits" => {
                i18n::t("acceptEdits：自动批准工作区内文件编辑，其他操作仍按权限规则处理。")
            }
            "plan" => i18n::t("plan：只读规划模式，不修改文件。"),
            "auto" => i18n::t("auto：无人值守自动模式，由分类器审核敏感操作。"),
            "dontAsk" => i18n::t("dontAsk：不询问，未预先批准的操作直接拒绝。"),
            "bypassPermissions" => {
                i18n::t("bypassPermissions：跳过所有权限确认（高风险，请谨慎使用）。")
            }
            _ => i18n::t("未指定 --permission-mode，由 Claude Code 自身默认模式决定。"),
        },
        Provider::WorkBuddy => match mode {
            "default" => i18n::t("default：常规权限流程；无交互时未批准的操作会被拒绝。"),
            "acceptEdits" => {
                i18n::t("acceptEdits：自动批准工作区内文件编辑，其他操作仍按权限规则处理。")
            }
            "plan" => i18n::t("plan：只读规划模式，不修改文件。"),
            "auto" => i18n::t("auto：无人值守自动模式，由分类器审核敏感操作。"),
            "dontAsk" => i18n::t("dontAsk：不询问，未预先批准的操作直接拒绝。"),
            "bypassPermissions" => {
                i18n::t("bypassPermissions：跳过所有权限确认（高风险，请谨慎使用）。")
            }
            _ => i18n::t(
                "未指定 --permission-mode，由 WorkBuddy CLI 默认模式决定（非交互执行前建议选择 auto 或 bypassPermissions）。",
            ),
        },
        Provider::Codex => match mode {
            "read-only" => i18n::t("read-only：只读沙箱，不允许修改文件。"),
            "workspace-write" => i18n::t("workspace-write：允许在当前工作区写入。"),
            "danger-full-access" => {
                i18n::t("danger-full-access：跳过沙箱限制，可完全访问本机（请谨慎使用）。")
            }
            _ => i18n::t("未指定 --sandbox，Codex 默认在只读沙箱运行。"),
        },
        Provider::Gemini => match mode {
            "default" => i18n::t("default：每次工具调用都需要确认（无交互时会被拒绝）。"),
            "auto_edit" => i18n::t("auto_edit：自动批准文件编辑，Shell 等仍受限。"),
            "plan" => i18n::t("plan：只读规划模式。"),
            "yolo" => i18n::t("yolo：自动批准所有操作（请谨慎使用）。"),
            _ => i18n::t("未指定 --approval-mode，由 Gemini CLI 默认设置决定。"),
        },
        Provider::Qwen => match mode {
            "plan" => i18n::t("plan：只读规划模式。"),
            "default" => i18n::t("default：常规审批，需要确认的操作会被询问。"),
            "auto-edit" => i18n::t("auto-edit：自动批准文件编辑。"),
            "auto" => i18n::t("auto：自动批准大部分操作。"),
            "yolo" => i18n::t("yolo：自动批准所有操作（请谨慎使用）。"),
            _ => i18n::t("未指定 --approval-mode，由 Qwen Code 默认设置决定。"),
        },
        Provider::Cursor => match mode {
            "plan" => i18n::t("plan：只读规划模式（--mode plan）。"),
            "ask" => i18n::t("ask：仅问答，不修改文件（--mode ask）。"),
            "force" => i18n::t("force：自动应用文件修改并执行命令（--force，请谨慎使用）。"),
            _ => i18n::t("未指定权限参数：print 模式默认只提议修改，不直接执行。"),
        },
        Provider::Copilot => match mode {
            "allow_all_tools" => {
                i18n::t("allow_all_tools：传入 --allow-all-tools，自动批准所有工具。")
            }
            "assisted_approval" => {
                i18n::t("assisted_approval：传入 --assisted-approval，由安全评审自动批准安全操作。")
            }
            _ => i18n::t("未指定权限参数：非交互运行中需要批准的操作会被拒绝。"),
        },
        _ => "",
    }
}

/// 返回 Qoder CLI 的权限模式说明。
/// Permission-mode description specific to the Qoder CLI.
fn qoder_permission_desc(mode: &str) -> &'static str {
    match mode {
        "default" => {
            i18n::t("default：安全读取自动执行；需要确认的操作在 headless 下会被自动拒绝。")
        }
        "accept_edits" => i18n::t(
            "accept_edits：自动批准工作区内的文件编辑，Shell 与外部动作仍受限（官方推荐 headless 使用）。",
        ),
        "auto" => {
            i18n::t("auto：无人值守，安全读取与工作区编辑自动批准，风险动作由分类器判断或拒绝。")
        }
        "dont_ask" => i18n::t("dont_ask：从不询问，需要确认的动作直接拒绝。"),
        "plan" => i18n::t("plan：只读规划模式（内部映射为 default + Plan）。"),
        "bypass_permissions" => {
            i18n::t("bypass_permissions：跳过所有审批（YOLO），可执行高风险操作，请谨慎使用。")
        }
        _ => i18n::t("未指定 --permission-mode，由 Qoder 自身默认模式决定。"),
    }
}

/// 返回 DSH CLI 的权限模式说明。
/// Permission-mode description specific to the DSH CLI.
fn dsh_permission_desc(mode: &str) -> &'static str {
    match mode {
        "read-only" => i18n::t("read-only：只读模式，不允许修改文件。"),
        "workspace-write" => i18n::t("workspace-write：允许在当前工作区写入，工作区之外仍受限。"),
        "danger-full-access" => {
            i18n::t("danger-full-access：跳过沙箱限制，可完全访问本机（请谨慎使用）。")
        }
        _ => i18n::t("未指定 --permission-mode，由 DSH 自身默认配置决定。"),
    }
}

// ---------- Small UI builders ----------

/// 渲染彩色方形头像块。
/// Renders a coloured square avatar tile with text.
fn avatar_tile(text: &str, color: usize, size_px: f32, font_px: f32) -> Div {
    let hex = AVATAR_COLORS.get(color).copied().unwrap_or(pal().accent);
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .w(px(size_px))
        .h(px(size_px))
        .rounded(px(size_px * 0.28))
        .bg(rgb(hex))
        .text_color(rgb(pal().avatar_text))
        .text_size(px(font_px))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.to_string())
}

/// 牛头卡通头像的内嵌 PNG 字节（256×256，圆角已烘焙进 alpha 通道）。
/// Embedded PNG bytes of the cow cartoon avatar (256×256 with rounded corners baked into alpha).
const COW_AVATAR_PNG: &[u8] = include_bytes!("../assets/avatar_cow.png");
/// 马头卡通头像的内嵌 PNG 字节（256×256，圆角已烘焙进 alpha 通道）。
/// Embedded PNG bytes of the horse cartoon avatar (256×256 with rounded corners baked into alpha).
const HORSE_AVATAR_PNG: &[u8] = include_bytes!("../assets/avatar_horse.png");
/// 牛头卡通头像的底色（与插画背景一致，图片解码完成前作占位）。
/// Background colour of the cow cartoon avatar (matches the artwork, shown while the image decodes).
const COW_AVATAR_BG: u32 = 0xBAF6C3;
/// 马头卡通头像的底色（与插画背景一致，图片解码完成前作占位）。
/// Background colour of the horse cartoon avatar (matches the artwork, shown while the image decodes).
const HORSE_AVATAR_BG: u32 = 0xFBCF91;
/// 牛头头像的缓存图片句柄，避免每次重绘都复制 PNG 字节。
/// Cached cow avatar handle so repaints never copy the PNG bytes again.
static COW_AVATAR: OnceLock<Arc<Image>> = OnceLock::new();
/// 马头头像的缓存图片句柄，避免每次重绘都复制 PNG 字节。
/// Cached horse avatar handle so repaints never copy the PNG bytes again.
static HORSE_AVATAR: OnceLock<Arc<Image>> = OnceLock::new();

/// 返回卡通头像样式对应的内嵌图片与底色（首次使用时构建并缓存），文字头像或未知样式返回 `None`。
/// Returns the embedded image and background for a cartoon avatar style (cached on first use), or `None` for text avatars.
fn cartoon_avatar_image(style: &str) -> Option<(Arc<Image>, u32)> {
    match style {
        "cow" => Some((
            COW_AVATAR
                .get_or_init(|| {
                    Arc::new(Image::from_bytes(ImageFormat::Png, COW_AVATAR_PNG.to_vec()))
                })
                .clone(),
            COW_AVATAR_BG,
        )),
        "horse" => Some((
            HORSE_AVATAR
                .get_or_init(|| {
                    Arc::new(Image::from_bytes(
                        ImageFormat::Png,
                        HORSE_AVATAR_PNG.to_vec(),
                    ))
                })
                .clone(),
            HORSE_AVATAR_BG,
        )),
        _ => None,
    }
}

/// 渲染卡通头像块：圆角方形底色加内嵌插画（苦兮兮的牛头 / 马头），尺寸随 `size_px` 缩放。
/// Renders a cartoon avatar tile: a rounded square background plus the embedded artwork (haggard cow / horse), scaled by `size_px`.
fn cartoon_avatar_tile(image: Arc<Image>, bg: u32, size_px: f32) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .w(px(size_px))
        .h(px(size_px))
        .rounded(px(size_px * 0.28))
        .bg(rgb(bg))
        .overflow_hidden()
        .child(img(image).w(px(size_px)).h(px(size_px)))
}

/// 渲染机器人对应的头像块（牛头 / 马头卡通或文字头像）。
/// Renders the avatar tile for a bot (cow / horse cartoon or text avatar).
fn bot_avatar_tile(bot: &BotConfig, size_px: f32, font_px: f32) -> Div {
    if let Some((image, bg)) = cartoon_avatar_image(&bot.avatar_style) {
        cartoon_avatar_tile(image, bg, size_px)
    } else {
        avatar_tile(&bot.avatar, bot.avatar_color, size_px, font_px)
    }
}

/// Semantic tone of a status pill: green when ready, yellow while busy or
/// waiting, red when something needs attention (missing CLI / errors).
#[derive(Clone, Copy, PartialEq, Eq)]
enum StatusTone {
    Ready,
    Busy,
    Error,
}

/// 渲染状态胶囊。
/// Renders a status pill with the given tone and text.
/// Stable GPUI element id for a CLI update row.
fn cli_update_id(provider: Provider, command: &str) -> String {
    let mut out = format!("{provider:?}-{command}");
    for ch in ['/', '\\', ':', ' ', '.', '\'', '"'] {
        out = out.replace(ch, "_");
    }
    out
}

fn status_pill(tone: StatusTone, text: &str) -> Div {
    let (base, fg) = match tone {
        StatusTone::Ready => (pal().accent, pal().accent),
        StatusTone::Busy => (pal().amber, pal().amber_ink),
        StatusTone::Error => (pal().danger, pal().danger),
    };
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .px(px(10.0))
        .py(px(5.0))
        .rounded_full()
        .border_1()
        .border_color(rgb(base).opacity(0.42))
        .bg(rgb(base).opacity(0.16))
        .child(div().size(px(6.0)).rounded_full().bg(rgb(base)))
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(fg))
                .child(text.to_string()),
        )
}

/// 套用幽灵按钮样式。
/// Applies the ghost button style.
fn btn_ghost(inner: Stateful<Div>) -> Stateful<Div> {
    inner
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .px(px(12.0))
        .py(px(6.0))
        .rounded_lg()
        .border_1()
        .border_color(rgb(pal().line_soft))
        .bg(rgb(pal().surface))
        .text_color(rgb(pal().ink))
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .shadow_xs()
        .hover(|style| style.bg(rgb(pal().soft)).border_color(rgb(pal().line)))
}

/// 套用主按钮样式。
/// Applies the primary button style.
/// 渲染展示自我候选文件日期筛选的一个下拉选择框（触发按钮 + 选项列表）。
/// Renders one date-filter dropdown select (trigger + option list) for boss candidates.
fn boss_filter_select(
    kind: BossFilterMenu,
    title: &'static str,
    current: String,
    selected_value: Option<i64>,
    options: Vec<(Option<i64>, String)>,
    open: Option<BossFilterMenu>,
    cx: &mut Context<LightAgent>,
) -> gpui::AnyElement {
    let is_open = open == Some(kind);
    let prefix = kind.id_prefix();
    let mut block = div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .flex_1()
        .min_w_0()
        .child(
            div()
                .text_size(px(11.0))
                .text_color(rgb(pal().muted))
                .child(title),
        )
        .child(
            div()
                .id(format!("{prefix}-select"))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .w_full()
                .px(px(10.0))
                .py(px(6.0))
                .rounded_lg()
                .border_1()
                .border_color(rgb(pal().line))
                .bg(rgb(pal().surface))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(pal().soft)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.toggle_boss_filter_menu(kind, cx)
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(11.5))
                        .child(current),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(10.0))
                        .text_color(rgb(pal().muted))
                        .child(if is_open { "▴" } else { "▾" }),
                ),
        );
    if is_open {
        let mut menu = div()
            .id(format!("{prefix}-menu"))
            .flex()
            .flex_col()
            .w_full()
            .max_h(px(180.0))
            .overflow_y_scroll()
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .rounded_lg()
            .border_1()
            .border_color(rgb(pal().line))
            .bg(rgb(pal().surface));
        for (index, (value, label)) in options.into_iter().enumerate() {
            let selected = selected_value == value;
            let value_for_click = value;
            menu = menu.child(
                div()
                    .id(format!("{prefix}-option-{index}"))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .w_full()
                    .px(px(10.0))
                    .py(px(6.0))
                    .cursor_pointer()
                    .text_size(px(11.5))
                    .text_color(if selected {
                        rgb(pal().accent)
                    } else {
                        rgb(pal().ink)
                    })
                    .when(selected, |row| {
                        row.bg(rgb(pal().paper)).font_weight(FontWeight::SEMIBOLD)
                    })
                    .hover(|style| style.bg(rgb(pal().soft)))
                    .child(div().min_w_0().truncate().child(label))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(10.0))
                            .text_color(rgb(pal().accent))
                            .child(if selected { "✓" } else { "" }),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.choose_boss_filter(kind, value_for_click, cx)
                    })),
            );
        }
        block = block.child(menu);
    }
    block.into_any_element()
}

fn btn_primary(inner: Stateful<Div>) -> Stateful<Div> {
    inner
        .flex()
        .items_center()
        .justify_center()
        .px(px(16.0))
        .py(px(8.0))
        .rounded_lg()
        .bg(accent_gradient())
        .text_color(rgb(pal().accent_ink))
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .shadow(soft_shadow(0.22, 14.0, 4.0))
        .hover(|style| style.opacity(0.92))
}

/// 套用次要按钮样式。
/// Applies the subtle button style.
fn btn_subtle(inner: Stateful<Div>) -> Stateful<Div> {
    inner
        .flex()
        .items_center()
        .justify_center()
        .px(px(10.0))
        .py(px(5.0))
        .rounded_lg()
        .text_color(rgb(pal().muted))
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(|style| style.bg(rgb(pal().soft)).text_color(rgb(pal().ink)))
}

/// 把 `YYYYMMDD` 日期文件夹名显示为 `YYYY-MM-DD`，其它名称原样返回。
/// Formats a `YYYYMMDD` date folder name as `YYYY-MM-DD`; other names are returned unchanged.
fn format_chat_memory_date(name: &str) -> String {
    let bytes = name.as_bytes();
    if bytes.len() == 8 && bytes.iter().all(u8::is_ascii_digit) {
        format!("{}-{}-{}", &name[0..4], &name[4..6], &name[6..8])
    } else {
        name.to_string()
    }
}

/// 渲染思维沉淀预览的轻量 Markdown 视图。
/// Lightweight Markdown rendering for a Memory Warehouse preview (headings, quotes, fenced code).
fn memory_markdown_view(text: &str) -> Div {
    let mut doc = div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .w_full()
        .px(px(18.0))
        .py(px(14.0));
    // Length of the open code fence, or None outside a fenced block.
    let mut fence: Option<usize> = None;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if fence.is_some() {
            let closes = fence
                .map(|len| trimmed.trim_end() == "`".repeat(len))
                .unwrap_or(false);
            if closes {
                fence = None;
                continue;
            }
            doc = doc.child(
                div().w_full().px(px(8.0)).bg(rgb(pal().code_bg)).child(
                    div()
                        .font_family("Menlo")
                        .text_size(px(11.5))
                        .line_height(px(18.0))
                        .text_color(rgb(pal().code_text))
                        .child(line.to_string()),
                ),
            );
            continue;
        }
        if trimmed.starts_with("```") {
            fence = Some(trimmed.chars().take_while(|c| *c == '`').count());
            continue;
        }
        if let Some(title) = line.strip_prefix("# ") {
            doc = doc.child(
                div()
                    .pt(px(2.0))
                    .text_size(px(17.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(pal().ink))
                    .child(title.to_string()),
            );
        } else if let Some(title) = line.strip_prefix("## ") {
            doc = doc.child(
                div()
                    .pt(px(10.0))
                    .text_size(px(13.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(pal().accent))
                    .child(title.to_string()),
            );
        } else if let Some(title) = line.strip_prefix("### ") {
            doc = doc.child(
                div()
                    .pt(px(6.0))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(pal().ink))
                    .child(title.to_string()),
            );
        } else if let Some(title) = line.strip_prefix("#### ") {
            doc = doc.child(
                div()
                    .pt(px(4.0))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(pal().ink))
                    .child(title.to_string()),
            );
        } else if let Some(quote) = line.strip_prefix("> ") {
            doc = doc.child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(17.0))
                    .text_color(rgb(pal().muted))
                    .child(quote.to_string()),
            );
        } else if line.trim().is_empty() {
            doc = doc.child(div().h(px(6.0)).flex_shrink_0());
        } else {
            doc = doc.child(
                div()
                    .text_size(px(12.5))
                    .line_height(px(19.0))
                    .text_color(rgb(pal().ink))
                    .child(line.to_string()),
            );
        }
    }
    doc
}

/// 把字节数格式化为可读大小。
/// Formats a byte size for display (B / KB / MB).
fn format_memory_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// 渲染一行弱化提示文字。
/// Renders one muted hint paragraph.
fn hint_para(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.0))
        .line_height(px(18.0))
        .text_color(rgb(pal().muted))
        .child(text.into())
}

/// 渲染一次 CLI 一键安装任务的进度与输出摘要。
/// Renders the progress and output summary of one CLI one-click install job.
fn install_job_feedback(job: &CliInstallJob) -> Div {
    let provider = job.provider.label();
    let (ok_tone, status_line) = if job.running {
        (
            true,
            trf!("正在安装 {}：{}", provider, job.provider.install_command()),
        )
    } else if job.success {
        (
            true,
            trf!("{} 安装命令已执行完成，已自动重新检测。", provider),
        )
    } else if let Some(err) = &job.error {
        (false, trf!("{} 安装失败：{}", provider, err))
    } else if let Some(code) = job.code {
        (false, trf!("{} 安装失败（退出码 {}）。", provider, code))
    } else {
        (false, trf!("{} 安装失败。", provider))
    };
    let mut card = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .p(px(12.0))
        .rounded_xl()
        .border_1()
        .border_color(rgb(if ok_tone {
            pal().ok_line
        } else {
            pal().danger_line
        }))
        .bg(rgb(if ok_tone {
            pal().ok_soft
        } else {
            pal().danger_soft
        }))
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(if ok_tone { pal().accent } else { pal().danger }))
                .child(status_line),
        );
    if !job.output.trim().is_empty() {
        card = card.child(
            div()
                .id("install-cli-output")
                .w_full()
                .max_h(px(180.0))
                .overflow_y_scroll()
                .p(px(10.0))
                .rounded_lg()
                .bg(rgb(pal().code_bg))
                .font_family("Menlo")
                .text_size(px(11.0))
                .line_height(px(16.0))
                .text_color(rgb(pal().code_text))
                .child(job.output.clone()),
        );
    }
    card
}

/// 渲染设置分区卡片（标题与副标题）。
/// Builds a settings section card with title and subtitle.
fn section_card(title: &'static str, subtitle: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .p(px(20.0))
        .w_full()
        .rounded_2xl()
        .border_1()
        .border_color(rgb(pal().line_soft))
        .bg(rgb(pal().surface))
        .shadow(soft_shadow(0.06, 24.0, 8.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(pal().ink))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .text_color(rgb(pal().muted))
                        .child(subtitle),
                ),
        )
}

/// 渲染带标签与提示的表单字段块。
/// Builds a labelled form field around a text input.
fn field_block(
    label: &'static str,
    input: Entity<TextInput>,
    hint: impl Into<SharedString>,
) -> Div {
    let hint: SharedString = hint.into();
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .w_full()
        .min_w_0()
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .child(label),
        )
        .child(input)
        .when(!hint.is_empty(), |element| {
            element.child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(17.0))
                    .text_color(rgb(pal().muted))
                    .child(hint),
            )
        })
}

/// 渲染开关的开启 / 关闭视觉。
/// Renders the on / off visual of a toggle switch.
fn toggle_visual(on: bool) -> Div {
    let track = div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .w(px(34.0))
        .h(px(20.0))
        .px(px(3.0))
        .rounded_full()
        .bg(if on {
            rgb(pal().accent)
        } else {
            rgb(pal().toggle_off)
        });
    let track = if on {
        track.justify_end()
    } else {
        track.justify_start()
    };
    track.child(div().size(px(14.0)).rounded_full().bg(rgb(pal().knob)))
}

/// 渲染一行开关设置（标题、副标题与开关）。
/// Wraps a clickable control in a settings row with title, subtitle and toggle visual.
fn toggle_row(
    inner: Stateful<Div>,
    title: &'static str,
    subtitle: impl Into<SharedString>,
    on: bool,
) -> Stateful<Div> {
    let subtitle: SharedString = subtitle.into();
    inner
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .w_full()
        .px(px(12.0))
        .py(px(10.0))
        .rounded_lg()
        .border_1()
        .border_color(rgb(pal().line_soft))
        .bg(rgb(pal().paper))
        .cursor_pointer()
        .hover(|style| style.bg(rgb(pal().soft)))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .min_w_0()
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .line_height(px(16.0))
                        .text_color(rgb(pal().muted))
                        .child(subtitle),
                ),
        )
        .child(toggle_visual(on))
}

/// 渲染一行循环选择设置（标题、副标题与当前值）。
/// Wraps a clickable control in a settings row with title, subtitle and current value.
fn cycle_row(
    inner: Stateful<Div>,
    title: &'static str,
    subtitle: impl Into<SharedString>,
    value: impl Into<SharedString>,
) -> Stateful<Div> {
    let subtitle: SharedString = subtitle.into();
    let value: SharedString = value.into();
    inner
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .w_full()
        .px(px(12.0))
        .py(px(10.0))
        .rounded_lg()
        .border_1()
        .border_color(rgb(pal().line_soft))
        .bg(rgb(pal().paper))
        .cursor_pointer()
        .hover(|style| style.bg(rgb(pal().soft)))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .min_w_0()
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .line_height(px(16.0))
                        .text_color(rgb(pal().muted))
                        .child(subtitle),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .flex_shrink_0()
                .child(
                    div()
                        .px(px(10.0))
                        .py(px(4.0))
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(pal().line))
                        .bg(rgb(pal().surface))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .child(value),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(rgb(pal().faint))
                        .child(i18n::t("切换")),
                ),
        )
}

/// 本次启动的日志文件路径（首次写入时在 `~/.isme/log` 下创建）。
/// Log file path for this launch (created under `~/.isme/log` on first write).
static STARTUP_LOG: OnceLock<Option<PathBuf>> = OnceLock::new();

/// 返回本次启动的日志文件路径：目录 `~/.isme/log`（0700），文件 `isme_yyyyMMddHHmmss.log`（0600）。
/// Returns this launch's log path: `~/.isme/log` (0700), file `isme_yyyyMMddHHmmss.log` (0600).
fn startup_log_path() -> Option<&'static Path> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    STARTUP_LOG
        .get_or_init(|| {
            let home = config::home_dir()?;
            let dir = home.join(".isme").join("log");
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&dir)
                .ok()?;
            let (stamp, readable) = memory::now_stamp();
            let digits: String = stamp.chars().filter(|ch| ch.is_ascii_digit()).collect();
            let path = dir.join(format!("isme_{digits}.log"));
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(&path)
                .ok()?;
            let _ = writeln!(
                file,
                "[{readable}] 启动 IsMe {}（pid {}）",
                env!("CARGO_PKG_VERSION"),
                std::process::id()
            );
            Some(path)
        })
        .as_deref()
}

/// 返回启动日志目录 `~/.isme/log`。
/// Returns the startup log directory `~/.isme/log`.
fn startup_log_dir() -> Option<PathBuf> {
    config::home_dir().map(|home| home.join(".isme").join("log"))
}

/// 把一行带时间戳的日志追加到本次启动的日志文件。
/// Appends one timestamped line to this launch's log file.
fn startup_log(line: &str) {
    use std::io::Write;
    let Some(path) = startup_log_path() else {
        return;
    };
    if let Ok(mut file) = std::fs::OpenOptions::new().append(true).open(path) {
        let (_, readable) = memory::now_stamp();
        let _ = writeln!(file, "[{readable}] {line}");
    }
}

/// 把一条用户行为写入本次启动日志（统一「用户行为」前缀，便于检索与审计）。
/// Writes one user action to this launch's log with the unified 用户行为 prefix.
fn log_action(action: &str) {
    startup_log(&format!("用户行为：{action}"));
}

/// 安装启动日志 panic 钩子：把 panic 位置、消息与回溯写入本次启动日志后再交给原钩子。
/// Installs the panic hook: writes panic location, message and backtrace to the launch log, then chains.
fn install_startup_log_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()))
            .unwrap_or_else(|| "未知位置".to_string());
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .map(|text| (*text).to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "未知 panic 内容".to_string());
        let backtrace = std::backtrace::Backtrace::force_capture();
        startup_log(&format!("PANIC at {location}: {payload}\n{backtrace}"));
        previous(info);
    }));
}

/// 应用入口：解析参数、初始化 GPUI 并打开主窗口。
/// Application entry point: parses args, initialises GPUI and opens the main window.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--selftest") {
        std::process::exit(selftest::run());
    }
    if let Some(code) = ipc::dispatch_cli_args(&args) {
        std::process::exit(code);
    }

    install_startup_log_hook();
    let _ = startup_log_path();
    if !args.is_empty() {
        startup_log(&format!("启动参数：{}", args.join(" ")));
    }

    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            startup_log("GPUI 应用回调已启动");
            // Match the native titlebar and chrome to the saved theme (light by default).
            let theme = config::config_dir()
                .map(|dir| config::load_ui(&dir).theme)
                .unwrap_or_default();
            apply_window_theme(theme, cx);
            let hide_dock_icon = config::config_dir()
                .map(|dir| config::load_global(&dir).hide_dock_icon)
                .unwrap_or_default();
            apply_dock_policy(hide_dock_icon, cx);
            input::bind_keys(cx);
            cx.on_action(|_: &QuitApp, cx| {
                log_action("退出应用（QuitApp）");
                cx.quit()
            });
            cx.on_app_quit(|_cx| {
                log_action("退出应用");
                async {}
            })
            .detach();
            cx.on_window_closed(|_cx, _window_id| {
                log_action("关闭主窗口");
            })
            .detach();
            cx.bind_keys([
                KeyBinding::new("cmd-q", QuitApp, None),
                KeyBinding::new("up", SelectPrevBot, None),
                KeyBinding::new("down", SelectNextBot, None),
                KeyBinding::new("cmd-shift-e", ExportChat, None),
                KeyBinding::new("cmd-,", OpenSettings, None),
                KeyBinding::new("cmd-k", ToggleSearch, None),
            ]);

            let bounds = Bounds::centered(None, size(px(1380.0), px(840.0)), cx);
            let opening = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("IsMe".into()),
                        ..Default::default()
                    }),
                    app_id: Some("dev.isme.app".into()),
                    window_min_size: Some(size(px(1100.0), px(700.0))),
                    ..Default::default()
                },
                |window, cx| cx.new(|cx| LightAgent::new(window, cx)),
            );

            cx.spawn(async move |cx| match opening.await {
                Ok(window) => {
                    let _ = cx.update(|cx| {
                        window.update(cx, |this, window, cx| {
                            this.start_menubar(cx);
                            this.focus_prompt(window, cx);
                        })
                    });
                }
                Err(err) => {
                    startup_log(&format!("打开主窗口失败：{err}"));
                }
            })
            .detach();

            cx.activate(true);
        });
}
