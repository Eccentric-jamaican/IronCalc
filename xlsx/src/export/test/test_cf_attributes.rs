#![allow(clippy::unwrap_used)]

use std::fs;

use ironcalc_base::{
    cf_types::{
        icon_set_icons, CfRule, CfRuleInput, Cfvo, DataBarAxis, DataBarDirection, DataBarFormat,
        DataBarX14, Icon, IconSetFormat, IconThreshold,
    },
    types::{Color, Dxf, Fill},
    Model,
};

use crate::{export::save_to_xlsx, import::load_from_xlsx};

fn red() -> Dxf {
    Dxf {
        fill: Some(Fill {
            color: Color::Rgb("#FF0000".to_string()),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn round_trip(name: &str, rules: Vec<(&str, CfRuleInput)>) -> (Vec<CfRule>, Vec<CfRule>) {
    let mut model = Model::new_empty(name, "en", "UTC", "en").unwrap();
    for row in 1..=10 {
        model.set_user_input(0, row, 1, row.to_string()).unwrap();
    }
    for (range, rule) in rules {
        model.add_conditional_formatting(0, range, rule).unwrap();
    }
    model.evaluate();
    let before: Vec<CfRule> = model.workbook.worksheets[0]
        .conditional_formatting
        .iter()
        .map(|cf| cf.cf_rule.clone())
        .collect();
    let file = format!("temp_{name}.xlsx");
    save_to_xlsx(&model, &file).unwrap();
    let imported = load_from_xlsx(&file, "en", "UTC", "en").unwrap();
    fs::remove_file(&file).unwrap();
    let after = imported.workbook.worksheets[0]
        .conditional_formatting
        .iter()
        .map(|cf| cf.cf_rule.clone())
        .collect();
    (before, after)
}

fn sorted(mut rules: Vec<CfRule>) -> Vec<String> {
    rules.sort_by_key(|rule| format!("{rule:?}"));
    rules.iter().map(|rule| format!("{rule:?}")).collect()
}

#[test]
fn average_rules_keep_equal_average_and_standard_deviations() {
    let (before, after) = round_trip(
        "cf_average_attributes",
        vec![
            (
                "A1:A10",
                CfRuleInput::AboveAverage {
                    format: red(),
                    stop_if_true: false,
                    equal_average: true,
                    std_dev: 0,
                },
            ),
            (
                "B1:B10",
                CfRuleInput::BelowAverage {
                    format: red(),
                    stop_if_true: false,
                    equal_average: false,
                    std_dev: 2,
                },
            ),
            (
                "C1:C10",
                CfRuleInput::AboveAverage {
                    format: red(),
                    stop_if_true: true,
                    equal_average: true,
                    std_dev: 1,
                },
            ),
        ],
    );
    assert_eq!(sorted(before), sorted(after));
}

#[test]
fn a_2007_data_bar_keeps_its_lengths_and_gains_no_extension() {
    let (before, after) = round_trip(
        "cf_bar_2007",
        vec![(
            "A1:A10",
            CfRuleInput::DataBar {
                min: Some(Cfvo::Min),
                max: Some(Cfvo::Max),
                positive_color: Color::Rgb("#638EC6".to_string()),
                negative_color: Color::Rgb("#FF0000".to_string()),
                is_gradient: true,
                show_value: true,
                format: DataBarFormat {
                    min_length: Some(20),
                    max_length: Some(80),
                    x14: None,
                },
            },
        )],
    );
    assert_eq!(before, after);
    assert!(matches!(
        &after[0],
        CfRule::DataBar {
            format: DataBarFormat { x14: None, .. },
            ..
        }
    ));
}

#[test]
fn a_2010_data_bar_keeps_every_attribute() {
    let x14 = DataBarX14 {
        min_length: 5,
        max_length: 95,
        border: true,
        border_color: Some(Color::Rgb("#112233".to_string())),
        negative_fill: Some(Color::Rgb("#AA0000".to_string())),
        negative_border_color: Some(Color::Rgb("#440000".to_string())),
        negative_same_as_positive: false,
        negative_border_same_as_positive: false,
        axis: DataBarAxis::Middle,
        axis_color: Some(Color::Rgb("#808080".to_string())),
        direction: DataBarDirection::RightToLeft,
    };
    let (before, after) = round_trip(
        "cf_bar_2010",
        vec![
            (
                "A1:A10",
                CfRuleInput::DataBar {
                    min: None,
                    max: None,
                    positive_color: Color::Rgb("#638EC6".to_string()),
                    negative_color: Color::Rgb("#AA0000".to_string()),
                    is_gradient: false,
                    show_value: false,
                    format: DataBarFormat {
                        min_length: None,
                        max_length: None,
                        x14: Some(x14),
                    },
                },
            ),
            (
                "B1:B10",
                CfRuleInput::DataBar {
                    min: Some(Cfvo::Number(1.0)),
                    max: Some(Cfvo::Percentile(90.0)),
                    positive_color: Color::Rgb("#00B050".to_string()),
                    negative_color: Color::Rgb("#FF0000".to_string()),
                    is_gradient: true,
                    show_value: true,
                    format: DataBarFormat {
                        min_length: None,
                        max_length: None,
                        x14: Some(DataBarX14 {
                            axis: DataBarAxis::None,
                            direction: DataBarDirection::LeftToRight,
                            ..Default::default()
                        }),
                    },
                },
            ),
        ],
    );
    assert_eq!(sorted(before), sorted(after));
}

fn thresholds(name: &str) -> Vec<IconThreshold> {
    let icons = icon_set_icons(name).unwrap();
    let count = icons.len();
    icons
        .into_iter()
        .enumerate()
        .map(|(index, (icon, color))| IconThreshold {
            icon,
            color,
            cfvo: Cfvo::Percent(index as f64 * 100.0 / count as f64),
            is_strict: false,
        })
        .collect()
}

#[test]
fn icon_sets_keep_reverse_percent_and_their_excel_name() {
    let (before, after) = round_trip(
        "cf_icon_attributes",
        vec![
            (
                "A1:A10",
                CfRuleInput::IconSet {
                    thresholds: thresholds("3Arrows"),
                    show_value: false,
                    format: IconSetFormat {
                        set: Some("3Arrows".to_string()),
                        reverse: true,
                        percent: Some(true),
                        custom_icons: None,
                    },
                },
            ),
            (
                "B1:B10",
                CfRuleInput::IconSet {
                    thresholds: thresholds("3Triangles"),
                    show_value: true,
                    format: IconSetFormat {
                        set: Some("3Triangles".to_string()),
                        reverse: true,
                        percent: None,
                        custom_icons: None,
                    },
                },
            ),
            (
                "C1:C10",
                CfRuleInput::IconSet {
                    thresholds: thresholds("3Symbols"),
                    show_value: true,
                    format: IconSetFormat {
                        set: Some("3Symbols".to_string()),
                        reverse: false,
                        percent: None,
                        custom_icons: Some(vec![
                            ("3Arrows".to_string(), 2),
                            ("NoIcons".to_string(), -1),
                            ("3Symbols".to_string(), 0),
                        ]),
                    },
                },
            ),
        ],
    );
    let formats = |rules: &[CfRule]| -> Vec<String> {
        let mut found: Vec<String> = rules
            .iter()
            .filter_map(|rule| match rule {
                CfRule::IconSet { format, .. } => Some(format!("{format:?}")),
                _ => None,
            })
            .collect();
        found.sort();
        found
    };
    assert_eq!(formats(&before).len(), 3);
    assert_eq!(formats(&before), formats(&after));
}

#[test]
fn box_rating_sets_keep_their_name_and_reverse() {
    let (before, after) = round_trip(
        "cf_box_ratings",
        vec![
            (
                "A1:A10",
                CfRuleInput::IconRating {
                    icon: Icon::FlatRectangle,
                    color: Color::Rgb("#4472C4".to_string()),
                    thresholds: vec![
                        (Cfvo::Percent(0.0), false),
                        (Cfvo::Percent(20.0), false),
                        (Cfvo::Percent(40.0), false),
                        (Cfvo::Percent(60.0), false),
                        (Cfvo::Percent(80.0), false),
                    ],
                    show_value: true,
                    format: IconSetFormat {
                        set: Some("5Boxes".to_string()),
                        reverse: true,
                        percent: None,
                        custom_icons: None,
                    },
                },
            ),
            (
                "B1:B10",
                CfRuleInput::IconRating {
                    icon: Icon::FlatRectangle,
                    color: Color::Rgb("#4472C4".to_string()),
                    thresholds: vec![
                        (Cfvo::Percent(0.0), false),
                        (Cfvo::Percent(25.0), false),
                        (Cfvo::Percent(50.0), false),
                        (Cfvo::Percent(75.0), false),
                    ],
                    show_value: false,
                    format: IconSetFormat {
                        set: Some("4Boxes".to_string()),
                        reverse: false,
                        percent: None,
                        custom_icons: None,
                    },
                },
            ),
        ],
    );
    let names = |rules: &[CfRule]| -> Vec<(Option<String>, bool)> {
        let mut found: Vec<(Option<String>, bool)> = rules
            .iter()
            .filter_map(|rule| match rule {
                CfRule::IconRating { format, .. } => Some((format.set.clone(), format.reverse)),
                _ => None,
            })
            .collect();
        found.sort();
        found
    };
    assert_eq!(names(&before).len(), 2);
    assert_eq!(names(&before), names(&after));
}
