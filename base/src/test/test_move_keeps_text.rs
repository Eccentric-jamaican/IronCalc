#![allow(clippy::unwrap_used)]

use crate::cell::CellValue;
use crate::test::util::new_empty_model;

const TEXTS: [&str; 6] = [
    "1200",
    "+44 20 7946 0000",
    "TRUE",
    "-x",
    "=not a formula",
    "#N/A",
];

fn texts_at(model: &crate::Model, column: i32, first_row: i32) -> Vec<CellValue> {
    (0..TEXTS.len() as i32)
        .map(|offset| {
            model
                .get_cell_value_by_index(0, first_row + offset, column)
                .unwrap()
        })
        .collect()
}

fn as_text() -> Vec<CellValue> {
    TEXTS
        .iter()
        .map(|text| CellValue::String(text.to_string()))
        .collect()
}

fn model_with_texts() -> crate::Model<'static> {
    let mut model = new_empty_model();
    for (offset, text) in TEXTS.iter().enumerate() {
        model
            .set_cell_with_string(0, offset as i32 + 2, 2, text, 0)
            .unwrap();
    }
    model._set("C2", "'0042");
    model._set("C3", "=B2");
    model.evaluate();
    model
}

#[test]
fn inserting_and_deleting_rows_keeps_text_as_text() {
    let mut model = model_with_texts();
    model.insert_rows(0, 1, 2).unwrap();
    assert_eq!(texts_at(&model, 2, 4), as_text());
    assert_eq!(model.get_cell_input(0, 4, 3).unwrap(), "'0042");
    assert_eq!(model.get_localized_cell_content(0, 5, 3).unwrap(), "=B4");
    model.delete_rows(0, 1, 2).unwrap();
    assert_eq!(texts_at(&model, 2, 2), as_text());
    assert_eq!(model.get_cell_input(0, 2, 3).unwrap(), "'0042");
}

#[test]
fn inserting_and_deleting_columns_keeps_text_as_text() {
    let mut model = model_with_texts();
    model.insert_columns(0, 1, 3).unwrap();
    assert_eq!(texts_at(&model, 5, 2), as_text());
    model.delete_columns(0, 1, 3).unwrap();
    assert_eq!(texts_at(&model, 2, 2), as_text());
}
