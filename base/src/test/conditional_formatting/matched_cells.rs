use crate::{
    cf_types::{CfRuleInput, ValueOperator},
    test::util::new_empty_model,
};

use super::red_fill;

fn greater_than(threshold: &str) -> CfRuleInput {
    CfRuleInput::CellIs {
        operator: ValueOperator::GreaterThan,
        formula: threshold.to_string(),
        formula2: None,
        format: red_fill(),
        stop_if_true: false,
    }
}

#[test]
fn only_the_cells_a_rule_matched_are_listed() {
    let mut model = new_empty_model();
    for row in 1i32..=5 {
        model.set_user_input(0, row, 1, row.to_string()).unwrap();
    }
    model
        .add_conditional_formatting(0, "A1:A10", greater_than("3"))
        .unwrap();
    model.evaluate();
    assert_eq!(model.conditional_cells(0), vec![(4, 1), (5, 1)]);
}

#[test]
fn the_list_follows_the_values_after_an_edit() {
    let mut model = new_empty_model();
    for row in 1i32..=5 {
        model.set_user_input(0, row, 1, row.to_string()).unwrap();
    }
    model
        .add_conditional_formatting(0, "A1:A10", greater_than("3"))
        .unwrap();
    model.evaluate();
    model.set_user_input(0, 1, 1, "9".to_string()).unwrap();
    model.set_user_input(0, 5, 1, "0".to_string()).unwrap();
    model.evaluate();
    assert_eq!(model.conditional_cells(0), vec![(1, 1), (4, 1)]);
}

#[test]
fn a_sheet_lists_only_its_own_cells() {
    let mut model = new_empty_model();
    model.add_sheet("Second").unwrap();
    model.set_user_input(0, 1, 1, "7".to_string()).unwrap();
    model.set_user_input(1, 2, 2, "7".to_string()).unwrap();
    model
        .add_conditional_formatting(1, "B1:B5", greater_than("3"))
        .unwrap();
    model.evaluate();
    assert_eq!(model.conditional_cells(0), Vec::<(i32, i32)>::new());
    assert_eq!(model.conditional_cells(1), vec![(2, 2)]);
}
