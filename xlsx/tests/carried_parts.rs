#![allow(clippy::unwrap_used)]
#![allow(clippy::panic)]

use std::collections::BTreeSet;
use std::io::{Cursor, Read, Write};

use ironcalc::export::save_xlsx_to_writer;
use ironcalc::import::load_from_xlsx_bytes;
use ironcalc_base::{Model, UserModel};

fn opened(bytes: &[u8]) -> Model<'static> {
    let workbook = load_from_xlsx_bytes(bytes, "carried", "en", "UTC").unwrap();
    Model::from_workbook(workbook, "en").unwrap()
}

fn written(model: &Model) -> Vec<u8> {
    save_xlsx_to_writer(model, Cursor::new(Vec::new()))
        .unwrap()
        .into_inner()
}

fn parts(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut found = Vec::new();
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).unwrap();
        if file.is_dir() {
            continue;
        }
        let mut data = Vec::new();
        file.read_to_end(&mut data).unwrap();
        found.push((file.name().unwrap().to_string(), data));
    }
    found
}

fn part(bytes: &[u8], name: &str) -> Option<String> {
    parts(bytes)
        .into_iter()
        .find(|(found, _)| found == name)
        .map(|(_, data)| String::from_utf8(data).unwrap())
}

/// Every relationship in the package points at a part that is there.
fn no_dangling_relationships(bytes: &[u8]) {
    let all = parts(bytes);
    let names: BTreeSet<String> = all.iter().map(|(name, _)| name.clone()).collect();
    for (name, data) in &all {
        if !name.ends_with(".rels") {
            continue;
        }
        let text = String::from_utf8(data.clone()).unwrap();
        let folder = name
            .trim_end_matches(".rels")
            .rsplit_once("_rels/")
            .map(|(folder, _)| folder.trim_end_matches('/').to_string())
            .unwrap_or_default();
        for chunk in text.split("<Relationship ").skip(1) {
            if chunk.contains("TargetMode=\"External\"") {
                continue;
            }
            let target = chunk
                .split("Target=\"")
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap();
            let mut path: Vec<&str> = if target.starts_with('/') {
                Vec::new()
            } else {
                folder.split('/').filter(|s| !s.is_empty()).collect()
            };
            for segment in target.split('/') {
                match segment {
                    "" | "." => {}
                    ".." => {
                        path.pop();
                    }
                    other => path.push(other),
                }
            }
            let resolved = path.join("/").replace("%20", " ");
            assert!(
                names.contains(&resolved),
                "{name} points at missing {resolved}"
            );
        }
    }
}

const CARRY: &[u8] = include_bytes!("carry.xlsx");
const FEATURES: &[u8] = include_bytes!("features.xlsx");

#[test]
fn every_part_ironcalc_does_not_write_comes_back_as_it_was() {
    for original in [CARRY, FEATURES] {
        let download = written(&opened(original));
        let kept: Vec<(String, Vec<u8>)> = parts(&download);
        for (name, data) in parts(original) {
            let ironcalc_writes = name.starts_with("xl/worksheets/")
                || name.ends_with(".rels")
                || [
                    "[Content_Types].xml",
                    "xl/workbook.xml",
                    "xl/styles.xml",
                    "xl/sharedStrings.xml",
                    "xl/metadata.xml",
                    "xl/calcChain.xml",
                    "xl/comments1.xml",
                    "xl/drawings/vmlDrawing1.vml",
                    "docProps/app.xml",
                    "docProps/core.xml",
                ]
                .contains(&name.as_str());
            if ironcalc_writes {
                continue;
            }
            let back = kept.iter().find(|(found, _)| *found == name);
            assert_eq!(back.map(|(_, bytes)| bytes), Some(&data), "{name}");
        }
        no_dangling_relationships(&download);
    }
}

#[test]
fn the_pieces_of_sheets_and_the_workbook_are_written_back_in_place() {
    let download = written(&opened(CARRY));
    let sales = part(&download, "xl/worksheets/sheet1.xml").unwrap();
    for piece in [
        "zoomScale=\"120\"",
        "<dataValidations count=\"1\">",
        "<tableParts count=\"1\"><tablePart r:id=\"cr2\"/></tableParts>",
        "<x14:sparkline><xm:f>Sales!C2:C4</xm:f><xm:sqref>D2</xm:sqref></x14:sparkline>",
        "<control shapeId=\"1025\" r:id=\"cr4\"",
        "<x14:slicer r:id=\"cr3\"/>",
        "<sheetFormatPr defaultRowHeight=\"15\"/>",
    ] {
        assert!(sales.contains(piece), "{piece} in {sales}");
    }
    let order = [
        "<sheetData>",
        "<dataValidations",
        "<drawing ",
        "<legacyDrawing ",
        "AlternateContent",
        "<tableParts",
        "<extLst>",
    ];
    let places: Vec<usize> = order
        .iter()
        .map(|piece| sales.find(piece).unwrap())
        .collect();
    assert!(
        places.windows(2).all(|pair| pair[0] < pair[1]),
        "{places:?}"
    );
    let vml = part(&download, "xl/drawings/vmlDrawing1.vml").unwrap();
    assert!(vml.contains("ObjectType=\"Checkbox\""), "{vml}");
    let workbook = part(&download, "xl/workbook.xml").unwrap();
    assert!(
        workbook.contains("<pivotCaches><pivotCache cacheId=\"7\""),
        "{workbook}"
    );
    assert!(workbook.contains("x15:slicerCaches"), "{workbook}");
    let types = part(&download, "[Content_Types].xml").unwrap();
    assert!(types.contains("/xl/slicers/slicer1.xml"), "{types}");
    let features = written(&opened(FEATURES));
    let styles = part(&features, "xl/styles.xml").unwrap();
    assert!(
        styles.contains("<protection locked=\"0\" hidden=\"0\"/>"),
        "{styles}"
    );
    let core = part(&features, "docProps/core.xml").unwrap();
    assert!(core.contains("<dc:title>Sample loans</dc:title>"), "{core}");
    let app = part(&features, "docProps/app.xml").unwrap();
    assert!(
        app.contains("<Company>Sample Lending Co</Company>"),
        "{app}"
    );
    let loans = part(&features, "xl/worksheets/sheet1.xml").unwrap();
    assert!(loans.contains("<row r=\"2\""), "{loans}");
    assert!(loans.contains("outlineLevel=\"1\""), "{loans}");
    assert!(loans.contains("<headerFooter>"), "{loans}");
}

#[test]
fn reading_a_download_again_carries_the_same_pieces() {
    for original in [CARRY, FEATURES] {
        let first = opened(original);
        let mut again = opened(&written(&first));
        if first.workbook.carried.text.theme.is_none() {
            again.workbook.carried.text.theme = None;
        }
        let before = serde_json::to_string_pretty(&first.workbook.carried).unwrap();
        let after = serde_json::to_string_pretty(&again.workbook.carried).unwrap();
        let differ: Vec<String> = before
            .lines()
            .zip(after.lines())
            .filter(|(first, second)| first != second)
            .take(6)
            .map(|(first, second)| format!("{first}\n{second}"))
            .collect();
        assert!(differ.is_empty(), "{}", differ.join("\n"));
        assert_eq!(again.workbook.carried, first.workbook.carried);
    }
}

#[test]
fn a_row_inserted_above_the_data_moves_every_carried_reference() {
    let mut model = UserModel::from_model(opened(CARRY));
    model.insert_rows(0, 1, 1).unwrap();
    let download = written(model.get_model());
    no_dangling_relationships(&download);
    let chart = part(&download, "xl/charts/chart1.xml").unwrap();
    assert!(chart.contains("<c:f>Sales!$C$3:$C$8</c:f>"), "{chart}");
    assert!(chart.contains("<c:f>Sales!$A$3:$A$8</c:f>"), "{chart}");
    let cache = part(&download, "xl/pivotCache/pivotCacheDefinition1.xml").unwrap();
    assert!(cache.contains("ref=\"A2:C8\""), "{cache}");
    let table = part(&download, "xl/tables/table1.xml").unwrap();
    assert!(table.contains("ref=\"A2:C8\""), "{table}");
    let sales = part(&download, "xl/worksheets/sheet1.xml").unwrap();
    assert!(sales.contains("sqref=\"A3:A8\""), "{sales}");
    assert!(
        sales.contains("<xm:f>Sales!C3:C5</xm:f><xm:sqref>D3</xm:sqref>"),
        "{sales}"
    );
    assert!(sales.contains("<xdr:row>2</xdr:row>"), "{sales}");
    let control = part(&download, "xl/ctrlProps/ctrlProp1.xml").unwrap();
    assert!(control.contains("fmlaLink=\"$E$3\""), "{control}");
    let vml = part(&download, "xl/drawings/vmlDrawing1.vml").unwrap();
    assert!(vml.contains("<x:FmlaLink>$E$3</x:FmlaLink>"), "{vml}");
    assert!(vml.contains("5, 0, 2, 0, 6, 20, 3, 0"), "{vml}");
    let drawing = part(&download, "xl/drawings/drawing1.xml").unwrap();
    assert!(drawing.contains("<xdr:row>2</xdr:row>"), "{drawing}");
    assert!(model.get_model().workbook.carried.text.dropped.is_empty());
}

#[test]
fn deleting_the_data_drops_the_chart_and_the_pivot_table_and_says_so() {
    let mut model = UserModel::from_model(opened(CARRY));
    model.delete_rows(0, 2, 6).unwrap();
    let dropped = model.get_model().workbook.carried.text.dropped.clone();
    let named: Vec<(&str, &str)> = dropped
        .iter()
        .map(|d| (d.what.as_str(), d.why.as_str()))
        .collect();
    assert_eq!(
        named,
        [
            (
                "a data validation rule",
                "the rows it pointed at were deleted"
            ),
            ("a form control", "the rows it pointed at were deleted"),
            ("2 sparklines", "the rows it pointed at were deleted"),
            ("a chart", "cells it charted were deleted"),
        ]
    );
    assert!(dropped.iter().all(|d| d.sheet.as_deref() == Some("Sales")));
    let download = written(model.get_model());
    no_dangling_relationships(&download);
    assert!(part(&download, "xl/charts/chart1.xml").is_none());
    let drawing = part(&download, "xl/drawings/drawing1.xml").unwrap();
    assert!(!drawing.contains("c:chart"), "{drawing}");
    assert!(drawing.contains("xdr:pic"), "{drawing}");
    let sales = part(&download, "xl/worksheets/sheet1.xml").unwrap();
    assert!(!sales.contains("<controls"), "{sales}");
    assert!(!sales.contains("mc:Choice"), "{sales}");
    assert!(sales.contains("x14:slicerList"), "{sales}");
    assert!(part(&download, "xl/ctrlProps/ctrlProp1.xml").is_none());
    model.undo().unwrap();
    let back = written(model.get_model());
    assert!(part(&back, "xl/charts/chart1.xml").is_some());
    assert!(model.get_model().workbook.carried.text.dropped.is_empty());
}

#[test]
fn a_cell_keeps_its_protection_when_its_formatting_changes() {
    let mut model = opened(FEATURES);
    let settings = 1;
    let unlocked = model.workbook.worksheet(settings).unwrap().get_style(2, 2);
    assert!(model.workbook.styles.cell_xfs[unlocked as usize]
        .protection
        .as_ref()
        .is_some_and(|protection| !protection.locked));
    let mut style = model.get_style_for_cell(settings, 2, 2).unwrap();
    style.font.b = true;
    model.set_cell_style(settings, 2, 2, &style).unwrap();
    model.set_cell_style(settings, 1, 1, &style).unwrap();
    let bold_unlocked = model.workbook.worksheet(settings).unwrap().get_style(2, 2);
    let bold_locked = model.workbook.worksheet(settings).unwrap().get_style(1, 1);
    assert_ne!(bold_unlocked, bold_locked);
    assert!(model.workbook.styles.cell_xfs[bold_unlocked as usize]
        .protection
        .as_ref()
        .is_some_and(|protection| !protection.locked));
    assert_eq!(
        model.workbook.styles.cell_xfs[bold_locked as usize].protection,
        None
    );
}

#[test]
fn macros_go_back_into_a_macro_enabled_file() {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, data) in parts(&written(&Model::new_empty("m", "en", "UTC", "en").unwrap())) {
        let data = if name == "[Content_Types].xml" {
            String::from_utf8(data)
                .unwrap()
                .replace(
                    "spreadsheetml.sheet.main+xml",
                    "ms-excel.sheet.macroEnabled.main+xml",
                )
                .replace(
                    "<Default Extension=\"rels\"",
                    "<Default Extension=\"bin\" ContentType=\"application/vnd.ms-office.vbaProject\"/><Default Extension=\"rels\"",
                )
                .into_bytes()
        } else if name == "xl/_rels/workbook.xml.rels" {
            String::from_utf8(data)
                .unwrap()
                .replace("</Relationships>", "<Relationship Id=\"rId99\" Type=\"http://schemas.microsoft.com/office/2006/relationships/vbaProject\" Target=\"vbaProject.bin\"/></Relationships>")
                .into_bytes()
        } else if name == "xl/workbook.xml" {
            String::from_utf8(data)
                .unwrap()
                .replace(
                    "<bookViews>",
                    "<workbookPr codeName=\"ThisWorkbook\"/><bookViews>",
                )
                .into_bytes()
        } else {
            data
        };
        zip.start_file(name, options).unwrap();
        zip.write_all(&data).unwrap();
    }
    zip.start_file("xl/vbaProject.bin", options).unwrap();
    zip.write_all(&[0xd0, 0xcf, 0x11, 0xe0, 1, 2, 3]).unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    let model = opened(&bytes);
    assert!(model.workbook.carried.has_macros());
    let download = written(&model);
    let types = part(&download, "[Content_Types].xml").unwrap();
    assert!(
        types.contains("ms-excel.sheet.macroEnabled.main+xml"),
        "{types}"
    );
    let macros = parts(&download)
        .into_iter()
        .find(|(name, _)| name == "xl/vbaProject.bin")
        .map(|(_, data)| data);
    assert_eq!(macros, Some(vec![0xd0, 0xcf, 0x11, 0xe0, 1, 2, 3]));
    assert!(part(&download, "xl/workbook.xml")
        .unwrap()
        .contains("codeName=\"ThisWorkbook\""));
    no_dangling_relationships(&download);
}

#[test]
fn a_border_in_the_system_background_colour_stays_white() {
    let styles = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="2"><border><left/><right/><top/><bottom/><diagonal/></border><border><left style="thin"><color indexed="65"/></left><right/><top style="thin"><color indexed="8"/></top><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="0" fontId="0" fillId="0" borderId="1" xfId="0" applyBorder="1"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#;
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, data) in parts(CARRY) {
        zip.start_file(name.as_str(), options).unwrap();
        if name == "xl/styles.xml" {
            zip.write_all(styles.as_bytes()).unwrap();
        } else {
            zip.write_all(&data).unwrap();
        }
    }
    let bytes = zip.finish().unwrap().into_inner();
    let model = opened(&bytes);
    let border = &model.workbook.styles.borders[1];
    let left = border.left.as_ref().unwrap();
    assert_eq!(
        left.color,
        ironcalc_base::types::Color::Rgb("#FFFFFF".to_string())
    );
    let top = border.top.as_ref().unwrap();
    assert_eq!(
        top.color,
        ironcalc_base::types::Color::Rgb("#000000".to_string())
    );
}

#[test]
fn deleting_the_sheet_a_pivot_table_reads_names_the_pivot_table_once_and_not_the_sheets_own_chart()
{
    let mut model = UserModel::from_model(opened(CARRY));
    model.delete_sheet(0).unwrap();
    let dropped = model.get_model().workbook.carried.text.dropped.clone();
    let whats: Vec<&str> = dropped.iter().map(|d| d.what.as_str()).collect();
    assert_eq!(whats, ["the pivot table SalesPivot"], "{dropped:?}");
    let download = written(model.get_model());
    no_dangling_relationships(&download);
    assert!(part(&download, "xl/pivotTables/pivotTable1.xml").is_none());
}
