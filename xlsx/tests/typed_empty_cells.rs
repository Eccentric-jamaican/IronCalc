#![allow(clippy::unwrap_used)]
#![allow(clippy::panic)]

use std::io::{Cursor, Read, Write};

use ironcalc::export::save_xlsx_to_writer;
use ironcalc::import::load_from_xlsx_bytes;
use ironcalc_base::types::Cell;
use ironcalc_base::Model;

fn written(model: &Model) -> Vec<u8> {
    save_xlsx_to_writer(model, Cursor::new(Vec::new()))
        .unwrap()
        .into_inner()
}

fn with_sheet(bytes: &[u8], edit: impl Fn(&str) -> String) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).unwrap();
        if file.is_dir() {
            continue;
        }
        let name = file.name().unwrap().to_string();
        let mut text = String::new();
        file.read_to_string(&mut text).unwrap();
        let text = if name == "xl/worksheets/sheet1.xml" {
            edit(&text)
        } else {
            text
        };
        writer.start_file(name.as_str(), options).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn sheet_xml(bytes: &[u8]) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

#[test]
fn a_typed_cell_without_a_value_stays_empty() {
    let mut model = Model::new_empty("typed", "en", "UTC", "en").unwrap();
    model.set_user_input(0, 1, 1, "text".to_string()).unwrap();
    model.evaluate();
    let bytes = with_sheet(&written(&model), |text| {
        text.replacen(
            "</row>",
            r#"<c r="B1" s="0" t="n"/><c r="C1" t="b"/><c r="D1" t="str"/><c r="E1" t="e"/><c r="F1" t="s"/></row>"#,
            1,
        )
    });
    let workbook = load_from_xlsx_bytes(&bytes, "typed", "en", "UTC").unwrap();
    let worksheet = &workbook.worksheets[0];
    let filled: Vec<String> = [(2, "B1"), (3, "C1"), (4, "D1"), (5, "E1"), (6, "F1")]
        .into_iter()
        .filter_map(|(column, name)| {
            match worksheet.cell(1, column).map(|cell| cell.into_owned()) {
                Some(Cell::EmptyCell { .. }) => None,
                other => Some(format!("{name} became {other:?}")),
            }
        })
        .collect();
    assert!(filled.is_empty(), "{filled:#?}");
    let model = Model::from_workbook(workbook, "en").unwrap();
    let again = sheet_xml(&written(&model));
    for name in ["B1", "C1", "D1", "E1", "F1"] {
        let start = again.find(&format!("r=\"{name}\"")).unwrap();
        let cell = &again[start..start + again[start..].find("/>").unwrap()];
        assert!(!cell.contains("<v>"), "{name} was written as {cell}");
    }
}
