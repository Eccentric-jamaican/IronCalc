#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read};

use ironcalc::export::save_xlsx_to_writer;
use ironcalc::import::load_from_xlsx_bytes;
use ironcalc_base::{Model, UserModel};

fn written(model: &Model) -> Vec<u8> {
    save_xlsx_to_writer(model, Cursor::new(Vec::new()))
        .unwrap()
        .into_inner()
}

fn workbook_xml(bytes: &[u8]) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut file = archive.by_name("xl/workbook.xml").unwrap();
    let mut text = String::new();
    file.read_to_string(&mut text).unwrap();
    text
}

#[test]
fn print_names_of_several_pieces_download_whole_and_open_again_in_their_order() {
    let model = Model::new_empty("print", "en", "UTC", "en").unwrap();
    let mut user = UserModel::from_model(model);
    user.new_sheet().unwrap();
    user.rename_sheet(1, "Q1 'Plan'").unwrap();
    let area = "'Q1 ''Plan'''!$A$1:$H$40,'Q1 ''Plan'''!$J$1:$K$5";
    let titles = "'Q1 ''Plan'''!$A:$B,'Q1 ''Plan'''!$1:$2";
    user.set_reserved_name("_xlnm.Print_Area", 1, Some(area))
        .unwrap();
    user.set_reserved_name("_xlnm.Print_Titles", 1, Some(titles))
        .unwrap();
    user.set_reserved_name("_xlnm.Print_Area", 0, Some("Sheet1!$C:$D"))
        .unwrap();
    let bytes = written(user.get_model());
    let xml = workbook_xml(&bytes);
    assert!(xml.contains(&format!(
        "<definedName name=\"_xlnm.Print_Area\" localSheetId=\"1\">{}</definedName>",
        area.replace('\'', "&apos;")
    )));
    let again = load_from_xlsx_bytes(&bytes, "print", "en", "UTC").unwrap();
    let names: Vec<(String, String)> = again
        .defined_names
        .iter()
        .map(|name| (name.name.clone(), name.formula.clone()))
        .collect();
    assert_eq!(
        names,
        [
            ("_xlnm.Print_Area".to_string(), area.to_string()),
            ("_xlnm.Print_Titles".to_string(), titles.to_string()),
            ("_xlnm.Print_Area".to_string(), "Sheet1!$C:$D".to_string()),
        ]
    );
}
