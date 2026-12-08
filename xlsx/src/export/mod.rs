#![allow(clippy::unwrap_used)]

mod _rels;
mod carry;
mod comments;
pub use comments::default_note_shape;
mod conditional_formatting;
mod doc_props;
mod dxfs_styles;
mod escape;
mod shared_strings;
mod styles;
mod styles_util;
mod theme;
mod workbook;
mod workbook_xml_rels;
mod worksheets;
mod xml_constants;

use std::io::BufWriter;
use std::{
    fs,
    io::{Seek, Write},
};

use ironcalc_base::carried::{left_out, CarriedText, Rel, MACROS_CONTENT_TYPE};
use ironcalc_base::expressions::utils::number_to_column;
use ironcalc_base::types::{SheetState, Workbook, Worksheet};
use ironcalc_base::{get_milliseconds_since_epoch, Model};

use self::escape::escape_xml;
use self::xml_constants::XML_DECLARATION;

use crate::error::XlsxError;

#[cfg(test)]
mod test;

fn get_content_types_xml(
    workbook: &Workbook,
    text: &CarriedText,
    written: &[(String, String)],
) -> String {
    let main_type = workbook.carried.workbook_type();
    // A list of all files in the zip
    let mut content = vec![
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#.to_string(),
        r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#.to_string(),
        r#"<Default Extension="xml" ContentType="application/xml"/>"#.to_string(),
        r#"<Default Extension="vml" ContentType="application/vnd.openxmlformats-officedocument.vmlDrawing"/>"#.to_string(),
    ];
    for (extension, kind) in &text.defaults {
        content.push(format!(
            r#"<Default Extension="{}" ContentType="{}"/>"#,
            escape_xml(extension),
            escape_xml(kind)
        ));
    }
    content.push(format!(
        r#"<Override PartName="/xl/workbook.xml" ContentType="{}"/>"#,
        escape_xml(main_type)
    ));
    for worksheet in 0..workbook.worksheets.len() {
        let sheet = format!(
            r#"<Override PartName="/xl/worksheets/sheet{}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#,
            worksheet + 1
        );
        content.push(sheet);
        if !workbook.worksheets[worksheet].comments.is_empty() {
            content.push(format!(
                r#"<Override PartName="/xl/comments{}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml"/>"#,
                worksheet + 1
            ));
        }
    }
    content.push(
        r#"<Override PartName="/xl/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/>"#.to_string(),
    );
    content.extend([
        r#"<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>"#.to_string(),
        r#"<Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/>"#.to_string(),
        r#"<Override PartName="/xl/metadata.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheetMetadata+xml"/>"#.to_string(),
        r#"<Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>"#.to_string(),
        r#"<Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/>"#.to_string(),
    ]);
    for (path, kind) in written {
        content.push(format!(
            r#"<Override PartName="/{}" ContentType="{}"/>"#,
            escape_xml(path),
            escape_xml(kind)
        ));
    }
    content.push(r#"</Types>"#.to_string());
    format!("{XML_DECLARATION}\n{}", content.join(""))
}

/// Exports a model to an xlsx file
pub fn save_to_xlsx(model: &Model, file_name: &str) -> Result<(), XlsxError> {
    let file_path = std::path::Path::new(&file_name);
    if file_path.exists() {
        return Err(XlsxError::IO(format!("file {file_name} already exists")));
    }
    let file = fs::File::create(file_path).unwrap();
    let writer = BufWriter::new(file);
    save_xlsx_to_writer(model, writer)?;

    Ok(())
}

pub fn save_xlsx_to_writer<W: Write + Seek>(model: &Model, writer: W) -> Result<W, XlsxError> {
    let workbook = &model.workbook;
    let mut text = carry::prepared(workbook);
    let order = carry::sheet_order(workbook, &text);
    // The active tab is the sheet the workbook opened on, or the first
    // visible sheet when that one is hidden or gone.
    let visible = |ws: &Worksheet| ws.state == SheetState::Visible;
    let selected_sheet = workbook
        .opening_sheet_id
        .and_then(|id| {
            workbook
                .worksheets
                .iter()
                .position(|ws| ws.sheet_id == id && visible(ws))
        })
        .or_else(|| workbook.worksheets.iter().position(visible))
        .unwrap_or(0);
    let noted;
    let mut note_at = None;
    let workbook = match left_out::note_text(&text.dropped) {
        Some(note) => {
            let mut copy = workbook.clone();
            if let Some(sheet) = copy.worksheets.get_mut(selected_sheet) {
                let comment = left_out::report_note(&sheet.comments, &note);
                note_at = Some(left_out::note_place(&sheet.name, &comment.cell_ref));
                sheet.comments.push(comment);
            }
            noted = copy;
            &noted
        }
        None => workbook,
    };
    text.set_left_out_property(
        left_out::property_value(&text.dropped, note_at.as_deref()).as_deref(),
    );
    let selected_listed = order
        .iter()
        .position(|listed| *listed == carry::Listed::Worksheet(selected_sheet))
        .unwrap_or(0) as u32;
    let sheet_ids: Vec<u32> = workbook.worksheets.iter().map(|ws| ws.sheet_id).collect();
    let reachable = carry::reachable(&text, &workbook.carried, &sheet_ids);
    let mut written_parts: Vec<(String, String)> = Vec::new();
    for part in &text.parts {
        if reachable.contains(&part.path) {
            written_parts.push((part.path.clone(), part.content_type.clone()));
        }
    }
    for part in &workbook.carried.binaries {
        if reachable.contains(&part.path) {
            let content_type = if workbook.carried.is_vba_project(&part.path) {
                MACROS_CONTENT_TYPE.to_string()
            } else {
                part.content_type.clone()
            };
            written_parts.push((part.path.clone(), content_type));
        }
    }
    let present = |rel: &Rel| rel.external || reachable.contains(&rel.target);
    let mut zip = zip::ZipWriter::new(writer);

    let options = zip::write::SimpleFileOptions::default();

    // root folder
    zip.start_file("[Content_Types].xml", options)?;
    zip.write_all(get_content_types_xml(workbook, &text, &written_parts).as_bytes())?;

    zip.add_directory("docProps", options)?;
    zip.start_file("docProps/app.xml", options)?;
    zip.write_all(doc_props::get_app_xml(workbook, &text).as_bytes())?;
    zip.start_file("docProps/core.xml", options)?;
    let milliseconds = get_milliseconds_since_epoch();
    zip.write_all(doc_props::get_core_xml(workbook, &text, milliseconds)?.as_bytes())?;

    // Package-relationship item
    zip.add_directory("_rels", options)?;
    zip.start_file("_rels/.rels", options)?;
    zip.write_all(_rels::get_dot_rels(&text, &present).as_bytes())?;

    zip.add_directory("xl", options)?;
    zip.start_file("xl/sharedStrings.xml", options)?;
    zip.write_all(shared_strings::get_shared_strings_xml(workbook).as_bytes())?;
    zip.start_file("xl/styles.xml", options)?;
    zip.write_all(styles::get_styles_xml(workbook).as_bytes())?;
    zip.start_file("xl/workbook.xml", options)?;
    zip.write_all(workbook::get_workbook_xml(workbook, &text, &order, selected_listed).as_bytes())?;
    zip.start_file("xl/metadata.xml", options)?;
    let metadata_xml = include_str!("metadata.xml");
    zip.write_all(metadata_xml.as_bytes())?;

    zip.add_directory("xl/theme", options)?;
    zip.start_file("xl/theme/theme1.xml", options)?;
    let theme_xml = match &text.theme {
        Some(carried) if carried.read == workbook.theme => carried.xml.clone(),
        _ => theme::get_theme_xml(&workbook.theme),
    };
    zip.write_all(theme_xml.as_bytes())?;

    zip.add_directory("xl/_rels", options)?;
    zip.start_file("xl/_rels/workbook.xml.rels", options)?;
    zip.write_all(workbook_xml_rels::get_workbook_xml_rels(workbook, &text, &present).as_bytes())?;

    zip.add_directory("xl/worksheets", options)?;
    // sheet rels parts (one per sheet with external hyperlinks)
    let mut has_worksheet_rels = false;
    for (sheet_index, worksheet) in workbook.worksheets.iter().enumerate() {
        let carried = carry::carried_sheet_in(&text, worksheet.sheet_id);
        if let Some(rels_xml) =
            worksheets::get_worksheet_xml_rels(worksheet, sheet_index + 1, carried, &present)
        {
            if !has_worksheet_rels {
                zip.add_directory("xl/worksheets/_rels", options)?;
                has_worksheet_rels = true;
            }
            zip.start_file(
                format!("xl/worksheets/_rels/sheet{}.xml.rels", sheet_index + 1),
                options,
            )?;
            zip.write_all(rels_xml.as_bytes())?;
        }
    }
    let mut has_drawings = false;
    for (sheet_index, worksheet) in workbook.worksheets.iter().enumerate() {
        let carried = carry::carried_sheet_in(&text, worksheet.sheet_id);
        if !worksheets::has_vml_drawing(worksheet, carried) {
            continue;
        }
        let number = sheet_index + 1;
        if !worksheet.comments.is_empty() {
            zip.start_file(format!("xl/comments{number}.xml"), options)?;
            zip.write_all(comments::get_comments_xml(&worksheet.comments).as_bytes())?;
        }
        if !has_drawings {
            zip.add_directory("xl/drawings", options)?;
            has_drawings = true;
        }
        zip.start_file(format!("xl/drawings/vmlDrawing{number}.vml"), options)?;
        zip.write_all(
            comments::get_vml_drawing_xml(&worksheet.comments, number, carried).as_bytes(),
        )?;
        if let Some(sheet) = carried {
            write_part_rels(
                &mut zip,
                &format!("xl/drawings/vmlDrawing{number}.vml"),
                &sheet.vml_rels,
                &present,
                options,
            )?;
        }
    }
    for (sheet_index, worksheet) in workbook.worksheets.iter().enumerate() {
        let id = sheet_index + 1;
        zip.start_file(format!("xl/worksheets/sheet{id}.xml"), options)?;
        let dimension = model
            .workbook
            .worksheet(sheet_index as u32)
            .unwrap()
            .dimension();
        let column_min_str = number_to_column(dimension.min_column).unwrap();
        let column_max_str = number_to_column(dimension.max_column).unwrap();
        let min_row = dimension.min_row;
        let max_row = dimension.max_row;
        let sheet_dimension_str = &format!("{column_min_str}{min_row}:{column_max_str}{max_row}");
        let is_sheet_selected = selected_sheet == sheet_index;
        zip.write_all(
            worksheets::get_worksheet_xml(
                worksheet,
                &model.parsed_formulas[sheet_index],
                sheet_dimension_str,
                is_sheet_selected,
                carry::carried_sheet_in(&text, worksheet.sheet_id),
            )
            .as_bytes(),
        )?;
    }

    for part in &text.parts {
        if !reachable.contains(&part.path) {
            continue;
        }
        zip.start_file(part.path.as_str(), options)?;
        zip.write_all(part.xml.as_bytes())?;
        write_part_rels(&mut zip, &part.path, &part.rels, &present, options)?;
    }
    for part in &workbook.carried.binaries {
        if !reachable.contains(&part.path) {
            continue;
        }
        zip.start_file(part.path.as_str(), options)?;
        zip.write_all(&part.bytes)?;
        write_part_rels(&mut zip, &part.path, &part.rels, &present, options)?;
    }

    let writer = zip.finish()?;
    Ok(writer)
}

fn write_part_rels<W: Write + Seek>(
    zip: &mut zip::ZipWriter<W>,
    path: &str,
    rels: &[Rel],
    present: &dyn Fn(&Rel) -> bool,
    options: zip::write::SimpleFileOptions,
) -> Result<(), XlsxError> {
    let kept: Vec<String> = rels
        .iter()
        .filter(|rel| present(rel))
        .map(|rel| {
            let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
            carry::rel_xml(rel, folder)
        })
        .collect();
    if kept.is_empty() {
        return Ok(());
    }
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    let rels_path = if folder.is_empty() {
        format!("_rels/{name}.rels")
    } else {
        format!("{folder}/_rels/{name}.rels")
    };
    zip.start_file(rels_path, options)?;
    zip.write_all(carry::rels_document(&kept).as_bytes())?;
    Ok(())
}

/// Exports a model to an icalc file
pub fn save_to_icalc(model: &Model, file_name: &str) -> Result<(), XlsxError> {
    let file_path = std::path::Path::new(&file_name);
    if file_path.exists() {
        return Err(XlsxError::IO(format!("file {file_name} already exists")));
    }
    let s = bitcode::encode(&model.workbook);
    let mut file = fs::File::create(file_path)?;
    file.write_all(&s)?;

    Ok(())
}
