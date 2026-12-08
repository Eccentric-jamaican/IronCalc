use std::collections::BTreeSet;

use super::history::{decode_queue, Diff};
use super::UserModel;

/// A block of cells on one sheet, `width` columns from `column` and `height`
/// rows from `row`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct WrittenArea {
    /// The sheet's index when the diff applies.
    pub sheet: u32,
    /// The first row.
    pub row: i32,
    /// The first column.
    pub column: i32,
    /// The number of columns.
    pub width: i32,
    /// The number of rows.
    pub height: i32,
}

/// One row or one column of a sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct WrittenLine {
    /// The sheet's index when the diff applies.
    pub sheet: u32,
    /// The row or column number.
    pub index: i32,
}

/// Everything a list of diffs writes. Applying the list or its inverse
/// (see [UserModel::invert_diffs]) writes the same things, so this is also
/// what an undo of the change writes. Sheets are named by their index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Writes {
    /// Cells whose input or style is written.
    pub cells: Vec<WrittenArea>,
    /// Rows whose height, hidden state or style is written.
    pub rows: Vec<WrittenLine>,
    /// Columns whose width, hidden state or style is written.
    pub columns: Vec<WrittenLine>,
    /// Sheets whose rows or columns are inserted, deleted or moved. Every
    /// cell, row, column and anchor of such a sheet may change place.
    pub moved: BTreeSet<u32>,
    /// Sheets whose notes, links, conditional formats, merged cells, frozen
    /// panes, grid lines or carried pieces (data validation, filters, print
    /// setup, outline levels, drawings) are written. Some diffs write the
    /// whole list.
    pub anchors: BTreeSet<u32>,
    /// Whether the workbook's defined names or tables are written.
    pub names: bool,
    /// Whether sheets are added, deleted, duplicated, renamed, moved,
    /// recoloured, hidden or shown, or the theme, locale, timezone, name or
    /// named styles of the workbook are written.
    pub workbook: bool,
}

impl Writes {
    fn cell(&mut self, sheet: u32, row: i32, column: i32) {
        self.area(sheet, row, column, 1, 1);
    }

    fn area(&mut self, sheet: u32, row: i32, column: i32, width: i32, height: i32) {
        self.cells.push(WrittenArea {
            sheet,
            row,
            column,
            width,
            height,
        });
    }

    fn row(&mut self, sheet: u32, index: i32) {
        self.rows.push(WrittenLine { sheet, index });
    }

    fn column(&mut self, sheet: u32, index: i32) {
        self.columns.push(WrittenLine { sheet, index });
    }

    fn add(&mut self, diff: &Diff) {
        match diff {
            Diff::SetCellValue {
                sheet, row, column, ..
            }
            | Diff::CellClearFormatting {
                sheet, row, column, ..
            }
            | Diff::SetCellStyle {
                sheet, row, column, ..
            }
            | Diff::ApplyNamedStyle {
                sheet, row, column, ..
            } => self.cell(*sheet, *row, *column),
            Diff::SetArrayValue {
                sheet,
                row,
                column,
                width,
                height,
                ..
            }
            | Diff::RangeClearContents {
                sheet,
                row,
                column,
                width,
                height,
                ..
            }
            | Diff::RangeClearAll {
                sheet,
                row,
                column,
                width,
                height,
                ..
            } => self.area(*sheet, *row, *column, *width, *height),
            Diff::SetCellLink {
                sheet, row, column, ..
            } => {
                self.cell(*sheet, *row, *column);
                self.anchors.insert(*sheet);
            }
            Diff::RestoreFormulas { cells } => {
                for saved in cells {
                    self.cell(saved.sheet, saved.row, saved.column);
                }
            }
            Diff::SortRows {
                sheet,
                first_row,
                first_column,
                last_column,
                order,
            } => self.area(
                *sheet,
                *first_row,
                *first_column,
                last_column - first_column + 1,
                order.len() as i32,
            ),
            Diff::SetCarried { .. } => {}
            Diff::SetColumnWidth { sheet, column, .. }
            | Diff::SetColumnHidden { sheet, column, .. }
            | Diff::SetColumnStyle { sheet, column, .. }
            | Diff::DeleteColumnStyle { sheet, column, .. } => self.column(*sheet, *column),
            Diff::SetRowHeight { sheet, row, .. }
            | Diff::SetRowHidden { sheet, row, .. }
            | Diff::SetRowStyle { sheet, row, .. }
            | Diff::DeleteRowStyle { sheet, row, .. } => self.row(*sheet, *row),
            Diff::InsertRows { sheet, .. }
            | Diff::DeleteRows { sheet, .. }
            | Diff::InsertColumns { sheet, .. }
            | Diff::DeleteColumns { sheet, .. }
            | Diff::MoveColumns { sheet, .. }
            | Diff::MoveRows { sheet, .. } => {
                self.moved.insert(*sheet);
            }
            Diff::SetFrozenRowsCount { sheet, .. }
            | Diff::SetFrozenColumnsCount { sheet, .. }
            | Diff::SetShowGridLines { sheet, .. }
            | Diff::AddConditionalFormatting { sheet, .. }
            | Diff::DeleteConditionalFormatting { sheet, .. }
            | Diff::UpdateConditionalFormatting { sheet, .. }
            | Diff::SwapConditionalFormattingPriority { sheet, .. }
            | Diff::SetMergedCells { sheet, .. }
            | Diff::SetSheetAnchors { sheet, .. }
            | Diff::SetSheetCarried { sheet, .. } => {
                self.anchors.insert(*sheet);
            }
            Diff::SetReservedName { sheet, .. } => {
                self.anchors.insert(*sheet);
                self.names = true;
            }
            Diff::CreateDefinedName { .. }
            | Diff::DeleteDefinedName { .. }
            | Diff::UpdateDefinedName { .. }
            | Diff::SetWorkbookAnchors { .. } => self.names = true,
            Diff::DeleteSheet { .. }
            | Diff::NewSheet { .. }
            | Diff::DuplicateSheet { .. }
            | Diff::RenameSheet { .. }
            | Diff::RestoreFormulaTexts { .. }
            | Diff::MoveSheet { .. }
            | Diff::SetSheetColor { .. }
            | Diff::SetSheetState { .. }
            | Diff::SetTheme { .. }
            | Diff::SetLocale { .. }
            | Diff::SetWorkbookName { .. }
            | Diff::SetTimezone { .. }
            | Diff::CreateNamedStyle { .. }
            | Diff::DeleteNamedStyle { .. }
            | Diff::UpdateNamedStyle { .. } => self.workbook = true,
        }
    }

    fn settle(&mut self) {
        self.cells.sort();
        self.cells.dedup();
        self.rows.sort();
        self.rows.dedup();
        self.columns.sort();
        self.columns.dedup();
    }
}

impl UserModel<'_> {
    /// Everything the diffs in a send queue write (see
    /// [flush_send_queue](UserModel::flush_send_queue)), which is also what
    /// applying the queue's inverse writes. A server that keeps one undo
    /// history per person compares these with the writes of later changes
    /// to refuse an undo that would overwrite one of them.
    pub fn written_by(diff_list_str: &[u8]) -> Result<Writes, String> {
        let queue = decode_queue(diff_list_str)?;
        let mut writes = Writes::default();
        for diff in queue.iter().flat_map(|queue_diff| &queue_diff.list) {
            writes.add(diff);
        }
        writes.settle();
        Ok(writes)
    }
}
