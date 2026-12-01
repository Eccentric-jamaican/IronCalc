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
fn an_array_keeps_the_cells_it_holds_when_an_earlier_one_grows_into_them() {
    let mut model = new_empty_model();
    model._set("D1", "1");
    model._set("E1", "1");
    model._set("A2", "=SEQUENCE(1,E1,100)");
    model._set("B1", "=SEQUENCE(D1,1,200)");
    model.evaluate();
    model._set("E1", "2");
    model.evaluate();
    assert_eq!(model._get_text("B2"), "101");
    model._set("D1", "2");
    assert!(ran(&mut model, &["D1"]).is_some());
    let mut cold = reloaded(&model);
    cold.evaluate();
    for model in [&model, &cold] {
        assert_eq!(model._get_text("B2"), "101");
        assert_eq!(model._get_text("B1"), "#SPILL!");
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
    for sheet in 0..SHEETS.len() as u32 {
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
    runs: usize,
    array_runs: usize,
    contested_runs: usize,
    most_settling_runs: usize,
}

/// Runs the history of `seed`: a workbook of two sheets, then twenty-five
/// steps of one or two cell edits, with a reload now and then, each evaluated
/// by changed cells, by a full evaluation in memory and by a full evaluation
/// of the stored workbook, which must all agree.
fn value_history(seed: u64, counts: &mut ValueCounts) {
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
    }
    let mut inputs: std::collections::BTreeMap<(u32, i32, i32), String> =
        std::collections::BTreeMap::new();
    let mut cells = Vec::new();
    for _ in 0..first_cells {
        let sheet = random.below(SHEETS.len()) as u32;
        let row = 1 + random.below(ROWS as usize) as i32;
        let column = 1 + random.below(COLUMNS as usize) as i32;
        cells.push((sheet, row, column, input(&mut random, mode)));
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
            history.push(format!("step {step}: saved and reloaded"));
        }
        let mut cold = reloaded(&changed_only);
        let mut changed = Vec::new();
        for _ in 0..1 + random.below(2) {
            let sheet = random.below(SHEETS.len()) as u32;
            let row = 1 + random.below(ROWS as usize) as i32;
            let column = 1 + random.below(COLUMNS as usize) as i32;
            let value = input(&mut random, mode);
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
        counts.most_settling_runs = counts
            .most_settling_runs
            .max(cold.evaluation.runs_in_last_evaluation);
        let found = everything(&changed_only);
        let expected = everything(&everything_model);
        let from_storage = everything(&cold);
        assert!(
            settles(&mut cold, &from_storage, everything),
            "seed {seed}, step {step}, after {changed:?}: evaluating the stored workbook again changes it, the first time {from_storage:?}\ncells {cells:?}\n{}",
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
        value_history(seed, &mut counts);
    }
    let ValueCounts {
        runs: incremental_runs,
        array_runs: incremental_array_runs,
        contested_runs: incremental_contested_runs,
        most_settling_runs,
    } = counts;
    assert!(
        most_settling_runs < crate::evaluation::MOST_SETTLING_RUNS,
        "a full evaluation took {most_settling_runs} runs to settle"
    );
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

/// What the app writes for `sort` when it cannot move the rows: every cell
/// of the rows in their new order, a formula copied from its old row to its
/// new one.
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
    most_settling_runs: usize,
}

/// Runs the history of `seed`: a workbook of two sheets, then thirty
/// structural edits, sheet steps, sorts, cell edits, undos, redos and
/// reloads, each evaluated by changed cells, by a full evaluation in memory
/// and by a full evaluation of the stored workbook, which must all agree.
/// `moves` lets the history move sheets; the histories of earlier versions
/// of the comparison, pinned below, do not.
fn structural_history(seed: u64, moves: bool, counts: &mut StructuralCounts) {
    use crate::UserModel;
    let mut random = Random(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
    let mode = match seed % 4 {
        0 => Mode::Arrays,
        2 => Mode::Contested,
        _ => Mode::Plain,
    };
    let mut start = new_empty_model();
    start.new_sheet();
    let first_cells = if mode == Mode::Contested { 4 } else { 20 };
    for _ in 0..first_cells {
        let sheet = random.below(SHEETS.len()) as u32;
        let row = 1 + random.below(ROWS as usize) as i32;
        let column = 1 + random.below(COLUMNS as usize) as i32;
        start
            .set_user_input(sheet, row, column, sheet_input(&mut random, mode))
            .unwrap();
    }
    start.evaluate();
    let mut changed_only = UserModel::from_model(reloaded(&start));
    let mut everything_model = UserModel::from_model(reloaded(&start));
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
                sheet_input(&mut random, mode),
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
                let mut undos = [writes.len(), writes.len()];
                for (model, undos) in [&mut changed_only, &mut everything_model]
                    .into_iter()
                    .zip(&mut undos)
                {
                    if model
                        .sort_rows(sort.sheet, sort.top, sort.left, sort.right, &order)
                        .is_ok()
                    {
                        *undos = 1;
                    } else {
                        for (row, column, input) in &writes {
                            model
                                .set_user_input(sort.sheet, *row, *column, input)
                                .unwrap();
                        }
                    }
                }
                if undos[0] == 1 {
                    counts.rows_moved += 1;
                    for (row, column, input) in &writes {
                        let now = changed_only
                            .get_model()
                            .get_cell_input(sort.sheet, *row, *column)
                            .unwrap();
                        let kept_a_missing_sheet =
                            input.contains("#REF!") && !now.contains("#REF!");
                        assert!(
                            now == *input || kept_a_missing_sheet,
                            "seed {seed}: moving rows gives {now:?} and writing them {input:?} at sheet {} R{row}C{column}\n{}",
                            sort.sheet,
                            history.join("\n")
                        );
                    }
                } else {
                    cells.extend(writes.iter().map(|(row, column, _)| CellReferenceIndex {
                        sheet: sort.sheet,
                        row: *row,
                        column: *column,
                    }));
                }
                counts.sorts += 1;
                undo_stack.push((before_inputs.clone(), undos[0], undos[1]));
                redo_stack.clear();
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
                changed_only = UserModel::from_model(reloaded(changed_only.get_model()));
                changed_only.pause_evaluation();
                everything_model = UserModel::from_model(reloaded(everything_model.get_model()));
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
        counts.most_settling_runs = counts
            .most_settling_runs
            .max(cold.evaluation.runs_in_last_evaluation);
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
        structural_history(seed, true, &mut counts);
    }
    let StructuralCounts {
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
        most_settling_runs,
    } = counts;
    assert!(
        most_settling_runs < crate::evaluation::MOST_SETTLING_RUNS,
        "a full evaluation took {most_settling_runs} runs to settle"
    );
    let counts = format!(
        "{structural} structural edits, {complete_before_structural} of them with every read on record, {structural_incremental} evaluated incrementally; {sheet_steps} sheets added, renamed, deleted or moved, {sheet_steps_with_record} of them with every read on record, {sheet_steps_incremental} of those incrementally; {sorts} sorts, {rows_moved} of them by moving rows; {undone} undone, {undone_incremental} incrementally; {incremental} steps incrementally"
    );
    assert!(sheet_steps > seeds as usize, "{counts}");
    assert!(
        sheet_steps_incremental * 10 > sheet_steps_with_record * 9,
        "{counts}"
    );
    assert!(sorts > seeds as usize, "{counts}");
    assert!(rows_moved * 2 > sorts, "{counts}");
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
/// full evaluation of the stored workbook. `incremental` says whether each
/// step must be evaluated without falling back to a full evaluation.
fn sheet_steps_evaluate_as_everything_does(
    model: &Model,
    steps: &[(&str, SheetStepFn)],
    incremental: bool,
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
        if incremental {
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
        true,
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
    assert_eq!(user.get_model()._get_text("A3"), model._get_text("A3"));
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
        true,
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
    assert!(moved.sort_rows(0, 4, 5, 6, &[5, 4]).is_err());
    assert_eq!(inputs_of(moved.get_model()), sorted);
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
/// memory.
const VALUE_HISTORIES: [u64; 12] = [
    2810, 3626, 4782, 6162, 9022, 9778, 12186, 12270, 15230, 19538, 19658, 19714,
];

#[test]
fn value_histories_with_a_loop_verdict_settle_in_one_evaluation() {
    for seed in VALUE_HISTORIES {
        value_history(seed, &mut ValueCounts::default());
    }
}

/// Histories of the structural comparison: loop verdicts that let go of
/// cells another array took (1974, 11550), and a whole-column XLOOKUP of an
/// empty cell whose answer depended on how far the sheet's used area reached
/// (14512, 17407). They come from the comparison before it moved sheets.
const STRUCTURAL_HISTORIES: [u64; 4] = [1974, 11550, 14512, 17407];

#[test]
fn structural_histories_settle_and_follow_the_used_area() {
    for seed in STRUCTURAL_HISTORIES {
        structural_history(seed, false, &mut StructuralCounts::default());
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
