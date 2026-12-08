#![allow(clippy::unwrap_used)]

use crate::{
    cf_types::{CfRule, ConditionalFormatting},
    test::util::new_empty_model,
    types::{Comment, DefinedName, Link, MergedCell, Table, TableColumn, TableStyleInfo},
    Model, UserModel,
};

// Every kind of thing the workbook anchors to cells, each placed at B5 (or
// B5:C6 for ranges), so that one table of edits can check they all follow
// their cells the way Excel moves them.
fn anchored() -> UserModel<'static> {
    let mut model = new_empty_model();
    let worksheet = &mut model.workbook.worksheets[0];
    worksheet.comments.push(Comment {
        text: "a note".to_string(),
        author_name: "Ann".to_string(),
        author_id: None,
        cell_ref: "B5".to_string(),
        ..Default::default()
    });
    worksheet.links.insert(
        (5, 2),
        Link::External {
            target: "https://example.com".to_string(),
            tooltip: None,
        },
    );
    worksheet
        .conditional_formatting
        .push(ConditionalFormatting {
            range: "B5:C6".to_string(),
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
        column: 2,
        width: 2,
        height: 2,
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
    UserModel::from_model(model)
}

type Reader = fn(&Model) -> String;

fn note(model: &Model) -> String {
    model.workbook.worksheets[0]
        .comments
        .iter()
        .map(|comment| comment.cell_ref.clone())
        .collect::<Vec<_>>()
        .join(" ")
}

fn link(model: &Model) -> String {
    let mut keys: Vec<&(i32, i32)> = model.workbook.worksheets[0].links.keys().collect();
    keys.sort();
    keys.iter()
        .map(|(row, column)| format!("R{row}C{column}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn conditional_format(model: &Model) -> String {
    model.workbook.worksheets[0]
        .conditional_formatting
        .iter()
        .map(|cf| cf.range.clone())
        .collect::<Vec<_>>()
        .join(" ")
}

fn merge(model: &Model) -> String {
    model.workbook.worksheets[0]
        .merged_cells
        .iter()
        .map(|m| {
            format!(
                "R{}C{}:R{}C{}",
                m.row,
                m.column,
                m.last_row(),
                m.last_column()
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn frozen(model: &Model) -> String {
    let worksheet = &model.workbook.worksheets[0];
    format!(
        "{} rows {} columns",
        worksheet.frozen_rows, worksheet.frozen_columns
    )
}

fn name(model: &Model) -> String {
    model
        .workbook
        .defined_names
        .iter()
        .map(|name| name.formula.clone())
        .collect::<Vec<_>>()
        .join(" ")
}

fn table(model: &Model) -> String {
    model
        .workbook
        .tables
        .values()
        .map(|table| {
            let columns: Vec<String> = table.columns.iter().map(|c| c.name.clone()).collect();
            format!("{} [{}]", table.reference, columns.join(","))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

const KINDS: [(&str, Reader); 7] = [
    ("note", note),
    ("link", link),
    ("conditional format", conditional_format),
    ("merge", merge),
    ("frozen panes", frozen),
    ("defined name", name),
    ("table", table),
];

enum Edit {
    InsertRows(i32, i32),
    DeleteRows(i32, i32),
    InsertColumns(i32, i32),
    DeleteColumns(i32, i32),
}

fn apply(model: &mut UserModel, edit: &Edit) {
    match *edit {
        Edit::InsertRows(at, count) => model.insert_rows(0, at, count),
        Edit::DeleteRows(at, count) => model.delete_rows(0, at, count),
        Edit::InsertColumns(at, count) => model.insert_columns(0, at, count),
        Edit::DeleteColumns(at, count) => model.delete_columns(0, at, count),
    }
    .unwrap();
}

#[test]
fn everything_anchored_to_cells_follows_inserted_and_deleted_rows_and_columns() {
    let cases: [(&str, Edit, [&str; 7]); 7] = [
        (
            "two rows inserted above",
            Edit::InsertRows(3, 2),
            [
                "B7",
                "R7C2",
                "B7:C8",
                "R7C2:R8C3",
                "7 rows 2 columns",
                "Sheet1!$B$7",
                "B7:C8 [First,Second]",
            ],
        ),
        (
            "two rows inserted inside the ranges",
            Edit::InsertRows(6, 2),
            [
                "B5",
                "R5C2",
                "B5:C8",
                "R5C2:R8C3",
                "5 rows 2 columns",
                "Sheet1!$B$5",
                "B5:C8 [First,Second]",
            ],
        ),
        (
            "a row deleted above",
            Edit::DeleteRows(3, 1),
            [
                "B4",
                "R4C2",
                "B4:C5",
                "R4C2:R5C3",
                "4 rows 2 columns",
                "Sheet1!$B$4",
                "B4:C5 [First,Second]",
            ],
        ),
        (
            "the anchored row deleted",
            Edit::DeleteRows(5, 1),
            [
                "",
                "",
                "B5:C5",
                "R5C2:R5C3",
                "4 rows 2 columns",
                "#REF!",
                "B5:C5 [First,Second]",
            ],
        ),
        (
            "a column inserted before",
            Edit::InsertColumns(1, 1),
            [
                "C5",
                "R5C3",
                "C5:D6",
                "R5C3:R6C4",
                "5 rows 3 columns",
                "Sheet1!$C$5",
                "C5:D6 [First,Second]",
            ],
        ),
        (
            "a column inserted inside the ranges",
            Edit::InsertColumns(3, 1),
            [
                "B5",
                "R5C2",
                "B5:D6",
                "R5C2:R6C4",
                "5 rows 2 columns",
                "Sheet1!$B$5",
                "B5:D6 [First,Column1,Second]",
            ],
        ),
        (
            "the anchored column deleted",
            Edit::DeleteColumns(2, 1),
            [
                "",
                "",
                "B5:B6",
                "R5C2:R6C2",
                "5 rows 1 columns",
                "#REF!",
                "B5:B6 [Second]",
            ],
        ),
    ];
    let mut wrong = Vec::new();
    for (case, edit, expected) in &cases {
        let mut model = anchored();
        apply(&mut model, edit);
        for ((kind, read), want) in KINDS.iter().zip(expected) {
            let got = read(model.get_model());
            if got != *want {
                wrong.push(format!("{case}: {kind} is {got:?}, expected {want:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
