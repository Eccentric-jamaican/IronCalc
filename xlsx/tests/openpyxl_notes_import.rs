#![allow(clippy::unwrap_used)]

use ironcalc::import::load_from_xlsx;

#[test]
// openpyxl_notes.xlsx was saved by openpyxl 3.1.5 with two cell comments, the second
// of them empty. openpyxl points a sheet at its comments with a target that starts at
// the root of the package, which is valid (ECMA-376 Part 2, §9.3):
//
//   <Relationship Type=".../comments" Target="/xl/comments/comment1.xml" Id="comments" />
//
// and it writes the empty comment as `<text><t /></text>`. Before the fix the first made
// the whole file fail with `Zip Error: specified file not found in archive`, and the
// second would have panicked. The file must load, and both comments must be read.
fn test_openpyxl_comments_load() {
    let model = load_from_xlsx("tests/openpyxl_notes.xlsx", "en", "UTC", "en").unwrap();

    let comments = &model.workbook.worksheets[0].comments;
    let read: Vec<(&str, &str)> = comments
        .iter()
        .map(|c| (c.cell_ref.as_str(), c.text.as_str()))
        .collect();
    assert_eq!(read, [("B2", "Checked against the statement"), ("A3", "")]);

    assert_eq!(model.get_formatted_cell_value(0, 2, 1).unwrap(), "First");
    assert_eq!(model.get_formatted_cell_value(0, 2, 2).unwrap(), "1250.5");
}
