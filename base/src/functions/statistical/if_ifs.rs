use std::collections::HashMap;

use crate::arithmetic::bcast_idx;
use crate::constants::{LAST_COLUMN, LAST_ROW};
use crate::expressions::types::CellReferenceIndex;
use crate::functions::util::{build_criteria, ValueIndex};
use crate::locale::Locale;
use crate::{
    calc_result::{CalcResult, Range},
    expressions::parser::{ArrayNode, Node},
    expressions::token::Error,
    model::Model,
};

/// A compiled criterion predicate, as returned by `build_criteria`.
type Criterion<'c> = Box<dyn Fn(&CalcResult) -> bool + 'c>;

/// Converts a single array element into the equivalent scalar `CalcResult`,
/// used to feed `build_criteria` from an inline-array criteria argument.
fn array_node_to_calc_result(node: &ArrayNode, cell: CellReferenceIndex) -> CalcResult {
    match node {
        ArrayNode::Number(n) => CalcResult::Number(*n),
        ArrayNode::Boolean(b) => CalcResult::Boolean(*b),
        ArrayNode::String(s) => CalcResult::String(s.clone()),
        ArrayNode::Error(e) => CalcResult::Error {
            error: e.clone(),
            origin: cell,
            message: "".to_string(),
        },
        ArrayNode::Empty => CalcResult::EmptyCell,
    }
}

/// The criteria of one *IFS call with a range or an array among them, one
/// list of single values per element of the result, row by row. `None` for an
/// element that one of the arrays lacks: it gives #N/A and reads nothing.
struct Elements {
    rows: usize,
    columns: usize,
    each: Vec<Option<Vec<CalcResult>>>,
}

impl Elements {
    /// The result of the call: `one` of each element, with its place in
    /// `each`, in an array of the elements' shape.
    fn answer(&self, mut one: impl FnMut(usize, &[CalcResult]) -> CalcResult) -> CalcResult {
        let mut each = self.each.iter().enumerate();
        let mut output = Vec::with_capacity(self.rows);
        for _ in 0..self.rows {
            let mut output_row = Vec::with_capacity(self.columns);
            for (place, scalars) in each.by_ref().take(self.columns) {
                output_row.push(match scalars {
                    None => ArrayNode::Error(Error::NA),
                    Some(scalars) => match one(place, scalars) {
                        CalcResult::Number(number) => ArrayNode::Number(number),
                        CalcResult::Error { error, .. } => ArrayNode::Error(error),
                        _ => ArrayNode::Error(Error::VALUE),
                    },
                });
            }
            output.push(output_row);
        }
        CalcResult::Array(output)
    }

    /// For each element, the number of the first element with the same
    /// criteria, which answers for both; `None` for an element that gives
    /// #N/A. With the number of distinct elements.
    fn groups(&self) -> (Vec<Option<usize>>, usize) {
        let mut seen: HashMap<Vec<String>, usize> = HashMap::new();
        let groups = self
            .each
            .iter()
            .enumerate()
            .map(|(place, scalars)| {
                scalars.as_ref().map(|scalars| {
                    let count = seen.len();
                    let key = scalars
                        .iter()
                        .map(|scalar| match scalar {
                            CalcResult::Number(number) => format!("n{}", number.to_bits()),
                            CalcResult::String(text) => format!("s{text}"),
                            CalcResult::Boolean(value) => format!("b{value}"),
                            CalcResult::Error { error, .. } => format!("e{error}"),
                            CalcResult::EmptyCell => "c".to_owned(),
                            CalcResult::EmptyArg => "a".to_owned(),
                            _ => format!("p{place}"),
                        })
                        .collect();
                    *seen.entry(key).or_insert(count)
                })
            })
            .collect();
        (groups, seen.len())
    }
}

/// The cells of the criteria ranges of one *IFS call whose criteria include a
/// range or an array, each read once, over `origin`, the first criteria range
/// or the sum range, with every criteria range read at the same offset. One
/// element after another is then answered from them, instead of walking the
/// ranges again for each.
///
/// The ranges are read one after another. The first is read whole. A later
/// one is read only at the positions where some element meets every
/// criterion before it, which are the cells a walk of each element on its own
/// reads: a cell in a row that every element's earlier criteria excluded is
/// never evaluated, so a formula there that reads this one does not make it
/// circular. Each distinct element keeps the positions that meet its criteria
/// so far, narrowed one criterion at a time, through an index of the range's
/// values where that gives fewer to check.
struct Walked {
    origin: Range,
    width: usize,
    /// Whether each position meets the criteria read so far that are single
    /// values, which are the same for every element.
    mask: Vec<bool>,
    /// The element group of each element (`Elements::groups`).
    groups: Vec<Option<usize>>,
    /// How many element groups there are.
    distinct: usize,
    /// For each element group, once a criterion that is a range or an array
    /// has been read, the positions that meet its criteria so far, in
    /// increasing order. Until then every group has the positions of `mask`.
    matches: Option<Vec<Vec<usize>>>,
}

fn is_grid(criterion: &CalcResult) -> bool {
    matches!(criterion, CalcResult::Range { .. } | CalcResult::Array(_))
}

impl Walked {
    /// The positions that meet every criterion of the element at `place`.
    fn matching(&self, place: usize) -> Vec<usize> {
        match (&self.matches, self.groups.get(place).copied().flatten()) {
            (Some(matches), Some(group)) => matches[group].clone(),
            (None, Some(_)) => (0..self.mask.len()).filter(|p| self.mask[*p]).collect(),
            (_, None) => Vec::new(),
        }
    }

    /// The positions where some element meets every criterion read so far:
    /// those at which the next criteria range is read.
    fn reached(&self) -> Vec<usize> {
        let Some(matches) = &self.matches else {
            return (0..self.mask.len()).filter(|p| self.mask[*p]).collect();
        };
        let mut reached = vec![false; self.mask.len()];
        for position in matches.iter().flatten() {
            reached[*position] = true;
        }
        (0..reached.len()).filter(|p| reached[*p]).collect()
    }

    /// Narrows every element group by its own value of the criterion at
    /// `place`, a range or an array, over `values`, the range just read.
    fn narrow(
        &mut self,
        elements: &Elements,
        place: usize,
        values: &[CalcResult],
        locale: &Locale,
    ) {
        let index = ValueIndex::new(values);
        let groups = self.distinct;
        let mut criteria: Vec<Option<&CalcResult>> = vec![None; groups];
        for (scalars, group) in elements.each.iter().zip(&self.groups) {
            if let (Some(scalars), Some(group)) = (scalars, group) {
                criteria[*group] = scalars.get(place);
            }
        }
        let before = self.matches.take();
        let mut matches = Vec::with_capacity(groups);
        for (group, criterion) in criteria.into_iter().enumerate() {
            let Some(criterion) = criterion else {
                matches.push(Vec::new());
                continue;
            };
            let meets = build_criteria(criterion, locale);
            let candidates = index.candidates(criterion, locale);
            let found: Vec<usize> = match (&before, candidates) {
                (Some(before), Some(candidates)) if candidates.len() < before[group].len() => {
                    candidates
                        .into_iter()
                        .filter(|p| before[group].binary_search(p).is_ok() && meets(&values[*p]))
                        .collect()
                }
                (Some(before), _) => before[group]
                    .iter()
                    .copied()
                    .filter(|p| meets(&values[*p]))
                    .collect(),
                (None, Some(candidates)) => candidates
                    .into_iter()
                    .filter(|p| self.mask[*p] && meets(&values[*p]))
                    .collect(),
                (None, None) => (0..values.len())
                    .filter(|p| self.mask[*p] && meets(&values[*p]))
                    .collect(),
            };
            matches.push(found);
        }
        self.matches = Some(matches);
    }

    /// Narrows the mask, and every element group, by `criterion`, a single
    /// value, over `values`, the range just read.
    fn narrow_all(&mut self, criterion: &CalcResult, values: &[CalcResult], locale: &Locale) {
        let meets = build_criteria(criterion, locale);
        for (keeps, value) in self.mask.iter_mut().zip(values) {
            *keeps = *keeps && meets(value);
        }
        if let Some(matches) = &mut self.matches {
            for found in matches {
                found.retain(|p| meets(&values[*p]));
            }
        }
    }

    /// The cell of `origin` at `position`.
    fn cell_at(&self, position: usize) -> CellReferenceIndex {
        CellReferenceIndex {
            sheet: self.origin.left.sheet,
            row: self.origin.left.row + (position / self.width) as i32,
            column: self.origin.left.column + (position % self.width) as i32,
        }
    }
}

impl<'a> Model<'a> {
    /// Reads the criteria ranges once for a call with range or array
    /// criteria (`Walked`), over `origin` down to `last_row`, one range after
    /// another.
    fn walk(
        &mut self,
        origin: Range,
        last_row: i32,
        ranges: &[Range],
        criteria: &[CalcResult],
        elements: &Elements,
    ) -> Walked {
        let width = (origin.right.column - origin.left.column + 1).max(0) as usize;
        let height = (last_row - origin.left.row + 1).max(0) as usize;
        let count = width * height;
        let (groups, distinct) = elements.groups();
        let mut walked = Walked {
            origin,
            width,
            mask: vec![true; count],
            groups,
            distinct,
            matches: None,
        };
        for (place, (range, criterion)) in ranges.iter().zip(criteria).enumerate() {
            let reached = if place == 0 {
                (0..count).collect()
            } else {
                walked.reached()
            };
            let mut values = vec![CalcResult::EmptyCell; count];
            for position in reached {
                values[position] = self.evaluate_cell(CellReferenceIndex {
                    sheet: range.left.sheet,
                    row: range.left.row + (position / width) as i32,
                    column: range.left.column + (position % width) as i32,
                });
            }
            if is_grid(criterion) {
                walked.narrow(elements, place, &values, self.locale);
            } else {
                walked.narrow_all(criterion, &values, self.locale);
            }
        }
        walked
    }

    /// COUNTIFS whose criteria include a range or an array: the criteria
    /// ranges are read once (`Walked`), and each element is answered from
    /// them. Gives what `count_ifs` gives for each element. `None` for a
    /// first range of whole rows, which `count_ifs` walks itself.
    fn count_ifs_walked(
        &mut self,
        ranges: &[Range],
        criteria: &[CalcResult],
        elements: &Elements,
        cell: CellReferenceIndex,
    ) -> Option<CalcResult> {
        let first = ranges[0].clone();
        if first.left.column == 1 && first.right.column == LAST_COLUMN {
            return None;
        }
        let (max_row, _) = match self.used_area(first.left.sheet) {
            Ok(area) => area,
            Err(message) => return Some(CalcResult::new_error(Error::ERROR, cell, message)),
        };
        let open_row = first.left.row == 1 && first.right.row == LAST_ROW;
        let mut last_row = first.right.row;
        let mut beyond = 0.0;
        if open_row && max_row < first.right.row {
            last_row = max_row;
            let width = first.right.column - first.left.column + 1;
            beyond = ((LAST_ROW - max_row) * width) as f64;
            for range in ranges {
                let first_skipped = range.left.row + (max_row + 1 - first.left.row);
                self.record_seen_empty_range(
                    range.left.sheet,
                    first_skipped,
                    range.left.column,
                    range.right.row,
                    range.right.column,
                );
            }
        }
        let walked = self.walk(first, last_row, ranges, criteria, elements);
        let locale = self.locale;
        Some(elements.answer(|place, scalars| {
            let mut total = walked.matching(place).len() as f64;
            if beyond > 0.0
                && scalars
                    .iter()
                    .all(|criterion| build_criteria(criterion, locale)(&CalcResult::EmptyCell))
            {
                total += beyond;
            }
            CalcResult::Number(total)
        }))
    }

    /// `aggregate_ifs` and SUMIF when a criterion is a range or an array:
    /// the criteria ranges are read once (`Walked`), and each element is
    /// answered from them. Gives what `run_ifs` gives for each element: the
    /// numbers of the sum range where every criterion holds, in the order of
    /// the range, or the first error among them.
    fn aggregate_ifs_walked(
        &mut self,
        sum_range: Range,
        ranges: &[Range],
        criteria: &[CalcResult],
        elements: Elements,
        cell: CellReferenceIndex,
        aggregate: fn(&[f64], CellReferenceIndex) -> CalcResult,
    ) -> CalcResult {
        let (last_row, last_column) = match self.clip_to_used_area(
            sum_range.left.sheet,
            sum_range.left.row,
            sum_range.left.column,
            sum_range.right.row,
            sum_range.right.column,
        ) {
            Ok(corner) => corner,
            Err(message) => return CalcResult::new_error(Error::ERROR, cell, message),
        };
        let origin = Range {
            left: sum_range.left,
            right: CellReferenceIndex {
                sheet: sum_range.left.sheet,
                row: last_row,
                column: last_column,
            },
        };
        let walked = self.walk(origin, last_row, ranges, criteria, &elements);
        elements.answer(|place, _| {
            let mut values = Vec::new();
            for position in walked.matching(place) {
                match self.evaluate_cell(walked.cell_at(position)) {
                    CalcResult::Number(number) => values.push(number),
                    error @ CalcResult::Error { .. } => return error,
                    _ => {}
                }
            }
            aggregate(&values, cell)
        })
    }

    pub(crate) fn fn_countif(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() == 2 {
            let arguments = vec![args[0].clone(), args[1].clone()];
            self.fn_countifs(&arguments, cell)
        } else {
            CalcResult::new_args_number_error(cell)
        }
    }

    /// AVERAGEIF(criteria_range, criteria, [average_range])
    /// if average_rage is missing then criteria_range will be used
    pub(crate) fn fn_averageif(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() == 2 {
            let arguments = vec![args[0].clone(), args[0].clone(), args[1].clone()];
            self.fn_averageifs(&arguments, cell)
        } else if args.len() == 3 {
            let arguments = vec![args[2].clone(), args[0].clone(), args[1].clone()];
            self.fn_averageifs(&arguments, cell)
        } else {
            CalcResult::new_args_number_error(cell)
        }
    }

    // FIXME: This function shares a lot of code with apply_ifs. Can we merge them?
    pub(crate) fn fn_countifs(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        let args_count = args.len();
        if args_count < 2 || !args_count.is_multiple_of(2) {
            return CalcResult::new_args_number_error(cell);
        }

        let case_count = args_count / 2;
        let mut criteria = Vec::new();
        let mut ranges = Vec::new();
        for case_index in 0..case_count {
            let criterion = self.evaluate_node_in_context(&args[case_index * 2 + 1], cell);
            criteria.push(criterion);
            let result = self.evaluate_node_in_context(&args[case_index * 2], cell);
            if result.is_error() {
                return result;
            }
            if let CalcResult::Range { left, right } = result {
                if left.sheet != right.sheet {
                    return CalcResult::new_error(
                        Error::VALUE,
                        cell,
                        "Ranges are in different sheets".to_string(),
                    );
                }
                // TODO test ranges are of the same size as sum_range
                ranges.push(Range { left, right });
            } else {
                return CalcResult::new_error(Error::VALUE, cell, "Expected a range".to_string());
            }
        }
        match self.criteria_elements(&criteria, cell) {
            None => self.count_ifs(&ranges, &criteria, cell),
            Some(elements) => self
                .count_ifs_walked(&ranges, &criteria, &elements, cell)
                .unwrap_or_else(|| {
                    elements.answer(|_, scalars| self.count_ifs(&ranges, scalars, cell))
                }),
        }
    }

    /// COUNTIFS for one value of each criterion.
    fn count_ifs(
        &mut self,
        ranges: &[Range],
        criteria: &[CalcResult],
        cell: CellReferenceIndex,
    ) -> CalcResult {
        let case_count = ranges.len();
        let fn_criteria: Vec<Criterion<'_>> = criteria
            .iter()
            .map(|criterion| build_criteria(criterion, self.locale))
            .collect();

        let mut total = 0.0;
        let first_range = &ranges[0];
        let left_row = first_range.left.row;
        let left_column = first_range.left.column;
        let right_row = first_range.right.row;
        let right_column = first_range.right.column;

        let (max_row, max_column) = match self.used_area(first_range.left.sheet) {
            Ok(area) => area,
            Err(message) => return CalcResult::new_error(Error::ERROR, cell, message),
        };

        let open_row = left_row == 1 && right_row == LAST_ROW;
        let open_column = left_column == 1 && right_column == LAST_COLUMN;

        // The cells beyond the used area are taken as empty without being
        // read; every range depends on them, so they go on record first.
        for range in ranges.iter() {
            let sheet = range.left.sheet;
            let (top, left) = (range.left.row, range.left.column);
            let (bottom, right) = (range.right.row, range.right.column);
            if open_row {
                let first_skipped = top + (max_row + 1 - left_row);
                self.record_seen_empty_range(sheet, first_skipped, left, bottom, right);
            }
            if open_column {
                let first_skipped = left + (max_column + 1 - left_column);
                let last_walked_row = if open_row {
                    top + (max_row - left_row)
                } else {
                    bottom
                };
                self.record_seen_empty_range(sheet, top, first_skipped, last_walked_row, right);
            }
        }

        for row in left_row..right_row + 1 {
            if open_row && row > max_row {
                // If the row is larger than the max row in the sheet then all cells are empty.
                // We compute it only once
                let mut is_true = true;
                for fn_criterion in fn_criteria.iter() {
                    if !fn_criterion(&CalcResult::EmptyCell) {
                        is_true = false;
                        break;
                    }
                }
                if is_true {
                    total += ((LAST_ROW - max_row) * (right_column - left_column + 1)) as f64;
                }
                break;
            }
            for column in left_column..right_column + 1 {
                if open_column && column > max_column {
                    // If the column is larger than the max column in the sheet then all cells are empty.
                    // We compute it only once
                    let mut is_true = true;
                    for fn_criterion in fn_criteria.iter() {
                        if !fn_criterion(&CalcResult::EmptyCell) {
                            is_true = false;
                            break;
                        }
                    }
                    if is_true {
                        total += (LAST_COLUMN - max_column) as f64;
                    }
                    break;
                }
                let mut is_true = true;
                for case_index in 0..case_count {
                    // We check if value in range n meets criterion n
                    let range = &ranges[case_index];
                    let fn_criterion = &fn_criteria[case_index];
                    let value = self.evaluate_cell(CellReferenceIndex {
                        sheet: range.left.sheet,
                        row: range.left.row + row - first_range.left.row,
                        column: range.left.column + column - first_range.left.column,
                    });
                    if !fn_criterion(&value) {
                        is_true = false;
                        break;
                    }
                }
                if is_true {
                    total += 1.0;
                }
            }
        }
        CalcResult::Number(total)
    }

    /// The sum range, the criteria ranges and the criteria of SUMIFS,
    /// AVERAGEIFS, MAXIFS and MINIFS.
    fn ifs_arguments(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
    ) -> Result<(Range, Vec<Range>, Vec<CalcResult>), CalcResult> {
        let args_count = args.len();
        if args_count < 3 || args_count.is_multiple_of(2) {
            return Err(CalcResult::new_args_number_error(cell));
        }
        let arg_0 = self.evaluate_node_in_context(&args[0], cell);
        if arg_0.is_error() {
            return Err(arg_0);
        }
        let sum_range = if let CalcResult::Range { left, right } = arg_0 {
            if left.sheet != right.sheet {
                return Err(CalcResult::new_error(
                    Error::VALUE,
                    cell,
                    "Ranges are in different sheets".to_string(),
                ));
            }
            Range { left, right }
        } else {
            return Err(CalcResult::new_error(
                Error::VALUE,
                cell,
                "Expected a range".to_string(),
            ));
        };

        let case_count = (args_count - 1) / 2;
        let mut criteria = Vec::new();
        let mut ranges = Vec::new();
        for case_index in 1..=case_count {
            let criterion = self.evaluate_node_in_context(&args[case_index * 2], cell);
            // NB: criterion might be an error. That's ok
            criteria.push(criterion);
            let result = self.evaluate_node_in_context(&args[case_index * 2 - 1], cell);
            if result.is_error() {
                return Err(result);
            }
            if let CalcResult::Range { left, right } = result {
                if left.sheet != right.sheet {
                    return Err(CalcResult::new_error(
                        Error::VALUE,
                        cell,
                        "Ranges are in different sheets".to_string(),
                    ));
                }
                // TODO test ranges are of the same size as sum_range
                ranges.push(Range { left, right });
            } else {
                return Err(CalcResult::new_error(
                    Error::VALUE,
                    cell,
                    "Expected a range".to_string(),
                ));
            }
        }
        Ok((sum_range, ranges, criteria))
    }

    /// SUMIFS, AVERAGEIFS, MAXIFS and MINIFS: `aggregate` turns the numbers
    /// that meet every criterion into the result, once per criterion when a
    /// criteria argument is a range or an array.
    pub(crate) fn aggregate_ifs(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        aggregate: fn(&[f64], CellReferenceIndex) -> CalcResult,
    ) -> CalcResult {
        let (sum_range, ranges, criteria) = match self.ifs_arguments(args, cell) {
            Ok(arguments) => arguments,
            Err(error) => return error,
        };
        if let Some(elements) = self.criteria_elements(&criteria, cell) {
            return self
                .aggregate_ifs_walked(sum_range, &ranges, &criteria, elements, cell, aggregate);
        }
        let locale = self.locale;
        let fn_criteria: Vec<Criterion<'_>> = criteria
            .iter()
            .map(|criterion| build_criteria(criterion, locale))
            .collect();
        let mut values = Vec::new();
        match self.run_ifs(&sum_range, &ranges, &fn_criteria, cell, |value| {
            values.push(value)
        }) {
            Ok(()) => aggregate(&values, cell),
            Err(error) => error,
        }
    }

    /// The elements of criteria that include a range or an array, or `None`
    /// when every criterion is a single value. Several array criteria are
    /// paired element by element. One with a single row or column repeats to
    /// cover the others; a position that one of them lacks gives #N/A.
    fn criteria_elements(
        &mut self,
        criteria: &[CalcResult],
        cell: CellReferenceIndex,
    ) -> Option<Elements> {
        let mut grids: Vec<Option<Vec<Vec<ArrayNode>>>> = Vec::with_capacity(criteria.len());
        for criterion in criteria {
            grids.push(match criterion {
                CalcResult::Range { left, right } => Some(self.evaluate_range(*left, *right)),
                CalcResult::Array(array) => Some(array.clone()),
                _ => None,
            });
        }
        if grids.iter().all(Option::is_none) {
            return None;
        }
        let rows = grids.iter().flatten().map(Vec::len).max().unwrap_or(0);
        let columns = grids
            .iter()
            .flatten()
            .map(|grid| grid.first().map_or(0, Vec::len))
            .max()
            .unwrap_or(0);
        let mut each = Vec::with_capacity(rows * columns);
        for row in 0..rows {
            for column in 0..columns {
                let mut scalars = Vec::with_capacity(criteria.len());
                for (criterion, grid) in criteria.iter().zip(&grids) {
                    let Some(grid) = grid else {
                        scalars.push(criterion.clone());
                        continue;
                    };
                    let width = grid.first().map_or(0, Vec::len);
                    let found = bcast_idx(grid.len(), row)
                        .and_then(|r| grid.get(r))
                        .and_then(|values| bcast_idx(width, column).and_then(|c| values.get(c)));
                    match found {
                        Some(node) => scalars.push(array_node_to_calc_result(node, cell)),
                        None => break,
                    }
                }
                each.push((scalars.len() == criteria.len()).then_some(scalars));
            }
        }
        Some(Elements {
            rows,
            columns,
            each,
        })
    }

    /// Walks `sum_range` and applies `apply` to every numeric cell whose parallel
    /// cell in each criteria range satisfies the matching criterion. `ranges` and
    /// `fn_criteria` are parallel (one criteria range and one predicate per case).
    ///
    /// Shared by [`Model::aggregate_ifs`] and the array-criteria path of SUMIF.
    pub(crate) fn run_ifs<F>(
        &mut self,
        sum_range: &Range,
        ranges: &[Range],
        fn_criteria: &[Criterion<'_>],
        cell: CellReferenceIndex,
        mut apply: F,
    ) -> Result<(), CalcResult>
    where
        F: FnMut(f64),
    {
        let left_row = sum_range.left.row;
        let left_column = sum_range.left.column;
        let mut right_row = sum_range.right.row;
        let mut right_column = sum_range.right.column;

        match self.clip_to_used_area(
            sum_range.left.sheet,
            left_row,
            left_column,
            right_row,
            right_column,
        ) {
            Ok((r, c)) => {
                right_row = r;
                right_column = c;
            }
            Err(message) => return Err(CalcResult::new_error(Error::ERROR, cell, message)),
        }

        for row in left_row..right_row + 1 {
            for column in left_column..right_column + 1 {
                let mut is_true = true;
                for (range, fn_criterion) in ranges.iter().zip(fn_criteria.iter()) {
                    // We check if value in range n meets criterion n
                    let value = self.evaluate_cell(CellReferenceIndex {
                        sheet: range.left.sheet,
                        row: range.left.row + row - sum_range.left.row,
                        column: range.left.column + column - sum_range.left.column,
                    });
                    if !fn_criterion(&value) {
                        is_true = false;
                        break;
                    }
                }
                if is_true {
                    let v = self.evaluate_cell(CellReferenceIndex {
                        sheet: sum_range.left.sheet,
                        row,
                        column,
                    });
                    match v {
                        CalcResult::Number(n) => apply(n),
                        CalcResult::Error { .. } => return Err(v),
                        _ => {}
                    }
                }
            }
        }
        Ok(())
    }

    /// Evaluates `node` and requires it to be a single-sheet range.
    fn node_to_range(
        &mut self,
        node: &Node,
        cell: CellReferenceIndex,
    ) -> Result<Range, CalcResult> {
        let value = self.evaluate_node_in_context(node, cell);
        if value.is_error() {
            return Err(value);
        }
        if let CalcResult::Range { left, right } = value {
            if left.sheet != right.sheet {
                return Err(CalcResult::new_error(
                    Error::VALUE,
                    cell,
                    "Ranges are in different sheets".to_string(),
                ));
            }
            Ok(Range { left, right })
        } else {
            Err(CalcResult::new_error(
                Error::VALUE,
                cell,
                "Expected a range".to_string(),
            ))
        }
    }

    /// SUMIF where the `criteria` argument may be a single value, a range or an
    /// array. A scalar criterion yields a single sum; a range or array criterion
    /// spills one sum per criterion element, preserving the criteria's shape.
    pub(crate) fn sumif(
        &mut self,
        criteria_range: &Node,
        criteria: &Node,
        sum_range: &Node,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        // A scalar criterion takes the ordinary (non-spilling) SUMIFS path.
        let value = self.evaluate_node_in_context(criteria, cell);
        if let CalcResult::Range { left, right } = &value {
            if left.sheet != right.sheet {
                return CalcResult::new_error(
                    Error::VALUE,
                    cell,
                    "Ranges are in different sheets".to_string(),
                );
            }
        }
        let values = [value];
        let Some(elements) = self.criteria_elements(&values, cell) else {
            let arguments = vec![sum_range.clone(), criteria_range.clone(), criteria.clone()];
            return self.fn_sumifs(&arguments, cell);
        };

        // Range/array criteria: resolve the ranges once, then compute one sum
        // per criterion and spill the results.
        let sum_range = match self.node_to_range(sum_range, cell) {
            Ok(r) => r,
            Err(e) => return e,
        };
        let criteria_range = match self.node_to_range(criteria_range, cell) {
            Ok(r) => r,
            Err(e) => return e,
        };
        self.aggregate_ifs_walked(
            sum_range,
            &[criteria_range],
            &values,
            elements,
            cell,
            |values, _| CalcResult::Number(values.iter().fold(0.0, |total, value| total + value)),
        )
    }

    pub(crate) fn fn_averageifs(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.aggregate_ifs(args, cell, |values, cell| {
            if values.is_empty() {
                return CalcResult::Error {
                    error: Error::DIV,
                    origin: cell,
                    message: "division by 0".to_string(),
                };
            }
            CalcResult::Number(
                values.iter().fold(0.0, |total, value| total + value) / values.len() as f64,
            )
        })
    }

    pub(crate) fn fn_minifs(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.aggregate_ifs(args, cell, |values, _| {
            CalcResult::Number(values.iter().copied().reduce(f64::min).unwrap_or(0.0))
        })
    }

    pub(crate) fn fn_maxifs(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.aggregate_ifs(args, cell, |values, _| {
            CalcResult::Number(values.iter().copied().reduce(f64::max).unwrap_or(0.0))
        })
    }
}
