//! A small XML tree that writes back what it read.
//!
//! The parts of an xlsx file IronCalc does not model are carried through as
//! text. When rows, columns or sheets change, the references inside them have
//! to move, so the text is read into this tree, changed and written again.
//! Prefixes, attribute order, comments and white space are kept, so a part
//! that holds no reference to the edited cells is written as it was read.

use std::ops::Range;
use std::sync::Arc;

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
    Doctype(String),
}

/// An element: its name as written (with its prefix), its attributes in
/// order, with values without escapes, and its children.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Element {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Node>,
    pub source: Source,
}

#[derive(Debug, Clone, Default)]
pub struct Source(Option<Arc<Spans>>);

impl PartialEq for Source {
    fn eq(&self, _: &Source) -> bool {
        true
    }
}

impl Eq for Source {}

#[derive(Debug)]
pub struct Spans {
    text: Arc<str>,
    name: String,
    start: usize,
    after_name: usize,
    attributes: Vec<AttributeSpan>,
    open_end: usize,
    content_start: Option<usize>,
    close: Option<Range<usize>>,
    end: usize,
    children: Vec<ChildSpan>,
}

#[derive(Debug)]
struct AttributeSpan {
    key: String,
    value: String,
    whole: Range<usize>,
    value_start: usize,
    quote: char,
}

#[derive(Debug)]
enum ChildSpan {
    Node(Range<usize>, Node),
    Element(Range<usize>),
}

impl Element {
    pub fn new(name: &str) -> Element {
        Element {
            name: name.to_string(),
            attributes: Vec::new(),
            children: Vec::new(),
            source: Source::default(),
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

    pub fn set_text(&mut self, text: &str) {
        let old: Vec<char> = self.text().chars().collect();
        let new: Vec<char> = text.chars().collect();
        if old == new {
            return;
        }
        let mut spans = Vec::new();
        let mut offset = 0;
        for (index, node) in self.children.iter().enumerate() {
            if let Node::Text(part) | Node::CData(part) = node {
                let length = part.chars().count();
                spans.push((index, offset..offset + length));
                offset += length;
            }
        }
        let Some((last, _)) = spans.last().cloned() else {
            self.children.push(Node::Text(text.to_string()));
            return;
        };
        let hunks = hunks(&old, &new);
        let homes: Vec<usize> = hunks
            .iter()
            .map(|hunk| {
                spans
                    .iter()
                    .find(|(_, span)| hunk.old.start < span.end)
                    .map_or(last, |(index, _)| *index)
            })
            .collect();
        for (index, span) in spans {
            let touched = hunks.iter().zip(&homes).any(|(hunk, home)| {
                *home == index || (hunk.old.start < span.end && hunk.old.end > span.start)
            });
            if !touched {
                continue;
            }
            let (Node::Text(part) | Node::CData(part)) = &mut self.children[index] else {
                continue;
            };
            let chars: Vec<char> = part.chars().collect();
            let mut next = String::new();
            let mut at = span.start;
            for (hunk, home) in hunks.iter().zip(&homes) {
                let from = hunk.old.start.clamp(span.start, span.end);
                if from > at {
                    next.extend(&chars[at - span.start..from - span.start]);
                    at = from;
                }
                if *home == index {
                    next.extend(&new[hunk.new.clone()]);
                }
                at = at.max(hunk.old.end.clamp(span.start, span.end));
            }
            next.extend(&chars[at - span.start..]);
            *part = next;
        }
    }

    pub fn is_blank(&self) -> bool {
        let spans = self.source.0.as_deref();
        let mut position = spans.and_then(|spans| spans.content_start).unwrap_or(0);
        self.children.iter().all(|node| {
            let Node::Text(value) = node else {
                return false;
            };
            let raw = spans.and_then(|spans| {
                spans.children.iter().find_map(|span| match span {
                    ChildSpan::Node(range, found) if range.start >= position && found == node => {
                        Some((range.end, &spans.text[range.clone()]))
                    }
                    _ => None,
                })
            });
            match raw {
                Some((end, raw)) => {
                    position = end;
                    raw.chars().all(is_xml_space)
                }
                None => value.chars().all(is_xml_space),
            }
        })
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

pub fn is_xml_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

pub fn is_xml_declaration(instruction: &str) -> bool {
    instruction
        .strip_prefix("xml")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(is_xml_space))
}

/// A namespace binding: the prefix (empty for the default namespace) and
/// the namespace.
pub type Binding = (String, String);

/// The namespace declarations among `attributes`.
pub fn declarations(attributes: &[(String, String)]) -> Vec<Binding> {
    attributes
        .iter()
        .filter_map(|(key, value)| {
            if key == "xmlns" {
                return Some((String::new(), value.clone()));
            }
            key.strip_prefix("xmlns:")
                .map(|prefix| (prefix.to_string(), value.clone()))
        })
        .collect()
}

/// The scope inside an element with `attributes` that sits in `outer`: its
/// own declarations win over the ones it inherits.
pub fn within(outer: &[Binding], attributes: &[(String, String)]) -> Vec<Binding> {
    let mut scope = declarations(attributes);
    for (prefix, namespace) in outer {
        if !scope.iter().any(|(known, _)| known == prefix) {
            scope.push((prefix.clone(), namespace.clone()));
        }
    }
    scope
}

fn bound<'a>(scope: &'a [Binding], prefix: &str) -> Option<&'a str> {
    scope
        .iter()
        .find(|(known, _)| known == prefix)
        .map(|(_, namespace)| namespace.as_str())
}

fn is_prefix(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|first| first.is_alphabetic() || first == '_')
        && chars.all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// Prefixes a value may name: each token of an `Ignorable` or
/// `MustUnderstand` list, and the prefix of every `prefix:name` token, as in
/// `xsi:type="dcterms:W3CDTF"`.
fn value_prefixes(key: &str, value: &str, used: &mut Vec<String>) {
    let lists_prefixes = matches!(local(key), "Ignorable" | "MustUnderstand");
    for token in value.split(is_xml_space).filter(|token| !token.is_empty()) {
        let prefix = if lists_prefixes {
            Some(token)
        } else {
            token.split_once(':').map(|(prefix, _)| prefix)
        };
        if let Some(prefix) = prefix.filter(|prefix| is_prefix(prefix)) {
            used.push(prefix.to_string());
        }
    }
}

const SCHEMA_INSTANCE: &str = "http://www.w3.org/2001/XMLSchema-instance";

fn uses(element: &Element, scope: &[Binding], declared: &[String], used: &mut Vec<String>) {
    let scope = within(scope, &element.attributes);
    let mut declared = declared.to_vec();
    declared.extend(
        declarations(&element.attributes)
            .into_iter()
            .map(|(prefix, _)| prefix),
    );
    let mut found = vec![element.prefix().unwrap_or("").to_string()];
    for (key, value) in &element.attributes {
        if key == "xmlns" || key.starts_with("xmlns:") {
            continue;
        }
        let prefix = key.split_once(':').map(|(prefix, _)| prefix);
        if let Some(prefix) = prefix {
            found.push(prefix.to_string());
        }
        value_prefixes(key, value, &mut found);
        let names_a_type = local(key) == "type"
            && prefix.and_then(|prefix| bound(&scope, prefix)) == Some(SCHEMA_INSTANCE);
        if names_a_type && !value.contains(':') {
            found.push(String::new());
        }
    }
    for node in &element.children {
        match node {
            Node::Element(child) => uses(child, &scope, &declared, used),
            Node::Text(text) | Node::CData(text) => value_prefixes("", text, &mut found),
            _ => {}
        }
    }
    for prefix in found {
        if prefix != "xml" && !declared.contains(&prefix) && !used.contains(&prefix) {
            used.push(prefix);
        }
    }
}

impl Element {
    /// The element ready to be written on its own into `destination`, the
    /// scope of the part that receives it, when it was read in `outer`: each
    /// prefix it uses, and the default namespace of an element without a
    /// prefix, is declared on it when `destination` does not bind it as
    /// `outer` did.
    pub fn in_context(&self, outer: &[Binding], destination: &[Binding]) -> Element {
        let mut used = Vec::new();
        uses(self, outer, &[], &mut used);
        let mut element = self.clone();
        for prefix in used {
            let (read, written) = (bound(outer, &prefix), bound(destination, &prefix));
            if prefix.is_empty() {
                let read = read.unwrap_or("");
                if read != written.unwrap_or("") {
                    element.set("xmlns", read);
                }
            } else if let Some(read) = read {
                if written != Some(read) {
                    element.set(&format!("xmlns:{prefix}"), read);
                }
            }
        }
        element
    }
}

fn common_ends(old: &[char], new: &[char]) -> (usize, usize) {
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let room = old.len().min(new.len()) - prefix;
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(room)
        .take_while(|(a, b)| a == b)
        .count();
    (prefix, suffix)
}

struct Hunk {
    old: Range<usize>,
    new: Range<usize>,
}

fn words(text: &[char]) -> Vec<Range<usize>> {
    let mut words = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let start = at;
        let c = text[at];
        at += 1;
        if c == '\'' || c == '"' {
            while at < text.len() {
                at += 1;
                if text[at - 1] == c {
                    if text.get(at) == Some(&c) {
                        at += 1;
                    } else {
                        break;
                    }
                }
            }
        } else if is_word_char(c) {
            while at < text.len() && is_word_char(text[at]) {
                at += 1;
            }
        }
        words.push(start..at);
    }
    words
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '$' | '_' | '.')
}

fn hunk(old: &[char], new: &[char], old_at: usize, new_at: usize) -> Option<Hunk> {
    if old == new {
        return None;
    }
    let (prefix, suffix) = common_ends(old, new);
    Some(Hunk {
        old: old_at + prefix..old_at + old.len() - suffix,
        new: new_at + prefix..new_at + new.len() - suffix,
    })
}

fn hunks(old: &[char], new: &[char]) -> Vec<Hunk> {
    let (old_words, new_words) = (words(old), words(new));
    if old_words.len() != new_words.len() {
        return hunk(old, new, 0, 0).into_iter().collect();
    }
    old_words
        .into_iter()
        .zip(new_words)
        .filter_map(|(a, b)| hunk(&old[a.clone()], &new[b.clone()], a.start, b.start))
        .collect()
}

fn raw_starts(raw: &str) -> Vec<usize> {
    let mut starts = Vec::new();
    let mut at = 0;
    while let Some(c) = raw[at..].chars().next() {
        starts.push(at);
        let reference = raw[at..].find(';').filter(|_| c == '&');
        match reference {
            Some(end)
                if !raw[at + 1..].starts_with('#') && !is_predefined(&raw[at + 1..at + end]) =>
            {
                starts.extend(
                    raw[at + 1..at + end]
                        .char_indices()
                        .map(|(index, _)| at + 1 + index),
                );
                starts.push(at + end);
                at += end + 1;
            }
            Some(end) => at += end + 1,
            None if c == '\r' && raw[at + 1..].starts_with('\n') => at += 2,
            None => at += c.len_utf8(),
        }
    }
    starts
}

fn is_predefined(entity: &str) -> bool {
    matches!(entity, "amp" | "lt" | "gt" | "quot" | "apos")
}

fn patched(
    raw: &str,
    old: &str,
    new: &str,
    attribute: bool,
    escape: impl Fn(&str, &mut String),
) -> Option<String> {
    let starts = raw_starts(raw);
    let old: Vec<char> = old.chars().collect();
    let new_chars: Vec<char> = new.chars().collect();
    if starts.len() != old.len() {
        return None;
    }
    let at = |unit: usize| starts.get(unit).copied().unwrap_or(raw.len());
    let mut out = String::new();
    let mut copied = 0;
    for hunk in hunks(&old, &new_chars) {
        out.push_str(&raw[at(copied)..at(hunk.old.start)]);
        let insert: String = new_chars[hunk.new].iter().collect();
        escape(&insert, &mut out);
        copied = hunk.old.end;
    }
    out.push_str(&raw[at(copied)..]);
    (unescape(&out, attribute).ok()?.as_ref() == new).then_some(out)
}

const ENTITY_START: char = '\u{ffff}';
const ENTITY_END: char = '\u{fffe}';

pub fn holds_entity(text: &str) -> bool {
    text.contains(ENTITY_START)
}

/// A document: what comes before the root element (the declaration and any
/// comments), the root, and what comes after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub before: Vec<Node>,
    pub root: Element,
    pub after: Vec<Node>,
    pub source: DocumentSource,
}

#[derive(Debug, Clone, Default)]
pub struct DocumentSource(Option<Arc<DocumentSpans>>);

impl PartialEq for DocumentSource {
    fn eq(&self, _: &DocumentSource) -> bool {
        true
    }
}

impl Eq for DocumentSource {}

#[derive(Debug)]
pub struct DocumentSpans {
    text: Arc<str>,
    byte_order_mark: bool,
    before: Vec<Node>,
    after: Vec<Node>,
    root: Range<usize>,
}

impl Document {
    pub fn to_xml(&self) -> String {
        let mut out = String::new();
        let spans = self.source.0.as_deref();
        match spans {
            Some(spans) if spans.byte_order_mark => out.push('\u{feff}'),
            _ => {}
        }
        match spans {
            Some(spans) if spans.before == self.before => {
                out.push_str(&spans.text[..spans.root.start]);
            }
            _ => {
                for node in &self.before {
                    write_node(node, &mut out);
                }
            }
        }
        write_element(&self.root, &mut out);
        match spans {
            Some(spans) if spans.after == self.after => {
                out.push_str(&spans.text[spans.root.end..]);
            }
            _ => {
                for node in &self.after {
                    write_node(node, &mut out);
                }
            }
        }
        out
    }
}

pub fn escape_text(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            ENTITY_START => out.push('&'),
            ENTITY_END => out.push(';'),
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => out.push_str("&#13;"),
            _ => out.push(c),
        }
    }
}

pub fn escape_attribute(text: &str, out: &mut String) {
    escape_quoted(text, '"', out);
}

fn escape_quoted(text: &str, quote: char, out: &mut String) {
    for c in text.chars() {
        match c {
            ENTITY_START => out.push('&'),
            ENTITY_END => out.push(';'),
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if quote == '"' => out.push_str("&quot;"),
            '\'' if quote == '\'' => out.push_str("&apos;"),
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
        Node::Doctype(text) => {
            out.push_str("<!");
            out.push_str(text);
            out.push('>');
        }
    }
}

fn write_element(element: &Element, out: &mut String) {
    if let Some(spans) = element.source.0.as_deref() {
        write_in_place(element, spans, out);
        return;
    }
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

fn write_in_place(element: &Element, spans: &Spans, out: &mut String) {
    let text = &*spans.text;
    let same_name = element.name == spans.name;
    let same_attributes = element.attributes.len() == spans.attributes.len()
        && element
            .attributes
            .iter()
            .zip(&spans.attributes)
            .all(|((key, value), span)| *key == span.key && *value == span.value);
    if same_name && same_attributes {
        out.push_str(&text[spans.start..spans.open_end]);
    } else {
        if same_name {
            out.push_str(&text[spans.start..spans.after_name]);
        } else {
            out.push('<');
            out.push_str(&element.name);
        }
        for (key, value) in &element.attributes {
            match spans.attributes.iter().find(|span| span.key == *key) {
                Some(span) if span.value == *value => out.push_str(&text[span.whole.clone()]),
                Some(span) => {
                    out.push_str(&text[span.whole.start..span.value_start]);
                    let raw = &text[span.value_start..span.whole.end - span.quote.len_utf8()];
                    let escape =
                        |part: &str, out: &mut String| escape_quoted(part, span.quote, out);
                    match patched(raw, &span.value, value, true, escape) {
                        Some(raw) => out.push_str(&raw),
                        None => escape_quoted(value, span.quote, out),
                    }
                    out.push(span.quote);
                }
                None => {
                    out.push(' ');
                    out.push_str(key);
                    out.push_str("=\"");
                    escape_attribute(value, out);
                    out.push('"');
                }
            }
        }
        let tail_start = spans
            .attributes
            .last()
            .map_or(spans.after_name, |span| span.whole.end);
        out.push_str(&text[tail_start..spans.open_end]);
    }
    let Some(content_start) = spans.content_start else {
        if element.children.is_empty() {
            out.push_str("/>");
            return;
        }
        out.push('>');
        write_children_in_place(element, spans, out);
        out.push_str("</");
        out.push_str(&element.name);
        out.push('>');
        return;
    };
    out.push_str(&text[spans.open_end..content_start]);
    write_children_in_place(element, spans, out);
    match &spans.close {
        Some(close) if same_name => out.push_str(&text[close.clone()]),
        _ => {
            out.push_str("</");
            out.push_str(&element.name);
            out.push('>');
        }
    }
}

fn write_children_in_place(element: &Element, spans: &Spans, out: &mut String) {
    let text = &*spans.text;
    let mut position = spans.content_start.unwrap_or(spans.end);
    for child in &element.children {
        match child {
            Node::Element(inner) => {
                if let Some(inner_spans) = inner.source.0.as_deref() {
                    if Arc::ptr_eq(&inner_spans.text, &spans.text) && inner_spans.end > position {
                        position = inner_spans.end;
                    }
                }
                write_element(inner, out);
            }
            other => {
                let found = spans.children.iter().find_map(|span| match span {
                    ChildSpan::Node(range, node) if range.start >= position && node == other => {
                        Some(range.clone())
                    }
                    _ => None,
                });
                let edited = match (found.is_none(), other) {
                    (true, Node::Text(value)) => {
                        spans.children.iter().find_map(|span| match span {
                            ChildSpan::Node(range, Node::Text(old)) if range.start >= position => {
                                Some((
                                    range.end,
                                    patched(&text[range.clone()], old, value, false, escape_text)?,
                                ))
                            }
                            _ => None,
                        })
                    }
                    _ => None,
                };
                match (found, edited) {
                    (Some(range), _) => {
                        out.push_str(&text[range.clone()]);
                        position = range.end;
                    }
                    (None, Some((end, raw))) => {
                        out.push_str(&raw);
                        position = end;
                    }
                    (None, None) => write_node(other, out),
                }
            }
        }
    }
}

struct Content {
    nodes: Vec<Node>,
    spans: Vec<ChildSpan>,
    close: Option<Range<usize>>,
}

struct Reader<'a> {
    text: &'a str,
    shared: Arc<str>,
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

    fn markup(&mut self) -> Result<&'a str, String> {
        let rest = self.rest();
        let mut depth = 0usize;
        let mut quote = None;
        let mut index = 0;
        while let Some(c) = rest[index..].chars().next() {
            let skip = match (quote, c) {
                (Some(open), _) if c == open => {
                    quote = None;
                    None
                }
                (Some(_), _) => None,
                (None, '"' | '\'') => {
                    quote = Some(c);
                    None
                }
                (None, '<') if depth > 0 && rest[index..].starts_with("<!--") => Some("-->"),
                (None, '<') if depth > 0 && rest[index..].starts_with("<?") => Some("?>"),
                (None, '[') => {
                    depth += 1;
                    None
                }
                (None, ']') => {
                    depth = depth.saturating_sub(1);
                    None
                }
                (None, '>') if depth == 0 => {
                    self.at += index + 1;
                    return Ok(&rest[..index]);
                }
                _ => None,
            };
            index += match skip {
                Some(end) => rest[index..]
                    .find(end)
                    .map(|found| found + end.len())
                    .ok_or_else(|| format!("XML ends before '{end}'"))?,
                None => c.len_utf8(),
            };
        }
        Err("XML declaration is not closed".to_string())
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
        let start = self.at;
        self.at += 1;
        let name = self.name()?.to_string();
        let after_name = self.at;
        let mut element = Element::new(&name);
        let mut attributes = Vec::new();
        let open_end;
        loop {
            let before_space = self.at;
            self.skip_space();
            if self.starts("/>") {
                open_end = self.at;
                self.at += 2;
                element.source = Source(Some(Arc::new(Spans {
                    text: self.shared.clone(),
                    name,
                    start,
                    after_name,
                    attributes,
                    open_end,
                    content_start: None,
                    close: None,
                    end: self.at,
                    children: Vec::new(),
                })));
                return Ok(element);
            }
            if self.starts(">") {
                open_end = self.at;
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
            let value_start = self.at;
            let raw = self.take_until(&quote.to_string())?;
            let value = unescape(raw, true)?.to_string();
            attributes.push(AttributeSpan {
                key: key.clone(),
                value: value.clone(),
                whole: before_space..self.at,
                value_start,
                quote,
            });
            element.attributes.push((key, value));
        }
        let content_start = self.at;
        let Content {
            nodes,
            spans,
            close,
        } = self.content(Some(&name))?;
        element.children = nodes;
        element.source = Source(Some(Arc::new(Spans {
            text: self.shared.clone(),
            name,
            start,
            after_name,
            attributes,
            open_end,
            content_start: Some(content_start),
            close,
            end: self.at,
            children: spans,
        })));
        Ok(element)
    }

    fn content(&mut self, closing: Option<&str>) -> Result<Content, String> {
        let mut nodes = Vec::new();
        let mut spans = Vec::new();
        loop {
            if self.at >= self.text.len() {
                return match closing {
                    None => Ok(Content {
                        nodes,
                        spans,
                        close: None,
                    }),
                    Some(name) => Err(format!("XML element '{name}' is not closed")),
                };
            }
            let start = self.at;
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
                return Ok(Content {
                    nodes,
                    spans,
                    close: Some(start..self.at),
                });
            }
            let node = if self.starts("<!--") {
                self.at += 4;
                Node::Comment(self.take_until("-->")?.to_string())
            } else if self.starts("<![CDATA[") {
                self.at += 9;
                Node::CData(self.take_until("]]>")?.to_string())
            } else if self.starts("<?") {
                self.at += 2;
                Node::Instruction(self.take_until("?>")?.to_string())
            } else if self.starts("<!") {
                self.at += 2;
                Node::Doctype(self.markup()?.to_string())
            } else if self.starts("<") {
                let element = self.element()?;
                spans.push(ChildSpan::Element(start..self.at));
                nodes.push(Node::Element(element));
                continue;
            } else {
                let rest = self.rest();
                let end = rest.find('<').unwrap_or(rest.len());
                self.at += end;
                Node::Text(unescape(&rest[..end], false)?.to_string())
            };
            spans.push(ChildSpan::Node(start..self.at, node.clone()));
            nodes.push(node);
        }
    }
}

/// The text of `raw` with its entity and character references resolved. In
/// an attribute value, a line break or tab written as such reads as a space.
pub fn unescape(raw: &str, attribute: bool) -> Result<std::borrow::Cow<'_, str>, String> {
    if raw.contains([ENTITY_START, ENTITY_END]) {
        return Err("XML holds a character it cannot".to_string());
    }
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
                _ if !entity.starts_with('#') => {
                    if entity.is_empty() || !entity.chars().all(|c| is_name_char(c) && c != '&') {
                        return Err(format!("XML reference '&{entity};' is not a name"));
                    }
                    out.push(ENTITY_START);
                    out.push_str(entity);
                    out.push(ENTITY_END);
                    rest = &rest[end + 1..];
                    continue;
                }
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
                        .filter(|c| !matches!(*c, ENTITY_START | ENTITY_END))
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
    let stripped = text.strip_prefix('\u{feff}');
    let byte_order_mark = stripped.is_some();
    let text = stripped.unwrap_or(text);
    let shared: Arc<str> = Arc::from(text);
    let mut reader = Reader {
        text,
        shared: shared.clone(),
        at: 0,
    };
    let Content { nodes, spans, .. } = reader.content(None)?;
    let mut before = Vec::new();
    let mut after = Vec::new();
    let mut root = None;
    let mut root_range = None;
    for (node, span) in nodes.into_iter().zip(spans) {
        match node {
            Node::Element(element) if root.is_none() => {
                if let ChildSpan::Element(range) = span {
                    root_range = Some(range);
                }
                root = Some(element);
            }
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
    let source = DocumentSource(root_range.map(|range| {
        Arc::new(DocumentSpans {
            text: shared,
            byte_order_mark,
            before: before.clone(),
            after: after.clone(),
            root: range,
        })
    }));
    Ok(Document {
        before,
        root,
        after,
        source,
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
