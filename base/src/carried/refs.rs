use crate::constants::{LAST_COLUMN, LAST_ROW};
use crate::expressions::utils::{column_to_number, number_to_column};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shift<'a> {
    Rows {
        sheet: &'a str,
        at: i32,
        delta: i32,
    },
    Columns {
        sheet: &'a str,
        at: i32,
        delta: i32,
    },
    RowMove {
        sheet: &'a str,
        row: i32,
        delta: i32,
    },
    ColumnMove {
        sheet: &'a str,
        column: i32,
        delta: i32,
    },
    Rename {
        from: &'a str,
        to: &'a str,
    },
    DeleteSheet {
        name: &'a str,
    },
}

impl Shift<'_> {
    fn sheet(&self) -> Option<&str> {
        match self {
            Shift::Rows { sheet, .. }
            | Shift::Columns { sheet, .. }
            | Shift::RowMove { sheet, .. }
            | Shift::ColumnMove { sheet, .. } => Some(sheet),
            Shift::Rename { .. } | Shift::DeleteSheet { .. } => None,
        }
    }

    pub fn moves_cells_of(&self, sheet: &str) -> bool {
        self.sheet().is_some_and(|edited| same_sheet(edited, sheet))
    }
}

pub fn same_sheet(first: &str, second: &str) -> bool {
    first.to_lowercase() == second.to_lowercase()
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

fn moved(line: i32, from: i32, delta: i32) -> i32 {
    if line == from {
        line + delta
    } else if delta > 0 && line > from && line <= from + delta {
        line - 1
    } else if delta < 0 && line < from && line >= from + delta {
        line + 1
    } else {
        line
    }
}

pub fn span(first: i32, last: i32, at: i32, delta: i32) -> Option<(i32, i32)> {
    if delta >= 0 {
        let moved = |line: i32| if line >= at { line + delta } else { line };
        return Some((moved(first), moved(last)));
    }
    let end = at - delta;
    let new_first = if first < at {
        first
    } else if first >= end {
        first + delta
    } else {
        at
    };
    let new_last = if last < at {
        last
    } else if last >= end {
        last + delta
    } else {
        at - 1
    };
    (new_last >= new_first).then_some((new_first, new_last))
}

pub fn cell(shift: &Shift, sheet: &str, row: i32, column: i32) -> Option<(i32, i32)> {
    if !shift.moves_cells_of(sheet) {
        return Some((row, column));
    }
    match *shift {
        Shift::Rows { at, delta, .. } => Some((inserted_or_deleted(row, at, delta)?, column)),
        Shift::Columns { at, delta, .. } => Some((row, inserted_or_deleted(column, at, delta)?)),
        Shift::RowMove {
            row: from, delta, ..
        } => Some((moved(row, from, delta), column)),
        Shift::ColumnMove {
            column: from,
            delta,
            ..
        } => Some((row, moved(column, from, delta))),
        Shift::Rename { .. } | Shift::DeleteSheet { .. } => Some((row, column)),
    }
}

pub fn area(
    shift: &Shift,
    sheet: &str,
    area: (i32, i32, i32, i32),
) -> Option<(i32, i32, i32, i32)> {
    let (first_row, first_column, last_row, last_column) = area;
    if !shift.moves_cells_of(sheet) {
        return Some(area);
    }
    match *shift {
        Shift::Rows { at, delta, .. } => {
            let (first, last) = span(first_row, last_row, at, delta)?;
            Some((first, first_column, last, last_column))
        }
        Shift::Columns { at, delta, .. } => {
            let (first, last) = span(first_column, last_column, at, delta)?;
            Some((first_row, first, last_row, last))
        }
        Shift::RowMove {
            row: from, delta, ..
        } => {
            if first_row == last_row {
                let row = moved(first_row, from, delta);
                return Some((row, first_column, row, last_column));
            }
            let (first, last) = (moved(first_row, from, delta), moved(last_row, from, delta));
            Some((first.min(last), first_column, first.max(last), last_column))
        }
        Shift::ColumnMove {
            column: from,
            delta,
            ..
        } => {
            if first_column == last_column {
                let column = moved(first_column, from, delta);
                return Some((first_row, column, last_row, column));
            }
            let (first, last) = (
                moved(first_column, from, delta),
                moved(last_column, from, delta),
            );
            Some((first_row, first.min(last), last_row, first.max(last)))
        }
        Shift::Rename { .. } | Shift::DeleteSheet { .. } => Some(area),
    }
}

pub fn parse_cell(text: &str) -> Option<(i32, i32)> {
    let text = text.trim();
    let bytes = text.as_bytes();
    let mut index = usize::from(bytes.first() == Some(&b'$'));
    let start = index;
    while index < bytes.len() && bytes[index].is_ascii_alphabetic() {
        index += 1;
    }
    let letters = &text[start..index];
    if letters.is_empty() || letters.len() > 3 {
        return None;
    }
    if bytes.get(index) == Some(&b'$') {
        index += 1;
    }
    let digits = &text[index..];
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) || digits.starts_with('0') {
        return None;
    }
    let column = column_to_number(&letters.to_uppercase()).ok()?;
    let row = digits.parse::<i32>().ok()?;
    ((1..=LAST_COLUMN).contains(&column) && (1..=LAST_ROW).contains(&row)).then_some((row, column))
}

pub fn parse_area(text: &str) -> Option<(i32, i32, i32, i32)> {
    match text.split_once(':') {
        Some((first, last)) => {
            let (r1, c1) = parse_cell(first)?;
            let (r2, c2) = parse_cell(last)?;
            Some((r1.min(r2), c1.min(c2), r1.max(r2), c1.max(c2)))
        }
        None => {
            let (row, column) = parse_cell(text)?;
            Some((row, column, row, column))
        }
    }
}

pub fn cell_name(row: i32, column: i32) -> Option<String> {
    Some(format!("{}{row}", number_to_column(column)?))
}

pub fn area_name(area: (i32, i32, i32, i32)) -> Option<String> {
    let (first_row, first_column, last_row, last_column) = area;
    let first = cell_name(first_row, first_column)?;
    if (first_row, first_column) == (last_row, last_column) {
        return Some(first);
    }
    Some(format!("{first}:{}", cell_name(last_row, last_column)?))
}

pub fn range_text(shift: &Shift, sheet: &str, text: &str) -> Option<String> {
    match parse_area(text) {
        Some(found) => {
            let moved = area(shift, sheet, found)?;
            if moved == found {
                return Some(text.to_string());
            }
            area_name(moved)
        }
        None => Some(text.to_string()),
    }
}

pub fn sqref_text(shift: &Shift, sheet: &str, text: &str) -> String {
    let parts: Vec<&str> = text.split_whitespace().collect();
    let moved: Vec<String> = parts
        .iter()
        .filter_map(|part| range_text(shift, sheet, part))
        .collect();
    if moved.len() == parts.len() && moved.iter().zip(&parts).all(|(new, old)| new == old) {
        return text.to_string();
    }
    moved.join(" ")
}

pub fn quoted_sheet(name: &str) -> String {
    let plain = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
        && !name.chars().next().is_some_and(|c| c.is_ascii_digit())
        && parse_cell(name).is_none()
        && !name.eq_ignore_ascii_case("TRUE")
        && !name.eq_ignore_ascii_case("FALSE");
    if plain {
        name.to_string()
    } else {
        format!("'{}'", name.replace('\'', "''"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    pub text: String,
    pub lost: bool,
}

#[derive(Clone, Copy)]
enum Absolute {
    Column,
    Row,
}

struct Corner {
    column: Option<(bool, i32)>,
    row: Option<(bool, i32)>,
}

fn parse_corner(text: &str) -> Option<Corner> {
    let bytes = text.as_bytes();
    let mut index = 0;
    let column_dollar = bytes.first() == Some(&b'$');
    if column_dollar {
        index += 1;
    }
    let start = index;
    while index < bytes.len() && bytes[index].is_ascii_alphabetic() {
        index += 1;
    }
    let letters = &text[start..index];
    let mut row_dollar = false;
    if bytes.get(index) == Some(&b'$') {
        row_dollar = true;
        index += 1;
    }
    let digits = &text[index..];
    if !digits.bytes().all(|b| b.is_ascii_digit()) || letters.len() > 3 {
        return None;
    }
    let column = if letters.is_empty() {
        if column_dollar && !row_dollar && !digits.is_empty() {
            row_dollar = true;
        }
        None
    } else {
        let number = column_to_number(&letters.to_uppercase()).ok()?;
        if !(1..=LAST_COLUMN).contains(&number) {
            return None;
        }
        Some((column_dollar, number))
    };
    let row = if digits.is_empty() {
        None
    } else {
        if digits.starts_with('0') {
            return None;
        }
        let number = digits.parse::<i32>().ok()?;
        if !(1..=LAST_ROW).contains(&number) {
            return None;
        }
        Some((row_dollar, number))
    };
    if column.is_none() && row.is_none() {
        return None;
    }
    Some(Corner { column, row })
}

fn write_corner(corner: &Corner) -> Option<String> {
    let mut out = String::new();
    if let Some((dollar, column)) = corner.column {
        if dollar {
            out.push('$');
        }
        out.push_str(&number_to_column(column)?);
    }
    if let Some((dollar, row)) = corner.row {
        if dollar {
            out.push('$');
        }
        out.push_str(&row.to_string());
    }
    Some(out)
}

enum Reference {
    Cell(Corner),
    Area(Corner, Corner),
}

fn parse_reference(text: &str) -> Option<Reference> {
    match text.split_once(':') {
        None => {
            let corner = parse_corner(text)?;
            (corner.column.is_some() && corner.row.is_some()).then_some(Reference::Cell(corner))
        }
        Some((first, last)) => {
            let first = parse_corner(first)?;
            let last = parse_corner(last)?;
            let cells = first.column.is_some()
                && first.row.is_some()
                && last.column.is_some()
                && last.row.is_some();
            let columns = first.row.is_none()
                && last.row.is_none()
                && first.column.is_some()
                && last.column.is_some();
            let rows = first.column.is_none()
                && last.column.is_none()
                && first.row.is_some()
                && last.row.is_some();
            (cells || columns || rows).then_some(Reference::Area(first, last))
        }
    }
}

fn set_line(corner: &mut Corner, which: Absolute, value: i32) {
    match which {
        Absolute::Column => {
            if let Some((_, column)) = &mut corner.column {
                *column = value;
            }
        }
        Absolute::Row => {
            if let Some((_, row)) = &mut corner.row {
                *row = value;
            }
        }
    }
}

fn move_reference(shift: &Shift, sheet: &str, text: &str) -> Option<Option<String>> {
    let reference = parse_reference(text)?;
    if !shift.moves_cells_of(sheet) {
        return Some(Some(text.to_string()));
    }
    let moved = match reference {
        Reference::Cell(mut corner) => {
            let (row, column) = (corner.row?.1, corner.column?.1);
            match cell(shift, sheet, row, column) {
                None => return Some(None),
                Some((row, column)) => {
                    set_line(&mut corner, Absolute::Row, row);
                    set_line(&mut corner, Absolute::Column, column);
                    write_corner(&corner)
                }
            }
        }
        Reference::Area(mut first, mut last) => {
            let first_row = first.row.map_or(1, |(_, row)| row);
            let last_row = last.row.map_or(LAST_ROW, |(_, row)| row);
            let first_column = first.column.map_or(1, |(_, column)| column);
            let last_column = last.column.map_or(LAST_COLUMN, |(_, column)| column);
            let whole_rows = first.column.is_none();
            let whole_columns = first.row.is_none();
            let found = (first_row, first_column, last_row, last_column);
            let edit_on_rows = matches!(shift, Shift::Rows { .. } | Shift::RowMove { .. });
            let unaffected = (whole_columns && edit_on_rows) || (whole_rows && !edit_on_rows);
            if unaffected {
                return Some(Some(text.to_string()));
            }
            match area(shift, sheet, found) {
                None => return Some(None),
                Some((r1, c1, r2, c2)) => {
                    set_line(&mut first, Absolute::Row, r1);
                    set_line(&mut first, Absolute::Column, c1);
                    set_line(&mut last, Absolute::Row, r2);
                    set_line(&mut last, Absolute::Column, c2);
                    match (write_corner(&first), write_corner(&last)) {
                        (Some(first), Some(last)) => Some(format!("{first}:{last}")),
                        _ => None,
                    }
                }
            }
        }
    };
    Some(moved)
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '.' | '$' | '\\' | '?')
}

pub fn formula(shift: &Shift, owner: Option<&str>, text: &str) -> Moved {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut lost = false;
    let mut index = 0;
    let mut previous_word_end = false;
    while index < chars.len() {
        let c = chars[index];
        if c == '"' {
            let start = index;
            index += 1;
            while index < chars.len() {
                if chars[index] == '"' {
                    if chars.get(index + 1) == Some(&'"') {
                        index += 2;
                        continue;
                    }
                    index += 1;
                    break;
                }
                index += 1;
            }
            out.extend(&chars[start..index]);
            previous_word_end = false;
            continue;
        }
        if c == '[' {
            let start = index;
            let mut depth = 0;
            while index < chars.len() {
                if chars[index] == '[' {
                    depth += 1;
                } else if chars[index] == ']' {
                    depth -= 1;
                    if depth == 0 {
                        index += 1;
                        break;
                    }
                }
                index += 1;
            }
            let external = !previous_word_end;
            out.extend(&chars[start..index]);
            if external {
                let rest_start = index;
                while index < chars.len()
                    && (is_word_char(chars[index]) || matches!(chars[index], '!' | ':' | '\''))
                {
                    if chars[index] == '\'' {
                        index += 1;
                        while index < chars.len() && chars[index] != '\'' {
                            index += 1;
                        }
                    }
                    index += 1;
                }
                let end = index.min(chars.len());
                out.extend(&chars[rest_start..end]);
                index = end;
            }
            previous_word_end = true;
            continue;
        }
        let (sheet, after_sheet) = if c == '\'' {
            let mut name = String::new();
            let mut at = index + 1;
            let mut closed = false;
            while at < chars.len() {
                if chars[at] == '\'' {
                    if chars.get(at + 1) == Some(&'\'') {
                        name.push('\'');
                        at += 2;
                        continue;
                    }
                    closed = true;
                    at += 1;
                    break;
                }
                name.push(chars[at]);
                at += 1;
            }
            if closed && chars.get(at) == Some(&'!') {
                (Some(name), at + 1)
            } else {
                out.extend(&chars[index..at.min(chars.len())]);
                index = at;
                previous_word_end = false;
                continue;
            }
        } else if is_word_char(c) && !previous_word_end {
            let mut at = index;
            while at < chars.len() && is_word_char(chars[at]) {
                at += 1;
            }
            if chars.get(at) == Some(&'!') {
                (Some(chars[index..at].iter().collect::<String>()), at + 1)
            } else {
                (None, index)
            }
        } else {
            out.push(c);
            index += 1;
            previous_word_end = is_word_char(c);
            continue;
        };
        let mut at = after_sheet;
        while at < chars.len() && (is_word_char(chars[at]) || chars[at] == ':') {
            at += 1;
        }
        let mut word: String = chars[after_sheet..at].iter().collect();
        if word.ends_with(':') {
            word.pop();
            at -= 1;
        }
        let refers_to_ref_error = sheet.is_some() && chars.get(after_sheet) == Some(&'#');
        if refers_to_ref_error {
            let mut end = after_sheet;
            while end < chars.len() && !matches!(chars[end], ',' | ')' | ' ' | ';') {
                end += 1;
            }
            out.extend(&chars[index..end]);
            index = end;
            previous_word_end = true;
            continue;
        }
        let function_call = chars.get(at) == Some(&'(');
        let target = sheet.as_deref().or(owner);
        let replaced = match (function_call, target) {
            (false, Some(target_sheet)) => {
                if word.contains(':') && word.split(':').count() == 2 {
                    move_reference(shift, target_sheet, &word)
                } else if word.contains(':') {
                    None
                } else {
                    move_reference(shift, target_sheet, &word)
                }
            }
            _ => None,
        };
        let sheet_text = |name: &str| -> String {
            match shift {
                Shift::Rename { from, to } if same_sheet(name, from) => quoted_sheet(to),
                _ => {
                    if c == '\'' {
                        format!("'{}'", name.replace('\'', "''"))
                    } else {
                        name.to_string()
                    }
                }
            }
        };
        let deleted_sheet = match (shift, sheet.as_deref()) {
            (Shift::DeleteSheet { name }, Some(found)) => same_sheet(found, name),
            _ => false,
        };
        match (replaced, sheet.as_deref()) {
            (Some(_), Some(_)) if deleted_sheet => {
                out.push_str("#REF!");
                lost = true;
            }
            (Some(Some(moved)), Some(name)) => {
                out.push_str(&sheet_text(name));
                out.push('!');
                out.push_str(&moved);
            }
            (Some(Some(moved)), None) => out.push_str(&moved),
            (Some(None), Some(name)) => {
                out.push_str(&sheet_text(name));
                out.push_str("!#REF!");
                lost = true;
            }
            (Some(None), None) => {
                out.push_str("#REF!");
                lost = true;
            }
            (None, Some(name)) => {
                if deleted_sheet {
                    out.push_str("#REF!");
                    lost = true;
                } else {
                    out.push_str(&sheet_text(name));
                    out.push('!');
                    out.push_str(&word);
                }
            }
            (None, None) => out.push_str(&word),
        }
        index = at;
        previous_word_end = true;
    }
    Moved { text: out, lost }
}

pub fn is_sheet_reference(text: &str) -> bool {
    let text = text.trim();
    let text = text.strip_prefix('=').unwrap_or(text);
    let reference = if let Some(quoted) = text.strip_prefix('\'') {
        let chars: Vec<char> = quoted.chars().collect();
        let mut at = 0;
        let mut name_length = 0;
        loop {
            match chars.get(at) {
                None => return false,
                Some('\'') if chars.get(at + 1) == Some(&'\'') => {
                    at += 2;
                    name_length += 1;
                }
                Some('\'') => break,
                Some(_) => {
                    at += 1;
                    name_length += 1;
                }
            }
        }
        if name_length == 0 || chars.get(at + 1) != Some(&'!') {
            return false;
        }
        chars[at + 2..].iter().collect::<String>()
    } else {
        match text.split_once('!') {
            Some((name, reference)) if !name.is_empty() && name.chars().all(is_word_char) => {
                reference.to_string()
            }
            _ => return false,
        }
    };
    parse_reference(&reference).is_some()
}

pub fn sheet_name(shift: &Shift, name: &str) -> Option<String> {
    match shift {
        Shift::Rename { from, to } if same_sheet(name, from) => Some(to.to_string()),
        Shift::DeleteSheet { name: deleted } if same_sheet(name, deleted) => None,
        _ => Some(name.to_string()),
    }
}

/// The pieces of a name's formula split at its top-level commas, so a union
/// such as `Sheet1!$A$1:$B$2,Sheet1!$D:$D`, the form Excel writes print areas
/// and titles in, moves piece by piece. Commas inside quoted sheet names,
/// strings, brackets and function calls stay in their piece.
pub fn union_pieces(formula: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut quoted = false;
    let mut text = false;
    let mut depth = 0usize;
    let mut start = 0;
    for (index, c) in formula.char_indices() {
        match c {
            '\'' if !text => quoted = !quoted,
            '"' if !quoted => text = !text,
            '(' | '{' | '[' if !quoted && !text => depth += 1,
            ')' | '}' | ']' if !quoted && !text => depth = depth.saturating_sub(1),
            ',' if !quoted && !text && depth == 0 => {
                pieces.push(formula[start..index].trim());
                start = index + 1;
            }
            _ => {}
        }
    }
    pieces.push(formula[start..].trim());
    pieces
}

/// `formula` with `rewrite` applied to each of its top-level pieces, joined
/// again with commas, so a union keeps every piece.
pub fn each_piece(formula: &str, mut rewrite: impl FnMut(&str) -> String) -> String {
    union_pieces(formula)
        .into_iter()
        .map(&mut rewrite)
        .collect::<Vec<String>>()
        .join(",")
}
