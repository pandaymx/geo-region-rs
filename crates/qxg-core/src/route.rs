//! 户外运动 GPX 1.0/1.1 与 KML 2.2 路线解析、指标测算、轨迹抽稀、高程剖面与 GPX 1.1 导出引擎。
//!
//! 纯 Rust 零新增外部 crate 依赖实现（仅依赖 `std`、`serde`、`serde_json`、`thiserror`）：
//! 1. **防 XXE 的流式状态机 XML 解析器**：
//!    - 拒绝任何 `<!DOCTYPE` / `<!ENTITY` 声明与未定义实体引用，防范 XXE 与实体扩展攻击；
//!    - 支持 GPX 1.0/1.1（`<trk>/<trkseg>/<trkpt>` 优先、`<rte>/<rtept>` 回退及 `<wpt>` 路标）；
//!    - 支持 KML 2.2（`<LineString>/<coordinates>`、`<gx:Track>/<gx:coord>` 及 Point `<Placemark>` 路标）；
//!    - 支持显式指定或自动识别源坐标系（默认 `WGS84`），复用 [`crate::coord`] 归一化至目标坐标系（默认 `GCJ02`）。
//! 2. **路线几何与高程指标测算**：
//!    - 基于 Haversine 球面公式累计总里程；
//!    - 支持滑动平均平滑 + 死区迟滞阈值过滤 GPS/气压高程毛刺，精准核算累计爬升/下降与最高/最低海拔；
//!    - 计算起终点与边界框（BBox）；
//!    - 显式栈非递归 Douglas-Peucker 轨迹抽稀（保留最高峰与起终点，上限默认 `500` 点，超限自动步长兜底）；
//!    - 等距高程剖面插值生成（上限默认 `200` 点，含路段坡度百分比 `grade_pct`）；
//!    - 途经点/打卡点沿线折线投影计算与里程升序排列。
//! 3. **标准 WGS-84 GPX 1.1 XML 导出**：
//!    - 自动将内部 `GCJ02`（或 `BD09`）坐标还原为国际标准 `WGS84`，完整输出 `<metadata>`、`<wpt>`、`<trk>/<trkseg>/<trkpt>` 并执行严格 XML 转义。

use std::cmp::Ordering;
use std::collections::VecDeque;
use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

use crate::coord::{
    convert_coord, haversine_distance_meters, validate_coord, CoordinateSystem, EARTH_RADIUS_METERS,
};
use crate::error::QxgError;

/// 最大允许解析的路线文件字节数（20 MiB）。
pub const MAX_ROUTE_FILE_SIZE_BYTES: usize = 20 * 1024 * 1024;
/// 单条轨迹允许的最大原始轨迹点数。
pub const MAX_ROUTE_TRACK_POINTS: usize = 100_000;
/// 单条路线提取的最大途经路标点数量。
pub const MAX_ROUTE_WAYPOINTS: usize = 30;
/// 默认抽稀输出最大点数。
pub const DEFAULT_MAX_SAMPLED_POINTS: usize = 500;
/// 默认高程剖面最大点数。
pub const DEFAULT_MAX_ELEVATION_PROFILE_POINTS: usize = 200;
/// 默认高程去噪死区迟滞阈值（米）。
pub const DEFAULT_ELEVATION_DEADBAND_METERS: f64 = 3.0;

const MIN_VALID_ELEVATION_M: f64 = -500.0;
const MAX_VALID_ELEVATION_M: f64 = 9000.0;
const INITIAL_RDP_TOLERANCE_DEG: f64 = 0.00008;
const MAX_GRADE_PCT: f64 = 60.0;
const METERS_PER_DEGREE_LAT: f64 = (PI * EARTH_RADIUS_METERS) / 180.0;

/// 路线文件格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum RouteFileFormat {
    Gpx,
    Kml,
}

impl RouteFileFormat {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Gpx => "GPX",
            Self::Kml => "KML",
        }
    }
}

/// 原始路线轨迹点。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawRoutePoint {
    #[serde(alias = "latitude")]
    pub lat: f64,
    #[serde(alias = "longitude", alias = "lon")]
    pub lng: f64,
    #[serde(default, alias = "elevation", alias = "altitude")]
    pub ele: Option<f64>,
}

/// 抽稀后的路线轨迹点（默认已归一化至目标坐标系）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteSampledPoint {
    #[serde(alias = "latitude")]
    pub lat: f64,
    #[serde(alias = "longitude", alias = "lon")]
    pub lng: f64,
    #[serde(default, alias = "elevation", alias = "altitude")]
    pub ele: Option<f64>,
    #[serde(default)]
    pub dist_km: f64,
}

/// 等距高程剖面图采样点。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteElevationPoint {
    /// 距起点的累计里程（km）。
    pub distance_km: f64,
    /// 当前里程处的海拔高度（m）。
    pub elevation_m: i32,
    /// 当前路段平均坡度百分比（%，正数为上坡，负数为下坡）。
    pub grade_pct: f64,
}

/// 自 GPX/KML 解析出的途经路标/打卡点快照。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteWaypointSnapshot {
    /// 途经点名称。
    pub name: String,
    /// 打卡点类型：`START` / `WAYPOINT` / `SUPPLY` / `SUMMIT` / `FINISH`。
    pub checkpoint_type: String,
    /// 纬度。
    #[serde(alias = "lat")]
    pub latitude: f64,
    /// 经度。
    #[serde(alias = "lng", alias = "lon")]
    pub longitude: f64,
    /// 海拔高度（m，可选）。
    #[serde(default)]
    pub elevation_m: Option<i32>,
    /// 距起点的沿线投影里程（km）。
    #[serde(default)]
    pub distance_from_start_km: f64,
    /// 备注描述。
    #[serde(default)]
    pub remark: String,
}

/// 路线地理边界框（BBox）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteBoundingBox {
    pub min_lat: f64,
    pub max_lat: f64,
    pub min_lng: f64,
    pub max_lng: f64,
}

/// 点到轨迹折线的投影结果：偏离轨迹最短垂直距离（m）及沿线里程（km）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PolylineProjection {
    pub off_route_meters: f64,
    pub distance_along_km: f64,
}

/// 路线指标测算与抽稀配置。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteMetricsConfig {
    /// 高程滑动平均窗口大小（`1` 表示关闭滑动平均，仅使用死区阈值；默认 `1`）。
    pub elevation_smoothing_window: usize,
    /// 累计爬升/下降死区迟滞阈值（米），默认 `3.0`。
    pub elevation_deadband_meters: f64,
    /// 抽稀最大保留点数，默认 `500`。
    pub max_sampled_points: usize,
    /// 高程剖面最大生成点数，默认 `200`。
    pub max_elevation_profile_points: usize,
    /// 最多保留路标点数，默认 `30`。
    pub max_waypoints: usize,
    /// 输出归一化目标坐标系（默认 `GCJ02`）。
    pub target_coord_system: CoordinateSystem,
}

impl Default for RouteMetricsConfig {
    fn default() -> Self {
        Self {
            elevation_smoothing_window: 1,
            elevation_deadband_meters: DEFAULT_ELEVATION_DEADBAND_METERS,
            max_sampled_points: DEFAULT_MAX_SAMPLED_POINTS,
            max_elevation_profile_points: DEFAULT_MAX_ELEVATION_PROFILE_POINTS,
            max_waypoints: MAX_ROUTE_WAYPOINTS,
            target_coord_system: CoordinateSystem::Gcj02,
        }
    }
}

/// GPX / KML 完整解析与指标计算结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedRouteTrack {
    pub file_format: String,
    pub track_name: String,
    pub source_coord_system: String,
    pub distance_km: f64,
    pub elevation_gain_m: i32,
    pub elevation_loss_m: i32,
    pub min_elevation_m: Option<i32>,
    pub max_elevation_m: Option<i32>,
    pub start_lat: f64,
    pub start_lng: f64,
    pub end_lat: f64,
    pub end_lng: f64,
    pub min_lat: f64,
    pub max_lat: f64,
    pub min_lng: f64,
    pub max_lng: f64,
    pub raw_point_count: usize,
    pub sampled_points: Vec<RouteSampledPoint>,
    pub elevation_profile: Vec<RouteElevationPoint>,
    pub waypoints: Vec<RouteWaypointSnapshot>,
}

impl ParsedRouteTrack {
    /// 获取轨迹地理边界框（BBox）。
    pub const fn bbox(&self) -> RouteBoundingBox {
        RouteBoundingBox {
            min_lat: self.min_lat,
            max_lat: self.max_lat,
            min_lng: self.min_lng,
            max_lng: self.max_lng,
        }
    }
}

/// 路线指标直接计算请求（JSON 协议输入）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteMetricsRequest {
    #[serde(default = "default_file_format")]
    pub file_format: String,
    #[serde(default = "default_track_name")]
    pub track_name: String,
    #[serde(default)]
    pub source_coord_system: Option<String>,
    pub points: Vec<RawRoutePoint>,
    #[serde(default)]
    pub waypoints: Vec<RouteExportWaypoint>,
    #[serde(default)]
    pub config: Option<RouteMetricsConfig>,
}

/// GPX 导出路标输入点。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteExportWaypoint {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(alias = "lat")]
    pub latitude: f64,
    #[serde(alias = "lng", alias = "lon")]
    pub longitude: f64,
    #[serde(default, alias = "ele", alias = "elevation")]
    pub elevation_m: Option<f64>,
    #[serde(default, alias = "desc")]
    pub remark: Option<String>,
    #[serde(default)]
    pub checkpoint_type: Option<String>,
}

/// 标准 GPX 1.1 导出请求（兼容 `ParsedRouteTrack` JSON 直接导入）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpxExportRequest {
    #[serde(default)]
    pub track_name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// 传入点集当前的坐标系，默认 `GCJ02`（导出时自动转换为标准 `WGS84`）。
    #[serde(default)]
    pub coord_system: Option<String>,
    #[serde(default)]
    pub sampled_points: Vec<RouteSampledPoint>,
    #[serde(default, alias = "checkpoints")]
    pub waypoints: Vec<RouteExportWaypoint>,
}

fn default_file_format() -> String {
    "RAW".to_string()
}

fn default_track_name() -> String {
    "户外路线轨迹".to_string()
}

/// 校验路线经纬度合法性（排除 NaN/Inf、越界及 `(0, 0)` 原点漂移点）。
#[inline]
pub fn is_valid_route_lat_lng(lat: f64, lng: f64) -> bool {
    if validate_coord(lat, lng).is_err() {
        return false;
    }
    !(lat.abs() < 1e-7 && lng.abs() < 1e-7)
}

/// 根据文件名或 XML 内容前缀检测路线文件格式 (`GPX` / `KML`)。
pub fn detect_route_format(file_name: &str, content: &[u8]) -> Result<RouteFileFormat, QxgError> {
    let trimmed_name = file_name.trim();
    if !trimmed_name.is_empty() && !trimmed_name.eq_ignore_ascii_case("auto") {
        let lower = trimmed_name.to_ascii_lowercase();
        if lower.ends_with(".gpx") {
            return Ok(RouteFileFormat::Gpx);
        }
        if lower.ends_with(".kml") {
            return Ok(RouteFileFormat::Kml);
        }
        if lower.contains('.') {
            return Err(QxgError::InvalidArg(format!(
                "不支持的路线文件格式: {trimmed_name} (仅支持 .gpx / .kml)"
            )));
        }
    }
    let preview_len = content.len().min(4096);
    let preview = String::from_utf8_lossy(&content[..preview_len]).to_ascii_lowercase();
    if preview.contains("<gpx") {
        return Ok(RouteFileFormat::Gpx);
    }
    if preview.contains("<kml") {
        return Ok(RouteFileFormat::Kml);
    }
    Err(QxgError::InvalidArg(
        "无法识别路线文件格式: 仅支持 GPX (.gpx) 或 KML (.kml)".to_string(),
    ))
}

/// 解析 GPX 1.0/1.1 或 KML 2.2 路线文件，自动识别或按指定坐标系归一化，并测算全量指标与抽稀结果。
///
/// - `file_name`: 文件名（如 `"xiangshan.gpx"`、`"route.kml"`，传 `""` 或 `"auto"` 时按 XML 内容自动识别）
/// - `content`: UTF-8 XML 字节切片（最大 20 MiB）
/// - `source_coord_system`: 源坐标系（`None` / `""` / `"auto"` 时自动探测或默认 `WGS84`；支持 `wgs84` / `gcj02` / `bd09`）
pub fn parse_route(
    file_name: &str,
    content: &[u8],
    source_coord_system: Option<&str>,
) -> Result<ParsedRouteTrack, QxgError> {
    parse_route_with_config(
        file_name,
        content,
        source_coord_system,
        RouteMetricsConfig::default(),
    )
}

/// 使用自定义 [`RouteMetricsConfig`] 解析 GPX / KML 路线。
pub fn parse_route_with_config(
    file_name: &str,
    content: &[u8],
    source_coord_system: Option<&str>,
    config: RouteMetricsConfig,
) -> Result<ParsedRouteTrack, QxgError> {
    if content.is_empty() {
        return Err(QxgError::InvalidArg("路线文件内容为空".to_string()));
    }
    if content.len() > MAX_ROUTE_FILE_SIZE_BYTES {
        return Err(QxgError::InvalidArg(format!(
            "路线文件体积超限: {} 字节 (最大允许 {} 字节)",
            content.len(),
            MAX_ROUTE_FILE_SIZE_BYTES
        )));
    }
    let format = detect_route_format(file_name, content)?;
    let xml = std::str::from_utf8(content)
        .map_err(|e| QxgError::InvalidArg(format!("路线文件不是有效的 UTF-8 文本: {e}")))?;

    let explicit_coord_sys = match source_coord_system {
        Some(raw) if !raw.trim().is_empty() && !raw.trim().eq_ignore_ascii_case("auto") => {
            Some(CoordinateSystem::from_name(raw)?)
        }
        _ => None,
    };

    let events = tokenize_xml(xml)?;
    let mut buf = ParseBuffer::new(strip_extension(file_name), config.max_waypoints);
    match format {
        RouteFileFormat::Gpx => parse_gpx_events(&events, &mut buf)?,
        RouteFileFormat::Kml => parse_kml_events(&events, &mut buf)?,
    }

    let resolved_src_sys = explicit_coord_sys
        .or(buf.detected_coord_sys)
        .unwrap_or(CoordinateSystem::Wgs84);

    let raw_selected = if !buf.trk_points.is_empty() {
        buf.trk_points
    } else {
        buf.rte_fallback_points
    };

    if raw_selected.len() < 2 {
        return Err(QxgError::InvalidArg(format!(
            "有效轨迹点数量不足: 至少需要 2 个点, 实际 {} 个",
            raw_selected.len()
        )));
    }
    if raw_selected.len() > MAX_ROUTE_TRACK_POINTS {
        return Err(QxgError::InvalidArg(format!(
            "轨迹点数量超限: {} (最大允许 {})",
            raw_selected.len(),
            MAX_ROUTE_TRACK_POINTS
        )));
    }

    let normalized_points = normalize_raw_points(&raw_selected, resolved_src_sys, config.target_coord_system)?;
    let normalized_waypoints =
        normalize_waypoints(&buf.waypoints, resolved_src_sys, config.target_coord_system)?;

    let mut resolved_name = buf
        .track_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&buf.fallback_file_name)
        .to_string();
    truncate_chars_in_place(&mut resolved_name, 128);

    compute_route_metrics_internal(
        format.as_str(),
        &resolved_name,
        resolved_src_sys.as_str(),
        &normalized_points,
        &normalized_waypoints,
        config,
    )
}

/// 解析 GPX/KML 路线并直接返回 JSON 字符串（供 FFI / JNI 复用）。
pub fn parse_route_json(
    file_name: &str,
    content: &[u8],
    source_coord_system: Option<&str>,
) -> Result<String, QxgError> {
    let parsed = parse_route(file_name, content, source_coord_system)?;
    serde_json::to_string(&parsed).map_err(|e| QxgError::Serialization(e.to_string()))
}

/// 直接基于原始坐标点与路标计算路线全量指标、抽稀与高程剖面。
pub fn compute_route_metrics(
    file_format: &str,
    track_name: &str,
    source_coord_system: CoordinateSystem,
    raw_points: &[RawRoutePoint],
    waypoints: &[RouteExportWaypoint],
    config: RouteMetricsConfig,
) -> Result<ParsedRouteTrack, QxgError> {
    let valid_pts: Vec<RawRoutePoint> = raw_points
        .iter()
        .copied()
        .filter(|p| is_valid_route_lat_lng(p.lat, p.lng))
        .collect();
    if valid_pts.len() < 2 {
        return Err(QxgError::InvalidArg(format!(
            "有效轨迹点数量不足: 至少需要 2 个点, 实际 {}",
            valid_pts.len()
        )));
    }
    if valid_pts.len() > MAX_ROUTE_TRACK_POINTS {
        return Err(QxgError::InvalidArg(format!(
            "轨迹点数量超限: {} (最大允许 {})",
            valid_pts.len(),
            MAX_ROUTE_TRACK_POINTS
        )));
    }

    let normalized_pts =
        normalize_raw_points(&valid_pts, source_coord_system, config.target_coord_system)?;

    let mut raw_wps = Vec::new();
    for (idx, wp) in waypoints.iter().enumerate() {
        if raw_wps.len() >= config.max_waypoints {
            break;
        }
        if !is_valid_route_lat_lng(wp.latitude, wp.longitude) {
            continue;
        }
        let mut name = wp
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("打卡点{}", idx + 1));
        truncate_chars_in_place(&mut name, 64);
        let mut remark = wp.remark.as_deref().unwrap_or("").trim().to_string();
        truncate_chars_in_place(&mut remark, 255);
        let ele_m = wp
            .elevation_m
            .and_then(|e| sanitize_elevation(Some(e)))
            .map(|e| e.round() as i32);
        let cp_type = wp
            .checkpoint_type
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_uppercase())
            .unwrap_or_else(|| infer_checkpoint_type(&name, None));
        raw_wps.push(RawWaypoint {
            lat: wp.latitude,
            lng: wp.longitude,
            ele_m,
            name,
            remark,
            checkpoint_type: cp_type,
        });
    }
    let normalized_wps =
        normalize_waypoints(&raw_wps, source_coord_system, config.target_coord_system)?;

    let mut safe_name = track_name.trim().to_string();
    if safe_name.is_empty() {
        safe_name = default_track_name();
    }
    truncate_chars_in_place(&mut safe_name, 128);

    let fmt = if file_format.trim().is_empty() {
        "RAW"
    } else {
        file_format.trim()
    };

    compute_route_metrics_internal(
        fmt,
        &safe_name,
        source_coord_system.as_str(),
        &normalized_pts,
        &normalized_wps,
        config,
    )
}

/// JSON 协议直接计算路线指标与抽稀结果。
pub fn compute_route_metrics_json(request_json: &str) -> Result<String, QxgError> {
    let req: RouteMetricsRequest = serde_json::from_str(request_json)
        .map_err(|e| QxgError::InvalidArg(format!("路线指标请求 JSON 格式非法: {e}")))?;
    let src_sys = match req.source_coord_system.as_deref() {
        Some(s) if !s.trim().is_empty() => CoordinateSystem::from_name(s)?,
        _ => CoordinateSystem::Wgs84,
    };
    let config = req.config.unwrap_or_default();
    let parsed = compute_route_metrics(
        &req.file_format,
        &req.track_name,
        src_sys,
        &req.points,
        &req.waypoints,
        config,
    )?;
    serde_json::to_string(&parsed).map_err(|e| QxgError::Serialization(e.to_string()))
}

/// 导出标准 WGS-84 GPX 1.1 XML 字符串（供穿戴设备/地图 App 离线导入导航）。
pub fn export_gpx(request: &GpxExportRequest) -> Result<String, QxgError> {
    let src_sys = match request.coord_system.as_deref() {
        Some(s) if !s.trim().is_empty() => CoordinateSystem::from_name(s)?,
        _ => CoordinateSystem::Gcj02,
    };

    let mut valid_points = Vec::with_capacity(request.sampled_points.len());
    for pt in &request.sampled_points {
        if is_valid_route_lat_lng(pt.lat, pt.lng) {
            let wgs = convert_coord(pt.lat, pt.lng, src_sys, CoordinateSystem::Wgs84)?;
            let ele = sanitize_elevation(pt.ele);
            valid_points.push((wgs.lat, wgs.lng, ele));
        }
    }

    let mut valid_waypoints = Vec::with_capacity(request.waypoints.len());
    for wp in &request.waypoints {
        if is_valid_route_lat_lng(wp.latitude, wp.longitude) {
            let wgs = convert_coord(wp.latitude, wp.longitude, src_sys, CoordinateSystem::Wgs84)?;
            let ele_m = wp
                .elevation_m
                .and_then(|e| sanitize_elevation(Some(e)))
                .map(|e| e.round() as i32);
            valid_waypoints.push((
                wgs.lat,
                wgs.lng,
                ele_m,
                wp.name.as_deref().unwrap_or("").trim().to_string(),
                wp.remark.as_deref().unwrap_or("").trim().to_string(),
            ));
        }
    }

    if valid_points.is_empty() && valid_waypoints.is_empty() {
        return Err(QxgError::InvalidArg(
            "导出 GPX 失败: 至少需要 1 个有效轨迹点或路标点".to_string(),
        ));
    }

    let safe_name = request
        .track_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("GeoRegion Outdoor Route");

    let mut xml = String::with_capacity(4096);
    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str(
        "<gpx version=\"1.1\" creator=\"geo-region-rs-Geo\" xmlns=\"http://www.topografix.com/GPX/1/1\">\n",
    );
    xml.push_str("  <metadata>\n");
    xml.push_str("    <name>");
    push_xml_escaped(&mut xml, safe_name);
    xml.push_str("</name>\n");
    if let Some(desc) = request
        .description
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        xml.push_str("    <desc>");
        push_xml_escaped(&mut xml, desc);
        xml.push_str("</desc>\n");
    }
    xml.push_str("  </metadata>\n");

    for (lat, lng, ele_m, name, remark) in &valid_waypoints {
        xml.push_str(&format!("  <wpt lat=\"{:.6}\" lon=\"{:.6}\">\n", lat, lng));
        if let Some(ele) = ele_m {
            xml.push_str(&format!("    <ele>{ele}</ele>\n"));
        }
        if !name.is_empty() {
            xml.push_str("    <name>");
            push_xml_escaped(&mut xml, name);
            xml.push_str("</name>\n");
        }
        if !remark.is_empty() {
            xml.push_str("    <desc>");
            push_xml_escaped(&mut xml, remark);
            xml.push_str("</desc>\n");
        }
        xml.push_str("  </wpt>\n");
    }

    if !valid_points.is_empty() {
        xml.push_str("  <trk>\n");
        xml.push_str("    <name>");
        push_xml_escaped(&mut xml, safe_name);
        xml.push_str("</name>\n");
        xml.push_str("    <trkseg>\n");
        for (lat, lng, ele) in &valid_points {
            xml.push_str(&format!("      <trkpt lat=\"{:.6}\" lon=\"{:.6}\">", lat, lng));
            if let Some(e) = ele {
                xml.push_str(&format!("<ele>{:.1}</ele>", e));
            }
            xml.push_str("</trkpt>\n");
        }
        xml.push_str("    </trkseg>\n");
        xml.push_str("  </trk>\n");
    }

    xml.push_str("</gpx>\n");
    Ok(xml)
}

/// JSON 协议导出标准 WGS-84 GPX 1.1 XML 字符串。
pub fn export_gpx_from_json(request_json: &str) -> Result<String, QxgError> {
    let req: GpxExportRequest = serde_json::from_str(request_json)
        .map_err(|e| QxgError::InvalidArg(format!("GPX 导出请求 JSON 格式非法: {e}")))?;
    export_gpx(&req)
}

/// 将目标经纬度投影到抽稀轨迹折线上，返回垂直最短偏航距离（m）与沿线里程（km）。
pub fn project_onto_route(
    lat: f64,
    lng: f64,
    points: &[RouteSampledPoint],
) -> Result<PolylineProjection, QxgError> {
    validate_coord(lat, lng)?;
    if points.is_empty() {
        return Ok(PolylineProjection {
            off_route_meters: 0.0,
            distance_along_km: 0.0,
        });
    }
    if points.len() == 1 {
        let only = points[0];
        let dist = haversine_distance_meters(lat, lng, only.lat, only.lng)?;
        return Ok(PolylineProjection {
            off_route_meters: dist,
            distance_along_km: only.dist_km,
        });
    }

    let cos_lat = lat.to_radians().cos().max(0.1);
    let meters_per_deg_lng = METERS_PER_DEGREE_LAT * cos_lat;
    let mut best_dist_sq = f64::MAX;
    let mut best_along_km = 0.0;

    for pair in points.windows(2) {
        let p1 = pair[0];
        let p2 = pair[1];
        let x1 = (p1.lng - lng) * meters_per_deg_lng;
        let y1 = (p1.lat - lat) * METERS_PER_DEGREE_LAT;
        let x2 = (p2.lng - lng) * meters_per_deg_lng;
        let y2 = (p2.lat - lat) * METERS_PER_DEGREE_LAT;
        let dx = x2 - x1;
        let dy = y2 - y1;
        let len_sq = dx * dx + dy * dy;
        let t = if len_sq > 1e-9 {
            (-(x1 * dx + y1 * dy) / len_sq).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let proj_x = x1 + t * dx;
        let proj_y = y1 + t * dy;
        let dist_sq = proj_x * proj_x + proj_y * proj_y;
        if dist_sq < best_dist_sq {
            best_dist_sq = dist_sq;
            best_along_km = p1.dist_km + t * (p2.dist_km - p1.dist_km);
        }
    }

    Ok(PolylineProjection {
        off_route_meters: best_dist_sq.sqrt(),
        distance_along_km: best_along_km,
    })
}

/// JSON 协议点到轨迹投影计算。
pub fn project_onto_route_json(
    lat: f64,
    lng: f64,
    sampled_points_json: &str,
) -> Result<String, QxgError> {
    let points: Vec<RouteSampledPoint> = serde_json::from_str(sampled_points_json)
        .map_err(|e| QxgError::InvalidArg(format!("轨迹点数组 JSON 格式非法: {e}")))?;
    let proj = project_onto_route(lat, lng, &points)?;
    serde_json::to_string(&proj).map_err(|e| QxgError::Serialization(e.to_string()))
}

// ============================================================================
// 内部几何与指标计算实现
// ============================================================================

fn normalize_raw_points(
    points: &[RawRoutePoint],
    src: CoordinateSystem,
    dst: CoordinateSystem,
) -> Result<Vec<RawRoutePoint>, QxgError> {
    let mut out = Vec::with_capacity(points.len());
    for pt in points {
        let converted = convert_coord(pt.lat, pt.lng, src, dst)?;
        out.push(RawRoutePoint {
            lat: converted.lat,
            lng: converted.lng,
            ele: sanitize_elevation(pt.ele),
        });
    }
    Ok(out)
}

fn normalize_waypoints(
    waypoints: &[RawWaypoint],
    src: CoordinateSystem,
    dst: CoordinateSystem,
) -> Result<Vec<RawWaypoint>, QxgError> {
    let mut out = Vec::with_capacity(waypoints.len());
    for wp in waypoints {
        let converted = convert_coord(wp.lat, wp.lng, src, dst)?;
        out.push(RawWaypoint {
            lat: scale_coord(converted.lat),
            lng: scale_coord(converted.lng),
            ele_m: wp.ele_m,
            name: wp.name.clone(),
            remark: wp.remark.clone(),
            checkpoint_type: wp.checkpoint_type.clone(),
        });
    }
    Ok(out)
}

fn compute_route_metrics_internal(
    file_format: &str,
    track_name: &str,
    source_coord_system: &str,
    points: &[RawRoutePoint],
    waypoints: &[RawWaypoint],
    config: RouteMetricsConfig,
) -> Result<ParsedRouteTrack, QxgError> {
    let n = points.len();
    let mut cum_dist_meters = vec![0.0; n];
    let mut min_lat = f64::MAX;
    let mut max_lat = -f64::MAX;
    let mut min_lng = f64::MAX;
    let mut max_lng = -f64::MAX;

    let mut anchor_ele: Option<f64> = None;
    let mut gain_m = 0.0;
    let mut loss_m = 0.0;
    let mut min_ele: Option<f64> = None;
    let mut max_ele: Option<f64> = None;
    let mut peak_index = 0usize;
    let deadband = config.elevation_deadband_meters.max(0.0);
    let smooth_win = config.elevation_smoothing_window.max(1);
    let mut ele_window: VecDeque<f64> = VecDeque::with_capacity(smooth_win);

    for i in 0..n {
        let pt = points[i];
        if i > 0 {
            let prev = points[i - 1];
            cum_dist_meters[i] = cum_dist_meters[i - 1]
                + haversine_distance_meters(prev.lat, prev.lng, pt.lat, pt.lng)?;
        }
        min_lat = min_lat.min(pt.lat);
        max_lat = max_lat.max(pt.lat);
        min_lng = min_lng.min(pt.lng);
        max_lng = max_lng.max(pt.lng);

        if let Some(ele) = sanitize_elevation(pt.ele) {
            min_ele = Some(min_ele.map_or(ele, |m| m.min(ele)));
            if max_ele.is_none_or(|m| ele > m) {
                max_ele = Some(ele);
                peak_index = i;
            }
            let smoothed = if smooth_win == 1 {
                ele
            } else {
                if ele_window.len() >= smooth_win {
                    ele_window.pop_front();
                }
                ele_window.push_back(ele);
                ele_window.iter().sum::<f64>() / (ele_window.len() as f64)
            };
            match anchor_ele {
                None => anchor_ele = Some(smoothed),
                Some(anchor) if smoothed - anchor >= deadband => {
                    gain_m += smoothed - anchor;
                    anchor_ele = Some(smoothed);
                }
                Some(anchor) if anchor - smoothed >= deadband => {
                    loss_m += anchor - smoothed;
                    anchor_ele = Some(smoothed);
                }
                _ => {}
            }
        }
    }

    let total_dist_km = cum_dist_meters[n - 1] / 1000.0;
    let sampled_points = downsample_rdp(
        points,
        &cum_dist_meters,
        peak_index,
        config.max_sampled_points.max(2),
    );
    let elevation_profile = build_elevation_profile(
        points,
        &cum_dist_meters,
        config.max_elevation_profile_points.max(2),
    );
    let sorted_waypoints = project_and_sort_waypoints(waypoints, &sampled_points)?;

    let first = points[0];
    let last = points[n - 1];
    Ok(ParsedRouteTrack {
        file_format: file_format.to_string(),
        track_name: track_name.to_string(),
        source_coord_system: source_coord_system.to_string(),
        distance_km: scale_distance_km(total_dist_km),
        elevation_gain_m: gain_m.round() as i32,
        elevation_loss_m: loss_m.round() as i32,
        min_elevation_m: min_ele.map(|e| e.round() as i32),
        max_elevation_m: max_ele.map(|e| e.round() as i32),
        start_lat: scale_coord(first.lat),
        start_lng: scale_coord(first.lng),
        end_lat: scale_coord(last.lat),
        end_lng: scale_coord(last.lng),
        min_lat: scale_coord(min_lat),
        max_lat: scale_coord(max_lat),
        min_lng: scale_coord(min_lng),
        max_lng: scale_coord(max_lng),
        raw_point_count: n,
        sampled_points,
        elevation_profile,
        waypoints: sorted_waypoints,
    })
}

fn downsample_rdp(
    raw: &[RawRoutePoint],
    cum_dist_meters: &[f64],
    peak_index: usize,
    max_sampled_points: usize,
) -> Vec<RouteSampledPoint> {
    let n = raw.len();
    let mut keep;
    if n <= max_sampled_points {
        keep = vec![true; n];
    } else {
        keep = vec![false; n];
        let mut tolerance = INITIAL_RDP_TOLERANCE_DEG;
        let mut kept_count = n;
        let mut stack = Vec::with_capacity(64);
        for _ in 0..12 {
            if kept_count <= max_sampled_points {
                break;
            }
            let mut attempt = vec![false; n];
            attempt[0] = true;
            attempt[n - 1] = true;
            rdp_mark_iterative(raw, tolerance, &mut attempt, &mut stack);
            attempt[peak_index] = true;
            kept_count = attempt.iter().filter(|&&f| f).count();
            keep = attempt;
            tolerance *= 1.65;
        }
        if kept_count > max_sampled_points {
            keep = uniform_stride_mask(n, max_sampled_points, peak_index);
        }
    }

    let mut result = Vec::with_capacity(max_sampled_points.min(n));
    for (i, &k) in keep.iter().enumerate() {
        if k {
            let pt = raw[i];
            let clean_ele = sanitize_elevation(pt.ele);
            result.push(RouteSampledPoint {
                lat: round_double(pt.lat, 6),
                lng: round_double(pt.lng, 6),
                ele: clean_ele.map(|e| round_double(e, 1)),
                dist_km: round_double(cum_dist_meters[i] / 1000.0, 2),
            });
        }
    }
    result
}

fn rdp_mark_iterative(
    pts: &[RawRoutePoint],
    tolerance: f64,
    keep: &mut [bool],
    stack: &mut Vec<(usize, usize)>,
) {
    if pts.len() <= 2 {
        return;
    }
    stack.clear();
    stack.push((0, pts.len() - 1));
    while let Some((start, end)) = stack.pop() {
        if end - start <= 1 {
            continue;
        }
        let a = pts[start];
        let b = pts[end];
        let mut max_dist = -1.0;
        let mut max_idx = start;
        for (i, pt) in pts.iter().enumerate().take(end).skip(start + 1) {
            let d = perpendicular_distance_deg(*pt, a, b);
            if d > max_dist {
                max_dist = d;
                max_idx = i;
            }
        }
        if max_dist > tolerance && max_idx > start {
            keep[max_idx] = true;
            stack.push((start, max_idx));
            stack.push((max_idx, end));
        }
    }
}

#[inline]
fn perpendicular_distance_deg(p: RawRoutePoint, a: RawRoutePoint, b: RawRoutePoint) -> f64 {
    let dx = b.lng - a.lng;
    let dy = b.lat - a.lat;
    if dx.abs() < 1e-12 && dy.abs() < 1e-12 {
        return (p.lng - a.lng).hypot(p.lat - a.lat);
    }
    let num = (dy * p.lng - dx * p.lat + b.lng * a.lat - b.lat * a.lng).abs();
    num / dx.hypot(dy)
}

fn uniform_stride_mask(n: usize, max_keep: usize, peak_index: usize) -> Vec<bool> {
    let mut mask = vec![false; n];
    mask[0] = true;
    mask[n - 1] = true;
    mask[peak_index] = true;
    let slots = max_keep.saturating_sub(1).max(1);
    for i in 1..slots {
        let idx = ((i as f64) * ((n - 1) as f64) / (slots as f64)).round() as usize;
        mask[idx.min(n - 1)] = true;
    }
    mask
}

fn build_elevation_profile(
    raw: &[RawRoutePoint],
    cum_dist_meters: &[f64],
    max_profile_points: usize,
) -> Vec<RouteElevationPoint> {
    let ele_indices: Vec<usize> = raw
        .iter()
        .enumerate()
        .filter_map(|(i, p)| sanitize_elevation(p.ele).map(|_| i))
        .collect();
    if ele_indices.len() < 2 {
        return Vec::new();
    }

    let target_count = max_profile_points.min(ele_indices.len());
    let start_meters = cum_dist_meters[ele_indices[0]];
    let end_meters = cum_dist_meters[ele_indices[ele_indices.len() - 1]];
    let span_meters = end_meters - start_meters;

    let mut profile = Vec::with_capacity(target_count);
    if span_meters <= 1.0 {
        for k in 0..target_count {
            let pos = ((k as f64) * ((ele_indices.len() - 1) as f64)
                / ((target_count - 1).max(1) as f64))
                .round() as usize;
            let raw_idx = ele_indices[pos.min(ele_indices.len() - 1)];
            profile.push(RouteElevationPoint {
                distance_km: round_double(cum_dist_meters[raw_idx] / 1000.0, 2),
                elevation_m: raw[raw_idx].ele.unwrap_or(0.0).round() as i32,
                grade_pct: 0.0,
            });
        }
        return profile;
    }

    let mut cursor = 0usize;
    for k in 0..target_count {
        let target_dist_m = start_meters + (span_meters * (k as f64)) / ((target_count - 1) as f64);
        while cursor < ele_indices.len() - 2
            && cum_dist_meters[ele_indices[cursor + 1]] < target_dist_m
        {
            cursor += 1;
        }
        let i1 = ele_indices[cursor];
        let i2 = ele_indices[(cursor + 1).min(ele_indices.len() - 1)];
        let d1 = cum_dist_meters[i1];
        let d2 = cum_dist_meters[i2];
        let e1 = raw[i1].ele.unwrap_or(0.0);
        let e2 = raw[i2].ele.unwrap_or(0.0);
        let ratio = if d2 > d1 {
            ((target_dist_m - d1) / (d2 - d1)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let interp_ele = e1 + ratio * (e2 - e1);

        let mut grade_pct = 0.0;
        if let Some(prev) = profile.last() {
            let delta_dist_m = target_dist_m - prev.distance_km * 1000.0;
            if delta_dist_m > 1.0 {
                grade_pct = ((interp_ele - (prev.elevation_m as f64)) / delta_dist_m) * 100.0;
                grade_pct = grade_pct.clamp(-MAX_GRADE_PCT, MAX_GRADE_PCT);
            }
        }
        profile.push(RouteElevationPoint {
            distance_km: round_double(target_dist_m / 1000.0, 2),
            elevation_m: interp_ele.round() as i32,
            grade_pct: round_double(grade_pct, 1),
        });
    }
    profile
}

fn project_and_sort_waypoints(
    waypoints: &[RawWaypoint],
    sampled_points: &[RouteSampledPoint],
) -> Result<Vec<RouteWaypointSnapshot>, QxgError> {
    if waypoints.is_empty() {
        return Ok(Vec::new());
    }
    let mut enriched = Vec::with_capacity(waypoints.len());
    for wp in waypoints {
        let proj = project_onto_route(wp.lat, wp.lng, sampled_points)?;
        enriched.push(RouteWaypointSnapshot {
            name: wp.name.clone(),
            checkpoint_type: wp.checkpoint_type.clone(),
            latitude: wp.lat,
            longitude: wp.lng,
            elevation_m: wp.ele_m,
            distance_from_start_km: scale_distance_km(proj.distance_along_km),
            remark: wp.remark.clone(),
        });
    }
    enriched.sort_by(|a, b| {
        a.distance_from_start_km
            .partial_cmp(&b.distance_from_start_km)
            .unwrap_or(Ordering::Equal)
    });
    Ok(enriched)
}

#[inline]
fn sanitize_elevation(ele: Option<f64>) -> Option<f64> {
    let val = ele?;
    if !val.is_finite() || !(MIN_VALID_ELEVATION_M..=MAX_VALID_ELEVATION_M).contains(&val) {
        return None;
    }
    Some(val)
}

#[inline]
fn round_double(val: f64, scale: u32) -> f64 {
    let factor = 10_f64.powi(scale as i32);
    (val * factor).round() / factor
}

#[inline]
fn scale_coord(val: f64) -> f64 {
    round_double(val, 6)
}

#[inline]
fn scale_distance_km(km: f64) -> f64 {
    round_double(km, 2)
}

fn push_xml_escaped(out: &mut String, raw: &str) {
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
}

fn truncate_chars_in_place(s: &mut String, max_chars: usize) {
    if let Some((idx, _)) = s.char_indices().nth(max_chars) {
        s.truncate(idx);
    }
}

fn strip_extension(file_name: &str) -> String {
    let trimmed = file_name.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
        return default_track_name();
    }
    let last_part = trimmed
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(trimmed);
    if let Some(dot) = last_part.rfind('.') {
        if dot > 0 {
            return last_part[..dot].to_string();
        }
    }
    last_part.to_string()
}

// ============================================================================
// 零外部依赖防 XXE XML 流式分词与 GPX / KML 状态机解析器
// ============================================================================

#[derive(Debug)]
enum XmlEvent {
    Start {
        name: String,
        attrs: Vec<(String, String)>,
    },
    Text(String),
    End {
        name: String,
    },
}

fn tokenize_xml(raw_xml: &str) -> Result<Vec<XmlEvent>, QxgError> {
    let input = raw_xml.strip_prefix('\u{FEFF}').unwrap_or(raw_xml);
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut pos = 0usize;
    let mut events = Vec::with_capacity(512);
    let mut stack: Vec<String> = Vec::with_capacity(16);

    while pos < len {
        if bytes[pos] == b'<' {
            if input[pos..].starts_with("<!--") {
                let Some(end_rel) = input[pos + 4..].find("-->") else {
                    return Err(QxgError::InvalidArg("XML 注释未闭合".to_string()));
                };
                pos += 4 + end_rel + 3;
                continue;
            }
            if input[pos..].starts_with("<![CDATA[") {
                let Some(end_rel) = input[pos + 9..].find("]]>") else {
                    return Err(QxgError::InvalidArg("XML CDATA 段未闭合".to_string()));
                };
                let cdata = &input[pos + 9..pos + 9 + end_rel];
                if !cdata.is_empty() {
                    events.push(XmlEvent::Text(cdata.to_string()));
                }
                pos += 9 + end_rel + 3;
                continue;
            }
            if input[pos..].starts_with("<?") {
                let Some(end_rel) = input[pos + 2..].find("?>") else {
                    return Err(QxgError::InvalidArg("XML 处理指令未闭合".to_string()));
                };
                pos += 2 + end_rel + 2;
                continue;
            }
            if input[pos..].starts_with("<!") {
                let upper_prefix = input[pos..len.min(pos + 16)].to_ascii_uppercase();
                if upper_prefix.starts_with("<!DOCTYPE") || upper_prefix.starts_with("<!ENTITY") {
                    return Err(QxgError::InvalidArg(
                        "禁止包含 DOCTYPE 或 ENTITY 声明 (XXE 防护)".to_string(),
                    ));
                }
                return Err(QxgError::InvalidArg("不支持的 XML 声明语法".to_string()));
            }
            if input[pos..].starts_with("</") {
                let Some(end_rel) = input[pos + 2..].find('>') else {
                    return Err(QxgError::InvalidArg("XML 结束标签未闭合".to_string()));
                };
                let raw_name = input[pos + 2..pos + 2 + end_rel].trim();
                let local = local_tag_name(raw_name);
                if local.is_empty() {
                    return Err(QxgError::InvalidArg("空的 XML 结束标签".to_string()));
                }
                match stack.pop() {
                    Some(expected) if expected == local => {}
                    Some(expected) => {
                        return Err(QxgError::InvalidArg(format!(
                            "XML 标签不匹配: 期望 </{expected}>, 实际 </{local}>"
                        )));
                    }
                    None => {
                        return Err(QxgError::InvalidArg(format!(
                            "多余的 XML 结束标签 </{local}>"
                        )));
                    }
                }
                events.push(XmlEvent::End {
                    name: local.to_string(),
                });
                pos += 2 + end_rel + 1;
                continue;
            }

            // 普通起始标签 <tag attr="val" ...> 或自闭合 <tag .../>
            let tag_end = find_tag_end(input, pos + 1)?;
            let inner = input[pos + 1..tag_end].trim();
            let self_closing = inner.ends_with('/');
            let tag_body = if self_closing {
                inner[..inner.len() - 1].trim_end()
            } else {
                inner
            };
            let (raw_name, attrs) = parse_tag_and_attrs(tag_body)?;
            let local = local_tag_name(raw_name).to_string();
            if local.is_empty() {
                return Err(QxgError::InvalidArg("空的 XML 标签名".to_string()));
            }

            events.push(XmlEvent::Start {
                name: local.clone(),
                attrs,
            });
            if self_closing {
                events.push(XmlEvent::End { name: local });
            } else {
                stack.push(local);
            }
            pos = tag_end + 1;
        } else {
            let next_lt = input[pos..].find('<').map_or(len, |rel| pos + rel);
            let raw_text = &input[pos..next_lt];
            if !raw_text.is_empty() {
                let decoded = unescape_xml(raw_text)?;
                events.push(XmlEvent::Text(decoded));
            }
            pos = next_lt;
        }
    }

    if !stack.is_empty() {
        return Err(QxgError::InvalidArg(format!(
            "XML 标签未闭合: {}",
            stack.join("/")
        )));
    }
    if events.is_empty() {
        return Err(QxgError::InvalidArg("无效的空 XML 文档".to_string()));
    }
    Ok(events)
}

fn find_tag_end(input: &str, start: usize) -> Result<usize, QxgError> {
    let bytes = input.as_bytes();
    let mut quote: Option<u8> = None;
    let mut i = start;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Ok(i),
            None if b == b'<' => {
                return Err(QxgError::InvalidArg("XML 标签内部出现非法 '<'".to_string()));
            }
            None => {}
        }
        i += 1;
    }
    Err(QxgError::InvalidArg("XML 起始标签未闭合".to_string()))
}

fn parse_tag_and_attrs(body: &str) -> Result<(&str, Vec<(String, String)>), QxgError> {
    let bytes = body.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i < len && !bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    let tag_name = &body[..i];
    let mut attrs = Vec::new();

    while i < len {
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }
        let name_start = i;
        while i < len && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' {
            i += 1;
        }
        let attr_name = local_tag_name(&body[name_start..i]).to_string();
        if attr_name.is_empty() {
            return Err(QxgError::InvalidArg("XML 属性名为空".to_string()));
        }
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len || bytes[i] != b'=' {
            return Err(QxgError::InvalidArg(format!(
                "XML 属性 {attr_name} 缺少 '='"
            )));
        }
        i += 1;
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len || (bytes[i] != b'"' && bytes[i] != b'\'') {
            return Err(QxgError::InvalidArg(format!(
                "XML 属性 {attr_name} 缺少引号"
            )));
        }
        let q = bytes[i];
        i += 1;
        let val_start = i;
        while i < len && bytes[i] != q {
            i += 1;
        }
        if i >= len {
            return Err(QxgError::InvalidArg(format!(
                "XML 属性 {attr_name} 值未闭合"
            )));
        }
        let raw_val = &body[val_start..i];
        i += 1;
        attrs.push((attr_name, unescape_xml(raw_val)?));
    }

    Ok((tag_name, attrs))
}

#[inline]
fn local_tag_name(raw: &str) -> &str {
    raw.rsplit(':').next().unwrap_or(raw).trim()
}

fn unescape_xml(raw: &str) -> Result<String, QxgError> {
    if !raw.contains('&') {
        return Ok(raw.to_string());
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp_idx) = rest.find('&') {
        out.push_str(&rest[..amp_idx]);
        let after_amp = &rest[amp_idx + 1..];
        let Some(semi_idx) = after_amp.find(';') else {
            return Err(QxgError::InvalidArg("XML 实体引用缺少分号".to_string()));
        };
        let entity = &after_amp[..semi_idx];
        match entity {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                let code = u32::from_str_radix(&entity[2..], 16).map_err(|_| {
                    QxgError::InvalidArg(format!("非法十六进制 XML 字符实体: &{entity};"))
                })?;
                let ch = char::from_u32(code).ok_or_else(|| {
                    QxgError::InvalidArg(format!("无效 Unicode 码点: &{entity};"))
                })?;
                out.push(ch);
            }
            _ if entity.starts_with('#') => {
                let code = entity[1..].parse::<u32>().map_err(|_| {
                    QxgError::InvalidArg(format!("非法十进制 XML 字符实体: &{entity};"))
                })?;
                let ch = char::from_u32(code).ok_or_else(|| {
                    QxgError::InvalidArg(format!("无效 Unicode 码点: &{entity};"))
                })?;
                out.push(ch);
            }
            _ => {
                return Err(QxgError::InvalidArg(format!(
                    "未定义或不允许的 XML 实体引用: &{entity};"
                )));
            }
        }
        rest = &after_amp[semi_idx + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

#[derive(Debug, Clone)]
struct RawWaypoint {
    lat: f64,
    lng: f64,
    ele_m: Option<i32>,
    name: String,
    remark: String,
    checkpoint_type: String,
}

struct ParseBuffer {
    fallback_file_name: String,
    max_waypoints: usize,
    track_name: Option<String>,
    has_primary_track_name: bool,
    detected_coord_sys: Option<CoordinateSystem>,
    trk_points: Vec<RawRoutePoint>,
    rte_fallback_points: Vec<RawRoutePoint>,
    waypoints: Vec<RawWaypoint>,
}

impl ParseBuffer {
    fn new(fallback_file_name: String, max_waypoints: usize) -> Self {
        Self {
            fallback_file_name,
            max_waypoints,
            track_name: None,
            has_primary_track_name: false,
            detected_coord_sys: None,
            trk_points: Vec::new(),
            rte_fallback_points: Vec::new(),
            waypoints: Vec::new(),
        }
    }

    fn push_point(&mut self, to_rte: bool, lat: f64, lng: f64, ele: Option<f64>) -> Result<(), QxgError> {
        if !is_valid_route_lat_lng(lat, lng) {
            return Ok(());
        }
        let target = if to_rte {
            &mut self.rte_fallback_points
        } else {
            &mut self.trk_points
        };
        if target.len() >= MAX_ROUTE_TRACK_POINTS {
            return Err(QxgError::InvalidArg(format!(
                "轨迹点数量超限: 超过最大允许点数 {MAX_ROUTE_TRACK_POINTS}"
            )));
        }
        target.push(RawRoutePoint {
            lat,
            lng,
            ele: sanitize_elevation(ele),
        });
        Ok(())
    }

    fn push_waypoint(
        &mut self,
        lat: f64,
        lng: f64,
        ele: Option<f64>,
        name: Option<String>,
        desc: Option<String>,
        sym: Option<String>,
    ) {
        if self.waypoints.len() >= self.max_waypoints || !is_valid_route_lat_lng(lat, lng) {
            return;
        }
        let mut clean_name = name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("打卡点{}", self.waypoints.len() + 1));
        truncate_chars_in_place(&mut clean_name, 64);

        let mut remark = desc.as_deref().unwrap_or("").trim().to_string();
        truncate_chars_in_place(&mut remark, 255);

        let ele_m = sanitize_elevation(ele).map(|e| e.round() as i32);
        let checkpoint_type = infer_checkpoint_type(&clean_name, sym.as_deref());
        self.waypoints.push(RawWaypoint {
            lat,
            lng,
            ele_m,
            name: clean_name,
            remark,
            checkpoint_type,
        });
    }
}

fn detect_coord_sys_from_hint(text: &str) -> Option<CoordinateSystem> {
    let lower = text.to_ascii_lowercase();
    if lower.contains("gcj02") || lower.contains("gcj-02") {
        return Some(CoordinateSystem::Gcj02);
    }
    if lower.contains("bd09") || lower.contains("bd-09") {
        return Some(CoordinateSystem::Bd09);
    }
    if lower.contains("wgs84") || lower.contains("wgs-84") {
        return Some(CoordinateSystem::Wgs84);
    }
    None
}

fn parse_gpx_events(events: &[XmlEvent], buf: &mut ParseBuffer) -> Result<(), QxgError> {
    let mut stack: Vec<String> = Vec::with_capacity(8);
    let mut text = String::new();
    let mut seen_gpx_root = false;

    let mut cur_lat = f64::NAN;
    let mut cur_lng = f64::NAN;
    let mut cur_ele: Option<f64> = None;
    let mut cur_name: Option<String> = None;
    let mut cur_desc: Option<String> = None;
    let mut cur_sym: Option<String> = None;

    for ev in events {
        match ev {
            XmlEvent::Start { name: tag, attrs } => {
                if stack.is_empty() {
                    if tag == "gpx" {
                        seen_gpx_root = true;
                        for (k, v) in attrs {
                            if k == "creator" && buf.detected_coord_sys.is_none() {
                                buf.detected_coord_sys = detect_coord_sys_from_hint(v);
                            }
                        }
                    } else {
                        return Err(QxgError::InvalidArg(format!(
                            "非法 GPX 根节点: <{tag}> (期望 <gpx>)"
                        )));
                    }
                }
                stack.push(tag.clone());
                text.clear();
                if tag == "trkpt" || tag == "rtept" || tag == "wpt" {
                    cur_lat = find_attr_f64(attrs, "lat").unwrap_or(f64::NAN);
                    cur_lng = find_attr_f64(attrs, "lon").unwrap_or(f64::NAN);
                    cur_ele = None;
                    cur_name = None;
                    cur_desc = None;
                    cur_sym = None;
                }
            }
            XmlEvent::Text(chunk) => text.push_str(chunk),
            XmlEvent::End { name: tag } => {
                let val = text.trim();
                let parent = stack
                    .len()
                    .checked_sub(2)
                    .and_then(|idx| stack.get(idx))
                    .map(String::as_str)
                    .unwrap_or("");

                if tag == "name" && !val.is_empty() {
                    if parent == "trk" && !buf.has_primary_track_name {
                        buf.track_name = Some(val.to_string());
                        buf.has_primary_track_name = true;
                    } else if (parent == "rte" || parent == "metadata") && buf.track_name.is_none()
                    {
                        buf.track_name = Some(val.to_string());
                    } else if parent == "wpt" {
                        cur_name = Some(val.to_string());
                    }
                } else if (tag == "desc" || tag == "keywords")
                    && parent == "metadata"
                    && !val.is_empty()
                    && buf.detected_coord_sys.is_none()
                {
                    buf.detected_coord_sys = detect_coord_sys_from_hint(val);
                } else if tag == "ele" {
                    cur_ele = parse_f64_safe(val);
                } else if tag == "desc" && parent == "wpt" {
                    cur_desc = Some(val.to_string());
                } else if tag == "sym" && parent == "wpt" {
                    cur_sym = Some(val.to_string());
                } else if tag == "trkpt" {
                    buf.push_point(false, cur_lat, cur_lng, cur_ele)?;
                } else if tag == "rtept" {
                    buf.push_point(true, cur_lat, cur_lng, cur_ele)?;
                } else if tag == "wpt" {
                    buf.push_waypoint(
                        cur_lat,
                        cur_lng,
                        cur_ele,
                        cur_name.take(),
                        cur_desc.take(),
                        cur_sym.take(),
                    );
                }

                stack.pop();
                text.clear();
            }
        }
    }

    if !seen_gpx_root {
        return Err(QxgError::InvalidArg("缺少 <gpx> 根节点".to_string()));
    }
    Ok(())
}

fn parse_kml_events(events: &[XmlEvent], buf: &mut ParseBuffer) -> Result<(), QxgError> {
    let mut stack: Vec<String> = Vec::with_capacity(12);
    let mut text = String::new();
    let mut seen_kml_root = false;

    let mut in_placemark = false;
    let mut in_point = false;
    let mut in_line_string = false;
    let mut in_track = false;
    let mut pm_name: Option<String> = None;
    let mut pm_desc: Option<String> = None;
    let mut pm_point: Option<(f64, f64, Option<f64>)> = None;

    for ev in events {
        match ev {
            XmlEvent::Start { name: tag, .. } => {
                if stack.is_empty() {
                    if tag == "kml" {
                        seen_kml_root = true;
                    } else {
                        return Err(QxgError::InvalidArg(format!(
                            "非法 KML 根节点: <{tag}> (期望 <kml>)"
                        )));
                    }
                }
                stack.push(tag.clone());
                text.clear();
                if tag == "Placemark" {
                    in_placemark = true;
                    pm_name = None;
                    pm_desc = None;
                    pm_point = None;
                } else if tag == "Point" {
                    in_point = true;
                } else if tag == "LineString" {
                    in_line_string = true;
                } else if tag == "Track" {
                    in_track = true;
                }
            }
            XmlEvent::Text(chunk) => text.push_str(chunk),
            XmlEvent::End { name: tag } => {
                let val = text.trim();
                let parent = stack
                    .len()
                    .checked_sub(2)
                    .and_then(|idx| stack.get(idx))
                    .map(String::as_str)
                    .unwrap_or("");

                if tag == "name" && !val.is_empty() {
                    if in_placemark && parent == "Placemark" {
                        pm_name = Some(val.to_string());
                    } else if (parent == "Document" || parent == "Folder")
                        && buf.track_name.is_none()
                    {
                        buf.track_name = Some(val.to_string());
                    }
                } else if tag == "description" && in_placemark && parent == "Placemark" {
                    pm_desc = Some(val.to_string());
                } else if (tag == "description" || tag == "srsName" || tag == "coordSystem")
                    && !in_placemark
                    && !val.is_empty()
                    && buf.detected_coord_sys.is_none()
                {
                    buf.detected_coord_sys = detect_coord_sys_from_hint(val);
                } else if tag == "coordinates" && !val.is_empty() {
                    if in_line_string {
                        for token in val.split_whitespace() {
                            if let Some((lat, lng, ele)) = parse_kml_tuple(token) {
                                buf.push_point(false, lat, lng, ele)?;
                            }
                        }
                    } else if in_point && in_placemark {
                        if let Some(parsed) = parse_kml_tuple(val) {
                            pm_point = Some(parsed);
                        }
                    }
                } else if tag == "coord" && in_track && !val.is_empty() {
                    if let Some((lat, lng, ele)) = parse_gx_coord_tuple(val) {
                        buf.push_point(false, lat, lng, ele)?;
                    }
                } else if tag == "Point" {
                    in_point = false;
                } else if tag == "LineString" {
                    in_line_string = false;
                } else if tag == "Track" {
                    in_track = false;
                } else if tag == "Placemark" {
                    if let Some((lat, lng, ele)) = pm_point.take() {
                        buf.push_waypoint(
                            lat,
                            lng,
                            ele,
                            pm_name.take(),
                            pm_desc.take(),
                            None,
                        );
                    } else if let Some(name) = pm_name.take() {
                        if !name.trim().is_empty() && buf.track_name.is_none() {
                            buf.track_name = Some(name);
                        }
                    }
                    in_placemark = false;
                }

                stack.pop();
                text.clear();
            }
        }
    }

    if !seen_kml_root {
        return Err(QxgError::InvalidArg("缺少 <kml> 根节点".to_string()));
    }
    Ok(())
}

/// KML `<coordinates>` tuple 格式：`lon,lat[,ele]`
fn parse_kml_tuple(token: &str) -> Option<(f64, f64, Option<f64>)> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut parts = trimmed.split(',');
    let lng = parse_f64_safe(parts.next()?)?;
    let lat = parse_f64_safe(parts.next()?)?;
    let ele = parts.next().and_then(parse_f64_safe);
    Some((lat, lng, ele))
}

/// KML `<gx:coord>` 格式：`lon lat [ele]`
fn parse_gx_coord_tuple(raw: &str) -> Option<(f64, f64, Option<f64>)> {
    let mut parts = raw.split_whitespace();
    let lng = parse_f64_safe(parts.next()?)?;
    let lat = parse_f64_safe(parts.next()?)?;
    let ele = parts.next().and_then(parse_f64_safe);
    Some((lat, lng, ele))
}

fn find_attr_f64(attrs: &[(String, String)], key: &str) -> Option<f64> {
    attrs
        .iter()
        .find(|(k, _)| k == key)
        .and_then(|(_, v)| parse_f64_safe(v))
}

fn parse_f64_safe(raw: &str) -> Option<f64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let val = s.parse::<f64>().ok()?;
    val.is_finite().then_some(val)
}

fn infer_checkpoint_type(name: &str, sym: Option<&str>) -> String {
    let combined = format!("{} {}", name, sym.unwrap_or("")).to_ascii_lowercase();
    if combined.contains("起点") || combined.contains("出发") || combined.contains("start") {
        return "START".to_string();
    }
    if combined.contains("终点") || combined.contains("finish") || combined.contains("end") {
        return "FINISH".to_string();
    }
    if combined.contains("补给")
        || combined.contains("营地")
        || combined.contains("水源")
        || combined.contains("supply")
        || combined.contains("water")
        || combined.contains("camp")
    {
        return "SUPPLY".to_string();
    }
    if combined.contains("山顶")
        || combined.contains("峰")
        || combined.contains("垭口")
        || combined.contains("summit")
        || combined.contains("peak")
        || combined.contains("pass")
    {
        return "SUMMIT".to_string();
    }
    "WAYPOINT".to_string()
}

// ============================================================================
// 单元测试
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coord::wgs84_to_gcj02;

    #[test]
    fn test_parse_gpx_deadband_waypoints_and_wgs84_to_gcj02() {
        let gpx = r#"<?xml version="1.0" encoding="UTF-8"?>
<gpx version="1.1" creator="GeoRegionTest">
  <metadata><name>香山拉练环线</name></metadata>
  <wpt lat="39.992000" lon="116.192000">
    <name>鬼见愁山顶</name>
    <ele>557</ele>
    <desc>最高打卡点</desc>
  </wpt>
  <wpt lat="39.985000" lon="116.185000">
    <name>半山补给驿站</name>
    <ele>320</ele>
  </wpt>
  <trk>
    <name>香山环线轨迹</name>
    <trkseg>
      <trkpt lat="39.980000" lon="116.180000"><ele>100</ele></trkpt>
      <trkpt lat="39.981000" lon="116.181000"><ele>102</ele></trkpt>
      <trkpt lat="39.982000" lon="116.182000"><ele>101</ele></trkpt>
      <trkpt lat="39.985000" lon="116.185000"><ele>320</ele></trkpt>
      <trkpt lat="39.992000" lon="116.192000"><ele>557</ele></trkpt>
      <trkpt lat="39.995000" lon="116.195000"><ele>410</ele></trkpt>
    </trkseg>
  </trk>
</gpx>"#;

        let track = parse_route("xiangshan.gpx", gpx.as_bytes(), None).unwrap();
        assert_eq!(track.file_format, "GPX");
        assert_eq!(track.track_name, "香山环线轨迹");
        assert_eq!(track.source_coord_system, "WGS84");
        assert_eq!(track.raw_point_count, 6);
        assert!(track.distance_km > 1.5);
        // 102 与 101 均在 ±3m 死区阈值内应被过滤，仅统计 100->320->557 (+457m) 与 557->410 (-147m)
        assert_eq!(track.elevation_gain_m, 457);
        assert_eq!(track.elevation_loss_m, 147);
        assert_eq!(track.min_elevation_m, Some(100));
        assert_eq!(track.max_elevation_m, Some(557));
        assert_eq!(track.waypoints.len(), 2);
        // 按沿线投影里程升序排列：补给驿站在前，山顶在后
        assert_eq!(track.waypoints[0].name, "半山补给驿站");
        assert_eq!(track.waypoints[0].checkpoint_type, "SUPPLY");
        assert_eq!(track.waypoints[1].name, "鬼见愁山顶");
        assert_eq!(track.waypoints[1].checkpoint_type, "SUMMIT");
        assert!(track.waypoints[0].distance_from_start_km < track.waypoints[1].distance_from_start_km);
        // 默认 WGS84 已归一化为 GCJ02
        assert!((track.start_lat - 39.980000).abs() > 1e-4);
        assert!(!track.elevation_profile.is_empty());
        assert_eq!(track.bbox().min_lat, track.min_lat);
    }

    #[test]
    fn test_parse_gpx_rte_fallback_and_auto_detect_gcj02() {
        let gpx = r#"<gpx version="1.0" creator="amap-gcj02">
  <rte>
    <name>公路车规划路线</name>
    <rtept lat="31.200000" lon="121.400000"><ele>15</ele></rtept>
    <rtept lat="31.210000" lon="121.410000"><ele>45</ele></rtept>
  </rte>
</gpx>"#;

        let track = parse_route("auto", gpx.as_bytes(), Some("auto")).unwrap();
        assert_eq!(track.file_format, "GPX");
        assert_eq!(track.source_coord_system, "GCJ02");
        assert_eq!(track.raw_point_count, 2);
        assert_eq!(track.elevation_gain_m, 30);
        assert!((track.start_lat - 31.200000).abs() < 1e-6);
    }

    #[test]
    fn test_parse_kml_linestring_and_gx_track_and_placemark() {
        let kml = r#"<?xml version="1.0" encoding="UTF-8"?>
<kml xmlns="http://www.opengis.net/kml/2.2" xmlns:gx="http://www.google.com/kml/ext/2.2">
  <Document>
    <name>川西四姑娘山摩旅</name>
    <Placemark>
      <name>猫鼻梁观景台</name>
      <Point><coordinates>102.8650,30.9750,3500</coordinates></Point>
    </Placemark>
    <Placemark>
      <gx:Track>
        <gx:coord>102.8500 30.9600 3200</gx:coord>
        <gx:coord>102.8650 30.9750 3500</gx:coord>
        <gx:coord>102.8800 30.9900 3850</gx:coord>
      </gx:Track>
    </Placemark>
  </Document>
</kml>"#;

        let track = parse_route("siguniang.kml", kml.as_bytes(), Some("WGS84")).unwrap();
        assert_eq!(track.file_format, "KML");
        assert_eq!(track.track_name, "川西四姑娘山摩旅");
        assert_eq!(track.elevation_gain_m, 650);
        assert_eq!(track.min_elevation_m, Some(3200));
        assert_eq!(track.max_elevation_m, Some(3850));
        assert_eq!(track.waypoints.len(), 1);
        assert_eq!(track.waypoints[0].name, "猫鼻梁观景台");

        // 同时验证 KML LineString <coordinates> 解析
        let kml_ls = r#"<kml xmlns="http://www.opengis.net/kml/2.2">
  <Document>
    <name>西湖环线</name>
    <Placemark>
      <LineString>
        <coordinates>
          120.1400,30.2400,12 120.1500,30.2500,25 120.1600,30.2600,18
        </coordinates>
      </LineString>
    </Placemark>
  </Document>
</kml>"#;
        let ls_track = parse_route("xihu.kml", kml_ls.as_bytes(), None).unwrap();
        assert_eq!(ls_track.raw_point_count, 3);
        assert_eq!(ls_track.elevation_gain_m, 13);
        assert_eq!(ls_track.elevation_loss_m, 7);
    }

    #[test]
    fn test_dense_track_downsample_keeps_peak_and_caps_counts() {
        let mut gpx = String::from("<gpx version=\"1.1\"><trk><trkseg>");
        for i in 0..800 {
            let lat = 39.9000 + (i as f64) * 0.0001;
            let lng = 116.1000 + ((i as f64) * 0.1).sin() * 0.002;
            let ele = if i == 420 { 1888 } else { 200 + (i % 50) };
            gpx.push_str(&format!(
                "<trkpt lat=\"{lat:.6}\" lon=\"{lng:.6}\"><ele>{ele}</ele></trkpt>"
            ));
        }
        gpx.push_str("</trkseg></trk></gpx>");

        let track = parse_route("dense.gpx", gpx.as_bytes(), Some("WGS84")).unwrap();
        assert_eq!(track.raw_point_count, 800);
        assert!(track.sampled_points.len() <= DEFAULT_MAX_SAMPLED_POINTS);
        assert!(track.elevation_profile.len() <= DEFAULT_MAX_ELEVATION_PROFILE_POINTS);
        assert_eq!(track.max_elevation_m, Some(1888));
        assert!(track
            .sampled_points
            .iter()
            .any(|p| p.ele.is_some_and(|e| (e - 1888.0).abs() < 1.0)));
    }

    #[test]
    fn test_export_gpx_roundtrip_and_xml_escaping() {
        let wgs1 = (39.980000, 116.180000);
        let wgs2 = (39.992000, 116.192000);
        let gcj1 = wgs84_to_gcj02(wgs1.0, wgs1.1).unwrap();
        let gcj2 = wgs84_to_gcj02(wgs2.0, wgs2.1).unwrap();
        let gcj_wpt = wgs84_to_gcj02(39.985000, 116.185000).unwrap();

        let req = GpxExportRequest {
            track_name: Some("四姑娘山 & 拉练线".to_string()),
            description: Some("周末徒步 <高海拔>".to_string()),
            coord_system: Some("GCJ02".to_string()),
            sampled_points: vec![
                RouteSampledPoint {
                    lat: gcj1.lat,
                    lng: gcj1.lng,
                    ele: Some(120.5),
                    dist_km: 0.0,
                },
                RouteSampledPoint {
                    lat: gcj2.lat,
                    lng: gcj2.lng,
                    ele: Some(450.2),
                    dist_km: 1.8,
                },
            ],
            waypoints: vec![RouteExportWaypoint {
                name: Some("垭口 & 补给站 <1>".to_string()),
                latitude: gcj_wpt.lat,
                longitude: gcj_wpt.lng,
                elevation_m: Some(320.0),
                remark: Some("注意保暖\"防风\"".to_string()),
                checkpoint_type: None,
            }],
        };

        let xml = export_gpx(&req).unwrap();
        assert!(xml.contains("xmlns=\"http://www.topografix.com/GPX/1/1\""));
        assert!(xml.contains("四姑娘山 &amp; 拉练线"));
        assert!(xml.contains("垭口 &amp; 补给站 &lt;1&gt;"));
        assert!(xml.contains("注意保暖&quot;防风&quot;"));
        assert!(xml.contains("<wpt "));
        assert!(xml.contains("<trkpt "));

        // 导出的标准 WGS-84 GPX 反向解析闭环验证
        let reparsed = parse_route("route-101.gpx", xml.as_bytes(), Some("WGS84")).unwrap();
        assert_eq!(reparsed.file_format, "GPX");
        assert_eq!(reparsed.track_name, "四姑娘山 & 拉练线");
        assert_eq!(reparsed.raw_point_count, 2);
        assert_eq!(reparsed.waypoints.len(), 1);
        assert!((reparsed.start_lat - gcj1.lat).abs() < 1e-4);
        assert!((reparsed.start_lng - gcj1.lng).abs() < 1e-4);
    }

    #[test]
    fn test_xxe_and_invalid_inputs_rejected() {
        let xxe_gpx = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE gpx [ <!ENTITY xxe SYSTEM "file:///etc/passwd"> ]>
<gpx version="1.1"><trk><name>&xxe;</name><trkseg>
  <trkpt lat="39.9" lon="116.1"/><trkpt lat="39.91" lon="116.11"/>
</trkseg></trk></gpx>"#;
        assert!(parse_route("evil.gpx", xxe_gpx.as_bytes(), None).is_err());
        assert!(parse_route("track.txt", b"<gpx/>", None).is_err());
        assert!(parse_route("empty.gpx", b"", None).is_err());
        assert!(export_gpx(&GpxExportRequest {
            track_name: None,
            description: None,
            coord_system: None,
            sampled_points: vec![],
            waypoints: vec![],
        })
        .is_err());
    }

    #[test]
    fn test_project_onto_route_off_route_and_along_mileage() {
        let pts = vec![
            RouteSampledPoint {
                lat: 30.000000,
                lng: 120.000000,
                ele: None,
                dist_km: 0.0,
            },
            RouteSampledPoint {
                lat: 30.000000,
                lng: 120.020000,
                ele: None,
                dist_km: 1.93,
            },
        ];
        let proj = project_onto_route(30.004500, 120.010000, &pts).unwrap();
        assert!((proj.distance_along_km - 0.965).abs() < 0.05);
        assert!(proj.off_route_meters > 450.0 && proj.off_route_meters < 550.0);
    }
}
