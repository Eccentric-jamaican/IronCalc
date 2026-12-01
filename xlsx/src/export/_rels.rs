use ironcalc_base::carried::{CarriedText, Rel};

use super::carry;

pub(crate) fn get_dot_rels(text: &CarriedText, present: &dyn Fn(&Rel) -> bool) -> String {
    let mut rels = vec![
        r#"<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties" Target="docProps/app.xml"/>"#.to_string(),
        r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>"#.to_string(),
        r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>"#.to_string(),
    ];
    for rel in &text.package_rels {
        if present(rel) {
            rels.push(carry::rel_xml(rel, ""));
        }
    }
    carry::rels_document(&rels)
}
