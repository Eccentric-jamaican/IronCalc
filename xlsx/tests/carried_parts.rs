#![allow(clippy::unwrap_used)]
#![allow(clippy::panic)]

use std::collections::BTreeSet;
use std::io::{Cursor, Read, Write};

use ironcalc::export::save_xlsx_to_writer;
use ironcalc::import::load_from_xlsx_bytes;
use ironcalc_base::{Model, UserModel};
use quick_xml::events::Event;
use quick_xml::name::ResolveResult;
use quick_xml::reader::NsReader;

fn opened(bytes: &[u8]) -> Model<'static> {
    let workbook = load_from_xlsx_bytes(bytes, "carried", "en", "UTC").unwrap();
    Model::from_workbook(workbook, "en").unwrap()
}

fn written(model: &Model) -> Vec<u8> {
    let bytes = save_xlsx_to_writer(model, Cursor::new(Vec::new()))
        .unwrap()
        .into_inner();
    namespaces_resolve(&bytes);
    bytes
}

fn is_xml_part(name: &str) -> bool {
    [".xml", ".rels", ".vml"]
        .iter()
        .any(|end| name.to_lowercase().ends_with(end))
}

fn namespaces_resolve(bytes: &[u8]) {
    for (name, data) in parts(bytes) {
        if !is_xml_part(&name) {
            continue;
        }
        let text = String::from_utf8(data).unwrap();
        let mut reader = NsReader::from_str(&text);
        loop {
            match reader.read_resolved_event() {
                Ok((_, Event::Eof)) => break,
                Ok((element, Event::Start(start) | Event::Empty(start))) => {
                    let qualified = start.name().as_ref().to_owned();
                    assert!(
                        !matches!(element, ResolveResult::Unknown(_)),
                        "{name}: element {qualified} has an undeclared prefix"
                    );
                    for attribute in start.attributes() {
                        let attribute = attribute.unwrap();
                        let key = attribute.key.as_ref().to_owned();
                        if key.starts_with("xmlns") {
                            continue;
                        }
                        let (found, _) = reader.resolver().resolve_attribute(attribute.key);
                        assert!(
                            !matches!(found, ResolveResult::Unknown(_)),
                            "{name}: attribute {key} of {qualified} has an undeclared prefix"
                        );
                    }
                }
                Ok(_) => {}
                Err(error) => panic!("{name}: {error}"),
            }
        }
    }
}

fn text_in_namespace(xml: &str, namespace: &str, local: &str) -> Option<String> {
    let mut reader = NsReader::from_str(xml);
    let mut inside = 0usize;
    let mut text = String::new();
    loop {
        match reader.read_resolved_event().unwrap() {
            (_, Event::Eof) => return None,
            (found, Event::Empty(start)) if inside == 0 => {
                if found == ResolveResult::Bound(quick_xml::name::Namespace(namespace))
                    && start.local_name().as_ref() == local
                {
                    return Some(String::new());
                }
            }
            (found, Event::Start(start)) => {
                if inside > 0 {
                    inside += 1;
                } else if found == ResolveResult::Bound(quick_xml::name::Namespace(namespace))
                    && start.local_name().as_ref() == local
                {
                    inside = 1;
                }
            }
            (_, Event::Text(value)) if inside > 0 => {
                text.push_str(&value.xml10_content());
            }
            (_, Event::End(_)) if inside > 0 => {
                inside -= 1;
                if inside == 0 {
                    return Some(text);
                }
            }
            _ => {}
        }
    }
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
    let fields: [(&str, &str, &str, &str); 6] = [
        (
            "comment",
            "<binding><ref><!-- before -->{S}!$B$<!-- inside -->{R}<!-- after --></ref></binding>",
            "'Q1''s'",
            "<binding><ref><!-- before --><!-- inside --><!-- after --></ref></binding>",
        ),
        (
            "processing instruction",
            "<binding><ref><?app before?>{S}!$B$<?app inside?>{R}<?app after?></ref></binding>",
            "'Q1''s'",
            "<binding><ref><?app before?><?app inside?><?app after?></ref></binding>",
        ),
        (
            "CDATA",
            "<binding><ref><![CDATA[{S}!]]>$B$<![CDATA[{R}]]></ref></binding>",
            "'Q1''s'",
            "<binding><ref><![CDATA[]]><![CDATA[]]></ref></binding>",
        ),
        (
            "character references in text",
            "<binding><ref>&#32;{S}&#33;&#36;B&#x24;{R}&#10;</ref></binding>",
            "'Q1''s'",
            "<binding><ref>&#32;&#10;</ref></binding>",
        ),
        (
            "character references in an attribute",
            "<binding  ref = '&#32;{S}&#33;&#36;B&#x24;{R}'  id=\"7\" />",
            "&apos;Q1&apos;&apos;s&apos;",
            "<binding  ref = '&#32;'  id=\"7\" />",
        ),
        (
            "every kind at once",
            "<b:binding xmlns:b=\"urn:example:bind\"><b:sheet><!-- s --><?app s?>{N}<![CDATA[]]></b:sheet><b:cell>&#x20;<!-- c -->B<?app c?>{R}<![CDATA[ ]]></b:cell></b:binding>",
            "'Q1''s'",
            "<b:binding xmlns:b=\"urn:example:bind\"><b:sheet><!-- s --><?app s?>Sales<![CDATA[]]></b:sheet><b:cell>&#x20;<!-- c --><?app c?><![CDATA[ ]]></b:cell></b:binding>",
        ),
    ];
    let numbers: Vec<String> = (0..fields.len())
        .map(|index| (20 + index).to_string())
        .collect();
    let items: Vec<String> = fields
        .iter()
        .map(|(_, field, _, _)| field_item(&field.replace("{N}", "Sales"), "Sales", "2"))
        .collect();
    let pairs: Vec<(&str, &str)> = numbers
        .iter()
        .zip(&items)
        .map(|(number, item)| (number.as_str(), item.as_str()))
        .collect();
    let source = with_custom_items(CARRY, &pairs);
    let mut model = UserModel::from_model(opened(&source));
    let untouched = written(model.get_model());
    for ((kind, _, _, _), (number, item)) in fields.iter().zip(&pairs) {
        assert_eq!(
            part(&untouched, &format!("customXml/item{number}.xml")).as_deref(),
            Some(*item),
            "{kind} as read"
        );
    }

    model.insert_rows(0, 1, 1).unwrap();
    let moved = written(model.get_model());
    for ((kind, field, _, _), number) in fields.iter().zip(&numbers) {
        assert_eq!(
            part(&moved, &format!("customXml/item{number}.xml")),
            Some(field_item(&field.replace("{N}", "Sales"), "Sales", "3")),
            "{kind} after a row insert"
        );
    }
    model.undo().unwrap();

    model.rename_sheet(0, "Q1's").unwrap();
    let renamed = written(model.get_model());
    for ((kind, field, quoted, _), number) in fields.iter().zip(&numbers) {
        assert_eq!(
            part(&renamed, &format!("customXml/item{number}.xml")),
            Some(field_item(&field.replace("{N}", "Q1's"), quoted, "2")),
            "{kind} after a rename"
        );
    }
    model.undo().unwrap();

    model.delete_rows(0, 2, 1).unwrap();
    let deleted = written(model.get_model());
    for ((kind, _, _, emptied), number) in fields.iter().zip(&numbers) {
        assert_eq!(
            part(&deleted, &format!("customXml/item{number}.xml")),
            Some(format!(
                "{AROUND_BEFORE}<data>&#160;<?app around?><![CDATA[ around ]]><!-- around -->&#65;&amp;{emptied}&#x42;<!-- around --></data>\n<!-- after -->\n"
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
            Some("<?xml version=\"1.0\"?><!DOCTYPE binding [<!ELEMENT binding ANY>]><binding ref=\"\"/>"),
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
            Some("<?xml version=\"1.0\"?>\n<!DOCTYPE data>\n<data><binding ref=\"\"/></data>"),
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

enum Edit {
    InsertRow(i32),
    DeleteRow(i32),
    DeleteColumn(i32),
    Rename(&'static str),
}

impl Edit {
    fn apply(&self, model: &mut UserModel) {
        match self {
            Edit::InsertRow(row) => model.insert_rows(0, *row, 1).unwrap(),
            Edit::DeleteRow(row) => model.delete_rows(0, *row, 1).unwrap(),
            Edit::DeleteColumn(column) => model.delete_columns(0, *column, 1).unwrap(),
            Edit::Rename(name) => model.rename_sheet(0, name).unwrap(),
        }
    }
}

fn edited(source: &[u8], edit: &Edit) -> Vec<u8> {
    let mut model = UserModel::from_model(opened(source));
    edit.apply(&mut model);
    written(model.get_model())
}

fn items_after(cases: &[(&str, Edit, String, Option<String>)]) -> Vec<(String, Option<String>)> {
    let numbers: Vec<String> = (0..cases.len())
        .map(|index| (60 + index).to_string())
        .collect();
    numbers
        .iter()
        .zip(cases)
        .map(|(number, (_, edit, item, _))| {
            let source = with_custom_items(CARRY, &[(number.as_str(), item.as_str())]);
            let after = edited(&source, edit);
            no_dangling_relationships(&after);
            (
                item.clone(),
                part(&after, &format!("customXml/item{number}.xml")),
            )
        })
        .collect()
}

fn check_items(cases: Vec<(&str, Edit, String, Option<String>)>) {
    for ((kind, _, _, expected), (_, found)) in cases.iter().zip(items_after(&cases)) {
        assert_eq!(found.as_deref(), expected.as_deref(), "{kind}");
    }
}

#[test]
fn a_moved_range_changes_only_the_characters_of_the_endpoints_that_move() {
    let item = |binding: &str| format!("<?xml version=\"1.0\"?>\n<data>{binding}</data>\n");
    let cases: Vec<(&str, Edit, String, Option<String>)> = vec![
        (
            "CDATA between the endpoints",
            Edit::InsertRow(1),
            item("<binding><ref>Sales!A1<![CDATA[:A]]>2</ref></binding>"),
            Some(item(
                "<binding><ref>Sales!A2<![CDATA[:A]]>3</ref></binding>",
            )),
        ),
        (
            "a character reference for the colon",
            Edit::InsertRow(1),
            item("<binding ref='Sales!A1&#58;A2'/>"),
            Some(item("<binding ref='Sales!A2&#58;A3'/>")),
        ),
        (
            "character references for every dollar sign",
            Edit::InsertRow(1),
            item("<binding ref=\"Sales!&#x24;A&#x24;1:&#36;A&#36;2\"/>"),
            Some(item("<binding ref=\"Sales!&#x24;A&#x24;2:&#36;A&#36;3\"/>")),
        ),
        (
            "a comment between the endpoints",
            Edit::InsertRow(1),
            item("<binding><ref>Sales!A1<!-- to -->:A2</ref></binding>"),
            Some(item("<binding><ref>Sales!A2<!-- to -->:A3</ref></binding>")),
        ),
        (
            "a processing instruction inside the second endpoint",
            Edit::InsertRow(1),
            item("<binding><ref>Sales!A1:<?app p?>A2</ref></binding>"),
            Some(item("<binding><ref>Sales!A2:<?app p?>A3</ref></binding>")),
        ),
        (
            "rows that gain a digit",
            Edit::InsertRow(1),
            item("<binding ref=\"Sales!B9&#58;B99\"/>"),
            Some(item("<binding ref=\"Sales!B10&#58;B100\"/>")),
        ),
        (
            "only the second endpoint moves",
            Edit::InsertRow(2),
            item("<binding ref='Sales!A1&#58;A2'/>"),
            Some(item("<binding ref='Sales!A1&#58;A3'/>")),
        ),
        (
            "a character reference inside an endpoint's row",
            Edit::InsertRow(1),
            item("<binding ref='Sales!A&#49;5:A&#50;0'/>"),
            Some(item("<binding ref='Sales!A&#49;6:A&#50;1'/>")),
        ),
        (
            "a renamed sheet in front of a range",
            Edit::Rename("Q1's"),
            item("<binding ref='Sales!A1&#58;A2'/>"),
            Some(item(
                "<binding ref='&apos;Q1&apos;&apos;s&apos;!A1&#58;A2'/>",
            )),
        ),
        (
            "a renamed sheet with CDATA after it",
            Edit::Rename("Plan"),
            item("<binding><ref>Sales<![CDATA[!A1]]>:A2</ref></binding>"),
            Some(item("<binding><ref>Plan<![CDATA[!A1]]>:A2</ref></binding>")),
        ),
        (
            "a sheet renamed to a name that reads as a cell, with CDATA after it",
            Edit::Rename("Q1"),
            item("<binding><ref>Sales<![CDATA[!A1]]>:A2</ref></binding>"),
            Some(item("<binding><ref>'Q1'<![CDATA[!A1]]>:A2</ref></binding>")),
        ),
    ];
    check_items(cases);
}

struct Encoded {
    raw: String,
    text: String,
}

fn encoded_reference(rng: &mut u64, text: &str, attribute: bool) -> Encoded {
    let mut next = || {
        *rng ^= *rng << 13;
        *rng ^= *rng >> 7;
        *rng ^= *rng << 17;
        *rng
    };
    let mut raw = String::new();
    let mut in_cdata = false;
    for c in text.chars() {
        if !attribute && !in_cdata {
            match next() % 9 {
                0 => raw.push_str("<!-- n -->"),
                1 => raw.push_str("<?app n?>"),
                _ => {}
            }
        }
        if !attribute && next() % 6 == 0 {
            raw.push_str(if in_cdata { "]]>" } else { "<![CDATA[" });
            in_cdata = !in_cdata;
        }
        if in_cdata {
            raw.push(c);
            continue;
        }
        match next() % 4 {
            0 => raw.push_str(&format!("&#{};", u32::from(c))),
            1 => raw.push_str(&format!("&#x{:X};", u32::from(c))),
            _ => raw.push(c),
        }
    }
    if in_cdata {
        raw.push_str("]]>");
    }
    Encoded {
        raw,
        text: text.to_string(),
    }
}

fn decoded_without_rows(raw: &str) -> (String, String) {
    let mut text = String::new();
    let mut kept = String::new();
    let mut rest = raw;
    let mut in_cdata = false;
    while let Some(c) = rest.chars().next() {
        if !in_cdata {
            if let Some(after) = rest.strip_prefix("<![CDATA[") {
                kept.push_str("<![CDATA[");
                in_cdata = true;
                rest = after;
                continue;
            }
            if let Some(close) = [("<!--", "-->"), ("<?", "?>")]
                .into_iter()
                .find(|(open, _)| rest.starts_with(open))
                .map(|(_, close)| close)
            {
                let end = rest.find(close).unwrap() + close.len();
                kept.push_str(&rest[..end]);
                rest = &rest[end..];
                continue;
            }
            if let Some(after) = rest.strip_prefix("&#") {
                let end = after.find(';').unwrap();
                let number = &after[..end];
                let value = match number.strip_prefix('x') {
                    Some(hex) => u32::from_str_radix(hex, 16).unwrap(),
                    None => number.parse().unwrap(),
                };
                let decoded = char::from_u32(value).unwrap();
                text.push(decoded);
                if !decoded.is_ascii_digit() {
                    kept.push_str(&rest[..end + 3]);
                }
                rest = &after[end + 1..];
                continue;
            }
        } else if let Some(after) = rest.strip_prefix("]]>") {
            kept.push_str("]]>");
            in_cdata = false;
            rest = after;
            continue;
        }
        text.push(c);
        if !c.is_ascii_digit() {
            kept.push(c);
        }
        rest = &rest[c.len_utf8()..];
    }
    (text, kept)
}

#[test]
fn generated_range_encodings_keep_every_byte_but_the_row_numbers_that_move() {
    let mut rng: u64 = 0x5EED_7A01;
    let mut cases = Vec::new();
    let mut wanted = Vec::new();
    for index in 0..120u32 {
        let first = 1 + index % 37;
        let last = first + index % 11;
        let dollar = |on: bool| if on { "$" } else { "" };
        let column = if index % 2 == 0 { "A" } else { "B" };
        let reference = |shift: u32| {
            format!(
                "Sales!{}{column}{}{}:{}{column}{}{}",
                dollar(index % 3 == 0),
                dollar(index % 5 == 0),
                first + shift,
                dollar(index % 7 == 0),
                dollar(index % 4 == 0),
                last + shift
            )
        };
        let attribute = index % 3 == 1;
        let encoded = encoded_reference(&mut rng, &reference(0), attribute);
        let quote = if index % 2 == 0 { '"' } else { '\'' };
        let (open, close) = if attribute {
            (format!("<binding ref={quote}"), format!("{quote}/>"))
        } else {
            ("<binding><ref>".to_string(), "</ref></binding>".to_string())
        };
        let item = format!("<data>{open}{}{close}</data>", encoded.raw);
        assert_eq!(decoded_without_rows(&encoded.raw).0, encoded.text);
        cases.push(("generated", Edit::InsertRow(1), item, None::<String>));
        wanted.push((open, close, encoded.raw, reference(1)));
    }
    for ((open, close, raw, moved), (item, found)) in wanted.iter().zip(items_after(&cases)) {
        let found = found.unwrap_or_else(|| panic!("{item} went"));
        let inside = found
            .strip_prefix(&format!("<data>{open}"))
            .and_then(|rest| rest.strip_suffix(&format!("{close}</data>")))
            .unwrap_or_else(|| panic!("{item} became {found}"));
        let (text, kept) = decoded_without_rows(inside);
        assert_eq!(&text, moved, "{item} became {found}");
        assert_eq!(kept, decoded_without_rows(raw).1, "{item} became {found}");
    }
}

#[test]
fn an_entity_reference_outside_a_binding_leaves_it_free_to_move() {
    let doctype = "<?xml version=\"1.0\"?>\n<!DOCTYPE data [<!ENTITY company 'Example'><!ENTITY logo SYSTEM \"logo.txt\"><!ENTITY where 'Sales!B2'>]>\n";
    let item = |body: &str| format!("{doctype}<data{body}</data>\n");
    let cases: Vec<(&str, Edit, String, Option<String>)> = vec![
        (
            "an internal entity in another attribute",
            Edit::InsertRow(1),
            item(" value='&company;'><binding ref='Sales!B2'/>"),
            Some(item(" value='&company;'><binding ref='Sales!B3'/>")),
        ),
        (
            "an internal entity in text beside the binding",
            Edit::InsertRow(1),
            item(">&company; Ltd<binding ref=\"Sales!B2\"/>"),
            Some(item(">&company; Ltd<binding ref=\"Sales!B3\"/>")),
        ),
        (
            "an external entity in a sibling element",
            Edit::InsertRow(1),
            item("><logo>&logo;</logo><binding><ref>Sales!B2</ref></binding>"),
            Some(item(
                "><logo>&logo;</logo><binding><ref>Sales!B3</ref></binding>",
            )),
        ),
        (
            "an entity in the binding's other attribute",
            Edit::InsertRow(1),
            item("><binding note='&company;' ref='Sales!B2'/>"),
            Some(item("><binding note='&company;' ref='Sales!B3'/>")),
        ),
        (
            "an entity that writes the binding's own reference stays as read",
            Edit::InsertRow(1),
            item("><binding ref='&where;'/>"),
            Some(item("><binding ref='&where;'/>")),
        ),
        (
            "an entity beside a binding whose row is deleted",
            Edit::DeleteRow(2),
            item(" value='&company;'><binding ref='Sales!B2'/>"),
            Some(item(" value='&company;'><binding ref=''/>")),
        ),
    ];
    check_items(cases);
}

#[test]
fn a_binding_an_entity_writes_is_listed_as_possibly_stale_after_an_edit() {
    let doctype = "<?xml version=\"1.0\"?>\n<!DOCTYPE data [<!ENTITY company 'Example'><!ENTITY where 'Sales!B2'><!ENTITY tab 'Sales'>]>\n";
    let item = |body: &str| format!("{doctype}<data{body}</data>\n");
    let cases: Vec<(&str, Edit, String, bool)> = vec![
        (
            "an entity writes the reference attribute",
            Edit::InsertRow(1),
            item("><binding ref='&where;'/>"),
            true,
        ),
        (
            "an entity writes the reference element",
            Edit::DeleteRow(2),
            item("><binding><ref>&where;</ref></binding>"),
            true,
        ),
        (
            "an entity writes the sheet",
            Edit::Rename("Revenue"),
            item("><binding sheet='&tab;' ref='B2'/>"),
            true,
        ),
        (
            "two bindings an entity writes",
            Edit::InsertRow(1),
            item("><binding ref='&where;'/><binding><range>&where;</range></binding>"),
            true,
        ),
        (
            "an entity outside every binding",
            Edit::InsertRow(1),
            item(" value='&company;'><binding note='&company;' ref='Sales!B2'/>"),
            false,
        ),
    ];
    let listed_after = |source: &[u8], edit: &Edit| {
        let mut model = UserModel::from_model(opened(source));
        edit.apply(&mut model);
        let written = written(model.get_model());
        (
            model.get_model().workbook.carried.text.dropped.clone(),
            written,
        )
    };
    for (index, (kind, edit, body, listed)) in cases.iter().enumerate() {
        let number = (80 + index).to_string();
        let source = with_custom_items(CARRY, &[(number.as_str(), body.as_str())]);
        let (without, _) = listed_after(CARRY, edit);
        let (with, after) = listed_after(&source, edit);
        assert_eq!(with != without, *listed, "{kind}: {with:?}");
        assert!(
            with.iter()
                .all(|entry| without.contains(entry) || entry.sheet.is_none()),
            "{kind}: {with:?}"
        );
        assert!(
            part(&after, &format!("customXml/item{number}.xml")).is_some(),
            "{kind}: the item stays"
        );
    }
}

fn dtd_cases() -> Vec<(&'static str, Edit, String, Option<String>)> {
    let item = |doctype: &str, body: &str| {
        format!("<?xml version=\"1.0\"?>\n<!DOCTYPE {doctype}]>\n{body}\n")
    };
    vec![
        (
            "a root binding whose reference the DTD requires",
            Edit::DeleteRow(2),
            item(
                "binding [<!ELEMENT binding EMPTY><!ATTLIST binding id CDATA #IMPLIED ref CDATA #REQUIRED>",
                "<binding id=\"7\" ref=\"Sales!$B$2\"/>",
            ),
            Some(item(
                "binding [<!ELEMENT binding EMPTY><!ATTLIST binding id CDATA #IMPLIED ref CDATA #REQUIRED>",
                "<binding id=\"7\" ref=\"\"/>",
            )),
        ),
        (
            "a root binding whose reference element the DTD requires",
            Edit::DeleteRow(2),
            item(
                "binding [<!ELEMENT binding (ref)><!ELEMENT ref (#PCDATA)>",
                "<binding><ref> Sales!$B$2 </ref></binding>",
            ),
            Some(item(
                "binding [<!ELEMENT binding (ref)><!ELEMENT ref (#PCDATA)>",
                "<binding><ref>  </ref></binding>",
            )),
        ),
        (
            "a binding the DTD requires inside the root",
            Edit::DeleteRow(2),
            item(
                "data [<!ELEMENT data (binding)><!ELEMENT binding EMPTY><!ATTLIST binding ref CDATA #REQUIRED>",
                "<data><binding ref='Sales!B2'/></data>",
            ),
            Some(item(
                "data [<!ELEMENT data (binding)><!ELEMENT binding EMPTY><!ATTLIST binding ref CDATA #REQUIRED>",
                "<data><binding ref=''/></data>",
            )),
        ),
        (
            "a binding whose sheet and cell the DTD requires",
            Edit::DeleteRow(2),
            item(
                "binding [<!ELEMENT binding EMPTY><!ATTLIST binding sheet CDATA #REQUIRED cell CDATA #REQUIRED>",
                "<binding sheet=\"Sales\" cell=\"B2\"/>",
            ),
            Some(item(
                "binding [<!ELEMENT binding EMPTY><!ATTLIST binding sheet CDATA #REQUIRED cell CDATA #REQUIRED>",
                "<binding sheet=\"Sales\" cell=\"\"/>",
            )),
        ),
        (
            "a moved binding under a DTD",
            Edit::InsertRow(1),
            item(
                "data [<!ELEMENT data (binding)><!ELEMENT binding EMPTY><!ATTLIST binding ref CDATA #REQUIRED>",
                "<data><binding ref='Sales!B2'/></data>",
            ),
            Some(item(
                "data [<!ELEMENT data (binding)><!ELEMENT binding EMPTY><!ATTLIST binding ref CDATA #REQUIRED>",
                "<data><binding ref='Sales!B3'/></data>",
            )),
        ),
    ]
}

#[test]
fn a_removed_binding_under_a_dtd_keeps_its_element_and_empties_its_reference() {
    check_items(dtd_cases());
}

#[test]
#[ignore = "needs xmllint"]
fn an_item_with_a_dtd_stays_valid_after_its_binding_is_removed() {
    let folder = std::env::temp_dir().join(format!("carried-dtd-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let valid = |name: &str, text: &str| {
        let path = folder.join(name);
        std::fs::write(&path, text).unwrap();
        let run = std::process::Command::new("xmllint")
            .args(["--valid", "--noout"])
            .arg(&path)
            .output()
            .unwrap();
        (
            run.status.success(),
            String::from_utf8_lossy(&run.stderr).to_string(),
        )
    };
    let cases = dtd_cases();
    for (index, ((kind, _, _, _), (source, found))) in
        cases.iter().zip(items_after(&cases)).enumerate()
    {
        let (ok, why) = valid(&format!("before{index}.xml"), &source);
        assert!(ok, "{kind} before: {why}");
        let found = found.unwrap_or_else(|| panic!("{kind} went"));
        let (ok, why) = valid(&format!("after{index}.xml"), &found);
        assert!(ok, "{kind} after: {why}\n{found}");
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

fn with_parts_replaced(bytes: &[u8], replaced: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, data) in parts(bytes) {
        let data = replaced
            .iter()
            .find(|(path, _)| *path == name)
            .map_or(data, |(_, text)| text.as_bytes().to_vec());
        writer.start_file(name.as_str(), options).unwrap();
        writer.write_all(&data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

type PersonSetField = (String, Vec<(String, String)>, String);

fn person_set_fields(xml: &str) -> Vec<PersonSetField> {
    ironcalc_base::carried::xml::parse_document(xml)
        .unwrap()
        .root
        .elements()
        .filter(|element| {
            !matches!(
                element.local(),
                "lastModifiedBy" | "modified" | "Application" | "AppVersion"
            )
        })
        .map(|element| {
            (
                element.name.clone(),
                element.attributes.clone(),
                element.text(),
            )
        })
        .collect()
}

#[test]
fn document_properties_come_back_as_the_source_wrote_them_empty_fields_included() {
    let core = |fields: &str| {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">{fields}</cp:coreProperties>"
        )
    };
    let app = |fields: &str| {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\"><Application>Microsoft Excel</Application>{fields}</Properties>"
        )
    };
    let cases: [(&str, String, String); 6] = [
        (
            "an empty author",
            core("<dc:creator></dc:creator><dcterms:created xsi:type=\"dcterms:W3CDTF\">2026-01-01T00:00:00Z</dcterms:created>"),
            app(""),
        ),
        (
            "an empty author written as one tag",
            core("<dc:creator/><cp:lastModifiedBy></cp:lastModifiedBy>"),
            app(""),
        ),
        (
            "no author and no dates",
            core("<dc:title>Loans</dc:title>"),
            app(""),
        ),
        (
            "empty title, keywords and description around an author",
            core("<dc:title></dc:title><dc:creator>Sample Author</dc:creator><cp:keywords/><dc:description></dc:description><dcterms:modified xsi:type=\"dcterms:W3CDTF\">2026-02-01T00:00:00Z</dcterms:modified>"),
            app("<Company></Company><Manager/>"),
        ),
        (
            "an empty creation date",
            core("<dc:creator>Sample Author</dc:creator><dcterms:created xsi:type=\"dcterms:W3CDTF\"></dcterms:created>"),
            app("<Company>Sample Lending Co</Company>"),
        ),
        (
            "an author made of white space",
            core("<dc:creator> </dc:creator><cp:category>  </cp:category>"),
            app("<HyperlinkBase></HyperlinkBase>"),
        ),
    ];
    for (kind, core_xml, app_xml) in cases {
        let source = with_parts_replaced(
            CARRY,
            &[
                ("docProps/core.xml", &core_xml),
                ("docProps/app.xml", &app_xml),
            ],
        );
        let once = written(&opened(&source));
        let twice = written(&opened(&once));
        for (round, bytes) in [("download", &once), ("second download", &twice)] {
            assert_eq!(
                person_set_fields(&part(bytes, "docProps/core.xml").unwrap()),
                person_set_fields(&core_xml),
                "{kind}: core properties after a {round}"
            );
            assert_eq!(
                person_set_fields(&part(bytes, "docProps/app.xml").unwrap()),
                person_set_fields(&app_xml),
                "{kind}: app properties after a {round}"
            );
        }
    }
}

const DUBLIN_CORE: &str = "http://purl.org/dc/elements/1.1/";
const DUBLIN_CORE_TERMS: &str = "http://purl.org/dc/terms/";
const CORE: &str = "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";
const EXTENDED: &str = "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties";
const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

type NamespaceCase<'a> = (
    &'a str,
    &'a str,
    String,
    &'a str,
    &'a str,
    &'a str,
    Vec<&'a str>,
);

#[test]
fn carried_pieces_keep_the_namespaces_they_were_read_in() {
    let core = |root: &str, fields: &str| {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<{root}>{fields}</{}>",
            root.split(' ').next().unwrap()
        )
    };
    let sheet = String::from_utf8(
        parts(CARRY)
            .into_iter()
            .find(|(name, _)| name == "xl/worksheets/sheet1.xml")
            .unwrap()
            .1,
    )
    .unwrap();
    let styles = String::from_utf8(
        parts(CARRY)
            .into_iter()
            .find(|(name, _)| name == "xl/styles.xml")
            .unwrap()
            .1,
    )
    .unwrap();
    let views = "<sheetViews><sheetView tabSelected=\"1\" zoomScale=\"120\" workbookViewId=\"0\"/></sheetViews>";
    assert!(sheet.contains(views));
    let terms = format!("xmlns:t=\"{DUBLIN_CORE_TERMS}\"");
    let cases: Vec<NamespaceCase> = vec![
        (
            "an author under another prefix",
            "docProps/core.xml",
            core(
                &format!("cp:coreProperties xmlns:cp=\"{CORE}\" xmlns:author=\"{DUBLIN_CORE}\""),
                "<author:creator>Sample Author</author:creator>",
            ),
            DUBLIN_CORE,
            "creator",
            "Sample Author",
            vec![],
        ),
        (
            "a date whose type names another prefix",
            "docProps/core.xml",
            core(
                &format!("cp:coreProperties xmlns:cp=\"{CORE}\" xmlns:t=\"{DUBLIN_CORE_TERMS}\" xmlns:i=\"http://www.w3.org/2001/XMLSchema-instance\""),
                "<t:created i:type=\"t:W3CDTF\">2026-01-02T03:04:05Z</t:created>",
            ),
            DUBLIN_CORE_TERMS,
            "created",
            "2026-01-02T03:04:05Z",
            vec![terms.as_str()],
        ),
        (
            "core properties in the default namespace",
            "docProps/core.xml",
            core(
                &format!("coreProperties xmlns=\"{CORE}\" xmlns:dc=\"{DUBLIN_CORE}\""),
                "<dc:title>Loans</dc:title><category>Ledger</category>",
            ),
            CORE,
            "category",
            "Ledger",
            vec![],
        ),
        (
            "app properties under a prefixed root",
            "docProps/app.xml",
            core(
                &format!("ep:Properties xmlns:ep=\"{EXTENDED}\""),
                "<ep:Application>Microsoft Excel</ep:Application><ep:Company>Sample Lending Co</ep:Company>",
            ),
            EXTENDED,
            "Company",
            "Sample Lending Co",
            vec![],
        ),
        (
            "a declaration on the sheet views",
            "xl/worksheets/sheet1.xml",
            sheet.replace(
                views,
                "<sheetViews xmlns:q=\"urn:example:views\"><sheetView tabSelected=\"1\" zoomScale=\"120\" workbookViewId=\"0\"><extLst><ext uri=\"{00000000-0000-0000-0000-000000000001}\"><q:zoom q:level=\"2\">near</q:zoom></ext></extLst></sheetView></sheetViews>",
            ),
            "urn:example:views",
            "zoom",
            "near",
            vec![],
        ),
        (
            "a relationship prefix the style sheet root declares",
            "xl/styles.xml",
            styles
                .replacen(
                    "<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"",
                    &format!("<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"{RELATIONSHIPS}\""),
                    1,
                )
                .replace(
                    "</styleSheet>",
                    "<extLst><ext uri=\"{00000000-0000-0000-0000-000000000002}\"><r:kept>styles</r:kept></ext></extLst></styleSheet>",
                ),
            RELATIONSHIPS,
            "kept",
            "styles",
            vec![],
        ),
    ];
    for (kind, path, xml, namespace, local, text, declared) in cases {
        let source = with_parts_replaced(CARRY, &[(path, &xml)]);
        assert_eq!(
            text_in_namespace(&xml, namespace, local).as_deref(),
            Some(text),
            "{kind}: source"
        );
        let once = written(&opened(&source));
        let twice = written(&opened(&once));
        for (round, bytes) in [("download", &once), ("second download", &twice)] {
            let found = part(bytes, path).unwrap();
            assert_eq!(
                text_in_namespace(&found, namespace, local).as_deref(),
                Some(text),
                "{kind} after a {round}:\n{found}"
            );
            for declaration in &declared {
                assert!(
                    found.contains(declaration),
                    "{kind} after a {round}:\n{found}"
                );
            }
        }
    }
}

const SCHEMA_INSTANCE: &str = "http://www.w3.org/2001/XMLSchema-instance";

fn type_namespace(xml: &str, local: &str) -> Option<String> {
    let mut reader = NsReader::from_str(xml);
    loop {
        match reader.read_resolved_event().unwrap() {
            (_, Event::Eof) => panic!("no {local} element:\n{xml}"),
            (_, Event::Start(start) | Event::Empty(start))
                if start.local_name().as_ref() == local =>
            {
                for attribute in start.attributes() {
                    let attribute = attribute.unwrap();
                    let (namespace, name) = reader.resolver().resolve_attribute(attribute.key);
                    let schema_type = namespace
                        == ResolveResult::Bound(quick_xml::name::Namespace(SCHEMA_INSTANCE))
                        && name.as_ref() == "type";
                    if !schema_type {
                        continue;
                    }
                    let value = attribute.value.to_string();
                    let (found, _) = reader
                        .resolver()
                        .resolve_element(quick_xml::name::QName(&value));
                    return match found {
                        ResolveResult::Bound(namespace) => Some(namespace.as_ref().to_string()),
                        ResolveResult::Unbound => None,
                        ResolveResult::Unknown(prefix) => {
                            panic!("undeclared prefix {prefix:?} in the type of {local}:\n{xml}")
                        }
                    };
                }
                panic!("{local} has no schema type:\n{xml}");
            }
            _ => {}
        }
    }
}

#[test]
fn a_type_named_in_a_value_resolves_to_the_namespace_it_was_read_in() {
    let roots = [
        format!("cp:coreProperties xmlns:cp=\"{CORE}\" xmlns=\"{DUBLIN_CORE_TERMS}\" xmlns:dcterms=\"{DUBLIN_CORE_TERMS}\" xmlns:dc=\"{DUBLIN_CORE}\" xmlns:xsi=\"{SCHEMA_INSTANCE}\""),
        format!("cp:coreProperties xmlns:cp=\"{CORE}\" xmlns=\"{DUBLIN_CORE_TERMS}\" xmlns:t=\"{DUBLIN_CORE_TERMS}\" xmlns:dc=\"{DUBLIN_CORE}\" xmlns:i=\"{SCHEMA_INSTANCE}\""),
    ];
    let fields = [
        "<dc:creator>Sample Author</dc:creator><dcterms:created xsi:type=\"W3CDTF\">2026-01-02T03:04:05Z</dcterms:created><dcterms:modified xsi:type=\"dcterms:W3CDTF\">2026-01-03T03:04:05Z</dcterms:modified>",
        "<dc:creator>Sample Author</dc:creator><t:created i:type=\"W3CDTF\">2026-01-02T03:04:05Z</t:created><t:modified i:type=\"W3CDTF\">2026-01-03T03:04:05Z</t:modified>",
    ];
    for (root, fields) in roots.iter().zip(fields) {
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<{root}>{fields}</cp:coreProperties>"
        );
        for local in ["created", "modified"] {
            assert_eq!(
                type_namespace(&xml, local).as_deref(),
                Some(DUBLIN_CORE_TERMS),
                "source {local}"
            );
        }
        let source = with_parts_replaced(CARRY, &[("docProps/core.xml", &xml)]);
        for edit in [
            Edit::DeleteRow(2),
            Edit::DeleteColumn(2),
            Edit::InsertRow(1),
        ] {
            let once = edited(&source, &edit);
            let twice = written(&opened(&once));
            for bytes in [&once, &twice] {
                let found = part(bytes, "docProps/core.xml").unwrap();
                for local in ["created", "modified"] {
                    assert_eq!(
                        type_namespace(&found, local).as_deref(),
                        Some(DUBLIN_CORE_TERMS),
                        "{local} after the edit:\n{found}"
                    );
                }
            }
        }
    }
}

fn typed_dtd_cases() -> Vec<(&'static str, Edit, String, Option<String>)> {
    let item = |doctype: &str, body: &str| {
        format!("<?xml version=\"1.0\"?>\n<!DOCTYPE {doctype}]>\n{body}\n")
    };
    let pair = |kind: &'static str, edit: Edit, doctype: &str, body: &str, after: Option<&str>| {
        (
            kind,
            edit,
            item(doctype, body),
            after.map(|after| item(doctype, after)),
        )
    };
    vec![
        pair(
            "a required NMTOKEN cell on a root binding",
            Edit::DeleteRow(2),
            "binding [<!ELEMENT binding EMPTY><!ATTLIST binding sheet CDATA #REQUIRED cell NMTOKEN #REQUIRED>",
            "<binding sheet=\"Sales\" cell=\"B2\"/>",
            None,
        ),
        pair(
            "an optional NMTOKEN cell",
            Edit::DeleteRow(2),
            "data [<!ELEMENT data (binding*)><!ELEMENT binding EMPTY><!ATTLIST binding sheet CDATA #REQUIRED cell NMTOKEN #IMPLIED>",
            "<data><binding sheet=\"Sales\" cell=\"B2\"/></data>",
            Some("<data><binding sheet=\"Sales\"/></data>"),
        ),
        pair(
            "a required ID cell among other bindings",
            Edit::DeleteRow(2),
            "data [<!ELEMENT data (binding*)><!ELEMENT binding EMPTY><!ATTLIST binding sheet CDATA #REQUIRED cell ID #REQUIRED>",
            "<data><binding sheet=\"Sales\" cell=\"B2\"/><binding sheet=\"Sales\" cell=\"B5\"/></data>",
            Some("<data><binding sheet=\"Sales\" cell=\"B4\"/></data>"),
        ),
        pair(
            "an optional IDREF cell whose cells are deleted",
            Edit::DeleteRow(2),
            "data [<!ELEMENT data (anchor, binding)><!ELEMENT anchor EMPTY><!ATTLIST anchor key ID #REQUIRED><!ELEMENT binding EMPTY><!ATTLIST binding sheet CDATA #REQUIRED cell IDREF #IMPLIED>",
            "<data><anchor key=\"B2\"/><binding sheet=\"Sales\" cell=\"B2\"/></data>",
            Some("<data><anchor key=\"B2\"/><binding sheet=\"Sales\"/></data>"),
        ),
        pair(
            "an IDREF cell that moves away from its ID",
            Edit::InsertRow(1),
            "data [<!ELEMENT data (anchor, binding)><!ELEMENT anchor EMPTY><!ATTLIST anchor key ID #REQUIRED><!ELEMENT binding EMPTY><!ATTLIST binding sheet CDATA #REQUIRED cell IDREF #IMPLIED>",
            "<data><anchor key=\"B2\"/><binding sheet=\"Sales\" cell=\"B2\"/></data>",
            Some("<data><anchor key=\"B2\"/><binding sheet=\"Sales\"/></data>"),
        ),
        pair(
            "a required cell child on one binding and an optional NMTOKEN cell on another, beside a memo",
            Edit::DeleteRow(2),
            "data [<!ELEMENT data (binding, b:binding, memo)><!ATTLIST data xmlns:b CDATA #REQUIRED><!ELEMENT binding (sheet, cell)><!ELEMENT sheet (#PCDATA)><!ELEMENT cell (#PCDATA)><!ELEMENT b:binding EMPTY><!ATTLIST b:binding sheet CDATA #REQUIRED cell NMTOKEN #IMPLIED><!ELEMENT memo (#PCDATA)>",
            "<data xmlns:b=\"urn:example:b\"><binding><sheet>Sales</sheet><cell>B2</cell></binding><b:binding sheet=\"Sales\" cell=\"B2\"/><memo>Sample memo</memo></data>",
            Some("<data xmlns:b=\"urn:example:b\"><binding><sheet>Sales</sheet><cell></cell></binding><b:binding sheet=\"Sales\"/><memo>Sample memo</memo></data>"),
        ),
        pair(
            "one binding keeps its required cell child empty and loses its optional NMTOKEN ref",
            Edit::DeleteRow(2),
            "data [<!ELEMENT data (binding, memo)><!ELEMENT binding (sheet, cell)><!ATTLIST binding ref NMTOKEN #IMPLIED><!ELEMENT sheet (#PCDATA)><!ELEMENT cell (#PCDATA)><!ELEMENT memo (#PCDATA)>",
            "<data><binding ref=\"B2\"><sheet>Sales</sheet><cell>B2</cell></binding><memo>Sample memo</memo></data>",
            Some("<data><binding><sheet>Sales</sheet><cell></cell></binding><memo>Sample memo</memo></data>"),
        ),
        pair(
            "a binding whose required cell child is emptied beside one whose required NMTOKEN cell takes it out",
            Edit::DeleteRow(2),
            "data [<!ELEMENT data (binding, b:binding?, memo)><!ATTLIST data xmlns:b CDATA #REQUIRED><!ELEMENT binding (sheet, cell)><!ELEMENT sheet (#PCDATA)><!ELEMENT cell (#PCDATA)><!ELEMENT b:binding EMPTY><!ATTLIST b:binding sheet CDATA #REQUIRED cell NMTOKEN #REQUIRED><!ELEMENT memo (#PCDATA)>",
            "<data xmlns:b=\"urn:example:b\"><binding><sheet>Sales</sheet><cell>B2</cell></binding><b:binding sheet=\"Sales\" cell=\"B2\"/><memo>Sample memo</memo></data>",
            Some("<data xmlns:b=\"urn:example:b\"><binding><sheet>Sales</sheet><cell></cell></binding><memo>Sample memo</memo></data>"),
        ),
        pair(
            "an optional NMTOKEN cell beside a memo an internal entity writes, on a row delete",
            Edit::DeleteRow(2),
            "data [<!ELEMENT data (binding, memo)><!ELEMENT binding EMPTY><!ATTLIST binding sheet CDATA #REQUIRED cell NMTOKEN #IMPLIED><!ELEMENT memo (#PCDATA)><!ENTITY co \"Sample Co\">",
            "<data><binding sheet=\"Sales\" cell=\"B2\"/><memo>&co;</memo></data>",
            Some("<data><binding sheet=\"Sales\"/><memo>&co;</memo></data>"),
        ),
        pair(
            "an optional NMTOKEN cell beside a memo an internal entity writes, on a column delete",
            Edit::DeleteColumn(2),
            "data [<!ELEMENT data (binding, memo)><!ELEMENT binding EMPTY><!ATTLIST binding sheet CDATA #REQUIRED cell NMTOKEN #IMPLIED><!ELEMENT memo (#PCDATA)><!ENTITY co \"Sample Co\">",
            "<data><binding sheet=\"Sales\" cell=\"B2\"/><memo>&co;</memo></data>",
            Some("<data><binding sheet=\"Sales\"/><memo>&co;</memo></data>"),
        ),
        pair(
            "an enumerated cell that moves out of its list",
            Edit::InsertRow(1),
            "binding [<!ELEMENT binding EMPTY><!ATTLIST binding sheet CDATA #REQUIRED cell (B2|C2) #REQUIRED>",
            "<binding sheet=\"Sales\" cell=\"B2\"/>",
            None,
        ),
        pair(
            "an enumerated cell that stays in its list",
            Edit::InsertRow(1),
            "binding [<!ELEMENT binding EMPTY><!ATTLIST binding sheet CDATA #REQUIRED cell (B2|B3) #REQUIRED>",
            "<binding sheet=\"Sales\" cell=\"B2\"/>",
            Some("<binding sheet=\"Sales\" cell=\"B3\"/>"),
        ),
        pair(
            "required sheet and cell children",
            Edit::DeleteRow(2),
            "data [<!ELEMENT data (binding+)><!ELEMENT binding (sheet, cell)><!ELEMENT sheet (#PCDATA)><!ELEMENT cell (#PCDATA)>",
            "<data><binding><sheet>Sales</sheet><cell>B2</cell></binding></data>",
            Some("<data><binding><sheet>Sales</sheet><cell></cell></binding></data>"),
        ),
        pair(
            "an item already invalid before the edit has its cell emptied",
            Edit::DeleteRow(2),
            "data [<!ELEMENT data (binding+)><!ELEMENT binding (sheet, cell?)><!ATTLIST binding key ID #REQUIRED><!ELEMENT sheet (#PCDATA)><!ELEMENT cell EMPTY>",
            "<data><binding key=\"k1\"><sheet>Sales</sheet><cell>B2</cell></binding></data>",
            Some("<data><binding key=\"k1\"><sheet>Sales</sheet><cell></cell></binding></data>"),
        ),
        pair(
            "an ID with a default value makes the DTD itself invalid, so the cell is emptied",
            Edit::DeleteRow(2),
            "data [<!ELEMENT data (binding*)><!ELEMENT binding EMPTY><!ATTLIST binding sheet CDATA #REQUIRED cell ID \"B2\">",
            "<data><binding sheet=\"Sales\" cell=\"B2\"/></data>",
            Some("<data><binding sheet=\"Sales\" cell=\"\"/></data>"),
        ),
        pair(
            "the only binding the root requires, with a required ID cell",
            Edit::DeleteRow(2),
            "data [<!ELEMENT data (binding+)><!ELEMENT binding EMPTY><!ATTLIST binding sheet CDATA #REQUIRED cell ID #REQUIRED>",
            "<data><binding sheet=\"Sales\" cell=\"B2\"/></data>",
            None,
        ),
        pair(
            "an item that was not valid before keeps the emptied fields",
            Edit::DeleteRow(2),
            "binding [<!ELEMENT binding EMPTY><!ATTLIST binding sheet CDATA #REQUIRED>",
            "<binding sheet=\"Sales\" cell=\"B2\"/>",
            Some("<binding sheet=\"Sales\" cell=\"\"/>"),
        ),
    ]
}

#[test]
fn a_binding_under_a_typed_dtd_keeps_the_item_valid_or_the_item_goes() {
    check_items(typed_dtd_cases());
    for (kind, edit, item, expected) in typed_dtd_cases() {
        if expected.is_some() {
            continue;
        }
        let source = with_custom_items(CARRY, &[("70", item.as_str())]);
        let mut model = UserModel::from_model(opened(&source));
        edit.apply(&mut model);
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
            dropped.contains(&"a custom XML item".to_string()),
            "{kind}: {dropped:?}"
        );
        no_dangling_relationships(&written(model.get_model()));
    }
}

fn xmllint_valid(folder: &std::path::Path, name: &str, text: &str) -> (bool, String) {
    let path = folder.join(name);
    std::fs::write(&path, text).unwrap();
    let run = std::process::Command::new("xmllint")
        .args(["--valid", "--noout"])
        .arg(&path)
        .output()
        .unwrap();
    (
        run.status.success(),
        String::from_utf8_lossy(&run.stderr).to_string(),
    )
}

#[test]
#[ignore = "needs xmllint"]
fn a_typed_item_is_valid_after_the_edit_whenever_it_was_valid_before() {
    let folder = std::env::temp_dir().join(format!("carried-typed-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let cases = typed_dtd_cases();
    for (index, ((kind, _, _, _), (source, found))) in
        cases.iter().zip(items_after(&cases)).enumerate()
    {
        let (ok, why) = xmllint_valid(&folder, &format!("before{index}.xml"), &source);
        if let Some(found) = found {
            let (after, why_after) = xmllint_valid(&folder, &format!("after{index}.xml"), &found);
            assert!(!ok || after, "{kind} after: {why_after}\n{found}");
        } else {
            assert!(ok, "{kind} before: {why}");
        }
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

struct Seeded(u64);

impl Seeded {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[(self.next() % items.len() as u64) as usize]
    }
}

fn generated_item(seeded: &mut Seeded) -> String {
    let kinds = [
        "CDATA",
        "NMTOKEN",
        "NMTOKENS",
        "ID",
        "IDREF",
        "(B2|B3|C2)",
        "(B2|C2)",
    ];
    let defaults = ["#REQUIRED", "#IMPLIED", "\"B2\"", "#FIXED \"B2\""];
    let cell_kind = seeded.pick(&kinds);
    let cell_default = seeded.pick(&defaults);
    let sheet_kind = seeded.pick(&["CDATA", "NMTOKEN", "(Sales|Plan)"]);
    let sheet_default = seeded.pick(&["#REQUIRED", "#IMPLIED"]);
    let as_children = seeded.next().is_multiple_of(3);
    let root_binding = !as_children && seeded.next().is_multiple_of(4);
    let cells = ["B2", "B3", "B5", "C2"];
    let count = 1 + seeded.next() % 3;
    let anchor = cell_kind == "IDREF";
    let binding = |seeded: &mut Seeded| {
        let cell = seeded.pick(&cells);
        if as_children {
            format!("<binding><sheet>Sales</sheet><cell>{cell}</cell></binding>")
        } else {
            format!("<binding sheet=\"Sales\" cell=\"{cell}\"/>")
        }
    };
    let binding_model = if as_children {
        seeded.pick(&[
            "(sheet, cell)",
            "(sheet, cell?)",
            "(sheet?, cell?)",
            "(sheet | cell)*",
            "ANY",
        ])
    } else {
        "EMPTY"
    };
    let mut declarations = format!("<!ELEMENT binding {binding_model}>");
    if as_children {
        declarations.push_str("<!ELEMENT sheet (#PCDATA)><!ELEMENT cell (#PCDATA)>");
        let key = seeded.pick(&["#REQUIRED", "#IMPLIED", "none"]);
        if key != "none" {
            declarations.push_str(&format!("<!ATTLIST binding key ID {key}>"));
        }
    } else {
        declarations.push_str(&format!(
            "<!ATTLIST binding sheet {sheet_kind} {sheet_default} cell {cell_kind} {cell_default}>"
        ));
    }
    if root_binding {
        let body = binding(seeded);
        return format!("<?xml version=\"1.0\"?>\n<!DOCTYPE binding [{declarations}]>\n{body}\n");
    }
    let mut bodies: Vec<String> = (0..count).map(|_| binding(seeded)).collect();
    if as_children {
        for (index, body) in bodies.iter_mut().enumerate() {
            *body = body.replacen("<binding>", &format!("<binding key=\"k{index}\">"), 1);
        }
    }
    let data_model = seeded.pick(&[
        "(binding*)",
        "(binding+)",
        "(anchor?, binding*)",
        "(anchor?, binding+, note?)",
        "(#PCDATA | binding | anchor | note)*",
        "ANY",
    ]);
    declarations.push_str(&format!(
        "<!ELEMENT data {data_model}><!ELEMENT anchor EMPTY><!ATTLIST anchor key ID #REQUIRED><!ELEMENT note (#PCDATA)>"
    ));
    let anchor = if anchor && data_model.contains("anchor") || data_model == "ANY" {
        format!("<anchor key=\"{}\"/>", seeded.pick(&cells))
    } else {
        String::new()
    };
    let note = if data_model.contains("note") || data_model == "ANY" {
        "<note>kept</note>"
    } else {
        ""
    };
    format!(
        "<?xml version=\"1.0\"?>\n<!DOCTYPE data [{declarations}]>\n<data>{anchor}{}{note}</data>\n",
        bodies.concat()
    )
}

#[test]
#[ignore = "needs xmllint"]
fn generated_typed_items_stay_valid_after_every_edit_and_the_checker_agrees_with_xmllint() {
    let folder = std::env::temp_dir().join(format!("carried-generated-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut seeded = Seeded(0x5eed_2026_1206);
    let mut checked = 0;
    let mut valid_before = 0;
    let mut gone = 0;
    for batch in 0..24 {
        let items: Vec<(String, String)> = (0..20)
            .map(|index| ((100 + index).to_string(), generated_item(&mut seeded)))
            .collect();
        let listed: Vec<(&str, &str)> = items
            .iter()
            .map(|(number, xml)| (number.as_str(), xml.as_str()))
            .collect();
        let source = with_custom_items(CARRY, &listed);
        let edit = match batch % 4 {
            0 => Edit::DeleteRow(2),
            1 => Edit::InsertRow(1),
            2 => Edit::DeleteRow(5),
            _ => Edit::Rename("Plan"),
        };
        let after = edited(&source, &edit);
        no_dangling_relationships(&after);
        for (number, xml) in &items {
            let name = format!("customXml/item{number}.xml");
            let (before_ok, before_why) =
                xmllint_valid(&folder, &format!("b{batch}-{number}.xml"), xml);
            let before_doc = ironcalc_base::carried::xml::parse_document(xml).unwrap();
            let ours = ironcalc_base::carried::dtd::validity(&before_doc);
            assert_eq!(
                ours == ironcalc_base::carried::dtd::Validity::Valid,
                before_ok,
                "checker and xmllint disagree before: {before_why}\n{xml}"
            );
            checked += 1;
            valid_before += usize::from(before_ok);
            match part(&after, &name) {
                None => gone += 1,
                Some(found) => {
                    let (after_ok, after_why) =
                        xmllint_valid(&folder, &format!("a{batch}-{number}.xml"), &found);
                    let after_doc = ironcalc_base::carried::xml::parse_document(&found).unwrap();
                    let ours = ironcalc_base::carried::dtd::validity(&after_doc);
                    assert_eq!(
                        ours == ironcalc_base::carried::dtd::Validity::Valid,
                        after_ok,
                        "checker and xmllint disagree after: {after_why}\n{found}"
                    );
                    assert!(
                        !before_ok || after_ok,
                        "valid before, not after: {after_why}\n{xml}\n{found}"
                    );
                }
            }
        }
    }
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(
        valid_before > checked / 3,
        "{valid_before} of {checked} valid"
    );
    assert!(gone > 0 && gone < checked / 2, "{gone} of {checked} gone");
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

#[test]
fn every_excel_package_type_is_read_and_written_by_its_row_of_the_table() {
    use ironcalc_base::carried::ExcelType;
    let main_types = [
        (
            ExcelType::Xlsx,
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            "xlsx",
            ExcelType::Xlsm,
        ),
        (
            ExcelType::Xlsm,
            "application/vnd.ms-excel.sheet.macroEnabled.main+xml",
            "application/vnd.ms-excel.sheet.macroEnabled.12",
            "xlsm",
            ExcelType::Xlsm,
        ),
        (
            ExcelType::Xltx,
            "application/vnd.openxmlformats-officedocument.spreadsheetml.template.main+xml",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.template",
            "xltx",
            ExcelType::Xltm,
        ),
        (
            ExcelType::Xltm,
            "application/vnd.ms-excel.template.macroEnabled.main+xml",
            "application/vnd.ms-excel.template.macroEnabled.12",
            "xltm",
            ExcelType::Xltm,
        ),
        (
            ExcelType::Xlam,
            "application/vnd.ms-excel.addin.macroEnabled.main+xml",
            "application/vnd.ms-excel.addin.macroEnabled.12",
            "xlam",
            ExcelType::Xlam,
        ),
    ];
    assert_eq!(ExcelType::ALL.len(), main_types.len());
    for (excel, main, mime, extension, with_macros) in main_types {
        assert_eq!(excel.main_type(), main, "{excel:?}");
        assert_eq!(excel.mime(), mime, "{excel:?}");
        assert_eq!(excel.extension(), extension, "{excel:?}");
        assert_eq!(excel.with_macros(), with_macros, "{excel:?}");
        assert_eq!(ExcelType::of_main_type(main), Some(excel), "{excel:?}");
        assert_eq!(ExcelType::of_extension(extension), Some(excel), "{excel:?}");
        assert_eq!(ExcelType::of_mime(mime), Some(excel), "{excel:?}");
        let bare = with_parts_replaced(
            &written(&Model::new_empty("m", "en", "UTC", "en").unwrap()),
            &[],
        );
        let typed = {
            let types = part(&bare, "[Content_Types].xml").unwrap().replace(
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
                main,
            );
            with_parts_replaced(&bare, &[("[Content_Types].xml", &types)])
        };
        for (source, holds, wanted) in [
            (typed, false, excel),
            (with_macros_in(main, true), true, with_macros),
        ] {
            let model = opened(&source);
            assert_eq!(model.workbook.carried.has_macros(), holds, "{excel:?}");
            assert_eq!(model.workbook.carried.excel_type(), wanted, "{excel:?}");
            let download = written(&model);
            let types = part(&download, "[Content_Types].xml").unwrap();
            assert!(
                types.contains(&format!(
                    "PartName=\"/xl/workbook.xml\" ContentType=\"{}\"",
                    wanted.main_type()
                )),
                "{excel:?} macros {holds}: {types}"
            );
            assert_eq!(
                opened(&download).workbook.carried.excel_type(),
                wanted,
                "{excel:?} macros {holds} read again"
            );
        }
    }
}

fn with_svg_part(bytes: &[u8], content_type: &str) -> Vec<u8> {
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, data) in parts(bytes) {
        out.start_file(name.as_str(), options).unwrap();
        if name == "[Content_Types].xml" {
            let types = String::from_utf8(data).unwrap().replacen(
                "<Default ",
                &format!("<Default Extension=\"svg\" ContentType=\"{content_type}\"/><Default "),
                1,
            );
            out.write_all(types.as_bytes()).unwrap();
        } else {
            out.write_all(&data).unwrap();
        }
    }
    out.start_file("xl/media/drawn.svg", options).unwrap();
    out.write_all(SVG.as_bytes()).unwrap();
    out.finish().unwrap().into_inner()
}

const SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"4\" height=\"4\"><rect width=\"4\" height=\"4\"/></svg>";

#[test]
fn an_xml_part_is_carried_as_text_whatever_the_case_or_parameters_of_its_type() {
    for content_type in [
        "image/svg+xml",
        "image/svg+XML",
        "IMAGE/SVG+XML",
        "image/svg+xml; charset=utf-8",
        "image/svg+XML;charset=UTF-8",
        "image/svg+xml ; profile=x",
        "application/XML",
    ] {
        let model = opened(&with_svg_part(CARRY, content_type));
        let carried = &model.workbook.carried;
        assert!(
            carried
                .text
                .parts
                .iter()
                .any(|part| part.path == "xl/media/drawn.svg"),
            "{content_type}"
        );
        assert!(
            !carried
                .binaries
                .iter()
                .any(|part| part.path == "xl/media/drawn.svg"),
            "{content_type}"
        );
    }
}
