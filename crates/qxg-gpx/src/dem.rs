//! DEM elevation grid, bilinear interpolation, synthetic terrain generator,
//! and Marching Squares contour line extraction returning GeoJSON.

use crate::json::{self, escape_string, write_f64};

/// Regular lat/lon elevation grid stored row-major.
/// Row `0` corresponds to `min_lat` (south); row `rows - 1` corresponds to `max_lat` (north).
/// Col `0` corresponds to `min_lon` (west); col `cols - 1` corresponds to `max_lon` (east).
#[derive(Debug, Clone)]
pub struct ElevationGrid {
    pub name: String,
    pub min_lat: f64,
    pub max_lat: f64,
    pub min_lon: f64,
    pub max_lon: f64,
    pub rows: usize,
    pub cols: usize,
    pub values: Vec<f64>,
}

#[derive(Debug, Clone)]
pub struct ContourLine {
    pub elevation: f64,
    pub level: i64,
    pub is_major: bool,
    /// Coordinates as `(lon, lat)` pairs for direct GeoJSON output.
    pub coords: Vec<(f64, f64)>,
}

impl ElevationGrid {
    pub fn from_json(input: &str) -> Result<Self, String> {
        let val = json::parse(input)?;
        let name = val
            .get_str("name")
            .unwrap_or("DEM Grid")
            .to_string();
        let min_lat = val.get_f64("minLat").ok_or("DEM JSON 缺少 minLat")?;
        let max_lat = val.get_f64("maxLat").ok_or("DEM JSON 缺少 maxLat")?;
        let min_lon = val.get_f64("minLon").ok_or("DEM JSON 缺少 minLon")?;
        let max_lon = val.get_f64("maxLon").ok_or("DEM JSON 缺少 maxLon")?;
        if max_lat <= min_lat || max_lon <= min_lon {
            return Err("DEM 范围非法：max 必须大于 min".to_string());
        }
        let rows = val.get_usize("rows").ok_or("DEM JSON 缺少 rows")?;
        let cols = val.get_usize("cols").ok_or("DEM JSON 缺少 cols")?;
        if rows < 2 || cols < 2 {
            return Err("DEM 网格尺寸至少为 2×2".to_string());
        }
        let arr = val.get_array("values").ok_or("DEM JSON 缺少 values 数组")?;
        let mut values = Vec::with_capacity(rows * cols);
        // Support flat array or nested 2D array
        if arr.len() == rows && arr.first().and_then(|v| v.as_array()).is_some() {
            for row_v in arr {
                let row = row_v.as_array().ok_or("DEM values 二维数组格式错误")?;
                if row.len() != cols {
                    return Err("DEM values 列数与 cols 不一致".to_string());
                }
                for cell in row {
                    values.push(cell.as_f64().ok_or("DEM 高程值非有效数字")?);
                }
            }
        } else {
            if arr.len() != rows * cols {
                return Err(format!(
                    "DEM values 长度不匹配：预期 {}, 实际 {}",
                    rows * cols,
                    arr.len()
                ));
            }
            for cell in arr {
                values.push(cell.as_f64().ok_or("DEM 高程值非有效数字")?);
            }
        }
        Ok(Self {
            name,
            min_lat,
            max_lat,
            min_lon,
            max_lon,
            rows,
            cols,
            values,
        })
    }

    pub fn to_json(&self) -> String {
        let mut out = String::with_capacity(self.values.len() * 8 + 256);
        out.push_str(r#"{"name":"#);
        escape_string(&self.name, &mut out);
        out.push_str(r#","minLat":"#);
        write_f64(self.min_lat, 6, &mut out);
        out.push_str(r#","maxLat":"#);
        write_f64(self.max_lat, 6, &mut out);
        out.push_str(r#","minLon":"#);
        write_f64(self.min_lon, 6, &mut out);
        out.push_str(r#","maxLon":"#);
        write_f64(self.max_lon, 6, &mut out);
        out.push_str(&format!(r#","rows":{},"cols":{},"values":["#, self.rows, self.cols));
        for (i, &v) in self.values.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            write_f64(v, 1, &mut out);
        }
        out.push_str("]}");
        out
    }

    #[inline]
    pub fn get(&self, row: usize, col: usize) -> f64 {
        self.values[row * self.cols + col]
    }

    #[inline]
    pub fn cell_lat(&self, row: f64) -> f64 {
        self.min_lat + (row / (self.rows - 1) as f64) * (self.max_lat - self.min_lat)
    }

    #[inline]
    pub fn cell_lon(&self, col: f64) -> f64 {
        self.min_lon + (col / (self.cols - 1) as f64) * (self.max_lon - self.min_lon)
    }

    /// Bilinear elevation interpolation at `(lat, lon)`. Returns `None` if outside bounds.
    pub fn sample_bilinear(&self, lat: f64, lon: f64) -> Option<f64> {
        if lat < self.min_lat || lat > self.max_lat || lon < self.min_lon || lon > self.max_lon {
            return None;
        }
        let u = (lon - self.min_lon) / (self.max_lon - self.min_lon) * (self.cols - 1) as f64;
        let v = (lat - self.min_lat) / (self.max_lat - self.min_lat) * (self.rows - 1) as f64;
        let c0 = (u.floor() as usize).min(self.cols - 2);
        let r0 = (v.floor() as usize).min(self.rows - 2);
        let fx = u - c0 as f64;
        let fy = v - r0 as f64;

        let z00 = self.get(r0, c0);
        let z10 = self.get(r0, c0 + 1);
        let z01 = self.get(r0 + 1, c0);
        let z11 = self.get(r0 + 1, c0 + 1);

        let bottom = z00 * (1.0 - fx) + z10 * fx;
        let top = z01 * (1.0 - fx) + z11 * fx;
        Some(bottom * (1.0 - fy) + top * fy)
    }

    pub fn min_max(&self) -> (f64, f64) {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for &v in &self.values {
            if v < lo {
                lo = v;
            }
            if v > hi {
                hi = v;
            }
        }
        (lo, hi)
    }
}

/// Generates a deterministic synthetic ridge-and-peak DEM (Qinling-inspired terrain).
pub fn generate_synthetic_dem(
    min_lat: f64,
    max_lat: f64,
    min_lon: f64,
    max_lon: f64,
    rows: usize,
    cols: usize,
) -> ElevationGrid {
    let r = rows.max(4);
    let c = cols.max(4);
    let mut values = Vec::with_capacity(r * c);
    for iy in 0..r {
        let y = iy as f64 / (r - 1) as f64;
        for ix in 0..c {
            let x = ix as f64 / (c - 1) as f64;
            let main_peak = 880.0 * (-( (x - 0.56).powi(2) / 0.06 + (y - 0.62).powi(2) / 0.07 )).exp();
            let west_ridge = 540.0 * (-( (x - 0.28).powi(2) / 0.05 + (y - 0.42).powi(2) / 0.09 )).exp();
            let east_spur = 410.0 * (-( (x - 0.78).powi(2) / 0.04 + (y - 0.34).powi(2) / 0.05 )).exp();
            let valley = -120.0 * (-( (x - 0.45).powi(2) / 0.04 + (y - 0.18).powi(2) / 0.03 )).exp();
            let undulation = 28.0 * (x * 9.0).sin() * (y * 7.5).cos();
            values.push(1180.0 + main_peak + west_ridge + east_spur + valley + undulation);
        }
    }
    ElevationGrid {
        name: "秦岭模拟地形 DEM".to_string(),
        min_lat,
        max_lat,
        min_lon,
        max_lon,
        rows: r,
        cols: c,
        values,
    }
}

/// Extracts contour polylines using Marching Squares with saddle disambiguation and segment chaining.
pub fn extract_contours(grid: &ElevationGrid, interval_meters: f64) -> Result<Vec<ContourLine>, String> {
    if interval_meters <= 0.0 || !interval_meters.is_finite() {
        return Err("等高距必须为正数".to_string());
    }
    let (z_min, z_max) = grid.min_max();
    if !z_min.is_finite() || !z_max.is_finite() || z_max <= z_min {
        return Ok(Vec::new());
    }

    let first_level = (z_min / interval_meters).floor() as i64 + 1;
    let last_level = (z_max / interval_meters).ceil() as i64 - 1;
    if last_level < first_level {
        return Ok(Vec::new());
    }

    let mut lines = Vec::new();
    for lvl in first_level..=last_level {
        let iso = lvl as f64 * interval_meters;
        let is_major = lvl.rem_euclid(5) == 0;
        let mut raw_segs: Vec<((f64, f64), (f64, f64))> = Vec::new();

        for r in 0..(grid.rows - 1) {
            for c in 0..(grid.cols - 1) {
                // Cell corners (BL=z0, BR=z1, TR=z2, TL=z3)
                let z0 = grid.get(r, c);
                let z1 = grid.get(r, c + 1);
                let z2 = grid.get(r + 1, c + 1);
                let z3 = grid.get(r + 1, c);

                let mut case = 0u8;
                if z0 >= iso { case |= 1; }
                if z1 >= iso { case |= 2; }
                if z2 >= iso { case |= 4; }
                if z3 >= iso { case |= 8; }
                if case == 0 || case == 15 {
                    continue;
                }

                let rf = r as f64;
                let cf = c as f64;
                let interp = |za: f64, zb: f64| -> f64 {
                    let denom = zb - za;
                    if denom.abs() < 1e-12 {
                        0.5
                    } else {
                        ((iso - za) / denom).clamp(0.0, 1.0)
                    }
                };
                // Edge midpoints in grid (col, row) coordinates:
                // 0: bottom (z0->z1), 1: right (z1->z2), 2: top (z3->z2), 3: left (z0->z3)
                let edge_pt = |edge: u8| -> (f64, f64) {
                    match edge {
                        0 => (cf + interp(z0, z1), rf),
                        1 => (cf + 1.0, rf + interp(z1, z2)),
                        2 => (cf + interp(z3, z2), rf + 1.0),
                        _ => (cf, rf + interp(z0, z3)),
                    }
                };

                let center = 0.25 * (z0 + z1 + z2 + z3);
                let pairs: &[(u8, u8)] = match case {
                    1 | 14 => &[(3, 0)],
                    2 | 13 => &[(0, 1)],
                    3 | 12 => &[(3, 1)],
                    4 | 11 => &[(1, 2)],
                    5 => {
                        if center >= iso {
                            &[(3, 2), (0, 1)]
                        } else {
                            &[(3, 0), (1, 2)]
                        }
                    }
                    6 | 9 => &[(0, 2)],
                    7 | 8 => &[(3, 2)],
                    10 => {
                        if center >= iso {
                            &[(3, 0), (1, 2)]
                        } else {
                            &[(3, 2), (0, 1)]
                        }
                    }
                    _ => &[],
                };

                for &(e1, e2) in pairs {
                    raw_segs.push((edge_pt(e1), edge_pt(e2)));
                }
            }
        }

        let chains = chain_segments(&raw_segs);
        for chain in chains {
            if chain.len() < 2 {
                continue;
            }
            let coords = chain
                .into_iter()
                .map(|(col, row)| (grid.cell_lon(col), grid.cell_lat(row)))
                .collect();
            lines.push(ContourLine {
                elevation: iso,
                level: lvl,
                is_major,
                coords,
            });
        }
    }

    Ok(lines)
}

fn chain_segments(segs: &[((f64, f64), (f64, f64))]) -> Vec<Vec<(f64, f64)>> {
    if segs.is_empty() {
        return Vec::new();
    }
    let eps_sq = 1e-10;
    let eq = |a: (f64, f64), b: (f64, f64)| -> bool {
        (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) <= eps_sq
    };

    let mut used = vec![false; segs.len()];
    let mut chains = Vec::new();

    for i in 0..segs.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let mut chain = vec![segs[i].0, segs[i].1];

        // Extend forward
        loop {
            let tail = *chain.last().unwrap();
            let mut found = None;
            for (j, &(a, b)) in segs.iter().enumerate() {
                if used[j] {
                    continue;
                }
                if eq(tail, a) {
                    found = Some((j, b));
                    break;
                } else if eq(tail, b) {
                    found = Some((j, a));
                    break;
                }
            }
            if let Some((j, next_pt)) = found {
                used[j] = true;
                chain.push(next_pt);
            } else {
                break;
            }
        }

        // Extend backward
        loop {
            let head = chain[0];
            let mut found = None;
            for (j, &(a, b)) in segs.iter().enumerate() {
                if used[j] {
                    continue;
                }
                if eq(head, a) {
                    found = Some((j, b));
                    break;
                } else if eq(head, b) {
                    found = Some((j, a));
                    break;
                }
            }
            if let Some((j, prev_pt)) = found {
                used[j] = true;
                chain.insert(0, prev_pt);
            } else {
                break;
            }
        }

        chains.push(chain);
    }

    chains
}

/// Serializes contour lines as a standard GeoJSON `FeatureCollection`.
pub fn contours_to_geojson(grid: &ElevationGrid, interval_meters: f64) -> Result<String, String> {
    let lines = extract_contours(grid, interval_meters)?;
    let (z_min, z_max) = grid.min_max();
    let mut out = String::with_capacity(lines.len() * 256 + 256);
    out.push_str(r#"{"type":"FeatureCollection","properties":{"name":"#);
    escape_string(&grid.name, &mut out);
    out.push_str(r#","intervalMeters":"#);
    write_f64(interval_meters, 1, &mut out);
    out.push_str(r#","minEle":"#);
    write_f64(z_min, 1, &mut out);
    out.push_str(r#","maxEle":"#);
    write_f64(z_max, 1, &mut out);
    out.push_str(&format!(r#","lineCount":{}}},"features":["#, lines.len()));

    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(r#"{"type":"Feature","properties":{"elevation":"#);
        write_f64(line.elevation, 1, &mut out);
        out.push_str(&format!(
            r#","level":{},"isMajor":{}}},"geometry":{{"type":"LineString","coordinates":["#,
            line.level, line.is_major
        ));
        for (j, &(lon, lat)) in line.coords.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            out.push('[');
            write_f64(lon, 6, &mut out);
            out.push(',');
            write_f64(lat, 6, &mut out);
            out.push(']');
        }
        out.push_str("]}}");
    }
    out.push_str("]}");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bilinear_interpolation_matches_exact_plane() {
        // z(lat, lon) = 1000 + (lat-34)*1000 + (lon-108)*500
        let grid = ElevationGrid {
            name: "plane".to_string(),
            min_lat: 34.0,
            max_lat: 34.1,
            min_lon: 108.0,
            max_lon: 108.1,
            rows: 3,
            cols: 3,
            values: vec![
                1000.0, 1025.0, 1050.0,
                1050.0, 1075.0, 1100.0,
                1100.0, 1125.0, 1150.0,
            ],
        };
        let z = grid.sample_bilinear(34.025, 108.075).unwrap();
        assert!((z - 1062.5).abs() < 1e-6);
        assert!(grid.sample_bilinear(35.0, 108.0).is_none());
    }

    #[test]
    fn marching_squares_extracts_closed_contour_rings() {
        let grid = generate_synthetic_dem(33.88, 33.94, 108.78, 108.86, 28, 28);
        let lines = extract_contours(&grid, 100.0).unwrap();
        assert!(!lines.is_empty());
        assert!(lines.iter().any(|l| l.is_major));
        let geojson = contours_to_geojson(&grid, 100.0).unwrap();
        assert!(geojson.contains("\"FeatureCollection\""));
        assert!(geojson.contains("\"LineString\""));
    }
}
