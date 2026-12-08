#![allow(clippy::unwrap_used)]
#![allow(clippy::panic)]

use std::io::{Cursor, Read, Write};

use ironcalc::export::save_xlsx_to_writer;
use ironcalc::import::load_from_xlsx_bytes;
use ironcalc_base::types::Comment;
use ironcalc_base::{Model, UserModel};

fn written(model: &Model) -> Vec<u8> {
    save_xlsx_to_writer(model, Cursor::new(Vec::new()))
        .unwrap()
        .into_inner()
}

fn part(bytes: &[u8], name: &str) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut file = archive.by_name(name).unwrap();
    let mut text = String::new();
    file.read_to_string(&mut text).unwrap();
    text
}

fn with_parts(bytes: &[u8], replaced: &[(&str, String)]) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).unwrap();
        let name = file.name().unwrap().to_string();
        let mut content = Vec::new();
        file.read_to_end(&mut content).unwrap();
        if let Some((_, text)) = replaced.iter().find(|(path, _)| *path == name) {
            content = text.as_bytes().to_vec();
        }
        out.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        out.write_all(&content).unwrap();
    }
    out.finish().unwrap().into_inner()
}

const COMMENTS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" mc:Ignorable="xr" xmlns:xr="http://schemas.microsoft.com/office/spreadsheetml/2014/revision"><authors><author>Ann Lee</author></authors><commentList><comment ref="B3" authorId="0" shapeId="0" xr:uid="{6A1E5D0C-0000-4000-8000-000000000001}"><text><r><rPr><b/><sz val="9"/><color indexed="81"/><rFont val="Tahoma"/><family val="2"/></rPr><t>Ann Lee:</t></r><r><rPr><sz val="9"/><color indexed="81"/><rFont val="Tahoma"/><family val="2"/></rPr><t xml:space="preserve">
Check the rate</t></r></text></comment></commentList></comments>"#;

const VML: &str = r##"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:x="urn:schemas-microsoft-com:office:excel"><o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="1"/></o:shapelayout><v:shapetype id="_x0000_t202" coordsize="21600,21600" o:spt="202" path="m,l,21600r21600,l21600,xe"><v:stroke joinstyle="miter"/><v:path gradientshapeok="t" o:connecttype="rect"/></v:shapetype><v:shape id="_x0000_s1025" type="#_x0000_t202" style="position:absolute;margin-left:120pt;margin-top:20pt;width:240pt;height:90pt;z-index:1;visibility:visible" fillcolor="#ffffe1" o:insetmode="auto"><v:fill color2="#ffffe1"/><v:shadow on="t" color="black" obscured="t"/><v:path o:connecttype="none"/><v:textbox style="mso-direction-alt:auto"><div style="text-align:left"></div></v:textbox><x:ClientData ObjectType="Note"><x:MoveWithCells/><x:SizeWithCells/><x:Anchor>2, 15, 1, 10, 6, 31, 7, 4</x:Anchor><x:AutoFill>False</x:AutoFill><x:Row>2</x:Row><x:Column>1</x:Column><x:Visible/></x:ClientData></v:shape></xml>"##;

fn opened(bytes: &[u8]) -> Model<'static> {
    Model::from_workbook(
        load_from_xlsx_bytes(bytes, "notes", "en", "UTC").unwrap(),
        "en",
    )
    .unwrap()
}

fn excel_note() -> Vec<u8> {
    let mut model = Model::new_empty("notes", "en", "UTC", "en").unwrap();
    model.set_user_input(0, 3, 2, "0.05".to_string()).unwrap();
    model.workbook.worksheets[0].comments = vec![Comment {
        text: "Ann Lee:\nCheck the rate".to_string(),
        author_name: "Ann Lee".to_string(),
        author_id: None,
        cell_ref: "B3".to_string(),
        ..Default::default()
    }];
    model.evaluate();
    let plain = written(&model);
    with_parts(
        &plain,
        &[
            ("xl/comments1.xml", COMMENTS.to_string()),
            ("xl/drawings/vmlDrawing1.vml", VML.to_string()),
        ],
    )
}

// A note keeps its size, its place beside the cell, whether it is shown, its
// bold author line and the id that ties it to a threaded comment.
#[test]
fn a_note_downloads_with_its_size_shown_state_runs_and_thread_id() {
    let model = opened(&excel_note());
    let note = &model.workbook.worksheets[0].comments[0];
    assert_eq!(note.text, "Ann Lee:\nCheck the rate");
    assert!(note
        .shape
        .as_deref()
        .unwrap()
        .contains("width:240pt;height:90pt"));
    let bytes = written(&model);
    let comments = part(&bytes, "xl/comments1.xml");
    assert!(comments.contains("<b/>"), "{comments}");
    assert!(comments.contains("{6A1E5D0C-0000-4000-8000-000000000001}"));
    assert!(comments.contains("ref=\"B3\""));
    let vml = part(&bytes, "xl/drawings/vmlDrawing1.vml");
    assert!(vml.contains("width:240pt;height:90pt"), "{vml}");
    assert!(vml.contains("<x:Visible/>"));
    assert!(vml.contains("<x:Anchor>2, 15, 1, 10, 6, 31, 7, 4</x:Anchor>"));
    let again = load_from_xlsx_bytes(&bytes, "notes", "en", "UTC").unwrap();
    assert_eq!(
        again.worksheets[0].comments,
        model.workbook.worksheets[0].comments
    );
}

// A row inserted above moves the note's cell, and its shape follows: its row,
// and its anchor by the same number of rows.
#[test]
fn a_note_shape_follows_its_cell_when_rows_are_inserted_above() {
    let model = opened(&excel_note());
    let mut user = UserModel::from_model(model);
    user.insert_rows(0, 1, 2).unwrap();
    let note = &user.get_model().workbook.worksheets[0].comments[0];
    assert_eq!(note.cell_ref, "B5");
    let bytes = written(user.get_model());
    let vml = part(&bytes, "xl/drawings/vmlDrawing1.vml");
    assert!(
        vml.contains("<x:Row>4</x:Row><x:Column>1</x:Column>"),
        "{vml}"
    );
    assert!(
        vml.contains("<x:Anchor>2, 15, 3, 10, 6, 31, 9, 4</x:Anchor>"),
        "{vml}"
    );
    assert!(part(&bytes, "xl/comments1.xml").contains("ref=\"B5\""));
}

// Once the text is edited the runs no longer show it, so the note is written
// as plain text; its shape stays.
#[test]
fn an_edited_note_is_written_with_its_new_text_and_keeps_its_shape() {
    let model = opened(&excel_note());
    let mut user = UserModel::from_model(model);
    let mut notes = user.get_model().workbook.worksheets[0].comments.clone();
    notes[0].text = "Rate checked".to_string();
    user.set_comments(0, notes).unwrap();
    let bytes = written(user.get_model());
    let comments = part(&bytes, "xl/comments1.xml");
    assert!(comments.contains(">Rate checked</t>"), "{comments}");
    assert!(!comments.contains("<b/>"));
    assert!(part(&bytes, "xl/drawings/vmlDrawing1.vml").contains("width:240pt;height:90pt"));
    user.undo().unwrap();
    let comments = part(&written(user.get_model()), "xl/comments1.xml");
    assert!(comments.contains("<b/>"));
}

// A note added in the app is drawn the way Excel draws a new one.
#[test]
fn a_new_note_gets_excel_s_default_shape_at_its_cell() {
    let shape = ironcalc::export::default_note_shape(4, 2);
    assert!(shape.contains("<x:Row>4</x:Row><x:Column>2</x:Column>"));
    assert!(shape.contains("visibility:hidden"));
}
