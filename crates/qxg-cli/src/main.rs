//! `qxg` — 地理坐标转换、球面测距、Geohash 与中国行政区划检索命令行工具。

use clap::{Parser, Subcommand};
use qxg_core::CoordinateSystem;

#[derive(Parser)]
#[command(
    name = "qxg",
    version,
    about = "跨端地理坐标转换 (WGS84/GCJ02/BD09)、Geohash 与行政区划检索引擎 CLI"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// 坐标系互转 (支持 wgs84 / gcj02 / bd09)
    Convert {
        /// 纬度 (-90 ~ 90)
        #[arg(allow_hyphen_values = true)]
        lat: f64,
        /// 经度 (-180 ~ 180)
        #[arg(allow_hyphen_values = true)]
        lng: f64,
        /// 源坐标系 (wgs84, gcj02, bd09)
        #[arg(short, long, default_value = "wgs84")]
        from: String,
        /// 目标坐标系 (wgs84, gcj02, bd09)
        #[arg(short, long, default_value = "gcj02")]
        to: String,
    },
    /// 计算两点间的 Haversine 球面距离 (米/千米) 与初始方位角
    Dist {
        /// 起点纬度
        #[arg(allow_hyphen_values = true)]
        lat1: f64,
        /// 起点经度
        #[arg(allow_hyphen_values = true)]
        lng1: f64,
        /// 终点纬度
        #[arg(allow_hyphen_values = true)]
        lat2: f64,
        /// 终点经度
        #[arg(allow_hyphen_values = true)]
        lng2: f64,
    },
    /// Geohash 编码、解码与 8 邻域网格计算
    Geohash {
        /// 待解码的 Geohash 字符串 (若指定则执行解码+邻域计算；否则按 lat/lng 编码)
        #[arg(short, long)]
        decode: Option<String>,
        /// 纬度 (编码模式必填)
        #[arg(allow_hyphen_values = true)]
        lat: Option<f64>,
        /// 经度 (编码模式必填)
        #[arg(allow_hyphen_values = true)]
        lng: Option<f64>,
        /// Geohash 编码精度 (1..=12)
        #[arg(short, long, default_value_t = 7)]
        precision: usize,
    },
    /// 按关键词搜索城市/区县 (支持中文、全拼、首字母简拼如 cq/la/xm/cd、行政代码)
    Search {
        /// 搜索关键词
        query: String,
        /// 最大返回条数
        #[arg(short, long, default_value_t = 20)]
        limit: usize,
        /// 输出原始 JSON
        #[arg(long)]
        json: bool,
    },
    /// 查看全量 A-Z 城市分节列表 (或按首字母过滤)
    Sections {
        /// 仅查看指定首字母分节 (如 C, X, L)
        #[arg(short, long)]
        letter: Option<String>,
        /// 输出原始 JSON
        #[arg(long)]
        json: bool,
    },
    /// 根据行政区划 ID 查询完整省市区三级路径
    Resolve {
        /// 6 位行政区划代码 (如 510107)
        id: u32,
    },
    /// Google Encoded Polyline 轨迹编码与解码
    Polyline {
        /// 待解码的 Encoded Polyline 字符串 (若不指定则将 --coords 编码为 Polyline)
        #[arg(short, long)]
        decode: Option<String>,
        /// 待编码的平铺经纬度序列 (逗号分隔, 如 "30.25,120.15,30.26,120.16")
        #[arg(short, long)]
        coords: Option<String>,
    },
    /// 户外 GPX / KML 轨迹解析、指标测算与 GPX 1.1 导出
    Route {
        #[command(subcommand)]
        action: RouteCommands,
    },
    /// 高级户外轨迹分析：二维卡尔曼去漂移、爬坡分级 (HC/Cat 1-4)、轨迹吸附、抽稀、格式互转与 DEM 等高线提取
    Gpx {
        #[command(subcommand)]
        action: GpxCommands,
    },
}

#[derive(Subcommand)]
enum RouteCommands {
    /// 解析 GPX/KML 路线文件并输出 JSON 结果 (含抽稀点集、高程剖面与路标)
    Parse {
        /// GPX 或 KML 文件路径
        file: std::path::PathBuf,
        /// 源坐标系 (auto / wgs84 / gcj02 / bd09，默认 auto)
        #[arg(short = 's', long, default_value = "auto")]
        coord_sys: String,
        /// 美化缩进输出 JSON
        #[arg(long)]
        pretty: bool,
    },
    /// 统计 GPX/KML 路线的里程、累计爬升/下降、海拔极值、边界框与路标摘要
    Stats {
        /// GPX 或 KML 文件路径
        file: std::path::PathBuf,
        /// 源坐标系 (auto / wgs84 / gcj02 / bd09，默认 auto)
        #[arg(short = 's', long, default_value = "auto")]
        coord_sys: String,
        /// 输出 JSON 格式摘要
        #[arg(long)]
        json: bool,
    },
    /// 将 ParsedRouteTrack / GpxExportRequest JSON 导出为标准 WGS-84 GPX 1.1 XML 文件
    Export {
        /// 输入 JSON 文件路径
        input_json: std::path::PathBuf,
        /// 输出 GPX 文件路径 (缺省打印到标准输出)
        #[arg(short, long)]
        output: Option<std::path::PathBuf>,
    },
}

#[derive(Subcommand)]
enum GpxCommands {
    /// 分析户外轨迹（支持速度/跳点剔除、二维卡尔曼滤波、高程平滑、爬坡评级与坡度分段）
    Analyze {
        /// 输入轨迹文件 (GPX / KML / GeoJSON)
        file: std::path::PathBuf,
        /// 指定输入格式 (gpx | kml | geojson)
        #[arg(long)]
        format: Option<String>,
        /// 运动类型 (hiking | trail_running | mtb | road_cycling)
        #[arg(long)]
        sport: Option<String>,
        /// 启用二维卡尔曼滤波去漂移
        #[arg(long)]
        kalman: bool,
        /// 关闭速度/跳点离群剔除
        #[arg(long)]
        no_spike_reject: bool,
        /// 高程平滑方法 (sg | ma | none，默认 sg: Savitzky-Golay)
        #[arg(long, default_value = "sg")]
        smooth: String,
        /// 累计爬升滞回死区阈值 (米，默认 3.0)
        #[arg(long, default_value_t = 3.0)]
        hysteresis: f64,
        /// 分析前执行道格拉斯-普克抽稀容差 (米)
        #[arg(long)]
        simplify: Option<f64>,
        /// 输出结构化 JSON
        #[arg(long)]
        json: bool,
        /// 将结果写入指定文件
        #[arg(short, long)]
        out: Option<std::path::PathBuf>,
    },
    /// 清洗轨迹噪点，执行二维卡尔曼滤波并可选吸附到参考轨迹
    Clean {
        /// 输入轨迹文件 (GPX / KML / GeoJSON)
        file: std::path::PathBuf,
        /// 卡尔曼过程噪声 (默认 0.35)
        #[arg(long, default_value_t = 0.35)]
        process_noise: f64,
        /// 卡尔曼观测噪声 (默认 25.0)
        #[arg(long, default_value_t = 25.0)]
        measurement_noise: f64,
        /// 离群剔除最大速度 (m/s)
        #[arg(long)]
        max_speed: Option<f64>,
        /// 贴合参考轨迹文件路径 (GPX / KML / GeoJSON)
        #[arg(long)]
        snap: Option<std::path::PathBuf>,
        /// 最大吸附距离 (米，默认 50.0)
        #[arg(long, default_value_t = 50.0)]
        max_snap: f64,
        /// 指定输出格式 (gpx | kml | geojson)
        #[arg(long)]
        format: Option<String>,
        /// 输出结构化 JSON
        #[arg(long)]
        json: bool,
        /// 将结果写入指定文件
        #[arg(short, long)]
        out: Option<std::path::PathBuf>,
    },
    /// 道格拉斯-普克垂距抽稀（可选保留全局与显著局部高程极值）
    Simplify {
        /// 输入轨迹文件 (GPX / KML / GeoJSON)
        file: std::path::PathBuf,
        /// 垂距抽稀容差 (米，默认 8.0)
        #[arg(long, default_value_t = 8.0)]
        tolerance: f64,
        /// 不强制保留高程极值点
        #[arg(long)]
        no_extrema: bool,
        /// 指定输出格式 (gpx | kml | geojson)
        #[arg(long)]
        format: Option<String>,
        /// 输出结构化 JSON
        #[arg(long)]
        json: bool,
        /// 将结果写入指定文件
        #[arg(short, long)]
        out: Option<std::path::PathBuf>,
    },
    /// 从 DEM 高程网格或合成地形提取 Marching Squares 等高线 (GeoJSON)
    Contours {
        /// DEM JSON 文件路径
        #[arg(long)]
        grid: Option<std::path::PathBuf>,
        /// 使用内置合成秦岭地形 DEM 网格
        #[arg(long)]
        synthetic: bool,
        /// 等高距 (米，默认 100.0)
        #[arg(long, default_value_t = 100.0)]
        interval: f64,
        /// 将结果写入指定文件
        #[arg(short, long)]
        out: Option<std::path::PathBuf>,
    },
    /// 轨迹格式互转 (GPX / KML / GeoJSON)
    Convert {
        /// 输入轨迹文件 (GPX / KML / GeoJSON)
        file: std::path::PathBuf,
        /// 目标格式 (gpx | kml | geojson)
        #[arg(long)]
        to: String,
        /// 输出结构化 JSON 包装
        #[arg(long)]
        json: bool,
        /// 将结果写入指定文件
        #[arg(short, long)]
        out: Option<std::path::PathBuf>,
    },
}

fn main() {
    let cli = Cli::parse();
    if let Err(e) = run(cli) {
        eprintln!("错误: {e}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    match cli.command {
        Commands::Convert { lat, lng, from, to } => {
            let src = CoordinateSystem::from_name(&from)?;
            let dst = CoordinateSystem::from_name(&to)?;
            let out = qxg_core::convert_coord(lat, lng, src, dst)?;
            let in_cn = qxg_core::is_in_china(lat, lng);
            println!(
                "{{\"src\":\"{}\",\"dst\":\"{}\",\"inChina\":{},\"input\":{{\"lat\":{:.8},\"lng\":{:.8}}},\"output\":{{\"lat\":{:.8},\"lng\":{:.8}}}}}",
                src.as_str(),
                dst.as_str(),
                in_cn,
                lat,
                lng,
                out.lat,
                out.lng
            );
        }
        Commands::Dist {
            lat1,
            lng1,
            lat2,
            lng2,
        } => {
            let meters = qxg_core::haversine_distance_meters(lat1, lng1, lat2, lng2)?;
            let bearing = qxg_core::bearing_degrees(lat1, lng1, lat2, lng2)?;
            println!(
                "{{\"distanceMeters\":{:.3},\"distanceKm\":{:.6},\"bearingDegrees\":{:.4}}}",
                meters,
                meters / 1000.0,
                bearing
            );
        }
        Commands::Geohash {
            decode,
            lat,
            lng,
            precision,
        } => {
            if let Some(hash) = decode {
                let bounds = qxg_core::geohash_decode(&hash)?;
                let neighbors = qxg_core::geohash_neighbors(&hash)?;
                let out = serde_json::json!({
                    "geohash": hash,
                    "bounds": bounds,
                    "neighbors": neighbors,
                });
                println!("{}", serde_json::to_string_pretty(&out)?);
            } else {
                let (Some(lat), Some(lng)) = (lat, lng) else {
                    return Err("编码模式需提供 <LAT> <LNG>，或使用 --decode <HASH> 解码".into());
                };
                let hash = qxg_core::geohash_encode(lat, lng, precision)?;
                let bounds = qxg_core::geohash_decode(&hash)?;
                let neighbors = qxg_core::geohash_neighbors(&hash)?;
                let out = serde_json::json!({
                    "geohash": hash,
                    "precision": precision,
                    "bounds": bounds,
                    "neighbors": neighbors,
                });
                println!("{}", serde_json::to_string_pretty(&out)?);
            }
        }
        Commands::Search { query, limit, json } => {
            let items = qxg_core::search_cities(&query, limit);
            if json {
                println!("{}", serde_json::to_string_pretty(&items)?);
            } else {
                for item in &items {
                    println!(
                        "[{}] {} ({} / {}) - 所属: {} / {} [{}]",
                        item.id,
                        item.name,
                        item.pinyin,
                        item.initials,
                        item.province_name,
                        item.city_name,
                        item.level
                    );
                }
                println!("共匹配 {} 条记录。", items.len());
            }
        }
        Commands::Sections { letter, json } => {
            let sections = qxg_core::city_sections();
            if let Some(l) = letter {
                let target = l.trim().to_ascii_uppercase();
                let filtered: Vec<_> = sections.iter().filter(|s| s.letter == target).collect();
                if json {
                    println!("{}", serde_json::to_string_pretty(&filtered)?);
                } else {
                    for sec in filtered {
                        println!("=== {} ({} 个城市) ===", sec.letter, sec.cities.len());
                        for c in &sec.cities {
                            println!(
                                "  {} {} ({} / {}) - {}",
                                c.id, c.name, c.pinyin, c.initials, c.province_name
                            );
                        }
                    }
                }
            } else if json {
                println!("{}", qxg_core::city_sections_json());
            } else {
                let total: usize = sections.iter().map(|s| s.cities.len()).sum();
                for sec in sections {
                    let preview: Vec<_> = sec.cities.iter().take(5).map(|c| c.name.as_str()).collect();
                    println!(
                        "[{}] {:>2} 个城市: {}{}",
                        sec.letter,
                        sec.cities.len(),
                        preview.join(", "),
                        if sec.cities.len() > 5 { ", ..." } else { "" }
                    );
                }
                println!("共 {} 个字母分节, {} 个可选城市。", sections.len(), total);
            }
        }
        Commands::Resolve { id } => {
            let path = qxg_core::resolve_division_by_id_json(id)?;
            println!("{path}");
        }
        Commands::Polyline { decode, coords } => {
            if let Some(enc) = decode {
                let pts = qxg_core::decode_polyline(&enc)?;
                println!("{}", serde_json::to_string_pretty(&pts)?);
            } else if let Some(csv) = coords {
                let mut flat = Vec::new();
                for part in csv.split(',') {
                    let trimmed = part.trim();
                    if !trimmed.is_empty() {
                        flat.push(trimmed.parse::<f64>()?);
                    }
                }
                let encoded = qxg_core::encode_polyline_flat(&flat)?;
                println!("{encoded}");
            } else {
                return Err("请指定 --coords <LAT1,LNG1,...> 编码或 --decode <POLYLINE> 解码".into());
            }
        }
        Commands::Route { action } => match action {
            RouteCommands::Parse {
                file,
                coord_sys,
                pretty,
            } => {
                let bytes = std::fs::read(&file)?;
                let name = file
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("route.gpx");
                let parsed = qxg_core::parse_route(name, &bytes, Some(&coord_sys))?;
                if pretty {
                    println!("{}", serde_json::to_string_pretty(&parsed)?);
                } else {
                    println!("{}", serde_json::to_string(&parsed)?);
                }
            }
            RouteCommands::Stats {
                file,
                coord_sys,
                json,
            } => {
                let bytes = std::fs::read(&file)?;
                let name = file
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("route.gpx");
                let parsed = qxg_core::parse_route(name, &bytes, Some(&coord_sys))?;
                if json {
                    let summary = serde_json::json!({
                        "fileFormat": parsed.file_format,
                        "trackName": parsed.track_name,
                        "sourceCoordSystem": parsed.source_coord_system,
                        "distanceKm": parsed.distance_km,
                        "elevationGainM": parsed.elevation_gain_m,
                        "elevationLossM": parsed.elevation_loss_m,
                        "minElevationM": parsed.min_elevation_m,
                        "maxElevationM": parsed.max_elevation_m,
                        "bbox": parsed.bbox(),
                        "rawPointCount": parsed.raw_point_count,
                        "sampledPointCount": parsed.sampled_points.len(),
                        "elevationProfileCount": parsed.elevation_profile.len(),
                        "waypointCount": parsed.waypoints.len(),
                        "waypoints": parsed.waypoints,
                    });
                    println!("{}", serde_json::to_string_pretty(&summary)?);
                } else {
                    println!(
                        "路线名称: {} [{} / 源坐标系: {}]",
                        parsed.track_name, parsed.file_format, parsed.source_coord_system
                    );
                    println!(
                        "总里程: {:.2} km | 累计爬升: +{} m | 累计下降: -{} m",
                        parsed.distance_km, parsed.elevation_gain_m, parsed.elevation_loss_m
                    );
                    println!(
                        "海拔极值: min={} m, max={} m",
                        parsed
                            .min_elevation_m
                            .map_or("-".to_string(), |v| v.to_string()),
                        parsed
                            .max_elevation_m
                            .map_or("-".to_string(), |v| v.to_string())
                    );
                    println!(
                        "边界框 (GCJ02): [{:.6}, {:.6}] ~ [{:.6}, {:.6}]",
                        parsed.min_lat, parsed.min_lng, parsed.max_lat, parsed.max_lng
                    );
                    println!(
                        "点数统计: 原始 {} 点 -> 抽稀 {} 点 | 高程剖面 {} 点 | 路标 {} 个",
                        parsed.raw_point_count,
                        parsed.sampled_points.len(),
                        parsed.elevation_profile.len(),
                        parsed.waypoints.len()
                    );
                    for (idx, wp) in parsed.waypoints.iter().enumerate() {
                        println!(
                            "  #{:<2} [{}] {} ({:.6}, {:.6}, 距起点 {:.2} km)",
                            idx + 1,
                            wp.checkpoint_type,
                            wp.name,
                            wp.latitude,
                            wp.longitude,
                            wp.distance_from_start_km
                        );
                    }
                }
            }
            RouteCommands::Export { input_json, output } => {
                let raw_json = std::fs::read_to_string(&input_json)?;
                let gpx_xml = qxg_core::export_gpx_from_json(&raw_json)?;
                if let Some(out_path) = output {
                    std::fs::write(&out_path, gpx_xml.as_bytes())?;
                    eprintln!("已导出标准 GPX 1.1 文件: {}", out_path.display());
                } else {
                    print!("{gpx_xml}");
                }
            }
        },
        Commands::Gpx { action } => handle_gpx(action)?,
    }
    Ok(())
}

fn gpx_format_from_path(path: &std::path::Path) -> Option<qxg_gpx::model::TrackSourceFormat> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "gpx" => Some(qxg_gpx::model::TrackSourceFormat::Gpx),
        "kml" => Some(qxg_gpx::model::TrackSourceFormat::Kml),
        "geojson" | "json" => Some(qxg_gpx::model::TrackSourceFormat::GeoJson),
        _ => None,
    }
}

fn gpx_write_or_print(content: &str, out: Option<&std::path::Path>) -> Result<(), String> {
    if let Some(p) = out {
        std::fs::write(p, content).map_err(|e| format!("写入文件 {} 失败: {e}", p.display()))?;
    } else {
        println!("{content}");
    }
    Ok(())
}

fn handle_gpx(action: GpxCommands) -> Result<(), String> {
    use qxg_gpx::analytics::{AnalyzeOptions, analyze_route};
    use qxg_gpx::dem::{ElevationGrid, contours_to_geojson, generate_synthetic_dem};
    use qxg_gpx::filter::{
        ElevationSmoothMethod, KalmanConfig, SpikeFilterConfig, kalman_filter_2d, reject_spikes,
        snap_track_to_polyline,
    };
    use qxg_gpx::formats::{parse_track, serialize_track};
    use qxg_gpx::json::JsonObj;
    use qxg_gpx::model::{SportType, TrackSourceFormat};
    use qxg_gpx::simplify::{SimplifyConfig, douglas_peucker};

    match action {
        GpxCommands::Analyze {
            file,
            format,
            sport,
            kalman,
            no_spike_reject,
            smooth,
            hysteresis,
            simplify,
            json,
            out,
        } => {
            let raw_text = std::fs::read_to_string(&file)
                .map_err(|e| format!("读取 {} 失败: {e}", file.display()))?;
            let fmt = format
                .as_deref()
                .and_then(TrackSourceFormat::from_str_opt)
                .or_else(|| gpx_format_from_path(&file));
            let track = parse_track(&raw_text, fmt)?;
            let opts = AnalyzeOptions {
                sport: sport.as_deref().map(SportType::from_str_loose),
                reject_spikes: !no_spike_reject,
                apply_kalman: kalman,
                smooth_method: ElevationSmoothMethod::from_str_loose(&smooth),
                hysteresis_meters: hysteresis,
                simplify_tolerance_meters: simplify,
                ..Default::default()
            };
            let analyzed = analyze_route(&track, &opts)?;
            if json || out.is_some() {
                gpx_write_or_print(&analyzed.to_json(), out.as_deref())?;
            } else {
                let s = &analyzed.stats;
                let d = &analyzed.diagnostics;
                println!(
                    "=== {} ({}) ===",
                    analyzed.meta.title,
                    analyzed.meta.sport.as_str()
                );
                println!(
                    "距离: {:.2} km | 爬升: +{:.0} m | 下降: -{:.0} m | 海拔: {:.0}~{:.0} m",
                    s.total_distance_meters / 1000.0,
                    s.total_gain_meters,
                    s.total_loss_meters,
                    s.min_ele,
                    s.max_ele
                );
                println!(
                    "耗时: {:.1} min (移动 {:.1} min) | 均速: {:.2} km/h | 配速: {:.1} min/km",
                    s.elapsed_sec / 60.0,
                    s.moving_sec / 60.0,
                    s.avg_speed_kmh,
                    s.avg_pace_min_per_km
                );
                println!(
                    "难度: {}★ {} | 最大坡度: {:.1}% | 识别爬坡段: {} 段 | 路点: {} 个",
                    s.difficulty_stars,
                    s.difficulty_label,
                    s.max_grade,
                    analyzed.climbs.len(),
                    analyzed.waypoints.len()
                );
                println!(
                    "预处理: 原始 {} 点 -> 剔除无效 {} / 跳点 {} -> 输出 {} 点 (卡尔曼: {}, 平滑: {})",
                    d.raw_point_count,
                    d.removed_invalid,
                    d.removed_spikes,
                    d.output_point_count,
                    if d.kalman_applied { "开" } else { "关" },
                    d.smooth_method
                );
                for c in &analyzed.climbs {
                    println!(
                        "  - [{}] {} | {:.2} km | +{:.0} m | 均坡 {:.1}% | 得分 {:.0} | Fiets {:.2}",
                        c.category.as_str(),
                        c.name,
                        c.length_meters / 1000.0,
                        c.gain_meters,
                        c.avg_grade,
                        c.score,
                        c.fiets_score
                    );
                }
            }
        }
        GpxCommands::Clean {
            file,
            process_noise,
            measurement_noise,
            max_speed,
            snap,
            max_snap,
            format,
            json,
            out,
        } => {
            let raw_text = std::fs::read_to_string(&file)
                .map_err(|e| format!("读取 {} 失败: {e}", file.display()))?;
            let mut track = parse_track(&raw_text, gpx_format_from_path(&file))?;
            let raw_count = track.points.len();

            let mut scfg = SpikeFilterConfig::for_sport(track.sport);
            if let Some(ms) = max_speed {
                scfg.max_speed_mps = ms;
            }
            let (cleaned, removed_invalid, removed_spikes) = reject_spikes(&track.points, &scfg);

            let kcfg = KalmanConfig {
                process_noise,
                measurement_noise,
                ..Default::default()
            };
            track.points = kalman_filter_2d(&cleaned, &kcfg);

            let mut snapped_count = 0usize;
            let mut avg_offset = 0.0_f64;
            if let Some(ref_path) = snap {
                let ref_text = std::fs::read_to_string(&ref_path)
                    .map_err(|e| format!("读取参考轨迹 {} 失败: {e}", ref_path.display()))?;
                let ref_track = parse_track(&ref_text, gpx_format_from_path(&ref_path))?;
                let snap_res = snap_track_to_polyline(&track.points, &ref_track.points, max_snap);
                snapped_count = snap_res.snapped_count;
                avg_offset = snap_res.avg_offset_meters;
                track.points = snap_res.points;
            }

            if json {
                let mut o = JsonObj::new();
                o.usize("rawCount", raw_count)
                    .usize("removedInvalid", removed_invalid)
                    .usize("removedSpikes", removed_spikes)
                    .usize("outputCount", track.points.len())
                    .usize("snappedCount", snapped_count)
                    .f64("avgSnapOffsetMeters", avg_offset, 2)
                    .raw("track", &track.to_json());
                gpx_write_or_print(&o.finish(), out.as_deref())?;
            } else {
                let out_fmt = format
                    .as_deref()
                    .and_then(TrackSourceFormat::from_str_opt)
                    .or_else(|| out.as_deref().and_then(gpx_format_from_path))
                    .unwrap_or(track.source_format);
                gpx_write_or_print(&serialize_track(&track, out_fmt), out.as_deref())?;
            }
        }
        GpxCommands::Simplify {
            file,
            tolerance,
            no_extrema,
            format,
            json,
            out,
        } => {
            let raw_text = std::fs::read_to_string(&file)
                .map_err(|e| format!("读取 {} 失败: {e}", file.display()))?;
            let mut track = parse_track(&raw_text, gpx_format_from_path(&file))?;
            let orig = track.points.len();
            track.points = douglas_peucker(
                &track.points,
                &SimplifyConfig {
                    tolerance_meters: tolerance,
                    preserve_extrema: !no_extrema,
                    extrema_prominence_meters: 15.0,
                },
            );
            if json {
                let ratio = if orig > 0 {
                    1.0 - track.points.len() as f64 / orig as f64
                } else {
                    0.0
                };
                let mut o = JsonObj::new();
                o.usize("originalCount", orig)
                    .usize("simplifiedCount", track.points.len())
                    .f64("toleranceMeters", tolerance, 2)
                    .f64("reductionRatio", ratio, 4)
                    .raw("track", &track.to_json());
                gpx_write_or_print(&o.finish(), out.as_deref())?;
            } else {
                let out_fmt = format
                    .as_deref()
                    .and_then(TrackSourceFormat::from_str_opt)
                    .or_else(|| out.as_deref().and_then(gpx_format_from_path))
                    .unwrap_or(track.source_format);
                gpx_write_or_print(&serialize_track(&track, out_fmt), out.as_deref())?;
            }
        }
        GpxCommands::Contours {
            grid,
            synthetic: _,
            interval,
            out,
        } => {
            let dem_grid = if let Some(grid_path) = grid {
                let text = std::fs::read_to_string(&grid_path)
                    .map_err(|e| format!("读取 DEM 文件 {} 失败: {e}", grid_path.display()))?;
                ElevationGrid::from_json(&text)?
            } else {
                generate_synthetic_dem(33.88, 33.96, 108.76, 108.86, 36, 36)
            };
            let geojson = contours_to_geojson(&dem_grid, interval)?;
            gpx_write_or_print(&geojson, out.as_deref())?;
        }
        GpxCommands::Convert {
            file,
            to,
            json,
            out,
        } => {
            let target = TrackSourceFormat::from_str_opt(&to)
                .ok_or_else(|| format!("不支持的目标格式：{to}"))?;
            let raw_text = std::fs::read_to_string(&file)
                .map_err(|e| format!("读取 {} 失败: {e}", file.display()))?;
            let track = parse_track(&raw_text, gpx_format_from_path(&file))?;
            let serialized = serialize_track(&track, target);
            if json {
                let mut o = JsonObj::new();
                o.str("sourceFormat", track.source_format.as_str())
                    .str("targetFormat", target.as_str())
                    .usize("pointCount", track.points.len())
                    .usize("waypointCount", track.waypoints.len())
                    .str("content", &serialized);
                gpx_write_or_print(&o.finish(), out.as_deref())?;
            } else {
                gpx_write_or_print(&serialized, out.as_deref())?;
            }
        }
    }
    Ok(())
}
