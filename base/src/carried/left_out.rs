//! What a download says about the pieces structural edits dropped, so that a
//! person who opens it in Excel learns of them: a custom document property
//! (File, Info, Properties, Advanced Properties, Custom) and a note on the
//! first row of the sheet the file opens on. Reading such a file again takes
//! the note away; the property is written afresh on each download.

use super::xml::{self, Element, Node};
use super::{CarriedText, Dropped, Rel, TextPart};
use crate::types::Comment;

/// The name of the custom document property.
pub const PROPERTY: &str = "Left out by Standard Store";
/// The author of the note.
pub const AUTHOR: &str = "Standard Store";
/// The first line of the note.
pub const HEADING: &str = "Standard Store left out of this file:";

const CUSTOM_PROPERTIES: &str =
    "application/vnd.openxmlformats-officedocument.custom-properties+xml";
const CUSTOM_PROPERTIES_REL: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom-properties";
const CUSTOM_PROPERTIES_NS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/custom-properties";
const TYPES_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes";
const FORMAT_ID: &str = "{D5CDD505-2E9C-101B-9397-08002B2CF9AE}";
/// Excel shows and keeps at most this many characters of a text property.
const PROPERTY_CHARACTERS: usize = 255;

/// One line for each thing dropped, as a person reads it, each once.
pub fn lines(dropped: &[Dropped]) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for piece in dropped {
        let line = match &piece.sheet {
            Some(sheet) => format!("{} on {}: {}", piece.what, sheet, piece.why),
            None => format!("{}: {}", piece.what, piece.why),
        };
        if !lines.contains(&line) {
            lines.push(line);
        }
    }
    lines
}

/// The text of the note, when something was dropped.
pub fn note_text(dropped: &[Dropped]) -> Option<String> {
    let lines = lines(dropped);
    if lines.is_empty() {
        return None;
    }
    let mut text = HEADING.to_string();
    for line in lines {
        text.push_str("\n- ");
        text.push_str(&line);
    }
    Some(text)
}

/// Where the note is, as a person types it: `Sales!A1`, `'Q1 plan'!B1`.
pub fn note_place(sheet: &str, cell: &str) -> String {
    format!("{}!{cell}", super::refs::quoted_sheet(sheet))
}

/// The value of the property, when something was dropped: the lines joined.
/// When they are longer than Excel keeps, the property keeps the lines that
/// fit and says how many it left out and where the note with all of them is
/// (`note_at`).
pub fn property_value(dropped: &[Dropped], note_at: Option<&str>) -> Option<String> {
    let lines = lines(dropped);
    if lines.is_empty() {
        return None;
    }
    let all = lines.join("; ");
    if all.chars().count() <= PROPERTY_CHARACTERS {
        return Some(all);
    }
    for kept in (0..lines.len()).rev() {
        let rest = lines.len() - kept;
        let pointer = match note_at {
            Some(place) => format!("… and {rest} more: see the note on {place}"),
            None => format!("… and {rest} more"),
        };
        let value = if kept == 0 {
            pointer
        } else {
            format!("{}; {pointer}", lines[..kept].join("; "))
        };
        if value.chars().count() <= PROPERTY_CHARACTERS {
            return Some(value);
        }
    }
    let mut cut: String = all.chars().take(PROPERTY_CHARACTERS - 1).collect();
    cut.push('…');
    Some(cut)
}

/// True for the note a download added.
pub fn is_report_note(comment: &Comment) -> bool {
    comment.author_name == AUTHOR && comment.text.starts_with(HEADING)
}

/// The note for `text` on the first cell of row 1 that has no note.
pub fn report_note(comments: &[Comment], text: &str) -> Comment {
    let mut column = 1;
    let cell_ref = loop {
        let name = format!(
            "{}1",
            crate::expressions::utils::number_to_column(column).unwrap_or_default()
        );
        if !comments
            .iter()
            .any(|comment| comment.cell_ref.eq_ignore_ascii_case(&name))
            || column >= crate::constants::LAST_COLUMN
        {
            break name;
        }
        column += 1;
    };
    Comment {
        text: text.to_string(),
        author_name: AUTHOR.to_string(),
        author_id: None,
        cell_ref,
    }
}

fn is_named(element: &Element, name: &str) -> bool {
    element.local() == "property" && element.get("name") == Some(name)
}

/// The text value of the custom property `name` in a custom properties part
/// (`docProps/custom.xml`), whatever prefixes the part gives its elements.
pub fn text_property(xml: &str, name: &str) -> Option<String> {
    let document = xml::parse_document(xml).ok()?;
    let property = document
        .root
        .elements()
        .find(|element| is_named(element, name))?;
    let value = property.elements().next()?.text();
    Some(value)
}

/// The custom properties part `xml` with the text property `name` set to
/// `value`, or taken away for `None`. Its other properties, its prefixes and
/// its declarations stay; a new property takes the root's prefix and the
/// prefix bound to the property types namespace, and the next free `pid`.
/// `None` when `xml` is not XML.
pub fn with_text_property(xml: &str, name: &str, value: Option<&str>) -> Option<String> {
    let mut document = xml::parse_document(xml).ok()?;
    let before = document.root.clone();
    document
        .root
        .retain_elements(|element| !is_named(element, name));
    if let Some(value) = value {
        let prefix = document
            .root
            .prefix()
            .map(|prefix| format!("{prefix}:"))
            .unwrap_or_default();
        let types = document
            .root
            .attributes
            .iter()
            .find(|(attribute, namespace)| namespace == TYPES_NS && attribute.starts_with("xmlns:"))
            .map(|(attribute, _)| attribute.trim_start_matches("xmlns:").to_string());
        let types = match types {
            Some(types) => types,
            None => {
                let mut types = "vt".to_string();
                while document
                    .root
                    .attributes
                    .iter()
                    .any(|(attribute, _)| *attribute == format!("xmlns:{types}"))
                {
                    types.push('t');
                }
                document
                    .root
                    .attributes
                    .push((format!("xmlns:{types}"), TYPES_NS.to_string()));
                types
            }
        };
        let next_id = before
            .elements()
            .filter_map(|element| element.get("pid")?.parse::<u32>().ok())
            .max()
            .unwrap_or(1)
            + 1;
        let mut text = Element::new(&format!("{types}:lpwstr"));
        text.children.push(Node::Text(value.to_string()));
        let mut property = Element::new(&format!("{prefix}property"));
        property.set("fmtid", FORMAT_ID);
        property.set("pid", &next_id.to_string());
        property.set("name", name);
        property.children.push(Node::Element(text));
        document.root.children.push(Node::Element(property));
    }
    if document.root == before {
        return Some(xml.to_string());
    }
    Some(document.to_xml())
}

/// A custom properties part with no property.
pub fn empty_properties() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Properties xmlns=\"{CUSTOM_PROPERTIES_NS}\" xmlns:vt=\"{TYPES_NS}\"/>"
    )
}

impl CarriedText {
    fn custom_properties(&mut self) -> Option<&mut TextPart> {
        self.parts
            .iter_mut()
            .find(|part| part.content_type == CUSTOM_PROPERTIES)
    }

    /// True if the custom document properties hold the property a download
    /// writes.
    pub fn has_left_out_property(&mut self) -> bool {
        let Some(part) = self.custom_properties() else {
            return false;
        };
        let Ok(document) = xml::parse_document(&part.xml) else {
            return false;
        };
        let found = document
            .root
            .elements()
            .any(|element| is_named(element, PROPERTY));
        found
    }

    /// Sets the property a download writes to `value`, or takes it away for
    /// `None`. The custom properties part keeps its own prefixes, such as a
    /// `p:Properties` root, and is added to the package when it is missing.
    pub fn set_left_out_property(&mut self, value: Option<&str>) {
        if self.custom_properties().is_none() {
            if value.is_none() {
                return;
            }
            let mut used = 1;
            while self
                .package_rels
                .iter()
                .any(|rel| rel.id == format!("cr{used}"))
            {
                used += 1;
            }
            let path = if self
                .parts
                .iter()
                .any(|part| part.path == "docProps/custom.xml")
            {
                "docProps/custom1.xml".to_string()
            } else {
                "docProps/custom.xml".to_string()
            };
            self.package_rels.push(Rel {
                id: format!("cr{used}"),
                kind: CUSTOM_PROPERTIES_REL.to_string(),
                target: path.clone(),
                external: false,
            });
            self.parts.push(TextPart {
                path,
                content_type: CUSTOM_PROPERTIES.to_string(),
                xml: empty_properties(),
                rels: Vec::new(),
            });
        }
        let Some(part) = self.custom_properties() else {
            return;
        };
        if let Some(xml) = with_text_property(&part.xml, PROPERTY, value) {
            if xml != part.xml {
                part.xml = xml;
            }
        }
    }
}
