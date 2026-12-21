//! Geohash 空间网格编解码与 8 邻域计算 (`1..=12` 精度)。
//!
//! 用于「附近活动」「附近动态」「同城圈」等 LBS 空间索引查询：
//! - `geohash_encode(lat, lng, precision)`: 将经纬度编码为 `1..=12` 位 Base32 Geohash
//! - `geohash_decode(hash)`: 解码出中心点经纬度与矩形边界框 (`min_lat`, `min_lng`, `max_lat`, `max_lng`)
//! - `geohash_neighbors(hash)`: 计算当前网格周围 8 个方向的同精度相邻网格 (`N, NE, E, SE, S, SW, W, NW`)

use serde::{Deserialize, Serialize};

use crate::coord::validate_coord;
use crate::error::QxgError;

/// 标准 Geohash Base32 字符表 (去除 a, i, l, o)。
const BASE32_CHARS: &[u8; 32] = b"0123456789bcdefghjkmnpqrstuvwxyz";

/// Geohash 解码后的边界框与中心点。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GeohashBounds {
    #[serde(rename = "centerLat")]
    pub center_lat: f64,
    #[serde(rename = "centerLng")]
    pub center_lng: f64,
    #[serde(rename = "minLat")]
    pub min_lat: f64,
    #[serde(rename = "minLng")]
    pub min_lng: f64,
    #[serde(rename = "maxLat")]
    pub max_lat: f64,
    #[serde(rename = "maxLng")]
    pub max_lng: f64,
}

/// Geohash 8 邻域网格 (按顺时针方向 N, NE, E, SE, S, SW, W, NW)。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeohashNeighbors {
    pub n: String,
    pub ne: String,
    pub e: String,
    pub se: String,
    pub s: String,
    pub sw: String,
    pub w: String,
    pub nw: String,
}

impl GeohashNeighbors {
    /// 按顺时针顺序 `[N, NE, E, SE, S, SW, W, NW]` 返回 8 个邻域切片数组。
    pub fn as_array(&self) -> [&str; 8] {
        [
            &self.n, &self.ne, &self.e, &self.se, &self.s, &self.sw, &self.w, &self.nw,
        ]
    }
}

/// 将经纬度编码为指定精度 (`1..=12`) 的 Geohash 字符串。
pub fn geohash_encode(lat: f64, lng: f64, precision: usize) -> Result<String, QxgError> {
    validate_coord(lat, lng)?;
    if !(1..=12).contains(&precision) {
        return Err(QxgError::InvalidPrecision(precision));
    }

    let mut min_lat = -90.0_f64;
    let mut max_lat = 90.0_f64;
    let mut min_lng = -180.0_f64;
    let mut max_lng = 180.0_f64;

    let mut is_even = true;
    let mut bit = 0u8;
    let mut ch_idx = 0u8;
    let mut out = String::with_capacity(precision);

    while out.len() < precision {
        if is_even {
            let mid = (min_lng + max_lng) * 0.5;
            if lng >= mid {
                ch_idx = (ch_idx << 1) | 1;
                min_lng = mid;
            } else {
                ch_idx <<= 1;
                max_lng = mid;
            }
        } else {
            let mid = (min_lat + max_lat) * 0.5;
            if lat >= mid {
                ch_idx = (ch_idx << 1) | 1;
                min_lat = mid;
            } else {
                ch_idx <<= 1;
                max_lat = mid;
            }
        }
        is_even = !is_even;
        bit += 1;
        if bit == 5 {
            out.push(BASE32_CHARS[ch_idx as usize] as char);
            bit = 0;
            ch_idx = 0;
        }
    }

    Ok(out)
}

/// 解码 Geohash 字符串 (`1..=12` 位)，返回中心点坐标与边界框。
pub fn geohash_decode(hash: &str) -> Result<GeohashBounds, QxgError> {
    let trimmed = hash.trim();
    if !(1..=12).contains(&trimmed.len()) {
        return Err(QxgError::InvalidGeohash(hash.to_string()));
    }

    let mut min_lat = -90.0_f64;
    let mut max_lat = 90.0_f64;
    let mut min_lng = -180.0_f64;
    let mut max_lng = 180.0_f64;
    let mut is_even = true;

    for b in trimmed.bytes() {
        let val = decode_base32_byte(b).ok_or_else(|| QxgError::InvalidGeohash(hash.to_string()))?;
        for shift in (0..5).rev() {
            let bit = (val >> shift) & 1;
            if is_even {
                let mid = (min_lng + max_lng) * 0.5;
                if bit == 1 {
                    min_lng = mid;
                } else {
                    max_lng = mid;
                }
            } else {
                let mid = (min_lat + max_lat) * 0.5;
                if bit == 1 {
                    min_lat = mid;
                } else {
                    max_lat = mid;
                }
            }
            is_even = !is_even;
        }
    }

    Ok(GeohashBounds {
        center_lat: (min_lat + max_lat) * 0.5,
        center_lng: (min_lng + max_lng) * 0.5,
        min_lat,
        min_lng,
        max_lat,
        max_lng,
    })
}

/// 计算指定 Geohash 网格的 8 邻域 (`N, NE, E, SE, S, SW, W, NW`)。
///
/// 自动处理国际日期变更线 (`±180°` 经度环绕) 与极区边界。
pub fn geohash_neighbors(hash: &str) -> Result<GeohashNeighbors, QxgError> {
    let bounds = geohash_decode(hash)?;
    let precision = hash.trim().len();
    let d_lat = bounds.max_lat - bounds.min_lat;
    let d_lng = bounds.max_lng - bounds.min_lng;

    let step = |d_lat_mul: f64, d_lng_mul: f64| -> Result<String, QxgError> {
        let lat = (bounds.center_lat + d_lat_mul * d_lat).clamp(-89.99999999, 89.99999999);
        let mut lng = bounds.center_lng + d_lng_mul * d_lng;
        if lng > 180.0 {
            lng -= 360.0;
        } else if lng < -180.0 {
            lng += 360.0;
        }
        geohash_encode(lat, lng, precision)
    };

    Ok(GeohashNeighbors {
        n: step(1.0, 0.0)?,
        ne: step(1.0, 1.0)?,
        e: step(0.0, 1.0)?,
        se: step(-1.0, 1.0)?,
        s: step(-1.0, 0.0)?,
        sw: step(-1.0, -1.0)?,
        w: step(0.0, -1.0)?,
        nw: step(1.0, -1.0)?,
    })
}

#[inline]
fn decode_base32_byte(b: u8) -> Option<u8> {
    let lower = b.to_ascii_lowercase();
    match lower {
        b'0'..=b'9' => Some(lower - b'0'),
        b'b'..=b'h' => Some(10 + (lower - b'b')),
        b'j'..=b'k' => Some(17 + (lower - b'j')),
        b'm'..=b'n' => Some(19 + (lower - b'm')),
        b'p'..=b'z' => Some(21 + (lower - b'p')),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_geohash_encode_decode_and_neighbors() {
        // 北京天安门 (39.908722, 116.397499) -> wx4g0bm...
        let h7 = geohash_encode(39.908722, 116.397499, 7).unwrap();
        assert_eq!(h7.len(), 7);
        assert!(h7.starts_with("wx4g0"));

        let bounds = geohash_decode(&h7).unwrap();
        assert!(bounds.min_lat <= 39.908722 && 39.908722 <= bounds.max_lat);
        assert!(bounds.min_lng <= 116.397499 && 116.397499 <= bounds.max_lng);
        assert!((bounds.center_lat - 39.908722).abs() < 0.002);
        assert!((bounds.center_lng - 116.397499).abs() < 0.002);

        let nb = geohash_neighbors(&h7).unwrap();
        let arr = nb.as_array();
        assert_eq!(arr.len(), 8);
        // 8 个邻域互不相同且不等于中心网格
        for (i, item) in arr.iter().enumerate() {
            assert_eq!(item.len(), 7);
            assert_ne!(*item, h7);
            for (j, other) in arr.iter().enumerate() {
                if i != j {
                    assert_ne!(item, other);
                }
            }
        }
        // 北邻域的南邻域应当回到原网格
        let back_from_n = geohash_neighbors(&nb.n).unwrap();
        assert_eq!(back_from_n.s, h7);
    }

    #[test]
    fn test_geohash_validation() {
        assert!(geohash_encode(30.0, 104.0, 0).is_err());
        assert!(geohash_encode(30.0, 104.0, 13).is_err());
        assert!(geohash_decode("").is_err());
        assert!(geohash_decode("wx4ga").is_err()); // 'a' 不在 geohash base32 表中
    }
}
