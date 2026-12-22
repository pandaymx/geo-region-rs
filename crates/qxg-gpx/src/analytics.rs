//! Track analytics: hysteresis elevation gain/loss, gradient segmentation, moving time,
//! climb categorization (HC / Cat 1-4 + Fiets score), and difficulty scoring.

use crate::filter::{
    kalman_filter_2d, reject_spikes, smooth_elevation_moving_avg, smooth_elevation_savitzky_golay,
    ElevationSmoothMethod, KalmanConfig, SpikeFilterConfig,
};
use crate::geo::{compute_bounds, haversine_meters, nearest_point_index};
use crate::model::{
    AnalyzedPoint, AnalyzedRoute, ClimbCategory, ClimbSegment, ElevationProfileSample,
    FilterDiagnostics, GradeBucketStat, GradeSegment, RawTrack, RouteMeta, RouteStats, SportType,
    Waypoint, WaypointKind,
};
use crate::simplify::{douglas_peucker, SimplifyConfig};
use crate::time::format_date_dot;

#[derive(Debug, Clone)]
pub struct AnalyzeOptions {
    pub sport: Option<SportType>,
    pub reject_spikes: bool,
    pub apply_kalman: bool,
    pub kalman: KalmanConfig,
    pub smooth_method: ElevationSmoothMethod,
    pub smooth_window_meters: f64,
    pub sg_window_size: usize,
    pub hysteresis_meters: f64,
    pub grade_span_meters: f64,
    pub simplify_tolerance_meters: Option<f64>,
    pub max_profile_samples: usize,
}

impl Default for AnalyzeOptions {
    fn default() -> Self {
        Self {
            sport: None,
            reject_spikes: true,
            apply_kalman: false,
            kalman: KalmanConfig::default(),
            smooth_method: ElevationSmoothMethod::SavitzkyGolay,
            smooth_window_meters: 140.0,
            sg_window_size: 7,
            hysteresis_meters: 3.0,
            grade_span_meters: 90.0,
            simplify_tolerance_meters: None,
            max_profile_samples: 180,
        }
    }
}

pub struct GradeBucketDef {
    pub id: &'static str,
    pub label: &'static str,
    pub range_label: &'static str,
    pub min: f64,
    pub max: f64,
    pub color: &'static str,
}

/// Classic six-bucket outdoor grade classification.
pub const GRADE_BUCKETS: &[GradeBucketDef] = &[
    GradeBucketDef { id: "downhill", label: "下坡", range_label: "<-3%", min: f64::NEG_INFINITY, max: -3.0, color: "#38BDF8" },
    GradeBucketDef { id: "flat", label: "平缓", range_label: "-3~2%", min: -3.0, max: 2.0, color: "#22C55E" },
    GradeBucketDef { id: "mild", label: "缓坡", range_label: "2~5%", min: 2.0, max: 5.0, color: "#84CC16" },
    GradeBucketDef { id: "moderate", label: "中坡", range_label: "5~8%", min: 5.0, max: 8.0, color: "#F97316" },
    GradeBucketDef { id: "steep", label: "陡坡", range_label: "8~12%", min: 8.0, max: 12.0, color: "#EF4444" },
    GradeBucketDef { id: "extreme", label: "绝望坡", range_label: ">12%", min: 12.0, max: f64::INFINITY, color: "#E41C5A" },
];

pub fn bucket_for_grade(grade_pct: f64) -> &'static GradeBucketDef {
    for b in GRADE_BUCKETS {
        if grade_pct >= b.min && grade_pct < b.max {
            return b;
        }
    }
    &GRADE_BUCKETS[GRADE_BUCKETS.len() - 1]
}

/// Classic Strava/cycling climb categorization (`HC` / `Cat 1–4`).
pub fn classify_climb_score(score: f64) -> Option<ClimbCategory> {
    if score >= 80_000.0 {
        Some(ClimbCategory::HC)
    } else if score >= 64_000.0 {
        Some(ClimbCategory::Cat1)
    } else if score >= 32_000.0 {
        Some(ClimbCategory::Cat2)
    } else if score >= 16_000.0 {
        Some(ClimbCategory::Cat3)
    } else if score >= 6_500.0 {
        Some(ClimbCategory::Cat4)
    } else {
        None
    }
}

/// Computes cumulative ascent and descent using a hysteresis deadband state machine.
/// Avoids inflating elevation gain from small GPS vertical oscillations.
pub fn compute_hysteresis_gain_loss(eles: &[f64], threshold_meters: f64) -> (f64, f64) {
    if eles.len() < 2 {
        return (0.0, 0.0);
    }
    let thresh = threshold_meters.max(0.0);
    if thresh == 0.0 {
        let mut gain = 0.0;
        let mut loss = 0.0;
        for w in eles.windows(2) {
            let d = w[1] - w[0];
            if d > 0.0 {
                gain += d;
            } else {
                loss += -d;
            }
        }
        return (gain, loss);
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Dir {
        Flat,
        Rising,
        Falling,
    }

    let mut dir = Dir::Flat;
    let mut anchor = eles[0];
    let mut extreme = eles[0];
    let mut gain = 0.0_f64;
    let mut loss = 0.0_f64;

    for &e in &eles[1..] {
        match dir {
            Dir::Flat => {
                if e - anchor >= thresh {
                    dir = Dir::Rising;
                    extreme = e;
                } else if anchor - e >= thresh {
                    dir = Dir::Falling;
                    extreme = e;
                }
            }
            Dir::Rising => {
                if e >= extreme {
                    extreme = e;
                } else if extreme - e >= thresh {
                    gain += extreme - anchor;
                    anchor = extreme;
                    extreme = e;
                    dir = Dir::Falling;
                }
            }
            Dir::Falling => {
                if e <= extreme {
                    extreme = e;
                } else if e - extreme >= thresh {
                    loss += anchor - extreme;
                    anchor = extreme;
                    extreme = e;
                    dir = Dir::Rising;
                }
            }
        }
    }

    // Flush trailing confirmed swing
    match dir {
        Dir::Rising if extreme > anchor => gain += extreme - anchor,
        Dir::Falling if anchor > extreme => loss += anchor - extreme,
        _ => {}
    }

    (gain, loss)
}

fn compute_smoothed_grades(eles: &[f64], cum_dist: &[f64], span_meters: f64) -> Vec<f64> {
    let n = eles.len();
    let mut grades = vec![0.0; n];
    if n < 2 {
        return grades;
    }
    let half = (span_meters * 0.5).max(5.0);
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
        // For sparse tracks (point spacing > half window), fall back to immediate neighbor span
        let mut l = left;
        let mut r = right;
        if cum_dist[r] - cum_dist[l] < 8.0 {
            if l > 0 {
                l = i - 1;
            }
            if r + 1 < n {
                r = i + 1;
            }
        }
        let run = cum_dist[r] - cum_dist[l];
        if run >= 8.0 {
            let rise = eles[r] - eles[l];
            grades[i] = ((rise / run) * 100.0).clamp(-35.0, 35.0);
        } else if i > 0 {
            grades[i] = grades[i - 1];
        }
    }
    grades
}

pub fn detect_climbs(points: &[AnalyzedPoint]) -> Vec<ClimbSegment> {
    let n = points.len();
    if n < 10 {
        return Vec::new();
    }

    let mut raw_intervals: Vec<(usize, usize)> = Vec::new();
    let mut in_climb = false;
    let mut start = 0usize;
    for i in 1..n {
        let ascending = points[i].grade >= 1.2 || points[i].ele > points[i - 1].ele + 0.35;
        if ascending && !in_climb {
            in_climb = true;
            start = i - 1;
        } else if !ascending && in_climb {
            in_climb = false;
            raw_intervals.push((start, i - 1));
        }
    }
    if in_climb {
        raw_intervals.push((start, n - 1));
    }

    let mut merged: Vec<(usize, usize)> = Vec::new();
    for seg in raw_intervals {
        if let Some(prev) = merged.last_mut() {
            let gap_dist = points[seg.0].dist_meters - points[prev.1].dist_meters;
            let ele_drop = points[prev.1].ele - points[seg.0].ele;
            if gap_dist <= 420.0 && ele_drop < 22.0 {
                prev.1 = seg.1;
                continue;
            }
        }
        merged.push(seg);
    }

    let mut climbs = Vec::new();
    let mut counter = 1usize;

    for (seg_s, seg_e) in merged {
        let mut best_start = seg_s;
        let mut min_ele = points[best_start].ele;
        let search_end = (seg_s + ((seg_e - seg_s) / 4)).min(seg_e);
        for (i, p) in points.iter().enumerate().take(search_end + 1).skip(seg_s) {
            if p.ele < min_ele {
                min_ele = p.ele;
                best_start = i;
            }
        }

        let mut best_end = seg_e;
        let mut max_ele = points[best_start].ele;
        for (i, p) in points.iter().enumerate().take(seg_e + 1).skip(best_start) {
            if p.ele >= max_ele {
                max_ele = p.ele;
                best_end = i;
            }
        }

        if best_end <= best_start {
            continue;
        }
        let length_m = points[best_end].dist_meters - points[best_start].dist_meters;
        let gain_m = points[best_end].ele - points[best_start].ele;
        if length_m < 500.0 || gain_m < 35.0 {
            continue;
        }
        let avg_grade = (gain_m / length_m) * 100.0;
        if avg_grade < 2.8 {
            continue;
        }
        let score = length_m * avg_grade * 0.85;
        let category = classify_climb_score(score).or(
            if gain_m >= 50.0 && length_m >= 700.0 && avg_grade >= 3.2 {
                Some(ClimbCategory::Cat4)
            } else {
                None
            },
        );
        let Some(category) = category else { continue };

        let fiets_score = compute_fiets_score(length_m, gain_m, max_ele);
        let max_grade = points[best_start..=best_end]
            .iter()
            .map(|p| p.grade)
            .fold(0.0_f64, f64::max)
            .min(35.0);

        climbs.push(ClimbSegment {
            id: format!("climb-{counter}"),
            name: format!("爬坡段 #{counter}"),
            category,
            start_index: best_start,
            end_index: best_end,
            start_dist_meters: points[best_start].dist_meters,
            end_dist_meters: points[best_end].dist_meters,
            length_meters: length_m,
            gain_meters: gain_m,
            avg_grade,
            max_grade,
            start_ele: points[best_start].ele,
            end_ele: points[best_end].ele,
            score,
            fiets_score,
        });
        counter += 1;
    }

    // Fallback: capture longest positive rise if strict thresholds skipped it
    if climbs.is_empty() {
        let mut min_idx = 0usize;
        let mut max_rise = 0.0_f64;
        let mut best_s = 0usize;
        let mut best_e = 0usize;
        for i in 1..n {
            if points[i].ele < points[min_idx].ele {
                min_idx = i;
            }
            let rise = points[i].ele - points[min_idx].ele;
            if rise > max_rise {
                max_rise = rise;
                best_s = min_idx;
                best_e = i;
            }
        }
        let len = points[best_e].dist_meters - points[best_s].dist_meters;
        if len >= 500.0 && max_rise >= 35.0 {
            let avg_g = (max_rise / len) * 100.0;
            if avg_g >= 2.5 {
                let score = len * avg_g * 0.85;
                let max_ele = points[best_e].ele;
                let max_g = points[best_s..=best_e]
                    .iter()
                    .map(|p| p.grade)
                    .fold(avg_g, f64::max)
                    .min(35.0);
                climbs.push(ClimbSegment {
                    id: "climb-1".to_string(),
                    name: "爬坡段 #1".to_string(),
                    category: classify_climb_score(score).unwrap_or(ClimbCategory::Cat4),
                    start_index: best_s,
                    end_index: best_e,
                    start_dist_meters: points[best_s].dist_meters,
                    end_dist_meters: points[best_e].dist_meters,
                    length_meters: len,
                    gain_meters: max_rise,
                    avg_grade: avg_g,
                    max_grade: max_g,
                    start_ele: points[best_s].ele,
                    end_ele: points[best_e].ele,
                    score,
                    fiets_score: compute_fiets_score(len, max_rise, max_ele),
                });
            }
        }
    }

    climbs
}

/// Fiets climb index: `H^2 / (10 * L) + altitude_bonus` (H=gain m, L=length m).
pub fn compute_fiets_score(length_meters: f64, gain_meters: f64, top_ele_meters: f64) -> f64 {
    if length_meters <= 0.0 || gain_meters <= 0.0 {
        return 0.0;
    }
    let base = (gain_meters * gain_meters) / (length_meters * 10.0);
    let alt_bonus = if top_ele_meters > 1000.0 {
        (top_ele_meters - 1000.0) / 1000.0
    } else {
        0.0
    };
    base + alt_bonus
}

fn estimate_moving_time_sec(distance_m: f64, gain_m: f64, sport: SportType) -> f64 {
    let dist_km = distance_m / 1000.0;
    match sport {
        SportType::Hiking => (dist_km / 3.8 + gain_m / 450.0) * 3600.0,
        SportType::TrailRunning => (dist_km / 7.2 + gain_m / 680.0) * 3600.0,
        SportType::Mtb => (dist_km / 15.5 + gain_m / 520.0) * 3600.0,
        SportType::RoadCycling => (dist_km / 23.0 + gain_m / 700.0) * 3600.0,
    }
}

fn compute_difficulty(distance_m: f64, gain_m: f64, sport: SportType) -> (u8, &'static str) {
    let dist_km = distance_m / 1000.0;
    let effort = match sport {
        SportType::Hiking => dist_km * 3.5 + gain_m * 0.085,
        SportType::TrailRunning => dist_km * 2.8 + gain_m * 0.075,
        SportType::Mtb | SportType::RoadCycling => dist_km * 1.15 + gain_m * 0.065,
    };
    if effort < 45.0 {
        (1, "休闲轻拉")
    } else if effort < 85.0 {
        (2, "友好入门")
    } else if effort < 135.0 {
        (3, "进阶拉练")
    } else if effort < 200.0 {
        (4, "硬核爬坡")
    } else {
        (5, "史诗虐线")
    }
}

fn compute_grade_segmentation(points: &[AnalyzedPoint]) -> (Vec<GradeSegment>, Vec<GradeBucketStat>) {
    let mut bucket_dist = vec![0.0_f64; GRADE_BUCKETS.len()];
    let mut segments: Vec<GradeSegment> = Vec::new();
    let total_dist = points.last().map(|p| p.dist_meters).unwrap_or(0.0);

    if points.len() >= 2 {
        let mut cur_bucket = bucket_for_grade(points[1].grade);
        let mut seg_start = 0usize;

        for i in 1..points.len() {
            let b = bucket_for_grade(points[i].grade);
            if let Some(bi) = GRADE_BUCKETS.iter().position(|d| d.id == b.id) {
                bucket_dist[bi] += points[i].seg_dist_meters;
            }
            if b.id != cur_bucket.id {
                let len = points[i - 1].dist_meters - points[seg_start].dist_meters;
                if len >= 20.0 {
                    let delta = points[i - 1].ele - points[seg_start].ele;
                    let avg_g = if len > 1.0 { (delta / len) * 100.0 } else { 0.0 };
                    segments.push(GradeSegment {
                        bucket_id: cur_bucket.id,
                        label: cur_bucket.label,
                        start_index: seg_start,
                        end_index: i - 1,
                        start_dist_meters: points[seg_start].dist_meters,
                        end_dist_meters: points[i - 1].dist_meters,
                        length_meters: len,
                        ele_delta_meters: delta,
                        avg_grade: avg_g,
                    });
                }
                cur_bucket = b;
                seg_start = i - 1;
            }
        }
        let last = points.len() - 1;
        let len = points[last].dist_meters - points[seg_start].dist_meters;
        if len >= 20.0 {
            let delta = points[last].ele - points[seg_start].ele;
            let avg_g = if len > 1.0 { (delta / len) * 100.0 } else { 0.0 };
            segments.push(GradeSegment {
                bucket_id: cur_bucket.id,
                label: cur_bucket.label,
                start_index: seg_start,
                end_index: last,
                start_dist_meters: points[seg_start].dist_meters,
                end_dist_meters: points[last].dist_meters,
                length_meters: len,
                ele_delta_meters: delta,
                avg_grade: avg_g,
            });
        }
    }

    let dist_stats = GRADE_BUCKETS
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let d = bucket_dist[i];
            GradeBucketStat {
                id: b.id,
                label: b.label,
                range_label: b.range_label,
                dist_meters: d,
                ratio_pct: if total_dist > 0.0 {
                    (d / total_dist) * 100.0
                } else {
                    0.0
                },
                color: b.color,
            }
        })
        .collect();

    (segments, dist_stats)
}

fn downsample_profile(points: &[AnalyzedPoint], max_samples: usize) -> Vec<ElevationProfileSample> {
    if points.is_empty() {
        return Vec::new();
    }
    let cap = max_samples.max(2);
    if points.len() <= cap {
        return points
            .iter()
            .map(|p| ElevationProfileSample {
                dist_meters: p.dist_meters,
                ele: p.ele,
                raw_ele: p.raw_ele,
                grade: p.grade,
            })
            .collect();
    }
    let mut out = Vec::with_capacity(cap);
    let last = points.len() - 1;
    for i in 0..cap {
        let idx = ((i as f64) * (last as f64) / ((cap - 1) as f64)).round() as usize;
        let p = &points[idx.min(last)];
        out.push(ElevationProfileSample {
            dist_meters: p.dist_meters,
            ele: p.ele,
            raw_ele: p.raw_ele,
            grade: p.grade,
        });
    }
    out
}

pub fn analyze_route(raw: &RawTrack, opts: &AnalyzeOptions) -> Result<AnalyzedRoute, String> {
    let sport = opts.sport.unwrap_or(raw.sport);
    let raw_count = raw.points.len();

    let (mut working, removed_invalid, removed_spikes) = if opts.reject_spikes {
        reject_spikes(&raw.points, &SpikeFilterConfig::for_sport(sport))
    } else {
        let valid: Vec<_> = raw.points.iter().filter(|p| p.is_valid()).cloned().collect();
        let inv = raw_count.saturating_sub(valid.len());
        (valid, inv, 0)
    };

    if working.len() < 2 {
        return Err("有效轨迹点不足（至少需要 2 个有效点）".to_string());
    }

    if opts.apply_kalman {
        working = kalman_filter_2d(&working, &opts.kalman);
    }

    let mut simplified_from = None;
    if let Some(tol) = opts.simplify_tolerance_meters {
        if tol > 0.0 {
            simplified_from = Some(working.len());
            working = douglas_peucker(
                &working,
                &SimplifyConfig {
                    tolerance_meters: tol,
                    preserve_extrema: true,
                    extrema_prominence_meters: 15.0,
                },
            );
        }
    }

    let n = working.len();
    let has_elevation = working.iter().any(|p| p.ele.is_some());
    let has_timestamps = working.iter().filter(|p| p.time.is_some()).count() >= 2;
    let has_heart_rate = working.iter().any(|p| p.hr.is_some());

    let mut cum_dist = vec![0.0_f64; n];
    let mut seg_dist = vec![0.0_f64; n];
    for i in 1..n {
        let d = haversine_meters(
            working[i - 1].lat,
            working[i - 1].lon,
            working[i].lat,
            working[i].lon,
        );
        seg_dist[i] = d;
        cum_dist[i] = cum_dist[i - 1] + d;
    }

    let raw_eles: Vec<f64> = working.iter().map(|p| p.ele.unwrap_or(0.0)).collect();
    let smoothed_eles = if !has_elevation {
        vec![0.0; n]
    } else {
        match opts.smooth_method {
            ElevationSmoothMethod::None => raw_eles.clone(),
            ElevationSmoothMethod::MovingAverage => {
                smooth_elevation_moving_avg(&raw_eles, &cum_dist, opts.smooth_window_meters)
            }
            ElevationSmoothMethod::SavitzkyGolay => {
                smooth_elevation_savitzky_golay(&raw_eles, opts.sg_window_size)
            }
        }
    };

    let grades = compute_smoothed_grades(&smoothed_eles, &cum_dist, opts.grade_span_meters);
    let (total_gain, total_loss) =
        compute_hysteresis_gain_loss(&smoothed_eles, opts.hysteresis_meters);

    let first_time = working.iter().find_map(|p| p.time);
    let last_time = working.iter().rev().find_map(|p| p.time);
    let elapsed_sec: f64;
    let mut moving_sec = 0.0_f64;
    let moving_thresh_mps = sport.moving_speed_threshold_mps();

    let mut analyzed_points = Vec::with_capacity(n);
    let mut min_ele = f64::INFINITY;
    let mut max_ele = f64::NEG_INFINITY;
    let mut max_grade = 0.0_f64;
    let mut min_grade = 0.0_f64;
    let mut pos_grade_sum = 0.0_f64;
    let mut pos_grade_dist = 0.0_f64;
    let mut hr_sum = 0.0_f64;
    let mut hr_cnt = 0usize;
    let mut max_hr = 0.0_f64;

    for i in 0..n {
        let ele = smoothed_eles[i];
        if ele < min_ele {
            min_ele = ele;
        }
        if ele > max_ele {
            max_ele = ele;
        }
        let g = grades[i];
        if g > max_grade {
            max_grade = g;
        }
        if g < min_grade {
            min_grade = g;
        }
        if i > 0 && g >= 1.5 {
            pos_grade_sum += g * seg_dist[i];
            pos_grade_dist += seg_dist[i];
        }
        if let Some(hr) = working[i].hr {
            hr_sum += hr;
            hr_cnt += 1;
            if hr > max_hr {
                max_hr = hr;
            }
        }

        let mut speed_kmh = None;
        if i > 0 {
            if let (Some(t0), Some(t1)) = (working[i - 1].time, working[i].time) {
                let dt = (t1 - t0) as f64 / 1000.0;
                if dt > 0.0 {
                    let v_mps = seg_dist[i] / dt;
                    if dt <= 300.0 && v_mps >= moving_thresh_mps {
                        moving_sec += dt;
                    }
                    speed_kmh = Some((v_mps * 3.6).clamp(0.0, 120.0));
                }
            }
        }

        let pt_elapsed = match (first_time, working[i].time) {
            (Some(t0), Some(t)) if t >= t0 => Some((t - t0) as f64 / 1000.0),
            _ => None,
        };

        analyzed_points.push(AnalyzedPoint {
            index: i,
            lat: working[i].lat,
            lon: working[i].lon,
            ele,
            raw_ele: raw_eles[i],
            dist_meters: cum_dist[i],
            seg_dist_meters: seg_dist[i],
            grade: g,
            speed_kmh,
            elapsed_sec: pt_elapsed,
            time: working[i].time,
            hr: working[i].hr,
            cad: working[i].cad,
            power: working[i].power,
        });
    }

    let total_dist_m = cum_dist[n - 1];
    let estimated_time;
    if let (Some(t0), Some(t1)) = (first_time, last_time) {
        if has_timestamps && t1 > t0 {
            elapsed_sec = (t1 - t0) as f64 / 1000.0;
            if moving_sec <= 1.0 {
                moving_sec = elapsed_sec;
            }
            estimated_time = false;
        } else {
            elapsed_sec = estimate_moving_time_sec(total_dist_m, total_gain, sport);
            moving_sec = elapsed_sec;
            estimated_time = true;
        }
    } else {
        elapsed_sec = estimate_moving_time_sec(total_dist_m, total_gain, sport);
        moving_sec = elapsed_sec;
        estimated_time = true;
    }

    let avg_speed_kmh = if moving_sec > 0.0 {
        (total_dist_m / 1000.0) / (moving_sec / 3600.0)
    } else {
        0.0
    };
    let avg_pace_min_per_km = if total_dist_m > 0.0 {
        (moving_sec / 60.0) / (total_dist_m / 1000.0)
    } else {
        0.0
    };

    let (difficulty_stars, difficulty_label) = compute_difficulty(total_dist_m, total_gain, sport);
    let climbs = if has_elevation {
        detect_climbs(&analyzed_points)
    } else {
        Vec::new()
    };
    let (grade_segments, grade_distribution) = compute_grade_segmentation(&analyzed_points);
    let elevation_profile = downsample_profile(&analyzed_points, opts.max_profile_samples);
    let bounds = compute_bounds(&working);

    let waypoints: Vec<Waypoint> = raw
        .waypoints
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let (idx, _) = nearest_point_index(&working, w.lat, w.lon).unwrap_or((0, 0.0));
            let ele = w.ele.unwrap_or(analyzed_points[idx].ele);
            let desc = w.desc.clone().unwrap_or_default();
            let kind = w.kind.unwrap_or_else(|| WaypointKind::infer(&w.name, &desc));
            Waypoint {
                id: format!("wpt-{}", i + 1),
                name: w.name.clone(),
                note: desc,
                kind,
                lat: w.lat,
                lon: w.lon,
                ele,
                dist_meters: analyzed_points[idx].dist_meters,
                point_index: idx,
            }
        })
        .collect();

    let date_text = first_time.map(format_date_dot).unwrap_or_default();
    let stats = RouteStats {
        total_distance_meters: total_dist_m,
        total_gain_meters: total_gain,
        total_loss_meters: total_loss,
        min_ele: if min_ele.is_finite() { min_ele } else { 0.0 },
        max_ele: if max_ele.is_finite() { max_ele } else { 0.0 },
        avg_grade_positive: if pos_grade_dist > 0.0 {
            pos_grade_sum / pos_grade_dist
        } else {
            0.0
        },
        max_grade,
        min_grade,
        elapsed_sec,
        moving_sec,
        avg_speed_kmh,
        avg_pace_min_per_km,
        avg_hr: if hr_cnt > 0 {
            Some(hr_sum / hr_cnt as f64)
        } else {
            None
        },
        max_hr: if hr_cnt > 0 { Some(max_hr) } else { None },
        difficulty_stars,
        difficulty_label,
        has_elevation,
        has_timestamps,
        has_heart_rate,
        estimated_time,
    };

    Ok(AnalyzedRoute {
        id: format!("route-{}", working.len()),
        source_format: raw.source_format,
        meta: RouteMeta {
            title: raw.name.clone(),
            subtitle: raw.desc.clone().unwrap_or_else(|| {
                format!(
                    "{:.1} km · 爬升 {:.0} m",
                    total_dist_m / 1000.0,
                    total_gain
                )
            }),
            sport,
            date_text,
            author: "qxg-gpx".to_string(),
            tags: vec![difficulty_label.to_string(), sport.as_str().to_string()],
        },
        points: analyzed_points,
        waypoints,
        climbs,
        grade_segments,
        grade_distribution,
        elevation_profile,
        stats,
        bounds,
        diagnostics: FilterDiagnostics {
            raw_point_count: raw_count,
            removed_invalid,
            removed_spikes,
            kalman_applied: opts.apply_kalman,
            smooth_method: opts.smooth_method.as_str(),
            simplified_from,
            output_point_count: n,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{RawTrackPoint, TrackSourceFormat};

    #[test]
    fn hysteresis_filters_elevation_chatter() {
        // Oscillating ±1.5m noise around flat elevation should yield 0 gain/loss with 3m deadband
        let noisy_flat: Vec<f64> = (0..40)
            .map(|i| 1000.0 + if i % 2 == 0 { 1.5 } else { -1.5 })
            .collect();
        let (gain, loss) = compute_hysteresis_gain_loss(&noisy_flat, 3.5);
        assert_eq!(gain, 0.0);
        assert_eq!(loss, 0.0);

        // Real 100m climb then 60m descent with ±1m noise
        let mut ridge = Vec::new();
        for i in 0..=100 {
            ridge.push(1000.0 + i as f64 + if i % 2 == 0 { 0.8 } else { -0.8 });
        }
        for i in 1..=60 {
            ridge.push(1100.0 - i as f64 + if i % 2 == 0 { 0.8 } else { -0.8 });
        }
        let (g, l) = compute_hysteresis_gain_loss(&ridge, 3.0);
        assert!((g - 100.0).abs() < 3.0, "expected ~100m gain, got {g}");
        assert!((l - 60.0).abs() < 3.0, "expected ~60m loss, got {l}");
    }

    #[test]
    fn detects_categorized_climb_and_fiets_score() {
        // Build a ~4 km climb gaining ~320 m (~8% avg grade -> score ≈ 4000*8*0.85 = 27200 -> Cat 3)
        let mut pts = Vec::new();
        for i in 0..100 {
            let t = i as f64 / 99.0;
            pts.push(RawTrackPoint {
                lat: 33.9000 + t * 0.036, // ~4003m
                lon: 108.9000,
                ele: Some(1200.0 + t * 320.0),
                time: Some(i as i64 * 60_000),
                ..Default::default()
            });
        }
        let raw = RawTrack {
            name: "秦岭长坡".to_string(),
            sport: SportType::Hiking,
            source_format: TrackSourceFormat::Gpx,
            points: pts,
            ..Default::default()
        };
        let analyzed = analyze_route(&raw, &AnalyzeOptions::default()).unwrap();
        assert!(!analyzed.climbs.is_empty());
        assert_eq!(analyzed.climbs[0].category, ClimbCategory::Cat3);
        assert!(analyzed.climbs[0].fiets_score > 2.5);
    }
}
