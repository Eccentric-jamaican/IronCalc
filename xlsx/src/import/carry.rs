use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read;

use ironcalc_base::carried::xml::{self, Element};
use ironcalc_base::carried::{
    Attributes, BinaryPart, Carried, CarriedProperties, CarriedSheet, CarriedStyles, CarriedText,
    CarriedTheme, ExcelType, Fragment, OtherSheet, Rel, TextPart,
};
use ironcalc_base::types::Theme;
use quick_xml::events::Event;

use crate::error::XlsxError;

use super::util::resolve_target;

pub(crate) const RELATIONSHIPS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub(crate) const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const VML: &str = "urn:schemas-microsoft-com:vml";
const OFFICE: &str = "urn:schemas-microsoft-com:office:office";
const EXCEL: &str = "urn:schemas-microsoft-com:office:excel";
const EXTENDED: &str = "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties";
const VARIANT_TYPES: &str = "http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes";
const CORE: &str = "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";
const DUBLIN_CORE: &str = "http://purl.org/dc/elements/1.1/";
const DUBLIN_CORE_TERMS: &str = "http://purl.org/dc/terms/";
const DUBLIN_CORE_TYPES: &str = "http://purl.org/dc/dcmitype/";
const SCHEMA_INSTANCE: &str = "http://www.w3.org/2001/XMLSchema-instance";

pub(crate) fn written_scope(
    fixed: &[(&str, &str)],
    carried: &[(String, String)],
) -> Vec<xml::Binding> {
    let mut scope: Vec<xml::Binding> = fixed
        .iter()
        .map(|(prefix, namespace)| (prefix.to_string(), namespace.to_string()))
        .collect();
    for binding in xml::declarations(carried) {
        if !scope.iter().any(|(prefix, _)| *prefix == binding.0) {
            scope.push(binding);
        }
    }
    scope
}

const MAIN_SCOPE: &[(&str, &str)] = &[("", MAIN), ("r", RELATIONSHIPS)];

pub(crate) struct ReadSheet {
    pub(crate) sheet_id: u32,
    pub(crate) path: String,
    pub(crate) frozen: (i32, i32),
}

pub(crate) struct ListedSheet {
    pub(crate) name: String,
    pub(crate) file_sheet_id: u32,
    pub(crate) rel_id: String,
    pub(crate) state: String,
}

fn read_bytes<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    path: &str,
) -> Option<Vec<u8>> {
    let mut file = archive.by_name(path).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

fn read_text<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    path: &str,
) -> Option<String> {
    String::from_utf8(read_bytes(archive, path)?).ok()
}

fn rels_path(part: &str) -> String {
    let (folder, name) = part.rsplit_once('/').unwrap_or(("", part));
    if folder.is_empty() {
        format!("_rels/{name}.rels")
    } else {
        format!("{folder}/_rels/{name}.rels")
    }
}

fn folder_of(part: &str) -> &str {
    part.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn read_rels<R: Read + std::io::Seek>(archive: &mut zip::ZipArchive<R>, part: &str) -> Vec<Rel> {
    let Some(text) = read_text(archive, &rels_path(part)) else {
        return Vec::new();
    };
    let Ok(document) = xml::parse_document(&text) else {
        return Vec::new();
    };
    let folder = folder_of(part);
    document
        .root
        .elements()
        .filter(|element| element.local() == "Relationship")
        .filter_map(|element| {
            let external = element.get("TargetMode") == Some("External");
            let target = element.get("Target")?;
            Some(Rel {
                id: element.get("Id")?.to_string(),
                kind: element.get("Type")?.to_string(),
                target: if external {
                    target.to_string()
                } else {
                    let unescaped = target.replace("%20", " ");
                    resolve_target(folder, &unescaped)
                },
                external,
            })
        })
        .collect()
}

struct ContentTypes {
    defaults: BTreeMap<String, String>,
    overrides: HashMap<String, String>,
}

impl ContentTypes {
    fn of(&self, path: &str) -> String {
        if let Some(found) = self.overrides.get(&path.to_lowercase()) {
            return found.clone();
        }
        let extension = path
            .rsplit_once('.')
            .map_or("", |(_, ext)| ext)
            .to_lowercase();
        self.defaults
            .get(&extension)
            .cloned()
            .unwrap_or_else(|| "application/octet-stream".to_string())
    }
}

fn read_content_types<R: Read + std::io::Seek>(archive: &mut zip::ZipArchive<R>) -> ContentTypes {
    let mut types = ContentTypes {
        defaults: BTreeMap::new(),
        overrides: HashMap::new(),
    };
    let Some(document) =
        read_text(archive, "[Content_Types].xml").and_then(|text| xml::parse_document(&text).ok())
    else {
        return types;
    };
    for element in document.root.elements() {
        match element.local() {
            "Default" => {
                if let (Some(extension), Some(kind)) =
                    (element.get("Extension"), element.get("ContentType"))
                {
                    types
                        .defaults
                        .insert(extension.to_lowercase(), kind.to_string());
                }
            }
            "Override" => {
                if let (Some(part), Some(kind)) =
                    (element.get("PartName"), element.get("ContentType"))
                {
                    types.overrides.insert(
                        part.trim_start_matches('/').to_lowercase(),
                        kind.to_string(),
                    );
                }
            }
            _ => {}
        }
    }
    types
}

fn prefixes_for(attributes: &[(String, String)], uri: &str) -> Vec<String> {
    attributes
        .iter()
        .filter(|(key, value)| key.starts_with("xmlns:") && value == uri)
        .map(|(key, _)| key["xmlns:".len()..].to_string())
        .collect()
}

fn rename_rel_ids(element: &mut Element, prefixes: &[String], renamed: &HashMap<String, String>) {
    let mut local_prefixes = prefixes.to_vec();
    local_prefixes.extend(prefixes_for(&element.attributes, RELATIONSHIPS));
    for (key, value) in element.attributes.iter_mut() {
        if let Some((prefix, _)) = key.split_once(':') {
            if local_prefixes.iter().any(|known| known == prefix) {
                if let Some(new) = renamed.get(value.as_str()) {
                    *value = new.clone();
                }
            }
        }
    }
    for child in element.elements_mut() {
        rename_rel_ids(child, &local_prefixes, renamed);
    }
}

fn root_attributes(root: &Element) -> Vec<(String, String)> {
    root.attributes
        .iter()
        .filter(|(key, value)| {
            !(key == "xmlns" && value == MAIN) && !(key == "xmlns:r" && value == RELATIONSHIPS)
        })
        .cloned()
        .collect()
}

fn is_reserved(path: &str) -> bool {
    let lower = path.to_lowercase();
    let numbered = |prefix: &str, suffix: &str| {
        lower
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_suffix(suffix))
            .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
    };
    matches!(
        lower.as_str(),
        "[content_types].xml"
            | "_rels/.rels"
            | "docprops/app.xml"
            | "docprops/core.xml"
            | "xl/sharedstrings.xml"
            | "xl/styles.xml"
            | "xl/workbook.xml"
            | "xl/metadata.xml"
            | "xl/theme/theme1.xml"
            | "xl/_rels/workbook.xml.rels"
    ) || numbered("xl/worksheets/sheet", ".xml")
        || numbered("xl/worksheets/_rels/sheet", ".xml.rels")
        || numbered("xl/comments", ".xml")
        || numbered("xl/drawings/vmldrawing", ".vml")
}

struct SheetScan {
    root: Element,
    children: Vec<(String, std::ops::Range<usize>)>,
    rows: Vec<(i32, Attributes)>,
    cols: Vec<(i32, i32, Attributes)>,
}

const ROW_ATTRIBUTES: &[&str] = &[
    "r",
    "spans",
    "s",
    "customFormat",
    "ht",
    "customHeight",
    "hidden",
];
const COL_ATTRIBUTES: &[&str] = &["min", "max", "width", "customWidth", "style", "hidden"];

fn decoded_attributes(
    start: &quick_xml::events::BytesStart,
) -> Result<Vec<(String, String)>, XlsxError> {
    let mut attributes = Vec::new();
    for attribute in start.attributes().with_checks(false) {
        let attribute = attribute.map_err(|error| XlsxError::Xml(error.to_string()))?;
        let key: &str = attribute.key.as_ref();
        let key = key.to_string();
        let value = super::xml::attribute_value_of(&attribute)?.to_string();
        attributes.push((key, value));
    }
    Ok(attributes)
}

fn scan_sheet(text: &str) -> Result<SheetScan, XlsxError> {
    let mut reader = quick_xml::Reader::from_str(text);
    let mut depth = 0usize;
    let mut root = None;
    let mut children = Vec::new();
    let mut child_start = 0usize;
    let mut child_name = String::new();
    let mut in_sheet_data = false;
    let mut in_cols = false;
    let mut rows = Vec::new();
    let mut cols = Vec::new();
    let mut next_row = 1i32;
    loop {
        let before = reader.buffer_position() as usize;
        let event = reader
            .read_event()
            .map_err(|error| XlsxError::Xml(error.to_string()))?;
        let after = reader.buffer_position() as usize;
        match event {
            Event::Eof => break,
            Event::Start(ref start) | Event::Empty(ref start) => {
                let empty = matches!(event, Event::Empty(_));
                let qualified = start.name();
                let name: &str = qualified.as_ref();
                let name = name.to_string();
                let local = xml::local(&name).to_string();
                if depth == 0 {
                    let mut element = Element::new(&name);
                    element.attributes = decoded_attributes(start)?;
                    root = Some(element);
                } else if depth == 1 {
                    child_start = before;
                    child_name = local.clone();
                    in_sheet_data = local == "sheetData";
                    in_cols = local == "cols";
                } else if depth == 2 && in_sheet_data && local == "row" {
                    let attributes = decoded_attributes(start)?;
                    let row = attributes
                        .iter()
                        .find(|(key, _)| key == "r")
                        .and_then(|(_, value)| value.parse::<i32>().ok())
                        .unwrap_or(next_row);
                    next_row = row + 1;
                    let extra: Vec<(String, String)> = attributes
                        .into_iter()
                        .filter(|(key, _)| !ROW_ATTRIBUTES.contains(&key.as_str()))
                        .collect();
                    if !extra.is_empty() {
                        rows.push((row, extra));
                    }
                } else if depth == 2 && in_cols && local == "col" {
                    let attributes = decoded_attributes(start)?;
                    let number = |name: &str| {
                        attributes
                            .iter()
                            .find(|(key, _)| key == name)
                            .and_then(|(_, value)| value.parse::<i32>().ok())
                    };
                    let extra: Vec<(String, String)> = attributes
                        .iter()
                        .filter(|(key, _)| !COL_ATTRIBUTES.contains(&key.as_str()))
                        .cloned()
                        .collect();
                    if let (Some(min), Some(max), false) =
                        (number("min"), number("max"), extra.is_empty())
                    {
                        cols.push((min, max, extra));
                    }
                }
                if empty {
                    if depth == 1 {
                        children.push((child_name.clone(), child_start..after));
                        in_sheet_data = false;
                        in_cols = false;
                    }
                } else {
                    depth += 1;
                }
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if depth == 1 {
                    children.push((child_name.clone(), child_start..after));
                    in_sheet_data = false;
                    in_cols = false;
                }
            }
            _ => {}
        }
    }
    let root = root.ok_or_else(|| XlsxError::Xml("a worksheet has no root".to_string()))?;
    Ok(SheetScan {
        root,
        children,
        rows,
        cols,
    })
}

const SHEET_ELEMENTS_IRONCALC_WRITES: &[&str] = &[
    "dimension",
    "cols",
    "sheetData",
    "mergeCells",
    "conditionalFormatting",
    "hyperlinks",
    "legacyDrawing",
];

const X14_RULES_IRONCALC_READS: &[&str] = &["dataBar", "iconSet", "expression"];

fn without_read_conditional_formats(ext_list: &mut Element) -> bool {
    for ext in ext_list.elements_mut() {
        if !ext
            .elements()
            .any(|child| child.local() == "conditionalFormattings")
        {
            continue;
        }
        for formattings in ext.elements_mut() {
            if formattings.local() != "conditionalFormattings" {
                continue;
            }
            formattings.retain_elements(|formatting| {
                let mut read = false;
                formatting.walk(&mut |element| {
                    if element.local() == "cfRule"
                        && element
                            .get("type")
                            .is_some_and(|kind| X14_RULES_IRONCALC_READS.contains(&kind))
                    {
                        read = true;
                    }
                });
                !read
            });
        }
        ext.retain_elements(|formattings| formattings.elements().next().is_some());
    }
    ext_list.retain_elements(|ext| ext.elements().next().is_some());
    ext_list.elements().next().is_some()
}

fn other_vml_shapes(text: &str) -> (Vec<String>, Vec<(String, String)>) {
    let Ok(document) = xml::parse_document(text) else {
        return (Vec::new(), Vec::new());
    };
    let mut shapes = Vec::new();
    let mut used_types = BTreeSet::new();
    let outer = xml::declarations(&document.root.attributes);
    let carried: Vec<(String, String)> = document
        .root
        .attributes
        .iter()
        .filter(|(key, _)| {
            key.starts_with("xmlns") && !matches!(key.as_str(), "xmlns:v" | "xmlns:o" | "xmlns:x")
        })
        .cloned()
        .collect();
    let destination = written_scope(&[("v", VML), ("o", OFFICE), ("x", EXCEL)], &carried);
    for element in document.root.elements() {
        if element.local() != "shape" {
            continue;
        }
        let mut is_note = false;
        element.walk(&mut |node| {
            if node.local() == "ClientData" && node.get("ObjectType") == Some("Note") {
                is_note = true;
            }
        });
        if is_note {
            continue;
        }
        if let Some(kind) = element.get("type") {
            used_types.insert(kind.trim_start_matches('#').to_string());
        }
        shapes.push(element.in_context(&outer, &destination).to_xml());
    }
    if shapes.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut types = Vec::new();
    for element in document.root.elements() {
        if element.local() == "shapetype"
            && element.get("id").is_some_and(|id| used_types.contains(id))
        {
            types.push(element.in_context(&outer, &destination).to_xml());
        }
    }
    types.extend(shapes);
    let attributes = document
        .root
        .attributes
        .iter()
        .filter(|(key, _)| key.starts_with("xmlns"))
        .cloned()
        .collect();
    (types, attributes)
}

/// The note shapes of a sheet's VML drawing, by the row and column of the
/// cell each one belongs to, both counted from 0 as VML counts them.
pub(crate) type NoteShapes = HashMap<u32, Vec<(i32, i32, String)>>;

fn note_shapes(text: &str) -> Vec<(i32, i32, String)> {
    let Ok(document) = xml::parse_document(text) else {
        return Vec::new();
    };
    let outer = xml::declarations(&document.root.attributes);
    let destination = written_scope(&[("v", VML), ("o", OFFICE), ("x", EXCEL)], &[]);
    let mut found = Vec::new();
    for element in document.root.elements() {
        if element.local() != "shape" {
            continue;
        }
        let mut at = None;
        element.walk(&mut |node| {
            if node.local() == "ClientData" && node.get("ObjectType") == Some("Note") {
                let number = |name: &str| {
                    node.child(name)
                        .and_then(|child| child.text().trim().parse::<i32>().ok())
                };
                if let (Some(row), Some(column)) = (number("Row"), number("Column")) {
                    at = Some((row, column));
                }
            }
        });
        if let Some((row, column)) = at {
            found.push((
                row,
                column,
                element.in_context(&outer, &destination).to_xml(),
            ));
        }
    }
    found
}

/// Each `<comment>` element of a notes part, in order, written so that it
/// reads the same inside a `<comments>` root that declares only the main
/// namespace.
pub(crate) fn comment_elements(text: &str) -> Vec<String> {
    let Ok(document) = xml::parse_document(text) else {
        return Vec::new();
    };
    let outer = xml::declarations(&document.root.attributes);
    let destination = written_scope(&[("", MAIN)], &[]);
    let Some(list) = document.root.child("commentList") else {
        return Vec::new();
    };
    let inside = xml::within(&outer, &list.attributes);
    list.elements()
        .filter(|element| element.local() == "comment")
        .map(|element| element.in_context(&inside, &destination).to_xml())
        .collect()
}

pub(crate) struct CarryInput<'a> {
    pub(crate) listed: &'a [ListedSheet],
    pub(crate) read: &'a [ReadSheet],
    pub(crate) theme: &'a Theme,
}

pub(crate) fn load_carried<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    input: CarryInput,
) -> Result<(Carried, NoteShapes), XlsxError> {
    let mut notes = NoteShapes::new();
    let types = read_content_types(archive);
    let mut consumed: BTreeSet<String> = BTreeSet::new();
    for path in [
        "[Content_Types].xml",
        "_rels/.rels",
        "xl/workbook.xml",
        "xl/_rels/workbook.xml.rels",
        "docProps/core.xml",
        "docProps/app.xml",
    ] {
        consumed.insert(path.to_string());
    }
    let mut text = CarriedText::default();
    let mut binaries = Vec::new();

    for rel in read_rels(archive, "") {
        let kind = rel.kind.rsplit('/').next().unwrap_or("");
        if matches!(
            kind,
            "officeDocument" | "core-properties" | "extended-properties"
        ) {
            continue;
        }
        text.package_rels.push(rel);
    }

    let workbook_rels = read_rels(archive, "xl/workbook.xml");
    let read_ids: BTreeSet<&str> = input
        .listed
        .iter()
        .filter(|listed| {
            workbook_rels.iter().any(|rel| {
                rel.id == listed.rel_id && input.read.iter().any(|read| read.path == rel.target)
            })
        })
        .map(|listed| listed.rel_id.as_str())
        .collect();
    let mut renamed = HashMap::new();
    let mut theme_path = None;
    for rel in &workbook_rels {
        let kind = rel.kind.rsplit('/').next().unwrap_or("");
        match kind {
            "worksheet" if read_ids.contains(rel.id.as_str()) => {
                consumed.insert(rel.target.clone());
                consumed.insert(rels_path(&rel.target));
            }
            "styles" | "sharedStrings" | "calcChain" | "sheetMetadata" => {
                consumed.insert(rel.target.clone());
            }
            "theme" => {
                consumed.insert(rel.target.clone());
                theme_path = Some(rel.target.clone());
            }
            _ => {
                if input.listed.iter().any(|listed| listed.rel_id == rel.id) {
                    continue;
                }
                let new_id = format!("cr{}", renamed.len() + 1);
                renamed.insert(rel.id.clone(), new_id.clone());
                text.workbook.rels.push(Rel {
                    id: new_id,
                    ..rel.clone()
                });
            }
        }
    }

    let mut previous_sheet = None;
    for listed in input.listed {
        let read = workbook_rels
            .iter()
            .find(|rel| rel.id == listed.rel_id)
            .and_then(|rel| input.read.iter().find(|read| read.path == rel.target));
        match read {
            Some(read) => previous_sheet = Some(read.sheet_id),
            None => {
                let Some(rel) = workbook_rels.iter().find(|rel| rel.id == listed.rel_id) else {
                    continue;
                };
                let new_id = format!("cr{}", renamed.len() + 1);
                renamed.insert(rel.id.clone(), new_id.clone());
                text.other_sheets.push(OtherSheet {
                    name: listed.name.clone(),
                    file_sheet_id: listed.file_sheet_id,
                    state: listed.state.clone(),
                    after: previous_sheet,
                    rel: Rel {
                        id: new_id,
                        ..rel.clone()
                    },
                });
            }
        }
    }

    if let Some(workbook_xml) = read_text(archive, "xl/workbook.xml") {
        if let Ok(document) = xml::parse_document(&workbook_xml) {
            let prefixes = prefixes_for(&document.root.attributes, RELATIONSHIPS);
            text.workbook.root_attributes = root_attributes(&document.root);
            let outer = xml::declarations(&document.root.attributes);
            let destination = written_scope(MAIN_SCOPE, &text.workbook.root_attributes);
            for element in document.root.elements() {
                if matches!(element.local(), "sheets" | "definedNames") {
                    continue;
                }
                let mut element = element.in_context(&outer, &destination);
                rename_rel_ids(&mut element, &prefixes, &renamed);
                text.workbook.elements.push(Fragment {
                    name: element.local().to_string(),
                    xml: element.to_xml(),
                });
            }
        }
    }
    let workbook_type = types.of("xl/workbook.xml");
    if workbook_type != ExcelType::Xlsx.main_type() {
        text.workbook.content_type = workbook_type;
    }

    for read in input.read {
        let mut sheet = CarriedSheet {
            sheet_id: read.sheet_id,
            frozen: read.frozen,
            ..Default::default()
        };
        let sheet_rels = read_rels(archive, &read.path);
        let mut renamed_here = HashMap::new();
        let Some(sheet_text) = read_text(archive, &read.path) else {
            continue;
        };
        let scan = scan_sheet(&sheet_text)?;
        let notes_drawing: Option<String> = scan
            .children
            .iter()
            .find(|(name, _)| name == "legacyDrawing")
            .and_then(|(_, range)| xml::parse_element(&sheet_text[range.clone()]).ok())
            .and_then(|element| {
                element
                    .attributes
                    .iter()
                    .find(|(key, _)| key.ends_with(":id"))
                    .map(|(_, value)| value.clone())
            });
        for rel in &sheet_rels {
            let kind = rel.kind.rsplit('/').next().unwrap_or("");
            match kind {
                "hyperlink" | "comments" => {
                    if !rel.external {
                        consumed.insert(rel.target.clone());
                    }
                }
                "vmlDrawing" if notes_drawing.as_deref() == Some(rel.id.as_str()) => {
                    consumed.insert(rel.target.clone());
                    if let Some(vml) = read_text(archive, &rel.target) {
                        notes.insert(read.sheet_id, note_shapes(&vml));
                        let (shapes, attributes) = other_vml_shapes(&vml);
                        sheet.vml_shapes = shapes;
                        sheet.vml_attributes = attributes;
                    }
                    if !sheet.vml_shapes.is_empty() {
                        sheet.vml_rels = read_rels(archive, &rel.target);
                    }
                }
                _ => {
                    let new_id = format!("cr{}", renamed_here.len() + 1);
                    renamed_here.insert(rel.id.clone(), new_id.clone());
                    sheet.rels.push(Rel {
                        id: new_id,
                        ..rel.clone()
                    });
                }
            }
        }
        let prefixes = prefixes_for(&scan.root.attributes, RELATIONSHIPS);
        sheet.root_attributes = root_attributes(&scan.root);
        let outer = xml::declarations(&scan.root.attributes);
        let destination = written_scope(MAIN_SCOPE, &sheet.root_attributes);
        sheet.rows = scan.rows;
        sheet.cols = scan.cols;
        let mut first_view = true;
        for (name, range) in &scan.children {
            if SHEET_ELEMENTS_IRONCALC_WRITES.contains(&name.as_str()) {
                continue;
            }
            let Ok(read) = xml::parse_element(&sheet_text[range.clone()]) else {
                continue;
            };
            let mut element = read.in_context(&outer, &destination);
            rename_rel_ids(&mut element, &prefixes, &renamed_here);
            match name.as_str() {
                "sheetPr" => {
                    element.retain_elements(|child| child.local() != "tabColor");
                    sheet.sheet_pr = Some(element.to_xml());
                }
                "sheetViews" => {
                    let inside = xml::within(&outer, &read.attributes);
                    for view in read.elements() {
                        let mut view = view.in_context(&inside, &destination);
                        rename_rel_ids(&mut view, &prefixes, &renamed_here);
                        if first_view {
                            view.remove("tabSelected");
                            view.remove("showGridLines");
                            sheet.sheet_view = Some(view.to_xml());
                            first_view = false;
                        } else {
                            sheet.other_views.push(view.to_xml());
                        }
                    }
                }
                "extLst" => {
                    if without_read_conditional_formats(&mut element) {
                        sheet.elements.push(Fragment {
                            name: name.clone(),
                            xml: element.to_xml(),
                        });
                    }
                }
                _ => sheet.elements.push(Fragment {
                    name: name.clone(),
                    xml: element.to_xml(),
                }),
            }
        }
        text.sheets.push(sheet);
    }

    if let Some(path) = &theme_path {
        if let Some(xml) = read_text(archive, path) {
            text.theme = Some(CarriedTheme {
                xml,
                read: input.theme.clone(),
            });
        }
    }

    if let Some(styles_path) = workbook_rels
        .iter()
        .find(|rel| rel.kind.ends_with("/styles"))
        .map(|rel| rel.target.clone())
    {
        if let Some(document) =
            read_text(archive, &styles_path).and_then(|text| xml::parse_document(&text).ok())
        {
            let mut styles = CarriedStyles {
                root_attributes: root_attributes(&document.root),
                elements: Vec::new(),
            };
            let outer = xml::declarations(&document.root.attributes);
            let destination = written_scope(&[("", MAIN)], &styles.root_attributes);
            for element in document.root.elements() {
                if matches!(element.local(), "tableStyles" | "colors" | "extLst") {
                    styles.elements.push(Fragment {
                        name: element.local().to_string(),
                        xml: element.in_context(&outer, &destination).to_xml(),
                    });
                }
            }
            text.styles = styles;
        }
    }

    let mut properties = CarriedProperties::default();
    if let Some(document) =
        read_text(archive, "docProps/core.xml").and_then(|text| xml::parse_document(&text).ok())
    {
        let outer = xml::declarations(&document.root.attributes);
        let destination = written_scope(
            &[
                ("cp", CORE),
                ("dc", DUBLIN_CORE),
                ("dcterms", DUBLIN_CORE_TERMS),
                ("dcmitype", DUBLIN_CORE_TYPES),
                ("xsi", SCHEMA_INSTANCE),
            ],
            &[],
        );
        for element in document.root.elements() {
            if matches!(element.local(), "lastModifiedBy" | "modified") {
                continue;
            }
            properties.core.push(Fragment {
                name: element.name.clone(),
                xml: element.in_context(&outer, &destination).to_xml(),
            });
        }
    }
    if let Some(document) =
        read_text(archive, "docProps/app.xml").and_then(|text| xml::parse_document(&text).ok())
    {
        let outer = xml::declarations(&document.root.attributes);
        let destination = written_scope(&[("", EXTENDED), ("vt", VARIANT_TYPES)], &[]);
        for element in document.root.elements() {
            if matches!(
                element.local(),
                "Application" | "AppVersion" | "TitlesOfParts" | "HeadingPairs"
            ) {
                continue;
            }
            properties.app.push(Fragment {
                name: element.local().to_string(),
                xml: element.in_context(&outer, &destination).to_xml(),
            });
        }
    }
    text.properties = properties;

    let names: Vec<String> = (0..archive.len())
        .filter_map(|index| {
            let file = archive.by_index_raw(index).ok()?;
            (!file.is_dir()).then(|| file.name().unwrap_or_default().to_string())
        })
        .collect();
    let mut moved: HashMap<String, String> = HashMap::new();
    for path in &names {
        if consumed.contains(path) || path.ends_with(".rels") {
            continue;
        }
        if path.to_lowercase().ends_with("calcchain.xml") {
            continue;
        }
        let mut new_path = path.clone();
        if is_reserved(path) {
            let base = path.rsplit('/').next().unwrap_or(path);
            new_path = format!("xl/carried/{}-{base}", moved.len() + 1);
            moved.insert(path.clone(), new_path.clone());
        }
        let content_type = types.of(path);
        let rels = read_rels(archive, path);
        let Some(bytes) = read_bytes(archive, path) else {
            continue;
        };
        let media_type = content_type
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let is_xml = media_type.ends_with("xml")
            || path.to_lowercase().ends_with(".xml")
            || path.to_lowercase().ends_with(".vml");
        match (is_xml, String::from_utf8(bytes)) {
            (true, Ok(xml)) => text.parts.push(TextPart {
                path: new_path,
                content_type,
                xml,
                rels,
            }),
            (_, Ok(xml)) => binaries.push(BinaryPart {
                path: new_path,
                content_type,
                bytes: xml.into_bytes(),
                rels,
            }),
            (_, Err(error)) => binaries.push(BinaryPart {
                path: new_path,
                content_type,
                bytes: error.into_bytes(),
                rels,
            }),
        }
    }
    for (extension, kind) in &types.defaults {
        if !matches!(extension.as_str(), "rels" | "xml" | "vml") {
            text.defaults.push((extension.clone(), kind.clone()));
        }
    }
    if !moved.is_empty() {
        let fix = |rels: &mut Vec<Rel>| {
            for rel in rels.iter_mut() {
                if let Some(new) = moved.get(&rel.target) {
                    rel.target = new.clone();
                }
            }
        };
        fix(&mut text.package_rels);
        fix(&mut text.workbook.rels);
        for sheet in &mut text.sheets {
            fix(&mut sheet.rels);
        }
        for sheet in &mut text.other_sheets {
            if let Some(new) = moved.get(&sheet.rel.target) {
                sheet.rel.target = new.clone();
            }
        }
        for part in &mut text.parts {
            fix(&mut part.rels);
        }
        for part in &mut binaries {
            fix(&mut part.rels);
        }
    }
    Ok((
        Carried {
            text: Box::new(text),
            binaries,
        },
        notes,
    ))
}
