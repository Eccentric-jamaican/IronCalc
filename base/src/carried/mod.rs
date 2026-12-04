//! What an xlsx file holds that IronCalc does not model, carried from the
//! file that was read to the file that is written.
//!
//! The importer keeps every part of the package IronCalc does not read
//! (pictures, drawings, charts, pivot tables, macros, slicers, controls,
//! printer settings, custom XML, unknown parts) and every piece of the
//! workbook and of each worksheet it does not read (print setup, filters,
//! data validation, protection, sheet views, outline levels, extensions).
//! The exporter writes them back in their place.
//!
//! Many of them point at cells. Structural edits move those references the
//! way they move formulas (see `moves.rs`). A piece whose references can no
//! longer be moved, because the cells it points at were deleted, is dropped
//! and recorded in `dropped`, so the app can say what was dropped.

pub mod dtd;
pub mod left_out;
pub mod moves;
pub mod refs;
pub mod xml;

#[cfg(test)]
mod test;

use bitcode::{Decode, Encode};
use serde::{Deserialize, Serialize};

/// Attributes of an element as written: name with prefix, and value.
pub type Attributes = Vec<(String, String)>;

/// Everything carried, kept on the workbook.
#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone, Default)]
pub struct Carried {
    /// What structural edits can change.
    #[serde(default)]
    pub text: Box<CarriedText>,
    /// Parts that hold no reference to cells, such as pictures, macros and
    /// printer settings, by path. Structural edits never change them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub binaries: Vec<BinaryPart>,
}

impl Carried {
    pub fn is_empty(&self) -> bool {
        *self == Carried::default()
    }

    /// True if the workbook holds macros, so it is written as an .xlsm file.
    pub fn has_macros(&self) -> bool {
        self.binaries
            .iter()
            .any(|part| part.content_type == MACROS_CONTENT_TYPE || self.is_vba_project(&part.path))
            || self.text.parts.iter().any(|part| {
                part.content_type == MACROS_CONTENT_TYPE || self.is_vba_project(&part.path)
            })
    }

    pub fn is_vba_project(&self, path: &str) -> bool {
        self.text
            .workbook
            .rels
            .iter()
            .any(|rel| !rel.external && rel.kind.ends_with(VBA_PROJECT_REL) && rel.target == path)
    }

    pub fn excel_type(&self) -> ExcelType {
        let read = match self.text.workbook.content_type.as_str() {
            "" => ExcelType::Xlsx,
            read => ExcelType::of_main_type(read).unwrap_or(ExcelType::Xlsx),
        };
        if self.has_macros() {
            read.with_macros()
        } else {
            read
        }
    }

    pub fn workbook_type(&self) -> &'static str {
        self.excel_type().main_type()
    }
}

pub const MACROS_CONTENT_TYPE: &str = "application/vnd.ms-office.vbaProject";
const VBA_PROJECT_REL: &str = "/vbaProject";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExcelType {
    Xlsx,
    Xlsm,
    Xltx,
    Xltm,
    Xlam,
}

struct PackageType {
    extension: &'static str,
    main_type: &'static str,
    mime: &'static str,
    with_macros: ExcelType,
}

impl ExcelType {
    pub const ALL: [ExcelType; 5] = [
        ExcelType::Xlsx,
        ExcelType::Xlsm,
        ExcelType::Xltx,
        ExcelType::Xltm,
        ExcelType::Xlam,
    ];

    const fn package(self) -> PackageType {
        match self {
            ExcelType::Xlsx => PackageType {
                extension: "xlsx",
                main_type:
                    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
                mime: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                with_macros: ExcelType::Xlsm,
            },
            ExcelType::Xlsm => PackageType {
                extension: "xlsm",
                main_type: "application/vnd.ms-excel.sheet.macroEnabled.main+xml",
                mime: "application/vnd.ms-excel.sheet.macroEnabled.12",
                with_macros: ExcelType::Xlsm,
            },
            ExcelType::Xltx => PackageType {
                extension: "xltx",
                main_type:
                    "application/vnd.openxmlformats-officedocument.spreadsheetml.template.main+xml",
                mime: "application/vnd.openxmlformats-officedocument.spreadsheetml.template",
                with_macros: ExcelType::Xltm,
            },
            ExcelType::Xltm => PackageType {
                extension: "xltm",
                main_type: "application/vnd.ms-excel.template.macroEnabled.main+xml",
                mime: "application/vnd.ms-excel.template.macroEnabled.12",
                with_macros: ExcelType::Xltm,
            },
            ExcelType::Xlam => PackageType {
                extension: "xlam",
                main_type: "application/vnd.ms-excel.addin.macroEnabled.main+xml",
                mime: "application/vnd.ms-excel.addin.macroEnabled.12",
                with_macros: ExcelType::Xlam,
            },
        }
    }

    pub const fn extension(self) -> &'static str {
        self.package().extension
    }

    pub const fn main_type(self) -> &'static str {
        self.package().main_type
    }

    pub const fn mime(self) -> &'static str {
        self.package().mime
    }

    pub const fn with_macros(self) -> ExcelType {
        self.package().with_macros
    }

    pub fn macro_enabled(self) -> bool {
        self.with_macros() == self
    }

    pub fn of_main_type(main_type: &str) -> Option<ExcelType> {
        Self::ALL
            .into_iter()
            .find(|excel| excel.main_type() == main_type)
    }

    pub fn of_mime(mime: &str) -> Option<ExcelType> {
        Self::ALL.into_iter().find(|excel| excel.mime() == mime)
    }

    pub fn of_extension(extension: &str) -> Option<ExcelType> {
        Self::ALL
            .into_iter()
            .find(|excel| excel.extension().eq_ignore_ascii_case(extension))
    }
}

/// The carried pieces that hold references to cells.
#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone, Default)]
pub struct CarriedText {
    /// XML parts of the package, by path.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<TextPart>,
    /// Relationships of the package itself (`_rels/.rels`) to carried parts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub package_rels: Vec<Rel>,
    /// `Default` entries of `[Content_Types].xml`: extension and type.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub defaults: Vec<(String, String)>,
    #[serde(default)]
    pub workbook: CarriedWorkbook,
    /// The pieces of each worksheet, by its `sheet_id`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sheets: Vec<CarriedSheet>,
    /// Sheets IronCalc does not read, such as chart sheets, in workbook order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_sheets: Vec<OtherSheet>,
    /// The theme part as it was read, and the theme IronCalc read from it.
    /// Written back as it was while the theme is unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<CarriedTheme>,
    /// Pieces of the styles part IronCalc does not read.
    #[serde(default)]
    pub styles: CarriedStyles,
    /// Document properties IronCalc does not keep.
    #[serde(default)]
    pub properties: CarriedProperties,
    /// What structural edits dropped, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dropped: Vec<Dropped>,
}

impl CarriedText {
    /// As JSON, the form a [crate::user_model::history::Diff] holds it in.
    pub(crate) fn to_diff_text(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|error| format!("carried pieces as JSON: {error}"))
    }

    /// Back from the form a [crate::user_model::history::Diff] holds it in.
    pub(crate) fn from_diff_text(text: &str) -> Result<Box<CarriedText>, String> {
        serde_json::from_str(text)
            .map(Box::new)
            .map_err(|error| format!("carried pieces from JSON: {error}"))
    }
}

/// An XML part, by its path in the package without a leading slash.
#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone)]
pub struct TextPart {
    pub path: String,
    pub content_type: String,
    pub xml: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rels: Vec<Rel>,
}

/// A part kept as bytes.
#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone)]
pub struct BinaryPart {
    pub path: String,
    pub content_type: String,
    #[serde(with = "base64")]
    pub bytes: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rels: Vec<Rel>,
}

/// A relationship. The target of an internal one is the path of a part in
/// the package, without a leading slash.
#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Eq, Clone)]
pub struct Rel {
    pub id: String,
    pub kind: String,
    pub target: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub external: bool,
}

/// An element of a part IronCalc writes, kept as XML and written back in
/// its place. `name` is its name without prefix.
#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Eq, Clone)]
pub struct Fragment {
    pub name: String,
    pub xml: String,
}

/// The pieces of `xl/workbook.xml` IronCalc does not write.
#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone, Default)]
pub struct CarriedWorkbook {
    /// The namespace declarations of the root element besides the two
    /// IronCalc writes, and its other attributes, such as `mc:Ignorable`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub root_attributes: Vec<(String, String)>,
    /// Children of the root in file order: `fileVersion`, `workbookPr`,
    /// `workbookProtection`, `bookViews`, `calcPr`, `pivotCaches`, `extLst`
    /// and the rest. `sheets` and `definedNames` are IronCalc's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<Fragment>,
    /// Relationships of the workbook to carried parts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rels: Vec<Rel>,
    /// The content type of the workbook part: an .xlsm file has its own.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub content_type: String,
}

/// The pieces of one worksheet IronCalc does not write.
#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone, Default)]
pub struct CarriedSheet {
    pub sheet_id: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub root_attributes: Vec<(String, String)>,
    /// Children of the root IronCalc does not write, in file order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<Fragment>,
    /// `sheetPr` as read: IronCalc writes only the tab colour into it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_pr: Option<String>,
    /// The first `sheetView` as read: its attributes IronCalc does not
    /// write, and its pane and selections while the frozen panes are as
    /// read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_view: Option<String>,
    /// The frozen rows and columns when the sheet was read.
    #[serde(default)]
    pub frozen: (i32, i32),
    /// The `sheetView` elements after the first one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_views: Vec<String>,
    /// Attributes of rows IronCalc does not keep, such as `outlineLevel`,
    /// by row.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<(i32, Attributes)>,
    /// Attributes of columns IronCalc does not keep, by first and last column.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cols: Vec<(i32, i32, Attributes)>,
    /// Relationships of the worksheet to carried parts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rels: Vec<Rel>,
    /// Shapes of the sheet's VML drawing that are not notes, such as form
    /// controls, and the shape type definitions they use.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vml_shapes: Vec<String>,
    /// The namespace declarations of the VML drawing the shapes came from.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vml_attributes: Vec<(String, String)>,
    /// The relationships of that VML drawing, such as the pictures of
    /// ActiveX controls, by the ids the shapes use.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vml_rels: Vec<Rel>,
}

/// A sheet IronCalc does not read, such as a chart sheet.
#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone)]
pub struct OtherSheet {
    pub name: String,
    /// `sheetId` in the file.
    pub file_sheet_id: u32,
    pub state: String,
    /// The `sheet_id` of the worksheet it came after, `None` when first.
    pub after: Option<u32>,
    /// The workbook relationship to its part.
    pub rel: Rel,
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone)]
pub struct CarriedTheme {
    pub xml: String,
    pub read: crate::types::Theme,
}

/// Pieces of `xl/styles.xml` IronCalc does not write.
#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone, Default)]
pub struct CarriedStyles {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub root_attributes: Vec<(String, String)>,
    /// `tableStyles`, `colors` and `extLst`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<Fragment>,
}

/// Document properties IronCalc does not keep: the elements of
/// `docProps/core.xml` besides the author and dates, and of
/// `docProps/app.xml` a person sets.
#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone, Default)]
pub struct CarriedProperties {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub core: Vec<Fragment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub app: Vec<Fragment>,
}

/// Something a structural edit dropped because its references could no
/// longer be moved.
#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Eq, Clone)]
pub struct Dropped {
    /// The sheet it was on, by name when it was dropped, if it was on one.
    pub sheet: Option<String>,
    /// What it was, in words: "a chart", "a data validation rule on B2:B9".
    pub what: String,
    /// Why, in words: "the cells it charted were deleted".
    pub why: String,
}

/// Bytes in JSON as base64 text, which is a third bigger than the bytes
/// where a list of numbers would be three to four times as big.
mod base64 {
    use serde::{Deserialize, Deserializer, Serializer};

    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub fn encode(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let b = [
                chunk[0],
                chunk.get(1).copied().unwrap_or(0),
                chunk.get(2).copied().unwrap_or(0),
            ];
            let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
            for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
                if i <= chunk.len() {
                    out.push(ALPHABET[((n >> shift) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    pub fn decode(text: &str) -> Result<Vec<u8>, String> {
        let mut values = Vec::with_capacity(text.len());
        for c in text.bytes() {
            let value = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                b'=' => break,
                b'\n' | b'\r' | b' ' => continue,
                _ => return Err(format!("not base64: '{}'", c as char)),
            };
            values.push(value);
        }
        let mut out = Vec::with_capacity(values.len() * 3 / 4);
        for chunk in values.chunks(4) {
            if chunk.len() == 1 {
                return Err("base64 text ends in the middle of a byte".to_string());
            }
            let mut n = 0u32;
            for (i, value) in chunk.iter().enumerate() {
                n |= u32::from(*value) << (18 - 6 * i);
            }
            out.push((n >> 16) as u8);
            if chunk.len() > 2 {
                out.push((n >> 8) as u8);
            }
            if chunk.len() > 3 {
                out.push(n as u8);
            }
        }
        Ok(out)
    }

    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(deserializer)?;
        decode(&text).map_err(serde::de::Error::custom)
    }
}

pub use self::base64::{decode as base64_decode, encode as base64_encode};
