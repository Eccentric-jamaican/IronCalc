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

/// The cells of the criteria ranges of one *IFS call whose criteria include a
/// range or an array, read once, in the order the call walks them: row by
/// row over `origin`, the first criteria range or the sum range, with every
/// criteria range read at the same offset. One criterion after another is
/// then answered from them, instead of walking the ranges again for each.
struct Walked {
    origin: Range,
    width: usize,
    values: Vec<Vec<CalcResult>>,
    /// For each criterion that is a range or an array, an index of the
    /// values of its range.
    indexes: Vec<Option<ValueIndex>>,
    /// Whether each position meets the criteria that are single values,
    /// which are the same for every element.
    mask: Vec<bool>,
}

fn is_grid(criterion: &CalcResult) -> bool {
    matches!(criterion, CalcResult::Range { .. } | CalcResult::Array(_))
}

impl Walked {
    /// The positions that meet every criterion in `scalars`, one element of
    /// each array criterion and the single values, in increasing order.
    fn matching(&self, scalars: &[CalcResult], locale: &Locale) -> Vec<usize> {
        let criteria: Vec<Option<Criterion<'_>>> = scalars
            .iter()
            .zip(&self.indexes)
            .map(|(criterion, index)| index.as_ref().map(|_| build_criteria(criterion, locale)))
            .collect();
        let mut driver: Option<Vec<usize>> = None;
        for (criterion, index) in scalars.iter().zip(&self.indexes) {
            let Some(found) = index
                .as_ref()
                .and_then(|index| index.candidates(criterion, locale))
            else {
                continue;
            };
            if driver.as_ref().is_none_or(|best| found.len() < best.len()) {
                driver = Some(found);
            }
        }
        let accepts = |position: usize| {
            self.mask[position]
                && criteria
                    .iter()
                    .zip(&self.values)
                    .all(|(criterion, values)| {
                        criterion
                            .as_ref()
                            .is_none_or(|criterion| criterion(&values[position]))
                    })
        };
        match driver {
            Some(found) => found.into_iter().filter(|p| accepts(*p)).collect(),
            None => (0..self.mask.len()).filter(|p| accepts(*p)).collect(),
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
    /// criteria (`Walked`), over `origin` down to `last_row`.
    fn walk(
        &mut self,
        origin: Range,
        last_row: i32,
        ranges: &[Range],
        criteria: &[CalcResult],
    ) -> Walked {
        let width = (origin.right.column - origin.left.column + 1).max(0) as usize;
        let mut values: Vec<Vec<CalcResult>> = vec![Vec::new(); ranges.len()];
        for row in origin.left.row..=last_row {
            for column in origin.left.column..=origin.right.column {
                for (range, walked) in ranges.iter().zip(values.iter_mut()) {
                    walked.push(self.evaluate_cell(CellReferenceIndex {
                        sheet: range.left.sheet,
                        row: range.left.row + row - origin.left.row,
                        column: range.left.column + column - origin.left.column,
                    }));
                }
            }
        }
        let count = values.first().map_or(0, Vec::len);
        let mut mask = vec![true; count];
        let mut indexes = Vec::with_capacity(criteria.len());
        for (criterion, walked) in criteria.iter().zip(&values) {
            if is_grid(criterion) {
                indexes.push(Some(ValueIndex::new(walked)));
                continue;
            }
            indexes.push(None);
            let fn_criterion = build_criteria(criterion, self.locale);
            for (meets, value) in mask.iter_mut().zip(walked) {
                *meets = *meets && fn_criterion(value);
            }
        }
        Walked {
            origin,
            width,
            values,
            indexes,
            mask,
        }
    }

    /// COUNTIFS whose criteria include a range or an array: the criteria
    /// ranges are read once (`Walked`), and each element is answered from
    /// them. Gives what `count_ifs` gives for each element. `None` for a
    /// first range of whole rows, which `count_ifs` walks itself.
    fn count_ifs_walked(
        &mut self,
        ranges: &[Range],
        criteria: Vec<CalcResult>,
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
        let walked = self.walk(first, last_row, ranges, &criteria);
        Some(self.for_each_criteria(criteria, cell, |model, scalars| {
            let locale = model.locale;
            let mut total = walked.matching(scalars, locale).len() as f64;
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
        criteria: Vec<CalcResult>,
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
        let walked = self.walk(origin, last_row, ranges, &criteria);
        self.for_each_criteria(criteria, cell, |model, scalars| {
            let mut values = Vec::new();
            for position in walked.matching(scalars, model.locale) {
                match model.evaluate_cell(walked.cell_at(position)) {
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
        if criteria.iter().any(is_grid) {
            if let Some(counted) = self.count_ifs_walked(&ranges, criteria.clone(), cell) {
                return counted;
            }
        }
        self.for_each_criteria(criteria, cell, |model, criteria| {
            model.count_ifs(&ranges, criteria, cell)
        })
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
        if criteria.iter().any(is_grid) {
            return self.aggregate_ifs_walked(sum_range, &ranges, criteria, cell, aggregate);
        }
        self.for_each_criteria(criteria, cell, |model, criteria| {
            let locale = model.locale;
            let fn_criteria: Vec<Criterion<'_>> = criteria
                .iter()
                .map(|criterion| build_criteria(criterion, locale))
                .collect();
            let mut values = Vec::new();
            match model.run_ifs(&sum_range, &ranges, &fn_criteria, cell, |value| {
                values.push(value)
            }) {
                Ok(()) => aggregate(&values, cell),
                Err(error) => error,
            }
        })
    }

    /// Computes `one` for the criteria as they are, or, when any of them is a
    /// range or an array, once per element, giving an array of the results.
    /// Several array criteria are paired element by element. One with a single
    /// row or column repeats to cover the others; a position that one of them
    /// lacks gives #N/A.
    fn for_each_criteria(
        &mut self,
        criteria: Vec<CalcResult>,
        cell: CellReferenceIndex,
        mut one: impl FnMut(&mut Self, &[CalcResult]) -> CalcResult,
    ) -> CalcResult {
        let mut grids: Vec<Option<Vec<Vec<ArrayNode>>>> = Vec::with_capacity(criteria.len());
        for criterion in &criteria {
            grids.push(match criterion {
                CalcResult::Range { left, right } => Some(self.evaluate_range(*left, *right)),
                CalcResult::Array(array) => Some(array.clone()),
                _ => None,
            });
        }
        if grids.iter().all(Option::is_none) {
            return one(self, &criteria);
        }
        let rows = grids.iter().flatten().map(Vec::len).max().unwrap_or(0);
        let columns = grids
            .iter()
            .flatten()
            .map(|grid| grid.first().map_or(0, Vec::len))
            .max()
            .unwrap_or(0);
        let mut output = Vec::with_capacity(rows);
        for row in 0..rows {
            let mut output_row = Vec::with_capacity(columns);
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
                output_row.push(if scalars.len() < criteria.len() {
                    ArrayNode::Error(Error::NA)
                } else {
                    match one(self, &scalars) {
                        CalcResult::Number(number) => ArrayNode::Number(number),
                        CalcResult::Error { error, .. } => ArrayNode::Error(error),
                        _ => ArrayNode::Error(Error::VALUE),
                    }
                });
            }
            output.push(output_row);
        }
        CalcResult::Array(output)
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
        match &value {
            CalcResult::Range { left, right } if left.sheet != right.sheet => {
                return CalcResult::new_error(
                    Error::VALUE,
                    cell,
                    "Ranges are in different sheets".to_string(),
                );
            }
            CalcResult::Range { .. } | CalcResult::Array(_) => {}
            _ => {
                let arguments = vec![sum_range.clone(), criteria_range.clone(), criteria.clone()];
                return self.fn_sumifs(&arguments, cell);
            }
        }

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
            vec![value],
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
