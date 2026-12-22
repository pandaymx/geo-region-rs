//! Lightweight pure-Rust XML DOM parser for GPX and KML documents.

const MAX_XML_DEPTH: usize = 64;

#[derive(Debug, Clone)]
pub struct XmlNode {
    pub tag: String,
    pub attrs: Vec<(String, String)>,
    pub text: String,
    pub children: Vec<XmlNode>,
}

impl XmlNode {
    /// Returns tag name without XML namespace prefix (e.g. "gpxtpx:hr" -> "hr").
    pub fn local_name(&self) -> &str {
        self.tag
            .rsplit_once(':')
            .map(|(_, local)| local)
            .unwrap_or(&self.tag)
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn child(&self, local: &str) -> Option<&XmlNode> {
        self.children.iter().find(|c| c.local_name() == local)
    }

    pub fn child_text(&self, local: &str) -> Option<&str> {
        self.child(local).map(|c| c.text.trim())
    }

    pub fn collect_descendants<'a>(&'a self, local: &str, out: &mut Vec<&'a XmlNode>) {
        if self.local_name() == local {
            out.push(self);
        }
        for c in &self.children {
            c.collect_descendants(local, out);
        }
    }

    pub fn find_descendant(&self, local: &str) -> Option<&XmlNode> {
        if self.local_name() == local {
            return Some(self);
        }
        for c in &self.children {
            if let Some(found) = c.find_descendant(local) {
                return Some(found);
            }
        }
        None
    }
}

pub fn parse(input: &str) -> Result<XmlNode, String> {
    // Strip UTF-8 BOM if present
    let cleaned = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut parser = XmlParser {
        src: cleaned,
        pos: 0,
    };
    let mut roots = Vec::new();
    while parser.pos < parser.src.len() {
        parser.skip_ws();
        if parser.pos >= parser.src.len() {
            break;
        }
        if parser.starts_with("<?") {
            parser.skip_until("?>")?;
        } else if parser.starts_with("<!--") {
            parser.skip_until("-->")?;
        } else if parser.starts_with("<!DOCTYPE") || parser.starts_with("<!doctype") {
            parser.skip_doctype()?;
        } else if parser.starts_with("<") {
            let node = parser.parse_element(0)?;
            roots.push(node);
        } else {
            return Err("XML 解析错误：根元素外存在非法文本".to_string());
        }
    }
    roots
        .into_iter()
        .next()
        .ok_or_else(|| "XML 解析错误：文档为空或缺少根元素".to_string())
}

pub fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

pub fn decode_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';') {
            let entity = &after[..semi];
            match entity {
                "amp" => out.push('&'),
                "lt" => out.push('<'),
                "gt" => out.push('>'),
                "quot" => out.push('"'),
                "apos" => out.push('\''),
                s if s.starts_with("#x") || s.starts_with("#X") => {
                    if let Ok(code) = u32::from_str_radix(&s[2..], 16) {
                        if let Some(ch) = char::from_u32(code) {
                            out.push(ch);
                        }
                    }
                }
                s if s.starts_with('#') => {
                    if let Ok(code) = s[1..].parse::<u32>() {
                        if let Some(ch) = char::from_u32(code) {
                            out.push(ch);
                        }
                    }
                }
                _ => {
                    out.push('&');
                    out.push_str(entity);
                    out.push(';');
                }
            }
            rest = &after[semi + 1..];
        } else {
            out.push_str(&rest[amp..]);
            rest = "";
        }
    }
    out.push_str(rest);
    out
}

struct XmlParser<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> XmlParser<'a> {
    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn starts_with(&self, s: &str) -> bool {
        self.rest().starts_with(s)
    }

    fn peek_char(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn skip_ws(&mut self) {
        while let Some(c) = self.peek_char() {
            if c.is_ascii_whitespace() {
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }
    }

    fn skip_until(&mut self, marker: &str) -> Result<(), String> {
        if let Some(idx) = self.rest().find(marker) {
            self.pos += idx + marker.len();
            Ok(())
        } else {
            Err(format!("XML 解析错误：缺少结束标记 {marker}"))
        }
    }

    fn skip_doctype(&mut self) -> Result<(), String> {
        self.pos += "<!DOCTYPE".len();
        let mut depth = 1usize;
        while let Some(c) = self.peek_char() {
            self.pos += c.len_utf8();
            if c == '<' {
                depth += 1;
            } else if c == '>' {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Ok(());
                }
            }
        }
        Err("XML 解析错误：DOCTYPE 未闭合".to_string())
    }

    fn read_name(&mut self) -> String {
        let start = self.pos;
        while let Some(c) = self.peek_char() {
            if c.is_ascii_whitespace() || c == '>' || c == '/' || c == '=' || c == '<' {
                break;
            }
            self.pos += c.len_utf8();
        }
        self.src[start..self.pos].to_string()
    }

    fn parse_attr_value(&mut self) -> Result<String, String> {
        self.skip_ws();
        let quote = self
            .peek_char()
            .filter(|c| *c == '"' || *c == '\'')
            .ok_or_else(|| "XML 解析错误：属性值缺少引号".to_string())?;
        self.pos += quote.len_utf8();
        let start = self.pos;
        if let Some(end) = self.rest().find(quote) {
            let raw = &self.rest()[..end];
            self.pos += end + quote.len_utf8();
            Ok(decode_entities(raw))
        } else {
            let _ = start;
            Err("XML 解析错误：属性值引号未闭合".to_string())
        }
    }

    fn parse_element(&mut self, depth: usize) -> Result<XmlNode, String> {
        if depth > MAX_XML_DEPTH {
            return Err("XML 解析错误：嵌套深度超过上限".to_string());
        }
        if !self.starts_with("<") {
            return Err("XML 解析错误：预期 '<'".to_string());
        }
        self.pos += 1;
        let tag = self.read_name();
        if tag.is_empty() {
            return Err("XML 解析错误：空标签名".to_string());
        }

        let mut attrs = Vec::new();
        let mut self_closing = false;
        loop {
            self.skip_ws();
            if self.starts_with("/>") {
                self.pos += 2;
                self_closing = true;
                break;
            }
            if self.starts_with(">") {
                self.pos += 1;
                break;
            }
            if self.pos >= self.src.len() {
                return Err(format!("XML 解析错误：标签 <{tag}> 未闭合"));
            }
            let attr_name = self.read_name();
            if attr_name.is_empty() {
                return Err(format!("XML 解析错误：标签 <{tag}> 属性名非法"));
            }
            self.skip_ws();
            if self.starts_with("=") {
                self.pos += 1;
                let val = self.parse_attr_value()?;
                attrs.push((attr_name, val));
            } else {
                attrs.push((attr_name, String::new()));
            }
        }

        if self_closing {
            return Ok(XmlNode {
                tag,
                attrs,
                text: String::new(),
                children: Vec::new(),
            });
        }

        let mut text = String::new();
        let mut children = Vec::new();

        loop {
            if self.pos >= self.src.len() {
                return Err(format!("XML 解析错误：缺少闭合标签 </{tag}>"));
            }
            if self.starts_with("</") {
                self.pos += 2;
                let close_tag = self.read_name();
                self.skip_ws();
                if !self.starts_with(">") {
                    return Err(format!("XML 解析错误：闭合标签 </{close_tag}> 缺少 '>'"));
                }
                self.pos += 1;
                if close_tag != tag {
                    return Err(format!(
                        "XML 解析错误：标签不匹配，预期 </{tag}> 实际 </{close_tag}>"
                    ));
                }
                break;
            } else if self.starts_with("<![CDATA[") {
                self.pos += "<![CDATA[".len();
                if let Some(end) = self.rest().find("]]>") {
                    text.push_str(&self.rest()[..end]);
                    self.pos += end + 3;
                } else {
                    return Err("XML 解析错误：CDATA 未闭合".to_string());
                }
            } else if self.starts_with("<!--") {
                self.skip_until("-->")?;
            } else if self.starts_with("<?") {
                self.skip_until("?>")?;
            } else if self.starts_with("<") {
                children.push(self.parse_element(depth + 1)?);
            } else {
                let next_lt = self.rest().find('<').unwrap_or(self.rest().len());
                let chunk = &self.rest()[..next_lt];
                text.push_str(&decode_entities(chunk));
                self.pos += next_lt;
            }
        }

        Ok(XmlNode {
            tag,
            attrs,
            text,
            children,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_namespaced_xml_and_cdata() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
        <gpx version="1.1"><trk><name><![CDATA[秦岭 & 梁]]></name>
        <trkseg><trkpt lat="34.1" lon="108.9"><ele>1234.5</ele>
        <extensions><gpxtpx:TrackPointExtension><gpxtpx:hr>142</gpxtpx:hr></gpxtpx:TrackPointExtension></extensions>
        </trkpt></trkseg></trk></gpx>"#;
        let root = parse(xml).unwrap();
        assert_eq!(root.local_name(), "gpx");
        let name = root.find_descendant("name").unwrap();
        assert_eq!(name.text.trim(), "秦岭 & 梁");
        let hr = root.find_descendant("hr").unwrap();
        assert_eq!(hr.text.trim(), "142");
    }

    #[test]
    fn handles_malformed_xml_gracefully() {
        assert!(parse("").is_err());
        assert!(parse("<gpx><trk></gpx>").is_err());
        assert!(parse("<gpx attr='unclosed>").is_err());
    }
}
