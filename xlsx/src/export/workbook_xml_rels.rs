use ironcalc_base::carried::{CarriedText, Rel};
use ironcalc_base::types::Workbook;

use super::carry;

use super::xml_constants::XML_WORKSHEET;

pub(crate) fn get_workbook_xml_rels(
    workbook: &Workbook,
    text: &CarriedText,
    present: &dyn Fn(&Rel) -> bool,
) -> String {
    let mut relationships_str: Vec<String> = vec![];
    let worksheet_count = workbook.worksheets.len() + 1;
    for id in 1..worksheet_count {
        relationships_str.push(format!(
            "<Relationship Id=\"rId{id}\" Type=\"{XML_WORKSHEET}\" Target=\"worksheets/sheet{id}.xml\"/>"
        ));
    }
    let mut id = worksheet_count;
    relationships_str.push(
        format!("<Relationship Id=\"rId{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>")
    );
    id += 1;
    relationships_str.push(
        format!("<Relationship Id=\"rId{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings\" Target=\"sharedStrings.xml\"/>")
    );
    id += 1;
    relationships_str.push(
        format!("<Relationship Id=\"rId{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/sheetMetadata\" Target=\"metadata.xml\"/>")
    );
    id += 1;
    relationships_str.push(
        format!("<Relationship Id=\"rId{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme\" Target=\"theme/theme1.xml\"/>")
    );
    for rel in text
        .workbook
        .rels
        .iter()
        .chain(text.other_sheets.iter().map(|sheet| &sheet.rel))
    {
        if present(rel) {
            relationships_str.push(carry::rel_xml(rel, "xl"));
        }
    }
    carry::rels_document(&relationships_str)
}
