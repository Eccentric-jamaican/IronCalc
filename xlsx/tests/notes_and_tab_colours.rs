#![allow(clippy::unwrap_used)]
#![allow(clippy::panic)]

use std::io::{Cursor, Read};

use ironcalc::export::save_xlsx_to_writer;
use ironcalc::import::load_from_xlsx_bytes;
use ironcalc_base::types::{Color, Comment};
use ironcalc_base::Model;

fn written(model: &Model) -> Vec<u8> {
    save_xlsx_to_writer(model, Cursor::new(Vec::new()))
        .unwrap()
        .into_inner()
}

fn part(bytes: &[u8], name: &str) -> Option<String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut file = archive.by_name(name).ok()?;
    let mut text = String::new();
    file.read_to_string(&mut text).unwrap();
    Some(text)
}

fn note(cell_ref: &str, author: &str, text: &str) -> Comment {
    Comment {
        text: text.to_string(),
        author_name: author.to_string(),
        author_id: None,
        cell_ref: cell_ref.to_string(),
        ..Default::default()
    }
}

fn plain(comments: &[Comment]) -> Vec<(String, String, String)> {
    comments
        .iter()
        .map(|note| {
            (
                note.cell_ref.clone(),
                note.author_name.clone(),
                note.text.clone(),
            )
        })
        .collect()
}

fn model_with_notes_and_colours() -> Model<'static> {
    let mut model = Model::new_empty("notes", "en", "UTC", "en").unwrap();
    model.add_sheet("Second").unwrap();
    model.add_sheet("Third").unwrap();
    model.set_user_input(0, 1, 1, "first".to_string()).unwrap();
    model
        .set_sheet_color(0, &Color::Rgb("#FF8800".to_string()))
        .unwrap();
    model.set_sheet_color(1, &Color::Theme(5, -0.25)).unwrap();
    model.workbook.worksheets[0].comments = vec![
        note("B2", "Reviewer A", "Check the total & the <rate>"),
        note("C10", "Reviewer B", "Two\nlines"),
    ];
    model.workbook.worksheets[2].comments = vec![note("A1", "Reviewer A", "On the third sheet")];
    model.evaluate();
    model
}

// Tab colours and cell notes come back after a download and an upload.
#[test]
fn notes_and_tab_colours_survive_a_round_trip() {
    let model = model_with_notes_and_colours();
    let bytes = written(&model);
    let back = load_from_xlsx_bytes(&bytes, "notes", "en", "UTC").unwrap();
    let sheets = &back.worksheets;
    assert_eq!(sheets[0].color, Color::Rgb("#FF8800".to_string()));
    assert_eq!(sheets[1].color, Color::Theme(5, -0.25));
    assert_eq!(sheets[2].color, Color::None);
    assert_eq!(
        plain(&sheets[0].comments),
        plain(&model.workbook.worksheets[0].comments)
    );
    assert!(sheets[1].comments.is_empty());
    assert_eq!(
        plain(&sheets[2].comments),
        plain(&model.workbook.worksheets[2].comments)
    );
}

// Excel shows a note only when the sheet also points at a VML drawing of it,
// so every sheet with notes gets one, with a shape for each note.
#[test]
fn every_sheet_with_notes_gets_a_vml_drawing_excel_can_show() {
    let bytes = written(&model_with_notes_and_colours());
    let sheet = part(&bytes, "xl/worksheets/sheet1.xml").unwrap();
    assert!(sheet.contains("<legacyDrawing r:id="));
    let rels = part(&bytes, "xl/worksheets/_rels/sheet1.xml.rels").unwrap();
    assert!(rels.contains("relationships/comments"));
    assert!(rels.contains("relationships/vmlDrawing"));
    let vml = part(&bytes, "xl/drawings/vmlDrawing1.vml").unwrap();
    assert_eq!(vml.matches("<v:shape ").count(), 2);
    assert!(vml.contains("<x:Row>9</x:Row><x:Column>2</x:Column>"));
    assert!(part(&bytes, "xl/worksheets/sheet2.xml")
        .unwrap()
        .find("legacyDrawing")
        .is_none());
    let third = part(&bytes, "xl/drawings/vmlDrawing3.vml").unwrap();
    assert!(!third.contains("_x0000_s1025"));
    let types = part(&bytes, "[Content_Types].xml").unwrap();
    assert!(types.contains("vmlDrawing"));
    assert!(types.contains("/xl/comments1.xml"));
    assert!(types.contains("/xl/comments3.xml"));
}
