//! 户外运动 GPS 轨迹实时/批量抗漂移滤波、分段非递归 Douglas-Peucker 抽稀与 Google Encoded Polyline 编解码引擎。
//!
//! ## 核心能力
//! 1. **四级抗漂移滤波管线 ([`TrackFilterPipeline`])**：
//!    - **第 1 级（精度门控与坐标纠偏）**：剔除 `accuracy_meters <= 0` 或 `> max_accuracy_meters`（默认 `30m`）及非法经纬度噪点，支持可选的坐标系实时转换（如硬件 `WGS84 -> GCJ02`）；
//!    - **第 2 级（瞬时速度防峡谷飞点）**：基于 Haversine 球面距离与时间差拦截超过 `max_speed_mps`（默认徒步/越野跑 `8.0 m/s`）的多径反射飞点，内置连续 `spike_confirm_window`（默认 `3` 点）重定位确认窗（防止出隧道后真位置漂移被永久锁死）；
//!    - **第 3 级（静止微抖动抑制）**：结合最小位移阈值（默认 `2.5m`）与步态传感器标志（无步态时阈值 `4.0m`），消除山顶休息/等红灯时的原地“毛线团”虚假里程；
//!    - **第 4 级（海拔滑动平均与爬升死区迟滞）**：5 点滑动平均消除气压/GPS 高程高频毛刺，配合 `2.0m` 死区迟滞（Deadband Hysteresis）精准核算累计爬升。
//! 2. **分段显式栈非递归 Douglas-Peucker 抽稀 ([`simplify_segmented_indices_dp`] / [`simplify_coords_dp`])**：
//!    - 按 `segment_index` 分段独立抽稀，基于显式栈迭代避免万级轨迹点递归 `StackOverflow`。
//! 3. **Google Encoded Polyline 高比压缩编解码 ([`encode_polyline_flat`] / [`decode_polyline_flat`])**：
//!    - 标准 `1e-5` 度精度（约 `1.1m` 分辨率）差分 ZigZag + 5-bit ASCII 编码，将 5 小时 1.8 万点轨迹从 `1.44 MB` 压缩至 `~1.7 KB`。

use std::collections::VecDeque;
use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

use crate::coord::{
    convert_coord, haversine_distance_meters, validate_coord, Coord, CoordinateSystem,
    EARTH_RADIUS_METERS,
};
use crate::error::QxgError;

const METERS_PER_DEGREE_LAT: f64 = (PI * EARTH_RADIUS_METERS) / 180.0;
const POLYLINE_PRECISION_SCALE: f64 = 1e5;

/// 户外轨迹抗漂移滤波器参数配置。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackFilterConfig {
    /// 最大允许水平定位精度误差（米），默认 `30.0`。
    pub max_accuracy_meters: f64,
    /// 最大允许瞬时移动速度（米/秒），默认 `8.0`（徒步/越野跑）。
    pub max_speed_mps: f64,
    /// 最小有效移动位移阈值（米），默认 `2.5`。
    pub min_displacement_meters: f64,
    /// 未检测到步态时的静止位移抑制阈值（米），默认 `4.0`。
    pub no_step_max_displacement_meters: f64,
    /// 海拔滑动平均窗口大小，默认 `5`。
    pub elevation_window_size: usize,
    /// 累计爬升死区迟滞阈值（米），默认 `2.0`。
    pub elevation_deadband_meters: f64,
    /// 速度尖峰重定位确认窗口点数，默认 `3`。
    pub spike_confirm_window: usize,
    /// 可选源坐标系（若与 `dst_coord_system` 不同则在入管线时自动转换）。
    pub src_coord_system: Option<CoordinateSystem>,
    /// 可选目标坐标系。
    pub dst_coord_system: Option<CoordinateSystem>,
}

impl Default for TrackFilterConfig {
    fn default() -> Self {
        Self {
            max_accuracy_meters: 30.0,
            max_speed_mps: 8.0,
            min_displacement_meters: 2.5,
            no_step_max_displacement_meters: 4.0,
            elevation_window_size: 5,
            elevation_deadband_meters: 2.0,
            spike_confirm_window: 3,
            src_coord_system: None,
            dst_coord_system: None,
        }
    }
}

/// 原始传感器采样轨迹点。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawTrackPoint {
    pub latitude: f64,
    pub longitude: f64,
    pub altitude: f64,
    #[serde(default)]
    pub speed_mps: f64,
    pub accuracy_meters: f64,
    pub timestamp_millis: i64,
    #[serde(default = "default_step_detected")]
    pub is_step_detected: bool,
    #[serde(default)]
    pub segment_index: i32,
}

const fn default_step_detected() -> bool {
    true
}

/// 经过抗漂移滤波后的有效轨迹点。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilteredTrackPoint {
    pub seq: i32,
    pub latitude: f64,
    pub longitude: f64,
    pub altitude: f64,
    pub speed_mps: f64,
    pub accuracy_meters: f64,
    pub timestamp_millis: i64,
    pub segment_index: i32,
    pub delta_distance_meters: f64,
    pub delta_elevation_gain_meters: f64,
    pub delta_moving_duration_millis: i64,
}

/// 轨迹点被滤波器拒绝的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RejectReason {
    InvalidCoordinateOrAccuracy,
    NonMonotonicTimestamp,
    CanyonMultipathSpike,
    StationaryDrift,
}

/// 单点滤波评估决策。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FilterDecision {
    Accepted(FilteredTrackPoint),
    Rejected(RejectReason),
}

/// 轨迹批量处理与归档结果摘要。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackProcessReport {
    pub total_evaluated_count: usize,
    pub accepted_count: usize,
    pub simplified_count: usize,
    pub rejected_accuracy_count: usize,
    pub rejected_timestamp_count: usize,
    pub rejected_spike_count: usize,
    pub rejected_stationary_count: usize,
    pub total_distance_meters: f64,
    pub elevation_gain_meters: f64,
    pub moving_duration_millis: i64,
    pub encoded_polyline: String,
    pub simplified_points: Vec<FilteredTrackPoint>,
}

/// 有状态四级抗漂移滤波管线。
#[derive(Debug, Clone)]
pub struct TrackFilterPipeline {
    config: TrackFilterConfig,
    last_accepted: Option<FilteredTrackPoint>,
    consecutive_spike_count: usize,
    last_spike_candidate: Option<RawTrackPoint>,
    altitude_window: VecDeque<f64>,
    elevation_baseline_meters: Option<f64>,
    next_seq: i32,
    pub total_evaluated_count: usize,
    pub accepted_count: usize,
    pub rejected_accuracy_count: usize,
    pub rejected_timestamp_count: usize,
    pub rejected_spike_count: usize,
    pub rejected_stationary_count: usize,
    pub total_distance_meters: f64,
    pub elevation_gain_meters: f64,
    pub moving_duration_millis: i64,
}

impl TrackFilterPipeline {
    pub fn new(config: TrackFilterConfig) -> Self {
        let win_cap = config.elevation_window_size.max(1);
        Self {
            config,
            last_accepted: None,
            consecutive_spike_count: 0,
            last_spike_candidate: None,
            altitude_window: VecDeque::with_capacity(win_cap),
            elevation_baseline_meters: None,
            next_seq: 1,
            total_evaluated_count: 0,
            accepted_count: 0,
            rejected_accuracy_count: 0,
            rejected_timestamp_count: 0,
            rejected_spike_count: 0,
            rejected_stationary_count: 0,
            total_distance_meters: 0.0,
            elevation_gain_meters: 0.0,
            moving_duration_millis: 0,
        }
    }

    /// 评估单个原始 GPS 点。
    pub fn evaluate(&mut self, mut raw: RawTrackPoint) -> FilterDecision {
        self.total_evaluated_count += 1;

        // 第 1 级：精度门控与坐标合法性检查
        if !self.is_coord_and_accuracy_valid(&raw) {
            self.rejected_accuracy_count += 1;
            return FilterDecision::Rejected(RejectReason::InvalidCoordinateOrAccuracy);
        }

        // 可选坐标系转换（如 WGS84 -> GCJ02）
        if let (Some(src), Some(dst)) = (self.config.src_coord_system, self.config.dst_coord_system)
        {
            if src != dst {
                if let Ok(converted) = convert_coord(raw.latitude, raw.longitude, src, dst) {
                    raw.latitude = converted.lat;
                    raw.longitude = converted.lng;
                }
            }
        }

        let Some(prev) = self.last_accepted else {
            return self.accept_segment_anchor(raw);
        };

        // 新分段起点锚定（如暂停后恢复录制）
        if prev.segment_index != raw.segment_index {
            if raw.timestamp_millis <= prev.timestamp_millis {
                self.rejected_timestamp_count += 1;
                return FilterDecision::Rejected(RejectReason::NonMonotonicTimestamp);
            }
            let gap_sec = (raw.timestamp_millis - prev.timestamp_millis) as f64 / 1000.0;
            if gap_sec > 0.0 {
                let jump_dist = haversine_distance_meters(
                    prev.latitude,
                    prev.longitude,
                    raw.latitude,
                    raw.longitude,
                )
                .unwrap_or(0.0);
                if jump_dist / gap_sec > self.config.max_speed_mps
                    && !self.is_confirmed_relocation(&raw)
                {
                    self.rejected_spike_count += 1;
                    return FilterDecision::Rejected(RejectReason::CanyonMultipathSpike);
                }
            }
            return self.accept_segment_anchor(raw);
        }

        // 时间戳单调递增检查
        let dt_millis = raw.timestamp_millis - prev.timestamp_millis;
        if dt_millis <= 0 {
            self.rejected_timestamp_count += 1;
            return FilterDecision::Rejected(RejectReason::NonMonotonicTimestamp);
        }

        let dt_sec = dt_millis as f64 / 1000.0;
        let delta_dist = haversine_distance_meters(
            prev.latitude,
            prev.longitude,
            raw.latitude,
            raw.longitude,
        )
        .unwrap_or(0.0);

        // 第 2 级：瞬时速度防峡谷飞点
        let inst_speed = delta_dist / dt_sec;
        if inst_speed > self.config.max_speed_mps {
            if !self.is_confirmed_relocation(&raw) {
                self.rejected_spike_count += 1;
                return FilterDecision::Rejected(RejectReason::CanyonMultipathSpike);
            }
        } else {
            self.consecutive_spike_count = 0;
            self.last_spike_candidate = None;
        }

        // 更新海拔滑动平均窗口（仅纳入通过精度与飞点校验的有效传感器点）
        let smoothed_alt = self.push_and_smooth_altitude(raw.altitude);

        // 第 3 级：静止微抖动抑制
        let is_stationary = delta_dist < self.config.min_displacement_meters
            || (!raw.is_step_detected && delta_dist < self.config.no_step_max_displacement_meters);
        if is_stationary {
            self.rejected_stationary_count += 1;
            return FilterDecision::Rejected(RejectReason::StationaryDrift);
        }

        // 第 4 级：基于死区迟滞计算有效累计爬升增量
        let delta_elev_gain = self.compute_elevation_gain_with_deadband(smoothed_alt);
        let effective_speed = if raw.speed_mps > 0.0 {
            raw.speed_mps
        } else {
            inst_speed
        };

        let pt = FilteredTrackPoint {
            seq: self.next_seq,
            latitude: raw.latitude,
            longitude: raw.longitude,
            altitude: smoothed_alt,
            speed_mps: effective_speed,
            accuracy_meters: raw.accuracy_meters,
            timestamp_millis: raw.timestamp_millis,
            segment_index: raw.segment_index,
            delta_distance_meters: delta_dist,
            delta_elevation_gain_meters: delta_elev_gain,
            delta_moving_duration_millis: dt_millis,
        };
        self.next_seq += 1;
        self.last_accepted = Some(pt);
        self.accepted_count += 1;
        self.total_distance_meters += delta_dist;
        self.elevation_gain_meters += delta_elev_gain;
        self.moving_duration_millis += dt_millis;

        FilterDecision::Accepted(pt)
    }

    fn accept_segment_anchor(&mut self, raw: RawTrackPoint) -> FilterDecision {
        let smoothed_alt = self.push_and_smooth_altitude(raw.altitude);
        if self.elevation_baseline_meters.is_none() {
            self.elevation_baseline_meters = Some(smoothed_alt);
        }
        let anchor = FilteredTrackPoint {
            seq: self.next_seq,
            latitude: raw.latitude,
            longitude: raw.longitude,
            altitude: smoothed_alt,
            speed_mps: raw.speed_mps,
            accuracy_meters: raw.accuracy_meters,
            timestamp_millis: raw.timestamp_millis,
            segment_index: raw.segment_index,
            delta_distance_meters: 0.0,
            delta_elevation_gain_meters: 0.0,
            delta_moving_duration_millis: 0,
        };
        self.next_seq += 1;
        self.last_accepted = Some(anchor);
        self.consecutive_spike_count = 0;
        self.last_spike_candidate = None;
        self.accepted_count += 1;
        FilterDecision::Accepted(anchor)
    }

    #[inline]
    fn is_coord_and_accuracy_valid(&self, raw: &RawTrackPoint) -> bool {
        if !raw.accuracy_meters.is_finite()
            || raw.accuracy_meters <= 0.0
            || raw.accuracy_meters > self.config.max_accuracy_meters
        {
            return false;
        }
        if !raw.altitude.is_finite() {
            return false;
        }
        validate_coord(raw.latitude, raw.longitude).is_ok()
    }

    fn is_confirmed_relocation(&mut self, candidate: &RawTrackPoint) -> bool {
        let Some(prev_spike) = self.last_spike_candidate else {
            self.consecutive_spike_count = 1;
            self.last_spike_candidate = Some(*candidate);
            return false;
        };
        let dt_sec = (candidate.timestamp_millis - prev_spike.timestamp_millis) as f64 / 1000.0;
        if dt_sec <= 0.0 {
            self.consecutive_spike_count = 1;
            self.last_spike_candidate = Some(*candidate);
            return false;
        }
        let dist = haversine_distance_meters(
            prev_spike.latitude,
            prev_spike.longitude,
            candidate.latitude,
            candidate.longitude,
        )
        .unwrap_or(f64::INFINITY);
        if dist / dt_sec <= self.config.max_speed_mps {
            self.consecutive_spike_count += 1;
            self.last_spike_candidate = Some(*candidate);
            self.consecutive_spike_count >= self.config.spike_confirm_window
        } else {
            self.consecutive_spike_count = 1;
            self.last_spike_candidate = Some(*candidate);
            false
        }
    }

    fn push_and_smooth_altitude(&mut self, raw_alt: f64) -> f64 {
        let win_size = self.config.elevation_window_size.max(1);
        if self.altitude_window.len() >= win_size {
            self.altitude_window.pop_front();
        }
        self.altitude_window.push_back(raw_alt);
        let sum: f64 = self.altitude_window.iter().sum();
        sum / (self.altitude_window.len() as f64)
    }

    fn compute_elevation_gain_with_deadband(&mut self, smoothed_alt: f64) -> f64 {
        let Some(baseline) = self.elevation_baseline_meters else {
            self.elevation_baseline_meters = Some(smoothed_alt);
            return 0.0;
        };
        let diff = smoothed_alt - baseline;
        if diff >= self.config.elevation_deadband_meters {
            self.elevation_baseline_meters = Some(smoothed_alt);
            diff
        } else if diff <= -self.config.elevation_deadband_meters {
            self.elevation_baseline_meters = Some(smoothed_alt);
            0.0
        } else {
            0.0
        }
    }
}

/// 在局部切平面（等距圆柱投影米制坐标）计算点 `P(pt_lat, pt_lng)` 到弦线段 `AB` 的垂直距离（米）。
#[inline]
pub fn perpendicular_distance_meters(
    start_lat: f64,
    start_lng: f64,
    end_lat: f64,
    end_lng: f64,
    pt_lat: f64,
    pt_lng: f64,
) -> f64 {
    let mid_lat_rad = ((start_lat + end_lat) * 0.5).to_radians();
    let meters_per_deg_lng = METERS_PER_DEGREE_LAT * mid_lat_rad.cos();

    let bx = (end_lng - start_lng) * meters_per_deg_lng;
    let by = (end_lat - start_lat) * METERS_PER_DEGREE_LAT;

    let px = (pt_lng - start_lng) * meters_per_deg_lng;
    let py = (pt_lat - start_lat) * METERS_PER_DEGREE_LAT;

    let seg_len_sq = bx * bx + by * by;
    if seg_len_sq <= 1e-12 {
        return px.hypot(py);
    }

    let proj = ((px * bx + py * by) / seg_len_sq).clamp(0.0, 1.0);
    let closest_x = proj * bx;
    let closest_y = proj * by;
    (px - closest_x).hypot(py - closest_y)
}

/// 按 `segment_indices` 分段执行非递归显式栈 Douglas-Peucker 轨迹抽稀，返回保留点的升序下标列表。
///
/// - `flat_lat_lng`: 长度为 `2 * n` 的交错数组 `[lat0, lng0, lat1, lng1, ...]`
/// - `segment_indices`: 长度为 `n` 的分段标识数组（若为空切片则视为同一分段）
/// - `tolerance_meters`: 弦线最大允许垂直偏离阈值（米，如 `2.0`）
pub fn simplify_segmented_indices_dp(
    flat_lat_lng: &[f64],
    segment_indices: &[i32],
    tolerance_meters: f64,
) -> Result<Vec<usize>, QxgError> {
    if !flat_lat_lng.len().is_multiple_of(2) {
        return Err(QxgError::InvalidArg(format!(
            "flat_lat_lng 长度必须为偶数, 实际为 {}",
            flat_lat_lng.len()
        )));
    }
    let n = flat_lat_lng.len() / 2;
    if !segment_indices.is_empty() && segment_indices.len() != n {
        return Err(QxgError::InvalidArg(format!(
            "segment_indices 长度 ({}) 与坐标点数量 ({n}) 不一致",
            segment_indices.len()
        )));
    }
    for i in 0..n {
        validate_coord(flat_lat_lng[i * 2], flat_lat_lng[i * 2 + 1])?;
    }
    if n <= 2 || tolerance_meters <= 0.0 || !tolerance_meters.is_finite() {
        return Ok((0..n).collect());
    }

    let mut keep = vec![false; n];
    let mut stack: Vec<(usize, usize)> = Vec::with_capacity(64);

    if segment_indices.is_empty() {
        simplify_range_into(flat_lat_lng, 0, n - 1, tolerance_meters, &mut keep, &mut stack);
    } else {
        // 按相同 segment_index 聚合（兼容非连续或连续分段，保持与 Kotlin groupBy 一致）
        let mut seg_order: Vec<i32> = Vec::new();
        let mut seg_groups: Vec<(i32, Vec<usize>)> = Vec::new();
        for (idx, &seg) in segment_indices.iter().enumerate() {
            if let Some(pos) = seg_order.iter().position(|&s| s == seg) {
                seg_groups[pos].1.push(idx);
            } else {
                seg_order.push(seg);
                seg_groups.push((seg, vec![idx]));
            }
        }

        for (_seg, indices) in seg_groups {
            let m = indices.len();
            if m <= 2 {
                for idx in indices {
                    keep[idx] = true;
                }
                continue;
            }
            keep[indices[0]] = true;
            keep[indices[m - 1]] = true;
            stack.clear();
            stack.push((0, m - 1));

            while let Some((start_pos, end_pos)) = stack.pop() {
                if end_pos - start_pos <= 1 {
                    continue;
                }
                let start_idx = indices[start_pos];
                let end_idx = indices[end_pos];
                let s_lat = flat_lat_lng[start_idx * 2];
                let s_lng = flat_lat_lng[start_idx * 2 + 1];
                let e_lat = flat_lat_lng[end_idx * 2];
                let e_lng = flat_lat_lng[end_idx * 2 + 1];

                let mut max_dist = -1.0;
                let mut max_pos = 0usize;

                for (pos, &pt_idx) in indices.iter().enumerate().take(end_pos).skip(start_pos + 1) {
                    let d = perpendicular_distance_meters(
                        s_lat,
                        s_lng,
                        e_lat,
                        e_lng,
                        flat_lat_lng[pt_idx * 2],
                        flat_lat_lng[pt_idx * 2 + 1],
                    );
                    if d > max_dist {
                        max_dist = d;
                        max_pos = pos;
                    }
                }

                if max_dist > tolerance_meters {
                    keep[indices[max_pos]] = true;
                    stack.push((start_pos, max_pos));
                    stack.push((max_pos, end_pos));
                }
            }
        }
    }

    let mut result = Vec::with_capacity(n / 4 + 8);
    for (i, &k) in keep.iter().enumerate() {
        if k {
            result.push(i);
        }
    }
    Ok(result)
}

fn simplify_range_into(
    flat_lat_lng: &[f64],
    first: usize,
    last: usize,
    tolerance_meters: f64,
    keep: &mut [bool],
    stack: &mut Vec<(usize, usize)>,
) {
    if last <= first {
        keep[first] = true;
        return;
    }
    keep[first] = true;
    keep[last] = true;
    if last - first <= 1 {
        return;
    }
    stack.clear();
    stack.push((first, last));

    while let Some((start_idx, end_idx)) = stack.pop() {
        if end_idx - start_idx <= 1 {
            continue;
        }
        let s_lat = flat_lat_lng[start_idx * 2];
        let s_lng = flat_lat_lng[start_idx * 2 + 1];
        let e_lat = flat_lat_lng[end_idx * 2];
        let e_lng = flat_lat_lng[end_idx * 2 + 1];

        let mut max_dist = -1.0;
        let mut max_idx = start_idx;

        for i in (start_idx + 1)..end_idx {
            let d = perpendicular_distance_meters(
                s_lat,
                s_lng,
                e_lat,
                e_lng,
                flat_lat_lng[i * 2],
                flat_lat_lng[i * 2 + 1],
            );
            if d > max_dist {
                max_dist = d;
                max_idx = i;
            }
        }

        if max_dist > tolerance_meters {
            keep[max_idx] = true;
            stack.push((start_idx, max_idx));
            stack.push((max_idx, end_idx));
        }
    }
}

/// 对平铺经纬度数组 `[lat0, lng0, lat1, lng1, ...]` 执行非递归 Douglas-Peucker 抽稀，返回抽稀后的平铺数组。
pub fn simplify_coords_dp(
    flat_lat_lng: &[f64],
    tolerance_meters: f64,
) -> Result<Vec<f64>, QxgError> {
    let indices = simplify_segmented_indices_dp(flat_lat_lng, &[], tolerance_meters)?;
    let mut out = Vec::with_capacity(indices.len() * 2);
    for idx in indices {
        out.push(flat_lat_lng[idx * 2]);
        out.push(flat_lat_lng[idx * 2 + 1]);
    }
    Ok(out)
}

/// 将平铺经纬度数组 `[lat0, lng0, lat1, lng1, ...]` 编码为标准 Google Encoded Polyline 字符串（`1e-5` 度精度）。
pub fn encode_polyline_flat(flat_lat_lng: &[f64]) -> Result<String, QxgError> {
    if !flat_lat_lng.len().is_multiple_of(2) {
        return Err(QxgError::InvalidArg(format!(
            "flat_lat_lng 长度必须为偶数, 实际为 {}",
            flat_lat_lng.len()
        )));
    }
    let n = flat_lat_lng.len() / 2;
    if n == 0 {
        return Ok(String::new());
    }

    let mut out = String::with_capacity(n * 8);
    let mut last_lat_e5 = 0i64;
    let mut last_lng_e5 = 0i64;

    for i in 0..n {
        let lat = flat_lat_lng[i * 2];
        let lng = flat_lat_lng[i * 2 + 1];
        validate_coord(lat, lng)?;

        let lat_e5 = (lat * POLYLINE_PRECISION_SCALE).round() as i64;
        let lng_e5 = (lng * POLYLINE_PRECISION_SCALE).round() as i64;

        encode_signed_value(lat_e5 - last_lat_e5, &mut out);
        encode_signed_value(lng_e5 - last_lng_e5, &mut out);

        last_lat_e5 = lat_e5;
        last_lng_e5 = lng_e5;
    }

    Ok(out)
}

/// 将 [`Coord`] 切片编码为 Google Encoded Polyline 字符串。
pub fn encode_polyline(coords: &[Coord]) -> Result<String, QxgError> {
    let mut flat = Vec::with_capacity(coords.len() * 2);
    for c in coords {
        flat.push(c.lat);
        flat.push(c.lng);
    }
    encode_polyline_flat(&flat)
}

/// 解码标准 Google Encoded Polyline 字符串，返回平铺经纬度数组 `[lat0, lng0, lat1, lng1, ...]`。
pub fn decode_polyline_flat(encoded: &str) -> Result<Vec<f64>, QxgError> {
    if encoded.is_empty() {
        return Ok(Vec::new());
    }
    let bytes = encoded.as_bytes();
    let len = bytes.len();
    let mut index = 0usize;
    let mut lat_e5 = 0i64;
    let mut lng_e5 = 0i64;
    let mut out = Vec::with_capacity((len / 4) * 2);

    while index < len {
        let d_lat = decode_next_signed(bytes, &mut index, "latitude")?;
        if index >= len {
            return Err(QxgError::InvalidArg(
                "非法的 Encoded Polyline 字符串: 缺少配对的经度字段".to_string(),
            ));
        }
        let d_lng = decode_next_signed(bytes, &mut index, "longitude")?;

        lat_e5 = lat_e5.saturating_add(d_lat);
        lng_e5 = lng_e5.saturating_add(d_lng);

        let lat = (lat_e5 as f64) / POLYLINE_PRECISION_SCALE;
        let lng = (lng_e5 as f64) / POLYLINE_PRECISION_SCALE;
        validate_coord(lat, lng)?;
        out.push(lat);
        out.push(lng);
    }

    Ok(out)
}

/// 解码标准 Google Encoded Polyline 字符串为 [`Coord`] 列表。
pub fn decode_polyline(encoded: &str) -> Result<Vec<Coord>, QxgError> {
    let flat = decode_polyline_flat(encoded)?;
    let mut out = Vec::with_capacity(flat.len() / 2);
    for chunk in flat.as_chunks::<2>().0 {
        out.push(Coord {
            lat: chunk[0],
            lng: chunk[1],
        });
    }
    Ok(out)
}

#[inline]
fn encode_signed_value(value: i64, out: &mut String) {
    let mut v: u64 = if value < 0 {
        !((value << 1) as u64)
    } else {
        (value << 1) as u64
    };
    while v >= 0x20 {
        let ch = ((0x20 | (v & 0x1f)) + 63) as u8 as char;
        out.push(ch);
        v >>= 5;
    }
    out.push(((v + 63) as u8) as char);
}

#[inline]
fn decode_next_signed(
    bytes: &[u8],
    index: &mut usize,
    field_name: &str,
) -> Result<i64, QxgError> {
    let mut result: u64 = 0;
    let mut shift: u32 = 0;
    loop {
        if *index >= bytes.len() {
            return Err(QxgError::InvalidArg(format!(
                "非法的 Encoded Polyline 字符串: {field_name} 未正常结束"
            )));
        }
        let raw_byte = bytes[*index];
        *index += 1;
        if !(63..=126).contains(&raw_byte) {
            return Err(QxgError::InvalidArg(format!(
                "非法的 Encoded Polyline 字符 byte={raw_byte}"
            )));
        }
        if shift >= 60 {
            return Err(QxgError::InvalidArg(format!(
                "Encoded Polyline {field_name} 数值溢出"
            )));
        }
        let b = (raw_byte - 63) as u64;
        result |= (b & 0x1f) << shift;
        shift += 5;
        if b < 0x20 {
            break;
        }
    }
    let signed = if (result & 1) != 0 {
        !((result >> 1) as i64)
    } else {
        (result >> 1) as i64
    };
    Ok(signed)
}

/// 一站式处理原始轨迹点列表（四级抗漂移滤波 -> 分段 Douglas-Peucker 抽稀 -> Google Encoded Polyline 归档）。
pub fn process_track_points(
    raw_points: &[RawTrackPoint],
    config: TrackFilterConfig,
    tolerance_meters: f64,
) -> Result<TrackProcessReport, QxgError> {
    let mut pipeline = TrackFilterPipeline::new(config);
    let mut accepted = Vec::with_capacity(raw_points.len() / 2 + 16);

    for &raw in raw_points {
        if let FilterDecision::Accepted(pt) = pipeline.evaluate(raw) {
            accepted.push(pt);
        }
    }

    let mut flat = Vec::with_capacity(accepted.len() * 2);
    let mut segs = Vec::with_capacity(accepted.len());
    for pt in &accepted {
        flat.push(pt.latitude);
        flat.push(pt.longitude);
        segs.push(pt.segment_index);
    }

    let kept_indices = simplify_segmented_indices_dp(&flat, &segs, tolerance_meters)?;
    let mut simplified_points = Vec::with_capacity(kept_indices.len());
    let mut simplified_flat = Vec::with_capacity(kept_indices.len() * 2);
    for idx in kept_indices {
        let pt = accepted[idx];
        simplified_points.push(pt);
        simplified_flat.push(pt.latitude);
        simplified_flat.push(pt.longitude);
    }

    let encoded_polyline = encode_polyline_flat(&simplified_flat)?;

    Ok(TrackProcessReport {
        total_evaluated_count: pipeline.total_evaluated_count,
        accepted_count: pipeline.accepted_count,
        simplified_count: simplified_points.len(),
        rejected_accuracy_count: pipeline.rejected_accuracy_count,
        rejected_timestamp_count: pipeline.rejected_timestamp_count,
        rejected_spike_count: pipeline.rejected_spike_count,
        rejected_stationary_count: pipeline.rejected_stationary_count,
        total_distance_meters: pipeline.total_distance_meters,
        elevation_gain_meters: pipeline.elevation_gain_meters,
        moving_duration_millis: pipeline.moving_duration_millis,
        encoded_polyline,
        simplified_points,
    })
}

/// JSON 接口：输入 `RawTrackPoint` 数组 JSON 字符串与抽稀阈值，输出 `TrackProcessReport` JSON 字符串。
pub fn process_track_json(
    raw_points_json: &str,
    tolerance_meters: f64,
) -> Result<String, QxgError> {
    let raw_points: Vec<RawTrackPoint> = serde_json::from_str(raw_points_json)
        .map_err(|e| QxgError::Serialization(e.to_string()))?;
    let report = process_track_points(&raw_points, TrackFilterConfig::default(), tolerance_meters)?;
    serde_json::to_string(&report).map_err(|e| QxgError::Serialization(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_polyline_roundtrip() {
        let flat = vec![
            38.5, -120.2, 40.7, -120.95, 43.252, -126.453, 30.657401, 104.065861,
        ];
        let encoded = encode_polyline_flat(&flat).unwrap();
        assert!(!encoded.is_empty());
        let decoded = decode_polyline_flat(&encoded).unwrap();
        assert_eq!(decoded.len(), flat.len());
        for (a, b) in flat.iter().zip(decoded.iter()) {
            assert!((a - b).abs() <= 1e-5, "a={a}, b={b}");
        }
    }

    #[test]
    fn test_5_hour_18000_points_outdoor_hike_simulation_in_rust() {
        const TOTAL_POINTS: usize = 18_000;
        const LUNCH_START: usize = 7_200;
        const LUNCH_END: usize = 9_000;
        const BASE_LAT: f64 = 30.250000;
        const BASE_LNG: f64 = 120.150000;
        const BASE_ALT: f64 = 200.0;
        const TARGET_CLIMB: f64 = 600.0;

        let spike_seconds: [usize; 15] = [
            600, 1250, 1980, 2640, 3310, 4120, 5050, 6100, 9650, 10820, 11900, 13100, 14450,
            15800, 17100,
        ];

        let meters_per_deg_lat = (PI * 6_371_000.0) / 180.0;
        let meters_per_deg_lng = meters_per_deg_lat * BASE_LAT.to_radians().cos();

        let mut true_lat = BASE_LAT;
        let mut true_lng = BASE_LNG;
        let mut true_dist = 0.0;
        let mut moving_step = 0usize;
        let total_moving_seconds = TOTAL_POINTS - (LUNCH_END - LUNCH_START) - spike_seconds.len();

        let mut raw_points = Vec::with_capacity(TOTAL_POINTS);
        let start_ts = 1_761_800_000_000i64;

        for sec in 0..TOTAL_POINTS {
            let ts = start_ts + (sec as i64) * 1000;
            let is_lunch = (LUNCH_START..LUNCH_END).contains(&sec);
            let is_spike = spike_seconds.contains(&sec);

            if !is_lunch && !is_spike {
                moving_step += 1;
                let leg = (moving_step / 300) % 4;
                let bearing_deg: f64 = match leg {
                    0 => 35.0,
                    1 => 75.0,
                    2 => 20.0,
                    _ => 110.0,
                };
                let step_meters = 1.20037;
                let rad = bearing_deg.to_radians();
                let next_lat = true_lat + (step_meters * rad.cos()) / meters_per_deg_lat;
                let next_lng = true_lng + (step_meters * rad.sin()) / meters_per_deg_lng;
                if moving_step > 1 {
                    true_dist +=
                        haversine_distance_meters(true_lat, true_lng, next_lat, next_lng).unwrap();
                }
                true_lat = next_lat;
                true_lng = next_lng;
            }

            let progress =
                (moving_step as f64 / total_moving_seconds.max(1) as f64).clamp(0.0, 1.0);
            let true_alt = BASE_ALT + TARGET_CLIMB * progress;
            let alt_noise = ((sec as f64) * 1.7).sin() * 0.65 + ((sec as f64) * 0.43).cos() * 0.35;

            let (obs_lat, obs_lng, is_step) = if is_spike {
                let jump = 420.0 + ((sec % 7) as f64) * 63.0;
                (
                    true_lat + jump / meters_per_deg_lat,
                    true_lng - jump / meters_per_deg_lng,
                    true,
                )
            } else if is_lunch {
                let r = 0.8 + 0.6 * ((sec as f64) * 0.91).sin().abs();
                let a = (sec as f64) * 2.39996;
                (
                    true_lat + (r * a.cos()) / meters_per_deg_lat,
                    true_lng + (r * a.sin()) / meters_per_deg_lng,
                    false,
                )
            } else {
                (true_lat, true_lng, true)
            };

            raw_points.push(RawTrackPoint {
                latitude: obs_lat,
                longitude: obs_lng,
                altitude: true_alt + alt_noise,
                speed_mps: if is_lunch { 0.0 } else { 1.2 },
                accuracy_meters: if is_lunch { 12.0 } else { 6.0 },
                timestamp_millis: ts,
                is_step_detected: is_step,
                segment_index: 0,
            });
        }

        let t0 = std::time::Instant::now();
        let report = process_track_points(&raw_points, TrackFilterConfig::default(), 2.0).unwrap();
        let elapsed = t0.elapsed();
        println!(
            "Rust 18,000 points full pipeline elapsed: {:?}, accepted={}, simplified={}, polyline_bytes={}",
            elapsed,
            report.accepted_count,
            report.simplified_count,
            report.encoded_polyline.len()
        );

        assert_eq!(report.rejected_spike_count, 15);
        assert!(report.rejected_stationary_count >= 1800);
        let dist_err_ratio = (report.total_distance_meters - true_dist).abs() / true_dist;
        assert!(dist_err_ratio < 0.015, "dist_err_ratio={dist_err_ratio}");
        let elev_err_ratio = (report.elevation_gain_meters - TARGET_CLIMB).abs() / TARGET_CLIMB;
        assert!(elev_err_ratio < 0.03, "elev_err_ratio={elev_err_ratio}");
        assert!(report.encoded_polyline.len() < 4_000);
    }
}
