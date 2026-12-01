//! Cell notes. Excel keeps a sheet's notes in two parts: the text in
//! `xl/commentsN.xml`, and a VML drawing of the note boxes in
//! `xl/drawings/vmlDrawingN.vml` that the sheet points at with
//! `<legacyDrawing>`. Excel shows a note only when both are there.

use ironcalc_base::expressions::utils::parse_reference_a1;
use ironcalc_base::types::Comment;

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

/// The `xl/drawings/vmlDrawingN.vml` part of the sheet numbered `sheet_number`
/// (from 1), with one hidden note box for each note, and the carried shapes
/// that are not notes, such as form controls. Note boxes take ids after the
/// carried shapes' ids.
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
            let at = parse_reference_a1(&comment.cell_ref)?;
            let (row, column) = (at.row - 1, at.column - 1);
            let id = first_id + index + 1;
            Some(format!(
                "<v:shape id=\"_x0000_s{id}\" type=\"#_x0000_t202\" style=\"position:absolute;margin-left:59.25pt;margin-top:1.5pt;width:108pt;height:59.25pt;z-index:{z};visibility:hidden\" fillcolor=\"#ffffe1\" o:insetmode=\"auto\">\
<v:fill color2=\"#ffffe1\"/><v:shadow on=\"t\" color=\"black\" obscured=\"t\"/><v:path o:connecttype=\"none\"/>\
<v:textbox style=\"mso-direction-alt:auto\"><div style=\"text-align:left\"></div></v:textbox>\
<x:ClientData ObjectType=\"Note\"><x:MoveWithCells/><x:SizeWithCells/>\
<x:Anchor>{left}, 15, {row}, 2, {right}, 15, {bottom}, 16</x:Anchor><x:AutoFill>False</x:AutoFill>\
<x:Row>{row}</x:Row><x:Column>{column}</x:Column></x:ClientData></v:shape>",
                z = index + 1,
                left = column + 1,
                right = column + 3,
                bottom = row + 4,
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
