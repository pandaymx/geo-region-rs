//! Iterative Douglas-Peucker track simplification preserving endpoints and key elevation extrema.

use crate::geo::{project_point_to_segment, LocalProjection};
use crate::model::RawTrackPoint;

#[derive(Debug, Clone)]
pub struct SimplifyConfig {
    /// Perpendicular distance tolerance in meters.
    pub tolerance_meters: f64,
    /// Preserve global min/max elevation and significant local peaks/valleys.
    pub preserve_extrema: bool,
    /// Minimum local elevation prominence (meters) required to pin an extremum.
    pub extrema_prominence_meters: f64,
}

impl Default for SimplifyConfig {
    fn default() -> Self {
        Self {
            tolerance_meters: 8.0,
            preserve_extrema: true,
            extrema_prominence_meters: 15.0,
        }
    }
}

/// Simplifies a track using iterative Douglas-Peucker in local meter coordinates.
pub fn douglas_peucker(points: &[RawTrackPoint], cfg: &SimplifyConfig) -> Vec<RawTrackPoint> {
    let n = points.len();
    if n <= 2 || cfg.tolerance_meters <= 0.0 {
        return points.to_vec();
    }

    let proj = LocalProjection::new(points[0].lat, points[0].lon);
    let xy: Vec<(f64, f64)> = points.iter().map(|p| proj.to_xy(p.lat, p.lon)).collect();

    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;

    if cfg.preserve_extrema {
        mark_elevation_extrema(points, &mut keep, cfg.extrema_prominence_meters);
    }

    // Build pinned anchor indices so extrema split DP sub-ranges cleanly
    let anchors: Vec<usize> = keep
        .iter()
        .enumerate()
        .filter_map(|(i, &k)| if k { Some(i) } else { None })
        .collect();

    let mut stack: Vec<(usize, usize)> = Vec::new();
    for pair in anchors.windows(2) {
        if pair[1] > pair[0] + 1 {
            stack.push((pair[0], pair[1]));
        }
    }

    let tol = cfg.tolerance_meters;
    while let Some((start, end)) = stack.pop() {
        let (ax, ay) = xy[start];
        let (bx, by) = xy[end];
        let mut max_dist = -1.0_f64;
        let mut max_idx = start;

        for (i, &(px, py)) in xy.iter().enumerate().take(end).skip(start + 1) {
            let (_, _, _, d) = project_point_to_segment(px, py, ax, ay, bx, by);
            if d > max_dist {
                max_dist = d;
                max_idx = i;
            }
        }

        if max_dist > tol {
            keep[max_idx] = true;
            if max_idx > start + 1 {
                stack.push((start, max_idx));
            }
            if end > max_idx + 1 {
                stack.push((max_idx, end));
            }
        }
    }

    points
        .iter()
        .enumerate()
        .filter_map(|(i, p)| if keep[i] { Some(p.clone()) } else { None })
        .collect()
}

fn mark_elevation_extrema(points: &[RawTrackPoint], keep: &mut [bool], prominence: f64) {
    let eles: Vec<Option<f64>> = points.iter().map(|p| p.ele).collect();
    if eles.iter().filter(|e| e.is_some()).count() < 3 {
        return;
    }

    // Global min and max elevation
    let mut min_idx = None;
    let mut max_idx = None;
    let mut min_ele = f64::INFINITY;
    let mut max_ele = f64::NEG_INFINITY;
    for (i, e) in eles.iter().enumerate() {
        if let Some(v) = *e {
            if v < min_ele {
                min_ele = v;
                min_idx = Some(i);
            }
            if v > max_ele {
                max_ele = v;
                max_idx = Some(i);
            }
        }
    }
    if let Some(i) = min_idx {
        keep[i] = true;
    }
    if let Some(i) = max_idx {
        keep[i] = true;
    }

    // Zig-zag / hysteresis significant local peaks and valleys
    let mut last_idx = 0usize;
    let mut last_ele = match eles.iter().find_map(|e| *e) {
        Some(v) => v,
        None => return,
    };
    let mut direction = 0i8; // 0 = unknown, 1 = up, -1 = down
    let mut ext_idx = 0usize;
    let mut ext_ele = last_ele;

    for (i, e) in eles.iter().enumerate().skip(1) {
        let Some(v) = *e else { continue };
        if direction == 0 {
            if v - last_ele >= prominence {
                direction = 1;
                ext_idx = i;
                ext_ele = v;
            } else if last_ele - v >= prominence {
                direction = -1;
                ext_idx = i;
                ext_ele = v;
            }
        } else if direction == 1 {
            if v >= ext_ele {
                ext_ele = v;
                ext_idx = i;
            } else if ext_ele - v >= prominence {
                keep[ext_idx] = true;
                last_idx = ext_idx;
                last_ele = ext_ele;
                direction = -1;
                ext_idx = i;
                ext_ele = v;
            }
        } else if v <= ext_ele {
            ext_ele = v;
            ext_idx = i;
        } else if v - ext_ele >= prominence {
            keep[ext_idx] = true;
            last_idx = ext_idx;
            last_ele = ext_ele;
            direction = 1;
            ext_idx = i;
            ext_ele = v;
        }
        let _ = (last_idx, last_ele);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simplifies_collinear_points_and_preserves_summit() {
        let mut pts = Vec::new();
        for i in 0..50 {
            let t = i as f64 / 49.0;
            // Straight line north with a prominent summit peak at index 25
            let ele = 1000.0 + (t * std::f64::consts::PI).sin() * 400.0;
            pts.push(RawTrackPoint {
                lat: 34.0 + t * 0.02,
                lon: 108.9,
                ele: Some(ele),
                ..Default::default()
            });
        }
        let simplified = douglas_peucker(
            &pts,
            &SimplifyConfig {
                tolerance_meters: 10.0,
                preserve_extrema: true,
                extrema_prominence_meters: 20.0,
            },
        );
        assert!(simplified.len() < 10);
        let max_ele = simplified
            .iter()
            .filter_map(|p| p.ele)
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(max_ele > 1395.0, "summit peak should be preserved, got {max_ele}");
        assert!((simplified[0].lat - pts[0].lat).abs() < 1e-9);
        assert!((simplified.last().unwrap().lat - pts.last().unwrap().lat).abs() < 1e-9);
    }
}
