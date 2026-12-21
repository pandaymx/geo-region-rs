//! JNI 绑定层：对应 Java 类 `io.github.pandaymx.georegion.GeoRegion`。
//!
//! - 原生库名 `qxg_jni` (`libqxg_jni.so` / `libqxg_jni.dylib` / `qxg_jni.dll`)。
//! - 非法参数统一抛出 `java.lang.IllegalArgumentException`。

use jni::{
    objects::{JByteArray, JClass, JDoubleArray, JIntArray, JObjectArray, JString},
    sys::{jboolean, jdouble, jint, JNI_FALSE, JNI_TRUE},
    JNIEnv,
};

use qxg_core::CoordinateSystem;

fn arg_err(env: &mut JNIEnv, msg: &str) {
    let _ = env.throw_new("java/lang/IllegalArgumentException", msg);
}

fn null_string<'local>() -> JString<'local> {
    unsafe { JString::from_raw(std::ptr::null_mut()) }
}

fn null_double_array<'local>() -> JDoubleArray<'local> {
    unsafe { JDoubleArray::from_raw(std::ptr::null_mut()) }
}

fn null_int_array<'local>() -> JIntArray<'local> {
    unsafe { JIntArray::from_raw(std::ptr::null_mut()) }
}

fn null_object_array<'local>() -> JObjectArray<'local> {
    unsafe { JObjectArray::from_raw(std::ptr::null_mut()) }
}

fn jdouble_array_to_vec(
    env: &mut JNIEnv,
    arr: &JDoubleArray,
    name: &str,
) -> Option<Vec<f64>> {
    if arr.is_null() {
        arg_err(env, &format!("{name} 不能为 null"));
        return None;
    }
    let len = match env.get_array_length(arr) {
        Ok(l) => l as usize,
        Err(e) => {
            arg_err(env, &format!("获取数组 {name} 长度失败: {e}"));
            return None;
        }
    };
    let mut buf = vec![0.0f64; len];
    if let Err(e) = env.get_double_array_region(arr, 0, &mut buf) {
        arg_err(env, &format!("读取数组 {name} 失败: {e}"));
        return None;
    }
    Some(buf)
}

fn jint_array_to_vec_optional(
    env: &mut JNIEnv,
    arr: &JIntArray,
    name: &str,
) -> Option<Vec<i32>> {
    if arr.is_null() {
        return Some(Vec::new());
    }
    let len = match env.get_array_length(arr) {
        Ok(l) => l as usize,
        Err(e) => {
            arg_err(env, &format!("获取数组 {name} 长度失败: {e}"));
            return None;
        }
    };
    let mut buf = vec![0i32; len];
    if let Err(e) = env.get_int_array_region(arr, 0, &mut buf) {
        arg_err(env, &format!("读取数组 {name} 失败: {e}"));
        return None;
    }
    Some(buf)
}

fn to_jint_array<'local>(env: &mut JNIEnv<'local>, slice: &[i32]) -> JIntArray<'local> {
    let res = (|| -> jni::errors::Result<JIntArray<'local>> {
        let arr = env.new_int_array(slice.len() as i32)?;
        env.set_int_array_region(&arr, 0, slice)?;
        Ok(arr)
    })();
    match res {
        Ok(arr) => arr,
        Err(e) => {
            arg_err(env, &format!("构造 int[] 失败: {e}"));
            null_int_array()
        }
    }
}

fn jstring_to_rust(env: &mut JNIEnv, s: &JString, name: &str) -> Option<String> {
    if s.is_null() {
        arg_err(env, &format!("{name} 不能为 null"));
        return None;
    }
    match env.get_string(s) {
        Ok(js) => Some(js.into()),
        Err(e) => {
            arg_err(env, &format!("读取字符串 {name} 失败: {e}"));
            None
        }
    }
}

fn jstring_to_rust_optional(env: &mut JNIEnv, s: &JString, name: &str) -> Option<Option<String>> {
    if s.is_null() {
        return Some(None);
    }
    match env.get_string(s) {
        Ok(js) => Some(Some(js.into())),
        Err(e) => {
            arg_err(env, &format!("读取字符串 {name} 失败: {e}"));
            None
        }
    }
}

fn jbyte_array_to_vec(env: &mut JNIEnv, arr: &JByteArray, name: &str) -> Option<Vec<u8>> {
    if arr.is_null() {
        arg_err(env, &format!("{name} 不能为 null"));
        return None;
    }
    match env.convert_byte_array(arr) {
        Ok(bytes) => Some(bytes),
        Err(e) => {
            arg_err(env, &format!("读取字节数组 {name} 失败: {e}"));
            None
        }
    }
}

fn rust_to_jstring<'local>(env: &mut JNIEnv<'local>, s: &str) -> JString<'local> {
    match env.new_string(s) {
        Ok(js) => js,
        Err(e) => {
            arg_err(env, &format!("构造返回字符串失败: {e}"));
            null_string()
        }
    }
}

fn to_jdouble_array<'local>(env: &mut JNIEnv<'local>, slice: &[f64]) -> JDoubleArray<'local> {
    let res = (|| -> jni::errors::Result<JDoubleArray<'local>> {
        let arr = env.new_double_array(slice.len() as i32)?;
        env.set_double_array_region(&arr, 0, slice)?;
        Ok(arr)
    })();
    match res {
        Ok(arr) => arr,
        Err(e) => {
            arg_err(env, &format!("构造 double[] 失败: {e}"));
            null_double_array()
        }
    }
}

/// `io.github.pandaymx.georegion.GeoRegion.convertCoord(double lat, double lng, int srcSystem, int dstSystem) -> double[2]`
///
/// # Safety
/// 由 JVM JNI 运行时调用。
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_pandaymx_georegion_GeoRegion_convertCoord<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    lat: jdouble,
    lng: jdouble,
    src_system: jint,
    dst_system: jint,
) -> JDoubleArray<'local> {
    let src = match CoordinateSystem::from_id(src_system) {
        Ok(s) => s,
        Err(e) => {
            arg_err(&mut env, &e.to_string());
            return null_double_array();
        }
    };
    let dst = match CoordinateSystem::from_id(dst_system) {
        Ok(s) => s,
        Err(e) => {
            arg_err(&mut env, &e.to_string());
            return null_double_array();
        }
    };
    match qxg_core::convert_coord(lat, lng, src, dst) {
        Ok(c) => to_jdouble_array(&mut env, &[c.lat, c.lng]),
        Err(e) => {
            arg_err(&mut env, &e.to_string());
            null_double_array()
        }
    }
}

/// `io.github.pandaymx.georegion.GeoRegion.isInChina(double lat, double lng) -> boolean`
///
/// # Safety
/// 由 JVM JNI 运行时调用。
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_pandaymx_georegion_GeoRegion_isInChina<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    lat: jdouble,
    lng: jdouble,
) -> jboolean {
    if let Err(e) = qxg_core::validate_coord(lat, lng) {
        arg_err(&mut env, &e.to_string());
        return JNI_FALSE;
    }
    if qxg_core::is_in_china(lat, lng) {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

/// `io.github.pandaymx.georegion.GeoRegion.distanceMeters(double lat1, double lng1, double lat2, double lng2) -> double`
///
/// # Safety
/// 由 JVM JNI 运行时调用。
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_pandaymx_georegion_GeoRegion_distanceMeters<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    lat1: jdouble,
    lng1: jdouble,
    lat2: jdouble,
    lng2: jdouble,
) -> jdouble {
    match qxg_core::haversine_distance_meters(lat1, lng1, lat2, lng2) {
        Ok(d) => d,
        Err(e) => {
            arg_err(&mut env, &e.to_string());
            0.0
        }
    }
}

/// `io.github.pandaymx.georegion.GeoRegion.bearingDegrees(double lat1, double lng1, double lat2, double lng2) -> double`
///
/// # Safety
/// 由 JVM JNI 运行时调用。
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_pandaymx_georegion_GeoRegion_bearingDegrees<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    lat1: jdouble,
    lng1: jdouble,
    lat2: jdouble,
    lng2: jdouble,
) -> jdouble {
    match qxg_core::bearing_degrees(lat1, lng1, lat2, lng2) {
        Ok(deg) => deg,
        Err(e) => {
            arg_err(&mut env, &e.to_string());
            0.0
        }
    }
}

/// `io.github.pandaymx.georegion.GeoRegion.geohashEncode(double lat, double lng, int precision) -> String`
///
/// # Safety
/// 由 JVM JNI 运行时调用。
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_pandaymx_georegion_GeoRegion_geohashEncode<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    lat: jdouble,
    lng: jdouble,
    precision: jint,
) -> JString<'local> {
    if precision < 1 || precision > 12 {
        arg_err(&mut env, &format!("非法 Geohash 精度: {precision} (有效范围 1..=12)"));
        return null_string();
    }
    match qxg_core::geohash_encode(lat, lng, precision as usize) {
        Ok(s) => rust_to_jstring(&mut env, &s),
        Err(e) => {
            arg_err(&mut env, &e.to_string());
            null_string()
        }
    }
}

/// `io.github.pandaymx.georegion.GeoRegion.geohashDecode(String geohash) -> double[6]`
/// 返回 `[centerLat, centerLng, minLat, minLng, maxLat, maxLng]`。
///
/// # Safety
/// 由 JVM JNI 运行时调用。
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_pandaymx_georegion_GeoRegion_geohashDecode<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    geohash: JString<'local>,
) -> JDoubleArray<'local> {
    let Some(hash) = jstring_to_rust(&mut env, &geohash, "geohash") else {
        return null_double_array();
    };
    match qxg_core::geohash_decode(&hash) {
        Ok(b) => to_jdouble_array(
            &mut env,
            &[
                b.center_lat,
                b.center_lng,
                b.min_lat,
                b.min_lng,
                b.max_lat,
                b.max_lng,
            ],
        ),
        Err(e) => {
            arg_err(&mut env, &e.to_string());
            null_double_array()
        }
    }
}

/// `io.github.pandaymx.georegion.GeoRegion.geohashNeighbors(String geohash) -> String[8]`
/// 按顺时针返回 `[N, NE, E, SE, S, SW, W, NW]`。
///
/// # Safety
/// 由 JVM JNI 运行时调用。
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_pandaymx_georegion_GeoRegion_geohashNeighbors<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    geohash: JString<'local>,
) -> JObjectArray<'local> {
    let Some(hash) = jstring_to_rust(&mut env, &geohash, "geohash") else {
        return null_object_array();
    };
    let nb = match qxg_core::geohash_neighbors(&hash) {
        Ok(nb) => nb,
        Err(e) => {
            arg_err(&mut env, &e.to_string());
            return null_object_array();
        }
    };
    let res = (|| -> jni::errors::Result<JObjectArray<'local>> {
        let str_cls = env.find_class("java/lang/String")?;
        let init = env.new_string("")?;
        let arr = env.new_object_array(8, str_cls, init)?;
        for (i, dir_hash) in nb.as_array().iter().enumerate() {
            let js = env.new_string(dir_hash)?;
            env.set_object_array_element(&arr, i as i32, js)?;
        }
        Ok(arr)
    })();
    match res {
        Ok(arr) => arr,
        Err(e) => {
            arg_err(&mut env, &format!("构造 String[] 失败: {e}"));
            null_object_array()
        }
    }
}

/// `io.github.pandaymx.georegion.GeoRegion.searchCitiesJson(String query, int limit) -> String`
///
/// # Safety
/// 由 JVM JNI 运行时调用。
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_pandaymx_georegion_GeoRegion_searchCitiesJson<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    query: JString<'local>,
    limit: jint,
) -> JString<'local> {
    let Some(q) = jstring_to_rust(&mut env, &query, "query") else {
        return null_string();
    };
    if limit <= 0 {
        arg_err(&mut env, "limit 必须为正整数");
        return null_string();
    }
    match qxg_core::search_cities_json(&q, limit as usize) {
        Ok(json) => rust_to_jstring(&mut env, &json),
        Err(e) => {
            arg_err(&mut env, &e.to_string());
            null_string()
        }
    }
}

/// `io.github.pandaymx.georegion.GeoRegion.getCitySectionsJson() -> String`
///
/// # Safety
/// 由 JVM JNI 运行时调用。
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_pandaymx_georegion_GeoRegion_getCitySectionsJson<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> JString<'local> {
    rust_to_jstring(&mut env, qxg_core::city_sections_json())
}

/// `io.github.pandaymx.georegion.GeoRegion.resolveDivisionByIdJson(int id) -> String`
///
/// # Safety
/// 由 JVM JNI 运行时调用。
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_pandaymx_georegion_GeoRegion_resolveDivisionByIdJson<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    id: jint,
) -> JString<'local> {
    if id <= 0 {
        arg_err(&mut env, &format!("非法行政区划 ID: {id}"));
        return null_string();
    }
    match qxg_core::resolve_division_by_id_json(id as u32) {
        Ok(json) => rust_to_jstring(&mut env, &json),
        Err(e) => {
            arg_err(&mut env, &e.to_string());
            null_string()
        }
    }
}

/// `io.github.pandaymx.georegion.GeoRegion.toPinyin(String text) -> String`
///
/// # Safety
/// 由 JVM JNI 运行时调用。
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_pandaymx_georegion_GeoRegion_toPinyin<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    text: JString<'local>,
) -> JString<'local> {
    let Some(t) = jstring_to_rust(&mut env, &text, "text") else {
        return null_string();
    };
    rust_to_jstring(&mut env, &qxg_core::to_pinyin_full(&t))
}

/// `io.github.pandaymx.georegion.GeoRegion.toPinyinInitials(String text) -> String`
///
/// # Safety
/// 由 JVM JNI 运行时调用。
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_pandaymx_georegion_GeoRegion_toPinyinInitials<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    text: JString<'local>,
) -> JString<'local> {
    let Some(t) = jstring_to_rust(&mut env, &text, "text") else {
        return null_string();
    };
    rust_to_jstring(&mut env, &qxg_core::to_pinyin_initials(&t))
}

/// `io.github.pandaymx.georegion.GeoRegion.encodePolyline(double[] flatLatLng) -> String`
///
/// # Safety
/// 由 JVM JNI 运行时调用。
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_pandaymx_georegion_GeoRegion_encodePolyline<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    flat_lat_lng: JDoubleArray<'local>,
) -> JString<'local> {
    let Some(flat) = jdouble_array_to_vec(&mut env, &flat_lat_lng, "flatLatLng") else {
        return null_string();
    };
    match qxg_core::encode_polyline_flat(&flat) {
        Ok(encoded) => rust_to_jstring(&mut env, &encoded),
        Err(e) => {
            arg_err(&mut env, &e.to_string());
            null_string()
        }
    }
}

/// `io.github.pandaymx.georegion.GeoRegion.decodePolyline(String encoded) -> double[]`
///
/// # Safety
/// 由 JVM JNI 运行时调用。
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_pandaymx_georegion_GeoRegion_decodePolyline<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    encoded: JString<'local>,
) -> JDoubleArray<'local> {
    let Some(enc_str) = jstring_to_rust(&mut env, &encoded, "encoded") else {
        return null_double_array();
    };
    match qxg_core::decode_polyline_flat(&enc_str) {
        Ok(flat) => to_jdouble_array(&mut env, &flat),
        Err(e) => {
            arg_err(&mut env, &e.to_string());
            null_double_array()
        }
    }
}

/// `io.github.pandaymx.georegion.GeoRegion.simplifyTrackIndices(double[] flatLatLng, int[] segmentIndices, double toleranceMeters) -> int[]`
///
/// # Safety
/// 由 JVM JNI 运行时调用。
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_pandaymx_georegion_GeoRegion_simplifyTrackIndices<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    flat_lat_lng: JDoubleArray<'local>,
    segment_indices: JIntArray<'local>,
    tolerance_meters: jdouble,
) -> JIntArray<'local> {
    let Some(flat) = jdouble_array_to_vec(&mut env, &flat_lat_lng, "flatLatLng") else {
        return null_int_array();
    };
    let Some(segs) = jint_array_to_vec_optional(&mut env, &segment_indices, "segmentIndices") else {
        return null_int_array();
    };
    match qxg_core::simplify_segmented_indices_dp(&flat, &segs, tolerance_meters) {
        Ok(indices) => {
            let i32_indices: Vec<i32> = indices.into_iter().map(|idx| idx as i32).collect();
            to_jint_array(&mut env, &i32_indices)
        }
        Err(e) => {
            arg_err(&mut env, &e.to_string());
            null_int_array()
        }
    }
}

/// `io.github.pandaymx.georegion.GeoRegion.simplifyCoords(double[] flatLatLng, double toleranceMeters) -> double[]`
///
/// # Safety
/// 由 JVM JNI 运行时调用。
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_pandaymx_georegion_GeoRegion_simplifyCoords<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    flat_lat_lng: JDoubleArray<'local>,
    tolerance_meters: jdouble,
) -> JDoubleArray<'local> {
    let Some(flat) = jdouble_array_to_vec(&mut env, &flat_lat_lng, "flatLatLng") else {
        return null_double_array();
    };
    match qxg_core::simplify_coords_dp(&flat, tolerance_meters) {
        Ok(simplified) => to_jdouble_array(&mut env, &simplified),
        Err(e) => {
            arg_err(&mut env, &e.to_string());
            null_double_array()
        }
    }
}

/// `io.github.pandaymx.georegion.GeoRegion.processTrackJson(String rawPointsJson, double toleranceMeters) -> String`
///
/// # Safety
/// 由 JVM JNI 运行时调用。
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_pandaymx_georegion_GeoRegion_processTrackJson<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    raw_points_json: JString<'local>,
    tolerance_meters: jdouble,
) -> JString<'local> {
    let Some(raw_json) = jstring_to_rust(&mut env, &raw_points_json, "rawPointsJson") else {
        return null_string();
    };
    match qxg_core::process_track_json(&raw_json, tolerance_meters) {
        Ok(report_json) => rust_to_jstring(&mut env, &report_json),
        Err(e) => {
            arg_err(&mut env, &e.to_string());
            null_string()
        }
    }
}

/// `io.github.pandaymx.georegion.GeoRegion.parseRouteJson(String fileName, byte[] content, String sourceCoordSystem) -> String`
///
/// # Safety
/// 由 JVM JNI 运行时调用。
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_pandaymx_georegion_GeoRegion_parseRouteJson<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    file_name: JString<'local>,
    content: JByteArray<'local>,
    source_coord_system: JString<'local>,
) -> JString<'local> {
    let Some(file_name_opt) = jstring_to_rust_optional(&mut env, &file_name, "fileName") else {
        return null_string();
    };
    let Some(bytes) = jbyte_array_to_vec(&mut env, &content, "content") else {
        return null_string();
    };
    let Some(coord_sys_opt) =
        jstring_to_rust_optional(&mut env, &source_coord_system, "sourceCoordSystem")
    else {
        return null_string();
    };

    let name_ref = file_name_opt.as_deref().unwrap_or("");
    match qxg_core::parse_route_json(name_ref, &bytes, coord_sys_opt.as_deref()) {
        Ok(json) => rust_to_jstring(&mut env, &json),
        Err(e) => {
            arg_err(&mut env, &e.to_string());
            null_string()
        }
    }
}

/// `io.github.pandaymx.georegion.GeoRegion.exportGpxFromJson(String requestJson) -> String`
///
/// # Safety
/// 由 JVM JNI 运行时调用。
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_pandaymx_georegion_GeoRegion_exportGpxFromJson<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    request_json: JString<'local>,
) -> JString<'local> {
    let Some(req_str) = jstring_to_rust(&mut env, &request_json, "requestJson") else {
        return null_string();
    };
    match qxg_core::export_gpx_from_json(&req_str) {
        Ok(gpx_xml) => rust_to_jstring(&mut env, &gpx_xml),
        Err(e) => {
            arg_err(&mut env, &e.to_string());
            null_string()
        }
    }
}

/// `io.github.pandaymx.georegion.GeoRegion.computeRouteMetricsJson(String requestJson) -> String`
///
/// # Safety
/// 由 JVM JNI 运行时调用。
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_pandaymx_georegion_GeoRegion_computeRouteMetricsJson<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    request_json: JString<'local>,
) -> JString<'local> {
    let Some(req_str) = jstring_to_rust(&mut env, &request_json, "requestJson") else {
        return null_string();
    };
    match qxg_core::compute_route_metrics_json(&req_str) {
        Ok(res_json) => rust_to_jstring(&mut env, &res_json),
        Err(e) => {
            arg_err(&mut env, &e.to_string());
            null_string()
        }
    }
}

/// `io.github.pandaymx.georegion.GeoRegion.projectOntoRouteJson(double lat, double lng, String sampledPointsJson) -> String`
///
/// # Safety
/// 由 JVM JNI 运行时调用。
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_pandaymx_georegion_GeoRegion_projectOntoRouteJson<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    lat: jdouble,
    lng: jdouble,
    sampled_points_json: JString<'local>,
) -> JString<'local> {
    let Some(pts_str) = jstring_to_rust(&mut env, &sampled_points_json, "sampledPointsJson") else {
        return null_string();
    };
    match qxg_core::project_onto_route_json(lat, lng, &pts_str) {
        Ok(res_json) => rust_to_jstring(&mut env, &res_json),
        Err(e) => {
            arg_err(&mut env, &e.to_string());
            null_string()
        }
    }
}

/// `io.github.pandaymx.georegion.GeoRegion.version() -> String`
///
/// # Safety
/// 由 JVM JNI 运行时调用。
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_pandaymx_georegion_GeoRegion_version<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> JString<'local> {
    rust_to_jstring(&mut env, env!("CARGO_PKG_VERSION"))
}
