package io.github.pandaymx.georegion;

import java.nio.charset.StandardCharsets;

/**
 * 跨端地理坐标与行政区划检索引擎 Java/Kotlin 封装 (Rust 核心, JNI 绑定)。
 *
 * <p>核心能力:
 * <ul>
 *   <li>高精度坐标系转换: 支持 {@link #COORD_WGS84}、{@link #COORD_GCJ02}、{@link #COORD_BD09} 任意两两互转
 *       (其中 {@code GCJ02 -> WGS84} 采用不动点迭代逆变换, 误差 {@code < 1e-7} 度)。</li>
 *   <li>球面几何测算: Haversine 大圆距离 ({@link #distanceMeters}) 与初始方位角 ({@link #bearingDegrees})。</li>
 *   <li>Geohash 空间网格: 1~12 精度编码 ({@link #geohashEncode})、中心与边界框解码 ({@link #geohashDecode})、
 *       顺时针 8 邻域计算 ({@link #geohashNeighbors})。</li>
 *   <li>中国行政区划与多音字地名拼音检索引擎: 全量 {@code A-Z} 城市分节 ({@link #getCitySectionsJson})、
 *       毫秒级多模态城市/区县搜索 ({@link #searchCitiesJson}，支持中文、全拼、首字母简拼如 {@code cq/la/xm/cd}、6 位行政代码)、
 *       按 ID 解析省市区三级完整路径 ({@link #resolveDivisionByIdJson})。</li>
 * </ul>
 *
 * <p>所有方法均线程安全；非法参数统一抛出 {@link IllegalArgumentException}。
 */
public final class GeoRegion {

    /** 坐标系: GPS 原始坐标系 (WGS-84)。 */
    public static final int COORD_WGS84 = 0;
    /** 坐标系: 国测局火星坐标系 (GCJ-02，高德/腾讯地图使用)。 */
    public static final int COORD_GCJ02 = 1;
    /** 坐标系: 百度经纬度坐标系 (BD-09LL，百度地图使用)。 */
    public static final int COORD_BD09 = 2;

    private GeoRegion() {}

    static {
        GeoRegionNative.load();
    }

    /**
     * 坐标系互转。
     *
     * @param lat       源纬度 (-90 ~ 90)
     * @param lng       源经度 (-180 ~ 180)
     * @param srcSystem 源坐标系 ({@link #COORD_WGS84}, {@link #COORD_GCJ02}, {@link #COORD_BD09})
     * @param dstSystem 目标坐标系 ({@link #COORD_WGS84}, {@link #COORD_GCJ02}, {@link #COORD_BD09})
     * @return 长度为 2 的数组 {@code [lat, lng]}
     */
    public static native double[] convertCoord(double lat, double lng, int srcSystem, int dstSystem);

    /**
     * 判别经纬度是否位于中国国境加偏范围内。
     */
    public static native boolean isInChina(double lat, double lng);

    /**
     * 计算两点间的 Haversine 球面距离 (单位: 米)。
     */
    public static native double distanceMeters(double lat1, double lng1, double lat2, double lng2);

    /**
     * 计算从起点到终点的初始球面方位角 (单位: 度, 范围 {@code [0, 360)})。
     */
    public static native double bearingDegrees(double lat1, double lng1, double lat2, double lng2);

    /**
     * 将经纬度编码为指定精度的 Geohash 字符串。
     *
     * @param lat       纬度 (-90 ~ 90)
     * @param lng       经度 (-180 ~ 180)
     * @param precision 精度位数 (1 ~ 12)
     * @return Geohash 字符串
     */
    public static native String geohashEncode(double lat, double lng, int precision);

    /**
     * 解码 Geohash 字符串，返回中心点与边界框。
     *
     * @param geohash 1~12 位 Geohash 字符串
     * @return 长度为 6 的数组 {@code [centerLat, centerLng, minLat, minLng, maxLat, maxLng]}
     */
    public static native double[] geohashDecode(String geohash);

    /**
     * 计算指定 Geohash 网格周围 8 个方向的同精度相邻网格。
     *
     * @param geohash 1~12 位 Geohash 字符串
     * @return 长度为 8 的数组，按顺时针排序 {@code [N, NE, E, SE, S, SW, W, NW]}
     */
    public static native String[] geohashNeighbors(String geohash);

    /**
     * 按关键词搜索城市或区县，支持中文前缀/子串、全拼前缀、拼音首字母简拼 (如 {@code cq/la/xm/cd}) 与行政代码。
     *
     * @param query 搜索关键词
     * @param limit 最大返回数量
     * @return JSON 数组字符串
     */
    public static native String searchCitiesJson(String query, int limit);

    /**
     * 按关键词搜索城市或区县 (默认最多返回 50 条)。
     */
    public static String searchCitiesJson(String query) {
        return searchCitiesJson(query, 50);
    }

    /**
     * 获取全量 {@code A-Z} 城市分节列表 JSON 字符串 (已自动处理「直辖县级行政区划」摊平与去重)。
     */
    public static native String getCitySectionsJson();

    /**
     * 根据 6 位行政区划 ID 解析完整的省市区三级路径 JSON 字符串。
     */
    public static native String resolveDivisionByIdJson(int id);

    /**
     * 将中文地名或文本转换为无空格小写全拼 (优先匹配中国地名多音字词典)。
     */
    public static native String toPinyin(String text);

    /**
     * 将中文地名或文本转换为大写拼音首字母缩写 (优先匹配中国地名多音字词典)。
     */
    public static native String toPinyinInitials(String text);

    /**
     * 将平铺经纬度数组 {@code [lat0, lng0, lat1, lng1, ...]} 编码为标准 Google Encoded Polyline 字符串 ({@code 1e-5} 度精度)。
     *
     * @param flatLatLng 长度为偶数的交错经纬度数组 {@code [lat0, lng0, lat1, lng1, ...]}
     * @return Google Encoded Polyline 压缩字符串
     */
    public static native String encodePolyline(double[] flatLatLng);

    /**
     * 解码标准 Google Encoded Polyline 字符串为平铺经纬度数组 {@code [lat0, lng0, lat1, lng1, ...]}。
     *
     * @param encoded Google Encoded Polyline 字符串
     * @return 长度为 {@code 2 * N} 的平铺经纬度数组
     */
    public static native double[] decodePolyline(String encoded);

    /**
     * 按 {@code segmentIndices} 分段执行非递归显式栈 Douglas-Peucker 轨迹抽稀，返回保留点的升序下标数组。
     *
     * @param flatLatLng      长度为 {@code 2 * N} 的平铺经纬度数组 {@code [lat0, lng0, ...]}
     * @param segmentIndices  长度为 {@code N} 的分段标识数组 (传 {@code null} 或空数组表示单一段)
     * @param toleranceMeters 弦线最大允许垂直偏离阈值 (单位: 米, 如 {@code 2.0})
     * @return 保留点的下标数组 {@code int[]}
     */
    public static native int[] simplifyTrackIndices(
            double[] flatLatLng, int[] segmentIndices, double toleranceMeters);

    /**
     * 对平铺经纬度数组 {@code [lat0, lng0, lat1, lng1, ...]} 执行非递归 Douglas-Peucker 抽稀，直接返回抽稀后的平铺经纬度数组。
     *
     * @param flatLatLng      长度为 {@code 2 * N} 的平铺经纬度数组
     * @param toleranceMeters 弦线最大允许垂直偏离阈值 (单位: 米, 如 {@code 2.0})
     * @return 抽稀后的平铺经纬度数组 {@code double[]}
     */
    public static native double[] simplifyCoords(double[] flatLatLng, double toleranceMeters);

    /**
     * 一站式执行户外轨迹四级抗漂移滤波、分段 Douglas-Peucker 抽稀与 Google Encoded Polyline 归档。
     *
     * @param rawPointsJson   原始轨迹点 JSON 数组字符串
     * @param toleranceMeters 抽稀偏离阈值 (米, 如 {@code 2.0})
     * @return 归档摘要 JSON 字符串 ({@code TrackProcessReport})
     */
    public static native String processTrackJson(String rawPointsJson, double toleranceMeters);

    /**
     * 解析 GPX 1.0/1.1 或 KML 2.2 路线文件字节流，测算总里程、高程去噪爬升/下降、BBox、抽稀点集、高程剖面与路标。
     *
     * @param fileName          文件名 (如 {@code "xiangshan.gpx"} / {@code "route.kml"}，传 {@code null} 或 {@code "auto"} 自动识别)
     * @param content           GPX/KML UTF-8 字节数组
     * @param sourceCoordSystem 源坐标系 ({@code "WGS84"} / {@code "GCJ02"} / {@code "BD09"}，传 {@code null} 或 {@code "AUTO"} 自动识别/默认 WGS84)
     * @return {@code ParsedRouteTrack} JSON 字符串
     */
    public static native String parseRouteJson(
            String fileName, byte[] content, String sourceCoordSystem);

    /**
     * 解析 GPX 1.0/1.1 或 KML 2.2 XML 字符串的便捷封装 (UTF-8 编码)。
     */
    public static String parseRouteXmlJson(
            String fileName, String xmlContent, String sourceCoordSystem) {
        if (xmlContent == null) {
            throw new IllegalArgumentException("xmlContent 不能为 null");
        }
        return parseRouteJson(
                fileName, xmlContent.getBytes(StandardCharsets.UTF_8), sourceCoordSystem);
    }

    /**
     * 根据 JSON 请求导出标准 WGS-84 GPX 1.1 XML 字符串 (兼容 {@code ParsedRouteTrack} 与 {@code GpxExportRequest} JSON)。
     *
     * @param requestJson 导出请求 JSON
     * @return 标准 GPX 1.1 UTF-8 XML 字符串
     */
    public static native String exportGpxFromJson(String requestJson);

    /**
     * 直接基于原始轨迹点与路标 JSON 计算路线指标、抽稀、BBox 与高程剖面。
     *
     * @param requestJson {@code RouteMetricsRequest} JSON 字符串
     * @return {@code ParsedRouteTrack} JSON 字符串
     */
    public static native String computeRouteMetricsJson(String requestJson);

    /**
     * 将目标经纬度投影到抽稀路线折线上，返回垂直偏航距离与沿线里程 JSON。
     *
     * @param lat               目标纬度
     * @param lng               目标经度
     * @param sampledPointsJson {@code RouteSampledPoint[]} JSON 数组字符串
     * @return {@code PolylineProjection} JSON 字符串
     */
    public static native String projectOntoRouteJson(
            double lat, double lng, String sampledPointsJson);

    /**
     * 获取原生库版本号。
     */
    public static native String version();
}
