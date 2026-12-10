//! Studio themes: what the scene is drawn on and the colour of every glass panel over it.
//!
//! Thirty themes in five groups, like the reading backgrounds of Yejian PDF: six studio themes
//! made for particles, and Yejian's own twenty-four (solid, gradient, texture, atmosphere) with
//! their names and colours. A theme is light or dark; the panels, text and controls follow it,
//! as Yejian's palette follows the polarity of its background. Accents and a custom backdrop
//! (any three colours, a glow and any pattern) make the rest.

use std::cell::Cell;

use crate::ui::i18n::UiLang;
use egui::Color32;
use hive_gpu::{BackdropPattern, BackdropStyle};
use serde::{Deserialize, Serialize};

/// Groups of the theme picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeGroup {
    Studio,
    Solid,
    Gradient,
    Texture,
    Atmosphere,
}

impl ThemeGroup {
    pub const ALL: [Self; 5] = [
        Self::Studio,
        Self::Solid,
        Self::Gradient,
        Self::Texture,
        Self::Atmosphere,
    ];

    pub fn label(self, lang: UiLang) -> &'static str {
        match self {
            Self::Studio => lang.tr("工作室", "Studio"),
            Self::Solid => lang.tr("素色", "Solid"),
            Self::Gradient => lang.tr("渐变", "Gradient"),
            Self::Texture => lang.tr("纹理", "Texture"),
            Self::Atmosphere => lang.tr("氛围", "Ambient"),
        }
    }
}

/// Accent colour of controls, lenses and highlights.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    /// The theme's own accent.
    #[default]
    Auto,
    Blue,
    Vermilion,
    Jade,
    Amber,
    Violet,
    Rose,
    Graphite,
}

impl Accent {
    pub const ALL: [Self; 8] = [
        Self::Auto,
        Self::Blue,
        Self::Vermilion,
        Self::Jade,
        Self::Amber,
        Self::Violet,
        Self::Rose,
        Self::Graphite,
    ];

    pub fn label(self, lang: UiLang) -> &'static str {
        match self {
            Self::Auto => lang.tr("跟随主题", "Theme"),
            Self::Blue => lang.tr("冰蓝", "Glass blue"),
            Self::Vermilion => lang.tr("朱砂", "Vermilion"),
            Self::Jade => lang.tr("翡翠", "Jade"),
            Self::Amber => lang.tr("琥珀", "Amber"),
            Self::Violet => lang.tr("紫晶", "Violet"),
            Self::Rose => lang.tr("海棠", "Rose"),
            Self::Graphite => lang.tr("石墨", "Graphite"),
        }
    }

    /// The accent on a dark and on a light theme (`Auto` falls back to blue).
    pub fn color(self, dark: bool) -> Color32 {
        let (d, l) = match self {
            Self::Auto | Self::Blue => ((110, 200, 255), (0, 102, 210)),
            Self::Vermilion => ((240, 112, 92), (188, 56, 40)),
            Self::Jade => ((84, 214, 168), (8, 120, 88)),
            Self::Amber => ((246, 188, 92), (154, 86, 10)),
            Self::Violet => ((176, 150, 255), (112, 72, 214)),
            Self::Rose => ((255, 126, 168), (190, 40, 102)),
            Self::Graphite => ((226, 230, 238), (52, 56, 64)),
        };
        let (r, g, b) = if dark { d } else { l };
        Color32::from_rgb(r, g, b)
    }
}

/// Overrides the light/dark polarity a theme gives the panels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UiTone {
    #[default]
    Auto,
    Dark,
    Light,
}

/// The interface face is independent of the color theme and the math font.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterfaceFont {
    #[default]
    WenKai,
    NotoSans,
    NotoSerif,
    XiaoWei,
}

impl InterfaceFont {
    pub const ALL: [Self; 4] = [Self::WenKai, Self::NotoSans, Self::NotoSerif, Self::XiaoWei];

    pub fn label(self, lang: UiLang) -> &'static str {
        match self {
            Self::WenKai => lang.tr("霞鹜文楷", "LXGW WenKai"),
            Self::NotoSans => lang.tr("Noto 黑体", "Noto Sans CJK SC"),
            Self::NotoSerif => lang.tr("Noto 宋体", "Noto Serif CJK SC"),
            Self::XiaoWei => lang.tr("站酷小薇", "ZCOOL XiaoWei"),
        }
    }
}

/// One built-in theme.
#[derive(Debug, Clone, Copy)]
pub struct ThemePreset {
    pub id: &'static str,
    pub name_zh: &'static str,
    pub name_en: &'static str,
    pub desc_zh: &'static str,
    pub desc_en: &'static str,
    pub group: ThemeGroup,
    pub dark: bool,
    /// Top, middle, bottom (0xRRGGBB).
    pub stops: [u32; 3],
    pub glow: (u32, f32),
    pub pattern: BackdropPattern,
    pub pattern_color: (u32, f32),
    pub accent: Accent,
}

#[allow(clippy::too_many_arguments)]
const fn t(
    id: &'static str,
    name_zh: &'static str,
    name_en: &'static str,
    desc_zh: &'static str,
    desc_en: &'static str,
    group: ThemeGroup,
    dark: bool,
    stops: [u32; 3],
) -> ThemePreset {
    ThemePreset {
        id,
        name_zh,
        name_en,
        desc_zh,
        desc_en,
        group,
        dark,
        stops,
        glow: (0, 0.0),
        pattern: BackdropPattern::None,
        pattern_color: (0, 0.0),
        accent: Accent::Auto,
    }
}

const fn glow(mut p: ThemePreset, color: u32, strength: f32) -> ThemePreset {
    p.glow = (color, strength);
    p
}

const fn pattern(
    mut p: ThemePreset,
    kind: BackdropPattern,
    color: u32,
    strength: f32,
) -> ThemePreset {
    p.pattern = kind;
    p.pattern_color = (color, strength);
    p
}

const fn accent(mut p: ThemePreset, a: Accent) -> ThemePreset {
    p.accent = a;
    p
}

use BackdropPattern as P;
use ThemeGroup as G;

/// The built-in themes, in picker order. The first is the default.
pub const THEMES: &[ThemePreset] = &[
    // Studio: made for particles on a dark stage.
    accent(
        glow(
            t(
                "studio_navy",
                "深空",
                "Deep Space",
                "深海军蓝渐变与青色柔光（默认）",
                "Deep navy gradient with a teal glow (default)",
                G::Studio,
                true,
                [0x131B2B, 0x0D1320, 0x080B10],
            ),
            0x296B9E,
            0.22,
        ),
        Accent::Blue,
    ),
    t(
        "graphite",
        "石墨",
        "Graphite",
        "中性炭灰，颜色最不干扰数据",
        "Neutral charcoal: the least colour around your data",
        G::Studio,
        true,
        [0x222327, 0x18191C, 0x0F1012],
    ),
    accent(
        glow(
            t(
                "abyss",
                "深渊",
                "Abyss",
                "深海青蓝，冷静通透",
                "Deep-sea teal, cool and clear",
                G::Studio,
                true,
                [0x0B2C3A, 0x06192A, 0x020A10],
            ),
            0x1E8FA0,
            0.25,
        ),
        Accent::Jade,
    ),
    accent(
        pattern(
            glow(
                t(
                    "nebula",
                    "星云",
                    "Nebula",
                    "紫红星云与点点星光",
                    "A violet nebula scattered with stars",
                    G::Studio,
                    true,
                    [0x26133D, 0x140A24, 0x07040F],
                ),
                0x9A3FA8,
                0.25,
            ),
            P::StarrySky,
            0xE8DDFF,
            0.75,
        ),
        Accent::Violet,
    ),
    accent(
        pattern(
            t(
                "blueprint",
                "蓝图",
                "Blueprint",
                "工程蓝图底色与网格",
                "Engineering blueprint with a grid",
                G::Studio,
                true,
                [0x14507F, 0x0E3A66, 0x0A2A4D],
            ),
            P::Grid,
            0x8DBDE6,
            0.32,
        ),
        Accent::Amber,
    ),
    t(
        "lab_white",
        "实验室白",
        "Lab White",
        "明亮洁净的浅色工作台",
        "A bright, clean light bench",
        G::Studio,
        false,
        [0xF7F9FC, 0xEEF2F7, 0xE2E8EF],
    ),
    // Yejian PDF: solid.
    accent(
        t(
            "rice_paper",
            "宣纸",
            "Rice Paper",
            "温润柔和的浅米白底色",
            "Warm, gentle off-white rice paper",
            G::Solid,
            false,
            [0xF3EFE6, 0xF3EFE6, 0xF3EFE6],
        ),
        Accent::Vermilion,
    ),
    t(
        "snow_white",
        "雪白",
        "Snow White",
        "干净通透的纯净亮白",
        "Clean, crisp bright white",
        G::Solid,
        false,
        [0xF6F7F9, 0xF6F7F9, 0xF6F7F9],
    ),
    accent(
        t(
            "cyan_mist",
            "青雾",
            "Cyan Mist",
            "清淡微凉的青灰浅色",
            "Subtle cool cyan-tinted mist",
            G::Solid,
            false,
            [0xE5ECEA, 0xE5ECEA, 0xE5ECEA],
        ),
        Accent::Jade,
    ),
    accent(
        t(
            "sand_beige",
            "米沙",
            "Sand Beige",
            "柔和自然的暖沙色",
            "Soft, natural warm sand",
            G::Solid,
            false,
            [0xEAE1D0, 0xEAE1D0, 0xEAE1D0],
        ),
        Accent::Amber,
    ),
    accent(
        t(
            "ink_night",
            "墨夜",
            "Ink Night",
            "沉静深邃的墨黑夜色",
            "Deep, calm ink-black night",
            G::Solid,
            true,
            [0x12151B, 0x12151B, 0x12151B],
        ),
        Accent::Vermilion,
    ),
    t(
        "pine_soot",
        "松烟",
        "Pine Soot",
        "温润不刺眼的深炭灰",
        "Soft charcoal pine soot",
        G::Solid,
        true,
        [0x1E2126, 0x1E2126, 0x1E2126],
    ),
    // Yejian PDF: gradient.
    accent(
        t(
            "dawn",
            "晨曦",
            "Dawn",
            "晨光微暖的米粉渐变",
            "Warm early-morning blush",
            G::Gradient,
            false,
            [0xFBF7F0, 0xF5E4D3, 0xE7D8DE],
        ),
        Accent::Rose,
    ),
    accent(
        t(
            "dusk_cloud",
            "暮云",
            "Dusk Cloud",
            "暮色紫云的深色渐变",
            "Dusky violet clouds",
            G::Gradient,
            true,
            [0x1A1D2C, 0x2E2A42, 0x473644],
        ),
        Accent::Violet,
    ),
    accent(
        t(
            "distant_mountain",
            "远山",
            "Distant Mountain",
            "远山青黛的层叠渐变",
            "Layered blue-green hills",
            G::Gradient,
            false,
            [0xEEF3F1, 0xD3DFDC, 0xB4C6C5],
        ),
        Accent::Jade,
    ),
    t(
        "sea_salt",
        "海盐",
        "Sea Salt",
        "清透海盐蓝的浅色渐变",
        "Clear sea-salt blue",
        G::Gradient,
        false,
        [0xF4FAFC, 0xDDECF2, 0xC9E0EA],
    ),
    glow(
        t(
            "night_voyage",
            "夜航",
            "Night Voyage",
            "深夜航行的蓝黑渐变",
            "Blue-black night at sea",
            G::Gradient,
            true,
            [0x08101C, 0x102238, 0x17304A],
        ),
        0x2F6FA8,
        0.16,
    ),
    accent(
        glow(
            t(
                "aurora",
                "极光",
                "Aurora",
                "幽绿极光掠过夜空",
                "Green aurora over the night sky",
                G::Gradient,
                true,
                [0x0A121D, 0x12313A, 0x1B243A],
            ),
            0x3FBF9F,
            0.2,
        ),
        Accent::Jade,
    ),
    // Yejian PDF: texture.
    accent(
        pattern(
            t(
                "linen",
                "亚麻",
                "Linen",
                "细密亚麻织纹",
                "Fine woven linen",
                G::Texture,
                false,
                [0xEAE4D7, 0xE6DFD0, 0xDDD5C4],
            ),
            P::Linen,
            0xD3C9B5,
            0.55,
        ),
        Accent::Amber,
    ),
    pattern(
        t(
            "paper_grain",
            "纸纹",
            "Paper Grain",
            "带纤维的手工纸",
            "Handmade paper with fibres",
            G::Texture,
            false,
            [0xEFE9DC, 0xEBE4D5, 0xE3DBC9],
        ),
        P::PaperGrain,
        0xDCD2BE,
        0.6,
    ),
    pattern(
        t(
            "marble",
            "大理石",
            "Marble",
            "冷白大理石与灰色纹理",
            "Cool white marble with grey veins",
            G::Texture,
            false,
            [0xE8EAEC, 0xDEE1E5, 0xCFD4D9],
        ),
        P::Marble,
        0xA9B1BA,
        0.4,
    ),
    accent(
        pattern(
            t(
                "wood_desk",
                "木桌",
                "Wood Desk",
                "深色木纹书桌",
                "A dark wooden desk",
                G::Texture,
                true,
                [0x2B211A, 0x33271E, 0x3A2C22],
            ),
            P::WoodDesk,
            0x4E3A2A,
            0.7,
        ),
        Accent::Amber,
    ),
    pattern(
        t(
            "terrazzo",
            "水磨石",
            "Terrazzo",
            "温暖的水磨石碎石",
            "Warm terrazzo chips",
            G::Texture,
            false,
            [0xE7E4DF, 0xDCD8D0, 0xC8C2B8],
        ),
        P::Terrazzo,
        0xA79E90,
        0.7,
    ),
    pattern(
        t(
            "charcoal",
            "炭黑",
            "Charcoal",
            "炭笔晕染的深灰",
            "Smudged charcoal grey",
            G::Texture,
            true,
            [0x191A1D, 0x1E2024, 0x24262B],
        ),
        P::Charcoal,
        0x30333A,
        0.8,
    ),
    // Yejian PDF: atmosphere.
    accent(
        pattern(
            t(
                "starry_sky",
                "星空",
                "Starry Sky",
                "深蓝夜空与繁星",
                "A deep blue sky full of stars",
                G::Atmosphere,
                true,
                [0x0C1220, 0x121C33, 0x1B2947],
            ),
            P::StarrySky,
            0xDDE6FF,
            0.9,
        ),
        Accent::Blue,
    ),
    accent(
        pattern(
            t(
                "candlelight",
                "烛光",
                "Candlelight",
                "暖黄烛光照亮的夜",
                "A night lit by a warm candle",
                G::Atmosphere,
                true,
                [0x1E1612, 0x2E2118, 0x4A311E],
            ),
            P::Candlelight,
            0x9A6334,
            0.7,
        ),
        Accent::Amber,
    ),
    pattern(
        t(
            "rain_window",
            "雨窗",
            "Rain Window",
            "雨夜玻璃窗上的水痕",
            "Rain running down a window at night",
            G::Atmosphere,
            true,
            [0x17212B, 0x1F2E3B, 0x2B3E4F],
        ),
        P::RainWindow,
        0x8FA6BA,
        0.35,
    ),
    accent(
        pattern(
            t(
                "tundra",
                "苔原",
                "Tundra",
                "苔原上低垂的薄雾",
                "Low mist over the tundra",
                G::Atmosphere,
                true,
                [0x182220, 0x20302C, 0x2B3D38],
            ),
            P::Tundra,
            0x5E7A70,
            0.6,
        ),
        Accent::Jade,
    ),
    accent(
        pattern(
            t(
                "sunset",
                "落日",
                "Sunset",
                "地平线上的落日余晖",
                "The last light on the horizon",
                G::Atmosphere,
                true,
                [0x281D27, 0x4B2A33, 0x7A4236],
            ),
            P::Sunset,
            0xE8925A,
            0.7,
        ),
        Accent::Vermilion,
    ),
    pattern(
        t(
            "blank_space",
            "留白",
            "Blank Space",
            "近乎无物的安静留白",
            "Quiet, almost empty space",
            G::Atmosphere,
            false,
            [0xF2F1EE, 0xEEEDE9, 0xE5E3DD],
        ),
        P::BlankSpace,
        0xD6D3CB,
        0.6,
    ),
];

pub fn find_theme(id: &str) -> Option<&'static ThemePreset> {
    THEMES.iter().find(|t| t.id == id)
}

pub fn rgb(hex: u32) -> [f32; 3] {
    [
        ((hex >> 16) & 0xFF) as f32 / 255.0,
        ((hex >> 8) & 0xFF) as f32 / 255.0,
        (hex & 0xFF) as f32 / 255.0,
    ]
}

pub fn color32(c: [f32; 3]) -> Color32 {
    let b = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgb(b(c[0]), b(c[1]), b(c[2]))
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Relative luminance of an sRGB colour (WCAG).
pub fn luminance(c: [f32; 3]) -> f32 {
    let lin = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

/// A backdrop the user composed (persisted).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomBackdrop {
    pub stops: [[f32; 3]; 3],
    pub glow: [f32; 4],
    /// Index into [`BackdropPattern::ALL`].
    pub pattern: u8,
    pub pattern_color: [f32; 4],
}

impl Default for CustomBackdrop {
    fn default() -> Self {
        Self::from_preset(&THEMES[0])
    }
}

impl CustomBackdrop {
    pub fn from_preset(p: &ThemePreset) -> Self {
        let pc = rgb(p.pattern_color.0);
        let g = rgb(p.glow.0);
        Self {
            stops: p.stops.map(rgb),
            glow: [g[0], g[1], g[2], p.glow.1],
            pattern: BackdropPattern::ALL
                .iter()
                .position(|k| *k == p.pattern)
                .unwrap_or(0) as u8,
            pattern_color: [pc[0], pc[1], pc[2], p.pattern_color.1],
        }
    }

    pub fn pattern_kind(&self) -> BackdropPattern {
        BackdropPattern::ALL
            .get(self.pattern as usize)
            .copied()
            .unwrap_or_default()
    }

    pub fn sanitized(mut self) -> Self {
        let unit = |v: f32| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        for s in &mut self.stops {
            *s = s.map(unit);
        }
        self.glow = self.glow.map(unit);
        self.pattern_color = self.pattern_color.map(unit);
        if self.pattern as usize >= BackdropPattern::ALL.len() {
            self.pattern = 0;
        }
        self
    }

    /// Light or dark, judged by the middle of the gradient.
    pub fn is_dark(&self) -> bool {
        luminance(self.stops[1]) < 0.35
    }
}

/// Everything the appearance settings decide (persisted).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceState {
    pub interface_font: InterfaceFont,
    /// A built-in theme id, or `custom`.
    pub theme_id: String,
    pub accent: Accent,
    pub tone: UiTone,
    pub custom: CustomBackdrop,
    /// × the strength of textures and atmospheres.
    pub pattern_strength: f32,
    /// × the glow.
    pub glow_strength: f32,
}

impl Default for AppearanceState {
    fn default() -> Self {
        Self {
            interface_font: InterfaceFont::default(),
            theme_id: THEMES[0].id.to_string(),
            accent: Accent::Auto,
            tone: UiTone::Auto,
            custom: CustomBackdrop::default(),
            pattern_strength: 1.0,
            glow_strength: 1.0,
        }
    }
}

pub const CUSTOM_THEME_ID: &str = "custom";

impl AppearanceState {
    pub fn sanitized(mut self) -> Self {
        if self.theme_id != CUSTOM_THEME_ID && find_theme(&self.theme_id).is_none() {
            self.theme_id = THEMES[0].id.to_string();
        }
        self.custom = self.custom.sanitized();
        let fix = |v: f32| {
            if v.is_finite() {
                v.clamp(0.0, 2.0)
            } else {
                1.0
            }
        };
        self.pattern_strength = fix(self.pattern_strength);
        self.glow_strength = fix(self.glow_strength);
        self
    }

    /// The backdrop the current theme draws (the custom one for `custom`).
    pub fn backdrop(&self) -> CustomBackdrop {
        match find_theme(&self.theme_id) {
            Some(p) if self.theme_id != CUSTOM_THEME_ID => CustomBackdrop::from_preset(p),
            _ => self.custom,
        }
    }

    /// Starts a custom theme from whatever is on screen now.
    pub fn begin_custom(&mut self) {
        if self.theme_id != CUSTOM_THEME_ID {
            self.custom = self.backdrop();
            self.theme_id = CUSTOM_THEME_ID.to_string();
        }
    }

    pub fn is_dark(&self) -> bool {
        match self.tone {
            UiTone::Dark => true,
            UiTone::Light => false,
            UiTone::Auto => match find_theme(&self.theme_id) {
                Some(p) if self.theme_id != CUSTOM_THEME_ID => p.dark,
                _ => self.custom.is_dark(),
            },
        }
    }

    fn theme_accent(&self) -> Accent {
        match (self.accent, find_theme(&self.theme_id)) {
            (Accent::Auto, Some(p)) => p.accent,
            (a, _) => a,
        }
    }

    /// The backdrop as the GPU draws it.
    pub fn backdrop_style(&self, pixels_per_point: f32) -> BackdropStyle {
        let b = self.backdrop();
        BackdropStyle {
            stops: b.stops,
            glow: [
                b.glow[0],
                b.glow[1],
                b.glow[2],
                (b.glow[3] * self.glow_strength).clamp(0.0, 1.0),
            ],
            glow_center: [0.5, 0.32],
            pattern: b.pattern_kind(),
            pattern_color: [
                b.pattern_color[0],
                b.pattern_color[1],
                b.pattern_color[2],
                (b.pattern_color[3] * self.pattern_strength).clamp(0.0, 1.0),
            ],
            pattern_scale: pixels_per_point.max(0.5),
            seed: 7,
        }
    }

    /// The colours of the interface on this theme.
    pub fn palette(&self) -> Palette {
        let dark = self.is_dark();
        let mid = self.backdrop().stops[1];
        Palette::new(dark, self.theme_accent().color(dark), mid)
    }
}

/// The colours of the interface: text, accents, washes and the panels' glass tint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub text: Color32,
    pub text2: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_dim: Color32,
    pub amber: Color32,
    pub amber_dim: Color32,
    pub emerald: Color32,
    pub emerald_dim: Color32,
    pub rose: Color32,
    pub rose_dim: Color32,
    /// Calibrated resting interactive control and card border (>= 3.0:1 against `panel_tint`).
    pub border: Color32,
    /// Calibrated hovered/open interactive control border (>= 3.0:1 against `panel_tint`).
    pub border_strong: Color32,
    /// sRGB tint of panel glass, harmonised with the backdrop.
    pub panel_tint: [f32; 3],
    /// Popups and menus.
    pub window_fill: Color32,
    /// The window's clear colour (behind everything, rarely seen).
    pub clear: Color32,
}

impl Palette {
    pub fn new(dark: bool, accent: Color32, backdrop_mid: [f32; 3]) -> Self {
        let dim = |c: Color32, a: u8| Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a);
        if dark {
            let tint = mix3(backdrop_mid, [0.045, 0.055, 0.08], 0.62);
            Self {
                dark,
                text: Color32::from_rgb(236, 241, 248),
                text2: Color32::from_rgb(172, 182, 198),
                muted: Color32::from_rgb(124, 136, 156),
                accent,
                accent_dim: dim(accent, 46),
                amber: Color32::from_rgb(255, 196, 92),
                amber_dim: Color32::from_rgba_unmultiplied(255, 196, 92, 40),
                emerald: Color32::from_rgb(72, 222, 160),
                emerald_dim: Color32::from_rgba_unmultiplied(72, 222, 160, 40),
                rose: Color32::from_rgb(255, 112, 132),
                rose_dim: Color32::from_rgba_unmultiplied(255, 112, 132, 40),
                border: Color32::from_rgba_premultiplied(104, 104, 104, 104),
                border_strong: Color32::from_rgba_premultiplied(140, 140, 140, 140),
                panel_tint: tint,
                window_fill: Color32::from_rgba_unmultiplied(
                    ((tint[0] * 255.0) as u8).saturating_add(6),
                    ((tint[1] * 255.0) as u8).saturating_add(8),
                    ((tint[2] * 255.0) as u8).saturating_add(12),
                    246,
                ),
                clear: color32(mix3(backdrop_mid, [0.0, 0.0, 0.0], 0.4)),
            }
        } else {
            let tint = mix3(backdrop_mid, [0.985, 0.985, 0.99], 0.72);
            Self {
                dark,
                text: Color32::from_rgb(29, 29, 31),
                text2: Color32::from_rgb(84, 84, 92),
                muted: Color32::from_rgb(106, 106, 114),
                accent,
                accent_dim: dim(accent, 38),
                amber: Color32::from_rgb(154, 86, 10),
                amber_dim: Color32::from_rgba_unmultiplied(154, 86, 10, 34),
                emerald: Color32::from_rgb(12, 122, 74),
                emerald_dim: Color32::from_rgba_unmultiplied(12, 122, 74, 34),
                rose: Color32::from_rgb(196, 42, 56),
                rose_dim: Color32::from_rgba_unmultiplied(196, 42, 56, 34),
                border: Color32::from_rgba_premultiplied(0, 0, 0, 118),
                border_strong: Color32::from_rgba_premultiplied(0, 0, 0, 148),
                panel_tint: tint,
                window_fill: Color32::from_rgba_unmultiplied(
                    (tint[0] * 255.0).min(250.0) as u8,
                    (tint[1] * 255.0).min(250.0) as u8,
                    (tint[2] * 255.0).min(252.0) as u8,
                    248,
                ),
                clear: color32(backdrop_mid),
            }
        }
    }

    /// A wash for controls on glass: white on dark themes, ink on light ones (premultiplied).
    pub fn wash(&self, alpha: u8) -> Color32 {
        if self.dark {
            Color32::from_rgba_premultiplied(alpha, alpha, alpha, alpha)
        } else {
            Color32::from_rgba_premultiplied(0, 0, 0, alpha)
        }
    }

    /// The strongest contrast: white on dark themes, near-black on light ones.
    pub fn strong(&self) -> Color32 {
        if self.dark {
            Color32::WHITE
        } else {
            Color32::from_rgb(10, 10, 12)
        }
    }
}

impl Default for Palette {
    fn default() -> Self {
        AppearanceState::default().palette()
    }
}

thread_local! {
    static CURRENT: Cell<Option<Palette>> = const { Cell::new(None) };
}

/// The palette of the frame being drawn.
pub fn pal() -> Palette {
    CURRENT.with(|c| c.get()).unwrap_or_default()
}

/// Sets the palette for the frames that follow.
pub fn set_pal(p: Palette) {
    CURRENT.with(|c| c.set(Some(p)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thirty_unique_themes_with_yejian_groups_of_six() {
        assert_eq!(THEMES.len(), 30);
        let mut ids: Vec<&str> = THEMES.iter().map(|t| t.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 30, "ids are unique");
        for g in ThemeGroup::ALL {
            assert_eq!(THEMES.iter().filter(|t| t.group == g).count(), 6, "{g:?}");
        }
        assert!(find_theme(CUSTOM_THEME_ID).is_none());
    }

    #[test]
    fn declared_polarity_matches_the_colours() {
        for t in THEMES {
            let dark = luminance(rgb(t.stops[1])) < 0.35;
            assert_eq!(
                dark,
                t.dark,
                "{} is declared {}",
                t.id,
                if t.dark { "dark" } else { "light" }
            );
        }
    }

    #[test]
    fn text_keeps_contrast_on_its_panels() {
        use crate::ui::glass::{GlassKind, GlassPrefs};
        use crate::ui::theme::{apply_palette, card_frame};

        let ratio = |a: f32, b: f32| (a.max(b) + 0.05) / (a.min(b) + 0.05);
        let lum = |c: Color32| {
            luminance([
                c.r() as f32 / 255.0,
                c.g() as f32 / 255.0,
                c.b() as f32 / 255.0,
            ])
        };
        let composite_over = |fg: Color32, bg: [f32; 3]| -> [f32; 3] {
            let a = fg.a() as f32 / 255.0;
            let inv = 1.0 - a;
            [
                (fg.r() as f32 / 255.0 + bg[0] * inv).clamp(0.0, 1.0),
                (fg.g() as f32 / 255.0 + bg[1] * inv).clamp(0.0, 1.0),
                (fg.b() as f32 / 255.0 + bg[2] * inv).clamp(0.0, 1.0),
            ]
        };

        let explicit_accents = [
            ("accent_blue", Accent::Blue),
            ("accent_vermilion", Accent::Vermilion),
            ("accent_jade", Accent::Jade),
            ("accent_amber", Accent::Amber),
            ("accent_violet", Accent::Violet),
            ("accent_rose", Accent::Rose),
            ("accent_graphite", Accent::Graphite),
        ];
        let glass_prefs = GlassPrefs::default();
        let ctx = egui::Context::default();

        for t in THEMES {
            let a = AppearanceState {
                theme_id: t.id.into(),
                ..Default::default()
            };
            let p = a.palette();
            let panel = luminance(p.panel_tint);

            // 1. All 13 foreground tokens (6 palette + 7 accents) >= 4.5:1 (and text >= 7.0:1).
            assert!(
                ratio(lum(p.text), panel) >= 7.0,
                "{}: text {:.2}",
                t.id,
                ratio(lum(p.text), panel)
            );
            for (name, color) in [
                ("text2", p.text2),
                ("muted", p.muted),
                ("amber", p.amber),
                ("emerald", p.emerald),
                ("rose", p.rose),
            ] {
                let cr = ratio(lum(color), panel);
                assert!(cr >= 4.5, "{}: {name} {:.2} < 4.5", t.id, cr);
            }
            for (name, acc) in explicit_accents {
                let cr = ratio(lum(acc.color(p.dark)), panel);
                assert!(cr >= 4.5, "{}: {name} {:.2} < 4.5", t.id, cr);
            }

            // 2. Interactive widget strokes in apply_palette and card_frame >= 3.0:1 against panel_tint.
            apply_palette(&ctx, &p);
            let egui_theme = if p.dark {
                egui::Theme::Dark
            } else {
                egui::Theme::Light
            };
            let style = ctx.style_of(egui_theme);
            let widgets = &style.visuals.widgets;
            for (name, stroke_color) in [
                (
                    "widgets.inactive.bg_stroke",
                    widgets.inactive.bg_stroke.color,
                ),
                ("widgets.hovered.bg_stroke", widgets.hovered.bg_stroke.color),
                ("widgets.open.bg_stroke", widgets.open.bg_stroke.color),
                ("widgets.active.bg_stroke", widgets.active.bg_stroke.color),
                ("card_frame(false).stroke", card_frame(false).stroke.color),
                ("card_frame(true).stroke", card_frame(true).stroke.color),
            ] {
                let composited = composite_over(stroke_color, p.panel_tint);
                let cr = ratio(luminance(composited), panel);
                assert!(cr >= 3.0, "{}: {name} {:.2} < 3.0", t.id, cr);
            }

            // 3. Default translucent glass composited over pure white and pure black scenes >= 4.5:1.
            for (kind_name, kind) in [
                ("panel", GlassKind::Panel),
                ("dock", GlassKind::Dock),
                ("toast", GlassKind::Toast),
            ] {
                let mat = glass_prefs.material_in(kind, &p);
                for (scene_name, scene) in [("white", [1.0, 1.0, 1.0]), ("black", [0.0, 0.0, 0.0])]
                {
                    let surface = mix3(scene, mat.tint, mat.tint_cover.clamp(0.0, 1.0));
                    let surface_lum = luminance(surface);
                    let text_cr = ratio(lum(p.text), surface_lum);
                    let text2_cr = ratio(lum(p.text2), surface_lum);
                    assert!(
                        text_cr >= 4.5,
                        "{}: {kind_name} over {scene_name} text {:.2} < 4.5 (cover={:.2})",
                        t.id,
                        text_cr,
                        mat.tint_cover
                    );
                    assert!(
                        text2_cr >= 4.5,
                        "{}: {kind_name} over {scene_name} text2 {:.2} < 4.5 (cover={:.2})",
                        t.id,
                        text2_cr,
                        mat.tint_cover
                    );
                }
            }
        }
    }

    #[test]
    fn custom_theme_starts_from_the_current_one_and_tone_overrides() {
        let mut a = AppearanceState {
            theme_id: "sunset".into(),
            ..Default::default()
        };
        a.begin_custom();
        assert_eq!(a.theme_id, CUSTOM_THEME_ID);
        assert_eq!(a.custom.pattern_kind(), BackdropPattern::Sunset);
        assert!(a.is_dark());
        a.tone = UiTone::Light;
        assert!(!a.is_dark());
        let garbage = AppearanceState {
            theme_id: "nope".into(),
            pattern_strength: f32::NAN,
            ..Default::default()
        }
        .sanitized();
        assert_eq!(garbage.theme_id, THEMES[0].id);
        assert_eq!(garbage.pattern_strength, 1.0);
    }

    #[test]
    fn palette_is_per_thread_and_defaults_to_the_studio_theme() {
        let light = AppearanceState {
            theme_id: "rice_paper".into(),
            ..Default::default()
        }
        .palette();
        assert!(!light.dark);
        std::thread::spawn(|| assert!(pal().dark)).join().unwrap();
        set_pal(light);
        assert!(!pal().dark);
    }
}
