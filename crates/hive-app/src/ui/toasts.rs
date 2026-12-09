//! Glass toasts: short notices that rise in above the status bar, stack newest at the bottom
//! and sink away after a few seconds (errors stay longer).

use std::time::{Duration, Instant};

use egui::{Align2, Id, Pos2, Rect, RichText, Vec2};

use crate::ui::glass::{self, GlassKind, SPRING_PANEL};
use crate::ui::theme::{ACCENT, ACCENT_EMERALD, ACCENT_ROSE, TEXT_PRIMARY};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub id: u64,
    pub text: String,
    pub kind: ToastKind,
    pub born: Instant,
}

impl Toast {
    pub fn lifetime(&self) -> Duration {
        match self.kind {
            ToastKind::Error => Duration::from_secs(8),
            _ => Duration::from_millis(4200),
        }
    }

    pub fn expired(&self, now: Instant) -> bool {
        now.duration_since(self.born) > self.lifetime() + Duration::from_millis(400)
    }
}

/// Most toasts shown at once; older ones leave first.
pub const MAX_TOASTS: usize = 4;

/// Adds a toast, keeping at most [`MAX_TOASTS`]. A toast with the same text as the newest one
/// refreshes it instead of stacking a duplicate.
pub fn push_toast(toasts: &mut Vec<Toast>, next_id: &mut u64, text: String, kind: ToastKind) {
    if let Some(last) = toasts.last_mut() {
        if last.text == text && last.kind == kind {
            last.born = Instant::now();
            return;
        }
    }
    *next_id += 1;
    toasts.push(Toast {
        id: *next_id,
        text,
        kind,
        born: Instant::now(),
    });
    while toasts.len() > MAX_TOASTS {
        toasts.remove(0);
    }
}

/// Draws the stack with its bottom edge at `bottom_center`; drops expired toasts.
pub fn show_toasts(ctx: &egui::Context, toasts: &mut Vec<Toast>, bottom_center: Pos2) {
    let now = Instant::now();
    toasts.retain(|t| !t.expired(now));
    let mut y = bottom_center.y;
    for toast in toasts.iter().rev() {
        let age = now.duration_since(toast.born).as_secs_f32();
        let life = toast.lifetime().as_secs_f32();
        let leaving = age > life;
        let id = Id::unique(("toast", toast.id));
        // Rises in from below on a spring, fades out at the end of its life.
        let rise = glass::spring(
            ctx,
            id.with("rise"),
            if leaving { 0.0 } else { 1.0 },
            SPRING_PANEL,
        );
        let opacity = rise.clamp(0.0, 1.0);
        let (accent, mark) = match toast.kind {
            ToastKind::Info => (ACCENT, "●"),
            ToastKind::Success => (ACCENT_EMERALD, "✔"),
            ToastKind::Error => (ACCENT_ROSE, "⚠"),
        };
        let galley_w = (toast.text.chars().count() as f32 * 7.2 + 56.0).clamp(160.0, 560.0);
        let size = Vec2::new(galley_w, 36.0);
        let offset = (1.0 - rise) * 18.0;
        let rect = Rect::from_min_size(
            Pos2::new(bottom_center.x - size.x * 0.5, y - size.y + offset),
            size,
        );
        glass::push(ctx, rect, size.y * 0.5, GlassKind::Toast, opacity);
        egui::Area::new(id)
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .interactable(false)
            .show(ctx, |ui| {
                ui.set_opacity(opacity);
                let painter = ui.painter_at(rect);
                painter.text(
                    rect.left_center() + Vec2::new(16.0, 0.0),
                    Align2::LEFT_CENTER,
                    mark,
                    egui::FontId::proportional(12.0),
                    accent,
                );
                let text_rect = Rect::from_min_max(
                    rect.min + Vec2::new(34.0, 0.0),
                    rect.max - Vec2::new(14.0, 0.0),
                );
                ui.put(
                    text_rect,
                    egui::Label::new(RichText::new(&toast.text).size(12.5).color(TEXT_PRIMARY))
                        .truncate(),
                );
            });
        y -= size.y + 8.0;
    }
    if !toasts.is_empty() {
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_toasts_refresh_and_stack_is_bounded() {
        let mut toasts = Vec::new();
        let mut next = 0;
        push_toast(&mut toasts, &mut next, "a".into(), ToastKind::Info);
        push_toast(&mut toasts, &mut next, "a".into(), ToastKind::Info);
        assert_eq!(toasts.len(), 1);
        for i in 0..10 {
            push_toast(&mut toasts, &mut next, format!("n{i}"), ToastKind::Success);
        }
        assert_eq!(toasts.len(), MAX_TOASTS);
        assert_eq!(toasts.last().unwrap().text, "n9");
    }

    #[test]
    fn errors_live_longer() {
        let mut toasts = Vec::new();
        let mut next = 0;
        push_toast(&mut toasts, &mut next, "ok".into(), ToastKind::Info);
        push_toast(&mut toasts, &mut next, "bad".into(), ToastKind::Error);
        assert!(toasts[1].lifetime() > toasts[0].lifetime());
        let later = Instant::now() + Duration::from_secs(5);
        assert!(toasts[0].expired(later));
        assert!(!toasts[1].expired(later));
    }
}
