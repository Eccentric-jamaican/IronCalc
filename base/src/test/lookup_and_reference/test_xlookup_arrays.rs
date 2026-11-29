#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

// An Excel 365 workbook finds the last row that matches two conditions with
// XLOOKUP(1, (ids=id)*(values<>""), values, "", 0, -1). The lookup array is
// computed, not a range.
#[test]
fn xlookup_finds_the_last_match_in_a_computed_lookup_array() {
    let mut model = new_empty_model();
    model._set("A1", "k");
    model._set("A2", "j");
    model._set("A3", "k");
    model._set("A4", "k");
    model._set("B1", "10");
    model._set("B2", "20");
    model._set("B3", "30");
    model._set(
        "C1",
        "=XLOOKUP(1,(A1:A4=\"k\")*(B1:B4<>\"\"),B1:B4,\"none\",0,-1)",
    );
    model._set(
        "C2",
        "=XLOOKUP(1,(A1:A4=\"k\")*(B1:B4<>\"\"),B1:B4,\"none\",0,1)",
    );
    model._set(
        "C3",
        "=XLOOKUP(1,(A1:A4=\"z\")*(B1:B4<>\"\"),B1:B4,\"none\",0,-1)",
    );
    model.evaluate();

    assert_eq!(model._get_text("C1"), "30");
    assert_eq!(model._get_text("C2"), "10");
    assert_eq!(model._get_text("C3"), "none");
}

#[test]
fn xlookup_searches_a_computed_lookup_array_and_returns_from_a_computed_one() {
    let mut model = new_empty_model();
    model._set("A1", " a ");
    model._set("A2", "b  ");
    model._set("B1", "1");
    model._set("B2", "2");
    model._set("C1", "=XLOOKUP(\"b\",TRIM(A1:A2),B1:B2,\"none\")");
    model._set("C2", "=XLOOKUP(\"a\",A1:A2,B1:B2*10,\"none\")");
    model._set("C3", "=XLOOKUP(\"b\",TRIM(A1:A2),B1:B2*10,\"none\")");
    model._set("C4", "=XLOOKUP(\"b\",TRIM(A1:A2),B1:B3,\"none\")");
    model.evaluate();

    assert_eq!(model._get_text("C1"), "2");
    assert_eq!(model._get_text("C2"), "none");
    assert_eq!(model._get_text("C3"), "20");
    assert_eq!(model._get_text("C4"), "#VALUE!");
}

// XLOOKUP over an array of lookup values gives one result per value, the way
// Excel lifts it, whether the values come from a range, a spill or LET.
#[test]
fn xlookup_gives_one_result_per_lookup_value() {
    let mut model = new_empty_model();
    model._set("A1", "x");
    model._set("A2", "y");
    model._set("A3", "z");
    model._set("B1", "1");
    model._set("B3", "3");
    model._set("D1", "z");
    model._set("D2", "q");
    model._set("D3", "x");
    model._set("E1", "=XLOOKUP(D1:D3,A1:A3,B1:B3,\"none\")");
    model._set("F1", "=SORT(D1:D3)");
    model._set(
        "G1",
        "=IF(F1#=\"\",\"\",XLOOKUP(F1#,A1:A3,B1:B3,\"none\")&\"\")",
    );
    model._set(
        "H1",
        "=LET(c,DROP(F1#,1),VSTACK(\"head\",IF(c=\"\",\"\",XLOOKUP(c,A1:A3,B1:B3,\"none\"))))",
    );
    model.evaluate();

    assert_eq!(model._get_text("E1"), "3");
    assert_eq!(model._get_text("E2"), "none");
    assert_eq!(model._get_text("E3"), "1");
    assert_eq!(model._get_text("G1"), "none");
    assert_eq!(model._get_text("G2"), "1");
    assert_eq!(model._get_text("G3"), "3");
    assert_eq!(model._get_text("H1"), "head");
    assert_eq!(model._get_text("H2"), "1");
    assert_eq!(model._get_text("H3"), "3");
}

#[test]
fn xlookup_returns_the_whole_row_of_a_wide_return_range() {
    let mut model = new_empty_model();
    model._set("A1", "x");
    model._set("A2", "y");
    model._set("B1", "1");
    model._set("C1", "2");
    model._set("B2", "3");
    model._set("C2", "4");
    model._set("D1", "=XLOOKUP(\"y\",A1:A2,B1:C2)");
    model.evaluate();

    assert_eq!(model._get_text("D1"), "3");
    assert_eq!(model._get_text("E1"), "4");
}
