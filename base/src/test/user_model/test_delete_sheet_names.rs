#![allow(clippy::unwrap_used)]

use crate::test::user_model::util::new_empty_user_model;
use crate::UserModel;

fn workbook_with_settings() -> UserModel<'static> {
    let mut model = new_empty_user_model();
    model.new_sheet().unwrap();
    model.rename_sheet(1, "Settings").unwrap();
    model.set_user_input(1, 1, 2, "0.05").unwrap();
    model.set_user_input(1, 2, 2, "0.25").unwrap();
    model
        .new_defined_name("Rate", None, "Settings!$B$1")
        .unwrap();
    model
        .new_defined_name("Local", Some(1), "Settings!$B$2")
        .unwrap();
    model
        .new_defined_name("Both", None, "LAMBDA(x,x*Settings!$B$1)")
        .unwrap();
    model.set_user_input(1, 3, 2, "=Local*2").unwrap();
    model.set_user_input(0, 1, 1, "7").unwrap();
    model.set_user_input(0, 1, 3, "=Settings!B1*2").unwrap();
    model.set_user_input(0, 2, 3, "=Rate").unwrap();
    model
        .set_user_input(0, 3, 3, "=SUM(Settings!B1:B2)+A1")
        .unwrap();
    model.set_user_input(0, 4, 3, "=A1+1").unwrap();
    model
}

fn shown(model: &UserModel, row: i32, column: i32) -> String {
    model.get_formatted_cell_value(0, row, column).unwrap()
}

fn formula(model: &UserModel, row: i32, column: i32) -> String {
    model.get_cell_content(0, row, column).unwrap()
}

#[test]
fn deleting_a_sheet_removes_its_names_and_cuts_references_to_it() {
    let mut model = workbook_with_settings();
    model.delete_sheet(1).unwrap();

    let names = model.get_defined_name_list();
    let listed: Vec<(&str, Option<u32>)> = names
        .iter()
        .map(|(name, scope, _)| (name.as_str(), *scope))
        .collect();
    assert_eq!(listed, [("Rate", None), ("Both", None)]);
    assert_eq!(names[0].2, "#REF!");
    assert!(names[1].2.contains("x*#REF!"), "{}", names[1].2);
    assert!(!names[1].2.contains("Settings"), "{}", names[1].2);
    assert_eq!(formula(&model, 1, 3), "=#REF!*2");
    assert_eq!(formula(&model, 3, 3), "=SUM(#REF!)+A1");
    assert_eq!(formula(&model, 4, 3), "=A1+1");
    assert_eq!(shown(&model, 1, 3), "#REF!");
    assert_eq!(shown(&model, 2, 3), "#REF!");
    assert_eq!(shown(&model, 3, 3), "#REF!");
    assert_eq!(shown(&model, 4, 3), "8");
}

#[test]
fn a_sheet_that_takes_the_deleted_name_picks_up_no_old_reference() {
    let mut model = workbook_with_settings();
    model.delete_sheet(1).unwrap();
    model.new_sheet().unwrap();
    model.rename_sheet(1, "Settings").unwrap();
    model.set_user_input(1, 1, 2, "100").unwrap();
    model.set_user_input(1, 2, 2, "200").unwrap();
    model.set_user_input(1, 4, 1, "=Local").unwrap();

    assert_eq!(shown(&model, 1, 3), "#REF!");
    assert_eq!(shown(&model, 2, 3), "#REF!");
    assert_eq!(shown(&model, 3, 3), "#REF!");
    assert_eq!(
        model.get_formatted_cell_value(1, 4, 1).unwrap(),
        "#NAME?".to_string()
    );
    assert_eq!(model.get_defined_name_list().len(), 2);
}

#[test]
fn undoing_a_sheet_delete_brings_back_its_names_and_formulas_exactly() {
    let mut model = workbook_with_settings();
    let names = model.get_defined_name_list();
    model.delete_sheet(1).unwrap();
    model.undo().unwrap();

    assert_eq!(model.get_defined_name_list(), names);
    assert_eq!(formula(&model, 1, 3), "=Settings!B1*2");
    assert_eq!(formula(&model, 2, 3), "=Rate");
    assert_eq!(formula(&model, 3, 3), "=SUM(Settings!B1:B2)+A1");
    assert_eq!(shown(&model, 1, 3), "0.1");
    assert_eq!(shown(&model, 2, 3), "0.05");
    assert_eq!(shown(&model, 3, 3), "7.3");
    assert_eq!(
        model.get_formatted_cell_value(1, 3, 2).unwrap(),
        "0.5".to_string()
    );

    model.redo().unwrap();
    assert_eq!(model.get_defined_name_list().len(), 2);
    assert_eq!(formula(&model, 1, 3), "=#REF!*2");
    assert_eq!(shown(&model, 2, 3), "#REF!");

    model.undo().unwrap();
    assert_eq!(model.get_defined_name_list(), names);
    assert_eq!(shown(&model, 3, 3), "7.3");
}

#[test]
fn a_name_left_scoped_to_a_missing_sheet_is_not_listed_as_a_workbook_name() {
    let mut model = workbook_with_settings();
    model.delete_sheet(1).unwrap();
    let mut raw = model.get_model().workbook.clone();
    raw.defined_names.push(crate::types::DefinedName {
        name: "Stale".to_string(),
        formula: "Sheet1!$A$1".to_string(),
        sheet_id: Some(99),
    });
    let mut stale = crate::Model::from_workbook(raw, "en").unwrap();
    stale.set_user_input(0, 9, 1, "=Stale".to_string()).unwrap();
    stale.evaluate();
    assert_eq!(
        stale.get_formatted_cell_value(0, 9, 1).unwrap(),
        "#NAME?".to_string()
    );
    assert!(stale
        .get_defined_name_list()
        .iter()
        .all(|(name, _, _)| name != "Stale"));
}

#[test]
fn undoing_an_added_sheet_leaves_a_formula_naming_it_as_it_was() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "=Data!A1+1").unwrap();
    model.add_sheet("Data").unwrap();
    model.set_user_input(1, 1, 1, "4").unwrap();
    assert_eq!(shown(&model, 1, 1), "5");
    model.undo().unwrap();
    model.undo().unwrap();
    assert_eq!(formula(&model, 1, 1), "=Data!A1+1");
    model.add_sheet("Data").unwrap();
    model.set_user_input(1, 1, 1, "6").unwrap();
    assert_eq!(shown(&model, 1, 1), "7");

    model.duplicate_sheet(1).unwrap();
    let copy = model.get_model().workbook.worksheets[2].name.clone();
    model
        .set_user_input(0, 2, 1, &format!("='{copy}'!A1"))
        .unwrap();
    model.undo().unwrap();
    model.undo().unwrap();
    assert_eq!(formula(&model, 1, 1), "=Data!A1+1");
    assert_eq!(shown(&model, 1, 1), "7");
}
