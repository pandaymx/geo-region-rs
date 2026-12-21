//! `qxg-core` — 跨端地理坐标转换、Geohash 空间网格与中国行政区划检索引擎核心库。
//!
//! ## 核心模块
//! - [`coord`]：高精度 `WGS84 <-> GCJ02 <-> BD09` 坐标互转（含 `GCJ02 -> WGS84` 不动点迭代逆变换 `< 1e-7°`）、
//!   中国国境判别 `is_in_china`、Haversine 球面距离与方位角计算。
//! - [`geohash`]：`1..=12` 精度 Geohash 编码、解码中心点与边界框、8 邻域网格计算。
//! - [`pinyin`]：中国地名专用多音字词典（`重庆 -> chongqing / CQ`、`六安 -> luan / LA`、`厦门 -> xiamen / XM` 等）
//!   与 100% 行政区划汉字拼音映射表。
//! - [`division`]：内嵌全国省市区三级行政区划树、平铺城市列表、`A-Z` 城市分节、
//!   支持中文/全拼/简拼/区划代码的毫秒级检索引擎与三级路径解析。

pub mod coord;
pub mod division;
pub mod error;
pub mod geohash;
pub mod pinyin;
pub mod route;
pub mod track;

pub use coord::{
    bd09_to_gcj02, bd09_to_wgs84, bearing_degrees, convert_coord, gcj02_to_bd09, gcj02_to_wgs84,
    haversine_distance_meters, is_in_china, validate_coord, wgs84_to_bd09, wgs84_to_gcj02, Coord,
    CoordinateSystem, EARTH_RADIUS_METERS,
};
pub use division::{
    city_sections, city_sections_json, divisions_tree, resolve_division_by_id,
    resolve_division_by_id_json, search_cities, search_cities_json, selectable_cities,
    AdministrativeDivision, CitySearchItem, CitySection, CitySelection, DivisionPath,
};
pub use error::QxgError;
pub use geohash::{
    geohash_decode, geohash_encode, geohash_neighbors, GeohashBounds, GeohashNeighbors,
};
pub use pinyin::{
    char_to_pinyin, first_letter, to_pinyin_full, to_pinyin_initials, to_pinyin_syllables,
};
pub use route::{
    compute_route_metrics, compute_route_metrics_json, detect_route_format, export_gpx,
    export_gpx_from_json, is_valid_route_lat_lng, parse_route, parse_route_json,
    parse_route_with_config, project_onto_route, project_onto_route_json, GpxExportRequest,
    ParsedRouteTrack, PolylineProjection, RawRoutePoint, RouteBoundingBox, RouteElevationPoint,
    RouteExportWaypoint, RouteFileFormat, RouteMetricsConfig, RouteMetricsRequest,
    RouteSampledPoint, RouteWaypointSnapshot, DEFAULT_ELEVATION_DEADBAND_METERS,
    DEFAULT_MAX_ELEVATION_PROFILE_POINTS, DEFAULT_MAX_SAMPLED_POINTS, MAX_ROUTE_FILE_SIZE_BYTES,
    MAX_ROUTE_TRACK_POINTS, MAX_ROUTE_WAYPOINTS,
};
pub use track::{
    decode_polyline, decode_polyline_flat, encode_polyline, encode_polyline_flat,
    perpendicular_distance_meters, process_track_json, process_track_points, simplify_coords_dp,
    simplify_segmented_indices_dp, FilterDecision, FilteredTrackPoint, RawTrackPoint, RejectReason,
    TrackFilterConfig, TrackFilterPipeline, TrackProcessReport,
};
