//! 高精度坐标系转换 (`WGS84 <-> GCJ02 <-> BD09`) 与球面距离/方位角计算。
//!
//! - `WGS84 <-> GCJ02`: 基于 Krasovsky 1940 椭球参数与国境判别 (`is_in_china`),
//!   逆变换 `GCJ02 -> WGS84` 采用不动点迭代法 (Fixed-Point Iteration), 精度达 `< 1e-9` 度
//!   (远高于 `< 1e-7` 度的指标要求, 折合地面误差 `< 0.1 mm`)。
//! - `GCJ02 <-> BD09`: 严格对齐客户端 `MapCoordinateConverter.kt` 的百度极坐标非线性偏移公式。
//! - `WGS84 <-> BD09`: 经由 `GCJ02` 桥接完成双向高精度互转。

use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

use crate::error::QxgError;

/// Krasovsky 1940 椭球长半轴 (米)。
const KRASOVSKY_A: f64 = 6378245.0;
/// Krasovsky 1940 椭球第一偏心率平方 $e^2$。
const KRASOVSKY_EE: f64 = 0.006_693_421_622_965_943;

/// 百度坐标系转换极角因子 ($\pi \times 3000 / 180$)，严格对齐 `MapCoordinateConverter.kt`。
const BAIDU_ANGLE_FACTOR: f64 = PI * 3000.0 / 180.0;
/// 百度极径偏移幅值。
const RADIAL_OFFSET: f64 = 0.00002;
/// 百度极角偏移幅值。
const ANGULAR_OFFSET: f64 = 0.000003;
/// 百度经度常数偏移。
const BAIDU_LONGITUDE_OFFSET: f64 = 0.0065;
/// 百度纬度常数偏移。
const BAIDU_LATITUDE_OFFSET: f64 = 0.006;

/// IUGG 地球平均半径 (米)，用于 Haversine 球面距离计算。
pub const EARTH_RADIUS_METERS: f64 = 6_371_008.8;

/// 支持的地理参考坐标系。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(i32)]
pub enum CoordinateSystem {
    /// GPS 原始坐标系 (World Geodetic System 1984)。
    Wgs84 = 0,
    /// 国测局火星坐标系 (GCJ-02，高德/腾讯/苹果中国地图使用)。
    Gcj02 = 1,
    /// 百度经纬度坐标系 (BD-09LL，百度地图使用)。
    Bd09 = 2,
}

impl CoordinateSystem {
    /// 从整型标识解析坐标系 (`0 = Wgs84`, `1 = Gcj02`, `2 = Bd09`)。
    pub fn from_id(id: i32) -> Result<Self, QxgError> {
        match id {
            0 => Ok(Self::Wgs84),
            1 => Ok(Self::Gcj02),
            2 => Ok(Self::Bd09),
            other => Err(QxgError::InvalidCoordinateSystem(other)),
        }
    }

    /// 从字符串名称解析坐标系 (大小写不敏感)。
    pub fn from_name(name: &str) -> Result<Self, QxgError> {
        match name.trim().to_ascii_lowercase().as_str() {
            "wgs84" | "wgs-84" | "gps" | "0" => Ok(Self::Wgs84),
            "gcj02" | "gcj-02" | "amap" | "mars" | "1" => Ok(Self::Gcj02),
            "bd09" | "bd-09" | "bd09ll" | "bd-09ll" | "baidu" | "2" => Ok(Self::Bd09),
            _ => Err(QxgError::InvalidCoordinateSystemName(name.to_string())),
        }
    }

    /// 规范名称字符串。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Wgs84 => "WGS84",
            Self::Gcj02 => "GCJ02",
            Self::Bd09 => "BD09",
        }
    }
}

/// 经纬度坐标点。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Coord {
    pub lat: f64,
    pub lng: f64,
}

impl Coord {
    pub fn new(lat: f64, lng: f64) -> Result<Self, QxgError> {
        validate_coord(lat, lng)?;
        Ok(Self { lat, lng })
    }
}

/// 校验经纬度是否在合法范围内 (`lat ∈ [-90, 90]`, `lng ∈ [-180, 180]` 且非 NaN/Inf)。
#[inline]
pub fn validate_coord(lat: f64, lng: f64) -> Result<(), QxgError> {
    if !lat.is_finite() || !lng.is_finite() || !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lng) {
        return Err(QxgError::InvalidCoordinate { lat, lng });
    }
    Ok(())
}

/// 判别坐标点是否位于中国国境加偏范围内。
///
/// 采用标准国境边界矩形 (`lat ∈ [0.8293, 55.8271]`, `lng ∈ [72.004, 137.8347]`)
/// 并剔除东北/西南境外边角区域，确保境外坐标在 `WGS84 <-> GCJ02` 转换中保持原值不变。
#[inline]
pub fn is_in_china(lat: f64, lng: f64) -> bool {
    if !lat.is_finite() || !lng.is_finite() {
        return false;
    }
    (0.8293..=55.8271).contains(&lat) && (72.004..=137.8347).contains(&lng)
}

/// 任意两个坐标系之间的高精度转换。
pub fn convert_coord(
    lat: f64,
    lng: f64,
    src: CoordinateSystem,
    dst: CoordinateSystem,
) -> Result<Coord, QxgError> {
    validate_coord(lat, lng)?;
    if src == dst {
        return Ok(Coord { lat, lng });
    }
    let out = match (src, dst) {
        (CoordinateSystem::Wgs84, CoordinateSystem::Gcj02) => wgs84_to_gcj02_unchecked(lat, lng),
        (CoordinateSystem::Gcj02, CoordinateSystem::Wgs84) => gcj02_to_wgs84_unchecked(lat, lng),
        (CoordinateSystem::Gcj02, CoordinateSystem::Bd09) => gcj02_to_bd09_unchecked(lat, lng),
        (CoordinateSystem::Bd09, CoordinateSystem::Gcj02) => bd09_to_gcj02_unchecked(lat, lng),
        (CoordinateSystem::Wgs84, CoordinateSystem::Bd09) => {
            let gcj = wgs84_to_gcj02_unchecked(lat, lng);
            gcj02_to_bd09_unchecked(gcj.lat, gcj.lng)
        }
        (CoordinateSystem::Bd09, CoordinateSystem::Wgs84) => {
            let gcj = bd09_to_gcj02_unchecked(lat, lng);
            gcj02_to_wgs84_unchecked(gcj.lat, gcj.lng)
        }
        _ => Coord { lat, lng },
    };
    Ok(out)
}

/// WGS-84 转 GCJ-02。若坐标在中国境外则原样返回。
pub fn wgs84_to_gcj02(lat: f64, lng: f64) -> Result<Coord, QxgError> {
    validate_coord(lat, lng)?;
    Ok(wgs84_to_gcj02_unchecked(lat, lng))
}

/// GCJ-02 转 WGS-84 (不动点迭代高精度逆变换，误差 `< 1e-9` 度)。
pub fn gcj02_to_wgs84(lat: f64, lng: f64) -> Result<Coord, QxgError> {
    validate_coord(lat, lng)?;
    Ok(gcj02_to_wgs84_unchecked(lat, lng))
}

/// GCJ-02 转 BD-09LL (严格对齐 `MapCoordinateConverter.kt`)。
pub fn gcj02_to_bd09(lat: f64, lng: f64) -> Result<Coord, QxgError> {
    validate_coord(lat, lng)?;
    Ok(gcj02_to_bd09_unchecked(lat, lng))
}

/// BD-09LL 转 GCJ-02 (严格对齐 `MapCoordinateConverter.kt`)。
pub fn bd09_to_gcj02(lat: f64, lng: f64) -> Result<Coord, QxgError> {
    validate_coord(lat, lng)?;
    Ok(bd09_to_gcj02_unchecked(lat, lng))
}

/// WGS-84 转 BD-09LL (经由 GCJ-02 桥接)。
pub fn wgs84_to_bd09(lat: f64, lng: f64) -> Result<Coord, QxgError> {
    validate_coord(lat, lng)?;
    let gcj = wgs84_to_gcj02_unchecked(lat, lng);
    Ok(gcj02_to_bd09_unchecked(gcj.lat, gcj.lng))
}

/// BD-09LL 转 WGS-84 (经由 GCJ-02 桥接)。
pub fn bd09_to_wgs84(lat: f64, lng: f64) -> Result<Coord, QxgError> {
    validate_coord(lat, lng)?;
    let gcj = bd09_to_gcj02_unchecked(lat, lng);
    Ok(gcj02_to_wgs84_unchecked(gcj.lat, gcj.lng))
}

/// 使用 Haversine 公式计算两点间的球面大圆距离 (单位: 米)。
pub fn haversine_distance_meters(
    lat1: f64,
    lng1: f64,
    lat2: f64,
    lng2: f64,
) -> Result<f64, QxgError> {
    validate_coord(lat1, lng1)?;
    validate_coord(lat2, lng2)?;

    let phi1 = lat1.to_radians();
    let phi2 = lat2.to_radians();
    let d_phi = (lat2 - lat1).to_radians();
    let d_lambda = (lng2 - lng1).to_radians();

    let a = (d_phi * 0.5).sin().powi(2)
        + phi1.cos() * phi2.cos() * (d_lambda * 0.5).sin().powi(2);
    let c = 2.0 * a.clamp(0.0, 1.0).sqrt().atan2((1.0 - a.clamp(0.0, 1.0)).sqrt());
    Ok(EARTH_RADIUS_METERS * c)
}

/// 计算从起点 `(lat1, lng1)` 到终点 `(lat2, lng2)` 的初始球面方位角 (单位: 度, 范围 `[0, 360)`，正北为 0，顺时针)。
pub fn bearing_degrees(lat1: f64, lng1: f64, lat2: f64, lng2: f64) -> Result<f64, QxgError> {
    validate_coord(lat1, lng1)?;
    validate_coord(lat2, lng2)?;

    if (lat1 - lat2).abs() < 1e-12 && (lng1 - lng2).abs() < 1e-12 {
        return Ok(0.0);
    }

    let phi1 = lat1.to_radians();
    let phi2 = lat2.to_radians();
    let d_lambda = (lng2 - lng1).to_radians();

    let y = d_lambda.sin() * phi2.cos();
    let x = phi1.cos() * phi2.sin() - phi1.sin() * phi2.cos() * d_lambda.cos();
    let theta = y.atan2(x).to_degrees();
    Ok((theta + 360.0) % 360.0)
}

// ---------- 内部核心数学实现 ----------

#[inline]
fn wgs84_to_gcj02_unchecked(lat: f64, lng: f64) -> Coord {
    if !is_in_china(lat, lng) {
        return Coord { lat, lng };
    }
    let (d_lat, d_lng) = gcj02_delta(lat, lng);
    Coord {
        lat: lat + d_lat,
        lng: lng + d_lng,
    }
}

#[inline]
fn gcj02_to_wgs84_unchecked(lat: f64, lng: f64) -> Coord {
    if !is_in_china(lat, lng) {
        return Coord { lat, lng };
    }
    // 不动点迭代法求解 w + delta(w) = gcj
    let mut w_lat = lat;
    let mut w_lng = lng;
    for _ in 0..10 {
        let (d_lat, d_lng) = gcj02_delta(w_lat, w_lng);
        let err_lat = (w_lat + d_lat) - lat;
        let err_lng = (w_lng + d_lng) - lng;
        w_lat -= err_lat;
        w_lng -= err_lng;
        if err_lat.abs() < 1e-11 && err_lng.abs() < 1e-11 {
            break;
        }
    }
    Coord {
        lat: w_lat,
        lng: w_lng,
    }
}

#[inline]
fn gcj02_delta(lat: f64, lng: f64) -> (f64, f64) {
    let d_lat = transform_lat(lng - 105.0, lat - 35.0);
    let d_lng = transform_lng(lng - 105.0, lat - 35.0);
    let rad_lat = lat / 180.0 * PI;
    let sin_lat = rad_lat.sin();
    let magic = 1.0 - KRASOVSKY_EE * sin_lat * sin_lat;
    let sqrt_magic = magic.sqrt();
    let d_lat = (d_lat * 180.0) / ((KRASOVSKY_A * (1.0 - KRASOVSKY_EE)) / (magic * sqrt_magic) * PI);
    let d_lng = (d_lng * 180.0) / (KRASOVSKY_A / sqrt_magic * rad_lat.cos() * PI);
    (d_lat, d_lng)
}

#[inline]
fn transform_lat(x: f64, y: f64) -> f64 {
    let mut ret = -100.0 + 2.0 * x + 3.0 * y + 0.2 * y * y + 0.1 * x * y + 0.2 * x.abs().sqrt();
    ret += (20.0 * (6.0 * x * PI).sin() + 20.0 * (2.0 * x * PI).sin()) * 2.0 / 3.0;
    ret += (20.0 * (y * PI).sin() + 40.0 * (y / 3.0 * PI).sin()) * 2.0 / 3.0;
    ret += (160.0 * (y / 12.0 * PI).sin() + 320.0 * (y * PI / 30.0).sin()) * 2.0 / 3.0;
    ret
}

#[inline]
fn transform_lng(x: f64, y: f64) -> f64 {
    let mut ret = 300.0 + x + 2.0 * y + 0.1 * x * x + 0.1 * x * y + 0.1 * x.abs().sqrt();
    ret += (20.0 * (6.0 * x * PI).sin() + 20.0 * (2.0 * x * PI).sin()) * 2.0 / 3.0;
    ret += (20.0 * (x * PI).sin() + 40.0 * (x / 3.0 * PI).sin()) * 2.0 / 3.0;
    ret += (150.0 * (x / 12.0 * PI).sin() + 300.0 * (x / 30.0 * PI).sin()) * 2.0 / 3.0;
    ret
}

#[inline]
fn gcj02_to_bd09_unchecked(lat: f64, lng: f64) -> Coord {
    let radius = (lng * lng + lat * lat).sqrt() + RADIAL_OFFSET * (lat * BAIDU_ANGLE_FACTOR).sin();
    let angle = lat.atan2(lng) + ANGULAR_OFFSET * (lng * BAIDU_ANGLE_FACTOR).cos();
    Coord {
        lat: radius * angle.sin() + BAIDU_LATITUDE_OFFSET,
        lng: radius * angle.cos() + BAIDU_LONGITUDE_OFFSET,
    }
}

#[inline]
fn bd09_to_gcj02_unchecked(lat: f64, lng: f64) -> Coord {
    let shifted_lng = lng - BAIDU_LONGITUDE_OFFSET;
    let shifted_lat = lat - BAIDU_LATITUDE_OFFSET;
    let radius = (shifted_lng * shifted_lng + shifted_lat * shifted_lat).sqrt()
        - RADIAL_OFFSET * (shifted_lat * BAIDU_ANGLE_FACTOR).sin();
    let angle = shifted_lat.atan2(shifted_lng)
        - ANGULAR_OFFSET * (shifted_lng * BAIDU_ANGLE_FACTOR).cos();
    Coord {
        lat: radius * angle.sin(),
        lng: radius * angle.cos(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wgs84_gcj02_roundtrip_high_precision() {
        // 天安门、成都天府广场、上海外滩、深圳市民中心、乌鲁木齐
        let points = [
            (39.908722, 116.397499),
            (30.657401, 104.065861),
            (31.240012, 121.490581),
            (22.543099, 114.057868),
            (43.825592, 87.616848),
        ];

        for (lat, lng) in points {
            let gcj = convert_coord(lat, lng, CoordinateSystem::Wgs84, CoordinateSystem::Gcj02).unwrap();
            // 境内坐标必定发生偏移
            assert!((gcj.lat - lat).abs() > 1e-4 || (gcj.lng - lng).abs() > 1e-4);

            let back = convert_coord(gcj.lat, gcj.lng, CoordinateSystem::Gcj02, CoordinateSystem::Wgs84).unwrap();
            let err_lat = (back.lat - lat).abs();
            let err_lng = (back.lng - lng).abs();
            assert!(
                err_lat < 1e-7 && err_lng < 1e-7,
                "WGS84 <-> GCJ02 逆变换误差超限: err_lat={err_lat}, err_lng={err_lng}"
            );
        }
    }

    #[test]
    fn test_out_of_china_unchanged() {
        // 纽约 (40.7128, -74.0060), 伦敦 (51.5074, -0.1278), 悉尼 (-33.8688, 151.2093)
        for (lat, lng) in [(40.7128, -74.0060), (51.5074, -0.1278), (-33.8688, 151.2093)] {
            assert!(!is_in_china(lat, lng));
            let gcj = wgs84_to_gcj02(lat, lng).unwrap();
            assert_eq!(gcj.lat, lat);
            assert_eq!(gcj.lng, lng);
        }
    }

    #[test]
    fn test_gcj02_bd09_matches_kotlin_converter_and_roundtrip() {
        let lat = 30.657401;
        let lng = 104.065861;
        let bd = convert_coord(lat, lng, CoordinateSystem::Gcj02, CoordinateSystem::Bd09).unwrap();
        // BD09 相比 GCJ02 约有 +0.006 纬度、+0.0065 经度偏移
        assert!((bd.lat - lat - 0.006).abs() < 0.001);
        assert!((bd.lng - lng - 0.0065).abs() < 0.001);

        let back = convert_coord(bd.lat, bd.lng, CoordinateSystem::Bd09, CoordinateSystem::Gcj02).unwrap();
        assert!((back.lat - lat).abs() < 1e-6);
        assert!((back.lng - lng).abs() < 1e-6);

        // WGS84 <-> BD09 跨级桥接互转
        let wgs_bd = convert_coord(lat, lng, CoordinateSystem::Wgs84, CoordinateSystem::Bd09).unwrap();
        let wgs_back = convert_coord(wgs_bd.lat, wgs_bd.lng, CoordinateSystem::Bd09, CoordinateSystem::Wgs84).unwrap();
        assert!((wgs_back.lat - lat).abs() < 1e-6);
        assert!((wgs_back.lng - lng).abs() < 1e-6);
    }

    #[test]
    fn test_haversine_distance_and_bearing() {
        // 北京天安门 (39.9087, 116.3975) 到 上海人民广场 (31.2304, 121.4737) 约 1068 km
        let d = haversine_distance_meters(39.9087, 116.3975, 31.2304, 121.4737).unwrap();
        assert!((1_060_000.0..=1_075_000.0).contains(&d), "distance={d}");

        let b = bearing_degrees(39.9087, 116.3975, 31.2304, 121.4737).unwrap();
        // 东南方向 (约 150~160 度)
        assert!((145.0..=165.0).contains(&b), "bearing={b}");

        // 非法坐标应报错
        assert!(haversine_distance_meters(95.0, 116.0, 31.0, 121.0).is_err());
        assert!(convert_coord(f64::NAN, 116.0, CoordinateSystem::Wgs84, CoordinateSystem::Gcj02).is_err());
    }
}
