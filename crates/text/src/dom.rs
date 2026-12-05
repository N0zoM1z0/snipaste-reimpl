//! A lenient HTML parser for clipboard fragments: elements, attributes and
//! text; comments, `<head>`, `<script>`, `<style>` and processing
//! instructions are dropped; void elements and the usual implied end tags
//! (`p`, `li`, `td`, `tr`, …) are handled; stray end tags are ignored.

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Element(Element),
    Text(String),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Element {
    /// Lower-case tag name.
    pub tag: String,
    /// Lower-case names, decoded values.
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
}

impl Element {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

const VOID: &[&str] = &["br", "img", "hr", "meta", "link", "input", "col", "area", "base", "wbr", "source", "embed", "param", "track"];
const SKIP: &[&str] = &["script", "style", "head", "title", "noscript", "template", "xml"];

/// Whether an open `open` element ends when `incoming` starts.
fn implied_end(open: &str, incoming: &str) -> bool {
    const BLOCKS: &[&str] = &[
        "p", "div", "ul", "ol", "table", "h1", "h2", "h3", "h4", "h5", "h6", "pre", "blockquote", "hr", "dl", "section", "article", "header", "footer", "form",
    ];
    match open {
        "p" => BLOCKS.contains(&incoming) || incoming == "li",
        "li" => incoming == "li",
        "dt" | "dd" => matches!(incoming, "dt" | "dd"),
        "td" | "th" => matches!(incoming, "td" | "th" | "tr" | "tbody" | "thead" | "tfoot"),
        "tr" => matches!(incoming, "tr" | "tbody" | "thead" | "tfoot"),
        "thead" | "tbody" | "tfoot" => matches!(incoming, "tbody" | "thead" | "tfoot"),
        "option" => incoming == "option",
        _ => false,
    }
}

/// Parses a document or fragment into a root element (tag `#root`).
pub fn parse(html: &str) -> Element {
    // The clipboard's "HTML Format" carries a header; keep the fragment,
    // and the document's style sheets.
    let full = html;
    let html = match (html.find("<!--StartFragment-->"), html.find("<!--EndFragment-->")) {
        (Some(a), Some(b)) if b > a => &html[a + 20..b],
        _ => html,
    };
    let mut sheets = Vec::new();
    if html.len() != full.len() {
        let lower = full.to_ascii_lowercase();
        let mut at = 0;
        while let Some(k) = lower[at..].find("<style") {
            let open = at + k;
            let Some(gt) = lower[open..].find('>') else { break };
            let body = open + gt + 1;
            let end = lower[body..].find("</style").map_or(full.len(), |e| body + e);
            sheets.push(("#style".to_string(), full[body..end].to_string()));
            at = end;
        }
    }
    let mut stack: Vec<Element> = vec![Element { tag: "#root".into(), attrs: sheets, ..Default::default() }];
    let bytes = html.as_bytes();
    let mut i = 0;
    let mut text_start = 0;
    let flush_text = |stack: &mut Vec<Element>, s: &str| {
        if !s.is_empty() {
            let t = decode_entities(s);
            let top = stack.last_mut().unwrap();
            if let Some(Node::Text(prev)) = top.children.last_mut() {
                prev.push_str(&t);
            } else {
                top.children.push(Node::Text(t));
            }
        }
    };
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &html[i..];
        // Comments, doctype, CDATA, processing instructions.
        if rest.starts_with("<!--") {
            flush_text(&mut stack, &html[text_start..i]);
            i += rest.find("-->").map_or(rest.len(), |e| e + 3);
            text_start = i;
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            flush_text(&mut stack, &html[text_start..i]);
            i += rest.find('>').map_or(rest.len(), |e| e + 1);
            text_start = i;
            continue;
        }
        let closing = rest.starts_with("</");
        let name_start = if closing { 2 } else { 1 };
        let name_len = rest[name_start..].find(|c: char| !(c.is_ascii_alphanumeric() || c == ':' || c == '-')).unwrap_or(rest.len() - name_start);
        if name_len == 0 {
            // A '<' that does not start a tag is text.
            i += 1;
            continue;
        }
        flush_text(&mut stack, &html[text_start..i]);
        let name = rest[name_start..name_start + name_len].to_ascii_lowercase();
        let name = name.rsplit(':').next().unwrap_or(&name).to_string(); // o:p → p
        let (attrs, consumed, self_closing) = parse_attrs(&rest[name_start + name_len..]);
        i += name_start + name_len + consumed;
        text_start = i;
        if closing {
            if let Some(pos) = stack.iter().rposition(|e| e.tag == name) {
                if pos > 0 {
                    while stack.len() > pos {
                        let done = stack.pop().unwrap();
                        stack.last_mut().unwrap().children.push(Node::Element(done));
                    }
                }
            }
            continue;
        }
        if SKIP.contains(&name.as_str()) {
            // Skip to the matching end tag; style sheets are kept on the root.
            let close = format!("</{name}");
            let lower = html[i..].to_ascii_lowercase();
            let end = lower.find(&close).map_or(html.len(), |k| i + k);
            if name == "style" {
                stack[0].attrs.push(("#style".into(), html[i..end].to_string()));
            }
            i = if end < html.len() { end + html[end..].find('>').map_or(html.len() - end, |e| e + 1) } else { html.len() };
            text_start = i;
            continue;
        }
        while stack.len() > 1 && implied_end(&stack.last().unwrap().tag, &name) {
            let done = stack.pop().unwrap();
            stack.last_mut().unwrap().children.push(Node::Element(done));
        }
        let el = Element { tag: name.clone(), attrs, children: Vec::new() };
        if VOID.contains(&name.as_str()) || self_closing {
            stack.last_mut().unwrap().children.push(Node::Element(el));
        } else {
            stack.push(el);
        }
    }
    flush_text(&mut stack, &html[text_start..]);
    while stack.len() > 1 {
        let done = stack.pop().unwrap();
        stack.last_mut().unwrap().children.push(Node::Element(done));
    }
    stack.pop().unwrap()
}

/// Attributes up to and including the tag's `>`: (attributes, bytes consumed, `/>`).
fn parse_attrs(s: &str) -> (Vec<(String, String)>, usize, bool) {
    let b = s.as_bytes();
    let mut i = 0;
    let mut attrs = Vec::new();
    loop {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            if b[i] == b'/' && b.get(i + 1) == Some(&b'>') {
                return (attrs, i + 2, true);
            }
            i += 1;
        }
        if i >= b.len() {
            return (attrs, i, false);
        }
        if b[i] == b'>' {
            return (attrs, i + 1, false);
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'>' | b'/') {
            i += 1;
        }
        let name = s[start..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                let vs = i + 1;
                let ve = s[vs..].find(q as char).map_or(s.len(), |e| vs + e);
                value = decode_entities(&s[vs..ve]);
                i = (ve + 1).min(s.len());
            } else {
                let vs = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                    i += 1;
                }
                value = decode_entities(&s[vs..i]);
            }
        }
        if !name.is_empty() {
            attrs.push((name, value));
        }
    }
}

/// Character references: named (common ones), decimal and hexadecimal.
pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(e) = tail.find(';').filter(|&e| e <= 12) else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let ent = &tail[1..e];
        let ch = match ent {
            "nbsp" => Some('\u{a0}'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "copy" => Some('©'),
            "reg" => Some('®'),
            "trade" => Some('™'),
            "hellip" => Some('…'),
            "mdash" => Some('—'),
            "ndash" => Some('–'),
            "lsquo" => Some('‘'),
            "rsquo" => Some('’'),
            "ldquo" => Some('“'),
            "rdquo" => Some('”'),
            "bull" => Some('•'),
            "middot" => Some('·'),
            "times" => Some('×'),
            "deg" => Some('°'),
            "euro" => Some('€'),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &tail[e + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(e: &Element) -> Vec<String> {
        e.children.iter().filter_map(|n| if let Node::Element(e) = n { Some(e.tag.clone()) } else { None }).collect()
    }

    #[test]
    fn parses_fragments_leniently() {
        let doc = parse("Version:0.9\r\n<html><body><!--StartFragment--><p class=x>One <b>two</B><p>Three<br>four &amp; &#x4E2D;<!--EndFragment--></body></html>");
        assert_eq!(tags(&doc), ["p", "p"], "the second <p> closes the first");
        let Node::Element(p2) = &doc.children[1] else { panic!() };
        assert_eq!(tags(p2), ["br"]);
        assert_eq!(p2.children[0], Node::Text("Three".into()));
        assert_eq!(p2.children[2], Node::Text("four & 中".into()));
        let Node::Element(p1) = &doc.children[0] else { panic!() };
        assert_eq!(p1.attr("class"), Some("x"));
        assert_eq!(tags(p1), ["b"]);
    }

    #[test]
    fn lists_tables_and_skipped_content() {
        let doc = parse("<style>p{}</style><ul><li>a<li>b</ul><table><tr><td>1<td>2<tr><td>3</table><script>x<y</script><o:p></o:p>x < y");
        assert_eq!(tags(&doc), ["ul", "table", "p"]);
        let Node::Element(ul) = &doc.children[0] else { panic!() };
        assert_eq!(tags(ul), ["li", "li"]);
        let Node::Element(table) = &doc.children[1] else { panic!() };
        assert_eq!(tags(table), ["tr", "tr"]);
        let Node::Element(tr) = &table.children[0] else { panic!() };
        assert_eq!(tags(tr), ["td", "td"]);
        assert_eq!(doc.children.last(), Some(&Node::Text("x < y".into())));
    }

    #[test]
    fn attributes() {
        let doc = parse(r#"<a href='u?a=1&amp;b=2' title=plain data-x="q &quot;r&quot;" hidden><img src="data:x" /></a>"#);
        let Node::Element(a) = &doc.children[0] else { panic!() };
        assert_eq!(a.attr("href"), Some("u?a=1&b=2"));
        assert_eq!(a.attr("title"), Some("plain"));
        assert_eq!(a.attr("data-x"), Some("q \"r\""));
        assert_eq!(a.attr("hidden"), Some(""));
        assert_eq!(tags(a), ["img"]);
    }
}
