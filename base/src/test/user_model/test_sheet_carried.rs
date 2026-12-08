#![allow(clippy::unwrap_used)]

use crate::carried::{BinaryPart, CarriedSheet, Fragment, TextPart};
use crate::test::util::new_empty_model;
use crate::types::{Color, Comment, Dxf, Fill};
use crate::UserModel;

fn validation(sqref: &str) -> Fragment {
    Fragment {
        name: "dataValidations".to_string(),
        xml: format!(
            "<dataValidations count=\"1\"><dataValidation type=\"list\" sqref=\"{sqref}\"><formula1>\"a,b\"</formula1></dataValidation></dataValidations>"
        ),
    }
}

fn drawing(xml: &str) -> TextPart {
    TextPart {
        path: "xl/drawings/drawing1.xml".to_string(),
        content_type: "application/vnd.openxmlformats-officedocument.drawing+xml".to_string(),
        xml: xml.to_string(),
        rels: Vec::new(),
    }
}

#[test]
fn set_sheet_carried_is_one_step_that_undo_and_redo_take_back_and_bring_back() {
    let mut model = UserModel::from_model(new_empty_model());
    let sheet_id = model.get_model().workbook.worksheets[0].sheet_id;
    let record = CarriedSheet {
        sheet_id,
        elements: vec![validation("A1:A3")],
        ..Default::default()
    };
    model
        .set_sheet_carried(
            0,
            Some(record.clone()),
            vec![(
                "xl/drawings/drawing1.xml".to_string(),
                Some(drawing("<a/>")),
            )],
        )
        .unwrap();
    let text = &model.get_model().workbook.carried.text;
    assert_eq!(text.sheets, vec![record.clone()]);
    assert_eq!(text.parts, vec![drawing("<a/>")]);
    model.undo().unwrap();
    let text = &model.get_model().workbook.carried.text;
    assert!(text.sheets.is_empty());
    assert!(text.parts.is_empty());
    model.redo().unwrap();
    let text = &model.get_model().workbook.carried.text;
    assert_eq!(text.sheets, vec![record]);
    assert_eq!(text.parts, vec![drawing("<a/>")]);
}

#[test]
fn undoing_one_sheet_s_carried_change_leaves_the_other_sheet_s_record() {
    let mut model = UserModel::from_model(new_empty_model());
    model.new_sheet().unwrap();
    let ids: Vec<u32> = model
        .get_model()
        .workbook
        .worksheets
        .iter()
        .map(|sheet| sheet.sheet_id)
        .collect();
    let first = CarriedSheet {
        sheet_id: ids[0],
        elements: vec![validation("A1")],
        ..Default::default()
    };
    let second = CarriedSheet {
        sheet_id: ids[1],
        elements: vec![validation("B2")],
        ..Default::default()
    };
    model
        .set_sheet_carried(0, Some(first.clone()), Vec::new())
        .unwrap();
    model
        .set_sheet_carried(1, Some(second), Vec::new())
        .unwrap();
    model.undo().unwrap();
    assert_eq!(model.get_model().workbook.carried.text.sheets, vec![first]);
}

#[test]
fn a_carried_change_is_written_by_its_sheet() {
    let mut model = UserModel::from_model(new_empty_model());
    model.new_sheet().unwrap();
    model.flush_send_queue();
    let sheet_id = model.get_model().workbook.worksheets[1].sheet_id;
    model
        .set_sheet_carried(
            1,
            Some(CarriedSheet {
                sheet_id,
                elements: vec![validation("C3")],
                ..Default::default()
            }),
            Vec::new(),
        )
        .unwrap();
    let writes = UserModel::written_by(&model.flush_send_queue()).unwrap();
    assert!(writes.anchors.contains(&1));
    assert!(!writes.anchors.contains(&0));
}

#[test]
fn a_record_for_another_sheet_or_a_part_under_another_path_is_refused() {
    let mut model = UserModel::from_model(new_empty_model());
    let record = CarriedSheet {
        sheet_id: 999,
        ..Default::default()
    };
    assert!(model
        .set_sheet_carried(0, Some(record), Vec::new())
        .is_err());
    assert!(model
        .set_sheet_carried(
            0,
            None,
            vec![("xl/drawings/other.xml".to_string(), Some(drawing("<a/>")))]
        )
        .is_err());
    assert!(!model.can_undo());
}

#[test]
fn a_binary_part_is_added_once_and_never_replaced() {
    let mut model = UserModel::from_model(new_empty_model());
    let picture = BinaryPart {
        path: "xl/media/image1.png".to_string(),
        content_type: "image/png".to_string(),
        bytes: vec![1, 2, 3],
        rels: Vec::new(),
    };
    model.add_carried_binary(picture.clone()).unwrap();
    model.add_carried_binary(picture.clone()).unwrap();
    assert_eq!(model.get_model().workbook.carried.binaries.len(), 1);
    let other = BinaryPart {
        bytes: vec![9],
        ..picture
    };
    assert!(model.add_carried_binary(other).is_err());
    assert!(!model.can_undo());
}

#[test]
fn set_comments_is_one_step_that_undo_takes_back() {
    let mut model = UserModel::from_model(new_empty_model());
    let note = Comment {
        text: "check".to_string(),
        author_name: "Ann".to_string(),
        cell_ref: "B2".to_string(),
        ..Default::default()
    };
    model.set_comments(0, vec![note.clone()]).unwrap();
    assert_eq!(
        model.get_model().workbook.worksheets[0].comments,
        vec![note]
    );
    let writes = UserModel::written_by(&model.flush_send_queue()).unwrap();
    assert!(writes.anchors.contains(&0));
    model.undo().unwrap();
    assert!(model.get_model().workbook.worksheets[0].comments.is_empty());
}

#[test]
fn a_differential_format_is_found_when_it_is_already_there_and_added_once_when_not() {
    let mut model = UserModel::from_model(new_empty_model());
    let before = model.get_model().workbook.styles.dxfs.len();
    let red = Dxf {
        fill: Some(Fill {
            color: Color::Rgb("#FF0000".to_string()),
            ..Fill::default()
        }),
        ..Dxf::default()
    };
    let first = model.differential_format(red.clone());
    assert_eq!(first as usize, before);
    assert_eq!(model.differential_format(red.clone()), first);
    let blue = Dxf {
        fill: Some(Fill {
            color: Color::Rgb("#0000FF".to_string()),
            ..Fill::default()
        }),
        ..Dxf::default()
    };
    assert_eq!(model.differential_format(blue) as usize, before + 1);
    assert_eq!(model.get_model().workbook.styles.dxfs[first as usize], red);
}
