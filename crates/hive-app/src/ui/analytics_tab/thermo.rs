use egui::{Color32, Ui};
use egui_plot::{Legend, Line, Plot, PlotPoint, PlotPoints};

use crate::app_state::StudioState;
use crate::ui::math::{formula, formula_styled};
use crate::ui::theme::{accent, amber, compact_button, emerald, rose};

use super::cache::{AnalyticsCache, PlotBufferCache, ThermoField};
use super::{section_header_with_csv, AnalyticsAction};

/// Series colours that stay apart whatever the accent (KE must not take the accent: on an
/// amber-accented theme it would match PE).
fn series_blue() -> Color32 {
    if crate::ui::themes::pal().dark {
        Color32::from_rgb(110, 200, 255)
    } else {
        Color32::from_rgb(0, 110, 220)
    }
}

fn series_violet() -> Color32 {
    if crate::ui::themes::pal().dark {
        Color32::from_rgb(186, 140, 255)
    } else {
        Color32::from_rgb(124, 58, 220)
    }
}

fn series_orange() -> Color32 {
    if crate::ui::themes::pal().dark {
        Color32::from_rgb(251, 146, 60)
    } else {
        Color32::from_rgb(214, 96, 10)
    }
}

fn thermo_series_mask(state: &StudioState) -> u8 {
    let a = &state.analytics;
    (u8::from(a.show_ke))
        | (u8::from(a.show_pe) << 1)
        | (u8::from(a.show_tot) << 2)
        | (u8::from(a.show_temp) << 3)
        | (u8::from(a.show_msqv) << 4)
        | (u8::from(a.show_pressure) << 5)
}

pub(super) fn thermo_section(
    ui: &mut Ui,
    state: &mut StudioState,
    cache: &mut AnalyticsCache,
    action: &mut AnalyticsAction,
) {
    let lang = state.chrome.lang;
    if section_header_with_csv(
        ui,
        lang.tr("1. 热力学曲线", "1. Thermodynamics Time-Series"),
        None,
        !cache.thermo_history.is_empty(),
        lang,
    ) {
        *action = AnalyticsAction::SaveThermoCsv;
    }
    if let Some(step) = cache.kinetic_only_pressure_through_step {
        ui.label(format!("{} {step}.", state.chrome.lang.tr(
            "导入的 XYZ 帧缺少相互作用维里项，压强仅含动能项，直至步数",
            "Imported XYZ frames omit the interaction virial. Pressure is kinetic only through step",
        )));
    }
    thermo_toggles_row(ui, state, action);
    if let Some(latest) = cache.thermo_history.latest() {
        ui.horizontal_wrapped(|ui| {
            for expression in [
                format!("T = {:.3}", latest.temperature),
                format!("⟨v^2⟩ = {:.3}", latest.msqv),
                format!("P = {:.3}", latest.pressure),
                format!(r"E_{{\mathrm{{tot}}}} = {:.1}", latest.total_energy),
            ] {
                formula_styled(ui, &expression, 14.0, accent());
            }
        });
    }
    ui.checkbox(
        &mut state.analytics.robust_y,
        lang.tr("忽略初始尖峰（稳健纵轴）", "Ignore start-up spikes (robust y-axis)"),
    )
    .on_hover_text(lang.tr(
        "随机初始构型中重叠的粒子会让最初的样本高出许多个数量级；纵轴改按前 1/4 之后样本的 1%–99% 分位范围",
        "Overlapping particles in a random start can put the first samples orders of magnitude off; the y-axis then spans the 1st–99th percentile of the samples after the first quarter",
    ));
    thermo_plot(ui, state, cache);
}

fn thermo_toggles_row(ui: &mut Ui, state: &mut StudioState, action: &mut AnalyticsAction) {
    let lang = state.chrome.lang;
    ui.horizontal_wrapped(|ui| {
        for (enabled, caption, symbol) in [
            (
                &mut state.analytics.show_ke,
                lang.tr("动能", "Kinetic energy"),
                "K",
            ),
            (
                &mut state.analytics.show_pe,
                lang.tr("势能", "Potential energy"),
                "U",
            ),
            (
                &mut state.analytics.show_tot,
                lang.tr("总能", "Total energy"),
                r"E_{\mathrm{tot}}",
            ),
            (
                &mut state.analytics.show_temp,
                lang.tr("温度", "Temperature"),
                "T",
            ),
            (
                &mut state.analytics.show_msqv,
                lang.tr("均方速度", "Mean squared speed"),
                "⟨v^2⟩",
            ),
            (
                &mut state.analytics.show_pressure,
                lang.tr("压强", "Pressure"),
                "P",
            ),
        ] {
            ui.checkbox(enabled, caption).on_hover_ui(|ui| {
                formula(ui, symbol);
            });
        }
        if compact_button(ui, lang.tr("清空", "Clear")).clicked() {
            *action = AnalyticsAction::ClearThermo;
        }
    });
}

fn thermo_plot(ui: &mut Ui, state: &StudioState, cache: &mut AnalyticsCache) {
    let lang = state.chrome.lang;
    let robust = state
        .analytics
        .robust_y
        .then(|| cache.robust_range(thermo_series_mask(state)))
        .flatten();
    let pts = cache.thermo_history.points();
    let a = &state.analytics;
    let lines: [(bool, &str, Color32, ThermoField); 6] = [
        (
            a.show_ke,
            lang.tr("动能", "Kinetic energy"),
            series_blue(),
            |p| p.kinetic_energy,
        ),
        (
            a.show_pe,
            lang.tr("势能", "Potential energy"),
            amber(),
            |p| p.potential_energy,
        ),
        (
            a.show_tot,
            lang.tr("总能", "Total energy"),
            emerald(),
            |p| p.total_energy,
        ),
        (a.show_temp, lang.tr("温度", "Temperature"), rose(), |p| {
            p.temperature
        }),
        (
            a.show_msqv,
            lang.tr("均方速度", "Mean squared speed"),
            series_violet(),
            |p| p.msqv,
        ),
        (
            a.show_pressure,
            lang.tr("压强", "Pressure"),
            series_orange(),
            |p| p.pressure,
        ),
    ];
    let thermo_key = PlotBufferCache::key(cache.thermo_gen);
    for (idx, (enabled, _, _, extract)) in lines.iter().enumerate() {
        if *enabled {
            cache
                .plot_buffers
                .ensure(("thermo", idx), thermo_key, |buf| {
                    buf.extend(
                        pts.iter()
                            .map(|p| PlotPoint::new(p.time, extract(p) as f64)),
                    );
                });
        }
    }
    let buffers = &cache.plot_buffers;
    Plot::new("thermo_plot")
        .height(150.0)
        .legend(Legend::default())
        .show(ui, |plot_ui| {
            if let Some((lo, hi)) = robust {
                plot_ui.set_plot_bounds_y(lo..=hi);
            }
            for (idx, (enabled, label, color, _)) in lines.into_iter().enumerate() {
                if enabled {
                    let series = PlotPoints::Borrowed(buffers.get(("thermo", idx)));
                    plot_ui.line(Line::new(label, series).color(color));
                }
            }
        });
}
