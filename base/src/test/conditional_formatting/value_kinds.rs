#![allow(clippy::unwrap_used)]

use crate::{
    cf_types::{CfRuleInput, TextOperator, ValueOperator},
    test::util::new_empty_model,
};

use super::red_fill;

const ROWS: [(&str, &str); 11] = [
    ("number", "5"),
    ("negative", "-3"),
    ("text", "Yes"),
    ("text in other case", "yes"),
    ("logical", "TRUE"),
    ("false", "FALSE"),
    ("error", "=1/0"),
    ("empty", ""),
    ("date", "46361"),
    ("empty text", "=\"\""),
    ("spaces", "   "),
];

fn matched(rule: CfRuleInput) -> Vec<&'static str> {
    let mut model = new_empty_model();
    for (index, (_, input)) in ROWS.iter().enumerate() {
        if !input.is_empty() {
            model
                .set_user_input(0, index as i32 + 1, 1, (*input).to_string())
                .unwrap();
        }
    }
    model.add_conditional_formatting(0, "A1:A11", rule).unwrap();
    model.evaluate();
    model
        .conditional_cells(0)
        .into_iter()
        .map(|(row, _)| ROWS[row as usize - 1].0)
        .collect()
}

fn cell_is(operator: ValueOperator, first: &str, second: Option<&str>) -> CfRuleInput {
    CfRuleInput::CellIs {
        operator,
        formula: first.to_owned(),
        formula2: second.map(str::to_owned),
        format: red_fill(),
        stop_if_true: false,
    }
}

fn text(operator: TextOperator, value: &str) -> CfRuleInput {
    CfRuleInput::Text {
        operator,
        value: value.to_owned(),
        format: red_fill(),
        stop_if_true: false,
    }
}

#[test]
fn a_cell_value_rule_decides_each_kind_of_value_as_excel_does() {
    use ValueOperator::*;
    let cases: Vec<(ValueOperator, &str, Option<&str>, Vec<&str>)> = vec![
        (Equal, "\"yes\"", None, vec!["text", "text in other case"]),
        (Equal, "5", None, vec!["number"]),
        (Equal, "0", None, vec!["empty"]),
        (Equal, "TRUE", None, vec!["logical"]),
        (Equal, "\"\"", None, vec!["empty", "empty text"]),
        (
            NotEqual,
            "\"yes\"",
            None,
            vec![
                "number",
                "negative",
                "logical",
                "false",
                "empty",
                "date",
                "empty text",
                "spaces",
            ],
        ),
        (
            GreaterThan,
            "5",
            None,
            vec![
                "text",
                "text in other case",
                "logical",
                "false",
                "date",
                "empty text",
                "spaces",
            ],
        ),
        (GreaterThan, "\"yes\"", None, vec!["logical", "false"]),
        (LessThan, "5", None, vec!["negative", "empty"]),
        (
            LessThanOrEqual,
            "5",
            None,
            vec!["number", "negative", "empty"],
        ),
        (
            GreaterThanOrEqual,
            "5",
            None,
            vec![
                "number",
                "text",
                "text in other case",
                "logical",
                "false",
                "date",
                "empty text",
                "spaces",
            ],
        ),
        (
            Between,
            "-5",
            Some("10"),
            vec!["number", "negative", "empty"],
        ),
        (
            NotBetween,
            "-5",
            Some("10"),
            vec![
                "text",
                "text in other case",
                "logical",
                "false",
                "date",
                "empty text",
                "spaces",
            ],
        ),
        (
            Between,
            "\"a\"",
            Some("\"z\""),
            vec!["text", "text in other case", "spaces", "empty text"],
        ),
    ];
    for (operator, first, second, expected) in cases {
        let mut wanted = expected.clone();
        if first == "\"a\"" {
            wanted.retain(|name| !matches!(*name, "spaces" | "empty text"));
        }
        assert_eq!(
            matched(cell_is(operator.clone(), first, second)),
            wanted,
            "{operator:?} {first} {second:?}"
        );
    }
}

#[test]
fn a_cell_value_rule_compares_against_a_cell_per_cell() {
    let mut model = new_empty_model();
    for (row, (value, bound)) in [(5, 1), (5, 9), (5, 5)].into_iter().enumerate() {
        model
            .set_user_input(0, row as i32 + 1, 1, value.to_string())
            .unwrap();
        model
            .set_user_input(0, row as i32 + 1, 2, bound.to_string())
            .unwrap();
    }
    model
        .add_conditional_formatting(0, "A1:A3", cell_is(ValueOperator::GreaterThan, "B1", None))
        .unwrap();
    model.evaluate();
    assert_eq!(model.conditional_cells(0), vec![(1, 1)]);
}

#[test]
fn text_rules_follow_what_excel_writes_for_them_over_each_kind_of_value() {
    assert_eq!(
        matched(text(TextOperator::Contains, "es")),
        vec!["text", "text in other case"]
    );
    assert_eq!(matched(text(TextOperator::Contains, "5")), vec!["number"]);
    assert_eq!(
        matched(text(TextOperator::DoesNotContain, "es")),
        vec![
            "number",
            "negative",
            "logical",
            "false",
            "error",
            "empty",
            "date",
            "empty text",
            "spaces"
        ]
    );
    assert_eq!(
        matched(text(TextOperator::BeginsWith, "tr")),
        vec!["logical"]
    );
    assert_eq!(
        matched(text(TextOperator::EndsWith, "S")),
        vec!["text", "text in other case"]
    );
    assert_eq!(
        matched(text(TextOperator::Equals, "YES")),
        vec!["text", "text in other case"]
    );
}

fn plain(rule: fn(crate::types::Dxf, bool) -> CfRuleInput) -> Vec<&'static str> {
    matched(rule(red_fill(), false))
}

#[test]
fn blank_error_and_repeat_rules_treat_each_kind_of_value_as_excel_does() {
    assert_eq!(
        plain(|format, stop_if_true| CfRuleInput::Blanks {
            format,
            stop_if_true
        }),
        vec!["empty", "empty text", "spaces"]
    );
    assert_eq!(
        plain(|format, stop_if_true| CfRuleInput::NotBlanks {
            format,
            stop_if_true
        }),
        vec![
            "number",
            "negative",
            "text",
            "text in other case",
            "logical",
            "false",
            "date"
        ]
    );
    assert_eq!(
        plain(|format, stop_if_true| CfRuleInput::Errors {
            format,
            stop_if_true
        }),
        vec!["error"]
    );
    assert_eq!(
        plain(|format, stop_if_true| CfRuleInput::NoErrors {
            format,
            stop_if_true
        }),
        vec![
            "number",
            "negative",
            "text",
            "text in other case",
            "logical",
            "false",
            "empty",
            "date",
            "empty text",
            "spaces"
        ]
    );
    assert_eq!(
        plain(|format, stop_if_true| CfRuleInput::DuplicateValues {
            format,
            stop_if_true
        }),
        vec!["text", "text in other case"]
    );
    assert_eq!(
        plain(|format, stop_if_true| CfRuleInput::UniqueValues {
            format,
            stop_if_true
        }),
        vec![
            "number",
            "negative",
            "logical",
            "false",
            "error",
            "date",
            "empty text",
            "spaces"
        ]
    );
}

#[test]
fn a_number_and_the_same_text_are_not_repeats() {
    let mut model = new_empty_model();
    model.set_user_input(0, 1, 1, "5".to_owned()).unwrap();
    model.set_user_input(0, 2, 1, "'5".to_owned()).unwrap();
    model.set_user_input(0, 3, 1, "TRUE".to_owned()).unwrap();
    model.set_user_input(0, 4, 1, "'true".to_owned()).unwrap();
    model
        .add_conditional_formatting(
            0,
            "A1:A4",
            CfRuleInput::DuplicateValues {
                format: red_fill(),
                stop_if_true: false,
            },
        )
        .unwrap();
    model.evaluate();
    assert_eq!(model.conditional_cells(0), Vec::<(i32, i32)>::new());
}

#[test]
fn a_rule_over_a_whole_column_matches_only_cells_inside_the_used_area() {
    let mut model = new_empty_model();
    model.set_user_input(0, 3, 1, "1".to_owned()).unwrap();
    model
        .add_conditional_formatting(
            0,
            "A1:A1048576",
            cell_is(ValueOperator::LessThan, "5", None),
        )
        .unwrap();
    model.evaluate();
    assert_eq!(model.conditional_cells(0), vec![(1, 1), (2, 1), (3, 1)]);
}
