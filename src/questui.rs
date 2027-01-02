//! QuestUI 设计系统令牌（依据 `DESIGN.md`）。
//! QuestUI design-system tokens defined by `DESIGN.md`: layered dark-brown surfaces,
//! primary gold, deep red and royal purple accents, parchment text, ornate serif typography
//! and subtle angular radii with coloured gold-glow elevation.
//!
//! `DESIGN.md` 指定 Cinzel / Spectral / Fira Code；若本机未安装则自动回退到 macOS
//! 自带衬线（Songti SC）与等宽（Menlo）字体，保持雕琢感与中文可读性。

use gpui::{
    Background, BoxShadow, Div, FontWeight, Hsla, ParentElement, SharedString, Styled, div,
    linear_color_stop, linear_gradient, point, px, rgb,
};
use std::sync::OnceLock;

/// Primary Gold：主操作、强调与鎏金描边。
pub const GOLD: u32 = 0xCA8A04;
/// Primary Gold 亮边与渐变起点。
pub const GOLD_BRIGHT: u32 = 0xDAA520;
/// Primary Gold 深填充与悬停色。
pub const GOLD_DEEP: u32 = 0xB8780A;
/// Secondary Deep Red：警示与危险。
pub const DEEP_RED: u32 = 0x991B1B;
/// Destructive 按钮描边。
pub const RED_BORDER: u32 = 0xB91C1C;
/// Destructive 按钮悬停填充。
pub const RED_DEEP: u32 = 0x7F1D1D;
/// Tertiary Royal Purple：稀有、魔法与特殊元素。
pub const ROYAL_PURPLE: u32 = 0x581C87;
/// 页面背景（深棕，绝不用纯黑）。
pub const BG: u32 = 0x1A0F0A;
/// 卡片默认底色。
pub const SURFACE: u32 = 0x2C1A10;
/// 抬升卡片 / 幽灵按钮 / 悬浮层底色。
pub const ELEVATED: u32 = 0x3D2517;
/// 标准描边色。
pub const BORDER: u32 = 0x5C3D2E;
/// 羊皮纸正文色（绝不用纯白）。
pub const PARCHMENT: u32 = 0xF5E6D3;
/// 次级文字色。
pub const MUTED: u32 = 0xBFA98A;
/// 任务完成 / 健康成功色。
pub const SUCCESS: u32 = 0x22C55E;
/// 错误状态文字色。
pub const ERROR_TEXT: u32 = 0xF87171;
/// Okabe-Ito 天蓝（晨曦堡色盲友好强调色）。
pub const OKABE_BLUE: u32 = 0x56B4E9;
/// Okabe-Ito 朱红（晨曦堡色盲友好危险色）。
pub const OKABE_VERMILION: u32 = 0xD55E00;
/// 秘境紫金主题的强调紫（在深棕底上保持足够对比度）。
pub const ARCANE_VIOLET: u32 = 0xB06BD6;

/// 字体规范名（DESIGN.md）。
pub const FONT_HEADLINE_CANONICAL: &str = "Cinzel";
pub const FONT_BODY_CANONICAL: &str = "Spectral";
pub const FONT_MONO_CANONICAL: &str = "Fira Code";
/// 未安装规范字体时的 macOS 衬线 / 等宽回退。
pub const FONT_HEADLINE_FALLBACK: &str = "Songti SC";
pub const FONT_BODY_FALLBACK: &str = "Songti SC";
pub const FONT_MONO_FALLBACK: &str = "Menlo";

/// 8px 基准间距刻度：xs / sm / md / lg / xl / 2xl / 3xl。
pub const SPACING: [f32; 7] = [4.0, 8.0, 16.0, 24.0, 32.0, 48.0, 64.0];
/// 中世纪棱角圆角刻度：sm(2) / default(4) / md(6) / lg(8) / full。
pub const RADII: [f32; 5] = [2.0, 4.0, 6.0, 8.0, 9999.0];
/// 字号刻度：Display / H1 / H2 / H3 / H4 / Body LG / Body / Body SM / Caption / Code。
pub const TYPE_SCALE: [f32; 10] = [40.0, 32.0, 24.0, 20.0, 16.0, 18.0, 16.0, 14.0, 12.0, 14.0];

/// 检测本机是否安装了指定字体族（按字体文件名匹配，单次缓存）。
fn font_installed(canonical: &str) -> bool {
    let needle: String = canonical
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect();
    let mut dirs = vec![
        "/System/Library/Fonts".to_string(),
        "/System/Library/Fonts/Supplemental".to_string(),
        "/Library/Fonts".to_string(),
    ];
    if let Ok(home) = std::env::var("HOME") {
        dirs.push(format!("{home}/Library/Fonts"));
    }
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            let compact: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
            if compact.contains(&needle) {
                return true;
            }
        }
    }
    false
}

fn choose_font(canonical: &'static str, fallback: &'static str) -> &'static str {
    if font_installed(canonical) {
        canonical
    } else {
        fallback
    }
}

/// 当前生效的三套字体族（标题 / 正文 / 等宽）。
pub fn fonts() -> (&'static str, &'static str, &'static str) {
    static FONTS: OnceLock<(&'static str, &'static str, &'static str)> = OnceLock::new();
    *FONTS.get_or_init(|| {
        (
            choose_font(FONT_HEADLINE_CANONICAL, FONT_HEADLINE_FALLBACK),
            choose_font(FONT_BODY_CANONICAL, FONT_BODY_FALLBACK),
            choose_font(FONT_MONO_CANONICAL, FONT_MONO_FALLBACK),
        )
    })
}

/// 标题 / 界面标签字体。
pub fn headline_font() -> &'static str {
    fonts().0
}

/// 正文字体。
pub fn body_font() -> &'static str {
    fonts().1
}

/// 代码等宽字体。
pub fn mono_font() -> &'static str {
    fonts().2
}

/// 鎏金辉光阴影：#CA8A04 彩色柔光叠加贴边接触影，无纯黑投影。
/// Colored gold-glow shadow with a tight contact shadow (DESIGN.md Elevation).
pub fn gold_shadow(alpha: f32, blur: f32, y: f32) -> Vec<BoxShadow> {
    let glow: Hsla = rgb(GOLD).opacity(alpha).into();
    let contact: Hsla = rgb(GOLD).opacity(alpha * 0.55).into();
    vec![
        BoxShadow {
            color: glow,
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

/// sm 阴影（1px offset / 3px blur / 15%）：按钮与小件。
pub fn button_shadow() -> Vec<BoxShadow> {
    gold_shadow(0.15, 3.0, 1.0)
}

/// default 阴影（2px offset / 8px blur / 20%）：卡片与面板。
pub fn card_shadow() -> Vec<BoxShadow> {
    gold_shadow(0.20, 8.0, 2.0)
}

/// md 阴影（4px offset / 16px blur / 25%）：抬升面板。
pub fn elevated_shadow() -> Vec<BoxShadow> {
    gold_shadow(0.25, 16.0, 4.0)
}

/// lg 阴影（8px offset / 32px blur / 30%）：弹窗与宝库面板。
pub fn modal_shadow() -> Vec<BoxShadow> {
    gold_shadow(0.30, 32.0, 8.0)
}

/// glow 阴影（20px / 40%）：选中与激活态。
pub fn active_glow() -> Vec<BoxShadow> {
    gold_shadow(0.40, 20.0, 0.0)
}

/// 鎏金渐变（#DAA520 → #B8780A），用于主按钮与品牌徽记。
pub fn gold_gradient() -> Background {
    linear_gradient(
        135.0,
        linear_color_stop(rgb(GOLD_BRIGHT), 0.0),
        linear_color_stop(rgb(GOLD_DEEP), 1.0),
    )
}

/// 重要卡片 / 任务标题的 2px 鎏金顶边装饰。
pub fn gold_top_accent() -> Div {
    div().w_full().h(px(2.0)).bg(rgb(GOLD))
}

/// 雕琢感标题文本（Cinzel 风格），按传入字号与字重排版。
pub fn headline(text: impl Into<SharedString>, size: f32, weight: FontWeight) -> Div {
    div()
        .font_family(headline_font())
        .text_size(px(size))
        .line_height(px(size * 1.2))
        .font_weight(weight)
        .text_color(rgb(PARCHMENT))
        .child(text.into())
}
