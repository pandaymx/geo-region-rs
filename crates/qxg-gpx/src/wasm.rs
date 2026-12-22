//! Direct C-ABI WebAssembly exports using linear memory (no wasm-bindgen required).

use std::cell::RefCell;
use std::slice;

use crate::analytics::{analyze_route, AnalyzeOptions};
use crate::dem::{contours_to_geojson, ElevationGrid};
use crate::filter::{kalman_filter_2d, reject_spikes, snap_track_to_polyline, ElevationSmoothMethod, KalmanConfig, SpikeFilterConfig};
use crate::formats::{parse_track, serialize_track};
use crate::json::{self, JsonObj};
use crate::model::{SportType, TrackSourceFormat};
use crate::simplify::{douglas_peucker, SimplifyConfig};

pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

thread_local! {
    static RESULT_BUF: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static ERROR_BUF: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn set_result(s: String) -> i32 {
    RESULT_BUF.with(|b| {
        let mut v = b.borrow_mut();
        v.clear();
        v.extend_from_slice(s.as_bytes());
    });
    ERROR_BUF.with(|b| b.borrow_mut().clear());
    0
}

fn set_error(msg: String) -> i32 {
    ERROR_BUF.with(|b| {
        let mut v = b.borrow_mut();
        v.clear();
        v.extend_from_slice(msg.as_bytes());
    });
    RESULT_BUF.with(|b| b.borrow_mut().clear());
    1
}

/// SAFETY: caller must pass a valid pointer+length belonging to linear memory (or len == 0).
unsafe fn read_utf8<'a>(ptr: *const u8, len: usize) -> Result<&'a str, String> {
    if len == 0 {
        return Ok("");
    }
    if ptr.is_null() {
        return Err("空指针输入".to_string());
    }
    let bytes = unsafe { slice::from_raw_parts(ptr, len) };
    std::str::from_utf8(bytes).map_err(|_| "输入不是有效的 UTF-8 文本".to_string())
}

#[unsafe(no_mangle)]
pub extern "C" fn qxg_gpx_alloc(len: usize) -> *mut u8 {
    if len == 0 {
        return std::ptr::NonNull::<u8>::dangling().as_ptr();
    }
    let mut buf = Vec::<u8>::with_capacity(len);
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr
}

#[unsafe(no_mangle)]
pub extern "C" fn qxg_gpx_free(ptr: *mut u8, len: usize) {
    if ptr.is_null() || len == 0 {
        return;
    }
    unsafe {
        let _ = Vec::from_raw_parts(ptr, 0, len);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn qxg_gpx_result_ptr() -> *const u8 {
    RESULT_BUF.with(|b| b.borrow().as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn qxg_gpx_result_len() -> usize {
    RESULT_BUF.with(|b| b.borrow().len())
}

#[unsafe(no_mangle)]
pub extern "C" fn qxg_gpx_error_ptr() -> *const u8 {
    ERROR_BUF.with(|b| b.borrow().as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn qxg_gpx_error_len() -> usize {
    ERROR_BUF.with(|b| b.borrow().len())
}

#[unsafe(no_mangle)]
pub extern "C" fn qxg_gpx_version_ptr() -> *const u8 {
    ENGINE_VERSION.as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn qxg_gpx_version_len() -> usize {
    ENGINE_VERSION.len()
}

fn parse_analyze_opts(opts_json: &str) -> Result<(AnalyzeOptions, Option<TrackSourceFormat>), String> {
    let mut opts = AnalyzeOptions::default();
    let mut fmt = None;
    if opts_json.trim().is_empty() {
        return Ok((opts, fmt));
    }
    let v = json::parse(opts_json)?;
    if let Some(s) = v.get_str("format") {
        fmt = TrackSourceFormat::from_str_opt(s);
    }
    if let Some(s) = v.get_str("sport") {
        opts.sport = Some(SportType::from_str_loose(s));
    }
    if let Some(b) = v.get_bool("rejectSpikes") {
        opts.reject_spikes = b;
    }
    if let Some(b) = v.get_bool("applyKalman") {
        opts.apply_kalman = b;
    }
    if let Some(q) = v.get_f64("processNoise") {
        opts.kalman.process_noise = q;
    }
    if let Some(r) = v.get_f64("measurementNoise") {
        opts.kalman.measurement_noise = r;
    }
    if let Some(m) = v.get_str("smoothMethod") {
        opts.smooth_method = ElevationSmoothMethod::from_str_loose(m);
    }
    if let Some(h) = v.get_f64("hysteresisMeters") {
        opts.hysteresis_meters = h;
    }
    if let Some(sg) = v.get_usize("sgWindowSize") {
        opts.sg_window_size = sg;
    }
    if let Some(tol) = v.get_f64("simplifyToleranceMeters") {
        if tol > 0.0 {
            opts.simplify_tolerance_meters = Some(tol);
        }
    }
    if let Some(max_p) = v.get_usize("maxProfileSamples") {
        opts.max_profile_samples = max_p;
    }
    Ok((opts, fmt))
}

#[unsafe(no_mangle)]
pub extern "C" fn qxg_gpx_analyze(
    input_ptr: *const u8,
    input_len: usize,
    opts_ptr: *const u8,
    opts_len: usize,
) -> i32 {
    let input = match unsafe { read_utf8(input_ptr, input_len) } {
        Ok(s) => s,
        Err(e) => return set_error(e),
    };
    let opts_str = match unsafe { read_utf8(opts_ptr, opts_len) } {
        Ok(s) => s,
        Err(e) => return set_error(e),
    };
    let (opts, fmt) = match parse_analyze_opts(opts_str) {
        Ok(x) => x,
        Err(e) => return set_error(e),
    };
    let raw = match parse_track(input, fmt) {
        Ok(t) => t,
        Err(e) => return set_error(e),
    };
    match analyze_route(&raw, &opts) {
        Ok(analyzed) => set_result(analyzed.to_json()),
        Err(e) => set_error(e),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn qxg_gpx_simplify(
    input_ptr: *const u8,
    input_len: usize,
    opts_ptr: *const u8,
    opts_len: usize,
) -> i32 {
    let input = match unsafe { read_utf8(input_ptr, input_len) } {
        Ok(s) => s,
        Err(e) => return set_error(e),
    };
    let opts_str = match unsafe { read_utf8(opts_ptr, opts_len) } {
        Ok(s) => s,
        Err(e) => return set_error(e),
    };

    let mut cfg = SimplifyConfig::default();
    let mut fmt = None;
    if !opts_str.trim().is_empty() {
        match json::parse(opts_str) {
            Ok(v) => {
                if let Some(t) = v.get_f64("toleranceMeters") {
                    cfg.tolerance_meters = t;
                }
                if let Some(p) = v.get_bool("preserveExtrema") {
                    cfg.preserve_extrema = p;
                }
                if let Some(ep) = v.get_f64("extremaProminenceMeters") {
                    cfg.extrema_prominence_meters = ep;
                }
                if let Some(f) = v.get_str("format") {
                    fmt = TrackSourceFormat::from_str_opt(f);
                }
            }
            Err(e) => return set_error(e),
        }
    }

    let mut track = match parse_track(input, fmt) {
        Ok(t) => t,
        Err(e) => return set_error(e),
    };
    let original_count = track.points.len();
    track.points = douglas_peucker(&track.points, &cfg);
    let simplified_count = track.points.len();
    let ratio = if original_count > 0 {
        1.0 - (simplified_count as f64 / original_count as f64)
    } else {
        0.0
    };

    let mut o = JsonObj::new();
    o.usize("originalCount", original_count)
        .usize("simplifiedCount", simplified_count)
        .f64("reductionRatio", ratio, 4)
        .raw("track", &track.to_json());
    set_result(o.finish())
}

#[unsafe(no_mangle)]
pub extern "C" fn qxg_gpx_kalman(
    input_ptr: *const u8,
    input_len: usize,
    opts_ptr: *const u8,
    opts_len: usize,
) -> i32 {
    let input = match unsafe { read_utf8(input_ptr, input_len) } {
        Ok(s) => s,
        Err(e) => return set_error(e),
    };
    let opts_str = match unsafe { read_utf8(opts_ptr, opts_len) } {
        Ok(s) => s,
        Err(e) => return set_error(e),
    };

    let mut kcfg = KalmanConfig::default();
    let mut reject = true;
    let mut max_speed_override = None;
    let mut fmt = None;
    if !opts_str.trim().is_empty() {
        match json::parse(opts_str) {
            Ok(v) => {
                if let Some(q) = v.get_f64("processNoise") {
                    kcfg.process_noise = q;
                }
                if let Some(r) = v.get_f64("measurementNoise") {
                    kcfg.measurement_noise = r;
                }
                if let Some(fe) = v.get_bool("filterElevation") {
                    kcfg.filter_elevation = fe;
                }
                if let Some(rs) = v.get_bool("rejectSpikes") {
                    reject = rs;
                }
                if let Some(ms) = v.get_f64("maxSpeedMps") {
                    max_speed_override = Some(ms);
                }
                if let Some(f) = v.get_str("format") {
                    fmt = TrackSourceFormat::from_str_opt(f);
                }
            }
            Err(e) => return set_error(e),
        }
    }

    let mut track = match parse_track(input, fmt) {
        Ok(t) => t,
        Err(e) => return set_error(e),
    };
    let raw_count = track.points.len();
    let (cleaned, removed_invalid, removed_spikes) = if reject {
        let mut scfg = SpikeFilterConfig::for_sport(track.sport);
        if let Some(ms) = max_speed_override {
            scfg.max_speed_mps = ms;
        }
        reject_spikes(&track.points, &scfg)
    } else {
        (track.points.clone(), 0, 0)
    };
    track.points = kalman_filter_2d(&cleaned, &kcfg);

    let mut o = JsonObj::new();
    o.usize("rawCount", raw_count)
        .usize("removedInvalid", removed_invalid)
        .usize("removedSpikes", removed_spikes)
        .usize("outputCount", track.points.len())
        .raw("track", &track.to_json());
    set_result(o.finish())
}

#[unsafe(no_mangle)]
pub extern "C" fn qxg_gpx_contours(grid_ptr: *const u8, grid_len: usize, interval_meters: f64) -> i32 {
    let grid_json = match unsafe { read_utf8(grid_ptr, grid_len) } {
        Ok(s) => s,
        Err(e) => return set_error(e),
    };
    let grid = match ElevationGrid::from_json(grid_json) {
        Ok(g) => g,
        Err(e) => return set_error(e),
    };
    match contours_to_geojson(&grid, interval_meters) {
        Ok(geojson) => set_result(geojson),
        Err(e) => set_error(e),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn qxg_gpx_convert(
    input_ptr: *const u8,
    input_len: usize,
    target_fmt_ptr: *const u8,
    target_fmt_len: usize,
) -> i32 {
    let input = match unsafe { read_utf8(input_ptr, input_len) } {
        Ok(s) => s,
        Err(e) => return set_error(e),
    };
    let target_s = match unsafe { read_utf8(target_fmt_ptr, target_fmt_len) } {
        Ok(s) => s,
        Err(e) => return set_error(e),
    };
    let Some(target_fmt) = TrackSourceFormat::from_str_opt(target_s) else {
        return set_error(format!("不支持的目标格式：{target_s}"));
    };
    let track = match parse_track(input, None) {
        Ok(t) => t,
        Err(e) => return set_error(e),
    };
    set_result(serialize_track(&track, target_fmt))
}

#[unsafe(no_mangle)]
pub extern "C" fn qxg_gpx_snap(
    track_ptr: *const u8,
    track_len: usize,
    ref_ptr: *const u8,
    ref_len: usize,
    max_snap_meters: f64,
) -> i32 {
    let track_s = match unsafe { read_utf8(track_ptr, track_len) } {
        Ok(s) => s,
        Err(e) => return set_error(e),
    };
    let ref_s = match unsafe { read_utf8(ref_ptr, ref_len) } {
        Ok(s) => s,
        Err(e) => return set_error(e),
    };
    let mut track = match parse_track(track_s, None) {
        Ok(t) => t,
        Err(e) => return set_error(e),
    };
    let ref_track = match parse_track(ref_s, None) {
        Ok(t) => t,
        Err(e) => return set_error(e),
    };
    let snap = snap_track_to_polyline(&track.points, &ref_track.points, max_snap_meters);
    track.points = snap.points;
    let mut o = JsonObj::new();
    o.usize("snappedCount", snap.snapped_count)
        .usize("unmatchedCount", snap.unmatched_count)
        .f64("avgOffsetMeters", snap.avg_offset_meters, 2)
        .f64("maxOffsetMeters", snap.max_offset_meters, 2)
        .raw("track", &track.to_json());
    set_result(o.finish())
}
