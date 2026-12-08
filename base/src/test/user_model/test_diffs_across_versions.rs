#![allow(clippy::unwrap_used)]

use crate::cf_types::{CfRuleInput, ValueOperator};
use crate::expressions::types::Area;
use crate::types::{
    Alignment, BorderItem, BorderStyle, Color, Dxf, Fill, FillPattern, FontVerticalAlignment,
    GradientFill, GradientKind, GradientStop, Style, Underline,
};
use crate::{BorderArea, UserModel};

/// Undo steps a server stored with the fork at 577aebc0, before fonts,
/// fills, alignments and borders gained their new fields. The edits that
/// made them are `styled_edits`.
const STORED_BEFORE: &[u8] = include_bytes!("styled_diffs_before.bin");

fn area(sheet: u32, row: i32, column: i32, width: i32, height: i32) -> Area {
    Area {
        sheet,
        row,
        column,
        width,
        height,
    }
}

fn styled_edits(model: &mut UserModel) {
    model.set_user_input(0, 1, 1, "5").unwrap();
    model.set_user_input(0, 2, 1, "text").unwrap();
    for (path, value) in [
        ("font.b", "true"),
        ("font.i", "true"),
        ("font.u", "true"),
        ("font.strike", "true"),
        ("font.color", "#00FF00"),
        ("font.size", "14"),
        ("fill.color", "#FF0000"),
        ("num_fmt", "#,##0.00"),
        ("alignment.horizontal", "center"),
        ("alignment.vertical", "top"),
        ("alignment.wrap_text", "true"),
    ] {
        model
            .update_range_style(&area(0, 1, 1, 2, 2), path, value)
            .unwrap();
    }
    for (style, column) in [
        ("thin", 4),
        ("medium", 5),
        ("thick", 6),
        ("double", 7),
        ("dotted", 8),
        ("slantdashdot", 9),
        ("mediumdashed", 10),
        ("mediumdashdotdot", 11),
        ("mediumdashdot", 12),
    ] {
        let border: BorderArea = serde_json::from_str(&format!(
            r##"{{"item":{{"style":"{style}","color":"#0000FF"}},"type":"All"}}"##
        ))
        .unwrap();
        model
            .set_area_with_border(&area(0, 3, column, 1, 2), &border)
            .unwrap();
    }
    model
        .add_conditional_formatting(
            0,
            "A1:A5",
            CfRuleInput::CellIs {
                operator: ValueOperator::GreaterThan,
                formula: "3".to_string(),
                formula2: None,
                format: Dxf {
                    fill: Some(Fill {
                        color: Color::Rgb("#FFC7CE".to_string()),
                        ..Default::default()
                    }),
                    font: None,
                    border: None,
                    num_fmt: None,
                    alignment: None,
                },
                stop_if_true: false,
            },
        )
        .unwrap();
    model.new_sheet().unwrap();
    model.set_user_input(1, 1, 1, "kept").unwrap();
    model
        .update_range_style(&area(1, 1, 1, 1, 1), "font.b", "true")
        .unwrap();
    model.delete_sheet(1).unwrap();
}

fn blank() -> UserModel<'static> {
    UserModel::new_empty("model", "en", "UTC", "en").unwrap()
}

fn shown(model: &UserModel) -> serde_json::Value {
    let model = model.get_model();
    let mut cells = Vec::new();
    for row in 1..=5 {
        for column in 1..=13 {
            cells.push(serde_json::json!([
                row,
                column,
                model.get_style_for_cell(0, row, column).unwrap(),
                model.get_cell_input(0, row, column).unwrap(),
            ]));
        }
    }
    let mut conditional =
        serde_json::json!(model.workbook.worksheet(0).unwrap().conditional_formatting);
    for rule in conditional.as_array_mut().into_iter().flatten() {
        if let Some(rule) = rule.as_object_mut() {
            rule.remove("id");
        }
    }
    serde_json::json!({
        "cells": cells,
        "sheets": model.workbook.get_worksheet_names(),
        "conditional": conditional,
    })
}

#[test]
fn undo_steps_stored_before_the_new_style_fields_still_apply_and_undo() {
    let mut direct = blank();
    styled_edits(&mut direct);
    let mut replayed = blank();
    replayed.apply_external_diffs(STORED_BEFORE).unwrap();
    assert_eq!(shown(&replayed), shown(&direct));
    let undo = UserModel::invert_diffs(STORED_BEFORE).unwrap();
    replayed.apply_external_diffs(&undo).unwrap();
    assert_eq!(shown(&replayed), shown(&blank()));
}

#[test]
fn a_diff_keeps_every_new_style_field_through_another_model_and_its_undo() {
    let mut model = blank();
    let mut style = model.get_model().get_style_for_cell(0, 2, 2).unwrap();
    style.font.u = true;
    style.font.underline = Underline::DoubleAccounting;
    style.font.vert_align = Some(FontVerticalAlignment::Superscript);
    style.fill = Fill {
        color: Color::Rgb("#112233".to_string()),
        pattern: FillPattern::DarkTrellis,
        bg_color: Color::Rgb("#445566".to_string()),
        gradient: None,
    };
    style.alignment = Some(Alignment {
        indent: 3,
        text_rotation: 135,
        shrink_to_fit: true,
        reading_order: 2,
        ..Default::default()
    });
    style.border.left = Some(BorderItem {
        style: BorderStyle::Hair,
        color: Color::Rgb("#000000".to_string()),
    });
    style.border.right = Some(BorderItem {
        style: BorderStyle::DashDotDot,
        color: Color::Rgb("#000000".to_string()),
    });
    style.border.diagonal_up = true;
    let mut gradient = style.clone();
    gradient.fill = Fill {
        gradient: Some(GradientFill {
            kind: GradientKind::Path,
            degree: 0.0,
            left: 0.5,
            right: 0.5,
            top: 0.5,
            bottom: 0.5,
            stops: vec![
                GradientStop {
                    position: 0.0,
                    color: Color::Rgb("#FFFFFF".to_string()),
                },
                GradientStop {
                    position: 1.0,
                    color: Color::Rgb("#4472C4".to_string()),
                },
            ],
        }),
        ..Default::default()
    };
    model.set_selected_cell(2, 2).unwrap();
    let pasted: Vec<Vec<Style>> = vec![vec![style.clone(), gradient.clone()]];
    model.on_paste_styles(&pasted).unwrap();
    let sent = model.flush_send_queue();

    let mut other = blank();
    other.apply_external_diffs(&sent).unwrap();
    let other_model = other.get_model();
    assert_eq!(other_model.get_style_for_cell(0, 2, 2).unwrap(), style);
    assert_eq!(other_model.get_style_for_cell(0, 2, 3).unwrap(), gradient);

    other
        .apply_external_diffs(&UserModel::invert_diffs(&sent).unwrap())
        .unwrap();
    assert_eq!(shown(&other), shown(&blank()));
}
