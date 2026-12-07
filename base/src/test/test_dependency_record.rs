#![allow(clippy::unwrap_used)]

use crate::evaluation::Reads;
use crate::expressions::types::CellReferenceIndex;
use crate::model::Model;
use crate::test::util::new_empty_model;

fn ran(model: &mut Model, changed: &[&str]) -> Option<Vec<String>> {
    let cells: Vec<CellReferenceIndex> = changed
        .iter()
        .map(|cell| model._parse_reference(cell))
        .collect();
    model.evaluate_changed(&cells).map(|roots| {
        let mut names: Vec<String> = roots
            .iter()
            .map(|cell| {
                let name = crate::expressions::utils::number_to_column(cell.column).unwrap();
                format!("{name}{}", cell.row)
            })
            .collect();
        names.sort();
        names
    })
}

fn names(list: &[&str]) -> Option<Vec<String>> {
    Some(list.iter().map(|name| name.to_string()).collect())
}

#[test]
fn a_record_of_reads_is_two_exact_lists() {
    assert_eq!(std::mem::size_of::<Reads>(), 32);
}

#[test]
fn a_cell_read_by_one_formula_keeps_no_set_of_readers() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("A2", "2");
    model._set("A3", "3");
    model._set("B1", "=A1");
    model._set("B2", "=A2*2");
    model._set("B3", "=A3+A3");
    model._set("C1", "=SUM(A1:A3)");
    model._set("C2", "=SUM(A1:A3)*2");
    model.evaluate();
    assert_eq!(model.evaluation.dependencies.sets_of_readers(), (0, 1));
    model._set("B4", "=A1+1");
    model.evaluate();
    assert_eq!(model.evaluation.dependencies.sets_of_readers(), (1, 1));
}

#[test]
fn every_reader_of_a_cell_is_reached_as_readers_come_and_go() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("B1", "=A1");
    model.evaluate();
    model._set("A1", "2");
    assert_eq!(ran(&mut model, &["A1"]), names(&["B1"]));

    model._set("B2", "=A1*2");
    model._set("B3", "=A1*3");
    assert_eq!(ran(&mut model, &["B2", "B3"]), names(&["B2", "B3"]));
    model._set("A1", "3");
    assert_eq!(ran(&mut model, &["A1"]), names(&["B1", "B2", "B3"]));

    model._set("B2", "7");
    assert_eq!(ran(&mut model, &["B2"]), names(&[]));
    model._set("A1", "4");
    assert_eq!(ran(&mut model, &["A1"]), names(&["B1", "B3"]));

    model._set("B1", "7");
    model._set("B3", "8");
    assert_eq!(ran(&mut model, &["B1", "B3"]), names(&[]));
    model._set("A1", "5");
    assert_eq!(ran(&mut model, &["A1"]), names(&[]));

    model._set("B5", "=A1+1");
    assert_eq!(ran(&mut model, &["B5"]), names(&["B5"]));
    model._set("A1", "6");
    assert_eq!(ran(&mut model, &["A1"]), names(&["B5"]));
    assert_eq!(model._get_text("B5"), "7");
}

#[test]
fn a_formula_that_reads_a_cell_twice_is_one_reader() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("B1", "=A1+A1+A1");
    model.evaluate();
    assert_eq!(model.evaluation.dependencies.sets_of_readers(), (0, 0));
    assert_eq!(
        model.evaluation.dependencies.single_cells_read((0, 1, 2)),
        1
    );
}
