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

fn with_custom_xml(bytes: &[u8]) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    let item_rels = |props: &str| {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXmlProps\" Target=\"{props}\"/>\
</Relationships>"
        )
    };
    let props = |id: &str| {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\"?>\
<ds:datastoreItem ds:itemID=\"{{{id}}}\" xmlns:ds=\"http://schemas.openxmlformats.org/officeDocument/2006/customXml\"><ds:schemaRefs/></ds:datastoreItem>"
        )
    };
    let added: Vec<(&str, String)> = vec![
        (
            "customXml/item1.xml",
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><bindings><binding ref=\"Sales!$B$2:$B$4\"/></bindings>".to_string(),
        ),
        ("customXml/_rels/item1.xml.rels", item_rels("itemProps1.xml")),
        (
            "customXml/itemProps1.xml",
            props("6E5B3E0B-1D5A-4F37-9C61-0B0A6C7B8E11"),
        ),
        (
            "customXml/item2.xml",
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><report><label>Sales!B2</label></report>".to_string(),
        ),
        ("customXml/_rels/item2.xml.rels", item_rels("itemProps2.xml")),
        (
            "customXml/itemProps2.xml",
            props("1F2E3D4C-5B6A-4798-8A9B-0C1D2E3F4A5B"),
        ),
        (
            "customXml/item3.xml",
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><linen bedsheet=\"Sales\" count=\"2\"/>".to_string(),
        ),
        ("customXml/_rels/item3.xml.rels", item_rels("itemProps3.xml")),
        (
            "customXml/itemProps3.xml",
            props("2A3B4C5D-6E7F-4081-9A2B-3C4D5E6F7A8B"),
        ),
        (
            "customXml/item4.xml",
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><owner region=\"Sales\"><department>Sales</department><memo>Totals are on Sales!B2 and below</memo></owner>".to_string(),
        ),
        ("customXml/_rels/item4.xml.rels", item_rels("itemProps4.xml")),
        (
            "customXml/itemProps4.xml",
            props("3B4C5D6E-7F80-4192-8B3C-4D5E6F7A8B9C"),
        ),
        (
            "customXml/item5.xml",
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><cells xmlns:b=\"urn:example:bind\"><b:binding><b:sheet>Sales</b:sheet><b:cell>A1</b:cell></b:binding></cells>".to_string(),
        ),
        ("customXml/_rels/item5.xml.rels", item_rels("itemProps5.xml")),
        (
            "customXml/itemProps5.xml",
            props("4C5D6E7F-8091-42A3-9C4D-5E6F7A8B9CAD"),
        ),
        (
            "customXml/item6.xml",
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><binding sheet=\"Sales\"><memo>Ask the desk before changing Sales</memo></binding>".to_string(),
        ),
        ("customXml/_rels/item6.xml.rels", item_rels("itemProps6.xml")),
        (
            "customXml/itemProps6.xml",
            props("5D6E7F80-91A2-43B4-8D5E-6F7A8B9CADBE"),
        ),
        (
            "customXml/item7.xml",
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><data><binding ref=\"Sales!$B$2\"/><memo>Kept with the part</memo></data>".to_string(),
        ),
        ("customXml/_rels/item7.xml.rels", item_rels("itemProps7.xml")),
        (
            "customXml/itemProps7.xml",
            props("6E7F8091-A2B3-44C5-9E6F-7A8B9CADBECF"),
        ),
        (
            "xl/tables/tableSingleCells1.xml",
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<singleXmlCells xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">\
<singleXmlCell id=\"1\" r=\"B3\" connectionId=\"0\"><xmlCellPr id=\"1\" uniqueName=\"amount\"><xmlPr mapId=\"1\" xpath=\"/r/amount\" xmlDataType=\"decimal\"/></xmlCellPr></singleXmlCell>\
<singleXmlCell id=\"2\" r=\"C9\" connectionId=\"0\"><xmlCellPr id=\"2\" uniqueName=\"note\"><xmlPr mapId=\"1\" xpath=\"/r/note\" xmlDataType=\"string\"/></xmlCellPr></singleXmlCell>\
</singleXmlCells>"
                .to_string(),
        ),
    ];
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).unwrap();
        if file.is_dir() {
            continue;
        }
        let name = file.name().unwrap().to_string();
        let mut data = Vec::new();
        file.read_to_end(&mut data).unwrap();
        let text = String::from_utf8(data.clone()).unwrap_or_default();
        let data = match name.as_str() {
            "xl/_rels/workbook.xml.rels" => text
                .replace(
                    "</Relationships>",
                    "<Relationship Id=\"rId91\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXml\" Target=\"../customXml/item1.xml\"/>\
<Relationship Id=\"rId92\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXml\" Target=\"../customXml/item2.xml\"/>\
<Relationship Id=\"rId93\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXml\" Target=\"../customXml/item3.xml\"/>\
<Relationship Id=\"rId94\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXml\" Target=\"../customXml/item4.xml\"/>\
<Relationship Id=\"rId95\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXml\" Target=\"../customXml/item5.xml\"/>\
<Relationship Id=\"rId96\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXml\" Target=\"../customXml/item6.xml\"/>\
<Relationship Id=\"rId97\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXml\" Target=\"../customXml/item7.xml\"/></Relationships>",
                )
                .into_bytes(),
            "xl/worksheets/_rels/sheet1.xml.rels" => text
                .replace(
                    "</Relationships>",
                    "<Relationship Id=\"rId9\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/tableSingleCells\" Target=\"../tables/tableSingleCells1.xml\"/></Relationships>",
                )
                .into_bytes(),
            "[Content_Types].xml" => text
                .replace(
                    "</Types>",
                    "<Override PartName=\"/customXml/itemProps1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.customXmlProperties+xml\"/>\
<Override PartName=\"/customXml/itemProps2.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.customXmlProperties+xml\"/>\
<Override PartName=\"/customXml/itemProps3.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.customXmlProperties+xml\"/>\
<Override PartName=\"/customXml/itemProps4.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.customXmlProperties+xml\"/>\
<Override PartName=\"/customXml/itemProps5.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.customXmlProperties+xml\"/>\
<Override PartName=\"/customXml/itemProps6.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.customXmlProperties+xml\"/>\
<Override PartName=\"/customXml/itemProps7.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.customXmlProperties+xml\"/>\
<Override PartName=\"/xl/tables/tableSingleCells1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.tableSingleCells+xml\"/></Types>",
                )
                .into_bytes(),
            _ => data,
        };
        writer.start_file(name.as_str(), options).unwrap();
        writer.write_all(&data).unwrap();
    }
    for (name, text) in added {
        writer.start_file(name, options).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn custom_items(bytes: &[u8]) -> Vec<String> {
    parts(bytes)
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| name.starts_with("customXml/item") && !name.contains("Props"))
        .collect()
}

#[test]
fn a_custom_xml_binding_moves_with_its_cells_and_other_custom_xml_stays_as_it_was() {
    let source = with_custom_xml(CARRY);
    let mut model = UserModel::from_model(opened(&source));
    let untouched = written(model.get_model());
    let all = [
        "customXml/item1.xml",
        "customXml/item2.xml",
        "customXml/item3.xml",
        "customXml/item4.xml",
        "customXml/item5.xml",
        "customXml/item6.xml",
        "customXml/item7.xml",
    ];
    assert_eq!(custom_items(&untouched), all);
    no_dangling_relationships(&untouched);
    let unbound = [
        "customXml/item2.xml",
        "customXml/item3.xml",
        "customXml/item4.xml",
        "customXml/item6.xml",
    ];
    let memo = "<memo>Kept with the part</memo>";
    let kept_as_read = |download: &[u8], when: &str| {
        for name in unbound {
            assert_eq!(
                part(download, name),
                part(&untouched, name),
                "{when}: {name}"
            );
        }
    };
    let whats = |model: &UserModel| -> Vec<String> {
        model
            .get_model()
            .workbook
            .carried
            .text
            .dropped
            .iter()
            .map(|dropped| dropped.what.clone())
            .collect()
    };

    model.insert_rows(0, 1, 1).unwrap();
    let moved = written(model.get_model());
    assert_eq!(custom_items(&moved), all);
    kept_as_read(&moved, "insert");
    let binding = part(&moved, "customXml/item1.xml").unwrap();
    assert!(binding.contains("ref=\"Sales!$B$3:$B$5\""), "{binding}");
    let beside = part(&moved, "customXml/item7.xml").unwrap();
    assert!(beside.contains("ref=\"Sales!$B$3\""), "{beside}");
    assert!(beside.contains(memo), "{beside}");
    let record = part(&moved, "customXml/item5.xml").unwrap();
    assert!(record.contains("<b:cell>A2</b:cell>"), "{record}");
    assert!(record.contains("<b:sheet>Sales</b:sheet>"), "{record}");
    let cells = part(&moved, "xl/tables/tableSingleCells1.xml").unwrap();
    assert!(cells.contains("r=\"B4\""), "{cells}");
    assert!(cells.contains("r=\"C10\""), "{cells}");
    no_dangling_relationships(&moved);
    assert!(whats(&model).is_empty(), "{:?}", whats(&model));

    model.undo().unwrap();
    let back = written(model.get_model());
    for name in all {
        assert_eq!(part(&back, name), part(&untouched, name), "undo: {name}");
    }

    model.delete_rows(0, 2, 3).unwrap();
    let deleted = written(model.get_model());
    assert_eq!(
        custom_items(&deleted),
        [
            "customXml/item2.xml",
            "customXml/item3.xml",
            "customXml/item4.xml",
            "customXml/item5.xml",
            "customXml/item6.xml",
            "customXml/item7.xml"
        ]
    );
    kept_as_read(&deleted, "delete rows");
    let beside = part(&deleted, "customXml/item7.xml").unwrap();
    assert!(!beside.contains("binding"), "{beside}");
    assert!(beside.contains(memo), "{beside}");
    assert!(part(&deleted, "customXml/itemProps7.xml").is_some());
    assert!(part(&deleted, "customXml/itemProps1.xml").is_none());
    let workbook_rels = part(&deleted, "xl/_rels/workbook.xml.rels").unwrap();
    assert!(!workbook_rels.contains("item1.xml"), "{workbook_rels}");
    let cells = part(&deleted, "xl/tables/tableSingleCells1.xml").unwrap();
    assert!(!cells.contains("id=\"1\""), "{cells}");
    assert!(cells.contains("r=\"C6\""), "{cells}");
    no_dangling_relationships(&deleted);
    let dropped = whats(&model);
    assert!(
        dropped.contains(&"2 custom XML bindings".to_string()),
        "{dropped:?}"
    );
    assert!(
        dropped.contains(&"an XML-mapped cell".to_string()),
        "{dropped:?}"
    );
    model.undo().unwrap();

    model.rename_sheet(0, "Revenue").unwrap();
    let renamed = written(model.get_model());
    assert_eq!(custom_items(&renamed), all);
    kept_as_read(&renamed, "rename");
    let binding = part(&renamed, "customXml/item1.xml").unwrap();
    assert!(binding.contains("ref=\"Revenue!$B$2:$B$4\""), "{binding}");
    let beside = part(&renamed, "customXml/item7.xml").unwrap();
    assert!(beside.contains("ref=\"Revenue!$B$2\""), "{beside}");
    assert!(beside.contains(memo), "{beside}");
    let record = part(&renamed, "customXml/item5.xml").unwrap();
    assert!(record.contains("<b:sheet>Revenue</b:sheet>"), "{record}");
    assert!(record.contains("<b:cell>A1</b:cell>"), "{record}");
    no_dangling_relationships(&renamed);
    model.undo().unwrap();

    model.delete_sheet(0).unwrap();
    let gone = written(model.get_model());
    assert_eq!(
        custom_items(&gone),
        [
            "customXml/item2.xml",
            "customXml/item3.xml",
            "customXml/item4.xml",
            "customXml/item6.xml",
            "customXml/item7.xml"
        ]
    );
    kept_as_read(&gone, "delete sheet");
    let beside = part(&gone, "customXml/item7.xml").unwrap();
    assert!(!beside.contains("binding"), "{beside}");
    assert!(beside.contains(memo), "{beside}");
    no_dangling_relationships(&gone);
    assert!(
        whats(&model).contains(&"3 custom XML bindings".to_string()),
        "{:?}",
        whats(&model)
    );
}

fn with_custom_items(bytes: &[u8], items: &[(&str, &str)]) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    let mut workbook_rels = String::new();
    let mut overrides = String::new();
    let mut added: Vec<(String, String)> = Vec::new();
    for (index, (number, xml)) in items.iter().enumerate() {
        workbook_rels.push_str(&format!(
            "<Relationship Id=\"rId8{index}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXml\" Target=\"../customXml/item{number}.xml\"/>"
        ));
        overrides.push_str(&format!(
            "<Override PartName=\"/customXml/itemProps{number}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.customXmlProperties+xml\"/>"
        ));
        added.push((format!("customXml/item{number}.xml"), xml.to_string()));
        added.push((
            format!("customXml/_rels/item{number}.xml.rels"),
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXmlProps\" Target=\"itemProps{number}.xml\"/>\
</Relationships>"
            ),
        ));
        added.push((
            format!("customXml/itemProps{number}.xml"),
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\"?>\
<ds:datastoreItem ds:itemID=\"{{7A0B1C2D-3E4F-4061-8273-94A5B6C7D8{index:02}}}\" xmlns:ds=\"http://schemas.openxmlformats.org/officeDocument/2006/customXml\"><ds:schemaRefs/></ds:datastoreItem>"
            ),
        ));
    }
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).unwrap();
        if file.is_dir() {
            continue;
        }
        let name = file.name().unwrap().to_string();
        let mut data = Vec::new();
        file.read_to_end(&mut data).unwrap();
        let text = String::from_utf8(data.clone()).unwrap_or_default();
        let data = match name.as_str() {
            "xl/_rels/workbook.xml.rels" => text
                .replace(
                    "</Relationships>",
                    &format!("{workbook_rels}</Relationships>"),
                )
                .into_bytes(),
            "[Content_Types].xml" => text
                .replace("</Types>", &format!("{overrides}</Types>"))
                .into_bytes(),
            _ => data,
        };
        writer.start_file(name.as_str(), options).unwrap();
        writer.write_all(&data).unwrap();
    }
    for (name, text) in added {
        writer.start_file(name, options).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn spaced_item(reference: &str, sheet: &str, cell: &str, binding: bool) -> String {
    let element = if binding {
        format!("<binding  ref = '{reference}'  id=\"7\" />")
    } else {
        String::new()
    };
    format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n<!-- kept as uploaded -->\n<data  xmlns:x = 'urn:example:x' >\n  <memo kind = 'note'>&#65;&amp;B &#x42; &apos;</memo>\n  {element}\n  <?keep this?>\n  <x:binding><x:sheet >{sheet}</x:sheet ><x:cell>{cell}</x:cell></x:binding>\n</data >\n"
    )
}

#[test]
fn an_edited_custom_xml_item_keeps_every_byte_it_does_not_move_or_remove() {
    let spaced = spaced_item("Sales!$B$2", "Sales", "A1", true);
    let source = with_custom_items(
        CARRY,
        &[
            ("8", spaced.as_str()),
            (
                "9",
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?><data><binding ref=\"Sales!$B$2\"/><!-- keep me --></data>",
            ),
            (
                "10",
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?><data><?app keep?><binding ref=\"Sales!$B$2\"/></data>",
            ),
            (
                "11",
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?><data><binding sheet=\"Sales\" ref=\"Sales!$B$2\"/><binding sheet=\"Pivot\" ref=\"Sales!$B$5\"/></data>",
            ),
        ],
    );
    let mut model = UserModel::from_model(opened(&source));
    let untouched = written(model.get_model());
    assert_eq!(
        part(&untouched, "customXml/item8.xml"),
        Some(spaced.clone())
    );

    model.insert_rows(0, 1, 1).unwrap();
    let moved = written(model.get_model());
    assert_eq!(
        part(&moved, "customXml/item8.xml"),
        Some(spaced_item("Sales!$B$3", "Sales", "A2", true))
    );
    assert_eq!(
        part(&moved, "customXml/item11.xml").unwrap(),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><data><binding sheet=\"Sales\" ref=\"Sales!$B$3\"/><binding sheet=\"Pivot\" ref=\"Sales!$B$6\"/></data>"
    );
    model.undo().unwrap();

    model.rename_sheet(0, "Q1's").unwrap();
    let renamed = written(model.get_model());
    assert_eq!(
        part(&renamed, "customXml/item8.xml"),
        Some(spaced_item(
            "&apos;Q1&apos;&apos;s&apos;!$B$2",
            "Q1's",
            "A1",
            true
        ))
    );
    assert_eq!(
        part(&renamed, "customXml/item11.xml").unwrap(),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><data><binding sheet=\"Q1's\" ref=\"'Q1''s'!$B$2\"/><binding sheet=\"Pivot\" ref=\"'Q1''s'!$B$5\"/></data>"
    );
    model.undo().unwrap();

    model.delete_rows(0, 2, 3).unwrap();
    let deleted = written(model.get_model());
    assert_eq!(
        part(&deleted, "customXml/item8.xml"),
        Some(spaced_item("", "Sales", "A1", false))
    );
    assert_eq!(
        part(&deleted, "customXml/item9.xml").unwrap(),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><data><!-- keep me --></data>"
    );
    assert_eq!(
        part(&deleted, "customXml/item10.xml").unwrap(),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><data><?app keep?></data>"
    );
    assert_eq!(
        part(&deleted, "customXml/item11.xml").unwrap(),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><data><binding sheet=\"Pivot\" ref=\"Sales!$B$2\"/></data>"
    );
    for number in ["8", "9", "10", "11"] {
        assert!(
            part(&deleted, &format!("customXml/itemProps{number}.xml")).is_some(),
            "{number}"
        );
        let rels = part(&deleted, "xl/_rels/workbook.xml.rels").unwrap();
        assert!(
            rels.contains(&format!("customXml/item{number}.xml")),
            "{rels}"
        );
    }
    no_dangling_relationships(&deleted);
    model.undo().unwrap();

    model.delete_sheet(1).unwrap();
    let without_pivot = written(model.get_model());
    assert_eq!(
        part(&without_pivot, "customXml/item11.xml").unwrap(),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><data><binding sheet=\"Sales\" ref=\"Sales!$B$2\"/></data>"
    );
    assert_eq!(
        part(&without_pivot, "customXml/item8.xml"),
        Some(spaced.clone())
    );
    model.undo().unwrap();

    model.delete_sheet(0).unwrap();
    let gone = written(model.get_model());
    assert!(part(&gone, "customXml/item11.xml").is_none());
    assert!(part(&gone, "customXml/itemProps11.xml").is_none());
    assert_eq!(
        part(&gone, "customXml/item8.xml"),
        Some(
            "<?xml version='1.0' encoding='UTF-8'?>\n<!-- kept as uploaded -->\n<data  xmlns:x = 'urn:example:x' >\n  <memo kind = 'note'>&#65;&amp;B &#x42; &apos;</memo>\n  \n  <?keep this?>\n  \n</data >\n"
                .to_string()
        )
    );
    assert_eq!(
        part(&gone, "customXml/item9.xml").unwrap(),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><data><!-- keep me --></data>"
    );
    no_dangling_relationships(&gone);
}

fn with_prefixed_custom_properties(bytes: &[u8]) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).unwrap();
        if file.is_dir() {
            continue;
        }
        let name = file.name().unwrap().to_string();
        let mut data = Vec::new();
        file.read_to_end(&mut data).unwrap();
        let text = String::from_utf8(data.clone()).unwrap_or_default();
        let data = match name.as_str() {
            "_rels/.rels" => text
                .replace(
                    "</Relationships>",
                    "<Relationship Id=\"rId9\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom-properties\" Target=\"docProps/custom.xml\"/></Relationships>",
                )
                .into_bytes(),
            "[Content_Types].xml" => text
                .replace(
                    "</Types>",
                    "<Override PartName=\"/docProps/custom.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.custom-properties+xml\"/></Types>",
                )
                .into_bytes(),
            _ => data,
        };
        writer.start_file(name.as_str(), options).unwrap();
        writer.write_all(&data).unwrap();
    }
    writer.start_file("docProps/custom.xml", options).unwrap();
    writer
        .write_all(
            b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:Properties xmlns:p=\"http://schemas.openxmlformats.org/officeDocument/2006/custom-properties\" xmlns:t=\"http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes\"><p:property fmtid=\"{D5CDD505-2E9C-101B-9397-08002B2CF9AE}\" pid=\"2\" name=\"Region\"><t:lpwstr>North</t:lpwstr></p:property></p:Properties>",
        )
        .unwrap();
    writer.finish().unwrap().into_inner()
}

fn report_notes(bytes: &[u8]) -> Vec<String> {
    parts(bytes)
        .into_iter()
        .filter(|(name, _)| name.starts_with("xl/comments"))
        .map(|(_, data)| String::from_utf8(data).unwrap())
        .filter(|text| text.contains("Standard Store left out of this file:"))
        .collect()
}

#[test]
fn a_download_says_what_was_dropped_in_a_property_and_a_note_that_reading_it_again_removes() {
    let mut model = UserModel::from_model(opened(CARRY));
    let untouched = written(model.get_model());
    assert!(report_notes(&untouched).is_empty());
    assert!(part(&untouched, "docProps/custom.xml").is_none());

    model.delete_rows(0, 2, 6).unwrap();
    let download = written(model.get_model());
    no_dangling_relationships(&download);
    let custom = part(&download, "docProps/custom.xml").unwrap();
    assert!(
        custom.contains("name=\"Left out by Standard Store\""),
        "{custom}"
    );
    assert!(
        custom.contains("a chart on Sales: cells it charted were deleted"),
        "{custom}"
    );
    assert!(part(&download, "_rels/.rels")
        .unwrap()
        .contains("docProps/custom.xml"));
    assert!(part(&download, "[Content_Types].xml")
        .unwrap()
        .contains("/docProps/custom.xml"));
    let notes = report_notes(&download);
    assert_eq!(notes.len(), 1);
    assert!(part(&download, "xl/comments1.xml").is_some(), "{notes:?}");
    assert!(
        notes[0].contains("- a chart on Sales: cells it charted were deleted"),
        "{notes:?}"
    );
    assert!(notes[0].contains("Standard Store"), "{notes:?}");

    let again = opened(&download);
    assert!(again
        .workbook
        .worksheets
        .iter()
        .all(|sheet| sheet.comments.is_empty()));
    let second = written(&again);
    assert!(report_notes(&second).is_empty());
    assert!(!part(&second, "docProps/custom.xml")
        .unwrap_or_default()
        .contains("Left out by Standard Store"));
    no_dangling_relationships(&second);

    model.undo().unwrap();
    let undone = written(model.get_model());
    assert!(report_notes(&undone).is_empty());
}

#[test]
fn the_dropped_property_keeps_the_prefixes_and_properties_a_file_already_has() {
    let source = with_prefixed_custom_properties(CARRY);
    let mut model = UserModel::from_model(opened(&source));
    model.delete_rows(0, 2, 6).unwrap();
    let download = written(model.get_model());
    let custom = part(&download, "docProps/custom.xml").unwrap();
    assert!(custom.contains("<p:Properties"), "{custom}");
    assert!(
        custom.contains("name=\"Region\"><t:lpwstr>North</t:lpwstr>"),
        "{custom}"
    );
    assert!(
        custom.contains("<p:property fmtid=\"{D5CDD505-2E9C-101B-9397-08002B2CF9AE}\" pid=\"3\" name=\"Left out by Standard Store\"><t:lpwstr>"),
        "{custom}"
    );
    no_dangling_relationships(&download);
    let again = written(&opened(&download));
    let custom = part(&again, "docProps/custom.xml").unwrap();
    assert!(custom.contains("name=\"Region\""), "{custom}");
    assert!(!custom.contains("Left out by Standard Store"), "{custom}");
}

fn custom_property(custom: &str) -> String {
    let start = custom.find("name=\"Left out by Standard Store\"").unwrap();
    let value = &custom[start..];
    let open = value.find("lpwstr>").unwrap() + "lpwstr>".len();
    let close = value[open..].find("</").unwrap();
    value[open..open + close].to_string()
}

#[test]
fn a_cut_property_says_where_the_note_with_every_drop_is() {
    let mut model = opened(CARRY);
    model.workbook.carried.text.dropped = (1..=12)
        .map(|index| ironcalc_base::carried::Dropped {
            sheet: Some("Sales".to_string()),
            what: format!("data validation rule number {index} on B{index}"),
            why: "the cells it checked were deleted".to_string(),
        })
        .collect();
    let download = written(&model);
    let custom = part(&download, "docProps/custom.xml").unwrap();
    let property = custom_property(&custom);
    assert!(property.chars().count() <= 255, "{property}");
    assert!(
        property.ends_with("… and 10 more: see the note on Sales!A1"),
        "{property}"
    );
    let notes = report_notes(&download);
    assert_eq!(notes.len(), 1);
    for index in 1..=12 {
        assert!(
            notes[0].contains(&format!(
                "- data validation rule number {index} on B{index} on Sales: the cells it checked were deleted"
            )),
            "{index} {notes:?}"
        );
    }
}

const AROUND_BEFORE: &str = "<?xml version=\"1.0\"?>\n<!DOCTYPE data [<!ELEMENT data ANY> <!ATTLIST data note CDATA \"a>b\">]>\n<!-- around -->\n<?app around?>\n";

fn field_item(field: &str, sheet: &str, row: &str) -> String {
    let field = field.replace("{S}", sheet).replace("{R}", row);
    format!(
        "{AROUND_BEFORE}<data>&#160;<?app around?><![CDATA[ around ]]><!-- around -->&#65;&amp;{field}&#x42;<!-- around --></data>\n<!-- after -->\n"
    )
}

#[test]
fn a_moved_field_keeps_every_node_inside_and_around_it() {
    let fields: [(&str, &str, &str); 6] = [
        (
            "comment",
            "<binding><ref><!-- before -->{S}!$B$<!-- inside -->{R}<!-- after --></ref></binding>",
            "'Q1''s'",
        ),
        (
            "processing instruction",
            "<binding><ref><?app before?>{S}!$B$<?app inside?>{R}<?app after?></ref></binding>",
            "'Q1''s'",
        ),
        (
            "CDATA",
            "<binding><ref><![CDATA[{S}!]]>$B$<![CDATA[{R}]]></ref></binding>",
            "'Q1''s'",
        ),
        (
            "character references in text",
            "<binding><ref>&#32;{S}&#33;&#36;B&#x24;{R}&#10;</ref></binding>",
            "'Q1''s'",
        ),
        (
            "character references in an attribute",
            "<binding  ref = '&#32;{S}&#33;&#36;B&#x24;{R}'  id=\"7\" />",
            "&apos;Q1&apos;&apos;s&apos;",
        ),
        (
            "every kind at once",
            "<b:binding xmlns:b=\"urn:example:bind\"><b:sheet><!-- s --><?app s?>{N}<![CDATA[]]></b:sheet><b:cell>&#x20;<!-- c -->B<?app c?>{R}<![CDATA[ ]]></b:cell></b:binding>",
            "'Q1''s'",
        ),
    ];
    let numbers: Vec<String> = (0..fields.len())
        .map(|index| (20 + index).to_string())
        .collect();
    let items: Vec<String> = fields
        .iter()
        .map(|(_, field, _)| field_item(&field.replace("{N}", "Sales"), "Sales", "2"))
        .collect();
    let pairs: Vec<(&str, &str)> = numbers
        .iter()
        .zip(&items)
        .map(|(number, item)| (number.as_str(), item.as_str()))
        .collect();
    let source = with_custom_items(CARRY, &pairs);
    let mut model = UserModel::from_model(opened(&source));
    let untouched = written(model.get_model());
    for ((kind, _, _), (number, item)) in fields.iter().zip(&pairs) {
        assert_eq!(
            part(&untouched, &format!("customXml/item{number}.xml")).as_deref(),
            Some(*item),
            "{kind} as read"
        );
    }

    model.insert_rows(0, 1, 1).unwrap();
    let moved = written(model.get_model());
    for ((kind, field, _), number) in fields.iter().zip(&numbers) {
        assert_eq!(
            part(&moved, &format!("customXml/item{number}.xml")),
            Some(field_item(&field.replace("{N}", "Sales"), "Sales", "3")),
            "{kind} after a row insert"
        );
    }
    model.undo().unwrap();

    model.rename_sheet(0, "Q1's").unwrap();
    let renamed = written(model.get_model());
    for ((kind, field, quoted), number) in fields.iter().zip(&numbers) {
        assert_eq!(
            part(&renamed, &format!("customXml/item{number}.xml")),
            Some(field_item(&field.replace("{N}", "Q1's"), quoted, "2")),
            "{kind} after a rename"
        );
    }
    model.undo().unwrap();

    model.delete_rows(0, 2, 1).unwrap();
    let deleted = written(model.get_model());
    for ((kind, _, _), number) in fields.iter().zip(&numbers) {
        assert_eq!(
            part(&deleted, &format!("customXml/item{number}.xml")),
            Some(format!(
                "{AROUND_BEFORE}<data>&#160;<?app around?><![CDATA[ around ]]><!-- around -->&#65;&amp;&#x42;<!-- around --></data>\n<!-- after -->\n"
            )),
            "{kind} after its row is deleted"
        );
        assert!(part(&deleted, &format!("customXml/itemProps{number}.xml")).is_some());
    }
    no_dangling_relationships(&deleted);
}

#[test]
fn a_removed_binding_leaves_every_node_that_survives_it_in_a_valid_item() {
    let cases: [(&str, &str, Option<&str>); 13] = [
        (
            "comment before a root binding",
            "<?xml version=\"1.0\"?><!-- c --><binding ref=\"Sales!$B$2\"/>",
            Some("<?xml version=\"1.0\"?><!-- c --><binding/>"),
        ),
        (
            "processing instruction after a root binding",
            "<?xml version=\"1.0\"?><binding ref=\"Sales!$B$2\">\n<memo>gone with it</memo></binding><?app keep?>",
            Some("<?xml version=\"1.0\"?><binding/><?app keep?>"),
        ),
        (
            "comment and processing instruction around a prefixed root binding",
            "<?xml version=\"1.0\"?>\n<!-- c -->\n<b:binding xmlns:b=\"urn:example:bind\" id=\"7\" b:ref=\"Sales!$B$2\"/>\n<?app keep?>\n",
            Some("<?xml version=\"1.0\"?>\n<!-- c -->\n<b:binding xmlns:b=\"urn:example:bind\"/>\n<?app keep?>\n"),
        ),
        (
            "DOCTYPE before a root binding",
            "<?xml version=\"1.0\"?><!DOCTYPE binding [<!ELEMENT binding ANY>]><binding ref=\"Sales!$B$2\"/>",
            Some("<?xml version=\"1.0\"?><!DOCTYPE binding [<!ELEMENT binding ANY>]><binding/>"),
        ),
        (
            "tab-separated declaration and a root binding",
            "<?xml\tversion=\"1.0\"\tencoding=\"UTF-8\"?>\r\n<binding ref=\"Sales!$B$2\"/>\r\n",
            None,
        ),
        (
            "non-breaking space reference beside a binding",
            "<?xml version=\"1.0\"?><data>&#160;<binding ref=\"Sales!$B$2\"/></data>",
            Some("<?xml version=\"1.0\"?><data>&#160;</data>"),
        ),
        (
            "space reference beside a binding",
            "<?xml version=\"1.0\"?><data><binding ref=\"Sales!$B$2\"/>&#32;</data>",
            Some("<?xml version=\"1.0\"?><data>&#32;</data>"),
        ),
        (
            "CDATA beside a binding",
            "<?xml version=\"1.0\"?><data><![CDATA[ ]]><binding ref=\"Sales!$B$2\"/></data>",
            Some("<?xml version=\"1.0\"?><data><![CDATA[ ]]></data>"),
        ),
        (
            "DOCTYPE before a root holding a binding",
            "<?xml version=\"1.0\"?>\n<!DOCTYPE data>\n<data><binding ref=\"Sales!$B$2\"/></data>",
            Some("<?xml version=\"1.0\"?>\n<!DOCTYPE data>\n<data></data>"),
        ),
        (
            "comment after a root holding a binding",
            "<?xml version=\"1.0\"?><data> <binding ref=\"Sales!$B$2\"/> </data><!-- after -->",
            Some("<?xml version=\"1.0\"?><data>  </data><!-- after -->"),
        ),
        (
            "tab-separated declaration and XML white space only",
            "<?xml\tversion=\"1.0\"?>\n<data xmlns=\"urn:example:data\">\r\n\t<binding ref=\"Sales!$B$2\"/> </data>\n",
            None,
        ),
        (
            "a stylesheet instruction is not the declaration",
            "<?xml-stylesheet href=\"a.xsl\"?><data><binding ref=\"Sales!$B$2\"/></data>",
            Some("<?xml-stylesheet href=\"a.xsl\"?><data></data>"),
        ),
        (
            "non-breaking space written as itself",
            "<?xml version=\"1.0\"?><data>\u{a0}<binding ref=\"Sales!$B$2\"/></data>",
            Some("<?xml version=\"1.0\"?><data>\u{a0}</data>"),
        ),
    ];
    let numbers: Vec<String> = (0..cases.len())
        .map(|index| (40 + index).to_string())
        .collect();
    let pairs: Vec<(&str, &str)> = numbers
        .iter()
        .zip(&cases)
        .map(|(number, (_, item, _))| (number.as_str(), *item))
        .collect();
    let source = with_custom_items(CARRY, &pairs);
    let mut model = UserModel::from_model(opened(&source));
    model.delete_rows(0, 2, 1).unwrap();
    let deleted = written(model.get_model());
    let workbook_rels = part(&deleted, "xl/_rels/workbook.xml.rels").unwrap();
    for ((kind, _, expected), number) in cases.iter().zip(&numbers) {
        let item = part(&deleted, &format!("customXml/item{number}.xml"));
        assert_eq!(item.as_deref(), *expected, "{kind}");
        let props = part(&deleted, &format!("customXml/itemProps{number}.xml"));
        let linked = workbook_rels.contains(&format!("customXml/item{number}.xml\""));
        assert_eq!(props.is_some(), expected.is_some(), "{kind} properties");
        assert_eq!(linked, expected.is_some(), "{kind} relationship");
        if let Some(item) = item {
            assert!(
                ironcalc_base::carried::xml::parse_document(&item).is_ok(),
                "{kind} is not a document: {item}"
            );
        }
    }
    no_dangling_relationships(&deleted);
    let dropped: Vec<String> = model
        .get_model()
        .workbook
        .carried
        .text
        .dropped
        .iter()
        .map(|dropped| dropped.what.clone())
        .collect();
    assert!(
        dropped.contains(&format!("{} custom XML bindings", cases.len())),
        "{dropped:?}"
    );
    let reopened = written(&opened(&deleted));
    for ((kind, _, expected), number) in cases.iter().zip(&numbers) {
        assert_eq!(
            part(&reopened, &format!("customXml/item{number}.xml")).as_deref(),
            *expected,
            "{kind} after a second round"
        );
    }
}

fn with_macros_in(main_type: &str, bin_default: bool) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, data) in parts(&written(&Model::new_empty("m", "en", "UTC", "en").unwrap())) {
        let data = if name == "[Content_Types].xml" {
            let text = String::from_utf8(data).unwrap().replace(
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
                main_type,
            );
            if bin_default {
                text.replace(
                    "<Default Extension=\"rels\"",
                    "<Default Extension=\"bin\" ContentType=\"application/vnd.ms-office.vbaProject\"/><Default Extension=\"rels\"",
                )
                .into_bytes()
            } else {
                text.into_bytes()
            }
        } else if name == "xl/_rels/workbook.xml.rels" {
            String::from_utf8(data)
                .unwrap()
                .replace("</Relationships>", "<Relationship Id=\"rId99\" Type=\"http://schemas.microsoft.com/office/2006/relationships/vbaProject\" Target=\"vbaProject.bin\"/></Relationships>")
                .into_bytes()
        } else {
            data
        };
        zip.start_file(name, options).unwrap();
        zip.write_all(&data).unwrap();
    }
    zip.start_file("xl/vbaProject.bin", options).unwrap();
    zip.write_all(&[0xd0, 0xcf, 0x11, 0xe0, 4, 5, 6]).unwrap();
    zip.finish().unwrap().into_inner()
}

#[test]
fn a_package_typed_as_a_workbook_without_macros_that_holds_macros_is_written_macro_enabled() {
    let cases = [
        (
            "workbook, macros registered by extension",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
            true,
            "application/vnd.ms-excel.sheet.macroEnabled.main+xml",
        ),
        (
            "workbook, macros found by relationship only",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
            false,
            "application/vnd.ms-excel.sheet.macroEnabled.main+xml",
        ),
        (
            "template",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.template.main+xml",
            true,
            "application/vnd.ms-excel.template.macroEnabled.main+xml",
        ),
        (
            "already macro-enabled",
            "application/vnd.ms-excel.sheet.macroEnabled.main+xml",
            false,
            "application/vnd.ms-excel.sheet.macroEnabled.main+xml",
        ),
    ];
    for (kind, main_type, bin_default, expected) in cases {
        let model = opened(&with_macros_in(main_type, bin_default));
        assert!(model.workbook.carried.has_macros(), "{kind}");
        let download = written(&model);
        let types = part(&download, "[Content_Types].xml").unwrap();
        let declared = ironcalc_base::carried::xml::parse_document(&types).unwrap();
        let type_of = |path: &str, extension: &str| {
            let entries: Vec<_> = declared.root.elements().collect();
            entries
                .iter()
                .find(|entry| entry.local() == "Override" && entry.get("PartName") == Some(path))
                .or_else(|| {
                    entries.iter().find(|entry| {
                        entry.local() == "Default" && entry.get("Extension") == Some(extension)
                    })
                })
                .and_then(|entry| entry.get("ContentType"))
                .map(str::to_string)
        };
        assert_eq!(
            type_of("/xl/workbook.xml", "xml").as_deref(),
            Some(expected),
            "{kind}: {types}"
        );
        assert_eq!(
            type_of("/xl/vbaProject.bin", "bin").as_deref(),
            Some("application/vnd.ms-office.vbaProject"),
            "{kind}: {types}"
        );
        let macros = parts(&download)
            .into_iter()
            .find(|(name, _)| name == "xl/vbaProject.bin")
            .map(|(_, data)| data);
        assert_eq!(
            macros,
            Some(vec![0xd0, 0xcf, 0x11, 0xe0, 4, 5, 6]),
            "{kind}"
        );
        no_dangling_relationships(&download);
    }
}
