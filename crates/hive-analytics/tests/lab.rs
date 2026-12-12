use hive_analytics::scattering::reciprocal_plane;
use hive_core::{find_preset, parse_yaml_config, CpuSimulation, ParticleSnapshot};

fn snapshot(id: &str) -> ParticleSnapshot {
    let cfg = parse_yaml_config(find_preset(id).unwrap().yaml).unwrap();
    CpuSimulation::new(&cfg, 42).snapshot()
}

#[test]
fn projection_matches_every_signed_mode_and_omits_forward_scattering() {
    for (id, axes) in [("21", [0, 1]), ("22", [0, 2]), ("24", [1, 2])] {
        let s = snapshot(id);
        for sp in [None, Some(0)] {
            let plane = reciprocal_plane(&s, axes, 12, sp).unwrap();
            assert_eq!(plane.points.len(), 312);
            for point in plane.points {
                assert_ne!(point.index, [0; 2]);
                let mut re = 0.;
                let mut im = 0.;
                for (p, &kind) in s.positions.iter().zip(&s.types) {
                    if sp.is_some_and(|t| t != kind as usize) {
                        continue;
                    }
                    let theta = (0..2)
                        .map(|i| plane.spacing[i] * point.index[i] as f64 * p[axes[i]] as f64)
                        .sum::<f64>();
                    re += theta.cos();
                    im += theta.sin();
                }
                assert!(
                    (point.intensity - (re * re + im * im) / plane.particles as f64).abs() < 1e-9
                );
            }
        }
    }
    let s = snapshot("21");
    assert!(reciprocal_plane(&s, [0, 2], 12, None).is_err());
    assert!(reciprocal_plane(&s, [0, 1], i32::MAX, None).is_err());
    assert!(reciprocal_plane(&s, [0, 1], 12, Some(4)).is_err());
}
