use egui::{Id, Pos2, Rect, Role, Sense, Vec2};

use super::*;

#[test]
fn spring_settles_on_target_and_overshoots_when_underdamped() {
    let mut s = Spring::at(0.0);
    let mut peak: f32 = 0.0;
    for _ in 0..240 {
        peak = peak.max(s.step(1.0, SPRING_STRETCH, 1.0 / 60.0));
    }
    assert!(peak > 1.05, "ζ = 0.42 should overshoot, peak {peak}");
    assert_eq!(s.value, 1.0);
    assert!(s.is_settled(1.0));

    let mut slide = Spring::at(0.0);
    let mut slide_peak: f32 = 0.0;
    for _ in 0..240 {
        slide_peak = slide_peak.max(slide.step(1.0, SPRING_SLIDE, 1.0 / 60.0));
    }
    assert!(slide_peak < peak, "ζ = 0.75 overshoots less than ζ = 0.42");
}

#[test]
fn spring_survives_huge_and_invalid_steps() {
    let mut s = Spring::at(0.0);
    let v = s.step(10.0, SPRING_SLIDE, 5.0);
    assert!(v.is_finite());
    let v = s.step(f32::NAN, SPRING_SLIDE, 0.016);
    assert_eq!(v, 0.0);
}

#[test]
fn prefs_sanitize_and_reduce_transparency() {
    let p = GlassPrefs {
        frost: f32::NAN,
        tint: 7.0,
        frost_taps: 99,
        ..Default::default()
    }
    .sanitized();
    assert_eq!(p.frost, GlassPrefs::default().frost);
    assert_eq!(p.tint, 0.95);
    assert_eq!(p.frost_taps, 32);

    let opaque = GlassPrefs {
        transparency: false,
        ..Default::default()
    };
    assert!(opaque.material(GlassKind::Panel).tint_cover >= 0.94);
    let default_panel = GlassPrefs::default().material(GlassKind::Panel).tint_cover;
    assert!((0.83..0.9).contains(&default_panel));
    assert!(GlassPrefs::default().material(GlassKind::Dock).tint_cover >= 0.83);
}

#[test]
fn layer_converts_points_to_pixels_and_skips_invisible_glass() {
    let ctx = egui::Context::default();
    begin_frame(&ctx, GlassPrefs::default());
    let r = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(100.0, 40.0));
    push(&ctx, r, 20.0, GlassKind::Dock, 1.0);
    push(&ctx, r, 20.0, GlassKind::Dock, 0.0);
    push_lit(&ctx, r, 20.0, GlassKind::Lens, 1.0, Some((r.center(), 0.5)));
    let mut items = take_layer(&ctx).items;
    items.rotate_right(1);
    let layer = GlassLayer { items };
    assert_eq!(layer.len(), 3);
    let shapes = layer.to_shapes(&GlassPrefs::default(), 2.0);
    assert_eq!(shapes.len(), 2, "the transparent one is dropped");
    assert_eq!(shapes[0].rect, [20.0, 40.0, 220.0, 120.0]);
    assert_eq!(shapes[0].radius, 40.0);
    assert!(shapes[0].press.is_none());
    let press = shapes[1].press.expect("press light");
    assert_eq!(press.offset_px, [0.0, 0.0]);
    assert!(take_layer(&ctx).is_empty(), "taking empties the layer");
}

#[test]
fn lens_tabs_emits_accesskit_metadata_and_focus_ring() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let tab_id = Id::unique("test_tabs");
    let mut selected = 1usize;

    let mut out = ctx.run_ui(Default::default(), |ui| {
        lens_tabs(ui, tab_id, &["Presets", "Params", "YAML"], &mut selected);
    });
    out.textures_delta.clear();
    let update = out
        .platform_output
        .accesskit_update
        .expect("accesskit update");
    let tabs: Vec<_> = update
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Tab)
        .collect();
    assert_eq!(tabs.len(), 3);
    for (idx, expected) in ["Presets", "Params", "YAML"].iter().enumerate() {
        let (_, node) = tabs
            .iter()
            .find(|(_, n)| n.label() == Some(*expected))
            .unwrap_or_else(|| panic!("missing tab `{expected}`"));
        let want_toggled = if idx == 1 {
            egui::accesskit::Toggled::True
        } else {
            egui::accesskit::Toggled::False
        };
        assert_eq!(node.toggled(), Some(want_toggled));
    }

    let unfocused_shapes = out.shapes.len();
    ctx.memory_mut(|m| m.request_focus(tab_id.with(("tab", 0usize))));
    let mut focused_out = ctx.run_ui(Default::default(), |ui| {
        lens_tabs(ui, tab_id, &["Presets", "Params", "YAML"], &mut selected);
    });
    focused_out.textures_delta.clear();
    assert!(
        focused_out.shapes.len() > unfocused_shapes,
        "focused tab should paint focus-ring strokes"
    );
}

#[test]
fn lens_rail_and_icon_button_emit_accesskit_metadata() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let rail_id = Id::unique("test_rail");
    let labels = ["Orbit (1)", "Inspect (2)", "Attract (3)"];

    let mut out = ctx.run_ui(Default::default(), |ui| {
        lens_rail(
            ui,
            rail_id,
            labels.len(),
            2,
            36.0,
            |_p, _i, _r, _c| {},
            |i| labels[i].to_string(),
        );
        let _ = icon_button(ui, 32.0, true, "Play (Space)", |_p, _r, _c| {});
        let _ = icon_button(ui, 32.0, false, "Reset (R)", |_p, _r, _c| {});
    });
    out.textures_delta.clear();

    let update = out
        .platform_output
        .accesskit_update
        .expect("accesskit update");

    for (idx, expected) in labels.iter().enumerate() {
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::RadioButton && n.label() == Some(*expected))
            .unwrap_or_else(|| panic!("missing rail node `{expected}`"));
        let want = if idx == 2 {
            egui::accesskit::Toggled::True
        } else {
            egui::accesskit::Toggled::False
        };
        assert_eq!(node.toggled(), Some(want));
    }

    let (_, play) = update
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Button && n.label() == Some("Play (Space)"))
        .expect("missing Play icon_button");
    assert_eq!(play.toggled(), Some(egui::accesskit::Toggled::True));

    let (_, reset) = update
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Button && n.label() == Some("Reset (R)"))
        .expect("missing Reset icon_button");
    assert_eq!(reset.toggled(), Some(egui::accesskit::Toggled::False));
}

#[test]
fn focus_ring_colors_differ_between_dark_and_light_palettes() {
    use crate::ui::themes::{set_pal, Accent, Palette};

    set_pal(Palette::new(
        true,
        Accent::Blue.color(true),
        [0.05, 0.06, 0.09],
    ));
    let (dark_core, dark_halo) = focus_ring_colors();

    set_pal(Palette::new(
        false,
        Accent::Blue.color(false),
        [0.95, 0.96, 0.98],
    ));
    let (light_core, light_halo) = focus_ring_colors();

    assert_ne!(dark_core, dark_halo);
    assert_ne!(light_core, light_halo);
    assert_ne!(dark_core, light_core);
}

#[test]
fn a11y_live_region_emits_alert_and_status_with_change_caching() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();

    let run_frame = |assertive: bool, summary: &str| {
        let mut changed = false;
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let id = ui.make_persistent_id("test_live_region");
            let resp = ui.interact(
                Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 20.0)),
                id,
                Sense::hover(),
            );
            changed = a11y_live_region(&resp, assertive, summary);
        });
        out.textures_delta.clear();
        let update = out
            .platform_output
            .accesskit_update
            .expect("accesskit update");
        (changed, update)
    };

    // 1. Polite status on first frame -> changed = true
    let (changed1, update1) = run_frame(false, "Running");
    assert!(changed1);
    let (id1, node1) = update1
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Status)
        .expect("status live region");
    assert_eq!(node1.live(), Some(egui::accesskit::Live::Polite));
    assert!(node1.is_live_atomic());
    assert_eq!(node1.label(), Some("Running"));

    // 2. Identical summary on next frame -> changed = false, label preserved
    let (changed2, update2) = run_frame(false, "Running");
    assert!(!changed2);
    let (id2, node2) = update2
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Status)
        .expect("status live region");
    assert_eq!(id2, id1);
    assert_eq!(node2.label(), Some("Running"));

    // 3. Assertive alert with new summary -> changed = true, Role::Alert + Live::Assertive
    let (changed3, update3) = run_frame(true, "GPU fault");
    assert!(changed3);
    let (id3, node3) = update3
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Alert)
        .expect("alert live region");
    assert_eq!(id3, id1);
    assert_eq!(node3.live(), Some(egui::accesskit::Live::Assertive));
    assert!(node3.is_live_atomic());
    assert_eq!(node3.label(), Some("GPU fault"));
}

#[test]
fn a11y_name_preserves_slider_role_and_numeric_value() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut val = 42.0f32;
    let mut text = String::from("lj");

    let mut out = ctx.run_ui(Default::default(), |ui| {
        let slider_resp = ui.add(egui::Slider::new(&mut val, 0.0..=100.0).show_value(false));
        a11y_name(&slider_resp, "Timeline frame");
        let edit_resp = ui.add(egui::TextEdit::singleline(&mut text));
        a11y_name(&edit_resp, "Search presets");
    });
    out.textures_delta.clear();
    let update = out
        .platform_output
        .accesskit_update
        .expect("accesskit update");

    let (_, slider) = update
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Slider)
        .expect("slider node");
    assert_eq!(slider.label(), Some("Timeline frame"));
    assert_eq!(slider.numeric_value(), Some(42.0));

    let (_, edit) = update
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::TextInput)
        .expect("text input node");
    assert_eq!(edit.label(), Some("Search presets"));
}
