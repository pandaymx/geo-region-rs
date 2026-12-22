//! `qxg-gpx` — Pure Rust + WASM outdoor track processing kernel (part of `geo-region-rs`).
//!
//! Zero external crates; builds natively (library + CLI) and to `wasm32-unknown-unknown` (`cdylib`).

// Keep nested `if let` compatible with both Rust Edition 2021 (geo-region-rs)
// and Edition 2024 (qxj-geo-region) where clippy suggests let-chains.
#![allow(clippy::collapsible_if)]

pub mod analytics;
pub mod dem;
pub mod filter;
pub mod formats;
pub mod geo;
pub mod json;
pub mod model;
pub mod simplify;
pub mod time;
pub mod wasm;
pub mod xml;

pub use analytics::{
    analyze_route, classify_climb_score, compute_fiets_score, compute_hysteresis_gain_loss,
    detect_climbs, AnalyzeOptions,
};
pub use dem::{contours_to_geojson, extract_contours, generate_synthetic_dem, ContourLine, ElevationGrid};
pub use filter::{
    kalman_filter_2d, reject_spikes, smooth_elevation_moving_avg, smooth_elevation_savitzky_golay,
    snap_track_to_polyline, ElevationSmoothMethod, KalmanConfig, SnapResult, SpikeFilterConfig,
};
pub use formats::{detect_format, parse_geojson, parse_gpx, parse_kml, parse_track, serialize_geojson, serialize_gpx, serialize_kml, serialize_track};
pub use geo::{compute_bounds, haversine_meters, nearest_point_index, project_point_to_segment, LocalProjection};
pub use model::{
    AnalyzedPoint, AnalyzedRoute, ClimbCategory, ClimbSegment, RawTrack, RawTrackPoint,
    RawWaypoint, RouteBounds, RouteStats, SportType, TrackSourceFormat, Waypoint, WaypointKind,
};
pub use simplify::{douglas_peucker, SimplifyConfig};
