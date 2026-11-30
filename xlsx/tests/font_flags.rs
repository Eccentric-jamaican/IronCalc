#![allow(clippy::unwrap_used)]
#![allow(clippy::panic)]

use std::io::{Cursor, Read, Write};

use ironcalc::export::save_xlsx_to_writer;
use ironcalc::import::load_from_xlsx_bytes;
use ironcalc_base::types::{Color, Dxf, DxfFont};
use ironcalc_base::Model;

fn written(model: &Model) -> Vec<u8> {
    save_xlsx_to_writer(model, Cursor::new(Vec::new()))
        .unwrap()
        .into_inner()
}

fn part(bytes: &[u8], name: &str) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn with_part(bytes: &[u8], wanted: &str, edit: impl Fn(&str) -> String) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).unwrap();
        if file.is_dir() {
            continue;
        }
        let name = file.name().unwrap().to_string();
        let mut text = String::new();
        file.read_to_string(&mut text).unwrap();
        let text = if name == wanted { edit(&text) } else { text };
        writer.start_file(name.as_str(), options).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn red_text(b: Option<bool>, i: Option<bool>) -> Dxf {
    Dxf {
        font: Some(DxfFont {
            b,
            i,
            color: Color::Rgb("#9C0006".to_string()),
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[test]
fn a_font_flag_switched_off_reads_as_off_in_cell_fonts() {
    let mut model = Model::new_empty("flags", "en", "UTC", "en").unwrap();
    model.set_user_input(0, 1, 1, "text".to_string()).unwrap();
    model.evaluate();
    let bytes = with_part(&written(&model), "xl/styles.xml", |text| {
        let start = text.find("<font>").unwrap() + "<font>".len();
        format!(
            "{}{}{}",
            &text[..start],
            r#"<b val="0"/><i val="false"/><strike val="0"/><u val="none"/>"#,
            &text[start..]
        )
    });
    let workbook = load_from_xlsx_bytes(&bytes, "flags", "en", "UTC").unwrap();
    let font = &workbook.styles.fonts[0];
    assert_eq!(
        (font.b, font.i, font.strike, font.u),
        (false, false, false, false)
    );
}

#[test]
fn a_conditional_format_that_switches_bold_off_keeps_it_off_through_a_download() {
    let mut model = Model::new_empty("flags", "en", "UTC", "en").unwrap();
    model.workbook.styles.dxfs = vec![
        red_text(Some(false), Some(false)),
        red_text(Some(true), None),
        red_text(None, None),
    ];
    let bytes = written(&model);
    let styles = part(&bytes, "xl/styles.xml");
    let dxfs = &styles[styles.find("<dxfs").unwrap()..styles.find("</dxfs>").unwrap()];
    assert_eq!(dxfs.matches(r#"<b val="0"/>"#).count(), 1, "{dxfs}");
    assert_eq!(dxfs.matches(r#"<i val="0"/>"#).count(), 1, "{dxfs}");
    let workbook = load_from_xlsx_bytes(&bytes, "flags", "en", "UTC").unwrap();
    let read: Vec<(Option<bool>, Option<bool>)> = workbook
        .styles
        .dxfs
        .iter()
        .map(|dxf| {
            let font = dxf.font.as_ref().unwrap();
            (font.b, font.i)
        })
        .collect();
    assert_eq!(
        read,
        [(Some(false), Some(false)), (Some(true), None), (None, None)]
    );
}
