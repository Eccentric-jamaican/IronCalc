#![allow(clippy::unwrap_used)]
#![allow(clippy::panic)]

use std::collections::BTreeMap;

use super::moves::{CHART, DRAWING, PIVOT_CACHE, PIVOT_TABLE, THREADED_COMMENTS};
use super::refs::{self, Shift};
use super::xml;
use super::{CarriedSheet, CarriedText, Fragment, Rel, TextPart};
use crate::{Model, UserModel};

fn names() -> BTreeMap<u32, String> {
    BTreeMap::from([(1, "Data".to_string()), (2, "Other Sheet".to_string())])
}

const ROWS_2_3_DELETED: Shift = Shift::Rows {
    sheet: "Data",
    at: 2,
    delta: -2,
};
const ROW_INSERTED_AT_2: Shift = Shift::Rows {
    sheet: "Data",
    at: 2,
    delta: 1,
};
const COLUMN_B_DELETED: Shift = Shift::Columns {
    sheet: "Data",
    at: 2,
    delta: -1,
};
const COLUMN_INSERTED_AT_B: Shift = Shift::Columns {
    sheet: "Data",
    at: 2,
    delta: 1,
};

#[test]
fn xml_is_written_back_as_it_was_read() {
    let cases = [
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<a:b xmlns:a="urn:x" c="1 &amp; 2" d="&lt;&quot;&gt;"><!-- note --><e>x &lt; y</e><![CDATA[<raw>]]><f/></a:b>"#,
        r#"<root><x:Anchor>
    1, 15, 0, 2, 3, 15, 4, 16</x:Anchor></root>"#,
    ];
    for case in cases {
        let document = xml::parse_document(case).unwrap();
        assert_eq!(document.to_xml(), case);
    }
    let single = xml::parse_document("<a b='it''s'/>");
    assert!(single.is_err() || single.unwrap().root.get("b").is_some());
    let entity = xml::parse_element("<a b=\"&#x41;&#66;\">&#10;</a>").unwrap();
    assert_eq!(entity.get("b"), Some("AB"));
    assert!(xml::parse_element("<a><b></a>").is_err());
}

#[test]
fn an_edited_document_keeps_every_byte_no_edit_touched() {
    let text = "\u{feff}<?xml version='1.0'?>\r\n<!DOCTYPE r>\r\n<r  a = 'x &amp; y'\tb=\"2\" >\r\n  <k v='&#65;'/>\r\n  <gone/><!-- c -->\r\n  <t>1 &lt; 2</t>\r\n</r >\r\n";
    let mut document = xml::parse_document(text).unwrap();
    assert_eq!(document.to_xml(), text);
    document.root.set("b", "3");
    document.root.set("a", "it's");
    document
        .root
        .retain_elements(|element| element.local() != "gone");
    document.root.child_mut("t").unwrap().set_text("2 < 3");
    assert_eq!(
        document.to_xml(),
        "\u{feff}<?xml version='1.0'?>\r\n<!DOCTYPE r>\r\n<r  a = 'it&apos;s'\tb=\"3\" >\r\n  <k v='&#65;'/>\r\n  <!-- c -->\r\n  <t>2 &lt; 3</t>\r\n</r >\r\n"
    );
    let fragment = xml::parse_element("<v  x = '1'/>").unwrap();
    assert_eq!(fragment.to_xml(), "<v  x = '1'/>");
}

#[test]
fn formulas_move_the_way_excel_moves_them() {
    let cases: &[(Shift, Option<&str>, &str, &str, bool)] = &[
        (
            ROW_INSERTED_AT_2,
            Some("Data"),
            "$A$1:$A$9",
            "$A$1:$A$10",
            false,
        ),
        (ROW_INSERTED_AT_2, Some("Data"), "A2", "A3", false),
        (ROW_INSERTED_AT_2, Some("Other Sheet"), "A2", "A2", false),
        (
            ROW_INSERTED_AT_2,
            None,
            "Data!$B$2:$B$5",
            "Data!$B$3:$B$6",
            false,
        ),
        (
            ROW_INSERTED_AT_2,
            None,
            "'Other Sheet'!$B$2",
            "'Other Sheet'!$B$2",
            false,
        ),
        (
            ROWS_2_3_DELETED,
            Some("Data"),
            "SUM(A1:A9)",
            "SUM(A1:A7)",
            false,
        ),
        (ROWS_2_3_DELETED, Some("Data"), "A2+1", "#REF!+1", true),
        (ROWS_2_3_DELETED, None, "Data!$B$2:$B$3", "Data!#REF!", true),
        (
            ROWS_2_3_DELETED,
            Some("Data"),
            "\"A2\"&A4",
            "\"A2\"&A2",
            false,
        ),
        (
            ROWS_2_3_DELETED,
            Some("Data"),
            "LOG10(A4)",
            "LOG10(A2)",
            false,
        ),
        (
            ROWS_2_3_DELETED,
            Some("Data"),
            "Table1[Amount]",
            "Table1[Amount]",
            false,
        ),
        (
            ROWS_2_3_DELETED,
            Some("Data"),
            "[1]Data!A4",
            "[1]Data!A4",
            false,
        ),
        (COLUMN_B_DELETED, Some("Data"), "$A:$C", "$A:$B", false),
        (COLUMN_B_DELETED, Some("Data"), "4:4", "4:4", false),
        (
            COLUMN_INSERTED_AT_B,
            None,
            "(Data!$C$1,Data!$A$1)",
            "(Data!$D$1,Data!$A$1)",
            false,
        ),
        (
            Shift::Rename {
                from: "Data",
                to: "Loans 2026",
            },
            None,
            "Data!$A$1:$A$3",
            "'Loans 2026'!$A$1:$A$3",
            false,
        ),
        (
            Shift::DeleteSheet { name: "Data" },
            None,
            "Data!$A$1+'Other Sheet'!A1",
            "#REF!+'Other Sheet'!A1",
            true,
        ),
    ];
    for (shift, owner, before, after, lost) in cases {
        let moved = refs::formula(shift, *owner, before);
        assert_eq!(moved.text, *after, "{before} after {shift:?}");
        assert_eq!(moved.lost, *lost, "{before} after {shift:?}");
    }
}

#[test]
fn ranges_shrink_grow_and_go_like_excel_ranges() {
    assert_eq!(
        refs::sqref_text(&ROWS_2_3_DELETED, "Data", "A1:A9 C2:C3 D4"),
        "A1:A7 D2"
    );
    assert_eq!(refs::sqref_text(&ROWS_2_3_DELETED, "Data", "C2:C3"), "");
    assert_eq!(
        refs::range_text(&ROW_INSERTED_AT_2, "Data", "B1:C4").as_deref(),
        Some("B1:C5")
    );
    assert_eq!(refs::range_text(&COLUMN_B_DELETED, "Data", "B5"), None);
    assert_eq!(
        refs::range_text(&COLUMN_B_DELETED, "Other Sheet", "B5").as_deref(),
        Some("B5")
    );
}

fn with_fragment(name: &str, fragment: &str) -> CarriedText {
    CarriedText {
        sheets: vec![CarriedSheet {
            sheet_id: 1,
            elements: vec![Fragment {
                name: name.to_string(),
                xml: fragment.to_string(),
            }],
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn fragment_after(carried: &CarriedText) -> Option<String> {
    carried.sheets[0].elements.first().map(|f| f.xml.clone())
}

#[test]
fn each_kind_of_worksheet_piece_moves_or_is_dropped() {
    struct Case {
        kind: &'static str,
        name: &'static str,
        before: &'static str,
        shift: Shift<'static>,
        after: Option<&'static str>,
        dropped: Option<&'static str>,
    }
    let cases = [
        Case {
            kind: "data validation",
            name: "dataValidations",
            before: r#"<dataValidations count="2"><dataValidation type="list" sqref="B2:B9"><formula1>$F$1:$F$4</formula1></dataValidation><dataValidation type="whole" sqref="C3"><formula1>A3</formula1></dataValidation></dataValidations>"#,
            shift: ROW_INSERTED_AT_2,
            after: Some(
                r#"<dataValidations count="2"><dataValidation type="list" sqref="B3:B10"><formula1>$F$1:$F$5</formula1></dataValidation><dataValidation type="whole" sqref="C4"><formula1>A4</formula1></dataValidation></dataValidations>"#,
            ),
            dropped: None,
        },
        Case {
            kind: "data validation",
            name: "dataValidations",
            before: r#"<dataValidations count="2"><dataValidation type="list" sqref="B2:B9"><formula1>$F$1:$F$4</formula1></dataValidation><dataValidation type="whole" sqref="C3"><formula1>A3</formula1></dataValidation></dataValidations>"#,
            shift: ROWS_2_3_DELETED,
            after: Some(
                r#"<dataValidations count="1"><dataValidation type="list" sqref="B2:B7"><formula1>$F$1:$F$2</formula1></dataValidation></dataValidations>"#,
            ),
            dropped: Some("a data validation rule"),
        },
        Case {
            kind: "filter",
            name: "autoFilter",
            before: r#"<autoFilter ref="A1:D9"><filterColumn colId="2"><filters><filter val="x"/></filters></filterColumn></autoFilter>"#,
            shift: COLUMN_B_DELETED,
            after: Some(
                r#"<autoFilter ref="A1:C9"><filterColumn colId="1"><filters><filter val="x"/></filters></filterColumn></autoFilter>"#,
            ),
            dropped: None,
        },
        Case {
            kind: "filter",
            name: "autoFilter",
            before: r#"<autoFilter ref="B2:B3"/>"#,
            shift: ROWS_2_3_DELETED,
            after: None,
            dropped: Some("a filter"),
        },
        Case {
            kind: "sort state",
            name: "sortState",
            before: r#"<sortState ref="A2:D9"><sortCondition ref="C2:C9"/></sortState>"#,
            shift: COLUMN_INSERTED_AT_B,
            after: Some(r#"<sortState ref="A2:E9"><sortCondition ref="D2:D9"/></sortState>"#),
            dropped: None,
        },
        Case {
            kind: "protected range",
            name: "protectedRanges",
            before: r#"<protectedRanges><protectedRange name="Inputs" sqref="B2:B3"/></protectedRanges>"#,
            shift: ROWS_2_3_DELETED,
            after: None,
            dropped: Some("a protected range"),
        },
        Case {
            kind: "page break",
            name: "rowBreaks",
            before: r#"<rowBreaks count="2" manualBreakCount="2"><brk id="3" max="16383" man="1"/><brk id="20" max="16383" man="1"/></rowBreaks>"#,
            shift: ROWS_2_3_DELETED,
            after: Some(
                r#"<rowBreaks count="1" manualBreakCount="1"><brk id="18" max="16383" man="1"/></rowBreaks>"#,
            ),
            dropped: Some("a page break"),
        },
        Case {
            kind: "page break",
            name: "colBreaks",
            before: r#"<colBreaks count="1" manualBreakCount="1"><brk id="4" max="1048575" man="1"/></colBreaks>"#,
            shift: ROWS_2_3_DELETED,
            after: Some(
                r#"<colBreaks count="1" manualBreakCount="1"><brk id="4" max="1048575" man="1"/></colBreaks>"#,
            ),
            dropped: None,
        },
        Case {
            kind: "ignored errors",
            name: "ignoredErrors",
            before: r#"<ignoredErrors><ignoredError sqref="A1:A4" numberStoredAsText="1"/></ignoredErrors>"#,
            shift: ROW_INSERTED_AT_2,
            after: Some(
                r#"<ignoredErrors><ignoredError sqref="A1:A5" numberStoredAsText="1"/></ignoredErrors>"#,
            ),
            dropped: None,
        },
        Case {
            kind: "Excel 2010 conditional format",
            name: "extLst",
            before: r#"<extLst><ext uri="{78C0D931-6437-407d-A8EE-F0AAD8539E14}"><x14:conditionalFormattings><x14:conditionalFormatting><x14:cfRule type="cellIs" operator="greaterThan" id="{1}"><xm:f>'Other Sheet'!$A$1</xm:f></x14:cfRule><xm:sqref>B2:B3</xm:sqref></x14:conditionalFormatting><x14:conditionalFormatting><x14:cfRule type="cellIs" id="{2}"><xm:f>Data!$A$9</xm:f></x14:cfRule><xm:sqref>C5:C9</xm:sqref></x14:conditionalFormatting></x14:conditionalFormattings></ext></extLst>"#,
            shift: ROWS_2_3_DELETED,
            after: Some(
                r#"<extLst><ext uri="{78C0D931-6437-407d-A8EE-F0AAD8539E14}"><x14:conditionalFormattings><x14:conditionalFormatting><x14:cfRule type="cellIs" id="{2}"><xm:f>Data!$A$7</xm:f></x14:cfRule><xm:sqref>C3:C7</xm:sqref></x14:conditionalFormatting></x14:conditionalFormattings></ext></extLst>"#,
            ),
            dropped: Some("an Excel 2010 conditional format"),
        },
        Case {
            kind: "sparkline",
            name: "extLst",
            before: r#"<extLst><ext uri="{05C60535-1F16-4fd2-B633-F4F36F0B64E0}"><x14:sparklineGroups><x14:sparklineGroup><x14:sparklines><x14:sparkline><xm:f>Data!B5:E5</xm:f><xm:sqref>F5</xm:sqref></x14:sparkline><x14:sparkline><xm:f>Data!B2:E2</xm:f><xm:sqref>F2</xm:sqref></x14:sparkline></x14:sparklines></x14:sparklineGroup></x14:sparklineGroups></ext></extLst>"#,
            shift: ROWS_2_3_DELETED,
            after: Some(
                r#"<extLst><ext uri="{05C60535-1F16-4fd2-B633-F4F36F0B64E0}"><x14:sparklineGroups><x14:sparklineGroup><x14:sparklines><x14:sparkline><xm:f>Data!B3:E3</xm:f><xm:sqref>F3</xm:sqref></x14:sparkline></x14:sparklines></x14:sparklineGroup></x14:sparklineGroups></ext></extLst>"#,
            ),
            dropped: Some("a sparkline"),
        },
        Case {
            kind: "form control",
            name: "AlternateContent",
            before: r#"<mc:AlternateContent><mc:Choice Requires="x14"><controls><control shapeId="1025" r:id="cr1" name="Check Box 1"><controlPr><anchor moveWithCells="1"><from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>5</xdr:row><xdr:rowOff>10</xdr:rowOff></from><to><xdr:col>3</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>6</xdr:row><xdr:rowOff>0</xdr:rowOff></to></anchor></controlPr></control></controls></mc:Choice></mc:AlternateContent>"#,
            shift: ROW_INSERTED_AT_2,
            after: Some(
                r#"<mc:AlternateContent><mc:Choice Requires="x14"><controls><control shapeId="1025" r:id="cr1" name="Check Box 1"><controlPr><anchor moveWithCells="1"><from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>6</xdr:row><xdr:rowOff>10</xdr:rowOff></from><to><xdr:col>3</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>7</xdr:row><xdr:rowOff>0</xdr:rowOff></to></anchor></controlPr></control></controls></mc:Choice></mc:AlternateContent>"#,
            ),
            dropped: None,
        },
    ];
    for case in cases {
        let mut carried = with_fragment(case.name, case.before);
        let dropped = carried.shift(&case.shift, &names());
        assert_eq!(
            fragment_after(&carried).as_deref(),
            case.after,
            "{}",
            case.kind
        );
        match case.dropped {
            Some(what) => {
                assert_eq!(dropped.len(), 1, "{}: {dropped:?}", case.kind);
                assert_eq!(dropped[0].what, what, "{}", case.kind);
                assert_eq!(dropped[0].sheet.as_deref(), Some("Data"));
                assert_eq!(carried.dropped, dropped);
            }
            None => assert!(dropped.is_empty(), "{}: {dropped:?}", case.kind),
        }
    }
}

#[test]
fn sheet_views_keep_their_pane_and_selection_on_moved_cells() {
    let mut carried = CarriedText {
        sheets: vec![CarriedSheet {
            sheet_id: 1,
            sheet_view: Some(
                r#"<sheetView zoomScale="85" workbookViewId="0"><pane xSplit="2000" topLeftCell="C9" activePane="bottomLeft" state="split"/><selection pane="bottomLeft" activeCell="C3" sqref="C3 C9"/></sheetView>"#
                    .to_string(),
            ),
            ..Default::default()
        }],
        ..Default::default()
    };
    carried.shift(&ROWS_2_3_DELETED, &names());
    assert_eq!(
        carried.sheets[0].sheet_view.as_deref(),
        Some(
            r#"<sheetView zoomScale="85" workbookViewId="0"><pane xSplit="2000" topLeftCell="C7" activePane="bottomLeft" state="split"/><selection pane="bottomLeft" activeCell="C7" sqref="C7"/></sheetView>"#
        )
    );
    assert!(carried.dropped.is_empty());
}

#[test]
fn outline_levels_move_with_their_rows_and_columns() {
    let mut carried = CarriedText {
        sheets: vec![CarriedSheet {
            sheet_id: 1,
            rows: vec![
                (2, vec![("outlineLevel".to_string(), "1".to_string())]),
                (5, vec![("outlineLevel".to_string(), "2".to_string())]),
            ],
            cols: vec![(3, 5, vec![("outlineLevel".to_string(), "1".to_string())])],
            ..Default::default()
        }],
        ..Default::default()
    };
    carried.shift(&ROWS_2_3_DELETED, &names());
    carried.shift(&COLUMN_B_DELETED, &names());
    assert_eq!(
        carried.sheets[0].rows,
        vec![(3, vec![("outlineLevel".to_string(), "2".to_string())])]
    );
    assert_eq!(carried.sheets[0].cols[0].0, 2);
    assert_eq!(carried.sheets[0].cols[0].1, 4);
}

#[test]
fn row_outline_levels_stay_on_their_rows_through_every_column_shift_of_column_a() {
    let rows = vec![
        (
            3,
            vec![
                ("outlineLevel".to_string(), "1".to_string()),
                ("collapsed".to_string(), "1".to_string()),
            ],
        ),
        (4, vec![("outlineLevel".to_string(), "1".to_string())]),
    ];
    let shifts = [
        Shift::Columns {
            sheet: "Data",
            at: 1,
            delta: -1,
        },
        Shift::Columns {
            sheet: "Data",
            at: 1,
            delta: -2,
        },
        Shift::Columns {
            sheet: "Data",
            at: 1,
            delta: 1,
        },
        Shift::ColumnMove {
            sheet: "Data",
            column: 1,
            delta: 2,
        },
        Shift::ColumnMove {
            sheet: "Data",
            column: 2,
            delta: -1,
        },
    ];
    for shift in shifts {
        let mut carried = CarriedText {
            sheets: vec![CarriedSheet {
                sheet_id: 1,
                rows: rows.clone(),
                ..Default::default()
            }],
            ..Default::default()
        };
        carried.shift(&shift, &names());
        assert_eq!(carried.sheets[0].rows, rows, "{shift:?}");
    }
}

fn part(path: &str, content_type: &str, xml: &str, rels: Vec<Rel>) -> TextPart {
    TextPart {
        path: path.to_string(),
        content_type: content_type.to_string(),
        xml: xml.to_string(),
        rels,
    }
}

fn rel(id: &str, kind: &str, target: &str) -> Rel {
    Rel {
        id: id.to_string(),
        kind: format!("http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}"),
        target: target.to_string(),
        external: false,
    }
}

const DRAWING_XML: &str = r#"<xdr:wsDr xmlns:xdr="x" xmlns:a="a" xmlns:c="c" xmlns:r="r"><xdr:twoCellAnchor><xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>0</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>4</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>2</xdr:row><xdr:rowOff>5</xdr:rowOff></xdr:to><xdr:pic/></xdr:twoCellAnchor><xdr:twoCellAnchor editAs="oneCell"><xdr:from><xdr:col>6</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>9</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>9</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>20</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><xdr:graphicFrame><a:graphic><a:graphicData><c:chart r:id="rId1"/></a:graphicData></a:graphic></xdr:graphicFrame></xdr:twoCellAnchor></xdr:wsDr>"#;

fn book_with_parts() -> CarriedText {
    CarriedText {
        sheets: vec![
            CarriedSheet {
                sheet_id: 1,
                rels: vec![
                    rel("cr1", "drawing", "xl/drawings/drawing1.xml"),
                    rel("cr2", "pivotTable", "xl/pivotTables/pivotTable1.xml"),
                    rel(
                        "cr3",
                        "threadedComment",
                        "xl/threadedComments/threadedComment1.xml",
                    ),
                ],
                elements: vec![Fragment {
                    name: "drawing".to_string(),
                    xml: r#"<drawing r:id="cr1"/>"#.to_string(),
                }],
                ..Default::default()
            },
            CarriedSheet {
                sheet_id: 2,
                ..Default::default()
            },
        ],
        workbook: super::CarriedWorkbook {
            elements: vec![Fragment {
                name: "pivotCaches".to_string(),
                xml: r#"<pivotCaches><pivotCache cacheId="5" r:id="cr9"/></pivotCaches>"#
                    .to_string(),
            }],
            rels: vec![rel(
                "cr9",
                "pivotCacheDefinition",
                "xl/pivotCache/pivotCacheDefinition1.xml",
            )],
            ..Default::default()
        },
        parts: vec![
            part(
                "xl/drawings/drawing1.xml",
                DRAWING,
                DRAWING_XML,
                vec![rel("rId1", "chart", "xl/charts/chart1.xml")],
            ),
            part(
                "xl/charts/chart1.xml",
                CHART,
                r#"<c:chartSpace xmlns:c="c"><c:ser><c:cat><c:strRef><c:f>Data!$A$2:$A$3</c:f></c:strRef></c:cat><c:val><c:numRef><c:f>'Other Sheet'!$B$2:$B$3</c:f></c:numRef></c:val></c:ser></c:chartSpace>"#,
                vec![],
            ),
            part(
                "xl/pivotCache/pivotCacheDefinition1.xml",
                PIVOT_CACHE,
                r#"<pivotCacheDefinition><cacheSource type="worksheet"><worksheetSource ref="A1:C20" sheet="Other Sheet"/></cacheSource></pivotCacheDefinition>"#,
                vec![],
            ),
            part(
                "xl/pivotTables/pivotTable1.xml",
                PIVOT_TABLE,
                r#"<pivotTableDefinition name="PivotTable1" cacheId="5"><location ref="F10:H15" firstHeaderRow="1"/></pivotTableDefinition>"#,
                vec![rel(
                    "rId1",
                    "pivotCacheDefinition",
                    "xl/pivotCache/pivotCacheDefinition1.xml",
                )],
            ),
            part(
                "xl/threadedComments/threadedComment1.xml",
                THREADED_COMMENTS,
                r#"<ThreadedComments><threadedComment ref="B2" id="{1}"/><threadedComment ref="B2" id="{2}" parentId="{1}"/><threadedComment ref="D9" id="{3}"/></ThreadedComments>"#,
                vec![],
            ),
        ],
        ..Default::default()
    }
}

fn xml_of<'a>(carried: &'a CarriedText, path: &str) -> Option<&'a str> {
    carried
        .parts
        .iter()
        .find(|part| part.path == path)
        .map(|part| part.xml.as_str())
}

#[test]
fn pictures_charts_pivots_and_threaded_comments_move_with_their_cells() {
    let mut carried = book_with_parts();
    let dropped = carried.shift(&ROW_INSERTED_AT_2, &names());
    assert!(dropped.is_empty(), "{dropped:?}");
    let drawing = xml_of(&carried, "xl/drawings/drawing1.xml").unwrap();
    assert!(drawing.contains("<xdr:row>0</xdr:row>"), "{drawing}");
    assert!(
        drawing.contains("<xdr:row>3</xdr:row><xdr:rowOff>5</xdr:rowOff>"),
        "{drawing}"
    );
    assert!(drawing.contains("<xdr:row>10</xdr:row>"), "{drawing}");
    assert!(drawing.contains("<xdr:row>21</xdr:row>"), "{drawing}");
    let chart = xml_of(&carried, "xl/charts/chart1.xml").unwrap();
    assert!(chart.contains("<c:f>Data!$A$3:$A$4</c:f>"), "{chart}");
    assert!(
        chart.contains("<c:f>'Other Sheet'!$B$2:$B$3</c:f>"),
        "{chart}"
    );
    let pivot = xml_of(&carried, "xl/pivotTables/pivotTable1.xml").unwrap();
    assert!(pivot.contains(r#"<location ref="F11:H16""#), "{pivot}");
    let comments = xml_of(&carried, "xl/threadedComments/threadedComment1.xml").unwrap();
    assert!(comments.contains(r#"ref="B3" id="{1}""#), "{comments}");
    assert!(comments.contains(r#"ref="D10""#), "{comments}");
}

#[test]
fn a_chart_whose_cells_are_deleted_goes_with_its_frame() {
    let mut carried = book_with_parts();
    let dropped = carried.shift(&ROWS_2_3_DELETED, &names());
    let whats: Vec<&str> = dropped.iter().map(|d| d.what.as_str()).collect();
    assert!(whats.contains(&"a chart"), "{dropped:?}");
    assert!(whats.contains(&"2 threaded comments"), "{dropped:?}");
    assert!(xml_of(&carried, "xl/charts/chart1.xml").is_none());
    let drawing = xml_of(&carried, "xl/drawings/drawing1.xml").unwrap();
    assert!(!drawing.contains("graphicFrame"), "{drawing}");
    assert!(drawing.contains("xdr:pic"), "{drawing}");
    assert!(drawing.contains("<xdr:row>0</xdr:row>"), "{drawing}");
    assert!(
        drawing.contains("<xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff>"),
        "{drawing}"
    );
    assert!(carried.parts[0].rels.is_empty());
    let comments = xml_of(&carried, "xl/threadedComments/threadedComment1.xml").unwrap();
    assert!(
        !comments.contains("{1}") && !comments.contains("{2}"),
        "{comments}"
    );
    assert!(comments.contains(r#"ref="D7""#), "{comments}");
}

#[test]
fn a_picture_under_deleted_rows_only_is_dropped() {
    let mut carried = book_with_parts();
    let dropped = carried.shift(
        &Shift::Rows {
            sheet: "Data",
            at: 1,
            delta: -4,
        },
        &names(),
    );
    assert!(dropped.iter().any(|d| d.what == "a picture"), "{dropped:?}");
    let drawing = xml_of(&carried, "xl/drawings/drawing1.xml").unwrap();
    assert!(!drawing.contains("xdr:pic"), "{drawing}");
}

#[test]
fn a_pivot_table_cut_by_inserted_rows_is_dropped_and_its_cache_source_is_renamed() {
    let mut carried = book_with_parts();
    let dropped = carried.shift(
        &Shift::Rows {
            sheet: "Data",
            at: 12,
            delta: 1,
        },
        &names(),
    );
    assert_eq!(dropped.len(), 1, "{dropped:?}");
    assert_eq!(dropped[0].what, "the pivot table PivotTable1");
    assert!(xml_of(&carried, "xl/pivotTables/pivotTable1.xml").is_none());
    assert!(carried.sheets[0]
        .rels
        .iter()
        .all(|rel| !rel.kind.ends_with("/pivotTable")));

    let mut renamed = book_with_parts();
    renamed.shift(
        &Shift::Rename {
            from: "Other Sheet",
            to: "Inputs",
        },
        &names(),
    );
    let cache = xml_of(&renamed, "xl/pivotCache/pivotCacheDefinition1.xml").unwrap();
    assert!(cache.contains(r#"sheet="Inputs""#), "{cache}");
    let chart = xml_of(&renamed, "xl/charts/chart1.xml").unwrap();
    assert!(chart.contains("<c:f>Inputs!$B$2:$B$3</c:f>"), "{chart}");
}

#[test]
fn deleting_the_source_sheet_drops_the_cache_and_the_pivot_tables_that_read_it() {
    let mut carried = book_with_parts();
    let dropped = carried.shift(
        &Shift::DeleteSheet {
            name: "Other Sheet",
        },
        &names(),
    );
    let whats: Vec<&str> = dropped.iter().map(|d| d.what.as_str()).collect();
    assert_eq!(
        whats,
        ["a chart", "the pivot table PivotTable1"],
        "{dropped:?}"
    );
    assert!(xml_of(&carried, "xl/pivotCache/pivotCacheDefinition1.xml").is_none());
    assert!(xml_of(&carried, "xl/pivotTables/pivotTable1.xml").is_none());
    assert!(
        carried.workbook.elements.is_empty(),
        "{:?}",
        carried.workbook.elements
    );
    assert!(carried.workbook.rels.is_empty());
}

fn model_with_validation() -> UserModel<'static> {
    let mut model = Model::new_empty("carried", "en", "UTC", "en").unwrap();
    model.rename_sheet_by_index(0, "Data").unwrap();
    model.add_sheet("Other Sheet").unwrap();
    let mut carried = book_with_parts();
    carried.sheets[0].elements.push(Fragment {
        name: "dataValidations".to_string(),
        xml: r#"<dataValidations count="1"><dataValidation type="list" sqref="B2:B9"><formula1>'Other Sheet'!$A$1:$A$3</formula1></dataValidation></dataValidations>"#.to_string(),
    });
    *model.workbook.carried.text = carried;
    UserModel::from_model(model)
}

#[test]
fn undo_brings_back_what_a_structural_edit_moved_or_dropped() {
    let mut model = model_with_validation();
    let before = model.get_model().workbook.carried.text.clone();
    model.delete_rows(0, 2, 2).unwrap();
    let after = model.get_model().workbook.carried.text.clone();
    assert!(after
        .parts
        .iter()
        .all(|part| part.path != "xl/charts/chart1.xml"));
    assert!(after.dropped.iter().any(|d| d.what == "a chart"));
    model.undo().unwrap();
    assert_eq!(*model.get_model().workbook.carried.text, *before);
    model.redo().unwrap();
    assert_eq!(*model.get_model().workbook.carried.text, *after);

    model.undo().unwrap();
    model.insert_columns(1, 1, 2).unwrap();
    let moved = &model.get_model().workbook.carried.text;
    let validation = &moved.sheets[0].elements[1].xml;
    assert!(validation.contains(r#"sqref="B2:B9""#), "{validation}");
    assert!(
        validation.contains("'Other Sheet'!$C$1:$C$3"),
        "{validation}"
    );
    model.undo().unwrap();
    assert_eq!(*model.get_model().workbook.carried.text, *before);

    model.rename_sheet(1, "Inputs").unwrap();
    let renamed = &model.get_model().workbook.carried.text;
    assert!(renamed.sheets[0].elements[1]
        .xml
        .contains("Inputs!$A$1:$A$3"));
    model.undo().unwrap();
    assert_eq!(*model.get_model().workbook.carried.text, *before);

    model.delete_sheet(1).unwrap();
    let deleted = &model.get_model().workbook.carried.text;
    assert_eq!(deleted.sheets.len(), 1);
    assert_eq!(deleted.sheets[0].elements.len(), 1);
    assert!(deleted
        .dropped
        .iter()
        .any(|d| d.what == "a data validation rule" && d.why == "a sheet it read was deleted"));
    model.undo().unwrap();
    assert_eq!(*model.get_model().workbook.carried.text, *before);
}

#[test]
fn carried_pieces_add_no_columns_to_the_diff_decoder() {
    let size = std::mem::size_of::<
        <crate::user_model::history::Diff as bitcode::Decode<'static>>::Decoder,
    >();
    assert!(size <= 150_000, "the decoder of a diff is {size} bytes");
}

#[test]
fn a_queue_of_structural_diffs_replays_the_carried_pieces() {
    let mut model = model_with_validation();
    model.delete_rows(0, 2, 2).unwrap();
    model.rename_sheet(1, "Inputs").unwrap();
    let queue = model.flush_send_queue();
    let mut other = model_with_validation();
    other.apply_external_diffs(&queue).unwrap();
    assert_eq!(
        other.get_model().workbook.carried.text,
        model.get_model().workbook.carried.text
    );
}

#[test]
fn a_workbook_with_carried_parts_survives_json_and_bitcode() {
    let mut model = Model::new_empty("carried", "en", "UTC", "en").unwrap();
    *model.workbook.carried.text = book_with_parts();
    model.workbook.carried.binaries.push(super::BinaryPart {
        path: "xl/media/image1.png".to_string(),
        content_type: "image/png".to_string(),
        bytes: (0u8..=255).collect(),
        rels: vec![],
    });
    let json = serde_json::to_string(&model.workbook).unwrap();
    assert!(json.contains("AAECAwQF"), "binary parts are base64 in JSON");
    let back: crate::types::Workbook = serde_json::from_str(&json).unwrap();
    assert_eq!(back.carried, model.workbook.carried);
    let bits = bitcode::encode(&model.workbook);
    let decoded: crate::types::Workbook = bitcode::decode(&bits).unwrap();
    assert_eq!(decoded.carried, model.workbook.carried);
    for length in 0..5 {
        let bytes: Vec<u8> = (0..length).map(|i| 250 - i as u8).collect();
        let text = super::base64_encode(&bytes);
        assert_eq!(super::base64_decode(&text).unwrap(), bytes);
    }
    let plain = Model::new_empty("plain", "en", "UTC", "en").unwrap();
    let json = serde_json::to_string(&plain.workbook).unwrap();
    assert!(!json.contains("carried"));
}

#[test]
fn a_deleted_sheet_takes_its_pieces_along_so_a_sheet_added_later_starts_bare() {
    let mut model = Model::new_empty("carried", "en", "UTC", "en").unwrap();
    model.add_sheet("Printed").unwrap();
    let printed = model.workbook.worksheets[1].sheet_id;
    model.workbook.carried.text.sheets.push(CarriedSheet {
        sheet_id: printed,
        elements: vec![Fragment {
            name: "pageSetup".to_string(),
            xml: r#"<pageSetup orientation="landscape"/>"#.to_string(),
        }],
        ..Default::default()
    });
    let mut model = UserModel::from_model(model);
    model.delete_sheet(1).unwrap();
    model.new_sheet().unwrap();
    let added = model.get_model().workbook.worksheets[1].sheet_id;
    assert_eq!(added, printed, "the deleted sheet's id is free again");
    assert!(model.get_model().workbook.carried.text.sheets.is_empty());
    model.undo().unwrap();
    model.undo().unwrap();
    assert_eq!(model.get_model().workbook.carried.text.sheets.len(), 1);
}

#[test]
fn a_custom_property_is_read_and_set_by_its_name_whatever_the_prefixes() {
    use super::left_out::{text_property, with_text_property};
    let prefixed = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:Properties xmlns:p=\"http://schemas.openxmlformats.org/officeDocument/2006/custom-properties\" xmlns:t=\"http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes\"><p:property fmtid=\"{D5CDD505-2E9C-101B-9397-08002B2CF9AE}\" pid=\"2\" name=\"Region\"><t:lpwstr>North</t:lpwstr></p:property><p:property name=\"Marker\" pid=\"4\" fmtid=\"{D5CDD505-2E9C-101B-9397-08002B2CF9AE}\"><t:lpwstr>old</t:lpwstr></p:property></p:Properties>";
    assert_eq!(text_property(prefixed, "Region").as_deref(), Some("North"));
    assert_eq!(text_property(prefixed, "Marker").as_deref(), Some("old"));
    assert_eq!(text_property(prefixed, "Missing"), None);

    let set = with_text_property(prefixed, "Marker", Some("new & better")).unwrap();
    assert_eq!(
        text_property(&set, "Marker").as_deref(),
        Some("new & better")
    );
    assert_eq!(text_property(&set, "Region").as_deref(), Some("North"));
    assert_eq!(set.matches("name=\"Marker\"").count(), 1, "{set}");
    assert!(
        set.contains("<p:property fmtid=\"{D5CDD505-2E9C-101B-9397-08002B2CF9AE}\" pid=\"5\" name=\"Marker\"><t:lpwstr>new &amp; better</t:lpwstr></p:property>"),
        "{set}"
    );
    let gone = with_text_property(&set, "Marker", None).unwrap();
    assert_eq!(text_property(&gone, "Marker"), None);
    assert!(gone.contains("name=\"Region\""), "{gone}");
    assert_eq!(with_text_property("not xml <", "Marker", Some("x")), None);
}
