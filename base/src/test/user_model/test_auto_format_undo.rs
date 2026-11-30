#![allow(clippy::unwrap_used)]

use crate::{expressions::types::Area, test::util::new_empty_model, UserModel};

fn with_a_money_cell() -> UserModel<'static> {
    let mut model = UserModel::from_model(new_empty_model());
    model.set_user_input(0, 1, 1, "3").unwrap();
    model
        .update_range_style(
            &Area {
                sheet: 0,
                row: 1,
                column: 1,
                width: 1,
                height: 1,
            },
            "num_fmt",
            "#,##0.00",
        )
        .unwrap();
    model.flush_send_queue();
    model.forget_history();
    model
}

fn format_of(model: &UserModel, row: i32, column: i32) -> String {
    model.get_cell_style(0, row, column).unwrap().num_fmt
}

// A formula typed into an empty cell takes the number format of the cell
// it reads. Undoing the typing must take that format away with the formula.
#[test]
fn undoing_a_formula_takes_away_the_number_format_it_brought() {
    let mut model = with_a_money_cell();
    let before = format_of(&model, 1, 2);
    model.set_user_input(0, 1, 2, "=A1*2").unwrap();
    let typed = format_of(&model, 1, 2);
    assert_eq!(typed, "#,##0.00");
    model.undo().unwrap();
    assert_eq!(model.get_cell_content(0, 1, 2).unwrap(), "");
    assert_eq!(format_of(&model, 1, 2), before);
    model.redo().unwrap();
    assert_eq!(format_of(&model, 1, 2), typed);
}

#[test]
fn undoing_a_formula_from_its_diffs_takes_away_the_number_format_it_brought() {
    let mut model = with_a_money_cell();
    let before = format_of(&model, 1, 2);
    model.set_user_input(0, 1, 2, "=A1*2").unwrap();
    let change = model.flush_send_queue();
    model
        .apply_external_diffs(&UserModel::invert_diffs(&change).unwrap())
        .unwrap();
    assert_eq!(format_of(&model, 1, 2), before);
}

// A cell that had no style of its own goes back to the style it inherits,
// not to the library's default style, which a workbook made elsewhere does
// not use: its font would differ from the cells around it.
#[test]
fn undoing_a_formula_gives_the_cell_back_the_style_it_inherits() {
    let mut workbook = new_empty_model();
    workbook.workbook.styles.fonts[0].name = "Calibri".to_string();
    let mut model = UserModel::from_model(workbook);
    model.set_user_input(0, 1, 1, "3").unwrap();
    model
        .update_range_style(
            &Area {
                sheet: 0,
                row: 1,
                column: 1,
                width: 1,
                height: 1,
            },
            "num_fmt",
            "#,##0.00",
        )
        .unwrap();
    model.flush_send_queue();
    model.forget_history();
    model.set_user_input(0, 1, 2, "=A1*2").unwrap();
    model.undo().unwrap();
    assert_eq!(model.get_model().get_cell_style_index(0, 1, 2).unwrap(), 0);
    assert_eq!(model.get_cell_style(0, 1, 2).unwrap().font.name, "Calibri");
}
