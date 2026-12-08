#![allow(clippy::unwrap_used)]

use crate::cell::CellValue;
use crate::test::util::new_empty_model;
use crate::FormulaResult;

fn number(value: f64) -> FormulaResult {
    FormulaResult::Value(CellValue::Number(value))
}

#[test]
fn a_relative_reference_moves_from_the_anchor_to_the_cell_read() {
    let mut model = new_empty_model();
    model._set("A1", "2");
    model._set("A3", "5");
    model.evaluate();
    let at_b1 = model
        .evaluate_formula_at(0, (1, 2), "A1*10", (1, 2))
        .unwrap();
    let at_b3 = model
        .evaluate_formula_at(0, (1, 2), "A1*10", (3, 2))
        .unwrap();
    let absolute = model
        .evaluate_formula_at(0, (1, 2), "$A$1*10", (3, 2))
        .unwrap();
    assert_eq!(at_b1, number(20.0));
    assert_eq!(at_b3, number(50.0));
    assert_eq!(absolute, number(20.0));
}

#[test]
fn a_range_gives_its_area_and_a_whole_column_stops_at_the_used_area() {
    let mut model = new_empty_model();
    model._set("D1", "Open");
    model._set("D2", "Closed");
    model._set("D3", "=UPPER(\"held\")");
    model.evaluate();
    let expected = FormulaResult::Range {
        sheet: 0,
        first: (1, 4),
        last: (3, 4),
    };
    assert_eq!(
        model
            .evaluate_formula_at(0, (1, 1), "$D$1:$D$3", (5, 1))
            .unwrap(),
        expected
    );
    assert_eq!(
        model
            .evaluate_formula_at(0, (1, 1), "$D:$D", (5, 1))
            .unwrap(),
        expected
    );
}

#[test]
fn a_name_an_array_and_an_error_are_read_and_nothing_is_written() {
    let mut model = new_empty_model();
    model._set("A1", "7");
    model
        .new_defined_name("Seven", None, "Sheet1!$A$1")
        .unwrap();
    model.evaluate();
    assert_eq!(
        model
            .evaluate_formula_at(0, (2, 2), "Seven+1", (9, 9))
            .unwrap(),
        number(8.0)
    );
    assert_eq!(
        model
            .evaluate_formula_at(0, (1, 1), "{1,2}", (1, 1))
            .unwrap(),
        FormulaResult::Cells(vec![vec![CellValue::Number(1.0), CellValue::Number(2.0)]])
    );
    assert_eq!(
        model.evaluate_formula_at(0, (1, 1), "1/0", (1, 1)).unwrap(),
        FormulaResult::Error("#DIV/0!".to_string())
    );
    assert_eq!(model._get_text("B2"), "");
    assert_eq!(model._get_text("I9"), "");
}
