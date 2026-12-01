#![allow(clippy::unwrap_used)]
#![allow(clippy::panic)]

use std::io::{Cursor, Read};

use ironcalc::export::save_xlsx_to_writer;
use ironcalc::import::load_from_xlsx_bytes;
use ironcalc_base::types::DefinedName;
use ironcalc_base::{Model, UserModel};

const FEATURES: &[u8] = include_bytes!("features.xlsx");

fn opened(bytes: &[u8]) -> Model<'static> {
    let workbook = load_from_xlsx_bytes(bytes, "names", "en", "UTC").unwrap();
    Model::from_workbook(workbook, "en").unwrap()
}

fn workbook_xml(bytes: &[u8]) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    archive
        .by_name("xl/workbook.xml")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn written(model: &Model) -> Vec<u8> {
    save_xlsx_to_writer(model, Cursor::new(Vec::new()))
        .unwrap()
        .into_inner()
}

#[test]
fn a_workbook_downloads_after_the_sheet_owning_a_name_is_deleted_and_a_tab_added() {
    let mut model = UserModel::from_model(opened(FEATURES));
    model.delete_sheet(1).unwrap();
    model.new_sheet().unwrap();
    model.rename_sheet(3, "Settings").unwrap();
    let bytes = written(model.get_model());
    let xml = workbook_xml(&bytes);
    assert!(!xml.contains("name=\"Local\""), "{xml}");
    assert!(
        xml.contains("<definedName name=\"Rate\">#REF!</definedName>"),
        "{xml}"
    );
    let reopened = opened(&bytes);
    assert!(reopened
        .workbook
        .defined_names
        .iter()
        .all(|name| name.name != "Local"));
}

#[test]
fn a_name_scoped_to_a_missing_sheet_is_left_out_of_the_download() {
    let mut model = opened(FEATURES);
    model.workbook.defined_names.push(DefinedName {
        name: "Stale".to_string(),
        formula: "Loans!$A$1".to_string(),
        sheet_id: Some(77),
    });
    let xml = workbook_xml(&written(&model));
    assert!(!xml.contains("Stale"), "{xml}");
    assert!(xml.contains("name=\"Rate\""), "{xml}");
}
