//! Zero-dependency JSON parser and deterministic serializer.

use std::fmt::Write as _;

const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    pub fn get(&self, key: &str) -> Option<&JsonValue> {
        match self {
            JsonValue::Object(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(|v| match v {
            JsonValue::String(s) => Some(s.as_str()),
            _ => None,
        })
    }

    pub fn get_f64(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(|v| v.as_f64())
    }

    pub fn get_bool(&self, key: &str) -> Option<bool> {
        self.get(key).and_then(|v| match v {
            JsonValue::Bool(b) => Some(*b),
            _ => None,
        })
    }

    pub fn get_usize(&self, key: &str) -> Option<usize> {
        self.get_f64(key).and_then(|n| {
            if n.is_finite() && n >= 0.0 && n <= (usize::MAX as f64) {
                Some(n as usize)
            } else {
                None
            }
        })
    }

    pub fn get_array(&self, key: &str) -> Option<&[JsonValue]> {
        self.get(key).and_then(|v| match v {
            JsonValue::Array(arr) => Some(arr.as_slice()),
            _ => None,
        })
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            JsonValue::Number(n) if n.is_finite() => Some(*n),
            JsonValue::String(s) => s.trim().parse::<f64>().ok().filter(|n| n.is_finite()),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            JsonValue::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            JsonValue::Array(arr) => Some(arr.as_slice()),
            _ => None,
        }
    }

    pub fn to_json_string(&self) -> String {
        let mut out = String::new();
        write_value(self, &mut out);
        out
    }
}

pub fn parse(input: &str) -> Result<JsonValue, String> {
    let mut parser = Parser {
        bytes: input.as_bytes(),
        pos: 0,
    };
    parser.skip_ws();
    let val = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(format!("JSON 解析错误：位置 {} 存在多余字符", parser.pos));
    }
    Ok(val)
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let b = self.bytes.get(self.pos).copied()?;
        self.pos += 1;
        Some(b)
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if b == b' ' || b == b'\t' || b == b'\n' || b == b'\r' {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn expect_bytes(&mut self, expected: &[u8]) -> Result<(), String> {
        if self.bytes[self.pos..].starts_with(expected) {
            self.pos += expected.len();
            Ok(())
        } else {
            Err(format!("JSON 解析错误：位置 {} 语法不合法", self.pos))
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<JsonValue, String> {
        if depth > MAX_DEPTH {
            return Err("JSON 解析错误：嵌套深度超过上限".to_string());
        }
        self.skip_ws();
        match self.peek() {
            Some(b'n') => {
                self.expect_bytes(b"null")?;
                Ok(JsonValue::Null)
            }
            Some(b't') => {
                self.expect_bytes(b"true")?;
                Ok(JsonValue::Bool(true))
            }
            Some(b'f') => {
                self.expect_bytes(b"false")?;
                Ok(JsonValue::Bool(false))
            }
            Some(b'"') => Ok(JsonValue::String(self.parse_string()?)),
            Some(b'[') => self.parse_array(depth + 1),
            Some(b'{') => self.parse_object(depth + 1),
            Some(b'-') | Some(b'0'..=b'9') => self.parse_number(),
            Some(c) => Err(format!(
                "JSON 解析错误：位置 {} 出现意外字符 '{}'",
                self.pos, c as char
            )),
            None => Err("JSON 解析错误：意外结束".to_string()),
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.next() != Some(b'"') {
            return Err(format!("JSON 解析错误：位置 {} 缺少引号", self.pos));
        }
        let mut out = String::new();
        while let Some(b) = self.next() {
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let esc = self
                        .next()
                        .ok_or_else(|| "JSON 解析错误：转义序列不完整".to_string())?;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&code) {
                                // UTF-16 surrogate pair
                                if self.next() == Some(b'\\') && self.next() == Some(b'u') {
                                    let low = self.parse_hex4()?;
                                    if (0xDC00..=0xDFFF).contains(&low) {
                                        let combined = 0x10000
                                            + (((code as u32 - 0xD800) << 10)
                                                | (low as u32 - 0xDC00));
                                        if let Some(ch) = char::from_u32(combined) {
                                            out.push(ch);
                                            continue;
                                        }
                                    }
                                }
                                return Err("JSON 解析错误：无效的 Unicode 代理对".to_string());
                            }
                            if let Some(ch) = char::from_u32(code as u32) {
                                out.push(ch);
                            } else {
                                return Err("JSON 解析错误：无效的 Unicode 码点".to_string());
                            }
                        }
                        _ => {
                            return Err(format!(
                                "JSON 解析错误：未知转义符 \\{}",
                                esc as char
                            ))
                        }
                    }
                }
                c if c < 0x20 => {
                    return Err("JSON 解析错误：字符串包含未转义控制字符".to_string());
                }
                _ => {
                    // Decode UTF-8 sequence starting from b
                    let start = self.pos - 1;
                    let width = if b < 0x80 {
                        1
                    } else if b & 0xE0 == 0xC0 {
                        2
                    } else if b & 0xF0 == 0xE0 {
                        3
                    } else if b & 0xF8 == 0xF0 {
                        4
                    } else {
                        return Err("JSON 解析错误：无效的 UTF-8 字节".to_string());
                    };
                    let end = start + width;
                    if end > self.bytes.len() {
                        return Err("JSON 解析错误：UTF-8 序列被截断".to_string());
                    }
                    let s = std::str::from_utf8(&self.bytes[start..end])
                        .map_err(|_| "JSON 解析错误：无效的 UTF-8 编码".to_string())?;
                    out.push_str(s);
                    self.pos = end;
                }
            }
        }
        Err("JSON 解析错误：字符串未闭合".to_string())
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        if self.pos + 4 > self.bytes.len() {
            return Err("JSON 解析错误：\\u 转义长度不足".to_string());
        }
        let slice = &self.bytes[self.pos..self.pos + 4];
        let s = std::str::from_utf8(slice)
            .map_err(|_| "JSON 解析错误：\\u 转义非 UTF-8".to_string())?;
        self.pos += 4;
        u16::from_str_radix(s, 16)
            .map_err(|_| format!("JSON 解析错误：无效十六进制 '{s}'"))
    }

    fn parse_number(&mut self) -> Result<JsonValue, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
            }
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(format!("JSON 解析错误：位置 {} 数字格式非法", start)),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(format!("JSON 解析错误：位置 {} 小数部分为空", start));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(format!("JSON 解析错误：位置 {} 指数部分为空", start));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "JSON 解析错误：数字编码非法".to_string())?;
        let num = s
            .parse::<f64>()
            .map_err(|_| format!("JSON 解析错误：无法解析数字 '{s}'"))?;
        if !num.is_finite() {
            return Err(format!("JSON 解析错误：数字超出浮点范围 '{s}'"));
        }
        Ok(JsonValue::Number(num))
    }

    fn parse_array(&mut self, depth: usize) -> Result<JsonValue, String> {
        self.pos += 1; // skip '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            let val = self.parse_value(depth)?;
            items.push(val);
            self.skip_ws();
            match self.next() {
                Some(b',') => continue,
                Some(b']') => return Ok(JsonValue::Array(items)),
                _ => return Err(format!("JSON 解析错误：位置 {} 数组缺少 ',' 或 ']'", self.pos)),
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<JsonValue, String> {
        self.pos += 1; // skip '{'
        let mut entries = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(entries));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(format!("JSON 解析错误：位置 {} 对象键必须是字符串", self.pos));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.next() != Some(b':') {
                return Err(format!("JSON 解析错误：位置 {} 缺少 ':'", self.pos));
            }
            let val = self.parse_value(depth)?;
            entries.push((key, val));
            self.skip_ws();
            match self.next() {
                Some(b',') => continue,
                Some(b'}') => return Ok(JsonValue::Object(entries)),
                _ => return Err(format!("JSON 解析错误：位置 {} 对象缺少 ',' 或 '}}'", self.pos)),
            }
        }
    }
}

pub fn escape_string(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

pub fn write_f64(n: f64, decimals: usize, out: &mut String) {
    if !n.is_finite() {
        out.push_str("null");
        return;
    }
    let factor = 10_f64.powi(decimals as i32);
    let rounded = (n * factor).round() / factor;
    let clean = if rounded == 0.0 { 0.0 } else { rounded };
    if decimals == 0 {
        let _ = write!(out, "{:.0}", clean);
    } else {
        let mut s = format!("{:.*}", decimals, clean);
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
        if s == "-0" {
            s.clear();
            s.push('0');
        }
        out.push_str(&s);
    }
}

fn write_value(val: &JsonValue, out: &mut String) {
    match val {
        JsonValue::Null => out.push_str("null"),
        JsonValue::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        JsonValue::Number(n) => {
            if n.is_finite() {
                if n.fract() == 0.0 && n.abs() < 1e15 {
                    let _ = write!(out, "{:.0}", if *n == 0.0 { 0.0 } else { *n });
                } else {
                    let _ = write!(out, "{n}");
                }
            } else {
                out.push_str("null");
            }
        }
        JsonValue::String(s) => escape_string(s, out),
        JsonValue::Array(arr) => {
            out.push('[');
            for (i, item) in arr.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_value(item, out);
            }
            out.push(']');
        }
        JsonValue::Object(entries) => {
            out.push('{');
            for (i, (k, v)) in entries.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                escape_string(k, out);
                out.push(':');
                write_value(v, out);
            }
            out.push('}');
        }
    }
}

/// Helper builder for fast structured JSON object output.
pub struct JsonObj {
    buf: String,
    first: bool,
}

impl JsonObj {
    pub fn new() -> Self {
        Self {
            buf: "{".to_string(),
            first: true,
        }
    }

    pub fn with_capacity(cap: usize) -> Self {
        let mut buf = String::with_capacity(cap);
        buf.push('{');
        Self { buf, first: true }
    }

    fn key(&mut self, k: &str) {
        if !self.first {
            self.buf.push(',');
        }
        self.first = false;
        escape_string(k, &mut self.buf);
        self.buf.push(':');
    }

    pub fn str(&mut self, k: &str, v: &str) -> &mut Self {
        self.key(k);
        escape_string(v, &mut self.buf);
        self
    }

    pub fn opt_str(&mut self, k: &str, v: Option<&str>) -> &mut Self {
        if let Some(s) = v {
            self.str(k, s);
        }
        self
    }

    pub fn bool(&mut self, k: &str, v: bool) -> &mut Self {
        self.key(k);
        self.buf.push_str(if v { "true" } else { "false" });
        self
    }

    pub fn usize(&mut self, k: &str, v: usize) -> &mut Self {
        self.key(k);
        let _ = write!(self.buf, "{v}");
        self
    }

    pub fn u64(&mut self, k: &str, v: u64) -> &mut Self {
        self.key(k);
        let _ = write!(self.buf, "{v}");
        self
    }

    pub fn i64(&mut self, k: &str, v: i64) -> &mut Self {
        self.key(k);
        let _ = write!(self.buf, "{v}");
        self
    }

    pub fn opt_i64(&mut self, k: &str, v: Option<i64>) -> &mut Self {
        if let Some(n) = v {
            self.i64(k, n);
        }
        self
    }

    pub fn f64(&mut self, k: &str, v: f64, decimals: usize) -> &mut Self {
        self.key(k);
        write_f64(v, decimals, &mut self.buf);
        self
    }

    pub fn opt_f64(&mut self, k: &str, v: Option<f64>, decimals: usize) -> &mut Self {
        if let Some(n) = v {
            if n.is_finite() {
                self.f64(k, n, decimals);
            }
        }
        self
    }

    pub fn raw(&mut self, k: &str, json_fragment: &str) -> &mut Self {
        self.key(k);
        self.buf.push_str(json_fragment);
        self
    }

    pub fn finish(mut self) -> String {
        self.buf.push('}');
        self.buf
    }
}

impl Default for JsonObj {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nested_json_with_unicode_and_escapes() {
        let raw = r#"{"name":"秦岭脊线\n\"硬核\"","flag":true,"empty":null,"arr":[1,-2.5,3e2],"sym":"\u5c71"}"#;
        let val = parse(raw).unwrap();
        assert_eq!(val.get_str("name"), Some("秦岭脊线\n\"硬核\""));
        assert_eq!(val.get_bool("flag"), Some(true));
        assert_eq!(val.get_str("sym"), Some("山"));
        let arr = val.get_array("arr").unwrap();
        assert_eq!(arr[0].as_f64(), Some(1.0));
        assert_eq!(arr[1].as_f64(), Some(-2.5));
        assert_eq!(arr[2].as_f64(), Some(300.0));
    }

    #[test]
    fn rejects_invalid_json_without_panicking() {
        assert!(parse("").is_err());
        assert!(parse("{unquoted:1}").is_err());
        assert!(parse("[1,2,]").is_err());
        assert!(parse("\"unterminated").is_err());
        assert!(parse(&"[".repeat(100)).is_err());
    }
}
