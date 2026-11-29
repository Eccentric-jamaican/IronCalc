#![allow(clippy::unwrap_used)]
#![allow(clippy::panic)]

use std::io::{Cursor, Read, Write};

use ironcalc::export::save_xlsx_to_writer;
use ironcalc::import::load_from_xlsx_bytes;
use ironcalc_base::Model;

fn written(model: &Model) -> Vec<u8> {
    save_xlsx_to_writer(model, Cursor::new(Vec::new()))
        .unwrap()
        .into_inner()
}

fn parts(bytes: &[u8]) -> Vec<(String, String)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut found = Vec::new();
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).unwrap();
        if file.is_dir() {
            continue;
        }
        let mut text = String::new();
        file.read_to_string(&mut text).unwrap();
        found.push((file.name().unwrap().to_string(), text));
    }
    found
}

fn zipped(parts: &[(String, String)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, text) in parts {
        writer.start_file(name.as_str(), options).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn edited(bytes: &[u8], part: &str, edit: impl Fn(&str) -> String) -> Vec<u8> {
    let changed: Vec<(String, String)> = parts(bytes)
        .into_iter()
        .map(|(name, text)| {
            let text = if name == part { edit(&text) } else { text };
            (name, text)
        })
        .collect();
    zipped(&changed)
}

fn plain_workbook() -> Vec<u8> {
    let mut model = Model::new_empty("fonts", "en", "UTC", "en").unwrap();
    model.set_user_input(0, 1, 1, "text".to_string()).unwrap();
    model.evaluate();
    written(&model)
}

#[test]
fn a_fractional_font_size_survives_a_round_trip() {
    let bytes = edited(&plain_workbook(), "xl/styles.xml", |text| {
        text.replacen("<sz val=\"12\"/>", "<sz val=\"9.85\"/>", 1)
    });
    let workbook = load_from_xlsx_bytes(&bytes, "fonts", "en", "UTC").unwrap();
    assert_eq!(workbook.styles.fonts[0].sz, 9.85);
    let model = Model::from_workbook(workbook, "en").unwrap();
    let again = load_from_xlsx_bytes(&written(&model), "fonts", "en", "UTC").unwrap();
    assert_eq!(again.styles.fonts[0].sz, 9.85);
}

#[test]
fn a_font_without_a_name_is_written_back_without_one() {
    let bytes = edited(&plain_workbook(), "xl/styles.xml", |text| {
        let start = text.find("<name val=").unwrap();
        let end = start + text[start..].find("/>").unwrap() + 2;
        format!("{}{}", &text[..start], &text[end..])
    });
    let workbook = load_from_xlsx_bytes(&bytes, "fonts", "en", "UTC").unwrap();
    assert_eq!(workbook.styles.fonts[0].name, "");
    let model = Model::from_workbook(workbook, "en").unwrap();
    let styles = parts(&written(&model))
        .into_iter()
        .find(|(name, _)| name == "xl/styles.xml")
        .unwrap()
        .1;
    let first_font = &styles[styles.find("<font>").unwrap()..styles.find("</font>").unwrap()];
    assert!(!first_font.contains("<name"), "{first_font}");
}

#[test]
fn frozen_rows_survive_a_sheet_with_two_windows() {
    let mut model = Model::new_empty("panes", "en", "UTC", "en").unwrap();
    model.set_frozen_rows(0, 3).unwrap();
    let bytes = edited(&written(&model), "xl/worksheets/sheet1.xml", |text| {
        let start = text.find("<sheetView ").unwrap();
        let end = text.find("</sheetView>").unwrap() + "</sheetView>".len();
        let view = &text[start..end];
        let second = view.replace("workbookViewId=\"0\"", "workbookViewId=\"1\"");
        format!("{}{view}{second}{}", &text[..start], &text[end..])
    });
    let workbook = load_from_xlsx_bytes(&bytes, "panes", "en", "UTC").unwrap();
    assert_eq!(workbook.worksheets[0].frozen_rows, 3);
}

#[test]
fn a_font_outside_the_theme_stays_outside_it() {
    let bytes = edited(&plain_workbook(), "xl/styles.xml", |text| {
        let start = text.find("<scheme ").unwrap();
        let end = start + text[start..].find("/>").unwrap() + 2;
        format!("{}{}", &text[..start], &text[end..]).replacen(
            "<name val=\"Inter\"/>",
            "<name val=\"Times New Roman\"/>",
            1,
        )
    });
    let workbook = load_from_xlsx_bytes(&bytes, "fonts", "en", "UTC").unwrap();
    let model = Model::from_workbook(workbook, "en").unwrap();
    let styles = parts(&written(&model))
        .into_iter()
        .find(|(name, _)| name == "xl/styles.xml")
        .unwrap()
        .1;
    let first_font = &styles[styles.find("<font>").unwrap()..styles.find("</font>").unwrap()];
    assert!(first_font.contains("Times New Roman"), "{first_font}");
    assert!(!first_font.contains("<scheme"), "{first_font}");
}

fn frozen_rows_after(pane_edit: impl Fn(&str) -> String) -> i32 {
    let mut model = Model::new_empty("panes", "en", "UTC", "en").unwrap();
    model.set_frozen_rows(0, 3).unwrap();
    let bytes = edited(&written(&model), "xl/worksheets/sheet1.xml", pane_edit);
    let workbook = load_from_xlsx_bytes(&bytes, "panes", "en", "UTC").unwrap();
    workbook.worksheets[0].frozen_rows
}

#[test]
fn a_split_written_as_a_decimal_still_freezes_its_rows() {
    let rows = frozen_rows_after(|text| text.replace("ySplit=\"3\"", "ySplit=\"3.0\""));
    assert_eq!(rows, 3);
}

#[test]
fn panes_frozen_after_a_split_are_frozen() {
    let rows = frozen_rows_after(|text| text.replace("state=\"frozen\"", "state=\"frozenSplit\""));
    assert_eq!(rows, 3);
}
