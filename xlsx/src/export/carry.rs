//! Writes back what a workbook carries from the file it was read from (see
//! [ironcalc_base::carried]).

use std::collections::{BTreeSet, HashMap, VecDeque};

use ironcalc_base::carried::moves::TABLE;
use ironcalc_base::carried::xml::{self, Element, Node};
use ironcalc_base::carried::{Carried, CarriedSheet, CarriedText, Rel};
use ironcalc_base::types::{Table, Workbook};

use super::escape::escape_xml;

/// The order of the children of `<worksheet>` in the schema.
const WORKSHEET_ORDER: &[&str] = &[
    "sheetPr",
    "dimension",
    "sheetViews",
    "sheetFormatPr",
    "cols",
    "sheetData",
    "sheetCalcPr",
    "sheetProtection",
    "protectedRanges",
    "scenarios",
    "autoFilter",
    "sortState",
    "dataConsolidate",
    "customSheetViews",
    "mergeCells",
    "phoneticPr",
    "conditionalFormatting",
    "dataValidations",
    "hyperlinks",
    "printOptions",
    "pageMargins",
    "pageSetup",
    "headerFooter",
    "rowBreaks",
    "colBreaks",
    "customProperties",
    "cellWatches",
    "ignoredErrors",
    "smartTags",
    "drawing",
    "legacyDrawing",
    "legacyDrawingHF",
    "drawingHF",
    "picture",
    "oleObjects",
    "controls",
    "webPublishItems",
    "tableParts",
    "extLst",
];

/// Where a child of `<workbook>` the schema names goes: before `sheets`,
/// between `sheets` and `definedNames`, or after `definedNames`.
fn known_workbook_slot(name: &str) -> Option<usize> {
    match name {
        "fileVersion" | "fileSharing" | "workbookPr" | "AlternateContent" | "absPath"
        | "workbookProtection" | "bookViews" => Some(0),
        "functionGroups" | "externalReferences" => Some(1),
        "calcPr"
        | "oleSize"
        | "customWorkbookViews"
        | "pivotCaches"
        | "smartTagPr"
        | "smartTagTypes"
        | "webPublishing"
        | "fileRecoveryPr"
        | "webPublishObjects"
        | "extLst" => Some(2),
        _ => None,
    }
}

/// The slot of each carried child of `<workbook>`, in file order. An element
/// the schema does not name, such as `xr:revisionPtr`, stays where it was
/// among the others.
pub(crate) fn workbook_slots(names: &[&str]) -> Vec<usize> {
    let mut slot = 0;
    names
        .iter()
        .map(|name| {
            if let Some(known) = known_workbook_slot(name) {
                slot = slot.max(known);
            }
            slot
        })
        .collect()
}

fn order_of(name: &str) -> usize {
    WORKSHEET_ORDER
        .iter()
        .position(|known| *known == name)
        .unwrap_or(WORKSHEET_ORDER.len() - 1)
}

/// The name a carried worksheet element sorts by: an `mc:AlternateContent`
/// sorts by the element its first choice holds.
fn sorting_name(fragment_name: &str, xml_text: &str) -> String {
    if fragment_name != "AlternateContent" {
        return fragment_name.to_string();
    }
    xml::parse_element(xml_text)
        .ok()
        .and_then(|element| {
            let choice = element.elements().next()?;
            choice
                .elements()
                .next()
                .map(|inner| inner.local().to_string())
        })
        .unwrap_or_else(|| "extLst".to_string())
}

/// A worksheet's children, IronCalc's and carried, put in schema order.
pub(crate) fn ordered(pieces: Vec<(String, String)>) -> String {
    let mut sorted: Vec<(usize, usize, String)> = pieces
        .into_iter()
        .enumerate()
        .filter(|(_, (_, text))| !text.is_empty())
        .map(|(index, (name, text))| (order_of(&name), index, text))
        .collect();
    sorted.sort_by_key(|(order, index, _)| (*order, *index));
    sorted.into_iter().map(|(_, _, text)| text).collect()
}

pub(crate) fn attributes_text(attributes: &[(String, String)]) -> String {
    let mut out = String::new();
    for (key, value) in attributes {
        out.push(' ');
        out.push_str(key);
        out.push_str("=\"");
        xml::escape_attribute(value, &mut out);
        out.push('"');
    }
    out
}

/// A carried sheet's elements with the names they sort by.
pub(crate) fn sheet_fragments(sheet: &CarriedSheet) -> Vec<(String, String)> {
    sheet
        .elements
        .iter()
        .map(|fragment| {
            (
                sorting_name(&fragment.name, &fragment.xml),
                fragment.xml.clone(),
            )
        })
        .collect()
}

/// `sheetPr` with the tab colour IronCalc writes in the place the schema
/// gives it, first.
pub(crate) fn sheet_properties(carried: Option<&CarriedSheet>, tab_color: &str) -> String {
    let Some(text) = carried.and_then(|sheet| sheet.sheet_pr.as_deref()) else {
        return if tab_color.is_empty() {
            String::new()
        } else {
            format!("<sheetPr>{tab_color}</sheetPr>")
        };
    };
    let Ok(mut element) = xml::parse_element(text) else {
        return String::new();
    };
    element.retain_elements(|child| child.local() != "tabColor");
    if !tab_color.is_empty() {
        if let Ok(color) = xml::parse_element(tab_color) {
            element.children.insert(0, Node::Element(color));
        }
    }
    element.to_xml()
}

/// The first `sheetView`: IronCalc's grid lines and selected tab, and the
/// carried view's other settings. Its pane and selections are the carried
/// ones while the frozen panes are as the file had them.
pub(crate) fn sheet_view(
    carried: Option<&CarriedSheet>,
    frozen: (i32, i32),
    show_grid_lines: bool,
    selected: bool,
    pane: &str,
) -> String {
    let mut element = carried
        .and_then(|sheet| sheet.sheet_view.as_deref())
        .and_then(|text| xml::parse_element(text).ok())
        .unwrap_or_else(|| {
            let mut element = Element::new("sheetView");
            element.set("workbookViewId", "0");
            element
        });
    if show_grid_lines {
        element.remove("showGridLines");
    } else {
        element.set("showGridLines", "0");
    }
    if selected {
        element.set("tabSelected", "1");
    } else {
        element.remove("tabSelected");
    }
    let keeps_pane =
        carried.is_some_and(|sheet| sheet.frozen == frozen && sheet.sheet_view.is_some());
    if !keeps_pane {
        element.retain_elements(|child| !matches!(child.local(), "pane" | "selection"));
        let wrapped = format!("<sheetView>{pane}</sheetView>");
        if let Ok(ironcalc) = xml::parse_element(&wrapped) {
            let mut nodes: Vec<Node> = ironcalc
                .children
                .into_iter()
                .filter(|node| matches!(node, Node::Element(_)))
                .collect();
            nodes.append(&mut element.children);
            element.children = nodes;
        }
    }
    let others: String = carried
        .map(|sheet| sheet.other_views.concat())
        .unwrap_or_default();
    format!("<sheetViews>{}{others}</sheetViews>", element.to_xml())
}

/// The worksheet's `extLst`: IronCalc's extensions with the carried ones.
/// Two extensions with the same `uri` become one.
pub(crate) fn extension_list(ironcalc: &str, carried: Option<&str>) -> String {
    let Some(carried) = carried.and_then(|text| xml::parse_element(text).ok()) else {
        return ironcalc.to_string();
    };
    let Ok(mut merged) = xml::parse_element(ironcalc) else {
        return carried.to_xml();
    };
    for ext in carried.elements() {
        let uri = ext.get("uri");
        let same = merged
            .elements_mut()
            .find(|existing| existing.get("uri").is_some() && existing.get("uri") == uri);
        match same {
            Some(existing) => {
                for child in ext.elements() {
                    let holder = existing
                        .elements_mut()
                        .find(|own| own.local() == child.local());
                    match holder {
                        Some(holder) => {
                            for grandchild in child.elements() {
                                holder.children.push(Node::Element(grandchild.clone()));
                            }
                        }
                        None => existing.children.push(Node::Element(child.clone())),
                    }
                }
            }
            None => merged.children.push(Node::Element(ext.clone())),
        }
    }
    merged.to_xml()
}

pub(crate) fn carried_sheet_in(text: &CarriedText, sheet_id: u32) -> Option<&CarriedSheet> {
    text.sheets.iter().find(|sheet| sheet.sheet_id == sheet_id)
}

/// Extra attributes of a row, as text to append to its start tag.
pub(crate) fn row_attributes(carried: Option<&CarriedSheet>) -> HashMap<i32, String> {
    carried
        .map(|sheet| {
            sheet
                .rows
                .iter()
                .map(|(row, attributes)| (*row, attributes_text(attributes)))
                .collect()
        })
        .unwrap_or_default()
}

fn percent_encoded(path: &str) -> String {
    path.replace(' ', "%20")
}

/// The target of a relationship from a part in `folder` to `path`.
pub(crate) fn relative(folder: &str, path: &str) -> String {
    let from: Vec<&str> = folder.split('/').filter(|s| !s.is_empty()).collect();
    let to: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let common = from
        .iter()
        .zip(&to)
        .take_while(|(first, second)| first == second)
        .count();
    let mut parts: Vec<String> = vec!["..".to_string(); from.len() - common];
    parts.extend(to[common..].iter().map(|s| s.to_string()));
    percent_encoded(&parts.join("/"))
}

pub(crate) fn rel_xml(rel: &Rel, folder: &str) -> String {
    let target = if rel.external {
        rel.target.clone()
    } else {
        relative(folder, &rel.target)
    };
    let mode = if rel.external {
        " TargetMode=\"External\""
    } else {
        ""
    };
    format!(
        "<Relationship Id=\"{}\" Type=\"{}\" Target=\"{}\"{mode}/>",
        escape_xml(&rel.id),
        escape_xml(&rel.kind),
        escape_xml(&target)
    )
}

pub(crate) fn rels_document(rels: &[String]) -> String {
    format!(
        "{}\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}</Relationships>",
        super::xml_constants::XML_DECLARATION,
        rels.concat()
    )
}

/// The carried text as it is written: tables follow IronCalc's tables, and
/// what depends on a part that is gone goes too.
pub(crate) fn prepared(workbook: &Workbook) -> CarriedText {
    let mut text = workbook.carried.text.as_ref().clone();
    if text == CarriedText::default() {
        return text;
    }
    let mut gone = BTreeSet::new();
    for part in &mut text.parts {
        if part.content_type != TABLE {
            continue;
        }
        let Some(mut document) = xml::parse_document(&part.xml).ok() else {
            continue;
        };
        let name = document
            .root
            .get("displayName")
            .or(document.root.get("name"))
            .unwrap_or("")
            .to_string();
        let found = workbook.tables.values().find(|table| {
            table.name.eq_ignore_ascii_case(&name) || table.display_name.eq_ignore_ascii_case(&name)
        });
        match found {
            None => {
                gone.insert(part.path.clone());
            }
            Some(table) => {
                let before = document.root.clone();
                sync_table(&mut document.root, table);
                if document.root != before {
                    part.xml = document.to_xml();
                }
            }
        }
    }
    if !gone.is_empty() {
        text.parts.retain(|part| !gone.contains(&part.path));
        text.prune();
    }
    text
}

fn sync_table(root: &mut Element, table: &Table) {
    if root.get("ref") != Some(table.reference.as_str()) {
        root.set("ref", &table.reference);
    }
    let filter_ref = if table.totals_row_count > 0 {
        ironcalc_base::carried::refs::parse_area(&table.reference).and_then(|(r1, c1, r2, c2)| {
            ironcalc_base::carried::refs::area_name((
                r1,
                c1,
                r2 - table.totals_row_count as i32,
                c2,
            ))
        })
    } else {
        Some(table.reference.clone())
    };
    if let (Some(filter), Some(reference)) = (root.child_mut("autoFilter"), filter_ref) {
        if filter.get("ref") != Some(reference.as_str()) {
            filter.set("ref", &reference);
        }
    }
    if let Some(columns) = root.child_mut("tableColumns") {
        let same = columns.elements().count() == table.columns.len()
            && columns
                .elements()
                .zip(&table.columns)
                .all(|(element, column)| {
                    element.get("name") == Some(column.name.as_str())
                        && element.get("id") == Some(column.id.to_string().as_str())
                });
        if same {
            return;
        }
        let mut existing: Vec<Element> = columns.elements().cloned().collect();
        let mut written = Vec::new();
        for column in &table.columns {
            let position = existing
                .iter()
                .position(|element| element.get("name") == Some(column.name.as_str()));
            let mut element = match position {
                Some(position) => existing.remove(position),
                None => {
                    let mut element = Element::new("tableColumn");
                    element.set("id", &column.id.to_string());
                    element.set("name", &column.name);
                    element
                }
            };
            element.set("id", &column.id.to_string());
            written.push(Node::Element(element));
        }
        columns.children = written;
        let count = columns.elements().count();
        columns.set("count", &count.to_string());
    }
}

/// The carried parts that something written points at, following
/// relationships from the package, the workbook, the worksheets and the
/// other sheets.
pub(crate) fn reachable(
    text: &CarriedText,
    binaries: &Carried,
    sheet_ids: &[u32],
) -> BTreeSet<String> {
    let mut queue: VecDeque<String> = VecDeque::new();
    let internal = |rels: &[Rel]| -> Vec<String> {
        rels.iter()
            .filter(|rel| !rel.external)
            .map(|rel| rel.target.clone())
            .collect()
    };
    queue.extend(internal(&text.package_rels));
    queue.extend(internal(&text.workbook.rels));
    for sheet in &text.sheets {
        if sheet_ids.contains(&sheet.sheet_id) {
            queue.extend(internal(&sheet.rels));
            queue.extend(internal(&sheet.vml_rels));
        }
    }
    for sheet in &text.other_sheets {
        if !sheet.rel.external {
            queue.push_back(sheet.rel.target.clone());
        }
    }
    let mut seen = BTreeSet::new();
    while let Some(path) = queue.pop_front() {
        if !seen.insert(path.clone()) {
            continue;
        }
        if let Some(part) = text.parts.iter().find(|part| part.path == path) {
            queue.extend(internal(&part.rels));
        }
        if let Some(part) = binaries.binaries.iter().find(|part| part.path == path) {
            queue.extend(internal(&part.rels));
        }
    }
    seen
}

/// The sheets of the workbook in the order they are written: IronCalc's
/// worksheets with the carried other sheets in their places. Each entry is
/// a worksheet index or an index into `other_sheets`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Listed {
    Worksheet(usize),
    Other(usize),
}

pub(crate) fn sheet_order(workbook: &Workbook, text: &CarriedText) -> Vec<Listed> {
    let mut order = Vec::new();
    let others = &text.other_sheets;
    for (index, other) in others.iter().enumerate() {
        if other.after.is_none() {
            order.push(Listed::Other(index));
        }
    }
    for (position, worksheet) in workbook.worksheets.iter().enumerate() {
        order.push(Listed::Worksheet(position));
        for (index, other) in others.iter().enumerate() {
            if other.after == Some(worksheet.sheet_id) {
                order.push(Listed::Other(index));
            }
        }
    }
    for (index, other) in others.iter().enumerate() {
        let placed = other.after.is_none()
            || workbook
                .worksheets
                .iter()
                .any(|worksheet| Some(worksheet.sheet_id) == other.after);
        if !placed {
            order.push(Listed::Other(index));
        }
    }
    order
}

/// The ids carried VML shapes use, as numbers.
pub(crate) fn vml_shape_ids(sheet: &CarriedSheet) -> Vec<usize> {
    sheet
        .vml_shapes
        .iter()
        .filter_map(|shape| xml::parse_element(shape).ok())
        .filter_map(|element| {
            let id = element.get("id")?;
            id.trim_start_matches("_x0000_s").parse::<usize>().ok()
        })
        .collect()
}
