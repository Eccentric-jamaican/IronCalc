#![deny(missing_docs)]

use crate::{
    carried::{CarriedText, SheetPieces},
    cf_types::ConditionalFormatting,
    constants::COLUMN_WIDTH_FACTOR,
    expressions::types::Area,
    types::{ArrayKind, Cell},
    UserModel,
};

use crate::user_model::common::selected_sheet_after_move;
use crate::user_model::history::{Diff, DiffList};

fn rule_position(rules: &[ConditionalFormatting], id: &str, index: u32) -> Option<usize> {
    if id.is_empty() {
        let at = index as usize;
        return (at < rules.len()).then_some(at);
    }
    rules.iter().position(|rule| rule.id == id)
}

impl<'a> UserModel<'a> {
    pub(super) fn apply_undo_diff_list(&mut self, diff_list: &DiffList) -> Result<(), String> {
        let mut needs_evaluation = false;
        for diff in diff_list.iter().rev() {
            match diff {
                Diff::SetCellValue {
                    sheet,
                    row,
                    column,
                    new_value: _,
                    old_value,
                } => {
                    needs_evaluation = true;
                    // If the current cell is a dynamic ArrayFormula anchor, its
                    // spill cells are not tracked in the diff (they are created
                    // as a side-effect of evaluate()). Clear them now so that
                    // after undo evaluate() re-spills into a clean area.
                    let spill_dims = self
                        .model
                        .workbook
                        .worksheet(*sheet)
                        .ok()
                        .and_then(|ws| ws.cell(*row, *column))
                        .and_then(|cell| match &*cell {
                            Cell::ArrayFormula {
                                kind: ArrayKind::Dynamic,
                                r,
                                ..
                            } => Some(*r),
                            _ => None,
                        });
                    if let Some((w, h)) = spill_dims {
                        let ws = self.model.workbook.worksheet_mut(*sheet)?;
                        for r in *row..*row + h {
                            for c in *column..*column + w {
                                if r == *row && c == *column {
                                    continue;
                                }
                                if matches!(ws.cell(r, c).as_deref(), Some(Cell::SpillCell { a, .. }) if *a == (*row, *column))
                                {
                                    let _ = ws.cell_clear_contents(r, c);
                                }
                            }
                        }
                    }
                    match *old_value.clone() {
                        Some(value) => {
                            self.model
                                .workbook
                                .worksheet_mut(*sheet)?
                                .update_cell(*row, *column, value)?;
                        }
                        None => {
                            if spill_dims.is_some() {
                                // The spill cells were already cleared above; only
                                // the anchor itself remains.  range_clear_all would
                                // re-expand to the full spill range and erase cells
                                // that were just restored by earlier diffs in this
                                // same undo operation (e.g. the cut source that
                                // overlaps the paste target's spill area).
                                let _ = self
                                    .model
                                    .workbook
                                    .worksheet_mut(*sheet)?
                                    .cell_clear_contents(*row, *column);
                            } else {
                                self.model
                                    .workbook
                                    .worksheet_mut(*sheet)?
                                    .cell_clear_contents(*row, *column)?;
                            }
                        }
                    }
                }
                Diff::SetArrayValue {
                    sheet,
                    row,
                    column,
                    width,
                    height,
                    new_value: _,
                    old_values,
                } => {
                    needs_evaluation = true;
                    // Clear all cells in the array formula range (anchor + spill cells).
                    let ws = self.model.workbook.worksheet_mut(*sheet)?;
                    for r in *row..*row + *height {
                        for c in *column..*column + *width {
                            let _ = ws.cell_clear_contents(r, c);
                        }
                    }
                    // Restore all cells that existed before the array formula was placed.
                    for (ri, row_vals) in old_values.iter().enumerate() {
                        for (ci, cell) in row_vals.iter().enumerate() {
                            if let Some(cell) = cell {
                                let r = *row + ri as i32;
                                let c = *column + ci as i32;
                                self.model.workbook.worksheet_mut(*sheet)?.update_cell(
                                    r,
                                    c,
                                    cell.clone(),
                                )?;
                            }
                        }
                    }
                }
                Diff::SetColumnWidth {
                    sheet,
                    column,
                    new_value: _,
                    old_value,
                } => self.model.set_column_width(*sheet, *column, *old_value)?,
                Diff::SetColumnHidden {
                    sheet,
                    column,
                    new_value: _,
                    old_value,
                } => {
                    self.model.set_column_hidden(*sheet, *column, *old_value)?;
                }
                Diff::SetRowHidden {
                    sheet,
                    row,
                    new_value: _,
                    old_value,
                } => {
                    self.model.set_row_hidden(*sheet, *row, *old_value)?;
                }
                Diff::SetRowHeight {
                    sheet,
                    row,
                    new_value: _,
                    old_value,
                } => self.model.set_row_height(*sheet, *row, *old_value)?,
                Diff::RangeClearContents {
                    sheet,
                    row,
                    column,
                    width,
                    height,
                    old_value,
                } => {
                    needs_evaluation = true;
                    for r in *row..*row + *height {
                        for c in *column..*column + *width {
                            let row_index = (r - *row) as usize;
                            let col_index = (c - *column) as usize;
                            if let Some(value) = old_value[row_index][col_index].clone() {
                                self.model
                                    .workbook
                                    .worksheet_mut(*sheet)?
                                    .update_cell(r, c, value)?;
                            }
                        }
                    }
                }
                Diff::RangeClearAll {
                    sheet,
                    row,
                    column,
                    width,
                    height,
                    old_value,
                    old_style,
                } => {
                    needs_evaluation = true;
                    for r in *row..*row + *height {
                        for c in *column..*column + *width {
                            let row_index = (r - *row) as usize;
                            let col_index = (c - *column) as usize;
                            if let Some(value) = old_value[row_index][col_index].clone() {
                                self.model
                                    .workbook
                                    .worksheet_mut(*sheet)?
                                    .update_cell(r, c, value)?;
                                let style = &old_style[row_index][col_index];
                                self.model.set_cell_style(*sheet, r, c, style)?;
                            }
                        }
                    }
                }
                Diff::SetCellStyle {
                    sheet,
                    row,
                    column,
                    old_value,
                    new_value: _,
                }
                | Diff::ApplyNamedStyle {
                    sheet,
                    row,
                    column,
                    old_value,
                    name: _,
                } => {
                    if let Some(old_style) = old_value.as_ref() {
                        self.model
                            .set_cell_style(*sheet, *row, *column, old_style)?;
                    } else {
                        // The cell had no explicit style before this operation.
                        // If it still holds formula/value content, only reset the style
                        // index — never touch content, and never call range_clear_all
                        // (which would expand across a dynamic spill range).
                        // If it is truly empty, remove it from sheet_data so that
                        // row/column styles are inherited again.
                        // A link is part of the cell too: it was not in this diff, so
                        // undoing the style must not clear it.
                        let has_content = self
                            .model
                            .workbook
                            .worksheet(*sheet)
                            .ok()
                            .map(|ws| {
                                ws.links.contains_key(&(*row, *column))
                                    || ws
                                        .cell(*row, *column)
                                        .is_some_and(|c| !matches!(*c, Cell::EmptyCell { .. }))
                            })
                            .unwrap_or(false);
                        if has_content {
                            // Give the cell the style it inherits from its row or column,
                            // which is the workbook's default style when there is none.
                            let worksheet = self.model.workbook.worksheet(*sheet)?;
                            let row_style = worksheet
                                .rows
                                .iter()
                                .find(|r| r.r == *row && r.custom_format)
                                .map(|r| r.s);
                            let inherited = match row_style {
                                Some(style) => style,
                                None => worksheet.get_column_style(*column)?.unwrap_or(0),
                            };
                            self.model
                                .workbook
                                .worksheet_mut(*sheet)?
                                .set_cell_style(*row, *column, inherited)?;
                        } else {
                            let area = Area {
                                sheet: *sheet,
                                row: *row,
                                column: *column,
                                width: 1,
                                height: 1,
                            };
                            self.model.range_clear_all(&area)?;
                        }
                    }
                }
                Diff::InsertRows { sheet, row, count } => {
                    self.model.delete_rows(*sheet, *row, *count)?;
                    needs_evaluation = true;
                }
                Diff::DeleteRows {
                    sheet,
                    row,
                    count: _,
                    old_data,
                } => {
                    needs_evaluation = true;
                    self.model
                        .insert_rows(*sheet, *row, old_data.len() as i32)?;
                    let worksheet = self.model.workbook.worksheet_mut(*sheet)?;
                    for (i, row_data) in old_data.iter().enumerate() {
                        let r = *row + i as i32;
                        if let Some(row_style) = row_data.row.clone() {
                            worksheet.rows.push(row_style);
                        }
                        worksheet.sheet_data.set_row(r, row_data.data.clone());
                    }
                }
                Diff::InsertColumns {
                    sheet,
                    column,
                    count,
                } => {
                    self.model.delete_columns(*sheet, *column, *count)?;
                    needs_evaluation = true;
                }
                Diff::DeleteColumns {
                    sheet,
                    column,
                    count: _,
                    old_data,
                } => {
                    needs_evaluation = true;
                    self.model
                        .insert_columns(*sheet, *column, old_data.len() as i32)?;
                    let worksheet = self.model.workbook.worksheet_mut(*sheet)?;
                    for (i, col_data) in old_data.iter().enumerate() {
                        let c = *column + i as i32;
                        for (row, cell) in &col_data.data {
                            worksheet.update_cell(*row, c, cell.clone())?;
                        }
                        if let Some(col) = &col_data.column {
                            let width = col.width * COLUMN_WIDTH_FACTOR;
                            let style = col.style;
                            let hidden = col.hidden;
                            worksheet.set_column_width_and_style(c, width, hidden, style)?;
                        }
                    }
                }
                Diff::SetFrozenRowsCount {
                    sheet,
                    new_value: _,
                    old_value,
                } => self.model.set_frozen_rows(*sheet, *old_value)?,
                Diff::SetFrozenColumnsCount {
                    sheet,
                    new_value: _,
                    old_value,
                } => self.model.set_frozen_columns(*sheet, *old_value)?,
                Diff::NewSheet { index, name: _ } => {
                    needs_evaluation = true;
                    let sheet_id = self.model.workbook.worksheet(*index)?.sheet_id;
                    self.model.remove_added_sheet_unevaluated(*index)?;
                    self.model.forget_kept_sheet(sheet_id);
                    if *index > 0 {
                        self.set_selected_sheet(*index - 1)?;
                    }
                }
                Diff::DuplicateSheet {
                    source_index,
                    new_index,
                } => {
                    needs_evaluation = true;
                    // Remove the defined names that the duplication created
                    // (they are scoped to the copy's sheet_id) before dropping
                    // the worksheet itself.
                    let new_sheet_id = self.model.workbook.worksheet(*new_index)?.sheet_id;
                    self.model
                        .workbook
                        .defined_names
                        .retain(|dn| dn.sheet_id != Some(new_sheet_id));
                    self.model.remove_added_sheet_unevaluated(*new_index)?;
                    self.set_selected_sheet(*source_index)?;
                }
                Diff::RenameSheet {
                    index,
                    old_value,
                    new_value: _,
                } => {
                    needs_evaluation = true;
                    self.model.rename_sheet_unevaluated(*index, old_value)?;
                }
                Diff::MoveSheet {
                    sheet_index,
                    new_index,
                } => {
                    needs_evaluation = true;
                    let selected = self.get_selected_sheet();
                    self.model
                        .move_sheet_unevaluated(*new_index, *sheet_index)?;
                    self.set_selected_sheet(selected_sheet_after_move(
                        selected,
                        *new_index,
                        *sheet_index,
                    ))?;
                }
                Diff::SetSheetColor {
                    index,
                    old_value,
                    new_value: _,
                } => {
                    self.model.set_sheet_color(*index, old_value)?;
                }
                Diff::SetShowGridLines {
                    sheet,
                    old_value,
                    new_value: _,
                } => {
                    self.model.set_show_grid_lines(*sheet, *old_value)?;
                }
                Diff::SetTheme {
                    old_value,
                    new_value: _,
                } => {
                    self.model.workbook.theme = *old_value.clone();
                }
                Diff::CreateDefinedName {
                    name,
                    scope,
                    value: _,
                } => {
                    self.model.delete_defined_name(name, *scope)?;
                }
                Diff::DeleteDefinedName {
                    name,
                    scope,
                    old_value,
                } => {
                    self.model.new_defined_name(name, *scope, old_value)?;
                }
                Diff::UpdateDefinedName {
                    name,
                    scope,
                    old_formula,
                    new_name,
                    new_scope,
                    new_formula: _,
                } => {
                    self.model.update_defined_name(
                        new_name,
                        *new_scope,
                        name,
                        *scope,
                        old_formula,
                    )?;
                }
                Diff::SetSheetState {
                    index,
                    old_value,
                    new_value: _,
                } => self.model.set_sheet_state(*index, old_value.clone())?,
                Diff::CellClearFormatting {
                    sheet,
                    row,
                    column,
                    old_style,
                } => {
                    if let Some(value) = old_style.as_ref() {
                        self.model.set_cell_style(*sheet, *row, *column, value)?;
                    } else {
                        let area = Area {
                            sheet: *sheet,
                            row: *row,
                            column: *column,
                            width: 1,
                            height: 1,
                        };
                        self.model.range_clear_all(&area)?;
                    }
                }
                Diff::DeleteSheet { sheet, old_data } => {
                    needs_evaluation = true;
                    let sheet_name = &old_data.name.clone();
                    let sheet_index = *sheet;
                    let sheet_id = old_data.sheet_id;
                    let kept = self.model.take_kept_sheet(sheet_id, sheet_index);
                    self.model
                        .insert_sheet_unevaluated(sheet_name, sheet_index, Some(sheet_id))?;
                    *self.model.workbook.worksheet_mut(*sheet)? = (**old_data).clone();
                    self.model.sheet_filled(*sheet, kept);

                    self.set_selected_sheet(sheet_index)?;
                }
                Diff::SetColumnStyle {
                    sheet,
                    column,
                    old_value,
                    new_value: _,
                } => match old_value.as_ref() {
                    Some(s) => self.model.set_column_style(*sheet, *column, s)?,
                    None => {
                        self.model.delete_column_style(*sheet, *column)?;
                    }
                },
                Diff::SetRowStyle {
                    sheet,
                    row,
                    old_value,
                    new_value: _,
                } => {
                    if let Some(s) = old_value.as_ref() {
                        self.model.set_row_style(*sheet, *row, s)?;
                    } else {
                        self.model.delete_row_style(*sheet, *row)?;
                    }
                }
                Diff::DeleteColumnStyle {
                    sheet,
                    column,
                    old_value,
                } => {
                    if let Some(s) = old_value.as_ref() {
                        self.model.set_column_style(*sheet, *column, s)?;
                    } else {
                        self.model.delete_column_style(*sheet, *column)?;
                    }
                }
                Diff::DeleteRowStyle {
                    sheet,
                    row,
                    old_value,
                } => {
                    if let Some(s) = old_value.as_ref() {
                        self.model.set_row_style(*sheet, *row, s)?;
                    } else {
                        self.model.delete_row_style(*sheet, *row)?;
                    }
                }
                Diff::MoveColumns {
                    sheet,
                    column,
                    column_count,
                    delta,
                } => {
                    self.model.move_columns_action(
                        *sheet,
                        *column + *delta,
                        *column_count,
                        -*delta,
                    )?;
                    needs_evaluation = true;
                }
                Diff::MoveRows {
                    sheet,
                    row,
                    row_count,
                    delta,
                } => {
                    self.model
                        .move_rows_action(*sheet, *row + *delta, *row_count, -*delta)?;
                    needs_evaluation = true;
                }
                Diff::SetLocale {
                    old_value,
                    new_value: _,
                } => {
                    self.model.set_locale(old_value)?;
                }
                Diff::SetTimezone {
                    old_value,
                    new_value: _,
                } => {
                    self.model.set_timezone(old_value)?;
                }
                Diff::SetWorkbookName {
                    old_value,
                    new_value: _,
                } => {
                    self.model.workbook.name = old_value.clone();
                }
                Diff::CreateNamedStyle {
                    name,
                    style: _,
                    includes: _,
                } => {
                    self.model.workbook.styles.delete_named_style_entry(name)?;
                }
                Diff::DeleteNamedStyle { name, old_xf_id } => {
                    self.model
                        .workbook
                        .styles
                        .add_named_cell_style(name, *old_xf_id)?;
                }
                Diff::UpdateNamedStyle {
                    name,
                    new_name,
                    old_style,
                    new_style: _,
                    old_includes,
                    new_includes: _,
                } => {
                    self.model
                        .update_named_style(new_name, name, old_style, *old_includes)?;
                }
                Diff::AddConditionalFormatting {
                    sheet, priority, ..
                } => {
                    let ws = self.model.workbook.worksheet_mut(*sheet)?;
                    if let Some(pos) = ws
                        .conditional_formatting
                        .iter()
                        .position(|cf| cf.priority == *priority)
                    {
                        ws.conditional_formatting.remove(pos);
                    }
                    needs_evaluation = true;
                }
                Diff::DeleteConditionalFormatting {
                    sheet,
                    index,
                    old_range,
                    old_rule,
                    old_priority,
                    id,
                } => {
                    let held = self
                        .model
                        .workbook
                        .worksheet(*sheet)?
                        .conditional_formatting
                        .len();
                    self.model.insert_conditional_formatting_at(
                        *sheet,
                        (*index as usize).min(held),
                        ConditionalFormatting {
                            range: old_range.clone(),
                            cf_rule: *old_rule.clone(),
                            priority: *old_priority,
                            id: id.clone(),
                        },
                    )?;
                    needs_evaluation = true;
                }
                Diff::UpdateConditionalFormatting {
                    sheet,
                    index,
                    old_range,
                    old_rule,
                    old_priority,
                    id,
                    ..
                } => {
                    let ws = self.model.workbook.worksheet_mut(*sheet)?;
                    if let Some(i) = rule_position(&ws.conditional_formatting, id, *index) {
                        ws.conditional_formatting[i] = ConditionalFormatting {
                            range: old_range.clone(),
                            cf_rule: *old_rule.clone(),
                            priority: *old_priority,
                            id: ws.conditional_formatting[i].id.clone(),
                        };
                    }
                    needs_evaluation = true;
                }
                Diff::SwapConditionalFormattingPriority {
                    sheet,
                    index_a,
                    index_b,
                    priority_a,
                    priority_b,
                    id_a,
                    id_b,
                } => {
                    // Undo: restore each rule's original priority.
                    let ws = self.model.workbook.worksheet_mut(*sheet)?;
                    if let Some(at) = rule_position(&ws.conditional_formatting, id_a, *index_a) {
                        ws.conditional_formatting[at].priority = *priority_a;
                    }
                    if let Some(at) = rule_position(&ws.conditional_formatting, id_b, *index_b) {
                        ws.conditional_formatting[at].priority = *priority_b;
                    }
                    needs_evaluation = true;
                }
                Diff::SetCellLink {
                    sheet,
                    row,
                    column,
                    old_value,
                    new_value: _,
                } => match old_value.as_ref() {
                    Some(link) => self
                        .model
                        .set_cell_link(*sheet, *row, *column, link.clone())?,
                    None => self.model.delete_cell_link(*sheet, *row, *column)?,
                },
                Diff::SetMergedCells {
                    sheet,
                    old_value,
                    new_value: _,
                } => {
                    // Merged cells block spilling, so a change can affect results
                    needs_evaluation = true;
                    self.model.workbook.worksheet_mut(*sheet)?.merged_cells = old_value.clone();
                }
                Diff::SetSheetAnchors {
                    sheet,
                    old_value,
                    new_value: _,
                } => {
                    needs_evaluation = true;
                    self.set_sheet_anchors(*sheet, old_value)?;
                }
                Diff::SetWorkbookAnchors {
                    old_value,
                    new_value: _,
                } => {
                    needs_evaluation = true;
                    self.set_workbook_anchors(old_value);
                }
                Diff::RestoreFormulas { cells } => {
                    needs_evaluation = true;
                    self.restore_formulas(cells)?;
                }
                Diff::RestoreFormulaTexts { texts } => {
                    needs_evaluation = true;
                    self.restore_formula_texts(texts)?;
                }
                Diff::SortRows {
                    sheet,
                    first_row,
                    first_column,
                    last_column,
                    order,
                } => {
                    needs_evaluation = true;
                    self.permute_rows(
                        *sheet,
                        *first_row,
                        *first_column,
                        *last_column,
                        &Self::unsorted(*first_row, order),
                        true,
                    )?;
                }
                Diff::SetCarried {
                    old_value,
                    new_value: _,
                } => {
                    self.model.workbook.carried.text = CarriedText::from_diff_text(old_value)?;
                }
                Diff::SetSheetCarried {
                    sheet,
                    old_value,
                    new_value: _,
                } => {
                    let sheet_id = self.model.workbook.worksheet(*sheet)?.sheet_id;
                    let pieces = SheetPieces::from_diff_text(old_value)?;
                    self.model
                        .workbook
                        .carried
                        .text
                        .put_sheet_pieces(sheet_id, &pieces);
                }
                Diff::SetReservedName {
                    sheet,
                    name,
                    at,
                    old_value,
                    new_value: _,
                } => {
                    self.model.put_reserved_name(
                        name,
                        *sheet,
                        old_value.as_deref(),
                        Some(*at as usize),
                    )?;
                }
            }
            match diff {
                Diff::DeleteRows {
                    sheet,
                    row,
                    old_data,
                    ..
                } => self.journal_lines(*sheet, Some((*row, old_data.len() as i32)), None),
                Diff::DeleteColumns {
                    sheet,
                    column,
                    old_data,
                    ..
                } => self.journal_lines(*sheet, None, Some((*column, old_data.len() as i32))),
                _ => self.journal_written(diff),
            }
        }
        if needs_evaluation {
            self.evaluate_if_not_paused();
        }
        Ok(())
    }

    /// Applies diff list
    pub(super) fn apply_diff_list(&mut self, diff_list: &DiffList) -> Result<(), String> {
        let mut needs_evaluation = false;
        for diff in diff_list {
            match diff {
                Diff::SetCellValue {
                    sheet,
                    row,
                    column,
                    new_value,
                    old_value: _,
                } => {
                    needs_evaluation = true;
                    self.model
                        .set_user_input(*sheet, *row, *column, new_value.to_string())?;
                }
                Diff::SetArrayValue {
                    sheet,
                    row,
                    column,
                    width,
                    height,
                    new_value,
                    old_values: _,
                } => {
                    needs_evaluation = true;
                    self.model.set_user_array_formula(
                        *sheet, *row, *column, *width, *height, new_value,
                    )?;
                }
                Diff::SetColumnWidth {
                    sheet,
                    column,
                    new_value,
                    old_value: _,
                } => {
                    self.model.set_column_width(*sheet, *column, *new_value)?;
                }
                Diff::SetColumnHidden {
                    sheet,
                    column,
                    new_value,
                    old_value: _,
                } => {
                    self.model.set_column_hidden(*sheet, *column, *new_value)?;
                }
                Diff::SetRowHidden {
                    sheet,
                    row,
                    new_value,
                    old_value: _,
                } => {
                    self.model.set_row_hidden(*sheet, *row, *new_value)?;
                }
                Diff::SetRowHeight {
                    sheet,
                    row,
                    new_value,
                    old_value: _,
                } => {
                    self.model.set_row_height(*sheet, *row, *new_value)?;
                }
                Diff::RangeClearContents {
                    sheet,
                    row,
                    column,
                    width,
                    height,
                    old_value: _,
                } => {
                    let area = Area {
                        sheet: *sheet,
                        row: *row,
                        column: *column,
                        width: *width,
                        height: *height,
                    };
                    self.model.range_clear_contents(&area)?;
                    needs_evaluation = true;
                }
                Diff::RangeClearAll {
                    sheet,
                    row,
                    column,
                    width,
                    height,
                    old_value: _,
                    old_style: _,
                } => {
                    let area = Area {
                        sheet: *sheet,
                        row: *row,
                        column: *column,
                        width: *width,
                        height: *height,
                    };
                    self.model.range_clear_all(&area)?;
                    needs_evaluation = true;
                }
                Diff::SetCellStyle {
                    sheet,
                    row,
                    column,
                    old_value: _,
                    new_value,
                } => self
                    .model
                    .set_cell_style(*sheet, *row, *column, new_value)?,
                Diff::ApplyNamedStyle {
                    sheet,
                    row,
                    column,
                    old_value: _,
                    name,
                } => {
                    // The undo restored the cell's pre-apply format, so the
                    // merge can be replayed against the cell's current state.
                    let current_index = self
                        .model
                        .workbook
                        .worksheet(*sheet)?
                        .get_style(*row, *column);
                    let style_index = self
                        .model
                        .workbook
                        .styles
                        .get_style_index_for_applied_style(name, current_index)?;
                    self.model.workbook.worksheet_mut(*sheet)?.set_cell_style(
                        *row,
                        *column,
                        style_index,
                    )?;
                }
                Diff::InsertRows { sheet, row, count } => {
                    self.model.insert_rows(*sheet, *row, *count)?;
                    needs_evaluation = true;
                }
                Diff::DeleteRows {
                    sheet,
                    row,
                    count,
                    old_data: _,
                } => {
                    self.model.delete_rows(*sheet, *row, *count)?;
                    needs_evaluation = true;
                }
                Diff::InsertColumns {
                    sheet,
                    column,
                    count,
                } => {
                    self.model.insert_columns(*sheet, *column, *count)?;
                    needs_evaluation = true;
                }
                Diff::DeleteColumns {
                    sheet,
                    column,
                    count,
                    old_data: _,
                } => {
                    self.model.delete_columns(*sheet, *column, *count)?;
                    needs_evaluation = true;
                }
                Diff::SetFrozenRowsCount {
                    sheet,
                    new_value,
                    old_value: _,
                } => self.model.set_frozen_rows(*sheet, *new_value)?,
                Diff::SetFrozenColumnsCount {
                    sheet,
                    new_value,
                    old_value: _,
                } => self.model.set_frozen_columns(*sheet, *new_value)?,
                Diff::DeleteSheet { sheet, old_data: _ } => {
                    needs_evaluation = true;
                    self.model.delete_sheet_unevaluated(*sheet)?;
                    if *sheet > 0 {
                        self.set_selected_sheet(*sheet - 1)?;
                    }
                }
                Diff::NewSheet { index, name } => {
                    needs_evaluation = true;
                    self.model.insert_sheet_unevaluated(name, *index, None)?;
                    self.set_selected_sheet(*index)?;
                }
                Diff::DuplicateSheet {
                    source_index,
                    new_index,
                } => {
                    needs_evaluation = true;
                    // `duplicate_sheet` is deterministic given the workbook
                    // state, so re-running it reproduces the same copy.
                    self.model.duplicate_sheet(*source_index)?;
                    self.set_selected_sheet(*new_index)?;
                }
                Diff::RenameSheet {
                    index,
                    old_value: _,
                    new_value,
                } => {
                    needs_evaluation = true;
                    self.model.rename_sheet_unevaluated(*index, new_value)?;
                }
                Diff::MoveSheet {
                    sheet_index,
                    new_index,
                } => {
                    needs_evaluation = true;
                    let selected = self.get_selected_sheet();
                    self.model
                        .move_sheet_unevaluated(*sheet_index, *new_index)?;
                    self.set_selected_sheet(selected_sheet_after_move(
                        selected,
                        *sheet_index,
                        *new_index,
                    ))?;
                }
                Diff::SetSheetColor {
                    index,
                    old_value: _,
                    new_value,
                } => {
                    self.model.set_sheet_color(*index, new_value)?;
                }
                Diff::SetShowGridLines {
                    sheet,
                    old_value: _,
                    new_value,
                } => {
                    self.model.set_show_grid_lines(*sheet, *new_value)?;
                }
                Diff::SetTheme {
                    old_value: _,
                    new_value,
                } => {
                    self.model.workbook.theme = *new_value.clone();
                }
                Diff::CreateDefinedName { name, scope, value } => {
                    self.model.new_defined_name(name, *scope, value)?
                }
                Diff::DeleteDefinedName {
                    name,
                    scope,
                    old_value: _,
                } => self.model.delete_defined_name(name, *scope)?,
                Diff::UpdateDefinedName {
                    name,
                    scope,
                    old_formula: _,
                    new_name,
                    new_scope,
                    new_formula,
                } => self.model.update_defined_name(
                    name,
                    *scope,
                    new_name,
                    *new_scope,
                    new_formula,
                )?,
                Diff::SetSheetState {
                    index,
                    old_value: _,
                    new_value,
                } => self.model.set_sheet_state(*index, new_value.clone())?,
                Diff::CellClearFormatting {
                    sheet,
                    row,
                    column,
                    old_style: _,
                } => {
                    self.model
                        .workbook
                        .worksheet_mut(*sheet)?
                        .set_cell_style(*row, *column, 0)?;
                }
                Diff::SetColumnStyle {
                    sheet,
                    column,
                    old_value: _,
                    new_value,
                } => {
                    self.model.set_column_style(*sheet, *column, new_value)?;
                }
                Diff::SetRowStyle {
                    sheet,
                    row,
                    old_value: _,
                    new_value,
                } => {
                    self.model.set_row_style(*sheet, *row, new_value)?;
                }
                Diff::DeleteColumnStyle {
                    sheet,
                    column,
                    old_value: _,
                } => {
                    self.model.delete_column_style(*sheet, *column)?;
                }
                Diff::DeleteRowStyle {
                    sheet,
                    row,
                    old_value: _,
                } => {
                    self.model.delete_row_style(*sheet, *row)?;
                }
                Diff::MoveColumns {
                    sheet,
                    column,
                    column_count,
                    delta,
                } => {
                    self.model
                        .move_columns_action(*sheet, *column, *column_count, *delta)?;
                    needs_evaluation = true;
                }
                Diff::MoveRows {
                    sheet,
                    row,
                    row_count,
                    delta,
                } => {
                    self.model
                        .move_rows_action(*sheet, *row, *row_count, *delta)?;
                    needs_evaluation = true;
                }
                Diff::SetLocale {
                    old_value: _,
                    new_value,
                } => {
                    self.model.set_locale(new_value)?;
                }
                Diff::SetTimezone {
                    old_value: _,
                    new_value,
                } => {
                    self.model.set_timezone(new_value)?;
                }
                Diff::SetWorkbookName {
                    old_value: _,
                    new_value,
                } => {
                    self.model.workbook.name = new_value.clone();
                }
                Diff::CreateNamedStyle {
                    name,
                    style,
                    includes,
                } => {
                    self.model
                        .workbook
                        .styles
                        .create_named_style(name, style, *includes)?;
                }
                Diff::DeleteNamedStyle { name, old_xf_id: _ } => {
                    self.model.workbook.styles.delete_named_style_entry(name)?;
                }
                Diff::UpdateNamedStyle {
                    name,
                    new_name,
                    old_style: _,
                    new_style,
                    old_includes: _,
                    new_includes,
                } => {
                    self.model
                        .update_named_style(name, new_name, new_style, *new_includes)?;
                }
                Diff::AddConditionalFormatting {
                    sheet,
                    range,
                    rule,
                    priority,
                    id,
                } => {
                    let len = self
                        .model
                        .workbook
                        .worksheet(*sheet)?
                        .conditional_formatting
                        .len();
                    self.model.insert_conditional_formatting_at(
                        *sheet,
                        len,
                        ConditionalFormatting {
                            range: range.clone(),
                            cf_rule: *rule.clone(),
                            priority: *priority,
                            id: id.clone(),
                        },
                    )?;
                    needs_evaluation = true;
                }
                Diff::DeleteConditionalFormatting {
                    sheet, index, id, ..
                } => {
                    let ws = self.model.workbook.worksheet(*sheet)?;
                    if let Some(at) = rule_position(&ws.conditional_formatting, id, *index) {
                        self.model.delete_conditional_formatting(*sheet, at)?;
                    }
                    needs_evaluation = true;
                }
                Diff::UpdateConditionalFormatting {
                    sheet,
                    index,
                    new_range,
                    new_rule,
                    id,
                    ..
                } => {
                    let ws = self.model.workbook.worksheet_mut(*sheet)?;
                    if let Some(i) = rule_position(&ws.conditional_formatting, id, *index) {
                        ws.conditional_formatting[i].range = new_range.clone();
                        ws.conditional_formatting[i].cf_rule = *new_rule.clone();
                    }
                    needs_evaluation = true;
                }
                Diff::SwapConditionalFormattingPriority {
                    sheet,
                    index_a,
                    index_b,
                    priority_a,
                    priority_b,
                    id_a,
                    id_b,
                } => {
                    // Apply/redo: swap the two priorities.
                    let ws = self.model.workbook.worksheet_mut(*sheet)?;
                    if let Some(at) = rule_position(&ws.conditional_formatting, id_a, *index_a) {
                        ws.conditional_formatting[at].priority = *priority_b;
                    }
                    if let Some(at) = rule_position(&ws.conditional_formatting, id_b, *index_b) {
                        ws.conditional_formatting[at].priority = *priority_a;
                    }
                    needs_evaluation = true;
                }
                Diff::SetCellLink {
                    sheet,
                    row,
                    column,
                    old_value: _,
                    new_value,
                } => match new_value.as_ref() {
                    Some(link) => self
                        .model
                        .set_cell_link(*sheet, *row, *column, link.clone())?,
                    None => self.model.delete_cell_link(*sheet, *row, *column)?,
                },
                Diff::SetMergedCells {
                    sheet,
                    old_value: _,
                    new_value,
                } => {
                    // Merged cells block spilling, so a change can affect results
                    needs_evaluation = true;
                    self.model.workbook.worksheet_mut(*sheet)?.merged_cells = new_value.clone();
                }
                Diff::SetSheetAnchors {
                    sheet,
                    old_value: _,
                    new_value,
                } => {
                    needs_evaluation = true;
                    self.set_sheet_anchors(*sheet, new_value)?;
                }
                Diff::SetWorkbookAnchors {
                    old_value: _,
                    new_value,
                } => {
                    needs_evaluation = true;
                    self.set_workbook_anchors(new_value);
                }
                Diff::RestoreFormulas { .. } | Diff::RestoreFormulaTexts { .. } => {}
                Diff::SortRows {
                    sheet,
                    first_row,
                    first_column,
                    last_column,
                    order,
                } => {
                    needs_evaluation = true;
                    self.permute_rows(
                        *sheet,
                        *first_row,
                        *first_column,
                        *last_column,
                        order,
                        true,
                    )?;
                }
                Diff::SetCarried {
                    old_value: _,
                    new_value,
                } => {
                    self.model.workbook.carried.text = CarriedText::from_diff_text(new_value)?;
                }
                Diff::SetSheetCarried {
                    sheet,
                    old_value: _,
                    new_value,
                } => {
                    let sheet_id = self.model.workbook.worksheet(*sheet)?.sheet_id;
                    let pieces = SheetPieces::from_diff_text(new_value)?;
                    self.model
                        .workbook
                        .carried
                        .text
                        .put_sheet_pieces(sheet_id, &pieces);
                }
                Diff::SetReservedName {
                    sheet,
                    name,
                    at,
                    new_value,
                    old_value: _,
                } => {
                    self.model.put_reserved_name(
                        name,
                        *sheet,
                        new_value.as_deref(),
                        Some(*at as usize),
                    )?;
                }
            }
            self.journal_written(diff);
        }

        if needs_evaluation {
            self.evaluate_if_not_paused();
        }
        Ok(())
    }
}
