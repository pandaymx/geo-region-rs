use std::fs;

use qxg_gpx::analytics::{analyze_route, AnalyzeOptions};
use qxg_gpx::dem::{contours_to_geojson, extract_contours, ElevationGrid};
use qxg_gpx::filter::{snap_track_to_polyline, ElevationSmoothMethod};
use qxg_gpx::formats::{parse_track, serialize_track};
use qxg_gpx::json;
use qxg_gpx::model::{SportType, TrackSourceFormat, WaypointKind};
use qxg_gpx::simplify::{douglas_peucker, SimplifyConfig};
use qxg_gpx::wasm;

#[test]
fn analyzes_noisy_qinling_gpx_end_to_end() {
    let gpx = fs::read_to_string("testdata/qinling_noisy.gpx").unwrap();
    let track = parse_track(&gpx, None).unwrap();
    assert_eq!(track.source_format, TrackSourceFormat::Gpx);
    assert_eq!(track.sport, SportType::Hiking);
    assert_eq!(track.waypoints.len(), 4);
    assert_eq!(track.waypoints[0].kind, Some(WaypointKind::Meetup));
    assert_eq!(track.waypoints[1].kind, Some(WaypointKind::Water));
    assert_eq!(track.waypoints[2].kind, Some(WaypointKind::Summit));
    assert_eq!(track.waypoints[3].kind, Some(WaypointKind::Supply));

    let opts = AnalyzeOptions {
        apply_kalman: true,
        smooth_method: ElevationSmoothMethod::SavitzkyGolay,
        ..Default::default()
    };
    let analyzed = analyze_route(&track, &opts).unwrap();

    assert_eq!(analyzed.diagnostics.removed_invalid, 1);
    assert_eq!(analyzed.diagnostics.removed_spikes, 3);
    assert!(analyzed.diagnostics.kalman_applied);
    assert!(analyzed.stats.has_elevation);
    assert!(analyzed.stats.has_timestamps);
    assert!(analyzed.stats.has_heart_rate);
    assert!(!analyzed.stats.estimated_time);
    assert!(analyzed.stats.total_distance_meters > 6_500.0 && analyzed.stats.total_distance_meters < 11_000.0);
    assert!(analyzed.stats.total_gain_meters > 750.0 && analyzed.stats.total_gain_meters < 1_100.0);
    assert!(analyzed.stats.total_loss_meters > 350.0 && analyzed.stats.total_loss_meters < 650.0);
    assert!(!analyzed.climbs.is_empty());
    assert!(!analyzed.grade_segments.is_empty());
    assert_eq!(analyzed.grade_distribution.len(), 6);
    assert!(analyzed.stats.min_grade < -5.0, "expected negative descent grade, got {}", analyzed.stats.min_grade);
    assert!(analyzed.stats.max_grade > 10.0, "expected positive climb grade, got {}", analyzed.stats.max_grade);
    assert!(analyzed.grade_distribution[0].dist_meters > 1_000.0, "expected downhill bucket distance");
    assert!(analyzed.stats.avg_hr.unwrap() > 110.0);

    // Output JSON must be valid and parse cleanly with our own JSON parser
    let j = analyzed.to_json();
    let parsed = json::parse(&j).unwrap();
    assert_eq!(parsed.get_str("sourceFormat"), Some("gpx"));
    assert!(parsed.get("stats").unwrap().get_f64("totalDistanceMeters").unwrap() > 6_500.0);
}

#[test]
fn parses_kml_and_geojson_fixtures_and_snaps_track() {
    let kml = fs::read_to_string("testdata/qinling_loop.kml").unwrap();
    let kml_track = parse_track(&kml, None).unwrap();
    assert_eq!(kml_track.source_format, TrackSourceFormat::Kml);
    assert!(kml_track.points.len() >= 60);
    assert_eq!(kml_track.waypoints.len(), 1);

    let ref_gj = fs::read_to_string("testdata/qinling_reference.geojson").unwrap();
    let ref_track = parse_track(&ref_gj, None).unwrap();
    assert_eq!(ref_track.source_format, TrackSourceFormat::GeoJson);

    let noisy_gpx = fs::read_to_string("testdata/qinling_noisy.gpx").unwrap();
    let noisy_track = parse_track(&noisy_gpx, None).unwrap();
    let analyzed = analyze_route(&noisy_track, &AnalyzeOptions { apply_kalman: true, ..Default::default() }).unwrap();
    let cleaned_raw: Vec<_> = analyzed
        .points
        .iter()
        .map(|p| qxg_gpx::model::RawTrackPoint {
            lat: p.lat,
            lon: p.lon,
            ele: Some(p.ele),
            time: p.time,
            ..Default::default()
        })
        .collect();

    let snap = snap_track_to_polyline(&cleaned_raw, &ref_track.points, 50.0);
    assert!(snap.snapped_count > 120, "expected most points snapped, got {}", snap.snapped_count);
    assert!(snap.avg_offset_meters < 20.0);

    // Cross-format conversion roundtrip
    let back_to_kml = serialize_track(&ref_track, TrackSourceFormat::Kml);
    let reparsed = parse_track(&back_to_kml, None).unwrap();
    assert_eq!(reparsed.points.len(), ref_track.points.len());
}

#[test]
fn simplifies_and_extracts_dem_contours() {
    let ref_gj = fs::read_to_string("testdata/qinling_reference.geojson").unwrap();
    let ref_track = parse_track(&ref_gj, None).unwrap();
    let simplified = douglas_peucker(
        &ref_track.points,
        &SimplifyConfig {
            tolerance_meters: 25.0,
            preserve_extrema: true,
            extrema_prominence_meters: 20.0,
        },
    );
    assert!(simplified.len() < ref_track.points.len());
    assert!(simplified.len() >= 4);

    let dem_json = fs::read_to_string("testdata/qinling_dem.json").unwrap();
    let grid = ElevationGrid::from_json(&dem_json).unwrap();
    assert_eq!(grid.rows, 24);
    assert_eq!(grid.cols, 24);
    let center_ele = grid.sample_bilinear(33.915, 108.820).unwrap();
    assert!(center_ele > 1500.0 && center_ele < 2300.0);

    let contours = extract_contours(&grid, 100.0).unwrap();
    assert!(contours.len() >= 8);
    let geojson = contours_to_geojson(&grid, 100.0).unwrap();
    let val = json::parse(&geojson).unwrap();
    assert_eq!(val.get_str("type"), Some("FeatureCollection"));
    assert!(val.get_array("features").unwrap().len() >= 8);
}

#[test]
fn wasm_abi_exports_handle_happy_and_error_paths() {
    let gpx = fs::read_to_string("testdata/qinling_noisy.gpx").unwrap();
    let opts = r#"{"applyKalman":true,"sport":"hiking"}"#;
    let rc = wasm::qxg_gpx_analyze(gpx.as_ptr(), gpx.len(), opts.as_ptr(), opts.len());
    assert_eq!(rc, 0);
    let out_bytes = unsafe { std::slice::from_raw_parts(wasm::qxg_gpx_result_ptr(), wasm::qxg_gpx_result_len()) };
    let out_str = std::str::from_utf8(out_bytes).unwrap();
    let parsed = json::parse(out_str).unwrap();
    assert_eq!(parsed.get("diagnostics").unwrap().get_usize("removedSpikes"), Some(3));

    // Bad input must return non-zero error code without panicking
    let bad = "<gpx><unclosed";
    let rc_err = wasm::qxg_gpx_analyze(bad.as_ptr(), bad.len(), std::ptr::null(), 0);
    assert_ne!(rc_err, 0);
    assert!(wasm::qxg_gpx_error_len() > 0);
}
