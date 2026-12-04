use chrono::DateTime;
use ironcalc_base::{
    new_empty::{APPLICATION, APP_VERSION, IRONCALC_USER},
    types::Workbook,
};

use ironcalc_base::carried::{xml, CarriedText};

use crate::error::XlsxError;

use super::escape::escape_xml;

// Application-Defined File Properties part
pub(crate) fn get_app_xml(_: &Workbook, text: &CarriedText) -> String {
    let carried: String = text
        .properties
        .app
        .iter()
        .map(|fragment| fragment.xml.as_str())
        .collect();
    // contains application name and version

    // The next few are not needed:
    // security. It is password protected (not implemented)
    // Scale
    // Titles of parts

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>
<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\" \
            xmlns:vt=\"http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes\">\
  <Application>{APPLICATION}</Application>\
  <AppVersion>{APP_VERSION}</AppVersion>\
{carried}</Properties>"
    )
}

// Core File Properties part
pub(crate) fn get_core_xml(
    workbook: &Workbook,
    text: &CarriedText,
    milliseconds: i64,
) -> Result<String, XlsxError> {
    let carried: String = text
        .properties
        .core
        .iter()
        .map(|fragment| fragment.xml.as_str())
        .collect();
    // contains the name of the creator, last modified and date
    let metadata = &workbook.metadata;
    let modelled = |local: &str, tag: &str, attributes: &str, value: &str| {
        let carried = text
            .properties
            .core
            .iter()
            .any(|fragment| xml::local(&fragment.name) == local);
        if carried || value.is_empty() {
            String::new()
        } else {
            format!("<{tag}{attributes}>{}</{tag}>", escape_xml(value))
        }
    };
    let creator = modelled("creator", "dc:creator", "", &metadata.creator);
    let last_modified_by = IRONCALC_USER.to_string();
    let created = modelled(
        "created",
        "dcterms:created",
        " xsi:type=\"dcterms:W3CDTF\"",
        &metadata.created,
    );
    // FIXME add now

    let seconds = milliseconds / 1000;
    let dt = match DateTime::from_timestamp(seconds, 0) {
        Some(s) => s,
        None => return Err(XlsxError::Xml(format!("Invalid timestamp: {milliseconds}"))),
    };
    let last_modified = dt.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>
<cp:coreProperties \
 xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" \
 xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" \
 xmlns:dcmitype=\"http://purl.org/dc/dcmitype/\" \
 xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"> \
{creator}\
<cp:lastModifiedBy>{last_modified_by}</cp:lastModifiedBy>\
{created}\
<dcterms:modified xsi:type=\"dcterms:W3CDTF\">{last_modified}</dcterms:modified>\
{carried}</cp:coreProperties>"
    ))
}
