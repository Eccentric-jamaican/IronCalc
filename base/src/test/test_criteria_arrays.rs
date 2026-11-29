#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

// Excel 365 gives one result per criterion when the criteria of COUNTIF,
// COUNTIFS, SUMIFS, AVERAGEIF, AVERAGEIFS, MAXIFS or MINIFS is a range or an
// array, the way SUMIF already does.
#[test]
fn criteria_functions_give_one_result_per_criterion() {
    let mut model = new_empty_model();
    for (row, (key, value)) in [("x", "1"), ("y", "2"), ("x", "3"), ("z", "4"), ("x", "5")]
        .iter()
        .enumerate()
    {
        model._set(&format!("A{}", row + 1), key);
        model._set(&format!("B{}", row + 1), value);
    }
    model._set("D1", "x");
    model._set("D2", "z");
    model._set("D3", "q");
    let cases = [
        ("=COUNTIF(A1:A5,D1:D3)", ["3", "1", "0"]),
        ("=COUNTIFS(A1:A5,D1:D3,B1:B5,\">=2\")", ["2", "1", "0"]),
        ("=SUMIFS(B1:B5,A1:A5,D1:D3)", ["9", "4", "0"]),
        ("=MAXIFS(B1:B5,A1:A5,D1:D3)", ["5", "4", "0"]),
        ("=MINIFS(B1:B5,A1:A5,D1:D3)", ["1", "4", "0"]),
        ("=AVERAGEIFS(B1:B5,A1:A5,D1:D3)", ["3", "4", "#DIV/0!"]),
        ("=AVERAGEIF(A1:A5,D1:D3,B1:B5)", ["3", "4", "#DIV/0!"]),
    ];
    let columns = ["F", "G", "H", "I", "J", "K", "L"];
    for ((formula, _), column) in cases.iter().zip(columns) {
        model._set(&format!("{column}1"), formula);
    }
    model._set("M1", "=COUNTIFS(A1:A5,{\"x\",\"y\"})");
    model.evaluate();

    for ((formula, expected), column) in cases.iter().zip(columns) {
        for (row, value) in expected.iter().enumerate() {
            assert_eq!(
                model._get_text(&format!("{column}{}", row + 1)),
                *value,
                "{formula} row {}",
                row + 1
            );
        }
    }
    assert_eq!(model._get_text("M1"), "3");
    assert_eq!(model._get_text("N1"), "1");
}

// The shape of a real workbook: a column of names is matched against a
// list, with "#blank#" standing in for an empty name.
#[test]
fn countif_over_criteria_built_in_let() {
    let mut model = new_empty_model();
    model._set("A1", "Ann Lee");
    model._set("A2", "Bo Ray");
    model._set("A3", "Ann Lee");
    model._set("D1", " Ann  Lee ");
    model._set("D2", "Cy Day");
    model._set("D4", "Bo Ray");
    model._set(
        "F1",
        "=LET(t,TRIM(D1:D4),n,COUNTIF(A1:A3,IF(t=\"\",\"#blank#\",t)),IF(n=1,\"one\",IF(n>1,\"many\",\"none\")))",
    );
    model.evaluate();

    assert_eq!(model._get_text("F1"), "many");
    assert_eq!(model._get_text("F2"), "none");
    assert_eq!(model._get_text("F3"), "none");
    assert_eq!(model._get_text("F4"), "one");
}
