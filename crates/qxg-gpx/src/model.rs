//! Core domain models for outdoor GPS tracks, elevation profiles, climbs, and waypoints.

use crate::json::{write_f64, JsonObj};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SportType {
    RoadCycling,
    Mtb,
    #[default]
    Hiking,
    TrailRunning,
}

impl SportType {
    pub fn as_str(&self) -> &'static str {
        match self {
            SportType::RoadCycling => "road_cycling",
            SportType::Mtb => "mtb",
            SportType::Hiking => "hiking",
            SportType::TrailRunning => "trail_running",
        }
    }

    pub fn from_str_loose(s: &str) -> Self {
        let low = s.trim().to_ascii_lowercase();
        if low.contains("road") || low == "cycling" || low == "bike" || low == "ride" || low.contains("骑行") {
            if low.contains("mtb") || low.contains("mountain") || low.contains("山地") {
                SportType::Mtb
            } else {
                SportType::RoadCycling
            }
        } else if low.contains("mtb") || low.contains("mountain_bike") || low.contains("山地") {
            SportType::Mtb
        } else if low.contains("trail") || low.contains("run") || low.contains("越野") {
            SportType::TrailRunning
        } else {
            SportType::Hiking
        }
    }

    pub fn default_max_speed_mps(&self) -> f64 {
        match self {
            SportType::RoadCycling => 28.0, // ~100 km/h downhill ceiling
            SportType::Mtb => 22.0,
            SportType::TrailRunning => 9.5,
            SportType::Hiking => 6.5,
        }
    }

    pub fn moving_speed_threshold_mps(&self) -> f64 {
        match self {
            SportType::RoadCycling | SportType::Mtb => 1.0,
            SportType::TrailRunning => 0.6,
            SportType::Hiking => 0.35,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrackSourceFormat {
    #[default]
    Gpx,
    Kml,
    GeoJson,
}

impl TrackSourceFormat {
    pub fn as_str(&self) -> &'static str {
        match self {
            TrackSourceFormat::Gpx => "gpx",
            TrackSourceFormat::Kml => "kml",
            TrackSourceFormat::GeoJson => "geojson",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "gpx" => Some(TrackSourceFormat::Gpx),
            "kml" => Some(TrackSourceFormat::Kml),
            "geojson" | "json" => Some(TrackSourceFormat::GeoJson),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WaypointKind {
    Meetup,
    Supply,
    Water,
    Summit,
    #[default]
    Viewpoint,
    Caution,
    Camp,
}

impl WaypointKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            WaypointKind::Meetup => "meetup",
            WaypointKind::Supply => "supply",
            WaypointKind::Water => "water",
            WaypointKind::Summit => "summit",
            WaypointKind::Viewpoint => "viewpoint",
            WaypointKind::Caution => "caution",
            WaypointKind::Camp => "camp",
        }
    }

    pub fn from_sym(sym: &str) -> Option<Self> {
        match sym.trim().to_ascii_lowercase().as_str() {
            "meetup" => Some(WaypointKind::Meetup),
            "supply" => Some(WaypointKind::Supply),
            "water" => Some(WaypointKind::Water),
            "summit" => Some(WaypointKind::Summit),
            "viewpoint" => Some(WaypointKind::Viewpoint),
            "caution" => Some(WaypointKind::Caution),
            "camp" => Some(WaypointKind::Camp),
            _ => None,
        }
    }

    pub fn infer(name: &str, desc: &str) -> Self {
        let text = format!("{name} {desc}").to_lowercase();
        let has = |keys: &[&str]| keys.iter().any(|k| text.contains(k));
        if has(&["集合", "起点", "出发", "牌楼", "停车场", "meetup", "start", "gather"]) {
            WaypointKind::Meetup
        } else if has(&["顶", "垭口", "峰", "分水岭", "金顶", "summit", "peak", "pass", "col"]) {
            WaypointKind::Summit
        } else if has(&["补给", "小卖部", "超市", "农家", "驿站", "商店", "food", "supply", "shop"]) {
            WaypointKind::Supply
        } else if has(&["水源", "饮水", "补水", "泉", "溪", "井", "water", "spring", "stream"]) {
            WaypointKind::Water
        } else if has(&["营", "客栈", "山庄", "camp", "hut", "lodge", "shelter"]) {
            WaypointKind::Camp
        } else if has(&["危", "险", "注意", "滑", "绝望", "落石", "陡", "caution", "danger", "warning"]) {
            WaypointKind::Caution
        } else {
            WaypointKind::Viewpoint
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClimbCategory {
    HC,
    Cat1,
    Cat2,
    Cat3,
    Cat4,
}

impl ClimbCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            ClimbCategory::HC => "HC",
            ClimbCategory::Cat1 => "Cat 1",
            ClimbCategory::Cat2 => "Cat 2",
            ClimbCategory::Cat3 => "Cat 3",
            ClimbCategory::Cat4 => "Cat 4",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct RawTrackPoint {
    pub lat: f64,
    pub lon: f64,
    pub ele: Option<f64>,
    pub time: Option<i64>, // epoch ms
    pub hr: Option<f64>,
    pub cad: Option<f64>,
    pub power: Option<f64>,
}

impl RawTrackPoint {
    pub fn is_valid(&self) -> bool {
        self.lat.is_finite()
            && self.lon.is_finite()
            && (-90.0..=90.0).contains(&self.lat)
            && (-180.0..=180.0).contains(&self.lon)
            && !(self.lat == 0.0 && self.lon == 0.0)
    }

    pub fn to_json(&self) -> String {
        let mut o = JsonObj::with_capacity(96);
        o.f64("lat", self.lat, 6).f64("lon", self.lon, 6);
        o.opt_f64("ele", self.ele, 2);
        o.opt_i64("time", self.time);
        o.opt_f64("hr", self.hr, 0);
        o.opt_f64("cad", self.cad, 0);
        o.opt_f64("power", self.power, 0);
        o.finish()
    }
}

#[derive(Debug, Clone, Default)]
pub struct RawWaypoint {
    pub lat: f64,
    pub lon: f64,
    pub ele: Option<f64>,
    pub name: String,
    pub desc: Option<String>,
    pub kind: Option<WaypointKind>,
}

#[derive(Debug, Clone, Default)]
pub struct RawTrack {
    pub name: String,
    pub desc: Option<String>,
    pub sport: SportType,
    pub source_format: TrackSourceFormat,
    pub points: Vec<RawTrackPoint>,
    pub waypoints: Vec<RawWaypoint>,
}

impl RawTrack {
    pub fn to_json(&self) -> String {
        let mut pts = String::from("[");
        for (i, p) in self.points.iter().enumerate() {
            if i > 0 {
                pts.push(',');
            }
            pts.push_str(&p.to_json());
        }
        pts.push(']');

        let mut wps = String::from("[");
        for (i, w) in self.waypoints.iter().enumerate() {
            if i > 0 {
                wps.push(',');
            }
            let mut wo = JsonObj::new();
            wo.f64("lat", w.lat, 6)
                .f64("lon", w.lon, 6)
                .opt_f64("ele", w.ele, 1)
                .str("name", &w.name)
                .opt_str("desc", w.desc.as_deref())
                .str("kind", w.kind.unwrap_or_else(|| WaypointKind::infer(&w.name, w.desc.as_deref().unwrap_or(""))).as_str());
            wps.push_str(&wo.finish());
        }
        wps.push(']');

        let mut o = JsonObj::new();
        o.str("name", &self.name)
            .opt_str("desc", self.desc.as_deref())
            .str("sport", self.sport.as_str())
            .str("sourceFormat", self.source_format.as_str())
            .raw("points", &pts)
            .raw("waypoints", &wps);
        o.finish()
    }
}

#[derive(Debug, Clone)]
pub struct AnalyzedPoint {
    pub index: usize,
    pub lat: f64,
    pub lon: f64,
    pub ele: f64,
    pub raw_ele: f64,
    pub dist_meters: f64,
    pub seg_dist_meters: f64,
    pub grade: f64,
    pub speed_kmh: Option<f64>,
    pub elapsed_sec: Option<f64>,
    pub time: Option<i64>,
    pub hr: Option<f64>,
    pub cad: Option<f64>,
    pub power: Option<f64>,
}

impl AnalyzedPoint {
    pub fn to_json(&self) -> String {
        let mut o = JsonObj::with_capacity(140);
        o.usize("index", self.index)
            .f64("lat", self.lat, 6)
            .f64("lon", self.lon, 6)
            .f64("ele", self.ele, 1)
            .f64("rawEle", self.raw_ele, 1)
            .f64("distMeters", self.dist_meters, 1)
            .f64("segDistMeters", self.seg_dist_meters, 2)
            .f64("grade", self.grade, 1)
            .opt_f64("speedKmh", self.speed_kmh, 2)
            .opt_f64("elapsedSec", self.elapsed_sec, 1)
            .opt_i64("time", self.time)
            .opt_f64("hr", self.hr, 0)
            .opt_f64("cad", self.cad, 0)
            .opt_f64("power", self.power, 0);
        o.finish()
    }
}

#[derive(Debug, Clone)]
pub struct ClimbSegment {
    pub id: String,
    pub name: String,
    pub category: ClimbCategory,
    pub start_index: usize,
    pub end_index: usize,
    pub start_dist_meters: f64,
    pub end_dist_meters: f64,
    pub length_meters: f64,
    pub gain_meters: f64,
    pub avg_grade: f64,
    pub max_grade: f64,
    pub start_ele: f64,
    pub end_ele: f64,
    pub score: f64,
    pub fiets_score: f64,
}

impl ClimbSegment {
    pub fn to_json(&self) -> String {
        let mut o = JsonObj::new();
        o.str("id", &self.id)
            .str("name", &self.name)
            .str("category", self.category.as_str())
            .usize("startIndex", self.start_index)
            .usize("endIndex", self.end_index)
            .f64("startDistMeters", self.start_dist_meters, 1)
            .f64("endDistMeters", self.end_dist_meters, 1)
            .f64("lengthMeters", self.length_meters, 1)
            .f64("gainMeters", self.gain_meters, 1)
            .f64("avgGrade", self.avg_grade, 2)
            .f64("maxGrade", self.max_grade, 1)
            .f64("startEle", self.start_ele, 1)
            .f64("endEle", self.end_ele, 1)
            .f64("score", self.score, 0)
            .f64("fietsScore", self.fiets_score, 2);
        o.finish()
    }
}

#[derive(Debug, Clone)]
pub struct GradeSegment {
    pub bucket_id: &'static str,
    pub label: &'static str,
    pub start_index: usize,
    pub end_index: usize,
    pub start_dist_meters: f64,
    pub end_dist_meters: f64,
    pub length_meters: f64,
    pub ele_delta_meters: f64,
    pub avg_grade: f64,
}

impl GradeSegment {
    pub fn to_json(&self) -> String {
        let mut o = JsonObj::new();
        o.str("bucketId", self.bucket_id)
            .str("label", self.label)
            .usize("startIndex", self.start_index)
            .usize("endIndex", self.end_index)
            .f64("startDistMeters", self.start_dist_meters, 1)
            .f64("endDistMeters", self.end_dist_meters, 1)
            .f64("lengthMeters", self.length_meters, 1)
            .f64("eleDeltaMeters", self.ele_delta_meters, 1)
            .f64("avgGrade", self.avg_grade, 2);
        o.finish()
    }
}

#[derive(Debug, Clone)]
pub struct GradeBucketStat {
    pub id: &'static str,
    pub label: &'static str,
    pub range_label: &'static str,
    pub dist_meters: f64,
    pub ratio_pct: f64,
    pub color: &'static str,
}

impl GradeBucketStat {
    pub fn to_json(&self) -> String {
        let mut o = JsonObj::new();
        o.str("id", self.id)
            .str("label", self.label)
            .str("rangeLabel", self.range_label)
            .f64("distMeters", self.dist_meters, 1)
            .f64("ratioPct", self.ratio_pct, 1)
            .str("color", self.color);
        o.finish()
    }
}

#[derive(Debug, Clone)]
pub struct Waypoint {
    pub id: String,
    pub name: String,
    pub note: String,
    pub kind: WaypointKind,
    pub lat: f64,
    pub lon: f64,
    pub ele: f64,
    pub dist_meters: f64,
    pub point_index: usize,
}

impl Waypoint {
    pub fn to_json(&self) -> String {
        let mut o = JsonObj::new();
        o.str("id", &self.id)
            .str("name", &self.name)
            .str("note", &self.note)
            .str("kind", self.kind.as_str())
            .f64("lat", self.lat, 6)
            .f64("lon", self.lon, 6)
            .f64("ele", self.ele, 1)
            .f64("distMeters", self.dist_meters, 1)
            .usize("pointIndex", self.point_index);
        o.finish()
    }
}

#[derive(Debug, Clone, Default)]
pub struct RouteBounds {
    pub min_lat: f64,
    pub max_lat: f64,
    pub min_lon: f64,
    pub max_lon: f64,
}

impl RouteBounds {
    pub fn to_json(&self) -> String {
        let mut o = JsonObj::new();
        o.f64("minLat", self.min_lat, 6)
            .f64("maxLat", self.max_lat, 6)
            .f64("minLon", self.min_lon, 6)
            .f64("maxLon", self.max_lon, 6);
        o.finish()
    }
}

#[derive(Debug, Clone)]
pub struct RouteStats {
    pub total_distance_meters: f64,
    pub total_gain_meters: f64,
    pub total_loss_meters: f64,
    pub min_ele: f64,
    pub max_ele: f64,
    pub avg_grade_positive: f64,
    pub max_grade: f64,
    pub min_grade: f64,
    pub elapsed_sec: f64,
    pub moving_sec: f64,
    pub avg_speed_kmh: f64,
    pub avg_pace_min_per_km: f64,
    pub avg_hr: Option<f64>,
    pub max_hr: Option<f64>,
    pub difficulty_stars: u8,
    pub difficulty_label: &'static str,
    pub has_elevation: bool,
    pub has_timestamps: bool,
    pub has_heart_rate: bool,
    pub estimated_time: bool,
}

impl RouteStats {
    pub fn to_json(&self) -> String {
        let mut o = JsonObj::new();
        o.f64("totalDistanceMeters", self.total_distance_meters, 1)
            .f64("totalGainMeters", self.total_gain_meters, 1)
            .f64("totalLossMeters", self.total_loss_meters, 1)
            .f64("minEle", self.min_ele, 1)
            .f64("maxEle", self.max_ele, 1)
            .f64("avgGradePositive", self.avg_grade_positive, 2)
            .f64("maxGrade", self.max_grade, 1)
            .f64("minGrade", self.min_grade, 1)
            .f64("elapsedSec", self.elapsed_sec, 0)
            .f64("movingSec", self.moving_sec, 0)
            .f64("avgSpeedKmh", self.avg_speed_kmh, 2)
            .f64("avgPaceMinPerKm", self.avg_pace_min_per_km, 2)
            .opt_f64("avgHr", self.avg_hr, 1)
            .opt_f64("maxHr", self.max_hr, 0)
            .u64("difficultyStars", self.difficulty_stars as u64)
            .str("difficultyLabel", self.difficulty_label)
            .bool("hasElevation", self.has_elevation)
            .bool("hasTimestamps", self.has_timestamps)
            .bool("hasHeartRate", self.has_heart_rate)
            .bool("estimatedTime", self.estimated_time);
        o.finish()
    }
}

#[derive(Debug, Clone)]
pub struct RouteMeta {
    pub title: String,
    pub subtitle: String,
    pub sport: SportType,
    pub date_text: String,
    pub author: String,
    pub tags: Vec<String>,
}

impl RouteMeta {
    pub fn to_json(&self) -> String {
        let mut tags_json = String::from("[");
        for (i, t) in self.tags.iter().enumerate() {
            if i > 0 {
                tags_json.push(',');
            }
            crate::json::escape_string(t, &mut tags_json);
        }
        tags_json.push(']');

        let mut o = JsonObj::new();
        o.str("title", &self.title)
            .str("subtitle", &self.subtitle)
            .str("sport", self.sport.as_str())
            .str("dateText", &self.date_text)
            .str("author", &self.author)
            .raw("tags", &tags_json);
        o.finish()
    }
}

#[derive(Debug, Clone)]
pub struct ElevationProfileSample {
    pub dist_meters: f64,
    pub ele: f64,
    pub raw_ele: f64,
    pub grade: f64,
}

impl ElevationProfileSample {
    pub fn to_json(&self) -> String {
        let mut s = String::with_capacity(64);
        s.push('{');
        s.push_str("\"distMeters\":");
        write_f64(self.dist_meters, 1, &mut s);
        s.push_str(",\"ele\":");
        write_f64(self.ele, 1, &mut s);
        s.push_str(",\"rawEle\":");
        write_f64(self.raw_ele, 1, &mut s);
        s.push_str(",\"grade\":");
        write_f64(self.grade, 1, &mut s);
        s.push('}');
        s
    }
}

#[derive(Debug, Clone)]
pub struct FilterDiagnostics {
    pub raw_point_count: usize,
    pub removed_invalid: usize,
    pub removed_spikes: usize,
    pub kalman_applied: bool,
    pub smooth_method: &'static str,
    pub simplified_from: Option<usize>,
    pub output_point_count: usize,
}

impl FilterDiagnostics {
    pub fn to_json(&self) -> String {
        let mut o = JsonObj::new();
        o.usize("rawPointCount", self.raw_point_count)
            .usize("removedInvalid", self.removed_invalid)
            .usize("removedSpikes", self.removed_spikes)
            .bool("kalmanApplied", self.kalman_applied)
            .str("smoothMethod", self.smooth_method);
        if let Some(from) = self.simplified_from {
            o.usize("simplifiedFrom", from);
        }
        o.usize("outputPointCount", self.output_point_count);
        o.finish()
    }
}

#[derive(Debug, Clone)]
pub struct AnalyzedRoute {
    pub id: String,
    pub source_format: TrackSourceFormat,
    pub meta: RouteMeta,
    pub points: Vec<AnalyzedPoint>,
    pub waypoints: Vec<Waypoint>,
    pub climbs: Vec<ClimbSegment>,
    pub grade_segments: Vec<GradeSegment>,
    pub grade_distribution: Vec<GradeBucketStat>,
    pub elevation_profile: Vec<ElevationProfileSample>,
    pub stats: RouteStats,
    pub bounds: RouteBounds,
    pub diagnostics: FilterDiagnostics,
}

impl AnalyzedRoute {
    pub fn to_json(&self) -> String {
        let join = |items: Vec<String>| -> String {
            let mut s = String::from("[");
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                s.push_str(item);
            }
            s.push(']');
            s
        };

        let pts_json = join(self.points.iter().map(|p| p.to_json()).collect());
        let wps_json = join(self.waypoints.iter().map(|w| w.to_json()).collect());
        let climbs_json = join(self.climbs.iter().map(|c| c.to_json()).collect());
        let gsegs_json = join(self.grade_segments.iter().map(|g| g.to_json()).collect());
        let gdist_json = join(self.grade_distribution.iter().map(|g| g.to_json()).collect());
        let profile_json = join(self.elevation_profile.iter().map(|e| e.to_json()).collect());

        let mut o = JsonObj::with_capacity(self.points.len() * 160 + 2048);
        o.str("id", &self.id)
            .str("sourceFormat", self.source_format.as_str())
            .raw("meta", &self.meta.to_json())
            .raw("points", &pts_json)
            .raw("waypoints", &wps_json)
            .raw("climbs", &climbs_json)
            .raw("gradeSegments", &gsegs_json)
            .raw("gradeDistribution", &gdist_json)
            .raw("elevationProfile", &profile_json)
            .raw("stats", &self.stats.to_json())
            .raw("bounds", &self.bounds.to_json())
            .raw("diagnostics", &self.diagnostics.to_json());
        o.finish()
    }
}
