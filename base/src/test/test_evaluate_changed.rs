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
        Some(vec!["B1", "E1", "F1", "H1"].into_iter().map(String::from).collect())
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
        Some(vec!["C1", "D1", "F1"].into_iter().map(String::from).collect())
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

fn everything(model: &Model) -> Vec<String> {
    let mut texts = Vec::new();
    for sheet in 0..SHEETS.len() as u32 {
        for row in 1..=ROWS + 6 {
            for column in 1..=COLUMNS + ROWS + 1 {
                texts.push(model._get_text_at(sheet, row, column));
            }
        }
    }
    texts
}

#[test]
fn evaluating_changed_cells_gives_what_evaluating_everything_gives() {
    let mut incremental_runs = 0;
    let mut incremental_array_runs = 0;
    let mut incremental_contested_runs = 0;
    let seeds: u64 = std::env::var("IRONCALC_FUZZ_SEEDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(300);
    for seed in 1..=seeds {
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
            let positions: Vec<CellReferenceIndex> =
                changed.iter().map(|(cell, _)| *cell).collect();
            let partial = changed_only.evaluate_changed(&positions);
            if partial.is_some() {
                incremental_runs += 1;
                if mode == Mode::Arrays {
                    incremental_array_runs += 1;
                }
                if mode == Mode::Contested {
                    incremental_contested_runs += 1;
                }
            }
            history.push(format!("step {step}: {changed:?} ran {partial:?}"));
            everything_model.evaluate();
            cold.evaluate();
            let found = everything(&changed_only);
            let expected = everything(&everything_model);
            let from_storage = everything(&cold);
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
