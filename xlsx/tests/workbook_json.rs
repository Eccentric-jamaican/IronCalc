#![allow(clippy::unwrap_used)]
#![allow(clippy::panic)]

use std::path::{Path, PathBuf};

use ironcalc::import::load_from_xlsx_bytes;
use ironcalc_base::types::Workbook;
use ironcalc_base::UserModel;

fn workbooks(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            workbooks(&path, found);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "xlsx")
        {
            found.push(path);
        }
    }
}

fn round_trip(workbook: &Workbook) -> Workbook {
    let text = serde_json::to_string(workbook).unwrap();
    serde_json::from_str(&text).unwrap()
}

// Every workbook the importer can read comes back from JSON exactly as it was:
// cells, styles, merges, comments, links, conditional formats, names and all.
#[test]
fn every_test_workbook_round_trips_through_json() {
    let mut found = Vec::new();
    workbooks(Path::new("tests"), &mut found);
    found.sort();
    let mut checked = 0;
    for path in found {
        let bytes = std::fs::read(&path).unwrap();
        let Ok(workbook) = load_from_xlsx_bytes(&bytes, "json", "en", "UTC") else {
            continue;
        };
        let back = round_trip(&workbook);
        if back != workbook {
            let first = serde_json::to_string(&workbook).unwrap();
            let second = serde_json::to_string(&back).unwrap();
            let at = first
                .bytes()
                .zip(second.bytes())
                .position(|(a, b)| a != b)
                .unwrap_or(0);
            let from = at.saturating_sub(200);
            panic!(
                "{} changed through JSON at {at}: {} | {}",
                path.display(),
                &first[from..(at + 200).min(first.len())],
                &second[from..(at + 200).min(second.len())]
            );
        }
        checked += 1;
    }
    assert!(checked > 100, "only {checked} workbooks were read");
}

// A workbook made by editing keeps what the edits added, including the parts
// keyed by more than a number, such as the link on a cell.
#[test]
fn an_edited_workbook_round_trips_through_json() {
    let mut model = UserModel::new_empty("json", "en", "UTC", "en").unwrap();
    model
        .set_user_input(0, 1, 1, "https://example.com")
        .unwrap();
    model.set_user_input(0, 2, 1, "=SEQUENCE(3)").unwrap();
    model.set_user_input(0, 3, 3, "'0042").unwrap();
    for column in 1..=40 {
        model
            .set_user_input(0, 9, column, &format!("{}", column * 3))
            .unwrap();
    }
    model.new_sheet().unwrap();
    model.hide_sheet(1).unwrap();
    model.set_frozen_rows_count(0, 2).unwrap();
    model.new_defined_name("rate", None, "Sheet1!$C$3").unwrap();
    let workbook = &model.get_model().workbook;
    assert!(!workbook.worksheets[0].links.is_empty());
    let back = round_trip(workbook);
    assert!(&back == workbook);
    let reopened = UserModel::from_model(ironcalc_base::Model::from_workbook(back, "en").unwrap());
    assert_eq!(reopened.get_formatted_cell_value(0, 4, 1).unwrap(), "3");
    assert_eq!(reopened.get_cell_content(0, 3, 3).unwrap(), "'0042");
}

// A workbook stored before it kept the opening tab, the theme's system colours
// and the theme fonts reads with the values IronCalc wrote before.
#[test]
fn a_workbook_stored_without_the_opening_tab_or_theme_details_reads_with_their_defaults() {
    let model = ironcalc_base::Model::new_empty("json", "en", "UTC", "en").unwrap();
    let mut stored = serde_json::to_value(&model.workbook).unwrap();
    stored.as_object_mut().unwrap().remove("opening_sheet_id");
    let theme = stored["theme"].as_object_mut().unwrap();
    for field in ["system_colors", "major_font", "minor_font"] {
        assert!(theme.remove(field).is_some(), "{field}");
    }
    let back: Workbook = serde_json::from_value(stored).unwrap();
    assert_eq!(back.opening_sheet_id, None);
    assert_eq!(back.theme, ironcalc_base::types::Theme::default());
    assert!(back == model.workbook);
}
