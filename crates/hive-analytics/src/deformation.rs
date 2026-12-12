//! Falk–Langer residual for fixed reference neighbors. See Phys. Rev. E 57, 7192.
use glam::{DMat3, DVec3};

/// Sum of squared non-affine residuals, and local area/volume change det(F)-1.
/// Require a redundant fit and reject nearly singular reference neighborhoods.
pub(crate) fn fit(pairs: &[(DVec3, DVec3)], is_3d: bool) -> Option<(f64, f64)> {
    let dim = if is_3d { 3 } else { 2 };
    if pairs.len() <= dim {
        return None;
    }
    let mut gram = DMat3::ZERO;
    let mut cross = DMat3::ZERO;
    let outer = |a: DVec3, b: DVec3| DMat3::from_cols(a * b.x, a * b.y, a * b.z);
    for &(a, b) in pairs {
        gram += outer(a, a);
        cross += outer(b, a);
    }
    let scale = gram.x_axis.x.max(gram.y_axis.y).max(gram.z_axis.z);
    if !scale.is_finite() || scale <= 0. {
        return None;
    }
    if !is_3d {
        gram.z_axis.z = scale;
        cross.z_axis.z = scale;
    }
    if gram.determinant() <= 1e-10 * scale.powi(3) {
        return None;
    }
    let f = cross * gram.inverse();
    let d2 = pairs
        .iter()
        .map(|&(a, b)| (b - f * a).length_squared())
        .sum::<f64>();
    let dilation = f.determinant() - 1.;
    (d2.is_finite() && dilation.is_finite()).then_some((d2, dilation))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uniform_stretch_and_rotation_have_no_nonaffine_residual() {
        for is_3d in [false, true] {
            let map = DMat3::from_rotation_z(0.3) * DMat3::from_diagonal(DVec3::new(1.1, 1., 1.));
            let mut axes = vec![DVec3::X, DVec3::Y, -DVec3::X, -DVec3::Y];
            if is_3d {
                axes.push(DVec3::Z);
            }
            let mut pairs: Vec<_> = axes.iter().map(|&p| (p, map * p)).collect();
            let (d2, delta) = fit(&pairs, is_3d).unwrap();
            assert!(d2 < 1e-20 && (delta - 0.1).abs() < 1e-12);
            pairs[0].1.x += 0.2;
            assert!((fit(&pairs, is_3d).unwrap().0 - 0.02).abs() < 1e-12);
        }
    }
    #[test]
    fn underdetermined_or_collinear_neighborhoods_are_not_perfect_fits() {
        assert_eq!(fit(&[(DVec3::X, DVec3::X); 5], false), None);
        assert_eq!(
            fit(&[(DVec3::X, DVec3::X), (DVec3::Y, DVec3::Y)], false),
            None
        );
    }
}
