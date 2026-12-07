use hive_core::{BondStyle, BoundaryMode, IntegratorMode, ThermostatMode};

use crate::app_state::InteractiveTool;
use crate::cli::{ColorModeChoice, ColormapChoice};

/// Active Studio UI display language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UiLang {
    Zh,
    #[default]
    En,
}

impl UiLang {
    /// Returns `zh` when Simplified Chinese is active, otherwise `en`.
    #[inline]
    pub fn tr<'a>(self, zh: &'a str, en: &'a str) -> &'a str {
        match self {
            Self::Zh => zh,
            Self::En => en,
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Zh => Self::En,
            Self::En => Self::Zh,
        }
    }

    /// Label shown on the top-bar language toggle button.
    pub fn toggle_label(self) -> &'static str {
        match self {
            Self::Zh => "中文 / EN",
            Self::En => "EN / 中文",
        }
    }

    /// Detects system UI language from Windows API or POSIX locale environment variables.
    pub fn detect_system() -> Self {
        #[cfg(target_os = "windows")]
        {
            #[link(name = "kernel32")]
            extern "system" {
                fn GetUserDefaultUILanguage() -> u16;
            }
            // SAFETY: `GetUserDefaultUILanguage` takes no pointers and returns a Win32 LANGID.
            let lang_id = unsafe { GetUserDefaultUILanguage() };
            if (lang_id & 0x3FF) == 0x04 {
                return Self::Zh;
            }
        }

        for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(val) = std::env::var(key) {
                let low = val.trim().to_ascii_lowercase();
                if low.starts_with("zh") {
                    return Self::Zh;
                }
                if !low.is_empty() && low != "c" && low != "posix" {
                    return Self::En;
                }
            }
        }
        Self::En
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
    if lang == UiLang::En {
        return mode.label();
    }
    match mode {
        ColorModeChoice::Type => "物种类型",
        ColorModeChoice::Speed => "速率 |v|",
        ColorModeChoice::Force => "受力 |F|",
        ColorModeChoice::Energy => "势能 PE",
        ColorModeChoice::Neighbors => "局部配位数",
        ColorModeChoice::Cluster => "簇编号",
        ColorModeChoice::Order => "序参量",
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
        (UiLang::En, _) => map.label(),
    }
}

pub fn tool_label(lang: UiLang, tool: InteractiveTool) -> &'static str {
    if lang == UiLang::En {
        return tool.label();
    }
    match tool {
        InteractiveTool::Orbit => "视角",
        InteractiveTool::Inspect => "点选",
        InteractiveTool::Attract => "吸引",
        InteractiveTool::Repel => "排斥",
        InteractiveTool::Vortex => "涡旋",
        InteractiveTool::Heat => "加热",
        InteractiveTool::Freeze => "冻结",
        InteractiveTool::Spawn => "发射",
    }
}

pub fn bond_style_label(lang: UiLang, style: BondStyle) -> &'static str {
    match style {
        BondStyle::Solid => lang.tr("实线", "Solid"),
        BondStyle::Dashed => lang.tr("虚线", "Dashed"),
        BondStyle::Glow => lang.tr("辉光", "Glow"),
    }
}

/// Returns `(name, summary)` localized for each of the 10 built-in presets.
pub fn preset_text<'a>(
    lang: UiLang,
    id: &str,
    en_name: &'a str,
    en_summary: &'a str,
) -> (&'a str, &'a str) {
    if lang == UiLang::En {
        return (en_name, en_summary);
    }
    match id {
        "01_morse_liquids" => (
            "01 · 莫尔斯双组分流体 (2D)",
            "配体-单体 2D 莫尔斯流体混合模拟，支持实时参数滑块调参",
        ),
        "02_ab_dimers" => (
            "02 · A-B 二聚体自组装 (2D)",
            "通过位阻屏蔽莫尔斯作用自组装生成离散的 A-B 双原子分子",
        ),
        "03_water_hexagonal_ice" => (
            "03 · 六方冰水分子自组装 (3D)",
            "五位点 TIP5P 3D 水模型通过多阶段退火凝结成四面体六方冰 (Ice Ih)",
        ),
        "04_rocksalt_striped" => (
            "04 · 胶体岩盐-条纹相变 (2D)",
            "复现 Pretti 等人 (2019) 流体 → 正方岩盐相 → 六方条纹相转变",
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
        assert_eq!(UiLang::Zh.toggle(), UiLang::En);
        assert_eq!(UiLang::En.toggle(), UiLang::Zh);
    }

    #[test]
    fn all_ten_presets_have_non_empty_zh_translations() {
        let presets = builtin_presets();
        assert_eq!(presets.len(), 10);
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
