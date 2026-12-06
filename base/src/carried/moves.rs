//! Moving the references of carried parts when rows, columns or sheets
//! change, and dropping what can no longer be moved.
//!
//! Each kind of carried piece has its own rule, listed in `KINDS`:
//!
//! | piece | references | dropped when |
//! |---|---|---|
//! | data validation | `sqref`, `formula1`, `formula2`, `xm:sqref`, `xm:f` | all its cells, or a cell its formula reads, are deleted |
//! | filter | `autoFilter@ref`, `filterColumn@colId` | its whole range is deleted |
//! | sort state | `sortState@ref`, `sortCondition@ref` | its range is deleted |
//! | protected range | `protectedRange@sqref` | all its cells are deleted |
//! | page break | `brk@id` | its row or column is deleted |
//! | ignored errors | `ignoredError@sqref` | all its cells are deleted |
//! | Excel 2010 conditional format | `xm:sqref`, `xm:f` | its cells, or a cell its formula reads, are deleted |
//! | sparkline | `xm:sqref`, `xm:f` | its cell or its data is deleted |
//! | sheet view | `pane@topLeftCell`, `selection@activeCell`, `selection@sqref` | never: a deleted cell is left out |
//! | outline level | the row or column | its row or column is deleted |
//! | picture, shape, chart frame | `xdr:from`, `xdr:to` | every cell under it is deleted |
//! | form control | `anchor`, `x:Anchor`, `fmlaLink`, `fmlaRange` | every cell under it is deleted; a link to deleted cells is cut |
//! | chart | `c:f` | a cell it charts is deleted |
//! | pivot cache | `worksheetSource@ref`, `@sheet` | its source is deleted |
//! | pivot table | `location@ref` | its cells are deleted, or lines are inserted or deleted inside it |
//! | threaded comment | `threadedComment@ref` | its cell is deleted |
//! | XML-mapped cell | `singleXmlCell@r` | its cell is deleted |
//! | custom XML binding | a `binding` element's `ref`, `range` or `cell` that names cells, with its `sheet` when it has one, as attributes or child elements; a binding naming no cells is left as read | its cells or its sheet are deleted: the binding goes and the rest of its part stays; in a part with a DTD the binding keeps its element with those fields empty, or loses those fields, or goes, whichever first keeps the part valid against its DTD, and the part goes when none does |
//!
//! After a drop, whatever depended on the dropped piece goes too (`prune`):
//! the frame of a dropped chart, the pivot tables of a dropped cache, the
//! slicers of a dropped pivot table.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::dtd;
use super::refs::{self, same_sheet, Shift};
use super::xml::{self, Element, Node};
use super::{CarriedText, Dropped, Rel, TextPart};

pub const DRAWING: &str = "application/vnd.openxmlformats-officedocument.drawing+xml";
pub const CHART: &str = "application/vnd.openxmlformats-officedocument.drawingml.chart+xml";
pub const CHART_EX: &str = "application/vnd.ms-office.chartex+xml";
pub const PIVOT_CACHE: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.pivotCacheDefinition+xml";
pub const PIVOT_TABLE: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.pivotTable+xml";
pub const THREADED_COMMENTS: &str = "application/vnd.ms-excel.threadedcomments+xml";
pub const CONTROL_PROPERTIES: &str = "application/vnd.ms-excel.controlproperties+xml";
pub const SLICER: &str = "application/vnd.ms-excel.slicer+xml";
pub const SLICER_CACHE: &str = "application/vnd.ms-excel.slicerCache+xml";
pub const TABLE: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml";
pub const TABLE_SINGLE_CELLS: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.tableSingleCells+xml";
pub const CUSTOM_XML_PROPERTIES: &str =
    "application/vnd.openxmlformats-officedocument.customXmlProperties+xml";
pub const CHARTSHEET: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.chartsheet+xml";

/// The kinds of carried piece, as the notices name them.
pub const KINDS: &[&str] = &[
    "data validation",
    "filter",
    "sort state",
    "protected range",
    "page break",
    "ignored errors",
    "Excel 2010 conditional format",
    "sparkline",
    "sheet view",
    "outline level",
    "picture or shape",
    "form control",
    "chart",
    "pivot cache",
    "pivot table",
    "threaded comment",
    "XML-mapped cell",
    "custom XML binding",
];

/// Elements that are dropped whole when a reference in them is lost.
fn unit_name(local: &str) -> Option<&'static str> {
    Some(match local {
        "dataValidation" => "a data validation rule",
        "conditionalFormatting" => "an Excel 2010 conditional format",
        "sparkline" => "a sparkline",
        "sparklineGroup" => "a group of sparklines",
        "protectedRange" => "a protected range",
        "ignoredError" => "a rule that hides error marks",
        "autoFilter" => "a filter",
        "sortState" => "a sort state",
        "sortCondition" => "a sort condition",
        "brk" => "a page break",
        "control" | "AlternateContent" => "a form control",
        "oleObject" => "an embedded object",
        "selection" => "",
        _ => return None,
    })
}

/// Containers that are dropped when the last element in them goes.
fn empties_with_children(local: &str) -> bool {
    matches!(
        local,
        "dataValidations"
            | "protectedRanges"
            | "ignoredErrors"
            | "rowBreaks"
            | "colBreaks"
            | "conditionalFormattings"
            | "sparklineGroups"
            | "sparklines"
            | "ext"
            | "extLst"
            | "controls"
            | "oleObjects"
            | "sortState"
            | "pivotCaches"
            | "tableParts"
            | "slicerList"
            | "slicerCaches"
            | "timelineCacheRefs"
            | "timelineRefs"
    )
}

struct Context<'a> {
    shift: &'a Shift<'a>,
    owner: &'a str,
    dropped: Vec<Dropped>,
    row_breaks: bool,
    emptied: bool,
}

impl Context<'_> {
    fn drop(&mut self, what: &str, why: &str) {
        if what.is_empty() {
            return;
        }
        self.dropped.push(Dropped {
            sheet: Some(self.owner.to_string()),
            what: what.to_string(),
            why: why.to_string(),
        });
    }

    fn why(&self) -> &'static str {
        match self.shift {
            Shift::DeleteSheet { .. } => "a sheet it read was deleted",
            Shift::Rows { .. } | Shift::RowMove { .. } => "the rows it pointed at were deleted",
            _ => "the columns it pointed at were deleted",
        }
    }
}

/// Moves the references in one element of a worksheet, and the elements in
/// it. Returns false when the element itself has to go.
fn move_sheet_element(element: &mut Element, context: &mut Context) -> bool {
    let local = element.local().to_string();
    let mut lost = false;
    let mut unlinked = false;
    let shift = context.shift;
    let owner = context.owner;
    for (key, value) in element.attributes.iter_mut() {
        match xml::local(key) {
            "sqref" => {
                let moved = refs::sqref_text(shift, owner, value);
                if moved.is_empty() {
                    lost = true;
                } else {
                    *value = moved;
                }
            }
            "ref" => match refs::range_text(shift, owner, value) {
                Some(moved) => *value = moved,
                None => lost = true,
            },
            "fmlaLink" | "fmlaRange" | "fmlaTxbx" | "fmlaGroup" => {
                let moved = refs::formula(shift, Some(owner), value);
                if moved.lost {
                    value.clear();
                    unlinked = true;
                    context.dropped.push(Dropped {
                        sheet: Some(owner.to_string()),
                        what: "the link of a form control".to_string(),
                        why: "the cells it was linked to were deleted".to_string(),
                    });
                } else {
                    *value = moved.text;
                }
            }
            _ => {}
        }
    }
    if unlinked {
        element
            .attributes
            .retain(|(key, value)| !(value.is_empty() && xml::local(key).starts_with("fmla")));
    }
    for name in ["activeCell", "topLeftCell"] {
        if let Some(value) = element.get(name).map(str::to_string) {
            match refs::range_text(shift, owner, &value) {
                Some(moved) => element.set(name, &moved),
                None => {
                    let first_selected = element
                        .get("sqref")
                        .and_then(|sqref| sqref.split_whitespace().next())
                        .and_then(|range| range.split(':').next())
                        .map(str::to_string);
                    match first_selected {
                        Some(cell) if name == "activeCell" && !lost => element.set(name, &cell),
                        _ => element.remove(name),
                    }
                }
            }
        }
    }
    if local == "brk" {
        if let Some(id) = element.get("id").and_then(|id| id.parse::<i32>().ok()) {
            let moved = match shift {
                Shift::Rows { .. } | Shift::RowMove { .. } if context.row_breaks => {
                    refs::cell(shift, owner, id, 1).map(|(row, _)| row)
                }
                Shift::Columns { .. } | Shift::ColumnMove { .. } if !context.row_breaks => {
                    refs::cell(shift, owner, 1, id).map(|(_, column)| column)
                }
                _ => Some(id),
            };
            match moved {
                Some(moved) => element.set("id", &moved.to_string()),
                None => return false,
            }
        }
    }
    if local == "autoFilter" && !lost {
        move_filter_columns(element, context);
    }
    if matches!(local.as_str(), "formula" | "formula1" | "formula2" | "f") {
        let text = element.text();
        let moved = refs::formula(shift, Some(owner), &text);
        if moved.lost {
            return false;
        }
        if moved.text != text {
            element.set_text(&moved.text);
        }
    }
    if local == "sqref" {
        let text = element.text();
        let moved = refs::sqref_text(shift, owner, &text);
        if moved.is_empty() {
            return false;
        }
        if moved != text {
            element.set_text(&moved);
        }
    }
    if matches!(local.as_str(), "from" | "to") && element.child("col").is_some() {
        return true;
    }
    if local == "anchor" && element.child("from").is_some() {
        if !move_two_cells(element, shift, owner, "twoCell") {
            return false;
        }
        return true;
    }
    if lost {
        return false;
    }
    let mut child_lost = Vec::new();
    let previous = context.row_breaks;
    if local == "rowBreaks" || local == "colBreaks" {
        context.row_breaks = local == "rowBreaks";
    }
    element.children.retain_mut(|node| {
        let Node::Element(child) = node else {
            return true;
        };
        context.emptied = false;
        if move_sheet_element(child, context) {
            return true;
        }
        if !context.emptied {
            child_lost.push(child.local().to_string());
        }
        context.emptied = false;
        false
    });
    context.row_breaks = previous;
    for name in child_lost {
        match unit_name(&name) {
            Some(what) => {
                let why = context.why();
                context.drop(what, why);
            }
            None => return false,
        }
    }
    let emptied = (empties_with_children(&local) && element.elements().next().is_none())
        || (local == "sparklineGroup" && element.child("sparklines").is_none())
        || (local == "Choice" && element.elements().next().is_none())
        || (local == "AlternateContent" && element.child("Choice").is_none());
    if emptied {
        context.emptied = true;
        return false;
    }
    if element.get("count").is_some() {
        let count = element.elements().count();
        element.set("count", &count.to_string());
    }
    if element.get("manualBreakCount").is_some() {
        let count = element
            .elements()
            .filter(|child| child.get("man") == Some("1"))
            .count();
        element.set("manualBreakCount", &count.to_string());
    }
    true
}

/// The filter buttons of an `autoFilter` are numbered from its first column,
/// so they move when columns are inserted or deleted inside it.
fn move_filter_columns(element: &mut Element, context: &mut Context) {
    let Some(range) = element.get("ref").and_then(refs::parse_area) else {
        return;
    };
    if !matches!(
        context.shift,
        Shift::Columns { .. } | Shift::ColumnMove { .. }
    ) || !context.shift.moves_cells_of(context.owner)
    {
        return;
    }
    let shift = context.shift;
    let owner = context.owner;
    let new_first = refs::area(shift, owner, range).map(|moved| moved.1);
    let mut kept = Vec::new();
    for node in std::mem::take(&mut element.children) {
        match node {
            Node::Element(mut child) if child.local() == "filterColumn" => {
                let Some(id) = child.get("colId").and_then(|id| id.parse::<i32>().ok()) else {
                    kept.push(Node::Element(child));
                    continue;
                };
                let column = range.1 + id;
                if let (Some((_, moved)), Some(new_first)) =
                    (refs::cell(shift, owner, range.0, column), new_first)
                {
                    child.set("colId", &(moved - new_first).to_string());
                    kept.push(Node::Element(child));
                }
            }
            other => kept.push(other),
        }
    }
    element.children = kept;
}

fn position(element: &Element) -> Option<(i32, i64, i32, i64)> {
    let number = |name: &str| -> Option<i64> { element.child(name)?.text().trim().parse().ok() };
    Some((
        i32::try_from(number("col")?).ok()?,
        number("colOff").unwrap_or(0),
        i32::try_from(number("row")?).ok()?,
        number("rowOff").unwrap_or(0),
    ))
}

fn set_position(element: &mut Element, column: i32, column_offset: i64, row: i32, row_offset: i64) {
    for (name, value) in [
        ("col", column.to_string()),
        ("colOff", column_offset.to_string()),
        ("row", row.to_string()),
        ("rowOff", row_offset.to_string()),
    ] {
        if let Some(child) = element.child_mut(name) {
            child.set_text(&value);
        }
    }
}

/// Moves an anchor with `from` and `to` cells, counted from 0. `edit_as`
/// says how the object follows its cells: `twoCell` moves and sizes with
/// them, `oneCell` moves with its first cell, `absolute` stays. Returns false
/// when every cell under the object is deleted.
fn move_two_cells(element: &mut Element, shift: &Shift, owner: &str, edit_as: &str) -> bool {
    if edit_as == "absolute" || !shift.moves_cells_of(owner) {
        return true;
    }
    let Some(from) = element.child("from").and_then(position) else {
        return true;
    };
    let to = element.child("to").and_then(position);
    let (from_column, from_column_offset, from_row, from_row_offset) = from;
    let (first_row, first_column) = (from_row + 1, from_column + 1);
    match to {
        Some((to_column, to_column_offset, to_row, to_row_offset)) if edit_as == "twoCell" => {
            let last_row = to_row + 1;
            let last_column = to_column + 1;
            let Some((r1, c1, r2, c2)) = refs::area(
                shift,
                owner,
                (first_row, first_column, last_row, last_column),
            ) else {
                return false;
            };
            let first_kept = refs::cell(shift, owner, first_row, first_column).is_some();
            let last_kept = refs::cell(shift, owner, last_row, last_column).is_some();
            let (r1_offset, c1_offset) = if first_kept {
                (from_row_offset, from_column_offset)
            } else {
                (0, 0)
            };
            let (r2, c2, r2_offset, c2_offset) = if last_kept {
                (r2, c2, to_row_offset, to_column_offset)
            } else {
                match shift {
                    Shift::Rows { .. } => (r2 + 1, c2, 0, to_column_offset),
                    _ => (r2, c2 + 1, to_row_offset, 0),
                }
            };
            if let Some(child) = element.child_mut("from") {
                set_position(child, c1 - 1, c1_offset, r1 - 1, r1_offset);
            }
            if let Some(child) = element.child_mut("to") {
                set_position(child, c2 - 1, c2_offset, r2 - 1, r2_offset);
            }
            true
        }
        _ => {
            let (row, column, row_offset, column_offset) =
                match refs::cell(shift, owner, first_row, first_column) {
                    Some((row, column)) => (row, column, from_row_offset, from_column_offset),
                    None => match *shift {
                        Shift::Rows { at, .. } => (at, first_column, 0, from_column_offset),
                        Shift::Columns { at, .. } => (first_row, at, from_row_offset, 0),
                        _ => (first_row, first_column, from_row_offset, from_column_offset),
                    },
                };
            let (row_delta, column_delta) = (row - first_row, column - first_column);
            if let Some(child) = element.child_mut("from") {
                set_position(child, column - 1, column_offset, row - 1, row_offset);
            }
            if let Some((to_column, to_column_offset, to_row, to_row_offset)) = to {
                if let Some(child) = element.child_mut("to") {
                    set_position(
                        child,
                        to_column + column_delta,
                        to_column_offset,
                        to_row + row_delta,
                        to_row_offset,
                    );
                }
            }
            true
        }
    }
}

/// The relationship ids an element and its descendants use, in any
/// attribute whose name ends in `id` or `embed` or `link` and holds one.
fn rel_ids(element: &Element, ids: &BTreeSet<String>) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    element.walk(&mut |node| {
        for (key, value) in &node.attributes {
            if key.contains(':') && ids.contains(value) {
                found.insert(value.clone());
            }
        }
    });
    found
}

fn drawing_anchor_what(anchor: &Element) -> &'static str {
    let mut what = "a picture or shape";
    anchor.walk(&mut |node| match node.local() {
        "chart" => what = "a chart",
        "slicer" => what = "a slicer",
        "timeslicer" => what = "a timeline",
        "pic" => what = "a picture",
        _ => {}
    });
    what
}

/// Moves the anchors of a drawing on `owner`. Returns what it dropped.
fn move_drawing(root: &mut Element, shift: &Shift, owner: &str) -> Vec<Dropped> {
    let mut dropped = Vec::new();
    let why = match shift {
        Shift::Rows { .. } | Shift::RowMove { .. } => "every row under it was deleted",
        _ => "every column under it was deleted",
    };
    root.retain_elements(|anchor| {
        let edit_as = match anchor.local() {
            "twoCellAnchor" => anchor.get("editAs").unwrap_or("twoCell").to_string(),
            "oneCellAnchor" => "oneCell".to_string(),
            _ => return true,
        };
        if move_two_cells(anchor, shift, owner, &edit_as) {
            return true;
        }
        dropped.push(Dropped {
            sheet: Some(owner.to_string()),
            what: drawing_anchor_what(anchor).to_string(),
            why: why.to_string(),
        });
        false
    });
    dropped
}

/// Moves the anchor of a VML shape, `x:Anchor`, which lists the left
/// column, its offset, the top row, its offset, the right column, its offset,
/// the bottom row and its offset, counted from 0. Returns false when every
/// cell under it is deleted.
fn move_vml_shape(shape: &mut Element, shift: &Shift, owner: &str) -> bool {
    let mut keep = true;
    shape.walk_mut(&mut |element| {
        if !keep {
            return;
        }
        match element.local() {
            "Anchor" => {
                let numbers: Vec<i64> = element
                    .text()
                    .split(',')
                    .filter_map(|part| part.trim().parse().ok())
                    .collect();
                if numbers.len() != 8 {
                    return;
                }
                let mut anchor = Element::new("anchor");
                let mut from = Element::new("from");
                let mut to = Element::new("to");
                for (target, values) in [(&mut from, &numbers[0..4]), (&mut to, &numbers[4..8])] {
                    for (name, value) in [
                        ("col", values[0]),
                        ("colOff", values[1]),
                        ("row", values[2]),
                        ("rowOff", values[3]),
                    ] {
                        let mut child = Element::new(name);
                        child.set_text(&value.to_string());
                        target.children.push(Node::Element(child));
                    }
                }
                anchor.children.push(Node::Element(from));
                anchor.children.push(Node::Element(to));
                if !move_two_cells(&mut anchor, shift, owner, "twoCell") {
                    keep = false;
                    return;
                }
                let read = |name: &str| position(anchor.child(name)?);
                if let (Some(from), Some(to)) = (read("from"), read("to")) {
                    element.set_text(&format!(
                        "{}, {}, {}, {}, {}, {}, {}, {}",
                        from.0, from.1, from.2, from.3, to.0, to.1, to.2, to.3
                    ));
                }
            }
            "FmlaLink" | "FmlaRange" | "FmlaTxbx" | "FmlaGroup" | "FmlaMacro" => {
                let text = element.text();
                let moved = refs::formula(shift, Some(owner), &text);
                if moved.lost {
                    element.set_text("");
                } else if moved.text != text {
                    element.set_text(&moved.text);
                }
            }
            _ => {}
        }
    });
    keep
}

fn reserialize(text: &mut String, root: &Element) {
    let mut document = match xml::parse_document(text) {
        Ok(document) => document,
        Err(_) => return,
    };
    document.root = root.clone();
    *text = document.to_xml();
}

fn owners(carried: &CarriedText, names: &BTreeMap<u32, String>) -> HashMap<String, String> {
    let mut owners = HashMap::new();
    for sheet in &carried.sheets {
        let Some(name) = names.get(&sheet.sheet_id) else {
            continue;
        };
        let mut queue: Vec<String> = sheet
            .rels
            .iter()
            .filter(|rel| !rel.external)
            .map(|rel| rel.target.clone())
            .collect();
        while let Some(path) = queue.pop() {
            if owners.contains_key(&path) {
                continue;
            }
            owners.insert(path.clone(), name.clone());
            if let Some(part) = carried.parts.iter().find(|part| part.path == path) {
                if part.content_type == DRAWING {
                    queue.extend(
                        part.rels
                            .iter()
                            .filter(|rel| !rel.external)
                            .map(|rel| rel.target.clone()),
                    );
                }
            }
        }
    }
    owners
}

impl CarriedText {
    /// Moves every carried reference for `shift`, drops what can no longer
    /// be moved, and records what it dropped. `names` gives the name of each
    /// worksheet by `sheet_id` as it was before the edit.
    pub fn shift(&mut self, shift: &Shift, names: &BTreeMap<u32, String>) -> Vec<Dropped> {
        let owned_before = owners(self, names);
        if let Shift::DeleteSheet { name } = shift {
            let gone: Vec<u32> = names
                .iter()
                .filter(|(_, sheet)| same_sheet(sheet, name))
                .map(|(id, _)| *id)
                .collect();
            self.sheets.retain(|sheet| !gone.contains(&sheet.sheet_id));
        }
        if self.is_bare() {
            return Vec::new();
        }
        let mut dropped = Vec::new();
        let owners = owners(self, names);
        for sheet in &mut self.sheets {
            let Some(owner) = names.get(&sheet.sheet_id) else {
                continue;
            };
            let mut context = Context {
                shift,
                owner,
                dropped: Vec::new(),
                row_breaks: false,
                emptied: false,
            };
            let modern_controls = sheet
                .elements
                .iter()
                .any(|fragment| fragment.name == "controls" || fragment.xml.contains("<controls"));
            let mut kept = Vec::new();
            for mut fragment in std::mem::take(&mut sheet.elements) {
                let Ok(mut element) = xml::parse_element(&fragment.xml) else {
                    kept.push(fragment);
                    continue;
                };
                let before = element.clone();
                context.emptied = false;
                if move_sheet_element(&mut element, &mut context) {
                    if element != before {
                        fragment.xml = element.to_xml();
                    }
                    kept.push(fragment);
                } else if let (Some(what), false) = (unit_name(&fragment.name), context.emptied) {
                    let why = context.why();
                    context.drop(what, why);
                }
                context.emptied = false;
            }
            sheet.elements = kept;
            for view in sheet
                .sheet_view
                .iter_mut()
                .chain(sheet.other_views.iter_mut())
            {
                if let Ok(mut element) = xml::parse_element(view) {
                    let before = element.clone();
                    move_sheet_element(&mut element, &mut context);
                    if element != before {
                        *view = element.to_xml();
                    }
                }
            }
            let mut legacy_dropped = 0;
            sheet.vml_shapes.retain_mut(|shape| {
                let Ok(mut element) = xml::parse_element(shape) else {
                    return true;
                };
                let before = element.clone();
                if !move_vml_shape(&mut element, shift, owner) {
                    legacy_dropped += 1;
                    return false;
                }
                if element != before {
                    *shape = element.to_xml();
                }
                true
            });
            if legacy_dropped > 0 && !modern_controls {
                for _ in 0..legacy_dropped {
                    context.dropped.push(Dropped {
                        sheet: Some(owner.clone()),
                        what: "a form control".to_string(),
                        why: "every cell under it was deleted".to_string(),
                    });
                }
            }
            let used: String = sheet
                .elements
                .iter()
                .map(|fragment| fragment.xml.as_str())
                .collect();
            sheet.rels.retain(|rel| {
                !rel.kind.ends_with("/ctrlProp") || used.contains(&format!("\"{}\"", rel.id))
            });
            if shift.moves_cells_of(owner) {
                sheet.rows = std::mem::take(&mut sheet.rows)
                    .into_iter()
                    .filter_map(|(row, attributes)| {
                        Some((refs::cell(shift, owner, row, 1)?.0, attributes))
                    })
                    .collect();
                sheet.rows.sort_by_key(|(row, _)| *row);
                sheet.cols = std::mem::take(&mut sheet.cols)
                    .into_iter()
                    .filter_map(|(first, last, attributes)| match shift {
                        Shift::Columns { .. } | Shift::ColumnMove { .. } => {
                            let (_, c1, _, c2) = refs::area(shift, owner, (1, first, 1, last))?;
                            Some((c1, c2, attributes))
                        }
                        _ => Some((first, last, attributes)),
                    })
                    .collect();
            }
            dropped.extend(context.dropped);
        }
        let mut targeted: BTreeSet<String> = BTreeSet::new();
        for rel in self
            .package_rels
            .iter()
            .chain(&self.workbook.rels)
            .chain(self.sheets.iter().flat_map(|sheet| sheet.rels.iter()))
            .chain(self.parts.iter().flat_map(|part| part.rels.iter()))
            .chain(self.other_sheets.iter().map(|sheet| &sheet.rel))
        {
            if !rel.external {
                targeted.insert(rel.target.clone());
            }
        }
        let mut gone_parts = BTreeSet::new();
        for part in &mut self.parts {
            if !targeted.contains(&part.path) {
                continue;
            }
            let on_deleted_sheet = match shift {
                Shift::DeleteSheet { name } => owned_before
                    .get(&part.path)
                    .is_some_and(|owner| same_sheet(owner, name)),
                _ => false,
            };
            if on_deleted_sheet {
                continue;
            }
            let owner = owners.get(&part.path).map(String::as_str);
            let Ok(mut document) = xml::parse_document(&part.xml) else {
                continue;
            };
            let before = document.root.clone();
            let content_type = part.content_type.as_str();
            match content_type {
                DRAWING => {
                    if let Some(owner) = owner {
                        dropped.extend(move_drawing(&mut document.root, shift, owner));
                    }
                }
                CHART | CHART_EX => {
                    let mut lost = false;
                    document.root.walk_mut(&mut |element| {
                        if element.local() == "f" {
                            let text = element.text();
                            let moved = refs::formula(shift, None, &text);
                            lost |= moved.lost;
                            if moved.text != text {
                                element.set_text(&moved.text);
                            }
                        }
                    });
                    if lost {
                        gone_parts.insert(part.path.clone());
                        dropped.push(Dropped {
                            sheet: owner.map(str::to_string),
                            what: "a chart".to_string(),
                            why: "cells it charted were deleted".to_string(),
                        });
                        continue;
                    }
                }
                PIVOT_CACHE => {
                    let mut lost = false;
                    document.root.walk_mut(&mut |element| {
                        if element.local() != "worksheetSource" {
                            return;
                        }
                        let Some(sheet) = element.get("sheet").map(str::to_string) else {
                            return;
                        };
                        match refs::sheet_name(shift, &sheet) {
                            None => lost = true,
                            Some(renamed) => {
                                if let Some(range) = element.get("ref").map(str::to_string) {
                                    match refs::range_text(shift, &sheet, &range) {
                                        Some(moved) => element.set("ref", &moved),
                                        None => lost = true,
                                    }
                                }
                                if renamed != sheet {
                                    element.set("sheet", &renamed);
                                }
                            }
                        }
                    });
                    if lost {
                        gone_parts.insert(part.path.clone());
                        continue;
                    }
                }
                PIVOT_TABLE => {
                    if let Some(owner) = owner {
                        if pivot_location_lost(&mut document.root, shift, owner) {
                            gone_parts.insert(part.path.clone());
                            let name = document.root.get("name").unwrap_or("").to_string();
                            dropped.push(Dropped {
                                sheet: Some(owner.to_string()),
                                what: if name.is_empty() {
                                    "a pivot table".to_string()
                                } else {
                                    format!("the pivot table {name}")
                                },
                                why: "lines were inserted or deleted inside it".to_string(),
                            });
                            continue;
                        }
                    }
                }
                THREADED_COMMENTS => {
                    if let Some(owner) = owner {
                        let mut gone_ids = BTreeSet::new();
                        for comment in document.root.elements_mut() {
                            let Some(cell) = comment.get("ref").map(str::to_string) else {
                                continue;
                            };
                            match refs::range_text(shift, owner, &cell) {
                                Some(moved) => comment.set("ref", &moved),
                                None => {
                                    if let Some(id) = comment.get("id") {
                                        gone_ids.insert(id.to_string());
                                    }
                                }
                            }
                        }
                        let count = gone_ids.len();
                        document.root.retain_elements(|comment| {
                            let id = comment.get("id").unwrap_or("");
                            let parent = comment.get("parentId").unwrap_or("");
                            !gone_ids.contains(id) && !gone_ids.contains(parent)
                        });
                        if count > 0 {
                            dropped.push(Dropped {
                                sheet: Some(owner.to_string()),
                                what: if count == 1 {
                                    "a threaded comment".to_string()
                                } else {
                                    format!("{count} threaded comments")
                                },
                                why: "the cells they were on were deleted".to_string(),
                            });
                        }
                    }
                }
                CONTROL_PROPERTIES => {
                    if let Some(owner) = owner {
                        let mut context = Context {
                            shift,
                            owner,
                            dropped: Vec::new(),
                            row_breaks: false,
                            emptied: false,
                        };
                        move_sheet_element(&mut document.root, &mut context);
                        dropped.extend(context.dropped);
                    }
                }
                TABLE_SINGLE_CELLS => {
                    if let Some(owner) = owner {
                        let mut lost = 0;
                        document.root.retain_elements(|cell| {
                            let Some(at) = cell.get("r").map(str::to_string) else {
                                return true;
                            };
                            match refs::range_text(shift, owner, &at) {
                                Some(moved) => {
                                    cell.set("r", &moved);
                                    true
                                }
                                None => {
                                    lost += 1;
                                    false
                                }
                            }
                        });
                        if lost > 0 {
                            dropped.push(Dropped {
                                sheet: Some(owner.to_string()),
                                what: if lost == 1 {
                                    "an XML-mapped cell".to_string()
                                } else {
                                    format!("{lost} XML-mapped cells")
                                },
                                why: "the cells they were on were deleted".to_string(),
                            });
                        }
                        if document.root.elements().next().is_none() {
                            gone_parts.insert(part.path.clone());
                            continue;
                        }
                    }
                }
                _ if is_custom_xml_item(&part.path, content_type) => {
                    let mut lost = 0;
                    let mut unfollowed = 0;
                    let unmoved = bindings_through_entities(&document.root);
                    let typed = document
                        .before
                        .iter()
                        .any(|node| matches!(node, Node::Doctype(_)));
                    let root_gone = !typed
                        && document.root.local() == "binding"
                        && rebind(&mut document.root, shift) == Rebound::Gone;
                    if typed {
                        match typed_unbound(&document, shift) {
                            Some(unbound) => {
                                document = unbound.document;
                                lost += unbound.gone;
                                unfollowed += unbound.unfollowed;
                            }
                            None => {
                                dropped.push(Dropped {
                                    sheet: None,
                                    what: "a custom XML item".to_string(),
                                    why: "it could not stay valid against its DTD once the cells it binds moved or were deleted".to_string(),
                                });
                                gone_parts.insert(part.path.clone());
                                continue;
                            }
                        }
                    } else if root_gone {
                        lost += 1;
                        document.root = bare_root(&document.root);
                    } else {
                        unbind(&mut document.root, shift, &mut lost);
                    }
                    for _ in 0..lost {
                        dropped.push(Dropped {
                            sheet: None,
                            what: "a custom XML binding".to_string(),
                            why: "the cells or the sheet it binds were deleted".to_string(),
                        });
                    }
                    for _ in 0..unfollowed {
                        dropped.push(Dropped {
                            sheet: None,
                            what: "a custom XML binding".to_string(),
                            why: "its DTD does not allow the cells it moved to, so it no longer names cells".to_string(),
                        });
                    }
                    for _ in 0..unmoved {
                        dropped.push(Dropped {
                            sheet: None,
                            what: "a custom XML binding".to_string(),
                            why: "an entity reference writes its cells or sheet, so it was kept as written and may no longer name the cells it bound".to_string(),
                        });
                    }
                    if lost + unfollowed > 0 && holds_nothing(&document) {
                        gone_parts.insert(part.path.clone());
                        continue;
                    }
                }
                _ => continue,
            }
            if document.root != before {
                reserialize(&mut part.xml, &document.root);
            }
        }
        if !gone_parts.is_empty() {
            self.parts.retain(|part| !gone_parts.contains(&part.path));
        }
        dropped.extend(self.prune());
        let dropped = folded(dropped);
        self.dropped.extend(dropped.iter().cloned());
        dropped
    }

    fn is_bare(&self) -> bool {
        self.parts.is_empty()
            && self.sheets.iter().all(|sheet| {
                sheet.elements.is_empty()
                    && sheet.rows.is_empty()
                    && sheet.cols.is_empty()
                    && sheet.vml_shapes.is_empty()
                    && sheet.sheet_view.is_none()
                    && sheet.other_views.is_empty()
            })
    }

    /// Removes what depends on a part that is gone: relationships to it, the
    /// elements that use those relationships, the frames of dropped charts,
    /// the pivot tables of dropped caches and the slicers of dropped pivot
    /// tables. Returns what went with them that a person would notice.
    pub fn prune(&mut self) -> Vec<Dropped> {
        let mut dropped = Vec::new();
        loop {
            let present: BTreeSet<String> =
                self.parts.iter().map(|part| part.path.clone()).collect();
            let mut changed = false;
            let dangling = |rels: &[Rel], binaries: &BTreeSet<String>| -> BTreeSet<String> {
                rels.iter()
                    .filter(|rel| {
                        !rel.external
                            && is_pruned_kind(&rel.kind)
                            && !present.contains(&rel.target)
                            && !binaries.contains(&rel.target)
                    })
                    .map(|rel| rel.id.clone())
                    .collect()
            };
            let none = BTreeSet::new();
            for sheet in &mut self.sheets {
                let ids = dangling(&sheet.rels, &none);
                if ids.is_empty() {
                    continue;
                }
                sheet.rels.retain(|rel| !ids.contains(&rel.id));
                sheet.elements.retain_mut(|fragment| {
                    let Ok(mut element) = xml::parse_element(&fragment.xml) else {
                        return true;
                    };
                    let before = element.clone();
                    let keep = remove_rel_users(&mut element, &ids);
                    if keep && element != before {
                        fragment.xml = element.to_xml();
                    }
                    keep
                });
                changed = true;
            }
            let ids = dangling(&self.workbook.rels, &none);
            if !ids.is_empty() {
                self.workbook.rels.retain(|rel| !ids.contains(&rel.id));
                self.workbook.elements.retain_mut(|fragment| {
                    let Ok(mut element) = xml::parse_element(&fragment.xml) else {
                        return true;
                    };
                    let before = element.clone();
                    let keep = remove_rel_users(&mut element, &ids);
                    if keep && element != before {
                        fragment.xml = element.to_xml();
                    }
                    keep
                });
                changed = true;
            }
            let pivot_caches: BTreeSet<String> = self
                .workbook
                .elements
                .iter()
                .filter(|fragment| fragment.name == "pivotCaches")
                .filter_map(|fragment| xml::parse_element(&fragment.xml).ok())
                .flat_map(|element| {
                    element
                        .elements()
                        .filter_map(|cache| cache.get("cacheId").map(str::to_string))
                        .collect::<Vec<_>>()
                })
                .collect();
            let mut gone = BTreeSet::new();
            let mut slicers_gone = BTreeSet::new();
            let live_pivots: BTreeSet<(String, String)> = self
                .parts
                .iter()
                .filter(|part| part.content_type == PIVOT_TABLE)
                .filter_map(|part| {
                    let root = xml::parse_document(&part.xml).ok()?.root;
                    Some((root.get("name")?.to_string(), part.path.clone()))
                })
                .collect();
            for part in &mut self.parts {
                let dangling_ids = dangling(&part.rels, &none);
                if !dangling_ids.is_empty() {
                    part.rels.retain(|rel| !dangling_ids.contains(&rel.id));
                    if let Ok(mut document) = xml::parse_document(&part.xml) {
                        if part.content_type == DRAWING {
                            document.root.retain_elements(|anchor| {
                                let users = rel_ids(anchor, &dangling_ids);
                                users.is_empty()
                            });
                        } else if part.content_type == CHARTSHEET
                            || part.content_type == PIVOT_TABLE
                        {
                            gone.insert(part.path.clone());
                        }
                        reserialize(&mut part.xml, &document.root);
                    }
                    changed = true;
                }
                if part.content_type == PIVOT_TABLE {
                    if let Ok(document) = xml::parse_document(&part.xml) {
                        let cache = document.root.get("cacheId").unwrap_or("").to_string();
                        let has_cache_rel = part
                            .rels
                            .iter()
                            .any(|rel| rel.kind.ends_with("/pivotCacheDefinition"));
                        if !has_cache_rel
                            || (!pivot_caches.is_empty() && !pivot_caches.contains(&cache))
                        {
                            gone.insert(part.path.clone());
                            dropped.push(Dropped {
                                sheet: None,
                                what: match document.root.get("name") {
                                    Some(name) => format!("the pivot table {name}"),
                                    None => "a pivot table".to_string(),
                                },
                                why: "the data it summed was deleted".to_string(),
                            });
                        }
                    }
                }
                if part.content_type == SLICER_CACHE {
                    if let Ok(mut document) = xml::parse_document(&part.xml) {
                        let mut emptied = false;
                        document.root.walk_mut(&mut |element| {
                            if element.local() == "pivotTables" {
                                let before = element.elements().count();
                                element.retain_elements(|pivot| {
                                    let name = pivot.get("name").unwrap_or("");
                                    live_pivots.iter().any(|(live, _)| live == name)
                                });
                                let after = element.elements().count();
                                if before > 0 && after == 0 {
                                    emptied = true;
                                }
                            }
                        });
                        if emptied {
                            gone.insert(part.path.clone());
                            if let Some(name) = document.root.get("name") {
                                slicers_gone.insert(name.to_string());
                            }
                        } else {
                            reserialize(&mut part.xml, &document.root);
                        }
                    }
                }
            }
            if !slicers_gone.is_empty() {
                let mut slicer_names = BTreeSet::new();
                for part in &mut self.parts {
                    if part.content_type != SLICER {
                        continue;
                    }
                    if let Ok(mut document) = xml::parse_document(&part.xml) {
                        document.root.retain_elements(|slicer| {
                            let cache = slicer.get("cache").unwrap_or("");
                            if slicers_gone.contains(cache) {
                                if let Some(name) = slicer.get("name") {
                                    slicer_names.insert(name.to_string());
                                }
                                return false;
                            }
                            true
                        });
                        if document.root.elements().next().is_none() {
                            gone.insert(part.path.clone());
                        } else {
                            reserialize(&mut part.xml, &document.root);
                        }
                    }
                }
                for name in &slicer_names {
                    dropped.push(Dropped {
                        sheet: None,
                        what: format!("the slicer {name}"),
                        why: "the pivot table it filtered was dropped".to_string(),
                    });
                }
                for part in &mut self.parts {
                    if part.content_type != DRAWING {
                        continue;
                    }
                    if let Ok(mut document) = xml::parse_document(&part.xml) {
                        let before = document.root.clone();
                        document.root.retain_elements(|anchor| {
                            let mut uses = false;
                            anchor.walk(&mut |element| {
                                if element.local() == "slicer"
                                    && element
                                        .get("name")
                                        .is_some_and(|name| slicer_names.contains(name))
                                {
                                    uses = true;
                                }
                            });
                            !uses
                        });
                        if document.root != before {
                            reserialize(&mut part.xml, &document.root);
                        }
                    }
                }
            }
            if !gone.is_empty() {
                self.parts.retain(|part| !gone.contains(&part.path));
                changed = true;
            }
            let other_before = self.other_sheets.len();
            let present: BTreeSet<String> =
                self.parts.iter().map(|part| part.path.clone()).collect();
            self.other_sheets
                .retain(|sheet| sheet.rel.external || present.contains(&sheet.rel.target));
            if self.other_sheets.len() != other_before {
                changed = true;
            }
            if !changed {
                return dropped;
            }
        }
    }
}

/// A custom XML data part of the package (`customXml/item1.xml`), not its
/// properties part.
fn is_custom_xml_item(path: &str, content_type: &str) -> bool {
    path.to_lowercase().starts_with("customxml/") && content_type != CUSTOM_XML_PROPERTIES
}

/// A field of a `binding` element: an attribute, or the text of a child
/// element, whose name without prefix is `name`.
fn binding_field(element: &Element, name: &str) -> Option<String> {
    raw_binding_field(element, name).filter(|value| !xml::holds_entity(value))
}

/// A binding field as written, entity references included.
fn raw_binding_field(element: &Element, name: &str) -> Option<String> {
    let value = match element.get_local(name) {
        Some(value) => value.to_string(),
        None => element
            .elements()
            .find(|child| child.local() == name && child.elements().next().is_none())
            .map(|child| {
                child
                    .children
                    .iter()
                    .filter_map(|node| match node {
                        Node::Text(text) | Node::CData(text) => Some(text.as_str()),
                        _ => None,
                    })
                    .collect()
            })?,
    };
    Some(value)
}

/// How many `binding` elements at or below `element` have a reference or
/// sheet field written through an entity reference, which no edit moves.
fn bindings_through_entities(element: &Element) -> usize {
    let own = element.local() == "binding"
        && ["ref", "range", "cell", "sheet"].into_iter().any(|name| {
            raw_binding_field(element, name).is_some_and(|value| xml::holds_entity(&value))
        });
    usize::from(own)
        + element
            .elements()
            .map(bindings_through_entities)
            .sum::<usize>()
}

fn set_binding_field(element: &mut Element, name: &str, value: &str) {
    let Some(read) = binding_field(element, name) else {
        return;
    };
    let trimmed = read.trim_start_matches(xml::is_xml_space);
    let start = read.len() - trimmed.len();
    let end = start + trimmed.trim_end_matches(xml::is_xml_space).len();
    let value = format!("{}{value}{}", &read[..start], &read[end..]);
    if let Some(key) = element
        .attributes
        .iter()
        .find(|(key, _)| xml::local(key) == name)
        .map(|(key, _)| key.clone())
    {
        element.set(&key, &value);
        return;
    }
    if let Some(child) = element
        .elements_mut()
        .find(|child| child.local() == name && child.elements().next().is_none())
    {
        child.set_text(&value);
    }
}

const WORK: usize = 5_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Repair {
    Moved,
    Fields(Vec<(&'static str, bool)>),
    Removed,
}

struct Candidate {
    path: Vec<usize>,
    original: Element,
    gone: bool,
    repairs: Vec<Repair>,
}

fn field_repairs(element: &Element) -> Vec<Repair> {
    let sheet = binding_field(element, "sheet")
        .map(|sheet| sheet.trim_matches(xml::is_xml_space).to_string());
    let names: Vec<&'static str> = cell_fields(element, sheet.as_deref())
        .into_iter()
        .map(|(name, _, _)| name)
        .collect();
    let mut masks: Vec<u32> = (0..1u32 << names.len()).collect();
    masks.sort_by_key(|mask| mask.count_ones());
    masks
        .into_iter()
        .map(|mask| {
            Repair::Fields(
                names
                    .iter()
                    .enumerate()
                    .map(|(index, name)| (*name, mask & (1 << index) != 0))
                    .collect(),
            )
        })
        .collect()
}

fn find_candidates(
    element: &Element,
    shift: &Shift,
    path: &mut Vec<usize>,
    found: &mut Vec<Candidate>,
) {
    if element.local() == "binding" {
        let mut moved = element.clone();
        let rebound = rebind(&mut moved, shift);
        let gone = rebound == Rebound::Gone;
        if gone || (rebound == Rebound::Kept && moved.to_xml() != element.to_xml()) {
            let mut repairs = if gone {
                Vec::new()
            } else {
                vec![Repair::Moved]
            };
            repairs.extend(field_repairs(element));
            repairs.push(Repair::Removed);
            found.push(Candidate {
                path: path.clone(),
                original: element.clone(),
                gone,
                repairs,
            });
        }
    }
    for (index, child) in element.elements().enumerate() {
        path.push(index);
        find_candidates(child, shift, path, found);
        path.pop();
    }
}

fn remove_binding_field(element: &mut Element, name: &str) {
    match element
        .attributes
        .iter()
        .find(|(key, _)| xml::local(key) == name)
        .map(|(key, _)| key.clone())
    {
        Some(key) => element.remove(&key),
        None => element
            .retain_elements(|child| child.local() != name || child.elements().next().is_some()),
    }
}

fn repaired(element: &Element, shift: &Shift, repair: &Repair) -> Option<Element> {
    let mut element = element.clone();
    match repair {
        Repair::Removed => return None,
        Repair::Moved => {
            rebind(&mut element, shift);
        }
        Repair::Fields(fields) => {
            rebind(&mut element, shift);
            for (name, removed) in fields {
                if *removed {
                    remove_binding_field(&mut element, name);
                } else {
                    set_binding_field(&mut element, name, "");
                }
            }
        }
    }
    Some(element)
}

fn element_at<'a>(root: &'a Element, path: &[usize]) -> Option<&'a Element> {
    path.iter()
        .try_fold(root, |element, index| element.elements().nth(*index))
}

fn element_at_mut<'a>(root: &'a mut Element, path: &[usize]) -> Option<&'a mut Element> {
    path.iter()
        .try_fold(root, |element, index| element.elements_mut().nth(*index))
}

fn with_repairs(
    document: &xml::Document,
    shift: &Shift,
    candidates: &[Candidate],
    chosen: &[Option<usize>],
) -> xml::Document {
    let mut edited = document.clone();
    let mut groups: BTreeMap<&[usize], BTreeMap<usize, &Repair>> = BTreeMap::new();
    let mut root = None;
    for (candidate, choice) in candidates.iter().zip(chosen) {
        let Some(repair) = choice.and_then(|choice| candidate.repairs.get(choice)) else {
            continue;
        };
        match candidate.path.split_last() {
            Some((last, above)) => {
                groups.entry(above).or_default().insert(*last, repair);
            }
            None => root = Some(repair),
        }
    }
    for (above, repairs) in groups.into_iter().rev() {
        let Some(parent) = element_at_mut(&mut edited.root, above) else {
            continue;
        };
        let mut position = 0;
        parent.children.retain_mut(|node| {
            let Node::Element(child) = node else {
                return true;
            };
            position += 1;
            let Some(repair) = repairs.get(&(position - 1)) else {
                return true;
            };
            match repaired(child, shift, repair) {
                Some(fixed) => {
                    *child = fixed;
                    true
                }
                None => false,
            }
        });
    }
    if let Some(repair) = root {
        edited.root =
            repaired(&edited.root, shift, repair).unwrap_or_else(|| bare_root(&edited.root));
    }
    edited
}

enum Step {
    Found(xml::Document, Vec<Option<usize>>),
    Exhausted,
    Stop,
}

struct Search<'a> {
    declared: &'a dtd::Declared,
    document: &'a xml::Document,
    shift: &'a Shift<'a>,
    candidates: Vec<Candidate>,
    by_parent: HashMap<Vec<usize>, Vec<(usize, usize)>>,
    ancestors: Vec<Vec<usize>>,
    size: usize,
    accept_unknown: bool,
    exhaustive: bool,
    work: usize,
}

impl<'a> Search<'a> {
    fn new(
        declared: &'a dtd::Declared,
        document: &'a xml::Document,
        shift: &'a Shift<'a>,
        candidates: Vec<Candidate>,
        accept_unknown: bool,
    ) -> Search<'a> {
        let at: HashMap<&[usize], usize> = candidates
            .iter()
            .enumerate()
            .map(|(index, candidate)| (candidate.path.as_slice(), index))
            .collect();
        let ancestors: Vec<Vec<usize>> = candidates
            .iter()
            .map(|candidate| {
                (0..candidate.path.len())
                    .filter_map(|length| at.get(&candidate.path[..length]).copied())
                    .collect()
            })
            .collect();
        let mut by_parent: HashMap<Vec<usize>, Vec<(usize, usize)>> = HashMap::new();
        for (index, candidate) in candidates.iter().enumerate() {
            if let Some((last, above)) = candidate.path.split_last() {
                by_parent
                    .entry(above.to_vec())
                    .or_default()
                    .push((*last, index));
            }
        }
        let mut size = 0;
        document.root.walk(&mut |_| size += 1);
        let exhaustive = declared.identifies() || ancestors.iter().any(|above| !above.is_empty());
        Search {
            declared,
            document,
            shift,
            candidates,
            by_parent,
            ancestors,
            size,
            accept_unknown,
            exhaustive,
            work: 0,
        }
    }

    fn removed(&self, chosen: &[Option<usize>], index: usize) -> bool {
        chosen
            .get(index)
            .copied()
            .flatten()
            .and_then(|choice| self.candidates[index].repairs.get(choice))
            == Some(&Repair::Removed)
    }

    fn presence(&self, parent: &[usize], chosen: &[Option<usize>]) -> Vec<dtd::Presence> {
        let count =
            element_at(&self.document.root, parent).map_or(0, |element| element.elements().count());
        let mut presence = vec![dtd::Presence::Here; count];
        for (position, index) in self.by_parent.get(parent).into_iter().flatten() {
            if let Some(slot) = presence.get_mut(*position) {
                if *index >= chosen.len() {
                    *slot = dtd::Presence::Maybe;
                } else if self.removed(chosen, *index) {
                    *slot = dtd::Presence::Gone;
                }
            }
        }
        presence
    }

    fn own_presence(&self, index: usize, chosen: &[Option<usize>]) -> Vec<dtd::Presence> {
        let candidate = &self.candidates[index];
        let mut presence = vec![dtd::Presence::Here; candidate.original.elements().count()];
        for (position, below) in self.by_parent.get(&candidate.path).into_iter().flatten() {
            if let Some(slot) = presence.get_mut(*position) {
                if *below >= chosen.len() {
                    *slot = dtd::Presence::Maybe;
                } else if self.removed(chosen, *below) {
                    *slot = dtd::Presence::Gone;
                }
            }
        }
        presence
    }

    fn accepted(&mut self, chosen: &[Option<usize>]) -> Option<xml::Document> {
        self.work += self.size;
        let edited = with_repairs(self.document, self.shift, &self.candidates, chosen);
        let verdict = self.declared.check(&edited);
        (verdict == dtd::Validity::Valid
            || (self.accept_unknown && verdict == dtd::Validity::Unknown))
            .then_some(edited)
    }

    fn fits_alone(
        &mut self,
        index: usize,
        repair: &Repair,
        chosen: &[Option<usize>],
    ) -> Option<Vec<(String, String)>> {
        let candidate = &self.candidates[index];
        let element = repaired(&candidate.original, self.shift, repair)?;
        let presence = self.own_presence(index, chosen);
        self.work += 1 + presence.len();
        self.declared
            .fits_alone(&element, &presence, &|child| child.local() == "binding")
            .then(|| self.declared.identifiers(&element))
    }

    fn under_removed(&self, chosen: &[Option<usize>], index: usize) -> bool {
        self.ancestors[index]
            .iter()
            .any(|above| self.removed(chosen, *above))
    }

    fn first_choices(&mut self) -> Vec<Option<usize>> {
        let mut chosen = Vec::with_capacity(self.candidates.len());
        for index in 0..self.candidates.len() {
            if self.under_removed(&chosen, index) {
                chosen.push(None);
                continue;
            }
            let repairs = self.candidates[index].repairs.clone();
            let choice = repairs.iter().position(|repair| {
                *repair == Repair::Removed || self.fits_alone(index, repair, &chosen).is_some()
            });
            chosen.push(choice);
        }
        chosen
    }

    fn walk(&mut self, chosen: &mut Vec<Option<usize>>) -> Step {
        if self.work > WORK {
            return Step::Stop;
        }
        let index = chosen.len();
        if index == self.candidates.len() {
            if let Some(edited) = self.accepted(chosen) {
                return Step::Found(edited, chosen.clone());
            }
            if !self.exhaustive {
                return Step::Stop;
            }
            return Step::Exhausted;
        }
        if self.under_removed(chosen, index) {
            chosen.push(None);
            let step = self.walk(chosen);
            chosen.pop();
            return step;
        }
        let path = self.candidates[index].path.clone();
        let mut signatures = Vec::new();
        for choice in 0..self.candidates[index].repairs.len() {
            let repair = self.candidates[index].repairs[choice].clone();
            if repair != Repair::Removed {
                match self.fits_alone(index, &repair, chosen) {
                    Some(signature) if !signatures.contains(&signature) => {
                        signatures.push(signature)
                    }
                    _ => continue,
                }
            }
            chosen.push(Some(choice));
            let fits = match path.split_last() {
                None => true,
                Some((_, above)) => {
                    let presence = self.presence(above, chosen);
                    self.work += presence.len() * presence.len();
                    if self.work > WORK {
                        chosen.pop();
                        return Step::Stop;
                    }
                    element_at(&self.document.root, above)
                        .is_some_and(|parent| self.declared.content_fits(parent, &presence))
                }
            };
            let step = if fits {
                self.walk(chosen)
            } else {
                Step::Exhausted
            };
            chosen.pop();
            if !matches!(step, Step::Exhausted) {
                return step;
            }
        }
        Step::Exhausted
    }
}

struct Unbound {
    document: xml::Document,
    gone: usize,
    unfollowed: usize,
}

fn typed_unbound(document: &xml::Document, shift: &Shift) -> Option<Unbound> {
    let mut candidates = Vec::new();
    find_candidates(&document.root, shift, &mut Vec::new(), &mut candidates);
    let counted = |candidates: &[Candidate], chosen: &[Option<usize>], edited: xml::Document| {
        let mut gone = 0;
        let mut unfollowed = 0;
        for (candidate, choice) in candidates.iter().zip(chosen) {
            let Some(repair) = choice.and_then(|choice| candidate.repairs.get(choice)) else {
                continue;
            };
            if candidate.gone {
                gone += 1;
            } else if *repair != Repair::Moved {
                unfollowed += 1;
            }
        }
        Unbound {
            document: edited,
            gone,
            unfollowed,
        }
    };
    let declared = dtd::declared(document);
    let before = declared
        .as_ref()
        .map_or(dtd::Validity::Unknown, |declared| declared.check(document));
    let declared = match declared {
        Some(declared) if before != dtd::Validity::Invalid => declared,
        _ => {
            let chosen = vec![Some(0); candidates.len()];
            let edited = with_repairs(document, shift, &candidates, &chosen);
            return Some(counted(&candidates, &chosen, edited));
        }
    };
    let mut search = Search::new(
        &declared,
        document,
        shift,
        candidates,
        before == dtd::Validity::Unknown,
    );
    let first = search.first_choices();
    if let Some(edited) = search.accepted(&first) {
        return Some(counted(&search.candidates, &first, edited));
    }
    match search.walk(&mut Vec::new()) {
        Step::Found(edited, chosen) => Some(counted(&search.candidates, &chosen, edited)),
        Step::Exhausted | Step::Stop => None,
    }
}

fn bare_root(root: &Element) -> Element {
    let mut bare = Element::new(&root.name);
    bare.attributes = root
        .attributes
        .iter()
        .filter(|(key, _)| key == "xmlns" || key.starts_with("xmlns:"))
        .cloned()
        .collect();
    bare
}

/// What an edit did to a custom XML `binding` element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rebound {
    /// It names no cells, so it is not read as a binding and stays as read.
    NoCells,
    /// It follows its cells: rewritten in place, or already right.
    Kept,
    /// Its cells or its sheet were deleted.
    Gone,
}

fn cell_fields(element: &Element, sheet: Option<&str>) -> Vec<(&'static str, String, bool)> {
    ["ref", "range", "cell"]
        .into_iter()
        .filter_map(|name| {
            let value = binding_field(element, name)?;
            let trimmed = value.trim_matches(xml::is_xml_space);
            if refs::is_sheet_reference(trimmed) {
                return Some((name, trimmed.to_string(), true));
            }
            (sheet.is_some() && refs::parse_area(trimmed).is_some())
                .then(|| (name, trimmed.to_string(), false))
        })
        .collect()
}

fn rebind(element: &mut Element, shift: &Shift) -> Rebound {
    let sheet = binding_field(element, "sheet")
        .map(|sheet| sheet.trim_matches(xml::is_xml_space).to_string());
    let fields = cell_fields(element, sheet.as_deref());
    if fields.is_empty() {
        return Rebound::NoCells;
    }
    let mut moved_fields = Vec::new();
    for (name, value, qualified) in fields {
        let moved = match (&sheet, qualified) {
            (Some(sheet), false) => refs::range_text(shift, sheet, &value),
            _ => {
                let moved = refs::formula(shift, None, &value);
                (!moved.lost).then_some(moved.text)
            }
        };
        let Some(moved) = moved else {
            return Rebound::Gone;
        };
        if moved != value {
            moved_fields.push((name, moved));
        }
    }
    let renamed_sheet = match &sheet {
        Some(sheet) => match refs::sheet_name(shift, sheet) {
            None => return Rebound::Gone,
            Some(renamed) => (renamed != *sheet).then_some(renamed),
        },
        None => None,
    };
    for (name, moved) in moved_fields {
        set_binding_field(element, name, &moved);
    }
    if let Some(renamed) = renamed_sheet {
        set_binding_field(element, "sheet", &renamed);
    }
    Rebound::Kept
}

/// Moves every `binding` element below `element` and removes the ones whose
/// cells or sheet were deleted, keeping everything around them; `lost`
/// counts the removed bindings.
fn unbind(element: &mut Element, shift: &Shift, lost: &mut usize) {
    element.retain_elements(|child| {
        if child.local() == "binding" && rebind(child, shift) == Rebound::Gone {
            *lost += 1;
            return false;
        }
        unbind(child, shift, lost);
        true
    });
}

fn holds_nothing(document: &xml::Document) -> bool {
    let root = &document.root;
    let declaration_or_space = |node: &Node| match node {
        Node::Instruction(text) => xml::is_xml_declaration(text),
        Node::Text(text) => text.chars().all(xml::is_xml_space),
        _ => false,
    };
    document
        .before
        .iter()
        .chain(&document.after)
        .all(declaration_or_space)
        && root.is_blank()
        && root
            .attributes
            .iter()
            .all(|(key, _)| key == "xmlns" || key.starts_with("xmlns:"))
}

/// Relationship kinds whose target, once gone, takes what uses it along.
/// Kinds such as images and printer settings are kept as bytes and never go.
fn is_pruned_kind(kind: &str) -> bool {
    [
        "/drawing",
        "/chart",
        "/pivotTable",
        "/pivotCacheDefinition",
        "/pivotCacheRecords",
        "/slicer",
        "/slicerCache",
        "/threadedComment",
        "/table",
        "/chartsheet",
        "/ctrlProp",
        "/timeline",
        "/timelineCache",
        "/chartUserShapes",
        "/customXml",
        "/tableSingleCells",
    ]
    .iter()
    .any(|end| kind.ends_with(end))
}

/// Removes the elements under `element` that use one of the relationship
/// `ids`. Returns false when `element` itself uses one.
fn remove_rel_users(element: &mut Element, ids: &BTreeSet<String>) -> bool {
    if element
        .attributes
        .iter()
        .any(|(key, value)| key.contains(':') && ids.contains(value))
    {
        return false;
    }
    element.children.retain_mut(|node| match node {
        Node::Element(child) => remove_rel_users(child, ids),
        _ => true,
    });
    if empties_with_children(element.local()) && element.elements().next().is_none() {
        return false;
    }
    if element.get("count").is_some() {
        let count = element.elements().count();
        element.set("count", &count.to_string());
    }
    true
}

/// Moves a pivot table's `location`. A pivot table cannot grow or shrink by
/// lines inserted or deleted inside it: Excel refuses such an edit. Here the
/// edit goes ahead and the pivot table is dropped. Returns true when it has
/// to be.
fn pivot_location_lost(root: &mut Element, shift: &Shift, owner: &str) -> bool {
    let Some(location) = root.child_mut("location") else {
        return false;
    };
    let Some(range) = location.get("ref").and_then(refs::parse_area) else {
        return false;
    };
    if !shift.moves_cells_of(owner) {
        return false;
    }
    let (first_row, first_column, last_row, last_column) = range;
    let cuts = match *shift {
        Shift::Rows { at, delta, .. } => {
            let end = if delta < 0 { at - delta - 1 } else { at };
            (delta > 0 && at > first_row && at <= last_row)
                || (delta < 0 && at <= last_row && end >= first_row)
        }
        Shift::Columns { at, delta, .. } => {
            let end = if delta < 0 { at - delta - 1 } else { at };
            (delta > 0 && at > first_column && at <= last_column)
                || (delta < 0 && at <= last_column && end >= first_column)
        }
        Shift::RowMove { row, delta, .. } => {
            let low = row.min(row + delta);
            let high = row.max(row + delta);
            high >= first_row && low <= last_row
        }
        Shift::ColumnMove { column, delta, .. } => {
            let low = column.min(column + delta);
            let high = column.max(column + delta);
            high >= first_column && low <= last_column
        }
        _ => false,
    };
    if cuts {
        return true;
    }
    match refs::area(shift, owner, range).and_then(refs::area_name) {
        Some(moved) => {
            location.set("ref", &moved);
            false
        }
        None => true,
    }
}

impl TextPart {
    pub fn root(&self) -> Option<Element> {
        xml::parse_document(&self.xml)
            .ok()
            .map(|document| document.root)
    }
}

/// The same drop named once, with a count: "2 sparklines" for two
/// "a sparkline" on one sheet for one reason.
fn folded(dropped: Vec<Dropped>) -> Vec<Dropped> {
    let mut kept: Vec<(Dropped, usize)> = Vec::new();
    for item in dropped {
        match kept.iter_mut().find(|(seen, _)| *seen == item) {
            Some((_, count)) => *count += 1,
            None => kept.push((item, 1)),
        }
    }
    kept.into_iter()
        .map(|(mut item, count)| {
            if count > 1 {
                item.what = plural(&item.what, count);
            }
            item
        })
        .collect()
}

fn plural(what: &str, count: usize) -> String {
    let bare = what
        .strip_prefix("a ")
        .or_else(|| what.strip_prefix("an "))
        .unwrap_or(what);
    if bare.contains(" that ") || bare.contains(" of ") || bare.contains(" or ") {
        return format!("{count} times {what}");
    }
    format!("{count} {bare}s")
}
