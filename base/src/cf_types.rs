use bitcode::{Decode, Encode};
use serde::{Deserialize, Serialize};

use crate::types::{Color, Dxf, Style};

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone)]
pub enum ValueOperator {
    Equal,
    GreaterThan,
    GreaterThanOrEqual,
    LessThan,
    LessThanOrEqual,
    NotEqual,
    Between,
    NotBetween,
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone)]
pub enum TextOperator {
    Contains, // NOT(ISERROR(SEARCH(value,A1)))
    DoesNotContain,
    BeginsWith,
    EndsWith, // RIGHT(E1,LEN(value))=
    Equals,
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone)]
pub enum PeriodType {
    Between,
    NotBetween,
    Yesterday,
    Today,
    Tomorrow,
    Last7Days,
    Next7Days,
    LastWeek,
    ThisWeek,
    NextWeek,
    LastMonth,
    ThisMonth,
    NextMonth,
    LastYear,
    ThisYear,
    NextYear,
}

// These are the threshold definitions for icon set and color scale conditional formatting.
#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone)]
pub enum Cfvo {
    Min,
    Max,
    Number(f64),
    Percent(f64),
    Percentile(f64),
    Formula(String),
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone)]
pub enum Icon {
    ArrowUp,
    ArrowRight,
    ArrowDown,
    ArrowAngleUp,
    ArrowAngleDown,
    Circle,
    TriangleUp,
    TriangleDown,
    TriangleUpFilled,
    TriangleDownFilled,
    FlatRectangle,
    Blank,
    Rhombus,
    Flag,
    Check,
    Cross,
    Exclamation,
    Star,
    Heart,
    ThumbsUp,
    ThumbsDown,
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone, Default)]
pub enum DataBarAxis {
    #[default]
    Automatic,
    Middle,
    None,
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone, Default)]
pub enum DataBarDirection {
    #[default]
    Context,
    LeftToRight,
    RightToLeft,
}

/// The attributes of an Excel 2010 data bar (`x14:dataBar`) beyond the 2007 ones.
/// Absent colours are `None` so that a file is written back as it was read.
#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone)]
pub struct DataBarX14 {
    pub min_length: u32,
    pub max_length: u32,
    pub border: bool,
    pub border_color: Option<Color>,
    pub negative_fill: Option<Color>,
    pub negative_border_color: Option<Color>,
    pub negative_same_as_positive: bool,
    pub negative_border_same_as_positive: bool,
    pub axis: DataBarAxis,
    pub axis_color: Option<Color>,
    pub direction: DataBarDirection,
}

impl Default for DataBarX14 {
    fn default() -> Self {
        DataBarX14 {
            min_length: 0,
            max_length: 100,
            border: false,
            border_color: None,
            negative_fill: None,
            negative_border_color: None,
            negative_same_as_positive: false,
            negative_border_same_as_positive: true,
            axis: DataBarAxis::Automatic,
            axis_color: None,
            direction: DataBarDirection::Context,
        }
    }
}

/// What a data bar carries beyond its colours and thresholds. `x14` is `None` for a
/// bar from Excel 2007, which Excel draws between `min_length` and `max_length`
/// percent of the cell (10 and 90 when the attributes are absent).
#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone, Default)]
pub struct DataBarFormat {
    pub min_length: Option<u32>,
    pub max_length: Option<u32>,
    pub x14: Option<DataBarX14>,
}

/// What an icon set carries beyond its thresholds: its Excel name, whether it is
/// reversed, the `percent` attribute, and for a custom set (`x14:cfIcon`) the
/// Excel set and icon number chosen for each point. `custom_icons` pairs are
/// `("NoIcons", -1)` for a point with no icon.
#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone, Default)]
pub struct IconSetFormat {
    pub set: Option<String>,
    pub reverse: bool,
    pub percent: Option<bool>,
    pub custom_icons: Option<Vec<(String, i32)>>,
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone)]
pub struct ColorScaleThreshold {
    pub cfvo: Cfvo,
    pub color: Color,
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone)]
pub struct IconThreshold {
    pub icon: Icon,
    pub cfvo: Cfvo,
    pub color: Color,
    // If true, the threshold is "strict":
    // the icon applies only if the value is strictly greater than (for ">=" operator) the threshold value.
    pub is_strict: bool,
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone)]
#[serde(tag = "type")]
pub enum CfRule {
    ColorScale {
        thresholds: Vec<ColorScaleThreshold>,
    },
    CellIs {
        operator: ValueOperator,
        formula: String,
        // Only present for Between and NotBetween operators
        formula2: Option<String>,
        dxf_id: u32,
        stop_if_true: bool,
    },
    Formula {
        formula: String,
        dxf_id: u32,
        stop_if_true: bool,
    },
    Text {
        operator: TextOperator,
        value: String,
        dxf_id: u32,
        stop_if_true: bool,
    },
    TimePeriod {
        time_period: PeriodType,
        date1: Option<String>,
        date2: Option<String>,
        dxf_id: u32,
        stop_if_true: bool,
    },
    DuplicateValues {
        dxf_id: u32,
        stop_if_true: bool,
    },
    UniqueValues {
        dxf_id: u32,
        stop_if_true: bool,
    },
    Blanks {
        dxf_id: u32,
        stop_if_true: bool,
    },
    NotBlanks {
        dxf_id: u32,
        stop_if_true: bool,
    },
    Errors {
        dxf_id: u32,
        stop_if_true: bool,
    },
    NoErrors {
        dxf_id: u32,
        stop_if_true: bool,
    },
    AboveAverage {
        dxf_id: u32,
        stop_if_true: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[bitcode(skip)]
        equal_average: bool,
        #[serde(default, skip_serializing_if = "is_zero_u32")]
        #[bitcode(skip)]
        std_dev: u32,
    },
    BelowAverage {
        dxf_id: u32,
        stop_if_true: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[bitcode(skip)]
        equal_average: bool,
        #[serde(default, skip_serializing_if = "is_zero_u32")]
        #[bitcode(skip)]
        std_dev: u32,
    },
    Top10 {
        rank: u32,
        percent: bool,
        dxf_id: u32,
        stop_if_true: bool,
    },
    Bottom10 {
        rank: u32,
        percent: bool,
        dxf_id: u32,
        stop_if_true: bool,
    },
    DataBar {
        // If Options are None, they default to Automatic:
        // min is Min(0, values in the range), max is Max(0, values in the range).
        min: Option<Cfvo>,
        max: Option<Cfvo>,
        positive_color: Color,
        negative_color: Color,
        is_gradient: bool,
        // missing:
        // has_border: bool,
        // border_color_positive: Color,
        // border_color_negative: Color,
        show_value: bool,
        #[serde(default, skip_serializing_if = "DataBarFormat::is_default")]
        #[bitcode(skip)]
        format: DataBarFormat,
    },
    IconSet {
        // The icon thresholds from highest to lowest value.
        // In a set with 5 icons, we have 4 thresholds:
        //  * the first applies to values >= threshold1,
        //  * the second applies to values >= threshold2 and < threshold1,
        //  * the third applies to values >= threshold3 and < threshold2,
        //  * the fourth applies to values >= threshold4 and < threshold3,
        //  * the fifth applies to values < threshold4.
        thresholds: Vec<IconThreshold>,
        show_value: bool,
        #[serde(default, skip_serializing_if = "IconSetFormat::is_default")]
        #[bitcode(skip)]
        format: IconSetFormat,
    },
    IconRating {
        // In a rating an icon is repeated `max` times, with `count` of them filled in.
        icon: Icon,
        color: Color,
        // thresholds from highest to lowest value. There are `max-1` thresholds.
        // (threshold, is_strict)
        thresholds: Vec<(Cfvo, bool)>,
        show_value: bool,
        #[serde(default, skip_serializing_if = "IconSetFormat::is_default")]
        #[bitcode(skip)]
        format: IconSetFormat,
    },
}

/// User-facing input type for creating or updating a CF rule.
/// Mirrors `CfRule` but dxf-based variants carry a `Dxf` format
/// instead of a `dxf_id` index.  Non-dxf variants (ColorScale, DataBar,
/// IconSet, IconRating) are identical to their `CfRule` counterparts.
#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
#[serde(tag = "type")]
pub enum CfRuleInput {
    ColorScale {
        thresholds: Vec<ColorScaleThreshold>,
    },
    CellIs {
        operator: ValueOperator,
        formula: String,
        formula2: Option<String>,
        format: Dxf,
        stop_if_true: bool,
    },
    Text {
        operator: TextOperator,
        value: String,
        format: Dxf,
        stop_if_true: bool,
    },
    Formula {
        formula: String,
        format: Dxf,
        stop_if_true: bool,
    },
    TimePeriod {
        time_period: PeriodType,
        date1: Option<String>,
        date2: Option<String>,
        format: Dxf,
        stop_if_true: bool,
    },
    DuplicateValues {
        format: Dxf,
        stop_if_true: bool,
    },
    UniqueValues {
        format: Dxf,
        stop_if_true: bool,
    },
    Blanks {
        format: Dxf,
        stop_if_true: bool,
    },
    NotBlanks {
        format: Dxf,
        stop_if_true: bool,
    },
    Errors {
        format: Dxf,
        stop_if_true: bool,
    },
    NoErrors {
        format: Dxf,
        stop_if_true: bool,
    },
    AboveAverage {
        format: Dxf,
        stop_if_true: bool,
        #[serde(default)]
        equal_average: bool,
        #[serde(default)]
        std_dev: u32,
    },
    BelowAverage {
        format: Dxf,
        stop_if_true: bool,
        #[serde(default)]
        equal_average: bool,
        #[serde(default)]
        std_dev: u32,
    },
    Top10 {
        rank: u32,
        percent: bool,
        format: Dxf,
        stop_if_true: bool,
    },
    Bottom10 {
        rank: u32,
        percent: bool,
        format: Dxf,
        stop_if_true: bool,
    },
    DataBar {
        min: Option<Cfvo>,
        max: Option<Cfvo>,
        positive_color: Color,
        negative_color: Color,
        is_gradient: bool,
        show_value: bool,
        #[serde(default)]
        format: DataBarFormat,
    },
    IconSet {
        thresholds: Vec<IconThreshold>,
        show_value: bool,
        #[serde(default)]
        format: IconSetFormat,
    },
    IconRating {
        icon: Icon,
        color: Color,
        thresholds: Vec<(Cfvo, bool)>,
        show_value: bool,
        #[serde(default)]
        format: IconSetFormat,
    },
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone)]
pub struct ConditionalFormatting {
    pub range: String,
    pub cf_rule: CfRule,
    pub priority: u32,
    /// Names the rule for as long as it lives in the sheet, whatever its position or
    /// priority. Empty for a rule read before ids existed; `Model` gives those one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[bitcode(skip)]
    pub id: String,
}

static NEXT_RULE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A name no other rule has had in this process or, because it starts from the
/// clock, in an earlier one.
pub fn fresh_rule_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos() as u64);
    let count = NEXT_RULE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{:x}{:03x}", nanos / 1000, count & 0xfff)
}

impl DataBarFormat {
    pub fn is_default(&self) -> bool {
        *self == DataBarFormat::default()
    }
}

impl IconSetFormat {
    pub fn is_default(&self) -> bool {
        *self == IconSetFormat::default()
    }
}

fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

/// A conditional formatting rule together with its storage `index` in the
/// worksheet's `conditional_formatting` vector.
///
/// `get_conditional_formatting_list` returns rules sorted by priority, which
/// loses the link to the storage index that the index-based mutators
/// (`get_dxf_for_conditional_formatting`, `update_conditional_formatting`,
/// `delete_conditional_formatting`, `raise`/`lower_conditional_formatting_priority`)
/// require. Carrying `index` here lets callers address a rule unambiguously
/// regardless of the display ordering. This type is transient (never persisted).
#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
pub struct ConditionalFormattingView {
    pub index: usize,
    pub id: String,
    pub range: String,
    pub cf_rule: CfRule,
    pub priority: u32,
}

// ---------------------------------------------------------------------------
// Evaluated CF result for a single cell (transient, not stored in Workbook).
// ---------------------------------------------------------------------------

/// The winning CF result for a cell, stored in Model::cf_cache after evaluate().
#[derive(Clone, Debug)]
pub(crate) enum CfCellResult {
    /// A dxf-based rule matched; dxf_id indexes into styles.dxfs.
    Dxf(u32),
    /// Color scale: the pre-computed interpolated fill color.
    ColorScale(Color),
    /// Data bar: proportion filled (0..1), colors, gradient flag, and show_value flag.
    DataBar {
        positive_color: Color,
        negative_color: Color,
        is_gradient: bool,
        value: f64,
        /// Proportion \[0,1\] at which the zero axis falls within the cell width.
        axis_position: f64,
        show_value: bool,
        negative: bool,
        x14: bool,
        border_color: Option<Color>,
        negative_border_color: Option<Color>,
        axis_color: Option<Color>,
        axis: DataBarAxis,
        direction: DataBarDirection,
    },
    /// Custom icon: icon name (Icon enum variant) and color.
    Icon {
        icon: Icon,
        color: Color,
        show_value: bool,
    },
    /// Rating: show `count` copies of `icon` out of `max` possible.
    Rating {
        icon: Icon,
        count: u32,
        max: u32,
        color: Color,
        show_value: bool,
    },
}

// ---------------------------------------------------------------------------
// Public output types returned by get_cell_style().
// ---------------------------------------------------------------------------

/// Icon set decoration for a cell.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct CfIcon {
    pub icon: Icon,
    pub color: Color,
    pub show_value: bool,
}

/// Data bar decoration for a cell.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct CfDataBar {
    pub positive_color: Color,
    pub negative_color: Color,
    pub is_gradient: bool,
    /// Proportion of the bar to fill, in \[0.0, 1.0\].
    pub value: f64,
    /// Proportion \[0,1\] at which the zero axis falls within the cell width.
    pub axis_position: f64,
    pub show_value: bool,
    /// Excel 2010 bars carry a border, an axis line and a direction; a 2007 bar does not.
    #[serde(default)]
    pub negative: bool,
    #[serde(default)]
    pub x14: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_color: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negative_border_color: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis_color: Option<Color>,
    #[serde(default)]
    pub axis: DataBarAxis,
    #[serde(default)]
    pub direction: DataBarDirection,
}

/// Rating decoration for a cell: show `count` copies of `icon` out of `max` possible.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct CfRating {
    /// Icon to show for each rating point (e.g. star, circle, etc.).
    pub icon: Icon,
    /// Number of filled icons to show (1..=max).
    pub count: u32,
    /// Maximum number of icons in the scale (3, 4, or 5).
    pub max: u32,
    pub color: Color,
    pub show_value: bool,
}

/// Returns the ordered (Icon, color) pairs for a named Excel icon-set preset,
/// ordered from lowest to highest value bucket.
/// `name` is the XLSX `iconSetType` attribute value (e.g. `"3TrafficLights2"`).
/// Returns `None` for unknown names.
pub fn icon_set_icons(name: &str) -> Option<Vec<(Icon, Color)>> {
    let s = |c: &'static str| Color::Rgb(c.to_string());
    match name {
        "3Arrows" => Some(vec![
            (Icon::ArrowDown, s("#e43400")),
            (Icon::ArrowRight, s("#ffeb84")),
            (Icon::ArrowUp, s("#84cb1f")),
        ]),
        "3ArrowsGray" => Some(vec![
            (Icon::ArrowDown, s("#808080")),
            (Icon::ArrowRight, s("#808080")),
            (Icon::ArrowUp, s("#808080")),
        ]),
        "4Arrows" => Some(vec![
            (Icon::ArrowDown, s("#e43400")),
            (Icon::ArrowAngleDown, s("#ffeb84")),
            (Icon::ArrowAngleUp, s("#ffeb84")),
            (Icon::ArrowUp, s("#84cb1f")),
        ]),
        "4ArrowsGray" => Some(vec![
            (Icon::ArrowDown, s("#808080")),
            (Icon::ArrowAngleDown, s("#808080")),
            (Icon::ArrowAngleUp, s("#808080")),
            (Icon::ArrowUp, s("#808080")),
        ]),
        "5Arrows" => Some(vec![
            (Icon::ArrowDown, s("#e43400")),
            (Icon::ArrowAngleDown, s("#ffeb84")),
            (Icon::ArrowRight, s("#ffeb84")),
            (Icon::ArrowAngleUp, s("#ffeb84")),
            (Icon::ArrowUp, s("#84cb1f")),
        ]),
        "5ArrowsGray" => Some(vec![
            (Icon::ArrowDown, s("#808080")),
            (Icon::ArrowAngleDown, s("#808080")),
            (Icon::ArrowRight, s("#808080")),
            (Icon::ArrowAngleUp, s("#808080")),
            (Icon::ArrowUp, s("#808080")),
        ]),
        "3Triangles" => Some(vec![
            (Icon::TriangleDown, s("#f8696b")),
            (Icon::FlatRectangle, s("#ffeb84")),
            (Icon::TriangleUp, s("#63be7b")),
        ]),
        "3TrafficLights1" | "3TrafficLights" | "3TrafficLights2" => Some(vec![
            (Icon::Circle, s("#f8696b")),
            (Icon::Circle, s("#ffeb84")),
            (Icon::Circle, s("#63be7b")),
        ]),
        "4TrafficLights" => Some(vec![
            (Icon::Circle, s("#000000")),
            (Icon::Circle, s("#f8696b")),
            (Icon::Circle, s("#ffeb84")),
            (Icon::Circle, s("#63be7b")),
        ]),
        "3Signs" => Some(vec![
            (Icon::Cross, s("#f8696b")),
            (Icon::TriangleUp, s("#ffeb84")),
            (Icon::Circle, s("#63be7b")),
        ]),
        "4RedToBlack" => Some(vec![
            (Icon::Circle, s("#000000")),
            (Icon::Circle, s("#808080")),
            (Icon::Circle, s("#f66f00")),
            (Icon::Circle, s("#e43400")),
        ]),
        "3Symbols" => Some(vec![
            (Icon::Cross, s("#f8696b")),
            (Icon::Exclamation, s("#ffeb84")),
            (Icon::Check, s("#63be7b")),
        ]),
        "3Symbols2" => Some(vec![
            (Icon::Cross, s("#f8696b")),
            (Icon::Exclamation, s("#ffeb84")),
            (Icon::Check, s("#63be7b")),
        ]),
        "3Flags" => Some(vec![
            (Icon::Flag, s("#f8696b")),
            (Icon::Flag, s("#ffeb84")),
            (Icon::Flag, s("#63be7b")),
        ]),
        _ => None,
    }
}

/// The full visual description of a cell, including any conditional formatting overlay.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ExtendedStyle {
    /// The final cell style (base style with any CF dxf/color-scale overlay applied).
    pub style: Style,
    /// Set when a icon-set rule applies to the cell.
    pub icon: Option<CfIcon>,
    /// Set when a data-bar rule applies to the cell.
    pub data_bar: Option<CfDataBar>,
    /// Set when a rating rule (IconSetRating3/4/5) applies to the cell.
    pub rating: Option<CfRating>,
}
