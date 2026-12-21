//! `qxg-core` 统一错误类型定义。

use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq)]
pub enum QxgError {
    #[error("无效经纬度坐标: lat={lat}, lng={lng} (要求 lat ∈ [-90, 90], lng ∈ [-180, 180] 且为有限浮点数)")]
    InvalidCoordinate { lat: f64, lng: f64 },

    #[error("非法坐标系标识: {0} (有效值: 0=WGS84, 1=GCJ02, 2=BD09)")]
    InvalidCoordinateSystem(i32),

    #[error("非法坐标系名称: {0} (支持: wgs84, gcj02, bd09/bd09ll)")]
    InvalidCoordinateSystemName(String),

    #[error("非法 Geohash 精度: {0} (有效范围: 1..=12)")]
    InvalidPrecision(usize),

    #[error("非法 Geohash 字符串: {0}")]
    InvalidGeohash(String),

    #[error("非法参数: {0}")]
    InvalidArg(String),

    #[error("输出缓冲区过小: 需要 {needed} 字节, 实际仅 {capacity} 字节")]
    OutputTooSmall { needed: usize, capacity: usize },

    #[error("未找到对应的行政区划记录: id={0}")]
    DivisionNotFound(u32),

    #[error("数据序列化/解析异常: {0}")]
    Serialization(String),
}
