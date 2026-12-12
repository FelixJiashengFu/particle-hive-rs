//! Equal-axis projections. Periodic links crossing a boundary are omitted, not
//! drawn through the box. Their contacts still count in all measurements.
use super::*;
use egui::{pos2, vec2, Align2, FontId, Pos2, Rect, Sense, Stroke};
use hive_analytics::{
    local::{LocalMap, Site},
    scattering::ReciprocalPlane,
};

const SKY: Color32 = Color32::from_rgb(12, 20, 36);
const GRID: Color32 = Color32::from_rgb(36, 49, 69);
const PALE: Color32 = Color32::from_rgb(171, 190, 214);
const AQUA: Color32 = Color32::from_rgb(84, 226, 202);
const CORAL: Color32 = Color32::from_rgb(255, 124, 107);

fn grid(ui: &mut Ui, height: f32) -> (egui::Response, egui::Painter) {
    let (resp, p) = ui.allocate_painter(vec2(ui.available_width(), height), Sense::click());
    p.rect_filled(resp.rect, 10, SKY);
    (resp, p)
}

fn aspect(rect: Rect, ratio: f32) -> Rect {
    let w = rect.width().min(rect.height() * ratio);
    Rect::from_center_size(rect.center(), vec2(w, w / ratio))
}

fn spot(mode: Paint, p: &Site, target: Option<u32>) -> Option<f64> {
    match mode {
        Paint::Species => None,
        Paint::Coordination => p
            .neighbors
            .as_ref()
            .map(|n| target.map_or(n.len() as f64, |t| n.len().abs_diff(t as usize) as f64)),
        Paint::Displacement => p.shift,
        Paint::Nonaffinity => p.d2_min,
    }
}

fn heat(t: f32) -> Color32 {
    let t = t.clamp(0., 1.);
    if t < 0.5 {
        Color32::from_rgb(68, 115, 209).lerp_to_gamma(AQUA, 2. * t)
    } else {
        AQUA.lerp_to_gamma(CORAL, 2. * t - 1.)
    }
}

pub(super) struct MapView<'a> {
    pub map: &'a LocalMap,
    pub axes: [usize; 2],
    pub colors: &'a [Color32],
    pub mode: Paint,
    pub ruler: &'a mut ruler::Ruler,
}

impl MapView<'_> {
    pub fn draw(&mut self, ui: &mut Ui, height: f32) {
        let (resp, p) = grid(ui, height);
        let [a, b] = self.axes;
        let map = self.map;
        let lengths = map.lengths;
        let (mut lo, mut hi) = ([0.; 3], lengths);
        if !map.periodic {
            for site in &map.sites {
                for ax in [a, b] {
                    lo[ax] = f32::min(lo[ax], site.position[ax]);
                    hi[ax] = f32::max(hi[ax], site.position[ax]);
                }
            }
        }
        let ratio = (hi[a] - lo[a]) / (hi[b] - lo[b]);
        let rect = aspect(resp.rect.shrink(23.), ratio.clamp(1e-5, 1e5));
        let project = |site: &Site| {
            let r = site.position;
            let f = |ax: usize| {
                let t = (r[ax] - lo[ax]) / (hi[ax] - lo[ax]);
                if map.periodic {
                    t.rem_euclid(1.)
                } else {
                    t
                }
            };
            pos2(
                rect.left() + f(a) * rect.width(),
                rect.bottom() - f(b) * rect.height(),
            )
        };
        p.rect_stroke(rect, 0, Stroke::new(1., GRID), egui::StrokeKind::Inside);
        let max = map
            .sites
            .iter()
            .filter_map(|s| spot(self.mode, s, map.probe.target))
            .fold(0., f64::max);
        let radius = ((rect.area() / map.sites.len() as f32).sqrt() * 0.23).clamp(1.4, 7.0);
        let mut closest = None;
        let mut distance = 12.;
        for (i, site) in map.sites.iter().enumerate() {
            let xy = project(site);
            if let Some(pos) = resp.hover_pos() {
                let d = xy.distance(pos);
                if d < distance {
                    distance = d;
                    closest = Some(i);
                }
            }
            if let Some(list) = &site.neighbors {
                for &j in list {
                    let other = &map.sites[j];
                    if j < i && other.neighbors.is_some() {
                        continue;
                    }
                    if map.periodic
                        && [a, b].iter().any(|&ax| {
                            (site.position[ax] - other.position[ax]).abs() > lengths[ax] * 0.5
                        })
                    {
                        continue;
                    }
                    p.line_segment(
                        [xy, project(other)],
                        Stroke::new(1., Color32::from_rgb(63, 94, 125)),
                    );
                }
            }
        }
        if resp.clicked() {
            self.ruler.pick(closest);
        }
        let highlight = closest.or(self.ruler.0.last().copied());
        let mut order: Vec<_> = (0..map.sites.len()).collect();
        if map.is_3d {
            let z = 3 - a - b;
            order.sort_unstable_by(|&i, &j| {
                map.sites[i].position[z].total_cmp(&map.sites[j].position[z])
            });
        }
        for i in order {
            let site = &map.sites[i];
            let pos = project(site);
            let color = match self.mode {
                Paint::Species => self.colors.get(site.kind as usize).copied().unwrap_or(AQUA),
                _ => spot(self.mode, site, map.probe.target)
                    .map_or(GRID, |v| heat((v / max.max(1e-15)) as f32)),
            };
            p.circle_filled(pos, radius, color);
            if self.mode == Paint::Species
                && site
                    .neighbors
                    .as_ref()
                    .is_some_and(|q| map.probe.target.is_some_and(|n| q.len() != n as usize))
            {
                p.circle_stroke(pos, radius + 1.8, Stroke::new(1.6, CORAL));
            }
        }
        for (j, &index) in self.ruler.0.iter().enumerate() {
            let pos = project(&map.sites[index]);
            p.circle_stroke(pos, radius + 3.0, Stroke::new(1.5, Color32::WHITE));
            p.text(
                pos + vec2(radius + 5., -radius - 2.),
                Align2::LEFT_BOTTOM,
                ["A", "B", "C"][j],
                FontId::monospace(13.),
                Color32::WHITE,
            );
        }
        if let Some(s) = highlight.and_then(|i| map.sites.get(i)) {
            for &j in s.neighbors.iter().flatten() {
                p.circle_stroke(project(&map.sites[j]), radius + 2., Stroke::new(1.4, AQUA));
            }
            p.circle_stroke(project(s), radius + 4., Stroke::new(2., Color32::WHITE));
            p.text(
                resp.rect.min + vec2(10., 8.),
                Align2::LEFT_TOP,
                format!(
                    "#{}  {}  z={}",
                    s.id,
                    map.species[s.kind as usize],
                    s.neighbors
                        .as_ref()
                        .map_or("—".into(), |q| q.len().to_string())
                ),
                FontId::monospace(12.),
                Color32::WHITE,
            );
        }
        if self.mode != Paint::Species {
            let o = resp.rect.left_bottom() + vec2(12., -13.);
            for i in 0..64 {
                p.line_segment(
                    [o + vec2(i as f32, -2.), o + vec2(i as f32, 2.)],
                    Stroke::new(1.2, heat(i as f32 / 63.)),
                );
            }
            p.text(
                o + vec2(72., 0.),
                Align2::LEFT_CENTER,
                format!("0 – {}", num(Some(max))),
                FontId::monospace(10.),
                PALE,
            );
        }
    }
}

pub(super) fn diffraction(ui: &mut Ui, section: &ReciprocalPlane, height: f32) {
    let (resp, p) = grid(ui, height);
    let [sx, sy] = section.spacing.map(|s| s as f32);
    let rect = aspect(resp.rect.shrink(23.), (sx / sy).clamp(1e-4, 1e4));
    let mid = rect.center();
    let n = section.order as f32;
    let scale = rect.size() / (2. * n);
    for step in -2..=2 {
        let f = step as f32 / 2.;
        let y = mid.y + f * rect.height() / 2.;
        let x = mid.x + f * rect.width() / 2.;
        p.hline(rect.x_range(), y, Stroke::new(1., GRID));
        p.vline(x, rect.y_range(), Stroke::new(1., GRID));
    }
    let max = section
        .points
        .iter()
        .map(|x| x.intensity)
        .fold(0., f64::max)
        .ln_1p()
        .max(1e-12);
    let mut nearest = 10.0;
    let mut info = None;
    for point in &section.points {
        let [h, k] = point.index;
        let v = (point.intensity.ln_1p() / max) as f32;
        for sign in [-1, 1] {
            let xy = mid + vec2((h * sign) as f32, -(k * sign) as f32) * scale;
            if let Some(mouse) = resp.hover_pos() {
                let dist = xy.distance(mouse);
                if dist < nearest {
                    nearest = dist;
                    info = Some((xy, sign * h, sign * k, point.intensity));
                }
            }
            let radius = (scale.x.min(scale.y) * 0.26).clamp(0.8, 2.4);
            if v > 0.3 {
                p.circle_filled(xy, radius + 7. * v, AQUA.gamma_multiply(0.12 * v));
            }
            let c = Color32::from_rgb(29, 48, 74)
                .lerp_to_gamma(AQUA, (v * 1.8).min(1.))
                .lerp_to_gamma(Color32::from_rgb(255, 243, 183), (v * 2. - 1.).max(0.));
            p.circle_filled(xy, radius + 2.5 * v, c);
        }
    }
    p.circle_stroke(mid, 3., Stroke::new(1., PALE));
    let text = if let Some((pos, h, k, v)) = info {
        p.circle_stroke(pos, 7., Stroke::new(1.3, Color32::WHITE));
        format!("({h}, {k})   S = {}", num(Some(v)))
    } else {
        "log(1 + S)    ±k".to_owned()
    };
    p.text(
        resp.rect.left_bottom() + vec2(11., -7.),
        Align2::LEFT_BOTTOM,
        text,
        FontId::monospace(11.),
        PALE,
    );
    p.text(
        resp.rect.right_bottom() + vec2(-11., -7.),
        Align2::RIGHT_BOTTOM,
        format!("N = {}", section.particles),
        FontId::monospace(11.),
        PALE,
    );
}

pub(super) fn response(ui: &mut Ui, study: &Study, metric: Metric, case: &mut usize) {
    let (resp, p) = grid(ui, 214.);
    let rect = resp.rect.shrink2(vec2(20., 24.));
    let stats: Vec<_> = study.conditions.iter().map(|c| c.stats(metric)).collect();
    let min = stats
        .iter()
        .flatten()
        .map(|s| s.mean - s.sem.unwrap_or_default())
        .fold(f64::INFINITY, f64::min);
    let max = stats
        .iter()
        .flatten()
        .map(|s| s.mean + s.sem.unwrap_or_default())
        .fold(f64::NEG_INFINITY, f64::max);
    if !min.is_finite() {
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "—",
            FontId::proportional(24.),
            PALE,
        );
        return;
    }
    let pad = ((max - min) * 0.12).max(min.abs() * 0.001).max(1e-8);
    let (low, high) = (min - pad, max + pad);
    let y = |v: f64| rect.bottom() - ((v - low) / (high - low)) as f32 * rect.height();
    let x =
        |i: usize| rect.left() + 68. + (i as f32 + 0.5) * (rect.width() - 68.) / stats.len() as f32;
    for row in 0..=4 {
        let f = row as f64 / 4.;
        let v = low + f * (high - low);
        p.hline(
            rect.left() + 62.0..=rect.right(),
            y(v),
            Stroke::new(1., GRID),
        );
        p.text(
            pos2(rect.left() + 55., y(v)),
            Align2::RIGHT_CENTER,
            num(Some(v)),
            FontId::monospace(10.5),
            PALE,
        );
    }
    if let Some(m) = resp.interact_pointer_pos() {
        *case = (0..stats.len())
            .min_by(|&i, &j| (m.x - x(i)).abs().total_cmp(&(m.x - x(j)).abs()))
            .unwrap_or(0);
    }
    let mut prev: Option<Pos2> = None;
    for (i, s) in stats.iter().enumerate() {
        let c = if i == *case { AQUA } else { PALE };
        let v = study.conditions[i].value.map(|v| v as f64);
        p.text(
            pos2(x(i), rect.bottom() + 12.),
            Align2::CENTER_CENTER,
            num(v),
            FontId::monospace(11.),
            c,
        );
        let Some(s) = s else {
            prev = None;
            continue;
        };
        let point = pos2(x(i), y(s.mean));
        if let Some(q) = prev {
            p.line_segment([q, point], Stroke::new(1.6, AQUA));
        }
        if let Some(sem) = s.sem {
            let bounds = [y(s.mean + sem), y(s.mean - sem)];
            p.vline(x(i), bounds[0]..=bounds[1], Stroke::new(1.5, PALE));
            for b in bounds {
                p.hline(x(i) - 5.0..=x(i) + 5., b, Stroke::new(1.5, PALE));
            }
        }
        if i == *case {
            p.circle_stroke(point, 9., Stroke::new(1.5, c));
        }
        p.circle_filled(point, 4.5, c);
        prev = Some(point);
    }
}
