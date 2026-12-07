use ironcalc_base::types::{
    Alignment, Border, BorderItem, Color, Fill, GradientKind, HorizontalAlignment,
    VerticalAlignment,
};

pub(crate) fn get_color_xml(color: &Color, name: &str) -> String {
    match color {
        Color::Rgb(s) => {
            let hex = s.trim_start_matches('#');
            format!("<{name} rgb=\"FF{hex}\"/>")
        }
        Color::Theme(idx, tint) => {
            if *tint == 0.0 {
                format!("<{name} theme=\"{idx}\"/>")
            } else {
                format!("<{name} theme=\"{idx}\" tint=\"{}\"/>", tint)
            }
        }
        Color::None => "".to_string(),
    }
}

pub(crate) fn get_alignment(alignment: &Alignment) -> String {
    let wrap_text = if alignment.wrap_text {
        " wrapText=\"1\""
    } else {
        ""
    };
    let horizontal = if alignment.horizontal != HorizontalAlignment::default() {
        format!(" horizontal=\"{}\"", alignment.horizontal)
    } else {
        "".to_string()
    };
    let vertical = if alignment.vertical != VerticalAlignment::default() {
        format!(" vertical=\"{}\"", alignment.vertical)
    } else {
        "".to_string()
    };
    let number = |name: &str, value: u32| {
        if value == 0 {
            String::new()
        } else {
            format!(" {name}=\"{value}\"")
        }
    };
    let indent = number("indent", alignment.indent);
    let rotation = number("textRotation", alignment.text_rotation);
    let reading_order = number("readingOrder", alignment.reading_order);
    let shrink = if alignment.shrink_to_fit {
        " shrinkToFit=\"1\""
    } else {
        ""
    };
    format!(
        "<alignment{wrap_text}{horizontal}{vertical}{indent}{rotation}{shrink}{reading_order}/>"
    )
}

fn get_border_xml_inner(border: &Option<BorderItem>, name: &str) -> String {
    if let Some(border_item) = border {
        let color = get_color_xml(&border_item.color, "color");
        return format!(
            "<{name} style=\"{}\">{color}</{name}>",
            border_item.style.excel_name()
        );
    }
    format!("<{name}/>")
}

pub(crate) fn get_border_xml(border: &Border) -> String {
    let left = get_border_xml_inner(&border.left, "left");
    let right = get_border_xml_inner(&border.right, "right");
    let top = get_border_xml_inner(&border.top, "top");
    let bottom = get_border_xml_inner(&border.bottom, "bottom");
    let diagonal = get_border_xml_inner(&border.diagonal, "diagonal");
    let up = if border.diagonal_up {
        " diagonalUp=\"1\""
    } else {
        ""
    };
    let down = if border.diagonal_down {
        " diagonalDown=\"1\""
    } else {
        ""
    };
    format!("<border{up}{down}>{left}{right}{top}{bottom}{diagonal}</border>")
}

pub(crate) fn get_fill_xml(fill: &Fill) -> String {
    if let Some(gradient) = &fill.gradient {
        let kind = match gradient.kind {
            GradientKind::Linear => String::new(),
            GradientKind::Path => " type=\"path\"".to_string(),
        };
        let number = |name: &str, value: f64| {
            if value == 0.0 {
                String::new()
            } else {
                format!(" {name}=\"{value}\"")
            }
        };
        let stops: String = gradient
            .stops
            .iter()
            .map(|stop| {
                format!(
                    "<stop position=\"{}\">{}</stop>",
                    stop.position,
                    get_color_xml(&stop.color, "color")
                )
            })
            .collect();
        return format!(
            "<fill><gradientFill{kind}{}{}{}{}{}>{stops}</gradientFill></fill>",
            number("degree", gradient.degree),
            number("left", gradient.left),
            number("right", gradient.right),
            number("top", gradient.top),
            number("bottom", gradient.bottom),
        );
    }
    if fill.color.is_some() {
        let fg_color = get_color_xml(&fill.color, "fgColor");
        let bg_color = if fill.bg_color.is_some() {
            get_color_xml(&fill.bg_color, "bgColor")
        } else {
            "<bgColor indexed=\"64\"/>".to_string()
        };
        format!(
            "<fill><patternFill patternType=\"{}\">{fg_color}{bg_color}</patternFill></fill>",
            fill.pattern.excel_name()
        )
    } else {
        "<fill><patternFill patternType=\"none\"/></fill>".to_string()
    }
}

pub(crate) fn get_dxf_fill_xml(fill: &Fill) -> String {
    let bg_color = get_color_xml(&fill.color, "bgColor");
    format!("<fill><patternFill>{bg_color}</patternFill></fill>")
}
