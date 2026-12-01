#![allow(clippy::unwrap_used)]

//! A workbook is composed of workbook-level properties and a collection of 1 or more sheets.
//! The workbook part and corresponding properties comprise data
//! used to set application and workbook-level operational state. The workbook also serves to bind all the sheets
//! and child elements into an organized single file. The workbook XML attributes and elements include information
//! about what application last saved the file, where and how the windows of the workbook were positioned, and
//! an enumeration of the worksheets in the workbook.
//! This is the XML for the smallest possible (blank) workbook:
//!
//! ```xml
//! <workbook>
//!   <sheets>
//!     <sheet name="Sheet1" sheetId="1" r:id="rId1"/>
//!   </sheets>
//! </workbook>
//! ```
//!
//! Note that this workbook has a single sheet, named Sheet1. An Id for the sheet is required, and a relationship Id
//! pointing to the location of the sheet definition is also required.
//!
//!
//!
//! The most important objet of this part is a collection of all the sheets and all the defined names
//! of the workbook.
//!
//! It also may hold state properties like the selected tab

//! # bookViews
//!

use std::collections::HashMap;

use ironcalc_base::expressions::parser::{new_parser_english, stringify::to_excel_string};
use ironcalc_base::expressions::types::CellReferenceRC;
use ironcalc_base::types::{SheetState, Workbook};

use ironcalc_base::carried::{xml, CarriedText};

use super::carry::{attributes_text, workbook_slots, Listed};
use super::escape::escape_xml;
use super::xml_constants::XML_DECLARATION;

/// `selected_sheet` is the index of the sheet that opens, among the sheets
/// as `order` lists them.
pub(crate) fn get_workbook_xml(
    workbook: &Workbook,
    text: &CarriedText,
    order: &[Listed],
    selected_sheet: u32,
) -> String {
    // sheets
    // <sheet name="Sheet1" sheetId="1" r:id="rId1"/>
    let mut sheets_str: Vec<String> = vec![];
    let mut sheet_id_to_sheet_index: HashMap<u32, u32> = HashMap::new();
    let mut used_ids: Vec<u32> = workbook.worksheets.iter().map(|ws| ws.sheet_id).collect();
    for (listed_index, listed) in order.iter().enumerate() {
        match *listed {
            Listed::Worksheet(sheet_index) => {
                let worksheet = &workbook.worksheets[sheet_index];
                let name = escape_xml(&worksheet.name);
                let sheet_id = worksheet.sheet_id;
                let state_str = match &worksheet.state {
                    SheetState::Visible => "",
                    SheetState::Hidden => " state=\"hidden\"",
                    SheetState::VeryHidden => " state=\"veryHidden\"",
                };
                sheets_str.push(format!(
                    "<sheet name=\"{name}\" sheetId=\"{sheet_id}\" r:id=\"rId{}\"{state_str}/>",
                    sheet_index + 1
                ));
                sheet_id_to_sheet_index.insert(sheet_id, listed_index as u32);
            }
            Listed::Other(index) => {
                let other = &text.other_sheets[index];
                let mut sheet_id = other.file_sheet_id;
                if used_ids.contains(&sheet_id) {
                    sheet_id = used_ids.iter().copied().max().unwrap_or(0) + 1;
                }
                used_ids.push(sheet_id);
                let state_str = if other.state == "visible" {
                    String::new()
                } else {
                    format!(" state=\"{}\"", escape_xml(&other.state))
                };
                sheets_str.push(format!(
                    "<sheet name=\"{}\" sheetId=\"{sheet_id}\" r:id=\"{}\"{state_str}/>",
                    escape_xml(&other.name),
                    escape_xml(&other.rel.id)
                ));
            }
        }
    }

    // defined names
    // <definedName localSheetId="4" name="answer">shared!$G$5</definedName>
    // <definedName name="numbers">Sheet1!$A$16:$A$18</definedName>
    // Formulas are stored in IronCalc's internal English form (`LAMBDA(x,x+1)`);
    // Excel expects future-function and lambda-parameter prefixes
    // (`_xlfn.LAMBDA(_xlpm.x,_xlpm.x+1)`), so they are parsed and re-stringified.
    let worksheet_names: Vec<String> = workbook.worksheets.iter().map(|s| s.name.clone()).collect();
    let mut parser = new_parser_english(
        worksheet_names,
        workbook.get_defined_names_with_scope(),
        workbook.tables.clone(),
    );
    let parse_context = CellReferenceRC {
        sheet: workbook
            .worksheets
            .first()
            .map(|ws| ws.name.clone())
            .unwrap_or_else(|| "Sheet1".to_string()),
        row: 1,
        column: 1,
    };
    let mut defined_names_str: Vec<String> = vec![];
    for defined_name in &workbook.defined_names {
        let name = &defined_name.name;
        let name = escape_xml(name);
        let local_sheet_id = if let Some(sheet_id) = defined_name.sheet_id {
            // In Excel the localSheetId is actually the index of the sheet.
            // A name that belongs to a sheet the workbook no longer has is
            // left out: no formula can reach it.
            let Some(excel_local_sheet_id) = sheet_id_to_sheet_index.get(&sheet_id) else {
                continue;
            };
            format!(" localSheetId=\"{excel_local_sheet_id}\"")
        } else {
            "".to_string()
        };
        // A formula that fails to parse stringifies back to itself unchanged.
        let formula_body = defined_name
            .formula
            .strip_prefix('=')
            .unwrap_or(&defined_name.formula);
        let node = parser.parse(formula_body, &parse_context);
        let formula = to_excel_string(&node, &parse_context);
        let formula = escape_xml(&formula);
        defined_names_str.push(format!(
            "<definedName name=\"{name}\"{local_sheet_id}>{formula}</definedName>"
        ))
    }

    let sheets = sheets_str.join("");
    let defined_names = defined_names_str.join("");
    let mut slots = [String::new(), String::new(), String::new()];
    let mut has_views = false;
    let mut has_calculation = false;
    let names: Vec<&str> = text
        .workbook
        .elements
        .iter()
        .map(|fragment| fragment.name.as_str())
        .collect();
    let fragment_slots = workbook_slots(&names);
    for (fragment, slot) in text.workbook.elements.iter().zip(fragment_slots) {
        let mut written = fragment.xml.clone();
        if fragment.name == "bookViews" {
            has_views = true;
            written = book_views(&fragment.xml, selected_sheet, order.len());
        }
        if fragment.name == "calcPr" {
            has_calculation = true;
        }
        slots[slot].push_str(&written);
    }
    let book_views_xml = if has_views {
        String::new()
    } else {
        format!("<bookViews><workbookView activeTab=\"{selected_sheet}\"/></bookViews>")
    };
    let calculation = if has_calculation { "" } else { "<calcPr/>" };
    let defined_names = if defined_names.is_empty() {
        String::new()
    } else {
        format!("<definedNames>{defined_names}</definedNames>")
    };
    let [before, between, after] = slots;
    let root_attributes = attributes_text(&text.workbook.root_attributes);
    format!("{XML_DECLARATION}\n\
<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"{root_attributes}>\
{before}{book_views_xml}<sheets>{sheets}</sheets>{between}{defined_names}{calculation}{after}</workbook>")
}

/// The carried `bookViews` with the tab that opens set on the first window,
/// and the first tab the tab bar shows kept within the sheets there are.
fn book_views(text: &str, selected_sheet: u32, sheet_count: usize) -> String {
    let Ok(mut element) = xml::parse_element(text) else {
        return format!("<bookViews><workbookView activeTab=\"{selected_sheet}\"/></bookViews>");
    };
    let mut first = true;
    for view in element.elements_mut() {
        if first {
            if selected_sheet != 0 || view.get("activeTab").is_some() {
                view.set("activeTab", &selected_sheet.to_string());
            }
            first = false;
        }
        if let Some(tab) = view
            .get("firstSheet")
            .and_then(|tab| tab.parse::<usize>().ok())
        {
            if tab >= sheet_count {
                view.set("firstSheet", &sheet_count.saturating_sub(1).to_string());
            }
        }
    }
    element.to_xml()
}
