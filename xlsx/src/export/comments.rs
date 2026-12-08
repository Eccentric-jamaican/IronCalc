//! Cell notes. Excel keeps a sheet's notes in two parts: the text in
//! `xl/commentsN.xml`, and a VML drawing of the note boxes in
//! `xl/drawings/vmlDrawingN.vml` that the sheet points at with
//! `<legacyDrawing>`. Excel shows a note only when both are there.

use ironcalc_base::expressions::utils::parse_reference_a1;
use ironcalc_base::types::Comment;

use ironcalc_base::carried::xml::{self, Element};
use ironcalc_base::carried::CarriedSheet;

use super::{carry, escape::escape_xml, xml_constants::XML_DECLARATION};

/// Shape ids in a VML drawing are unique within the workbook. Excel gives each
/// drawing a block of 1024 of them, numbered from `1024 * N + 1`.
const SHAPES_PER_DRAWING: usize = 1024;

/// The authors of the notes, each once, in the order they first appear.
fn authors(comments: &[Comment]) -> Vec<&str> {
    let mut found: Vec<&str> = Vec::new();
    for comment in comments {
        if !found.contains(&comment.author_name.as_str()) {
            found.push(&comment.author_name);
        }
    }
    found
}

/// The `xl/commentsN.xml` part of a sheet.
pub(crate) fn get_comments_xml(comments: &[Comment]) -> String {
    let authors = authors(comments);
    let authors_xml: String = authors
        .iter()
        .map(|author| format!("<author>{}</author>", escape_xml(author)))
        .collect();
    let list: String = comments
        .iter()
        .map(|comment| {
            let author_id = authors
                .iter()
                .position(|author| *author == comment.author_name)
                .unwrap_or(0);
            if let Some(kept) = kept_element(comment, author_id) {
                return kept;
            }
            format!(
                "<comment ref=\"{}\" authorId=\"{author_id}\"><text><t xml:space=\"preserve\">{}</t></text></comment>",
                escape_xml(&comment.cell_ref),
                escape_xml(&comment.text)
            )
        })
        .collect();
    format!(
        "{XML_DECLARATION}\n<comments xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><authors>{authors_xml}</authors><commentList>{list}</commentList></comments>"
    )
}

/// The text a `<comment>` element shows: every `<t>` in it, as the importer
/// reads it.
fn shown_text(element: &Element) -> String {
    let mut text = String::new();
    element.walk(&mut |node| {
        if node.local() == "t" {
            text.push_str(&node.text());
        }
    });
    text
}

/// The note's own `<comment>` element, at its cell and with its author, when
/// its runs still show the note's text.
fn kept_element(comment: &Comment, author_id: usize) -> Option<String> {
    let mut element = xml::parse_element(comment.element.as_deref()?).ok()?;
    if shown_text(&element) != comment.text {
        return None;
    }
    element.set("ref", &comment.cell_ref);
    element.set("authorId", &author_id.to_string());
    Some(element.to_xml())
}

/// A shape for a note at `row` and `column`, counted from 0, the way Excel
/// draws a new note: hidden until its cell is hovered, 108 by 59.25 points,
/// to the right of the cell.
pub fn default_note_shape(row: i32, column: i32) -> String {
    format!(
        "<v:shape id=\"_x0000_s0\" type=\"#_x0000_t202\" style=\"position:absolute;margin-left:59.25pt;margin-top:1.5pt;width:108pt;height:59.25pt;z-index:1;visibility:hidden\" fillcolor=\"#ffffe1\" o:insetmode=\"auto\">\
<v:fill color2=\"#ffffe1\"/><v:shadow on=\"t\" color=\"black\" obscured=\"t\"/><v:path o:connecttype=\"none\"/>\
<v:textbox style=\"mso-direction-alt:auto\"><div style=\"text-align:left\"></div></v:textbox>\
<x:ClientData ObjectType=\"Note\"><x:MoveWithCells/><x:SizeWithCells/>\
<x:Anchor>{left}, 15, {row}, 2, {right}, 15, {bottom}, 16</x:Anchor><x:AutoFill>False</x:AutoFill>\
<x:Row>{row}</x:Row><x:Column>{column}</x:Column></x:ClientData></v:shape>",
        left = column + 1,
        right = column + 3,
        bottom = row + 4,
    )
}

/// The note's shape with its id, its cell and its anchor brought to `row`
/// and `column`, counted from 0. A shape that cannot be read is drawn anew.
fn placed_shape(shape: Option<&str>, id: usize, z: usize, row: i32, column: i32) -> String {
    let fresh = || {
        default_note_shape(row, column)
            .replacen("_x0000_s0", &format!("_x0000_s{id}"), 1)
            .replacen("z-index:1;", &format!("z-index:{z};"), 1)
    };
    let Some(mut element) = shape.and_then(|shape| xml::parse_element(shape).ok()) else {
        return fresh();
    };
    let name = format!("_x0000_s{id}");
    element.set("id", &name);
    if element.get("o:spid").is_some() {
        element.set("o:spid", &name);
    }
    let mut placed = false;
    element.walk_mut(&mut |node| {
        if node.local() != "ClientData" || node.get("ObjectType") != Some("Note") {
            return;
        }
        let read = |node: &Element, name: &str| {
            node.child(name)
                .and_then(|child| child.text().trim().parse::<i32>().ok())
        };
        let (Some(old_row), Some(old_column)) = (read(node, "Row"), read(node, "Column")) else {
            return;
        };
        let (down, across) = (row - old_row, column - old_column);
        if let Some(anchor) = node.child_mut("Anchor") {
            let numbers: Vec<Option<i32>> = anchor
                .text()
                .split(',')
                .map(|part| part.trim().parse::<i32>().ok())
                .collect();
            if numbers.len() == 8 && numbers.iter().all(Option::is_some) {
                let moved: Vec<String> = numbers
                    .iter()
                    .enumerate()
                    .map(|(index, number)| {
                        let number = number.unwrap_or(0);
                        match index {
                            0 | 4 => (number + across).max(0),
                            2 | 6 => (number + down).max(0),
                            _ => number,
                        }
                        .to_string()
                    })
                    .collect();
                anchor.set_text(&moved.join(", "));
            }
        }
        if let Some(child) = node.child_mut("Row") {
            child.set_text(&row.to_string());
        }
        if let Some(child) = node.child_mut("Column") {
            child.set_text(&column.to_string());
        }
        placed = true;
    });
    if placed {
        element.to_xml()
    } else {
        fresh()
    }
}

/// The `xl/drawings/vmlDrawingN.vml` part of the sheet numbered `sheet_number`
pub(crate) fn get_vml_drawing_xml(
    comments: &[Comment],
    sheet_number: usize,
    carried: Option<&CarriedSheet>,
) -> String {
    let carried_ids = carried.map(carry::vml_shape_ids).unwrap_or_default();
    let first_id = carried_ids
        .iter()
        .copied()
        .max()
        .map_or(SHAPES_PER_DRAWING * sheet_number, |most| {
            most.max(SHAPES_PER_DRAWING * sheet_number)
        });
    let mut blocks: Vec<usize> = carried_ids
        .iter()
        .map(|id| id / SHAPES_PER_DRAWING)
        .chain([sheet_number])
        .collect();
    blocks.sort_unstable();
    blocks.dedup();
    let blocks = blocks
        .iter()
        .map(|block| block.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let carried_shapes = carried
        .map(|sheet| {
            sheet
                .vml_shapes
                .iter()
                .filter(|shape| {
                    !shape.contains("id=\"_x0000_t202\"") || !shape.starts_with("<v:shapetype")
                })
                .cloned()
                .collect::<String>()
        })
        .unwrap_or_default();
    let carried_namespaces: String = carried
        .map(|sheet| {
            sheet
                .vml_attributes
                .iter()
                .filter(|(key, _)| !matches!(key.as_str(), "xmlns:v" | "xmlns:o" | "xmlns:x"))
                .map(|(key, value)| format!(" {key}=\"{}\"", escape_xml(value)))
                .collect()
        })
        .unwrap_or_default();
    let shapes: String = comments
        .iter()
        .enumerate()
        .filter_map(|(index, comment)| {
            let at = parse_reference_a1(&comment.cell_ref.to_uppercase())?;
            Some(placed_shape(
                comment.shape.as_deref(),
                first_id + index + 1,
                index + 1,
                at.row - 1,
                at.column - 1,
            ))
        })
        .collect();
    format!(
        "<xml xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\" xmlns:x=\"urn:schemas-microsoft-com:office:excel\"{carried_namespaces}>\
<o:shapelayout v:ext=\"edit\"><o:idmap v:ext=\"edit\" data=\"{blocks}\"/></o:shapelayout>\
<v:shapetype id=\"_x0000_t202\" coordsize=\"21600,21600\" o:spt=\"202\" path=\"m,l,21600r21600,l21600,xe\">\
<v:stroke joinstyle=\"miter\"/><v:path gradientshapeok=\"t\" o:connecttype=\"rect\"/></v:shapetype>{carried_shapes}{shapes}</xml>"
    )
}
