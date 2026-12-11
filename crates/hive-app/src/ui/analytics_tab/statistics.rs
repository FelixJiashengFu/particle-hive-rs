use egui::{RichText, Slider, Ui};
use hive_analytics::{Ensemble, SeriesStats, ThermoSummary};

use crate::app_state::StudioState;
use crate::ui::i18n::UiLang;
use crate::ui::math::{formula, formula_styled};
use crate::ui::theme::{
    accent, amber, card_frame, compact_button, emerald, scientific_notation, text_muted,
    text_primary, text_secondary,
};

use super::cache::AnalyticsCache;
use super::{ensemble_of, format_pm, format_short};

/// The statistics card under the thermodynamics plot: means with block-averaged errors,
/// spreads and drifts, the heat capacity and the number of independent samples.
pub(super) fn statistics_card(ui: &mut Ui, state: &mut StudioState, cache: &mut AnalyticsCache) {
    let lang = state.chrome.lang;
    let is_3d = state.sim.effective_config.simulation.three_dimensions;
    let kinetic_only_pressure_through_step = cache.kinetic_only_pressure_through_step;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(lang.tr("统计摘要 · 舍弃前", "Statistics · discard first"))
                .size(11.5)
                .strong()
                .color(text_secondary()),
        );
        ui.add(
            Slider::new(&mut state.analytics.stats_discard, 0.0..=0.8)
                .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
        )
        .on_hover_text(lang.tr(
            "前一段视为平衡期，不计入统计",
            "The first part is treated as equilibration and left out",
        ));
    });
    let (ensemble, canonical) =
        ensemble_of(&state.sim.effective_config, state.sim.annealing_enabled);
    let n_particles = cache.n_particles.max(1);
    let Some(sum) = cache.thermo_summary(
        n_particles,
        is_3d,
        ensemble,
        state.analytics.stats_discard as f64,
    ) else {
        ui.label(
            RichText::new(lang.tr(
                "样本不足（至少需要 4 个）",
                "Not enough samples yet (4 needed)",
            ))
            .size(11.0)
            .color(text_muted()),
        );
        return;
    };
    card_frame(false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        statistics_grid(ui, lang, sum);
        ui.add_space(3.0);
        statistics_cv_row(ui, lang, ensemble, canonical, sum);
        statistics_samples_and_copy(
            ui,
            state,
            lang,
            canonical,
            sum,
            kinetic_only_pressure_through_step,
        );
    });
}

fn statistics_cv_row(
    ui: &mut Ui,
    lang: UiLang,
    ensemble: Ensemble,
    canonical: bool,
    sum: &ThermoSummary,
) {
    let ens = match (ensemble, lang) {
        (Ensemble::Nve, UiLang::Zh) => "NVE · 动能涨落 (Lebowitz)",
        (Ensemble::Nve, UiLang::Uk) => "NVE · флуктуації кінетичної енергії (Лебовіц)",
        (Ensemble::Nve, UiLang::En) => "NVE · kinetic fluctuations (Lebowitz)",
        (Ensemble::Nvt, UiLang::Zh) => "NVT · 总能涨落",
        (Ensemble::Nvt, UiLang::Uk) => "NVT · флуктуації повної енергії",
        (Ensemble::Nvt, UiLang::En) => "NVT · total-energy fluctuations",
    };
    let cv = sum
        .cv_per_particle
        .map_or("—".to_string(), |v| format!("{v:.3}"));
    let warn = if canonical {
        ""
    } else {
        lang.tr(
            "  ⚠ 非正则涨落，仅供参考",
            "  ⚠ not canonical: indicative only",
        )
    };
    let cv_color = if canonical { emerald() } else { amber() };
    ui.horizontal_wrapped(|ui| {
        formula_styled(
            ui,
            &format!(r"\frac{{C_V}}{{Nk_{{\mathrm{{B}}}}}} = {cv}"),
            14.5,
            cv_color,
        );
        ui.label(RichText::new(ens).size(11.0).color(cv_color));
        if !warn.is_empty() {
            ui.label(RichText::new(warn.trim()).size(11.0).color(amber()));
        }
    })
    .response
    .on_hover_ui(|ui| {
        ui.label("NVT");
        formula(
            ui,
            r"\frac{C_V}{Nk_{\mathrm{B}}} = \frac{⟨(δE)^2⟩}{N(k_{\mathrm{B}}T)^2}",
        );
        ui.label("NVE");
        formula(
            ui,
            r"⟨(δK)^2⟩ = \frac{dN(k_{\mathrm{B}}T)^2}{2} (1 - \frac{dNk_{\mathrm{B}}}{2C_V})",
        );
        ui.label(lang.tr(
            "Berendsen 恒温器抑制能量涨落。退火期间目标温度随时间变化。",
            "The Berendsen thermostat damps energy fluctuations. The target temperature varies during annealing.",
        ));
    });
}

fn statistics_samples_and_copy(
    ui: &mut Ui,
    state: &StudioState,
    lang: UiLang,
    canonical: bool,
    sum: &ThermoSummary,
    kinetic_only_pressure_through_step: Option<u64>,
) {
    let g = sum.temperature.inefficiency.max(1.0);
    ui.horizontal_wrapped(|ui| {
        for (label, value) in [
            (
                lang.tr("样本数", "Samples"),
                format!("n = {}", sum.temperature.n),
            ),
            (lang.tr("统计低效度", "Inefficiency"), format!("g ≈ {g:.1}")),
            (
                lang.tr("有效样本数", "Effective samples"),
                format!(r"n_{{\mathrm{{eff}}}} ≈ {:.0}", sum.temperature.n as f64 / g),
            ),
        ] {
            let item = format!(r"\text{{{label}}}\; {value}");
            formula_styled(ui, &item, 12.5, text_secondary());
        }
    })
    .response
    .on_hover_ui(|ui| {
        ui.label(lang.tr(
            "相邻样本存在相关性。均值标准误采用 Flyvbjerg–Petersen 分块估计。",
            "The standard error of the mean uses Flyvbjerg–Petersen blocking to account for correlated samples.",
        ));
        formula(ui, r"n_{\mathrm{eff}} = \frac{n}{g}");
    });
    if compact_button(ui, lang.tr("复制为表格", "Copy as table"))
        .on_hover_text(lang.tr(
            "Markdown 表格，可直接粘贴到笔记或论文草稿",
            "A Markdown table for notes or drafts",
        ))
        .clicked()
    {
        let export_cfg = crate::export_helpers::export_config_from_ui(&state.analytics, false);
        let provenance = crate::export_helpers::provenance_from_studio(
            state,
            &export_cfg,
            "gpu",
            kinetic_only_pressure_through_step,
        );
        let caveats = hive_analytics::ExportCaveats {
            canonical_fluctuations: canonical,
            non_canonical_reason: hive_analytics::non_canonical_reason(
                &state.sim.effective_config,
                state.sim.annealing_enabled,
            ),
            drift_significant: Some(hive_analytics::DriftSignificance::from_thermo_summary(sum)),
            omitted_reason: None,
            omitted_observables: Vec::new(),
        };
        let md = hive_analytics::format_thermo_markdown_table(sum, &provenance, &caveats);
        ui.ctx().copy_text(md);
    }
}

pub(super) fn statistics_grid(ui: &mut Ui, lang: UiLang, sum: &ThermoSummary) {
    let rows: [(&str, &str, &SeriesStats); 5] = [
        (lang.tr("温度", "Temp."), "T", &sum.temperature),
        (lang.tr("动能", "Kinetic"), "K", &sum.kinetic),
        (lang.tr("势能", "Potential"), "U", &sum.potential),
        (lang.tr("总能", "Total"), r"E_{\mathrm{tot}}", &sum.total),
        (lang.tr("压强", "Press."), "P", &sum.pressure),
    ];
    if ui.available_width() < 286.0 {
        for (i, (name, symbol, st)) in rows.into_iter().enumerate() {
            if i > 0 {
                ui.separator();
            }
            ui.horizontal_wrapped(|ui| {
                formula_styled(
                    ui,
                    &format!(r"\text{{{name}}}\; {symbol}"),
                    13.0,
                    text_primary(),
                );
                formula_styled(ui, &format_pm(st.mean, st.sem), 12.5, accent())
                    .on_hover_text(lang.tr("均值 ± SEM", "mean ± SEM"));
            });
            ui.horizontal_wrapped(|ui| {
                formula_styled(
                    ui,
                    &format!("σ = {}", format_short(st.std)),
                    12.5,
                    text_secondary(),
                );
                let drift = format!(
                    r"\text{{{}}}\; {}",
                    lang.tr("漂移率", "Drift rate"),
                    format_short(st.drift)
                );
                drift_readout(ui, lang, st, &drift);
            });
        }
        return;
    }
    egui::Grid::new("stats_grid")
        .num_columns(4)
        .striped(true)
        .spacing([10.0, 3.0])
        .show(ui, |ui| {
            let head = |ui: &mut Ui, t: &str| {
                ui.label(RichText::new(t).size(10.5).color(text_muted()));
            };
            head(ui, "");
            head(ui, lang.tr("均值 ± SEM", "mean ± SEM"));
            formula_styled(ui, "σ", 13.0, text_muted());
            head(ui, lang.tr("漂移率", "Drift rate"));
            ui.end_row();
            for (name, symbol, st) in rows {
                formula_styled(
                    ui,
                    &format!(r"\text{{{name}}}\; {symbol}"),
                    13.0,
                    text_primary(),
                );
                formula_styled(ui, &format_pm(st.mean, st.sem), 12.5, accent());
                formula_styled(ui, &format_short(st.std), 12.5, text_primary());
                drift_readout(ui, lang, st, &format_short(st.drift));
                ui.end_row();
            }
        });
}

fn drift_readout(ui: &mut Ui, lang: UiLang, st: &SeriesStats, expression: &str) {
    let significant = st.drift_err.is_some_and(|err| st.drift.abs() > 3.0 * err);

    formula_styled(
        ui,
        expression,
        12.5,
        if significant {
            amber()
        } else {
            text_secondary()
        },
    )
    .on_hover_ui(|ui| {
        let note = match st.drift_err {
            Some(err) => {
                formula(
                    ui,
                    &format!(
                        "{} ± {}",
                        scientific_notation(st.drift, 3),
                        scientific_notation(err, 1)
                    ),
                );
                if significant {
                    lang.tr(
                        "漂移显著，可能尚未达到平衡。",
                        "Significant drift suggests the system may still be equilibrating.",
                    )
                } else {
                    lang.tr("漂移与噪声相当。", "Drift is within the noise.")
                }
            }
            None => lang.tr("采样时间跨度为零。", "The sample time span is zero."),
        };
        ui.label(note);
    });
}
