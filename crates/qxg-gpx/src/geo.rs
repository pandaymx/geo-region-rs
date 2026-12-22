//! Geodesy, local tangent-plane projection, bounds, and polyline distance helpers.

use crate::model::{RawTrackPoint, RouteBounds};

pub const EARTH_RADIUS_M: f64 = 6_371_000.0;

#[inline]
pub fn haversine_meters(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let to_rad = std::f64::consts::PI / 180.0;
    let d_lat = (lat2 - lat1) * to_rad;
    let d_lon = (lon2 - lon1) * to_rad;
    let s1 = (d_lat * 0.5).sin();
    let s2 = (d_lon * 0.5).sin();
    let a = (s1 * s1 + (lat1 * to_rad).cos() * (lat2 * to_rad).cos() * s2 * s2).clamp(0.0, 1.0);
    2.0 * EARTH_RADIUS_M * a.sqrt().atan2((1.0 - a).max(0.0).sqrt())
}

/// Fast local equirectangular tangent-plane projection around `(origin_lat, origin_lon)`.
#[derive(Debug, Clone, Copy)]
pub struct LocalProjection {
    pub origin_lat: f64,
    pub origin_lon: f64,
    cos_lat: f64,
    m_per_deg_lat: f64,
    m_per_deg_lon: f64,
}

impl LocalProjection {
    pub fn new(origin_lat: f64, origin_lon: f64) -> Self {
        let to_rad = std::f64::consts::PI / 180.0;
        let cos_lat = (origin_lat * to_rad).cos().max(1e-6);
        let m_per_deg_lat = EARTH_RADIUS_M * to_rad;
        let m_per_deg_lon = m_per_deg_lat * cos_lat;
        Self {
            origin_lat,
            origin_lon,
            cos_lat,
            m_per_deg_lat,
            m_per_deg_lon,
        }
    }

    #[inline]
    pub fn to_xy(&self, lat: f64, lon: f64) -> (f64, f64) {
        let _ = self.cos_lat;
        (
            (lon - self.origin_lon) * self.m_per_deg_lon,
            (lat - self.origin_lat) * self.m_per_deg_lat,
        )
    }

    #[inline]
    pub fn to_latlon(&self, x: f64, y: f64) -> (f64, f64) {
        (
            self.origin_lat + y / self.m_per_deg_lat,
            self.origin_lon + x / self.m_per_deg_lon,
        )
    }
}

pub fn compute_bounds(points: &[RawTrackPoint]) -> RouteBounds {
    if points.is_empty() {
        return RouteBounds::default();
    }
    let mut min_lat = f64::INFINITY;
    let mut max_lat = f64::NEG_INFINITY;
    let mut min_lon = f64::INFINITY;
    let mut max_lon = f64::NEG_INFINITY;
    for p in points {
        if p.lat < min_lat {
            min_lat = p.lat;
        }
        if p.lat > max_lat {
            max_lat = p.lat;
        }
        if p.lon < min_lon {
            min_lon = p.lon;
        }
        if p.lon > max_lon {
            max_lon = p.lon;
        }
    }
    RouteBounds {
        min_lat,
        max_lat,
        min_lon,
        max_lon,
    }
}

/// Projects point `(px, py)` onto segment `(ax, ay) -> (bx, by)` in planar meters.
/// Returns `(proj_x, proj_y, t, distance)`.
#[inline]
pub fn project_point_to_segment(
    px: f64,
    py: f64,
    ax: f64,
    ay: f64,
    bx: f64,
    by: f64,
) -> (f64, f64, f64, f64) {
    let dx = bx - ax;
    let dy = by - ay;
    let len_sq = dx * dx + dy * dy;
    let t = if len_sq <= 1e-12 {
        0.0
    } else {
        (((px - ax) * dx + (py - ay) * dy) / len_sq).clamp(0.0, 1.0)
    };
    let proj_x = ax + t * dx;
    let proj_y = ay + t * dy;
    let dist = ((px - proj_x).powi(2) + (py - proj_y).powi(2)).sqrt();
    (proj_x, proj_y, t, dist)
}

/// Finds index and distance (meters) of nearest track point to `(lat, lon)`.
pub fn nearest_point_index(points: &[RawTrackPoint], lat: f64, lon: f64) -> Option<(usize, f64)> {
    if points.is_empty() {
        return None;
    }
    let mut best_idx = 0;
    let mut best_dist = f64::INFINITY;
    for (i, p) in points.iter().enumerate() {
        let d = haversine_meters(lat, lon, p.lat, p.lon);
        if d < best_dist {
            best_dist = d;
            best_idx = i;
        }
    }
    Some((best_idx, best_dist))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn haversine_known_distance_and_projection_roundtrip() {
        // ~1 degree latitude is ~111.19 km
        let d = haversine_meters(34.0, 108.9, 35.0, 108.9);
        assert!((d - 111_195.0).abs() < 200.0);

        let proj = LocalProjection::new(34.0, 108.9);
        let (x, y) = proj.to_xy(34.01, 108.92);
        let (lat, lon) = proj.to_latlon(x, y);
        assert!((lat - 34.01).abs() < 1e-9);
        assert!((lon - 108.92).abs() < 1e-9);
    }
}
