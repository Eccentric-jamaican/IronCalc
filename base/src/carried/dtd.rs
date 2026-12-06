//! Checking a carried XML document against the DTD of its DOCTYPE.
//!
//! A custom XML item may declare its own document type. When an edit moves
//! or removes a binding in such an item, the item must stay valid against
//! that DTD (see `moves.rs`), so the declarations of the internal subset are
//! read here and the document is checked the way a validating parser checks
//! it: element content, attribute types and defaults, IDs and IDREFs.
//!
//! A document whose DTD is not all in its internal subset (an external
//! subset or a parameter entity reference) or that holds a reference to an
//! entity the tree keeps opaque cannot be checked here, and is `Unknown`.

use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap};

use super::xml::{holds_entity, is_xml_space, Document, Element, Node};

/// What the check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Validity {
    Valid,
    Invalid,
    /// The document has no DOCTYPE.
    Untyped,
    /// Some declarations or entities are out of reach.
    Unknown,
}

#[derive(Debug, Clone)]
enum Content {
    Empty,
    Any,
    /// `(#PCDATA | a | b)*`: the element names allowed among the text.
    Mixed(Vec<String>),
    Children(Particle),
}

#[derive(Debug, Clone, Copy)]
enum Repeat {
    One,
    Optional,
    Many,
    OneOrMore,
}

#[derive(Debug, Clone)]
enum Particle {
    Name(String, Repeat),
    Sequence(Vec<Particle>, Repeat),
    Choice(Vec<Particle>, Repeat),
}

#[derive(Debug, Clone)]
enum Kind {
    Text,
    Id,
    IdRef,
    IdRefs,
    Entity,
    Entities,
    Token,
    Tokens,
    Listed(Vec<String>),
}

#[derive(Debug, Clone)]
enum Default {
    Required,
    Implied,
    Fixed(String),
    Value(String),
}

#[derive(Debug, Clone)]
struct Attribute {
    name: String,
    kind: Kind,
    default: Default,
}

#[derive(Debug, Default)]
struct Dtd {
    root: String,
    elements: HashMap<String, Content>,
    attributes: HashMap<String, Vec<Attribute>>,
    unparsed: BTreeSet<String>,
    /// A declaration breaks a validity constraint of the DTD itself, so no
    /// document is valid against it.
    faulty: bool,
}

struct Text<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Text<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn space(&mut self) -> bool {
        let before = self.at;
        let rest = self.rest();
        self.at += rest.len() - rest.trim_start_matches(is_xml_space).len();
        self.at > before
    }

    fn eat(&mut self, literal: &str) -> bool {
        if self.rest().starts_with(literal) {
            self.at += literal.len();
            return true;
        }
        false
    }

    fn name(&mut self) -> Option<String> {
        let rest = self.rest();
        let length = rest
            .char_indices()
            .find(|(_, c)| !is_name_char(*c))
            .map_or(rest.len(), |(index, _)| index);
        if length == 0 {
            return None;
        }
        self.at += length;
        Some(rest[..length].to_string())
    }

    fn quoted(&mut self) -> Option<String> {
        let quote = self
            .rest()
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\''))?;
        let rest = &self.rest()[1..];
        let end = rest.find(quote)?;
        self.at += end + 2;
        Some(rest[..end].to_string())
    }

    fn skip_past(&mut self, literal: &str) -> Option<()> {
        let end = self.rest().find(literal)?;
        self.at += end + literal.len();
        Some(())
    }
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | ':' | '-' | '.' | '\u{b7}')
}

fn is_name(text: &str) -> bool {
    text.chars()
        .next()
        .is_some_and(|first| first.is_alphabetic() || matches!(first, '_' | ':'))
        && text.chars().all(is_name_char)
}

fn is_token(text: &str) -> bool {
    !text.is_empty() && text.chars().all(is_name_char)
}

fn repeat(text: &mut Text) -> Repeat {
    if text.eat("?") {
        Repeat::Optional
    } else if text.eat("*") {
        Repeat::Many
    } else if text.eat("+") {
        Repeat::OneOrMore
    } else {
        Repeat::One
    }
}

fn particle(text: &mut Text) -> Option<Particle> {
    if !text.eat("(") {
        let name = text.name()?;
        return Some(Particle::Name(name, repeat(text)));
    }
    let mut items = Vec::new();
    let mut separator = None;
    loop {
        text.space();
        items.push(particle(text)?);
        text.space();
        if text.eat(")") {
            break;
        }
        let found = if text.eat(",") {
            ','
        } else if text.eat("|") {
            '|'
        } else {
            return None;
        };
        if separator.is_some_and(|known| known != found) {
            return None;
        }
        separator = Some(found);
    }
    let how = repeat(text);
    Some(match separator {
        Some('|') => Particle::Choice(items, how),
        _ => Particle::Sequence(items, how),
    })
}

fn content(text: &mut Text) -> Option<Content> {
    if text.eat("EMPTY") {
        return Some(Content::Empty);
    }
    if text.eat("ANY") {
        return Some(Content::Any);
    }
    let start = text.at;
    if text.eat("(") {
        text.space();
        if text.eat("#PCDATA") {
            let mut names = Vec::new();
            loop {
                text.space();
                if text.eat(")") {
                    break;
                }
                if !text.eat("|") {
                    return None;
                }
                text.space();
                names.push(text.name()?);
            }
            text.eat("*");
            return Some(Content::Mixed(names));
        }
        text.at = start;
    }
    particle(text).map(Content::Children)
}

fn kind(text: &mut Text) -> Option<Kind> {
    let listed = |text: &mut Text| -> Option<Vec<String>> {
        text.space();
        if !text.eat("(") {
            return None;
        }
        let mut values = Vec::new();
        loop {
            text.space();
            values.push(text.name()?);
            text.space();
            if text.eat(")") {
                return Some(values);
            }
            if !text.eat("|") {
                return None;
            }
        }
    };
    for (word, found) in [
        ("CDATA", Kind::Text),
        ("IDREFS", Kind::IdRefs),
        ("IDREF", Kind::IdRef),
        ("ID", Kind::Id),
        ("ENTITIES", Kind::Entities),
        ("ENTITY", Kind::Entity),
        ("NMTOKENS", Kind::Tokens),
        ("NMTOKEN", Kind::Token),
    ] {
        if text.eat(word) {
            return Some(found);
        }
    }
    if text.eat("NOTATION") {
        return listed(text).map(Kind::Listed);
    }
    listed(text).map(Kind::Listed)
}

fn default(text: &mut Text) -> Option<Default> {
    if text.eat("#REQUIRED") {
        return Some(Default::Required);
    }
    if text.eat("#IMPLIED") {
        return Some(Default::Implied);
    }
    if text.eat("#FIXED") {
        text.space();
        return text.quoted().map(Default::Fixed);
    }
    text.quoted().map(Default::Value)
}

/// The text of a declaration up to its closing `>`, skipping quoted values.
fn declaration<'a>(text: &mut Text<'a>) -> Option<&'a str> {
    let start = text.at;
    let mut quote = None;
    for (index, c) in text.rest().char_indices() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if matches!(c, '"' | '\'') => quote = Some(c),
            None if c == '>' => {
                let body = &text.text[start..start + index];
                text.at = start + index + 1;
                return Some(body);
            }
            None => {}
        }
    }
    None
}

fn without_quotes(body: &str) -> String {
    let mut out = String::new();
    let mut quote = None;
    for c in body.chars() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if matches!(c, '"' | '\'') => quote = Some(c),
            None => out.push(c),
        }
    }
    out
}

/// Reads the DOCTYPE; `None` when it reaches outside its internal subset or
/// cannot be read.
fn read(doctype: &str) -> Option<Dtd> {
    let mut text = Text {
        text: doctype,
        at: 0,
    };
    if !text.eat("DOCTYPE") || !text.space() {
        return None;
    }
    let mut dtd = Dtd {
        root: text.name()?,
        ..Dtd::default()
    };
    text.space();
    if text.rest().starts_with("SYSTEM") || text.rest().starts_with("PUBLIC") {
        return None;
    }
    if !text.eat("[") {
        return text
            .rest()
            .trim_matches(is_xml_space)
            .is_empty()
            .then_some(dtd);
    }
    loop {
        text.space();
        if text.eat("]") {
            break;
        }
        if text.eat("<!--") {
            text.skip_past("-->")?;
        } else if text.eat("<?") {
            text.skip_past("?>")?;
        } else if text.eat("<!ELEMENT") {
            let body = declaration(&mut text)?;
            if body.contains('%') {
                return None;
            }
            let mut inner = Text { text: body, at: 0 };
            inner.space();
            let name = inner.name()?;
            inner.space();
            let found = content(&mut inner)?;
            match dtd.elements.entry(name) {
                Entry::Occupied(_) => dtd.faulty = true,
                Entry::Vacant(slot) => {
                    slot.insert(found);
                }
            }
        } else if text.eat("<!ATTLIST") {
            let body = declaration(&mut text)?;
            if without_quotes(body).contains('%') {
                return None;
            }
            let mut inner = Text { text: body, at: 0 };
            inner.space();
            let element = inner.name()?;
            let list = dtd.attributes.entry(element).or_default();
            loop {
                inner.space();
                if inner.rest().is_empty() {
                    break;
                }
                let name = inner.name()?;
                inner.space();
                let kind = kind(&mut inner)?;
                inner.space();
                let default = default(&mut inner)?;
                if !list.iter().any(|known| known.name == name) {
                    let second_id = matches!(kind, Kind::Id)
                        && list.iter().any(|known| matches!(known.kind, Kind::Id));
                    if second_id || !default_fits(&kind, &default) {
                        dtd.faulty = true;
                    }
                    list.push(Attribute {
                        name,
                        kind,
                        default,
                    });
                }
            }
        } else if text.eat("<!ENTITY") {
            let body = declaration(&mut text)?;
            let mut inner = Text { text: body, at: 0 };
            inner.space();
            if inner.eat("%") {
                continue;
            }
            let name = inner.name()?;
            if without_quotes(body).contains("NDATA") {
                dtd.unparsed.insert(name);
            }
        } else if text.eat("<!NOTATION") {
            declaration(&mut text)?;
        } else {
            return None;
        }
    }
    Some(dtd)
}

/// Whether an attribute's declared default meets the constraints of its type:
/// an ID has no default value, and a default value is a value of the type.
fn default_fits(kind: &Kind, default: &Default) -> bool {
    let value = match default {
        Default::Required | Default::Implied => return true,
        Default::Fixed(value) | Default::Value(value) => value,
    };
    let token = normalized(value);
    let tokens: Vec<&str> = token.split(' ').collect();
    match kind {
        Kind::Text => true,
        Kind::Id => false,
        Kind::IdRef | Kind::Entity => is_name(&token),
        Kind::IdRefs | Kind::Entities => tokens.iter().all(|token| is_name(token)),
        Kind::Token => is_token(&token),
        Kind::Tokens => tokens.iter().all(|token| is_token(token)),
        Kind::Listed(values) => values.contains(&token),
    }
}

fn last_start(skip: &[bool], at: usize) -> usize {
    (at..skip.len())
        .find(|index| !skip[*index])
        .unwrap_or(skip.len())
}

fn once(particle: &Particle, names: &[&str], skip: &[bool], at: usize) -> BTreeSet<usize> {
    match particle {
        Particle::Name(name, _) => (at..=last_start(skip, at))
            .filter(|start| names.get(*start) == Some(&name.as_str()))
            .map(|start| start + 1)
            .collect(),
        Particle::Sequence(items, _) => {
            let mut reached = BTreeSet::from([at]);
            for item in items {
                reached = reached
                    .into_iter()
                    .flat_map(|start| ends(item, names, skip, start))
                    .collect();
            }
            reached
        }
        Particle::Choice(items, _) => items
            .iter()
            .flat_map(|item| ends(item, names, skip, at))
            .collect(),
    }
}

fn ends(particle: &Particle, names: &[&str], skip: &[bool], from: usize) -> BTreeSet<usize> {
    let how = match particle {
        Particle::Name(_, how) | Particle::Sequence(_, how) | Particle::Choice(_, how) => *how,
    };
    let repeated = |start: BTreeSet<usize>| {
        let mut reached = start.clone();
        let mut fresh = start;
        while !fresh.is_empty() {
            let next: BTreeSet<usize> = fresh
                .iter()
                .flat_map(|at| once(particle, names, skip, *at))
                .collect();
            fresh = next.difference(&reached).copied().collect();
            reached.extend(fresh.iter().copied());
        }
        reached
    };
    match how {
        Repeat::One => once(particle, names, skip, from),
        Repeat::Optional => {
            let mut reached = once(particle, names, skip, from);
            reached.insert(from);
            reached
        }
        Repeat::Many => repeated(BTreeSet::from([from])),
        Repeat::OneOrMore => repeated(once(particle, names, skip, from)),
    }
}

fn matches_all(particle: &Particle, names: &[&str], skip: &[bool]) -> bool {
    ends(particle, names, skip, 0)
        .into_iter()
        .any(|end| last_start(skip, end) == names.len())
}

fn normalized(value: &str) -> String {
    value
        .split(is_xml_space)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Here,
    Maybe,
    Gone,
}

fn holds_opaque_text(element: &Element) -> bool {
    element.children.iter().any(|node| match node {
        Node::Text(text) | Node::CData(text) => holds_entity(text),
        _ => false,
    })
}

fn content_fits(declared: &Content, element: &Element, presence: &[Presence]) -> Option<bool> {
    let mut names = Vec::new();
    let mut skip = Vec::new();
    let mut position = 0;
    let mut only_elements = true;
    let mut only_space = true;
    for node in &element.children {
        match node {
            Node::Element(child) => {
                let here = presence.get(position).copied().unwrap_or(Presence::Here);
                position += 1;
                if here != Presence::Gone {
                    names.push(child.name.as_str());
                    skip.push(here == Presence::Maybe);
                }
            }
            Node::Text(text) => {
                only_elements = only_elements && text.is_empty();
                only_space = only_space && text.chars().all(is_xml_space);
            }
            Node::CData(_) => {
                only_elements = false;
                only_space = false;
            }
            _ => only_elements = false,
        }
    }
    match declared {
        Content::Empty => Some(only_elements && skip.iter().all(|maybe| *maybe)),
        Content::Any => Some(true),
        _ if holds_opaque_text(element) => None,
        Content::Mixed(allowed) => Some(
            names
                .iter()
                .zip(&skip)
                .all(|(name, maybe)| *maybe || allowed.iter().any(|known| known == name)),
        ),
        Content::Children(particle) => Some(only_space && matches_all(particle, &names, &skip)),
    }
}

struct Check<'a> {
    dtd: &'a Dtd,
    ids: BTreeSet<String>,
    references: Vec<String>,
    invalid: bool,
    unknown: bool,
    ids_complete: bool,
}

impl<'a> Check<'a> {
    fn new(dtd: &'a Dtd) -> Check<'a> {
        Check {
            dtd,
            ids: BTreeSet::new(),
            references: Vec::new(),
            invalid: false,
            unknown: false,
            ids_complete: true,
        }
    }

    fn element(
        &mut self,
        element: &Element,
        presence: &[Presence],
        skip: &dyn Fn(&Element) -> bool,
    ) {
        let Some(declared) = self.dtd.elements.get(&element.name) else {
            self.invalid = true;
            return;
        };
        match content_fits(declared, element, presence) {
            Some(true) => {}
            Some(false) => self.invalid = true,
            None => {
                self.unknown = true;
                self.ids_complete = false;
            }
        }
        let empty = Vec::new();
        let declared = self.dtd.attributes.get(&element.name).unwrap_or(&empty);
        for (key, value) in &element.attributes {
            let Some(attribute) = declared.iter().find(|attribute| attribute.name == *key) else {
                self.invalid = true;
                continue;
            };
            if holds_entity(value) {
                self.unknown = true;
                if matches!(attribute.kind, Kind::Id) {
                    self.ids_complete = false;
                }
                continue;
            }
            self.value(attribute, value);
        }
        for attribute in declared {
            if matches!(attribute.default, Default::Required)
                && element.get(&attribute.name).is_none()
            {
                self.invalid = true;
            }
        }
        for (position, child) in element.elements().enumerate() {
            let here = presence.get(position).copied().unwrap_or(Presence::Here);
            if here == Presence::Here && !skip(child) {
                self.element(child, &[], skip);
            }
        }
    }

    fn value(&mut self, attribute: &Attribute, value: &str) {
        let token = normalized(value);
        let value = match attribute.kind {
            Kind::Text => value.to_string(),
            _ => token,
        };
        if let Default::Fixed(fixed) = &attribute.default {
            let fixed = match attribute.kind {
                Kind::Text => fixed.clone(),
                _ => normalized(fixed),
            };
            if value != fixed {
                self.invalid = true;
            }
        }
        let tokens: Vec<&str> = value.split(' ').collect();
        let fits = match &attribute.kind {
            Kind::Text => true,
            Kind::Id => {
                let fresh = self.ids.insert(value.clone());
                fresh && is_name(&value)
            }
            Kind::IdRef => {
                self.references.push(value.clone());
                is_name(&value)
            }
            Kind::IdRefs => {
                self.references
                    .extend(tokens.iter().map(|token| token.to_string()));
                tokens.iter().all(|token| is_name(token))
            }
            Kind::Entity => self.dtd.unparsed.contains(&value),
            Kind::Entities => tokens
                .iter()
                .all(|token| self.dtd.unparsed.contains(*token)),
            Kind::Token => is_token(&value),
            Kind::Tokens => tokens.iter().all(|token| is_token(token)),
            Kind::Listed(values) => values.contains(&value),
        };
        if !fits {
            self.invalid = true;
        }
    }

    fn verdict(&self) -> Validity {
        let resolved = self
            .references
            .iter()
            .all(|reference| self.ids.contains(reference));
        if self.invalid || (!resolved && self.ids_complete) {
            Validity::Invalid
        } else if self.unknown || !resolved {
            Validity::Unknown
        } else {
            Validity::Valid
        }
    }
}

pub struct Declared {
    dtd: Dtd,
}

pub fn declared(document: &Document) -> Option<Declared> {
    let doctype = document.before.iter().find_map(|node| match node {
        Node::Doctype(text) => Some(text),
        _ => None,
    })?;
    read(doctype).map(|dtd| Declared { dtd })
}

impl Declared {
    pub fn check(&self, document: &Document) -> Validity {
        if self.dtd.faulty || document.root.name != self.dtd.root {
            return Validity::Invalid;
        }
        let mut check = Check::new(&self.dtd);
        check.element(&document.root, &[], &|_| false);
        check.verdict()
    }

    pub fn fits_alone(
        &self,
        element: &Element,
        presence: &[Presence],
        skip: &dyn Fn(&Element) -> bool,
    ) -> bool {
        let mut check = Check::new(&self.dtd);
        check.element(element, presence, skip);
        !check.invalid
    }

    pub fn content_fits(&self, element: &Element, presence: &[Presence]) -> bool {
        self.dtd
            .elements
            .get(&element.name)
            .is_some_and(|declared| content_fits(declared, element, presence) != Some(false))
    }

    pub fn identifies(&self) -> bool {
        self.dtd
            .attributes
            .values()
            .flatten()
            .any(|attribute| matches!(attribute.kind, Kind::Id | Kind::IdRef | Kind::IdRefs))
    }

    pub fn identifiers(&self, element: &Element) -> Vec<(String, String)> {
        let Some(declared) = self.dtd.attributes.get(&element.name) else {
            return Vec::new();
        };
        declared
            .iter()
            .filter(|attribute| matches!(attribute.kind, Kind::Id | Kind::IdRef | Kind::IdRefs))
            .filter_map(|attribute| {
                element
                    .get(&attribute.name)
                    .map(|value| (attribute.name.clone(), normalized(value)))
            })
            .collect()
    }
}

pub fn validity(document: &Document) -> Validity {
    if !document
        .before
        .iter()
        .any(|node| matches!(node, Node::Doctype(_)))
    {
        return Validity::Untyped;
    }
    match declared(document) {
        Some(declared) => declared.check(document),
        None => Validity::Unknown,
    }
}
