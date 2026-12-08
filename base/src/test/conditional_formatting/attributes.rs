#![allow(clippy::unwrap_used)]

use crate::{
    cf_types::{
        CfRuleInput, Cfvo, DataBarAxis, DataBarDirection, DataBarFormat, DataBarX14, Icon,
        IconSetFormat, IconThreshold,
    },
    test::util::new_empty_model,
    types::Color,
    Model,
};

use super::red_fill;

fn column_of(values: &[i32]) -> Model<'static> {
    let mut model = new_empty_model();
    for (index, value) in values.iter().enumerate() {
        model
            .set_user_input(0, index as i32 + 1, 1, value.to_string())
            .unwrap();
    }
    model
}

fn matched_rows(model: &mut Model<'static>, range: &str, rule: CfRuleInput) -> Vec<i32> {
    model.add_conditional_formatting(0, range, rule).unwrap();
    model.evaluate();
    model
        .conditional_cells(0)
        .into_iter()
        .map(|(row, _)| row)
        .collect()
}

fn above(equal_average: bool, std_dev: u32) -> CfRuleInput {
    CfRuleInput::AboveAverage {
        format: red_fill(),
        stop_if_true: false,
        equal_average,
        std_dev,
    }
}

fn below(equal_average: bool, std_dev: u32) -> CfRuleInput {
    CfRuleInput::BelowAverage {
        format: red_fill(),
        stop_if_true: false,
        equal_average,
        std_dev,
    }
}

#[test]
fn equal_average_includes_the_cells_equal_to_the_mean() {
    let values = [10, 55, 100];
    let mut plain = column_of(&values);
    assert_eq!(matched_rows(&mut plain, "A1:A3", above(false, 0)), vec![3]);
    let mut equal = column_of(&values);
    assert_eq!(
        matched_rows(&mut equal, "A1:A3", above(true, 0)),
        vec![2, 3]
    );
    let mut equal_below = column_of(&values);
    assert_eq!(
        matched_rows(&mut equal_below, "A1:A3", below(true, 0)),
        vec![1, 2]
    );
}

#[test]
fn standard_deviations_move_the_average_threshold() {
    let values = [10, 20, 30, 40, 50, 60, 70, 80, 90, 100];
    let range = "A1:A10";
    let mut one = column_of(&values);
    assert_eq!(matched_rows(&mut one, range, above(false, 1)), vec![9, 10]);
    let mut two = column_of(&values);
    assert_eq!(
        matched_rows(&mut two, range, above(false, 2)),
        Vec::<i32>::new()
    );
    let mut one_below = column_of(&values);
    assert_eq!(
        matched_rows(&mut one_below, range, below(false, 1)),
        vec![1, 2]
    );
}

fn bar_value(model: &Model<'static>, row: i32) -> f64 {
    model
        .get_extended_style_for_cell(0, row, 1)
        .unwrap()
        .data_bar
        .unwrap()
        .value
}

fn bar(format: DataBarFormat) -> CfRuleInput {
    CfRuleInput::DataBar {
        min: Some(Cfvo::Min),
        max: Some(Cfvo::Max),
        positive_color: Color::Rgb("#638EC6".to_string()),
        negative_color: Color::Rgb("#FF0000".to_string()),
        is_gradient: true,
        show_value: true,
        format,
    }
}

#[test]
fn a_2007_bar_is_drawn_between_ten_and_ninety_percent() {
    let mut model = column_of(&[0, 50, 100]);
    model
        .add_conditional_formatting(0, "A1:A3", bar(DataBarFormat::default()))
        .unwrap();
    model.evaluate();
    assert!((bar_value(&model, 1) - 0.1).abs() < 1e-9);
    assert!((bar_value(&model, 2) - 0.5).abs() < 1e-9);
    assert!((bar_value(&model, 3) - 0.9).abs() < 1e-9);
    assert!(
        !model
            .get_extended_style_for_cell(0, 1, 1)
            .unwrap()
            .data_bar
            .unwrap()
            .x14
    );
}

#[test]
fn a_2007_bar_follows_its_own_lengths() {
    let mut model = column_of(&[0, 100]);
    model
        .add_conditional_formatting(
            0,
            "A1:A2",
            bar(DataBarFormat {
                min_length: Some(30),
                max_length: Some(60),
                x14: None,
            }),
        )
        .unwrap();
    model.evaluate();
    assert!((bar_value(&model, 1) - 0.3).abs() < 1e-9);
    assert!((bar_value(&model, 2) - 0.6).abs() < 1e-9);
}

#[test]
fn a_2010_bar_runs_from_nothing_to_the_whole_cell() {
    let mut model = column_of(&[0, 100]);
    model
        .add_conditional_formatting(
            0,
            "A1:A2",
            bar(DataBarFormat {
                min_length: None,
                max_length: None,
                x14: Some(DataBarX14::default()),
            }),
        )
        .unwrap();
    model.evaluate();
    assert!(bar_value(&model, 1).abs() < 1e-9);
    assert!((bar_value(&model, 2) - 1.0).abs() < 1e-9);
    let drawn = model
        .get_extended_style_for_cell(0, 2, 1)
        .unwrap()
        .data_bar
        .unwrap();
    assert!(drawn.x14);
    assert_eq!(drawn.axis, DataBarAxis::Automatic);
    assert_eq!(drawn.direction, DataBarDirection::Context);
}

#[test]
fn a_2010_bar_with_no_axis_sizes_by_magnitude_and_a_middle_axis_sits_at_half() {
    let mut none = column_of(&[-100, 50]);
    none.add_conditional_formatting(
        0,
        "A1:A2",
        bar(DataBarFormat {
            min_length: None,
            max_length: None,
            x14: Some(DataBarX14 {
                axis: DataBarAxis::None,
                ..Default::default()
            }),
        }),
    )
    .unwrap();
    none.evaluate();
    assert!((bar_value(&none, 1) - 1.0).abs() < 1e-9);
    assert!((bar_value(&none, 2) - 0.5).abs() < 1e-9);

    let mut middle = column_of(&[-100, 50]);
    middle
        .add_conditional_formatting(
            0,
            "A1:A2",
            bar(DataBarFormat {
                min_length: None,
                max_length: None,
                x14: Some(DataBarX14 {
                    axis: DataBarAxis::Middle,
                    ..Default::default()
                }),
            }),
        )
        .unwrap();
    middle.evaluate();
    let drawn = middle
        .get_extended_style_for_cell(0, 2, 1)
        .unwrap()
        .data_bar
        .unwrap();
    assert!((drawn.axis_position - 0.5).abs() < 1e-9);
}

fn arrows(format: IconSetFormat) -> CfRuleInput {
    CfRuleInput::IconSet {
        thresholds: vec![
            IconThreshold {
                icon: Icon::ArrowDown,
                cfvo: Cfvo::Percent(0.0),
                color: Color::Rgb("#e43400".to_string()),
                is_strict: false,
            },
            IconThreshold {
                icon: Icon::ArrowRight,
                cfvo: Cfvo::Percent(33.0),
                color: Color::Rgb("#ffeb84".to_string()),
                is_strict: false,
            },
            IconThreshold {
                icon: Icon::ArrowUp,
                cfvo: Cfvo::Percent(67.0),
                color: Color::Rgb("#84cb1f".to_string()),
                is_strict: false,
            },
        ],
        show_value: true,
        format,
    }
}

fn icon_at(model: &Model<'static>, row: i32) -> Icon {
    model
        .get_extended_style_for_cell(0, row, 1)
        .unwrap()
        .icon
        .unwrap()
        .icon
}

#[test]
fn a_reversed_icon_set_swaps_the_first_and_last_icons() {
    let mut forward = column_of(&[0, 50, 100]);
    forward
        .add_conditional_formatting(0, "A1:A3", arrows(IconSetFormat::default()))
        .unwrap();
    forward.evaluate();
    assert_eq!(icon_at(&forward, 1), Icon::ArrowDown);
    assert_eq!(icon_at(&forward, 2), Icon::ArrowRight);
    assert_eq!(icon_at(&forward, 3), Icon::ArrowUp);

    let mut reversed = column_of(&[0, 50, 100]);
    reversed
        .add_conditional_formatting(
            0,
            "A1:A3",
            arrows(IconSetFormat {
                reverse: true,
                ..Default::default()
            }),
        )
        .unwrap();
    reversed.evaluate();
    assert_eq!(icon_at(&reversed, 1), Icon::ArrowUp);
    assert_eq!(icon_at(&reversed, 2), Icon::ArrowRight);
    assert_eq!(icon_at(&reversed, 3), Icon::ArrowDown);
}

#[test]
fn standard_deviations_are_the_population_deviation_not_the_sample_estimate() {
    let values = [0, 1, 2, 8, 9];
    let mut above_one = column_of(&values);
    assert_eq!(
        matched_rows(&mut above_one, "A1:A5", above(false, 1)),
        vec![4, 5]
    );
    let mut below_one = column_of(&values);
    assert_eq!(
        matched_rows(&mut below_one, "A1:A5", below(false, 1)),
        vec![1]
    );
}
