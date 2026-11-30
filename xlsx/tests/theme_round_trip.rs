#![allow(clippy::unwrap_used)]
#![allow(clippy::panic)]

use std::io::{Cursor, Read, Write};

use ironcalc::export::save_xlsx_to_writer;
use ironcalc::import::load_from_xlsx_bytes;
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

fn with_part(bytes: &[u8], wanted: &str, replacement: &str) -> Vec<u8> {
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
        let text = if name == wanted {
            replacement.to_string()
        } else {
            text
        };
        writer.start_file(name.as_str(), options).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn theme(dark: &str, light: &str, major: &str, minor: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"Sample\"><a:themeElements>\
<a:clrScheme name=\"Sample\"><a:dk1>{dark}</a:dk1><a:lt1>{light}</a:lt1>\
<a:dk2><a:srgbClr val=\"44546A\"/></a:dk2><a:lt2><a:srgbClr val=\"E7E6E6\"/></a:lt2>\
<a:accent1><a:srgbClr val=\"4472C4\"/></a:accent1><a:accent2><a:srgbClr val=\"ED7D31\"/></a:accent2>\
<a:accent3><a:srgbClr val=\"A5A5A5\"/></a:accent3><a:accent4><a:srgbClr val=\"FFC000\"/></a:accent4>\
<a:accent5><a:srgbClr val=\"5B9BD5\"/></a:accent5><a:accent6><a:srgbClr val=\"70AD47\"/></a:accent6>\
<a:hlink><a:srgbClr val=\"0563C1\"/></a:hlink><a:folHlink><a:srgbClr val=\"954F72\"/></a:folHlink></a:clrScheme>\
<a:fontScheme name=\"Sample\"><a:majorFont><a:latin typeface=\"{major}\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:majorFont>\
<a:minorFont><a:latin typeface=\"{minor}\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:minorFont></a:fontScheme>\
<a:fmtScheme name=\"Sample\"/></a:themeElements></a:theme>"
    )
}

fn through_a_download(theme_xml: &str) -> String {
    let model = Model::new_empty("theme", "en", "UTC", "en").unwrap();
    let bytes = with_part(&written(&model), "xl/theme/theme1.xml", theme_xml);
    let workbook = load_from_xlsx_bytes(&bytes, "theme", "en", "UTC").unwrap();
    let model = Model::from_workbook(workbook, "en").unwrap();
    part(&written(&model), "xl/theme/theme1.xml")
}

#[test]
fn a_theme_colour_keeps_its_kind_and_its_last_colour_through_a_download() {
    let back = through_a_download(&theme(
        "<a:sysClr val=\"windowText\" lastClr=\"1F1F1F\"/>",
        "<a:srgbClr val=\"FFFFFF\"/>",
        "Calibri Light",
        "Calibri",
    ));
    assert!(
        back.contains("<a:dk1><a:sysClr val=\"windowText\" lastClr=\"1F1F1F\"/></a:dk1>"),
        "{back}"
    );
    assert!(
        back.contains("<a:lt1><a:srgbClr val=\"FFFFFF\"/></a:lt1>"),
        "{back}"
    );
}

#[test]
fn an_rgb_dark_colour_and_a_system_light_colour_keep_their_kinds() {
    let back = through_a_download(&theme(
        "<a:srgbClr val=\"0D0D0D\"/>",
        "<a:sysClr val=\"window\" lastClr=\"FAFAFA\"/>",
        "Calibri Light",
        "Calibri",
    ));
    assert!(
        back.contains("<a:dk1><a:srgbClr val=\"0D0D0D\"/></a:dk1>"),
        "{back}"
    );
    assert!(
        back.contains("<a:lt1><a:sysClr val=\"window\" lastClr=\"FAFAFA\"/></a:lt1>"),
        "{back}"
    );
}

#[test]
fn a_system_colour_without_a_last_colour_reads_as_the_usual_system_colour() {
    let model = Model::new_empty("theme", "en", "UTC", "en").unwrap();
    let bytes = with_part(
        &written(&model),
        "xl/theme/theme1.xml",
        &theme(
            "<a:sysClr val=\"windowText\"/>",
            "<a:sysClr val=\"window\"/>",
            "Calibri Light",
            "Calibri",
        ),
    );
    let workbook = load_from_xlsx_bytes(&bytes, "theme", "en", "UTC").unwrap();
    assert_eq!(
        (workbook.theme.dk1.as_str(), workbook.theme.lt1.as_str()),
        ("#000000", "#FFFFFF")
    );
}

#[test]
fn the_theme_fonts_come_back_in_a_download() {
    let back = through_a_download(&theme(
        "<a:sysClr val=\"windowText\" lastClr=\"000000\"/>",
        "<a:sysClr val=\"window\" lastClr=\"FFFFFF\"/>",
        "Cambria",
        "Gill Sans &amp; Co",
    ));
    assert!(
        back.contains("<a:majorFont><a:latin typeface=\"Cambria\"/>"),
        "{back}"
    );
    assert!(
        back.contains("<a:minorFont><a:latin typeface=\"Gill Sans &amp; Co\"/>"),
        "{back}"
    );
}

#[test]
fn a_new_workbook_writes_the_same_theme_as_before() {
    let model = Model::new_empty("theme", "en", "UTC", "en").unwrap();
    let theme = part(&written(&model), "xl/theme/theme1.xml");
    for expected in [
        "<a:dk1><a:sysClr val=\"windowText\" lastClr=\"000000\"/></a:dk1>",
        "<a:lt1><a:sysClr val=\"window\" lastClr=\"FFFFFF\"/></a:lt1>",
        "<a:dk2><a:srgbClr val=\"44546A\"/></a:dk2>",
        "<a:folHlink><a:srgbClr val=\"954F72\"/></a:folHlink>",
        "<a:majorFont><a:latin typeface=\"Aptos Display\" panose=\"020F0302020204030204\"/>",
        "<a:minorFont><a:latin typeface=\"Aptos Narrow\" panose=\"02110004020202020204\"/>",
    ] {
        assert!(theme.contains(expected), "{expected} not in {theme}");
    }
}
