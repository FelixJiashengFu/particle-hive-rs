use egui::{Key, Modifiers, RichText, ScrollArea, TextEdit, Ui};
use hive_core::{serialize_yaml_config, ValidationLevel};

use crate::app_state::StudioState;
use crate::ui::theme::{
    card_frame, pill_badge, section_header, ACCENT_AMBER, ACCENT_AMBER_DIM, ACCENT_CYAN,
    ACCENT_EMERALD, ACCENT_EMERALD_DIM, ACCENT_ROSE, ACCENT_ROSE_DIM, TEXT_SECONDARY,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YamlAction {
    None,
    ApplyHotReload,
    OpenFileDialog,
    SaveFileDialog,
    RevertToActive,
}

/// Renders the live YAML Editor tab with real-time validation banner and hot-reload.
pub fn show_yaml_tab(ui: &mut Ui, state: &mut StudioState) -> YamlAction {
    let mut action = YamlAction::None;

    section_header(ui, "Live YAML Configuration Editor");

    // Action toolbar
    ui.horizontal_wrapped(|ui| {
        if ui.button("Open...").clicked() {
            action = YamlAction::OpenFileDialog;
        }
        if ui.button("Save...").clicked() {
            action = YamlAction::SaveFileDialog;
        }
        if ui
            .button("Sync UI -> YAML")
            .on_hover_text("Serialize current effective configuration (including live overrides) into the editor")
            .clicked()
        {
            match serialize_yaml_config(&state.effective_config) {
                Ok(text) => {
                    state.yaml_text = text;
                    state.revalidate_yaml_buffer();
                }
                Err(e) => {
                    state.set_status(format!("YAML serialize failed: {e}"), true);
                }
            }
        }
        if ui
            .add_enabled(state.yaml_dirty, egui::Button::new("Revert"))
            .clicked()
        {
            action = YamlAction::RevertToActive;
        }

        let can_apply = state.yaml_can_apply();
        if ui
            .add_enabled(
                can_apply,
                egui::Button::new(RichText::new("Apply (Ctrl+Enter)").color(ACCENT_CYAN)),
            )
            .clicked()
        {
            action = YamlAction::ApplyHotReload;
        }
    });

    // Ctrl+Enter hot-reload shortcut when editor is open
    if state.yaml_can_apply()
        && ui.input(|i| i.modifiers.matches_logically(Modifiers::CTRL) && i.key_pressed(Key::Enter))
    {
        action = YamlAction::ApplyHotReload;
    }

    // Real-time Validation Banner
    let has_parse_err = state.yaml_parse_error.is_some();
    let err_count = state
        .yaml_validation
        .iter()
        .filter(|m| m.level == ValidationLevel::Error)
        .count();
    let warn_count = state
        .yaml_validation
        .iter()
        .filter(|m| m.level == ValidationLevel::Warning)
        .count();

    card_frame(false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if let Some(err) = &state.yaml_parse_error {
            ui.horizontal(|ui| {
                pill_badge(ui, "SYNTAX ERROR", ACCENT_ROSE, ACCENT_ROSE_DIM);
                if state.yaml_dirty {
                    pill_badge(ui, "UNAPPLIED", ACCENT_AMBER, ACCENT_AMBER_DIM);
                }
            });
            ui.label(RichText::new(err).size(11.0).monospace().color(ACCENT_ROSE));
        } else if err_count > 0 {
            ui.horizontal(|ui| {
                pill_badge(
                    ui,
                    &format!("{err_count} ERROR(S)"),
                    ACCENT_ROSE,
                    ACCENT_ROSE_DIM,
                );
                if warn_count > 0 {
                    pill_badge(
                        ui,
                        &format!("{warn_count} WARN"),
                        ACCENT_AMBER,
                        ACCENT_AMBER_DIM,
                    );
                }
            });
        } else {
            ui.horizontal(|ui| {
                pill_badge(ui, "VALID YAML", ACCENT_EMERALD, ACCENT_EMERALD_DIM);
                if warn_count > 0 {
                    pill_badge(
                        ui,
                        &format!("{warn_count} WARN"),
                        ACCENT_AMBER,
                        ACCENT_AMBER_DIM,
                    );
                }
                if state.yaml_dirty {
                    pill_badge(ui, "MODIFIED", ACCENT_AMBER, ACCENT_AMBER_DIM);
                }
            });
        }

        if !has_parse_err && !state.yaml_validation.is_empty() {
            for msg in state.yaml_validation.iter().take(4) {
                let col = match msg.level {
                    ValidationLevel::Error => ACCENT_ROSE,
                    ValidationLevel::Warning => ACCENT_AMBER,
                    ValidationLevel::Info => TEXT_SECONDARY,
                };
                ui.label(
                    RichText::new(format!("• {}", msg.message))
                        .size(11.0)
                        .color(col),
                );
            }
        }
    });

    ui.add_space(4.0);

    // Monospace YAML Editor
    ScrollArea::vertical()
        .id_salt("yaml_editor_scroll")
        .show(ui, |ui| {
            let resp = ui.add(
                TextEdit::multiline(&mut state.yaml_text)
                    .font(egui::TextStyle::Monospace)
                    .code_editor()
                    .desired_width(f32::INFINITY)
                    .desired_rows(26),
            );
            if resp.changed() {
                state.revalidate_yaml_buffer();
            }
        });

    action
}
