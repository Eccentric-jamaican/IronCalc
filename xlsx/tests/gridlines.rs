#![allow(clippy::unwrap_used)]
#![allow(clippy::panic)]

use std::io::{Cursor, Read, Write};

use ironcalc::export::save_xlsx_to_writer;
use ironcalc::import::{load_from_xlsx, load_from_xlsx_bytes};
use ironcalc_base::Model;

#[test]
fn test_gridlines_issue_1269() {
    let model = load_from_xlsx("tests/gridlines_issue_1269.xlsx", "en", "UTC", "en").unwrap();

    // sheet 0 has no gridlines
    let sheet0 = model.workbook.worksheet(0).unwrap();
    assert!(!sheet0.show_grid_lines);

    // sheet 1 has no gridlines
    let sheet1 = model.workbook.worksheet(1).unwrap();
    assert!(!sheet1.show_grid_lines);

    let sheet2 = model.workbook.worksheet(2).unwrap();
    assert!(sheet2.show_grid_lines);
}

fn with_grid_lines(bytes: &[u8], values: &[&str]) -> Vec<u8> {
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
        for (number, value) in values.iter().enumerate() {
            if name == format!("xl/worksheets/sheet{}.xml", number + 1) {
                text = text.replace(
                    "<sheetView workbookViewId=\"0\"",
                    &format!("<sheetView workbookViewId=\"0\" showGridLines=\"{value}\""),
                );
            }
        }
        writer.start_file(name.as_str(), options).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn grid_lines_written_as_true_false_one_or_zero_read_as_on_or_off() {
    let mut model = Model::new_empty("grid", "en", "UTC", "en").unwrap();
    for name in ["Two", "Three", "Four"] {
        model.add_sheet(name).unwrap();
    }
    let bytes = save_xlsx_to_writer(&model, Cursor::new(Vec::new()))
        .unwrap()
        .into_inner();
    let bytes = with_grid_lines(&bytes, &["true", "false", "1", "0"]);
    let workbook = load_from_xlsx_bytes(&bytes, "grid", "en", "UTC").unwrap();
    let shown: Vec<bool> = workbook
        .worksheets
        .iter()
        .map(|sheet| sheet.show_grid_lines)
        .collect();
    assert_eq!(shown, [true, false, true, false]);
}
