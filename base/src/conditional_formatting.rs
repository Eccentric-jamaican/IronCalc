use std::collections::HashMap;

use crate::conditional_probe::{blank, cell_is, repeat_key, text_rule, Probe};
use crate::expressions::utils::parse_reference_a1;
use crate::formatter::dates::{date_to_serial_number, from_excel_date};
use crate::number_format::{parse_finite_number, to_excel_precision};
use crate::{
    calc_result::CalcResult,
    cell::CellValue,
    cf_types::{
        fresh_rule_id, CfCellResult, CfDataBar, CfIcon, CfRating, CfRule, CfRuleInput, Cfvo,
        ColorScaleThreshold, ConditionalFormatting, ConditionalFormattingView, DataBarAxis,
        DataBarDirection, DataBarFormat, ExtendedStyle, Icon, IconThreshold, PeriodType,
        TextOperator, ValueOperator,
    },
    expressions::types::{CellReferenceIndex, CellReferenceRC},
    types::{Color, Dxf},
    Model,
};

use chrono::{Datelike, Duration, Months, NaiveDate};

// ---------------------------------------------------------------------------
// Free helper functions for CF evaluation
// ---------------------------------------------------------------------------

/// Parses a space-separated sqref like "A1:C3 E5" into a list of (row1,col1,row2,col2) tuples.
fn parse_sqref(sqref: &str) -> Vec<(i32, i32, i32, i32)> {
    sqref
        .split_whitespace()
        .filter_map(parse_range_part)
        .collect()
}

fn parse_range_part(s: &str) -> Option<(i32, i32, i32, i32)> {
    let upper = s.to_uppercase();
    let parts: Vec<&str> = upper.splitn(2, ':').collect();
    match parts.len() {
        1 => {
            let r = parse_reference_a1(parts[0])?;
            Some((r.row, r.column, r.row, r.column))
        }
        2 => {
            let r1 = parse_reference_a1(parts[0])?;
            let r2 = parse_reference_a1(parts[1])?;
            let (row_min, row_max) = (r1.row.min(r2.row), r1.row.max(r2.row));
            let (col_min, col_max) = (r1.column.min(r2.column), r1.column.max(r2.column));
            Some((row_min, col_min, row_max, col_max))
        }
        _ => None,
    }
}

/// Interpolates a color along the color scale for a given value.
fn interpolate_color(v: f64, thresholds: &[f64], colors: &[String]) -> String {
    let n = thresholds.len();
    if n == 0 || colors.len() != n {
        return "#000000".to_string();
    }
    if v <= thresholds[0] {
        return colors[0].clone();
    }
    if v >= thresholds[n - 1] {
        return colors[n - 1].clone();
    }
    for i in 0..n - 1 {
        if v >= thresholds[i] && v <= thresholds[i + 1] {
            let span = thresholds[i + 1] - thresholds[i];
            let t = if span.abs() < f64::EPSILON {
                0.0
            } else {
                (v - thresholds[i]) / span
            };
            return lerp_color(&colors[i], &colors[i + 1], t);
        }
    }
    colors[0].clone()
}

fn lerp_color(c1: &str, c2: &str, t: f64) -> String {
    let (r1, g1, b1) = parse_hex_color(c1);
    let (r2, g2, b2) = parse_hex_color(c2);
    let r = (r1 as f64 + (r2 as f64 - r1 as f64) * t).round() as u8;
    let g = (g1 as f64 + (g2 as f64 - g1 as f64) * t).round() as u8;
    let b = (b1 as f64 + (b2 as f64 - b1 as f64) * t).round() as u8;
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn parse_hex_color(s: &str) -> (u8, u8, u8) {
    let s = s.trim_start_matches('#');
    if s.len() == 6 {
        let r = u8::from_str_radix(&s[0..2], 16).unwrap_or(0);
        let g = u8::from_str_radix(&s[2..4], 16).unwrap_or(0);
        let b = u8::from_str_radix(&s[4..6], 16).unwrap_or(0);
        (r, g, b)
    } else {
        (0, 0, 0)
    }
}

/// Returns the 0-indexed icon position for `v` given the ordered thresholds.
/// The icon with index `i` applies when `v >= thresholds[i]`.
fn compute_icon_index(v: f64, thresholds: &[(f64, bool)]) -> u32 {
    let mut idx = 0u32;
    for (i, &(value, is_strict)) in thresholds.iter().enumerate() {
        if v > value || (v == value && is_strict) {
            idx = i as u32;
        }
    }
    idx
}

/// Parses a date bound of a Between/NotBetween time-period rule: either a
/// date string in any format DATEVALUE accepts (e.g. "2025-04-25",
/// "4/25/2025") or a plain Excel serial number.
fn parse_cf_date_bound(value: &str) -> Option<f64> {
    let trimmed = value.trim();
    if let Ok(serial) = crate::functions::date_and_time::parse_datevalue_text(trimmed) {
        return Some(serial as f64);
    }
    parse_finite_number(trimmed).map(f64::floor)
}

fn has_relative_reference(formula: &str) -> bool {
    let upper = formula.to_uppercase();
    if ["ROW(", "COLUMN(", "OFFSET(", "INDIRECT(", "CELL("]
        .iter()
        .any(|name| upper.contains(name))
    {
        return true;
    }
    let mut quoted = false;
    let mut run = String::new();
    let mut runs = Vec::new();
    for character in formula.chars().chain(std::iter::once(' ')) {
        if character == '"' {
            quoted = !quoted;
            run.clear();
            continue;
        }
        if quoted {
            continue;
        }
        if character.is_ascii_alphanumeric() || character == '$' {
            run.push(character);
        } else if !run.is_empty() {
            runs.push(std::mem::take(&mut run));
        }
    }
    runs.iter().any(|run| {
        let body = run.strip_prefix('$');
        let (column_absolute, rest) = match body {
            Some(rest) => (true, rest),
            None => (false, run.as_str()),
        };
        let letters = rest.chars().take_while(char::is_ascii_alphabetic).count();
        if !(1..=3).contains(&letters) {
            return false;
        }
        let after = &rest[letters..];
        let (row_absolute, digits) = match after.strip_prefix('$') {
            Some(digits) => (true, digits),
            None => (false, after),
        };
        !digits.is_empty()
            && digits.chars().all(|c| c.is_ascii_digit())
            && !(column_absolute && row_absolute)
    })
}

/// A rule over more cells than this is checked only inside the sheet's used area, so
/// a rule on a whole column does not make a result for each of its million cells.
pub const MOST_CELLS_BEYOND_THE_USED_AREA: i64 = 100_000;

impl<'a> Model<'a> {
    /// Evaluates all conditional formatting rules for the workbook.
    ///
    /// Iterates every worksheet's CF rules in priority order (lowest priority number,
    /// processed last). The result for each cell is stored in
    /// `cf_cache` and consumed by `get_extended_style_for_cell`.
    pub fn evaluate_conditional_formatting(&mut self) {
        self.cf_cache.clear();
        let sheet_count = self.workbook.worksheets.len();
        for sheet_idx in 0..sheet_count {
            let mut cfs = self.workbook.worksheets[sheet_idx]
                .conditional_formatting
                .clone();
            // Lower priority number = higher priority; process high-priority first so that
            // the first writer into cf_cache wins.
            cfs.sort_by_key(|cf| cf.priority);
            let mut used = None;
            for cf in cfs {
                let mut ranges = parse_sqref(&cf.range);
                if ranges.is_empty() {
                    continue;
                }
                if !matches!(cf.cf_rule, CfRule::Formula { .. }) {
                    let area = *used.get_or_insert_with(|| {
                        let dimension = self.workbook.worksheets[sheet_idx].dimension();
                        (dimension.max_row, dimension.max_column)
                    });
                    ranges = ranges
                        .into_iter()
                        .filter_map(|(r1, c1, r2, c2)| {
                            let cells = i64::from(r2 - r1 + 1) * i64::from(c2 - c1 + 1);
                            if cells <= MOST_CELLS_BEYOND_THE_USED_AREA {
                                return Some((r1, c1, r2, c2));
                            }
                            let (r2, c2) = (r2.min(area.0), c2.min(area.1));
                            (r1 <= r2 && c1 <= c2).then_some((r1, c1, r2, c2))
                        })
                        .collect();
                    if ranges.is_empty() {
                        continue;
                    }
                }
                self.apply_cf_rule(sheet_idx as u32, &cf.cf_rule, &ranges);
            }
        }
    }

    // -----------------------------------------------------------------------
    // CF evaluation helpers
    // -----------------------------------------------------------------------

    fn apply_cf_rule(&mut self, sheet: u32, rule: &CfRule, ranges: &[(i32, i32, i32, i32)]) {
        match rule {
            CfRule::ColorScale { thresholds } => {
                self.apply_cf_color_scale(sheet, thresholds, ranges);
            }
            CfRule::CellIs {
                operator,
                formula,
                formula2,
                dxf_id,
                stop_if_true,
            } => {
                self.apply_cf_cell_is(
                    sheet,
                    operator,
                    formula,
                    formula2.as_deref(),
                    *dxf_id,
                    *stop_if_true,
                    ranges,
                );
            }
            CfRule::Formula {
                formula,
                dxf_id,
                stop_if_true,
            } => {
                self.apply_cf_formula(sheet, formula, *dxf_id, *stop_if_true, ranges);
            }
            CfRule::DuplicateValues {
                dxf_id,
                stop_if_true,
            } => {
                self.apply_cf_duplicate_values(sheet, *dxf_id, *stop_if_true, ranges);
            }
            CfRule::AboveAverage {
                dxf_id,
                stop_if_true,
                equal_average,
                std_dev,
            } => {
                self.apply_cf_average(
                    sheet,
                    *dxf_id,
                    true,
                    *equal_average,
                    *std_dev,
                    *stop_if_true,
                    ranges,
                );
            }
            CfRule::BelowAverage {
                dxf_id,
                stop_if_true,
                equal_average,
                std_dev,
            } => {
                self.apply_cf_average(
                    sheet,
                    *dxf_id,
                    false,
                    *equal_average,
                    *std_dev,
                    *stop_if_true,
                    ranges,
                );
            }
            CfRule::Top10 {
                rank,
                percent,
                dxf_id,
                stop_if_true,
            } => {
                self.apply_cf_top_n(
                    sheet,
                    *rank,
                    *percent,
                    false,
                    *dxf_id,
                    *stop_if_true,
                    ranges,
                );
            }
            CfRule::Bottom10 {
                rank,
                percent,
                dxf_id,
                stop_if_true,
            } => {
                self.apply_cf_top_n(sheet, *rank, *percent, true, *dxf_id, *stop_if_true, ranges);
            }
            CfRule::DataBar {
                min,
                max,
                positive_color,
                negative_color,
                is_gradient,
                show_value,
                format,
            } => {
                self.apply_cf_data_bar(
                    sheet,
                    min.as_ref(),
                    max.as_ref(),
                    positive_color,
                    negative_color,
                    *is_gradient,
                    *show_value,
                    format,
                    ranges,
                );
            }
            CfRule::IconSet {
                thresholds,
                show_value,
                format,
            } => {
                self.apply_cf_icon_set(sheet, thresholds, *show_value, format.reverse, ranges);
            }
            CfRule::Text {
                operator,
                value,
                dxf_id,
                stop_if_true,
            } => {
                self.apply_cf_text(sheet, operator, value, *dxf_id, *stop_if_true, ranges);
            }
            CfRule::UniqueValues {
                dxf_id,
                stop_if_true,
            } => {
                self.apply_cf_unique_values(sheet, *dxf_id, *stop_if_true, ranges);
            }
            CfRule::TimePeriod {
                time_period,
                date1,
                date2,
                dxf_id,
                stop_if_true,
            } => {
                self.apply_cf_time_period(
                    sheet,
                    time_period,
                    date1.as_deref(),
                    date2.as_deref(),
                    *dxf_id,
                    *stop_if_true,
                    ranges,
                );
            }
            CfRule::IconRating {
                icon,
                color,
                show_value,
                thresholds,
                format,
            } => {
                self.apply_cf_icon_rating(
                    sheet,
                    icon,
                    color,
                    thresholds,
                    *show_value,
                    format.reverse,
                    ranges,
                );
            }
            CfRule::Blanks {
                dxf_id,
                stop_if_true,
            } => {
                self.apply_cf_blanks(sheet, *dxf_id, false, *stop_if_true, ranges);
            }
            CfRule::NotBlanks {
                dxf_id,
                stop_if_true,
            } => {
                self.apply_cf_blanks(sheet, *dxf_id, true, *stop_if_true, ranges);
            }
            CfRule::Errors {
                dxf_id,
                stop_if_true,
            } => {
                self.apply_cf_errors(sheet, *dxf_id, false, *stop_if_true, ranges);
            }
            CfRule::NoErrors {
                dxf_id,
                stop_if_true,
            } => {
                self.apply_cf_errors(sheet, *dxf_id, true, *stop_if_true, ranges);
            }
        }
    }

    fn update_cf_cache(
        &mut self,
        sheet: u32,
        row: i32,
        col: i32,
        result: CfCellResult,
        stop_if_true: bool,
    ) {
        if stop_if_true {
            // Replace any lower-priority results already in the cache for this cell.
            self.cf_cache.insert((sheet, row, col), vec![result]);
        } else {
            self.cf_cache
                .entry((sheet, row, col))
                .or_default()
                .push(result);
        }
    }

    fn probe(&self, sheet: u32, row: i32, col: i32) -> Probe {
        let Ok(worksheet) = self.workbook.worksheet(sheet) else {
            return Probe::Empty;
        };
        let Some(cell) = worksheet.cell(row, col) else {
            return Probe::Empty;
        };
        match cell.value(&self.workbook.shared_strings, self.language) {
            CellValue::None => Probe::Empty,
            CellValue::Number(number) => Probe::Number(number),
            CellValue::Boolean(value) => Probe::Logical(value),
            CellValue::String(text) => {
                if cell.get_type() == crate::types::CellType::ErrorValue {
                    Probe::Error(text)
                } else {
                    Probe::Text(text)
                }
            }
        }
    }

    fn threshold_node(
        &mut self,
        formula: &str,
        sheet: u32,
        ranges: &[(i32, i32, i32, i32)],
    ) -> Option<(crate::expressions::parser::Node, bool)> {
        let body = formula.trim().strip_prefix('=').unwrap_or(formula.trim());
        if body.is_empty() {
            return None;
        }
        let (anchor_row, anchor_col) = ranges
            .iter()
            .map(|&(r1, c1, _, _)| (r1, c1))
            .reduce(|(r, c), (r1, c1)| (r.min(r1), c.min(c1)))?;
        let sheet_name = self.workbook.worksheets.get(sheet as usize)?.get_name();
        let context = CellReferenceRC {
            sheet: sheet_name,
            row: anchor_row,
            column: anchor_col,
        };
        let node = self.parse_internal_formula(body, &context);
        Some((node, has_relative_reference(body)))
    }

    fn threshold_value(
        &mut self,
        node: &crate::expressions::parser::Node,
        at: CellReferenceIndex,
    ) -> Probe {
        match self.evaluate_node_in_context(node, at) {
            CalcResult::Number(number) => Probe::Number(number),
            CalcResult::String(text) => Probe::Text(text),
            CalcResult::Boolean(value) => Probe::Logical(value),
            CalcResult::EmptyCell | CalcResult::EmptyArg => Probe::Empty,
            CalcResult::Range { left, right } if left == right => {
                self.probe(left.sheet, left.row, left.column)
            }
            CalcResult::Error { message, .. } => Probe::Error(message),
            _ => Probe::Error(String::new()),
        }
    }

    /// Collects all numeric values from the given set of ranges on `sheet`.
    fn collect_numeric_values(&self, sheet: u32, ranges: &[(i32, i32, i32, i32)]) -> Vec<f64> {
        let mut values = Vec::new();
        for &(r1, c1, r2, c2) in ranges {
            for row in r1..=r2 {
                for col in c1..=c2 {
                    if let Ok(CellValue::Number(n)) = self.get_cell_value_by_index(sheet, row, col)
                    {
                        values.push(n);
                    }
                }
            }
        }
        values
    }

    /// Resolves a Cfvo threshold to a concrete f64 value.
    fn resolve_cfvo(&mut self, cfvo: &Cfvo, values: &[f64], sheet: u32) -> f64 {
        match cfvo {
            Cfvo::Min => values.iter().cloned().fold(f64::INFINITY, f64::min),
            Cfvo::Max => values.iter().cloned().fold(f64::NEG_INFINITY, f64::max),
            Cfvo::Number(n) => *n,
            Cfvo::Percent(p) => {
                if values.is_empty() {
                    return 0.0;
                }
                let min = values.iter().cloned().fold(f64::INFINITY, f64::min);
                let max = values.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
                let p = *p;
                min + (max - min) * p / 100.0
            }
            Cfvo::Percentile(p) => {
                if values.is_empty() {
                    return 0.0;
                }
                let mut sorted = values.to_vec();
                sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                let idx = ((p / 100.0) * (sorted.len() - 1) as f64).floor() as usize;
                sorted[idx.min(sorted.len() - 1)]
            }
            Cfvo::Formula(f) => self.evaluate_formula(f, sheet).unwrap_or(0.0),
        }
    }

    fn apply_cf_color_scale(
        &mut self,
        sheet: u32,
        thresholds: &[ColorScaleThreshold],
        ranges: &[(i32, i32, i32, i32)],
    ) {
        if thresholds.len() < 2 {
            return;
        }
        let values = self.collect_numeric_values(sheet, ranges);
        if values.is_empty() {
            return;
        }
        let colors: Vec<String> = thresholds
            .iter()
            .map(|t| t.color.to_rgb(&self.workbook.theme))
            .collect();
        let mut stops: Vec<f64> = Vec::with_capacity(thresholds.len());
        for t in thresholds {
            stops.push(self.resolve_cfvo(&t.cfvo, &values, sheet));
        }
        // Excel sorts only the threshold values, keeping colors at their original
        // positional indices. A formula cfvo that resolves out-of-order (e.g. $G$13=0
        // appearing after cfvo num=20) must be sorted into place while color[i] still
        // maps to the i-th stop in sorted order.
        stops.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

        for &(r1, c1, r2, c2) in ranges {
            for row in r1..=r2 {
                for col in c1..=c2 {
                    if let Ok(CellValue::Number(v)) = self.get_cell_value_by_index(sheet, row, col)
                    {
                        let color = interpolate_color(v, &stops, &colors);
                        self.update_cf_cache(
                            sheet,
                            row,
                            col,
                            CfCellResult::ColorScale(Color::Rgb(color)),
                            false,
                        );
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_cf_data_bar(
        &mut self,
        sheet: u32,
        min: Option<&Cfvo>,
        max: Option<&Cfvo>,
        positive_color: &Color,
        negative_color: &Color,
        is_gradient: bool,
        show_value: bool,
        format: &DataBarFormat,
        ranges: &[(i32, i32, i32, i32)],
    ) {
        let values = self.collect_numeric_values(sheet, ranges);
        if values.is_empty() {
            return;
        }
        let min_val = match min {
            Some(cfvo) => self.resolve_cfvo(cfvo, &values, sheet),
            None => values.iter().cloned().fold(0.0_f64, f64::min),
        };
        let max_val = match max {
            Some(cfvo) => self.resolve_cfvo(cfvo, &values, sheet),
            None => values.iter().cloned().fold(0.0_f64, f64::max),
        };
        let span = max_val - min_val;
        if span.abs() < f64::EPSILON {
            return;
        }
        let x14 = format.x14.as_ref();
        let (shortest, longest) = match x14 {
            Some(x14) => (f64::from(x14.min_length), f64::from(x14.max_length)),
            None => (
                f64::from(format.min_length.unwrap_or(10)),
                f64::from(format.max_length.unwrap_or(90)),
            ),
        };
        let lengthened =
            |share: f64| (shortest + (longest - shortest) * share.clamp(0.0, 1.0)) / 100.0;
        let axis = x14.map_or(DataBarAxis::Automatic, |x14| x14.axis.clone());
        let axis_position = match (x14, &axis) {
            (None, _) | (_, DataBarAxis::None) => 0.0,
            (_, DataBarAxis::Middle) => 0.5,
            (_, DataBarAxis::Automatic) => (-min_val / span).clamp(0.0, 1.0),
        };
        let negative = match x14 {
            Some(x14) if x14.negative_same_as_positive => positive_color.clone(),
            _ => negative_color.clone(),
        };
        let border_color = x14.filter(|x14| x14.border).map(|x14| {
            x14.border_color
                .clone()
                .unwrap_or_else(|| positive_color.clone())
        });
        let negative_border_color = x14.filter(|x14| x14.border).map(|x14| {
            if x14.negative_border_same_as_positive {
                border_color
                    .clone()
                    .unwrap_or_else(|| positive_color.clone())
            } else {
                x14.negative_border_color
                    .clone()
                    .unwrap_or_else(|| negative.clone())
            }
        });
        let axis_color = x14.and_then(|x14| x14.axis_color.clone());
        let direction = x14.map_or(DataBarDirection::Context, |x14| x14.direction.clone());
        let absolute_most = min_val.abs().max(max_val.abs());

        for &(r1, c1, r2, c2) in ranges {
            for row in r1..=r2 {
                for col in c1..=c2 {
                    if let Ok(CellValue::Number(v)) = self.get_cell_value_by_index(sheet, row, col)
                    {
                        let unscaled = ((v - min_val) / span).clamp(0.0, 1.0);
                        let at = match (x14, &axis) {
                            (None, _) => lengthened(unscaled),
                            (_, DataBarAxis::None) => lengthened(if absolute_most > 0.0 {
                                v.abs() / absolute_most
                            } else {
                                0.0
                            }),
                            (_, DataBarAxis::Middle) => {
                                if v >= 0.0 {
                                    0.5 + 0.5
                                        * lengthened(if max_val > 0.0 { v / max_val } else { 0.0 })
                                } else {
                                    0.5 - 0.5
                                        * lengthened(if min_val < 0.0 { v / min_val } else { 0.0 })
                                }
                            }
                            (_, DataBarAxis::Automatic) => {
                                if unscaled >= axis_position {
                                    let room = 1.0 - axis_position;
                                    let share = if room > 0.0 {
                                        (unscaled - axis_position) / room
                                    } else {
                                        0.0
                                    };
                                    axis_position + room * lengthened(share)
                                } else {
                                    let room = axis_position;
                                    let share = if room > 0.0 {
                                        (axis_position - unscaled) / room
                                    } else {
                                        0.0
                                    };
                                    axis_position - room * lengthened(share)
                                }
                            }
                        };
                        self.update_cf_cache(
                            sheet,
                            row,
                            col,
                            CfCellResult::DataBar {
                                positive_color: positive_color.clone(),
                                negative_color: negative.clone(),
                                is_gradient,
                                value: at,
                                axis_position,
                                show_value,
                                negative: x14.is_some() && v < 0.0,
                                x14: x14.is_some(),
                                border_color: border_color.clone(),
                                negative_border_color: negative_border_color.clone(),
                                axis_color: axis_color.clone(),
                                axis: axis.clone(),
                                direction: direction.clone(),
                            },
                            false,
                        );
                    }
                }
            }
        }
    }

    fn apply_cf_icon_set(
        &mut self,
        sheet: u32,
        thresholds: &[IconThreshold],
        show_value: bool,
        reverse: bool,
        ranges: &[(i32, i32, i32, i32)],
    ) {
        if thresholds.is_empty() {
            return;
        }
        let values = self.collect_numeric_values(sheet, ranges);
        let stops: Vec<(f64, bool)> = thresholds
            .iter()
            .map(|t| (self.resolve_cfvo(&t.cfvo, &values, sheet), t.is_strict))
            .collect();
        let n = thresholds.len();

        for &(r1, c1, r2, c2) in ranges {
            for row in r1..=r2 {
                for col in c1..=c2 {
                    if let Ok(CellValue::Number(v)) = self.get_cell_value_by_index(sheet, row, col)
                    {
                        let idx = (compute_icon_index(v, &stops) as usize).min(n - 1);
                        let idx = if reverse { n - 1 - idx } else { idx };
                        self.update_cf_cache(
                            sheet,
                            row,
                            col,
                            CfCellResult::Icon {
                                icon: thresholds[idx].icon.clone(),
                                color: thresholds[idx].color.clone(),
                                show_value,
                            },
                            false,
                        );
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_cf_icon_rating(
        &mut self,
        sheet: u32,
        icon: &Icon,
        color: &Color,
        thresholds: &[(Cfvo, bool)],
        show_value: bool,
        reverse: bool,
        ranges: &[(i32, i32, i32, i32)],
    ) {
        if thresholds.is_empty() {
            return;
        }
        let max = thresholds.len() as u32;

        let values = self.collect_numeric_values(sheet, ranges);
        let resolved: Vec<(f64, bool)> = thresholds
            .iter()
            .map(|(cfvo, is_strict)| (self.resolve_cfvo(cfvo, &values, sheet), *is_strict))
            .collect();

        for &(r1, c1, r2, c2) in ranges {
            for row in r1..=r2 {
                for col in c1..=c2 {
                    if let Ok(CellValue::Number(v)) = self.get_cell_value_by_index(sheet, row, col)
                    {
                        let mut count = 0u32;
                        for &(threshold_val, is_strict) in resolved.iter().rev() {
                            let exceeds = if is_strict {
                                v >= threshold_val
                            } else {
                                v > threshold_val
                            };
                            if exceeds {
                                count += 1;
                            }
                        }
                        let count = count.min(max);
                        let count = if reverse && count > 0 {
                            max + 1 - count
                        } else {
                            count
                        };
                        self.update_cf_cache(
                            sheet,
                            row,
                            col,
                            CfCellResult::Rating {
                                icon: icon.clone(),
                                count,
                                max,
                                color: color.clone(),
                                show_value,
                            },
                            false,
                        );
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_cf_cell_is(
        &mut self,
        sheet: u32,
        operator: &ValueOperator,
        formula: &str,
        formula2: Option<&str>,
        dxf_id: u32,
        stop_if_true: bool,
        ranges: &[(i32, i32, i32, i32)],
    ) {
        let Some(first) = self.threshold_node(formula, sheet, ranges) else {
            return;
        };
        let second = formula2.and_then(|formula| self.threshold_node(formula, sheet, ranges));
        let per_cell = first.1 || second.as_ref().is_some_and(|node| node.1);
        let (mut first_bound, mut second_bound) = (None, None);
        for &(r1, c1, r2, c2) in ranges {
            for row in r1..=r2 {
                for col in c1..=c2 {
                    if per_cell || first_bound.is_none() {
                        let at = CellReferenceIndex {
                            sheet,
                            row,
                            column: col,
                        };
                        first_bound = Some(self.threshold_value(&first.0, at));
                        second_bound = second
                            .as_ref()
                            .map(|node| self.threshold_value(&node.0, at));
                    }
                    let Some(bound) = &first_bound else {
                        continue;
                    };
                    let cell = self.probe(sheet, row, col);
                    if cell_is(operator, &cell, bound, second_bound.as_ref()) {
                        self.update_cf_cache(
                            sheet,
                            row,
                            col,
                            CfCellResult::Dxf(dxf_id),
                            stop_if_true,
                        );
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_cf_average(
        &mut self,
        sheet: u32,
        dxf_id: u32,
        above: bool,
        equal_average: bool,
        std_dev: u32,
        stop_if_true: bool,
        ranges: &[(i32, i32, i32, i32)],
    ) {
        let values = self.collect_numeric_values(sheet, ranges);
        if values.is_empty() {
            return;
        }
        let count = values.len() as f64;
        let average = values.iter().sum::<f64>() / count;
        let deviation = (values.iter().map(|v| (v - average).powi(2)).sum::<f64>() / count).sqrt();
        let bound = if above {
            average + f64::from(std_dev) * deviation
        } else {
            average - f64::from(std_dev) * deviation
        };
        let bound = to_excel_precision(bound, 15);

        for &(r1, c1, r2, c2) in ranges {
            for row in r1..=r2 {
                for col in c1..=c2 {
                    if let Ok(CellValue::Number(v)) = self.get_cell_value_by_index(sheet, row, col)
                    {
                        let v = to_excel_precision(v, 15);
                        let hit = match (above, equal_average) {
                            (true, false) => v > bound,
                            (true, true) => v >= bound,
                            (false, false) => v < bound,
                            (false, true) => v <= bound,
                        };
                        if hit && self.probe(sheet, row, col) != Probe::Empty {
                            self.update_cf_cache(
                                sheet,
                                row,
                                col,
                                CfCellResult::Dxf(dxf_id),
                                stop_if_true,
                            );
                        }
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_cf_top_n(
        &mut self,
        sheet: u32,
        rank: u32,
        percent: bool,
        bottom: bool,
        dxf_id: u32,
        stop_if_true: bool,
        ranges: &[(i32, i32, i32, i32)],
    ) {
        let values = self.collect_numeric_values(sheet, ranges);
        if values.is_empty() {
            return;
        }
        let n = if percent {
            ((rank as f64 / 100.0) * values.len() as f64).floor() as usize
        } else {
            rank as usize
        }
        .max(1);

        let mut sorted = values.clone();
        if bottom {
            sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        } else {
            sorted.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
        }
        let threshold = sorted[n.min(sorted.len()) - 1];

        for &(r1, c1, r2, c2) in ranges {
            for row in r1..=r2 {
                for col in c1..=c2 {
                    if let Ok(CellValue::Number(v)) = self.get_cell_value_by_index(sheet, row, col)
                    {
                        let matches = if bottom {
                            v <= threshold
                        } else {
                            v >= threshold
                        };
                        if matches {
                            self.update_cf_cache(
                                sheet,
                                row,
                                col,
                                CfCellResult::Dxf(dxf_id),
                                stop_if_true,
                            );
                        }
                    }
                }
            }
        }
    }

    fn apply_cf_text(
        &mut self,
        sheet: u32,
        operator: &TextOperator,
        value: &str,
        dxf_id: u32,
        stop_if_true: bool,
        ranges: &[(i32, i32, i32, i32)],
    ) {
        for &(r1, c1, r2, c2) in ranges {
            for row in r1..=r2 {
                for col in c1..=c2 {
                    let cell = self.probe(sheet, row, col);
                    if text_rule(operator, &cell, value) {
                        self.update_cf_cache(
                            sheet,
                            row,
                            col,
                            CfCellResult::Dxf(dxf_id),
                            stop_if_true,
                        );
                    }
                }
            }
        }
    }

    /// Evaluates a boolean CF formula rule across the given ranges.
    ///
    /// The formula is parsed once using the top-left cell of the first range as the parse
    /// anchor.
    fn apply_cf_formula(
        &mut self,
        sheet: u32,
        formula: &str,
        dxf_id: u32,
        stop_if_true: bool,
        ranges: &[(i32, i32, i32, i32)],
    ) {
        // The parse anchor is the top-left of the bounding box of *all* areas:
        // the minimum row and minimum column across every range. For a
        // single-area rule this is just its top-left, but for a multiple-areas
        // rule like "D4:D8 B10:D10" the anchor is B4 (min row 4, min col 2),
        // not the first area's top-left (D4).
        let Some((anchor_row, anchor_col)) = ranges
            .iter()
            .map(|&(r1, c1, _, _)| (r1, c1))
            .reduce(|(r, c), (r1, c1)| (r.min(r1), c.min(c1)))
        else {
            return;
        };
        let body = formula.trim().strip_prefix('=').unwrap_or(formula.trim());
        if body.is_empty() {
            return;
        }
        let sheet_name = match self.workbook.worksheets.get(sheet as usize) {
            Some(ws) => ws.get_name(),
            None => return,
        };
        let context_rc = CellReferenceRC {
            sheet: sheet_name,
            row: anchor_row,
            column: anchor_col,
        };
        // CF formulas are stored internally in English.
        let node = self.parse_internal_formula(body, &context_rc);

        for &(r1, c1, r2, c2) in ranges {
            for row in r1..=r2 {
                for column in c1..=c2 {
                    let ctx = CellReferenceIndex { sheet, row, column };
                    let matches = match self.evaluate_node_in_context(&node, ctx) {
                        CalcResult::Number(n) => n != 0.0,
                        CalcResult::Boolean(b) => b,
                        _ => false,
                    };
                    if matches {
                        self.update_cf_cache(
                            sheet,
                            row,
                            column,
                            CfCellResult::Dxf(dxf_id),
                            stop_if_true,
                        );
                    }
                }
            }
        }
    }

    fn apply_cf_unique_values(
        &mut self,
        sheet: u32,
        dxf_id: u32,
        stop_if_true: bool,
        ranges: &[(i32, i32, i32, i32)],
    ) {
        let mut counts: HashMap<String, u32> = HashMap::new();
        for &(r1, c1, r2, c2) in ranges {
            for row in r1..=r2 {
                for col in c1..=c2 {
                    if let Some(key) = repeat_key(&self.probe(sheet, row, col)) {
                        *counts.entry(key).or_insert(0) += 1;
                    }
                }
            }
        }
        for &(r1, c1, r2, c2) in ranges {
            for row in r1..=r2 {
                for col in c1..=c2 {
                    let Some(key) = repeat_key(&self.probe(sheet, row, col)) else {
                        continue;
                    };
                    let count = counts.get(&key).copied().unwrap_or(0);
                    if count == 1 {
                        self.update_cf_cache(
                            sheet,
                            row,
                            col,
                            CfCellResult::Dxf(dxf_id),
                            stop_if_true,
                        );
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_cf_time_period(
        &mut self,
        sheet: u32,
        period: &PeriodType,
        date1: Option<&str>,
        date2: Option<&str>,
        dxf_id: u32,
        stop_if_true: bool,
        ranges: &[(i32, i32, i32, i32)],
    ) {
        let today_serial = match crate::tz::excel_serial_for_now(&self.tz) {
            Some(s) => s.floor() as i64,
            None => return,
        };
        let today = match from_excel_date(today_serial) {
            Ok(d) => d,
            Err(_) => return,
        };

        let serial_of = |d: NaiveDate| -> f64 {
            date_to_serial_number(d.day(), d.month(), d.year()).unwrap_or(0) as f64
        };

        let range: (f64, f64) = match period {
            PeriodType::Yesterday => {
                let s = today_serial as f64 - 1.0;
                (s, s)
            }
            PeriodType::Today => (today_serial as f64, today_serial as f64),
            PeriodType::Tomorrow => {
                let s = today_serial as f64 + 1.0;
                (s, s)
            }
            PeriodType::Last7Days => (today_serial as f64 - 6.0, today_serial as f64),
            PeriodType::Next7Days => (today_serial as f64, today_serial as f64 + 6.0),
            PeriodType::LastWeek => {
                let dow = today.weekday().num_days_from_monday() as i64;
                let this_mon = today - Duration::days(dow);
                let last_mon = this_mon - Duration::days(7);
                let last_sun = this_mon - Duration::days(1);
                (serial_of(last_mon), serial_of(last_sun))
            }
            PeriodType::ThisWeek => {
                let dow = today.weekday().num_days_from_monday() as i64;
                let this_mon = today - Duration::days(dow);
                let this_sun = this_mon + Duration::days(6);
                (serial_of(this_mon), serial_of(this_sun))
            }
            PeriodType::NextWeek => {
                let dow = today.weekday().num_days_from_monday() as i64;
                let next_mon = today - Duration::days(dow) + Duration::days(7);
                let next_sun = next_mon + Duration::days(6);
                (serial_of(next_mon), serial_of(next_sun))
            }
            PeriodType::LastMonth => {
                let Some(this_month_start) =
                    NaiveDate::from_ymd_opt(today.year(), today.month(), 1)
                else {
                    return;
                };
                let last_month_end = this_month_start - Duration::days(1);
                let Some(last_month_start) =
                    NaiveDate::from_ymd_opt(last_month_end.year(), last_month_end.month(), 1)
                else {
                    return;
                };
                (serial_of(last_month_start), serial_of(last_month_end))
            }
            PeriodType::ThisMonth => {
                let Some(start) = NaiveDate::from_ymd_opt(today.year(), today.month(), 1) else {
                    return;
                };
                let end = start + Months::new(1) - Duration::days(1);
                (serial_of(start), serial_of(end))
            }
            PeriodType::NextMonth => {
                let Some(this_start) = NaiveDate::from_ymd_opt(today.year(), today.month(), 1)
                else {
                    return;
                };
                let next_start = this_start + Months::new(1);
                let next_end = next_start + Months::new(1) - Duration::days(1);
                (serial_of(next_start), serial_of(next_end))
            }
            PeriodType::LastYear => {
                let y = today.year() - 1;
                let Some(start) = NaiveDate::from_ymd_opt(y, 1, 1) else {
                    return;
                };
                let Some(end) = NaiveDate::from_ymd_opt(y, 12, 31) else {
                    return;
                };
                (serial_of(start), serial_of(end))
            }
            PeriodType::ThisYear => {
                let y = today.year();
                let Some(start) = NaiveDate::from_ymd_opt(y, 1, 1) else {
                    return;
                };
                let Some(end) = NaiveDate::from_ymd_opt(y, 12, 31) else {
                    return;
                };
                (serial_of(start), serial_of(end))
            }
            PeriodType::NextYear => {
                let y = today.year() + 1;
                let Some(start) = NaiveDate::from_ymd_opt(y, 1, 1) else {
                    return;
                };
                let Some(end) = NaiveDate::from_ymd_opt(y, 12, 31) else {
                    return;
                };
                (serial_of(start), serial_of(end))
            }
            PeriodType::Between | PeriodType::NotBetween => {
                let (Some(d1), Some(d2)) = (date1, date2) else {
                    return;
                };
                let (Some(s1), Some(s2)) = (parse_cf_date_bound(d1), parse_cf_date_bound(d2))
                else {
                    return;
                };
                (s1.min(s2), s1.max(s2))
            }
        };
        let negate = matches!(period, PeriodType::NotBetween);

        for &(r1, c1, r2, c2) in ranges {
            for row in r1..=r2 {
                for col in c1..=c2 {
                    if let Ok(CellValue::Number(v)) = self.get_cell_value_by_index(sheet, row, col)
                    {
                        let day = v.floor();
                        let inside = day >= range.0 && day <= range.1;
                        if inside != negate {
                            self.update_cf_cache(
                                sheet,
                                row,
                                col,
                                CfCellResult::Dxf(dxf_id),
                                stop_if_true,
                            );
                        }
                    }
                }
            }
        }
    }

    fn apply_cf_duplicate_values(
        &mut self,
        sheet: u32,
        dxf_id: u32,
        stop_if_true: bool,
        ranges: &[(i32, i32, i32, i32)],
    ) {
        let mut counts: HashMap<String, u32> = HashMap::new();
        for &(r1, c1, r2, c2) in ranges {
            for row in r1..=r2 {
                for col in c1..=c2 {
                    if let Some(key) = repeat_key(&self.probe(sheet, row, col)) {
                        *counts.entry(key).or_insert(0) += 1;
                    }
                }
            }
        }
        for &(r1, c1, r2, c2) in ranges {
            for row in r1..=r2 {
                for col in c1..=c2 {
                    let Some(key) = repeat_key(&self.probe(sheet, row, col)) else {
                        continue;
                    };
                    let count = counts.get(&key).copied().unwrap_or(0);
                    if count > 1 {
                        self.update_cf_cache(
                            sheet,
                            row,
                            col,
                            CfCellResult::Dxf(dxf_id),
                            stop_if_true,
                        );
                    }
                }
            }
        }
    }

    fn apply_cf_blanks(
        &mut self,
        sheet: u32,
        dxf_id: u32,
        invert: bool,
        stop_if_true: bool,
        ranges: &[(i32, i32, i32, i32)],
    ) {
        for &(r1, c1, r2, c2) in ranges {
            for row in r1..=r2 {
                for col in c1..=c2 {
                    let Some(is_blank) = blank(&self.probe(sheet, row, col)) else {
                        continue;
                    };
                    if is_blank != invert {
                        self.update_cf_cache(
                            sheet,
                            row,
                            col,
                            CfCellResult::Dxf(dxf_id),
                            stop_if_true,
                        );
                    }
                }
            }
        }
    }

    fn apply_cf_errors(
        &mut self,
        sheet: u32,
        dxf_id: u32,
        invert: bool,
        stop_if_true: bool,
        ranges: &[(i32, i32, i32, i32)],
    ) {
        for &(r1, c1, r2, c2) in ranges {
            for row in r1..=r2 {
                for col in c1..=c2 {
                    let is_error = matches!(self.probe(sheet, row, col), Probe::Error(_));
                    if is_error != invert {
                        self.update_cf_cache(
                            sheet,
                            row,
                            col,
                            CfCellResult::Dxf(dxf_id),
                            stop_if_true,
                        );
                    }
                }
            }
        }
    }

    // -----------------------------------------------------------------------

    /// The cells of `sheet` that a conditional format matched at the last
    /// evaluation, as `(row, column)` sorted by row and then column.
    pub fn conditional_cells(&self, sheet: u32) -> Vec<(i32, i32)> {
        let mut cells: Vec<(i32, i32)> = self
            .cf_cache
            .keys()
            .filter(|(at_sheet, _, _)| *at_sheet == sheet)
            .map(|(_, row, column)| (*row, *column))
            .collect();
        cells.sort_unstable();
        cells
    }

    /// Gives each rule that has no id one, in priority order, so a sheet read from
    /// bytes written before ids existed names its rules the same way every time.
    pub fn name_unnamed_conditional_formats(&mut self) {
        for worksheet in &mut self.workbook.worksheets {
            for (index, rule) in worksheet.conditional_formatting.iter_mut().enumerate() {
                if rule.id.is_empty() {
                    rule.id = format!("r{}-{index}", rule.priority);
                }
            }
        }
    }

    /// Returns the extended cell style for (`sheet`, `row`, `column`), including
    /// any conditional-formatting overlay computed by the last evaluate() call.
    pub fn get_extended_style_for_cell(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<ExtendedStyle, String> {
        let base = self.get_style_for_cell(sheet, row, column)?;
        let extended = match self.cf_cache.get(&(sheet, row, column)) {
            Some(c) => c,
            None => {
                return Ok(ExtendedStyle {
                    style: base,
                    icon: None,
                    data_bar: None,
                    rating: None,
                })
            }
        };
        let mut style = base;
        let mut icon = None;
        let mut data_bar = None;
        let mut rating = None;
        // `extended` contains the cached conditional-formatting results for this cell in the
        // order produced by the evaluator. Dxf results accumulate as we iterate; for exclusive
        // types (ColorScale, DataBar, Icon, Rating), the last assignment in this evaluated
        // result order wins.
        for cf_result in extended {
            match cf_result {
                CfCellResult::Dxf(dxf_id) => {
                    if let Some(dxf) = self.workbook.styles.dxfs.get(*dxf_id as usize) {
                        style = dxf.apply_to(&style);
                    }
                }
                CfCellResult::ColorScale(color) => {
                    style.fill.color = color.clone();
                }
                CfCellResult::DataBar {
                    positive_color,
                    negative_color,
                    is_gradient,
                    value,
                    axis_position,
                    show_value,
                    negative,
                    x14,
                    border_color,
                    negative_border_color,
                    axis_color,
                    axis,
                    direction,
                } => {
                    data_bar = Some(CfDataBar {
                        positive_color: positive_color.clone(),
                        negative_color: negative_color.clone(),
                        is_gradient: *is_gradient,
                        value: *value,
                        axis_position: *axis_position,
                        show_value: *show_value,
                        negative: *negative,
                        x14: *x14,
                        border_color: border_color.clone(),
                        negative_border_color: negative_border_color.clone(),
                        axis_color: axis_color.clone(),
                        axis: axis.clone(),
                        direction: direction.clone(),
                    });
                }
                CfCellResult::Icon {
                    icon: cf_icon,
                    color,
                    show_value,
                } => {
                    icon = Some(CfIcon {
                        icon: cf_icon.clone(),
                        color: color.clone(),
                        show_value: *show_value,
                    });
                }
                CfCellResult::Rating {
                    icon: cf_icon,
                    count,
                    max,
                    color,
                    show_value,
                } => {
                    rating = Some(CfRating {
                        icon: cf_icon.clone(),
                        count: *count,
                        max: *max,
                        color: color.clone(),
                        show_value: *show_value,
                    });
                }
            }
        }
        Ok(ExtendedStyle {
            style,
            icon,
            data_bar,
            rating,
        })
    }

    // -----------------------------------------------------------------------
    // CRUD API for conditional formatting rules
    // -----------------------------------------------------------------------

    /// Appends `dxf` to the workbook's dxf table and returns its new index.
    fn create_dxf(&mut self, dxf: Dxf) -> u32 {
        let id = self.workbook.styles.dxfs.len() as u32;
        self.workbook.styles.dxfs.push(dxf);
        id
    }

    /// Converts a `CfRuleInput` into a stored `CfRule`, creating a dxf entry when a format is provided.
    fn cf_rule_from_input(&mut self, rule: CfRuleInput) -> CfRule {
        match rule {
            CfRuleInput::ColorScale { thresholds } => CfRule::ColorScale { thresholds },
            CfRuleInput::CellIs {
                operator,
                formula,
                formula2,
                format,
                stop_if_true,
            } => CfRule::CellIs {
                operator,
                formula,
                formula2,
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::Text {
                operator,
                value,
                format,
                stop_if_true,
            } => CfRule::Text {
                operator,
                value,
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::Formula {
                formula,
                format,
                stop_if_true,
            } => CfRule::Formula {
                formula,
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::TimePeriod {
                time_period,
                date1,
                date2,
                format,
                stop_if_true,
            } => CfRule::TimePeriod {
                time_period,
                date1,
                date2,
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::DuplicateValues {
                format,
                stop_if_true,
            } => CfRule::DuplicateValues {
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::UniqueValues {
                format,
                stop_if_true,
            } => CfRule::UniqueValues {
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::Blanks {
                format,
                stop_if_true,
            } => CfRule::Blanks {
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::NotBlanks {
                format,
                stop_if_true,
            } => CfRule::NotBlanks {
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::Errors {
                format,
                stop_if_true,
            } => CfRule::Errors {
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::NoErrors {
                format,
                stop_if_true,
            } => CfRule::NoErrors {
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::AboveAverage {
                format,
                stop_if_true,
                equal_average,
                std_dev,
            } => CfRule::AboveAverage {
                dxf_id: self.create_dxf(format),
                stop_if_true,
                equal_average,
                std_dev,
            },
            CfRuleInput::BelowAverage {
                format,
                stop_if_true,
                equal_average,
                std_dev,
            } => CfRule::BelowAverage {
                dxf_id: self.create_dxf(format),
                stop_if_true,
                equal_average,
                std_dev,
            },
            CfRuleInput::Top10 {
                rank,
                percent,
                format,
                stop_if_true,
            } => CfRule::Top10 {
                rank,
                percent,
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::Bottom10 {
                rank,
                percent,
                format,
                stop_if_true,
            } => CfRule::Bottom10 {
                rank,
                percent,
                dxf_id: self.create_dxf(format),
                stop_if_true,
            },
            CfRuleInput::DataBar {
                min,
                max,
                positive_color,
                negative_color,
                is_gradient,
                show_value,
                format,
            } => CfRule::DataBar {
                min,
                max,
                positive_color,
                negative_color,
                is_gradient,
                show_value,
                format,
            },
            CfRuleInput::IconSet {
                thresholds,
                show_value,
                format,
            } => CfRule::IconSet {
                thresholds,
                show_value,
                format,
            },
            CfRuleInput::IconRating {
                icon,
                color,
                thresholds,
                show_value,
                format,
            } => CfRule::IconRating {
                icon,
                color,
                thresholds,
                show_value,
                format,
            },
        }
    }

    /// The anchor used to parse/stringify a conditional-formatting formula on
    /// `sheet`. References round trip identically regardless of the anchor, so a
    /// fixed A1 anchor is enough.
    fn cf_formula_context(&self, sheet: u32) -> CellReferenceRC {
        let sheet_name = self
            .workbook
            .worksheets
            .get(sheet as usize)
            .map(|w| w.get_name())
            .unwrap_or_default();
        CellReferenceRC {
            sheet: sheet_name,
            row: 1,
            column: 1,
        }
    }

    /// Translates every formula in a CF rule input from the active
    /// language/locale into the internal English representation that is stored.
    ///
    /// This runs before the rule is materialized (and before any dxf entry is
    /// created), so an invalid formula fails the whole operation without leaving
    /// behind an orphan dxf or storing a non-canonical formula that would later
    /// fail to parse as English.
    fn cf_rule_input_to_internal(
        &mut self,
        rule: &mut CfRuleInput,
        sheet: u32,
    ) -> Result<(), String> {
        let ctx = self.cf_formula_context(sheet);
        match rule {
            CfRuleInput::CellIs {
                formula, formula2, ..
            } => {
                *formula = self.user_formula_to_internal(formula, &ctx)?;
                if let Some(f2) = formula2 {
                    *f2 = self.user_formula_to_internal(f2, &ctx)?;
                }
            }
            CfRuleInput::Formula { formula, .. } => {
                *formula = self.user_formula_to_internal(formula, &ctx)?;
            }
            CfRuleInput::ColorScale { thresholds } => {
                for t in thresholds {
                    self.cfvo_to_internal(&mut t.cfvo, &ctx)?;
                }
            }
            CfRuleInput::DataBar { min, max, .. } => {
                if let Some(min) = min {
                    self.cfvo_to_internal(min, &ctx)?;
                }
                if let Some(max) = max {
                    self.cfvo_to_internal(max, &ctx)?;
                }
            }
            CfRuleInput::IconSet { thresholds, .. } => {
                for t in thresholds {
                    self.cfvo_to_internal(&mut t.cfvo, &ctx)?;
                }
            }
            CfRuleInput::IconRating { thresholds, .. } => {
                for (cfvo, _) in thresholds {
                    self.cfvo_to_internal(cfvo, &ctx)?;
                }
            }
            // Remaining rule kinds carry no formula strings.
            _ => {}
        }
        Ok(())
    }

    fn cfvo_to_internal(&mut self, cfvo: &mut Cfvo, ctx: &CellReferenceRC) -> Result<(), String> {
        if let Cfvo::Formula(f) = cfvo {
            *f = self.user_formula_to_internal(f, ctx)?;
        }
        Ok(())
    }

    /// Translates every formula in a CF rule from the internal English
    /// representation into the active language/locale for display.
    fn cf_rule_to_display(&self, rule: &mut CfRule, sheet: u32) {
        let ctx = self.cf_formula_context(sheet);
        match rule {
            CfRule::CellIs {
                formula, formula2, ..
            } => {
                *formula = self.internal_formula_to_display(formula, &ctx);
                if let Some(f2) = formula2 {
                    *f2 = self.internal_formula_to_display(f2, &ctx);
                }
            }
            CfRule::Formula { formula, .. } => {
                *formula = self.internal_formula_to_display(formula, &ctx);
            }
            CfRule::ColorScale { thresholds } => {
                for t in thresholds {
                    self.cfvo_to_display(&mut t.cfvo, &ctx);
                }
            }
            CfRule::DataBar { min, max, .. } => {
                if let Some(min) = min {
                    self.cfvo_to_display(min, &ctx);
                }
                if let Some(max) = max {
                    self.cfvo_to_display(max, &ctx);
                }
            }
            CfRule::IconSet { thresholds, .. } => {
                for t in thresholds {
                    self.cfvo_to_display(&mut t.cfvo, &ctx);
                }
            }
            CfRule::IconRating { thresholds, .. } => {
                for (cfvo, _) in thresholds {
                    self.cfvo_to_display(cfvo, &ctx);
                }
            }
            _ => {}
        }
    }

    fn cfvo_to_display(&self, cfvo: &mut Cfvo, ctx: &CellReferenceRC) {
        if let Cfvo::Formula(f) = cfvo {
            *f = self.internal_formula_to_display(f, ctx);
        }
    }

    /// Returns all CF rules for the given sheet, sorted by priority descending
    /// (highest priority first).
    ///
    /// Each entry carries its `index` into the worksheet's stored
    /// `conditional_formatting` vector so callers can pass it back to the
    /// index-based mutators ([`Self::get_dxf_for_conditional_formatting`],
    /// [`Self::update_conditional_formatting`], [`Self::delete_conditional_formatting`],
    /// [`Self::raise_conditional_formatting_priority`],
    /// [`Self::lower_conditional_formatting_priority`]) without having to infer the
    /// index from the display position.
    ///
    /// Formulas are stored internally in English; they are translated into the
    /// active language/locale for display.
    pub fn get_conditional_formatting_list(
        &self,
        sheet: u32,
    ) -> Result<Vec<ConditionalFormattingView>, String> {
        let mut list: Vec<(usize, ConditionalFormatting)> = self
            .workbook
            .worksheet(sheet)?
            .conditional_formatting
            .iter()
            .cloned()
            .enumerate()
            .collect();
        // sort by priority descending (highest first)
        list.sort_by_key(|(_, cf)| std::cmp::Reverse(cf.priority));
        let mut result = Vec::with_capacity(list.len());
        for (index, mut cf) in list {
            self.cf_rule_to_display(&mut cf.cf_rule, sheet);
            result.push(ConditionalFormattingView {
                index,
                id: cf.id,
                range: cf.range,
                cf_rule: cf.cf_rule,
                priority: cf.priority,
            });
        }
        Ok(result)
    }

    /// Returns the differential format (Dxf) for the CF rule at `index` on `sheet`,
    /// or `None` if the rule type has no dxf (e.g. ColorScale, DataBar, IconSet).
    pub fn get_dxf_for_conditional_formatting(
        &self,
        sheet: u32,
        index: usize,
    ) -> Result<Option<Dxf>, String> {
        let ws = self.workbook.worksheet(sheet)?;
        let cf = ws
            .conditional_formatting
            .get(index)
            .ok_or_else(|| format!("Conditional formatting index {index} out of bounds"))?;
        let dxf_id = match &cf.cf_rule {
            CfRule::CellIs { dxf_id, .. }
            | CfRule::Text { dxf_id, .. }
            | CfRule::TimePeriod { dxf_id, .. }
            | CfRule::DuplicateValues { dxf_id, .. }
            | CfRule::UniqueValues { dxf_id, .. }
            | CfRule::Blanks { dxf_id, .. }
            | CfRule::NotBlanks { dxf_id, .. }
            | CfRule::Errors { dxf_id, .. }
            | CfRule::NoErrors { dxf_id, .. }
            | CfRule::AboveAverage { dxf_id, .. }
            | CfRule::BelowAverage { dxf_id, .. }
            | CfRule::Top10 { dxf_id, .. }
            | CfRule::Bottom10 { dxf_id, .. }
            | CfRule::Formula { dxf_id, .. } => *dxf_id,
            _ => return Ok(None),
        };
        Ok(self.workbook.styles.dxfs.get(dxf_id as usize).cloned())
    }

    /// Adds a new CF rule to `sheet`, appended with priority = 1 + current max.
    /// Returns the assigned priority.
    pub fn add_conditional_formatting(
        &mut self,
        sheet: u32,
        range: &str,
        rule: CfRuleInput,
    ) -> Result<u32, String> {
        self.add_conditional_formatting_named(sheet, range, rule, fresh_rule_id())
    }

    /// Adds a new CF rule under the given id, which must not be taken by another
    /// rule on `sheet`. Returns the assigned priority.
    pub fn add_conditional_formatting_named(
        &mut self,
        sheet: u32,
        range: &str,
        rule: CfRuleInput,
        id: String,
    ) -> Result<u32, String> {
        if self
            .workbook
            .worksheet(sheet)?
            .conditional_formatting
            .iter()
            .any(|existing| existing.id == id)
        {
            return Err(format!(
                "A conditional format with id '{id}' already exists"
            ));
        }
        if parse_sqref(range).is_empty() {
            return Err(format!("Invalid conditional formatting range: '{range}'"));
        }
        // Formulas are stored internally in English regardless of the user's
        // active language. Translate before materializing the rule so an invalid
        // formula fails without creating an orphan dxf.
        let mut rule = rule;
        self.cf_rule_input_to_internal(&mut rule, sheet)?;
        let final_rule = self.cf_rule_from_input(rule);
        let ws = self.workbook.worksheet_mut(sheet)?;
        renumber_rules(&mut ws.conditional_formatting);
        let priority = ws.conditional_formatting.len() as u32 + 1;
        ws.conditional_formatting.push(ConditionalFormatting {
            range: range.to_string(),
            cf_rule: final_rule,
            priority,
            id,
        });
        Ok(priority)
    }

    /// Removes the CF rule at `index` from `sheet`.  Returns the removed rule.
    pub fn delete_conditional_formatting(
        &mut self,
        sheet: u32,
        index: usize,
    ) -> Result<crate::cf_types::ConditionalFormatting, String> {
        let ws = self.workbook.worksheet_mut(sheet)?;
        if index >= ws.conditional_formatting.len() {
            return Err(format!(
                "Conditional formatting index {index} out of bounds"
            ));
        }
        let removed = ws.conditional_formatting.remove(index);
        renumber_rules(&mut ws.conditional_formatting);
        Ok(removed)
    }

    /// Replaces the range and rule of the CF entry at `index` on `sheet`.
    /// The priority is preserved.  Returns the previous entry.
    pub fn update_conditional_formatting(
        &mut self,
        sheet: u32,
        index: usize,
        new_range: &str,
        new_rule: CfRuleInput,
    ) -> Result<ConditionalFormatting, String> {
        if parse_sqref(new_range).is_empty() {
            return Err(format!(
                "Invalid conditional formatting range: '{new_range}'"
            ));
        }
        // Formulas are stored internally in English regardless of the user's
        // active language. Translate before materializing the rule so an invalid
        // formula fails without creating an orphan dxf.
        let mut new_rule = new_rule;
        self.cf_rule_input_to_internal(&mut new_rule, sheet)?;
        let final_rule = self.cf_rule_from_input(new_rule);
        let ws = self.workbook.worksheet_mut(sheet)?;
        if index >= ws.conditional_formatting.len() {
            return Err(format!(
                "Conditional formatting index {index} out of bounds"
            ));
        }
        let old = ws.conditional_formatting[index].clone();
        ws.conditional_formatting[index].range = new_range.to_string();
        ws.conditional_formatting[index].cf_rule = final_rule;
        Ok(old)
    }

    /// Raises the priority of the CF rule at `index` on `sheet`.
    ///
    /// In IronCalc a higher priority *number* means higher priority. Raising a
    /// rule swaps its priority with the rule that has the next-higher priority
    /// number (the closest rule above it). If the rule is already the
    /// highest-priority one, this is a no-op.
    pub fn raise_conditional_formatting_priority(
        &mut self,
        sheet: u32,
        index: usize,
    ) -> Result<(), String> {
        let ws = self.workbook.worksheet_mut(sheet)?;
        if index >= ws.conditional_formatting.len() {
            return Err(format!(
                "Conditional formatting index {index} out of bounds"
            ));
        }
        renumber_rules(&mut ws.conditional_formatting);
        let current = ws.conditional_formatting[index].priority;
        // The neighbour is the rule with the smallest priority strictly greater
        // than `current`.
        let neighbour = ws
            .conditional_formatting
            .iter()
            .enumerate()
            .filter(|(_, cf)| cf.priority > current)
            .min_by_key(|(_, cf)| cf.priority)
            .map(|(i, _)| i);
        if let Some(j) = neighbour {
            let other = ws.conditional_formatting[j].priority;
            ws.conditional_formatting[j].priority = current;
            ws.conditional_formatting[index].priority = other;
        }
        Ok(())
    }

    /// Lowers the priority of the CF rule at `index` on `sheet`.
    ///
    /// In IronCalc a higher priority *number* means higher priority. Lowering a
    /// rule swaps its priority with the rule that has the next-lower priority
    /// number (the closest rule below it). If the rule is already the
    /// lowest-priority one, this is a no-op.
    pub fn lower_conditional_formatting_priority(
        &mut self,
        sheet: u32,
        index: usize,
    ) -> Result<(), String> {
        let ws = self.workbook.worksheet_mut(sheet)?;
        if index >= ws.conditional_formatting.len() {
            return Err(format!(
                "Conditional formatting index {index} out of bounds"
            ));
        }
        renumber_rules(&mut ws.conditional_formatting);
        let current = ws.conditional_formatting[index].priority;
        // The neighbour is the rule with the largest priority strictly less than
        // `current`.
        let neighbour = ws
            .conditional_formatting
            .iter()
            .enumerate()
            .filter(|(_, cf)| cf.priority < current)
            .max_by_key(|(_, cf)| cf.priority)
            .map(|(i, _)| i);
        if let Some(j) = neighbour {
            let other = ws.conditional_formatting[j].priority;
            ws.conditional_formatting[j].priority = current;
            ws.conditional_formatting[index].priority = other;
        }
        Ok(())
    }

    /// Inserts a CF entry at `index` without modifying priority (used for undo/redo).
    pub(crate) fn insert_conditional_formatting_at(
        &mut self,
        sheet: u32,
        index: usize,
        cf: crate::cf_types::ConditionalFormatting,
    ) -> Result<(), String> {
        let ws = self.workbook.worksheet_mut(sheet)?;
        if index > ws.conditional_formatting.len() {
            return Err(format!(
                "Conditional formatting index {index} out of bounds"
            ));
        }
        for rule in ws.conditional_formatting.iter_mut() {
            if rule.priority >= cf.priority {
                rule.priority += 1;
            }
        }
        ws.conditional_formatting.insert(index, cf);
        renumber_rules(&mut ws.conditional_formatting);
        Ok(())
    }
}

pub(crate) fn renumber_rules(rules: &mut [ConditionalFormatting]) {
    let mut listed: Vec<usize> = (0..rules.len()).collect();
    listed.sort_by_key(|&at| std::cmp::Reverse(rules[at].priority));
    let count = rules.len() as u32;
    for (place, at) in listed.into_iter().enumerate() {
        rules[at].priority = count - place as u32;
    }
}
