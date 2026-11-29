#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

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
