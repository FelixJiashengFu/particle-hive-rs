//! Dockable glass panels: the Workbench (presets, parameters, annealing, YAML) and the Inspector
//! (visuals, analytics, appearance) can each dock to any edge of the window or float, share an
//! edge with a draggable divider, be resized from the edge that faces the scene, be flicked off
//! the screen and pulled back from a peek tab. This module is the geometry: pure and tested.
//! The interaction lives in `studio_app` and `dock`.

use egui::{Pos2, Rect, Vec2};
use serde::{Deserialize, Serialize};

use crate::ui::dock::{BAR_HEIGHT, GAP, MARGIN};

/// Minimum pointer target dimension in logical pixels (WCAG 2.2 SC 2.5.8).
pub const MIN_TARGET_SIZE: f32 = 24.0;
const CHROME_EDGE_HALF: f32 = MIN_TARGET_SIZE * 0.5;

/// The two panels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PanelId {
    Workbench,
    Inspector,
}

impl PanelId {
    pub const ALL: [Self; 2] = [Self::Workbench, Self::Inspector];

    pub fn index(self) -> usize {
        match self {
            Self::Workbench => 0,
            Self::Inspector => 1,
        }
    }

    pub fn other(self) -> Self {
        match self {
            Self::Workbench => Self::Inspector,
            Self::Inspector => Self::Workbench,
        }
    }

    pub fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::Workbench, true) => "工作台",
            (Self::Workbench, false) => "Workbench",
            (Self::Inspector, true) => "检视器",
            (Self::Inspector, false) => "Inspector",
        }
    }
}

/// Where a panel lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DockSide {
    #[default]
    Left,
    Right,
    Top,
    Bottom,
    Float,
}

impl DockSide {
    pub const EDGES: [Self; 4] = [Self::Left, Self::Right, Self::Top, Self::Bottom];

    pub fn is_vertical_edge(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    pub fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::Left, true) => "停靠左侧",
            (Self::Left, false) => "Dock left",
            (Self::Right, true) => "停靠右侧",
            (Self::Right, false) => "Dock right",
            (Self::Top, true) => "停靠顶部",
            (Self::Top, false) => "Dock top",
            (Self::Bottom, true) => "停靠底部",
            (Self::Bottom, false) => "Dock bottom",
            (Self::Float, true) => "浮动",
            (Self::Float, false) => "Float",
        }
    }

    /// The unit vector pointing out of the window through this edge.
    pub fn outward(self) -> Vec2 {
        match self {
            Self::Left => Vec2::new(-1.0, 0.0),
            Self::Right => Vec2::new(1.0, 0.0),
            Self::Top => Vec2::new(0.0, -1.0),
            Self::Bottom => Vec2::new(0.0, 1.0),
            Self::Float => Vec2::ZERO,
        }
    }
}

/// Which side of the scene the tool rail sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RailSide {
    #[default]
    Left,
    Right,
}

pub const MIN_WIDTH: f32 = 250.0;
pub const MAX_WIDTH: f32 = 720.0;
pub const MIN_HEIGHT: f32 = 170.0;
pub const MAX_HEIGHT: f32 = 900.0;
pub const MIN_FLOAT: Vec2 = Vec2::new(260.0, 220.0);
/// Discrete panel resize step (points) for keyboard shortcuts and single-click steppers.
pub const SIZE_STEP: f32 = 32.0;
/// Discrete shared-edge split ratio step for keyboard shortcuts and single-click steppers.
pub const SPLIT_STEP: f32 = 0.05;

/// How one panel is placed (persisted).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelPlacement {
    pub open: bool,
    pub side: DockSide,
    /// The edge it goes back to when it stops floating.
    pub last_edge: DockSide,
    /// Width when docked left or right, height when docked top or bottom (points).
    pub width: f32,
    pub height: f32,
    /// Floating: top-left corner relative to the window, and size (points).
    pub float_pos: [f32; 2],
    pub float_size: [f32; 2],
}

impl Default for PanelPlacement {
    fn default() -> Self {
        Self {
            open: true,
            side: DockSide::Left,
            last_edge: DockSide::Left,
            width: 340.0,
            height: 300.0,
            float_pos: [120.0, 110.0],
            float_size: [360.0, 560.0],
        }
    }
}

impl PanelPlacement {
    fn docked(side: DockSide, width: f32) -> Self {
        Self {
            side,
            last_edge: side,
            width,
            ..Default::default()
        }
    }

    pub fn sanitized(mut self) -> Self {
        let fix =
            |v: f32, lo: f32, hi: f32, d: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
        let d = Self::default();
        self.width = fix(self.width, MIN_WIDTH, MAX_WIDTH, d.width);
        self.height = fix(self.height, MIN_HEIGHT, MAX_HEIGHT, d.height);
        self.float_pos = [
            fix(self.float_pos[0], -4000.0, 8000.0, d.float_pos[0]),
            fix(self.float_pos[1], -4000.0, 8000.0, d.float_pos[1]),
        ];
        self.float_size = [
            fix(self.float_size[0], MIN_FLOAT.x, 1600.0, d.float_size[0]),
            fix(self.float_size[1], MIN_FLOAT.y, 1400.0, d.float_size[1]),
        ];
        if self.last_edge == DockSide::Float {
            self.last_edge = DockSide::Left;
        }
        self
    }
}

/// Ready-made arrangements (the Layout menu and the command palette).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutPreset {
    /// Workbench left, inspector right.
    Classic,
    /// Inspector left, workbench right.
    Mirrored,
    /// Workbench left, inspector across the bottom: wide plots.
    BottomDrawer,
    /// Both stacked on the right: the scene keeps the whole left.
    StackedRight,
    /// Both float above the scene.
    Floating,
    /// Both hidden.
    Focus,
}

impl LayoutPreset {
    pub const ALL: [Self; 6] = [
        Self::Classic,
        Self::Mirrored,
        Self::BottomDrawer,
        Self::StackedRight,
        Self::Floating,
        Self::Focus,
    ];

    pub fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::Classic, true) => "经典：左右两栏",
            (Self::Classic, false) => "Classic: left & right",
            (Self::Mirrored, true) => "镜像：左右互换",
            (Self::Mirrored, false) => "Mirrored: swapped sides",
            (Self::BottomDrawer, true) => "底部抽屉：检视器在下方",
            (Self::BottomDrawer, false) => "Bottom drawer: inspector below",
            (Self::StackedRight, true) => "右侧堆叠：两面板同在右侧",
            (Self::StackedRight, false) => "Stacked right: both on the right",
            (Self::Floating, true) => "浮动：面板悬浮于场景之上",
            (Self::Floating, false) => "Floating: panels over the scene",
            (Self::Focus, true) => "专注：隐藏全部面板",
            (Self::Focus, false) => "Focus: hide both panels",
        }
    }
}

/// Where both panels and the rail go (persisted).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelPrefs {
    pub workbench: PanelPlacement,
    pub inspector: PanelPlacement,
    /// When both share an edge: the workbench's share of it (0.2..=0.8).
    pub split: f32,
    pub rail: RailSide,
}

impl Default for PanelPrefs {
    fn default() -> Self {
        Self {
            workbench: PanelPlacement::docked(DockSide::Left, 340.0),
            inspector: PanelPlacement {
                float_pos: [-1.0, -1.0], // resolved to the right half on first float
                ..PanelPlacement::docked(DockSide::Right, 360.0)
            },
            split: 0.5,
            rail: RailSide::Left,
        }
    }
}

impl PanelPrefs {
    pub fn get(&self, id: PanelId) -> &PanelPlacement {
        match id {
            PanelId::Workbench => &self.workbench,
            PanelId::Inspector => &self.inspector,
        }
    }

    pub fn get_mut(&mut self, id: PanelId) -> &mut PanelPlacement {
        match id {
            PanelId::Workbench => &mut self.workbench,
            PanelId::Inspector => &mut self.inspector,
        }
    }

    pub fn sanitized(mut self) -> Self {
        self.workbench = self.workbench.sanitized();
        self.inspector = self.inspector.sanitized();
        self.split = if self.split.is_finite() {
            self.split.clamp(0.2, 0.8)
        } else {
            0.5
        };
        self
    }

    pub fn toggle(&mut self, id: PanelId) {
        let p = self.get_mut(id);
        p.open = !p.open;
    }

    /// True when both panels are open and docked on the same window edge.
    pub fn shares_edge(&self) -> bool {
        self.workbench.open
            && self.inspector.open
            && self.workbench.side != DockSide::Float
            && self.workbench.side == self.inspector.side
    }

    /// Resizes `id` by discrete `(dw_steps, dh_steps)`, clamping to panel bounds and keeping
    /// shared-edge thickness synchronized.
    pub fn resize_step(&mut self, id: PanelId, dw_steps: i8, dh_steps: i8) {
        let dw = f32::from(dw_steps) * SIZE_STEP;
        let dh = f32::from(dh_steps) * SIZE_STEP;
        let side = self.get(id).side;
        let both_here = self.get(id.other()).side == side;
        match side {
            DockSide::Left | DockSide::Right => {
                if dw != 0.0 {
                    let w = (self.get(id).width + dw).clamp(MIN_WIDTH, MAX_WIDTH);
                    self.get_mut(id).width = w;
                    if both_here {
                        self.get_mut(id.other()).width = w;
                    }
                }
            }
            DockSide::Top | DockSide::Bottom => {
                if dh != 0.0 {
                    let h = (self.get(id).height + dh).clamp(MIN_HEIGHT, MAX_HEIGHT);
                    self.get_mut(id).height = h;
                    if both_here {
                        self.get_mut(id.other()).height = h;
                    }
                }
            }
            DockSide::Float => {
                let p = self.get_mut(id);
                if dw != 0.0 {
                    p.float_size[0] = (p.float_size[0] + dw).clamp(MIN_FLOAT.x, MAX_WIDTH);
                }
                if dh != 0.0 {
                    p.float_size[1] = (p.float_size[1] + dh).clamp(MIN_FLOAT.y, MAX_HEIGHT);
                }
            }
        }
    }

    /// Resets `id`'s size to its default for its current dock mode.
    pub fn reset_panel_size(&mut self, id: PanelId) {
        let defaults = Self::default();
        let def = *defaults.get(id);
        let side = self.get(id).side;
        let both_here = self.get(id.other()).side == side;
        match side {
            DockSide::Left | DockSide::Right => {
                self.get_mut(id).width = def.width;
                if both_here {
                    self.get_mut(id.other()).width = def.width;
                }
            }
            DockSide::Top | DockSide::Bottom => {
                self.get_mut(id).height = def.height;
                if both_here {
                    self.get_mut(id.other()).height = def.height;
                }
            }
            DockSide::Float => {
                self.get_mut(id).float_size = def.float_size;
            }
        }
    }

    /// Adjusts `split` by `delta * SPLIT_STEP` within `0.2..=0.8` when both panels share an edge.
    /// Returns `true` if the split was updated.
    pub fn adjust_split(&mut self, delta: i8) -> bool {
        if !self.shares_edge() || delta == 0 {
            return false;
        }
        self.split = (self.split + f32::from(delta) * SPLIT_STEP).clamp(0.2, 0.8);
        true
    }

    /// Resets the shared-edge split ratio to 0.5.
    pub fn reset_split(&mut self) {
        self.split = Self::default().split;
    }

    /// Moves a panel to `side`. A panel joining another on an edge takes its thickness, so
    /// the two share one column (or row). Floating keeps `float_rect` when given.
    pub fn dock(&mut self, id: PanelId, side: DockSide, float_rect: Option<Rect>) {
        let other = *self.get(id.other());
        let p = self.get_mut(id);
        p.side = side;
        p.open = true;
        match side {
            DockSide::Float => {
                if let Some(r) = float_rect {
                    p.float_pos = [r.left(), r.top()];
                    p.float_size = [r.width().max(MIN_FLOAT.x), r.height().max(MIN_FLOAT.y)];
                }
            }
            edge => {
                p.last_edge = edge;
                if other.side == edge {
                    if edge.is_vertical_edge() {
                        p.width = other.width;
                    } else {
                        p.height = other.height;
                    }
                }
            }
        }
    }

    pub fn apply_preset(&mut self, preset: LayoutPreset) {
        let (wb, ins) = (self.workbench, self.inspector);
        let keep = |mut p: PanelPlacement, side: DockSide| {
            p.open = true;
            p.side = side;
            if side != DockSide::Float {
                p.last_edge = side;
            }
            p
        };
        match preset {
            LayoutPreset::Classic => {
                self.workbench = keep(wb, DockSide::Left);
                self.inspector = keep(ins, DockSide::Right);
            }
            LayoutPreset::Mirrored => {
                self.workbench = keep(wb, DockSide::Right);
                self.inspector = keep(ins, DockSide::Left);
            }
            LayoutPreset::BottomDrawer => {
                self.workbench = keep(wb, DockSide::Left);
                self.inspector = keep(ins, DockSide::Bottom);
                self.inspector.height = self.inspector.height.max(280.0);
            }
            LayoutPreset::StackedRight => {
                self.workbench = keep(wb, DockSide::Right);
                self.inspector = keep(ins, DockSide::Right);
                let w = wb.width.max(ins.width);
                self.workbench.width = w;
                self.inspector.width = w;
                self.split = 0.45;
            }
            LayoutPreset::Floating => {
                self.workbench = keep(wb, DockSide::Float);
                self.inspector = keep(ins, DockSide::Float);
                self.workbench.float_pos = [70.0, 76.0];
                // A negative position means "the right half of whatever window this is".
                self.inspector.float_pos = [-1.0, -1.0];
            }
            LayoutPreset::Focus => {
                self.workbench.open = false;
                self.inspector.open = false;
            }
        }
    }
}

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
    pub frames: [PanelFrame; 2],
    /// The divider between two panels sharing an edge, when both are shown.
    pub divider: Option<(DockSide, Rect)>,
    pub rail: RailSide,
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
        let area = Rect::from_min_max(
            Pos2::new(
                screen.left() + MARGIN,
                screen.top() + MARGIN + BAR_HEIGHT + GAP,
            ),
            Pos2::new(
                (screen.right() - MARGIN).max(screen.left() + MARGIN + 80.0),
                (screen.bottom() - MARGIN).max(screen.top() + MARGIN + BAR_HEIGHT + GAP + 80.0),
            ),
        );
        let side_of = |id: PanelId| match dragging {
            Some((d, _)) if d == id => DockSide::Float,
            _ => prefs.get(id).side,
        };
        let s = |id: PanelId| shown[id.index()].clamp(0.0, 1.0);
        let members = |side: DockSide| -> Vec<PanelId> {
            PanelId::ALL
                .into_iter()
                .filter(|&id| side_of(id) == side)
                .collect()
        };
        // One thickness per edge: the larger of its panels'.
        let thickness = |side: DockSide| -> (f32, f32) {
            let m = members(side);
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
            let vis = m.iter().map(|&id| s(id)).fold(0.0_f32, f32::max);
            (full, vis)
        };
        let (wl, sl) = thickness(DockSide::Left);
        let (wr, sr) = thickness(DockSide::Right);
        let (ht, st) = thickness(DockSide::Top);
        let (hb, sb) = thickness(DockSide::Bottom);
        // Narrow or short windows squeeze the panels but keep some scene.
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
        let free = Rect::from_min_max(
            Pos2::new(area.left() + carve_l, area.top() + carve_t),
            Pos2::new(area.right() - carve_r, area.bottom() - carve_b),
        );
        let free = Rect::from_min_max(
            free.min,
            Pos2::new(
                free.right().max(free.left() + 40.0),
                free.bottom().max(free.top() + 40.0),
            ),
        );

        let mut frames = [PanelFrame {
            rect: Rect::NOTHING,
            home: Rect::NOTHING,
            shown: 0.0,
            side: DockSide::Float,
        }; 2];
        let mut divider = None;
        let workbench_share = prefs.split.clamp(0.2, 0.8);
        let slide = MARGIN + 28.0;
        for side in DockSide::EDGES {
            let m = members(side);
            if m.is_empty() {
                continue;
            }
            // The strip this edge's panels share.
            let strip = match side {
                DockSide::Left => {
                    Rect::from_min_max(area.min, Pos2::new(area.left() + wl, area.bottom()))
                }
                DockSide::Right => {
                    Rect::from_min_max(Pos2::new(area.right() - wr, area.top()), area.max)
                }
                // Top and bottom run between the side columns.
                DockSide::Top => Rect::from_min_max(
                    Pos2::new(area.left() + carve_l, area.top()),
                    Pos2::new(area.right() - carve_r, area.top() + ht),
                ),
                DockSide::Bottom => Rect::from_min_max(
                    Pos2::new(area.left() + carve_l, area.bottom() - hb),
                    Pos2::new(area.right() - carve_r, area.bottom()),
                ),
                DockSide::Float => unreachable!(),
            };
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
            // Shares of the strip: weights fade with `shown`, so one panel leaving gives the
            // other its room smoothly.
            let weights: Vec<f32> = m
                .iter()
                .map(|&id| {
                    let share = if m.len() == 1 {
                        1.0
                    } else if id == PanelId::Workbench {
                        workbench_share
                    } else {
                        1.0 - workbench_share
                    };
                    share * s(id)
                })
                .collect();
            let total_w: f32 = weights.iter().sum();
            // Two panels split the strip only while both are (at least partly) shown.
            let both = m.len() == 2 && total_w > 1e-6 && weights.iter().all(|w| *w > 0.0);
            let gap = if both {
                GAP * s(m[0]).min(s(m[1]))
            } else {
                0.0
            };
            let usable = len - gap;
            let mut cursor = start;
            for (k, &id) in m.iter().enumerate() {
                let shown_k = s(id);
                // A panel that is (nearly) alone takes the whole strip.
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
            if both && s(m[0]) > 0.5 && s(m[1]) > 0.5 {
                let a = frames[m[0].index()].home;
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
                divider = Some((side, r));
            }
        }
        for id in PanelId::ALL {
            if side_of(id) != DockSide::Float {
                continue;
            }
            let home = match dragging {
                Some((d, r)) if d == id => r,
                _ => float_rect(screen, prefs.get(id), id),
            };
            let shown_k = s(id);
            frames[id.index()] = PanelFrame {
                // Floating panels rise a little as they appear.
                rect: home.translate(Vec2::new(0.0, 18.0 * (1.0 - shown_k))),
                home,
                shown: shown_k,
                side: DockSide::Float,
            };
        }
        Self {
            screen,
            area,
            free,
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

/// A floating panel's rect, kept on the window (a negative stored position means "place it
/// in the right half").
pub fn float_rect(screen: Rect, p: &PanelPlacement, id: PanelId) -> Rect {
    let max = Vec2::new(
        (screen.width() - 2.0 * MARGIN).max(MIN_FLOAT.x),
        (screen.height() - 2.0 * MARGIN - BAR_HEIGHT - GAP).max(MIN_FLOAT.y),
    );
    let size = Vec2::new(p.float_size[0], p.float_size[1]).min(max);
    let pos = if p.float_pos[0] < 0.0 || p.float_pos[1] < 0.0 {
        let x = match id {
            PanelId::Workbench => screen.left() + 70.0,
            PanelId::Inspector => screen.right() - size.x - 70.0,
        };
        Pos2::new(x, screen.top() + MARGIN + BAR_HEIGHT + GAP + 24.0)
    } else {
        screen.min + Vec2::new(p.float_pos[0], p.float_pos[1])
    };
    clamp_onto(screen, Rect::from_min_size(pos, size))
}

/// Moves `r` (not resizing it) so it lies inside the window below the top bar.
pub fn clamp_onto(screen: Rect, r: Rect) -> Rect {
    let lo = Pos2::new(
        screen.left() + 4.0,
        screen.top() + MARGIN + BAR_HEIGHT + 4.0,
    );
    let hi = Pos2::new(screen.right() - 4.0, screen.bottom() - 4.0);
    let x = r.left().clamp(lo.x, (hi.x - r.width()).max(lo.x));
    let y = r.top().clamp(lo.y, (hi.y - r.height()).max(lo.y));
    Rect::from_min_size(Pos2::new(x, y), r.size())
}

/// The edge a panel dropped at `pointer` docks to: near an edge of the window docks there,
/// anywhere else floats.
pub fn drop_target(screen: Rect, pointer: Pos2) -> DockSide {
    let zone_x = (screen.width() * 0.1).clamp(56.0, 120.0);
    let zone_y = (screen.height() * 0.12).clamp(56.0, 120.0);
    let top = screen.top() + MARGIN + BAR_HEIGHT;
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

// ---- Interaction: grips, edges, dividers, peek tabs and the drop preview. ----

/// What happened on a panel's chrome this frame.
#[derive(Debug, Clone, Copy, Default)]
pub struct ChromeEvents {
    pub drag_started: Option<Pos2>,
    pub dragging: Option<Pos2>,
    pub drag_stopped: Option<Pos2>,
    pub double_clicked: bool,
    /// A dock side chosen from the grip's menu; `None` inside means "hide".
    pub menu: Option<Option<DockSide>>,
    /// Edges dragged to resize, and by how much this frame.
    pub resize: Option<(Edges, Vec2)>,
    /// Discrete `(width_steps, height_steps)` requested from the grip context menu.
    pub resize_step: Option<(i8, i8)>,
    /// Whether "reset size" was clicked in the grip context menu.
    pub reset_size: bool,
    /// Discrete split ratio step requested from the grip context menu.
    pub split_step: Option<i8>,
    /// Whether "reset split" was clicked in the grip context menu.
    pub reset_split: bool,
}

/// The top drag-grip rectangle for a panel card: 24 px tall (`rect.top() + 1..25`), sitting
/// cleanly inside the 26 px top inner margin above the panel's tab bar.
pub fn chrome_grip_rect(rect: Rect) -> Rect {
    let inset = MIN_TARGET_SIZE.min(rect.width() * 0.25);
    Rect::from_min_max(
        Pos2::new(rect.left() + inset, rect.top() + 1.0),
        Pos2::new(rect.right() - inset, rect.top() + 1.0 + MIN_TARGET_SIZE),
    )
}

/// Resize handles for a panel card: 24×24 corner squares for floating cards and 24 px edge strips
/// centered on each active panel border (12 px inside the panel margin, 12 px outward into the gap).
pub fn chrome_resize_zones(rect: Rect, side: DockSide) -> Vec<(Rect, Edges, egui::CursorIcon)> {
    use egui::CursorIcon;
    let edges = Edges::for_side(side);
    let half = CHROME_EDGE_HALF;
    let c = MIN_TARGET_SIZE;
    let mut zones: Vec<(Rect, Edges, CursorIcon)> = Vec::new();
    if side == DockSide::Float {
        let corner = |x: f32, y: f32| Rect::from_center_size(Pos2::new(x, y), Vec2::splat(c));
        zones.push((
            corner(rect.right() - c * 0.5, rect.bottom() - c * 0.5),
            Edges {
                right: true,
                bottom: true,
                ..Edges::default()
            },
            CursorIcon::ResizeNwSe,
        ));
        zones.push((
            corner(rect.left() + c * 0.5, rect.bottom() - c * 0.5),
            Edges {
                left: true,
                bottom: true,
                ..Edges::default()
            },
            CursorIcon::ResizeNeSw,
        ));
        zones.push((
            corner(rect.right() - c * 0.5, rect.top() + c * 0.5),
            Edges {
                right: true,
                top: true,
                ..Edges::default()
            },
            CursorIcon::ResizeNeSw,
        ));
        zones.push((
            corner(rect.left() + c * 0.5, rect.top() + c * 0.5),
            Edges {
                left: true,
                top: true,
                ..Edges::default()
            },
            CursorIcon::ResizeNwSe,
        ));
    }
    if edges.right {
        zones.push((
            Rect::from_min_max(
                Pos2::new(rect.right() - half, rect.top() + c),
                Pos2::new(rect.right() + half, rect.bottom() - c),
            ),
            Edges {
                right: true,
                ..Edges::default()
            },
            CursorIcon::ResizeHorizontal,
        ));
    }
    if edges.left {
        zones.push((
            Rect::from_min_max(
                Pos2::new(rect.left() - half, rect.top() + c),
                Pos2::new(rect.left() + half, rect.bottom() - c),
            ),
            Edges {
                left: true,
                ..Edges::default()
            },
            CursorIcon::ResizeHorizontal,
        ));
    }
    if edges.bottom {
        zones.push((
            Rect::from_min_max(
                Pos2::new(rect.left() + c, rect.bottom() - half),
                Pos2::new(rect.right() - c, rect.bottom() + half),
            ),
            Edges {
                bottom: true,
                ..Edges::default()
            },
            CursorIcon::ResizeVertical,
        ));
    }
    if edges.top {
        zones.push((
            Rect::from_min_max(
                Pos2::new(rect.left() + c, rect.top() - half),
                Pos2::new(rect.right() - c, rect.top() + half),
            ),
            Edges {
                top: true,
                ..Edges::default()
            },
            CursorIcon::ResizeVertical,
        ));
    }
    zones
}

/// The 24 px thick hit rectangle for the divider between two panels sharing an edge, centered on
/// `GAP`.
pub fn divider_hit_rect(side: DockSide, rect: Rect) -> Rect {
    let vertical_stack = side.is_vertical_edge();
    if vertical_stack {
        let pad = ((MIN_TARGET_SIZE - rect.height()) * 0.5).max(0.0);
        rect.expand2(Vec2::new(0.0, pad))
    } else {
        let pad = ((MIN_TARGET_SIZE - rect.width()) * 0.5).max(0.0);
        rect.expand2(Vec2::new(pad, 0.0))
    }
}

/// The grip at the top of a panel (drag to move, double-click to float or dock, right-click
/// for a menu) and the resize edges. Call inside the panel's card.
pub fn chrome(
    ui: &mut egui::Ui,
    id: PanelId,
    rect: Rect,
    side: DockSide,
    shares_edge: bool,
    zh: bool,
) -> ChromeEvents {
    use crate::ui::glass;
    use crate::ui::theme::{accent, wash};
    use egui::{CursorIcon, Role, Sense, Stroke};
    let mut ev = ChromeEvents::default();
    let base = egui::Id::unique(("panel_chrome", id.index()));

    // Grip: the 24 px strip above the tabs.
    let grip = chrome_grip_rect(rect);
    let grip_label = if zh {
        format!("{}面板拖动把手", id.label(true))
    } else {
        format!("{} panel drag grip", id.label(false))
    };
    let resp = ui
        .interact(grip, base.with("grip"), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::Grab)
        .on_hover_text(if zh {
            "拖动停靠到任意边缘 · 双击浮动/停靠 · 右键更多 · 快速甩向边缘可收起"
        } else {
            "Drag to dock to any edge · double-click to float/dock · right-click for more · flick to an edge to hide"
        });
    glass::a11y_label(&resp, Role::Button, grip_label);
    let active = resp.hovered() || resp.dragged() || resp.has_focus();
    let bar = Rect::from_center_size(
        Pos2::new(rect.center().x, grip.center().y),
        Vec2::new(if active { 46.0 } else { 34.0 }, 4.0),
    );
    ui.painter()
        .rect_filled(bar, 2.0, if active { accent() } else { wash(70) });
    glass::paint_focus_ring_rect(ui.painter(), &resp, grip, 6.0);
    if resp.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    }
    let pointer = ui.ctx().pointer_interact_pos();
    if resp.drag_started() {
        ev.drag_started = pointer;
    }
    if resp.dragged() {
        ev.dragging = pointer;
    }
    if resp.drag_stopped() {
        ev.drag_stopped = pointer.or(ui.ctx().input(|i| i.pointer.latest_pos()));
    }
    if resp.double_clicked() {
        ev.double_clicked = true;
    }
    resp.context_menu(|ui| {
        for s in [
            DockSide::Left,
            DockSide::Right,
            DockSide::Top,
            DockSide::Bottom,
            DockSide::Float,
        ] {
            if ui
                .add_enabled(s != side, egui::Button::new(s.label(zh)))
                .clicked()
            {
                ev.menu = Some(Some(s));
                ui.close();
            }
        }
        ui.separator();
        match side {
            DockSide::Left | DockSide::Right => {
                ui.horizontal(|ui| {
                    ui.label(if zh { "宽度" } else { "Width" });
                    if ui
                        .button("−")
                        .on_hover_text(if zh {
                            "变窄 (Alt+←)"
                        } else {
                            "Narrower (Alt+Left)"
                        })
                        .clicked()
                    {
                        ev.resize_step = Some((-1, 0));
                    }
                    if ui
                        .button("+")
                        .on_hover_text(if zh {
                            "加宽 (Alt+→)"
                        } else {
                            "Wider (Alt+Right)"
                        })
                        .clicked()
                    {
                        ev.resize_step = Some((1, 0));
                    }
                    if ui
                        .button(if zh { "重置" } else { "Reset" })
                        .on_hover_text(if zh {
                            "重置面板宽度"
                        } else {
                            "Reset panel width"
                        })
                        .clicked()
                    {
                        ev.reset_size = true;
                    }
                });
            }
            DockSide::Top | DockSide::Bottom => {
                ui.horizontal(|ui| {
                    ui.label(if zh { "高度" } else { "Height" });
                    if ui
                        .button("−")
                        .on_hover_text(if zh {
                            "变矮 (Alt+↓)"
                        } else {
                            "Shorter (Alt+Down)"
                        })
                        .clicked()
                    {
                        ev.resize_step = Some((0, -1));
                    }
                    if ui
                        .button("+")
                        .on_hover_text(if zh {
                            "加高 (Alt+↑)"
                        } else {
                            "Taller (Alt+Up)"
                        })
                        .clicked()
                    {
                        ev.resize_step = Some((0, 1));
                    }
                    if ui
                        .button(if zh { "重置" } else { "Reset" })
                        .on_hover_text(if zh {
                            "重置面板高度"
                        } else {
                            "Reset panel height"
                        })
                        .clicked()
                    {
                        ev.reset_size = true;
                    }
                });
            }
            DockSide::Float => {
                ui.horizontal(|ui| {
                    ui.label(if zh { "宽" } else { "W" });
                    if ui
                        .button("−")
                        .on_hover_text(if zh {
                            "变窄 (Alt+←)"
                        } else {
                            "Narrower (Alt+Left)"
                        })
                        .clicked()
                    {
                        ev.resize_step = Some((-1, 0));
                    }
                    if ui
                        .button("+")
                        .on_hover_text(if zh {
                            "加宽 (Alt+→)"
                        } else {
                            "Wider (Alt+Right)"
                        })
                        .clicked()
                    {
                        ev.resize_step = Some((1, 0));
                    }
                    ui.label(if zh { "高" } else { "H" });
                    if ui
                        .button("−")
                        .on_hover_text(if zh {
                            "变矮 (Alt+↓)"
                        } else {
                            "Shorter (Alt+Down)"
                        })
                        .clicked()
                    {
                        ev.resize_step = Some((0, -1));
                    }
                    if ui
                        .button("+")
                        .on_hover_text(if zh {
                            "加高 (Alt+↑)"
                        } else {
                            "Taller (Alt+Up)"
                        })
                        .clicked()
                    {
                        ev.resize_step = Some((0, 1));
                    }
                    if ui
                        .button(if zh { "重置" } else { "Reset" })
                        .on_hover_text(if zh {
                            "重置浮动尺寸"
                        } else {
                            "Reset floating size"
                        })
                        .clicked()
                    {
                        ev.reset_size = true;
                    }
                });
            }
        }
        if shares_edge {
            ui.horizontal(|ui| {
                ui.label(if zh { "分割" } else { "Split" });
                if ui
                    .button("−")
                    .on_hover_text(if zh {
                        "减小工作台占比 (Alt+,)"
                    } else {
                        "Decrease workbench share (Alt+,)"
                    })
                    .clicked()
                {
                    ev.split_step = Some(-1);
                }
                if ui
                    .button("+")
                    .on_hover_text(if zh {
                        "增大工作台占比 (Alt+.)"
                    } else {
                        "Increase workbench share (Alt+.)"
                    })
                    .clicked()
                {
                    ev.split_step = Some(1);
                }
                if ui
                    .button(if zh { "重置" } else { "Reset" })
                    .on_hover_text(if zh {
                        "重置分割比例为 50%"
                    } else {
                        "Reset split ratio to 50%"
                    })
                    .clicked()
                {
                    ev.reset_split = true;
                }
            });
        }
        ui.separator();
        if ui
            .button(if zh { "隐藏面板" } else { "Hide panel" })
            .clicked()
        {
            ev.menu = Some(None);
            ui.close();
        }
    });

    // Resize edges: 24×24 corners and 24 px edge strips centered on the border. Each zone gets its
    // own tightly-bounded Area so the 12 px outward half is interactive beyond the card's Area rect
    // without expanding the card's own hit-test box into the free viewport.
    let zones = chrome_resize_zones(rect, side);
    let layer_order = ui.layer_id().order;
    for (k, (zone, e, cursor)) in zones.into_iter().enumerate() {
        let mut hovered_or_dragged = false;
        let mut drag_delta = Vec2::ZERO;
        egui::Area::new(base.with(("edge_area", k)))
            .order(layer_order)
            .fixed_pos(zone.min)
            .constrain(false)
            .show(ui.ctx(), |edge_ui| {
                let r = edge_ui
                    .allocate_rect(zone, Sense::drag())
                    .on_hover_cursor(cursor);
                glass::a11y_label(&r, Role::Splitter, resize_edge_label(id, e, zh));
                hovered_or_dragged = r.hovered() || r.dragged() || r.has_focus();
                let edge_painter = edge_ui.painter_at(zone.expand(4.0));
                glass::paint_focus_ring_rect(&edge_painter, &r, zone, 3.0);
                if r.dragged() {
                    edge_ui.ctx().set_cursor_icon(cursor);
                    drag_delta = r.drag_delta();
                }
            });
        if hovered_or_dragged {
            let p = ui.painter();
            let line = |a: Pos2, b: Pos2| {
                p.line_segment([a, b], Stroke::new(2.0, accent().gamma_multiply(0.7)))
            };
            if e.right && !e.top && !e.bottom {
                line(
                    Pos2::new(rect.right() - 2.0, rect.center().y - 22.0),
                    Pos2::new(rect.right() - 2.0, rect.center().y + 22.0),
                );
            } else if e.left && !e.top && !e.bottom {
                line(
                    Pos2::new(rect.left() + 2.0, rect.center().y - 22.0),
                    Pos2::new(rect.left() + 2.0, rect.center().y + 22.0),
                );
            } else if e.bottom && !e.left && !e.right {
                line(
                    Pos2::new(rect.center().x - 22.0, rect.bottom() - 2.0),
                    Pos2::new(rect.center().x + 22.0, rect.bottom() - 2.0),
                );
            } else if e.top && !e.left && !e.right {
                line(
                    Pos2::new(rect.center().x - 22.0, rect.top() + 2.0),
                    Pos2::new(rect.center().x + 22.0, rect.top() + 2.0),
                );
            }
        }
        if drag_delta != Vec2::ZERO {
            ev.resize = Some((e, drag_delta));
        }
    }
    ev
}

fn resize_edge_label(id: PanelId, e: Edges, zh: bool) -> String {
    let panel = id.label(zh);
    let edge = match (e.left, e.right, e.top, e.bottom, zh) {
        (false, true, false, true, true) => "右下角",
        (false, true, false, true, false) => "bottom-right corner",
        (true, false, false, true, true) => "左下角",
        (true, false, false, true, false) => "bottom-left corner",
        (false, true, true, false, true) => "右上角",
        (false, true, true, false, false) => "top-right corner",
        (true, false, true, false, true) => "左上角",
        (true, false, true, false, false) => "top-left corner",
        (false, true, false, false, true) => "右边缘",
        (false, true, false, false, false) => "right edge",
        (true, false, false, false, true) => "左边缘",
        (true, false, false, false, false) => "left edge",
        (false, false, false, true, true) => "下边缘",
        (false, false, false, true, false) => "bottom edge",
        (false, false, true, false, true) => "上边缘",
        (false, false, true, false, false) => "top edge",
        (_, _, _, _, true) => "边缘",
        (_, _, _, _, false) => "edge",
    };
    if zh {
        format!("调整{panel}面板{edge}大小")
    } else {
        format!("Resize {panel} panel {edge}")
    }
}

/// The divider between two panels sharing an edge. Returns the drag along the edge.
pub fn divider(ctx: &egui::Context, side: DockSide, rect: Rect, zh: bool) -> Option<f32> {
    use crate::ui::glass;
    use crate::ui::theme::{accent, wash};
    let vertical_stack = side.is_vertical_edge();
    let hit = divider_hit_rect(side, rect);
    let label = if zh {
        "调整面板分隔条大小"
    } else {
        "Resize panel split divider"
    };
    let mut out = None;
    egui::Area::new(egui::Id::unique("panel_divider"))
        .order(egui::Order::Middle)
        .fixed_pos(hit.min)
        .constrain(false)
        .show(ctx, |ui| {
            let r = ui
                .allocate_rect(hit, egui::Sense::drag())
                .on_hover_cursor(if vertical_stack {
                    egui::CursorIcon::ResizeRow
                } else {
                    egui::CursorIcon::ResizeColumn
                });
            glass::a11y_label(&r, egui::Role::Splitter, label);
            let active = r.hovered() || r.dragged() || r.has_focus();
            let c = hit.center();
            let bar = if vertical_stack {
                Rect::from_center_size(c, Vec2::new(if active { 52.0 } else { 36.0 }, 4.0))
            } else {
                Rect::from_center_size(c, Vec2::new(4.0, if active { 52.0 } else { 36.0 }))
            };
            ui.painter()
                .rect_filled(bar, 2.0, if active { accent() } else { wash(60) });
            glass::paint_focus_ring_rect(ui.painter(), &r, bar.expand(2.0), 4.0);
            if r.dragged() {
                let d = r.drag_delta();
                out = Some(if vertical_stack { d.y } else { d.x });
            }
        });
    out
}

/// A peek tab for a hidden panel. Returns `true` when it is clicked or pulled inward.
pub fn peek_tab(ctx: &egui::Context, id: PanelId, rect: Rect, side: DockSide, zh: bool) -> bool {
    use crate::ui::glass::{self, GlassKind, SPRING_SLIDE};
    use crate::ui::theme::{accent, text_secondary};
    let key = egui::Id::unique(("peek_tab", id.index()));
    let hovered_before = ctx.data(|d| d.get_temp::<bool>(key.with("hot")).unwrap_or(false));
    let grow = glass::spring(
        ctx,
        key.with("grow"),
        if hovered_before { 1.0 } else { 0.0 },
        SPRING_SLIDE,
    )
    .clamp(0.0, 1.5);
    let inward = -side.outward();
    let extra = 10.0 * grow;
    // Grow inward from the edge.
    let r = match side {
        DockSide::Left => Rect::from_min_max(rect.min, rect.max + Vec2::new(extra, 0.0)),
        DockSide::Right => Rect::from_min_max(rect.min - Vec2::new(extra, 0.0), rect.max),
        DockSide::Top => Rect::from_min_max(rect.min, rect.max + Vec2::new(0.0, extra)),
        _ => Rect::from_min_max(rect.min - Vec2::new(0.0, extra), rect.max),
    };
    glass::push(
        ctx,
        r,
        r.width().min(r.height()) * 0.5,
        GlassKind::Dock,
        1.0,
    );
    let mut open = false;
    egui::Area::new(key)
        .order(egui::Order::Middle)
        .fixed_pos(r.min)
        .constrain(false)
        .show(ctx, |ui| {
            let label = match (id, zh) {
                (PanelId::Workbench, true) => "展开工作台（点击或向内拉）",
                (PanelId::Workbench, false) => "Show the workbench (click or pull)",
                (PanelId::Inspector, true) => "展开检视器（点击或向内拉）",
                (PanelId::Inspector, false) => "Show the inspector (click or pull)",
            };
            let resp = ui
                .allocate_rect(r, egui::Sense::click_and_drag())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(label);
            glass::a11y_label(&resp, egui::Role::Button, label);
            let hot = resp.hovered() || resp.dragged() || resp.has_focus();
            ui.ctx().data_mut(|d| d.insert_temp(key.with("hot"), hot));
            if resp.clicked() {
                open = true;
            }
            if resp.dragged() {
                let pulled: f32 = ui
                    .ctx()
                    .data(|d| d.get_temp(key.with("pull")).unwrap_or(0.0));
                let pulled = pulled + resp.drag_delta().dot(inward);
                ui.ctx()
                    .data_mut(|d| d.insert_temp(key.with("pull"), pulled));
                if pulled > 22.0 {
                    open = true;
                }
            } else {
                ui.ctx()
                    .data_mut(|d| d.insert_temp(key.with("pull"), 0.0_f32));
            }
            // A chevron pointing into the window.
            let c = r.center();
            let n = Vec2::new(-inward.y, inward.x);
            let col = if resp.hovered() || resp.has_focus() {
                accent()
            } else {
                text_secondary()
            };
            ui.painter().add(egui::Shape::line(
                vec![
                    c - inward * 2.0 + n * 4.0,
                    c + inward * 2.0,
                    c - inward * 2.0 - n * 4.0,
                ],
                egui::Stroke::new(1.6, col),
            ));
            glass::paint_focus_ring_rect(
                ui.painter(),
                &resp,
                r.shrink(1.0),
                (r.width().min(r.height()) * 0.5 - 1.0).max(2.0),
            );
        });
    if open {
        ctx.data_mut(|d| d.insert_temp(key.with("hot"), false));
    }
    open
}

/// While a panel is dragged: where it would land, and magnets on the window's edges.
pub fn paint_drop_preview(
    ctx: &egui::Context,
    screen: Rect,
    area: Rect,
    target: DockSide,
    preview: Option<Rect>,
) {
    use crate::ui::theme::{accent, wash};
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("dock_preview"),
    ));
    let a = accent();
    if let Some(r) = preview {
        painter.rect_filled(
            r,
            22.0,
            egui::Color32::from_rgba_unmultiplied(a.r(), a.g(), a.b(), 40),
        );
        painter.rect_stroke(
            r,
            22.0,
            egui::Stroke::new(1.5, a.gamma_multiply(0.85)),
            egui::StrokeKind::Inside,
        );
    }
    let magnets = [
        (
            DockSide::Left,
            Rect::from_center_size(
                Pos2::new(screen.left() + 8.0, area.center().y),
                Vec2::new(5.0, 64.0),
            ),
        ),
        (
            DockSide::Right,
            Rect::from_center_size(
                Pos2::new(screen.right() - 8.0, area.center().y),
                Vec2::new(5.0, 64.0),
            ),
        ),
        (
            DockSide::Top,
            Rect::from_center_size(
                Pos2::new(area.center().x, area.top() + 4.0),
                Vec2::new(64.0, 5.0),
            ),
        ),
        (
            DockSide::Bottom,
            Rect::from_center_size(
                Pos2::new(area.center().x, screen.bottom() - 8.0),
                Vec2::new(64.0, 5.0),
            ),
        ),
    ];
    for (side, r) in magnets {
        let on = side == target;
        painter.rect_filled(
            r.expand(if on { 2.0 } else { 0.0 }),
            3.0,
            if on { a } else { wash(90) },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> Rect {
        Rect::from_min_size(Pos2::ZERO, Vec2::new(1480.0, 920.0))
    }

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn classic_layout_leaves_free_space_between_open_cards() {
        let p = PanelPrefs::default();
        let l = DockLayout::compute(screen(), &p, [1.0, 1.0], None);
        let (wb, ins) = (
            l.frame(PanelId::Workbench).rect,
            l.frame(PanelId::Inspector).rect,
        );
        assert!(approx(wb.left(), MARGIN));
        assert!(approx(ins.right(), 1480.0 - MARGIN));
        assert!(approx(l.free.left(), wb.right() + GAP));
        assert!(approx(l.free.right(), ins.left() - GAP));
        assert!(l.free.top() > BAR_HEIGHT);
        assert!(l.divider.is_none());
        let (c, s) = l.free_region_normalized();
        assert!(c[0] > 0.0 && c[0] < 1.0 && s[0] < 1.0);
    }

    #[test]
    fn hidden_panels_slide_off_screen_and_free_the_scene() {
        let mut p = PanelPrefs::default();
        p.apply_preset(LayoutPreset::Focus);
        let l = DockLayout::compute(screen(), &p, [0.0, 0.0], None);
        assert!(l.frame(PanelId::Workbench).rect.right() < 0.0);
        assert!(l.frame(PanelId::Inspector).rect.left() > 1480.0);
        assert!(approx(l.free.left(), MARGIN));
        assert!(approx(l.free.right(), 1480.0 - MARGIN));
        // And each hidden edge panel gets a peek tab on its own edge.
        let tabs = l.peek_tabs(&p);
        assert_eq!(tabs.len(), 2);
        assert!(tabs.iter().any(|(id, r, side)| *id == PanelId::Workbench
            && *side == DockSide::Left
            && r.left() < 10.0));
        assert!(tabs
            .iter()
            .any(|(_, r, side)| *side == DockSide::Right && r.right() > 1470.0));
    }

    #[test]
    fn narrow_windows_squeeze_the_panels_but_keep_a_scene() {
        let narrow = Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0));
        let mut p = PanelPrefs::default();
        p.workbench.width = 500.0;
        p.inspector.width = 500.0;
        let l = DockLayout::compute(narrow, &p, [1.0, 1.0], None);
        assert!(l.free.width() >= 279.0, "free {}", l.free.width());
        assert!(l.frame(PanelId::Workbench).rect.width() < 500.0);
    }

    #[test]
    fn bottom_drawer_runs_between_the_columns_and_lifts_the_scene() {
        let mut p = PanelPrefs::default();
        p.apply_preset(LayoutPreset::BottomDrawer);
        let l = DockLayout::compute(screen(), &p, [1.0, 1.0], None);
        let wb = l.frame(PanelId::Workbench).rect;
        let ins = l.frame(PanelId::Inspector).rect;
        assert_eq!(l.frame(PanelId::Inspector).side, DockSide::Bottom);
        assert!(approx(ins.bottom(), 920.0 - MARGIN));
        assert!(
            approx(ins.left(), wb.right() + GAP),
            "drawer starts after the column"
        );
        assert!(approx(ins.right(), 1480.0 - MARGIN));
        assert!(approx(l.free.bottom(), ins.top() - GAP));
        assert!(
            approx(wb.bottom(), 920.0 - MARGIN),
            "the column keeps the full height"
        );
    }

    #[test]
    fn panels_sharing_an_edge_split_it_with_a_divider() {
        let mut p = PanelPrefs::default();
        p.apply_preset(LayoutPreset::StackedRight);
        p.split = 0.3;
        let l = DockLayout::compute(screen(), &p, [1.0, 1.0], None);
        let wb = l.frame(PanelId::Workbench).rect;
        let ins = l.frame(PanelId::Inspector).rect;
        assert!(approx(wb.left(), ins.left()) && approx(wb.width(), ins.width()));
        assert!(approx(ins.top(), wb.bottom() + GAP));
        let total = wb.height() + ins.height();
        assert!((wb.height() / total - 0.3).abs() < 1e-3);
        let (side, div) = l.divider.expect("a divider");
        assert_eq!(side, DockSide::Right);
        assert!(approx(div.top(), wb.bottom()) && approx(div.bottom(), ins.top()));
        assert!(
            approx(l.free.left(), MARGIN),
            "the scene keeps the left edge"
        );
        // Hiding one gives the other the whole column.
        let l = DockLayout::compute(screen(), &p, [1.0, 0.0], None);
        let wb = l.frame(PanelId::Workbench).rect;
        assert!(approx(wb.height(), l.area.height()));
        assert!(l.divider.is_none());
    }

    #[test]
    fn a_dragged_panel_floats_and_covers_nothing() {
        let p = PanelPrefs::default();
        let ghost = Rect::from_min_size(Pos2::new(600.0, 300.0), Vec2::new(360.0, 500.0));
        let l = DockLayout::compute(screen(), &p, [1.0, 1.0], Some((PanelId::Workbench, ghost)));
        assert_eq!(l.frame(PanelId::Workbench).rect, ghost);
        assert!(approx(l.free.left(), MARGIN));
    }

    #[test]
    fn floating_panels_stay_on_the_window() {
        let mut p = PanelPrefs::default();
        p.apply_preset(LayoutPreset::Floating);
        p.workbench.float_pos = [5000.0, -300.0];
        let l = DockLayout::compute(screen(), &p, [1.0, 1.0], None);
        for id in PanelId::ALL {
            let r = l.frame(id).rect;
            assert!(screen().contains_rect(r), "{id:?} {r:?}");
            assert!(r.top() >= MARGIN + BAR_HEIGHT);
        }
        // The inspector's default float sits in the right half.
        assert!(l.frame(PanelId::Inspector).rect.center().x > 740.0);
        assert!(approx(l.free.width(), l.area.width()));
    }

    #[test]
    fn drop_zones_and_flicks() {
        let s = screen();
        assert_eq!(drop_target(s, Pos2::new(20.0, 400.0)), DockSide::Left);
        assert_eq!(drop_target(s, Pos2::new(1460.0, 400.0)), DockSide::Right);
        assert_eq!(drop_target(s, Pos2::new(700.0, 900.0)), DockSide::Bottom);
        assert_eq!(drop_target(s, Pos2::new(700.0, 90.0)), DockSide::Top);
        assert_eq!(drop_target(s, Pos2::new(700.0, 450.0)), DockSide::Float);
        assert_eq!(
            flick_edge(Vec2::new(-2400.0, 100.0), Vec2::new(-120.0, 0.0)),
            Some(DockSide::Left)
        );
        assert_eq!(
            flick_edge(Vec2::new(0.0, 2000.0), Vec2::new(0.0, 80.0)),
            Some(DockSide::Bottom)
        );
        assert_eq!(
            flick_edge(Vec2::new(-300.0, 0.0), Vec2::new(-120.0, 0.0)),
            None,
            "too slow"
        );
        assert_eq!(
            flick_edge(Vec2::new(-2400.0, 0.0), Vec2::new(60.0, 0.0)),
            None,
            "moved the other way"
        );
    }

    #[test]
    fn joining_an_edge_shares_its_thickness_and_resizing_respects_minimums() {
        let mut p = PanelPrefs::default();
        p.inspector.width = 420.0;
        p.dock(PanelId::Workbench, DockSide::Right, None);
        assert_eq!(p.workbench.width, 420.0);
        assert_eq!(p.workbench.last_edge, DockSide::Right);
        let ghost = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(100.0, 90.0));
        p.dock(PanelId::Workbench, DockSide::Float, Some(ghost));
        assert_eq!(p.workbench.float_size, [MIN_FLOAT.x, MIN_FLOAT.y]);
        assert_eq!(p.workbench.last_edge, DockSide::Right);

        let r = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 400.0));
        let small = resize_rect(
            r,
            Edges::for_side(DockSide::Float),
            Vec2::new(-900.0, -900.0),
        );
        assert!(small.width() >= 249.0 && small.height() >= MIN_HEIGHT);
        let wider = resize_rect(r, Edges::for_side(DockSide::Left), Vec2::new(50.0, 0.0));
        assert_eq!(wider.width(), 450.0);
        assert_eq!(wider.height(), 400.0);

        let garbage = PanelPrefs {
            split: f32::NAN,
            workbench: PanelPlacement {
                width: -3.0,
                last_edge: DockSide::Float,
                ..Default::default()
            },
            ..Default::default()
        }
        .sanitized();
        assert_eq!(garbage.split, 0.5);
        assert_eq!(garbage.workbench.width, MIN_WIDTH);
        assert_eq!(garbage.workbench.last_edge, DockSide::Left);
    }

    #[test]
    fn resize_step_clamps_docked_floating_and_shared_edge_panels() {
        let mut p = PanelPrefs::default();
        let initial_w = p.workbench.width;
        p.resize_step(PanelId::Workbench, 1, 0);
        assert!(approx(p.workbench.width, initial_w + SIZE_STEP));
        // Clamp to MAX_WIDTH and MIN_WIDTH.
        p.resize_step(PanelId::Workbench, 50, 0);
        assert!(approx(p.workbench.width, MAX_WIDTH));
        p.resize_step(PanelId::Workbench, -50, 0);
        assert!(approx(p.workbench.width, MIN_WIDTH));
        p.reset_panel_size(PanelId::Workbench);
        assert!(approx(p.workbench.width, initial_w));

        // Top/bottom docked panel resizes height and clamps to MIN_HEIGHT..=MAX_HEIGHT.
        p.apply_preset(LayoutPreset::BottomDrawer);
        p.resize_step(PanelId::Inspector, 0, 50);
        assert!(approx(p.inspector.height, MAX_HEIGHT));
        p.resize_step(PanelId::Inspector, 0, -50);
        assert!(approx(p.inspector.height, MIN_HEIGHT));

        // Shared-edge panels stay synchronized on resize_step.
        p.apply_preset(LayoutPreset::StackedRight);
        p.resize_step(PanelId::Workbench, 2, 0);
        assert!(approx(p.workbench.width, p.inspector.width));

        // Floating panel clamps to MIN_FLOAT..=(MAX_WIDTH, MAX_HEIGHT).
        p.apply_preset(LayoutPreset::Floating);
        p.resize_step(PanelId::Workbench, -50, -50);
        assert!(approx(p.workbench.float_size[0], MIN_FLOAT.x));
        assert!(approx(p.workbench.float_size[1], MIN_FLOAT.y));
        p.resize_step(PanelId::Workbench, 50, 50);
        assert!(approx(p.workbench.float_size[0], MAX_WIDTH));
        assert!(approx(p.workbench.float_size[1], MAX_HEIGHT));
        p.reset_panel_size(PanelId::Workbench);
        assert_eq!(
            p.workbench.float_size,
            PanelPrefs::default().workbench.float_size
        );
    }

    #[test]
    fn adjust_split_respects_shared_edge_and_clamps_bounds() {
        let mut p = PanelPrefs::default();
        // Classic layout: workbench left, inspector right — not sharing an edge.
        assert!(!p.shares_edge());
        assert!(!p.adjust_split(1));
        assert!(approx(p.split, 0.5));

        p.apply_preset(LayoutPreset::StackedRight);
        assert!(p.shares_edge());
        let before = p.split;
        assert!(p.adjust_split(1));
        assert!(approx(p.split, before + SPLIT_STEP));

        // Clamp to 0.2..=0.8.
        assert!(p.adjust_split(50));
        assert!(approx(p.split, 0.8));
        assert!(p.adjust_split(-50));
        assert!(approx(p.split, 0.2));

        p.reset_split();
        assert!(approx(p.split, 0.5));
    }

    #[test]
    fn chrome_divider_and_peek_tab_emit_localized_accesskit_metadata() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let panel_rect = Rect::from_min_size(Pos2::new(12.0, 68.0), Vec2::new(340.0, 500.0));
        let div_rect = Rect::from_min_size(Pos2::new(12.0, 320.0), Vec2::new(340.0, 6.0));
        let peek_rect = Rect::from_min_size(Pos2::new(0.0, 200.0), Vec2::new(24.0, 64.0));

        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let input = || egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };

        for zh in [false, true] {
            let mut warmup = ctx.run_ui(input(), |ui| {
                let _ = chrome(
                    ui,
                    PanelId::Workbench,
                    panel_rect,
                    DockSide::Left,
                    false,
                    zh,
                );
                let _ = divider(ui.ctx(), DockSide::Left, div_rect, zh);
                let _ = peek_tab(ui.ctx(), PanelId::Workbench, peek_rect, DockSide::Left, zh);
            });
            warmup.textures_delta.clear();
            let mut out = ctx.run_ui(input(), |ui| {
                let _ = chrome(
                    ui,
                    PanelId::Workbench,
                    panel_rect,
                    DockSide::Left,
                    false,
                    zh,
                );
                let _ = divider(ui.ctx(), DockSide::Left, div_rect, zh);
                let _ = peek_tab(ui.ctx(), PanelId::Workbench, peek_rect, DockSide::Left, zh);
            });
            out.textures_delta.clear();
            let update = out
                .platform_output
                .accesskit_update
                .expect("accesskit update");

            let grip_expected = if zh {
                "工作台面板拖动把手"
            } else {
                "Workbench panel drag grip"
            };
            assert!(
                update.nodes.iter().any(
                    |(_, n)| n.role() == egui::Role::Button && n.label() == Some(grip_expected)
                ),
                "missing grip node `{grip_expected}`"
            );

            let edge_expected = if zh {
                "调整工作台面板右边缘大小"
            } else {
                "Resize Workbench panel right edge"
            };
            assert!(
                update.nodes.iter().any(|(_, n)| {
                    n.role() == egui::Role::Splitter && n.label() == Some(edge_expected)
                }),
                "missing resize edge node `{edge_expected}`"
            );

            let div_expected = if zh {
                "调整面板分隔条大小"
            } else {
                "Resize panel split divider"
            };
            assert!(
                update.nodes.iter().any(|(_, n)| {
                    n.role() == egui::Role::Splitter && n.label() == Some(div_expected)
                }),
                "missing divider node `{div_expected}`"
            );

            let peek_expected = if zh {
                "展开工作台（点击或向内拉）"
            } else {
                "Show the workbench (click or pull)"
            };
            assert!(
                update.nodes.iter().any(|(_, n)| {
                    n.role() == egui::Role::Button && n.label() == Some(peek_expected)
                }),
                "missing peek_tab node `{peek_expected}`"
            );
        }
    }

    #[test]
    fn peek_tabs_meet_24px_minimum_at_rest_on_all_edges() {
        for side in DockSide::EDGES {
            let mut p = PanelPrefs::default();
            p.workbench.side = side;
            p.workbench.open = false;
            p.inspector.open = false;
            let l = DockLayout::compute(screen(), &p, [0.0, 0.0], None);
            let tabs = l.peek_tabs(&p);
            let (_, r, _) = tabs
                .into_iter()
                .find(|(id, _, _)| *id == PanelId::Workbench)
                .expect("hidden docked panel should have a peek tab");
            assert!(
                r.width() >= MIN_TARGET_SIZE && r.height() >= MIN_TARGET_SIZE,
                "peek tab on {side:?} too small: {r:?}"
            );
        }
    }

    #[test]
    fn chrome_grip_and_resize_zones_meet_24px_minimum_without_tab_bar_overlap() {
        let p = PanelPrefs::default();
        let layout = DockLayout::compute(screen(), &p, [1.0, 1.0], None);
        let free_center = layout.free.center();

        for side in [
            DockSide::Left,
            DockSide::Right,
            DockSide::Top,
            DockSide::Bottom,
            DockSide::Float,
        ] {
            let rect = Rect::from_min_size(Pos2::new(12.0, 66.0), Vec2::new(340.0, 600.0));
            let tab_bar_top = rect.top() + 26.0;
            let tab_bar = Rect::from_min_max(
                Pos2::new(rect.left() + 14.0, tab_bar_top),
                Pos2::new(rect.right() - 14.0, tab_bar_top + 30.0),
            );

            let grip = chrome_grip_rect(rect);
            assert!(
                grip.width() >= MIN_TARGET_SIZE && grip.height() >= MIN_TARGET_SIZE,
                "grip too small: {grip:?}"
            );
            assert!(
                grip.bottom() <= tab_bar_top,
                "grip {grip:?} overlaps tab_bar top {tab_bar_top}"
            );
            assert!(!grip.intersects(tab_bar));

            let zones = chrome_resize_zones(rect, side);
            assert!(!zones.is_empty());
            let mut corner_count = 0;
            for (zone, edges, _) in zones {
                assert!(
                    zone.width() >= MIN_TARGET_SIZE && zone.height() >= MIN_TARGET_SIZE,
                    "resize zone on {side:?} ({edges:?}) too small: {zone:?}"
                );
                assert!(
                    !zone.intersects(tab_bar),
                    "resize zone {zone:?} on {side:?} overlaps tab bar {tab_bar:?}"
                );
                let is_corner = (edges.left || edges.right) && (edges.top || edges.bottom);
                if is_corner {
                    corner_count += 1;
                    assert!(approx(zone.width(), MIN_TARGET_SIZE));
                    assert!(approx(zone.height(), MIN_TARGET_SIZE));
                }
            }
            if side == DockSide::Float {
                assert_eq!(corner_count, 4);
            } else {
                assert_eq!(corner_count, 0);
            }
        }

        // Docked panel resize strips must never reach the center of the free viewport.
        for id in PanelId::ALL {
            let f = layout.frame(id);
            for (zone, _, _) in chrome_resize_zones(f.rect, f.side) {
                assert!(
                    !zone.contains(free_center),
                    "panel {id:?} resize zone {zone:?} steals free viewport center {free_center:?}"
                );
            }
        }
    }

    #[test]
    fn divider_hit_rect_is_24px_centered_on_gap() {
        // Vertical stack (shared right edge)
        let mut p = PanelPrefs::default();
        p.apply_preset(LayoutPreset::StackedRight);
        let l = DockLayout::compute(screen(), &p, [1.0, 1.0], None);
        let (side, div) = l.divider.expect("stacked right divider");
        let hit = divider_hit_rect(side, div);
        assert!(approx(hit.height(), MIN_TARGET_SIZE));
        assert!(approx(hit.center().y, div.center().y));
        assert!(approx(hit.width(), div.width()));

        // Horizontal stack (shared bottom edge)
        let mut p = PanelPrefs::default();
        p.workbench.side = DockSide::Bottom;
        p.inspector.side = DockSide::Bottom;
        let l = DockLayout::compute(screen(), &p, [1.0, 1.0], None);
        let (side, div) = l.divider.expect("stacked bottom divider");
        let hit = divider_hit_rect(side, div);
        assert!(approx(hit.width(), MIN_TARGET_SIZE));
        assert!(approx(hit.center().x, div.center().x));
        assert!(approx(hit.height(), div.height()));
    }

    #[test]
    fn chrome_outward_edge_strip_accepts_drag_without_stealing_free_viewport() {
        use crate::ui::glass::{self, GlassKind, GlassPrefs};

        let ctx = egui::Context::default();
        let prefs = PanelPrefs::default();
        let layout = DockLayout::compute(screen(), &prefs, [1.0, 1.0], None);
        let wb = layout.frame(PanelId::Workbench);

        let run_frame = |events: Vec<egui::Event>| -> ChromeEvents {
            let mut ev = ChromeEvents::default();
            let input = egui::RawInput {
                screen_rect: Some(screen()),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                glass::begin_frame(ui.ctx(), GlassPrefs::default());
                ev = glass::card(
                    ui.ctx(),
                    egui::Id::unique(("test_panel_card", 0usize)),
                    egui::Order::Middle,
                    wb.rect,
                    24.0,
                    GlassKind::Panel,
                    1.0,
                    egui::Margin {
                        left: 14,
                        right: 14,
                        top: 26,
                        bottom: 12,
                    },
                    |ui| chrome(ui, PanelId::Workbench, wb.rect, wb.side, false, false),
                )
                .inner;
            });
            out.textures_delta.clear();
            ev
        };

        // Prime layout/widgets in egui, then hover, press, and drag 6 px outside the right edge
        // (inside the 12 px outward resize strip).
        let _ = run_frame(vec![]);
        let start = Pos2::new(wb.rect.right() + 6.0, wb.rect.center().y);
        let moved = Pos2::new(start.x + 15.0, start.y);
        let _ = run_frame(vec![egui::Event::PointerMoved(start)]);
        let _ = run_frame(vec![egui::Event::PointerButton {
            pos: start,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }]);
        let ev = run_frame(vec![egui::Event::PointerMoved(moved)]);
        assert!(
            ev.resize.is_some_and(|(e, d)| e.right && d.x > 0.0),
            "expected outward right resize strip to capture drag, got {ev:?}"
        );
        let _ = run_frame(vec![egui::Event::PointerButton {
            pos: moved,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);

        // Drag in the center of the free viewport: panel chrome must not steal it.
        let free_start = layout.free.center();
        let free_moved = free_start + Vec2::new(30.0, 20.0);
        let _ = run_frame(vec![
            egui::Event::PointerMoved(free_start),
            egui::Event::PointerButton {
                pos: free_start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        let ev_free = run_frame(vec![egui::Event::PointerMoved(free_moved)]);
        assert!(
            ev_free.resize.is_none() && ev_free.dragging.is_none(),
            "panel chrome must not steal central viewport drag, got {ev_free:?}"
        );
    }
}
