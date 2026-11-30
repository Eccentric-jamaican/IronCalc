#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;

use crate::{
    expressions::types::Area,
    types::Link,
    user_model::{Writes, WrittenArea, WrittenLine},
    UserModel,
};

use super::test_structural_undo::workbook;

type Edit = fn(&mut UserModel) -> Result<(), String>;

const EDITS: [(&str, Edit); 22] = [
    ("type a number", |m| m.set_user_input(0, 2, 2, "7")),
    ("type on the second sheet", |m| {
        m.set_user_input(1, 4, 4, "x")
    }),
    ("type a formula", |m| m.set_user_input(0, 12, 1, "=B2*2")),
    ("type two lines", |m| m.set_user_input(0, 11, 4, "one\ntwo")),
    ("type a link", |m| {
        m.set_user_input(1, 6, 2, "https://example.org")
    }),
    ("clear a typed cell", |m| m.set_user_input(0, 3, 3, "")),
    ("bold a range", |m| {
        m.update_range_style(
            &Area {
                sheet: 1,
                row: 2,
                column: 2,
                width: 2,
                height: 3,
            },
            "font.b",
            "true",
        )
    }),
    ("widen a column", |m| m.set_columns_width(1, 4, 5, 200.0)),
    ("raise a row", |m| m.set_rows_height(1, 7, 7, 50.0)),
    ("link a cell", |m| {
        m.set_cell_link(
            1,
            8,
            1,
            Link::External {
                target: "https://example.net".to_string(),
                tooltip: None,
            },
            None,
        )
    }),
    ("move anchors of sorted rows", |m| {
        m.move_row_anchors(0, 2, 3, &[(5, 6), (6, 5)])
    }),
    ("name a cell", |m| {
        m.new_defined_name("Rate", None, "Sheet2!$A$1")
    }),
    ("delete rows 4 to 5", |m| m.delete_rows(0, 4, 2)),
    ("delete row 5", |m| m.delete_rows(0, 5, 1)),
    ("delete column B", |m| m.delete_columns(0, 2, 1)),
    ("insert rows at 5", |m| m.insert_rows(0, 5, 2)),
    ("insert a column at C", |m| m.insert_columns(0, 3, 1)),
    ("move rows 5 to 6 down", |m| m.move_rows_action(0, 5, 2, 2)),
    ("delete the first sheet", |m| m.delete_sheet(0)),
    ("add a sheet", |m| m.new_sheet()),
    ("rename a sheet", |m| m.rename_sheet(1, "Other")),
    ("type, widen and delete a row in one change", |m| {
        m.set_user_input(1, 9, 9, "5")?;
        m.set_columns_width(1, 9, 9, 90.0)?;
        m.delete_rows(0, 5, 1)
    }),
];

fn area(sheet: u32, row: i32, column: i32, width: i32, height: i32) -> WrittenArea {
    WrittenArea {
        sheet,
        row,
        column,
        width,
        height,
    }
}

fn covers_cell(writes: &Writes, sheet: u32, row: i32, column: i32) -> bool {
    writes.cells.iter().any(|written| {
        written.sheet == sheet
            && (written.row..written.row + written.height).contains(&row)
            && (written.column..written.column + written.width).contains(&column)
    })
}

fn covers_line(lines: &[WrittenLine], sheet: u32, index: i32) -> bool {
    lines
        .iter()
        .any(|line| line.sheet == sheet && line.index == index)
}

fn cell_of(model: &UserModel, sheet: u32, row: i32, column: i32) -> String {
    format!(
        "{:?} style {}",
        model.get_cell_content(sheet, row, column).unwrap(),
        model
            .get_model()
            .get_cell_style_index(sheet, row, column)
            .unwrap()
    )
}

fn anchors_of(model: &UserModel, sheet: usize) -> String {
    let worksheet = &model.get_model().workbook.worksheets[sheet];
    let mut links: Vec<String> = worksheet
        .links
        .iter()
        .map(|(at, link)| format!("{at:?} {link:?}"))
        .collect();
    links.sort();
    format!(
        "{:?} {links:?} {:?} {:?} {} {}",
        worksheet
            .comments
            .iter()
            .map(|c| (&c.cell_ref, &c.text))
            .collect::<Vec<_>>(),
        worksheet
            .conditional_formatting
            .iter()
            .map(|cf| (&cf.range, cf.priority))
            .collect::<Vec<_>>(),
        worksheet.merged_cells,
        worksheet.frozen_rows,
        worksheet.frozen_columns,
    )
}

fn names_of(model: &UserModel) -> String {
    let inner = model.get_model();
    let mut tables: Vec<String> = inner
        .workbook
        .tables
        .values()
        .map(|table| format!("{table:?}"))
        .collect();
    tables.sort();
    format!("{:?} {tables:?}", inner.workbook.defined_names)
}

fn sheets_of(model: &UserModel) -> Vec<(u32, String)> {
    model
        .get_model()
        .workbook
        .worksheets
        .iter()
        .map(|worksheet| (worksheet.sheet_id, worksheet.name.clone()))
        .collect()
}

// Everything that differs between the workbook after a change and after its
// undo, which `written_by` must name.
fn unnamed(changed: &UserModel, undone: &UserModel, writes: &Writes) -> Vec<String> {
    let mut missing = Vec::new();
    if sheets_of(changed) != sheets_of(undone) {
        if !writes.workbook {
            missing.push("the list of sheets".to_string());
        }
        return missing;
    }
    if names_of(changed) != names_of(undone) && !writes.names {
        missing.push("names and tables".to_string());
    }
    for (index, worksheet) in changed.get_model().workbook.worksheets.iter().enumerate() {
        let sheet = index as u32;
        if writes.moved.contains(&sheet) {
            continue;
        }
        let other = &undone.get_model().workbook.worksheets[index];
        let mut places: BTreeSet<(i32, i32)> = worksheet
            .sheet_data
            .cells()
            .map(|(row, column, _)| (row, column))
            .collect();
        places.extend(
            other
                .sheet_data
                .cells()
                .map(|(row, column, _)| (row, column)),
        );
        for (row, column) in places {
            if cell_of(changed, sheet, row, column) != cell_of(undone, sheet, row, column)
                && !covers_cell(writes, sheet, row, column)
            {
                missing.push(format!("sheet {sheet} cell R{row}C{column}"));
            }
        }
        for row in 1..=20 {
            let shown = |model: &UserModel| {
                (
                    model.get_row_height(sheet, row).unwrap(),
                    model.get_model().workbook.worksheets[index]
                        .is_row_hidden(row)
                        .unwrap(),
                )
            };
            if shown(changed) != shown(undone) && !covers_line(&writes.rows, sheet, row) {
                missing.push(format!("sheet {sheet} row {row}"));
            }
        }
        for column in 1..=20 {
            let shown = |model: &UserModel| {
                (
                    model.get_column_width(sheet, column).unwrap(),
                    model.get_model().workbook.worksheets[index]
                        .is_column_hidden(column)
                        .unwrap(),
                )
            };
            if shown(changed) != shown(undone) && !covers_line(&writes.columns, sheet, column) {
                missing.push(format!("sheet {sheet} column {column}"));
            }
        }
        if anchors_of(changed, index) != anchors_of(undone, index)
            && !writes.anchors.contains(&sheet)
        {
            missing.push(format!("sheet {sheet} anchors"));
        }
    }
    missing
}

// Undoing a change writes only what `written_by` names, on every sheet. A
// server uses it to refuse an undo that would overwrite a later change.
#[test]
fn undoing_a_change_writes_nothing_its_writes_leave_out() {
    let mut wrong = Vec::new();
    for (name, edit) in EDITS {
        let mut model = workbook();
        edit(&mut model).unwrap();
        let change = model.flush_send_queue();
        model.forget_history();
        let writes = UserModel::written_by(&change).unwrap();
        let mut undone = UserModel::from_model(
            crate::Model::from_workbook(model.get_model().workbook.clone(), "en").unwrap(),
        );
        undone.pause_evaluation();
        undone
            .apply_external_diffs(&UserModel::invert_diffs(&change).unwrap())
            .unwrap();
        let missing = unnamed(&model, &undone, &writes);
        if !missing.is_empty() {
            wrong.push(format!("{name}: {missing:?} not in {writes:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

fn written(edit: Edit) -> Writes {
    let mut model = workbook();
    edit(&mut model).unwrap();
    UserModel::written_by(&model.flush_send_queue()).unwrap()
}

#[test]
fn typing_writes_only_its_cell() {
    assert_eq!(
        written(|m| m.set_user_input(1, 4, 4, "x")),
        Writes {
            cells: vec![area(1, 4, 4, 1, 1)],
            ..Writes::default()
        }
    );
}

#[test]
fn typing_two_lines_writes_the_cell_and_its_row() {
    let writes = written(|m| m.set_user_input(0, 11, 4, "one\ntwo"));
    assert_eq!(writes.cells, vec![area(0, 11, 4, 1, 1)]);
    assert_eq!(
        writes.rows,
        vec![WrittenLine {
            sheet: 0,
            index: 11
        }]
    );
}

#[test]
fn widening_writes_its_columns_and_no_cells() {
    let writes = written(|m| m.set_columns_width(1, 4, 5, 200.0));
    assert_eq!(
        writes,
        Writes {
            columns: vec![
                WrittenLine { sheet: 1, index: 4 },
                WrittenLine { sheet: 1, index: 5 }
            ],
            ..Writes::default()
        }
    );
}

#[test]
fn deleting_a_row_writes_the_formulas_it_rewrote_on_other_sheets() {
    let writes = written(|m| m.delete_rows(0, 5, 1));
    assert_eq!(writes.moved, BTreeSet::from([0]));
    assert!(covers_cell(&writes, 1, 1, 1), "{writes:?}");
    assert!(covers_cell(&writes, 1, 2, 1), "{writes:?}");
    assert!(!covers_cell(&writes, 1, 3, 1), "{writes:?}");
    assert!(writes.names, "{writes:?}");
    assert!(writes.anchors.contains(&0), "{writes:?}");
    assert!(!writes.workbook);
}

#[test]
fn moving_anchors_of_sorted_rows_writes_the_sheets_anchors() {
    let writes = written(|m| m.move_row_anchors(0, 2, 3, &[(5, 6), (6, 5)]));
    assert_eq!(
        writes,
        Writes {
            anchors: BTreeSet::from([0]),
            ..Writes::default()
        }
    );
}

#[test]
fn a_link_is_one_of_the_sheets_anchors() {
    let writes = written(|m| m.set_user_input(1, 6, 2, "https://example.org"));
    assert!(covers_cell(&writes, 1, 6, 2));
    assert_eq!(writes.anchors, BTreeSet::from([1]));
}

#[test]
fn sheets_and_names_are_the_workbooks() {
    assert!(written(|m| m.new_sheet()).workbook);
    assert!(written(|m| m.rename_sheet(1, "Other")).workbook);
    assert!(written(|m| m.delete_sheet(0)).workbook);
    let named = written(|m| m.new_defined_name("Rate", None, "Sheet2!$A$1"));
    assert!(named.names && !named.workbook);
}

#[test]
fn what_is_not_a_send_queue_has_no_writes() {
    assert!(UserModel::written_by(b"not a queue").is_err());
}
