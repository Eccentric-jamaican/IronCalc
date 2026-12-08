use std::cmp::Ordering;

use crate::cf_types::{TextOperator, ValueOperator};
use crate::number_format::{to_excel_precision, to_excel_precision_str};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Probe {
    Empty,
    Number(f64),
    Text(String),
    Logical(bool),
    Error(String),
}

impl Probe {
    fn kind(&self) -> u8 {
        match self {
            Probe::Empty => 0,
            Probe::Number(_) => 1,
            Probe::Text(_) => 2,
            Probe::Logical(_) => 3,
            Probe::Error(_) => 4,
        }
    }

    fn as_comparable(&self, other: &Probe) -> Option<Probe> {
        match self {
            Probe::Empty => Some(match other {
                Probe::Text(_) => Probe::Text(String::new()),
                Probe::Logical(_) => Probe::Logical(false),
                _ => Probe::Number(0.0),
            }),
            Probe::Error(_) => None,
            other => Some(other.clone()),
        }
    }
}

fn number_order(first: f64, second: f64) -> Ordering {
    let (first, second) = (
        to_excel_precision(first, 15),
        to_excel_precision(second, 15),
    );
    first.partial_cmp(&second).unwrap_or(Ordering::Equal)
}

pub(crate) fn compare(first: &Probe, second: &Probe) -> Option<Ordering> {
    let (first, second) = (first.as_comparable(second)?, second.as_comparable(first)?);
    Some(match (&first, &second) {
        (Probe::Number(a), Probe::Number(b)) => number_order(*a, *b),
        (Probe::Text(a), Probe::Text(b)) => a.to_lowercase().cmp(&b.to_lowercase()),
        (Probe::Logical(a), Probe::Logical(b)) => a.cmp(b),
        _ => first.kind().cmp(&second.kind()),
    })
}

pub(crate) fn cell_is(
    operator: &ValueOperator,
    cell: &Probe,
    first: &Probe,
    second: Option<&Probe>,
) -> bool {
    let against = |bound: &Probe| compare(cell, bound);
    match operator {
        ValueOperator::Equal => against(first) == Some(Ordering::Equal),
        ValueOperator::NotEqual => against(first).is_some_and(|order| order != Ordering::Equal),
        ValueOperator::GreaterThan => against(first) == Some(Ordering::Greater),
        ValueOperator::GreaterThanOrEqual => {
            against(first).is_some_and(|order| order != Ordering::Less)
        }
        ValueOperator::LessThan => against(first) == Some(Ordering::Less),
        ValueOperator::LessThanOrEqual => {
            against(first).is_some_and(|order| order != Ordering::Greater)
        }
        ValueOperator::Between | ValueOperator::NotBetween => {
            let second = second.unwrap_or(first);
            let (low, high) = match compare(first, second) {
                Some(Ordering::Greater) => (second, first),
                _ => (first, second),
            };
            let inside = match (against(low), against(high)) {
                (Some(low), Some(high)) => Some(low != Ordering::Less && high != Ordering::Greater),
                _ => None,
            };
            match (operator, inside) {
                (ValueOperator::Between, inside) => inside == Some(true),
                (_, inside) => inside == Some(false),
            }
        }
    }
}

pub(crate) fn as_text(cell: &Probe) -> Option<String> {
    match cell {
        Probe::Empty => Some(String::new()),
        Probe::Number(number) => Some(to_excel_precision_str(*number)),
        Probe::Text(text) => Some(text.clone()),
        Probe::Logical(true) => Some("TRUE".to_owned()),
        Probe::Logical(false) => Some("FALSE".to_owned()),
        Probe::Error(_) => None,
    }
}

fn found_by_search(haystack: &str, needle: &str) -> bool {
    match crate::functions::util::from_wildcard_to_regex(&needle.to_lowercase(), false) {
        Ok(pattern) => pattern.is_match(&haystack.to_lowercase()),
        Err(_) => haystack.to_lowercase().contains(&needle.to_lowercase()),
    }
}

pub(crate) fn text_rule(operator: &TextOperator, cell: &Probe, search: &str) -> bool {
    let text = as_text(cell);
    match operator {
        TextOperator::Contains => text.is_some_and(|text| found_by_search(&text, search)),
        TextOperator::DoesNotContain => text.is_none_or(|text| !found_by_search(&text, search)),
        TextOperator::BeginsWith => {
            text.is_some_and(|text| text.to_lowercase().starts_with(&search.to_lowercase()))
        }
        TextOperator::EndsWith => {
            text.is_some_and(|text| text.to_lowercase().ends_with(&search.to_lowercase()))
        }
        TextOperator::Equals => match cell {
            Probe::Empty => search.is_empty(),
            Probe::Text(text) => text.to_lowercase() == search.to_lowercase(),
            _ => false,
        },
    }
}

pub(crate) fn blank(cell: &Probe) -> Option<bool> {
    match cell {
        Probe::Empty => Some(true),
        Probe::Text(text) => Some(text.trim_matches(' ').is_empty()),
        Probe::Number(_) | Probe::Logical(_) => Some(false),
        Probe::Error(_) => None,
    }
}

pub(crate) fn repeat_key(cell: &Probe) -> Option<String> {
    match cell {
        Probe::Empty => None,
        Probe::Number(number) => Some(format!("n{}", to_excel_precision(*number, 15) + 0.0)),
        Probe::Text(text) => Some(format!("t{}", text.to_lowercase())),
        Probe::Logical(value) => Some(format!("l{value}")),
        Probe::Error(error) => Some(format!("e{error}")),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn number(value: f64) -> Probe {
        Probe::Number(value)
    }

    fn text(value: &str) -> Probe {
        Probe::Text(value.to_owned())
    }

    fn error() -> Probe {
        Probe::Error("#N/A".to_owned())
    }

    fn values() -> Vec<(&'static str, Probe)> {
        vec![
            ("number", number(5.0)),
            ("text", text("Yes")),
            ("text with other case", text("yes")),
            ("logical", Probe::Logical(true)),
            ("false", Probe::Logical(false)),
            ("error", error()),
            ("empty", Probe::Empty),
            ("date", number(46361.0)),
        ]
    }

    fn matched(operator: ValueOperator, bound: Probe) -> Vec<&'static str> {
        values()
            .into_iter()
            .filter(|(_, cell)| cell_is(&operator, cell, &bound, None))
            .map(|(name, _)| name)
            .collect()
    }

    #[test]
    fn equal_to_a_number_matches_only_that_number_and_an_empty_cell_for_zero() {
        assert_eq!(matched(ValueOperator::Equal, number(5.0)), vec!["number"]);
        assert_eq!(matched(ValueOperator::Equal, number(0.0)), vec!["empty"]);
    }

    #[test]
    fn equal_to_text_ignores_case_and_matches_no_other_kind() {
        assert_eq!(
            matched(ValueOperator::Equal, text("YES")),
            vec!["text", "text with other case"]
        );
        assert_eq!(matched(ValueOperator::Equal, text("")), vec!["empty"]);
    }

    #[test]
    fn equal_to_a_logical_matches_only_that_logical() {
        assert_eq!(
            matched(ValueOperator::Equal, Probe::Logical(true)),
            vec!["logical"]
        );
        assert_eq!(
            matched(ValueOperator::Equal, Probe::Logical(false)),
            vec!["false", "empty"]
        );
    }

    #[test]
    fn not_equal_matches_every_other_kind_but_never_an_error() {
        assert_eq!(
            matched(ValueOperator::NotEqual, text("yes")),
            vec!["number", "logical", "false", "empty", "date"]
        );
        assert_eq!(
            matched(ValueOperator::NotEqual, number(5.0)),
            vec![
                "text",
                "text with other case",
                "logical",
                "false",
                "empty",
                "date"
            ]
        );
    }

    #[test]
    fn text_is_above_every_number_and_a_logical_is_above_every_text() {
        assert_eq!(
            matched(ValueOperator::GreaterThan, number(1_000_000.0)),
            vec!["text", "text with other case", "logical", "false"]
        );
        assert_eq!(
            matched(ValueOperator::GreaterThan, text("zzz")),
            vec!["logical", "false"]
        );
        assert_eq!(
            matched(ValueOperator::LessThan, text("a")),
            vec!["number", "empty", "date"]
        );
    }

    #[test]
    fn ordering_operators_over_a_number_cover_numbers_and_the_empty_cell_as_zero() {
        assert_eq!(matched(ValueOperator::LessThan, number(5.0)), vec!["empty"]);
        assert_eq!(
            matched(ValueOperator::LessThanOrEqual, number(5.0)),
            vec!["number", "empty"]
        );
        assert_eq!(
            matched(ValueOperator::GreaterThanOrEqual, number(46361.0)),
            vec!["text", "text with other case", "logical", "false", "date"]
        );
    }

    #[test]
    fn false_is_below_true_and_both_are_above_text() {
        assert_eq!(
            matched(ValueOperator::LessThan, Probe::Logical(true)),
            vec![
                "number",
                "text",
                "text with other case",
                "false",
                "empty",
                "date"
            ]
        );
    }

    #[test]
    fn between_and_not_between_split_every_kind_but_an_error() {
        let between = |operator, low, high| -> Vec<&'static str> {
            values()
                .into_iter()
                .filter(|(_, cell)| cell_is(&operator, cell, &low, Some(&high)))
                .map(|(name, _)| name)
                .collect()
        };
        assert_eq!(
            between(ValueOperator::Between, number(1.0), number(10.0)),
            vec!["number"]
        );
        assert_eq!(
            between(ValueOperator::NotBetween, number(1.0), number(10.0)),
            vec![
                "text",
                "text with other case",
                "logical",
                "false",
                "empty",
                "date"
            ]
        );
        assert_eq!(
            between(ValueOperator::Between, number(10.0), number(1.0)),
            vec!["number"]
        );
        assert_eq!(
            between(ValueOperator::Between, text("a"), text("z")),
            vec!["text", "text with other case"]
        );
    }

    #[test]
    fn two_numbers_equal_to_fifteen_digits_are_equal() {
        assert!(cell_is(
            &ValueOperator::Equal,
            &number(0.1 + 0.2),
            &number(0.3),
            None
        ));
    }

    #[test]
    fn text_rules_follow_search_left_right_and_equals_over_every_kind() {
        let all = |operator: TextOperator, search: &str| -> Vec<&'static str> {
            values()
                .into_iter()
                .filter(|(_, cell)| text_rule(&operator, cell, search))
                .map(|(name, _)| name)
                .collect()
        };
        assert_eq!(
            all(TextOperator::Contains, "es"),
            vec!["text", "text with other case"]
        );
        assert_eq!(all(TextOperator::Contains, "5"), vec!["number"]);
        assert_eq!(all(TextOperator::Contains, "tru"), vec!["logical"]);
        assert_eq!(
            all(TextOperator::Contains, "y*s"),
            vec!["text", "text with other case"]
        );
        assert_eq!(
            all(TextOperator::Contains, "y?s"),
            vec!["text", "text with other case"]
        );
        assert_eq!(
            all(TextOperator::DoesNotContain, "es"),
            vec!["number", "logical", "false", "error", "empty", "date"]
        );
        assert_eq!(
            all(TextOperator::BeginsWith, "y"),
            vec!["text", "text with other case"]
        );
        assert_eq!(all(TextOperator::BeginsWith, "4636"), vec!["date"]);
        assert_eq!(
            all(TextOperator::EndsWith, "S"),
            vec!["text", "text with other case"]
        );
        assert_eq!(all(TextOperator::EndsWith, "SE"), vec!["false"]);
        assert_eq!(
            all(TextOperator::Equals, "YES"),
            vec!["text", "text with other case"]
        );
        assert_eq!(all(TextOperator::Equals, "5"), Vec::<&str>::new());
    }

    #[test]
    fn blank_means_no_text_but_spaces_and_an_error_is_neither_blank_nor_not_blank() {
        assert_eq!(blank(&Probe::Empty), Some(true));
        assert_eq!(blank(&text("   ")), Some(true));
        assert_eq!(blank(&text("")), Some(true));
        assert_eq!(blank(&text("\u{a0}")), Some(false));
        assert_eq!(blank(&number(0.0)), Some(false));
        assert_eq!(blank(&Probe::Logical(false)), Some(false));
        assert_eq!(blank(&error()), None);
    }

    #[test]
    fn repeat_keys_tell_kinds_apart_and_ignore_case() {
        assert_ne!(repeat_key(&number(5.0)), repeat_key(&text("5")));
        assert_ne!(repeat_key(&Probe::Logical(true)), repeat_key(&text("true")));
        assert_eq!(repeat_key(&text("Yes")), repeat_key(&text("yES")));
        assert_eq!(repeat_key(&number(0.0)), repeat_key(&number(-0.0)));
        assert_eq!(repeat_key(&Probe::Empty), None);
        assert_eq!(repeat_key(&error()), repeat_key(&error()));
    }
}
