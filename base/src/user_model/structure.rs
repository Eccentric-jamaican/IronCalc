#![deny(missing_docs)]

use std::collections::{HashMap, HashSet};

use crate::{
    carried::{BinaryPart, CarriedSheet, CarriedText, SheetPieces, TextPart},
    expressions::types::CellReferenceIndex,
    expressions::utils::{number_to_column, parse_reference_a1},
    structural::Rewritten,
    types::{ArrayKind, Cell, Comment, Dxf, FormulaValue, MergedCell},
    user_model::history::{Diff, SavedFormula, SavedText, SheetAnchors, WorkbookAnchors},
    Model, UserModel,
};

/// What Excel says when an edit would change part of an array.
pub(crate) const PART_OF_AN_ARRAY: &str = "You can't change part of an array.";

/// What Excel says when a sort meets merged cells of different sizes.
pub(crate) const MERGED_CELLS_OF_ONE_SIZE: &str =
    "To do this, all the merged cells need to be the same size.";

/// Why a sort of rows is refused. Its text is Excel's message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortRefusal {
    /// The block holds part of an array, or an array that does not lie in
    /// one row of the block.
    PartOfAnArray,
    /// The block holds merged cells of different sizes, or cells merged with
    /// cells outside it, or the order splits merged cells.
    MergedCellsOfDifferentSizes,
}

impl std::fmt::Display for SortRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            SortRefusal::PartOfAnArray => PART_OF_AN_ARRAY,
            SortRefusal::MergedCellsOfDifferentSizes => MERGED_CELLS_OF_ONE_SIZE,
        })
    }
}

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
    carried: CarriedText,
}

impl Before {
    /// Adds the formula cells the edit wrote again, as they were.
    pub(crate) fn with(mut self, rewritten: Vec<Rewritten>) -> Self {
        self.formulas
            .extend(rewritten.into_iter().map(|cell| SavedFormula {
                sheet: cell.sheet,
                row: cell.row,
                column: cell.column,
                cell: cell.cell,
            }));
        self
    }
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
    /// Takes what inserting or deleting lines may change before it runs, but
    /// the formulas: the edit gives back those it writes again
    /// (`Model::shift_lines`), and `Before::with` adds them.
    pub(crate) fn before_lines(&self, edit: Structural) -> Result<Before, String> {
        let sheet = match edit.sheet() {
            Some(sheet) => Some(sheet_anchors(&self.model, sheet)?),
            None => None,
        };
        Ok(Before {
            edit,
            formulas: Vec::new(),
            sheet,
            workbook: workbook_anchors(&self.model),
            carried: self.model.workbook.carried.text.as_ref().clone(),
        })
    }

    /// Puts on the journal of the next evaluation of changed cells every
    /// cell `diff` writes when applied or undone, as it then stands: a value,
    /// a formula, a cleared range, a formula put back, the cells of rows or
    /// columns brought back. Structural edits keep the journal themselves.
    pub(crate) fn journal_written(&mut self, diff: &Diff) {
        let note = |model: &mut Model, sheet: u32, row: i32, column: i32| {
            model.note_changed(CellReferenceIndex { sheet, row, column });
        };
        match diff {
            Diff::SetCellValue {
                sheet, row, column, ..
            } => note(&mut self.model, *sheet, *row, *column),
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
            } => {
                for r in *row..*row + *height {
                    for c in *column..*column + *width {
                        note(&mut self.model, *sheet, r, c);
                    }
                }
            }
            _ => {}
        }
    }

    /// Puts on the journal every cell of `rows` rows from `row` on and of
    /// `columns` columns from `column` on of `sheet` that holds something:
    /// what undoing a deletion brought back.
    pub(crate) fn journal_lines(
        &mut self,
        sheet: u32,
        rows: Option<(i32, i32)>,
        columns: Option<(i32, i32)>,
    ) {
        let Ok(worksheet) = self.model.workbook.worksheet(sheet) else {
            return;
        };
        let cells: Vec<(i32, i32)> = worksheet
            .sheet_data
            .cells()
            .filter(|(row, column, _)| {
                rows.is_some_and(|(first, count)| (first..first + count).contains(row))
                    || columns.is_some_and(|(first, count)| (first..first + count).contains(column))
            })
            .map(|(row, column, _)| (row, column))
            .collect();
        for (row, column) in cells {
            self.model
                .note_changed(CellReferenceIndex { sheet, row, column });
        }
    }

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
            carried: self.model.workbook.carried.text.as_ref().clone(),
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
            carried,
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
        if *self.model.workbook.carried.text != carried {
            let text = carried.to_diff_text()?;
            diffs.push(Diff::SetCarried {
                old_value: text.clone(),
                new_value: text,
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

    /// Sets the notes of the sheet at index `sheet` to `comments`, as one
    /// change in the undo history.
    pub fn set_comments(&mut self, sheet: u32, comments: Vec<Comment>) -> Result<(), String> {
        let old = sheet_anchors(&self.model, sheet)?;
        let new = SheetAnchors {
            comments,
            ..old.clone()
        };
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

    /// Sets what is carried for the sheet at index `sheet`: its record of the
    /// worksheet pieces IronCalc does not model, and each text part in
    /// `parts`, replaced by what it is given or removed when given `None`.
    /// It is one change in the undo history.
    pub fn set_sheet_carried(
        &mut self,
        sheet: u32,
        record: Option<CarriedSheet>,
        parts: Vec<(String, Option<TextPart>)>,
    ) -> Result<(), String> {
        let sheet_id = self.model.workbook.worksheet(sheet)?.sheet_id;
        if record
            .as_ref()
            .is_some_and(|record| record.sheet_id != sheet_id)
        {
            return Err(format!("the record is not for sheet {sheet_id}"));
        }
        if let Some((path, _)) = parts
            .iter()
            .find(|(path, part)| part.as_ref().is_some_and(|part| part.path != *path))
        {
            return Err(format!("the part given for {path} has another path"));
        }
        let text = &mut self.model.workbook.carried.text;
        let old = text.sheet_pieces(sheet_id, parts.iter().map(|(path, _)| path.as_str()));
        let new = SheetPieces {
            sheet: record,
            parts,
        };
        if new == old {
            return Ok(());
        }
        let (old_value, new_value) = (old.to_diff_text()?, new.to_diff_text()?);
        text.put_sheet_pieces(sheet_id, &new);
        self.push_diff_list(vec![Diff::SetSheetCarried {
            sheet,
            old_value,
            new_value,
        }]);
        Ok(())
    }

    /// Sets one of the names Excel reserves for sheet `sheet`, such as
    /// `_xlnm.Print_Area` or `_xlnm.Print_Titles`, to `formula` as written,
    /// or removes it when `formula` is `None`, as one undo step.
    pub fn set_reserved_name(
        &mut self,
        name: &str,
        sheet: u32,
        formula: Option<&str>,
    ) -> Result<(), String> {
        let (old_value, at) = self.model.put_reserved_name(name, sheet, formula, None)?;
        let new_value = formula.map(str::to_string);
        if old_value == new_value {
            return Ok(());
        }
        self.push_diff_list(vec![Diff::SetReservedName {
            sheet,
            name: name.to_string(),
            at: at as u32,
            old_value,
            new_value,
        }]);
        Ok(())
    }

    /// The index of `dxf` in the workbook's differential formats, adding it
    /// when no equal one is there yet. Like the formats conditional formats
    /// add, it is not part of the undo history: a format nothing points at
    /// changes nothing.
    pub fn differential_format(&mut self, dxf: Dxf) -> u32 {
        let dxfs = &mut self.model.workbook.styles.dxfs;
        match dxfs.iter().position(|kept| *kept == dxf) {
            Some(index) => index as u32,
            None => {
                dxfs.push(dxf);
                (dxfs.len() - 1) as u32
            }
        }
    }

    /// Adds a binary part, such as the bytes of a picture, to what is
    /// carried. It is not part of the undo history: the parts that point at
    /// it are, and a download writes only the parts something points at.
    pub fn add_carried_binary(&mut self, part: BinaryPart) -> Result<(), String> {
        let binaries = &mut self.model.workbook.carried.binaries;
        match binaries.iter().find(|kept| kept.path == part.path) {
            Some(kept) if kept.bytes == part.bytes && kept.content_type == part.content_type => {
                Ok(())
            }
            Some(_) => Err(format!("{} already holds other bytes", part.path)),
            None => {
                binaries.push(part);
                Ok(())
            }
        }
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

    /// Puts rows `first_row..first_row + order.len()` of columns
    /// `first_column..=last_column` in a new order, the way sorting them
    /// does: row `first_row + k` gets what row `order[k]` held, values,
    /// formulas and styles. A formula keeps its relative references, as a
    /// formula copied from its old row does, and a formula elsewhere that
    /// reads these cells keeps reading the same places. An array whose cells
    /// all lie in one row of the block moves whole with its row. The cells go
    /// on the journal of the next evaluation of changed cells, and the sort
    /// is one change in the undo history.
    ///
    /// Fails, changing nothing, when `order` does not list each of those rows
    /// once, when the block holds part of an array, or when its merged cells
    /// differ in size (`UserModel::sort_unit`) or `order` splits one.
    pub fn sort_rows(
        &mut self,
        sheet: u32,
        first_row: i32,
        first_column: i32,
        last_column: i32,
        order: &[i32],
    ) -> Result<(), String> {
        self.permute_rows(sheet, first_row, first_column, last_column, order, false)?;
        self.push_diff_list(vec![Diff::SortRows {
            sheet,
            first_row,
            first_column,
            last_column,
            order: order.to_vec(),
        }]);
        self.evaluate_if_not_paused();
        Ok(())
    }

    /// How many rows of the block `first_row..=last_row` by
    /// `first_column..=last_column` a sort moves together, as Excel sorts:
    /// one, or the height of its merged cells when every cell of the block
    /// lies in a merged range of the same size. Fails, saying why
    /// (`SortRefusal`), when the block holds part of an array, an array that
    /// does not lie in one row of the block, or merged cells of different
    /// sizes, or cells merged with cells outside it. A sheet that does not
    /// exist is left to `sort_rows` to report.
    pub fn sort_unit(
        &self,
        sheet: u32,
        first_row: i32,
        last_row: i32,
        first_column: i32,
        last_column: i32,
    ) -> Result<i32, SortRefusal> {
        let Ok(worksheet) = self.model.workbook.worksheet(sheet) else {
            return Ok(1);
        };
        let inside = |row: i32, column: i32| {
            (first_row..=last_row).contains(&row) && (first_column..=last_column).contains(&column)
        };
        for row in first_row..=last_row {
            for column in first_column..=last_column {
                let whole = match worksheet.cell(row, column).as_deref() {
                    Some(Cell::ArrayFormula {
                        r: (width, height), ..
                    }) => *height == 1 && inside(row, column + width - 1),
                    Some(Cell::SpillCell { a, .. }) => {
                        a.0 == row
                            && inside(a.0, a.1)
                            && matches!(
                                worksheet.cell(a.0, a.1).as_deref(),
                                Some(Cell::ArrayFormula { r: (width, 1), .. })
                                    if inside(a.0, a.1 + width - 1)
                            )
                    }
                    _ => true,
                };
                if !whole {
                    return Err(SortRefusal::PartOfAnArray);
                }
            }
        }
        let merged: Vec<&MergedCell> = worksheet
            .merged_cells
            .iter()
            .filter(|merged| {
                merged.row <= last_row
                    && merged.last_row() >= first_row
                    && merged.column <= last_column
                    && merged.last_column() >= first_column
            })
            .collect();
        let Some(first) = merged.first() else {
            return Ok(1);
        };
        let (width, height) = (first.width, first.height);
        let tiled = merged.iter().all(|merged| {
            merged.width == width
                && merged.height == height
                && inside(merged.row, merged.column)
                && inside(merged.last_row(), merged.last_column())
                && (merged.row - first_row) % height == 0
                && (merged.column - first_column) % width == 0
        }) && merged.len() as i64 * i64::from(width) * i64::from(height)
            == i64::from(last_row - first_row + 1) * i64::from(last_column - first_column + 1);
        if !tiled {
            return Err(SortRefusal::MergedCellsOfDifferentSizes);
        }
        Ok(height)
    }

    /// The order that undoes `order`, a sort of the rows from `first_row`.
    pub(crate) fn unsorted(first_row: i32, order: &[i32]) -> Vec<i32> {
        let mut back = vec![first_row; order.len()];
        for (offset, from) in order.iter().enumerate() {
            if let Some(slot) = back.get_mut((from - first_row) as usize) {
                *slot = first_row + offset as i32;
            }
        }
        back
    }

    /// Moves the cells of a sort of rows (`UserModel::sort_rows`) without
    /// recording it. When undo or redo `replay` a sort, an array may have
    /// spilled into the rows since: its spill cells count as empty, so a row
    /// moved onto one takes its place, and the array runs again in the next
    /// evaluation, as it does when undo writes a cell back over its spill. So
    /// does a dynamic array in the rows whose spill reaches out of its row
    /// since: its spill cells go, and it spills again where its row lands.
    pub(crate) fn permute_rows(
        &mut self,
        sheet: u32,
        first_row: i32,
        first_column: i32,
        last_column: i32,
        order: &[i32],
        replay: bool,
    ) -> Result<(), String> {
        let last_row = first_row + order.len() as i32 - 1;
        let mut listed = order.to_vec();
        listed.sort_unstable();
        let every_row_once = listed
            .iter()
            .enumerate()
            .all(|(offset, row)| *row == first_row + offset as i32);
        if order.is_empty() || !every_row_once || first_column > last_column {
            return Err("The order must list each row of the block once".to_string());
        }
        let mut cleared: Vec<(i32, i32)> = Vec::new();
        if replay {
            let worksheet = self.model.workbook.worksheet(sheet)?;
            for row in first_row..=last_row {
                for column in first_column..=last_column {
                    if matches!(
                        worksheet.cell(row, column).as_deref(),
                        Some(Cell::ArrayFormula { kind: ArrayKind::Cse, r: (width, height), .. })
                            if *height != 1 || column + width - 1 > last_column
                    ) {
                        return Err(PART_OF_AN_ARRAY.to_string());
                    }
                }
            }
            cleared = self.spills_leaving_their_row(
                sheet,
                first_row,
                last_row,
                first_column,
                last_column,
            )?;
        } else {
            let unit = self
                .sort_unit(sheet, first_row, last_row, first_column, last_column)
                .map_err(|refusal| refusal.to_string())?;
            let whole_units = order.chunks(unit as usize).all(|rows| {
                (rows[0] - first_row) % unit == 0
                    && rows
                        .iter()
                        .enumerate()
                        .all(|(step, row)| *row == rows[0] + step as i32)
            });
            if !whole_units {
                return Err(MERGED_CELLS_OF_ONE_SIZE.to_string());
            }
        }
        let worksheet = self.model.workbook.worksheet_mut(sheet)?;
        for &(row, column) in &cleared {
            worksheet.remove_cell(row, column)?;
        }
        let mut old: Vec<Vec<Option<Cell>>> = Vec::with_capacity(order.len());
        for (to, from) in (first_row..=last_row).zip(order) {
            let mut line = Vec::new();
            for column in first_column..=last_column {
                let cell = match worksheet.cell(*from, column).map(|cell| cell.into_owned()) {
                    Some(Cell::SpillCell { a, s, v })
                        if a.0 == *from && (first_column..=last_column).contains(&a.1) =>
                    {
                        Some(Cell::SpillCell { a: (to, a.1), s, v })
                    }
                    Some(Cell::SpillCell { .. }) => None,
                    cell => cell,
                };
                line.push(cell);
            }
            old.push(line);
        }
        for (row, line) in (first_row..=last_row).zip(old) {
            for (column, cell) in (first_column..=last_column).zip(line) {
                let spilled = matches!(
                    worksheet.cell(row, column).as_deref(),
                    Some(Cell::SpillCell { a, .. }) if a.0 != row || !(first_column..=last_column).contains(&a.1)
                );
                match cell {
                    Some(cell) => worksheet.update_cell(row, column, cell)?,
                    None if spilled => {}
                    None => worksheet.remove_cell(row, column)?,
                }
            }
        }
        for row in first_row..=last_row {
            for column in first_column..=last_column {
                self.model
                    .note_changed(CellReferenceIndex { sheet, row, column });
            }
        }
        for (row, column) in cleared {
            self.model
                .note_changed(CellReferenceIndex { sheet, row, column });
        }
        Ok(())
    }

    /// The spill cells of the dynamic arrays in the block whose spill no
    /// longer lies in their row of it, which a replayed sort removes.
    fn spills_leaving_their_row(
        &self,
        sheet: u32,
        first_row: i32,
        last_row: i32,
        first_column: i32,
        last_column: i32,
    ) -> Result<Vec<(i32, i32)>, String> {
        let worksheet = self.model.workbook.worksheet(sheet)?;
        let mut cells = Vec::new();
        for row in first_row..=last_row {
            for column in first_column..=last_column {
                let Some(Cell::ArrayFormula {
                    kind: ArrayKind::Dynamic,
                    r: (width, height),
                    ..
                }) = worksheet.cell(row, column).as_deref().cloned()
                else {
                    continue;
                };
                if height == 1 && column + width - 1 <= last_column {
                    continue;
                }
                for r in row..row + height {
                    for c in column..column + width {
                        if matches!(
                            worksheet.cell(r, c).as_deref(),
                            Some(Cell::SpillCell { a, .. }) if *a == (row, column)
                        ) {
                            cells.push((r, c));
                        }
                    }
                }
            }
        }
        Ok(cells)
    }

    pub(crate) fn set_workbook_anchors(&mut self, anchors: &WorkbookAnchors) {
        if self.model.workbook.tables != anchors.tables {
            self.model.evaluation.dependencies.clear();
        }
        let changed: HashSet<String> =
            self.model
                .workbook
                .defined_names
                .iter()
                .chain(&anchors.defined_names)
                .filter(|name| {
                    let before =
                        self.model.workbook.defined_names.iter().find(|other| {
                            other.name == name.name && other.sheet_id == name.sheet_id
                        });
                    let after = anchors
                        .defined_names
                        .iter()
                        .find(|other| other.name == name.name && other.sheet_id == name.sheet_id);
                    before != after
                })
                .map(|name| name.name.to_uppercase())
                .collect();
        let keys = |names: &[crate::types::DefinedName]| -> HashSet<(String, Option<u32>)> {
            names
                .iter()
                .map(|name| (name.name.to_uppercase(), name.sheet_id))
                .collect()
        };
        let names_come_or_go =
            keys(&self.model.workbook.defined_names) != keys(&anchors.defined_names);
        self.model.workbook.defined_names = anchors.defined_names.clone();
        self.model.workbook.tables = anchors.tables.clone();
        if names_come_or_go {
            self.model.parse_again();
        } else {
            self.model.refresh_names_and_tables();
        }
        self.model.note_formulas_using(&changed);
    }

    /// Puts back shared formulas as a sheet rename found them, and puts the
    /// cells that use them on the journal of the next evaluation of changed
    /// cells.
    pub(crate) fn restore_formula_texts(&mut self, texts: &[SavedText]) -> Result<(), String> {
        let mut restored: HashSet<(u32, i32)> = HashSet::new();
        for saved in texts {
            let worksheet = self.model.workbook.worksheet_mut(saved.sheet)?;
            let Some(text) = worksheet.shared_formulas.get_mut(saved.index as usize) else {
                return Err(format!(
                    "No formula {} on sheet {}",
                    saved.index, saved.sheet
                ));
            };
            if *text != saved.text {
                text.clone_from(&saved.text);
                restored.insert((saved.sheet, saved.index));
            }
        }
        if restored.is_empty() {
            return Ok(());
        }
        self.model.parse_again();
        let mut cells = Vec::new();
        for (sheet, worksheet) in self.model.workbook.worksheets.iter().enumerate() {
            if !restored.iter().any(|(on, _)| *on == sheet as u32) {
                continue;
            }
            for (row, column, cell) in worksheet.sheet_data.cells() {
                if let Some(f) = cell.get_formula() {
                    if restored.contains(&(sheet as u32, f)) {
                        cells.push(CellReferenceIndex {
                            sheet: sheet as u32,
                            row,
                            column,
                        });
                    }
                }
            }
        }
        for cell in cells {
            self.model.note_changed(cell);
        }
        Ok(())
    }

    /// Puts back formula cells as a structural edit found them. A cell that
    /// holds the same formula in the same style already stays as it is: the
    /// opposite edit wrote it back, and its value is the current one. An
    /// array there now gives up its spill, and an array put back spills
    /// again from nothing when it next runs: the size it had is history, and
    /// every spill cell has to lie within the size its anchor keeps, or
    /// nothing would ever clear it.
    pub(crate) fn restore_formulas(&mut self, cells: &[SavedFormula]) -> Result<(), String> {
        for saved in cells {
            let same_formula = match (
                self.model
                    .workbook
                    .worksheet(saved.sheet)?
                    .cell(saved.row, saved.column)
                    .as_deref(),
                &saved.cell,
            ) {
                (
                    Some(Cell::CellFormula { f, s, .. }),
                    Cell::CellFormula {
                        f: was, s: style, ..
                    },
                ) => f == was && s == style,
                (
                    Some(Cell::ArrayFormula { f, s, kind, .. }),
                    Cell::ArrayFormula {
                        f: was,
                        s: style,
                        kind: was_kind,
                        ..
                    },
                ) => f == was && s == style && kind == was_kind,
                _ => false,
            };
            if same_formula {
                continue;
            }
            for (row, column) in self
                .model
                .clear_own_spill(saved.sheet, saved.row, saved.column)?
            {
                self.model.note_changed(CellReferenceIndex {
                    sheet: saved.sheet,
                    row,
                    column,
                });
            }
            let mut cell = saved.cell.clone();
            if let Cell::ArrayFormula {
                r,
                v,
                kind: ArrayKind::Dynamic,
                ..
            } = &mut cell
            {
                *r = (1, 1);
                *v = FormulaValue::Unevaluated;
            }
            self.model
                .workbook
                .worksheet_mut(saved.sheet)?
                .update_cell(saved.row, saved.column, cell)?;
            self.model.note_changed(CellReferenceIndex {
                sheet: saved.sheet,
                row: saved.row,
                column: saved.column,
            });
        }
        Ok(())
    }
}
