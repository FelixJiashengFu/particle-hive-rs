//! Separable density amplitudes. Keep one frame at a time and reuse the
//! harmonics shared by many reciprocal lattice vectors.
use super::{DVec3, Mode, TAU};
use rayon::prelude::*;

type Phase = (f64, f64); // real, imaginary

/// Rows are indexed by nonnegative axis harmonic, columns by particle.
/// Negative harmonics are the complex conjugates, with no extra storage.
struct Axis {
    values: Vec<Phase>,
    n: usize,
}

impl Axis {
    fn new(positions: &[DVec3], axis: usize, order: usize, length: f64) -> Self {
        let n = positions.len();
        let mut values = Vec::with_capacity(n * (order + 1));
        values.resize(n, (1., 0.));
        for h in 1..=order {
            let k = (TAU / length) * h as f64;
            values.extend(positions.iter().map(|p| {
                let (im, re) = (k * p[axis]).sin_cos();
                (re, im)
            }));
        }
        Self { values, n }
    }

    fn row(&self, h: i32) -> &[Phase] {
        let start = h.unsigned_abs() as usize * self.n;
        &self.values[start..start + self.n]
    }
}

fn amplitude(x: &Axis, y: &Axis, z: Option<&Axis>, indices: [i32; 3]) -> Phase {
    let [h, k, l] = indices;
    let sign = |v| if v < 0 { -1.0 } else { 1.0 };
    let (sx, sy, sz) = (sign(h), sign(k), sign(l));
    let xy = x
        .row(h)
        .iter()
        .zip(y.row(k))
        .map(|(&(a, b), &(c, d))| (a * c - (sx * b) * (sy * d), (sx * b) * c + a * (sy * d)));
    if let Some(z) = z {
        xy.zip(z.row(l))
            .fold((0., 0.), |(re, im), ((a, b), &(c, d))| {
                (re + (a * c - b * (sz * d)), im + (a * (sz * d) + b * c))
            })
    } else {
        xy.fold((0., 0.), |(re, im), (a, b)| (re + a, im + b))
    }
}

pub(super) fn accumulate(modes: &mut [Mode], positions: &[DVec3], cell: DVec3) {
    let mut orders = [0usize; 3];
    for mode in &*modes {
        for (max, value) in orders.iter_mut().zip(mode.indices) {
            *max = (*max).max(value.unsigned_abs() as usize);
        }
    }
    // For sparse grids or large populations, use the direct sum. Extra tables
    // are bounded to 32 MiB regardless of input length or box aspect ratio.
    let rows = orders.iter().sum::<usize>() + 3;
    if modes.len() < 4 * rows || rows.saturating_mul(positions.len()) > 2_097_152 {
        modes.par_iter_mut().for_each(|m| {
            let (mut re, mut im) = (0., 0.);
            for &r in positions {
                let (s, c) = m.wavevector.dot(r).sin_cos();
                re += c;
                im += s;
            }
            m.s_k += re * re + im * im;
        });
        return;
    }
    let x = Axis::new(positions, 0, orders[0], cell.x);
    let y = Axis::new(positions, 1, orders[1], cell.y);
    let z = (orders[2] != 0).then(|| Axis::new(positions, 2, orders[2], cell.z));
    modes.par_iter_mut().for_each(|mode| {
        let (re, im) = amplitude(&x, &y, z.as_ref(), mode.indices);
        mode.s_k += re * re + im * im;
    });
}
