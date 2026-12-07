#![allow(clippy::unwrap_used)]

use crate::cf_types::{CfRuleInput, ValueOperator};
use crate::test::user_model::util::new_empty_user_model;
use crate::types::{Dxf, DxfFont};

fn bold_above(limit: &str) -> CfRuleInput {
    CfRuleInput::CellIs {
        operator: ValueOperator::GreaterThan,
        formula: limit.to_string(),
        formula2: None,
        format: Dxf {
            font: Some(DxfFont {
                b: Some(true),
                ..DxfFont::default()
            }),
            ..Dxf::default()
        },
        stop_if_true: false,
    }
}

fn bold(model: &crate::UserModel, row: i32) -> bool {
    model
        .get_model()
        .get_extended_style_for_cell(0, row, 1)
        .unwrap()
        .style
        .font
        .b
}

#[test]
fn a_rule_changed_while_evaluation_is_paused_shows_after_a_refresh_that_runs_no_formula() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "7").unwrap();
    model.set_user_input(0, 2, 1, "3").unwrap();
    model.set_user_input(0, 3, 1, "=RAND()").unwrap();
    let random = model.get_formatted_cell_value(0, 3, 1).unwrap();
    model.pause_evaluation();

    model
        .add_conditional_formatting(0, "A1:A2", bold_above("5"))
        .unwrap();
    assert!(!bold(&model, 1));
    model.refresh_conditional_formatting();
    assert!(bold(&model, 1));
    assert!(!bold(&model, 2));

    model
        .update_conditional_formatting(0, 0, "A1:A2", bold_above("2"))
        .unwrap();
    model.refresh_conditional_formatting();
    assert!(bold(&model, 2));

    model.delete_conditional_formatting(0, 0).unwrap();
    model.refresh_conditional_formatting();
    assert!(!bold(&model, 1));
    assert!(!bold(&model, 2));

    assert_eq!(model.get_formatted_cell_value(0, 3, 1).unwrap(), random);
}
