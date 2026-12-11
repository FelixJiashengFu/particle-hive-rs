use egui::{Pos2, Rect, Vec2};

use crate::ui::dock::{top_bar_height, GAP, MARGIN};

use super::state::{DockSide, PanelId, PanelPlacement, PanelPrefs, RailSide, MIN_FLOAT};
use super::MIN_TARGET_SIZE;

/// Below this width the normal telemetry and replay controls need their own row across the window.
const MIN_INLINE_STATUS_WIDTH: f32 = 650.0;
const STATUS_RAIL_HEIGHT: f32 = 76.0;

/// One panel's place this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelFrame {
    /// Where it is drawn (already slid out by `1 - shown`).
    pub rect: Rect,
    /// Where it is when fully shown.
    pub home: Rect,
    pub shown: f32,
    pub side: DockSide,
}

/// The arrangement of a frame (points).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DockLayout {
    pub screen: Rect,
    /// Everything under the top bar, inside the margins.
    pub area: Rect,
    /// The part of the scene no docked panel covers.
    pub free: Rect,
    /// The bottom status capsule is anchored here, outside the panels, in narrow scenes.
    pub status_rail_anchor: Option<Pos2>,
    pub frames: [PanelFrame; 2],
    /// The divider between two panels sharing an edge, when both are shown.
    pub divider: Option<(DockSide, Rect)>,
    pub rail: RailSide,
}

struct EdgeGeometry {
    wl: f32,
    wr: f32,
    ht: f32,
    hb: f32,
    carve_l: f32,
    carve_r: f32,
    free: Rect,
}

impl DockLayout {
    pub fn frame(&self, id: PanelId) -> &PanelFrame {
        &self.frames[id.index()]
    }

    /// Lays out the panels. `shown` animates each panel in (1) and out (0); a panel in
    /// `dragging` floats at that rect and covers nothing.
    pub fn compute(
        screen: Rect,
        prefs: &PanelPrefs,
        shown: [f32; 2],
        dragging: Option<(PanelId, Rect)>,
    ) -> Self {
        let area_top = screen.top() + MARGIN + top_bar_height(screen.width()) + GAP;
        let mut area = Rect::from_min_max(
            Pos2::new(screen.left() + MARGIN, area_top),
            Pos2::new(
                (screen.right() - MARGIN).max(screen.left() + MARGIN + 80.0),
                (screen.bottom() - MARGIN).max(area_top + 80.0),
            ),
        );
        let side_of = |id: PanelId| match dragging {
            Some((d, _)) if d == id => DockSide::Float,
            _ => prefs.get(id).side,
        };
        let shown_clamped = [shown[0].clamp(0.0, 1.0), shown[1].clamp(0.0, 1.0)];
        let mut edges = compute_edge_geometry(area, prefs, shown_clamped, side_of);
        let status_rail_anchor = if edges.free.width() < MIN_INLINE_STATUS_WIDTH {
            let anchor = Pos2::new(screen.center().x, area.bottom());
            area.max.y -= STATUS_RAIL_HEIGHT;
            edges = compute_edge_geometry(area, prefs, shown_clamped, side_of);
            Some(anchor)
        } else {
            None
        };
        let floating_screen = if status_rail_anchor.is_some() {
            Rect::from_min_max(screen.min, Pos2::new(screen.right(), area.bottom()))
        } else {
            screen
        };

        let mut frames = [PanelFrame {
            rect: Rect::NOTHING,
            home: Rect::NOTHING,
            shown: 0.0,
            side: DockSide::Float,
        }; 2];
        let mut divider = None;
        let workbench_share = prefs.split.clamp(0.2, 0.8);
        for side in DockSide::EDGES {
            let m: Vec<PanelId> = PanelId::ALL
                .into_iter()
                .filter(|&id| side_of(id) == side)
                .collect();
            if m.is_empty() {
                continue;
            }
            let strip = edge_strip(side, area, &edges);
            if let Some(div) =
                layout_edge_strip(side, strip, &m, shown_clamped, workbench_share, &mut frames)
            {
                divider = Some(div);
            }
        }
        let dragging = dragging.map(|(id, rect)| {
            if status_rail_anchor.is_some() {
                let max_height = (area.height() - 4.0).max(MIN_FLOAT.y);
                let size = Vec2::new(rect.width(), rect.height().min(max_height));
                (
                    id,
                    clamp_onto(floating_screen, Rect::from_min_size(rect.min, size)),
                )
            } else {
                (id, rect)
            }
        });
        layout_floating_panels(
            floating_screen,
            prefs,
            shown_clamped,
            dragging,
            side_of,
            &mut frames,
        );
        Self {
            screen,
            area,
            free: edges.free,
            status_rail_anchor,
            frames,
            divider,
            rail: prefs.rail,
        }
    }

    /// The free space as a share of the screen: `(centre, size)` for camera framing.
    pub fn free_region_normalized(&self) -> ([f32; 2], [f32; 2]) {
        let s = self.screen;
        let f = self.free;
        (
            [
                (f.center().x - s.left()) / s.width().max(1.0),
                (f.center().y - s.top()) / s.height().max(1.0),
            ],
            [
                f.width() / s.width().max(1.0),
                f.height() / s.height().max(1.0),
            ],
        )
    }

    /// Small tabs on the window's edges for panels that are docked there but hidden: click
    /// or pull one to slide its panel back.
    pub fn peek_tabs(&self, prefs: &PanelPrefs) -> Vec<(PanelId, Rect, DockSide)> {
        let mut tabs = Vec::new();
        for id in PanelId::ALL {
            let p = prefs.get(id);
            let f = self.frame(id);
            if p.open || f.side == DockSide::Float || f.shown > 0.02 {
                continue;
            }
            let (thick, long) = (MIN_TARGET_SIZE, 72.0);
            let c = f.home.center();
            let s = self.screen;
            let r = match f.side {
                DockSide::Left => Rect::from_center_size(
                    Pos2::new(s.left() + thick * 0.5 + 2.0, c.y),
                    Vec2::new(thick, long),
                ),
                DockSide::Right => Rect::from_center_size(
                    Pos2::new(s.right() - thick * 0.5 - 2.0, c.y),
                    Vec2::new(thick, long),
                ),
                DockSide::Top => Rect::from_center_size(
                    Pos2::new(c.x, self.area.top() + thick * 0.5 - GAP * 0.5),
                    Vec2::new(long, thick),
                ),
                DockSide::Bottom => Rect::from_center_size(
                    Pos2::new(c.x, s.bottom() - thick * 0.5 - 2.0),
                    Vec2::new(long, thick),
                ),
                DockSide::Float => continue,
            };
            tabs.push((id, r, f.side));
        }
        tabs
    }
}

fn compute_edge_geometry(
    area: Rect,
    prefs: &PanelPrefs,
    shown: [f32; 2],
    side_of: impl Fn(PanelId) -> DockSide,
) -> EdgeGeometry {
    let thickness = |side: DockSide| -> (f32, f32) {
        let m: Vec<PanelId> = PanelId::ALL
            .into_iter()
            .filter(|&id| side_of(id) == side)
            .collect();
        let full = m
            .iter()
            .map(|&id| {
                let p = prefs.get(id);
                if side.is_vertical_edge() {
                    p.width
                } else {
                    p.height
                }
            })
            .fold(0.0_f32, f32::max);
        let vis = m
            .iter()
            .map(|&id| shown[id.index()])
            .fold(0.0_f32, f32::max);
        (full, vis)
    };
    let (wl, sl) = thickness(DockSide::Left);
    let (wr, sr) = thickness(DockSide::Right);
    let (ht, st) = thickness(DockSide::Top);
    let (hb, sb) = thickness(DockSide::Bottom);
    let budget_x = (area.width() - 2.0 * GAP - 280.0).max(200.0);
    let want_x = wl * sl + wr * sr;
    let kx = if want_x > budget_x {
        budget_x / want_x
    } else {
        1.0
    };
    let (wl, wr) = (wl * kx, wr * kx);
    let budget_y = (area.height() - 2.0 * GAP - 180.0).max(120.0);
    let want_y = ht * st + hb * sb;
    let ky = if want_y > budget_y {
        budget_y / want_y
    } else {
        1.0
    };
    let (ht, hb) = (ht * ky, hb * ky);

    let carve_l = (wl + GAP) * sl;
    let carve_r = (wr + GAP) * sr;
    let carve_t = (ht + GAP) * st;
    let carve_b = (hb + GAP) * sb;
    let raw = Rect::from_min_max(
        Pos2::new(area.left() + carve_l, area.top() + carve_t),
        Pos2::new(area.right() - carve_r, area.bottom() - carve_b),
    );
    let free = Rect::from_min_max(
        raw.min,
        Pos2::new(
            raw.right().max(raw.left() + 40.0),
            raw.bottom().max(raw.top() + 40.0),
        ),
    );
    EdgeGeometry {
        wl,
        wr,
        ht,
        hb,
        carve_l,
        carve_r,
        free,
    }
}

fn edge_strip(side: DockSide, area: Rect, e: &EdgeGeometry) -> Rect {
    match side {
        DockSide::Left => {
            Rect::from_min_max(area.min, Pos2::new(area.left() + e.wl, area.bottom()))
        }
        DockSide::Right => Rect::from_min_max(Pos2::new(area.right() - e.wr, area.top()), area.max),
        DockSide::Top => Rect::from_min_max(
            Pos2::new(area.left() + e.carve_l, area.top()),
            Pos2::new(area.right() - e.carve_r, area.top() + e.ht),
        ),
        DockSide::Bottom => Rect::from_min_max(
            Pos2::new(area.left() + e.carve_l, area.bottom() - e.hb),
            Pos2::new(area.right() - e.carve_r, area.bottom()),
        ),
        DockSide::Float => unreachable!(),
    }
}

fn layout_edge_strip(
    side: DockSide,
    strip: Rect,
    members: &[PanelId],
    shown: [f32; 2],
    workbench_share: f32,
    frames: &mut [PanelFrame; 2],
) -> Option<(DockSide, Rect)> {
    let along_vertical = side.is_vertical_edge();
    let len = if along_vertical {
        strip.height()
    } else {
        strip.width()
    };
    let start = if along_vertical {
        strip.top()
    } else {
        strip.left()
    };
    let slide = MARGIN + 28.0;
    let weights: Vec<f32> = members
        .iter()
        .map(|&id| {
            let share = if members.len() == 1 {
                1.0
            } else if id == PanelId::Workbench {
                workbench_share
            } else {
                1.0 - workbench_share
            };
            share * shown[id.index()]
        })
        .collect();
    let total_w: f32 = weights.iter().sum();
    let both = members.len() == 2 && total_w > 1e-6 && weights.iter().all(|w| *w > 0.0);
    let gap = if both {
        GAP * shown[members[0].index()].min(shown[members[1].index()])
    } else {
        0.0
    };
    let usable = len - gap;
    let mut cursor = start;
    for (k, &id) in members.iter().enumerate() {
        let shown_k = shown[id.index()];
        let l = if both && shown_k > 1e-3 {
            usable * weights[k] / total_w
        } else {
            len
        };
        let from = if both && shown_k > 1e-3 {
            cursor
        } else {
            start
        };
        let home = if along_vertical {
            Rect::from_min_max(
                Pos2::new(strip.left(), from),
                Pos2::new(strip.right(), from + l),
            )
        } else {
            Rect::from_min_max(
                Pos2::new(from, strip.top()),
                Pos2::new(from + l, strip.bottom()),
            )
        };
        if both && shown_k > 1e-3 {
            cursor = from + l + gap;
        }
        let thick = if along_vertical {
            home.width()
        } else {
            home.height()
        };
        let out = side.outward() * (thick + slide) * (1.0 - shown_k);
        frames[id.index()] = PanelFrame {
            rect: home.translate(out),
            home,
            shown: shown_k,
            side,
        };
    }
    if both && shown[members[0].index()] > 0.5 && shown[members[1].index()] > 0.5 {
        let a = frames[members[0].index()].home;
        let r = if along_vertical {
            Rect::from_min_max(
                Pos2::new(a.left(), a.bottom()),
                Pos2::new(a.right(), a.bottom() + gap),
            )
        } else {
            Rect::from_min_max(
                Pos2::new(a.right(), a.top()),
                Pos2::new(a.right() + gap, a.bottom()),
            )
        };
        Some((side, r))
    } else {
        None
    }
}

fn layout_floating_panels(
    screen: Rect,
    prefs: &PanelPrefs,
    shown: [f32; 2],
    dragging: Option<(PanelId, Rect)>,
    side_of: impl Fn(PanelId) -> DockSide,
    frames: &mut [PanelFrame; 2],
) {
    for id in PanelId::ALL {
        if side_of(id) != DockSide::Float {
            continue;
        }
        let home = match dragging {
            Some((d, r)) if d == id => r,
            _ => float_rect(screen, prefs.get(id), id),
        };
        let shown_k = shown[id.index()];
        frames[id.index()] = PanelFrame {
            // Floating panels rise a little as they appear.
            rect: home.translate(Vec2::new(0.0, 18.0 * (1.0 - shown_k))),
            home,
            shown: shown_k,
            side: DockSide::Float,
        };
    }
}

/// A floating panel's rect, kept on the window (a negative stored position means "place it
/// in the right half").
pub fn float_rect(screen: Rect, p: &PanelPlacement, id: PanelId) -> Rect {
    let max = Vec2::new(
        (screen.width() - 2.0 * MARGIN).max(MIN_FLOAT.x),
        (screen.height() - 2.0 * MARGIN - top_bar_height(screen.width()) - GAP).max(MIN_FLOAT.y),
    );
    let size = Vec2::new(p.float_size[0], p.float_size[1]).min(max);
    let pos = if p.float_pos[0] < 0.0 || p.float_pos[1] < 0.0 {
        let x = match id {
            PanelId::Workbench => screen.left() + 70.0,
            PanelId::Inspector => screen.right() - size.x - 70.0,
        };
        Pos2::new(
            x,
            screen.top() + MARGIN + top_bar_height(screen.width()) + GAP + 24.0,
        )
    } else {
        screen.min + Vec2::new(p.float_pos[0], p.float_pos[1])
    };
    clamp_onto(screen, Rect::from_min_size(pos, size))
}

/// Moves `r` (not resizing it) so it lies inside the window below the top bar.
pub fn clamp_onto(screen: Rect, r: Rect) -> Rect {
    let lo = Pos2::new(
        screen.left() + 4.0,
        screen.top() + MARGIN + top_bar_height(screen.width()) + 4.0,
    );
    let hi = Pos2::new(screen.right() - 4.0, screen.bottom() - 4.0);
    let x = r.left().clamp(lo.x, (hi.x - r.width()).max(lo.x));
    let y = r.top().clamp(lo.y, (hi.y - r.height()).max(lo.y));
    Rect::from_min_size(Pos2::new(x, y), r.size())
}
