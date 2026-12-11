use egui::{Color32, RichText, Ui};
use egui_plot::{PlotPoints, Polygon};

use crate::app_state::ActivePlotBrush;
use crate::ui::i18n::UiLang;
use crate::ui::theme::{pill_badge, text_muted};

/// Renders a translucent cyan vertical selection band over `[x_min, x_max]` on an `egui_plot`.
pub(super) fn draw_brush_band(plot_ui: &mut egui_plot::PlotUi<'_>, x_min: f64, x_max: f64) {
    let bounds = plot_ui.plot_bounds();
    let y_lo = bounds.min()[1];
    let y_hi = bounds.max()[1];
    if !y_lo.is_finite() || !y_hi.is_finite() || y_hi <= y_lo {
        return;
    }
    let pts = PlotPoints::new(vec![
        [x_min, y_lo],
        [x_max, y_lo],
        [x_max, y_hi],
        [x_min, y_hi],
    ]);
    plot_ui.polygon(
        Polygon::new("", pts)
            .fill_color(Color32::from_rgba_unmultiplied(64, 224, 255, 42))
            .stroke(egui::Stroke::new(1.2, Color32::from_rgb(64, 235, 255))),
    );
}

/// Shows the active brushed range badge and a `Clear brush` action above a brushable plot.
pub(super) fn brush_status_row(
    ui: &mut Ui,
    lang: UiLang,
    active_label: Option<String>,
    active_brush: &mut Option<ActivePlotBrush>,
) {
    ui.horizontal(|ui| {
        if let Some(label) = active_label {
            pill_badge(
                ui,
                &format!("{} {label}", lang.tr("刷选", "Brush")),
                Color32::from_rgb(64, 235, 255),
                Color32::from_rgba_unmultiplied(64, 224, 255, 36),
            );
            if ui
                .small_button(lang.tr("清除刷选", "Clear brush"))
                .clicked()
            {
                *active_brush = None;
            }
        } else {
            ui.label(
                RichText::new(lang.tr(
                    "水平拖拽或点击柱条以在 3D 视口高亮匹配粒子",
                    "Drag horizontally or click a bar to highlight particles in 3D",
                ))
                .size(10.5)
                .color(text_muted()),
            );
        }
    });
}

/// Reads primary-button horizontal drag ranges or single clicks from a `PlotResponse`.
pub(super) fn read_horizontal_brush<R>(
    resp: &egui_plot::PlotResponse<R>,
    plot_id: u8,
    anchor: &mut Option<(u8, f64)>,
    click_half_width: f64,
) -> Option<(f64, f64)> {
    let r = &resp.response;
    if r.drag_started_by(egui::PointerButton::Primary) {
        if let Some(pos) = r.interact_pointer_pos() {
            let x = resp.transform.value_from_position(pos).x;
            if x.is_finite() {
                *anchor = Some((plot_id, x));
            }
        }
    }
    if r.dragged_by(egui::PointerButton::Primary) {
        if let (Some((id, start_x)), Some(pos)) = (*anchor, r.interact_pointer_pos()) {
            if id == plot_id {
                let cur_x = resp.transform.value_from_position(pos).x;
                if cur_x.is_finite() {
                    return Some((start_x.min(cur_x), start_x.max(cur_x)));
                }
            }
        }
    }
    if r.drag_stopped() && anchor.is_some_and(|(id, _)| id == plot_id) {
        *anchor = None;
    }
    if r.clicked_by(egui::PointerButton::Primary) {
        if let Some(pos) = r.interact_pointer_pos() {
            let x = resp.transform.value_from_position(pos).x;
            if x.is_finite() {
                let hw = click_half_width.max(1e-3);
                return Some((x - hw, x + hw));
            }
        }
    }
    None
}
