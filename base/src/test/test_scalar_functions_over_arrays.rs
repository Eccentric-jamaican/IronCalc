#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

fn column_of(model: &crate::Model, column: &str, rows: usize) -> Vec<String> {
    (1..=rows)
        .map(|row| model._get_text(&format!("{column}{row}")))
        .collect()
}

// ROUND, ROUNDUP, ROUNDDOWN and MOD give one result per element of a range
// or an array, as INT and ABS already do.
#[test]
fn rounding_and_mod_work_element_by_element() {
    let mut model = new_empty_model();
    model._set("A1", "1.25");
    model._set("A2", "-2.75");
    model._set("A3", "7");
    model._set("C1", "=ROUND(A1:A3,1)");
    model._set("D1", "=ROUNDUP(A1:A3,0)");
    model._set("E1", "=ROUNDDOWN(A1:A3,0)");
    model._set("F1", "=MOD(A1:A3,2)");
    model._set("G1", "=ROUND(3.14159,{1;2;3})");
    model._set("H1", "=MOD(A1:A3,{2;0;4})");
    model.evaluate();

    assert_eq!(column_of(&model, "C", 3), ["1.3", "-2.8", "7"]);
    assert_eq!(column_of(&model, "D", 3), ["2", "-3", "7"]);
    assert_eq!(column_of(&model, "E", 3), ["1", "-2", "7"]);
    assert_eq!(column_of(&model, "F", 3), ["1.25", "1.25", "1"]);
    assert_eq!(column_of(&model, "G", 3), ["3.1", "3.14", "3.142"]);
    assert_eq!(column_of(&model, "H", 3), ["1.25", "#DIV/0!", "3"]);
}

// The shape of a real workbook: a total column computed from a column of
// amounts, with a header on top.
#[test]
fn total_column_with_a_header() {
    let mut model = new_empty_model();
    model._set("A1", "100.555");
    model._set("A3", "20");
    model._set("B1", "0.1");
    model._set(
        "C1",
        "=LET(e,A1:A3,VSTACK(\"Total\",IF(e=\"\",\"\",IFERROR(ROUND(e*$B$1,2),\"\"))))",
    );
    model.evaluate();

    assert_eq!(column_of(&model, "C", 4), ["Total", "10.06", "", "2"]);
}

// An omitted argument of TEXTBEFORE and TEXTAFTER takes its default. Before,
// TEXTBEFORE(x," - ",,,,x) read the omitted instance number as 0.
#[test]
fn textbefore_and_textafter_with_omitted_arguments() {
    let mut model = new_empty_model();
    model._set("A1", "Acme Ltd - North");
    model._set("A2", "Solo");
    model._set("B1", "=TEXTBEFORE(A1,\" - \",,,,A1)");
    model._set("B2", "=TEXTBEFORE(A2,\" - \",,,,A2)");
    model._set("B3", "=TEXTAFTER(A1,\" - \",,,,\"none\")");
    model._set("B4", "=TEXTAFTER(A2,\" - \",,,,\"none\")");
    model._set("B5", "=TEXTBEFORE(A1,\" - \",,)");
    model.evaluate();

    assert_eq!(model._get_text("B1"), "Acme Ltd");
    assert_eq!(model._get_text("B2"), "Solo");
    assert_eq!(model._get_text("B3"), "North");
    assert_eq!(model._get_text("B4"), "none");
    assert_eq!(model._get_text("B5"), "Acme Ltd");
}

// MATCH and XMATCH give one position per lookup value, and INDEX one value
// per position, when given an array.
#[test]
fn match_xmatch_and_index_over_arrays() {
    let mut model = new_empty_model();
    model._set("A1", "x");
    model._set("A2", "y");
    model._set("A3", "x");
    model._set("B1", "10");
    model._set("B2", "20");
    model._set("B3", "30");
    model._set("D1", "=XMATCH({\"x\";\"q\";\"y\"},A1:A3,0,-1)");
    model._set("E1", "=MATCH({\"x\";\"q\";\"y\"},A1:A3,0)");
    model._set("F1", "=INDEX(B1:B3,{3;1;2})");
    model._set("G1", "=INDEX(B1:B3&\"\",XMATCH(A1:A3,A1:A3,0,-1))");
    model._set("H1", "=XMATCH(A1:A3&\"|\",{\"y|\";\"x|\"})");
    model.evaluate();

    assert_eq!(column_of(&model, "D", 3), ["3", "#N/A", "2"]);
    assert_eq!(column_of(&model, "E", 3), ["1", "#N/A", "2"]);
    assert_eq!(column_of(&model, "F", 3), ["30", "10", "20"]);
    assert_eq!(column_of(&model, "G", 3), ["30", "20", "30"]);
    assert_eq!(column_of(&model, "H", 3), ["2", "1", "2"]);
}

// A lookup over an array of keys that lands on an empty cell keeps it empty,
// so &"" gives "", while a spill of it shows 0, as in Excel.
#[test]
fn lifted_lookups_keep_empty_cells_empty() {
    let mut model = new_empty_model();
    model._set("A1", "x");
    model._set("A2", "y");
    model._set("B1", "10");
    model._set("D1", "=XLOOKUP(A1:A2,A1:A2,B1:B2,\"\")&\"\"");
    model._set("E1", "=INDEX(B1:B2,{1;2})&\"\"");
    model._set("F1", "=XLOOKUP(A1:A2,A1:A2,B1:B2,\"\")");
    model.evaluate();

    assert_eq!(column_of(&model, "D", 2), ["10", ""]);
    assert_eq!(column_of(&model, "E", 2), ["10", ""]);
    assert_eq!(column_of(&model, "F", 2), ["10", "0"]);
}
