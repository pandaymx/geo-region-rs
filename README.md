# geo-region-rs (`qxg`)

[![License](https://img.shields.io/badge/License-MITNC--1.0-orange.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2021-orange.svg)](https://www.rust-lang.org)
[![16KB Page Size](https://img.shields.io/badge/Android%2016KB%20Page%20Size-Supported-blue.svg)](.cargo/config.toml)

跨端地理坐标转换（`WGS84 <-> GCJ02 <-> BD09`）、球面几何测算、Geohash 空间网格与中国行政区划多音字拼音检索引擎。一套 Rust 核心同时输出 **C ABI (`libqxg`)**、**Java/JVM JNI (`libqxg_jni` / `io.github.pandaymx:geo-region`)**、**Android AAR（`io.github.pandaymx:geo-region-android`，16 KB Page Size 对齐）** 与 **CLI (`qxg`)**，为 Android、iOS 及后端微服务提供完全一致的地理与政区底座。

---

## 一、 仓库架构

```text
geo-region-rs/
├── Cargo.toml                  # Rust Workspace 根配置
├── crates/
│   ├── qxg-core/               # 核心算法与内嵌行政区划/多音字检索引擎
│   │   ├── data/
│   │   │   └── administrative_divisions.json   # 全国省市区三级权威政区数据 (3413 节点)
│   │   └── src/
│   │       ├── coord.rs        # WGS84/GCJ02/BD09 互转 (不动点迭代逆变换 < 1e-7°)、球面测距/方位角
│   │       ├── geohash.rs      # 1~12 精度 Geohash 编解码与顺时针 8 邻域计算
│   │       ├── track.rs        # 户外轨迹四级抗漂移滤波、分段非递归 Douglas-Peucker 抽稀与 Google Encoded Polyline 编解码
│   │       ├── route.rs        # GPX 1.0/1.1 与 KML 2.2 解析、指标测算、高程剖面与 GPX 1.1 导出
│   │       ├── pinyin.rs       # 中国地名专用多音字词典 + 100% 政区汉字有序拼音码表
│   │       ├── division.rs     # 政区树、「直辖县级行政区划」摊平、A-Z 城市分节与多模态毫秒级检索
│   │       ├── error.rs        # 统一错误类型 QxgError
│   │       └── lib.rs
│   ├── qxg-gpx/                # 纯 Rust 零依赖户外轨迹高级分析内核 (rlib + WASM cdylib)
│   │   ├── src/                # 2D 卡尔曼滤波、SG/MA 高程平滑、HC/Cat 1-4 爬坡评级、吸附、DEM 等高线与 WASM ABI
│   │   ├── testdata/           # 秦岭徒步轨迹/参考线/KML/DEM 测试样例
│   │   └── tests/              # 端到端集成测试
│   ├── qxg-ffi/                # C ABI 导出层 (libqxg.so / libqxg.a + include/qxg.h)
│   ├── qxg-jni/                # Java/Android JNI 绑定层 (libqxg_jni.so)
│   └── qxg-cli/                # 命令行工具 (qxg)
├── sdk/ts/                     # 零依赖 TypeScript / WebAssembly SDK (QxgGpxEngine)
├── java/                       # Maven 构件 io.github.pandaymx:geo-region (JVM JAR + 内嵌原生库)
├── android/                    # Maven 构件 io.github.pandaymx:geo-region-android (Android AAR, 16 KB 对齐 jniLibs)
├── scripts/
│   ├── build-desktop.sh        # 桌面/服务端构建脚本 -> dist/desktop/<platform>/
│   ├── build-android.sh        # Android 多 ABI NDK r28+ 16 KB 交叉编译脚本 -> dist/android/<abi>/
│   └── build-wasm.sh           # 纯 Rust 零依赖 WASM 模块构建脚本 -> dist/wasm/qxg_gpx.wasm
└── .github/workflows/
    └── ci.yml                  # GitHub Actions 自动测试与多端构建流水线
```

---

## 二、 核心能力说明

### 1. 高精度坐标系转换 (`coord.rs`)
- **三系任意互转 (`WGS84 <-> GCJ02 <-> BD09`)**：
  - `WGS84 <-> GCJ02`：内置国境判别 `is_in_china`，境外坐标保持原值；`GCJ02 -> WGS84` 采用不动点迭代法（Fixed-Point Iteration），逆变换误差 **`< 1e-9` 度**（优于 `< 1e-7` 度指标，折合地面误差 `< 0.1 mm`）。
  - `GCJ02 <-> BD09`：严格对齐客户端 `MapCoordinateConverter.kt` 的百度极坐标非线性偏移公式。
  - `WGS84 <-> BD09`：经由 `GCJ02` 桥接完成双向高精度互转。
- **球面距离与方位角**：提供 Haversine 大圆距离 `haversine_distance_meters` 与正北顺时针初始方位角 `bearing_degrees`。

### 2. Geohash 空间网格 (`geohash.rs`)
- 支持 `1..=12` 精度 Geohash 编码、解码中心点与矩形边界框（`minLat/minLng/maxLat/maxLng`）。
- 支持顺时针 8 邻域（`N, NE, E, SE, S, SW, W, NW`）计算，赋能「附近活动」「附近动态」等 LBS 检索场景。

### 3. 中国行政区划树与地名多音字拼音检索引擎 (`division.rs` & `pinyin.rs`)
- **城市摊平与 A-Z 分节**：自动将 `"省直辖县级行政区划"` / `"自治区直辖县级行政区划"` 下钻为可选城市并按 `id` 保序去重，完全对齐客户端 `CityPickerViewModel.kt` 的 `toCitySelections()`。
- **中国地名多音字精准词典**：优先匹配地名专用读音（如 `重庆 -> chongqing / CQ`、`厦门 -> xiamen / XM`、`六安 -> luan / LA`、`长春 -> changchun / CC`、`长沙 -> changsha / CS`、`西藏 -> xizang / XZ`、`东莞 -> dongguan / DG`、`蚌埠 -> bengbu / BB`、`亳州 -> bozhou / BZ`、`乐山 -> leshan / LS`、`乐清 -> yueqing / YQ`、`呼和浩特 -> huhehaote / HHHT`、`番禺 -> panyu / PY`、`单县 -> shanxian / SX`、`铅山 -> yanshan / YS`、`蔚县 -> yuxian / YX` 等）。
- **多模态毫秒级检索**：同时支持**中文前缀/子串**（`"成都"`）、**全拼前缀**（`"chengdu"` / `"chongq"`）、**拼音首字母简拼**（`"cq"` -> 重庆，`"la"` -> 六安，`"xm"` -> 厦门，`"cd"` -> 成都/承德，`"bj"` -> 北京）与 **6 位行政区划代码**（`"510100"`）检索，并支持按任意行政区划 ID 反查完整省市区三级路径。

### 4. 户外运动 GPS 轨迹抗漂移滤波、DP 抽稀与高比压缩引擎 (`track.rs`)
- **四级抗漂移滤波管线 (`TrackFilterPipeline`)**：
  1. **精度门控与坐标纠偏**：剔除 `accuracy_meters > 30m` 及非法经纬度噪点，支持可选 `WGS84 -> GCJ02` 实时纠偏；
  2. **瞬时速度防峡谷飞点**：基于 Haversine 球面距离与时间差拦截 `> 8.0 m/s` 的多径反射飞点，内置连续 3 点重定位确认窗；
  3. **静止微抖动抑制**：结合最小位移阈值（`2.5m`）与步态传感器标志（无步态时 `4.0m`），消除原地休息时的“毛线团”虚假里程；
  4. **海拔滑动平均与爬升死区迟滞**：5 点滑动平均消除气压/GPS 垂直毛刺，配合 `2.0m` 死区迟滞精准核算累计爬升。
- **分段显式栈非递归 Douglas-Peucker 抽稀 (`simplify_segmented_indices_dp` / `simplify_coords_dp`)**：按 `segment_index` 分段独立抽稀，避免万级轨迹点递归栈溢出。
- **Google Encoded Polyline 编解码 (`encode_polyline_flat` / `decode_polyline_flat`)**：标准 `1e-5` 度精度差分 ZigZag + 5-bit ASCII 编码，将 5 小时 1.8 万点轨迹从 `1.44 MB` 压缩至 `~1.7 KB`（压缩率 `99.88%`）。

### 5. 户外路线 GPX/KML 解析、指标测算与 GPX 1.1 导出引擎 (`route.rs`)
- **纯 Rust 零外部 XML 依赖解析**：
  - 内置防 XXE（拒绝 `<!DOCTYPE` / `<!ENTITY` 与未定义实体）的流式 XML 状态机解析器。
  - 支持 **GPX 1.0 / 1.1**（`<trk>/<trkseg>/<trkpt>` 优先、`<rte>/<rtept>` 回退及 `<wpt>` 路标）与 **KML 2.2**（`<LineString>/<coordinates>`、`<gx:Track>/<gx:coord>` 及 Point `<Placemark>` 路标）。
  - 支持显式指定或自动探测源坐标系（默认 `WGS84`），复用 `coord.rs` 自动归一化至目标坐标系（默认 `GCJ02`）。
- **路线指标测算与剖面生成**：
  - Haversine 总里程、死区迟滞阈值去噪累计爬升/下降（默认 `3.0 m` 死区，可选滑动平均窗口）、海拔极值、边界框（BBox）。
  - 显式栈非递归 Douglas-Peucker 抽稀（保留最高峰与起终点，上限 `500` 点）、等距高程剖面插值（上限 `200` 点，含坡度百分比）与路标折线投影里程排序（`project_onto_route`）。
- **标准 WGS-84 GPX 1.1 XML 导出**：将 `GCJ02` / `BD09` 轨迹与路标还原为国际标准 `WGS84` GPX 1.1 XML（含 `<metadata>`、`<wpt>`、`<trk>/<trkseg>/<trkpt>` 与完整 XML 转义）。
- **跨端导出**：
  - C ABI：`qxg_parse_route_json`、`qxg_export_gpx_json`、`qxg_compute_route_metrics_json`、`qxg_project_onto_route_json`（及 `qxg_free_string`）。
  - Java/JNI：`GeoRegion.parseRouteJson`、`GeoRegion.parseRouteXmlJson`、`GeoRegion.exportGpxFromJson`、`GeoRegion.computeRouteMetricsJson`、`GeoRegion.projectOntoRouteJson`。

### 6. 高级户外轨迹分析、二维卡尔曼滤波、爬坡评级与 DEM 等高线引擎 (`crates/qxg-gpx` + WASM)
- **零外部依赖纯 Rust 内核**（支持原生与 `wasm32-unknown-unknown` 离线编译）：
  - **去噪与滤波 (`filter.rs`)**：速度/跳点离群剔除、4 状态常速二维卡尔曼滤波（含 1D 海拔滤波）、加权滑动平均与 Savitzky-Golay 高程平滑、参考轨迹吸附修正（Map-Matching）。
  - **抽稀 (`simplify.rs`)**：迭代式 Douglas-Peucker 垂距抽稀（米制容差，可选保留全局与显著局部高程极值）。
  - **高程/坡度/爬坡分析 (`analytics.rs`)**：滞回死区累计爬升/下降、移动耗时/均速/配速、六档坡度分段与分布、爬坡识别评级（`HC` / `Cat 1–4` + Fiets 指数）、难度星级。
  - **格式与转换 (`formats.rs`)**：GPX 1.1（含心率/踏频/功率扩展与 `wpt`）、KML 2.2、GeoJSON（`LineString` / `MultiLineString` / `FeatureCollection`）互转。
  - **DEM 等高线提取 (`dem.rs`)**：规则高程网格双线性插值、带鞍点消歧与线段串联的 Marching Squares 等高线提取（输出 GeoJSON）。
- **WASM ABI & TypeScript SDK (`sdk/ts/`)**：
  - 免 `wasm-bindgen` 线性内存 C-ABI：`qxg_gpx_alloc`、`qxg_gpx_free`、`qxg_gpx_result_ptr`/`len`、`qxg_gpx_error_ptr`/`len`、`qxg_gpx_version_ptr`/`len`、`qxg_gpx_analyze`、`qxg_gpx_simplify`、`qxg_gpx_kalman`、`qxg_gpx_contours`、`qxg_gpx_convert`、`qxg_gpx_snap`。
  - 零依赖 TS 封装 `QxgGpxEngine`（适配浏览器、Bun 与 Node）。

---

## 三、 构建与测试指南

### 1. Rust 单元测试
```bash
cargo test --workspace
```

### 2. 桌面/服务端原生库构建与 Java 冒烟测试
```bash
./scripts/build-desktop.sh
cd java && gradle build smoke
```

### 3. CLI 常用命令示例
```bash
# 坐标系转换
./target/release/qxg convert 30.657401 104.065861 --from wgs84 --to gcj02

# 两点球面距离与方位角
./target/release/qxg dist 39.9087 116.3975 31.2304 121.4737

# Geohash 编码与 8 邻域计算
./target/release/qxg geohash 39.908722 116.397499 -p 7

# 城市多模态搜索 (简拼 / 全拼 / 中文 / 区划代码)
./target/release/qxg search cq
./target/release/qxg search la
./target/release/qxg search xm
./target/release/qxg search 510100

# 查看 A-Z 城市分节
./target/release/qxg sections --letter C

# 按 ID 解析省市区三级完整路径
./target/release/qxg resolve 510107

# 解析 GPX / KML 路线并输出完整 JSON 或统计摘要
./target/release/qxg route parse route.gpx --pretty
./target/release/qxg route stats route.kml
./target/release/qxg route export parsed.json -o exported.gpx

# 高级轨迹分析（二维卡尔曼滤波、爬坡评级、吸附修正、抽稀、DEM 等高线与格式互转）
./target/release/qxg gpx analyze crates/qxg-gpx/testdata/qinling_noisy.gpx --kalman --sport hiking
./target/release/qxg gpx clean crates/qxg-gpx/testdata/qinling_noisy.gpx --snap crates/qxg-gpx/testdata/qinling_reference.geojson --json
./target/release/qxg gpx simplify crates/qxg-gpx/testdata/qinling_reference.geojson --tolerance 25 --json
./target/release/qxg gpx contours --grid crates/qxg-gpx/testdata/qinling_dem.json --interval 100
./target/release/qxg gpx convert crates/qxg-gpx/testdata/qinling_loop.kml --to geojson

# 构建 WASM 内核并运行 TypeScript SDK 测试
./scripts/build-wasm.sh
cd sdk/ts && bun test
```

---

## 协议 / License

本项目采用 [MIT + NO CLAUDE License (MITNC-1.0)](LICENSE)（`LicenseRef-MITNC-1.0`）协议发布。
