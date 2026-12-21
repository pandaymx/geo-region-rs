//! `qxg-ffi` — C ABI 导出层，与 `include/qxg.h` 一一对应。
//!
//! 设计原则：
//! - 所有裸指针均做判空校验，杜绝未定义行为 (UB)。
//! - 变长数据采用调用方缓冲区 (`dst` / `dst_cap`) + `out_len` 回写模式；
//!   当 `dst_cap` 不足时回写所需长度并返回 `QXG_ERR_OUTPUT_TOO_SMALL`。

use std::os::raw::{c_char, c_int};

use qxg_core::{CoordinateSystem, QxgError};

/// 稳定 C ABI 错误码。
pub mod err {
    pub const OK: i32 = 0;
    pub const INVALID_ARG: i32 = -1;
    pub const INVALID_COORD_SYS: i32 = -2;
    pub const INVALID_GEOHASH: i32 = -3;
    pub const OUTPUT_TOO_SMALL: i32 = -4;
    pub const NOT_FOUND: i32 = -5;
    pub const INTERNAL: i32 = -6;
}

pub fn error_code(e: &QxgError) -> i32 {
    match e {
        QxgError::InvalidCoordinate { .. }
        | QxgError::InvalidPrecision(_)
        | QxgError::InvalidArg(_) => err::INVALID_ARG,
        QxgError::InvalidCoordinateSystem(_) | QxgError::InvalidCoordinateSystemName(_) => {
            err::INVALID_COORD_SYS
        }
        QxgError::InvalidGeohash(_) => err::INVALID_GEOHASH,
        QxgError::OutputTooSmall { .. } => err::OUTPUT_TOO_SMALL,
        QxgError::DivisionNotFound(_) => err::NOT_FOUND,
        QxgError::Serialization(_) => err::INTERNAL,
    }
}

unsafe fn write_out_bytes(bytes: &[u8], dst: *mut u8, dst_cap: usize, out_len: *mut usize) -> c_int {
    unsafe {
        if out_len.is_null() {
            return err::INVALID_ARG;
        }
        *out_len = bytes.len();
        if bytes.len() > dst_cap {
            return err::OUTPUT_TOO_SMALL;
        }
        if !bytes.is_empty() {
            if dst.is_null() {
                return err::INVALID_ARG;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
        }
        err::OK
    }
}

/// # Safety
/// `out_lat` 与 `out_lng` 必须为有效可写指针。
#[no_mangle]
pub unsafe extern "C" fn qxg_convert_coord(
    lat: f64,
    lng: f64,
    src_sys: c_int,
    dst_sys: c_int,
    out_lat: *mut f64,
    out_lng: *mut f64,
) -> c_int {
    unsafe {
        if out_lat.is_null() || out_lng.is_null() {
            return err::INVALID_ARG;
        }
        let src = match CoordinateSystem::from_id(src_sys) {
            Ok(s) => s,
            Err(e) => return error_code(&e),
        };
        let dst = match CoordinateSystem::from_id(dst_sys) {
            Ok(s) => s,
            Err(e) => return error_code(&e),
        };
        match qxg_core::convert_coord(lat, lng, src, dst) {
            Ok(c) => {
                *out_lat = c.lat;
                *out_lng = c.lng;
                err::OK
            }
            Err(e) => error_code(&e),
        }
    }
}

/// 判别坐标是否在中国境内：返回 `1` (境内)、`0` (境外) 或负错误码。
#[no_mangle]
pub extern "C" fn qxg_is_in_china(lat: f64, lng: f64) -> c_int {
    if qxg_core::validate_coord(lat, lng).is_err() {
        return err::INVALID_ARG;
    }
    if qxg_core::is_in_china(lat, lng) {
        1
    } else {
        0
    }
}

/// # Safety
/// `out_meters` 必须为有效可写指针。
#[no_mangle]
pub unsafe extern "C" fn qxg_distance_meters(
    lat1: f64,
    lng1: f64,
    lat2: f64,
    lng2: f64,
    out_meters: *mut f64,
) -> c_int {
    unsafe {
        if out_meters.is_null() {
            return err::INVALID_ARG;
        }
        match qxg_core::haversine_distance_meters(lat1, lng1, lat2, lng2) {
            Ok(d) => {
                *out_meters = d;
                err::OK
            }
            Err(e) => error_code(&e),
        }
    }
}

/// # Safety
/// `out_degrees` 必须为有效可写指针。
#[no_mangle]
pub unsafe extern "C" fn qxg_bearing_degrees(
    lat1: f64,
    lng1: f64,
    lat2: f64,
    lng2: f64,
    out_degrees: *mut f64,
) -> c_int {
    unsafe {
        if out_degrees.is_null() {
            return err::INVALID_ARG;
        }
        match qxg_core::bearing_degrees(lat1, lng1, lat2, lng2) {
            Ok(deg) => {
                *out_degrees = deg;
                err::OK
            }
            Err(e) => error_code(&e),
        }
    }
}

/// # Safety
/// `dst` 与 `out_len` 必须为有效可写指针。
#[no_mangle]
pub unsafe extern "C" fn qxg_geohash_encode(
    lat: f64,
    lng: f64,
    precision: usize,
    dst: *mut u8,
    dst_cap: usize,
    out_len: *mut usize,
) -> c_int {
    unsafe {
        if out_len.is_null() {
            return err::INVALID_ARG;
        }
        match qxg_core::geohash_encode(lat, lng, precision) {
            Ok(s) => write_out_bytes(s.as_bytes(), dst, dst_cap, out_len),
            Err(e) => error_code(&e),
        }
    }
}

/// # Safety
/// `hash`、`out_center_lat`、`out_center_lng` 必须非空；四个边界指针可选 (允许为 NULL)。
#[no_mangle]
pub unsafe extern "C" fn qxg_geohash_decode(
    hash: *const u8,
    hash_len: usize,
    out_center_lat: *mut f64,
    out_center_lng: *mut f64,
    out_min_lat: *mut f64,
    out_min_lng: *mut f64,
    out_max_lat: *mut f64,
    out_max_lng: *mut f64,
) -> c_int {
    unsafe {
        if hash.is_null() || hash_len == 0 || out_center_lat.is_null() || out_center_lng.is_null() {
            return err::INVALID_ARG;
        }
        let slice = std::slice::from_raw_parts(hash, hash_len);
        let Ok(hash_str) = std::str::from_utf8(slice) else {
            return err::INVALID_GEOHASH;
        };
        match qxg_core::geohash_decode(hash_str) {
            Ok(b) => {
                *out_center_lat = b.center_lat;
                *out_center_lng = b.center_lng;
                if !out_min_lat.is_null() {
                    *out_min_lat = b.min_lat;
                }
                if !out_min_lng.is_null() {
                    *out_min_lng = b.min_lng;
                }
                if !out_max_lat.is_null() {
                    *out_max_lat = b.max_lat;
                }
                if !out_max_lng.is_null() {
                    *out_max_lng = b.max_lng;
                }
                err::OK
            }
            Err(e) => error_code(&e),
        }
    }
}

/// # Safety
/// `hash` 与 `out_len` 必须为有效指针。
#[no_mangle]
pub unsafe extern "C" fn qxg_geohash_neighbors_json(
    hash: *const u8,
    hash_len: usize,
    dst: *mut u8,
    dst_cap: usize,
    out_len: *mut usize,
) -> c_int {
    unsafe {
        if hash.is_null() || hash_len == 0 || out_len.is_null() {
            return err::INVALID_ARG;
        }
        let slice = std::slice::from_raw_parts(hash, hash_len);
        let Ok(hash_str) = std::str::from_utf8(slice) else {
            return err::INVALID_GEOHASH;
        };
        match qxg_core::geohash_neighbors(hash_str) {
            Ok(nb) => {
                let Ok(json) = serde_json::to_string(&nb.as_array()) else {
                    return err::INTERNAL;
                };
                write_out_bytes(json.as_bytes(), dst, dst_cap, out_len)
            }
            Err(e) => error_code(&e),
        }
    }
}

/// # Safety
/// `query` 与 `out_len` 必须为有效指针。
#[no_mangle]
pub unsafe extern "C" fn qxg_search_cities_json(
    query: *const u8,
    query_len: usize,
    limit: usize,
    dst: *mut u8,
    dst_cap: usize,
    out_len: *mut usize,
) -> c_int {
    unsafe {
        if query.is_null() || out_len.is_null() {
            return err::INVALID_ARG;
        }
        let slice = if query_len == 0 {
            &[][..]
        } else {
            std::slice::from_raw_parts(query, query_len)
        };
        let Ok(q_str) = std::str::from_utf8(slice) else {
            return err::INVALID_ARG;
        };
        match qxg_core::search_cities_json(q_str, limit) {
            Ok(json) => write_out_bytes(json.as_bytes(), dst, dst_cap, out_len),
            Err(e) => error_code(&e),
        }
    }
}

/// # Safety
/// `out_len` 必须为有效可写指针。
#[no_mangle]
pub unsafe extern "C" fn qxg_city_sections_json(
    dst: *mut u8,
    dst_cap: usize,
    out_len: *mut usize,
) -> c_int {
    unsafe {
        let json = qxg_core::city_sections_json();
        write_out_bytes(json.as_bytes(), dst, dst_cap, out_len)
    }
}

/// # Safety
/// `out_len` 必须为有效可写指针。
#[no_mangle]
pub unsafe extern "C" fn qxg_resolve_division_json(
    id: u32,
    dst: *mut u8,
    dst_cap: usize,
    out_len: *mut usize,
) -> c_int {
    unsafe {
        match qxg_core::resolve_division_by_id_json(id) {
            Ok(json) => write_out_bytes(json.as_bytes(), dst, dst_cap, out_len),
            Err(e) => error_code(&e),
        }
    }
}

/// 将平铺经纬度数组 `[lat0, lng0, lat1, lng1, ...]` 编码为 Google Encoded Polyline 字符串。
///
/// # Safety
/// `flat_lat_lng` 与 `out_len` 必须为有效指针 (`flat_len` 为 `double` 元素个数, 须为偶数)。
#[no_mangle]
pub unsafe extern "C" fn qxg_polyline_encode(
    flat_lat_lng: *const f64,
    flat_len: usize,
    dst: *mut u8,
    dst_cap: usize,
    out_len: *mut usize,
) -> c_int {
    unsafe {
        if out_len.is_null() || (flat_len > 0 && flat_lat_lng.is_null()) {
            return err::INVALID_ARG;
        }
        let slice = if flat_len == 0 {
            &[][..]
        } else {
            std::slice::from_raw_parts(flat_lat_lng, flat_len)
        };
        match qxg_core::encode_polyline_flat(slice) {
            Ok(encoded) => write_out_bytes(encoded.as_bytes(), dst, dst_cap, out_len),
            Err(e) => error_code(&e),
        }
    }
}

/// 解码 Google Encoded Polyline 字符串至平铺经纬度数组 `dst_lat_lng` (`[lat0, lng0, ...]`)。
/// `out_flat_len` 回写所需的 `double` 元素总个数 (`2 * 点数`)。
///
/// # Safety
/// `encoded` 与 `out_flat_len` 必须为有效指针。
#[no_mangle]
pub unsafe extern "C" fn qxg_polyline_decode(
    encoded: *const u8,
    encoded_len: usize,
    dst_lat_lng: *mut f64,
    dst_flat_cap: usize,
    out_flat_len: *mut usize,
) -> c_int {
    unsafe {
        if out_flat_len.is_null() || (encoded_len > 0 && encoded.is_null()) {
            return err::INVALID_ARG;
        }
        let slice = if encoded_len == 0 {
            &[][..]
        } else {
            std::slice::from_raw_parts(encoded, encoded_len)
        };
        let Ok(enc_str) = std::str::from_utf8(slice) else {
            return err::INVALID_ARG;
        };
        match qxg_core::decode_polyline_flat(enc_str) {
            Ok(flat) => {
                *out_flat_len = flat.len();
                if flat.len() > dst_flat_cap {
                    return err::OUTPUT_TOO_SMALL;
                }
                if !flat.is_empty() {
                    if dst_lat_lng.is_null() {
                        return err::INVALID_ARG;
                    }
                    std::ptr::copy_nonoverlapping(flat.as_ptr(), dst_lat_lng, flat.len());
                }
                err::OK
            }
            Err(e) => error_code(&e),
        }
    }
}

/// 一站式轨迹滤波、Douglas-Peucker 抽稀与 Google Encoded Polyline 归档 (JSON 接口)。
///
/// # Safety
/// `raw_json` 与 `out_len` 必须为有效指针。
#[no_mangle]
pub unsafe extern "C" fn qxg_process_track_json(
    raw_json: *const u8,
    raw_json_len: usize,
    tolerance_meters: f64,
    dst: *mut u8,
    dst_cap: usize,
    out_len: *mut usize,
) -> c_int {
    unsafe {
        if raw_json.is_null() || raw_json_len == 0 || out_len.is_null() {
            return err::INVALID_ARG;
        }
        let slice = std::slice::from_raw_parts(raw_json, raw_json_len);
        let Ok(json_str) = std::str::from_utf8(slice) else {
            return err::INVALID_ARG;
        };
        match qxg_core::process_track_json(json_str, tolerance_meters) {
            Ok(report_json) => write_out_bytes(report_json.as_bytes(), dst, dst_cap, out_len),
            Err(e) => error_code(&e),
        }
    }
}

/// 解析 GPX 1.0/1.1 或 KML 2.2 路线文件并测算里程、高程去噪爬升/下降、抽稀与剖面 (JSON 接口)。
///
/// - `file_name` / `file_name_len`: 文件名 (如 `"route.gpx"`，传 NULL/0 时按 XML 内容自动识别)。
/// - `content` / `content_len`: GPX/KML 原始 UTF-8 字节流。
/// - `source_coord_sys` / `source_coord_sys_len`: 源坐标系 (传 NULL/0 或 `"auto"` 自动探测/默认 WGS84)。
///
/// # Safety
/// `content` 与 `out_len` 必须为有效指针；若 `file_name_len > 0` 或 `source_coord_sys_len > 0`，对应指针须有效。
#[no_mangle]
pub unsafe extern "C" fn qxg_parse_route_json(
    file_name: *const u8,
    file_name_len: usize,
    content: *const u8,
    content_len: usize,
    source_coord_sys: *const u8,
    source_coord_sys_len: usize,
    dst: *mut u8,
    dst_cap: usize,
    out_len: *mut usize,
) -> c_int {
    unsafe {
        if content.is_null() || content_len == 0 || out_len.is_null() {
            return err::INVALID_ARG;
        }
        if (file_name_len > 0 && file_name.is_null())
            || (source_coord_sys_len > 0 && source_coord_sys.is_null())
        {
            return err::INVALID_ARG;
        }
        let name_str = if file_name_len == 0 {
            ""
        } else {
            let Ok(s) = std::str::from_utf8(std::slice::from_raw_parts(file_name, file_name_len)) else {
                return err::INVALID_ARG;
            };
            s
        };
        let coord_sys_opt = if source_coord_sys_len == 0 {
            None
        } else {
            let Ok(s) = std::str::from_utf8(std::slice::from_raw_parts(
                source_coord_sys,
                source_coord_sys_len,
            )) else {
                return err::INVALID_ARG;
            };
            Some(s)
        };
        let content_slice = std::slice::from_raw_parts(content, content_len);
        match qxg_core::parse_route_json(name_str, content_slice, coord_sys_opt) {
            Ok(json) => write_out_bytes(json.as_bytes(), dst, dst_cap, out_len),
            Err(e) => error_code(&e),
        }
    }
}

/// 根据 JSON 请求导出标准 WGS-84 GPX 1.1 XML 字节流 (兼容 `ParsedRouteTrack` 与 `GpxExportRequest` JSON)。
///
/// # Safety
/// `request_json` 与 `out_len` 必须为有效指针。
#[no_mangle]
pub unsafe extern "C" fn qxg_export_gpx_json(
    request_json: *const u8,
    request_json_len: usize,
    dst: *mut u8,
    dst_cap: usize,
    out_len: *mut usize,
) -> c_int {
    unsafe {
        if request_json.is_null() || request_json_len == 0 || out_len.is_null() {
            return err::INVALID_ARG;
        }
        let slice = std::slice::from_raw_parts(request_json, request_json_len);
        let Ok(req_str) = std::str::from_utf8(slice) else {
            return err::INVALID_ARG;
        };
        match qxg_core::export_gpx_from_json(req_str) {
            Ok(gpx_xml) => write_out_bytes(gpx_xml.as_bytes(), dst, dst_cap, out_len),
            Err(e) => error_code(&e),
        }
    }
}

/// 直接基于原始点集 JSON 计算路线指标、抽稀、BBox 与高程剖面 (JSON 接口)。
///
/// # Safety
/// `request_json` 与 `out_len` 必须为有效指针。
#[no_mangle]
pub unsafe extern "C" fn qxg_compute_route_metrics_json(
    request_json: *const u8,
    request_json_len: usize,
    dst: *mut u8,
    dst_cap: usize,
    out_len: *mut usize,
) -> c_int {
    unsafe {
        if request_json.is_null() || request_json_len == 0 || out_len.is_null() {
            return err::INVALID_ARG;
        }
        let slice = std::slice::from_raw_parts(request_json, request_json_len);
        let Ok(req_str) = std::str::from_utf8(slice) else {
            return err::INVALID_ARG;
        };
        match qxg_core::compute_route_metrics_json(req_str) {
            Ok(res_json) => write_out_bytes(res_json.as_bytes(), dst, dst_cap, out_len),
            Err(e) => error_code(&e),
        }
    }
}

/// 将指定经纬度投影到抽稀路线折线上，返回偏航距与沿线里程 JSON。
///
/// # Safety
/// `sampled_points_json` 与 `out_len` 必须为有效指针。
#[no_mangle]
pub unsafe extern "C" fn qxg_project_onto_route_json(
    lat: f64,
    lng: f64,
    sampled_points_json: *const u8,
    sampled_points_json_len: usize,
    dst: *mut u8,
    dst_cap: usize,
    out_len: *mut usize,
) -> c_int {
    unsafe {
        if sampled_points_json.is_null() || sampled_points_json_len == 0 || out_len.is_null() {
            return err::INVALID_ARG;
        }
        let slice = std::slice::from_raw_parts(sampled_points_json, sampled_points_json_len);
        let Ok(pts_str) = std::str::from_utf8(slice) else {
            return err::INVALID_ARG;
        };
        match qxg_core::project_onto_route_json(lat, lng, pts_str) {
            Ok(res_json) => write_out_bytes(res_json.as_bytes(), dst, dst_cap, out_len),
            Err(e) => error_code(&e),
        }
    }
}

/// 释放由本库通过 `CString::into_raw` 分配的 C 字符串 (空指针安全忽略)。
///
/// # Safety
/// `ptr` 必须为空指针或由本库 `CString::into_raw` 分配的有效指针，且不可重复释放。
#[no_mangle]
pub unsafe extern "C" fn qxg_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        unsafe {
            drop(std::ffi::CString::from_raw(ptr));
        }
    }
}

/// 库版本号字符串，静态生命周期。
#[no_mangle]
pub extern "C" fn qxg_version() -> *const c_char {
    concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr() as *const c_char
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ffi_coord_and_distance() {
        let mut gcj_lat = 0.0;
        let mut gcj_lng = 0.0;
        let rc = unsafe {
            qxg_convert_coord(30.657401, 104.065861, 0, 1, &mut gcj_lat, &mut gcj_lng)
        };
        assert_eq!(rc, err::OK);

        let mut wgs_lat = 0.0;
        let mut wgs_lng = 0.0;
        let rc = unsafe {
            qxg_convert_coord(gcj_lat, gcj_lng, 1, 0, &mut wgs_lat, &mut wgs_lng)
        };
        assert_eq!(rc, err::OK);
        assert!((wgs_lat - 30.657401).abs() < 1e-7);
        assert!((wgs_lng - 104.065861).abs() < 1e-7);

        let mut meters = 0.0;
        let rc = unsafe {
            qxg_distance_meters(39.9087, 116.3975, 31.2304, 121.4737, &mut meters)
        };
        assert_eq!(rc, err::OK);
        assert!(meters > 1_000_000.0);
    }

    #[test]
    fn test_ffi_geohash_and_search() {
        let mut buf = vec![0u8; 64];
        let mut out_len = 0usize;
        let rc = unsafe {
            qxg_geohash_encode(39.908722, 116.397499, 7, buf.as_mut_ptr(), buf.len(), &mut out_len)
        };
        assert_eq!(rc, err::OK);
        assert_eq!(out_len, 7);

        let mut search_buf = vec![0u8; 4096];
        let mut search_len = 0usize;
        let q = b"cq";
        let rc = unsafe {
            qxg_search_cities_json(
                q.as_ptr(),
                q.len(),
                5,
                search_buf.as_mut_ptr(),
                search_buf.len(),
                &mut search_len,
            )
        };
        assert_eq!(rc, err::OK);
        let json_str = std::str::from_utf8(&search_buf[..search_len]).unwrap();
        assert!(json_str.contains("重庆市"));
    }

    #[test]
    fn test_ffi_route_parse_and_export() {
        let gpx = br#"<?xml version="1.0" encoding="UTF-8"?>
<gpx version="1.1">
  <wpt lat="39.985" lon="116.185"><name>Supply</name><ele>320</ele></wpt>
  <trk><name>TestRoute</name><trkseg>
    <trkpt lat="39.980" lon="116.180"><ele>100</ele></trkpt>
    <trkpt lat="39.990" lon="116.190"><ele>400</ele></trkpt>
  </trkseg></trk>
</gpx>"#;
        let name = b"test.gpx";
        let mut parsed_buf = vec![0u8; 8192];
        let mut parsed_len = 0usize;
        let rc = unsafe {
            qxg_parse_route_json(
                name.as_ptr(),
                name.len(),
                gpx.as_ptr(),
                gpx.len(),
                std::ptr::null(),
                0,
                parsed_buf.as_mut_ptr(),
                parsed_buf.len(),
                &mut parsed_len,
            )
        };
        assert_eq!(rc, err::OK);
        let parsed_json = std::str::from_utf8(&parsed_buf[..parsed_len]).unwrap();
        assert!(parsed_json.contains("\"trackName\":\"TestRoute\""));
        assert!(parsed_json.contains("\"elevationGainM\":300"));

        let mut export_buf = vec![0u8; 8192];
        let mut export_len = 0usize;
        let rc = unsafe {
            qxg_export_gpx_json(
                parsed_json.as_ptr(),
                parsed_json.len(),
                export_buf.as_mut_ptr(),
                export_buf.len(),
                &mut export_len,
            )
        };
        assert_eq!(rc, err::OK);
        let exported_xml = std::str::from_utf8(&export_buf[..export_len]).unwrap();
        assert!(exported_xml.contains("<gpx version=\"1.1\""));
        assert!(exported_xml.contains("<trkpt "));
        unsafe {
            qxg_free_string(std::ptr::null_mut());
        }
    }
}
