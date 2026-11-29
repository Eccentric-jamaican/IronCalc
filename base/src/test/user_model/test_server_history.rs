#![allow(clippy::unwrap_used)]

use crate::{expressions::types::CellReferenceIndex, test::util::new_empty_model, UserModel};

fn cell(row: i32, column: i32) -> CellReferenceIndex {
    CellReferenceIndex {
        sheet: 0,
        row,
        column,
    }
}

// A change taken from the send queue can be undone later by applying its
// inverse, which is what a server keeping one history per person needs.
#[test]
fn inverted_diffs_undo_a_change_and_inverting_again_redoes_it() {
    let mut model = UserModel::from_model(new_empty_model());
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.flush_send_queue();
    model.set_user_input(0, 1, 1, "2").unwrap();
    model.set_user_input(0, 1, 2, "=A1*10").unwrap();
    model.insert_rows(0, 5, 2).unwrap();
    let change = model.flush_send_queue();

    let undo = UserModel::invert_diffs(&change).unwrap();
    model.apply_external_diffs(&undo).unwrap();
    assert_eq!(model.get_cell_content(0, 1, 1).unwrap(), "1");
    assert_eq!(model.get_cell_content(0, 1, 2).unwrap(), "");

    let redo = UserModel::invert_diffs(&undo).unwrap();
    model.apply_external_diffs(&redo).unwrap();
    assert_eq!(model.get_cell_content(0, 1, 1).unwrap(), "2");
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "20");
}

#[test]
fn inverting_what_is_not_a_send_queue_fails() {
    assert!(UserModel::invert_diffs(b"not a queue").is_err());
}

// With evaluation paused, the caller evaluates only what its edits touched.
#[test]
fn a_paused_model_evaluates_only_the_cells_given() {
    let mut model = UserModel::from_model(new_empty_model());
    model.set_user_input(0, 1, 1, "2").unwrap();
    model.set_user_input(0, 1, 2, "=A1*10").unwrap();
    model.set_user_input(0, 1, 3, "=7").unwrap();
    model.evaluate();
    model.pause_evaluation();
    model.set_user_input(0, 1, 1, "3").unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "20");
    let ran = model.evaluate_changed(&[cell(1, 1)]).unwrap();
    assert_eq!(ran, vec![cell(1, 2)]);
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "30");
}

// A server that keeps its own history forgets the model's, so it does not grow.
#[test]
fn forgetting_the_history_leaves_nothing_to_undo_or_redo() {
    let mut model = UserModel::from_model(new_empty_model());
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.set_user_input(0, 1, 1, "2").unwrap();
    model.undo().unwrap();
    assert!(model.can_undo() && model.can_redo());
    model.forget_history();
    assert!(!model.can_undo() && !model.can_redo());
    assert_eq!(model.get_cell_content(0, 1, 1).unwrap(), "1");
}

// Filling copies a formula and moves its relative references, as Excel does.
#[test]
fn a_copied_formula_moves_its_references() {
    let mut model = UserModel::from_model(new_empty_model());
    let copied = model
        .extend_copied_value("=A1+$B$1", &cell(1, 3), &cell(4, 5))
        .unwrap();
    assert_eq!(copied, "=C4+$B$1");
}
