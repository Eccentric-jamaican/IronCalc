#![deny(missing_docs)]

use std::collections::HashMap;

use crate::{
    expressions::utils::{number_to_column, parse_reference_a1},
    types::Cell,
    user_model::history::{Diff, SavedFormula, SheetAnchors, WorkbookAnchors},
    Model, UserModel,
};

/// A structural edit, by what it does to the place of each cell.
#[derive(Clone, Copy)]
pub(crate) enum Structural {
    /// `delta` rows inserted (`delta > 0`) or deleted (`delta < 0`) at `at`.
    Rows { sheet: u32, at: i32, delta: i32 },
    /// `delta` columns inserted or deleted at `at`.
    Columns { sheet: u32, at: i32, delta: i32 },
    /// `count` rows from `at` moved by `delta`.
    MoveRows {
        sheet: u32,
        at: i32,
        count: i32,
        delta: i32,
    },
    /// `count` columns from `at` moved by `delta`.
    MoveColumns {
        sheet: u32,
        at: i32,
        count: i32,
        delta: i32,
    },
    /// The sheet at `index` deleted.
    DeleteSheet { index: u32 },
}

fn inserted_or_deleted(line: i32, at: i32, delta: i32) -> Option<i32> {
    if line < at {
        Some(line)
    } else if delta < 0 && line < at - delta {
        None
    } else {
        Some(line + delta)
    }
}

fn moved(line: i32, at: i32, count: i32, delta: i32) -> i32 {
    if line >= at && line < at + count {
        line + delta
    } else if delta > 0 && line >= at + count && line < at + count + delta {
        line - count
    } else if delta < 0 && line >= at + delta && line < at {
        line + count
    } else {
        line
    }
}

impl Structural {
    /// Where the cell at (`sheet`, `row`, `column`) is after the edit, or
    /// `None` when the edit deleted it.
    fn place(&self, sheet: u32, row: i32, column: i32) -> Option<(u32, i32, i32)> {
        match *self {
            Structural::Rows {
                sheet: s,
                at,
                delta,
            } if s == sheet => Some((sheet, inserted_or_deleted(row, at, delta)?, column)),
            Structural::Columns {
                sheet: s,
                at,
                delta,
            } if s == sheet => Some((sheet, row, inserted_or_deleted(column, at, delta)?)),
            Structural::MoveRows {
                sheet: s,
                at,
                count,
                delta,
            } if s == sheet => Some((sheet, moved(row, at, count, delta), column)),
            Structural::MoveColumns {
                sheet: s,
                at,
                count,
                delta,
            } if s == sheet => Some((sheet, row, moved(column, at, count, delta))),
            Structural::DeleteSheet { index } => match sheet.cmp(&index) {
                std::cmp::Ordering::Less => Some((sheet, row, column)),
                std::cmp::Ordering::Equal => None,
                std::cmp::Ordering::Greater => Some((sheet - 1, row, column)),
            },
            _ => Some((sheet, row, column)),
        }
    }

    fn sheet(&self) -> Option<u32> {
        match *self {
            Structural::Rows { sheet, .. }
            | Structural::Columns { sheet, .. }
            | Structural::MoveRows { sheet, .. }
            | Structural::MoveColumns { sheet, .. } => Some(sheet),
            Structural::DeleteSheet { .. } => None,
        }
    }
}

/// The workbook as a structural edit found it, as far as the edit can
/// change it in ways that doing the opposite edit would not undo.
pub(crate) struct Before {
    edit: Structural,
    formulas: Vec<SavedFormula>,
    sheet: Option<SheetAnchors>,
    workbook: WorkbookAnchors,
}

pub(crate) fn sheet_anchors(model: &Model, sheet: u32) -> Result<SheetAnchors, String> {
    let worksheet = model.workbook.worksheet(sheet)?;
    Ok(SheetAnchors {
        comments: worksheet.comments.clone(),
        links: worksheet.links.clone(),
        conditional_formatting: worksheet.conditional_formatting.clone(),
        frozen_rows: worksheet.frozen_rows,
        frozen_columns: worksheet.frozen_columns,
    })
}

pub(crate) fn workbook_anchors(model: &Model) -> WorkbookAnchors {
    WorkbookAnchors {
        defined_names: model.workbook.defined_names.clone(),
        tables: model.workbook.tables.clone(),
    }
}

impl UserModel<'_> {
    /// Takes what `edit` may change before it runs.
    pub(crate) fn before_structural(&self, edit: Structural) -> Result<Before, String> {
        let mut formulas = Vec::new();
        for (index, worksheet) in self.model.workbook.worksheets.iter().enumerate() {
            for (row, column, cell) in worksheet.sheet_data.cells() {
                if cell.has_formula() {
                    formulas.push(SavedFormula {
                        sheet: index as u32,
                        row,
                        column,
                        cell: cell.into_owned(),
                    });
                }
            }
        }
        let sheet = match edit.sheet() {
            Some(sheet) => Some(sheet_anchors(&self.model, sheet)?),
            None => None,
        };
        Ok(Before {
            edit,
            formulas,
            sheet,
            workbook: workbook_anchors(&self.model),
        })
    }

    /// The diffs that let undo bring back what the edit changed, to push
    /// before the edit's own diff: the formulas it rewrote outside the lines
    /// it deleted, and the notes, conditional formats, frozen panes, names
    /// and tables it moved.
    pub(crate) fn restore_diffs(&self, before: Before) -> Result<Vec<Diff>, String> {
        let Before {
            edit,
            formulas,
            sheet,
            workbook,
        } = before;
        let mut diffs = Vec::new();
        let worksheets = &self.model.workbook.worksheets;
        let changed: Vec<SavedFormula> = formulas
            .into_iter()
            .filter(|saved| {
                let Some((sheet, row, column)) = edit.place(saved.sheet, saved.row, saved.column)
                else {
                    return false;
                };
                let now: Option<Cell> = worksheets
                    .get(sheet as usize)
                    .and_then(|worksheet| worksheet.cell(row, column))
                    .map(|cell| cell.into_owned());
                now.as_ref() != Some(&saved.cell)
            })
            .collect();
        if !changed.is_empty() {
            diffs.push(Diff::RestoreFormulas { cells: changed });
        }
        if let (Some(index), Some(anchors)) = (edit.sheet(), sheet) {
            if sheet_anchors(&self.model, index)? != anchors {
                diffs.push(Diff::SetSheetAnchors {
                    sheet: index,
                    old_value: Box::new(anchors.clone()),
                    new_value: Box::new(anchors),
                });
            }
        }
        if workbook_anchors(&self.model) != workbook {
            diffs.push(Diff::SetWorkbookAnchors {
                old_value: Box::new(workbook.clone()),
                new_value: Box::new(workbook),
            });
        }
        Ok(diffs)
    }

    pub(crate) fn set_sheet_anchors(
        &mut self,
        sheet: u32,
        anchors: &SheetAnchors,
    ) -> Result<(), String> {
        let worksheet = self.model.workbook.worksheet_mut(sheet)?;
        worksheet.comments = anchors.comments.clone();
        worksheet.links = anchors.links.clone();
        worksheet.conditional_formatting = anchors.conditional_formatting.clone();
        worksheet.frozen_rows = anchors.frozen_rows;
        worksheet.frozen_columns = anchors.frozen_columns;
        Ok(())
    }

    /// Moves the notes and links of the cells in columns
    /// `first_column..=last_column` from row `from` to row `to` for each
    /// `(from, to)` in `moves`, the way sorting those rows moves them. Notes
    /// and links in other columns, or in rows not listed, stay. It is one
    /// change in the undo history.
    pub fn move_row_anchors(
        &mut self,
        sheet: u32,
        first_column: i32,
        last_column: i32,
        moves: &[(i32, i32)],
    ) -> Result<(), String> {
        let to: HashMap<i32, i32> = moves.iter().copied().collect();
        let columns = first_column..=last_column;
        let old = sheet_anchors(&self.model, sheet)?;
        let mut new = old.clone();
        for comment in &mut new.comments {
            let Some(cell) = parse_reference_a1(&comment.cell_ref.to_uppercase()) else {
                continue;
            };
            if !columns.contains(&cell.column) {
                continue;
            }
            if let (Some(row), Some(column)) = (to.get(&cell.row), number_to_column(cell.column)) {
                comment.cell_ref = format!("{column}{row}");
            }
        }
        new.links = old
            .links
            .iter()
            .map(|(&(row, column), link)| {
                let row = if columns.contains(&column) {
                    to.get(&row).copied().unwrap_or(row)
                } else {
                    row
                };
                ((row, column), link.clone())
            })
            .collect();
        if new == old {
            return Ok(());
        }
        self.set_sheet_anchors(sheet, &new)?;
        self.push_diff_list(vec![Diff::SetSheetAnchors {
            sheet,
            old_value: Box::new(old),
            new_value: Box::new(new),
        }]);
        Ok(())
    }

    pub(crate) fn set_workbook_anchors(&mut self, anchors: &WorkbookAnchors) {
        self.model.workbook.defined_names = anchors.defined_names.clone();
        self.model.workbook.tables = anchors.tables.clone();
        self.model.refresh_names_and_tables();
    }

    pub(crate) fn restore_formulas(&mut self, cells: &[SavedFormula]) -> Result<(), String> {
        self.model.evaluation.dependencies.clear();
        for saved in cells {
            self.model
                .workbook
                .worksheet_mut(saved.sheet)?
                .update_cell(saved.row, saved.column, saved.cell.clone())?;
        }
        Ok(())
    }
}
