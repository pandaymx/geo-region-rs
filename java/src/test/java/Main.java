import io.github.pandaymx.georegion.GeoRegion;

import java.nio.charset.StandardCharsets;
import java.util.Arrays;

public class Main {
    public static void main(String[] args) {
        System.out.println("geo-region version: " + GeoRegion.version());
        check("version non-empty", !GeoRegion.version().isEmpty());

        // 1. WGS84 <-> GCJ02 <-> BD09 高精度坐标互转验证
        double wgsLat = 30.657401;
        double wgsLng = 104.065861;
        check("chengdu in china", GeoRegion.isInChina(wgsLat, wgsLng));
        check("new york out of china", !GeoRegion.isInChina(40.7128, -74.0060));

        double[] gcj = GeoRegion.convertCoord(wgsLat, wgsLng, GeoRegion.COORD_WGS84, GeoRegion.COORD_GCJ02);
        check("gcj shifted", Math.abs(gcj[0] - wgsLat) > 1e-4 && Math.abs(gcj[1] - wgsLng) > 1e-4);

        double[] wgsBack = GeoRegion.convertCoord(gcj[0], gcj[1], GeoRegion.COORD_GCJ02, GeoRegion.COORD_WGS84);
        double errLat = Math.abs(wgsBack[0] - wgsLat);
        double errLng = Math.abs(wgsBack[1] - wgsLng);
        System.out.printf("GCJ02 -> WGS84 roundtrip error: dLat=%.11f, dLng=%.11f%n", errLat, errLng);
        check("gcj02 -> wgs84 precision < 1e-7", errLat < 1e-7 && errLng < 1e-7);

        double[] bd = GeoRegion.convertCoord(gcj[0], gcj[1], GeoRegion.COORD_GCJ02, GeoRegion.COORD_BD09);
        double[] gcjFromBd = GeoRegion.convertCoord(bd[0], bd[1], GeoRegion.COORD_BD09, GeoRegion.COORD_GCJ02);
        check("bd09 <-> gcj02 roundtrip", Math.abs(gcjFromBd[0] - gcj[0]) < 1e-6 && Math.abs(gcjFromBd[1] - gcj[1]) < 1e-6);

        double[] bdFromWgs = GeoRegion.convertCoord(wgsLat, wgsLng, GeoRegion.COORD_WGS84, GeoRegion.COORD_BD09);
        double[] wgsFromBd = GeoRegion.convertCoord(bdFromWgs[0], bdFromWgs[1], GeoRegion.COORD_BD09, GeoRegion.COORD_WGS84);
        check("wgs84 <-> bd09 roundtrip", Math.abs(wgsFromBd[0] - wgsLat) < 1e-6 && Math.abs(wgsFromBd[1] - wgsLng) < 1e-6);

        // 2. Haversine 球面距离与方位角
        double dist = GeoRegion.distanceMeters(39.9087, 116.3975, 31.2304, 121.4737);
        double bearing = GeoRegion.bearingDegrees(39.9087, 116.3975, 31.2304, 121.4737);
        System.out.printf("Beijing -> Shanghai: %.1f m, bearing=%.2f deg%n", dist, bearing);
        check("beijing -> shanghai distance ~1068km", dist > 1_060_000.0 && dist < 1_075_000.0);
        check("beijing -> shanghai bearing SE", bearing > 145.0 && bearing < 165.0);

        // 3. Geohash 编码、解码与 8 邻域验证
        String hash = GeoRegion.geohashEncode(39.908722, 116.397499, 7);
        check("geohash encode length 7", hash.length() == 7 && hash.startsWith("wx4g0"));
        double[] decoded = GeoRegion.geohashDecode(hash);
        check("geohash decode bounds", decoded.length == 6 && decoded[2] <= 39.908722 && 39.908722 <= decoded[4]);
        String[] neighbors = GeoRegion.geohashNeighbors(hash);
        System.out.println("geohash " + hash + " neighbors: " + Arrays.toString(neighbors));
        check("geohash 8 neighbors", neighbors.length == 8 && !neighbors[0].equals(hash));

        // 4. 多音字地名拼音与首字母简拼检索验证 ("cq" -> 重庆, "la" -> 六安, "xm" -> 厦门)
        check("重庆 pinyin", "chongqing".equals(GeoRegion.toPinyin("重庆")) && "CQ".equals(GeoRegion.toPinyinInitials("重庆")));
        check("六安 pinyin", "luan".equals(GeoRegion.toPinyin("六安")) && "LA".equals(GeoRegion.toPinyinInitials("六安")));
        check("厦门 pinyin", "xiamen".equals(GeoRegion.toPinyin("厦门")) && "XM".equals(GeoRegion.toPinyinInitials("厦门")));

        String cqJson = GeoRegion.searchCitiesJson("cq", 5);
        System.out.println("search 'cq': " + cqJson);
        check("search 'cq' hits 重庆市 first", cqJson.contains("\"name\":\"重庆市\"") && cqJson.indexOf("重庆市") < 60);

        String laJson = GeoRegion.searchCitiesJson("la", 5);
        System.out.println("search 'la': " + laJson);
        check("search 'la' hits 六安市 first", laJson.contains("\"name\":\"六安市\"") && laJson.indexOf("六安市") < 60);

        String xmJson = GeoRegion.searchCitiesJson("xm", 5);
        System.out.println("search 'xm': " + xmJson);
        check("search 'xm' hits 厦门市 first", xmJson.contains("\"name\":\"厦门市\"") && xmJson.indexOf("厦门市") < 60);

        String cdJson = GeoRegion.searchCitiesJson("cd", 5);
        check("search 'cd' hits 成都市 and 承德市", cdJson.contains("成都市") && cdJson.contains("承德市"));

        String codeJson = GeoRegion.searchCitiesJson("510100", 5);
        check("search '510100' hits 成都市", codeJson.contains("\"id\":510100") && codeJson.contains("成都市"));

        // 5. 全量 A-Z 城市分节与按 ID 解析三级路径
        String sectionsJson = GeoRegion.getCitySectionsJson();
        check("city sections non-empty and flattened",
                sectionsJson.contains("\"letter\":\"A\"")
                        && sectionsJson.contains("\"letter\":\"Z\"")
                        && !sectionsJson.contains("直辖县级行政区划")
                        && sectionsJson.contains("仙桃市"));

        String divJson = GeoRegion.resolveDivisionByIdJson(510107);
        System.out.println("resolve 510107: " + divJson);
        check("resolve 510107 -> 四川省成都市武侯区", divJson.contains("四川省成都市武侯区"));

        // 6. 户外轨迹 Google Encoded Polyline 编解码、Douglas-Peucker 抽稀与四级抗漂移滤波验证
        double[] trackCoords = new double[]{
                30.25000, 120.15000,
                30.25050, 120.15050,
                30.25100, 120.15100,
                30.25500, 120.15100,
                30.26000, 120.15800
        };
        String poly = GeoRegion.encodePolyline(trackCoords);
        check("polyline non-empty", !poly.isEmpty());
        double[] decodedPoly = GeoRegion.decodePolyline(poly);
        check("polyline decode length matches", decodedPoly.length == trackCoords.length);
        for (int i = 0; i < trackCoords.length; i++) {
            check("polyline coord precision < 1e-5", Math.abs(decodedPoly[i] - trackCoords[i]) <= 1e-5);
        }

        int[] keptIndices = GeoRegion.simplifyTrackIndices(trackCoords, new int[]{0, 0, 0, 0, 0}, 5.0);
        System.out.println("simplifyTrackIndices kept: " + Arrays.toString(keptIndices));
        // 前 3 个点共线 (30.2500,120.1500 -> 30.2505,120.1505 -> 30.2510,120.1510), 中间点 index=1 必被抽稀剔除
        check("dp simplify drops collinear point", keptIndices.length < 5 && keptIndices[0] == 0 && keptIndices[keptIndices.length - 1] == 4);

        double[] simplifiedCoords = GeoRegion.simplifyCoords(trackCoords, 5.0);
        check("simplifyCoords length matches keptIndices*2", simplifiedCoords.length == keptIndices.length * 2);

        String rawTrackJson = "["
                + "{\"latitude\":30.25000,\"longitude\":120.15000,\"altitude\":100.0,\"speedMps\":1.2,\"accuracyMeters\":5.0,\"timestampMillis\":1000,\"isStepDetected\":true,\"segmentIndex\":0},"
                + "{\"latitude\":30.25800,\"longitude\":120.15800,\"altitude\":105.0,\"speedMps\":1.2,\"accuracyMeters\":5.0,\"timestampMillis\":2000,\"isStepDetected\":true,\"segmentIndex\":0},"
                + "{\"latitude\":30.25004,\"longitude\":120.15004,\"altitude\":103.5,\"speedMps\":1.2,\"accuracyMeters\":5.0,\"timestampMillis\":5000,\"isStepDetected\":true,\"segmentIndex\":0}"
                + "]";
        String reportJson = GeoRegion.processTrackJson(rawTrackJson, 2.0);
        System.out.println("processTrackJson report: " + reportJson);
        check("processTrackJson rejects canyon spike",
                reportJson.contains("\"rejectedSpikeCount\":1") && reportJson.contains("\"acceptedCount\":2"));

        // 7. 户外 GPX / KML 路线解析、指标测算、投影与 GPX 1.1 导出闭环验证
        String sampleGpx = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"
                + "<gpx version=\"1.1\" creator=\"GeoRegionTest\">\n"
                + "  <wpt lat=\"39.992000\" lon=\"116.192000\"><name>鬼见愁山顶</name><ele>557</ele></wpt>\n"
                + "  <wpt lat=\"39.985000\" lon=\"116.185000\"><name>半山补给驿站</name><ele>320</ele></wpt>\n"
                + "  <trk><name>香山环线轨迹</name><trkseg>\n"
                + "    <trkpt lat=\"39.980000\" lon=\"116.180000\"><ele>100</ele></trkpt>\n"
                + "    <trkpt lat=\"39.981000\" lon=\"116.181000\"><ele>102</ele></trkpt>\n"
                + "    <trkpt lat=\"39.985000\" lon=\"116.185000\"><ele>320</ele></trkpt>\n"
                + "    <trkpt lat=\"39.992000\" lon=\"116.192000\"><ele>557</ele></trkpt>\n"
                + "    <trkpt lat=\"39.995000\" lon=\"116.195000\"><ele>410</ele></trkpt>\n"
                + "  </trkseg></trk>\n"
                + "</gpx>";
        String parsedGpxJson = GeoRegion.parseRouteJson(
                "xiangshan.gpx", sampleGpx.getBytes(StandardCharsets.UTF_8), null);
        System.out.println("parseRouteJson(GPX): " + parsedGpxJson);
        check("parseRouteJson GPX format & name",
                parsedGpxJson.contains("\"fileFormat\":\"GPX\"")
                        && parsedGpxJson.contains("\"trackName\":\"香山环线轨迹\""));
        check("parseRouteJson GPX elevation deadband",
                parsedGpxJson.contains("\"elevationGainM\":457")
                        && parsedGpxJson.contains("\"elevationLossM\":147")
                        && parsedGpxJson.contains("\"maxElevationM\":557"));

        String exportedGpxXml = GeoRegion.exportGpxFromJson(parsedGpxJson);
        check("exportGpxFromJson GPX 1.1 header & trkpt",
                exportedGpxXml.contains("xmlns=\"http://www.topografix.com/GPX/1/1\"")
                        && exportedGpxXml.contains("<wpt ")
                        && exportedGpxXml.contains("<trkpt "));

        String reparsedGpxJson = GeoRegion.parseRouteXmlJson("roundtrip.gpx", exportedGpxXml, "WGS84");
        check("export -> parse roundtrip keeps trackName",
                reparsedGpxJson.contains("\"trackName\":\"香山环线轨迹\""));

        String sampleKml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"
                + "<kml xmlns=\"http://www.opengis.net/kml/2.2\">\n"
                + "  <Document><name>西湖环线</name>\n"
                + "    <Placemark><name>断桥起点</name><Point><coordinates>120.150,30.258,15</coordinates></Point></Placemark>\n"
                + "    <Placemark><LineString><coordinates>120.150,30.258,15 120.160,30.268,45</coordinates></LineString></Placemark>\n"
                + "  </Document>\n"
                + "</kml>";
        String parsedKmlJson = GeoRegion.parseRouteXmlJson("xihu.kml", sampleKml, "WGS84");
        check("parseRouteXmlJson KML",
                parsedKmlJson.contains("\"fileFormat\":\"KML\"")
                        && parsedKmlJson.contains("\"elevationGainM\":30")
                        && parsedKmlJson.contains("\"checkpointType\":\"START\""));

        String metricsReqJson = "{"
                + "\"trackName\":\"RawCompute\","
                + "\"sourceCoordSystem\":\"WGS84\","
                + "\"points\":[{\"lat\":30.0,\"lng\":120.0,\"ele\":10.0},{\"lat\":30.0,\"lng\":120.02,\"ele\":60.0}]"
                + "}";
        String metricsResJson = GeoRegion.computeRouteMetricsJson(metricsReqJson);
        check("computeRouteMetricsJson gain 50",
                metricsResJson.contains("\"trackName\":\"RawCompute\"")
                        && metricsResJson.contains("\"elevationGainM\":50"));

        String projJson = GeoRegion.projectOntoRouteJson(
                30.0045,
                120.01,
                "[{\"lat\":30.0,\"lng\":120.0,\"distKm\":0.0},{\"lat\":30.0,\"lng\":120.02,\"distKm\":1.93}]");
        check("projectOntoRouteJson offRouteMeters",
                projJson.contains("\"offRouteMeters\":") && projJson.contains("\"distanceAlongKm\":"));

        // 8. 异常参数校验
        try {
            GeoRegion.convertCoord(95.0, 116.0, GeoRegion.COORD_WGS84, GeoRegion.COORD_GCJ02);
            check("reject invalid latitude", false);
        } catch (IllegalArgumentException expected) {
            check("reject invalid latitude", true);
        }

        try {
            GeoRegion.geohashEncode(30.0, 104.0, 0);
            check("reject invalid geohash precision", false);
        } catch (IllegalArgumentException expected) {
            check("reject invalid geohash precision", true);
        }

        System.out.println("ALL GEO-REGION JAVA SMOKE TESTS PASSED");
    }

    static void check(String name, boolean ok) {
        if (!ok) throw new AssertionError("FAILED: " + name);
        System.out.println("ok: " + name);
    }
}
