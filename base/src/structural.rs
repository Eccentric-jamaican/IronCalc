//! Inserting and deleting rows and columns without evaluating the workbook
//! again.
//!
//! The cells of the sheet move as they are, values included. A formula is
//! written again only where one of its references moves differently from the
//! formula itself, and it runs again only where its references hold other
//! cells than before: a range that lines were inserted into or deleted from,
//! a reference to a deleted cell, a whole column or row whose cells moved
//! within it, a defined name that holds other cells, or a function that looks
//! at where cells are. The evaluation's record of what each formula read
//! moves with the cells (`Model::displace_evaluation`), so the next
//! evaluation of changed cells runs those formulas and what depends on them,
//! and nothing else.

use std::collections::HashSet;

use crate::constants::{LAST_COLUMN, LAST_ROW};
use crate::evaluation::{Area, Axis, CellKey, Fate, FormulaCell, Shift};
use crate::expressions::parser::static_analysis::{run_static_analysis_on_node, StaticResult};
use crate::expressions::parser::stringify::{to_string_displaced, DisplaceData};
use crate::expressions::parser::Node;
use crate::expressions::types::{CellReferenceIndex, CellReferenceRC};
use crate::functions::Function;
use crate::model::{Model, ParsedDefinedName};
use crate::types::{ArrayKind, Cell, FormulaValue};

/// Functions whose result depends on where cells are, not only on what they
/// hold. A formula that calls one runs again after every structural edit.
const POSITIONAL: [Function; 9] = [
    Function::Row,
    Function::Column,
    Function::Cell,
    Function::Indirect,
    Function::Offset,
    Function::Formulatext,
    Function::Sheet,
    Function::Sheets,
    Function::Info,
];

/// Functions whose result depends on the sheets of the workbook: their names,
/// how many there are, or the text of a formula. A formula that calls one
/// runs again after every sheet is added, renamed or deleted.
const ABOUT_SHEETS: [&str; 6] = [
    "CELL(",
    "INDIRECT(",
    "FORMULATEXT(",
    "SHEET(",
    "SHEETS(",
    "INFO(",
];

/// Whether `text`, the upper-case text of a formula, names one of `names`,
/// given in upper case, as a sheet: bare, or quoted with its apostrophes
/// doubled. A name that turns up anywhere else in the text counts too, which
/// only runs a formula that did not need to.
pub fn names_a_sheet(text: &str, names: &[String]) -> bool {
    names
        .iter()
        .any(|name| text.contains(name.as_str()) || text.contains(&name.replace('\'', "''")))
}

/// A formula cell a structural edit wrote again, as it was before the edit,
/// at its place before the edit.
pub(crate) struct Rewritten {
    pub(crate) sheet: u32,
    pub(crate) row: i32,
    pub(crate) column: i32,
    pub(crate) cell: Cell,
}

impl Shift {
    fn displace_data(&self) -> DisplaceData {
        match self.axis {
            Axis::Rows => DisplaceData::Row {
                sheet: self.sheet,
                row: self.at,
                delta: self.delta,
            },
            Axis::Columns => DisplaceData::Column {
                sheet: self.sheet,
                column: self.at,
                delta: self.delta,
            },
        }
    }
}

/// What a shift does to one formula, found by walking it: the formula as it
/// is stored at its new place, and whether its references hold other cells.
struct Walk<'a> {
    shift: &'a Shift,
    /// The formula's place before and after the shift, as (row, column).
    old: (i32, i32),
    new: (i32, i32),
    /// Upper-case names of the defined names that hold other cells now.
    changed_names: &'a HashSet<String>,
    /// The formula as stored reads differently.
    rewritten: bool,
    /// Some reference holds other cells than before.
    reads_other_cells: bool,
    /// A reference was deleted or pushed past the end of the sheet. Only the
    /// text the old way of displacing gives says what the formula becomes.
    by_text: bool,
}

fn target(absolute: bool, stored: i32, own: i32) -> i32 {
    if absolute {
        stored
    } else {
        stored + own
    }
}

fn stored(absolute: bool, target: i32, own: i32) -> i32 {
    if absolute {
        target
    } else {
        target - own
    }
}

impl Walk<'_> {
    /// The new stored row and column of a corner of a reference on `sheet`.
    /// `moves_rows` and `moves_columns` say whether the shift displaces that
    /// coordinate: it does not along a whole column or row.
    fn corner(
        &mut self,
        sheet: Option<u32>,
        (absolute_row, row): (bool, i32),
        (absolute_column, column): (bool, i32),
        (moves_rows, moves_columns): (bool, bool),
    ) -> (i32, i32) {
        let mut target_row = target(absolute_row, row, self.old.0);
        let mut target_column = target(absolute_column, column, self.old.1);
        if sheet == Some(self.shift.sheet) {
            match self.shift.axis {
                Axis::Rows if moves_rows => match self.shift.line(target_row) {
                    Some(moved) => target_row = moved,
                    None => self.by_text = true,
                },
                Axis::Columns if moves_columns => match self.shift.line(target_column) {
                    Some(moved) => target_column = moved,
                    None => self.by_text = true,
                },
                _ => {}
            }
        }
        let new_row = stored(absolute_row, target_row, self.new.0);
        let new_column = stored(absolute_column, target_column, self.new.1);
        if (new_row, new_column) != (row, column) {
            self.rewritten = true;
        }
        (new_row, new_column)
    }

    /// Whether a range on the shifted sheet holds other cells after the
    /// shift, given its corners before it.
    fn range_reads_other_cells(&self, rows: (i32, i32), columns: (i32, i32), whole: bool) -> bool {
        if whole {
            return true;
        }
        let (first, last) = match self.shift.axis {
            Axis::Rows => rows,
            Axis::Columns => columns,
        };
        let (first, last) = (first.min(last), first.max(last));
        !matches!(self.shift.span(first, last), Some((_, _, true)))
    }

    fn node(&mut self, node: &Node) -> Node {
        use Node::*;
        match node {
            ReferenceKind {
                sheet_name,
                sheet_index,
                absolute_row,
                absolute_column,
                row,
                column,
            } => {
                let (row, column) = self.corner(
                    Some(*sheet_index),
                    (*absolute_row, *row),
                    (*absolute_column, *column),
                    (true, true),
                );
                ReferenceKind {
                    sheet_name: sheet_name.clone(),
                    sheet_index: *sheet_index,
                    absolute_row: *absolute_row,
                    absolute_column: *absolute_column,
                    row,
                    column,
                }
            }
            RangeKind {
                sheet_name,
                sheet_index,
                absolute_row1,
                absolute_column1,
                row1,
                column1,
                absolute_row2,
                absolute_column2,
                row2,
                column2,
            } => {
                let whole_rows =
                    *absolute_row1 && *absolute_row2 && *row1 == 1 && *row2 == LAST_ROW;
                let whole_columns = *absolute_column1
                    && *absolute_column2
                    && *column1 == 1
                    && *column2 == LAST_COLUMN;
                if *sheet_index == self.shift.sheet {
                    let rows = (
                        target(*absolute_row1, *row1, self.old.0),
                        target(*absolute_row2, *row2, self.old.0),
                    );
                    let columns = (
                        target(*absolute_column1, *column1, self.old.1),
                        target(*absolute_column2, *column2, self.old.1),
                    );
                    let whole = match self.shift.axis {
                        Axis::Rows => whole_rows,
                        Axis::Columns => whole_columns,
                    };
                    if self.range_reads_other_cells(rows, columns, whole) {
                        self.reads_other_cells = true;
                    }
                }
                let moves = (!whole_rows, !whole_columns);
                let (new_row1, new_column1) = self.corner(
                    Some(*sheet_index),
                    (*absolute_row1, *row1),
                    (*absolute_column1, *column1),
                    moves,
                );
                let (new_row2, new_column2) = self.corner(
                    Some(*sheet_index),
                    (*absolute_row2, *row2),
                    (*absolute_column2, *column2),
                    moves,
                );
                RangeKind {
                    sheet_name: sheet_name.clone(),
                    sheet_index: *sheet_index,
                    absolute_row1: *absolute_row1,
                    absolute_column1: *absolute_column1,
                    row1: new_row1,
                    column1: new_column1,
                    absolute_row2: *absolute_row2,
                    absolute_column2: *absolute_column2,
                    row2: new_row2,
                    column2: new_column2,
                }
            }
            WrongReferenceKind {
                sheet_name,
                absolute_row,
                absolute_column,
                row,
                column,
            } => {
                let (row, column) = self.corner(
                    None,
                    (*absolute_row, *row),
                    (*absolute_column, *column),
                    (false, false),
                );
                WrongReferenceKind {
                    sheet_name: sheet_name.clone(),
                    absolute_row: *absolute_row,
                    absolute_column: *absolute_column,
                    row,
                    column,
                }
            }
            WrongRangeKind {
                sheet_name,
                absolute_row1,
                absolute_column1,
                row1,
                column1,
                absolute_row2,
                absolute_column2,
                row2,
                column2,
            } => {
                let (new_row1, new_column1) = self.corner(
                    None,
                    (*absolute_row1, *row1),
                    (*absolute_column1, *column1),
                    (false, false),
                );
                let (new_row2, new_column2) = self.corner(
                    None,
                    (*absolute_row2, *row2),
                    (*absolute_column2, *column2),
                    (false, false),
                );
                WrongRangeKind {
                    sheet_name: sheet_name.clone(),
                    absolute_row1: *absolute_row1,
                    absolute_column1: *absolute_column1,
                    row1: new_row1,
                    column1: new_column1,
                    absolute_row2: *absolute_row2,
                    absolute_column2: *absolute_column2,
                    row2: new_row2,
                    column2: new_column2,
                }
            }
            OpRangeKind { left, right } => OpRangeKind {
                left: Box::new(self.node(left)),
                right: Box::new(self.node(right)),
            },
            OpConcatenateKind { left, right } => OpConcatenateKind {
                left: Box::new(self.node(left)),
                right: Box::new(self.node(right)),
            },
            OpSumKind { kind, left, right } => OpSumKind {
                kind: kind.clone(),
                left: Box::new(self.node(left)),
                right: Box::new(self.node(right)),
            },
            OpProductKind { kind, left, right } => OpProductKind {
                kind: kind.clone(),
                left: Box::new(self.node(left)),
                right: Box::new(self.node(right)),
            },
            OpPowerKind { left, right } => OpPowerKind {
                left: Box::new(self.node(left)),
                right: Box::new(self.node(right)),
            },
            CompareKind { kind, left, right } => CompareKind {
                kind: kind.clone(),
                left: Box::new(self.node(left)),
                right: Box::new(self.node(right)),
            },
            UnaryKind { kind, right } => UnaryKind {
                kind: kind.clone(),
                right: Box::new(self.node(right)),
            },
            FunctionKind { kind, args } => {
                if POSITIONAL.contains(kind) {
                    self.reads_other_cells = true;
                }
                FunctionKind {
                    kind: kind.clone(),
                    args: args.iter().map(|arg| self.node(arg)).collect(),
                }
            }
            LambdaDefKind { parameters, body } => LambdaDefKind {
                parameters: parameters.clone(),
                body: Box::new(self.node(body)),
            },
            LambdaCallKind { lambda, args } => LambdaCallKind {
                lambda: Box::new(self.node(lambda)),
                args: args.iter().map(|arg| self.node(arg)).collect(),
            },
            NamedFunctionKind { id, name, args } => NamedFunctionKind {
                id: *id,
                name: name.clone(),
                args: args.iter().map(|arg| self.node(arg)).collect(),
            },
            ImplicitIntersection { automatic, child } => ImplicitIntersection {
                automatic: *automatic,
                child: Box::new(self.node(child)),
            },
            SpillRangeOperator { child } => SpillRangeOperator {
                child: Box::new(self.node(child)),
            },
            DefinedNameKind((name, scope, formula)) => {
                if self.changed_names.contains(&name.to_uppercase()) {
                    self.reads_other_cells = true;
                }
                DefinedNameKind((name.clone(), *scope, formula.clone()))
            }
            TableNameKind(name) => {
                self.reads_other_cells = true;
                TableNameKind(name.clone())
            }
            BooleanKind(_)
            | NumberKind(_)
            | StringKind(_)
            | ArrayKind(_)
            | NamedVariableKind { .. }
            | ErrorKind(_)
            | ParseErrorKind { .. }
            | EmptyArgKind => node.clone(),
        }
    }
}

/// Whether a formula mentions `sheet` in a reference, or anything the walk
/// has to look at wherever the formula is: a defined name, a table or a
/// function that looks at where cells are.
fn concerns(node: &Node, sheet: u32) -> bool {
    use Node::*;
    match node {
        ReferenceKind { sheet_index, .. } | RangeKind { sheet_index, .. } => *sheet_index == sheet,
        DefinedNameKind(_) | TableNameKind(_) => true,
        FunctionKind { kind, args } => {
            POSITIONAL.contains(kind) || args.iter().any(|arg| concerns(arg, sheet))
        }
        OpRangeKind { left, right }
        | OpConcatenateKind { left, right }
        | OpSumKind { left, right, .. }
        | OpProductKind { left, right, .. }
        | OpPowerKind { left, right }
        | CompareKind { left, right, .. } => concerns(left, sheet) || concerns(right, sheet),
        UnaryKind { right, .. } => concerns(right, sheet),
        LambdaDefKind { body, .. } => concerns(body, sheet),
        LambdaCallKind { lambda, args } => {
            concerns(lambda, sheet) || args.iter().any(|arg| concerns(arg, sheet))
        }
        NamedFunctionKind { args, .. } => args.iter().any(|arg| concerns(arg, sheet)),
        ImplicitIntersection { child, .. } | SpillRangeOperator { child } => concerns(child, sheet),
        WrongReferenceKind { .. }
        | WrongRangeKind { .. }
        | BooleanKind(_)
        | NumberKind(_)
        | StringKind(_)
        | ArrayKind(_)
        | NamedVariableKind { .. }
        | ErrorKind(_)
        | ParseErrorKind { .. }
        | EmptyArgKind => false,
    }
}

/// Whether a formula uses one of `names`, given in upper case.
fn uses_names(node: &Node, names: &HashSet<String>) -> bool {
    use Node::*;
    match node {
        DefinedNameKind((name, _, _)) => names.contains(&name.to_uppercase()),
        NamedFunctionKind { name, args, id } => {
            (id.is_none() && names.contains(&name.to_uppercase()))
                || args.iter().any(|arg| uses_names(arg, names))
        }
        FunctionKind { args, .. } => args.iter().any(|arg| uses_names(arg, names)),
        OpRangeKind { left, right }
        | OpConcatenateKind { left, right }
        | OpSumKind { left, right, .. }
        | OpProductKind { left, right, .. }
        | OpPowerKind { left, right }
        | CompareKind { left, right, .. } => uses_names(left, names) || uses_names(right, names),
        UnaryKind { right, .. } => uses_names(right, names),
        LambdaDefKind { body, .. } => uses_names(body, names),
        LambdaCallKind { lambda, args } => {
            uses_names(lambda, names) || args.iter().any(|arg| uses_names(arg, names))
        }
        ImplicitIntersection { child, .. } | SpillRangeOperator { child } => {
            uses_names(child, names)
        }
        _ => false,
    }
}

/// One formula cell to write again after the cells have moved.
struct Plan {
    sheet: u32,
    old: (i32, i32),
    new: (i32, i32),
    formula: Option<Node>,
    runs_again: bool,
}

fn is_dynamic(node: &Node) -> bool {
    !matches!(run_static_analysis_on_node(node), StaticResult::Scalar)
}

impl Model<'_> {
    /// Puts on the journal every formula that uses one of `names`, given in
    /// upper case, directly or through defined names that use them: a
    /// formula that uses a name whose formula uses a changed one reads what
    /// the changed one reads.
    pub(crate) fn note_formulas_using(&mut self, names: &HashSet<String>) {
        if names.is_empty() {
            return;
        }
        let names = &self.names_using(names);
        let mut cells = Vec::new();
        for (sheet, worksheet) in self.workbook.worksheets.iter().enumerate() {
            let Some(parsed) = self.parsed_formulas.get(sheet) else {
                continue;
            };
            let uses: Vec<bool> = parsed
                .iter()
                .map(|(node, _)| uses_names(node, names))
                .collect();
            if !uses.contains(&true) {
                continue;
            }
            for (row, column, cell) in worksheet.sheet_data.cells() {
                if let Some(f) = cell.get_formula() {
                    if uses.get(f as usize).copied().unwrap_or(false) {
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
            self.note_changed(cell);
        }
    }

    /// `names` and every defined name whose formula uses one of them,
    /// directly or through other names, in upper case.
    fn names_using(&self, names: &HashSet<String>) -> HashSet<String> {
        let mut found = names.clone();
        loop {
            let more: Vec<String> = self
                .parsed_defined_names
                .iter()
                .filter(|((_, name), parsed)| {
                    !found.contains(&name.to_uppercase())
                        && match parsed {
                            ParsedDefinedName::Formula(node) => uses_names(node, &found),
                            ParsedDefinedName::LambdaDefinition(_, body) => {
                                uses_names(body, &found)
                            }
                            _ => false,
                        }
                })
                .map(|((_, name), _)| name.to_uppercase())
                .collect();
            if more.is_empty() {
                return found;
            }
            found.extend(more);
        }
    }

    /// Clears the spill cells the dynamic array anchored at the cell holds,
    /// if it is one, and gives where they were.
    pub(crate) fn clear_own_spill(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<Vec<(i32, i32)>, String> {
        let worksheet = self.workbook.worksheet_mut(sheet)?;
        let Some(Cell::ArrayFormula {
            r: (width, height),
            kind: ArrayKind::Dynamic,
            ..
        }) = worksheet.cell(row, column).as_deref().cloned()
        else {
            return Ok(Vec::new());
        };
        let mut cleared = Vec::new();
        for r in row..row + height {
            for c in column..column + width {
                if (r, c) == (row, column) {
                    continue;
                }
                let own = matches!(
                    worksheet.cell(r, c).as_deref(),
                    Some(Cell::SpillCell { a, .. }) if *a == (row, column)
                );
                if own {
                    worksheet.cell_clear_contents(r, c)?;
                    cleared.push((r, c));
                }
            }
        }
        Ok(cleared)
    }

    /// The defined names whose references hold other cells after `shift`,
    /// by upper-case name.
    fn names_reading_other_cells(&mut self, shift: &Shift) -> HashSet<String> {
        let context = self.defined_name_context();
        let mut changed = HashSet::new();
        let none = HashSet::new();
        for index in 0..self.workbook.defined_names.len() {
            let name = self.workbook.defined_names[index].name.to_uppercase();
            let formula = self.workbook.defined_names[index].formula.clone();
            let trimmed = formula.trim();
            let body = trimmed.strip_prefix('=').unwrap_or(trimmed);
            for piece in crate::carried::refs::union_pieces(body) {
                let node = self.parse_internal_formula(piece, &context);
                let mut walk = Walk {
                    shift,
                    old: (context.row, context.column),
                    new: (context.row, context.column),
                    changed_names: &none,
                    rewritten: false,
                    reads_other_cells: false,
                    by_text: false,
                };
                walk.node(&node);
                if walk.reads_other_cells || walk.by_text {
                    changed.insert(name.clone());
                }
            }
        }
        changed
    }

    /// Clears the spill of every dynamic array on the shifted sheet whose
    /// area the shift does not move whole, and makes the array spill again
    /// from nothing: lines inserted inside it, some of its lines deleted, or
    /// its anchor deleted. Gives the cleared cells, at their place before the
    /// shift, and the anchors kept, as they were.
    fn cut_spills(&mut self, shift: &Shift) -> Result<(Vec<CellKey>, Vec<Rewritten>), String> {
        let sheet = shift.sheet;
        let anchors: Vec<(i32, i32, i32, i32)> = self
            .workbook
            .worksheet(sheet)?
            .sheet_data
            .cells()
            .filter_map(|(row, column, cell)| match &*cell {
                Cell::ArrayFormula {
                    r: (width, height),
                    kind: ArrayKind::Dynamic,
                    ..
                } => Some((row, column, *width, *height)),
                _ => None,
            })
            .collect();
        let mut cleared = Vec::new();
        let mut kept = Vec::new();
        for (row, column, width, height) in anchors {
            let area = Area {
                sheet,
                row1: row,
                column1: column,
                row2: row + height - 1,
                column2: column + width - 1,
            };
            let survives = shift.place((sheet, row, column)).is_some();
            if survives && matches!(shift.area(area), Fate::Kept(_)) {
                continue;
            }
            let worksheet = self.workbook.worksheet_mut(sheet)?;
            for r in row..row + height {
                for c in column..column + width {
                    if (r, c) == (row, column) {
                        continue;
                    }
                    let spilled = matches!(
                        worksheet.cell(r, c).as_deref(),
                        Some(Cell::SpillCell { a, .. }) if *a == (row, column)
                    );
                    if spilled {
                        worksheet.cell_clear_contents(r, c)?;
                        cleared.push((sheet, r, c));
                    }
                }
            }
            if !survives {
                continue;
            }
            if let Some(cell) = worksheet.cell_mut(row, column).as_deref_mut() {
                let before = cell.clone();
                if let Cell::ArrayFormula { r, v, .. } = cell {
                    *r = (1, 1);
                    *v = FormulaValue::Unevaluated;
                }
                kept.push(Rewritten {
                    sheet,
                    row,
                    column,
                    cell: before,
                });
            }
        }
        Ok((cleared, kept))
    }

    /// How every formula of the workbook reads after `shift`, before any
    /// cell has moved: the formulas to write again, and those that run again
    /// without being written.
    fn plan_formulas(&mut self, shift: &Shift, changed_names: &HashSet<String>) -> Vec<Plan> {
        let mut candidates = Vec::new();
        for (sheet, worksheet) in self.workbook.worksheets.iter().enumerate() {
            let sheet = sheet as u32;
            let Some(parsed) = self.parsed_formulas.get(sheet as usize) else {
                continue;
            };
            let concerned: Vec<bool> = parsed
                .iter()
                .map(|(node, _)| sheet == shift.sheet || concerns(node, shift.sheet))
                .collect();
            if !concerned.contains(&true) {
                continue;
            }
            for (row, column, cell) in worksheet.sheet_data.cells() {
                let Some(f) = cell.get_formula() else {
                    continue;
                };
                if concerned.get(f as usize).copied().unwrap_or(false) {
                    candidates.push((sheet, row, column, parsed[f as usize].0.clone()));
                }
            }
        }
        let mut plans = Vec::new();
        for (sheet, row, column, node) in candidates {
            let Some((_, new_row, new_column)) = shift.place((sheet, row, column)) else {
                continue;
            };
            let mut walk = Walk {
                shift,
                old: (row, column),
                new: (new_row, new_column),
                changed_names,
                rewritten: false,
                reads_other_cells: false,
                by_text: false,
            };
            let moved = walk.node(&node);
            let formula = if walk.by_text {
                let Ok(name) = self
                    .workbook
                    .worksheet(sheet)
                    .map(|worksheet| worksheet.get_name())
                else {
                    continue;
                };
                let text = to_string_displaced(
                    &node,
                    &CellReferenceRC {
                        sheet: name.clone(),
                        row,
                        column,
                    },
                    &shift.displace_data(),
                    self.locale,
                    self.language,
                );
                Some(self.parser.parse(
                    &text,
                    &CellReferenceRC {
                        sheet: name,
                        row: new_row,
                        column: new_column,
                    },
                ))
            } else if walk.rewritten {
                Some(moved)
            } else {
                None
            };
            if formula.is_none() && !walk.reads_other_cells {
                continue;
            }
            plans.push(Plan {
                sheet,
                old: (row, column),
                new: (new_row, new_column),
                formula,
                runs_again: walk.reads_other_cells || walk.by_text,
            });
        }
        plans
    }

    /// Writes a planned formula into the cell at its new place, keeping the
    /// cell's value, style and array. Gives whether the formula has to run
    /// again because it changed between a single value and an array.
    fn write_planned(
        &mut self,
        sheet: u32,
        (row, column): (i32, i32),
        node: Node,
        dirty: &mut Vec<CellKey>,
    ) -> Result<bool, String> {
        let dynamic = is_dynamic(&node);
        if !dynamic {
            for (r, c) in self.clear_own_spill(sheet, row, column)? {
                dirty.push((sheet, r, c));
            }
        }
        let static_result = run_static_analysis_on_node(&node);
        let index = self.shared_formula_index(sheet, node, static_result)?;
        let worksheet = self.workbook.worksheet_mut(sheet)?;
        let mut held = worksheet.cell_mut(row, column);
        let Some(cell) = held.as_deref_mut() else {
            return Ok(false);
        };
        let replaced = match cell {
            Cell::CellFormula { s, .. } if dynamic => Some(Cell::ArrayFormula {
                f: index,
                s: *s,
                r: (1, 1),
                kind: ArrayKind::Dynamic,
                v: FormulaValue::Unevaluated,
            }),
            Cell::ArrayFormula {
                s,
                kind: ArrayKind::Dynamic,
                ..
            } if !dynamic => Some(Cell::CellFormula {
                f: index,
                s: *s,
                v: FormulaValue::Unevaluated,
            }),
            Cell::CellFormula { f, .. } | Cell::ArrayFormula { f, .. } => {
                *f = index;
                None
            }
            _ => None,
        };
        let kind_changed = replaced.is_some();
        if let Some(replaced) = replaced {
            *cell = replaced;
        }
        Ok(kind_changed)
    }

    /// Inserts or deletes the lines `shift` describes on its sheet: moves
    /// every cell as it is, writes again the formulas whose references moved
    /// differently from them, and moves the evaluation's record with the
    /// cells. The formulas that read other cells now are put on the journal
    /// for the next evaluation of changed cells. Gives every formula cell it
    /// wrote, as it was before, for undo to put back.
    pub(crate) fn shift_lines(&mut self, shift: Shift) -> Result<Vec<Rewritten>, String> {
        let sheet = shift.sheet;
        let changed_names = self.names_reading_other_cells(&shift);
        let (cleared, mut rewritten) = self.cut_spills(&shift)?;
        let plans = self.plan_formulas(&shift, &changed_names);
        let worksheet = self.workbook.worksheet_mut(sheet)?;
        match shift.axis {
            Axis::Rows => worksheet.sheet_data.shift_rows(shift.at, shift.delta),
            Axis::Columns => worksheet.sheet_data.shift_columns(shift.at, shift.delta),
        }
        let spills: Vec<(i32, i32, (i32, i32))> = worksheet
            .sheet_data
            .cells()
            .filter_map(|(row, column, cell)| match &*cell {
                Cell::SpillCell { a, .. } => Some((row, column, *a)),
                _ => None,
            })
            .collect();
        for (row, column, anchor) in spills {
            let moved = shift.place((sheet, anchor.0, anchor.1));
            match moved {
                Some((_, anchor_row, anchor_column)) if (anchor_row, anchor_column) != anchor => {
                    if let Some(Cell::SpillCell { a, .. }) =
                        worksheet.cell_mut(row, column).as_deref_mut()
                    {
                        *a = (anchor_row, anchor_column);
                    }
                }
                Some(_) => {}
                None => worksheet.cell_clear_contents(row, column)?,
            }
        }
        let mut dirty: Vec<CellKey> = cleared
            .into_iter()
            .filter_map(|cell| shift.place(cell))
            .collect();
        dirty.extend(
            rewritten
                .iter()
                .filter_map(|kept| shift.place((kept.sheet, kept.row, kept.column))),
        );
        let mut written: HashSet<CellKey> = rewritten
            .iter()
            .map(|kept| (kept.sheet, kept.row, kept.column))
            .collect();
        for plan in plans {
            let new_place = (plan.sheet, plan.new.0, plan.new.1);
            let mut runs_again = plan.runs_again;
            if let Some(formula) = plan.formula {
                let before = self
                    .workbook
                    .worksheet(plan.sheet)?
                    .cell(plan.new.0, plan.new.1)
                    .map(|cell| cell.into_owned());
                if self.write_planned(plan.sheet, plan.new, formula, &mut dirty)? {
                    runs_again = true;
                }
                if let Some(before) = before {
                    if written.insert((plan.sheet, plan.old.0, plan.old.1)) {
                        rewritten.push(Rewritten {
                            sheet: plan.sheet,
                            row: plan.old.0,
                            column: plan.old.1,
                            cell: before,
                        });
                    }
                }
            }
            if runs_again {
                dirty.push(new_place);
            }
        }
        self.displace_evaluation(&shift, dirty);
        Ok(rewritten)
    }
}

impl Model<'_> {
    /// Every formula that a sheet added, renamed or deleted under one of
    /// `names` (upper case) can change without any cell it read changing: its
    /// stored text names one of `names` as a sheet, uses one of `words` (see
    /// `Model::names_about_sheets`), or calls a function of `ABOUT_SHEETS`.
    pub(crate) fn formulas_about_sheets(&self, names: &[String], words: &[String]) -> Vec<CellKey> {
        let mut found = Vec::new();
        for (sheet, worksheet) in self.workbook.worksheets.iter().enumerate() {
            let about: Vec<bool> = worksheet
                .shared_formulas
                .iter()
                .map(|formula| {
                    let upper = formula.to_uppercase();
                    names_a_sheet(&upper, names)
                        || words.iter().any(|word| upper.contains(word.as_str()))
                        || ABOUT_SHEETS.iter().any(|function| upper.contains(function))
                })
                .collect();
            if !about.contains(&true) {
                continue;
            }
            for (row, column, cell) in worksheet.sheet_data.cells() {
                if let Some(formula) = FormulaCell::of(&cell) {
                    if about.get(formula.f as usize).copied().unwrap_or(false) {
                        found.push((sheet as u32, row, column));
                    }
                }
            }
        }
        found
    }

    /// The upper-case names of the defined names and tables that can mean
    /// something else once a sheet is added, renamed, deleted or moved under
    /// one of `names` (upper case): a defined name whose formula names one of
    /// them as a sheet or calls a function of `ABOUT_SHEETS`, as a LAMBDA
    /// that calls `SHEETS()` does, a table on such a sheet, a defined name
    /// that belongs to the deleted sheet `deleted` (its id and upper-case
    /// name), a table on it, and a defined name whose formula uses any of
    /// these, and so on. The
    /// record of reads keeps what a formula read through a name, so only the
    /// formulas that use these names have to run again.
    pub(crate) fn names_about_sheets(
        &self,
        names: &[String],
        deleted: Option<(u32, &str)>,
    ) -> Vec<String> {
        let on_sheet = |sheet: &str| {
            let sheet = sheet.to_uppercase();
            names.contains(&sheet) || deleted.is_some_and(|(_, name)| name == sheet)
        };
        let mut words: Vec<String> = self
            .workbook
            .tables
            .values()
            .filter(|table| on_sheet(&table.sheet_name))
            .map(|table| table.name.to_uppercase())
            .collect();
        let mut left: Vec<(String, String)> = Vec::new();
        for defined in &self.workbook.defined_names {
            let formula = defined.formula.to_uppercase();
            let scoped = deleted.is_some_and(|(id, _)| defined.sheet_id == Some(id));
            let about_sheets = ABOUT_SHEETS
                .iter()
                .any(|function| formula.contains(function));
            if scoped || about_sheets || names_a_sheet(&formula, names) {
                words.push(defined.name.to_uppercase());
            } else {
                left.push((defined.name.to_uppercase(), formula));
            }
        }
        loop {
            let (uses, rest): (Vec<_>, Vec<_>) = left
                .into_iter()
                .partition(|(_, formula)| words.iter().any(|word| formula.contains(word.as_str())));
            left = rest;
            if uses.is_empty() {
                return words;
            }
            words.extend(uses.into_iter().map(|(name, _)| name));
        }
    }
}
