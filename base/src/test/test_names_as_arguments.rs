#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;
use crate::types::SheetState;

const FUNCTIONS: [&str; 9] = [
    "SUM", "PRODUCT", "AVERAGE", "COUNT", "COUNTA", "MAX", "MIN", "AND", "OR",
];

#[test]
fn a_name_for_one_cell_is_a_reference_to_the_functions_that_read_references() {
    let mut model = new_empty_model();
    model.new_sheet();
    model._set("A1", "words");
    model._set("A2", "5");
    model._set("A3", "TRUE");
    model._set("Sheet2!B1", "hidden words");
    model._set("Sheet2!B2", "7");
    model.set_sheet_state(1, SheetState::Hidden).unwrap();
    model
        .new_defined_name("TextCell", None, "Sheet1!$A$1")
        .unwrap();
    model
        .new_defined_name("NumberCell", None, "Sheet1!$A$2")
        .unwrap();
    model
        .new_defined_name("TruthCell", None, "Sheet1!$A$3")
        .unwrap();
    model
        .new_defined_name("HiddenText", Some(0), "Sheet2!$B$1")
        .unwrap();
    model
        .new_defined_name("HiddenNumber", Some(0), "Sheet2!$B$2")
        .unwrap();
    let pairs = [
        ("TextCell", "Sheet1!$A$1"),
        ("NumberCell,TextCell", "Sheet1!$A$2,Sheet1!$A$1"),
        ("TruthCell,NumberCell", "Sheet1!$A$3,Sheet1!$A$2"),
        ("HiddenText", "Sheet2!$B$1"),
        ("HiddenNumber,HiddenText", "Sheet2!$B$2,Sheet2!$B$1"),
    ];
    let mut row = 10;
    let mut placed = Vec::new();
    for function in FUNCTIONS {
        for (named, direct) in pairs {
            model._set(&format!("C{row}"), &format!("={function}({named})"));
            model._set(&format!("D{row}"), &format!("={function}({direct})"));
            placed.push((row, function, named));
            row += 1;
        }
    }
    model.evaluate();
    let differ: Vec<String> = placed
        .into_iter()
        .filter_map(|(row, function, named)| {
            let by_name = model._get_text(&format!("C{row}"));
            let direct = model._get_text(&format!("D{row}"));
            (by_name != direct).then(|| format!("{function}({named}) = {by_name}, direct {direct}"))
        })
        .collect();
    assert!(differ.is_empty(), "{differ:#?}");
    model._set("E1", "=SUM(HiddenText)");
    model.evaluate();
    assert_eq!(model._get_text("E1"), "0");
}
