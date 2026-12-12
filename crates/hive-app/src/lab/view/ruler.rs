//! Three-site ruler. Measurements always use the full physical coordinates,
//! including the out-of-plane component in 3D, independent of projection.
use super::*;
use glam::DVec3;
use hive_analytics::local::LocalMap;

#[derive(Default)]
pub(super) struct Ruler(pub Vec<usize>);

impl Ruler {
    pub fn pick(&mut self, site: Option<usize>) {
        match site {
            None => self.0.clear(),
            Some(i) if self.0.last() == Some(&i) => {
                self.0.pop();
            }
            Some(i) => {
                if self.0.len() == 3 || self.0.contains(&i) {
                    self.0.clear();
                }
                self.0.push(i);
            }
        }
    }
    fn segment(&self, map: &LocalMap, a: usize, b: usize) -> Option<DVec3> {
        let p = |i: usize| -> Option<_> {
            Some(DVec3::from_array(
                map.sites.get(*self.0.get(i)?)?.position.map(f64::from),
            ))
        };
        let mut d = p(a)? - p(b)?;
        if !map.is_3d {
            d.z = 0.;
        }
        if map.periodic {
            for i in 0..if map.is_3d { 3 } else { 2 } {
                let len = map.lengths[i] as f64;
                d[i] -= len * (d[i] / len).round();
            }
        }
        Some(d)
    }
    fn angle(&self, map: &LocalMap) -> Option<f64> {
        let u = self.segment(map, 0, 1)?.try_normalize()?;
        let v = self.segment(map, 2, 1)?.try_normalize()?;
        Some(u.dot(v).clamp(-1., 1.).acos().to_degrees())
    }
    pub fn show(&mut self, ui: &mut Ui, map: &LocalMap, l: UiLang) {
        ui.horizontal_wrapped(|ui| {
            for (j, &i) in self.0.iter().enumerate() {
                ui.strong(format!("{} #{}", ["A", "B", "C"][j], map.sites[i].id));
            }
            for (j, k, key) in [(0, 1, "AB"), (1, 2, "BC")] {
                if let Some(d) = self.segment(map, j, k) {
                    ui.monospace(format!("{key} {:.5}", d.length()));
                }
            }
            if let Some(a) = self.angle(map) {
                ui.colored_label(emerald(), format!("∠ABC  {a:.3}°"));
            }
            if ui.small_button(l.tr(Msg::Clear)).clicked() {
                self.0.clear();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ruler_uses_periodic_image_across_cell_faces() {
        let cfg = parse_yaml_config(hive_core::find_preset("21").unwrap().yaml).unwrap();
        let s = hive_core::CpuSimulation::new(&cfg, 5).snapshot();
        let m = hive_analytics::local::local_map(&s, None, defaults(&cfg).0).unwrap();
        let near = m.sites[0].neighbors.as_ref().unwrap();
        let mut ruler = Ruler::default();
        for i in [near[0], 0, near[2]] {
            ruler.pick(Some(i));
        }
        assert!((ruler.segment(&m, 0, 1).unwrap().length() - 1.414302).abs() < 0.0001);
        assert!((ruler.angle(&m).unwrap() - 120.).abs() < 0.001);
        ruler.pick(Some(100));
        assert_eq!(ruler.0, [100]);
    }
}
