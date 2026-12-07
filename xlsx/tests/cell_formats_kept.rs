#![allow(clippy::unwrap_used)]
#![allow(clippy::panic)]

//! Every cell format Excel writes is read into the model and written back
//! unchanged, so a workbook downloads with the formatting it was opened with.

use std::io::{Cursor, Read, Write};

use ironcalc::export::save_xlsx_to_writer;
use ironcalc::import::load_from_xlsx_bytes;
use ironcalc_base::Model;

const STYLES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<fonts count="3">
<font><sz val="11"/><color theme="1"/><name val="Calibri"/><family val="2"/><scheme val="minor"/></font>
<font><u val="doubleAccounting"/><sz val="11"/><name val="Calibri"/><family val="2"/></font>
<font><vertAlign val="superscript"/><u val="double"/><sz val="11"/><name val="Calibri"/><family val="2"/></font>
</fonts>
<fills count="5">
<fill><patternFill patternType="none"/></fill>
<fill><patternFill patternType="gray125"/></fill>
<fill><patternFill patternType="darkGrid"><fgColor rgb="FF112233"/><bgColor rgb="FF445566"/></patternFill></fill>
<fill><gradientFill degree="90"><stop position="0"><color rgb="FFFF0000"/></stop><stop position="1"><color theme="4"/></stop></gradientFill></fill>
<fill><patternFill patternType="none"><fgColor rgb="FFFF0000"/></patternFill></fill>
</fills>
<borders count="3">
<border><left/><right/><top/><bottom/><diagonal/></border>
<border diagonalUp="1" diagonalDown="1"><left style="hair"><color rgb="FF000000"/></left><right style="dashDot"><color rgb="FF000000"/></right><top style="mediumDashed"><color rgb="FF000000"/></top><bottom style="dashDotDot"><color rgb="FF000000"/></bottom><diagonal style="dashed"><color rgb="FFFF0000"/></diagonal></border>
<border><left style="dotted"><color rgb="FF000000"/></left><right style="slantDashDot"><color rgb="FF000000"/></right><top style="mediumDashDot"><color rgb="FF000000"/></top><bottom style="mediumDashDotDot"><color rgb="FF000000"/></bottom><diagonal/></border>
</borders>
<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
<cellXfs count="11">
<xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>
<xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0" applyAlignment="1"><alignment horizontal="left" indent="2" readingOrder="2"/></xf>
<xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0" applyAlignment="1"><alignment textRotation="45" shrinkToFit="1"/></xf>
<xf numFmtId="0" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1"/>
<xf numFmtId="0" fontId="2" fillId="0" borderId="0" xfId="0" applyFont="1"/>
<xf numFmtId="0" fontId="0" fillId="2" borderId="0" xfId="0" applyFill="1"/>
<xf numFmtId="0" fontId="0" fillId="3" borderId="0" xfId="0" applyFill="1"/>
<xf numFmtId="0" fontId="0" fillId="0" borderId="1" xfId="0" applyBorder="1"/>
<xf numFmtId="0" fontId="0" fillId="0" borderId="2" xfId="0" applyBorder="1"/>
<xf numFmtId="0" fontId="0" fillId="4" borderId="0" xfId="0" applyFill="1"/>
<xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0" applyAlignment="1"><alignment textRotation="255" vertical="center"/></xf>
</cellXfs>
<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles>
<dxfs count="0"/>
</styleSheet>"#;

const ROWS: usize = 11;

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

fn with_parts(bytes: &[u8], edit: impl Fn(&str, String) -> String) -> Vec<u8> {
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
        let text = edit(&name, text);
        writer.start_file(name.as_str(), options).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn excel_file() -> Vec<u8> {
    let mut model = Model::new_empty("formats", "en", "UTC", "en").unwrap();
    model.set_user_input(0, 1, 1, "1".to_string()).unwrap();
    model.evaluate();
    let rows: String = (1..=ROWS)
        .map(|row| {
            let style = row - 1;
            format!(r#"<row r="{row}"><c r="A{row}" s="{style}"><v>{row}</v></c></row>"#)
        })
        .collect();
    with_parts(&written(&model), |name, text| match name {
        "xl/styles.xml" => STYLES.to_string(),
        "xl/worksheets/sheet1.xml" => {
            let start = text.find("<sheetData").unwrap();
            let end = match text[start..].find("</sheetData>") {
                Some(at) => start + at + "</sheetData>".len(),
                None => start + text[start..].find("/>").unwrap() + "/>".len(),
            };
            format!(
                "{}<sheetData>{rows}</sheetData>{}",
                &text[..start],
                &text[end..]
            )
        }
        _ => text,
    })
}

fn opened(bytes: &[u8]) -> Model<'static> {
    let workbook = load_from_xlsx_bytes(bytes, "formats", "en", "UTC").unwrap();
    Model::from_workbook(workbook, "en").unwrap()
}

fn style_of(model: &Model, row: i32) -> serde_json::Value {
    serde_json::to_value(model.get_style_for_cell(0, row, 1).unwrap()).unwrap()
}

struct Trip {
    first: Model<'static>,
    styles: String,
    second: Model<'static>,
}

fn trip() -> Trip {
    let first = opened(&excel_file());
    let bytes = written(&first);
    let styles = part(&bytes, "xl/styles.xml");
    let second = opened(&bytes);
    Trip {
        first,
        styles,
        second,
    }
}

fn assert_kept(trip: &Trip, row: i32, snippets: &[&str]) {
    let missing: Vec<&&str> = snippets
        .iter()
        .filter(|snippet| !trip.styles.contains(**snippet))
        .collect();
    assert!(
        missing.is_empty(),
        "row {row}: the written styles miss {missing:?}\n{}",
        trip.styles
    );
    assert_eq!(
        style_of(&trip.first, row),
        style_of(&trip.second, row),
        "row {row} changed on the way through a download"
    );
}

#[test]
fn indent_and_reading_order_are_kept() {
    let trip = trip();
    assert_kept(&trip, 2, &[r#"indent="2""#, r#"readingOrder="2""#]);
    assert_eq!(style_of(&trip.first, 2)["alignment"]["indent"], 2);
}

#[test]
fn rotation_and_shrink_to_fit_are_kept() {
    let trip = trip();
    assert_kept(&trip, 3, &[r#"textRotation="45""#, r#"shrinkToFit="1""#]);
    assert_kept(&trip, 11, &[r#"textRotation="255""#]);
    assert_eq!(style_of(&trip.first, 3)["alignment"]["text_rotation"], 45);
}

#[test]
fn underline_kinds_and_superscript_are_kept() {
    let trip = trip();
    assert_kept(&trip, 4, &[r#"<u val="doubleAccounting"/>"#]);
    assert_kept(
        &trip,
        5,
        &[r#"<u val="double"/>"#, r#"<vertAlign val="superscript"/>"#],
    );
    assert_eq!(
        style_of(&trip.first, 5)["font"]["vert_align"],
        "superscript"
    );
}

#[test]
fn pattern_fills_keep_their_pattern_and_both_colours() {
    let trip = trip();
    assert_kept(
        &trip,
        6,
        &[
            r#"patternType="darkGrid""#,
            r#"<fgColor rgb="FF112233"/>"#,
            r#"<bgColor rgb="FF445566"/>"#,
        ],
    );
}

#[test]
fn gradient_fills_are_kept() {
    let trip = trip();
    assert_kept(
        &trip,
        7,
        &[
            r#"<gradientFill degree="90">"#,
            r#"<stop position="0"><color rgb="FFFF0000"/></stop>"#,
            r#"<stop position="1"><color theme="4"/></stop>"#,
        ],
    );
}

#[test]
fn a_fill_with_no_pattern_has_no_colour() {
    let trip = trip();
    assert!(
        style_of(&trip.first, 10)["fill"]["color"].is_null(),
        "{}",
        style_of(&trip.first, 10)
    );
}

#[test]
fn every_border_style_and_both_diagonals_are_kept() {
    let trip = trip();
    assert_kept(
        &trip,
        8,
        &[
            r#"diagonalUp="1""#,
            r#"diagonalDown="1""#,
            r#"<left style="hair">"#,
            r#"<right style="dashDot">"#,
            r#"<top style="mediumDashed">"#,
            r#"<bottom style="dashDotDot">"#,
            r#"<diagonal style="dashed"><color rgb="FFFF0000"/></diagonal>"#,
        ],
    );
    assert_kept(
        &trip,
        9,
        &[
            r#"<left style="dotted">"#,
            r#"<right style="slantDashDot">"#,
            r#"<top style="mediumDashDot">"#,
            r#"<bottom style="mediumDashDotDot">"#,
        ],
    );
}
