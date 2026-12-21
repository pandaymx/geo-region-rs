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
    }
    Ok(())
}
