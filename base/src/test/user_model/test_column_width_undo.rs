#![allow(clippy::unwrap_used)]

use crate::{constants::DEFAULT_COLUMN_WIDTH, UserModel};

#[test]
fn undoing_a_width_on_a_column_without_one_leaves_no_column_record() {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model
        .set_columns_width(0, 2, 2, DEFAULT_COLUMN_WIDTH * 3.0)
        .unwrap();
    assert_eq!(model.get_model().workbook.worksheets[0].cols.len(), 1);
    model.undo().unwrap();
    assert!(model.get_model().workbook.worksheets[0].cols.is_empty());
    model.redo().unwrap();
    assert_eq!(
        model.get_column_width(0, 2).unwrap(),
        DEFAULT_COLUMN_WIDTH * 3.0
    );
}

#[test]
fn a_column_set_back_to_the_default_width_keeps_its_neighbours_in_a_shared_record() {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model
        .set_columns_width(0, 2, 4, DEFAULT_COLUMN_WIDTH * 2.0)
        .unwrap();
    model
        .set_columns_width(0, 3, 3, DEFAULT_COLUMN_WIDTH)
        .unwrap();
    let cols = &model.get_model().workbook.worksheets[0].cols;
    let spans: Vec<(i32, i32)> = cols.iter().map(|col| (col.min, col.max)).collect();
    assert_eq!(spans, [(2, 2), (4, 4)]);
    assert_eq!(model.get_column_width(0, 3).unwrap(), DEFAULT_COLUMN_WIDTH);
}

#[test]
fn a_hidden_or_styled_column_at_the_default_width_keeps_its_record() {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model.set_columns_hidden(0, 2, 2, true).unwrap();
    model
        .set_columns_width(0, 2, 2, DEFAULT_COLUMN_WIDTH)
        .unwrap();
    assert_eq!(model.get_model().workbook.worksheets[0].cols.len(), 1);
}
