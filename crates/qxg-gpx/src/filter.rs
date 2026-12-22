//! GPS drift filtering: spike/jump rejection, 2D Kalman filter, elevation smoothing, and map-matching snapping.

use crate::geo::{haversine_meters, project_point_to_segment, LocalProjection};
use crate::model::{RawTrackPoint, SportType};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ElevationSmoothMethod {
    None,
    MovingAverage,
    #[default]
    SavitzkyGolay,
}

impl ElevationSmoothMethod {
    pub fn as_str(&self) -> &'static str {
        match self {
            ElevationSmoothMethod::None => "none",
            ElevationSmoothMethod::MovingAverage => "moving_average",
            ElevationSmoothMethod::SavitzkyGolay => "savitzky_golay",
        }
    }

    pub fn from_str_loose(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "none" | "off" => ElevationSmoothMethod::None,
            "ma" | "moving_average" | "moving-average" => ElevationSmoothMethod::MovingAverage,
            _ => ElevationSmoothMethod::SavitzkyGolay,
        }
    }
}

#[derive(Debug, Clone)]
pub struct KalmanConfig {
    /// Acceleration process noise variance (m²/s⁴). Higher follows sharp turns faster.
    pub process_noise: f64,
    /// GPS horizontal measurement variance (m²). E.g. 25.0 ≈ 5m 1σ noise.
    pub measurement_noise: f64,
    /// Whether to apply 1D Kalman smoothing on elevation when available.
    pub filter_elevation: bool,
    /// Elevation process noise variance.
    pub ele_process_noise: f64,
    /// Elevation measurement noise variance (m²).
    pub ele_measurement_noise: f64,
}

impl Default for KalmanConfig {
    fn default() -> Self {
        Self {
            process_noise: 0.35,
            measurement_noise: 25.0,
            filter_elevation: true,
            ele_process_noise: 0.2,
            ele_measurement_noise: 16.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SpikeFilterConfig {
    /// Maximum plausible speed in m/s (sport-aware default).
    pub max_speed_mps: f64,
    /// Maximum plausible single-step jump when timestamps are missing (meters).
    pub max_jump_meters: f64,
    /// Minimum delta-t (seconds) used in speed check to prevent divide-by-zero inflation.
    pub min_dt_sec: f64,
}

impl SpikeFilterConfig {
    pub fn for_sport(sport: SportType) -> Self {
        Self {
            max_speed_mps: sport.default_max_speed_mps(),
            max_jump_meters: 250.0,
            min_dt_sec: 0.5,
        }
    }
}

impl Default for SpikeFilterConfig {
    fn default() -> Self {
        Self::for_sport(SportType::Hiking)
    }
}

/// Removes invalid coordinates (NaN, out-of-range, null island) and speed/jump outliers.
/// Returns `(cleaned_points, removed_invalid, removed_spikes)`.
pub fn reject_spikes(
    points: &[RawTrackPoint],
    cfg: &SpikeFilterConfig,
) -> (Vec<RawTrackPoint>, usize, usize) {
    let mut cleaned: Vec<RawTrackPoint> = Vec::with_capacity(points.len());
    let mut removed_invalid = 0usize;
    let mut removed_spikes = 0usize;

    for p in points {
        if !p.is_valid() {
            removed_invalid += 1;
            continue;
        }
        if let Some(prev) = cleaned.last() {
            let dist = haversine_meters(prev.lat, prev.lon, p.lat, p.lon);
            let is_spike = match (prev.time, p.time) {
                (Some(t0), Some(t1)) => {
                    let dt = (t1 - t0) as f64 / 1000.0;
                    if dt < 0.0 {
                        // Out-of-order timestamp glitch
                        true
                    } else {
                        let eff_dt = dt.max(cfg.min_dt_sec);
                        let speed = dist / eff_dt;
                        // Allow larger distance across huge pauses (e.g. tunnel exit), still guard crazy jumps
                        if dt > 120.0 {
                            dist > cfg.max_speed_mps * dt
                        } else {
                            speed > cfg.max_speed_mps && dist > 20.0
                        }
                    }
                }
                _ => dist > cfg.max_jump_meters,
            };

            if is_spike {
                removed_spikes += 1;
                continue;
            }
        }
        cleaned.push(p.clone());
    }

    // Safety net: if almost everything was rejected (e.g. weird timestamps), fall back to valid points only
    if cleaned.len() < 2 && points.len() >= 2 {
        let valid: Vec<RawTrackPoint> = points.iter().filter(|p| p.is_valid()).cloned().collect();
        if valid.len() >= 2 {
            return (valid, removed_invalid, 0);
        }
    }

    (cleaned, removed_invalid, removed_spikes)
}

/// 2D Constant-Velocity Kalman Filter over `[x, y, vx, vy]` in local tangent-plane meters.
pub fn kalman_filter_2d(points: &[RawTrackPoint], cfg: &KalmanConfig) -> Vec<RawTrackPoint> {
    if points.len() < 3 {
        return points.to_vec();
    }

    let proj = LocalProjection::new(points[0].lat, points[0].lon);
    let q_acc = cfg.process_noise.max(1e-4);
    let r_pos = cfg.measurement_noise.max(1e-3);

    // Initial state [x, y, vx, vy]
    let (x0, y0) = proj.to_xy(points[0].lat, points[0].lon);
    let mut state = [x0, y0, 0.0, 0.0];
    // 4x4 covariance matrix P (row-major)
    let mut cov = [
        r_pos, 0.0, 0.0, 0.0,
        0.0, r_pos, 0.0, 0.0,
        0.0, 0.0, 10.0, 0.0,
        0.0, 0.0, 0.0, 10.0,
    ];

    // Optional 1D elevation Kalman filter
    let mut ele_est = points[0].ele;
    let mut ele_p = cfg.ele_measurement_noise.max(1e-3);

    let mut out = Vec::with_capacity(points.len());
    out.push(points[0].clone());

    for i in 1..points.len() {
        let prev = &points[i - 1];
        let curr = &points[i];
        let dt = match (prev.time, curr.time) {
            (Some(t0), Some(t1)) if t1 > t0 => ((t1 - t0) as f64 / 1000.0).clamp(0.1, 60.0),
            _ => 1.0,
        };
        let dt2 = dt * dt;
        let dt3 = dt2 * dt;
        let dt4 = dt2 * dt2;

        // State transition F:
        // [1, 0, dt, 0]
        // [0, 1, 0, dt]
        // [0, 0, 1,  0]
        // [0, 0, 0,  1]
        let f = [
            1.0, 0.0, dt, 0.0,
            0.0, 1.0, 0.0, dt,
            0.0, 0.0, 1.0, 0.0,
            0.0, 0.0, 0.0, 1.0,
        ];
        // Predict state x_pred = F * x
        let x_pred = [
            state[0] + dt * state[2],
            state[1] + dt * state[3],
            state[2],
            state[3],
        ];

        // Process noise Q (continuous white-noise acceleration model)
        let q11 = 0.25 * dt4 * q_acc;
        let q13 = 0.5 * dt3 * q_acc;
        let q33 = dt2 * q_acc;
        let q = [
            q11, 0.0, q13, 0.0,
            0.0, q11, 0.0, q13,
            q13, 0.0, q33, 0.0,
            0.0, q13, 0.0, q33,
        ];

        // P_pred = F * P * F^T + Q
        let fp = mat4_mul(&f, &cov);
        let ft = mat4_transpose(&f);
        let mut p_pred = mat4_mul(&fp, &ft);
        for k in 0..16 {
            p_pred[k] += q[k];
        }

        // Measurement z = [zx, zy], H = [[1,0,0,0],[0,1,0,0]]
        let (zx, zy) = proj.to_xy(curr.lat, curr.lon);
        let y_res = [zx - x_pred[0], zy - x_pred[1]];

        // Innovation covariance S = H * P_pred * H^T + R (top-left 2x2 + r_pos * I)
        let s00 = p_pred[0] + r_pos;
        let s01 = p_pred[1];
        let s10 = p_pred[4];
        let s11 = p_pred[5] + r_pos;
        let det = s00 * s11 - s01 * s10;
        if det.abs() < 1e-12 {
            out.push(curr.clone());
            continue;
        }
        let inv_det = 1.0 / det;
        let si00 = s11 * inv_det;
        let si01 = -s01 * inv_det;
        let si10 = -s10 * inv_det;
        let si11 = s00 * inv_det;

        // Kalman gain K = P_pred * H^T * S^-1 (4x2 matrix)
        let mut k = [[0.0_f64; 2]; 4];
        for row in 0..4 {
            let p0 = p_pred[row * 4];
            let p1 = p_pred[row * 4 + 1];
            k[row][0] = p0 * si00 + p1 * si10;
            k[row][1] = p0 * si01 + p1 * si11;
        }

        // Updated state x = x_pred + K * y_res
        for row in 0..4 {
            state[row] = x_pred[row] + k[row][0] * y_res[0] + k[row][1] * y_res[1];
        }

        // Updated covariance P = (I - K * H) * P_pred
        let mut i_kh = [
            1.0, 0.0, 0.0, 0.0,
            0.0, 1.0, 0.0, 0.0,
            0.0, 0.0, 1.0, 0.0,
            0.0, 0.0, 0.0, 1.0,
        ];
        for row in 0..4 {
            i_kh[row * 4] -= k[row][0];
            i_kh[row * 4 + 1] -= k[row][1];
        }
        cov = mat4_mul(&i_kh, &p_pred);

        let (lat, lon) = proj.to_latlon(state[0], state[1]);
        let mut filtered = curr.clone();
        filtered.lat = lat;
        filtered.lon = lon;

        if cfg.filter_elevation {
            if let Some(z_ele) = curr.ele {
                match ele_est {
                    Some(prev_e) => {
                        let p_e_pred = ele_p + cfg.ele_process_noise.max(1e-4) * dt;
                        let r_e = cfg.ele_measurement_noise.max(1e-3);
                        let k_e = p_e_pred / (p_e_pred + r_e);
                        let new_e = prev_e + k_e * (z_ele - prev_e);
                        ele_p = (1.0 - k_e) * p_e_pred;
                        ele_est = Some(new_e);
                        filtered.ele = Some(new_e);
                    }
                    None => {
                        ele_est = Some(z_ele);
                        ele_p = cfg.ele_measurement_noise.max(1e-3);
                    }
                }
            }
        }

        out.push(filtered);
    }

    out
}

#[inline]
fn mat4_mul(a: &[f64; 16], b: &[f64; 16]) -> [f64; 16] {
    let mut c = [0.0; 16];
    for r in 0..4 {
        for col in 0..4 {
            let mut sum = 0.0;
            for k in 0..4 {
                sum += a[r * 4 + k] * b[k * 4 + col];
            }
            c[r * 4 + col] = sum;
        }
    }
    c
}

#[inline]
fn mat4_transpose(a: &[f64; 16]) -> [f64; 16] {
    let mut t = [0.0; 16];
    for r in 0..4 {
        for c in 0..4 {
            t[c * 4 + r] = a[r * 4 + c];
        }
    }
    t
}

/// Distance-weighted moving average elevation smoothing.
pub fn smooth_elevation_moving_avg(
    raw_eles: &[f64],
    cum_dist: &[f64],
    window_meters: f64,
) -> Vec<f64> {
    let n = raw_eles.len();
    if n < 3 {
        return raw_eles.to_vec();
    }
    let half = (window_meters * 0.5).max(1.0);
    let mut out = vec![0.0; n];
    let mut left = 0usize;
    let mut right = 0usize;

    for i in 0..n {
        let center = cum_dist[i];
        while left < i && center - cum_dist[left] > half {
            left += 1;
        }
        while right + 1 < n && cum_dist[right + 1] - center <= half {
            right += 1;
        }
        let mut sum = 0.0;
        let mut w_sum = 0.0;
        for j in left..=right {
            let dist = (cum_dist[j] - center).abs();
            let w = 1.0 - (dist / (half + 1.0)).min(0.85);
            sum += raw_eles[j] * w;
            w_sum += w;
        }
        out[i] = if w_sum > 0.0 { sum / w_sum } else { raw_eles[i] };
    }
    out
}

/// Quadratic Savitzky-Golay FIR elevation smoother with reflected boundary padding.
/// Supported window sizes: 5, 7, 9, 11 (clamped to nearest odd size).
pub fn smooth_elevation_savitzky_golay(raw_eles: &[f64], window_size: usize) -> Vec<f64> {
    let n = raw_eles.len();
    if n < 5 {
        return raw_eles.to_vec();
    }
    let (coeffs, norm): (&[f64], f64) = if window_size >= 11 && n >= 11 {
        (&[-36.0, 9.0, 44.0, 69.0, 84.0, 89.0, 84.0, 69.0, 44.0, 9.0, -36.0], 429.0)
    } else if window_size >= 9 && n >= 9 {
        (&[-21.0, 14.0, 39.0, 54.0, 59.0, 54.0, 39.0, 14.0, -21.0], 231.0)
    } else if window_size >= 7 && n >= 7 {
        (&[-2.0, 3.0, 6.0, 7.0, 6.0, 3.0, -2.0], 21.0)
    } else {
        (&[-3.0, 12.0, 17.0, 12.0, -3.0], 35.0)
    };
    let half = (coeffs.len() / 2) as isize;
    let mut out = vec![0.0; n];

    for (i, slot) in out.iter_mut().enumerate().take(n) {
        let mut acc = 0.0;
        for (k, &c) in coeffs.iter().enumerate() {
            let offset = k as isize - half;
            let mut idx = i as isize + offset;
            // Reflect indices at boundaries to preserve endpoint slopes
            if idx < 0 {
                idx = (-idx).min((n - 1) as isize);
            } else if idx >= n as isize {
                idx = (2 * (n as isize - 1) - idx).max(0);
            }
            acc += raw_eles[idx as usize] * c;
        }
        *slot = acc / norm;
    }
    out
}

#[derive(Debug, Clone)]
pub struct SnapResult {
    pub points: Vec<RawTrackPoint>,
    pub snapped_count: usize,
    pub unmatched_count: usize,
    pub avg_offset_meters: f64,
    pub max_offset_meters: f64,
}

/// Projects/snaps track points onto the nearest segment of a reference polyline within `max_snap_meters`.
pub fn snap_track_to_polyline(
    track: &[RawTrackPoint],
    reference: &[RawTrackPoint],
    max_snap_meters: f64,
) -> SnapResult {
    if track.is_empty() || reference.len() < 2 {
        return SnapResult {
            points: track.to_vec(),
            snapped_count: 0,
            unmatched_count: track.len(),
            avg_offset_meters: 0.0,
            max_offset_meters: 0.0,
        };
    }

    let proj = LocalProjection::new(reference[0].lat, reference[0].lon);
    let ref_xy: Vec<(f64, f64)> = reference
        .iter()
        .map(|p| proj.to_xy(p.lat, p.lon))
        .collect();

    let mut out = Vec::with_capacity(track.len());
    let mut snapped_count = 0usize;
    let mut unmatched_count = 0usize;
    let mut offset_sum = 0.0_f64;
    let mut max_offset = 0.0_f64;

    for pt in track {
        let (px, py) = proj.to_xy(pt.lat, pt.lon);
        let mut best_dist = f64::INFINITY;
        let mut best_xy = (px, py);
        let mut best_ele = pt.ele;

        for s in 0..(ref_xy.len() - 1) {
            let (ax, ay) = ref_xy[s];
            let (bx, by) = ref_xy[s + 1];
            let (qx, qy, t, dist) = project_point_to_segment(px, py, ax, ay, bx, by);
            if dist < best_dist {
                best_dist = dist;
                best_xy = (qx, qy);
                if let (Some(e0), Some(e1)) = (reference[s].ele, reference[s + 1].ele) {
                    best_ele = Some(e0 + t * (e1 - e0));
                }
            }
        }

        let mut next = pt.clone();
        if best_dist <= max_snap_meters {
            let (lat, lon) = proj.to_latlon(best_xy.0, best_xy.1);
            next.lat = lat;
            next.lon = lon;
            if next.ele.is_none() {
                next.ele = best_ele;
            }
            snapped_count += 1;
            offset_sum += best_dist;
            if best_dist > max_offset {
                max_offset = best_dist;
            }
        } else {
            unmatched_count += 1;
        }
        out.push(next);
    }

    SnapResult {
        points: out,
        snapped_count,
        unmatched_count,
        avg_offset_meters: if snapped_count > 0 {
            offset_sum / (snapped_count as f64)
        } else {
            0.0
        },
        max_offset_meters: max_offset,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_obvious_gps_spike_and_null_island() {
        let pts = vec![
            RawTrackPoint { lat: 34.0000, lon: 108.9000, ele: Some(1000.0), time: Some(0), ..Default::default() },
            RawTrackPoint { lat: 0.0, lon: 0.0, ele: Some(0.0), time: Some(1000), ..Default::default() },
            RawTrackPoint { lat: 34.0001, lon: 108.9001, ele: Some(1002.0), time: Some(10_000), ..Default::default() },
            // Huge 5km jump in 5s
            RawTrackPoint { lat: 34.0450, lon: 108.9001, ele: Some(1002.0), time: Some(15_000), ..Default::default() },
            RawTrackPoint { lat: 34.0002, lon: 108.9002, ele: Some(1004.0), time: Some(20_000), ..Default::default() },
        ];
        let (clean, inv, spikes) = reject_spikes(&pts, &SpikeFilterConfig::default());
        assert_eq!(inv, 1);
        assert_eq!(spikes, 1);
        assert_eq!(clean.len(), 3);
    }

    #[test]
    fn kalman_reduces_lateral_jitter() {
        let mut noisy = Vec::new();
        for i in 0..60 {
            let jitter = if i % 2 == 0 { 0.00012 } else { -0.00012 }; // ~±11m jitter
            noisy.push(RawTrackPoint {
                lat: 34.0 + i as f64 * 0.00005,
                lon: 108.9 + jitter,
                ele: Some(1200.0 + i as f64 * 0.5 + if i % 2 == 0 { 4.0 } else { -4.0 }),
                time: Some(i as i64 * 3000),
                ..Default::default()
            });
        }
        let smoothed = kalman_filter_2d(&noisy, &KalmanConfig::default());
        assert_eq!(smoothed.len(), noisy.len());
        let raw_std: f64 = noisy.iter().map(|p| (p.lon - 108.9).powi(2)).sum();
        let filt_std: f64 = smoothed.iter().map(|p| (p.lon - 108.9).powi(2)).sum();
        assert!(filt_std < raw_std * 0.35, "expected significant jitter reduction: {filt_std} vs {raw_std}");
        // Steady-state (after initial warmup) should suppress lateral variance even further
        let raw_ss: f64 = noisy[10..].iter().map(|p| (p.lon - 108.9).powi(2)).sum();
        let filt_ss: f64 = smoothed[10..].iter().map(|p| (p.lon - 108.9).powi(2)).sum();
        assert!(filt_ss < raw_ss * 0.30, "expected strong steady-state reduction: {filt_ss} vs {raw_ss}");
    }

    #[test]
    fn snaps_track_onto_reference_line() {
        let ref_line = vec![
            RawTrackPoint { lat: 34.0000, lon: 108.9000, ele: Some(1000.0), ..Default::default() },
            RawTrackPoint { lat: 34.0100, lon: 108.9000, ele: Some(1100.0), ..Default::default() },
        ];
        let track = vec![
            RawTrackPoint { lat: 34.0050, lon: 108.9002, ..Default::default() }, // ~18m east
            RawTrackPoint { lat: 34.0050, lon: 108.9100, ..Default::default() }, // ~920m east (unmatched)
        ];
        let res = snap_track_to_polyline(&track, &ref_line, 50.0);
        assert_eq!(res.snapped_count, 1);
        assert_eq!(res.unmatched_count, 1);
        assert!((res.points[0].lon - 108.9000).abs() < 1e-6);
        assert!((res.points[1].lon - 108.9100).abs() < 1e-6);
    }

    #[test]
    fn savitzky_golay_preserves_linear_ramp() {
        let ramp: Vec<f64> = (0..20).map(|i| 1000.0 + i as f64 * 2.5).collect();
        let smoothed = smooth_elevation_savitzky_golay(&ramp, 7);
        for i in 3..17 {
            assert!((smoothed[i] - ramp[i]).abs() < 1e-6);
        }
    }
}
