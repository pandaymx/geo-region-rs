//! Parsers and serializers for GPX 1.1, KML 2.2, and GeoJSON.

use crate::json::{self, escape_string, write_f64, JsonValue};
use crate::model::{RawTrack, RawTrackPoint, RawWaypoint, SportType, TrackSourceFormat, WaypointKind};
use crate::time::{format_iso8601_utc, parse_iso8601_ms};
use crate::xml::{self, escape_xml, XmlNode};

/// Detects format from raw content.
pub fn detect_format(input: &str) -> TrackSourceFormat {
    let trimmed = input.trim_start_matches('\u{feff}').trim_start();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        return TrackSourceFormat::GeoJson;
    }
    let head: String = trimmed.chars().take(512).collect();
    let low = head.to_ascii_lowercase();
    if low.contains("<kml") {
        TrackSourceFormat::Kml
    } else {
        TrackSourceFormat::Gpx
    }
}

pub fn parse_track(input: &str, format: Option<TrackSourceFormat>) -> Result<RawTrack, String> {
    if input.trim().is_empty() {
        return Err("输入轨迹内容为空".to_string());
    }
    let fmt = format.unwrap_or_else(|| detect_format(input));
    match fmt {
        TrackSourceFormat::Gpx => parse_gpx(input),
        TrackSourceFormat::Kml => parse_kml(input),
        TrackSourceFormat::GeoJson => parse_geojson(input),
    }
}

pub fn serialize_track(track: &RawTrack, format: TrackSourceFormat) -> String {
    match format {
        TrackSourceFormat::Gpx => serialize_gpx(track),
        TrackSourceFormat::Kml => serialize_kml(track),
        TrackSourceFormat::GeoJson => serialize_geojson(track),
    }
}

// ---------------------------------------------------------------------------
// GPX
// ---------------------------------------------------------------------------

pub fn parse_gpx(input: &str) -> Result<RawTrack, String> {
    let root = xml::parse(input)?;
    if root.local_name() != "gpx" {
        return Err(format!(
            "GPX 解析错误：根元素应为 <gpx>，实际为 <{}>",
            root.tag
        ));
    }

    let meta_name = root
        .child("metadata")
        .and_then(|m| m.child_text("name"))
        .filter(|s| !s.is_empty());
    let trk = root.child("trk");
    let trk_name = trk
        .and_then(|t| t.child_text("name"))
        .filter(|s| !s.is_empty());
    let trk_desc = trk
        .and_then(|t| t.child_text("desc"))
        .filter(|s| !s.is_empty())
        .or_else(|| {
            root.child("metadata")
                .and_then(|m| m.child_text("desc"))
                .filter(|s| !s.is_empty())
        });
    let trk_type = trk.and_then(|t| t.child_text("type")).unwrap_or("");

    let mut pt_nodes = Vec::new();
    root.collect_descendants("trkpt", &mut pt_nodes);
    if pt_nodes.is_empty() {
        root.collect_descendants("rtept", &mut pt_nodes);
    }

    let mut points = Vec::with_capacity(pt_nodes.len());
    for node in pt_nodes {
        let (Some(lat_s), Some(lon_s)) = (node.attr("lat"), node.attr("lon")) else {
            continue;
        };
        let (Ok(lat), Ok(lon)) = (lat_s.trim().parse::<f64>(), lon_s.trim().parse::<f64>()) else {
            continue;
        };
        if !lat.is_finite() || !lon.is_finite() || !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
            continue;
        }
        let ele = node
            .child_text("ele")
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite());
        let time = node.child_text("time").and_then(parse_iso8601_ms);

        let mut hr = None;
        let mut cad = None;
        let mut power = None;
        if let Some(ext) = node.child("extensions") {
            hr = find_ext_number(ext, "hr");
            cad = find_ext_number(ext, "cad").or_else(|| find_ext_number(ext, "cadence"));
            power = find_ext_number(ext, "power").or_else(|| find_ext_number(ext, "watts"));
        }

        points.push(RawTrackPoint {
            lat,
            lon,
            ele,
            time,
            hr,
            cad,
            power,
        });
    }

    let mut wpt_nodes = Vec::new();
    root.collect_descendants("wpt", &mut wpt_nodes);
    let mut waypoints = Vec::with_capacity(wpt_nodes.len());
    for node in wpt_nodes {
        let (Some(lat_s), Some(lon_s)) = (node.attr("lat"), node.attr("lon")) else {
            continue;
        };
        let (Ok(lat), Ok(lon)) = (lat_s.trim().parse::<f64>(), lon_s.trim().parse::<f64>()) else {
            continue;
        };
        if !lat.is_finite() || !lon.is_finite() {
            continue;
        }
        let name = node
            .child_text("name")
            .filter(|s| !s.is_empty())
            .unwrap_or("路点")
            .to_string();
        let desc = node
            .child_text("desc")
            .or_else(|| node.child_text("cmt"))
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let sym = node.child_text("sym").unwrap_or("");
        let kind = WaypointKind::from_sym(sym)
            .unwrap_or_else(|| WaypointKind::infer(name.as_str(), desc.as_deref().unwrap_or("")));
        let ele = node
            .child_text("ele")
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite());
        waypoints.push(RawWaypoint {
            lat,
            lon,
            ele,
            name,
            desc,
            kind: Some(kind),
        });
    }

    if points.is_empty() {
        return Err("GPX 中未找到有效的轨迹点（trkpt / rtept）".to_string());
    }

    Ok(RawTrack {
        name: trk_name
            .or(meta_name)
            .unwrap_or("未命名 GPX 轨迹")
            .to_string(),
        desc: trk_desc.map(ToString::to_string),
        sport: SportType::from_str_loose(trk_type),
        source_format: TrackSourceFormat::Gpx,
        points,
        waypoints,
    })
}

fn find_ext_number(node: &XmlNode, local: &str) -> Option<f64> {
    node.find_descendant(local)
        .and_then(|n| n.text.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
}

pub fn serialize_gpx(track: &RawTrack) -> String {
    let mut out = String::with_capacity(track.points.len() * 96 + 512);
    out.push_str(r#"<?xml version="1.0" encoding="UTF-8"?>"#);
    out.push('\n');
    out.push_str(
        r#"<gpx version="1.1" creator="qxg-gpx" xmlns="http://www.topografix.com/GPX/1/1" xmlns:gpxtpx="http://www.garmin.com/xmlschemas/TrackPointExtension/v1">"#,
    );
    out.push('\n');
    out.push_str("  <metadata>\n");
    out.push_str(&format!("    <name>{}</name>\n", escape_xml(&track.name)));
    if let Some(desc) = &track.desc {
        out.push_str(&format!("    <desc>{}</desc>\n", escape_xml(desc)));
    }
    out.push_str("  </metadata>\n");

    for w in &track.waypoints {
        out.push_str(&format!(
            "  <wpt lat=\"{:.6}\" lon=\"{:.6}\">\n",
            w.lat, w.lon
        ));
        if let Some(ele) = w.ele {
            out.push_str(&format!("    <ele>{ele:.1}</ele>\n"));
        }
        out.push_str(&format!("    <name>{}</name>\n", escape_xml(&w.name)));
        if let Some(desc) = &w.desc {
            out.push_str(&format!("    <desc>{}</desc>\n", escape_xml(desc)));
        }
        if let Some(kind) = w.kind {
            out.push_str(&format!("    <sym>{}</sym>\n", kind.as_str()));
        }
        out.push_str("  </wpt>\n");
    }

    out.push_str("  <trk>\n");
    out.push_str(&format!("    <name>{}</name>\n", escape_xml(&track.name)));
    out.push_str(&format!("    <type>{}</type>\n", track.sport.as_str()));
    out.push_str("    <trkseg>\n");
    for p in &track.points {
        out.push_str(&format!(
            "      <trkpt lat=\"{:.6}\" lon=\"{:.6}\">\n",
            p.lat, p.lon
        ));
        if let Some(ele) = p.ele {
            out.push_str(&format!("        <ele>{ele:.1}</ele>\n"));
        }
        if let Some(t) = p.time {
            out.push_str(&format!("        <time>{}</time>\n", format_iso8601_utc(t)));
        }
        if p.hr.is_some() || p.cad.is_some() || p.power.is_some() {
            out.push_str("        <extensions>\n");
            if p.hr.is_some() || p.cad.is_some() {
                out.push_str("          <gpxtpx:TrackPointExtension>\n");
                if let Some(hr) = p.hr {
                    out.push_str(&format!("            <gpxtpx:hr>{hr:.0}</gpxtpx:hr>\n"));
                }
                if let Some(cad) = p.cad {
                    out.push_str(&format!("            <gpxtpx:cad>{cad:.0}</gpxtpx:cad>\n"));
                }
                out.push_str("          </gpxtpx:TrackPointExtension>\n");
            }
            if let Some(power) = p.power {
                out.push_str(&format!("          <power>{power:.0}</power>\n"));
            }
            out.push_str("        </extensions>\n");
        }
        out.push_str("      </trkpt>\n");
    }
    out.push_str("    </trkseg>\n");
    out.push_str("  </trk>\n");
    out.push_str("</gpx>\n");
    out
}

// ---------------------------------------------------------------------------
// KML
// ---------------------------------------------------------------------------

pub fn parse_kml(input: &str) -> Result<RawTrack, String> {
    let root = xml::parse(input)?;
    if root.local_name() != "kml" {
        return Err(format!(
            "KML 解析错误：根元素应为 <kml>，实际为 <{}>",
            root.tag
        ));
    }

    let doc_name = root
        .child("Document")
        .and_then(|d| d.child_text("name"))
        .filter(|s| !s.is_empty());
    let doc_desc = root
        .child("Document")
        .and_then(|d| d.child_text("description"))
        .filter(|s| !s.is_empty());

    let mut line_nodes = Vec::new();
    root.collect_descendants("LineString", &mut line_nodes);
    let mut points = Vec::new();
    for line in line_nodes {
        if let Some(coords) = line.child_text("coordinates") {
            parse_kml_coords(coords, &mut points);
        }
    }

    let mut placemarks = Vec::new();
    root.collect_descendants("Placemark", &mut placemarks);
    let mut waypoints = Vec::new();
    for pm in placemarks {
        if let Some(pt) = pm.find_descendant("Point") {
            if let Some(coords) = pt.child_text("coordinates") {
                let mut temp = Vec::new();
                parse_kml_coords(coords, &mut temp);
                if let Some(first) = temp.first() {
                    let name = pm
                        .child_text("name")
                        .filter(|s| !s.is_empty())
                        .unwrap_or("路点")
                        .to_string();
                    let desc = pm
                        .child_text("description")
                        .filter(|s| !s.is_empty())
                        .map(ToString::to_string);
                    let kind = WaypointKind::infer(&name, desc.as_deref().unwrap_or(""));
                    waypoints.push(RawWaypoint {
                        lat: first.lat,
                        lon: first.lon,
                        ele: first.ele,
                        name,
                        desc,
                        kind: Some(kind),
                    });
                }
            }
        }
    }

    if points.is_empty() {
        return Err("KML 中未找到有效的 LineString 坐标".to_string());
    }

    Ok(RawTrack {
        name: doc_name.unwrap_or("未命名 KML 轨迹").to_string(),
        desc: doc_desc.map(ToString::to_string),
        sport: SportType::Hiking,
        source_format: TrackSourceFormat::Kml,
        points,
        waypoints,
    })
}

fn parse_kml_coords(text: &str, out: &mut Vec<RawTrackPoint>) {
    for token in text.split_whitespace() {
        let mut parts = token.split(',');
        let (Some(lon_s), Some(lat_s)) = (parts.next(), parts.next()) else {
            continue;
        };
        let (Ok(lon), Ok(lat)) = (lon_s.trim().parse::<f64>(), lat_s.trim().parse::<f64>()) else {
            continue;
        };
        if !lat.is_finite() || !lon.is_finite() || !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
            continue;
        }
        let ele = parts
            .next()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite());
        out.push(RawTrackPoint {
            lat,
            lon,
            ele,
            ..Default::default()
        });
    }
}

pub fn serialize_kml(track: &RawTrack) -> String {
    let mut out = String::with_capacity(track.points.len() * 40 + 512);
    out.push_str(r#"<?xml version="1.0" encoding="UTF-8"?>"#);
    out.push('\n');
    out.push_str(r#"<kml xmlns="http://www.opengis.net/kml/2.2">"#);
    out.push('\n');
    out.push_str("  <Document>\n");
    out.push_str(&format!("    <name>{}</name>\n", escape_xml(&track.name)));
    if let Some(desc) = &track.desc {
        out.push_str(&format!(
            "    <description>{}</description>\n",
            escape_xml(desc)
        ));
    }

    out.push_str("    <Placemark>\n");
    out.push_str(&format!("      <name>{}</name>\n", escape_xml(&track.name)));
    out.push_str("      <LineString>\n");
    out.push_str("        <tessellate>1</tessellate>\n");
    out.push_str("        <coordinates>\n");
    for p in &track.points {
        match p.ele {
            Some(ele) => out.push_str(&format!("          {:.6},{:.6},{ele:.1}\n", p.lon, p.lat)),
            None => out.push_str(&format!("          {:.6},{:.6},0\n", p.lon, p.lat)),
        }
    }
    out.push_str("        </coordinates>\n");
    out.push_str("      </LineString>\n");
    out.push_str("    </Placemark>\n");

    for w in &track.waypoints {
        out.push_str("    <Placemark>\n");
        out.push_str(&format!("      <name>{}</name>\n", escape_xml(&w.name)));
        if let Some(desc) = &w.desc {
            out.push_str(&format!(
                "      <description>{}</description>\n",
                escape_xml(desc)
            ));
        }
        out.push_str("      <Point>\n");
        out.push_str(&format!(
            "        <coordinates>{:.6},{:.6},{:.1}</coordinates>\n",
            w.lon,
            w.lat,
            w.ele.unwrap_or(0.0)
        ));
        out.push_str("      </Point>\n");
        out.push_str("    </Placemark>\n");
    }

    out.push_str("  </Document>\n");
    out.push_str("</kml>\n");
    out
}

// ---------------------------------------------------------------------------
// GeoJSON
// ---------------------------------------------------------------------------

pub fn parse_geojson(input: &str) -> Result<RawTrack, String> {
    let val = json::parse(input)?;
    let mut track = RawTrack {
        name: "未命名 GeoJSON 轨迹".to_string(),
        source_format: TrackSourceFormat::GeoJson,
        ..Default::default()
    };
    let mut named = false;
    extract_geojson_value(&val, &mut track, &mut named)?;
    if track.points.is_empty() {
        return Err("GeoJSON 中未找到有效的 LineString / MultiLineString 坐标".to_string());
    }
    Ok(track)
}

fn extract_geojson_value(
    val: &JsonValue,
    track: &mut RawTrack,
    named: &mut bool,
) -> Result<(), String> {
    let kind = val.get_str("type").unwrap_or("");
    match kind {
        "FeatureCollection" => {
            if let Some(name) = val.get_str("name").filter(|s| !s.is_empty()) {
                track.name = name.to_string();
                *named = true;
            }
            if let Some(features) = val.get_array("features") {
                for f in features {
                    extract_geojson_value(f, track, named)?;
                }
            }
        }
        "Feature" => {
            let props = val.get("properties");
            let feat_name = props
                .and_then(|p| p.get_str("name"))
                .filter(|s| !s.is_empty());
            let feat_desc = props
                .and_then(|p| p.get_str("desc").or_else(|| p.get_str("description")))
                .filter(|s| !s.is_empty());
            let feat_sport = props.and_then(|p| p.get_str("sport"));
            let times = props.and_then(|p| {
                p.get_array("coordTimes")
                    .or_else(|| p.get_array("times"))
            });

            if let Some(geom) = val.get("geometry") {
                let gtype = geom.get_str("type").unwrap_or("");
                match gtype {
                    "LineString" => {
                        if !*named {
                            if let Some(n) = feat_name {
                                track.name = n.to_string();
                                *named = true;
                            }
                        }
                        if track.desc.is_none() {
                            track.desc = feat_desc.map(ToString::to_string);
                        }
                        if let Some(s) = feat_sport {
                            track.sport = SportType::from_str_loose(s);
                        }
                        if let Some(coords) = geom.get_array("coordinates") {
                            push_geojson_coords(coords, times, &mut track.points);
                        }
                    }
                    "MultiLineString" => {
                        if !*named {
                            if let Some(n) = feat_name {
                                track.name = n.to_string();
                                *named = true;
                            }
                        }
                        if let Some(lines) = geom.get_array("coordinates") {
                            for line in lines {
                                if let Some(coords) = line.as_array() {
                                    push_geojson_coords(coords, None, &mut track.points);
                                }
                            }
                        }
                    }
                    "Point" => {
                        if let Some(coords) = geom.get_array("coordinates") {
                            if let Some(pt) = parse_geojson_coord(coords, None) {
                                let name = feat_name.unwrap_or("路点").to_string();
                                let desc = feat_desc.map(ToString::to_string);
                                let kind = props
                                    .and_then(|p| p.get_str("kind"))
                                    .map(|k| WaypointKind::infer(k, ""))
                                    .unwrap_or_else(|| {
                                        WaypointKind::infer(&name, desc.as_deref().unwrap_or(""))
                                    });
                                track.waypoints.push(RawWaypoint {
                                    lat: pt.lat,
                                    lon: pt.lon,
                                    ele: pt.ele,
                                    name,
                                    desc,
                                    kind: Some(kind),
                                });
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        "LineString" => {
            if let Some(coords) = val.get_array("coordinates") {
                push_geojson_coords(coords, None, &mut track.points);
            }
        }
        "MultiLineString" => {
            if let Some(lines) = val.get_array("coordinates") {
                for line in lines {
                    if let Some(coords) = line.as_array() {
                        push_geojson_coords(coords, None, &mut track.points);
                    }
                }
            }
        }
        other => {
            return Err(format!("不支持的 GeoJSON 类型：'{other}'"));
        }
    }
    Ok(())
}

fn push_geojson_coords(
    coords: &[JsonValue],
    times: Option<&[JsonValue]>,
    out: &mut Vec<RawTrackPoint>,
) {
    for (i, c) in coords.iter().enumerate() {
        let Some(arr) = c.as_array() else { continue };
        let time_ms = times.and_then(|ts| ts.get(i)).and_then(|v| match v {
            JsonValue::String(s) => parse_iso8601_ms(s),
            JsonValue::Number(n) if n.is_finite() => Some(*n as i64),
            _ => None,
        });
        if let Some(pt) = parse_geojson_coord(arr, time_ms) {
            out.push(pt);
        }
    }
}

fn parse_geojson_coord(arr: &[JsonValue], time: Option<i64>) -> Option<RawTrackPoint> {
    if arr.len() < 2 {
        return None;
    }
    let lon = arr[0].as_f64()?;
    let lat = arr[1].as_f64()?;
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return None;
    }
    let ele = arr.get(2).and_then(|v| v.as_f64());
    Some(RawTrackPoint {
        lat,
        lon,
        ele,
        time,
        ..Default::default()
    })
}

pub fn serialize_geojson(track: &RawTrack) -> String {
    let mut out = String::with_capacity(track.points.len() * 48 + 512);
    out.push_str(r#"{"type":"FeatureCollection","features":[{"type":"Feature","properties":{"name":"#);
    escape_string(&track.name, &mut out);
    out.push_str(r#","sport":"#);
    escape_string(track.sport.as_str(), &mut out);
    if let Some(desc) = &track.desc {
        out.push_str(r#","desc":"#);
        escape_string(desc, &mut out);
    }
    let has_times = track.points.iter().any(|p| p.time.is_some());
    if has_times {
        out.push_str(r#","coordTimes":["#);
        for (i, p) in track.points.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            if let Some(t) = p.time {
                escape_string(&format_iso8601_utc(t), &mut out);
            } else {
                out.push_str("null");
            }
        }
        out.push(']');
    }
    out.push_str(r#"},"geometry":{"type":"LineString","coordinates":["#);
    for (i, p) in track.points.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('[');
        write_f64(p.lon, 6, &mut out);
        out.push(',');
        write_f64(p.lat, 6, &mut out);
        if let Some(ele) = p.ele {
            out.push(',');
            write_f64(ele, 1, &mut out);
        }
        out.push(']');
    }
    out.push_str("]}}");

    for w in &track.waypoints {
        out.push_str(r#",{"type":"Feature","properties":{"name":"#);
        escape_string(&w.name, &mut out);
        if let Some(desc) = &w.desc {
            out.push_str(r#","desc":"#);
            escape_string(desc, &mut out);
        }
        if let Some(kind) = w.kind {
            out.push_str(r#","kind":"#);
            escape_string(kind.as_str(), &mut out);
        }
        out.push_str(r#"},"geometry":{"type":"Point","coordinates":["#);
        write_f64(w.lon, 6, &mut out);
        out.push(',');
        write_f64(w.lat, 6, &mut out);
        if let Some(ele) = w.ele {
            out.push(',');
            write_f64(ele, 1, &mut out);
        }
        out.push_str("]}}");
    }

    out.push_str("]}");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_gpx_kml_geojson() {
        let track = RawTrack {
            name: "测试岭脊线".to_string(),
            desc: Some("秦岭穿越".to_string()),
            sport: SportType::Hiking,
            source_format: TrackSourceFormat::Gpx,
            points: vec![
                RawTrackPoint {
                    lat: 33.9001,
                    lon: 108.8001,
                    ele: Some(1120.5),
                    time: parse_iso8601_ms("2026-10-18T00:00:00Z"),
                    hr: Some(128.0),
                    cad: Some(54.0),
                    power: None,
                },
                RawTrackPoint {
                    lat: 33.9012,
                    lon: 108.8015,
                    ele: Some(1145.0),
                    time: parse_iso8601_ms("2026-10-18T00:02:00Z"),
                    hr: Some(146.0),
                    cad: Some(56.0),
                    power: None,
                },
            ],
            waypoints: vec![RawWaypoint {
                lat: 33.9012,
                lon: 108.8015,
                ele: Some(1145.0),
                name: "北梁垭口".to_string(),
                desc: Some("风口注意保暖".to_string()),
                kind: Some(WaypointKind::Summit),
            }],
        };

        let gpx = serialize_gpx(&track);
        let p_gpx = parse_track(&gpx, None).unwrap();
        assert_eq!(p_gpx.source_format, TrackSourceFormat::Gpx);
        assert_eq!(p_gpx.points.len(), 2);
        assert_eq!(p_gpx.points[0].hr, Some(128.0));
        assert_eq!(p_gpx.waypoints.len(), 1);

        let kml = serialize_kml(&track);
        let p_kml = parse_track(&kml, None).unwrap();
        assert_eq!(p_kml.source_format, TrackSourceFormat::Kml);
        assert_eq!(p_kml.points.len(), 2);
        assert_eq!(p_kml.waypoints[0].kind, Some(WaypointKind::Summit));

        let gj = serialize_geojson(&track);
        let p_gj = parse_track(&gj, None).unwrap();
        assert_eq!(p_gj.source_format, TrackSourceFormat::GeoJson);
        assert_eq!(p_gj.points.len(), 2);
        assert!(p_gj.points[0].time.is_some());
        assert_eq!(p_gj.waypoints.len(), 1);
    }

    #[test]
    fn parses_multilinestring_and_skips_bad_coords() {
        let gj = r#"{"type":"MultiLineString","coordinates":[[[108.8,33.9,1000],[999,33.9,1000],[108.81,33.91,1020]],[[108.82,33.92,1040]]]}"#;
        let t = parse_geojson(gj).unwrap();
        assert_eq!(t.points.len(), 3);
    }
}
