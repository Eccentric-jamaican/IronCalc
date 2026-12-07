#![allow(clippy::unwrap_used)]

use crate::expressions::types::CellReferenceRC;
use crate::model::Model;
use crate::test::util::new_empty_model;
use crate::types::Cell;

#[test]
fn text_that_would_type_as_something_else_gives_an_input_with_a_quote() {
    let mut model = new_empty_model();
    let texts = [
        "=not a formula",
        "+1 555 0100",
        "-x",
        "'quoted",
        "0042",
        "12.5%",
        "$1,200",
        "5/12/2026",
        "TRUE",
        "false",
        "#N/A",
    ];
    for (row, text) in texts.iter().enumerate() {
        model
            .set_cell_with_string(0, row as i32 + 1, 1, text, 0)
            .unwrap();
    }
    for (row, text) in texts.iter().enumerate() {
        let row = row as i32 + 1;
        let input = model.get_cell_input(0, row, 1).unwrap();
        assert_eq!(input, format!("'{text}"), "{text}");
        model.set_user_input(0, row, 2, input).unwrap();
        assert_eq!(
            model.get_cell_value_by_index(0, row, 2).unwrap(),
            crate::cell::CellValue::String(text.to_string()),
            "{text}"
        );
    }
}

#[test]
fn other_cells_give_the_input_they_were_typed_with() {
    let mut model = new_empty_model();
    model._set("A1", "hello");
    model._set("A2", "'0042");
    model._set("A3", "42");
    model._set("A4", "=A3*2");
    model._set("A5", "TRUE");
    model._set("A6", "");
    model._set("A7", "-");
    model.evaluate();
    let inputs: Vec<String> = (1..=7)
        .map(|row| model.get_cell_input(0, row, 1).unwrap())
        .collect();
    assert_eq!(inputs, ["hello", "'0042", "42", "=A3*2", "TRUE", "", "-"]);
}

fn held(model: &Model, row: i32) -> Cell {
    Cell::clone(&model.workbook.worksheet(0).unwrap().cell(row, 1).unwrap())
}

fn at(row: i32) -> CellReferenceRC {
    CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row,
        column: 1,
    }
}

#[test]
fn a_cell_held_apart_gives_the_input_it_gave_in_its_place() {
    let mut model = new_empty_model();
    model._set("A1", "45000");
    let mut dated = model.get_style_for_cell(0, 1, 1).unwrap();
    dated.num_fmt = "dd/mm/yyyy".to_string();
    model.set_cell_style(0, 1, 1, &dated).unwrap();
    model.set_cell_with_string(0, 2, 1, "0042", 0).unwrap();
    model._set("A3", "'quoted");
    model._set("A4", "=A1+1");
    model._set("A5", "hello");
    model.evaluate();
    let kept: Vec<(Cell, String)> = (1..=5)
        .map(|row| (held(&model, row), model.get_cell_input(0, row, 1).unwrap()))
        .collect();
    assert_eq!(kept[0].1, "15/03/2023");
    for (row, (cell, input)) in (1..).zip(&kept) {
        assert_eq!(&model.input_of(0, cell, &at(row), None).unwrap(), input);
    }
    let mut general = model.get_style_for_cell(0, 1, 1).unwrap();
    general.num_fmt = "general".to_string();
    model.set_cell_style(0, 1, 1, &general).unwrap();
    model._set("A5", "bye");
    model.evaluate();
    assert_eq!(model.get_cell_input(0, 1, 1).unwrap(), "45000");
    for (row, (cell, input)) in (1..).zip(&kept) {
        assert_eq!(&model.input_of(0, cell, &at(row), None).unwrap(), input);
    }
}

#[test]
fn a_formula_given_apart_is_read_in_place_of_the_one_its_cell_names() {
    let mut model = new_empty_model();
    model._set("A1", "=B1+1");
    model.evaluate();
    let index = held(&model, 1).get_formula().unwrap() as usize;
    let formula = model.parsed_formulas[0][index].0.clone();
    model._set("A1", "=C1*2");
    model.evaluate();
    let now = held(&model, 1);
    assert_eq!(model.input_of(0, &now, &at(1), None).unwrap(), "=C1*2");
    assert_eq!(
        model.input_of(0, &now, &at(1), Some(&formula)).unwrap(),
        "=B1+1"
    );
}
