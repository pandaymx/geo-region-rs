/*
 * qxg.h — 跨端地理坐标与行政区划检索引擎 C ABI 头文件
 *
 * 与 crates/qxg-ffi 的导出函数一一对应。所有函数均线程安全。
 * 变长字符串/JSON 输出统一采用「调用方缓冲 + out_len 回写」模式，
 * 避免跨语言/跨分配器释放内存问题；当缓冲区不足时返回 QXG_ERR_OUTPUT_TOO_SMALL
 * 并将所需字节数写入 *out_len。
 */
#ifndef QXG_H
#define QXG_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* 错误码定义 */
#define QXG_OK                      0
#define QXG_ERR_INVALID_ARG        -1
#define QXG_ERR_INVALID_COORD_SYS  -2
#define QXG_ERR_INVALID_GEOHASH    -3
#define QXG_ERR_OUTPUT_TOO_SMALL   -4
#define QXG_ERR_NOT_FOUND          -5
#define QXG_ERR_INTERNAL           -6

/* 坐标系标识常量 */
#define QXG_COORD_WGS84  0
#define QXG_COORD_GCJ02  1
#define QXG_COORD_BD09   2

/*
 * 坐标系互转 (WGS84 / GCJ02 / BD09)。
 * src_sys, dst_sys: 取值 QXG_COORD_WGS84 (0), QXG_COORD_GCJ02 (1), QXG_COORD_BD09 (2)。
 * out_lat, out_lng: 回写转换后的纬度与经度。
 */
int32_t qxg_convert_coord(double lat, double lng,
                          int32_t src_sys, int32_t dst_sys,
                          double *out_lat, double *out_lng);

/*
 * 判别经纬度是否位于中国国境加偏范围内。
 * 返回: 1 = 境内, 0 = 境外, 负值 = 非法坐标 (QXG_ERR_INVALID_ARG)。
 */
int32_t qxg_is_in_china(double lat, double lng);

/*
 * 计算两点间的 Haversine 球面距离 (单位: 米)。
 */
int32_t qxg_distance_meters(double lat1, double lng1,
                            double lat2, double lng2,
                            double *out_meters);

/*
 * 计算从 (lat1, lng1) 到 (lat2, lng2) 的初始球面方位角 (单位: 度, 范围 [0, 360))。
 */
int32_t qxg_bearing_degrees(double lat1, double lng1,
                            double lat2, double lng2,
                            double *out_degrees);

/*
 * Geohash 编码 (precision: 1..=12)。
 * 输出 UTF-8 字节流 (不带末尾 '\0') 至 dst[0..*out_len)。
 */
int32_t qxg_geohash_encode(double lat, double lng, size_t precision,
                           uint8_t *dst, size_t dst_cap, size_t *out_len);

/*
 * Geohash 解码中心点与边界框。
 * out_min_lat / out_min_lng / out_max_lat / out_max_lng 如不需要可传 NULL。
 */
int32_t qxg_geohash_decode(const uint8_t *hash, size_t hash_len,
                           double *out_center_lat, double *out_center_lng,
                           double *out_min_lat, double *out_min_lng,
                           double *out_max_lat, double *out_max_lng);

/*
 * 计算 Geohash 的 8 邻域网格，输出顺时针 8 方向 JSON 数组字符串:
 * ["n","ne","e","se","s","sw","w","nw"]。
 */
int32_t qxg_geohash_neighbors_json(const uint8_t *hash, size_t hash_len,
                                   uint8_t *dst, size_t dst_cap, size_t *out_len);

/*
 * 按关键词搜索城市/区县 (支持中文、全拼、首字母简拼、行政区划代码)，输出 JSON 数组。
 */
int32_t qxg_search_cities_json(const uint8_t *query, size_t query_len, size_t limit,
                               uint8_t *dst, size_t dst_cap, size_t *out_len);

/*
 * 获取全量 A-Z 城市分节列表 JSON 字符串 (供客户端城市选择器直接渲染)。
 * 若 dst 为 NULL 且 dst_cap == 0，仅向 *out_len 写入所需字节数并返回 QXG_ERR_OUTPUT_TOO_SMALL。
 */
int32_t qxg_city_sections_json(uint8_t *dst, size_t dst_cap, size_t *out_len);

/*
 * 根据行政区划 ID 查询完整省市区三级路径 JSON 字符串。
 */
int32_t qxg_resolve_division_json(uint32_t id,
                                  uint8_t *dst, size_t dst_cap, size_t *out_len);

/*
 * 将平铺经纬度数组 [lat0, lng0, lat1, lng1, ...] (flat_len 为 double 元素个数, 须为偶数)
 * 编码为标准 Google Encoded Polyline 字符串。
 */
int32_t qxg_polyline_encode(const double *flat_lat_lng, size_t flat_len,
                            uint8_t *dst, size_t dst_cap, size_t *out_len);

/*
 * 解码 Google Encoded Polyline 字符串至平铺经纬度数组 dst_lat_lng ([lat0, lng0, ...])。
 * *out_flat_len 回写所需的 double 元素个数 (2 * 点数)。
 */
int32_t qxg_polyline_decode(const uint8_t *encoded, size_t encoded_len,
                            double *dst_lat_lng, size_t dst_flat_cap, size_t *out_flat_len);

/*
 * 一站式户外轨迹四级抗漂移滤波、分段非递归 Douglas-Peucker 抽稀与 Google Encoded Polyline 归档。
 */
int32_t qxg_process_track_json(const uint8_t *raw_json, size_t raw_json_len,
                               double tolerance_meters,
                               uint8_t *dst, size_t dst_cap, size_t *out_len);

/*
 * 解析 GPX 1.0/1.1 或 KML 2.2 路线文件并测算里程、高程去噪爬升/下降、抽稀与剖面 (输出 ParsedRouteTrack JSON)。
 * file_name / file_name_len 为文件名 (如 "route.gpx"，传 NULL/0 时按 XML 内容自动识别)。
 * source_coord_sys / source_coord_sys_len 为源坐标系 (传 NULL/0 或 "auto" 时自动探测或默认 WGS84)。
 */
int32_t qxg_parse_route_json(const uint8_t *file_name, size_t file_name_len,
                             const uint8_t *content, size_t content_len,
                             const uint8_t *source_coord_sys, size_t source_coord_sys_len,
                             uint8_t *dst, size_t dst_cap, size_t *out_len);

/*
 * 根据 JSON 请求 (兼容 ParsedRouteTrack / GpxExportRequest) 导出标准 WGS-84 GPX 1.1 XML。
 */
int32_t qxg_export_gpx_json(const uint8_t *request_json, size_t request_json_len,
                            uint8_t *dst, size_t dst_cap, size_t *out_len);

/*
 * 直接基于原始点集 JSON 计算路线指标、抽稀、BBox 与高程剖面 (输出 ParsedRouteTrack JSON)。
 */
int32_t qxg_compute_route_metrics_json(const uint8_t *request_json, size_t request_json_len,
                                       uint8_t *dst, size_t dst_cap, size_t *out_len);

/*
 * 将目标经纬度投影到抽稀轨迹折线上，输出 PolylineProjection JSON (offRouteMeters / distanceAlongKm)。
 */
int32_t qxg_project_onto_route_json(double lat, double lng,
                                    const uint8_t *sampled_points_json, size_t sampled_points_json_len,
                                    uint8_t *dst, size_t dst_cap, size_t *out_len);

/* 释放由本库堆分配的 C 字符串 (空指针安全忽略)。 */
void qxg_free_string(char *ptr);

/* 库版本号 (静态末尾零结尾字符串, 无需释放)。 */
const char *qxg_version(void);

#ifdef __cplusplus
}
#endif

#endif /* QXG_H */
