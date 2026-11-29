#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

// The IS functions answer for each element of a range or array, so a sum of
// the numbers whose label contains "-p-" works as in Excel 365.
#[test]
fn sum_of_values_whose_label_matches_a_search() {
    let mut model = new_empty_model();
    model._set("A1", "1-x-p-2");
    model._set("A2", "1-x-b-3");
    model._set("A3", "4-y-P-5");
    model._set("A4", "6-z-p-7");
    model._set("B1", "10.5");
    model._set("B2", "20");
    model._set("B3", "30");
    model._set("B4", "n/a");
    model._set(
        "C1",
        "=ROUND(SUM(IF(ISNUMBER(SEARCH(\"-p-\",A1:A4)),IF(ISNUMBER(B1:B4),B1:B4,0),0)),2)",
    );
    model.evaluate();

    assert_eq!(model._get_text("C1"), "40.5");
}

#[test]
fn is_functions_answer_for_each_element() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("A2", "text");
    model._set("A3", "TRUE");
    model._set("A4", "=1/0");
    model._set("A5", "=NA()");
    let cases = [
        ("ISNUMBER", "1"),
        ("ISTEXT", "1"),
        ("ISNONTEXT", "5"),
        ("ISLOGICAL", "1"),
        ("ISBLANK", "1"),
        ("ISERROR", "2"),
        ("ISERR", "1"),
        ("ISNA", "1"),
    ];
    for (row, (function, _)) in cases.iter().enumerate() {
        model._set(
            &format!("C{}", row + 1),
            &format!("=SUMPRODUCT(--{function}(A1:A6))"),
        );
    }
    model._set("D1", "=ISNUMBER(A1:A3)");
    model.evaluate();

    for (row, (function, expected)) in cases.iter().enumerate() {
        assert_eq!(
            model._get_text(&format!("C{}", row + 1)),
            *expected,
            "{function}"
        );
    }
    assert_eq!(model._get_text("D1"), "TRUE");
    assert_eq!(model._get_text("D2"), "FALSE");
    assert_eq!(model._get_text("D3"), "FALSE");
}
