#![allow(clippy::unwrap_used)]

use crate::test::user_model::util::new_empty_user_model;
use crate::UserModel;

fn formula_of(model: &UserModel, name: &str) -> Option<String> {
    let sheet_id = model.get_model().workbook.worksheets[0].sheet_id;
    model
        .get_model()
        .workbook
        .defined_names
        .iter()
        .find(|defined| defined.name == name && defined.sheet_id == Some(sheet_id))
        .map(|defined| defined.formula.clone())
}

#[test]
fn a_print_name_keeps_a_union_as_written_and_undo_and_redo_take_it_back_and_bring_it_back() {
    let mut model = new_empty_user_model();
    let area = "Sheet1!$A$1:$H$40,Sheet1!$J$1:$K$5";
    model
        .set_reserved_name("_xlnm.Print_Area", 0, Some(area))
        .unwrap();
    assert_eq!(
        formula_of(&model, "_xlnm.Print_Area").as_deref(),
        Some(area)
    );

    model
        .set_reserved_name("_xlnm.Print_Area", 0, Some("Sheet1!$B$2:$C$3"))
        .unwrap();
    model.undo().unwrap();
    assert_eq!(
        formula_of(&model, "_xlnm.Print_Area").as_deref(),
        Some(area)
    );
    model.undo().unwrap();
    assert_eq!(formula_of(&model, "_xlnm.Print_Area"), None);
    model.redo().unwrap();
    model.redo().unwrap();
    assert_eq!(
        formula_of(&model, "_xlnm.Print_Area").as_deref(),
        Some("Sheet1!$B$2:$C$3")
    );

    model
        .set_reserved_name("_xlnm.Print_Area", 0, None)
        .unwrap();
    assert_eq!(formula_of(&model, "_xlnm.Print_Area"), None);
    model.undo().unwrap();
    assert_eq!(
        formula_of(&model, "_xlnm.Print_Area").as_deref(),
        Some("Sheet1!$B$2:$C$3")
    );
}

#[test]
fn only_names_excel_reserves_are_set_without_the_formula_check() {
    let mut model = new_empty_user_model();
    assert!(model
        .set_reserved_name("Totals", 0, Some("Sheet1!$A$1,Sheet1!$B$1"))
        .is_err());
    assert!(model
        .set_reserved_name("_xlnm.Print_Area", 4, Some("Sheet1!$A$1"))
        .is_err());
    assert_eq!(formula_of(&model, "Totals"), None);
}

#[test]
fn each_piece_of_a_union_name_moves_with_inserted_and_deleted_lines() {
    let mut model = new_empty_user_model();
    model
        .set_reserved_name(
            "_xlnm.Print_Area",
            0,
            Some("Sheet1!$A$1:$H$40,Sheet1!$J$1:$K$5"),
        )
        .unwrap();
    model
        .set_reserved_name("_xlnm.Print_Titles", 0, Some("Sheet1!$A:$B,Sheet1!$1:$2"))
        .unwrap();

    model.insert_rows(0, 1, 2).unwrap();
    assert_eq!(
        formula_of(&model, "_xlnm.Print_Area").as_deref(),
        Some("Sheet1!$A$3:$H$42,Sheet1!$J$3:$K$7")
    );
    assert_eq!(
        formula_of(&model, "_xlnm.Print_Titles").as_deref(),
        Some("Sheet1!$A:$B,Sheet1!$3:$4")
    );

    model.insert_columns(0, 1, 1).unwrap();
    assert_eq!(
        formula_of(&model, "_xlnm.Print_Area").as_deref(),
        Some("Sheet1!$B$3:$I$42,Sheet1!$K$3:$L$7")
    );
    assert_eq!(
        formula_of(&model, "_xlnm.Print_Titles").as_deref(),
        Some("Sheet1!$B:$C,Sheet1!$3:$4")
    );

    model.undo().unwrap();
    model.undo().unwrap();
    assert_eq!(
        formula_of(&model, "_xlnm.Print_Area").as_deref(),
        Some("Sheet1!$A$1:$H$40,Sheet1!$J$1:$K$5")
    );
    assert_eq!(
        formula_of(&model, "_xlnm.Print_Titles").as_deref(),
        Some("Sheet1!$A:$B,Sheet1!$1:$2")
    );
}

#[test]
fn a_print_name_is_written_by_its_sheet_and_the_book_names() {
    let mut model = new_empty_user_model();
    model.new_sheet().unwrap();
    model.flush_send_queue();
    model
        .set_reserved_name("_xlnm.Print_Area", 1, Some("Sheet2!$A$1:$B$2"))
        .unwrap();
    let writes = UserModel::written_by(&model.flush_send_queue()).unwrap();
    assert!(writes.names);
    assert!(writes.anchors.contains(&1));
    assert!(!writes.anchors.contains(&0));
}

#[test]
fn undoing_a_removed_print_name_puts_it_back_where_it_was() {
    let mut model = new_empty_user_model();
    model
        .new_defined_name("Rates", None, "Sheet1!$A$1")
        .unwrap();
    model
        .set_reserved_name("_xlnm.Print_Area", 0, Some("Sheet1!$A$1:$B$2"))
        .unwrap();
    model
        .set_reserved_name("_xlnm.Print_Titles", 0, Some("Sheet1!$1:$1"))
        .unwrap();
    let order = |model: &UserModel| -> Vec<String> {
        model
            .get_model()
            .workbook
            .defined_names
            .iter()
            .map(|defined| defined.name.clone())
            .collect()
    };
    let before = order(&model);
    model
        .set_reserved_name("_xlnm.Print_Area", 0, None)
        .unwrap();
    model.undo().unwrap();
    assert_eq!(order(&model), before);
    model.undo().unwrap();
    model.redo().unwrap();
    assert_eq!(order(&model), before);
}

fn formula_on(model: &UserModel, sheet: usize, name: &str) -> Option<String> {
    let sheet_id = model.get_model().workbook.worksheets[sheet].sheet_id;
    model
        .get_model()
        .workbook
        .defined_names
        .iter()
        .find(|defined| defined.name == name && defined.sheet_id == Some(sheet_id))
        .map(|defined| defined.formula.clone())
}

#[test]
fn renaming_duplicating_and_deleting_sheets_keep_every_piece_of_a_union_name() {
    let mut model = new_empty_user_model();
    model.new_sheet().unwrap();
    model
        .set_reserved_name(
            "_xlnm.Print_Area",
            0,
            Some("Sheet1!$A$1:$B$2,Sheet1!$D$1:$E$2,Sheet2!$C$3"),
        )
        .unwrap();
    model.rename_sheet(0, "Plan").unwrap();
    assert_eq!(
        formula_on(&model, 0, "_xlnm.Print_Area").as_deref(),
        Some("Plan!$A$1:$B$2,Plan!$D$1:$E$2,Sheet2!$C$3")
    );

    model.duplicate_sheet(0).unwrap();
    let copy = model.get_model().workbook.worksheets[1].get_name();
    let quoted = crate::carried::refs::quoted_sheet(&copy);
    assert_eq!(
        formula_on(&model, 1, "_xlnm.Print_Area"),
        Some(format!("{quoted}!$A$1:$B$2,{quoted}!$D$1:$E$2,Sheet2!$C$3"))
    );

    model.delete_sheet(2).unwrap();
    let kept = formula_on(&model, 0, "_xlnm.Print_Area").unwrap();
    assert!(
        kept.starts_with("Plan!$A$1:$B$2,Plan!$D$1:$E$2,") && kept.contains("#REF!"),
        "{kept}"
    );
}

#[test]
fn deleting_a_print_name_from_the_name_list_undoes_like_any_other_change() {
    let mut model = new_empty_user_model();
    let area = "Sheet1!$A$1:$B$2,Sheet1!$D$1:$E$2";
    model
        .set_reserved_name("_xlnm.Print_Area", 0, Some(area))
        .unwrap();
    model
        .delete_defined_name("_xlnm.Print_Area", Some(0))
        .unwrap();
    assert_eq!(formula_of(&model, "_xlnm.Print_Area"), None);
    model.undo().unwrap();
    assert_eq!(
        formula_of(&model, "_xlnm.Print_Area").as_deref(),
        Some(area)
    );
}
