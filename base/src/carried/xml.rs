//! A small XML tree that writes back what it read.
//!
//! The parts of an xlsx file IronCalc does not model are carried through as
//! text. When rows, columns or sheets change, the references inside them have
//! to move, so the text is read into this tree, changed and written again.
//! Prefixes, attribute order, comments and white space are kept, so a part
//! that holds no reference to the edited cells is written as it was read.

/// A node of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    Element(Element),
    /// Character data, without escapes.
    Text(String),
    CData(String),
    Comment(String),
    /// A processing instruction, as written between `<?` and `?>`.
    Instruction(String),
}

/// An element: its name as written (with its prefix), its attributes in
/// order, with values without escapes, and its children.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Element {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Node>,
}

impl Element {
    pub fn new(name: &str) -> Element {
        Element {
            name: name.to_string(),
            attributes: Vec::new(),
            children: Vec::new(),
        }
    }

    /// The name without its prefix.
    pub fn local(&self) -> &str {
        local(&self.name)
    }

    pub fn prefix(&self) -> Option<&str> {
        self.name.split_once(':').map(|(prefix, _)| prefix)
    }

    /// The value of the attribute written exactly `name`.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The value of the first attribute whose name without prefix is `name`.
    pub fn get_local(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| local(key) == name)
            .map(|(_, value)| value.as_str())
    }

    /// Sets the attribute written exactly `name`, keeping its place.
    pub fn set(&mut self, name: &str, value: &str) {
        match self.attributes.iter_mut().find(|(key, _)| key == name) {
            Some((_, old)) => *old = value.to_string(),
            None => self.attributes.push((name.to_string(), value.to_string())),
        }
    }

    pub fn remove(&mut self, name: &str) {
        self.attributes.retain(|(key, _)| key != name);
    }

    /// The child elements, in order.
    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|node| match node {
            Node::Element(element) => Some(element),
            _ => None,
        })
    }

    pub fn elements_mut(&mut self) -> impl Iterator<Item = &mut Element> {
        self.children.iter_mut().filter_map(|node| match node {
            Node::Element(element) => Some(element),
            _ => None,
        })
    }

    /// The first child element whose name without prefix is `name`.
    pub fn child(&self, name: &str) -> Option<&Element> {
        self.elements().find(|element| element.local() == name)
    }

    pub fn child_mut(&mut self, name: &str) -> Option<&mut Element> {
        self.elements_mut().find(|element| element.local() == name)
    }

    /// Keeps the child elements `keep` says yes to; other nodes stay.
    pub fn retain_elements(&mut self, mut keep: impl FnMut(&mut Element) -> bool) {
        self.children.retain_mut(|node| match node {
            Node::Element(element) => keep(element),
            _ => true,
        });
    }

    /// The text directly inside the element.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for node in &self.children {
            match node {
                Node::Text(part) | Node::CData(part) => text.push_str(part),
                _ => {}
            }
        }
        text
    }

    /// Replaces the text inside the element, which must hold no element.
    pub fn set_text(&mut self, text: &str) {
        self.children = vec![Node::Text(text.to_string())];
    }

    /// Calls `visit` on the element and every element below it, parents first.
    pub fn walk_mut(&mut self, visit: &mut impl FnMut(&mut Element)) {
        visit(self);
        for child in self.elements_mut() {
            child.walk_mut(visit);
        }
    }

    pub fn walk(&self, visit: &mut impl FnMut(&Element)) {
        visit(self);
        for child in self.elements() {
            child.walk(visit);
        }
    }

    /// The element written as XML.
    pub fn to_xml(&self) -> String {
        let mut out = String::new();
        write_element(self, &mut out);
        out
    }
}

/// The part of a name after its prefix.
pub fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, local)| local)
}

/// A document: what comes before the root element (the declaration and any
/// comments), the root, and what comes after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub before: Vec<Node>,
    pub root: Element,
    pub after: Vec<Node>,
}

impl Document {
    pub fn to_xml(&self) -> String {
        let mut out = String::new();
        for node in &self.before {
            write_node(node, &mut out);
        }
        write_element(&self.root, &mut out);
        for node in &self.after {
            write_node(node, &mut out);
        }
        out
    }
}

pub fn escape_text(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => out.push_str("&#13;"),
            _ => out.push(c),
        }
    }
}

pub fn escape_attribute(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            '\t' => out.push_str("&#9;"),
            _ => out.push(c),
        }
    }
}

fn write_node(node: &Node, out: &mut String) {
    match node {
        Node::Element(element) => write_element(element, out),
        Node::Text(text) => escape_text(text, out),
        Node::CData(text) => {
            out.push_str("<![CDATA[");
            out.push_str(text);
            out.push_str("]]>");
        }
        Node::Comment(text) => {
            out.push_str("<!--");
            out.push_str(text);
            out.push_str("-->");
        }
        Node::Instruction(text) => {
            out.push_str("<?");
            out.push_str(text);
            out.push_str("?>");
        }
    }
}

fn write_element(element: &Element, out: &mut String) {
    out.push('<');
    out.push_str(&element.name);
    for (key, value) in &element.attributes {
        out.push(' ');
        out.push_str(key);
        out.push_str("=\"");
        escape_attribute(value, out);
        out.push('"');
    }
    if element.children.is_empty() {
        out.push_str("/>");
        return;
    }
    out.push('>');
    for child in &element.children {
        write_node(child, out);
    }
    out.push_str("</");
    out.push_str(&element.name);
    out.push('>');
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

fn is_name_char(c: char) -> bool {
    !c.is_whitespace() && !matches!(c, '=' | '>' | '/' | '<' | '"' | '\'' | '?' | '!')
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn starts(&self, prefix: &str) -> bool {
        self.rest().starts_with(prefix)
    }

    fn take_until(&mut self, end: &str) -> Result<&'a str, String> {
        let rest = self.rest();
        let found = rest
            .find(end)
            .ok_or_else(|| format!("XML ends before '{end}'"))?;
        self.at += found + end.len();
        Ok(&rest[..found])
    }

    fn skip_space(&mut self) {
        let rest = self.rest();
        let trimmed = rest.trim_start();
        self.at += rest.len() - trimmed.len();
    }

    fn name(&mut self) -> Result<&'a str, String> {
        let rest = self.rest();
        let end = rest
            .char_indices()
            .find(|(_, c)| !is_name_char(*c))
            .map_or(rest.len(), |(index, _)| index);
        if end == 0 {
            return Err(format!("XML name expected at byte {}", self.at));
        }
        self.at += end;
        Ok(&rest[..end])
    }

    fn element(&mut self) -> Result<Element, String> {
        self.at += 1;
        let name = self.name()?.to_string();
        let mut element = Element::new(&name);
        loop {
            self.skip_space();
            if self.starts("/>") {
                self.at += 2;
                return Ok(element);
            }
            if self.starts(">") {
                self.at += 1;
                break;
            }
            let key = self.name()?.to_string();
            self.skip_space();
            if !self.starts("=") {
                return Err(format!("XML attribute '{key}' has no value"));
            }
            self.at += 1;
            self.skip_space();
            let quote = self
                .rest()
                .chars()
                .next()
                .filter(|c| *c == '"' || *c == '\'')
                .ok_or_else(|| format!("XML attribute '{key}' is not quoted"))?;
            self.at += 1;
            let raw = self.take_until(&quote.to_string())?;
            element
                .attributes
                .push((key, unescape(raw, true)?.to_string()));
        }
        element.children = self.content(Some(&name))?;
        Ok(element)
    }

    fn content(&mut self, closing: Option<&str>) -> Result<Vec<Node>, String> {
        let mut nodes = Vec::new();
        loop {
            if self.at >= self.text.len() {
                return match closing {
                    None => Ok(nodes),
                    Some(name) => Err(format!("XML element '{name}' is not closed")),
                };
            }
            if self.starts("</") {
                self.at += 2;
                let name = self.name()?;
                self.skip_space();
                if !self.starts(">") {
                    return Err("XML closing tag is not closed".to_string());
                }
                self.at += 1;
                if closing != Some(name) {
                    return Err(format!("XML closing tag '{name}' does not match"));
                }
                return Ok(nodes);
            }
            if self.starts("<!--") {
                self.at += 4;
                nodes.push(Node::Comment(self.take_until("-->")?.to_string()));
            } else if self.starts("<![CDATA[") {
                self.at += 9;
                nodes.push(Node::CData(self.take_until("]]>")?.to_string()));
            } else if self.starts("<?") {
                self.at += 2;
                nodes.push(Node::Instruction(self.take_until("?>")?.to_string()));
            } else if self.starts("<!") {
                self.take_until(">")?;
            } else if self.starts("<") {
                nodes.push(Node::Element(self.element()?));
            } else {
                let rest = self.rest();
                let end = rest.find('<').unwrap_or(rest.len());
                self.at += end;
                nodes.push(Node::Text(unescape(&rest[..end], false)?.to_string()));
            }
        }
    }
}

/// The text of `raw` with its entity and character references resolved. In
/// an attribute value, a line break or tab written as such reads as a space.
pub fn unescape(raw: &str, attribute: bool) -> Result<std::borrow::Cow<'_, str>, String> {
    if !raw.contains('&') && !(attribute && raw.contains(['\n', '\r', '\t'])) && !raw.contains('\r')
    {
        return Ok(std::borrow::Cow::Borrowed(raw));
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(c) = rest.chars().next() {
        if c == '&' {
            let end = rest
                .find(';')
                .ok_or_else(|| "XML reference is not closed".to_string())?;
            let entity = &rest[1..end];
            let resolved = match entity {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                _ => {
                    let number = if let Some(hex) = entity
                        .strip_prefix("#x")
                        .or_else(|| entity.strip_prefix("#X"))
                    {
                        u32::from_str_radix(hex, 16).ok()
                    } else if let Some(decimal) = entity.strip_prefix('#') {
                        decimal.parse::<u32>().ok()
                    } else {
                        None
                    };
                    number
                        .and_then(char::from_u32)
                        .ok_or_else(|| format!("unknown XML reference '&{entity};'"))?
                }
            };
            out.push(resolved);
            rest = &rest[end + 1..];
            continue;
        }
        if c == '\r' {
            out.push(if attribute { ' ' } else { '\n' });
            rest = &rest[1..];
            if rest.starts_with('\n') {
                rest = &rest[1..];
            }
            continue;
        }
        if attribute && (c == '\n' || c == '\t') {
            out.push(' ');
        } else {
            out.push(c);
        }
        rest = &rest[c.len_utf8()..];
    }
    Ok(std::borrow::Cow::Owned(out))
}

/// Reads a whole document.
pub fn parse_document(text: &str) -> Result<Document, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut reader = Reader { text, at: 0 };
    let nodes = reader.content(None)?;
    let mut before = Vec::new();
    let mut after = Vec::new();
    let mut root = None;
    for node in nodes {
        match node {
            Node::Element(element) if root.is_none() => root = Some(element),
            Node::Element(_) => return Err("XML document has two root elements".to_string()),
            Node::Text(text) if text.trim().is_empty() => {
                if root.is_none() {
                    before.push(Node::Text(text));
                } else {
                    after.push(Node::Text(text));
                }
            }
            Node::Text(_) | Node::CData(_) => {
                return Err("XML document has text outside its root".to_string())
            }
            other => {
                if root.is_none() {
                    before.push(other);
                } else {
                    after.push(other);
                }
            }
        }
    }
    let root = root.ok_or_else(|| "XML document has no root element".to_string())?;
    Ok(Document {
        before,
        root,
        after,
    })
}

/// Reads one element written on its own, such as a fragment of a worksheet.
pub fn parse_element(text: &str) -> Result<Element, String> {
    let document = parse_document(text)?;
    if document
        .before
        .iter()
        .chain(&document.after)
        .any(|node| !matches!(node, Node::Text(_)))
    {
        return Err("XML fragment holds more than one element".to_string());
    }
    Ok(document.root)
}
