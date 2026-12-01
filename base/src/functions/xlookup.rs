use std::sync::Arc;

use crate::expressions::types::CellReferenceIndex;
use crate::{
    calc_result::CalcResult,
    expressions::parser::{ArrayNode, Node},
    expressions::token::Error,
    model::Model,
};

use super::{
    binary_search::{
        binary_search_descending_or_greater, binary_search_descending_or_smaller,
        binary_search_or_greater, binary_search_or_smaller, Equality, SearchValues,
    },
    lookup_and_reference::array_node_to_calc_result,
    util::{compare_values, from_wildcard_to_regex, result_matches_regex},
};

#[derive(PartialEq, Clone, Copy)]
enum SearchMode {
    StartAtFirstItem = 1,
    StartAtLastItem = -1,
    BinarySearchDescending = -2,
    BinarySearchAscending = 2,
}

#[derive(PartialEq, Clone, Copy)]
enum MatchMode {
    ExactMatchSmaller = -1,
    ExactMatch = 0,
    ExactMatchLarger = 1,
    WildcardMatch = 2,
}

/// Where a linear search of a range finds a value once the cells past the
/// sheet's used area count. `found` is what the search found in `values`,
/// the first cells of a range `length` long; the rest of the range is
/// empty, and is searched as one more empty cell after `values`, at the
/// first of those cells, or at the last when the search runs from the last
/// item (`from_last`). `empty_found` says whether the search would take an
/// empty cell. `nearest` is `None` for an exact or wildcard match, else
/// whether the match takes the next larger value. So the answer does not
/// depend on how far the used area reaches.
pub(crate) fn past_the_used_area(
    found: Option<usize>,
    values: &[CalcResult],
    length: usize,
    from_last: bool,
    lookup_value: &CalcResult,
    empty_found: bool,
    nearest: Option<bool>,
) -> Option<usize> {
    let kept = values.len();
    if kept >= length || !empty_found {
        return found;
    }
    let past = if from_last { length - 1 } else { kept };
    let Some(index) = found else {
        return Some(past);
    };
    let Some(larger) = nearest else {
        return Some(if from_last { past } else { index });
    };
    let value = &values[index];
    let exact_found = compare_values(value, lookup_value) == 0;
    let exact_empty = compare_values(&CalcResult::EmptyCell, lookup_value) == 0;
    let empty_wins = match (exact_found, exact_empty) {
        (true, false) => false,
        (false, true) => true,
        (true, true) => from_last,
        (false, false) => {
            let order = compare_values(value, &CalcResult::EmptyCell);
            if larger {
                order > 0 || (order == 0 && from_last)
            } else {
                order < 0 || (order == 0 && from_last)
            }
        }
    };
    Some(if empty_wins { past } else { index })
}

// lookup_value in array, match_mode search_mode
fn linear_search(
    lookup_value: &CalcResult,
    array: &[CalcResult],
    search_mode: SearchMode,
    match_mode: MatchMode,
) -> Option<usize> {
    let length = array.len();

    match match_mode {
        MatchMode::ExactMatch => {
            // exact match
            for l in 0..length {
                let index = if search_mode == SearchMode::StartAtFirstItem {
                    l
                } else {
                    length - l - 1
                };

                let value = &array[index];
                if compare_values(value, lookup_value) == 0 {
                    return Some(index);
                }
            }
            return None;
        }
        MatchMode::ExactMatchSmaller | MatchMode::ExactMatchLarger => {
            // exact match, if none found return the next smaller/larger item
            let mut found_index = 0;
            let mut approx = None;
            let m_mode = match_mode as i32;
            for l in 0..length {
                let index = if search_mode == SearchMode::StartAtFirstItem {
                    l
                } else {
                    length - l - 1
                };

                let value = &array[index];
                let c = compare_values(value, lookup_value);
                if c == 0 {
                    return Some(index);
                } else if c == m_mode {
                    match approx {
                        None => {
                            approx = Some(value.clone());
                            found_index = index;
                        }
                        Some(ref p) => {
                            if compare_values(p, value) == m_mode {
                                approx = Some(value.clone());
                                found_index = index;
                            }
                        }
                    }
                }
            }
            if approx.is_none() {
                return None;
            } else {
                return Some(found_index);
            }
        }
        MatchMode::WildcardMatch => {
            let result_matches: Box<dyn Fn(&CalcResult) -> bool> =
                if let CalcResult::String(s) = &lookup_value {
                    if let Ok(reg) = from_wildcard_to_regex(&s.to_lowercase(), true) {
                        Box::new(move |x| result_matches_regex(x, &reg))
                    } else {
                        Box::new(move |_| false)
                    }
                } else {
                    Box::new(move |x| compare_values(x, lookup_value) == 0)
                };
            for l in 0..length {
                let index = if search_mode == SearchMode::StartAtFirstItem {
                    l
                } else {
                    length - l - 1
                };
                let value = &array[index];
                if result_matches(value) {
                    return Some(index);
                }
            }
        }
    }
    None
}

struct LookupArray {
    values: Arc<SearchValues>,
    down: bool,
    length: usize,
}

enum ReturnArray {
    Range {
        left: CellReferenceIndex,
        right: CellReferenceIndex,
    },
    Array(Vec<Vec<ArrayNode>>),
}

impl ReturnArray {
    fn dimensions(&self) -> (usize, usize) {
        match self {
            ReturnArray::Range { left, right } => (
                (right.row - left.row + 1) as usize,
                (right.column - left.column + 1) as usize,
            ),
            ReturnArray::Array(rows) => (rows.len(), rows.first().map_or(0, Vec::len)),
        }
    }
}

/// Where XLOOKUP finds `lookup_value` in `values`, or `Err` for a wildcard
/// used with a binary search.
fn xlookup_position(
    lookup_value: &CalcResult,
    searched: &SearchValues,
    search_mode: SearchMode,
    match_mode: MatchMode,
) -> Result<Option<usize>, Error> {
    let values = searched.as_slice();
    match search_mode {
        SearchMode::StartAtFirstItem | SearchMode::StartAtLastItem => {
            let indexed = match match_mode {
                MatchMode::ExactMatch => searched.exact_position(
                    Equality::compared(lookup_value),
                    lookup_value,
                    search_mode == SearchMode::StartAtLastItem,
                ),
                _ => None,
            };
            Ok(indexed
                .unwrap_or_else(|| linear_search(lookup_value, values, search_mode, match_mode)))
        }
        SearchMode::BinarySearchAscending | SearchMode::BinarySearchDescending => {
            let ascending = search_mode == SearchMode::BinarySearchAscending;
            let index = match (match_mode, ascending) {
                (MatchMode::WildcardMatch, _) => return Err(Error::VALUE),
                (MatchMode::ExactMatchLarger, true) => {
                    binary_search_or_greater(lookup_value, values)
                }
                (MatchMode::ExactMatchLarger, false) => {
                    binary_search_descending_or_greater(lookup_value, values)
                }
                (_, true) => binary_search_or_smaller(lookup_value, values),
                (_, false) => binary_search_descending_or_smaller(lookup_value, values),
            };
            let Some(index) = index.and_then(|index| usize::try_from(index).ok()) else {
                return Ok(None);
            };
            if match_mode == MatchMode::ExactMatch
                && values
                    .get(index)
                    .is_none_or(|value| compare_values(value, lookup_value) != 0)
            {
                return Ok(None);
            }
            Ok(Some(index))
        }
    }
}

impl<'a> Model<'a> {
    /// The XLOOKUP function searches a range or an array, and then returns the item corresponding
    /// to the first match it finds. If no match exists, then XLOOKUP can return the closest (approximate) match.
    /// =XLOOKUP(lookup_value, lookup_array, return_array, [if_not_found], [match_mode], [search_mode])
    ///
    /// lookup_array and return_array must be column or row arrays and of the same dimension.
    /// Otherwise #VALUE! is returned
    /// [if_not_found]
    /// Where a valid match is not found, return the [if_not_found] text you supply.
    /// If a valid match is not found, and [if_not_found] is missing, #N/A is returned.
    ///
    /// [match_mode]
    /// Specify the match type:
    ///   *  0 - Exact match. If none found, return #N/A. This is the default.
    ///   * -1 - Exact match. If none found, return the next smaller item.
    ///   *  1 - Exact match. If none found, return the next larger item.
    ///   *  2 - A wildcard match where *, ?, and ~ have special meaning.
    ///
    /// [search_mode]
    /// Specify the search mode to use:
    ///   *  1 - Perform a search starting at the first item. This is the default.
    ///   * -1 - Perform a reverse search starting at the last item.
    ///   *  2 - Perform a binary search that relies on lookup_array being sorted
    ///      in ascending order. If not sorted, invalid results will be returned.
    ///   * -2 - Perform a binary search that relies on lookup_array being sorted
    ///     in descending order. If not sorted, invalid results will be returned.
    pub(crate) fn fn_xlookup(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() < 3 || args.len() > 6 {
            return CalcResult::new_args_number_error(cell);
        }
        let lookup_value = match self.evaluate_node_in_context(&args[0], cell) {
            CalcResult::EmptyArg => CalcResult::EmptyCell,
            lookup_value => lookup_value,
        };
        if lookup_value.is_error() {
            return lookup_value;
        }
        // Get optional arguments
        let if_not_found = if args.len() >= 4 {
            let v = self.evaluate_node_in_context(&args[3], cell);
            match v {
                CalcResult::EmptyArg => CalcResult::Error {
                    error: Error::NA,
                    origin: cell,
                    message: "Not found".to_string(),
                },
                _ => v,
            }
        } else {
            // default
            CalcResult::Error {
                error: Error::NA,
                origin: cell,
                message: "Not found".to_string(),
            }
        };
        let match_mode = if args.len() >= 5 {
            match self.get_number(&args[4], cell) {
                Ok(c) => match c.floor() as i32 {
                    -1 => MatchMode::ExactMatchSmaller,
                    1 => MatchMode::ExactMatchLarger,
                    0 => MatchMode::ExactMatch,
                    2 => MatchMode::WildcardMatch,
                    _ => {
                        return CalcResult::Error {
                            error: Error::VALUE,
                            origin: cell,
                            message: "Unexpected number".to_string(),
                        };
                    }
                },
                Err(s) => return s,
            }
        } else {
            // default
            MatchMode::ExactMatch
        };
        let search_mode = if args.len() == 6 {
            match self.get_number(&args[5], cell) {
                Ok(c) => match c.floor() as i32 {
                    1 => SearchMode::StartAtFirstItem,
                    -1 => SearchMode::StartAtLastItem,
                    -2 => SearchMode::BinarySearchDescending,
                    2 => SearchMode::BinarySearchAscending,
                    _ => {
                        return CalcResult::Error {
                            error: Error::ERROR,
                            origin: cell,
                            message: "Unexpected number".to_string(),
                        };
                    }
                },
                Err(s) => return s,
            }
        } else {
            // default
            SearchMode::StartAtFirstItem
        };
        let lookup = match self.xlookup_lookup_array(&args[1], cell) {
            Ok(lookup) => lookup,
            Err(error) => return error,
        };
        let returned = match self.evaluate_node_in_context(&args[2], cell) {
            CalcResult::Range { left, right } => ReturnArray::Range { left, right },
            CalcResult::Array(array) => ReturnArray::Array(array),
            error @ CalcResult::Error { .. } => return error,
            _ => {
                return CalcResult::new_error(Error::VALUE, cell, "Range expected".to_string());
            }
        };
        let (rows, columns) = returned.dimensions();
        if (lookup.down && rows != lookup.length) || (!lookup.down && columns != lookup.length) {
            return CalcResult::new_error(
                Error::VALUE,
                cell,
                "Arrays must be of the same size".to_string(),
            );
        }
        let empty = SearchValues::from(vec![CalcResult::EmptyCell]);
        let linear = matches!(
            search_mode,
            SearchMode::StartAtFirstItem | SearchMode::StartAtLastItem
        );
        let nearest = match match_mode {
            MatchMode::ExactMatchSmaller => Some(false),
            MatchMode::ExactMatchLarger => Some(true),
            MatchMode::ExactMatch | MatchMode::WildcardMatch => None,
        };
        let search = |lookup_value: &CalcResult| -> Result<Option<usize>, Error> {
            let found = xlookup_position(lookup_value, &lookup.values, search_mode, match_mode)?;
            if !linear {
                return Ok(found);
            }
            let empty_found =
                xlookup_position(lookup_value, &empty, search_mode, match_mode)?.is_some();
            Ok(past_the_used_area(
                found,
                lookup.values.as_slice(),
                lookup.length,
                search_mode == SearchMode::StartAtLastItem,
                lookup_value,
                empty_found,
                nearest,
            ))
        };
        let lookup_values = match lookup_value {
            CalcResult::Range { left, right } => self.evaluate_range(left, right),
            CalcResult::Array(array) => array,
            lookup_value => {
                return match search(&lookup_value) {
                    Ok(Some(index)) => self.xlookup_result(&returned, index, lookup.down, cell),
                    Ok(None) => if_not_found,
                    Err(error) => CalcResult::new_error(error, cell, "Invalid search".to_string()),
                };
            }
        };
        let missing = match if_not_found {
            CalcResult::Range { left, right } if left == right => self.evaluate_cell(left),
            other => other,
        };
        let mut results = Vec::with_capacity(lookup_values.len());
        for row in &lookup_values {
            let mut found_row = Vec::with_capacity(row.len());
            for node in row {
                let lookup_value = array_node_to_calc_result(node, cell);
                let found = match lookup_value {
                    CalcResult::Error { .. } => lookup_value,
                    _ => match search(&lookup_value) {
                        Ok(Some(index)) => self.xlookup_result(&returned, index, lookup.down, cell),
                        Ok(None) => missing.clone(),
                        Err(error) => {
                            CalcResult::new_error(error, cell, "Invalid search".to_string())
                        }
                    },
                };
                found_row.push(match found {
                    CalcResult::Number(number) => ArrayNode::Number(number),
                    CalcResult::String(text) => ArrayNode::String(text),
                    CalcResult::Boolean(logical) => ArrayNode::Boolean(logical),
                    CalcResult::Error { error, .. } => ArrayNode::Error(error),
                    CalcResult::EmptyCell | CalcResult::EmptyArg => ArrayNode::Empty,
                    CalcResult::Range { .. } | CalcResult::Array(_) | CalcResult::Lambda(_) => {
                        ArrayNode::Error(Error::VALUE)
                    }
                });
            }
            results.push(found_row);
        }
        CalcResult::Array(results)
    }

    /// The values XLOOKUP searches: a range (clipped to the used area) or a
    /// computed array, either way one row or one column.
    fn xlookup_lookup_array(
        &mut self,
        node: &Node,
        cell: CellReferenceIndex,
    ) -> Result<LookupArray, CalcResult> {
        match self.evaluate_node_in_context(node, cell) {
            CalcResult::Range { left, right } => {
                let down = if left.row == right.row {
                    false
                } else if left.column == right.column {
                    true
                } else {
                    return Err(CalcResult::new_error(
                        Error::ERROR,
                        cell,
                        "Second argument must be a vector".to_string(),
                    ));
                };
                let length = if down {
                    right.row - left.row + 1
                } else {
                    right.column - left.column + 1
                } as usize;
                let (row2, column2) = self
                    .clip_to_used_area(left.sheet, left.row, left.column, right.row, right.column)
                    .map_err(|message| CalcResult::new_error(Error::ERROR, cell, message))?;
                let right = CellReferenceIndex {
                    sheet: left.sheet,
                    row: row2,
                    column: column2,
                };
                Ok(LookupArray {
                    values: self.shared_array(&left, &right, down),
                    down,
                    length,
                })
            }
            CalcResult::Array(rows) => {
                let height = rows.len();
                let width = rows.first().map_or(0, Vec::len);
                if height == 0 || width == 0 || (height != 1 && width != 1) {
                    return Err(CalcResult::new_error(
                        Error::ERROR,
                        cell,
                        "Second argument must be a vector".to_string(),
                    ));
                }
                let values: Vec<CalcResult> = rows
                    .iter()
                    .flatten()
                    .map(|node| array_node_to_calc_result(node, cell))
                    .collect();
                Ok(LookupArray {
                    length: values.len(),
                    values: Arc::new(SearchValues::from(values)),
                    down: height > 1,
                })
            }
            error @ CalcResult::Error { .. } => Err(error),
            _ => Err(CalcResult::new_error(
                Error::NA,
                cell,
                "Range expected".to_string(),
            )),
        }
    }

    /// The item of `returned` at `index` along the lookup direction: a value
    /// when `returned` is one row or one column, else the whole row (or
    /// column) at that position.
    fn xlookup_result(
        &mut self,
        returned: &ReturnArray,
        index: usize,
        down: bool,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        let offset = index as i32;
        match returned {
            ReturnArray::Range { left, right } => {
                let (left, right) = if down {
                    (
                        CellReferenceIndex {
                            row: left.row + offset,
                            ..*left
                        },
                        CellReferenceIndex {
                            row: left.row + offset,
                            ..*right
                        },
                    )
                } else {
                    (
                        CellReferenceIndex {
                            column: left.column + offset,
                            ..*left
                        },
                        CellReferenceIndex {
                            column: left.column + offset,
                            ..*right
                        },
                    )
                };
                if left == right {
                    self.evaluate_cell(left)
                } else {
                    CalcResult::Range { left, right }
                }
            }
            ReturnArray::Array(rows) => {
                let picked: Vec<Vec<ArrayNode>> = if down {
                    rows.get(index).cloned().into_iter().collect()
                } else {
                    rows.iter()
                        .map(|row| row.get(index).cloned().into_iter().collect())
                        .collect()
                };
                match picked.as_slice() {
                    [only] if only.len() == 1 => array_node_to_calc_result(&only[0], cell),
                    _ => CalcResult::Array(picked),
                }
            }
        }
    }
}
