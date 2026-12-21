//! 中国行政区划树、城市平铺分节与多模态毫秒级检索引擎。
//!
//! - 内嵌随包权威行政区划数据 (`data/administrative_divisions.json`)，首次访问时通过 `OnceLock`
//!   构建内存索引（全量省市区树、平铺可选城市、A-Z 首字母分节、拼音/简拼/行政代码倒排与三级路径表）。
//! - 城市平铺逻辑严格对齐客户端 `CityPickerViewModel.kt` 的 `toCitySelections()`：
//!   当二级节点名称以 `"直辖县级行政区划"` 结尾时自动下钻取其子节点，并按 `id` 保序去重。

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::error::QxgError;
use crate::pinyin::{first_letter, to_pinyin_full, to_pinyin_initials};

/// 内嵌的全国省市区三级行政区划 JSON 原始数据。
const RAW_DIVISIONS_JSON: &str = include_str!("../data/administrative_divisions.json");

/// 递归行政区划节点（省 -> 市 -> 区/县）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdministrativeDivision {
    pub id: u32,
    pub name: String,
    #[serde(default)]
    pub children: Vec<AdministrativeDivision>,
}

/// 城市选择器单条城市模型（对齐客户端 `CitySelection` 并附带拼音与首字母元数据）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitySelection {
    pub id: u32,
    pub name: String,
    #[serde(rename = "provinceId")]
    pub province_id: u32,
    #[serde(rename = "provinceName")]
    pub province_name: String,
    pub pinyin: String,
    pub initials: String,
    #[serde(rename = "firstLetter")]
    pub first_letter: String,
}

/// 城市选择器按 `A-Z` 首字母分组的分节模型（对齐客户端 `CitySection`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitySection {
    pub letter: String,
    pub cities: Vec<CitySelection>,
}

/// 城市/区县关键词搜索结果项。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitySearchItem {
    pub id: u32,
    pub name: String,
    #[serde(rename = "provinceId")]
    pub province_id: u32,
    #[serde(rename = "provinceName")]
    pub province_name: String,
    #[serde(rename = "cityId")]
    pub city_id: u32,
    #[serde(rename = "cityName")]
    pub city_name: String,
    /// `"city"` 或 `"district"`
    pub level: String,
    pub pinyin: String,
    pub initials: String,
    #[serde(rename = "firstLetter")]
    pub first_letter: String,
}

/// 根据行政区划 ID 解析出的完整省市区三级路径信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DivisionPath {
    pub id: u32,
    pub name: String,
    /// `"province"`, `"city"`, `"district"`
    pub level: String,
    #[serde(rename = "provinceId")]
    pub province_id: u32,
    #[serde(rename = "provinceName")]
    pub province_name: String,
    #[serde(rename = "cityId")]
    pub city_id: Option<u32>,
    #[serde(rename = "cityName")]
    pub city_name: Option<String>,
    #[serde(rename = "districtId")]
    pub district_id: Option<u32>,
    #[serde(rename = "districtName")]
    pub district_name: Option<String>,
    #[serde(rename = "fullName")]
    pub full_name: String,
    #[serde(rename = "pathIds")]
    pub path_ids: Vec<u32>,
    #[serde(rename = "pathNames")]
    pub path_names: Vec<String>,
    pub pinyin: String,
    pub initials: String,
}

struct SearchEntry {
    item: CitySearchItem,
    id_str: String,
    stem_name: String,
    full_pinyin_lower: String,
    stem_pinyin_lower: String,
    alt_pinyin_lower: Option<String>,
    full_initials_lower: String,
    stem_initials_lower: String,
    is_city: bool,
    is_capital_or_major: bool,
}

struct DivisionIndex {
    tree: Vec<AdministrativeDivision>,
    cities: Vec<CitySelection>,
    sections: Vec<CitySection>,
    sections_json: String,
    search_entries: Vec<SearchEntry>,
    by_id: HashMap<u32, DivisionPath>,
}

static GLOBAL_INDEX: OnceLock<DivisionIndex> = OnceLock::new();

fn index() -> &'static DivisionIndex {
    GLOBAL_INDEX.get_or_init(build_index)
}

/// 获取全量省市区三级行政区划树。
pub fn divisions_tree() -> &'static [AdministrativeDivision] {
    &index().tree
}

/// 获取平铺去重后的可选城市列表（完全对齐 `CityPickerViewModel.kt` 的 `toCitySelections()`）。
pub fn selectable_cities() -> &'static [CitySelection] {
    &index().cities
}

/// 获取按 `A-Z` 首字母分组的全量城市分节列表。
pub fn city_sections() -> &'static [CitySection] {
    &index().sections
}

/// 获取预序列化的全量 `A-Z` 城市分节 JSON 字符串（零运行时序列化开销）。
pub fn city_sections_json() -> &'static str {
    &index().sections_json
}

/// 按关键词搜索城市与区县，支持：
/// - 中文前缀/子串（如 `"成都"`、`"重庆"`、`"武侯"`）
/// - 全拼前缀/完整匹配（如 `"chengdu"`、`"chongq"`、`"xiamen"`、`"luan"`）
/// - 拼音首字母简拼（如 `"cd"` -> 成都/承德，`"cq"` -> 重庆，`"bj"` -> 北京，`"xm"` -> 厦门，`"la"` -> 六安）
/// - 行政区划代码精确或前缀匹配（如 `"510100"`、`"5001"`）
pub fn search_cities(query: &str, limit: usize) -> Vec<CitySearchItem> {
    let q = query.trim();
    if q.is_empty() || limit == 0 {
        return Vec::new();
    }
    let q_lower = q.to_ascii_lowercase();
    let is_digits = q_lower.bytes().all(|b| b.is_ascii_digit());
    let is_alpha = q_lower.bytes().all(|b| b.is_ascii_alphabetic());

    let mut matched: Vec<(u32, usize, &CitySearchItem)> = Vec::new();

    for (order_idx, entry) in index().search_entries.iter().enumerate() {
        let tier = if is_digits {
            if entry.id_str == q_lower {
                Some(0)
            } else if entry.id_str.starts_with(&q_lower) {
                Some(3)
            } else {
                None
            }
        } else if is_alpha {
            // 拼音首字母简拼 & 全拼匹配
            if entry.stem_initials_lower == q_lower {
                Some(1)
            } else if entry.full_initials_lower == q_lower {
                Some(2)
            } else if entry.stem_pinyin_lower == q_lower || entry.full_pinyin_lower == q_lower {
                Some(3)
            } else if entry
                .alt_pinyin_lower
                .as_deref()
                .is_some_and(|alt| alt == q_lower)
            {
                Some(4)
            } else if entry.stem_initials_lower.starts_with(&q_lower)
                || entry.full_initials_lower.starts_with(&q_lower)
            {
                Some(5)
            } else if entry.stem_pinyin_lower.starts_with(&q_lower)
                || entry.full_pinyin_lower.starts_with(&q_lower)
            {
                Some(6)
            } else if entry
                .alt_pinyin_lower
                .as_deref()
                .is_some_and(|alt| alt.starts_with(&q_lower))
            {
                Some(7)
            } else {
                None
            }
        } else {
            // 中文名称匹配
            if entry.item.name == q || entry.stem_name == q {
                Some(0)
            } else if entry.item.name.starts_with(q) {
                Some(2)
            } else if entry.item.name.contains(q) {
                Some(5)
            } else {
                None
            }
        };

        if let Some(t) = tier {
            // 排序优先级：
            // 1. 地级/可选城市优先于区县 (除非是精确 6 位区划代码或精确区县全名匹配)
            // 2. 匹配等级 t 越小越靠前
            // 3. 同等级下省会/直辖市/副省级重点城市优先
            // 4. 名称越短越靠前
            let level_penalty = if entry.is_city || t == 0 { 0 } else { 100 };
            let major_bonus = if entry.is_capital_or_major { 0 } else { 1 };
            let len_score = entry.item.name.chars().count() as u32;
            let score = (level_penalty + t * 10) * 1000 + major_bonus * 100 + len_score;
            matched.push((score, order_idx, &entry.item));
        }
    }

    matched.sort_by_key(|&(score, order_idx, _)| (score, order_idx));
    matched
        .into_iter()
        .take(limit)
        .map(|(_, _, item)| item.clone())
        .collect()
}

/// 按关键词搜索城市与区县并返回 JSON 数组字符串。
pub fn search_cities_json(query: &str, limit: usize) -> Result<String, QxgError> {
    let items = search_cities(query, limit);
    serde_json::to_string(&items).map_err(|e| QxgError::Serialization(e.to_string()))
}

/// 根据行政区划 ID 查询完整省市区三级路径。
pub fn resolve_division_by_id(id: u32) -> Option<DivisionPath> {
    index().by_id.get(&id).cloned()
}

/// 根据行政区划 ID 查询完整省市区三级路径并返回 JSON 字符串。
pub fn resolve_division_by_id_json(id: u32) -> Result<String, QxgError> {
    let path = resolve_division_by_id(id).ok_or(QxgError::DivisionNotFound(id))?;
    serde_json::to_string(&path).map_err(|e| QxgError::Serialization(e.to_string()))
}

// ---------- 内部索引构建 ----------

fn strip_admin_suffix(name: &str) -> &str {
    const SUFFIXES: &[&str] = &[
        "特别行政区",
        "维吾尔自治区",
        "壮族自治区",
        "回族自治区",
        "自治区",
        "自治州",
        "自治县",
        "自治旗",
        "联合旗",
        "高新技术产业开发区",
        "经济技术开发区",
        "经济开发区",
        "风景名胜区",
        "管理区",
        "管委会",
        "林区",
        "矿区",
        "新区",
        "特区",
        "地区",
        "省",
        "市",
        "区",
        "县",
        "旗",
        "盟",
    ];
    for &suf in SUFFIXES {
        if let Some(stripped) = name.strip_suffix(suf) {
            if stripped.chars().count() >= 2 {
                return stripped;
            }
        }
    }
    name
}

fn is_major_city(id: u32) -> bool {
    // 直辖市 (110100, 120100, 310100, 500100)、各省省会 (XX0100) 及计划单列市/热门城市
    (id % 10000 == 100)
        || matches!(
            id,
            210200 // 大连
            | 320500 // 苏州
            | 330200 // 宁波
            | 350200 // 厦门
            | 370200 // 青岛
            | 440300 // 深圳
            | 440600 // 佛山
            | 441900 // 东莞
            | 460200 // 三亚
        )
}

fn build_alt_pinyin(name: &str, full_pinyin: &str) -> Option<String> {
    if name.contains('吕') || name.contains('旅') || name.contains('略') || name.contains('绿') {
        Some(full_pinyin.replace("lu", "lv"))
    } else if name.starts_with("六安") {
        Some(full_pinyin.replacen("lu", "liu", 1))
    } else if name.starts_with("乐亭") {
        Some(full_pinyin.replacen("la", "le", 1))
    } else {
        None
    }
}

fn build_index() -> DivisionIndex {
    let tree: Vec<AdministrativeDivision> =
        serde_json::from_str(RAW_DIVISIONS_JSON).expect("内置 administrative_divisions.json 解析失败");

    let mut cities: Vec<CitySelection> = Vec::with_capacity(400);
    let mut seen_city_ids: HashSet<u32> = HashSet::with_capacity(400);
    let mut search_entries: Vec<SearchEntry> = Vec::with_capacity(3500);
    let mut seen_search_ids: HashSet<u32> = HashSet::with_capacity(3500);
    let mut by_id: HashMap<u32, DivisionPath> = HashMap::with_capacity(3600);

    for province in &tree {
        let prov_py = to_pinyin_full(&province.name);
        let prov_init = to_pinyin_initials(&province.name);
        by_id.insert(
            province.id,
            DivisionPath {
                id: province.id,
                name: province.name.clone(),
                level: "province".to_string(),
                province_id: province.id,
                province_name: province.name.clone(),
                city_id: None,
                city_name: None,
                district_id: None,
                district_name: None,
                full_name: province.name.clone(),
                path_ids: vec![province.id],
                path_names: vec![province.name.clone()],
                pinyin: prov_py,
                initials: prov_init,
            },
        );

        for city_or_container in &province.children {
            let is_direct_container = city_or_container.name.ends_with("直辖县级行政区划");
            if is_direct_container {
                // 记录容器自身 ID 以备按原始 ID 查询
                let cont_py = to_pinyin_full(&city_or_container.name);
                let cont_init = to_pinyin_initials(&city_or_container.name);
                by_id.entry(city_or_container.id).or_insert_with(|| DivisionPath {
                    id: city_or_container.id,
                    name: city_or_container.name.clone(),
                    level: "city".to_string(),
                    province_id: province.id,
                    province_name: province.name.clone(),
                    city_id: Some(city_or_container.id),
                    city_name: Some(city_or_container.name.clone()),
                    district_id: None,
                    district_name: None,
                    full_name: format!("{}{}", province.name, city_or_container.name),
                    path_ids: vec![province.id, city_or_container.id],
                    path_names: vec![province.name.clone(), city_or_container.name.clone()],
                    pinyin: cont_py,
                    initials: cont_init,
                });
            }

            let city_nodes: &[AdministrativeDivision] = if is_direct_container {
                &city_or_container.children
            } else {
                std::slice::from_ref(city_or_container)
            };

            for city in city_nodes {
                let py = to_pinyin_full(&city.name);
                let init = to_pinyin_initials(&city.name);
                let fl = first_letter(&city.name).to_string();

                if seen_city_ids.insert(city.id) {
                    cities.push(CitySelection {
                        id: city.id,
                        name: city.name.clone(),
                        province_id: province.id,
                        province_name: province.name.clone(),
                        pinyin: py.clone(),
                        initials: init.clone(),
                        first_letter: fl.clone(),
                    });
                }

                let full_name = if province.name == city.name {
                    city.name.clone()
                } else {
                    format!("{}{}", province.name, city.name)
                };

                by_id.insert(
                    city.id,
                    DivisionPath {
                        id: city.id,
                        name: city.name.clone(),
                        level: "city".to_string(),
                        province_id: province.id,
                        province_name: province.name.clone(),
                        city_id: Some(city.id),
                        city_name: Some(city.name.clone()),
                        district_id: None,
                        district_name: None,
                        full_name,
                        path_ids: vec![province.id, city.id],
                        path_names: vec![province.name.clone(), city.name.clone()],
                        pinyin: py.clone(),
                        initials: init.clone(),
                    },
                );

                if seen_search_ids.insert(city.id) {
                    let stem = strip_admin_suffix(&city.name);
                    let stem_py = to_pinyin_full(stem);
                    let stem_init = to_pinyin_initials(stem).to_ascii_lowercase();
                    let alt_py = build_alt_pinyin(&city.name, &py);
                    search_entries.push(SearchEntry {
                        item: CitySearchItem {
                            id: city.id,
                            name: city.name.clone(),
                            province_id: province.id,
                            province_name: province.name.clone(),
                            city_id: city.id,
                            city_name: city.name.clone(),
                            level: "city".to_string(),
                            pinyin: py.clone(),
                            initials: init.clone(),
                            first_letter: fl,
                        },
                        id_str: city.id.to_string(),
                        stem_name: stem.to_string(),
                        full_pinyin_lower: py,
                        stem_pinyin_lower: stem_py,
                        alt_pinyin_lower: alt_py,
                        full_initials_lower: init.to_ascii_lowercase(),
                        stem_initials_lower: stem_init,
                        is_city: true,
                        is_capital_or_major: is_major_city(city.id),
                    });
                }

                // 遍历三级区县节点
                for dist in &city.children {
                    let d_py = to_pinyin_full(&dist.name);
                    let d_init = to_pinyin_initials(&dist.name);
                    let d_fl = first_letter(&dist.name).to_string();
                    let d_full_name = if province.name == city.name {
                        format!("{}{}", city.name, dist.name)
                    } else {
                        format!("{}{}{}", province.name, city.name, dist.name)
                    };

                    by_id.insert(
                        dist.id,
                        DivisionPath {
                            id: dist.id,
                            name: dist.name.clone(),
                            level: "district".to_string(),
                            province_id: province.id,
                            province_name: province.name.clone(),
                            city_id: Some(city.id),
                            city_name: Some(city.name.clone()),
                            district_id: Some(dist.id),
                            district_name: Some(dist.name.clone()),
                            full_name: d_full_name,
                            path_ids: vec![province.id, city.id, dist.id],
                            path_names: vec![
                                province.name.clone(),
                                city.name.clone(),
                                dist.name.clone(),
                            ],
                            pinyin: d_py.clone(),
                            initials: d_init.clone(),
                        },
                    );

                    if seen_search_ids.insert(dist.id) {
                        let d_stem = strip_admin_suffix(&dist.name);
                        let d_stem_py = to_pinyin_full(d_stem);
                        let d_stem_init = to_pinyin_initials(d_stem).to_ascii_lowercase();
                        let d_alt_py = build_alt_pinyin(&dist.name, &d_py);
                        search_entries.push(SearchEntry {
                            item: CitySearchItem {
                                id: dist.id,
                                name: dist.name.clone(),
                                province_id: province.id,
                                province_name: province.name.clone(),
                                city_id: city.id,
                                city_name: city.name.clone(),
                                level: "district".to_string(),
                                pinyin: d_py.clone(),
                                initials: d_init.clone(),
                                first_letter: d_fl,
                            },
                            id_str: dist.id.to_string(),
                            stem_name: d_stem.to_string(),
                            full_pinyin_lower: d_py,
                            stem_pinyin_lower: d_stem_py,
                            alt_pinyin_lower: d_alt_py,
                            full_initials_lower: d_init.to_ascii_lowercase(),
                            stem_initials_lower: d_stem_init,
                            is_city: false,
                            is_capital_or_major: false,
                        });
                    }
                }
            }
        }
    }

    // 构建 A-Z 城市分节列表（仅保留非空字母桶，桶内按拼音排序）
    let mut buckets: HashMap<char, Vec<CitySelection>> = HashMap::new();
    for city in &cities {
        let ch = city.first_letter.chars().next().unwrap_or('#');
        if ch.is_ascii_uppercase() {
            buckets.entry(ch).or_default().push(city.clone());
        }
    }

    let mut sections: Vec<CitySection> = Vec::with_capacity(26);
    for letter_ch in 'A'..='Z' {
        if let Some(mut bucket) = buckets.remove(&letter_ch) {
            bucket.sort_by(|a, b| a.pinyin.cmp(&b.pinyin).then_with(|| a.id.cmp(&b.id)));
            sections.push(CitySection {
                letter: letter_ch.to_string(),
                cities: bucket,
            });
        }
    }

    let sections_json =
        serde_json::to_string(&sections).expect("序列化 CitySection 列表失败");

    DivisionIndex {
        tree,
        cities,
        sections,
        sections_json,
        search_entries,
        by_id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_city_flattening_and_sections() {
        let cities = selectable_cities();
        assert!(cities.len() >= 360, "cities count={}", cities.len());
        // 不应包含 "省直辖县级行政区划" 或 "自治区直辖县级行政区划" 容器本身
        assert!(!cities.iter().any(|c| c.name.ends_with("直辖县级行政区划")));
        // 应包含下钻出的直辖县级市，如 济源市(419001)、仙桃市(429004)、五指山市(469001)、石河子市(659001)
        for expected_id in [419001, 429004, 469001, 659001] {
            assert!(
                cities.iter().any(|c| c.id == expected_id),
                "missing flattened city id={expected_id}"
            );
        }

        let sections = city_sections();
        assert!(!sections.is_empty());
        // 重庆市必须在 C 分节，厦门市在 X 分节，六安市在 L 分节
        let c_sec = sections.iter().find(|s| s.letter == "C").unwrap();
        assert!(c_sec.cities.iter().any(|c| c.name == "重庆市"));
        let x_sec = sections.iter().find(|s| s.letter == "X").unwrap();
        assert!(x_sec.cities.iter().any(|c| c.name == "厦门市"));
        let l_sec = sections.iter().find(|s| s.letter == "L").unwrap();
        assert!(l_sec.cities.iter().any(|c| c.name == "六安市"));
    }

    #[test]
    fn test_multimodal_city_search() {
        // 1. 简拼搜索多音字城市
        let cq = search_cities("cq", 10);
        assert!(!cq.is_empty());
        assert_eq!(cq[0].name, "重庆市");

        let la = search_cities("la", 10);
        assert!(la.iter().any(|c| c.name == "六安市"));
        assert_eq!(la[0].name, "六安市");

        let xm = search_cities("xm", 10);
        assert!(!xm.is_empty());
        assert_eq!(xm[0].name, "厦门市");

        let cd = search_cities("cd", 10);
        assert_eq!(cd[0].name, "成都市");
        assert!(cd.iter().any(|c| c.name == "承德市"));

        let bj = search_cities("bj", 10);
        assert_eq!(bj[0].name, "北京市");

        // 2. 全拼前缀搜索
        let chongq = search_cities("chongq", 5);
        assert_eq!(chongq[0].name, "重庆市");

        let chengdu = search_cities("chengdu", 5);
        assert_eq!(chengdu[0].name, "成都市");

        // 3. 中文搜索
        let cn = search_cities("呼和浩特", 5);
        assert_eq!(cn[0].name, "呼和浩特市");

        // 4. 行政区划代码搜索
        let code = search_cities("510100", 5);
        assert_eq!(code.len(), 1);
        assert_eq!(code[0].name, "成都市");
    }

    #[test]
    fn test_resolve_division_by_id() {
        let wuhou = resolve_division_by_id(510107).unwrap();
        assert_eq!(wuhou.name, "武侯区");
        assert_eq!(wuhou.level, "district");
        assert_eq!(wuhou.province_name, "四川省");
        assert_eq!(wuhou.city_name.as_deref(), Some("成都市"));
        assert_eq!(wuhou.full_name, "四川省成都市武侯区");
        assert_eq!(wuhou.path_ids, vec![510000, 510100, 510107]);

        let xiantao = resolve_division_by_id(429004).unwrap();
        assert_eq!(xiantao.name, "仙桃市");
        assert_eq!(xiantao.province_name, "湖北省");
        assert_eq!(xiantao.full_name, "湖北省仙桃市");
    }
}
