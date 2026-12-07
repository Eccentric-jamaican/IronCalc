#![allow(clippy::unwrap_used)]

use std::borrow::Cow;

use super::row::Row;
use super::*;
use crate::constants::LAST_ROW;
use crate::types::Cell;

fn number(v: f64) -> Cell {
    Cell::NumberCell { v, s: 0 }
}

#[test]
fn a_cell_stays_small() {
    // A sheet of numbers costs this much per cell, whatever the cell holds:
    // anything that makes the largest kind of cell larger makes them all so.
    assert!(std::mem::size_of::<Cell>() <= 48);
    assert!(std::mem::size_of::<(i32, Cell)>() <= 56);
}

#[test]
fn set_get_replace_remove() {
    let mut data = SheetData::new();
    assert!(data.is_empty());
    assert_eq!(data.set_cell(3, 2, number(1.0)), None);
    assert_eq!(data.set_cell(3, 2, number(2.0)), Some(number(1.0)));
    assert_eq!(data.cell(3, 2).as_deref(), Some(&number(2.0)));
    assert_eq!(data.cell(3, 1), None);
    assert_eq!(data.cell(4, 2), None);
    *data.cell_mut(3, 2).unwrap() = number(5.0);
    assert_eq!(data.remove_cell(3, 2), Some(number(5.0)));
    assert_eq!(data.remove_cell(3, 2), None);
    // the last cell of the row took the row with it
    assert!(data.is_empty());
    assert!(data.rows().is_empty());
}

#[test]
fn natural_order_whatever_the_order_of_insertion() {
    let mut data = SheetData::new();
    // two chunks, and a row longer than the linear search limit, filled
    // from the right
    for column in (1..=20).rev() {
        data.set_cell(2000, column, number(column as f64));
    }
    data.set_cell(5, 7, number(0.0));
    data.set_cell(5, 3, number(0.0));
    data.set_cell(1, 9, number(0.0));
    let positions: Vec<(i32, i32)> = data.cells().map(|(r, c, _)| (r, c)).collect();
    let mut sorted = positions.clone();
    sorted.sort_unstable();
    assert_eq!(positions, sorted);
    assert_eq!(positions.len(), 23);
    assert_eq!(data.rows(), vec![1, 5, 2000]);
    assert_eq!(data.columns_in_row(5), vec![3, 7]);
    assert_eq!(data.cell(2000, 13).as_deref(), Some(&number(13.0)));
    assert_eq!(data.cells_in_row(2000).len(), 20);
    assert!(data.columns_in_row(6).is_empty());
}

#[test]
fn a_stretch_of_a_row() {
    let mut data = SheetData::new();
    // a short row, searched from the left, and a long one, bisected
    for column in [2, 3, 5, 9] {
        data.set_cell(1, column, number(column as f64));
    }
    for column in (10..=60).step_by(2) {
        data.set_cell(7, column, number(column as f64));
    }
    let columns = |row, first, last| -> Vec<i32> {
        data.cells_in_row_between(row, first, last)
            .map(|(column, _)| column)
            .collect()
    };
    assert_eq!(columns(1, 1, 100), vec![2, 3, 5, 9]);
    assert_eq!(columns(1, 3, 5), vec![3, 5]);
    assert_eq!(columns(1, 4, 4), Vec::<i32>::new());
    assert_eq!(columns(1, 6, 8), Vec::<i32>::new());
    assert_eq!(columns(1, 10, 20), Vec::<i32>::new());
    assert_eq!(columns(7, 11, 17), vec![12, 14, 16]);
    assert_eq!(columns(7, 58, 1000), vec![58, 60]);
    // no such row
    assert_eq!(columns(2, 1, 100), Vec::<i32>::new());
    assert_eq!(
        data.cells_in_row_between(7, 20, 20).next(),
        Some((20, Cow::Owned(number(20.0))))
    );
}

fn is_numbers(data: &SheetData, row: i32) -> bool {
    matches!(data.row(row), Some(Row::Numbers { .. }))
}

fn text(si: i32) -> Cell {
    Cell::SharedString { si, s: 0 }
}

#[test]
fn a_row_of_numbers_is_held_as_numbers() {
    let mut data = SheetData::new();
    // consecutive numbers of one style
    data.set_row(1, (3..=6).map(|column| (column, number(column as f64))));
    assert!(is_numbers(&data, 1));
    // a gap, something that is not a number, no cells
    data.set_row(2, vec![(1, number(1.0)), (3, number(3.0))]);
    data.set_row(4, vec![(1, number(1.0)), (2, text(0))]);
    data.set_row(5, Vec::new());
    for row in [2, 4, 5] {
        assert!(!is_numbers(&data, row), "row {row}");
    }
    // whatever the style, as long as it is one
    data.set_row(
        6,
        (1..=3).map(|column| (column, Cell::NumberCell { v: 0.5, s: 7 })),
    );
    assert!(is_numbers(&data, 6));
    assert_eq!(
        data.cell(6, 2).as_deref(),
        Some(&Cell::NumberCell { v: 0.5, s: 7 })
    );

    // It reads like any other row
    assert_eq!(data.cell(1, 2), None);
    assert_eq!(data.cell(1, 3).as_deref(), Some(&number(3.0)));
    assert_eq!(data.cell(1, 6).as_deref(), Some(&number(6.0)));
    assert_eq!(data.cell(1, 7), None);
    assert_eq!(data.columns_in_row(1), vec![3, 4, 5, 6]);
    assert_eq!(data.cells_in_row(1).len(), 4);
    let between = |first, last| -> Vec<i32> {
        data.cells_in_row_between(1, first, last)
            .map(|(column, _)| column)
            .collect()
    };
    assert_eq!(between(1, 100), vec![3, 4, 5, 6]);
    assert_eq!(between(4, 5), vec![4, 5]);
    assert_eq!(between(6, 9), vec![6]);
    assert_eq!(between(7, 9), Vec::<i32>::new());
    assert_eq!(between(1, 2), Vec::<i32>::new());
    let cells: Vec<(i32, i32)> = data.cells().map(|(r, c, _)| (r, c)).take(5).collect();
    assert_eq!(cells, vec![(1, 3), (1, 4), (1, 5), (1, 6), (2, 1)]);

    // Some of the numbers can have a style of their own
    let styles = [0, 3, 0, 0, 0, 3, 5, 0];
    let styled = |style: i32, column: i32| Cell::NumberCell {
        v: column as f64,
        s: style,
    };
    let row: Vec<(i32, Cell)> = (10..)
        .zip(styles)
        .map(|(column, style)| (column, styled(style, column)))
        .collect();
    data.set_row(8, row.clone());
    assert!(is_numbers(&data, 8));
    for (column, cell) in &row {
        assert_eq!(data.cell(8, *column).as_deref(), Some(cell));
    }
    for first in 9..=18 {
        let read: Vec<(i32, Cell)> = data
            .cells_in_row_between(8, first, 16)
            .map(|(column, cell)| (column, cell.into_owned()))
            .collect();
        let expected: Vec<(i32, Cell)> = row
            .iter()
            .filter(|(column, _)| (first..=16).contains(column))
            .cloned()
            .collect();
        assert_eq!(read, expected, "from {first}");
    }
    assert_eq!(
        data.numbers_in_row_between(8, 11, 13),
        Some(&[11.0, 12.0, 13.0][..])
    );
    // a number of the style there is in its place: still numbers
    assert_eq!(data.set_cell(8, 11, styled(3, 0)), Some(styled(3, 11)));
    assert_eq!(data.set_cell(8, 12, styled(0, 0)), Some(styled(0, 12)));
    assert!(is_numbers(&data, 8));
    assert_eq!(data.cell(8, 11).as_deref(), Some(&styled(3, 0)));
    // of another style: cells, the others as they were
    assert_eq!(data.set_cell(8, 13, styled(3, 13)), Some(styled(0, 13)));
    assert!(!is_numbers(&data, 8));
    assert_eq!(data.cell(8, 15).as_deref(), Some(&styled(3, 15)));
    assert_eq!(data.cell(8, 16).as_deref(), Some(&styled(5, 16)));
    // most of them in a style that is not the first one's
    data.set_row(
        9,
        vec![(1, styled(4, 1)), (2, styled(2, 2)), (3, styled(2, 3))],
    );
    assert!(is_numbers(&data, 9));
    assert_eq!(data.cell(9, 1).as_deref(), Some(&styled(4, 1)));
    assert_eq!(data.cell(9, 3).as_deref(), Some(&styled(2, 3)));
    // the last one goes only if it is of the style of the row
    assert_eq!(data.remove_cell(9, 3), Some(styled(2, 3)));
    assert!(is_numbers(&data, 9));
    data.set_row(
        9,
        vec![(1, styled(2, 1)), (2, styled(2, 2)), (3, styled(4, 3))],
    );
    assert_eq!(data.remove_cell(9, 3), Some(styled(4, 3)));
    assert!(!is_numbers(&data, 9));
    assert_eq!(data.columns_in_row(9), vec![1, 2]);

    // The numbers themselves, when the row holds all that is asked for
    assert_eq!(
        data.numbers_in_row_between(1, 4, 6),
        Some(&[4.0, 5.0, 6.0][..])
    );
    assert_eq!(data.numbers_in_row_between(1, 3, 3), Some(&[3.0][..]));
    assert_eq!(data.numbers_in_row_between(1, 2, 6), None);
    assert_eq!(data.numbers_in_row_between(1, 3, 7), None);
    assert_eq!(data.numbers_in_row_between(2, 1, 1), None);
    assert_eq!(data.numbers_in_row_between(9, 1, 1), None);
}

#[test]
fn a_row_of_numbers_stays_one_only_while_it_can() {
    let mut data = SheetData::new();
    // filled cell by cell, from the left
    for column in 1..=4 {
        assert_eq!(data.set_cell(1, column, number(column as f64)), None);
    }
    assert!(is_numbers(&data, 1));
    // another number in the place of one, and the next one to the right
    assert_eq!(data.set_cell(1, 2, number(20.0)), Some(number(2.0)));
    assert_eq!(data.set_cell(1, 5, number(5.0)), None);
    assert!(is_numbers(&data, 1));
    // the last one goes, and a cell that is not there
    assert_eq!(data.remove_cell(1, 5), Some(number(5.0)));
    assert_eq!(data.remove_cell(1, 9), None);
    assert!(data.cell_mut(1, 9).is_none());
    assert!(is_numbers(&data, 1));
    let expected = vec![
        (1, number(1.0)),
        (2, number(20.0)),
        (3, number(3.0)),
        (4, number(4.0)),
    ];
    let cells = |data: &SheetData| -> Vec<(i32, Cell)> {
        data.cells_in_row(1)
            .into_iter()
            .map(|(column, cell)| (column, cell.into_owned()))
            .collect()
    };
    assert_eq!(cells(&data), expected);

    // Everything else makes it a row of cells, with the same cells in it
    let changes: [fn(&mut SheetData); 6] = [
        |data| {
            data.set_cell(1, 2, Cell::SharedString { si: 0, s: 0 });
            data.set_cell(1, 2, Cell::NumberCell { v: 20.0, s: 0 });
        },
        |data| {
            data.set_cell(1, 3, Cell::NumberCell { v: 3.0, s: 9 });
            data.cell_mut(1, 3).unwrap().set_style(0);
        },
        |data| {
            data.set_cell(1, 7, Cell::NumberCell { v: 7.0, s: 0 });
            data.remove_cell(1, 7);
        },
        |data| {
            data.set_cell(1, 0, Cell::NumberCell { v: 0.0, s: 0 });
            data.remove_cell(1, 0);
        },
        |data| {
            let removed = data.remove_cell(1, 1).unwrap();
            data.set_cell(1, 1, removed);
        },
        |data| {
            *data.cell_mut(1, 4).unwrap() = Cell::NumberCell { v: 4.0, s: 0 };
        },
    ];
    for (index, change) in changes.iter().enumerate() {
        let mut changed = data.clone();
        change(&mut changed);
        assert!(!is_numbers(&changed, 1), "change {index}");
        assert_eq!(cells(&changed), expected, "change {index}");
        // and the two are the same sheet
        assert_eq!(changed, data, "change {index}");
    }

    // The last number of a row takes the row with it
    let mut data = SheetData::new();
    data.set_cell(3, 3, number(1.0));
    assert!(is_numbers(&data, 3));
    assert_eq!(data.remove_cell(3, 3), Some(number(1.0)));
    assert!(data.is_empty());
}

// A row is saved as its cells, however it is held: a sheet saved before
// there were rows of numbers reads as it did, and saves as it did.
#[test]
fn a_row_of_numbers_is_saved_as_its_cells() {
    let mut numbers = SheetData::new();
    numbers.set_row(
        2,
        (1..=40).map(|column| (column, number(column as f64 / 7.0))),
    );
    numbers.set_row(3, vec![(1, text(1)), (2, number(2.0))]);
    numbers.set_row(
        2000,
        (5..=9).map(|column| {
            (
                column,
                Cell::NumberCell {
                    v: 1.5,
                    s: column % 3,
                },
            )
        }),
    );
    assert!(is_numbers(&numbers, 2) && is_numbers(&numbers, 2000));
    // the same sheet with no row held as numbers
    let mut cells = numbers.clone();
    for row in [2, 2000] {
        let column = cells.columns_in_row(row)[0];
        let cell = cells.cell(row, column).unwrap().into_owned();
        *cells.cell_mut(row, column).unwrap() = cell;
        assert!(!is_numbers(&cells, row));
    }
    assert_eq!(numbers, cells);
    let saved = bitcode::encode(&numbers);
    assert_eq!(saved, bitcode::encode(&cells));
    // what a row was: a struct with the cells and their column
    #[derive(bitcode::Encode)]
    struct OldRow {
        cells: Vec<(i32, Cell)>,
    }
    let row = |data: &SheetData, row: i32| -> Vec<(i32, Cell)> {
        data.cells_in_row(row)
            .into_iter()
            .map(|(column, cell)| (column, cell.into_owned()))
            .collect()
    };
    assert_eq!(
        bitcode::encode(data_row(&numbers, 2)),
        bitcode::encode(&OldRow {
            cells: row(&numbers, 2)
        })
    );
    let read: SheetData = bitcode::decode(&saved).unwrap();
    assert_eq!(read, numbers);
    assert!(is_numbers(&read, 2) && is_numbers(&read, 2000));
    assert!(!is_numbers(&read, 3));
}

fn data_row(data: &SheetData, row: i32) -> &Row {
    data.row(row).unwrap()
}

#[test]
fn a_row_can_exist_without_cells() {
    let mut data = SheetData::new();
    data.set_row(10, Vec::new());
    assert!(!data.is_empty());
    assert_eq!(data.rows(), vec![10]);
    assert_eq!(data.cells().count(), 0);
    data.remove_row(10);
    assert!(data.is_empty());
}

#[test]
fn set_row_replaces_and_the_last_duplicate_stays() {
    let mut data = SheetData::new();
    data.set_cell(4, 1, number(1.0));
    data.set_row(
        4,
        vec![(5, number(5.0)), (2, number(2.0)), (5, number(6.0))],
    );
    assert_eq!(data.columns_in_row(4), vec![2, 5]);
    assert_eq!(data.cell(4, 5).as_deref(), Some(&number(6.0)));
    assert_eq!(data.cell(4, 1), None);
}

#[test]
fn rows_outside_the_sheet_hold_nothing() {
    let mut data = SheetData::new();
    for row in [0, -3, LAST_ROW + 1, i32::MAX, i32::MIN] {
        assert_eq!(data.set_cell(row, 1, number(1.0)), None);
        data.set_row(row, vec![(1, number(1.0))]);
        assert_eq!(data.cell(row, 1), None);
        data.remove_row(row);
    }
    assert!(data.is_empty());
    // the first and the last row of the sheet are fine
    data.set_cell(1, 1, number(1.0));
    data.set_cell(LAST_ROW, 1, number(2.0));
    assert_eq!(data.rows(), vec![1, LAST_ROW]);
}

#[test]
fn equality_is_about_cells_not_about_chunks() {
    let mut a = SheetData::new();
    let mut b = SheetData::new();
    a.set_cell(1, 1, number(1.0));
    b.set_cell(1, 1, number(1.0));
    // `a` has had a cell far away, and no longer has
    a.set_cell(900_000, 4, number(9.0));
    a.remove_cell(900_000, 4);
    assert_eq!(a, b);
    b.set_cell(1, 2, number(1.0));
    assert_ne!(a, b);
}

fn kept(data: &mut SheetData) -> Vec<((i32, i32), Option<Cell>)> {
    let mut cells: Vec<_> = data.take_prior_cells().unwrap().cells.into_iter().collect();
    cells.sort_by_key(|(at, _)| *at);
    cells
}

#[test]
fn prior_cells_hold_what_each_written_cell_held_before_its_first_write() {
    let mut data = SheetData::new();
    data.set_cell(1, 1, number(1.0));
    data.set_cell(1, 2, number(2.0));
    data.set_cell(3, 1, number(3.0));
    data.set_row(4, vec![(1, number(4.0)), (2, number(5.0))]);
    assert!(data.take_prior_cells().is_none());
    data.keep_prior_cells();
    data.set_cell(1, 1, number(10.0));
    data.set_cell(1, 1, number(11.0));
    *data.cell_mut(1, 2).unwrap() = number(20.0);
    data.set_cell(2, 5, number(30.0));
    data.remove_cell(3, 1);
    data.set_row(4, vec![(2, number(50.0)), (3, number(60.0))]);
    assert_eq!(
        kept(&mut data),
        vec![
            ((1, 1), Some(number(1.0))),
            ((1, 2), Some(number(2.0))),
            ((2, 5), None),
            ((3, 1), Some(number(3.0))),
            ((4, 1), Some(number(4.0))),
            ((4, 2), Some(number(5.0))),
            ((4, 3), None),
        ]
    );
    assert!(data.take_prior_cells().is_none());
    data.set_cell(1, 1, number(12.0));
    assert!(data.take_prior_cells().is_none());
}

#[test]
fn removing_a_row_keeps_every_cell_it_held() {
    let mut data = SheetData::new();
    data.set_row(7, vec![(1, number(1.0)), (4, number(4.0))]);
    data.keep_prior_cells();
    data.remove_row(7);
    assert_eq!(
        kept(&mut data),
        vec![((7, 1), Some(number(1.0))), ((7, 4), Some(number(4.0)))]
    );
}

#[test]
fn moving_rows_or_columns_marks_the_prior_cells_moved() {
    let shifts: [fn(&mut SheetData, i32, i32); 2] =
        [SheetData::shift_rows, SheetData::shift_columns];
    for shift in shifts {
        let mut data = SheetData::new();
        data.set_cell(2, 2, number(1.0));
        data.keep_prior_cells();
        data.set_cell(1, 1, number(5.0));
        shift(&mut data, 1, 1);
        data.set_cell(9, 9, number(9.0));
        let prior = data.take_prior_cells().unwrap();
        assert!(prior.moved);
        assert!(prior.cells.is_empty());
    }
}

#[test]
fn a_copy_keeps_no_prior_cells_and_the_saved_bytes_stay_as_they_were() {
    let mut data = SheetData::new();
    data.set_cell(1, 1, number(1.5));
    data.set_cell(2, 3, Cell::SharedString { si: 0, s: 1 });
    data.set_row(5, vec![]);
    let mut saved: Vec<u8> = vec![1, 1, 255, 4, 0, 4, 38];
    saved.extend([0; 127]);
    saved.extend([
        10, 3, 4, 1, 3, 66, 0, 0, 0, 0, 0, 0, 0, 248, 63, 4, 0, 4, 0, 4, 1, 6, 3, 6, 3,
    ]);
    assert_eq!(bitcode::encode(&data), saved);
    data.keep_prior_cells();
    data.set_cell(9, 9, number(9.0));
    data.remove_cell(9, 9);
    assert_eq!(bitcode::encode(&data), saved);
    let mut copy = data.clone();
    assert!(copy.take_prior_cells().is_none());
    let mut decoded: SheetData = bitcode::decode(&saved).unwrap();
    assert!(decoded.take_prior_cells().is_none());
    assert_eq!(decoded, data);
}

const EVERY_KIND_SAVED_HEAD: &str = "0203ffff040004000402";

const EVERY_KIND_SAVED_ZEROS: usize = 249;

const EVERY_KIND_SAVED_TAIL: &str = concat!(
    "010000000000101004000102030405060708090a0b0c0d0e0f100205080b0e1114171a1d20232629",
    "2c2f10325455556677771032545555667777040202030403030000000000000002c0000000000000",
    "02c00404043304050504070704060604047946a4050403074e1b79044e1b790400009c7500883ce4",
    "377e9c7500883ce4377e0505776f726473776f726473440909536865657431214131536865657431",
    "21413104046e6f6e656e6f6e65040276760402dcdc040832040677054a0000000000000000104000",
    "0000000000104004050ee4e4040aff04090b00c9c903000000000000001640000000000000164005",
    "057370696c747370696c74000601010602",
);

const EVERY_KIND_JSON: &str = concat!(
    "[[1,[[1,{\"EmptyCell\":{\"s\":2}}],[2,{\"BooleanCell\":{\"v\":true,\"s\":3}}],[3",
    ",{\"NumberCell\":{\"v\":-2.25,\"s\":4}}],[4,{\"ErrorCell\":{\"ei\":\"DIV\",\"s\":5}}",
    "],[5,{\"SharedString\":{\"si\":7,\"s\":6}}],[6,{\"CellFormula\":{\"f\":1,\"s\":7,\"",
    "v\":\"Unevaluated\"}}],[7,{\"CellFormula\":{\"f\":2,\"s\":8,\"v\":{\"Boolean\":fals",
    "e}}}],[8,{\"CellFormula\":{\"f\":3,\"s\":9,\"v\":{\"Number\":1e+300}}}],[9,{\"Cel",
    "lFormula\":{\"f\":4,\"s\":10,\"v\":{\"Text\":\"words\"}}}],[10,{\"CellFormula\":{\"f",
    "\":5,\"s\":11,\"v\":{\"Error\":{\"ei\":\"NA\",\"d\":{\"o\":\"Sheet1!A1\",\"m\":\"none\"}}}}",
    "}],[11,{\"ArrayFormula\":{\"f\":6,\"s\":12,\"r\":[2,3],\"kind\":\"Dynamic\",\"v\":{\"",
    "Number\":4.0}}}],[12,{\"ArrayFormula\":{\"f\":7,\"s\":13,\"r\":[1,1],\"kind\":\"Cs",
    "e\",\"v\":\"Unevaluated\"}}],[13,{\"SpillCell\":{\"s\":14,\"a\":[1,11],\"v\":{\"Numb",
    "er\":5.5}}}],[14,{\"SpillCell\":{\"s\":15,\"a\":[1,11],\"v\":{\"Text\":\"spilt\"}}}",
    "],[15,{\"SpillCell\":{\"s\":16,\"a\":[1,11],\"v\":{\"Boolean\":true}}}],[16,{\"Sp",
    "illCell\":{\"s\":17,\"a\":[1,11],\"v\":{\"Error\":\"REF\"}}}]]],[2000,[[2,{\"Empty",
    "Cell\":{\"s\":2}}],[5,{\"BooleanCell\":{\"v\":true,\"s\":3}}],[8,{\"NumberCell\":",
    "{\"v\":-2.25,\"s\":4}}],[11,{\"ErrorCell\":{\"ei\":\"DIV\",\"s\":5}}],[14,{\"Shared",
    "String\":{\"si\":7,\"s\":6}}],[17,{\"CellFormula\":{\"f\":1,\"s\":7,\"v\":\"Unevalua",
    "ted\"}}],[20,{\"CellFormula\":{\"f\":2,\"s\":8,\"v\":{\"Boolean\":false}}}],[23,{",
    "\"CellFormula\":{\"f\":3,\"s\":9,\"v\":{\"Number\":1e+300}}}],[26,{\"CellFormula\"",
    ":{\"f\":4,\"s\":10,\"v\":{\"Text\":\"words\"}}}],[29,{\"CellFormula\":{\"f\":5,\"s\":1",
    "1,\"v\":{\"Error\":{\"ei\":\"NA\",\"d\":{\"o\":\"Sheet1!A1\",\"m\":\"none\"}}}}}],[32,{\"",
    "ArrayFormula\":{\"f\":6,\"s\":12,\"r\":[2,3],\"kind\":\"Dynamic\",\"v\":{\"Number\":4",
    ".0}}}],[35,{\"ArrayFormula\":{\"f\":7,\"s\":13,\"r\":[1,1],\"kind\":\"Cse\",\"v\":\"U",
    "nevaluated\"}}],[38,{\"SpillCell\":{\"s\":14,\"a\":[1,11],\"v\":{\"Number\":5.5}}",
    "}],[41,{\"SpillCell\":{\"s\":15,\"a\":[1,11],\"v\":{\"Text\":\"spilt\"}}}],[44,{\"S",
    "pillCell\":{\"s\":16,\"a\":[1,11],\"v\":{\"Boolean\":true}}}],[47,{\"SpillCell\":",
    "{\"s\":17,\"a\":[1,11],\"v\":{\"Error\":\"REF\"}}}]]]]",
);

fn every_kind_of_cell() -> Vec<Cell> {
    use crate::expressions::token::Error;
    use crate::types::{ArrayKind, FormulaValue, SpillValue};
    let formula = |f, s, v| Cell::CellFormula { f, s, v };
    let spill = |s, v| Cell::SpillCell { s, a: (1, 11), v };
    vec![
        Cell::EmptyCell { s: 2 },
        Cell::BooleanCell { v: true, s: 3 },
        Cell::NumberCell { v: -2.25, s: 4 },
        Cell::ErrorCell {
            ei: Error::DIV,
            s: 5,
        },
        Cell::SharedString { si: 7, s: 6 },
        formula(1, 7, FormulaValue::Unevaluated),
        formula(2, 8, FormulaValue::Boolean(false)),
        formula(3, 9, FormulaValue::Number(1e300)),
        formula(4, 10, FormulaValue::Text("words".to_string())),
        formula(
            5,
            11,
            FormulaValue::new_error(Error::NA, "Sheet1!A1".to_string(), "none".to_string()),
        ),
        Cell::ArrayFormula {
            f: 6,
            s: 12,
            r: (2, 3),
            kind: ArrayKind::Dynamic,
            v: FormulaValue::Number(4.0),
        },
        Cell::ArrayFormula {
            f: 7,
            s: 13,
            r: (1, 1),
            kind: ArrayKind::Cse,
            v: FormulaValue::Unevaluated,
        },
        spill(14, SpillValue::Number(5.5)),
        spill(15, SpillValue::Text("spilt".to_string())),
        spill(16, SpillValue::Boolean(true)),
        spill(17, SpillValue::Error(Error::REF)),
    ]
}

fn from_hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect()
}

#[test]
fn a_cell_in_a_row_of_cells_takes_24_bytes_with_its_column() {
    assert_eq!(std::mem::size_of::<super::packed::Slot>(), 24);
}

#[test]
fn every_kind_of_cell_reads_back_as_written_and_saves_as_before() {
    let cells = every_kind_of_cell();
    let mut data = SheetData::new();
    for (index, cell) in cells.iter().enumerate() {
        data.set_cell(1, index as i32 + 1, cell.clone());
        data.set_cell(2000, index as i32 * 3 + 2, cell.clone());
    }
    for (index, cell) in cells.iter().enumerate() {
        assert_eq!(data.cell(1, index as i32 + 1).as_deref(), Some(cell));
        assert_eq!(data.cell(2000, index as i32 * 3 + 2).as_deref(), Some(cell));
    }
    let read: Vec<Cell> = data
        .cells_in_row(1)
        .into_iter()
        .map(|(_, cell)| cell.into_owned())
        .collect();
    assert_eq!(read, cells);
    let mut saved = from_hex(EVERY_KIND_SAVED_HEAD);
    saved.extend(std::iter::repeat_n(0, EVERY_KIND_SAVED_ZEROS));
    saved.extend(from_hex(EVERY_KIND_SAVED_TAIL));
    assert_eq!(bitcode::encode(&data), saved);
    assert_eq!(serde_json::to_string(&data).unwrap(), EVERY_KIND_JSON);
    let decoded: SheetData = bitcode::decode(&saved).unwrap();
    assert_eq!(decoded, data);
    let read: SheetData = serde_json::from_str(EVERY_KIND_JSON).unwrap();
    assert_eq!(read, data);
}

#[test]
fn a_cell_changed_in_place_reads_back_as_it_was_left() {
    use crate::types::FormulaValue;
    let mut data = SheetData::new();
    data.set_cell(
        1,
        1,
        Cell::CellFormula {
            f: 0,
            s: 3,
            v: FormulaValue::Unevaluated,
        },
    );
    data.set_cell(1, 2, Cell::SharedString { si: 0, s: 0 });
    let values = [
        FormulaValue::Number(2.5),
        FormulaValue::Text("text".to_string()),
        FormulaValue::Text("longer text".to_string()),
        FormulaValue::Boolean(true),
        FormulaValue::Unevaluated,
        FormulaValue::new_error(
            crate::expressions::token::Error::DIV,
            "A1".to_string(),
            "zero".to_string(),
        ),
        FormulaValue::Number(-1.0),
    ];
    for value in values {
        if let Some(Cell::CellFormula { v, .. }) = data.cell_mut(1, 1).as_deref_mut() {
            *v = value.clone();
        }
        let expected = Cell::CellFormula {
            f: 0,
            s: 3,
            v: value,
        };
        assert_eq!(data.cell(1, 1).as_deref(), Some(&expected));
        assert_eq!(
            data.cell(1, 2).as_deref(),
            Some(&Cell::SharedString { si: 0, s: 0 })
        );
    }
    data.cell_mut(1, 1).unwrap().set_style(9);
    assert_eq!(data.cell(1, 1).unwrap().get_style(), 9);
    for cell in every_kind_of_cell() {
        *data.cell_mut(1, 2).unwrap() = cell.clone();
        assert_eq!(data.cell(1, 2).as_deref(), Some(&cell));
        data.cell_mut(1, 2).unwrap().set_style(21);
        assert_eq!(data.cell(1, 2).unwrap().get_style(), 21);
    }
}

#[test]
fn a_row_of_cells_set_at_once_holds_no_spare_slots() {
    let mut data = SheetData::new();
    let cells = every_kind_of_cell();
    let count = cells.len();
    data.set_row(
        1,
        cells
            .into_iter()
            .enumerate()
            .map(|(index, cell)| (index as i32 + 1, cell)),
    );
    assert!(matches!(
        data.row(1),
        Some(Row::Cells(slots)) if slots.len() == count && slots.capacity() == count
    ));
}
