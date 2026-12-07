#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read};

use ironcalc::export::save_xlsx_to_writer;
use ironcalc_base::cf_types::{CfRuleInput, TextOperator};
use ironcalc_base::types::{Color, Dxf, Fill};
use ironcalc_base::Model;

fn sheet_xml(model: &Model) -> String {
    let bytes = save_xlsx_to_writer(model, Cursor::new(Vec::new()))
        .unwrap()
        .into_inner();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

#[test]
fn text_rules_are_written_with_the_operator_excel_reads() {
    let mut model = Model::new_empty("rules", "en", "UTC", "en").unwrap();
    let rules = [
        (TextOperator::Contains, "A1:A5", "containsText"),
        (TextOperator::DoesNotContain, "B1:B5", "notContains"),
        (TextOperator::BeginsWith, "C1:C5", "beginsWith"),
        (TextOperator::EndsWith, "D1:D5", "endsWith"),
    ];
    for (operator, range, _) in &rules {
        model
            .add_conditional_formatting(
                0,
                range,
                CfRuleInput::Text {
                    operator: operator.clone(),
                    value: "due".to_string(),
                    format: Dxf {
                        fill: Some(Fill {
                            color: Color::Rgb("#FFC7CE".to_string()),
                            ..Fill::default()
                        }),
                        ..Dxf::default()
                    },
                    stop_if_true: false,
                },
            )
            .unwrap();
    }
    let xml = sheet_xml(&model);
    for (_, range, operator) in rules {
        let block = &xml[xml.find(&format!(r#"sqref="{range}""#)).unwrap()..];
        let rule = &block[..block.find("</cfRule>").unwrap()];
        assert!(
            rule.contains(&format!(r#"operator="{operator}""#)),
            "{range}: {rule}"
        );
    }
}
