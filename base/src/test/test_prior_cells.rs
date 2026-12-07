#![allow(clippy::unwrap_used)]

use crate::expressions::utils::number_to_column;
use crate::model::Model;
use crate::test::util::new_empty_model;

fn changed(model: &mut Model) -> Vec<(u32, Vec<String>)> {
    let kept = model.take_prior_cells();
    kept.into_iter()
        .map(|(sheet_id, prior)| {
            assert!(!prior.moved);
            let worksheet = model
                .workbook
                .worksheets
                .iter()
                .find(|worksheet| worksheet.sheet_id == sheet_id)
                .unwrap();
            let mut names: Vec<(i32, i32)> = prior
                .cells
                .iter()
                .filter(|((row, column), was)| {
                    worksheet.cell(*row, *column).as_deref() != was.as_ref()
                })
                .map(|(at, _)| *at)
                .collect();
            names.sort_unstable();
            let names = names
                .into_iter()
                .map(|(row, column)| format!("{}{row}", number_to_column(column).unwrap()))
                .collect();
            (sheet_id, names)
        })
        .collect()
}

#[test]
fn a_full_evaluation_keeps_each_formula_as_it_was_before_it() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("B1", "=A1*2");
    model._set("C1", "=5*2");
    model.evaluate();
    model.keep_prior_cells();
    model._set("A1", "2");
    model.evaluate();
    assert_eq!(model._get_text("B1"), "4");
    assert_eq!(
        changed(&mut model),
        vec![(1, vec!["A1".to_owned(), "B1".to_owned()])]
    );
    assert!(model.take_prior_cells().is_empty());
}

#[test]
fn evaluating_changed_cells_keeps_the_cells_it_wrote_and_no_others() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("B1", "=A1*2");
    model._set("C1", "=B1+1");
    model._set("D1", "=5*2");
    model.evaluate();
    model.keep_prior_cells();
    model._set("A1", "10");
    let at = model._parse_reference("A1");
    assert!(model.evaluate_changed(&[at]).is_some());
    let kept = model.take_prior_cells();
    let mut written: Vec<(i32, i32)> = kept[0].1.cells.keys().copied().collect();
    written.sort_unstable();
    assert_eq!(written, vec![(1, 1), (1, 2), (1, 3)]);
}

#[test]
fn an_array_that_shrinks_keeps_the_spill_cells_it_left() {
    let mut model = new_empty_model();
    model._set("A1", "=SEQUENCE(3)");
    model.evaluate();
    assert_eq!(model._get_text("A3"), "3");
    model.keep_prior_cells();
    model._set("A1", "=SEQUENCE(1)");
    let at = model._parse_reference("A1");
    model.evaluate_changed(&[at]);
    assert_eq!(model._get_text("A3"), "");
    assert_eq!(
        changed(&mut model),
        vec![(1, vec!["A1".to_owned(), "A2".to_owned(), "A3".to_owned()])]
    );
}

#[test]
fn a_sheet_added_since_keeps_nothing_and_is_not_listed() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model.keep_prior_cells();
    model.add_sheet("Two").unwrap();
    model._set("Two!A1", "=Sheet1!A1+1");
    model._set("A1", "5");
    model.evaluate();
    assert_eq!(model._get_text("Two!A1"), "6");
    assert_eq!(changed(&mut model), vec![(1, vec!["A1".to_owned()])]);
}
