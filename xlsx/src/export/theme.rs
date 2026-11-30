use ironcalc_base::types::Theme;

use super::escape::escape_xml;

/// The typeface and PANOSE code of the fonts in IronCalc's own theme.
const APTOS_DISPLAY: (&str, &str) = ("Aptos Display", "020F0302020204030204");
const APTOS_NARROW: (&str, &str) = ("Aptos Narrow", "02110004020202020204");

fn color(theme: &Theme, slot: &str, hex: &str) -> String {
    let hex = hex.trim_start_matches('#');
    match theme.system_colors.get(slot) {
        Some(system) => format!(
            "<a:{slot}><a:sysClr val=\"{}\" lastClr=\"{hex}\"/></a:{slot}>",
            escape_xml(system)
        ),
        None => format!("<a:{slot}><a:srgbClr val=\"{hex}\"/></a:{slot}>"),
    }
}

fn latin(typeface: &str, (own, panose): (&str, &str)) -> String {
    if typeface == own {
        format!("<a:latin typeface=\"{own}\" panose=\"{panose}\"/>")
    } else {
        format!("<a:latin typeface=\"{}\"/>", escape_xml(typeface))
    }
}

pub(crate) fn get_theme_xml(theme: &Theme) -> String {
    let colors = [
        ("dk1", &theme.dk1),
        ("lt1", &theme.lt1),
        ("dk2", &theme.dk2),
        ("lt2", &theme.lt2),
        ("accent1", &theme.accent1),
        ("accent2", &theme.accent2),
        ("accent3", &theme.accent3),
        ("accent4", &theme.accent4),
        ("accent5", &theme.accent5),
        ("accent6", &theme.accent6),
        ("hlink", &theme.hlink),
        ("folHlink", &theme.fol_hlink),
    ]
    .map(|(slot, hex)| color(theme, slot, hex))
    .concat();
    format!(
        include_str!("theme1.xml"),
        name = theme.name,
        colors = colors,
        major_latin = latin(&theme.major_font, APTOS_DISPLAY),
        minor_latin = latin(&theme.minor_font, APTOS_NARROW)
    )
}
