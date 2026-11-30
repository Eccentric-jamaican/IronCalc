#![allow(clippy::unwrap_used)]

use crate::{test::util::new_empty_model, UserModel};

fn sizes(model: &UserModel) -> (f64, bool, f64, bool) {
    let worksheet = &model.get_model().workbook.worksheets[0];
    let height = worksheet
        .rows
        .iter()
        .find(|row| row.r == 5)
        .map(|row| row.height)
        .unwrap();
    (
        worksheet.get_actual_column_width(5).unwrap(),
        worksheet.is_column_hidden(5).unwrap(),
        height,
        worksheet.is_row_hidden(5).unwrap(),
    )
}

fn hidden_column_and_row() -> UserModel<'static> {
    let mut model = UserModel::from_model(new_empty_model());
    model.set_columns_width(0, 5, 5, 150.0).unwrap();
    model.set_columns_hidden(0, 5, 5, true).unwrap();
    model.set_rows_height(0, 5, 5, 40.0).unwrap();
    model.set_rows_hidden(0, 5, 5, true).unwrap();
    model.flush_send_queue();
    model.forget_history();
    model
}

// A hidden column reads as 0 wide and a hidden row as 0 high, but they keep
// their size for when they are shown again; undoing a resize of one must
// bring that size back, not 0.
#[test]
fn undoing_a_resize_of_a_hidden_column_or_row_brings_back_its_size() {
    let mut model = hidden_column_and_row();
    let before = sizes(&model);
    model.set_columns_width(0, 5, 5, 200.0).unwrap();
    model.set_rows_height(0, 5, 5, 60.0).unwrap();
    model.undo().unwrap();
    model.undo().unwrap();
    assert_eq!(sizes(&model), before);
}

#[test]
fn undoing_a_resize_of_a_hidden_column_or_row_from_its_diffs_brings_back_its_size() {
    let mut model = hidden_column_and_row();
    let before = sizes(&model);
    model.set_columns_width(0, 5, 5, 200.0).unwrap();
    model.set_rows_height(0, 5, 5, 60.0).unwrap();
    let change = model.flush_send_queue();
    model
        .apply_external_diffs(&UserModel::invert_diffs(&change).unwrap())
        .unwrap();
    assert_eq!(sizes(&model), before);
}

// Typing into a cell fits its row to the text. A hidden row reads as 0 high,
// so it was grown to fit and undo then set it to 0.
#[test]
fn typing_into_a_hidden_row_and_undoing_keeps_its_height() {
    let mut model = hidden_column_and_row();
    let before = sizes(&model);
    model.set_user_input(0, 5, 1, "typed").unwrap();
    assert_eq!(sizes(&model), before);
    let change = model.flush_send_queue();
    model
        .apply_external_diffs(&UserModel::invert_diffs(&change).unwrap())
        .unwrap();
    assert_eq!(sizes(&model), before);
}
