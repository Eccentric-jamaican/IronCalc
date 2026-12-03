#![allow(clippy::unwrap_used)]

use crate::expressions::types::CellReferenceIndex;
use crate::model::Model;
use crate::test::util::new_empty_model;

fn at(model: &Model, cell: &str) -> CellReferenceIndex {
    model._parse_reference(cell)
}

fn ran(model: &mut Model, changed: &[&str]) -> Option<Vec<String>> {
    let cells: Vec<CellReferenceIndex> = changed.iter().map(|cell| at(model, cell)).collect();
    model.evaluate_changed(&cells).map(|roots| {
        roots
            .iter()
            .map(|cell| {
                let name = crate::expressions::utils::number_to_column(cell.column).unwrap();
                format!("{name}{}", cell.row)
            })
            .collect()
    })
}

#[test]
fn only_the_formulas_that_read_a_changed_cell_run_again() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("B1", "=A1*2");
    model._set("C1", "=B1+1");
    model._set("D1", "=5*2");
    model._set("E1", "=SUM(A:A)");
    model._set("F1", "=D1+1");
    model.evaluate();
    model._set("A1", "10");
    assert_eq!(
        ran(&mut model, &["A1"]),
        Some(vec!["B1".to_owned(), "C1".to_owned(), "E1".to_owned()])
    );
    assert_eq!(model._get_text("B1"), "20");
    assert_eq!(model._get_text("C1"), "21");
    assert_eq!(model._get_text("E1"), "10");
    assert_eq!(model._get_text("F1"), "11");
}

#[test]
fn a_cell_typed_into_an_empty_part_of_a_range_reaches_its_readers() {
    let mut model = new_empty_model();
    model._set("B1", "=SUM(A1:A100000)");
    model._set("C1", "=COUNTA(A:A)");
    model._set("D1", "=A50000");
    model.evaluate();
    model._set("A50000", "7");
    assert_eq!(
        ran(&mut model, &["A50000"]),
        Some(vec!["B1".to_owned(), "C1".to_owned(), "D1".to_owned()])
    );
    assert_eq!(model._get_text("B1"), "7");
    assert_eq!(model._get_text("C1"), "1");
    assert_eq!(model._get_text("D1"), "7");
}

#[test]
fn ranges_of_every_shape_reach_the_formulas_that_read_them() {
    let mut model = new_empty_model();
    model._set("B1", "=SUM(3:3)");
    model._set("C1", "=SUM(A4:CZ4)");
    model._set("D1", "=SUM(E5:F6)");
    model._set("E1", "=SUM(A1000:A3000)");
    model._set("F1", "=SUM(G100:G200)");
    model._set("G1", "=SUM(H:H)");
    model.evaluate();
    for (cell, reader) in [
        ("XFD3", "B1"),
        ("CY4", "C1"),
        ("F6", "D1"),
        ("A2999", "E1"),
        ("G129", "F1"),
        ("H70000", "G1"),
    ] {
        model._set(cell, "5");
        assert_eq!(ran(&mut model, &[cell]), Some(vec![reader.to_owned()]));
        assert_eq!(model._get_text(reader), "5");
        model._set(cell, "");
        assert_eq!(ran(&mut model, &[cell]), Some(vec![reader.to_owned()]));
    }
}

#[test]
fn a_reference_built_from_data_is_followed() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("A2", "2");
    model._set("C1", "1");
    model._set("B1", "=INDIRECT(\"A\"&C1)");
    model._set("B2", "=SUM(OFFSET(A1,C1,0))");
    model.evaluate();
    assert_eq!(model._get_text("B1"), "1");
    model._set("C1", "2");
    ran(&mut model, &["C1"]);
    assert_eq!(model._get_text("B1"), "2");
    assert_eq!(model._get_text("B2"), "0");
    model._set("A2", "20");
    assert_eq!(ran(&mut model, &["A2"]), Some(vec!["B1".to_owned()]));
    assert_eq!(model._get_text("B1"), "20");
    model._set("A3", "30");
    assert_eq!(ran(&mut model, &["A3"]), Some(vec!["B2".to_owned()]));
    assert_eq!(model._get_text("B2"), "30");
}

#[test]
fn only_the_branch_that_ran_is_a_dependency() {
    let mut model = new_empty_model();
    model._set("A1", "TRUE");
    model._set("A2", "5");
    model._set("A3", "6");
    model._set("B1", "=IF(A1,A2,A3)");
    model.evaluate();
    model._set("A3", "60");
    assert_eq!(ran(&mut model, &["A3"]), Some(vec![]));
    model._set("A1", "FALSE");
    ran(&mut model, &["A1"]);
    assert_eq!(model._get_text("B1"), "60");
    model._set("A3", "61");
    assert_eq!(ran(&mut model, &["A3"]), Some(vec!["B1".to_owned()]));
    assert_eq!(model._get_text("B1"), "61");
}

#[test]
fn a_volatile_formula_runs_on_every_change() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("B1", "=RAND()");
    model._set("C1", "=B1*0+1");
    model.evaluate();
    model._set("A1", "2");
    assert_eq!(
        ran(&mut model, &["A1"]),
        Some(vec!["B1".to_owned(), "C1".to_owned()])
    );
}

#[test]
fn moving_cells_keeps_what_each_formula_read() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("B1", "=A1+1");
    model.evaluate();
    model.insert_rows(0, 1, 1).unwrap();
    assert_eq!(ran(&mut model, &[]), Some(vec![]));
    assert_eq!(model._get_text("B2"), "2");
    model._set("A2", "6");
    assert_eq!(ran(&mut model, &["A2"]), Some(vec!["B2".to_owned()]));
    assert_eq!(model._get_text("B2"), "7");
    model._set("C1", "=SEQUENCE(3)");
    assert!(ran(&mut model, &["C1"]).is_some());
    assert_eq!(model._get_text("C3"), "3");
    model._set("C1", "4");
    assert!(ran(&mut model, &["C1"]).is_some());
    assert_eq!(model._get_text("C3"), "");
}

fn sorted(cells: Option<Vec<String>>) -> Option<Vec<String>> {
    cells.map(|mut cells| {
        cells.sort();
        cells
    })
}

#[test]
fn inserting_a_row_runs_again_only_the_formulas_whose_references_hold_other_cells() {
    let mut model = new_empty_model();
    for row in 1..=5 {
        model._set(&format!("A{row}"), &row.to_string());
    }
    model._set("B1", "=SUM(A1:A5)");
    model._set("C1", "=A3*2");
    model._set("D1", "=SUM(A4:A5)");
    model._set("E1", "=ROW(A3)");
    model._set("F1", "=MATCH(4,A1:A5,0)");
    model._set("G1", "=C1+1");
    model._set("H1", "=F1+1");
    model.evaluate();
    model.insert_rows(0, 3, 1).unwrap();
    assert_eq!(
        sorted(ran(&mut model, &[])),
        Some(
            vec!["B1", "E1", "F1", "H1"]
                .into_iter()
                .map(String::from)
                .collect()
        )
    );
    assert_eq!(model._get_formula("C1"), "=A4*2");
    assert_eq!(model._get_formula("D1"), "=SUM(A5:A6)");
    assert_eq!(model._get_formula("B1"), "=SUM(A1:A6)");
    assert_eq!(model._get_text("C1"), "6");
    assert_eq!(model._get_text("E1"), "4");
    assert_eq!(model._get_text("F1"), "5");
    assert_eq!(model._get_text("H1"), "6");
}

#[test]
fn deleting_rows_and_columns_runs_again_the_readers_of_what_was_deleted() {
    let mut model = new_empty_model();
    for row in 1..=5 {
        model._set(&format!("A{row}"), &row.to_string());
    }
    model._set("C1", "=A2");
    model._set("D1", "=SUM(A1:A5)");
    model._set("E1", "=A5*10");
    model._set("F1", "=C1&\"!\"");
    model.evaluate();
    model.delete_rows(0, 2, 1).unwrap();
    assert_eq!(
        sorted(ran(&mut model, &[])),
        Some(
            vec!["C1", "D1", "F1"]
                .into_iter()
                .map(String::from)
                .collect()
        )
    );
    assert_eq!(model._get_text("C1"), "#REF!");
    assert_eq!(model._get_text("D1"), "13");
    assert_eq!(model._get_formula("E1"), "=A4*10");
    assert_eq!(model._get_text("E1"), "50");
    model.delete_columns(0, 2, 1).unwrap();
    assert_eq!(sorted(ran(&mut model, &[])), Some(Vec::new()));
    assert_eq!(model._get_formula("D1"), "=A4*10");
    assert_eq!(model._get_text("D1"), "50");
    assert_eq!(model._get_formula("E1"), "=B1&\"!\"");
}

#[test]
fn a_spill_that_lines_are_inserted_into_spills_again_whole() {
    let mut model = new_empty_model();
    model._set("A1", "=SEQUENCE(4)");
    model._set("B1", "=SUM(A1#)");
    model._set("C1", "=A3");
    model.evaluate();
    model.insert_rows(0, 3, 1).unwrap();
    assert!(ran(&mut model, &[]).is_some());
    assert_eq!(model._get_text("A3"), "3");
    assert_eq!(model._get_text("A4"), "4");
    assert_eq!(model._get_text("A5"), "");
    assert_eq!(model._get_text("B1"), "10");
    assert_eq!(model._get_formula("C1"), "=A4");
    assert_eq!(model._get_text("C1"), "4");
}

#[test]
fn a_loop_is_left_to_a_full_evaluation() {
    let mut model = new_empty_model();
    model._set("A1", "=B1+1");
    model._set("B1", "1");
    model._set("C1", "=A1*2");
    model.evaluate();
    model._set("B1", "=A1");
    assert_eq!(ran(&mut model, &["B1"]), None);
    assert_eq!(model._get_text("A1"), "#CIRC!");
    assert_eq!(model._get_text("B1"), "#CIRC!");
    model._set("B1", "3");
    assert_eq!(ran(&mut model, &["B1"]), None);
    assert_eq!(model._get_text("A1"), "4");
    assert_eq!(model._get_text("C1"), "8");
    model._set("B1", "4");
    assert_eq!(
        ran(&mut model, &["B1"]),
        Some(vec!["A1".to_owned(), "C1".to_owned()])
    );
    assert_eq!(model._get_text("C1"), "10");
}

#[test]
fn an_edit_feeding_a_spill_reruns_the_spill_and_its_readers_only() {
    let mut model = new_empty_model();
    model._set("A1", "3");
    model._set("A2", "1");
    model._set("A3", "2");
    model._set("B1", "=SORT(A1:A3)");
    model._set("C1", "=SUM(B1:B3)");
    model._set("D1", "=B2*10");
    model._set("E1", "=SUM(B1#)");
    model._set("F1", "=5*2");
    model._set("G1", "=F1+1");
    model.evaluate();
    model._set("A2", "7");
    assert_eq!(
        ran(&mut model, &["A2"]),
        Some(vec![
            "B1".to_owned(),
            "C1".to_owned(),
            "D1".to_owned(),
            "E1".to_owned(),
            "B2".to_owned(),
            "B3".to_owned()
        ])
    );
    assert_eq!(model._get_text("B1"), "2");
    assert_eq!(model._get_text("B2"), "3");
    assert_eq!(model._get_text("B3"), "7");
    assert_eq!(model._get_text("C1"), "12");
    assert_eq!(model._get_text("D1"), "30");
    assert_eq!(model._get_text("E1"), "12");
    assert_eq!(model._get_text("G1"), "11");
}

#[test]
fn a_spill_that_grows_or_shrinks_reaches_the_readers_of_the_cells_it_covers() {
    let mut model = new_empty_model();
    model._set("A1", "2");
    model._set("B1", "=SEQUENCE(A1)");
    model._set("C1", "=B3");
    model._set("D1", "=COUNT(B:B)");
    model._set("E1", "=SUM(B1#)");
    model._set("F1", "=C1*2");
    model.evaluate();
    assert_eq!(model._get_text("C1"), "0");
    model._set("A1", "3");
    assert!(ran(&mut model, &["A1"]).is_some());
    assert_eq!(model._get_text("B3"), "3");
    assert_eq!(model._get_text("C1"), "3");
    assert_eq!(model._get_text("D1"), "3");
    assert_eq!(model._get_text("E1"), "6");
    assert_eq!(model._get_text("F1"), "6");
    model._set("A1", "1");
    assert!(ran(&mut model, &["A1"]).is_some());
    assert_eq!(model._get_text("B2"), "");
    assert_eq!(model._get_text("B3"), "");
    assert_eq!(model._get_text("C1"), "0");
    assert_eq!(model._get_text("D1"), "1");
    assert_eq!(model._get_text("E1"), "1");
    assert_eq!(model._get_text("F1"), "0");
}

#[test]
fn typing_into_a_spill_blocks_it_and_clearing_the_cell_lets_it_spill_again() {
    let mut model = new_empty_model();
    model._set("B1", "=SEQUENCE(3)");
    model._set("C1", "=SUM(B1:B3)");
    model._set("D1", "=ISERROR(B1)");
    model._set("E1", "=B3");
    model.evaluate();
    model._set("B2", "9");
    assert!(ran(&mut model, &["B2"]).is_some());
    assert_eq!(model._get_text("B1"), "#SPILL!");
    assert_eq!(model._get_text("B2"), "9");
    assert_eq!(model._get_text("B3"), "");
    assert_eq!(model._get_text("C1"), "#SPILL!");
    assert_eq!(model._get_text("D1"), "TRUE");
    assert_eq!(model._get_text("E1"), "0");
    model._set("B2", "");
    assert!(ran(&mut model, &["B2"]).is_some());
    assert_eq!(model._get_text("B1"), "1");
    assert_eq!(model._get_text("B2"), "2");
    assert_eq!(model._get_text("B3"), "3");
    assert_eq!(model._get_text("C1"), "6");
    assert_eq!(model._get_text("D1"), "FALSE");
    assert_eq!(model._get_text("E1"), "3");
}

#[test]
fn a_new_array_spills_into_cells_that_formulas_read_as_empty() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("D1", "=C2");
    model._set("E1", "=A1+1");
    model.evaluate();
    model._set("C1", "=SEQUENCE(2)");
    assert!(ran(&mut model, &["C1"]).is_some());
    assert_eq!(model._get_text("C2"), "2");
    assert_eq!(model._get_text("D1"), "2");
    model._set("C1", "");
    assert!(ran(&mut model, &["C1"]).is_some());
    assert_eq!(model._get_text("C2"), "");
    assert_eq!(model._get_text("D1"), "0");
}

#[test]
fn an_array_whose_spill_feeds_its_own_formula_is_a_loop() {
    let mut model = new_empty_model();
    model._set("C1", "=B1");
    model._set("D1", "=C1+1");
    model.evaluate();
    model._set("A1", "=SEQUENCE(1,2,C1)");
    ran(&mut model, &["A1"]);
    let mut fresh = new_empty_model();
    fresh._set("C1", "=B1");
    fresh._set("D1", "=C1+1");
    fresh._set("A1", "=SEQUENCE(1,2,C1)");
    fresh.evaluate();
    for cell in ["A1", "B1", "C1", "D1"] {
        assert_eq!(model._get_text(cell), fresh._get_text(cell), "{cell}");
    }
    assert_eq!(model._get_text("A1"), "#CIRC!");
}

#[test]
fn clearing_a_cell_that_blocks_an_array_lets_it_spill() {
    let mut model = new_empty_model();
    model._set("B1", "=SEQUENCE(3)");
    model._set("B3", "x");
    model._set("C1", "=COUNT(B1:B3)");
    model.evaluate();
    assert_eq!(model._get_text("B1"), "#SPILL!");
    model._set("B3", "");
    assert!(ran(&mut model, &["B3"]).is_some());
    assert_eq!(model._get_text("B1"), "1");
    assert_eq!(model._get_text("B3"), "3");
    assert_eq!(model._get_text("C1"), "3");
}

fn reloaded(model: &Model) -> Model<'static> {
    let json = serde_json::to_string(&model.workbook).unwrap();
    Model::from_workbook(serde_json::from_str(&json).unwrap(), "en").unwrap()
}

#[test]
fn contested_cells_go_to_the_array_first_in_the_sheet_however_the_arrays_were_entered() {
    let mut changed_only = new_empty_model();
    let mut everything = new_empty_model();
    for model in [&mut changed_only, &mut everything] {
        model._set("D1", "1");
        model.evaluate();
    }
    for (cell, input) in [
        ("A2", "=SEQUENCE(1,D1,100)"),
        ("B1", "=SEQUENCE(D1,1,200)"),
        ("D1", "2"),
    ] {
        for model in [&mut changed_only, &mut everything] {
            model._set(cell, input);
        }
        ran(&mut changed_only, &[cell]);
        everything.evaluate();
    }
    let mut cold = reloaded(&everything);
    cold.evaluate();
    for model in [&changed_only, &everything, &cold] {
        assert_eq!(model._get_text("B2"), "201");
        assert_eq!(model._get_text("A2"), "#SPILL!");
    }

    let mut warm = new_empty_model();
    warm._set("D1", "1");
    warm._set("A2", "=SEQUENCE(1,D1,100)");
    warm.evaluate();
    warm._set("B1", "=SEQUENCE(D1,1,200)");
    warm.evaluate();
    let mut cold = reloaded(&warm);
    for model in [&mut warm, &mut cold] {
        model._set("D1", "2");
        model.evaluate();
    }
    assert_eq!(warm._get_text("B2"), "201");
    assert_eq!(cold._get_text("B2"), "201");
    for model in [&mut warm, &mut cold] {
        model._set("D1", "1");
        model.evaluate();
        model._set("D1", "2");
        model.evaluate();
    }
    assert_eq!(warm._get_text("B2"), cold._get_text("B2"));
    assert_eq!(warm._get_text("B2"), "201");
}

#[test]
fn a_cell_an_array_holds_goes_to_the_array_first_in_the_sheet_once_both_want_it() {
    let mut changed_only = new_empty_model();
    changed_only._set("D1", "1");
    changed_only._set("E1", "1");
    changed_only._set("A2", "=SEQUENCE(1,E1,100)");
    changed_only._set("B1", "=SEQUENCE(D1,1,200)");
    changed_only.evaluate();
    changed_only._set("E1", "2");
    changed_only.evaluate();
    assert_eq!(changed_only._get_text("B2"), "101");
    let mut everything = reloaded(&changed_only);
    everything.evaluate();
    for model in [&mut changed_only, &mut everything] {
        model._set("D1", "2");
    }
    assert_eq!(ran(&mut changed_only, &["D1"]), None);
    everything.evaluate();
    let mut cold = reloaded(&changed_only);
    cold.evaluate();
    let mut fresh = new_empty_model();
    for (cell, input) in [
        ("D1", "2"),
        ("E1", "2"),
        ("A2", "=SEQUENCE(1,E1,100)"),
        ("B1", "=SEQUENCE(D1,1,200)"),
    ] {
        fresh._set(cell, input);
    }
    fresh.evaluate();
    for model in [&changed_only, &everything, &cold, &fresh] {
        assert_eq!(model._get_text("B2"), "201");
        assert_eq!(model._get_text("A2"), "#SPILL!");
    }
}

#[test]
fn a_full_evaluation_gives_the_same_whatever_spill_cells_an_earlier_one_left() {
    let inputs = [
        ("D1", "2"),
        ("A2", "=SEQUENCE(1,D1,100)"),
        ("B1", "=SEQUENCE(D1,1,200)"),
        ("E1", "=SEQUENCE(2,1,SUM(F2)+1)"),
        ("F1", "=SEQUENCE(2,1,SUM(E2)+1)"),
    ];
    let mut fresh = new_empty_model();
    for (cell, input) in inputs {
        fresh._set(cell, input);
    }
    fresh.evaluate();
    let expected = contents(&fresh);
    assert_eq!(fresh._get_text("B2"), "201");
    assert_eq!(fresh._get_text("A2"), "#SPILL!");
    let leftovers = [
        ((2, 2), (2, 1), 101.0),
        ((3, 2), (1, 2), 5.0),
        ((2, 5), (1, 5), 7.0),
        ((2, 6), (1, 6), 8.0),
    ];
    for take in 1..=leftovers.len() {
        let mut model = reloaded(&fresh);
        for &((row, column), anchor, value) in &leftovers[..take] {
            model
                .workbook
                .worksheet_mut(0)
                .unwrap()
                .update_cell(
                    row,
                    column,
                    crate::types::Cell::SpillCell {
                        a: anchor,
                        s: 0,
                        v: crate::types::SpillValue::Number(value),
                    },
                )
                .unwrap();
        }
        model.evaluate();
        assert_eq!(contents(&model), expected, "with {take} leftover cells");
        model.evaluate();
        assert_eq!(contents(&model), expected, "evaluated again");
    }
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

const ROWS: i32 = 6;
const COLUMNS: i32 = 5;
const SHEETS: [&str; 2] = ["Sheet1", "Sheet2"];

fn cell_name(random: &mut Random) -> String {
    let column = (b'A' + random.below(COLUMNS as usize) as u8) as char;
    format!("{column}{}", 1 + random.below(ROWS as usize))
}

fn reference(random: &mut Random) -> String {
    if random.below(5) == 0 {
        format!("{}!{}", random.pick(&SHEETS), cell_name(random))
    } else {
        cell_name(random)
    }
}

fn range(random: &mut Random) -> String {
    let column = (b'A' + random.below(COLUMNS as usize) as u8) as char;
    let top = 1 + random.below(ROWS as usize);
    let bottom = top + random.below(ROWS as usize);
    match random.below(4) {
        0 => format!("{column}:{column}"),
        1 => format!("{column}{top}:{}{bottom}", (column as u8 + 1) as char),
        _ => format!("{column}{top}:{column}{bottom}"),
    }
}

fn bounded(random: &mut Random) -> String {
    let column = (b'A' + random.below(COLUMNS as usize) as u8) as char;
    let top = 1 + random.below(ROWS as usize);
    format!(
        "{column}{top}:{column}{}",
        top + random.below(ROWS as usize)
    )
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Plain,
    Arrays,
    Contested,
}

fn contested(random: &mut Random) -> String {
    let r = cell_name(random);
    let s = cell_name(random);
    match random.below(10) {
        0..=3 => format!("{}", random.below(4)),
        4 => String::new(),
        5 | 6 => format!(
            "=SEQUENCE(MAX(1,MIN(3,{r})),MAX(1,MIN(3,{s})),{})",
            random.below(9)
        ),
        7 => format!("=SEQUENCE(1,MAX(1,MIN(3,{r})))"),
        8 => format!("=SEQUENCE(MAX(1,MIN(3,{r})))"),
        _ => format!("=SUM({r}#)"),
    }
}

fn input(random: &mut Random, mode: Mode) -> String {
    if mode == Mode::Contested {
        return contested(random);
    }
    let arrays = mode == Mode::Arrays;
    let r = reference(random);
    let s = reference(random);
    let a = range(random);
    let b = bounded(random);
    let n = 1 + random.below(3);
    match random.below(24) {
        0..=3 => format!("{}", random.below(10)),
        4 => random.pick(&["x", "TRUE", "abc", "-1.5"]).to_owned(),
        5 => String::new(),
        6 => format!("={r}+{s}"),
        7 => format!("=SUM({a})"),
        8 => format!("=IF({r}>3,{s},{n})"),
        9 => format!("=VLOOKUP({r},{a},1,FALSE)"),
        10 => format!("=INDIRECT(\"{}\")", cell_name(random)),
        11 => format!("=SUM(OFFSET({r},{n},0,2,1))"),
        12 => format!("=COUNTIF({a},\">2\")"),
        13 => format!("=IFERROR(1/{r},\"none\")"),
        14 => format!("=MATCH({r},{a},0)"),
        15 => format!("={r}&\"-\"&{s}"),
        16 => format!("=INDEX({a},{n})"),
        17 => format!("=XLOOKUP({r},{a},{a},\"none\")"),
        18 => format!("=COUNTBLANK({a})"),
        19 => format!("=SUMPRODUCT({b},{b})"),
        20 => format!("=MAX({a})-MIN({a})"),
        21 => format!("=VLOOKUP({r},{a},1)"),
        22 | 23 if arrays => match random.below(8) {
            0 => format!("=SEQUENCE({n})"),
            1 => format!("=SEQUENCE(MAX(1,MIN(3,{r})))"),
            2 => format!("=SORT({b})"),
            3 => format!("=FILTER({b},{b}>3)"),
            4 => format!("=UNIQUE({b})"),
            5 => format!("={b}"),
            6 => format!("=TRANSPOSE({b})"),
            _ => format!("=SUM({}#)", cell_name(random)),
        },
        _ => format!("={r}"),
    }
}

/// Whether a history compares evaluating with work shared between formulas
/// against evaluating without (`Sharing::Compared`): its formulas then
/// include expressions that formulas share, and its models share whatever
/// they can, ranges of a single cell included.
#[derive(Clone, Copy, PartialEq)]
enum Sharing {
    Usual,
    Compared,
}

/// Has `model` share whatever it can under `Sharing::Compared`.
fn share(model: &mut Model, sharing: Sharing) {
    if sharing == Sharing::Compared {
        model.evaluation.shared.fewest_cells = Some(1);
    }
}

/// `model` stored and read back, evaluating without shared work.
fn reloaded_unshared(model: &Model) -> Model<'static> {
    let mut unshared = reloaded(model);
    unshared.evaluation.shared.fewest_cells = None;
    unshared
}

/// The recursion limit a history gives the model it evaluates from storage,
/// from 1 to 8 formulas: the other models keep the usual one, and all of
/// them must agree, so where the recursion unwinds changes nothing.
fn shallow(model: &mut Model, seed: u64) {
    model.set_max_evaluation_depth(1 + (seed % 8) as usize);
}

/// The stack of the threads that run models with no recursion limit at all.
const UNBOUNDED_THREAD_STACK: usize = 256 << 20;

/// Absolute ranges of one column of the cells the histories use, on the
/// formula's sheet or on `Sheet2`, and of the same rows in another column.
/// They are few, so that formulas meet the same expressions.
fn absolute_ranges(random: &mut Random) -> (String, String) {
    let (x, y) = [
        ("$A$1:$A$6", "$B$1:$B$6"),
        ("Sheet2!$A$1:$A$6", "Sheet2!$B$1:$B$6"),
        ("Sheet2!$C$1:$C$6", "Sheet1!$C$1:$C$6"),
    ][random.below(3)];
    (x.to_owned(), y.to_owned())
}

/// A formula with an expression other formulas may share: FILTER's data
/// and arrays LET binds, over absolute ranges, with LAMBDA, ISOMITTED, an
/// omitted argument against an empty cell, values of every type, errors,
/// volatile functions and references to the other sheet.
fn shareable(random: &mut Random) -> String {
    let (x, y) = absolute_ranges(random);
    let r = reference(random);
    let k = random.below(6);
    match random.below(22) {
        0 => format!("=SUM(FILTER({x}+0,{y}>{k},0))"),
        1 => format!("=SUM(FILTER({x}*2,{y}<>\"\",0))"),
        2 => format!("=LET(v,{x}*1,SUM(IFERROR(v,0)))"),
        3 => format!("=LET(val,,SUM(FILTER(IF(ISOMITTED(val),{x}*2,{x}*3),{y}={k},0)))"),
        4 => format!(
            "=LET(val,IF(FALSE,0,{r}),SUM(FILTER(IF(ISOMITTED(val),{x}*2,{x}*3),{y}={k},0)))"
        ),
        5 => format!(
            "=LET(f,LAMBDA(a,b,IF(ISOMITTED(b),a*2,a+b)),SUM(IFERROR(FILTER(f({x},),{y}>0,0),0)))"
        ),
        6 => format!(
            "=LET(f,LAMBDA(a,b,IF(ISOMITTED(b),a*2,a+b)),SUM(IFERROR(FILTER(f({x},{r}),{y}>0,0),0)))"
        ),
        7 => format!(
            "=LET(v,IF(TRUE,{r}),SUM(IFERROR(FILTER(IF(ISTEXT(v),{x},IF(ISBLANK(v),{x}*3,IF(ISLOGICAL(v),{x}*5,{x}*2))),{y}<>0,0),0)))"
        ),
        8 => format!("=SUM(IFERROR(FILTER({x}+IF(RAND()>2,1,0),{y}>{k},0),-1))"),
        9 => format!("=SUM(IFERROR(FILTER({x}+0,{y}>{k},0),-1))+IF(NOW()>0,0,1)"),
        10 => format!("=LET(rows,{y}={r},ROWS(FILTER({x},rows,\"\")))"),
        11 => format!("=INDEX(FILTER({x}&\"\",{y}>{k},\"-\"),1)"),
        12 => format!("=SUM(IFERROR(FILTER(1/{x},{y}<>\"\",0),100))"),
        13 => format!("=LET(e,1/{r},SUM(FILTER(IFERROR({x}/e,{x}),{y}>0,0)))"),
        14 => format!("=FILTER({x}*1,{y}>{k},\"none\")"),
        15 => format!("=SUM(FILTER(LAMBDA(a,a+{k})({x}),ISNUMBER({y}),0))"),
        16 => format!("=LET(k,{k},SUM(FILTER(LET(k,k+1,{x}*k),{y}<>\"\",0)))"),
        17 => format!("=LET(k,{r},SUM(IFERROR(FILTER(LET(k,k*2,j,k+1,{x}*j),{y}>0,0),0)))"),
        18 => format!(
            "=LET(f,LAMBDA(k,{x}*k),k,{k},SUM(IFERROR(FILTER(f(k+1),{y}>0,0),0)))"
        ),
        19 => format!("=LET(k,{k},SUM(IFERROR(FILTER(LAMBDA(k,{x}+k)(k*3),{y}>0,0),0)))"),
        20 => format!("=LET(a,{x},SUM(IFERROR(FILTER(LET(a,a*{k},b,a+1,b),{y}>0,0),0)))"),
        _ => format!(
            "=LET(a,{k},b,LET(a,a+1,a*2),SUM(IFERROR(FILTER(LET(b,b+a,{x}*b),{y}<>0,0),0)))"
        ),
    }
}

/// Whether a history's workbook has the defined names of `LOOP_NAMES` and
/// formulas that use them (`named_loop_input`). The histories pinned before
/// names were drawn have none.
#[derive(Clone, Copy, PartialEq)]
enum Names {
    Without,
    Loops,
}

/// Defined names that formulas of the histories put on loops: directly, as
/// `=LoopName` in Sheet1!B1 is; through other names, LET, a LAMBDA, or
/// another sheet; and through names alone.
const LOOP_NAMES: [(&str, &str); 10] = [
    ("LoopName", "Sheet1!$B$1+1"),
    ("ChainName", "ChainLink*2"),
    ("ChainLink", "Sheet1!$D$2+1"),
    ("LetName", "LET(x,Sheet2!$A$3,x+1)"),
    ("LambdaName", "LAMBDA(v,v+Sheet2!$E$4)"),
    ("CallName", "LAMBDA(v,v*2)(Sheet1!$C$5)"),
    ("Across", "Sheet2!$C$2+Sheet1!$E$1"),
    ("SelfName", "SelfName+1"),
    ("PingName", "PongName+1"),
    ("PongName", "PingName+1"),
];

/// Defines `LOOP_NAMES` in `model` under `Names::Loops`.
fn define_loop_names(model: &mut Model, names: Names) {
    if names == Names::Loops {
        for (name, formula) in LOOP_NAMES {
            define(model, name, formula);
        }
    }
}

/// A formula that uses the names of `LOOP_NAMES`.
fn named_loop_input(random: &mut Random) -> String {
    let r = reference(random);
    let n = random.below(9);
    match random.below(12) {
        0 => format!("=IFERROR(LoopName,{n})"),
        1 => "=LoopName".to_owned(),
        2 => format!("=IFERROR(ChainName,{n})"),
        3 => format!("=LetName+{r}"),
        4 => format!("=IFERROR(LambdaName({r}),{n})"),
        5 => format!("=IFERROR(CallName,{n})"),
        6 => "=Across*2".to_owned(),
        7 => format!("=IFERROR(SelfName,{n})"),
        8 => format!("=IFERROR(PingName,{n})+{r}"),
        9 => "=SUM(LoopName,ChainName)".to_owned(),
        10 => format!("=LET(q,LoopName,IFERROR(q,{n}))"),
        _ => format!("=LAMBDA(z,IFERROR(z+Across,{n}))(ChainName)"),
    }
}

/// A cell input of a history: under `Names::Loops`, a fifth of the time a
/// formula that uses the names of `LOOP_NAMES`, else what `input_sharing`
/// gives.
fn drawn(
    random: &mut Random,
    mode: Mode,
    sharing: Sharing,
    names: Names,
    next: fn(&mut Random, Mode) -> String,
) -> String {
    if names == Names::Loops && random.below(5) == 0 {
        return named_loop_input(random);
    }
    input_sharing(random, mode, sharing, next)
}

/// A cell input of a history: under `Sharing::Compared`, half the time a
/// formula with work to share, else what `next` gives.
fn input_sharing(
    random: &mut Random,
    mode: Mode,
    sharing: Sharing,
    next: fn(&mut Random, Mode) -> String,
) -> String {
    if sharing == Sharing::Compared && random.below(2) == 0 {
        return shareable(random);
    }
    next(random, mode)
}

/// The text of a cell, and for a spill cell the array it belongs to: two
/// arrays can spill the same values, and which one holds a cell decides
/// what the next edit gives.
fn shown(model: &Model, sheet: u32, row: i32, column: i32) -> String {
    let text = model._get_text_at(sheet, row, column);
    let owner = model.workbook.worksheet(sheet).ok().and_then(|worksheet| {
        match worksheet.cell(row, column).as_deref() {
            Some(crate::types::Cell::SpillCell { a, .. }) => Some(*a),
            _ => None,
        }
    });
    match owner {
        Some((anchor_row, anchor_column)) => format!("{text}<R{anchor_row}C{anchor_column}"),
        None => text,
    }
}

fn everything(model: &Model) -> Vec<String> {
    let mut texts = Vec::new();
    for sheet in 0..model.workbook.worksheets.len() as u32 {
        for row in 1..=ROWS + 6 {
            for column in 1..=COLUMNS + ROWS + 1 {
                texts.push(shown(model, sheet, row, column));
            }
        }
    }
    texts
}

/// Whether evaluating the stored workbook again gives what the first
/// evaluation gave, `first`.
fn settles(model: &mut Model, first: &[String], texts: fn(&Model) -> Vec<String>) -> bool {
    model.evaluate();
    texts(model) == first
}

/// The seeds a seeded comparison runs: `IRONCALC_FUZZ_FROM` (1 by default)
/// to `IRONCALC_FUZZ_SEEDS` (300 by default), and how many that is.
fn seed_range() -> (std::ops::RangeInclusive<u64>, u64) {
    let read = |name: &str, default: u64| -> u64 {
        std::env::var(name)
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(default)
    };
    let last = read("IRONCALC_FUZZ_SEEDS", 300);
    let first = read("IRONCALC_FUZZ_FROM", 1).clamp(1, last);
    (first..=last, last - first + 1)
}

/// What `value_history` counts over many seeds: edits evaluated
/// incrementally, of all workbooks, of those with arrays and of those with
/// contested arrays.
#[derive(Default, Debug)]
struct ValueCounts {
    shared: usize,
    runs: usize,
    array_runs: usize,
    contested_runs: usize,
}

/// Runs the history of `seed`: a workbook of two sheets, then twenty-five
/// steps of one or two cell edits, with a reload now and then, each evaluated
/// by changed cells, by a full evaluation in memory and by a full evaluation
/// of the stored workbook, which must all agree.
fn value_history(seed: u64, sharing: Sharing, names: Names, counts: &mut ValueCounts) {
    let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mode = match seed % 4 {
        0 => Mode::Arrays,
        2 => Mode::Contested,
        _ => Mode::Plain,
    };
    let first_cells = if mode == Mode::Contested { 3 } else { 20 };
    let mut changed_only = new_empty_model();
    let mut everything_model = new_empty_model();
    for model in [&mut changed_only, &mut everything_model] {
        model.new_sheet();
        share(model, sharing);
        define_loop_names(model, names);
    }
    let mut inputs: std::collections::BTreeMap<(u32, i32, i32), String> =
        std::collections::BTreeMap::new();
    let mut cells = Vec::new();
    for _ in 0..first_cells {
        let sheet = random.below(SHEETS.len()) as u32;
        let row = 1 + random.below(ROWS as usize) as i32;
        let column = 1 + random.below(COLUMNS as usize) as i32;
        cells.push((
            sheet,
            row,
            column,
            drawn(&mut random, mode, sharing, names, input),
        ));
    }
    for (sheet, row, column, value) in &cells {
        inputs.insert((*sheet, *row, *column), value.clone());
        changed_only
            .set_user_input(*sheet, *row, *column, value.clone())
            .unwrap();
        everything_model
            .set_user_input(*sheet, *row, *column, value.clone())
            .unwrap();
    }
    changed_only.evaluate();
    everything_model.evaluate();
    let mut history: Vec<String> = Vec::new();
    for step in 0..25 {
        if random.below(10) == 0 {
            changed_only = reloaded(&changed_only);
            share(&mut changed_only, sharing);
            history.push(format!("step {step}: saved and reloaded"));
        }
        let mut cold = reloaded(&changed_only);
        share(&mut cold, sharing);
        shallow(&mut cold, seed);
        let mut changed = Vec::new();
        for _ in 0..1 + random.below(2) {
            let sheet = random.below(SHEETS.len()) as u32;
            let row = 1 + random.below(ROWS as usize) as i32;
            let column = 1 + random.below(COLUMNS as usize) as i32;
            let value = drawn(&mut random, mode, sharing, names, input);
            changed_only
                .set_user_input(sheet, row, column, value.clone())
                .unwrap();
            everything_model
                .set_user_input(sheet, row, column, value.clone())
                .unwrap();
            cold.set_user_input(sheet, row, column, value.clone())
                .unwrap();
            inputs.insert((sheet, row, column), value.clone());
            changed.push((CellReferenceIndex { sheet, row, column }, value));
        }
        let positions: Vec<CellReferenceIndex> = changed.iter().map(|(cell, _)| *cell).collect();
        let partial = changed_only.evaluate_changed(&positions);
        if partial.is_some() {
            counts.runs += 1;
            if mode == Mode::Arrays {
                counts.array_runs += 1;
            }
            if mode == Mode::Contested {
                counts.contested_runs += 1;
            }
        }
        history.push(format!("step {step}: {changed:?} ran {partial:?}"));
        everything_model.evaluate();
        cold.evaluate();
        let found = everything(&changed_only);
        let expected = everything(&everything_model);
        let from_storage = everything(&cold);
        let width = (COLUMNS + ROWS + 1) as usize;
        let per_sheet = (ROWS + 6) as usize * width;
        let place = |at: usize| {
            let sheet = at / per_sheet;
            let row = (at % per_sheet) / width + 1;
            let column = (at % per_sheet) % width + 1;
            format!("sheet {sheet} R{row}C{column}")
        };
        if sharing == Sharing::Compared {
            let mut unshared = reloaded_unshared(&cold);
            unshared.evaluate();
            counts.shared += cold.evaluation.shared.taken;
            let unshared = everything(&unshared);
            let changes: Vec<String> = from_storage
                .iter()
                .zip(&unshared)
                .enumerate()
                .filter(|(_, (a, b))| a != b)
                .map(|(at, (a, b))| format!("{} shared {a:?}, unshared {b:?}", place(at)))
                .collect();
            assert!(
                changes.is_empty(),
                "seed {seed}, step {step}, after {changed:?}: sharing work changes results: {changes:?}\ncells {cells:?}\n{}",
                history.join("\n")
            );
        }
        cold.evaluate();
        let again = everything(&cold);
        let changes: Vec<String> = from_storage
            .iter()
            .zip(&again)
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(at, (a, b))| format!("{} {a:?} then {b:?}", place(at)))
            .collect();
        assert!(
            changes.is_empty(),
            "seed {seed}, step {step}, after {changed:?}: evaluating the stored workbook again changes it: {changes:?}\ncells {cells:?}\n{}",
            history.join("\n")
        );
        let mut rebuilt = model_from(&inputs_and_names_of(&cold));
        share(&mut rebuilt, sharing);
        rebuilt.evaluate();
        let changes: Vec<String> = from_storage
            .iter()
            .zip(&everything(&rebuilt))
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(at, (a, b))| format!("{} {a:?} then {b:?}", place(at)))
            .collect();
        assert!(
            changes.is_empty(),
            "seed {seed}, step {step}, after {changed:?}: evaluating the inputs of the evaluated workbook gives another: {changes:?}\ncells {cells:?}\n{}",
            history.join("\n")
        );
        if from_storage != expected {
            panic!(
                "seed {seed}, step {step}, after {changed:?}: a full evaluation after a reload gives {from_storage:?}, one in memory {expected:?}\ncells {cells:?}\n{}",
                history.join("\n")
            );
        }
        if found != expected {
            let mut fresh = new_empty_model();
            fresh.new_sheet();
            define_loop_names(&mut fresh, names);
            for ((sheet, row, column), value) in &inputs {
                fresh
                    .set_user_input(*sheet, *row, *column, value.clone())
                    .unwrap();
            }
            fresh.evaluate();
            let from_scratch = everything(&fresh);
            let width = (COLUMNS + ROWS + 1) as usize;
            let per_sheet = (ROWS + 6) as usize * width;
            let differences: Vec<String> = found
                .iter()
                .zip(&expected)
                .enumerate()
                .filter(|(_, (a, b))| a != b)
                .map(|(at, (a, b))| {
                    let c = &from_scratch[at];
                    let sheet = (at / per_sheet) as u32;
                    let row = ((at % per_sheet) / width + 1) as i32;
                    let column = ((at % per_sheet) % width + 1) as i32;
                    let formula = changed_only
                        .get_cell_formula(sheet, row, column)
                        .unwrap_or_default()
                        .unwrap_or_default();
                    format!("sheet {sheet} R{row}C{column} {formula:?}: changed-only {a:?}, everything {b:?}, from scratch {c:?}")
                })
                .collect();
            panic!(
                "seed {seed}, step {step}, after {changed:?}\n{}\ncells {cells:?}\n{}",
                differences.join("\n"),
                history.join("\n")
            );
        }
    }
}

#[test]
fn evaluating_changed_cells_gives_what_evaluating_everything_gives() {
    let (range, seeds) = seed_range();
    let mut counts = ValueCounts::default();
    for seed in range {
        value_history(seed, Sharing::Usual, Names::Loops, &mut counts);
    }
    let ValueCounts {
        shared: _,
        runs: incremental_runs,
        array_runs: incremental_array_runs,
        contested_runs: incremental_contested_runs,
    } = counts;
    assert!(
        incremental_runs > seeds as usize,
        "only {incremental_runs} edits were evaluated incrementally"
    );
    assert!(
        incremental_contested_runs > seeds as usize / 4,
        "only {incremental_contested_runs} edits of workbooks with contested arrays were evaluated incrementally"
    );
    assert!(
        incremental_array_runs > seeds as usize / 4,
        "only {incremental_array_runs} edits of workbooks with arrays were evaluated incrementally"
    );
}

/// Every value and every input of the first `SPREAD` rows and columns of
/// every sheet, enough to hold everything the structural edits push around.
const SPREAD: i32 = 24;

fn contents(model: &Model) -> Vec<String> {
    let mut texts = Vec::new();
    for sheet in 0..model.workbook.worksheets.len() as u32 {
        for row in 1..=SPREAD {
            for column in 1..=SPREAD {
                let formula = model
                    .get_cell_formula(sheet, row, column)
                    .unwrap_or_default()
                    .unwrap_or_default();
                texts.push(format!(
                    "{sheet}:{row}:{column}={formula}|{}",
                    shown(model, sheet, row, column)
                ));
            }
        }
    }
    texts
}

/// The input of every cell, with spilled cells left out: which array gets a
/// cell two arrays want depends on history, which undo cannot bring back.
fn inputs_of(model: &Model) -> Vec<String> {
    let mut texts = Vec::new();
    for (sheet, worksheet) in model.workbook.worksheets.iter().enumerate() {
        for row in 1..=SPREAD {
            for column in 1..=SPREAD {
                let spilled = matches!(
                    worksheet.cell(row, column).as_deref(),
                    Some(crate::types::Cell::SpillCell { .. })
                );
                let input = if spilled {
                    String::new()
                } else {
                    model
                        .get_cell_input(sheet as u32, row, column)
                        .unwrap_or_default()
                };
                texts.push(format!("{sheet}:{row}:{column}={input}"));
            }
        }
    }
    texts
}

/// Spill cells whose anchor is gone, is not an array, or keeps an area that
/// does not cover them. Nothing ever clears such a cell.
fn orphan_spills(model: &Model) -> Vec<String> {
    use crate::types::Cell;
    let mut found = Vec::new();
    for (sheet, worksheet) in model.workbook.worksheets.iter().enumerate() {
        for (row, column, cell) in worksheet.sheet_data.cells() {
            let Cell::SpillCell { a, .. } = &*cell else {
                continue;
            };
            let covered = match worksheet.cell(a.0, a.1).as_deref() {
                Some(Cell::ArrayFormula {
                    r: (width, height), ..
                }) => row >= a.0 && row < a.0 + height && column >= a.1 && column < a.1 + width,
                _ => false,
            };
            if !covered {
                found.push(format!("{sheet}:{row}:{column} of {a:?}"));
            }
        }
    }
    found
}

/// Lines inserted (`delta > 0`) or deleted at `at` on one sheet.
#[derive(Clone, Copy, Debug)]
struct Lines {
    sheet: u32,
    rows: bool,
    at: i32,
    delta: i32,
}

impl Lines {
    fn place(&self, (sheet, row, column): (u32, i32, i32)) -> Option<(u32, i32, i32)> {
        if sheet != self.sheet {
            return Some((sheet, row, column));
        }
        let line = if self.rows { row } else { column };
        let moved = if line < self.at {
            line
        } else if self.delta < 0 && line < self.at - self.delta {
            return None;
        } else {
            line + self.delta
        };
        Some(if self.rows {
            (sheet, moved, column)
        } else {
            (sheet, row, moved)
        })
    }
}

/// What every formula reads after inserting or deleting lines, as the text
/// the old way of displacing gives it from its place before.
fn displaced_texts(
    model: &Model,
    lines: &Lines,
) -> std::collections::BTreeMap<(u32, i32, i32), String> {
    use crate::expressions::parser::stringify::{to_string_displaced, DisplaceData};
    let mut texts = std::collections::BTreeMap::new();
    let data = if lines.rows {
        DisplaceData::Row {
            sheet: lines.sheet,
            row: lines.at,
            delta: lines.delta,
        }
    } else {
        DisplaceData::Column {
            sheet: lines.sheet,
            column: lines.at,
            delta: lines.delta,
        }
    };
    for (sheet, worksheet) in model.workbook.worksheets.iter().enumerate() {
        for (row, column, cell) in worksheet.sheet_data.cells() {
            let Some(f) = cell.get_formula() else {
                continue;
            };
            let Some(place) = lines.place((sheet as u32, row, column)) else {
                continue;
            };
            let node = &model.parsed_formulas[sheet][f as usize].0;
            let text = to_string_displaced(
                node,
                &crate::expressions::types::CellReferenceRC {
                    sheet: worksheet.get_name(),
                    row,
                    column,
                },
                &data,
                model.locale,
                model.language,
            );
            texts.insert(place, format!("={text}"));
        }
    }
    texts
}

#[derive(Debug)]
enum Step {
    Edit((u32, i32, i32, String)),
    Lines(Lines),
    Sheet(SheetStep),
    Sort(Sort),
    Undo,
    Redo,
    Reload,
}

/// Names the formulas of `sheet_input` give sheets, and sheets get, so that a
/// sheet added, renamed or deleted can start or stop being what they name.
const SHEET_NAMES: [&str; 4] = ["Sheet1", "Sheet2", "Sheet3", "Data"];

#[derive(Debug)]
enum SheetStep {
    Add(&'static str),
    Rename(u32, &'static str),
    Delete(u32),
    Move(u32, u32),
}

/// The rows `top..=bottom` of columns `left..=right` put in order of the
/// text of column `key`, the way the app sorts: every cell written again,
/// formulas copied to their new row.
#[derive(Debug)]
struct Sort {
    sheet: u32,
    top: i32,
    bottom: i32,
    left: i32,
    right: i32,
    key: i32,
}

fn sheet_input(random: &mut Random, mode: Mode) -> String {
    if random.below(6) != 0 {
        return input(random, mode);
    }
    let name = random.pick(&SHEET_NAMES);
    let cell = cell_name(random);
    match random.below(6) {
        0 => "=SHEETS()".to_owned(),
        1 => format!("=SUM({name}!{})", bounded(random)),
        2 => format!("=INDIRECT(\"{name}!{cell}\")"),
        3 => format!("=ISREF({name}!{cell})"),
        4 => format!("=SHEET({name}!{cell})"),
        _ => format!("={name}!{cell}+1"),
    }
}

/// The rows of `sort` in their new order: the old row of each new one.
/// Each model moves the rows where it can; each moved cell must read as the
/// input writing it again would give, but for a reference to a missing
/// sheet, which moving keeps and copying turns into `#REF!`.
fn sorted_order(model: &crate::UserModel, sort: &Sort) -> Vec<i32> {
    let mut rows: Vec<(String, i32)> = (sort.top..=sort.bottom)
        .map(|row| {
            (
                model.get_model()._get_text_at(sort.sheet, row, sort.key),
                row,
            )
        })
        .collect();
    rows.sort();
    rows.into_iter().map(|(_, row)| row).collect()
}

/// `formula` with each reference to one of the `missing` sheets, outside
/// text in quotes, turned into `#REF!`, and each range with one end `#REF!`
/// turned into `#REF!:#REF!`: what copying a formula to another row does to
/// them, where moving it keeps the reference as Excel does.
/// Whether the formula moving rows left in `from`'s column at row `to`,
/// `moved`, differs from what writing it there gives, `copied`, only by
/// references that had fallen off the sheet at `from`, where it read `old`.
/// Token for token, each reference of `moved` that differs stands against
/// one `#REF!` in `copied`, and each range that differs against two
/// endpoints and a colon, each endpoint `#REF!` or the range's own, at least
/// one `#REF!` (`#REF!:#REF!`, `E1:#REF!`); every other token is the same,
/// and `moved` copied back to `from` reads `old` again.
fn fell_off(
    model: &mut crate::UserModel,
    from: CellReferenceIndex,
    to: i32,
    [moved, copied, old]: [&str; 3],
) -> bool {
    use crate::expressions::lexer::util::get_tokens;
    use crate::expressions::token::{Error, TokenType};
    use crate::expressions::types::ParsedReference;
    let (moved_tokens, copied_tokens) = (get_tokens(moved), get_tokens(copied));
    let fell = |token: &TokenType| *token == TokenType::Error(Error::REF);
    let endpoint = |token: &TokenType, sheets: &[&Option<String>], end: &ParsedReference| {
        fell(token)
            || matches!(
                token,
                TokenType::Reference { sheet, row, column, absolute_column, absolute_row }
                    if sheets.contains(&sheet)
                        && *row == end.row
                        && *column == end.column
                        && *absolute_column == end.absolute_column
                        && *absolute_row == end.absolute_row
            )
    };
    let mut cut = 0;
    let mut at = 0;
    for moved in &moved_tokens {
        let Some(copied) = copied_tokens.get(at) else {
            return false;
        };
        if moved.token == copied.token {
            at += 1;
            continue;
        }
        match &moved.token {
            TokenType::Reference { .. } if fell(&copied.token) => at += 1,
            TokenType::Range { sheet, left, right } => {
                let [first, colon, last] = match copied_tokens.get(at..at + 3) {
                    Some([first, colon, last]) => [&first.token, &colon.token, &last.token],
                    _ => return false,
                };
                if *colon != TokenType::Colon
                    || !(fell(first) || fell(last))
                    || !endpoint(first, &[sheet], left)
                    || !endpoint(last, &[sheet, &None], right)
                {
                    return false;
                }
                at += 3;
            }
            _ => return false,
        }
        cut += 1;
    }
    at == copied_tokens.len()
        && cut > 0
        && model
            .extend_copied_value(moved, &CellReferenceIndex { row: to, ..from }, &from)
            .is_ok_and(|back| back == old)
}

#[test]
fn a_moved_formula_differs_from_its_copy_only_by_references_that_fell_off() {
    let mut model = crate::UserModel::from_model(new_empty_model());
    let from = CellReferenceIndex {
        sheet: 0,
        row: 2,
        column: 2,
    };
    assert!(fell_off(
        &mut model,
        from,
        7,
        ["=A2+1", "=#REF!+1", "=#REF!+1"]
    ));
    assert!(!fell_off(
        &mut model,
        from,
        7,
        ["=A3&\"#REF!\"", "=A2&\"#REF!\"", "=#REF!&\"#REF!\""]
    ));
    assert!(!fell_off(
        &mut model,
        from,
        7,
        ["=A2+2", "=#REF!+1", "=#REF!+1"]
    ));
    assert!(!fell_off(
        &mut model,
        from,
        7,
        ["=A6+1", "=#REF!+1", "=#REF!+1"]
    ));
    assert!(fell_off(
        &mut model,
        from,
        7,
        [
            "=COUNTBLANK(B1:B2)",
            "=COUNTBLANK(#REF!:#REF!)",
            "=COUNTBLANK(#REF!:#REF!)"
        ]
    ));
    assert!(!fell_off(
        &mut model,
        from,
        7,
        ["=A2+1", "=#REF!:#REF!+1", "=#REF!+1"]
    ));
}

fn references_to_missing_sheets_cut(formula: &str, missing: &[&str]) -> String {
    let cut = missing_sheets_cut(formula, missing);
    let reference = |c: char| c.is_ascii_alphanumeric() || c == '$';
    let mut out = String::new();
    let mut rest = cut.as_str();
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix(":#REF!") {
            let start = out.trim_end_matches(reference).len();
            if start < out.len()
                && !out[..start].ends_with(|c: char| c.is_alphanumeric() || c == '_')
            {
                out.truncate(start);
                out.push_str("#REF!");
            }
            out.push_str(":#REF!");
            rest = after;
            continue;
        }
        if let Some(after) = rest.strip_prefix("#REF!:") {
            let end = after.find(|c: char| !reference(c)).unwrap_or(after.len());
            out.push_str("#REF!:");
            if end > 0 {
                out.push_str("#REF!");
            }
            rest = &after[end..];
            continue;
        }
        let next = rest.chars().next().unwrap_or_default();
        out.push(next);
        rest = &rest[next.len_utf8()..];
    }
    out
}

fn missing_sheets_cut(formula: &str, missing: &[&str]) -> String {
    let mut cut = String::new();
    let mut rest = formula;
    let mut quoted = false;
    'scan: while let Some(next) = rest.chars().next() {
        if next == '"' {
            quoted = !quoted;
        }
        if !quoted {
            for name in missing {
                let named = format!("{name}!");
                let boundary = !cut.ends_with(|c: char| c.is_alphanumeric() || c == '_');
                if boundary && rest.starts_with(&named) {
                    let reference = rest[named.len()..]
                        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '$' || c == ':'))
                        .unwrap_or(rest.len() - named.len());
                    cut.push_str("#REF!");
                    rest = &rest[named.len() + reference..];
                    continue 'scan;
                }
            }
        }
        cut.push(next);
        rest = &rest[next.len_utf8()..];
    }
    cut
}

/// Every cell of the rows of `sort` in their new order, a formula copied
/// from its old row to its new one: what moving the rows must give, but for
/// references to missing sheets (`references_to_missing_sheets_cut`).
fn sorted_writes(model: &mut crate::UserModel, sort: &Sort) -> Vec<(i32, i32, String)> {
    let order = sorted_order(model, sort);
    let mut writes = Vec::new();
    for (offset, from) in order.iter().enumerate() {
        let to = sort.top + offset as i32;
        for column in sort.left..=sort.right {
            let input = model
                .get_model()
                .get_cell_input(sort.sheet, *from, column)
                .unwrap_or_default();
            let input = if input.starts_with('=') && *from != to {
                model
                    .extend_copied_value(
                        &input,
                        &CellReferenceIndex {
                            sheet: sort.sheet,
                            row: *from,
                            column,
                        },
                        &CellReferenceIndex {
                            sheet: sort.sheet,
                            row: to,
                            column,
                        },
                    )
                    .unwrap_or(input)
            } else {
                input
            };
            writes.push((to, column, input));
        }
    }
    writes
}

/// What `structural_history` counts over many seeds.
#[derive(Default, Debug)]
struct StructuralCounts {
    shared: usize,
    incremental: usize,
    structural: usize,
    structural_incremental: usize,
    undone: usize,
    undone_incremental: usize,
    complete_before_structural: usize,
    sheet_steps: usize,
    sheet_steps_incremental: usize,
    sheet_steps_with_record: usize,
    sorts: usize,
    rows_moved: usize,
    sorts_refused: usize,
}

/// Runs the history of `seed`: a workbook of two sheets, then thirty
/// structural edits, sheet steps, sorts, cell edits, undos, redos and
/// reloads, each evaluated by changed cells, by a full evaluation in memory
/// and by a full evaluation of the stored workbook, which must all agree.
/// `moves` lets the history move sheets; the histories of earlier versions
/// of the comparison, pinned below, do not.
fn structural_history(
    seed: u64,
    moves: bool,
    sharing: Sharing,
    names: Names,
    counts: &mut StructuralCounts,
) {
    use crate::UserModel;
    let mut random = Random(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
    let mode = match seed % 4 {
        0 => Mode::Arrays,
        2 => Mode::Contested,
        _ => Mode::Plain,
    };
    let mut start = new_empty_model();
    start.new_sheet();
    define_loop_names(&mut start, names);
    let first_cells = if mode == Mode::Contested { 4 } else { 20 };
    for _ in 0..first_cells {
        let sheet = random.below(SHEETS.len()) as u32;
        let row = 1 + random.below(ROWS as usize) as i32;
        let column = 1 + random.below(COLUMNS as usize) as i32;
        start
            .set_user_input(
                sheet,
                row,
                column,
                drawn(&mut random, mode, sharing, names, sheet_input),
            )
            .unwrap();
    }
    start.evaluate();
    let shared = |model: &Model| {
        let mut model = reloaded(model);
        share(&mut model, sharing);
        UserModel::from_model(model)
    };
    let mut changed_only = shared(&start);
    let mut everything_model = shared(&start);
    changed_only.pause_evaluation();
    everything_model.pause_evaluation();
    changed_only.evaluate();
    everything_model.evaluate();
    let mut history: Vec<String> = vec![format!(
        "start {:?}",
        inputs_of(&start)
            .into_iter()
            .filter(|text| !text.ends_with('='))
            .collect::<Vec<_>>()
    )];
    let mut undo_stack: Vec<(Vec<String>, usize, usize)> = Vec::new();
    let mut redo_stack: Vec<(Vec<String>, usize, usize)> = Vec::new();
    for step_number in 0..30 {
        let count = changed_only.get_model().workbook.worksheets.len();
        let step = match random.below(16) {
            14 => Step::Sheet(match random.below(if moves { 4 } else { 3 }) {
                0 => SheetStep::Add(random.pick(&SHEET_NAMES)),
                1 => SheetStep::Rename(random.below(count) as u32, random.pick(&SHEET_NAMES)),
                2 => SheetStep::Delete(random.below(count) as u32),
                _ => SheetStep::Move(random.below(count) as u32, random.below(count) as u32),
            }),
            15 => {
                let top = 1 + random.below(ROWS as usize) as i32;
                let left = 1 + random.below(COLUMNS as usize) as i32;
                let right = left + random.below(3) as i32;
                Step::Sort(Sort {
                    sheet: random.below(count) as u32,
                    top,
                    bottom: top + 1 + random.below(3) as i32,
                    left,
                    right,
                    key: left + random.below((right - left + 1) as usize) as i32,
                })
            }
            5..=8 => Step::Lines(Lines {
                sheet: random.below(count) as u32,
                rows: random.below(2) == 0,
                at: 1 + random.below(ROWS as usize + 1) as i32,
                delta: if random.below(2) == 0 {
                    1 + random.below(2) as i32
                } else {
                    -(1 + random.below(2) as i32)
                },
            }),
            9..=10 if !undo_stack.is_empty() => Step::Undo,
            11 if !redo_stack.is_empty() => Step::Redo,
            12 => Step::Reload,
            _ => Step::Edit((
                random.below(count) as u32,
                1 + random.below(ROWS as usize) as i32,
                1 + random.below(COLUMNS as usize) as i32,
                drawn(&mut random, mode, sharing, names, sheet_input),
            )),
        };
        let before_inputs = inputs_of(changed_only.get_model());
        let mut expected_inputs = None;
        let mut expected_texts = None;
        let mut cells = Vec::new();
        let mut sheet_done = false;
        let mut had_sheet_record = false;
        match &step {
            Step::Edit((sheet, row, column, value)) => {
                changed_only
                    .set_user_input(*sheet, *row, *column, value)
                    .unwrap();
                everything_model
                    .set_user_input(*sheet, *row, *column, value)
                    .unwrap();
                cells.push(CellReferenceIndex {
                    sheet: *sheet,
                    row: *row,
                    column: *column,
                });
                undo_stack.push((before_inputs.clone(), 1, 1));
                redo_stack.clear();
            }
            Step::Lines(lines) => {
                let Lines {
                    sheet,
                    rows,
                    at,
                    delta,
                } = lines;
                expected_texts = Some(displaced_texts(changed_only.get_model(), lines));
                if changed_only.get_model().evaluation.dependencies.complete {
                    counts.complete_before_structural += 1;
                }
                let apply = |model: &mut UserModel| match (*rows, *delta > 0) {
                    (true, true) => model.insert_rows(*sheet, *at, *delta),
                    (true, false) => model.delete_rows(*sheet, *at, -*delta),
                    (false, true) => model.insert_columns(*sheet, *at, *delta),
                    (false, false) => model.delete_columns(*sheet, *at, -*delta),
                };
                let done = apply(&mut changed_only);
                let mirrored = apply(&mut everything_model);
                assert_eq!(done.is_ok(), mirrored.is_ok(), "seed {seed}: {step:?}");
                if done.is_ok() {
                    counts.structural += 1;
                    undo_stack.push((before_inputs.clone(), 1, 1));
                    redo_stack.clear();
                } else {
                    expected_texts = None;
                }
            }
            Step::Sheet(sheet_step) => {
                had_sheet_record = changed_only.get_model().evaluation.dependencies.complete;
                let renamed = |model: &mut UserModel, index: u32, name: &str| {
                    let unchanged =
                        model.get_model().workbook.worksheets[index as usize].name == name;
                    model
                        .rename_sheet(index, name)
                        .map(|()| usize::from(!unchanged))
                };
                let apply = |model: &mut UserModel| -> Result<usize, String> {
                    match *sheet_step {
                        SheetStep::Add(name) => model.add_sheet(name).map(|()| 1),
                        SheetStep::Rename(index, name) => renamed(model, index, name),
                        SheetStep::Delete(index) => model.delete_sheet(index).map(|()| 1),
                        SheetStep::Move(from, to) => {
                            model.move_sheet(from, to).map(|()| usize::from(from != to))
                        }
                    }
                };
                let done = apply(&mut changed_only);
                let mirrored = apply(&mut everything_model);
                assert_eq!(done, mirrored, "seed {seed}: {step:?}");
                if let Ok(undos @ 1..) = done {
                    sheet_done = true;
                    counts.sheet_steps += 1;
                    if had_sheet_record {
                        counts.sheet_steps_with_record += 1;
                    }
                    undo_stack.push((before_inputs.clone(), undos, undos));
                    redo_stack.clear();
                }
            }
            Step::Sort(sort) => {
                let order = sorted_order(&changed_only, sort);
                let writes = sorted_writes(&mut changed_only, sort);
                let before_sort: Vec<(i32, i32, String)> = order
                    .iter()
                    .flat_map(|from| (sort.left..=sort.right).map(move |column| (*from, column)))
                    .map(|(from, column)| {
                        let input = changed_only
                            .get_model()
                            .get_cell_input(sort.sheet, from, column)
                            .unwrap_or_default();
                        (from, column, input)
                    })
                    .collect();
                let results: Vec<Result<(), String>> = [&mut changed_only, &mut everything_model]
                    .into_iter()
                    .map(|model| {
                        model.sort_rows(sort.sheet, sort.top, sort.left, sort.right, &order)
                    })
                    .collect();
                assert_eq!(
                    results[0],
                    results[1],
                    "seed {seed}: the two models sort {sort:?} differently\n{}",
                    history.join("\n")
                );
                counts.sorts += 1;
                match &results[0] {
                    Err(message) => {
                        assert!(
                            [
                                crate::user_model::PART_OF_AN_ARRAY,
                                crate::user_model::MERGED_CELLS_OF_ONE_SIZE
                            ]
                            .contains(&message.as_str()),
                            "seed {seed}: sorting {sort:?} fails with {message:?}\n{}",
                            history.join("\n")
                        );
                        assert_eq!(
                            inputs_of(changed_only.get_model()),
                            before_inputs,
                            "seed {seed}: a refused sort changed the sheet\n{}",
                            history.join("\n")
                        );
                        counts.sorts_refused += 1;
                    }
                    Ok(()) => {
                        counts.rows_moved += 1;
                        let missing: Vec<&str> = SHEET_NAMES
                            .iter()
                            .copied()
                            .filter(|name| {
                                changed_only
                                    .get_model()
                                    .get_sheet_index_by_name(name)
                                    .is_none()
                            })
                            .collect();
                        for ((row, column, input), (from, _, old_input)) in
                            writes.iter().zip(&before_sort)
                        {
                            let now = changed_only
                                .get_model()
                                .get_cell_input(sort.sheet, *row, *column)
                                .unwrap();
                            let copied = references_to_missing_sheets_cut(&now, &missing);
                            let fell_off = fell_off(
                                &mut changed_only,
                                CellReferenceIndex {
                                    sheet: sort.sheet,
                                    row: *from,
                                    column: *column,
                                },
                                *row,
                                [&now, input, old_input],
                            );
                            assert!(
                                now == *input || (copied != now && copied == *input) || fell_off,
                                "seed {seed}: moving rows gives {now:?} and writing them {input:?} at sheet {} R{row}C{column}, from row {from} where it read {old_input:?}\n{}",
                                sort.sheet,
                                history.join("\n")
                            );
                        }
                        undo_stack.push((before_inputs.clone(), 1, 1));
                        redo_stack.clear();
                    }
                }
            }
            Step::Undo => {
                let (inputs, mine, theirs) = undo_stack.pop().unwrap();
                for _ in 0..mine {
                    changed_only.undo().unwrap();
                }
                for _ in 0..theirs {
                    everything_model.undo().unwrap();
                }
                expected_inputs = Some(inputs);
                redo_stack.push((before_inputs.clone(), mine, theirs));
                counts.undone += 1;
            }
            Step::Redo => {
                let (inputs, mine, theirs) = redo_stack.pop().unwrap();
                for _ in 0..mine {
                    changed_only.redo().unwrap();
                }
                for _ in 0..theirs {
                    everything_model.redo().unwrap();
                }
                expected_inputs = Some(inputs);
                undo_stack.push((before_inputs.clone(), mine, theirs));
            }
            Step::Reload => {
                changed_only = shared(changed_only.get_model());
                changed_only.pause_evaluation();
                everything_model = shared(everything_model.get_model());
                everything_model.pause_evaluation();
                undo_stack.clear();
                redo_stack.clear();
            }
        }
        let order: Vec<String> = changed_only
            .get_model()
            .workbook
            .worksheets
            .iter()
            .map(|worksheet| worksheet.name.clone())
            .collect();
        history.push(format!("step {step_number}: {step:?} -> {order:?}"));
        if let Some(texts) = &expected_texts {
            for ((sheet, row, column), text) in texts {
                let found = changed_only
                    .get_model()
                    .get_cell_formula(*sheet, *row, *column)
                    .unwrap_or_default()
                    .unwrap_or_default();
                assert_eq!(
                    &found,
                    text,
                    "seed {seed}: the formula moved to sheet {sheet} R{row}C{column} reads differently\n{}",
                    history.join("\n")
                );
            }
        }
        let mut cold = reloaded(changed_only.get_model());
        share(&mut cold, sharing);
        shallow(&mut cold, seed);
        let mut unshared =
            (sharing == Sharing::Compared).then(|| reloaded_unshared(changed_only.get_model()));
        let partial = changed_only.evaluate_changed(&cells);
        if partial.is_some() {
            counts.incremental += 1;
            match step {
                Step::Lines(_) if expected_texts.is_some() => counts.structural_incremental += 1,
                Step::Sheet(_) if sheet_done && had_sheet_record => {
                    counts.sheet_steps_incremental += 1
                }
                Step::Undo => counts.undone_incremental += 1,
                _ => {}
            }
        }
        everything_model.evaluate();
        cold.evaluate();
        let found = contents(changed_only.get_model());
        let expected = contents(everything_model.get_model());
        let from_storage = contents(&cold);
        let differences = |a: &[String], b: &[String]| -> Vec<String> {
            a.iter()
                .zip(b)
                .filter(|(x, y)| x != y)
                .map(|(x, y)| format!("{x} vs {y}"))
                .take(8)
                .collect()
        };
        if let Some(unshared) = &mut unshared {
            unshared.evaluate();
            counts.shared += cold.evaluation.shared.taken;
            let unshared = contents(unshared);
            assert!(
                unshared == from_storage,
                "seed {seed}, step {step_number}: sharing work changes results, shared then unshared: {:?}\n{}",
                differences(&from_storage, &unshared),
                history.join("\n")
            );
        }
        assert!(
            settles(&mut cold, &from_storage, contents),
            "seed {seed}, step {step_number}: evaluating the stored workbook again changes it: {:?}\n{}",
            differences(&from_storage, &contents(&cold)),
            history.join("\n")
        );
        assert!(
            expected == from_storage,
            "seed {seed}, step {step_number}: a full evaluation after a reload differs from one in memory: {:?}\n{}",
            differences(&from_storage, &expected),
            history.join("\n")
        );
        assert!(
            found == expected,
            "seed {seed}, step {step_number}: evaluating changed cells ({partial:?}) differs from evaluating everything: {:?}\n{}",
            differences(&found, &expected),
            history.join("\n")
        );
        let orphans = orphan_spills(changed_only.get_model());
        assert!(
            orphans.is_empty(),
            "seed {seed}, step {step_number}: spill cells no array covers: {orphans:?}\n{}",
            history.join("\n")
        );
        if let Some(expected_inputs) = expected_inputs {
            let now = inputs_of(changed_only.get_model());
            assert!(
                now == expected_inputs,
                "seed {seed}, step {step_number}: {step:?} does not bring back what was there: {:?}\n{}",
                differences(&now, &expected_inputs),
                history.join("\n")
            );
        }
    }
}

#[test]
fn structural_edits_and_their_undo_evaluate_as_evaluating_everything_does() {
    let (range, seeds) = seed_range();
    let mut counts = StructuralCounts::default();
    for seed in range {
        structural_history(seed, true, Sharing::Usual, Names::Loops, &mut counts);
    }
    let StructuralCounts {
        shared: _,
        incremental,
        structural,
        structural_incremental,
        undone,
        undone_incremental,
        complete_before_structural,
        sheet_steps,
        sheet_steps_incremental,
        sheet_steps_with_record,
        sorts,
        rows_moved,
        sorts_refused,
    } = counts;
    let counts = format!(
        "{structural} structural edits, {complete_before_structural} of them with every read on record, {structural_incremental} evaluated incrementally; {sheet_steps} sheets added, renamed, deleted or moved, {sheet_steps_with_record} of them with every read on record, {sheet_steps_incremental} of those incrementally; {sorts} sorts, {rows_moved} of them by moving rows, {sorts_refused} refused for holding part of an array; {undone} undone, {undone_incremental} incrementally; {incremental} steps incrementally"
    );
    assert!(sheet_steps > seeds as usize, "{counts}");
    assert!(
        sheet_steps_incremental * 10 > sheet_steps_with_record * 9,
        "{counts}"
    );
    assert!(sorts > seeds as usize, "{counts}");
    assert_eq!(rows_moved + sorts_refused, sorts, "{counts}");
    assert!(rows_moved * 2 > sorts, "{counts}");
    assert!(sorts_refused * 50 > sorts, "{counts}");
    assert!(structural > seeds as usize * 5, "{counts}");
    assert!(complete_before_structural > seeds as usize * 2, "{counts}");
    assert!(
        structural_incremental * 10 > complete_before_structural * 9,
        "{counts}"
    );
    assert!(undone > seeds as usize * 2, "{counts}");
    assert!(undone_incremental > seeds as usize / 2, "{counts}");
}

#[test]
fn an_array_that_reads_a_later_array_it_ran_first_stays_incremental() {
    let mut model = new_empty_model();
    model._set("D1", "3");
    model._set("C1", "=SEQUENCE(D1)");
    model._set("A1", "=SEQUENCE(1,1,SUM(C1#))");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "6");
    model._set("D1", "4");
    let incremental = ran(&mut model, &["D1"]).is_some();
    assert!(
        incremental || model.get_max_evaluation_depth() == 1,
        "only the deep-recursion fallback may evaluate everything"
    );
    assert_eq!(model._get_text("A1"), "10");
    assert_eq!(model._get_text("C4"), "4");
}

#[test]
fn a_value_edit_that_most_formulas_read_runs_only_what_reads_it() {
    let mut model = new_empty_model();
    for row in 1..=1000 {
        model._set(&format!("A{row}"), &row.to_string());
        model._set(&format!("B{row}"), &format!("=A{row}*2"));
        model._set(&format!("C{row}"), &format!("=VLOOKUP(A{row},A:B,2,FALSE)"));
    }
    model._set("E1", "=SUM(B:B)");
    model.evaluate();
    model._set("A1", "0.5");
    assert!(
        ran(&mut model, &["A1"]).is_some(),
        "a value edit runs only what reads it"
    );
    assert_eq!(model._get_text("C1"), "1");
    assert_eq!(model._get_text("E1"), "1000999");
}

#[test]
fn a_structural_edit_counts_formulas_that_read_nothing_among_the_formulas() {
    let mut model = new_empty_model();
    for row in 1..=5 {
        model._set(&format!("A{row}"), &row.to_string());
    }
    for row in 1..=1200 {
        model._set(&format!("B{row}"), "=SUM(A$1:A$5)");
    }
    for row in 1..=1300 {
        model._set(&format!("C{row}"), "=1");
    }
    model.evaluate();
    model.insert_rows(0, 3, 1).unwrap();
    assert!(
        ran(&mut model, &[]).is_some(),
        "1,200 of 2,500 formulas run again incrementally"
    );
    assert_eq!(model._get_formula("B7"), "=SUM(A$1:A$6)");
    assert_eq!(model._get_text("B7"), "15");
}

#[test]
fn a_structural_edit_that_most_formulas_read_evaluates_everything() {
    let mut model = new_empty_model();
    for row in 1..=5 {
        model._set(&format!("A{row}"), &row.to_string());
    }
    for row in 1..=1200 {
        model._set(&format!("B{row}"), "=SUM(A$1:A$5)");
    }
    model.evaluate();
    model.insert_rows(0, 3, 1).unwrap();
    assert_eq!(ran(&mut model, &[]), None);
    assert_eq!(model._get_text("B7"), "15");
}

/// Adds the workbook-wide defined name `name` for `formula`, which may be
/// any formula, as an imported workbook can hold.
fn define(model: &mut Model, name: &str, formula: &str) {
    model
        .workbook
        .defined_names
        .push(crate::types::DefinedName {
            name: name.to_owned(),
            formula: formula.to_owned(),
            sheet_id: None,
        });
    model.refresh_names_and_tables();
}

/// A sheet step a test applies to a model.
type SheetStepFn = fn(&mut crate::UserModel) -> Result<(), String>;

/// Applies each of `steps` to `model`, then undoes them all and redoes them
/// all, and after every one compares an evaluation of changed cells with a
/// full evaluation of the stored workbook. Every step must be evaluated
/// without falling back to a full evaluation, except those named in `full`.
fn sheet_steps_evaluate_as_everything_does(
    model: &Model,
    steps: &[(&str, SheetStepFn)],
    full: &[&str],
) {
    use crate::UserModel;
    let mut user = UserModel::from_model(reloaded(model));
    user.pause_evaluation();
    user.evaluate();
    let check = |user: &mut UserModel, what: &str| {
        let partial = user.evaluate_changed(&[]);
        let mut cold = reloaded(user.get_model());
        cold.evaluate();
        assert_eq!(
            contents(user.get_model()),
            contents(&cold),
            "after {what}, evaluating changed cells ({partial:?}) differs from evaluating everything"
        );
        if !full.contains(&what) {
            assert!(partial.is_some(), "{what} evaluated everything");
        }
    };
    for (name, step) in steps {
        step(&mut user).unwrap();
        check(&mut user, name);
    }
    for (name, _) in steps.iter().rev() {
        user.undo().unwrap();
        check(&mut user, &format!("undoing {name}"));
    }
    for (name, _) in steps {
        user.redo().unwrap();
        check(&mut user, &format!("redoing {name}"));
    }
}

#[test]
fn a_name_or_lambda_that_asks_about_the_sheets_runs_again_after_every_sheet_change() {
    let mut model = new_empty_model();
    model.new_sheet();
    define(&mut model, "TabCount", "LAMBDA(x,SHEETS()+x)");
    define(&mut model, "Tabs", "TabCount(0)");
    define(&mut model, "Place", "SHEET(Sheet2!A1)");
    define(&mut model, "Spot", "INDIRECT(\"Data!A1\")");
    model._set("A1", "=TabCount(0)");
    model._set("A2", "=SHEETS()");
    model._set("A3", "=Tabs");
    model._set("A4", "=Place");
    model._set("A5", "=Spot");
    model._set("A6", "=Tabs*10+Place");
    model.evaluate();
    sheet_steps_evaluate_as_everything_does(
        &model,
        &[
            ("adding Data", |user| user.add_sheet("Data")),
            ("renaming Sheet2", |user| user.rename_sheet(1, "Other")),
            ("deleting Data", |user| user.delete_sheet(2)),
        ],
        &[],
    );
}

/// The inputs of every sheet and the formulas of every defined name.
type InputsAndNames = (Vec<String>, Vec<(String, Option<u32>, String)>);

fn inputs_and_names(model: &Model) -> InputsAndNames {
    (inputs_of(model), model.get_defined_name_list())
}

#[test]
fn undoing_a_rename_brings_back_each_formula_as_it_was() {
    use crate::UserModel;
    let mut model = new_empty_model();
    model.new_sheet();
    model._set("Sheet2!A1", "5");
    model._set("Sheet2!B1", "7");
    model._set("A1", "=Three!A1");
    model._set("A2", "=SUM(Three!A1:B1)+Sheet2!B1");
    model._set("A3", "=Later");
    model._set("A4", "=Sheet2!A1");
    define(&mut model, "Later", "Three!$B$1");
    model.evaluate();
    let before = inputs_and_names(&model);
    let mut user = UserModel::from_model(reloaded(&model));
    user.pause_evaluation();
    user.evaluate();
    user.rename_sheet(1, "Three").unwrap();
    let queue = user.flush_send_queue();
    user.evaluate_changed(&[]);
    assert_eq!(user.get_model()._get_text("A1"), "5");
    assert_eq!(user.get_model()._get_text("A3"), "7");
    let renamed = inputs_and_names(user.get_model());
    user.undo().unwrap();
    user.evaluate_changed(&[]);
    assert_eq!(inputs_and_names(user.get_model()), before);
    assert_eq!(user.get_model()._get_text("A1"), "#REF!");
    assert_eq!(user.get_model()._get_text("A3"), "#REF!");
    assert_eq!(user.get_model()._get_text("A2"), "#REF!");
    assert_eq!(user.get_model()._get_text("A4"), "5");
    user.redo().unwrap();
    user.evaluate_changed(&[]);
    assert_eq!(inputs_and_names(user.get_model()), renamed);
    assert_eq!(user.get_model()._get_text("A1"), "5");

    let mut other = UserModel::from_model(reloaded(&model));
    other.apply_external_diffs(&queue).unwrap();
    assert_eq!(inputs_and_names(other.get_model()), renamed);
    other
        .apply_external_diffs(&UserModel::invert_diffs(&queue).unwrap())
        .unwrap();
    assert_eq!(inputs_and_names(other.get_model()), before);
    assert_eq!(other.get_model()._get_text("A1"), "#REF!");
}

/// Moving sheets runs again only what asks where sheets are. Undoing the
/// move of Sheet1 to the end puts it back before Data, and its A4, which
/// asks about sheets and so runs again, before `Data!A2`: the full
/// evaluation ran `Data!A2` ahead of A4 because A4's turn read its area
/// first, so A4 is one of a pair whose order came from the cells they
/// occupy, and an evaluation of changed cells hands over to a full one
/// (`Model::out_of_sheet_order`).
#[test]
fn moving_a_sheet_runs_again_only_what_asks_where_sheets_are() {
    let mut model = new_empty_model();
    model.new_sheet();
    model.add_sheet("Data").unwrap();
    define(&mut model, "Place", "SHEET(Data!A1)");
    define(&mut model, "Count", "LAMBDA(x,SHEETS()*x)");
    model._set("Data!A1", "4");
    model._set("Data!A2", "=SEQUENCE(3)");
    model._set("A1", "=Data!A1*2");
    model._set("A2", "=SUM(Data!A2#)");
    model._set("A3", "=SHEET()");
    model._set("A4", "=Place");
    model._set("A5", "=Count(10)");
    model._set("A6", "=INDIRECT(\"Sheet2!B1\")+SHEET(Sheet2!B1)");
    model._set("Sheet2!B1", "=Sheet1!A1+SHEET()");
    model._set("Sheet2!B2", "=SORT(Data!A2:A4,1,-1)");
    model.evaluate();
    sheet_steps_evaluate_as_everything_does(
        &model,
        &[
            ("moving Sheet1 last", |user| user.move_sheet(0, 2)),
            ("moving Data first", |user| user.move_sheet(1, 0)),
            ("moving Sheet2 to the middle", |user| user.move_sheet(2, 1)),
        ],
        &["undoing moving Sheet1 last"],
    );
}

#[test]
fn sorting_rows_by_moving_them_gives_what_writing_them_again_gives() {
    use crate::expressions::types::Area;
    use crate::UserModel;
    let mut start = new_empty_model();
    start.new_sheet();
    let rows = [
        ["30", "Rent", "=A2*2"],
        ["10", "Fuel", "=A3+$E$1"],
        ["", "Gap", "=B4&A5"],
        ["20", "=UPPER(\"tax\")", "=SUM(A$2:A5)"],
        ["5", "Food", "=A6-A7"],
    ];
    for (offset, row) in rows.iter().enumerate() {
        for (column, input) in row.iter().enumerate() {
            start
                .set_user_input(0, 2 + offset as i32, 1 + column as i32, input.to_string())
                .unwrap();
        }
    }
    start._set("E1", "100");
    start._set("A7", "1");
    start._set("E2", "=SUM(C2:C6)");
    start._set("E3", "=INDEX(B2:B6,1)");
    start._set("E4", "=XLOOKUP(10,A2:A6,C2:C6)");
    start._set("E5", "=SEQUENCE(1,2)");
    start._set("Sheet2!A1", "=Sheet1!C3*1");
    start.evaluate();
    let mut moved = UserModel::from_model(reloaded(&start));
    let mut written = UserModel::from_model(reloaded(&start));
    for model in [&mut moved, &mut written] {
        model.pause_evaluation();
        model.evaluate();
    }
    moved
        .update_range_style(
            &Area {
                sheet: 0,
                row: 2,
                column: 1,
                width: 3,
                height: 1,
            },
            "font.b",
            "true",
        )
        .unwrap();
    let before = inputs_of(moved.get_model());
    let order = [6, 3, 5, 2, 4];
    let mut writes = Vec::new();
    for (offset, from) in order.iter().enumerate() {
        let to = 2 + offset as i32;
        for column in 1..=3 {
            let input = written
                .get_model()
                .get_cell_input(0, *from, column)
                .unwrap();
            let input = if input.starts_with('=') && *from != to {
                written
                    .extend_copied_value(
                        &input,
                        &CellReferenceIndex {
                            sheet: 0,
                            row: *from,
                            column,
                        },
                        &CellReferenceIndex {
                            sheet: 0,
                            row: to,
                            column,
                        },
                    )
                    .unwrap()
            } else {
                input
            };
            writes.push((to, column, input));
        }
    }
    for (row, column, input) in &writes {
        written.set_user_input(0, *row, *column, input).unwrap();
    }
    written.evaluate();
    moved.sort_rows(0, 2, 1, 3, &order).unwrap();
    let ran = moved.evaluate_changed(&[]);
    assert!(ran.is_some(), "a sort of rows evaluated everything");
    let mut cold = reloaded(moved.get_model());
    cold.evaluate();
    assert_eq!(contents(moved.get_model()), contents(written.get_model()));
    assert_eq!(contents(moved.get_model()), contents(&cold));
    assert!(moved.get_cell_style(0, 5, 2).unwrap().font.b);
    assert!(!moved.get_cell_style(0, 2, 2).unwrap().font.b);
    let sorted = inputs_of(moved.get_model());
    moved.undo().unwrap();
    moved.evaluate_changed(&[]);
    assert_eq!(inputs_of(moved.get_model()), before);
    assert!(moved.get_cell_style(0, 2, 2).unwrap().font.b);
    let mut cold = reloaded(moved.get_model());
    cold.evaluate();
    assert_eq!(contents(moved.get_model()), contents(&cold));
    moved.redo().unwrap();
    moved.evaluate_changed(&[]);
    assert_eq!(inputs_of(moved.get_model()), sorted);

    let queue = moved.flush_send_queue();
    let mut other = UserModel::from_model(reloaded(moved.get_model()));
    other
        .apply_external_diffs(&UserModel::invert_diffs(&queue).unwrap())
        .unwrap();
    assert_eq!(inputs_of(other.get_model()), before);

    assert!(moved.sort_rows(0, 2, 1, 3, &[2, 2, 3, 4, 5]).is_err());
    assert_eq!(
        moved.sort_rows(0, 4, 5, 5, &[5, 4]),
        Err(crate::user_model::PART_OF_AN_ARRAY.to_string())
    );
    assert_eq!(inputs_of(moved.get_model()), sorted);
}

fn spill_owner(model: &Model, sheet: u32, row: i32, column: i32) -> Option<(i32, i32)> {
    match model
        .workbook
        .worksheet(sheet)
        .ok()?
        .cell(row, column)?
        .as_ref()
    {
        crate::types::Cell::SpillCell { a, .. } => Some(*a),
        _ => None,
    }
}

#[test]
fn a_sort_moves_an_array_that_lies_in_its_row_whole_and_refuses_part_of_one() {
    use crate::UserModel;
    let mut start = new_empty_model();
    for (cell, input) in [
        ("A1", "3"),
        ("B1", "=SEQUENCE(1,2,A1*10)"),
        ("A2", "1"),
        ("B2", "5"),
        ("A3", "2"),
        ("B3", "=A3*2"),
        ("E1", "2"),
        ("F1", "=SEQUENCE(2)"),
        ("E2", "1"),
        ("H1", "=SUM(C1:C3)"),
    ] {
        start._set(cell, input);
    }
    start.evaluate();
    let mut user = UserModel::from_model(reloaded(&start));
    user.pause_evaluation();
    user.evaluate();
    let before = inputs_of(user.get_model());
    user.sort_rows(0, 1, 1, 3, &[2, 3, 1]).unwrap();
    user.evaluate_changed(&[]);
    let model = user.get_model();
    assert_eq!(
        model.get_cell_formula(0, 3, 2).unwrap().unwrap(),
        "=SEQUENCE(1,2,A3*10)"
    );
    assert_eq!(model.get_cell_formula(0, 2, 2).unwrap().unwrap(), "=A2*2");
    assert_eq!(spill_owner(model, 0, 3, 3), Some((3, 2)));
    assert_eq!(spill_owner(model, 0, 1, 3), None);
    assert_eq!(model._get_text("C3"), "31");
    assert_eq!(model._get_text("C1"), "");
    assert_eq!(model._get_text("H1"), "31");
    let mut cold = reloaded(model);
    cold.evaluate();
    assert_eq!(contents(model), contents(&cold));
    let sorted = inputs_of(model);
    user.undo().unwrap();
    user.evaluate_changed(&[]);
    assert_eq!(inputs_of(user.get_model()), before);
    assert_eq!(spill_owner(user.get_model(), 0, 1, 3), Some((1, 2)));
    user.redo().unwrap();
    user.evaluate_changed(&[]);
    assert_eq!(inputs_of(user.get_model()), sorted);
    assert_eq!(spill_owner(user.get_model(), 0, 3, 3), Some((3, 2)));

    for (first_row, first_column, last_column, order) in
        [(1, 5, 6, [2, 1]), (2, 1, 2, [3, 2]), (2, 6, 6, [3, 2])]
    {
        assert_eq!(
            user.sort_rows(0, first_row, first_column, last_column, &order),
            Err(crate::user_model::PART_OF_AN_ARRAY.to_string()),
            "rows from {first_row}, columns {first_column} to {last_column}"
        );
    }
    assert_eq!(inputs_of(user.get_model()), sorted);
    assert_eq!(spill_owner(user.get_model(), 0, 2, 6), Some((1, 6)));
}

#[test]
fn a_sort_moves_merged_cells_of_one_size_together_and_refuses_merged_cells_of_two() {
    use crate::types::MergedCell;
    use crate::UserModel;
    let mut start = new_empty_model();
    let merged = |row, column, width, height| MergedCell {
        row,
        column,
        width,
        height,
    };
    start.workbook.worksheets[0].merged_cells = vec![
        merged(1, 1, 2, 1),
        merged(2, 1, 2, 1),
        merged(3, 1, 2, 1),
        merged(1, 5, 1, 2),
        merged(1, 6, 1, 2),
        merged(3, 5, 1, 2),
        merged(3, 6, 1, 2),
        merged(10, 1, 2, 1),
    ];
    for (cell, input) in [
        ("A1", "Rent"),
        ("A2", "Fuel"),
        ("A3", "Food"),
        ("E1", "9"),
        ("F1", "nine"),
        ("E3", "4"),
        ("F3", "four"),
        ("A10", "Tax"),
        ("A11", "Fee"),
        ("C10", "5"),
    ] {
        start._set(cell, input);
    }
    start.evaluate();
    let mut user = UserModel::from_model(reloaded(&start));
    let layout = start.workbook.worksheets[0].merged_cells.clone();
    assert_eq!(user.sort_unit(0, 1, 3, 1, 2), Ok(1));
    user.sort_rows(0, 1, 1, 2, &[3, 2, 1]).unwrap();
    assert_eq!(user.get_model()._get_text("A1"), "Food");
    assert_eq!(user.get_model()._get_text("A3"), "Rent");
    assert_eq!(user.sort_unit(0, 1, 4, 5, 6), Ok(2));
    assert_eq!(
        user.sort_rows(0, 1, 5, 6, &[2, 1, 4, 3]),
        Err(crate::user_model::MERGED_CELLS_OF_ONE_SIZE.to_string())
    );
    user.sort_rows(0, 1, 5, 6, &[3, 4, 1, 2]).unwrap();
    assert_eq!(user.get_model()._get_text("E1"), "4");
    assert_eq!(user.get_model()._get_text("F1"), "four");
    assert_eq!(user.get_model()._get_text("E3"), "9");
    assert_eq!(user.get_model().workbook.worksheets[0].merged_cells, layout);
    for (first_row, last_row, first_column, last_column) in
        [(10, 11, 1, 3), (1, 3, 1, 3), (1, 3, 2, 3), (2, 4, 5, 6)]
    {
        assert_eq!(
            user.sort_unit(0, first_row, last_row, first_column, last_column),
            Err(crate::SortRefusal::MergedCellsOfDifferentSizes),
            "rows {first_row} to {last_row}, columns {first_column} to {last_column}"
        );
    }
    let sorted = inputs_of(user.get_model());
    user.undo().unwrap();
    user.undo().unwrap();
    assert_eq!(inputs_of(user.get_model()), inputs_of(&start));
    user.redo().unwrap();
    user.redo().unwrap();
    assert_eq!(inputs_of(user.get_model()), sorted);
}

#[test]
fn undoing_a_sheet_delete_runs_again_only_the_formulas_whose_reads_changed_meanwhile() {
    use crate::UserModel;
    let mut start = new_empty_model();
    start.add_sheet("Data").unwrap();
    for row in 1..=20 {
        start._set(&format!("Data!A{row}"), &row.to_string());
        start._set(&format!("Data!B{row}"), &format!("=A{row}*2"));
    }
    start._set("Data!C1", "=Sheet1!A1+1");
    start._set("Data!C2", "=SEQUENCE(3)");
    start._set("Data!D1", "=SUM(C2#)+Sheet1!B1");
    start._set("A1", "5");
    start._set("B1", "1");
    start._set("C1", "=Data!B3");
    start.evaluate();
    for edit in ["", "A1", "B1"] {
        let mut user = UserModel::from_model(reloaded(&start));
        user.pause_evaluation();
        user.evaluate();
        user.flush_send_queue();
        user.delete_sheet(1).unwrap();
        let deleted = user.flush_send_queue();
        user.evaluate_changed(&[]);
        assert_eq!(user.get_model()._get_text("C1"), "#REF!");
        let mut cells = Vec::new();
        if !edit.is_empty() {
            user.set_user_input(0, 1, if edit == "A1" { 1 } else { 2 }, "9")
                .unwrap();
            cells.push(user.get_model()._parse_reference(edit));
        }
        user.evaluate_changed(&cells);
        user.apply_external_diffs(&UserModel::invert_diffs(&deleted).unwrap())
            .unwrap();
        let ran = user.evaluate_changed(&[]).unwrap();
        let ran_on_data: Vec<(i32, i32)> = ran
            .iter()
            .filter(|cell| cell.sheet == 1)
            .map(|cell| (cell.row, cell.column))
            .collect();
        assert!(
            !ran_on_data.iter().any(|(_, column)| *column == 2),
            "after an edit of {edit:?} the formulas reading only their own sheet ran again: {ran_on_data:?}"
        );
        assert_eq!(ran_on_data.contains(&(1, 3)), edit == "A1", "{edit:?}");
        assert_eq!(ran_on_data.contains(&(1, 4)), edit == "B1", "{edit:?}");
        let mut cold = reloaded(user.get_model());
        cold.evaluate();
        assert_eq!(contents(user.get_model()), contents(&cold), "{edit:?}");
        assert_eq!(user.get_model()._get_text("C1"), "6");
    }
}

/// Histories of the value comparison in which a loop verdict let go of cells
/// another array took, so that evaluating the stored workbook again changed
/// it, or in which a reload gave other values than a full evaluation in
/// memory: 22794 gave a contested cell to another array after a reload, and
/// in 23708, 25132 and 31336 an array typed since the last full evaluation
/// ran later than a full evaluation runs it; in 32962 an array whose size
/// reads a later array's spill ran again with the order a full evaluation
/// learned from an earlier spill; in 54012 and 82620 a second full
/// evaluation of the stored workbook gave a loop's #CIRC! to another array,
/// from what the first one left on the sheet; in 101424 `=SUM(D:D)` stopped
/// at an error before the spill of the `SORT` it feeds, and whether the
/// loop was found depended on how far down the column the used area
/// reached.
const VALUE_HISTORIES: [u64; 20] = [
    2810, 3626, 4782, 6162, 9022, 9778, 12186, 12270, 15230, 19538, 19658, 19714, 22794, 23708,
    25132, 31336, 32962, 54012, 82620, 101424,
];

/// C1 is as tall as B3 says, up to 3 rows, and A3 as wide as A5 says, an
/// empty A5 counting for 3 columns. Spilled 3 wide, A3 makes C1 two rows
/// tall; unspilled, C1 is three rows tall and holds C3. Both are consistent;
/// a full evaluation runs C1 first, with B3 empty.
fn arrays_that_size_each_other(inputs: &[(&str, &str)]) -> Model<'static> {
    let mut model = new_empty_model();
    for (cell, input) in inputs {
        model._set(cell, input);
    }
    model._set("A3", "=SEQUENCE(1,MAX(1,MIN(3,A5)))");
    model._set("C1", "=SEQUENCE(MAX(1,MIN(3,B3)),MAX(1,MIN(3,B1)),2)");
    model.evaluate();
    model
}

#[test]
fn an_array_that_read_a_later_arrays_spill_runs_again_as_a_fresh_evaluation_runs_it() {
    let mut model = arrays_that_size_each_other(&[("E3", "0")]);
    assert_eq!(model._get_text("B3"), "2");
    assert_eq!(model._get_text("C2"), "5");
    model._set("B1", "0");
    ran(&mut model, &["B1"]);
    let mut fresh = reloaded(&model);
    fresh.evaluate();
    assert_eq!(contents(&model), contents(&fresh));
    assert_eq!(model._get_text("A3"), "#SPILL!");
    assert_eq!(model._get_text("C3"), "4");
}

#[test]
fn a_later_array_whose_spill_an_earlier_one_read_grows_as_a_fresh_evaluation_decides() {
    let mut model = arrays_that_size_each_other(&[("B1", "0"), ("A5", "2")]);
    assert_eq!(model._get_text("B3"), "2");
    assert_eq!(model._get_text("C2"), "3");
    model._set("A5", "");
    ran(&mut model, &["A5"]);
    let mut fresh = reloaded(&model);
    fresh.evaluate();
    assert_eq!(contents(&model), contents(&fresh));
    assert_eq!(model._get_text("A3"), "#SPILL!");
    assert_eq!(model._get_text("C3"), "4");
}

#[test]
fn value_histories_with_a_contest_or_a_loop_give_one_answer() {
    for seed in VALUE_HISTORIES {
        value_history(
            seed,
            Sharing::Usual,
            Names::Without,
            &mut ValueCounts::default(),
        );
    }
}

/// Histories of the structural comparison: loop verdicts that let go of
/// cells another array took (1974, 11550), and a whole-column XLOOKUP of an
/// empty cell whose answer depended on how far the sheet's used area reached
/// (14512, 17407). They come from the comparison before it moved sheets.
/// In 22672 an edit made `=INDEX(A1:B4,3)` read, through a formula that did
/// not run again, a formula that reads its spill.
const STRUCTURAL_HISTORIES: [u64; 5] = [1974, 11550, 14512, 17407, 22672];

#[test]
fn structural_histories_settle_and_follow_the_used_area() {
    for seed in STRUCTURAL_HISTORIES {
        structural_history(
            seed,
            false,
            Sharing::Usual,
            Names::Without,
            &mut StructuralCounts::default(),
        );
    }
}

#[test]
fn a_whole_column_lookup_of_an_empty_cell_finds_the_empty_cells_past_the_used_area() {
    let formulas = [
        "=XLOOKUP(C1,A:A,B:B,\"none\")",
        "=XLOOKUP(C1,A:A,B:B,\"none\",0,-1)",
        "=XMATCH(C1,A:A)",
        "=XMATCH(C1,A:A,0,-1)",
        "=XLOOKUP(5,A:A,B:B,\"none\",-1)",
        "=XLOOKUP(-5,A:A,B:B,\"none\",1)",
        "=XLOOKUP(5,A:A,B:B,\"none\",-1,-1)",
        "=XLOOKUP(20,A:A,B:B,\"none\")",
    ];
    let built = |far: bool| {
        let mut model = new_empty_model();
        for row in 1..=3 {
            model._set(&format!("A{row}"), &(row * 10).to_string());
            model._set(&format!("B{row}"), &format!("r{row}"));
        }
        for (offset, formula) in formulas.iter().enumerate() {
            let column = crate::expressions::utils::number_to_column(4 + offset as i32).unwrap();
            model._set(&format!("{column}1"), formula);
        }
        if far {
            model._set("Z200", "x");
        }
        model.evaluate();
        model
    };
    let results = |model: &Model| -> Vec<String> {
        (0..formulas.len())
            .map(|offset| model._get_text_at(0, 1, 4 + offset as i32))
            .collect()
    };
    let mut tight = built(false);
    let far = built(true);
    assert_eq!(results(&tight), results(&far));
    assert_eq!(results(&tight)[..4], ["0", "0", "4", "1048576"]);
    tight._set("Z9", "x");
    assert!(ran(&mut tight, &["Z9"]).is_some());
    assert_eq!(results(&tight), results(&far));
}

#[test]
fn undoing_a_sort_after_an_array_spilled_into_the_rows_puts_the_rows_back() {
    use crate::UserModel;
    let mut start = new_empty_model();
    for (row, value) in [(1, "3"), (2, ""), (3, "1")] {
        start._set(&format!("B{row}"), value);
    }
    start._set("A1", "=SEQUENCE(1,MAX(1,MIN(3,B3)))");
    start.evaluate();
    let mut user = UserModel::from_model(reloaded(&start));
    user.pause_evaluation();
    user.evaluate();
    let before = inputs_of(user.get_model());
    user.sort_rows(0, 1, 2, 2, &[2, 3, 1]).unwrap();
    user.evaluate_changed(&[]);
    assert_eq!(
        user.get_model()._get_text("C1"),
        "3",
        "the array spilled into the sorted rows"
    );
    user.undo().unwrap();
    user.evaluate_changed(&[]);
    assert_eq!(inputs_of(user.get_model()), before);
    let mut cold = reloaded(user.get_model());
    cold.evaluate();
    assert_eq!(contents(user.get_model()), contents(&cold));
    user.redo().unwrap();
    user.evaluate_changed(&[]);
    let mut cold = reloaded(user.get_model());
    cold.evaluate();
    assert_eq!(contents(user.get_model()), contents(&cold));
}

#[test]
fn moving_a_sheet_after_deleting_one_before_the_selected_sheet_is_one_undo_step() {
    use crate::UserModel;
    let mut model = new_empty_model();
    model.new_sheet();
    model.new_sheet();
    model._set("Sheet2!A1", "2");
    model._set("Sheet3!A1", "3");
    model.evaluate();
    let mut user = UserModel::from_model(reloaded(&model));
    user.set_selected_sheet(2).unwrap();
    user.delete_sheet(0).unwrap();
    assert_eq!(user.get_selected_sheet(), 1);
    let order = |user: &UserModel| -> Vec<String> {
        user.get_model()
            .workbook
            .worksheets
            .iter()
            .map(|worksheet| worksheet.name.clone())
            .collect()
    };
    user.move_sheet(1, 0).unwrap();
    assert_eq!(order(&user), ["Sheet3", "Sheet2"]);
    assert_eq!(user.get_selected_sheet(), 0);
    user.undo().unwrap();
    assert_eq!(order(&user), ["Sheet2", "Sheet3"]);
    user.undo().unwrap();
    assert_eq!(order(&user), ["Sheet1", "Sheet2", "Sheet3"]);
}

#[test]
fn a_defined_name_for_a_scalar_formula_has_its_value_through_every_sheet_step_and_undo() {
    use crate::UserModel;
    let mut model = new_empty_model();
    model.add_sheet("Loans").unwrap();
    model._set("Loans!B2", "7");
    define(&mut model, "LoanTab", "SHEET(\"Loans\")");
    define(&mut model, "LoanCell", "INDIRECT(\"Loans!B2\")");
    define(&mut model, "LoanTabAgain", "LoanTab");
    define(&mut model, "Rate", "0.05");
    model._set("A1", "=LoanTab");
    model._set("A2", "=LoanCell");
    model._set("A3", "=LoanTabAgain");
    model._set("A4", "=Rate*100");
    model._set("A5", "=LoanCell+LoanTabAgain");
    model._set("A6", "=SHEET(LoanCell)");
    model.evaluate();
    let mut user = UserModel::from_model(reloaded(&model));
    user.pause_evaluation();
    user.evaluate();
    let shown = |model: &Model| -> Vec<String> {
        let sheet = model.get_sheet_index_by_name("Sheet1").unwrap();
        (1..=6)
            .map(|row| model._get_text_at(sheet, row, 1))
            .collect()
    };
    let check = |user: &mut UserModel, what: &str, expected: [&str; 6]| {
        let partial = user.evaluate_changed(&[]);
        let mut cold = reloaded(user.get_model());
        cold.evaluate();
        let from_storage = shown(&cold);
        assert_eq!(
            shown(user.get_model()),
            expected,
            "after {what} ({partial:?})"
        );
        assert_eq!(from_storage, expected, "after {what}, reloaded");
    };
    let start = ["2", "7", "2", "5", "9", "2"];
    check(&mut user, "opening", start);
    user.add_sheet("Notes").unwrap();
    check(&mut user, "adding Notes", start);
    user.move_sheet(2, 0).unwrap();
    check(
        &mut user,
        "moving Notes first",
        ["3", "7", "3", "5", "10", "3"],
    );
    user.undo().unwrap();
    check(&mut user, "undoing the move", start);
    user.undo().unwrap();
    check(&mut user, "undoing the add", start);
    user.move_sheet(1, 0).unwrap();
    check(
        &mut user,
        "moving Loans first",
        ["1", "7", "1", "5", "8", "1"],
    );
    user.undo().unwrap();
    check(&mut user, "undoing that move", start);
    let gone = ["#N/A", "#REF!", "#N/A", "5", "#REF!", "#REF!"];
    user.rename_sheet(1, "Book").unwrap();
    check(&mut user, "renaming Loans", gone);
    user.undo().unwrap();
    check(&mut user, "undoing the rename", start);
    user.redo().unwrap();
    check(&mut user, "redoing the rename", gone);
    user.undo().unwrap();
    user.delete_sheet(1).unwrap();
    check(&mut user, "deleting Loans", gone);
    user.undo().unwrap();
    check(&mut user, "undoing the delete", start);
}

#[test]
fn a_name_whose_formula_uses_itself_is_a_loop() {
    let mut model = new_empty_model();
    define(&mut model, "Ping", "Pong+1");
    define(&mut model, "Pong", "Ping+1");
    model._set("A1", "=Ping");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "#CIRC!");
}

#[test]
fn an_omitted_lookup_value_looks_for_an_empty_cell() {
    let mut model = new_empty_model();
    model._set("F3", "30");
    model._set("F4", "40");
    model._set("F10", "100");
    for (row, value) in [(1, "first"), (2, "second"), (9, "ninth"), (10, "tenth")] {
        model._set(&format!("G{row}"), value);
    }
    model._set("A1", "=XLOOKUP(,F:F,G:G,\"fallback\")");
    model._set("A2", "=XLOOKUP(,F:F,G:G,\"fallback\",0,-1)");
    model._set("A3", "=XLOOKUP(,F1:F10,G1:G10,\"fallback\",0,-1)");
    model._set("A4", "=XMATCH(,F:F)");
    model._set("A5", "=XMATCH(,F:F,0,-1)");
    model._set("A6", "=XLOOKUP(,F3:F4,G3:G4,\"fallback\")");
    model._set("A7", "=XLOOKUP(,F1:F10,G1:G10)");
    model.evaluate();
    let found: Vec<String> = (1..=7).map(|row| model._get_text_at(0, row, 1)).collect();
    assert_eq!(
        found,
        ["first", "0", "ninth", "1", "1048576", "fallback", "first"]
    );
}

/// A workbook of rows that each filter the same columns of `Data` by their
/// own key, the shape of a ledger's per-row summaries.
fn rows_filtering_shared_columns() -> Model<'static> {
    let mut model = new_empty_model();
    model.add_sheet("Data").unwrap();
    for row in 2..=80 {
        model._set(&format!("Data!A{row}"), &format!("k{}", row % 7));
        model._set(&format!("Data!B{row}"), &format!("item {row}"));
        model._set(&format!("Data!C{row}"), &(row * 3).to_string());
    }
    model._set("Data!B90", "=SEQUENCE(1,1,5)");
    for row in 1..=7 {
        model._set(&format!("A{row}"), &format!("k{}", row - 1));
        model._set(
            &format!("B{row}"),
            &"=LET(rows,Data!$A$2:$A$80=$A1,label,LAMBDA(x,y,x&\":\"&TRIM(LEFT(y,20))),wide,LEFT(Data!$B$2:$B$80,6)=\"item 1\",TRANSPOSE(VSTACK(FILTER(label(Data!$B$2:$B$80,Data!$C$2:$C$80),rows,\"none\"),FILTER(IF(wide,\"w\",\"n\"),rows,\"none\"))))".replace("$A1", &format!("$A{row}")),
        );
        model._set(
            &format!("AE{row}"),
            &format!("=SUM(FILTER(Data!C2:C80,Data!A2:A80=A{row},0))"),
        );
    }
    model.evaluate();
    model
}

#[test]
fn rows_that_filter_the_same_columns_share_the_work_and_each_keep_their_reads() {
    let model = rows_filtering_shared_columns();
    assert!(
        model.evaluation.shared.taken >= 12,
        "taken {}",
        model.evaluation.shared.taken
    );
    let row_of = |model: &Model, row: i32| -> String {
        (2..=23)
            .map(|column| model._get_text_at(0, row, column))
            .collect::<Vec<_>>()
            .join("|")
    };
    assert_eq!(
        row_of(&model, 1),
        "item 7:21|item 14:42|item 21:63|item 28:84|item 35:105|item 42:126|item 49:147|item 56:168|item 63:189|item 70:210|item 77:231|n|w|n|n|n|n|n|n|n|n|n"
    );
    assert_eq!(
        model._get_text("AE2"),
        (8..=80)
            .filter(|row| row % 7 == 1)
            .map(|row| row * 3)
            .sum::<i32>()
            .to_string()
    );
    let mut changed_only = reloaded(&model);
    changed_only.evaluate();
    for (cell, input) in [
        ("Data!C9", "1000"),
        ("Data!B16", "  short  "),
        ("Data!A23", "k1"),
        ("Data!B30", "=Data!B90#*2"),
    ] {
        changed_only._set(cell, input);
        let ran = ran(&mut changed_only, &[cell]);
        let mut cold = reloaded(&changed_only);
        cold.evaluate();
        assert_eq!(
            contents(&changed_only),
            contents(&cold),
            "after {cell} ({ran:?})"
        );
    }
    let second = row_of(&changed_only, 2);
    assert!(second.starts_with("item 8:24|"), "{second}");
    let third = row_of(&changed_only, 3);
    assert!(
        third.starts_with("item 2:6|item 9:1000|  short  :48|"),
        "{third}"
    );
}

#[test]
fn an_array_spilling_into_columns_read_through_shared_work_restarts_every_reader() {
    let mut model = new_empty_model();
    for row in 1..=3 {
        model._set(
            &format!("A{row}"),
            "=LET(cells,LEFT($E$1:$E$80,3)&\"\",SUM(--(FILTER(cells,cells<>\"\",\"\")<>\"\")))",
        );
    }
    model._set("D1", "=SEQUENCE(70)");
    model._set("E1", "=D1:D70*1");
    model.evaluate();
    let mut cold = reloaded(&model);
    cold.evaluate();
    assert_eq!(contents(&model), contents(&cold));
    for row in 1..=3 {
        assert_eq!(model._get_text(&format!("A{row}")), "70");
    }
}

#[test]
fn an_expression_that_names_cells_relative_to_its_formula_is_not_shared() {
    let mut model = new_empty_model();
    for row in 1..=100 {
        model._set(&format!("A{row}"), &row.to_string());
    }
    for row in 1..=5 {
        model._set(
            &format!("B{row}"),
            &format!("=SUM(FILTER(A{row}:A100*2,A{row}:A100>0))"),
        );
        model._set(
            &format!("C{row}"),
            "=SUM(FILTER(ROW($A$1:$A$100)*0+$A$1:$A$100,$A$1:$A$100>ROW()))",
        );
    }
    model.evaluate();
    assert_eq!(model.evaluation.shared.taken, 0);
    assert_eq!(model._get_text("B1"), "10100");
    assert_eq!(model._get_text("B5"), "10080");
    assert_eq!(model._get_text("C1"), "5049");
    assert_eq!(model._get_text("C5"), "5035");
}

/// Histories of the structural comparison with sheet moves: a sort moved a
/// formula whose relative reference had fallen off the sheet, reading
/// `#REF!`, to a row where it reaches a cell again, and the undo of such a
/// sort (12011, 12191, 13845, 16907, 17027, 17057); and an undo brought back
/// an array that read a formula another array's turn ran (29068).
const HISTORIES_WITH_MOVES: [u64; 7] = [12011, 12191, 13845, 16907, 17027, 17057, 29068];

#[test]
fn structural_histories_with_moves_give_one_answer() {
    for seed in HISTORIES_WITH_MOVES {
        structural_history(
            seed,
            true,
            Sharing::Usual,
            Names::Without,
            &mut StructuralCounts::default(),
        );
    }
}

/// `=LET(val,,...)` leaves `val` out, `val` bound to an empty cell does
/// not: ISOMITTED tells them apart, so their arrays are not one.
const OMITTED: &str =
    "=LET(val,,SUM(FILTER(IF(ISOMITTED(val),$K$1:$K$64*2,$K$1:$K$64*3),$L$1:$L$64=1)))";
const EMPTY_CELL: &str = "=LET(val,IF(FALSE,0,$M$64),SUM(FILTER(IF(ISOMITTED(val),$K$1:$K$64*2,$K$1:$K$64*3),$L$1:$L$64=1)))";

#[test]
fn an_omitted_argument_and_an_empty_cell_are_not_shared_as_one() {
    for (first, second) in [(OMITTED, EMPTY_CELL), (EMPTY_CELL, OMITTED)] {
        let mut model = new_empty_model();
        model._set("K1", "5");
        model._set("L1", "1");
        model._set("N8", first);
        model._set("N9", second);
        model.evaluate();
        let expected = |formula: &str| if formula == OMITTED { "10" } else { "15" };
        assert_eq!(model._get_text("N8"), expected(first), "{first} first");
        assert_eq!(model._get_text("N9"), expected(second), "{first} first");
        let mut unshared = reloaded_unshared(&model);
        unshared.evaluate();
        assert_eq!(contents(&unshared), contents(&model), "{first} first");
    }
    let mut control = new_empty_model();
    control._set("K1", "5");
    control._set("L1", "1");
    control._set("N8", OMITTED);
    control._set("N9", &EMPTY_CELL.replace('$', ""));
    control.evaluate();
    assert_eq!(control._get_text("N8"), "10");
    assert_eq!(control._get_text("N9"), "15");
}

#[test]
fn a_lambda_whose_parameter_may_be_left_out_is_not_shared_with_one_whose_must_not() {
    let optional = "=SUM(FILTER(LAMBDA(a,[b],a*1)($A$1:$A$70),$A$1:$A$70>0,0))";
    let required = "=SUM(FILTER(LAMBDA(a,b,a*1)($A$1:$A$70),$A$1:$A$70>0,0))";
    for (first, second) in [(optional, required), (required, optional)] {
        let mut model = new_empty_model();
        for row in 1..=70 {
            model._set(&format!("A{row}"), &row.to_string());
        }
        model._set("C1", first);
        model._set("C2", second);
        model.evaluate();
        let mut unshared = reloaded_unshared(&model);
        unshared.evaluate();
        assert_eq!(contents(&model), contents(&unshared), "{first} first");
        let (kept, refused) = if first == optional {
            ("C1", "C2")
        } else {
            ("C2", "C1")
        };
        assert_eq!(model._get_text(kept), "2485", "{first} first");
        assert!(model._get_text(refused).starts_with('#'), "{first} first");
    }
}

#[test]
fn a_formula_that_takes_a_shared_array_keeps_the_record_it_would_have_made() {
    let mut model = new_empty_model();
    for row in 1..=100 {
        model._set(&format!("A{row}"), &row.to_string());
        model._set(&format!("B{row}"), &(row % 7).to_string());
        model._set(&format!("C{row}"), &(row % 3).to_string());
    }
    for row in 1..=3 {
        model._set(&format!("D{row}"), &(row - 1).to_string());
        model._set(
            &format!("E{row}"),
            &format!("=SUM(FILTER($A$1:$A$100*$B$1:$B$100,$C$1:$C$100=D{row},0))"),
        );
    }
    model.evaluate();
    assert!(model.evaluation.shared.taken >= 2);
    let mut unshared = reloaded_unshared(&model);
    unshared.evaluate();
    assert_eq!(contents(&unshared), contents(&model));
    for row in 1..=3 {
        let formula = (0, row, 5);
        assert_eq!(
            model.evaluation.dependencies.single_cells_read(formula),
            unshared.evaluation.dependencies.single_cells_read(formula),
            "E{row}"
        );
    }
}

#[test]
fn a_store_that_would_pass_its_size_keeps_no_more_and_changes_no_result() {
    let mut model = rows_filtering_shared_columns();
    let shared = contents(&model);
    let taken = model.evaluation.shared.taken;
    assert!(taken > 0);
    model.evaluation.shared.most_bytes = 1024;
    model.evaluate();
    assert_eq!(model.evaluation.shared.taken, 0);
    assert_eq!(contents(&model), shared);
    let mut unshared = reloaded_unshared(&model);
    unshared.evaluate();
    assert_eq!(contents(&unshared), shared);
}

/// Value and structural histories, each evaluated with and without work
/// shared between formulas, which must agree (`Sharing::Compared`).
#[test]
fn sharing_work_between_formulas_never_changes_a_result() {
    let (range, seeds) = seed_range();
    let mut values = ValueCounts::default();
    let mut structural = StructuralCounts::default();
    for seed in range {
        value_history(seed, Sharing::Compared, Names::Loops, &mut values);
        structural_history(seed, true, Sharing::Compared, Names::Loops, &mut structural);
    }
    assert!(
        values.shared > seeds as usize && structural.shared > seeds as usize / 2,
        "only {} and {} arrays were shared",
        values.shared,
        structural.shared
    );
}

/// What a workbook of the histories is made of: the input of every cell
/// that holds one, spill cells left out, and the defined names.
type Inputs = (Vec<(u32, i32, i32, String)>, Vec<(String, String)>);

fn inputs_and_names_of(model: &Model) -> Inputs {
    use crate::types::Cell;
    let mut cells = Vec::new();
    for (sheet, worksheet) in model.workbook.worksheets.iter().enumerate() {
        for (row, column, cell) in worksheet.sheet_data.cells() {
            if matches!(*cell, Cell::SpillCell { .. } | Cell::EmptyCell { .. }) {
                continue;
            }
            let input = model
                .get_cell_input(sheet as u32, row, column)
                .unwrap_or_default();
            cells.push((sheet as u32, row, column, input));
        }
    }
    let names = model
        .workbook
        .defined_names
        .iter()
        .map(|name| (name.name.clone(), name.formula.clone()))
        .collect();
    (cells, names)
}

/// A new workbook of two sheets, or as many as `inputs` has cells on,
/// holding `inputs`, names first.
fn model_from((cells, names): &Inputs) -> Model<'static> {
    let mut model = new_empty_model();
    model.new_sheet();
    let sheets = cells.iter().map(|(sheet, ..)| *sheet as usize + 1).max();
    while model.workbook.worksheets.len() < sheets.unwrap_or(0) {
        model.new_sheet();
    }
    for (name, formula) in names {
        define(&mut model, name, formula);
    }
    for (sheet, row, column, input) in cells {
        model
            .set_user_input(*sheet, *row, *column, input.clone())
            .unwrap();
    }
    model
}

/// Defined names the inputs of `function_of_the_inputs` use: a range, a
/// LAMBDA and a formula.
const NAMES: [(&str, &str); 3] = [
    ("Pick", "Sheet1!$A$1:$B$3"),
    ("Twice", "LAMBDA(x,x*2)"),
    ("Tally", "COUNT(Sheet2!$A$1:$E$6)"),
];

fn named_input(random: &mut Random, mode: Mode) -> String {
    let r = reference(random);
    match random.below(10) {
        0 => "=SUM(Pick)".to_owned(),
        1 => format!("=Twice({r})"),
        2 => "=Tally+1".to_owned(),
        3 => "=INDEX(Pick,2,1)".to_owned(),
        4 => shareable(random),
        _ => input(random, mode),
    }
}

/// Checks that a full evaluation of `model` reads only its inputs: a second
/// full evaluation, a workbook made from the inputs it reads back, and the
/// workbook saved and read back all give what the first gives, and
/// evaluating changes no input.
fn function_of_the_inputs(model: &mut Model, context: &str) {
    model.evaluate();
    let first = everything(model);
    let inputs = inputs_and_names_of(model);
    let differences = |found: &[String]| -> Vec<String> {
        first
            .iter()
            .zip(found)
            .filter(|(a, b)| a != b)
            .map(|(a, b)| format!("{a:?} then {b:?}"))
            .take(8)
            .collect()
    };
    model.evaluate();
    let again = everything(model);
    assert!(
        again == first,
        "{context}: a second full evaluation gives {:?}",
        differences(&again)
    );
    let mut rebuilt = model_from(&inputs);
    rebuilt.evaluation.shared.fewest_cells = model.evaluation.shared.fewest_cells;
    rebuilt.evaluate();
    let from_inputs = everything(&rebuilt);
    assert!(
        from_inputs == first,
        "{context}: evaluating the inputs of the evaluated workbook gives {:?}",
        differences(&from_inputs)
    );
    assert_eq!(
        inputs_and_names_of(&rebuilt),
        inputs,
        "{context}: evaluating changed the inputs"
    );
    let mut stored = reloaded(model);
    stored.evaluate();
    let from_storage = everything(&stored);
    assert!(
        from_storage == first,
        "{context}: a saved and reloaded workbook gives {:?}",
        differences(&from_storage)
    );
}

/// The sheet `input_history` adds to the two of the histories: it holds a
/// text and spill cells a saved file left, and never a formula.
const SAVED_SHEET: u32 = 2;

/// Puts spill cells on `SAVED_SHEET` as a saved file can leave them, whose
/// array is gone: their anchor is an empty cell or the text in A1. Where is
/// drawn from `random`.
fn leave_saved_spill_cells(model: &mut Model, random: &mut Random) {
    use crate::types::{Cell, SpillValue};
    let worksheet = model.workbook.worksheet_mut(SAVED_SHEET).unwrap();
    for _ in 0..1 + random.below(4) {
        let row = 2 + random.below(ROWS as usize + 4) as i32;
        let column = 1 + random.below(COLUMNS as usize) as i32;
        let anchor = if random.below(2) == 0 {
            (1, 1)
        } else {
            (row - 1, column)
        };
        if anchor != (1, 1) && worksheet.cell(anchor.0, anchor.1).is_some() {
            continue;
        }
        let spilled = Cell::SpillCell {
            s: 0,
            a: anchor,
            v: SpillValue::Number(random.below(9) as f64),
        };
        worksheet.update_cell(row, column, spilled).unwrap();
    }
}

/// A workbook of the histories with defined names and formulas that use
/// them, and a sheet without formulas that holds spill cells a saved file
/// left (`leave_saved_spill_cells`), then edits evaluated by changed cells,
/// checked after each.
fn input_history(seed: u64) {
    let mut random = Random(seed.wrapping_mul(0xA24B_AED4_963E_E407) | 1);
    let mode = match seed % 4 {
        0 => Mode::Arrays,
        2 => Mode::Contested,
        _ => Mode::Plain,
    };
    let mut saved = Random(seed.wrapping_mul(0x8CB9_2BA7_2F3D_8DD7) | 1);
    let mut model = new_empty_model();
    model.new_sheet();
    model.new_sheet();
    model.evaluation.shared.fewest_cells = Some(1);
    model
        .set_user_input(SAVED_SHEET, 1, 1, "saved".to_owned())
        .unwrap();
    for (name, formula) in NAMES {
        define(&mut model, name, formula);
    }
    let cell = |random: &mut Random| {
        (
            random.below(SHEETS.len()) as u32,
            1 + random.below(ROWS as usize) as i32,
            1 + random.below(COLUMNS as usize) as i32,
        )
    };
    let first_cells = if mode == Mode::Contested { 4 } else { 20 };
    for _ in 0..first_cells {
        let (sheet, row, column) = cell(&mut random);
        let input = named_input(&mut random, mode);
        model.set_user_input(sheet, row, column, input).unwrap();
    }
    leave_saved_spill_cells(&mut model, &mut saved);
    model.evaluate();
    for step in 0..12 {
        let mut changed = Vec::new();
        for _ in 0..1 + random.below(2) {
            let (sheet, row, column) = cell(&mut random);
            let input = named_input(&mut random, mode);
            model.set_user_input(sheet, row, column, input).unwrap();
            changed.push(CellReferenceIndex { sheet, row, column });
        }
        model.evaluate_changed(&changed);
        leave_saved_spill_cells(&mut model, &mut saved);
        function_of_the_inputs(&mut model, &format!("seed {seed}, step {step}"));
    }
}

#[test]
fn a_full_evaluation_is_a_function_of_the_inputs() {
    let (range, _) = seed_range();
    for seed in range.chain(VALUE_HISTORIES) {
        input_history(seed);
    }
}

/// Every value, and which cells of a loop store `#CIRC!`, are the same at
/// every recursion limit, with no limit at all, and when the recursion
/// unwinds at every formula for want of stack.
#[test]
fn a_full_evaluation_gives_the_same_at_every_recursion_limit() {
    std::thread::Builder::new()
        .stack_size(UNBOUNDED_THREAD_STACK)
        .spawn(|| {
            let (range, _) = seed_range();
            for seed in range.chain(VALUE_HISTORIES) {
                let mut random = Random(seed.wrapping_mul(0x9FB2_1C65_1E98_DF25) | 1);
                let mode = match seed % 4 {
                    0 => Mode::Arrays,
                    2 => Mode::Contested,
                    _ => Mode::Plain,
                };
                let mut model = new_empty_model();
                model.new_sheet();
                model.evaluation.shared.fewest_cells = Some(1);
                define_loop_names(&mut model, Names::Loops);
                for _ in 0..if mode == Mode::Contested { 6 } else { 24 } {
                    let sheet = random.below(SHEETS.len()) as u32;
                    let row = 1 + random.below(ROWS as usize) as i32;
                    let column = 1 + random.below(COLUMNS as usize) as i32;
                    let input = drawn(&mut random, mode, Sharing::Compared, Names::Loops, input);
                    model.set_user_input(sheet, row, column, input).unwrap();
                }
                let evaluated = |depth: usize, stack: usize| {
                    let mut limited = reloaded(&model);
                    limited.evaluation.shared.fewest_cells = Some(1);
                    limited.set_max_evaluation_depth(depth);
                    limited.set_max_evaluation_stack(stack);
                    limited.evaluate();
                    everything(&limited)
                };
                let unlimited = evaluated(usize::MAX, usize::MAX);
                for (depth, stack) in (1..=8)
                    .map(|depth| (depth, usize::MAX))
                    .chain([(64, 256 * 1024), (64, 0)])
                {
                    let found = evaluated(depth, stack);
                    let differences: Vec<String> = unlimited
                        .iter()
                        .zip(&found)
                        .filter(|(a, b)| a != b)
                        .map(|(a, b)| format!("{a:?} then {b:?}"))
                        .take(8)
                        .collect();
                    assert!(
                        differences.is_empty(),
                        "seed {seed}: at a limit of {depth} formulas and {stack} bytes: {differences:?}\ninputs {:?}",
                        inputs_and_names_of(&model).0
                    );
                }
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

const KAPPA_ONE: &str =
    "=LET(kappa,1,SUM(FILTER(LET(kappa,kappa+1,$A$12:$A$13*kappa),$B$12:$B$13=1)))";
const KAPPA_THREE: &str =
    "=LET(kappa,3,SUM(FILTER(LET(kappa,kappa+1,$A$12:$A$13*kappa),$B$12:$B$13=1)))";

#[test]
fn a_nested_let_value_reads_the_binding_outside_it_whatever_the_names() {
    for (first, second) in [(KAPPA_ONE, KAPPA_THREE), (KAPPA_THREE, KAPPA_ONE)] {
        let mut model = new_empty_model();
        model.evaluation.shared.fewest_cells = Some(1);
        model._set("A12", "5");
        model._set("A13", "7");
        model._set("B12", "1");
        model._set("B13", "1");
        model._set("C12", first);
        model._set("C13", second);
        model.evaluate();
        let expected = |formula: &str| if formula == KAPPA_ONE { "24" } else { "48" };
        assert_eq!(model._get_text("C12"), expected(first), "{first} first");
        assert_eq!(model._get_text("C13"), expected(second), "{first} first");
        let mut unshared = reloaded_unshared(&model);
        unshared.evaluate();
        assert_eq!(contents(&unshared), contents(&model), "{first} first");
    }
}

#[test]
fn replacing_either_array_of_a_pair_ordered_by_their_spills_evaluates_as_a_fresh_evaluation() {
    for (cell, formula) in [
        ("C1", "=SEQUENCE(MAX(1,MIN(3,B3)),1,2)"),
        ("C1", "=SEQUENCE(MAX(1,MIN(3,B3)),MAX(1,MIN(2,B1)),2)"),
        ("A3", "=SEQUENCE(1,MAX(1,MIN(2,A5)))"),
        ("A3", "=SEQUENCE(1,MAX(1,MIN(3,A5)),1,1)"),
    ] {
        let mut model = arrays_that_size_each_other(&[("E3", "0")]);
        assert_eq!(model._get_text("B3"), "2");
        model._set(cell, formula);
        ran(&mut model, &[cell]);
        let mut fresh = reloaded(&model);
        fresh.evaluate();
        assert_eq!(contents(&model), contents(&fresh), "{cell} {formula}");
    }
    let mut model = arrays_that_size_each_other(&[("E3", "0")]);
    model._set("C1", "=SEQUENCE(MAX(1,MIN(3,B3)),1,2)");
    ran(&mut model, &["C1"]);
    assert_eq!(model._get_text("A3"), "#SPILL!");
    assert_eq!(model._get_text("C3"), "4");
}

#[test]
fn replacing_an_array_that_reads_a_pair_cell_through_a_name_evaluates_as_a_fresh_evaluation() {
    let mut model = new_empty_model();
    model.new_sheet();
    define(&mut model, "Peek", "Sheet2!$B$3");
    model._set("Sheet2!E3", "0");
    model._set("Sheet2!A3", "=SEQUENCE(1,MAX(1,MIN(3,A5)))");
    model._set(
        "Sheet2!C1",
        "=SEQUENCE(MAX(1,MIN(3,Peek)),MAX(1,MIN(3,B1)),2)",
    );
    model.evaluate();
    assert_eq!(model._get_text("Sheet2!B3"), "2");
    assert_eq!(model._get_text("Sheet2!C2"), "5");
    model._set("Sheet2!C1", "=SEQUENCE(MAX(1,MIN(3,Peek)),1,2)");
    ran(&mut model, &["Sheet2!C1"]);
    let mut fresh = reloaded(&model);
    fresh.evaluate();
    assert_eq!(contents(&model), contents(&fresh));
    assert_eq!(model._get_text("Sheet2!A3"), "#SPILL!");
    assert_eq!(model._get_text("Sheet2!C3"), "4");
}

#[test]
fn the_shared_store_charges_at_least_what_it_keeps() {
    let mut model = new_empty_model();
    for row in 1..=2000 {
        model._set(&format!("A{row}"), &row.to_string());
        model._set(&format!("B{row}"), &(row % 9).to_string());
    }
    for row in 1..=4 {
        model._set(&format!("D{row}"), &row.to_string());
        model._set(
            &format!("E{row}"),
            &format!("=LET(v,$A$1:$A$2000*2,SUM(FILTER(v+$B$1:$B$2000,$B$1:$B$2000=D{row},0)))"),
        );
    }
    model.evaluate();
    assert!(model.evaluation.shared.taken >= 3);
    let (charged, retained) = model.evaluation.shared.last_pass;
    assert!(retained > 0);
    assert!(
        retained <= charged,
        "the store kept {retained} bytes and was charged {charged}"
    );
}

/// A workbook of two sheets with `names` defined and `cells` typed in.
fn named_workbook(names: &[(&str, &str)], cells: &[(&str, &str)]) -> Model<'static> {
    let mut model = new_empty_model();
    model.new_sheet();
    for (name, formula) in names {
        define(&mut model, name, formula);
    }
    for (cell, input) in cells {
        model._set(cell, input);
    }
    model
}

/// What the cells `expected` names show when the workbook `model` is opened
/// from storage and evaluated at a recursion limit of `depth` formulas, and
/// after a second full evaluation, both in a thread with room for no limit
/// at all.
fn shown_at_depth(model: &Model, depth: usize, cells: &[&str]) -> [Vec<String>; 2] {
    let json = serde_json::to_string(&model.workbook).unwrap();
    let cells: Vec<String> = cells.iter().map(|cell| cell.to_string()).collect();
    std::thread::Builder::new()
        .stack_size(UNBOUNDED_THREAD_STACK)
        .spawn(move || {
            let mut opened =
                Model::from_workbook(serde_json::from_str(&json).unwrap(), "en").unwrap();
            opened.set_max_evaluation_depth(depth);
            if depth == usize::MAX {
                opened.set_max_evaluation_stack(usize::MAX);
            }
            opened.evaluate();
            let fresh: Vec<String> = cells.iter().map(|cell| opened._get_text(cell)).collect();
            opened.evaluate();
            let again: Vec<String> = cells.iter().map(|cell| opened._get_text(cell)).collect();
            [fresh, again]
        })
        .unwrap()
        .join()
        .unwrap()
}

/// The recursion limits a pinned loop is evaluated at: one formula, the
/// usual limit, and none.
const PINNED_DEPTHS: [usize; 3] = [1, 64, usize::MAX];

/// Checks that `cells` of the workbook show `expected` at every limit of
/// `PINNED_DEPTHS`, opened from storage and after a second full evaluation.
fn shows_at_every_depth(model: &Model, cells: &[&str], expected: &[&str], context: &str) {
    for depth in PINNED_DEPTHS {
        let [fresh, again] = shown_at_depth(model, depth, cells);
        assert_eq!(fresh, expected, "{context}, opened at a limit of {depth}");
        assert_eq!(
            again, expected,
            "{context}, evaluated again at a limit of {depth}"
        );
    }
}

/// A workbook to evaluate: its defined names, its inputs, the cells to look
/// at and what they must show.
type PinnedLoop<'a> = (
    &'a [(&'a str, &'a str)],
    &'a [(&'a str, &'a str)],
    &'a [&'a str],
    &'a [&'a str],
);

#[test]
fn a_name_on_a_loop_gives_the_same_whichever_cell_reads_it_first() {
    let cases: [PinnedLoop; 5] = [
        (
            &[("LoopName", "Sheet1!$B$1+1")],
            &[
                ("A1", "=IFERROR(LoopName,11)"),
                ("B1", "=IFERROR(LoopName,22)"),
            ],
            &["A1", "B1"],
            &["11", "#CIRC!"],
        ),
        (
            &[("LoopName", "Sheet1!$A$1+1")],
            &[
                ("A1", "=IFERROR(LoopName,22)"),
                ("B1", "=IFERROR(LoopName,11)"),
            ],
            &["A1", "B1"],
            &["#CIRC!", "11"],
        ),
        (
            &[("ChainName", "Sheet1!$D$1+1")],
            &[
                ("D1", "=IFERROR(ChainName,22)"),
                ("E1", "=IFERROR(ChainName,11)"),
            ],
            &["D1", "E1"],
            &["#CIRC!", "11"],
        ),
        (
            &[("ChainName", "Sheet1!$E$1+1")],
            &[
                ("D1", "=IFERROR(ChainName,11)"),
                ("E1", "=IFERROR(ChainName,22)"),
            ],
            &["D1", "E1"],
            &["11", "#CIRC!"],
        ),
        (
            &[("ChainName", "ChainLink+1"), ("ChainLink", "Sheet1!$B$1*1")],
            &[
                ("A1", "=IFERROR(ChainName,11)"),
                ("B1", "=IFERROR(ChainName,22)"),
            ],
            &["A1", "B1"],
            &["11", "#CIRC!"],
        ),
    ];
    for (names, inputs, cells, expected) in cases {
        let model = named_workbook(names, inputs);
        shows_at_every_depth(&model, cells, expected, &format!("{names:?} {inputs:?}"));
    }
}

#[test]
fn a_name_reaches_a_loop_through_let_lambda_and_another_sheet_as_a_cell_would() {
    let names = [
        ("LetName", "LET(x,Sheet2!$A$1,x+1)"),
        ("LambdaName", "LAMBDA(v,v+Sheet2!$B$2)"),
        ("CallName", "LAMBDA(v,v*2)(Sheet1!$C$3)"),
        ("Across", "Sheet2!$C$2+LetName"),
    ];
    let inputs = [
        ("Sheet1!A1", "=IFERROR(LetName,11)"),
        ("Sheet2!A1", "=IFERROR(LetName,22)"),
        ("Sheet1!B2", "=IFERROR(LambdaName(1),33)"),
        ("Sheet2!B2", "=IFERROR(LambdaName(1),44)"),
        ("Sheet1!C2", "=IFERROR(CallName,55)"),
        ("Sheet1!C3", "=IFERROR(CallName,66)"),
        ("Sheet1!D4", "=IFERROR(Across,77)"),
        ("Sheet2!C2", "=IFERROR(Across,88)"),
    ];
    let cells = [
        "Sheet1!A1",
        "Sheet2!A1",
        "Sheet1!B2",
        "Sheet2!B2",
        "Sheet1!C2",
        "Sheet1!C3",
        "Sheet1!D4",
        "Sheet2!C2",
    ];
    let expected = [
        "11", "#CIRC!", "33", "#CIRC!", "55", "#CIRC!", "77", "#CIRC!",
    ];
    let swapped = |text: &str| {
        text.replace("Sheet1", "Sheet0")
            .replace("Sheet2", "Sheet1")
            .replace("Sheet0", "Sheet2")
    };
    for swap in [false, true] {
        let to = |text: &str| if swap { swapped(text) } else { text.to_owned() };
        let names: Vec<(String, String)> =
            names.iter().map(|(n, f)| (n.to_string(), to(f))).collect();
        let inputs: Vec<(String, String)> = inputs.iter().map(|(c, i)| (to(c), to(i))).collect();
        let cells: Vec<String> = cells.iter().map(|cell| to(cell)).collect();
        let names: Vec<(&str, &str)> = names
            .iter()
            .map(|(n, f)| (n.as_str(), f.as_str()))
            .collect();
        let inputs: Vec<(&str, &str)> = inputs
            .iter()
            .map(|(c, i)| (c.as_str(), i.as_str()))
            .collect();
        let cells: Vec<&str> = cells.iter().map(String::as_str).collect();
        let model = named_workbook(&names, &inputs);
        shows_at_every_depth(&model, &cells, &expected, &format!("sheets swapped {swap}"));
    }
}

#[test]
fn a_name_that_uses_itself_through_names_alone_gives_circ_to_the_formula_that_uses_it() {
    let names = [
        ("SelfName", "SelfName+1"),
        ("PingName", "PongName+1"),
        ("PongName", "PingName+1"),
        ("Beside", "Sheet1!B1+1"),
    ];
    let inputs = [
        ("A1", "=IFERROR(SelfName,5)"),
        ("A2", "=SelfName"),
        ("A3", "=IFERROR(PingName,6)"),
        ("A4", "=LET(p,PongName,IFERROR(p,7))"),
        ("C1", "=Beside"),
        ("D1", "=Beside"),
        ("E1", "40"),
    ];
    let model = named_workbook(&names, &inputs);
    shows_at_every_depth(
        &model,
        &["A1", "A2", "A3", "A4", "C1", "D1"],
        &["5", "#CIRC!", "6", "7", "42", "41"],
        "names alone",
    );
}

#[test]
fn a_saved_spill_cell_on_a_sheet_without_formulas_is_gone_after_a_full_evaluation() {
    use crate::types::{Cell, SpillValue};
    let mut model = new_empty_model();
    model
        .workbook
        .worksheet_mut(0)
        .unwrap()
        .update_cell(
            100,
            1,
            Cell::SpillCell {
                s: 0,
                a: (99, 1),
                v: SpillValue::Number(7.0),
            },
        )
        .unwrap();
    let mut opened = reloaded(&model);
    assert_eq!(opened._get_text("A100"), "7");
    opened.evaluate();
    assert_eq!(opened._get_text("A100"), "");
    assert!(matches!(
        opened
            .workbook
            .worksheet(0)
            .unwrap()
            .cell(100, 1)
            .as_deref(),
        None | Some(Cell::EmptyCell { .. })
    ));
}

/// How long the fastest of five full evaluations of a workbook takes in
/// which `=SEQUENCE(n+1,2)` in B1 spills over B2:B(n+1), which
/// `=SEQUENCE(n,2)` in A2 wants: A2 is blocked by n cells of B1's spill.
fn blocked_by_a_long_spill(n: usize) -> std::time::Duration {
    let mut model = new_empty_model();
    model._set("B1", &format!("=SEQUENCE({},2)", n + 1));
    model._set("A2", &format!("=SEQUENCE({n},2)"));
    let mut fastest = std::time::Duration::MAX;
    for _ in 0..5 {
        let started = std::time::Instant::now();
        model.evaluate();
        fastest = fastest.min(started.elapsed());
    }
    assert_eq!(model._get_text("A2"), "#SPILL!");
    assert_eq!(
        model._get_text(&format!("C{}", n + 1)),
        (2 * n + 2).to_string()
    );
    fastest
}

#[test]
fn an_array_blocked_by_a_long_spill_takes_time_in_proportion_to_its_length() {
    let short = blocked_by_a_long_spill(2_000);
    let long = blocked_by_a_long_spill(16_000);
    assert!(
        long < short * 24,
        "eight times the rows took {long:?} against {short:?}"
    );
}

#[test]
fn the_shared_store_charges_what_it_holds_while_let_variables_hold_a_cached_array() {
    let variables = 40;
    let bindings: String = (0..variables)
        .map(|n| format!("var_{n},$A$1:$A$2*2,"))
        .collect();
    let uses: Vec<String> = (0..variables).map(|n| format!("var_{n}")).collect();
    let many = format!("=LET({bindings}SUM({}))", uses.join(","));
    let cached = "=LET(v,$A$1:$A$2*2,SUM(v))";
    let measured = |most_bytes: usize, cells: &[(&str, &str)]| {
        let mut model = new_empty_model();
        model._set("A1", "1");
        model._set("A2", "2");
        for (cell, input) in cells {
            model._set(cell, input);
        }
        model.evaluation.shared.most_bytes = most_bytes;
        model.evaluation.shared.watched = true;
        model.evaluate();
        model
    };
    let alone = measured(usize::MAX, &[("C1", cached)]);
    let one_entry = alone.evaluation.shared.peak.charged;
    assert!(one_entry > 0);
    for most_bytes in [one_entry, one_entry + 256, one_entry + 1024, usize::MAX] {
        let model = measured(most_bytes, &[("C1", cached), ("C2", &many)]);
        let peak = model.evaluation.shared.peak;
        assert!(
            peak.charged <= most_bytes,
            "charged {} with a limit of {most_bytes}",
            peak.charged
        );
        assert_eq!(peak.uncharged, 0, "{peak:?} with a limit of {most_bytes}");
        assert_eq!(model._get_text("C2"), (variables * 6).to_string());
        let mut unshared = reloaded_unshared(&model);
        unshared.evaluate();
        assert_eq!(contents(&unshared), contents(&model));
    }
    let taken = measured(usize::MAX, &[("C1", cached), ("C2", &many)])
        .evaluation
        .shared
        .taken;
    assert!(taken >= variables, "only {taken} bindings took the array");
}

#[test]
fn undoing_a_delete_that_cut_a_name_runs_the_formulas_that_use_it_through_other_names() {
    use crate::UserModel;
    let model = named_workbook(
        &[
            ("ChainName", "ChainLink*2"),
            ("ChainLink", "Sheet1!$D$2+1"),
            ("Bump", "LAMBDA(v,v+Sheet1!$D$3)"),
            ("ViaBump", "Bump(1)"),
        ],
        &[
            ("D2", "4"),
            ("D3", "5"),
            ("A1", "=IFERROR(ChainName,-1)"),
            ("A2", "=IFERROR(Bump(2),-1)"),
            ("A3", "=IFERROR(ViaBump,-1)"),
        ],
    );
    let mut user = UserModel::from_model(reloaded(&model));
    user.pause_evaluation();
    user.evaluate();
    let shown = |user: &UserModel| -> Vec<String> {
        (1..=3)
            .map(|row| user.get_model()._get_text_at(0, row, 1))
            .collect()
    };
    assert_eq!(shown(&user), ["10", "7", "6"]);
    user.delete_columns(0, 4, 1).unwrap();
    user.evaluate_changed(&[]);
    assert_eq!(shown(&user), ["-1", "-1", "-1"]);
    user.undo().unwrap();
    user.evaluate_changed(&[]);
    assert_eq!(shown(&user), ["10", "7", "6"]);
    let mut cold = reloaded(user.get_model());
    cold.evaluate();
    assert_eq!(contents(&cold), contents(user.get_model()));
}

#[test]
fn an_array_is_on_a_loop_through_a_formula_that_runs_after_it_whatever_runs_first() {
    let loop_cells = [("B3", "=INDEX(A2:B5,1)"), ("B5", "=COUNTBLANK(C:C)")];
    let others: [&[(&str, &str)]; 5] = [
        &[],
        &[("D1", "=INDEX(B:B,3)")],
        &[("A3", "=INDEX(C:C,1)")],
        &[("A3", "=INDEX(C:C,1)"), ("D1", "=INDEX(B:B,3)")],
        &[("D1", "=SUM(B:B)")],
    ];
    for other in others {
        let cells: Vec<(&str, &str)> = loop_cells.iter().chain(other.iter()).copied().collect();
        let model = named_workbook(&[], &cells);
        shows_at_every_depth(
            &model,
            &["B3", "C3", "B5"],
            &["#CIRC!", "", "1048576"],
            &format!("{other:?}"),
        );
    }
    let mut model = named_workbook(
        &[],
        &[loop_cells[0], loop_cells[1], ("D1", "=INDEX(B:B,3)")],
    );
    model.evaluate();
    model._set("D1", "=SUMPRODUCT(E6:E11,E6:E11)");
    model.evaluate_changed(&[CellReferenceIndex {
        sheet: 0,
        row: 1,
        column: 4,
    }]);
    let mut fresh = reloaded(&model);
    fresh.evaluate();
    assert_eq!(contents(&model), contents(&fresh));
}

/// Structural histories with the names of `LOOP_NAMES`: undoing a column
/// delete that cut a name used through another name (3), and an array on a
/// loop through a formula that runs after it, which a full evaluation found
/// only once another formula stopped reaching the array first (27949), and
/// undoing a sheet delete that took the record of a later sheet given the
/// same id (187269).
const HISTORIES_WITH_LOOP_NAMES: [u64; 3] = [3, 27949, 187269];

#[test]
fn structural_histories_with_loop_names_give_one_answer() {
    for seed in HISTORIES_WITH_LOOP_NAMES {
        structural_history(
            seed,
            true,
            Sharing::Usual,
            Names::Loops,
            &mut StructuralCounts::default(),
        );
    }
}

#[test]
fn undoing_a_delete_never_takes_the_record_of_a_later_sheet_with_the_same_id() {
    use crate::UserModel;
    let mut model = new_empty_model();
    model.new_sheet();
    for (cell, input) in [
        ("Sheet2!B2", "=INDIRECT(\"E4\")"),
        ("Sheet2!E4", "=VLOOKUP(C2,B1:B5,1,FALSE)"),
        ("Sheet2!C2", "8"),
        ("Sheet2!C1", "=IF(B2>3,D3,1)"),
        ("Sheet2!C4", "=C1"),
    ] {
        model._set(cell, input);
    }
    let mut user = UserModel::from_model(reloaded(&model));
    user.pause_evaluation();
    user.evaluate();
    let sheet2_id = user.get_model().workbook.worksheets[1].sheet_id;
    user.delete_sheet(1).unwrap();
    user.evaluate_changed(&[]);
    user.add_sheet("Sheet3").unwrap();
    user.evaluate_changed(&[]);
    assert_eq!(user.get_model().workbook.worksheets[1].sheet_id, sheet2_id);
    for _ in 0..2 {
        user.undo().unwrap();
        user.evaluate_changed(&[]);
    }
    assert_eq!(user.get_model()._get_text("Sheet2!B2"), "#CIRC!");
    user.delete_columns(1, 1, 1).unwrap();
    user.evaluate_changed(&[]);
    let mut fresh = reloaded(user.get_model());
    fresh.evaluate();
    assert_eq!(contents(user.get_model()), contents(&fresh));
    assert_eq!(user.get_model()._get_text("Sheet2!B1"), "1");
}
