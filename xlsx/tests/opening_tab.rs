#![allow(clippy::unwrap_used)]
#![allow(clippy::panic)]

use std::io::{Cursor, Read, Write};

use ironcalc::export::save_xlsx_to_writer;
use ironcalc::import::load_from_xlsx_bytes;
use ironcalc_base::types::SheetState;
use ironcalc_base::Model;

fn written(model: &Model) -> Vec<u8> {
    save_xlsx_to_writer(model, Cursor::new(Vec::new()))
        .unwrap()
        .into_inner()
}

fn part(bytes: &[u8], name: &str) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn with_part(bytes: &[u8], wanted: &str, edit: impl Fn(&str) -> String) -> Vec<u8> {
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
        let text = if name == wanted { edit(&text) } else { text };
        writer.start_file(name.as_str(), options).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn opened_on(tab: u32) -> Model<'static> {
    let mut model = Model::new_empty("tabs", "en", "UTC", "en").unwrap();
    model.add_sheet("Second").unwrap();
    model.add_sheet("Third").unwrap();
    let bytes = with_part(&written(&model), "xl/workbook.xml", |text| {
        text.replace("activeTab=\"0\"", &format!("activeTab=\"{tab}\""))
    });
    let workbook = load_from_xlsx_bytes(&bytes, "tabs", "en", "UTC").unwrap();
    Model::from_workbook(workbook, "en").unwrap()
}

fn selected_tabs(bytes: &[u8], count: usize) -> Vec<usize> {
    (1..=count)
        .filter(|number| {
            part(bytes, &format!("xl/worksheets/sheet{number}.xml")).contains("tabSelected=\"1\"")
        })
        .collect()
}

#[test]
fn a_download_opens_on_the_tab_the_workbook_opened_on() {
    let bytes = written(&opened_on(2));
    assert!(
        part(&bytes, "xl/workbook.xml").contains("activeTab=\"2\""),
        "{}",
        part(&bytes, "xl/workbook.xml")
    );
    assert_eq!(selected_tabs(&bytes, 3), [3]);
}

#[test]
fn the_opening_tab_stays_with_its_sheet_when_an_earlier_sheet_is_deleted() {
    let mut model = opened_on(2);
    model.delete_sheet(0).unwrap();
    let bytes = written(&model);
    assert!(part(&bytes, "xl/workbook.xml").contains("activeTab=\"1\""));
    assert_eq!(selected_tabs(&bytes, 2), [2]);
}

#[test]
fn a_hidden_or_deleted_opening_tab_gives_way_to_the_first_visible_tab() {
    let mut hidden = opened_on(2);
    hidden.set_sheet_state(0, SheetState::Hidden).unwrap();
    hidden.set_sheet_state(2, SheetState::Hidden).unwrap();
    let bytes = written(&hidden);
    assert!(part(&bytes, "xl/workbook.xml").contains("activeTab=\"1\""));
    assert_eq!(selected_tabs(&bytes, 3), [2]);

    let mut deleted = opened_on(2);
    deleted.delete_sheet(2).unwrap();
    let bytes = written(&deleted);
    assert!(part(&bytes, "xl/workbook.xml").contains("activeTab=\"0\""));
    assert_eq!(selected_tabs(&bytes, 2), [1]);
}

#[test]
fn a_sheet_added_after_the_opening_tab_was_deleted_does_not_become_the_opening_tab() {
    let mut deleted = opened_on(2);
    deleted.delete_sheet(2).unwrap();
    deleted.add_sheet("Replacement").unwrap();
    let bytes = written(&deleted);
    assert!(
        part(&bytes, "xl/workbook.xml").contains("activeTab=\"0\""),
        "{}",
        part(&bytes, "xl/workbook.xml")
    );
    assert_eq!(selected_tabs(&bytes, 3), [1]);

    let mut user_model = ironcalc_base::UserModel::from_model(opened_on(2));
    user_model.delete_sheet(2).unwrap();
    user_model.new_sheet().unwrap();
    let bytes = written(user_model.get_model());
    assert!(part(&bytes, "xl/workbook.xml").contains("activeTab=\"0\""));
    user_model.undo().unwrap();
    user_model.undo().unwrap();
    let bytes = written(user_model.get_model());
    assert!(part(&bytes, "xl/workbook.xml").contains("activeTab=\"2\""));
}
