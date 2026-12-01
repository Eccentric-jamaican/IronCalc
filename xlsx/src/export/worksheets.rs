#![allow(clippy::unwrap_used)]
#![allow(clippy::panic)]

//! # A note on shared formulas
//! Although both Excel and IronCalc uses shared formulas they are used in a slightly different way that cannot be mapped 1-1
//! In IronCalc _all_ formulas are shared and there is a list of shared formulas much like there is a list of shared strings.
//! In Excel the situation in more nuanced. A shared formula is shared amongst a rage of cells.
//! The top left cell would be the "mother" cell that would contain the shared formula:
//! ```xml
//! <c r="F4" t="str">
//!    <f t="shared" ref="F4:F8" si="42">A4+C4</f>
//!    <v>123</v>
//! </c>
//! ```
//! Cells in the range F4:F8 will then link to that formula like so:
//! ```xml
//! <c r="F6">
//!   <f t="shared" si="42"/>
//!   <v>1</v>
//! </c>
//! ```
//! Formula in F6 would then be 'A6+C6'
use std::collections::HashMap;

use itertools::Itertools;

use ironcalc_base::{
    expressions::{
        parser::{
            static_analysis::StaticResult,
            stringify::{to_excel_array_formula_string, to_excel_string},
            Node,
        },
        types::CellReferenceRC,
        utils::number_to_column,
    },
    types::{ArrayKind, Cell, FormulaValue, Link, SpillValue, Worksheet},
};

use crate::export::conditional_formatting::get_conditional_formatting_xml;
use crate::export::styles_util::get_color_xml;

use super::{carry, escape::escape_xml, xml_constants::XML_DECLARATION};
use ironcalc_base::carried::CarriedSheet;

fn get_range_str(row: i32, column: i32, width: i32, height: i32) -> Option<String> {
    let column1 = number_to_column(column)?;
    let column2 = number_to_column(column + width - 1)?;
    let row2 = row + height - 1;
    Some(format!("{}{}:{}{}", column1, row, column2, row2))
}

fn get_cell_style_attribute(s: i32) -> String {
    if s == 0 {
        "".to_string()
    } else {
        format!(" s=\"{s}\"")
    }
}

/// The links of the worksheet sorted by (row, column) so that both the
/// `<hyperlinks>` section and the sheet rels assign relationship ids in the
/// same, deterministic order.
fn get_sorted_links(worksheet: &Worksheet) -> Vec<((i32, i32), &Link)> {
    worksheet
        .links
        .iter()
        .map(|(k, v)| (*k, v))
        .sorted_by_key(|x| x.0)
        .collect()
}

/// An external link whose target is `scheme://host/path#location` is exported with the
/// fragment in the `location` attribute of the `<hyperlink>` element, matching what
/// Excel does. Returns (target, location).
fn split_external_target(target: &str) -> (&str, Option<&str>) {
    match target.split_once('#') {
        Some((t, location)) => (t, Some(location)),
        None => (target, None),
    }
}

/// The `<hyperlinks>` section of the worksheet or an empty string if there are none.
/// External links reference a relationship (`rId1`, `rId2`...) in the sheet rels part,
/// see [`get_worksheet_xml_rels`].
fn get_hyperlinks_section(worksheet: &Worksheet) -> String {
    let links = get_sorted_links(worksheet);
    if links.is_empty() {
        return "".to_string();
    }
    let mut hyperlinks_str: Vec<String> = vec![];
    let mut rel_id = 0;
    for ((row, column), link) in links {
        let column_name = match number_to_column(column) {
            Some(name) => name,
            None => continue,
        };
        let cell_name = format!("{column_name}{row}");
        match link {
            Link::External { target, tooltip } => {
                rel_id += 1;
                let location_attribute = match split_external_target(target).1 {
                    Some(location) => format!(" location=\"{}\"", escape_xml(location)),
                    None => "".to_string(),
                };
                let tooltip_attribute = get_tooltip_attribute(tooltip);
                hyperlinks_str.push(format!(
                    "<hyperlink ref=\"{cell_name}\" r:id=\"rId{rel_id}\"{location_attribute}{tooltip_attribute}/>"
                ));
            }
            Link::Internal { location, tooltip } => {
                let location = escape_xml(location);
                let tooltip_attribute = get_tooltip_attribute(tooltip);
                hyperlinks_str.push(format!(
                    "<hyperlink ref=\"{cell_name}\" location=\"{location}\"{tooltip_attribute}/>"
                ));
            }
        }
    }
    format!("<hyperlinks>{}</hyperlinks>", hyperlinks_str.join(""))
}

fn get_tooltip_attribute(tooltip: &Option<String>) -> String {
    match tooltip {
        Some(tooltip) => format!(" tooltip=\"{}\"", escape_xml(tooltip)),
        None => "".to_string(),
    }
}

/// The rels part of the worksheet (`xl/worksheets/_rels/sheetN.xml.rels`) holding one
/// relationship per external link, or `None` if the worksheet has no external links.
pub(crate) fn get_worksheet_xml_rels(
    worksheet: &Worksheet,
    sheet_number: usize,
    carried: Option<&CarriedSheet>,
    present: &dyn Fn(&ironcalc_base::carried::Rel) -> bool,
) -> Option<String> {
    let mut relationships_str: Vec<String> = vec![];
    let mut rel_id = 0;
    for (_, link) in get_sorted_links(worksheet) {
        if let Link::External { target, .. } = link {
            rel_id += 1;
            let target = escape_xml(split_external_target(target).0);
            relationships_str.push(format!(
                "<Relationship Id=\"rId{rel_id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"{target}\" TargetMode=\"External\"/>"
            ));
        }
    }
    if !worksheet.comments.is_empty() {
        let comments_id = rel_id + 1;
        relationships_str.push(format!(
            "<Relationship Id=\"rId{comments_id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments\" Target=\"../comments{sheet_number}.xml\"/>"
        ));
    }
    if has_vml_drawing(worksheet, carried) {
        let drawing_id = notes_drawing_rel_id(worksheet);
        relationships_str.push(format!(
            "<Relationship Id=\"rId{drawing_id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing\" Target=\"../drawings/vmlDrawing{sheet_number}.vml\"/>"
        ));
    }
    if let Some(sheet) = carried {
        for rel in &sheet.rels {
            if present(rel) {
                relationships_str.push(carry::rel_xml(rel, "xl/worksheets"));
            }
        }
    }
    if relationships_str.is_empty() {
        return None;
    }
    Some(carry::rels_document(&relationships_str))
}

/// True if the sheet has a VML drawing: for its notes, or for the carried
/// shapes, such as form controls, that are not notes.
pub(crate) fn has_vml_drawing(worksheet: &Worksheet, carried: Option<&CarriedSheet>) -> bool {
    !worksheet.comments.is_empty() || carried.is_some_and(|sheet| !sheet.vml_shapes.is_empty())
}

fn get_formula_attribute(
    sheet_name: String,
    row: i32,
    column: i32,
    parsed_formula: &Node,
) -> String {
    let cell_ref = CellReferenceRC {
        sheet: sheet_name,
        row,
        column,
    };
    let formula = &to_excel_string(parsed_formula, &cell_ref);
    escape_xml(formula).to_string()
}

/// The formula of an array, CSE or dynamic. It keeps every implicit
/// intersection: nothing puts them back when the formula is read again.
fn get_array_formula_attribute(
    sheet_name: String,
    row: i32,
    column: i32,
    parsed_formula: &Node,
) -> String {
    let cell_ref = CellReferenceRC {
        sheet: sheet_name,
        row,
        column,
    };
    let formula = &to_excel_array_formula_string(parsed_formula, &cell_ref);
    escape_xml(formula).to_string()
}

/// The id of the relationship from a sheet to the VML drawing of its notes.
/// It comes after the sheet's external links and its comments part.
fn notes_drawing_rel_id(worksheet: &Worksheet) -> usize {
    let external = get_sorted_links(worksheet)
        .iter()
        .filter(|(_, link)| matches!(link, Link::External { .. }))
        .count();
    external + 2
}

/// The `<sheetPr>` element, which holds the colour of the sheet's tab and
/// what the file had besides.
fn get_sheet_properties(worksheet: &Worksheet, carried: Option<&CarriedSheet>) -> String {
    let tab_color = get_color_xml(&worksheet.color, "tabColor");
    carry::sheet_properties(carried, &tab_color)
}

/// The `<legacyDrawing>` element that points at the VML drawing of the
/// sheet's notes and carried shapes, or nothing when the sheet has none.
fn get_legacy_drawing(worksheet: &Worksheet, carried: Option<&CarriedSheet>) -> String {
    if !has_vml_drawing(worksheet, carried) {
        String::new()
    } else {
        format!(
            "<legacyDrawing r:id=\"rId{}\"/>",
            notes_drawing_rel_id(worksheet)
        )
    }
}

pub(crate) fn get_worksheet_xml(
    worksheet: &Worksheet,
    parsed_formulas: &[(std::sync::Arc<Node>, StaticResult)],
    dimension: &str,
    is_sheet_selected: bool,
    carried: Option<&CarriedSheet>,
) -> String {
    let mut sheet_data_str: Vec<String> = vec![];
    let mut cols_str: Vec<String> = vec![];
    let mut merged_cells_str: Vec<String> = vec![];

    for col in &worksheet.cols {
        // <col min="4" max="4" width="12" customWidth="1"/>
        let min = col.min;
        let max = col.max;
        let width = col.width;
        let custom_width = i32::from(col.custom_width);
        let column_style = match col.style {
            Some(s) => format!(" style=\"{s}\""),
            None => "".to_string(),
        };
        let hidden = if col.hidden { " hidden=\"1\"" } else { "" };
        for (first, last, extra) in column_pieces(min, max, carried) {
            cols_str.push(format!(
                "<col min=\"{first}\" max=\"{last}\" width=\"{width}\" customWidth=\"{custom_width}\"{column_style}{hidden}{extra}/>"
            ));
        }
    }
    for (first, last, extra) in columns_only_carried(worksheet, carried) {
        cols_str.push(format!("<col min=\"{first}\" max=\"{last}\"{extra}/>"));
    }
    cols_str.sort_by_key(|text| {
        text.split('"')
            .nth(1)
            .and_then(|min| min.parse::<i32>().ok())
            .unwrap_or(0)
    });

    // this is a bit of an overkill. A dictionary of the row styles by row_index
    let mut row_style_dict = HashMap::new();
    for row in &worksheet.rows {
        // {
        //     "height": 13,
        //     "r": 7,
        //     "custom_format": false,
        //     "custom_height": true,
        //     "s": 0
        //     "hidden": false,
        //   },
        row_style_dict.insert(row.r, row.clone());
    }

    // A row with no cells is still written when it has a height or is hidden.
    let row_extras = carry::row_attributes(carried);
    let mut row_indices = worksheet.sheet_data.rows();
    row_indices.extend(row_style_dict.keys());
    row_indices.extend(row_extras.keys());
    row_indices.sort_unstable();
    row_indices.dedup();
    for row_index in row_indices {
        let mut row_data_str: Vec<String> = vec![];
        for (column_index, cell) in worksheet.sheet_data.cells_in_row(row_index) {
            let column_name = number_to_column(column_index).unwrap();
            let cell_name = format!("{column_name}{row_index}");
            match &*cell {
                Cell::EmptyCell { s } => {
                    // they only hold the style
                    let style = get_cell_style_attribute(*s);
                    row_data_str.push(format!("<c r=\"{cell_name}\"{style}/>"));
                }
                Cell::BooleanCell { v, s }
                | Cell::SpillCell {
                    v: SpillValue::Boolean(v),
                    s,
                    ..
                } => {
                    // <c r="A8" t="b" s="1">
                    //     <v>1</v>
                    // </c>
                    let b = i32::from(*v);
                    let style = get_cell_style_attribute(*s);
                    row_data_str.push(format!(
                        "<c r=\"{cell_name}\" t=\"b\"{style}><v>{b}</v></c>"
                    ));
                }
                Cell::NumberCell { v, s }
                | Cell::SpillCell {
                    v: SpillValue::Number(v),
                    s,
                    ..
                } => {
                    // Normally the type number is left out. Example:
                    // <c r="C6" s="1">
                    //     <v>3</v>
                    // </c>
                    let style = get_cell_style_attribute(*s);
                    row_data_str.push(format!("<c r=\"{cell_name}\"{style}><v>{v}</v></c>"));
                }
                Cell::ErrorCell { ei, s }
                | Cell::SpillCell {
                    v: SpillValue::Error(ei),
                    s,
                    ..
                } => {
                    let style = get_cell_style_attribute(*s);
                    row_data_str.push(format!(
                        "<c r=\"{cell_name}\" t=\"e\"{style}><v>{ei}</v></c>"
                    ));
                }
                Cell::SharedString { si, s } => {
                    // Example:
                    // <c r="A1" s="1" t="s">
                    //    <v>5</v>
                    // </c>
                    // Cell on A1 contains a string (t="s") of style="1". The string is the 6th in the list of shared strings
                    let style = get_cell_style_attribute(*s);
                    row_data_str.push(format!(
                        "<c r=\"{cell_name}\" t=\"s\"{style}><v>{si}</v></c>"
                    ));
                }
                Cell::CellFormula {
                    v: FormulaValue::Unevaluated,
                    ..
                }
                | Cell::ArrayFormula {
                    v: FormulaValue::Unevaluated,
                    ..
                } => {
                    // TODO: We should NOT panic here.
                    // Is there like an "import error" we can set in Excel?
                    panic!("Model needs to be evaluated before saving!");
                }
                Cell::CellFormula {
                    f,
                    v: FormulaValue::Boolean(v),
                    s,
                } => {
                    // <c r="A4" t="b" s="3">
                    //   <f>ISTEXT(A5)</f>
                    //   <v>1</v>
                    // </c>
                    let style = get_cell_style_attribute(*s);
                    let formula = get_formula_attribute(
                        worksheet.get_name(),
                        row_index,
                        column_index,
                        &parsed_formulas[*f as usize].0,
                    );
                    let b = i32::from(*v);
                    row_data_str.push(format!(
                        "<c r=\"{cell_name}\" t=\"b\"{style}><f>{formula}</f><v>{b}</v></c>"
                    ));
                }
                Cell::CellFormula {
                    f,
                    v: FormulaValue::Number(v),
                    s,
                } => {
                    // Note again type is skipped
                    // <c r="C4" s="3">
                    //   <f>A5+C3</f>
                    //   <v>123</v>
                    // </c>
                    let formula = get_formula_attribute(
                        worksheet.get_name(),
                        row_index,
                        column_index,
                        &parsed_formulas[*f as usize].0,
                    );
                    let style = get_cell_style_attribute(*s);
                    row_data_str.push(format!(
                        "<c r=\"{cell_name}\"{style}><f>{formula}</f><v>{v}</v></c>"
                    ));
                }
                Cell::CellFormula {
                    f,
                    v: FormulaValue::Text(v),
                    s,
                } => {
                    // <c r="C6" t="str" s="5">
                    //   <f>CONCATENATE(A1, A2)</f>
                    //   <v>Hello world!</v>
                    // </c>
                    let formula = get_formula_attribute(
                        worksheet.get_name(),
                        row_index,
                        column_index,
                        &parsed_formulas[*f as usize].0,
                    );
                    let style = get_cell_style_attribute(*s);
                    let escaped_v = escape_xml(v);
                    row_data_str.push(format!(
                        "<c r=\"{cell_name}\" t=\"str\"{style}><f>{formula}</f><v>{escaped_v}</v></c>"
                    ));
                }
                Cell::CellFormula {
                    f,
                    v: FormulaValue::Error { ei, .. },
                    s,
                } => {
                    // <c r="C6" t="e" s="4">
                    //   <f>A1/A3<f/>
                    //   <v>#DIV/0!</v>
                    // </c>
                    let formula = get_formula_attribute(
                        worksheet.get_name(),
                        row_index,
                        column_index,
                        &parsed_formulas[*f as usize].0,
                    );
                    let style = get_cell_style_attribute(*s);
                    row_data_str.push(format!(
                        "<c r=\"{cell_name}\" t=\"e\"{style}><f>{formula}</f><v>{ei}</v></c>"
                    ));
                }
                Cell::SpillCell {
                    v: SpillValue::Text(v),
                    s,
                    ..
                } => {
                    // inline string
                    // <c r="C6" t="str" s="5">
                    //   <v>Hello world!</v>
                    // </c>
                    let style = get_cell_style_attribute(*s);
                    let escaped_v = escape_xml(v);
                    row_data_str.push(format!(
                        "<c r=\"{cell_name}\" t=\"str\"{style}><v>{escaped_v}</v></c>"
                    ));
                }
                // The difference between dynamic and array formulas is that dynamic formulas have cm="1"
                Cell::ArrayFormula {
                    f,
                    v: FormulaValue::Boolean(v),
                    s,
                    r,
                    kind,
                } => {
                    // Dynamic: <c r="D1" s="3" t="b" cm="1">
                    //            <f t="array" ref="D1:D5">A1:A5</f>
                    //            <v>TRUE</v>
                    //          </c>
                    // CSE:     <c r="D1" s="3" t="b">
                    //            <f t="array" ref="D1:D5">A1:A5</f>
                    //            <v>TRUE</v>
                    //          </c>
                    let node = match parsed_formulas.get(*f as usize) {
                        Some(node) => node,
                        None => continue,
                    };
                    let formula = get_array_formula_attribute(
                        worksheet.get_name(),
                        row_index,
                        column_index,
                        &node.0,
                    );
                    let style = get_cell_style_attribute(*s);
                    let range = match get_range_str(row_index, column_index, r.0, r.1) {
                        Some(range) => range,
                        None => continue,
                    };
                    let b = i32::from(*v);
                    let cm = if matches!(kind, ArrayKind::Dynamic) {
                        r#" cm="1""#
                    } else {
                        ""
                    };
                    row_data_str.push(format!(
                        r#"<c r="{cell_name}"{style} t="b"{cm}><f t="array" ref="{range}">{formula}</f><v>{b}</v></c>"#
                    ));
                }
                Cell::ArrayFormula {
                    f,
                    v: FormulaValue::Number(v),
                    s,
                    r,
                    kind,
                } => {
                    // Dynamic: <c r="D1" s="3" cm="1">
                    //            <f t="array" ref="D1:D5">A1:A5</f>
                    //            <v>123</v>
                    //          </c>
                    // CSE:     <c r="D1" s="3">
                    //            <f t="array" ref="D1:D5">A1:A5</f>
                    //            <v>123</v>
                    //          </c>
                    let node = match parsed_formulas.get(*f as usize) {
                        Some(node) => node,
                        None => continue,
                    };
                    let formula = get_array_formula_attribute(
                        worksheet.get_name(),
                        row_index,
                        column_index,
                        &node.0,
                    );
                    let style = get_cell_style_attribute(*s);
                    let range = match get_range_str(row_index, column_index, r.0, r.1) {
                        Some(range) => range,
                        None => continue,
                    };
                    let cm = if matches!(kind, ArrayKind::Dynamic) {
                        r#" cm="1""#
                    } else {
                        ""
                    };
                    row_data_str.push(format!(
                        r#"<c r="{cell_name}"{style}{cm}><f t="array" ref="{range}">{formula}</f><v>{v}</v></c>"#
                    ));
                }
                Cell::ArrayFormula {
                    f,
                    v: FormulaValue::Text(v),
                    s,
                    r,
                    kind,
                } => {
                    // Dynamic: <c r="D1" s="3" t="str" cm="1">
                    //            <f t="array" ref="D1:D5">A1:A5</f>
                    //            <v>Hello world!</v>
                    //          </c>
                    // CSE:     <c r="D1" s="3" t="str">
                    //            <f t="array" ref="D1:D5">A1:A5</f>
                    //            <v>Hello world!</v>
                    //          </c>
                    let node = match parsed_formulas.get(*f as usize) {
                        Some(node) => node,
                        None => continue,
                    };
                    let formula = get_array_formula_attribute(
                        worksheet.get_name(),
                        row_index,
                        column_index,
                        &node.0,
                    );
                    let style = get_cell_style_attribute(*s);
                    let range = match get_range_str(row_index, column_index, r.0, r.1) {
                        Some(range) => range,
                        None => continue,
                    };
                    let escaped_v = escape_xml(v);
                    let cm = if matches!(kind, ArrayKind::Dynamic) {
                        r#" cm="1""#
                    } else {
                        ""
                    };
                    row_data_str.push(format!(
                        r#"<c r="{cell_name}"{style} t="str"{cm}><f t="array" ref="{range}">{formula}</f><v>{escaped_v}</v></c>"#
                    ));
                }
                Cell::ArrayFormula {
                    f,
                    v: FormulaValue::Error { ei, .. },
                    s,
                    r,
                    kind,
                } => {
                    // Dynamic: <c r="D1" s="3" t="e" cm="1">
                    //            <f t="array" ref="D1:D5">A1:A5</f>
                    //            <v>#N/A!</v>
                    //          </c>
                    // CSE:     <c r="D1" s="3" t="e">
                    //            <f t="array" ref="D1:D5">A1:A5</f>
                    //            <v>#N/A!</v>
                    //          </c>
                    let node = match parsed_formulas.get(*f as usize) {
                        Some(node) => node,
                        None => continue,
                    };
                    let formula = get_array_formula_attribute(
                        worksheet.get_name(),
                        row_index,
                        column_index,
                        &node.0,
                    );
                    let style = get_cell_style_attribute(*s);
                    let range = match get_range_str(row_index, column_index, r.0, r.1) {
                        Some(range) => range,
                        None => continue,
                    };
                    let cm = if matches!(kind, ArrayKind::Dynamic) {
                        r#" cm="1""#
                    } else {
                        ""
                    };
                    row_data_str.push(format!(
                        r#"<c r="{cell_name}"{style} t="e"{cm}><f t="array" ref="{range}">{formula}</f><v>{ei}</v></c>"#
                    ));
                }
            }
        }
        let row_style_str = match row_style_dict.get(&row_index) {
            Some(row_style) => {
                let hidden_str = if row_style.hidden {
                    r#" hidden="1""#
                } else {
                    ""
                };
                format!(
                    r#" s="{}" ht="{}" customHeight="{}" customFormat="{}"{}"#,
                    row_style.s,
                    row_style.height,
                    i32::from(row_style.custom_height),
                    i32::from(row_style.custom_format),
                    hidden_str,
                )
            }
            None => "".to_string(),
        };
        let extra = row_extras
            .get(&row_index)
            .map(String::as_str)
            .unwrap_or_default();
        sheet_data_str.push(format!(
            "<row r=\"{row_index}\"{row_style_str}{extra}>{}</row>",
            row_data_str.join("")
        ))
    }
    let sheet_data = sheet_data_str.join("");

    for merged_cell in &worksheet.merged_cells {
        let first_column = number_to_column(merged_cell.column).unwrap_or("A".to_string());
        let last_column = number_to_column(merged_cell.last_column()).unwrap_or("A".to_string());
        merged_cells_str.push(format!(
            "<mergeCell ref=\"{first_column}{}:{last_column}{}\"/>",
            merged_cell.row,
            merged_cell.last_row()
        ))
    }
    let merged_cells_count = merged_cells_str.len();

    let cols = cols_str.join("");
    let cols = if cols.is_empty() {
        "".to_string()
    } else {
        format!("<cols>{cols}</cols>")
    };

    let tab_selected = if is_sheet_selected {
        " tabSelected=\"1\""
    } else {
        ""
    };

    let show_grid_lines = if !worksheet.show_grid_lines {
        " showGridLines=\"0\""
    } else {
        ""
    };

    // IronCalc does not keep track of the selection: it is always A1.
    let active_cell = "A1";
    let sqref = "A1";

    let merge_cells_section = if merged_cells_count > 0 {
        format!(
            "<mergeCells count=\"{}\">{}</mergeCells>",
            merged_cells_count,
            merged_cells_str.join("")
        )
    } else {
        "".to_string()
    };

    let frozen_rows = worksheet.frozen_rows;
    let frozen_columns = worksheet.frozen_columns;

    let pane = if frozen_rows > 0 && frozen_columns > 0 {
        // There are both frozen rows and columns. There are four panes.
        // The first column is the first column after the last frozen column.
        let first_column = number_to_column(frozen_columns + 1).unwrap_or("A".to_string());
        // This is the top left cell of the bottom right pane.
        let top_left_cell = format!("{}{}", first_column, frozen_rows + 1);
        // The meaning of the next two is irrelevant for IronCalc.
        let top_right_active_cell = format!("{first_column}1");
        let bottom_left_active_cell = format!("A{}", frozen_rows + 1);
        // The bottom right active cell is the "true" selected cell and it does not need to reside on this pane.
        format!(
            "<pane xSplit=\"{frozen_columns}\" ySplit=\"{frozen_rows}\" topLeftCell=\"{top_left_cell}\" activePane=\"bottomRight\" state=\"frozen\"/>\
             <selection pane=\"topRight\" activeCell=\"{top_right_active_cell}\" sqref=\"{top_right_active_cell}\"/>\
             <selection pane=\"bottomLeft\" activeCell=\"{bottom_left_active_cell}\" sqref=\"{bottom_left_active_cell}\"/>\
             <selection pane=\"bottomRight\" activeCell=\"{active_cell}\" sqref=\"{sqref}\"/>",
        )
    } else if frozen_rows > 0 {
        // Only frozen rows
        let top_left_cell = format!("A{}", frozen_rows + 1);
        format!(
            "<pane ySplit=\"{frozen_rows}\" topLeftCell=\"{top_left_cell}\" activePane=\"bottomLeft\" state=\"frozen\"/>\
            <selection pane=\"bottomLeft\" activeCell=\"{active_cell}\" sqref=\"{sqref}\"/>",
        )
    } else if frozen_columns > 0 {
        let top_left_cell = format!(
            "{}1",
            number_to_column(frozen_columns + 1).unwrap_or("A".to_string())
        );
        format!(
            "<pane xSplit=\"{frozen_columns}\" topLeftCell=\"{top_left_cell}\" activePane=\"topRight\" state=\"frozen\"/>\
             <selection pane=\"topRight\" activeCell=\"{active_cell}\" sqref=\"{sqref}\"/>"
        )
    } else {
        // No frozen rows or columns
        format!(r#"<selection activeCell="{active_cell}" sqref="{sqref}"/>"#)
    };

    let (cf_sections, cf_ext_lst) =
        get_conditional_formatting_xml(&worksheet.conditional_formatting);

    let hyperlinks_section = get_hyperlinks_section(worksheet);
    let sheet_properties = get_sheet_properties(worksheet, carried);
    let legacy_drawing = get_legacy_drawing(worksheet, carried);
    let sheet_views = if carried.is_some() {
        carry::sheet_view(
            carried,
            (frozen_rows, frozen_columns),
            worksheet.show_grid_lines,
            is_sheet_selected,
            &pane,
        )
    } else {
        format!(
            "<sheetViews><sheetView workbookViewId=\"0\"{show_grid_lines}{tab_selected}>{pane}</sheetView></sheetViews>"
        )
    };
    let mut pieces: Vec<(String, String)> = vec![
        ("sheetPr".to_string(), sheet_properties),
        (
            "dimension".to_string(),
            format!("<dimension ref=\"{dimension}\"/>"),
        ),
        ("sheetViews".to_string(), sheet_views),
        ("cols".to_string(), cols),
        (
            "sheetData".to_string(),
            format!("<sheetData>{sheet_data}</sheetData>"),
        ),
        ("mergeCells".to_string(), merge_cells_section),
        ("conditionalFormatting".to_string(), cf_sections),
        ("hyperlinks".to_string(), hyperlinks_section),
        ("legacyDrawing".to_string(), legacy_drawing),
    ];
    let mut carried_ext = None;
    if let Some(sheet) = carried {
        for (name, text) in carry::sheet_fragments(sheet) {
            if name == "extLst" {
                carried_ext = Some(text);
            } else {
                pieces.push((name, text));
            }
        }
    }
    pieces.push((
        "extLst".to_string(),
        carry::extension_list(&cf_ext_lst, carried_ext.as_deref()),
    ));
    let root_attributes = carried
        .map(|sheet| carry::attributes_text(&sheet.root_attributes))
        .unwrap_or_default();
    format!(
        "{XML_DECLARATION}\
<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"{root_attributes}>{}</worksheet>",
        carry::ordered(pieces)
    )
}

/// The columns `min..=max` split where the carried extra attributes of
/// columns, such as their outline level, change, each with those attributes.
fn column_pieces(min: i32, max: i32, carried: Option<&CarriedSheet>) -> Vec<(i32, i32, String)> {
    let Some(sheet) = carried.filter(|sheet| !sheet.cols.is_empty()) else {
        return vec![(min, max, String::new())];
    };
    let mut bounds = vec![min, max + 1];
    for (first, last, _) in &sheet.cols {
        for bound in [*first, *last + 1] {
            if bound > min && bound <= max {
                bounds.push(bound);
            }
        }
    }
    bounds.sort_unstable();
    bounds.dedup();
    bounds
        .windows(2)
        .map(|pair| {
            let (first, last) = (pair[0], pair[1] - 1);
            let extra = sheet
                .cols
                .iter()
                .find(|(from, to, _)| *from <= first && last <= *to)
                .map(|(_, _, attributes)| carry::attributes_text(attributes))
                .unwrap_or_default();
            (first, last, extra)
        })
        .collect()
}

/// The carried columns IronCalc has no record of, with their attributes.
fn columns_only_carried(
    worksheet: &Worksheet,
    carried: Option<&CarriedSheet>,
) -> Vec<(i32, i32, String)> {
    let Some(sheet) = carried else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for (first, last, attributes) in &sheet.cols {
        let mut start = None;
        for column in *first..=*last + 1 {
            let covered = column > *last
                || worksheet
                    .cols
                    .iter()
                    .any(|col| col.min <= column && column <= col.max);
            match (covered, start) {
                (false, None) => start = Some(column),
                (true, Some(begin)) => {
                    found.push((begin, column - 1, carry::attributes_text(attributes)));
                    start = None;
                }
                _ => {}
            }
        }
    }
    found
}
