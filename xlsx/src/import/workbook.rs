use std::io::{BufReader, Read};

use super::xml::XmlNode;
use ironcalc_base::types::{DefinedName, SheetState};

use crate::error::XlsxError;

use super::{
    util::get_attribute,
    worksheets::{Sheet, WorkbookXML},
};

pub(super) fn load_workbook<R: Read + std::io::Seek>(
    archive: &mut zip::read::ZipArchive<R>,
) -> Result<WorkbookXML, XlsxError> {
    let file = archive.by_name("xl/workbook.xml")?;
    let doc = XmlNode::parse(BufReader::new(file))?;
    let mut defined_names = Vec::new();
    let mut sheets = Vec::new();
    // Get the sheets
    let sheet_nodes: Vec<&XmlNode> = doc
        .descendants()
        .filter(|n| n.has_tag_name("sheet"))
        .collect();
    for sheet in sheet_nodes {
        let name = get_attribute(sheet, "name")?.to_string();
        let sheet_id = get_attribute(sheet, "sheetId")?.to_string();
        let sheet_id = sheet_id.parse::<u32>()?;
        let id = sheet
            .attribute_ns(
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
                "id",
            )
            .ok_or_else(|| XlsxError::Xml("Missing \"r:id\" XML attribute".to_string()))?
            .to_string();
        let state = match sheet.attribute("state") {
            Some("visible") | None => SheetState::Visible,
            Some("hidden") => SheetState::Hidden,
            Some("veryHidden") => SheetState::VeryHidden,
            Some(state) => return Err(XlsxError::Xml(format!("Unknown sheet state: {state}"))),
        };
        sheets.push(Sheet {
            name,
            sheet_id,
            id,
            state,
        });
    }
    // Get the defined names
    let name_nodes: Vec<&XmlNode> = doc
        .descendants()
        .filter(|n| n.has_tag_name("definedName"))
        .collect();
    for node in name_nodes {
        let name = get_attribute(node, "name")?.to_string();
        let formula = node.text().unwrap_or("").to_string();
        // NOTE: In Excel the `localSheetId` is just the index of the worksheet and unrelated to the sheetId
        let sheet_id = match node.attribute("localSheetId") {
            Some(s) => {
                let index = s.parse::<usize>()?;
                Some(sheets[index].sheet_id)
            }
            None => None,
        };
        defined_names.push(DefinedName {
            name,
            formula,
            sheet_id,
        })
    }
    // The tab Excel opens on is the first window's `activeTab`, an index into the sheets.
    // The first visible sheet is the default a download falls back to, so it is kept as `None`.
    let first_visible = sheets
        .iter()
        .position(|sheet| sheet.state == SheetState::Visible);
    let opening_sheet_id = doc
        .descendants()
        .find(|n| n.has_tag_name("workbookView"))
        .and_then(|view| view.attribute("activeTab"))
        .and_then(|tab| tab.parse::<usize>().ok())
        .filter(|tab| Some(*tab) != first_visible)
        .and_then(|tab| sheets.get(tab))
        .map(|sheet| sheet.sheet_id);
    // read the relationships file
    Ok(WorkbookXML {
        worksheets: sheets,
        defined_names,
        opening_sheet_id,
    })
}
