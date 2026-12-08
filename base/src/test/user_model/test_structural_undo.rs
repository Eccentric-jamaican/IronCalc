#![allow(clippy::unwrap_used)]

use crate::{
    cf_types::{CfRule, ConditionalFormatting},
    test::util::new_empty_model,
    types::{Comment, DefinedName, Link, MergedCell, Table, TableColumn, TableStyleInfo},
    UserModel,
};

// Two sheets whose formulas, names, notes, links, merged cells, conditional
// formats, frozen panes and tables all point at rows 3 to 6 and columns B and
// C of the first sheet, so every structural edit below changes some of them
// in a way that inserting or deleting the same lines again would not undo.
pub(super) fn workbook() -> UserModel<'static> {
    let mut model = new_empty_model();
    model.new_sheet();
    for row in 1..=8 {
        model
            .set_user_input(0, row, 2, (row * 10).to_string())
            .unwrap();
        model
            .set_user_input(0, row, 3, (row * 100).to_string())
            .unwrap();
    }
    model.set_user_input(0, 1, 5, "=B5*2".to_string()).unwrap();
    model
        .set_user_input(0, 2, 5, "=SUM(B3:B6)".to_string())
        .unwrap();
    model
        .set_user_input(0, 3, 5, "=SUM(B5:C5)".to_string())
        .unwrap();
    model
        .set_user_input(0, 9, 2, "=SUM(B1:B8)".to_string())
        .unwrap();
    model.set_user_input(0, 9, 3, "=B5+C5".to_string()).unwrap();
    model
        .set_user_input(1, 1, 1, "=Sheet1!B5".to_string())
        .unwrap();
    model
        .set_user_input(1, 2, 1, "=SUM(Sheet1!B4:B5)".to_string())
        .unwrap();
    model
        .set_user_input(1, 3, 1, "=Anchor*3".to_string())
        .unwrap();
    let worksheet = &mut model.workbook.worksheets[0];
    worksheet.comments.push(Comment {
        text: "a note".to_string(),
        author_name: "Ann".to_string(),
        author_id: None,
        cell_ref: "B5".to_string(),
        ..Default::default()
    });
    worksheet.links.insert(
        (5, 3),
        Link::External {
            target: "https://example.com".to_string(),
            tooltip: None,
        },
    );
    worksheet
        .conditional_formatting
        .push(ConditionalFormatting {
            range: "B5:C5".to_string(),
            cf_rule: CfRule::Formula {
                formula: "B5>0".to_string(),
                dxf_id: 0,
                stop_if_true: false,
            },
            priority: 1,
            id: crate::cf_types::fresh_rule_id(),
        });
    worksheet.merged_cells.push(MergedCell {
        row: 5,
        column: 6,
        width: 2,
        height: 1,
    });
    worksheet.frozen_rows = 5;
    worksheet.frozen_columns = 2;
    model.workbook.defined_names.push(DefinedName {
        name: "Anchor".to_string(),
        formula: "Sheet1!$B$5".to_string(),
        sheet_id: None,
    });
    model.workbook.tables.insert(
        "Table1".to_string(),
        Table {
            name: "Table1".to_string(),
            display_name: "Table1".to_string(),
            sheet_name: "Sheet1".to_string(),
            reference: "B5:C6".to_string(),
            totals_row_count: 0,
            header_row_count: 1,
            header_row_dxf_id: None,
            data_dxf_id: None,
            totals_row_dxf_id: None,
            columns: vec![
                TableColumn {
                    id: 1,
                    name: "First".to_string(),
                    ..TableColumn::default()
                },
                TableColumn {
                    id: 2,
                    name: "Second".to_string(),
                    ..TableColumn::default()
                },
            ],
            style_info: TableStyleInfo::default(),
            has_filters: false,
        },
    );
    model.reset_parsed_structures();
    model.evaluate();
    let mut model = UserModel::from_model(model);
    model.set_rows_height(0, 5, 5, 40.0).unwrap();
    model.set_columns_width(0, 3, 3, 150.0).unwrap();
    model.flush_send_queue();
    model.forget_history();
    model
}

// Everything a person can see or download, as text, sorted where the model
// keeps no meaningful order. Row heights and column widths are compared as
// they show: moving columns leaves records of default width behind.
fn fingerprint(model: &UserModel) -> String {
    let inner = model.get_model();
    let mut lines = Vec::new();
    for (index, worksheet) in inner.workbook.worksheets.iter().enumerate() {
        let sheet = index as u32;
        lines.push(format!(
            "sheet {} id {}",
            worksheet.name, worksheet.sheet_id
        ));
        let mut cells: Vec<(i32, i32)> = worksheet
            .sheet_data
            .cells()
            .map(|(row, column, _)| (row, column))
            .collect();
        cells.sort();
        for (row, column) in cells {
            lines.push(format!(
                "  R{row}C{column} {:?} = {:?} style {}",
                model.get_cell_content(sheet, row, column).unwrap(),
                model.get_formatted_cell_value(sheet, row, column).unwrap(),
                inner.get_cell_style_index(sheet, row, column).unwrap(),
            ));
        }
        let mut comments: Vec<String> = worksheet
            .comments
            .iter()
            .map(|c| format!("  note {} {:?}", c.cell_ref, c.text))
            .collect();
        comments.sort();
        lines.extend(comments);
        let mut links: Vec<String> = worksheet
            .links
            .iter()
            .map(|(at, link)| format!("  link {at:?} {link:?}"))
            .collect();
        links.sort();
        lines.extend(links);
        for cf in &worksheet.conditional_formatting {
            lines.push(format!("  cf {} {:?}", cf.range, cf.cf_rule));
        }
        let mut merged: Vec<String> = worksheet
            .merged_cells
            .iter()
            .map(|m| format!("  merged {m:?}"))
            .collect();
        merged.sort();
        lines.extend(merged);
        lines.push(format!(
            "  frozen {} {}",
            worksheet.frozen_rows, worksheet.frozen_columns
        ));
        for row in 1..=12 {
            lines.push(format!(
                "  row {row} height {} hidden {}",
                model.get_row_height(sheet, row).unwrap(),
                worksheet.is_row_hidden(row).unwrap()
            ));
        }
        for column in 1..=12 {
            lines.push(format!(
                "  column {column} width {} hidden {}",
                model.get_column_width(sheet, column).unwrap(),
                worksheet.is_column_hidden(column).unwrap()
            ));
        }
    }
    for name in &inner.workbook.defined_names {
        lines.push(format!("name {name:?}"));
    }
    let mut tables: Vec<String> = inner
        .workbook
        .tables
        .values()
        .map(|table| format!("table {table:?}"))
        .collect();
    tables.sort();
    lines.extend(tables);
    lines.join("\n")
}

fn differences(expected: &str, got: &str) -> String {
    let expected: Vec<&str> = expected.lines().collect();
    let got: Vec<&str> = got.lines().collect();
    let missing: Vec<&&str> = expected.iter().filter(|line| !got.contains(line)).collect();
    let extra: Vec<&&str> = got.iter().filter(|line| !expected.contains(line)).collect();
    format!("missing {missing:#?}\nextra {extra:#?}")
}

type Edit = fn(&mut UserModel) -> Result<(), String>;

const EDITS: [(&str, Edit); 9] = [
    ("delete rows 4 to 5", |m| m.delete_rows(0, 4, 2)),
    ("delete row 5", |m| m.delete_rows(0, 5, 1)),
    ("delete column B", |m| m.delete_columns(0, 2, 1)),
    ("delete columns B to C", |m| m.delete_columns(0, 2, 2)),
    ("insert rows at 5", |m| m.insert_rows(0, 5, 2)),
    ("insert a column at C", |m| m.insert_columns(0, 3, 1)),
    ("delete the first sheet", |m| m.delete_sheet(0)),
    ("move rows 5 to 6 down", |m| m.move_rows_action(0, 5, 2, 2)),
    ("move column B right", |m| m.move_columns_action(0, 2, 1, 2)),
];

#[test]
fn undoing_a_structural_edit_brings_back_exactly_what_it_changed() {
    let mut wrong = Vec::new();
    for (name, edit) in EDITS {
        let mut model = workbook();
        let before = fingerprint(&model);
        edit(&mut model).unwrap();
        let after = fingerprint(&model);
        model.undo().unwrap();
        let undone = fingerprint(&model);
        if undone != before {
            wrong.push(format!("{name}, undo:\n{}", differences(&before, &undone)));
        }
        model.redo().unwrap();
        let redone = fingerprint(&model);
        if redone != after {
            wrong.push(format!("{name}, redo:\n{}", differences(&after, &redone)));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

// The server keeps one history per person: it undoes a change by applying the
// inverse of the change's send queue, and redoes it by applying the queue again.
#[test]
fn undoing_a_structural_edit_from_its_diffs_brings_back_exactly_what_it_changed() {
    let mut wrong = Vec::new();
    for (name, edit) in EDITS {
        let mut model = workbook();
        let before = fingerprint(&model);
        edit(&mut model).unwrap();
        let change = model.flush_send_queue();
        model.forget_history();
        let after = fingerprint(&model);
        let undo = UserModel::invert_diffs(&change).unwrap();
        model.apply_external_diffs(&undo).unwrap();
        let undone = fingerprint(&model);
        if undone != before {
            wrong.push(format!("{name}, undo:\n{}", differences(&before, &undone)));
        }
        model.apply_external_diffs(&change).unwrap();
        let redone = fingerprint(&model);
        if redone != after {
            wrong.push(format!("{name}, redo:\n{}", differences(&after, &redone)));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}
