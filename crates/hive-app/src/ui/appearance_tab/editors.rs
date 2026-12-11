use egui::{RichText, Slider, Ui};
use hive_gpu::BackdropPattern;

use crate::app_state::{SingleKeyShortcutMode, StudioState};
use crate::ui::i18n::UiLang;
use crate::ui::theme::{compact_button, labeled_row, text_muted};
use crate::ui::themes::AppearanceState;
use crate::ui::toasts::{ToastPrefs, MAX_TIMEOUT_SCALE, MIN_TIMEOUT_SCALE};
use crate::ui::visuals_tab::srgb_edit;

use super::pattern_label;

pub(super) fn custom_editor(ui: &mut Ui, lang: UiLang, a: &mut AppearanceState) {
    let mut b = a.backdrop();
    let mut changed = false;
    ui.label(
        RichText::new(lang.tr(
            "改动任何一项即从当前主题派生出“自定义”背景",
            "Changing anything here starts a custom backdrop from the current theme",
        ))
        .size(11.0)
        .color(text_muted()),
    );
    for (i, label) in [
        lang.tr("顶部", "Top"),
        lang.tr("中部", "Middle"),
        lang.tr("底部", "Bottom"),
    ]
    .into_iter()
    .enumerate()
    {
        labeled_row(ui, label, |ui, _label_id| {
            changed |= srgb_edit(ui, &mut b.stops[i]);
            if i == 0
                && compact_button(ui, lang.tr("单色", "Flat"))
                    .on_hover_text(lang.tr("三段都用中部颜色", "Use the middle colour everywhere"))
                    .clicked()
            {
                b.stops = [b.stops[1]; 3];
                changed = true;
            }
        });
    }
    labeled_row(ui, lang.tr("柔光", "Glow"), |ui, label_id| {
        let mut rgb = [b.glow[0], b.glow[1], b.glow[2]];
        if srgb_edit(ui, &mut rgb) {
            b.glow[..3].copy_from_slice(&rgb);
            changed = true;
        }
        changed |= ui
            .add(Slider::new(&mut b.glow[3], 0.0..=0.6).show_value(false))
            .labelled_by(label_id)
            .changed();
    });
    labeled_row(ui, lang.tr("图案", "Pattern"), |ui, label_id| {
        let mut kind = b.pattern_kind();
        egui::ComboBox::from_id_salt("custom_pattern")
            .selected_text(pattern_label(kind, lang))
            .width(120.0)
            .show_ui(ui, |ui| {
                for k in BackdropPattern::ALL {
                    changed |= ui
                        .selectable_value(&mut kind, k, pattern_label(k, lang))
                        .changed();
                }
            })
            .response
            .labelled_by(label_id);
        if changed {
            b.pattern = BackdropPattern::ALL
                .iter()
                .position(|k| *k == kind)
                .unwrap_or(0) as u8;
        }
    });
    if b.pattern_kind() != BackdropPattern::None {
        labeled_row(
            ui,
            lang.tr("图案颜色", "Pattern colour"),
            |ui, label_id| {
                let mut rgb = [b.pattern_color[0], b.pattern_color[1], b.pattern_color[2]];
                if srgb_edit(ui, &mut rgb) {
                    b.pattern_color[..3].copy_from_slice(&rgb);
                    changed = true;
                }
                changed |= ui
                    .add(Slider::new(&mut b.pattern_color[3], 0.0..=1.0).show_value(false))
                    .labelled_by(label_id)
                    .changed();
            },
        );
    }
    if changed {
        a.begin_custom();
        a.custom = b.sanitized();
    }
}

pub(super) fn glass_editor(ui: &mut Ui, lang: UiLang, state: &mut StudioState) {
    let mut reduce = !state.chrome.glass.transparency;
    if ui
        .checkbox(&mut reduce, lang.tr("降低透明度", "Reduce transparency"))
        .on_hover_text(lang.tr(
            "面板几乎不透明，文字对比度最高",
            "Nearly opaque panels for the highest text contrast",
        ))
        .changed()
    {
        state.chrome.glass.transparency = !reduce;
    }
    let mut reduce_motion = !state.chrome.glass.motion;
    if ui
        .checkbox(&mut reduce_motion, lang.tr("减弱动态效果", "Reduce motion"))
        .on_hover_text(lang.tr(
            "关闭弹簧动画与相机滑行",
            "Turns off springs and camera glides",
        ))
        .changed()
    {
        state.chrome.glass.motion = !reduce_motion;
    }
    labeled_row(
        ui,
        lang.tr("单键快捷键", "Single-key"),
        |ui, _label_id| {
            let tip = lang.tr(
            "控制单字符全局快捷键（避免语音输入或误触触发）；Ctrl/⌘+K、F1、Esc 始终可用",
            "Controls single-character global shortcuts (prevents accidental or speech-input triggers); Ctrl/⌘+K, F1 and Esc always stay active",
        );
            for mode in SingleKeyShortcutMode::ALL {
                ui.selectable_value(
                    &mut state.chrome.single_key_shortcuts,
                    mode,
                    mode.label(lang),
                )
                .on_hover_text(tip);
            }
        },
    );
    ui.add_enabled_ui(state.chrome.glass.transparency, |ui| {
        labeled_row(ui, lang.tr("磨砂", "Frost"), |ui, label_id| {
            ui.add(Slider::new(&mut state.chrome.glass.frost, 0.0..=2.5))
                .labelled_by(label_id);
        });
        labeled_row(ui, lang.tr("着色浓度", "Tint"), |ui, label_id| {
            ui.add(Slider::new(&mut state.chrome.glass.tint, 0.2..=0.95))
                .labelled_by(label_id);
        });
        labeled_row(ui, lang.tr("边缘折射", "Refraction"), |ui, label_id| {
            ui.add(Slider::new(&mut state.chrome.glass.refraction, 0.0..=2.5))
                .labelled_by(label_id);
        });
        labeled_row(ui, lang.tr("边缘映射", "Rim mirror"), |ui, label_id| {
            ui.add(Slider::new(&mut state.chrome.glass.mirror, 0.0..=1.5))
                .labelled_by(label_id);
        });
        labeled_row(ui, lang.tr("磨砂采样", "Frost taps"), |ui, label_id| {
            ui.add(Slider::new(&mut state.chrome.glass.frost_taps, 8..=32))
                .labelled_by(label_id)
                .on_hover_text(lang.tr(
                    "每像素采样数：越少越快（弱 GPU 推荐 12）",
                    "Taps per pixel: fewer is faster (12 on weak GPUs)",
                ));
        });
    });
    ui.label(
        RichText::new(lang.tr(
            "着色器移植自 Liquid Glass UI (MIT)；配色灵感来自 Yejian PDF",
            "Shader ported from Liquid Glass UI (MIT); colours after Yejian PDF",
        ))
        .size(10.5)
        .color(text_muted()),
    );
}

pub(super) fn notifications_editor(ui: &mut Ui, lang: UiLang, prefs: &mut ToastPrefs) {
    ui.checkbox(
        &mut prefs.auto_dismiss,
        lang.tr("自动关闭通知", "Auto-dismiss notifications"),
    )
    .on_hover_text(lang.tr(
        "关闭后，所有通知将保持显示直到手动关闭或按 Esc",
        "When off, all notifications stay visible until dismissed or cleared with Esc",
    ));
    ui.checkbox(
        &mut prefs.persist_errors,
        lang.tr("错误通知保持显示", "Keep error notices until dismissed"),
    )
    .on_hover_text(lang.tr(
        "错误提示不会自动消失，需点击关闭按钮或按 Esc",
        "Error notifications stay on screen until closed or dismissed with Esc",
    ));
    ui.add_enabled_ui(prefs.auto_dismiss, |ui| {
        labeled_row(ui, lang.tr("停留时长", "Duration"), |ui, label_id| {
            ui.add(
                Slider::new(
                    &mut prefs.timeout_scale,
                    MIN_TIMEOUT_SCALE..=MAX_TIMEOUT_SCALE,
                )
                .suffix("×")
                .fixed_decimals(1),
            )
            .labelled_by(label_id)
            .on_hover_text(lang.tr(
                "通知自动消失时间的倍率（1×–10×）",
                "Multiplier for notification auto-dismiss duration (1×–10×)",
            ));
        });
    });
}
