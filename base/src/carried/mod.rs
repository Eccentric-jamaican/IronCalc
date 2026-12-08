pub mod dtd;
pub mod left_out;
pub mod moves;
pub mod refs;
pub mod xml;

#[cfg(test)]
mod test;

use bitcode::{Decode, Encode};
use serde::{Deserialize, Serialize};

pub type Attributes = Vec<(String, String)>;

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone, Default)]
pub struct Carried {
    #[serde(default)]
    pub text: Box<CarriedText>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub binaries: Vec<BinaryPart>,
}

impl Carried {
    pub fn is_empty(&self) -> bool {
        *self == Carried::default()
    }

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

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone, Default)]
pub struct CarriedText {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<TextPart>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub package_rels: Vec<Rel>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub defaults: Vec<(String, String)>,
    #[serde(default)]
    pub workbook: CarriedWorkbook,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sheets: Vec<CarriedSheet>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_sheets: Vec<OtherSheet>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<CarriedTheme>,
    #[serde(default)]
    pub styles: CarriedStyles,
    #[serde(default)]
    pub properties: CarriedProperties,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dropped: Vec<Dropped>,
}

impl CarriedText {
    pub(crate) fn to_diff_text(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|error| format!("carried pieces as JSON: {error}"))
    }

    pub(crate) fn from_diff_text(text: &str) -> Result<Box<CarriedText>, String> {
        serde_json::from_str(text)
            .map(Box::new)
            .map_err(|error| format!("carried pieces from JSON: {error}"))
    }
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone)]
pub struct TextPart {
    pub path: String,
    pub content_type: String,
    pub xml: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rels: Vec<Rel>,
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone)]
pub struct BinaryPart {
    pub path: String,
    pub content_type: String,
    #[serde(with = "base64")]
    pub bytes: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rels: Vec<Rel>,
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Eq, Clone)]
pub struct Rel {
    pub id: String,
    pub kind: String,
    pub target: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub external: bool,
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Eq, Clone)]
pub struct Fragment {
    pub name: String,
    pub xml: String,
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone, Default)]
pub struct CarriedWorkbook {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub root_attributes: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<Fragment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rels: Vec<Rel>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub content_type: String,
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone, Default)]
pub struct CarriedSheet {
    pub sheet_id: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub root_attributes: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<Fragment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_pr: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_view: Option<String>,
    #[serde(default)]
    pub frozen: (i32, i32),
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_views: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<(i32, Attributes)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cols: Vec<(i32, i32, Attributes)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rels: Vec<Rel>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vml_shapes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vml_attributes: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vml_rels: Vec<Rel>,
}

/// One sheet's carried record and the text parts named in `parts`, each
/// given with what it holds or `None` when there is no such part. Setting
/// these replaces the record and each named part, and removes the parts given
/// as `None`.
#[derive(Serialize, Deserialize, Debug, PartialEq, Clone, Default)]
pub struct SheetPieces {
    #[serde(default)]
    pub sheet: Option<CarriedSheet>,
    #[serde(default)]
    pub parts: Vec<(String, Option<TextPart>)>,
}

impl SheetPieces {
    pub(crate) fn to_diff_text(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|error| format!("sheet pieces as JSON: {error}"))
    }

    pub(crate) fn from_diff_text(text: &str) -> Result<SheetPieces, String> {
        serde_json::from_str(text).map_err(|error| format!("sheet pieces from JSON: {error}"))
    }
}

impl CarriedText {
    /// The sheet's record and the parts at `paths`, as they are now.
    pub fn sheet_pieces<'p>(
        &self,
        sheet_id: u32,
        paths: impl IntoIterator<Item = &'p str>,
    ) -> SheetPieces {
        SheetPieces {
            sheet: self
                .sheets
                .iter()
                .find(|sheet| sheet.sheet_id == sheet_id)
                .cloned(),
            parts: paths
                .into_iter()
                .map(|path| {
                    (
                        path.to_string(),
                        self.parts.iter().find(|part| part.path == path).cloned(),
                    )
                })
                .collect(),
        }
    }

    /// Installs `pieces` for the sheet `sheet_id`.
    pub fn put_sheet_pieces(&mut self, sheet_id: u32, pieces: &SheetPieces) {
        let at = self
            .sheets
            .iter()
            .position(|sheet| sheet.sheet_id == sheet_id);
        match (at, &pieces.sheet) {
            (Some(at), Some(record)) => self.sheets[at] = record.clone(),
            (Some(at), None) => {
                self.sheets.remove(at);
            }
            (None, Some(record)) => self.sheets.push(record.clone()),
            (None, None) => {}
        }
        for (path, part) in &pieces.parts {
            let at = self.parts.iter().position(|kept| kept.path == *path);
            match (at, part) {
                (Some(at), Some(part)) => self.parts[at] = part.clone(),
                (Some(at), None) => {
                    self.parts.remove(at);
                }
                (None, Some(part)) => self.parts.push(part.clone()),
                (None, None) => {}
            }
        }
    }
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone)]
pub struct OtherSheet {
    pub name: String,
    pub file_sheet_id: u32,
    pub state: String,
    pub after: Option<u32>,
    pub rel: Rel,
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone)]
pub struct CarriedTheme {
    pub xml: String,
    pub read: crate::types::Theme,
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone, Default)]
pub struct CarriedStyles {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub root_attributes: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<Fragment>,
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone, Default)]
pub struct CarriedProperties {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub core: Vec<Fragment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub app: Vec<Fragment>,
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Eq, Clone)]
pub struct Dropped {
    pub sheet: Option<String>,
    pub what: String,
    pub why: String,
}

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
