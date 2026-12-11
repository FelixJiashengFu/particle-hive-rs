#[path = "uk/mod.rs"]
mod uk;

use hive_core::{BondStyle, BoundaryMode, IntegratorMode, ThermostatMode};

use crate::app_state::InteractiveTool;
use crate::cli::{ColorModeChoice, ColormapChoice};

/// Active Studio UI display language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UiLang {
    Zh,
    #[default]
    En,
    Uk,
}

impl UiLang {
    /// Selects the translation of a Studio message. The English text is the Ukrainian catalog key.
    #[inline]
    pub fn tr<'a>(self, zh: &'a str, en: &'a str) -> &'a str {
        match self {
            Self::Zh => zh,
            Self::En => en,
            Self::Uk => uk::text(en),
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::En => Self::Zh,
            Self::Zh => Self::Uk,
            Self::Uk => Self::En,
        }
    }

    /// Label shown on the top-bar language toggle button.
    pub fn toggle_label(self) -> &'static str {
        match self {
            Self::Zh => "中文",
            Self::En => "EN",
            Self::Uk => "УКР",
        }
    }

    pub fn from_locale(locale: &str) -> Option<Self> {
        let language = locale.trim().split(['-', '_', '.', '@']).next()?;
        [("en", Self::En), ("zh", Self::Zh), ("uk", Self::Uk)]
            .into_iter()
            .find_map(|(tag, lang)| language.eq_ignore_ascii_case(tag).then_some(lang))
    }

    pub fn detect_system() -> Self {
        sys_locale::get_locales()
            .find_map(|locale| Self::from_locale(&locale))
            .unwrap_or_default()
    }
}

pub fn studio_window_title(lang: UiLang) -> &'static str {
    lang.tr(
        "Particle HIVE RS — GPU 分子动力学工作室",
        "Particle HIVE RS — GPU Molecular Dynamics Studio",
    )
}

pub fn boundary_label(lang: UiLang, mode: BoundaryMode) -> &'static str {
    match mode {
        BoundaryMode::Periodic => lang.tr("周期边界 (PBC)", "Periodic (PBC)"),
        BoundaryMode::SoftWall => lang.tr("软排斥墙", "Soft Wall"),
        BoundaryMode::Reflect => lang.tr("镜面反射", "Reflect"),
    }
}

pub fn integrator_label(lang: UiLang, mode: IntegratorMode) -> &'static str {
    match mode {
        IntegratorMode::VelocityVerlet => lang.tr("速度 Verlet", "Velocity Verlet"),
        IntegratorMode::Langevin => lang.tr("朗之万 (BAOAB)", "Langevin (BAOAB)"),
        IntegratorMode::Minimize => lang.tr("能量最小化", "Energy Minimize"),
    }
}

pub fn thermostat_label(lang: UiLang, mode: ThermostatMode) -> &'static str {
    match mode {
        ThermostatMode::None => lang.tr("无 (NVE 微正则)", "None (NVE)"),
        ThermostatMode::Berendsen => lang.tr("Berendsen 控温", "Berendsen"),
        ThermostatMode::Langevin => lang.tr("朗之万控温", "Langevin"),
        ThermostatMode::NoseHoover => lang.tr("Nosé-Hoover 控温", "Nose-Hoover"),
    }
}

pub fn color_mode_label(lang: UiLang, mode: ColorModeChoice) -> &'static str {
    match mode {
        ColorModeChoice::Type => lang.tr("物种类型", mode.label()),
        ColorModeChoice::Speed => lang.tr("速率", "Speed"),
        ColorModeChoice::Force => lang.tr("力的大小", "Force magnitude"),
        ColorModeChoice::Energy => lang.tr("势能", "Potential energy"),
        ColorModeChoice::Neighbors => lang.tr("局部配位数", mode.label()),
        ColorModeChoice::Cluster => lang.tr("簇编号", mode.label()),
        ColorModeChoice::Order => lang.tr("序参量", mode.label()),
    }
}

pub fn colormap_label(lang: UiLang, map: ColormapChoice) -> &'static str {
    match (lang, map) {
        (UiLang::Zh, ColormapChoice::Inferno) => "Inferno (熔岩)",
        (UiLang::Zh, ColormapChoice::Viridis) => "Viridis (翠绿)",
        (UiLang::Zh, ColormapChoice::Plasma) => "Plasma (等离子)",
        (UiLang::Zh, ColormapChoice::Magma) => "Magma (岩浆)",
        (UiLang::Zh, ColormapChoice::Turbo) => "Turbo (彩虹)",
        (UiLang::Zh, ColormapChoice::Coolwarm) => "Coolwarm (冷暖)",
        (UiLang::En | UiLang::Uk, _) => map.label(),
    }
}

pub fn tool_label(lang: UiLang, tool: InteractiveTool) -> &'static str {
    let zh = match tool {
        InteractiveTool::Orbit => "视角",
        InteractiveTool::Inspect => "点选",
        InteractiveTool::Attract => "吸引",
        InteractiveTool::Repel => "排斥",
        InteractiveTool::Vortex => "涡旋",
        InteractiveTool::Heat => "加热",
        InteractiveTool::Freeze => "冻结",
        InteractiveTool::Spawn => "发射",
    };
    lang.tr(zh, tool.label())
}

pub fn bond_style_label(lang: UiLang, style: BondStyle) -> &'static str {
    match style {
        BondStyle::Solid => lang.tr("实线", "Solid"),
        BondStyle::Dashed => lang.tr("虚线", "Dashed"),
        BondStyle::Glow => lang.tr("辉光", "Glow"),
    }
}

/// Returns `(name, summary)` localized for each built-in presets.
pub fn preset_text<'a>(
    lang: UiLang,
    id: &str,
    en_name: &'a str,
    en_summary: &'a str,
) -> (&'a str, &'a str) {
    match lang {
        UiLang::En => return (en_name, en_summary),
        UiLang::Uk => return (uk::text(en_name), uk::text(en_summary)),
        UiLang::Zh => {}
    }
    match id {
        "01_morse_liquids" => (
            "01 · 莫尔斯双组分流体 (2D)",
            "配体-单体 2D 莫尔斯流体混合模拟，支持实时参数滑块调参",
        ),
        "05_tersoff_covalent" => (
            "05 · Tersoff 共价键级网络 (2D)",
            "简化 Tersoff 键级多体共价网络，支持配位与截断参数实时调节",
        ),
        "06_stillinger_weber_3d" => (
            "06 · Stillinger-Weber 四面体网络 (3D)",
            "真实三体角度 Stillinger-Weber 3D 四面体共价晶格自组装",
        ),
        "07_ionic_nacl_crystal" => (
            "07 · NaCl 离子晶体自组装 (3D)",
            "带电 Na⁺/Cl⁻ 屏蔽汤川库仑 + WCA 排斥的立方离子晶体结晶",
        ),
        "08_gravity_sedimentation" => (
            "08 · 重力沉降分层 (2D)",
            "重质与轻质莫尔斯粒子在向下重力场下的沉降与相分层",
        ),
        "09_catalytic_reaction" => (
            "09 · 催化化学反应网络 (2D)",
            "邻近触发对反应 A + C → B + C 与自发物种衰变耦合动力学",
        ),
        "10_benchmark_100k" => (
            "10 · 十万粒子 GPU 性能基准 (2D)",
            "100,000 粒子氩莫尔斯流体基准测试，检验 GPU 空间哈希吞吐量",
        ),
        "11_ionic_film" => (
            "11 · 离子薄膜：局部方形有序 (2D)",
            "冷却屏蔽 Yukawa/WCA 离子薄膜，观察聚集与局部方形配位",
        ),
        "12_silicon_cycle" => (
            "12 · 硅模型热循环 (3D)",
            "对 Stillinger-Weber 硅类网络升温、淬冷并比较四面体有序度",
        ),
        "13_colloid_demixing" => (
            "13 · 双组分胶体分相 (2D)",
            "同类 Morse 吸引与异类 WCA 排斥形成局部六角有序团簇",
        ),
        "14_argon_film" => (
            "14 · 氩薄膜：降温与复热 (2D)",
            "冷却、复热约化单位 Lennard-Jones 薄膜，比较聚集与重新分散",
        ),
        "15_electrolyte_dilute" => (
            "15 · 模型电解液：稀盐 (3D)",
            "含中性溶剂珠的稀 Li 类盐模型，具有屏蔽离子作用和离子-溶剂吸引",
        ),
        "16_electrolyte_concentrated" => (
            "16 · 模型电解液：浓盐 (3D)",
            "在相同温度和密度下比较浓 Li 类盐模型的离子缔合与溶剂化",
        ),
        "17_dynamic_ion_traps" => (
            "17 · 可动结合位点俘获离子 (2D)",
            "调节可动位点亲和力，比较 Li 类示踪离子的接触比例与有限时间位移",
        ),
        "18_oled_host_guest" => (
            "18 · OLED 主客体分散 (3D)",
            "调节主体与客体之间的吸引强度，比较客体分散和主客体配位",
        ),
        "19_oled_bilayer_interface" => (
            "19 · OLED 双传输层界面 (3D)",
            "沿 y 方向对空穴与电子传输层粒子施加相反的制备力，观察混合物形成界面的过程",
        ),
        "20_oled_emitter_aggregation" => (
            "20 · OLED 发光体聚集 (2D)",
            "调节主体薄膜中发光体之间的吸引强度，比较发光体的接触与团簇",
        ),
        _ => (en_name, en_summary),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hive_core::builtin_presets;

    #[test]
    fn tr_selects_expected_language() {
        assert_eq!(UiLang::Zh.tr("中文", "English"), "中文");
        assert_eq!(UiLang::En.tr("中文", "English"), "English");
        assert_eq!(UiLang::Zh.toggle(), UiLang::Uk);
        assert_eq!(UiLang::Uk.toggle(), UiLang::En);
        assert_eq!(UiLang::Uk.tr("运行", "Play"), "Пуск");
        assert_eq!(UiLang::from_locale("uk_UA.UTF-8"), Some(UiLang::Uk));
        assert_eq!(UiLang::from_locale("UK-ua"), Some(UiLang::Uk));
        assert_eq!(UiLang::from_locale("zh-Hans"), Some(UiLang::Zh));
        assert_eq!(UiLang::from_locale("unknown"), None);
        assert_eq!(UiLang::En.toggle(), UiLang::Zh);
    }

    #[test]
    fn builtin_presets_and_themes_have_ukrainian_names_and_descriptions() {
        for preset in builtin_presets() {
            let (name, desc) = preset_text(UiLang::Uk, preset.id, preset.name, preset.summary);
            assert_ne!(name, preset.name, "{}", preset.id);
            assert_ne!(desc, preset.summary, "{}", preset.id);
        }
        for theme in crate::ui::themes::THEMES {
            assert_ne!(UiLang::Uk.tr(theme.name_zh, theme.name_en), theme.name_en);
            assert_ne!(UiLang::Uk.tr(theme.desc_zh, theme.desc_en), theme.desc_en);
        }
    }

    #[test]
    fn every_registered_title_has_three_locale_metadata_and_matching_number() {
        for preset in builtin_presets() {
            let number = preset.id.split('_').next().unwrap();
            let texts: Vec<_> = [UiLang::En, UiLang::Zh, UiLang::Uk]
                .into_iter()
                .map(|lang| preset_text(lang, preset.id, preset.name, preset.summary))
                .collect();
            for (title, summary) in &texts {
                assert!(title.starts_with(number), "{}: {title}", preset.id);
                assert!(!summary.trim().is_empty());
            }
            assert_ne!(texts[0], texts[1], "{} lacks Chinese metadata", preset.id);
            assert_ne!(texts[0], texts[2], "{} lacks Ukrainian metadata", preset.id);
            assert_ne!(texts[1], texts[2]);
        }
    }

    #[test]
    fn all_presets_have_non_empty_zh_translations() {
        let presets = builtin_presets();
        assert!(!presets.is_empty());
        for p in presets {
            let (zh_name, zh_summary) = preset_text(UiLang::Zh, p.id, p.name, p.summary);
            assert!(!zh_name.trim().is_empty());
            assert!(!zh_summary.trim().is_empty());
            assert_ne!(
                zh_name, p.name,
                "preset `{}` missing Chinese title translation",
                p.id
            );
            assert_ne!(
                zh_summary, p.summary,
                "preset `{}` missing Chinese summary translation",
                p.id
            );
        }
    }
}
