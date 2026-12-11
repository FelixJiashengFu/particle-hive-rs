use egui::{Pos2, Rect, Vec2};

use super::state::{DockSide, MIN_FLOAT, MIN_HEIGHT, MIN_WIDTH};
use crate::ui::dock::{top_bar_height, MARGIN};

/// The edge a panel dropped at `pointer` docks to: near an edge of the window docks there,
/// anywhere else floats.
pub fn drop_target(screen: Rect, pointer: Pos2) -> DockSide {
    let zone_x = (screen.width() * 0.1).clamp(56.0, 120.0);
    let zone_y = (screen.height() * 0.12).clamp(56.0, 120.0);
    let top = screen.top() + MARGIN + top_bar_height(screen.width());
    let d = [
        (DockSide::Left, (pointer.x - screen.left()) / zone_x),
        (DockSide::Right, (screen.right() - pointer.x) / zone_x),
        (DockSide::Top, (pointer.y - top) / zone_y),
        (DockSide::Bottom, (screen.bottom() - pointer.y) / zone_y),
    ];
    d.into_iter()
        .filter(|(_, v)| *v < 1.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(side, _)| side)
        .unwrap_or(DockSide::Float)
}

/// A flick at the end of a drag: fast enough toward an edge, the panel is put away there.
pub fn flick_edge(velocity: Vec2, travelled: Vec2) -> Option<DockSide> {
    let speed = velocity.length();
    if speed < 1100.0 || travelled.length() < 36.0 {
        return None;
    }
    let side = if velocity.x.abs() > velocity.y.abs() * 1.3 {
        if velocity.x < 0.0 {
            DockSide::Left
        } else {
            DockSide::Right
        }
    } else if velocity.y.abs() > velocity.x.abs() * 1.3 {
        if velocity.y < 0.0 {
            DockSide::Top
        } else {
            DockSide::Bottom
        }
    } else {
        return None;
    };
    // It must also have moved that way, not just twitched at the end.
    (travelled.dot(side.outward()) > 24.0).then_some(side)
}

/// Which edges of a panel can be dragged to resize it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Edges {
    pub left: bool,
    pub right: bool,
    pub top: bool,
    pub bottom: bool,
}

impl Edges {
    /// The edge that faces the scene, or all of them for a floating panel.
    pub fn for_side(side: DockSide) -> Self {
        match side {
            DockSide::Left => Self {
                right: true,
                ..Self::default()
            },
            DockSide::Right => Self {
                left: true,
                ..Self::default()
            },
            DockSide::Top => Self {
                bottom: true,
                ..Self::default()
            },
            DockSide::Bottom => Self {
                top: true,
                ..Self::default()
            },
            DockSide::Float => Self {
                left: true,
                right: true,
                top: true,
                bottom: true,
            },
        }
    }
}

/// `rect` resized by dragging `grab` edges by `delta`, respecting the minimum size.
pub fn resize_rect(rect: Rect, grab: Edges, delta: Vec2) -> Rect {
    let mut r = rect;
    if grab.left {
        r.min.x = (r.min.x + delta.x).min(r.max.x - MIN_FLOAT.x.min(MIN_WIDTH));
    }
    if grab.right {
        r.max.x = (r.max.x + delta.x).max(r.min.x + MIN_FLOAT.x.min(MIN_WIDTH));
    }
    if grab.top {
        r.min.y = (r.min.y + delta.y).min(r.max.y - MIN_HEIGHT);
    }
    if grab.bottom {
        r.max.y = (r.max.y + delta.y).max(r.min.y + MIN_HEIGHT);
    }
    r
}
