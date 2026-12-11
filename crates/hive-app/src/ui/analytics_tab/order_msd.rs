use egui::{RichText, Slider, Ui};
use egui_plot::{Legend, Line, Plot, PlotPoints};
use hive_analytics::DiffusionFit;

use crate::app_state::StudioState;
use crate::ui::i18n::UiLang;
use crate::ui::math::{formula, formula_styled};
use crate::ui::theme::{
    accent, amber, card_frame, compact_button, emerald, text_muted, text_secondary,
};

use super::cache::AnalyticsCache;
use super::{
    heavy_analytics_paused, section_header_with_csv, show_heavy_analytics_notice, AnalyticsAction,
};

fn order_msd_summary_card(ui: &mut Ui, lang: UiLang, is_3d: bool, cache: &AnalyticsCache) {
    card_frame(false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if let Some(ord) = &cache.order {
            let (symbol, global_a, global_b, local_a, local_b) = if is_3d {
                (
                    "q",
                    ord.q4_global,
                    ord.q6_global,
                    ord.q4_local_mean,
                    ord.q6_local_mean,
                )
            } else {
                (
                    "ψ",
                    ord.psi4_global,
                    ord.psi6_global,
                    ord.psi4_local_mean,
                    ord.psi6_local_mean,
                )
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(if is_3d {
                    lang.tr("三维 Steinhardt 序参量", "3D Steinhardt order")
                } else {
                    lang.tr("二维键取向序参量", "2D bond-orientational order")
                });
                for (degree, value) in [(4, global_a), (6, global_b)] {
                    let global = if is_3d {
                        format!("Q_{degree}")
                    } else {
                        format!("|Ψ_{degree}|")
                    };
                    formula_styled(ui, &format!("{global} = {value:.4}"), 13.0, accent());
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(lang.tr("局部", "local"));
                for (degree, value) in [(4, local_a), (6, local_b)] {
                    let local = if is_3d {
                        format!("⟨{symbol}_{degree}⟩")
                    } else {
                        format!("⟨|{symbol}_{degree}|⟩")
                    };
                    formula_styled(ui, &format!("{local} = {value:.3}"), 13.0, text_secondary());
                }
                formula_styled(
                    ui,
                    &format!("r_c = {:.2}", ord.cutoff_used),
                    13.0,
                    text_secondary(),
                );
                ui.label(lang.tr("合格粒子", "Qualified sites"));
                formula_styled(
                    ui,
                    &format!("{:.0}%", ord.qualified_fraction * 100.0),
                    13.0,
                    text_secondary(),
                );
                formula_styled(
                    ui,
                    &format!(r"⟨n_{{\mathrm{{nb}}}}⟩ = {:.1}", ord.mean_neighbors),
                    13.0,
                    text_secondary(),
                );
            });
        } else {
            ui.label(
                RichText::new(lang.tr("尚未采样序参量", "Order metrics not yet sampled"))
                    .size(11.0)
                    .color(text_muted()),
            );
        }

        if let Some(msd) = cache.msd_tracker.latest() {
            ui.horizontal_wrapped(|ui| {
                formula_styled(
                    ui,
                    &format!(r"\mathrm{{MSD}} = {:.4}", msd.msd),
                    13.5,
                    emerald(),
                );
                ui.label(lang.tr("扩散系数", "Diffusion coefficient"));
                formula_styled(
                    ui,
                    &format!("D = {:.5}", msd.diffusion_coeff),
                    13.5,
                    emerald(),
                );
            });
        }
    });
}

pub(super) fn order_msd_section(
    ui: &mut Ui,
    state: &mut StudioState,
    cache: &mut AnalyticsCache,
    action: &mut AnalyticsAction,
) {
    let lang = state.chrome.lang;
    let is_3d = state.sim.effective_config.simulation.three_dimensions;
    if section_header_with_csv(
        ui,
        lang.tr("4. 晶序参量与均方位移", "4. Order parameters and MSD"),
        None,
        !cache.msd_tracker.history().is_empty(),
        lang,
    ) {
        *action = AnalyticsAction::SaveMsdCsv;
    }
    ui.horizontal(|ui| {
        ui.checkbox(
            &mut state.analytics.auto_order,
            lang.tr("自动计算序参量", "Auto Order"),
        );
        if compact_button(ui, lang.tr("计算序参量", "Compute Order")).clicked() {
            *action = AnalyticsAction::ComputeOrder;
        }
        if compact_button(ui, lang.tr("重置 MSD 起点", "Reset MSD origin")).clicked() {
            *action = AnalyticsAction::ResetMsd;
        }
        if ui
            .add_enabled(
                !cache.order_history.is_empty(),
                egui::Button::new(RichText::new(lang.tr("导出序参量 CSV", "Order CSV")).size(11.0))
                    .small(),
            )
            .clicked()
        {
            *action = AnalyticsAction::SaveOrderHistoryCsv;
        }
    });
    if heavy_analytics_paused(cache.n_particles) {
        show_heavy_analytics_notice(
            ui,
            lang,
            "序参量",
            "order parameter",
            "点击“计算序参量”手动计算。",
            "click \"Compute Order\" to compute manually.",
        );
    }

    order_msd_summary_card(ui, lang, is_3d, cache);

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(lang.tr("拟合跳过前", "Fit skips first"))
                .size(11.5)
                .color(text_secondary()),
        );
        ui.add(
            Slider::new(&mut state.analytics.msd_fit_skip, 0.0..=0.8)
                .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
        )
        .on_hover_ui(|ui| {
            ui.label(lang.tr(
                "拟合时跳过早期弹道区间，选取后期线性段。",
                "Skip the initial ballistic regime and fit the late linear interval.",
            ));
            formula(ui, r"\mathrm{MSD} ∝ t^2");
        });
    });
    let fit = cache.diffusion_fit(is_3d, state.analytics.msd_fit_skip as f64);
    if let Some(f) = fit {
        let regime = match f.alpha {
            Some(a) if a > 1.6 => lang.tr("弹道", "ballistic"),
            Some(a) if a > 0.8 => lang.tr("扩散", "diffusive"),
            Some(_) => lang.tr("亚扩散 / 笼蔽", "sub-diffusive / caged"),
            None => "—",
        };
        let alpha_txt = f.alpha.map_or("—".into(), |a| format!("{a:.2}"));
        ui.horizontal_wrapped(|ui| {
            ui.label(lang.tr("线性拟合", "Linear fit"));
            for expression in [
                format!("D = {:.5}", f.d),
                format!("R^2 = {:.3}", f.r2),
                format!("α = {alpha_txt}"),
            ] {
                formula_styled(ui, &expression, 13.5, emerald());
            }
            ui.label(regime);
        })
        .response
        .on_hover_ui(|ui| {
            ui.label(lang.tr(
                "爱因斯坦关系与双对数斜率",
                "Einstein relation and log–log slope",
            ));
            formula(ui, r"\mathrm{MSD} = 2dDt");
            formula(ui, r"\mathrm{MSD} ∝ t^{α}");
        });
    }
    msd_and_order_plots(ui, lang, is_3d, cache, fit);
}

fn msd_and_order_plots(
    ui: &mut Ui,
    lang: UiLang,
    is_3d: bool,
    cache: &AnalyticsCache,
    fit: Option<DiffusionFit>,
) {
    let msd_pts: Vec<[f64; 2]> = cache
        .msd_tracker
        .history()
        .iter()
        .map(|m| [m.time, m.msd as f64])
        .collect();
    Plot::new("msd_plot")
        .height(125.0)
        .legend(Legend::default())
        .show(ui, |plot_ui| {
            plot_ui.line(
                Line::new(lang.tr("均方位移", "MSD"), PlotPoints::new(msd_pts))
                    .color(emerald())
                    .width(2.0),
            );
            if let Some(f) = fit {
                let line = vec![
                    [f.t_from, f.slope * f.t_from + f.intercept],
                    [f.t_to, f.slope * f.t_to + f.intercept],
                ];
                plot_ui.line(
                    Line::new(lang.tr("线性拟合", "Linear fit"), PlotPoints::new(line))
                        .color(amber())
                        .style(egui_plot::LineStyle::dashed_dense())
                        .width(1.5),
                );
            }
        });
    if cache.order_history.len() >= 2 {
        let name = if is_3d {
            lang.tr("六阶 Steinhardt 序", "Sixth-order Steinhardt parameter")
        } else {
            lang.tr("六重键取向序", "Sixfold bond order")
        };
        let pts = cache.order_history.clone();
        Plot::new("order_history_plot")
            .height(100.0)
            .legend(Legend::default())
            .include_y(0.0)
            .include_y(1.0)
            .show(ui, |plot_ui| {
                plot_ui.line(
                    Line::new(name, PlotPoints::new(pts))
                        .color(accent())
                        .width(1.8),
                );
            });
    }
}
