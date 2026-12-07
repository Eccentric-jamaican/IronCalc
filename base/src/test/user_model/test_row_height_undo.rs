#![allow(clippy::unwrap_used)]

use crate::{constants::DEFAULT_ROW_HEIGHT, UserModel};

#[test]
fn undoing_a_height_on_a_row_without_one_leaves_no_row_record() {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model
        .set_rows_height(0, 3, 4, DEFAULT_ROW_HEIGHT * 2.0)
        .unwrap();
    assert_eq!(model.get_model().workbook.worksheets[0].rows.len(), 2);
    model.undo().unwrap();
    assert!(model.get_model().workbook.worksheets[0].rows.is_empty());
    model.redo().unwrap();
    assert_eq!(
        model.get_row_height(0, 3).unwrap(),
        DEFAULT_ROW_HEIGHT * 2.0
    );
    assert_eq!(
        model.get_row_height(0, 4).unwrap(),
        DEFAULT_ROW_HEIGHT * 2.0
    );
}

#[test]
fn a_hidden_row_at_the_default_height_keeps_its_record() {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model.set_rows_hidden(0, 2, 2, true).unwrap();
    model.set_rows_height(0, 2, 2, DEFAULT_ROW_HEIGHT).unwrap();
    let rows = &model.get_model().workbook.worksheets[0].rows;
    assert_eq!(rows.len(), 1);
    assert!(rows[0].hidden);
}

#[test]
fn a_row_with_another_height_keeps_its_record() {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model
        .set_rows_height(0, 2, 2, DEFAULT_ROW_HEIGHT + 1.0)
        .unwrap();
    assert_eq!(model.get_model().workbook.worksheets[0].rows.len(), 1);
    assert_eq!(
        model.get_row_height(0, 2).unwrap(),
        DEFAULT_ROW_HEIGHT + 1.0
    );
}
