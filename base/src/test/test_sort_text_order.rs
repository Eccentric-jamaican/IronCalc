#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

// Excel's sort ignores hyphens and apostrophes. When two texts differ only by
// them, the one without comes first.
#[test]
fn sort_ignores_hyphens_and_apostrophes() {
    let mut model = new_empty_model();
    model._set("A1", "4-2");
    model._set("A2", "44-7310-b");
    model._set("A3", "4-4021-p");
    model._set("A4", "40-512-p");
    model._set("A5", "B'zz");
    model._set("A6", "Baa");
    model._set("A7", "co-op");
    model._set("A8", "coop");
    model._set("B1", "=SORT(A1:A8)");
    model._set("C1", "=SORTBY(A1:A8,A1:A8,-1)");
    model.evaluate();

    let ascending = [
        "40-512-p",
        "4-2",
        "4-4021-p",
        "44-7310-b",
        "Baa",
        "B'zz",
        "coop",
        "co-op",
    ];
    for (row, expected) in ascending.iter().enumerate() {
        assert_eq!(model._get_text(&format!("B{}", row + 1)), *expected);
    }
    for (row, expected) in ascending.iter().rev().enumerate() {
        assert_eq!(model._get_text(&format!("C{}", row + 1)), *expected);
    }
}
