#![allow(clippy::unwrap_used)]

use crate::{
    test::util::new_empty_model,
    types::{Comment, Link},
    UserModel,
};

fn note(cell: &str, text: &str) -> Comment {
    Comment {
        text: text.to_string(),
        author_name: "Ann".to_string(),
        author_id: None,
        cell_ref: cell.to_string(),
        ..Default::default()
    }
}

fn link(target: &str) -> Link {
    Link::External {
        target: target.to_string(),
        tooltip: None,
    }
}

fn notes_and_links() -> UserModel<'static> {
    let mut model = new_empty_model();
    let worksheet = &mut model.workbook.worksheets[0];
    worksheet.comments.push(note("B2", "first"));
    worksheet.comments.push(note("B3", "second"));
    worksheet.comments.push(note("E2", "outside"));
    worksheet
        .links
        .insert((2, 3), link("https://example.com/first"));
    worksheet
        .links
        .insert((2, 5), link("https://example.com/outside"));
    UserModel::from_model(model)
}

fn placed(model: &UserModel) -> String {
    let worksheet = &model.get_model().workbook.worksheets[0];
    let mut lines: Vec<String> = worksheet
        .comments
        .iter()
        .map(|c| format!("note {} {}", c.cell_ref, c.text))
        .collect();
    lines.extend(
        worksheet
            .links
            .iter()
            .map(|((row, column), link)| format!("link R{row}C{column} {link:?}")),
    );
    lines.sort();
    lines.join("\n")
}

// Sorting rows B2:C3 swaps them, so the notes and links of those cells swap
// with them; what lies outside the sorted columns stays where it was.
#[test]
fn sorted_rows_take_their_notes_and_links_and_undo_puts_them_back() {
    let mut model = notes_and_links();
    let before = placed(&model);
    model.move_row_anchors(0, 2, 3, &[(2, 3), (3, 2)]).unwrap();
    let sorted = placed(&model);
    assert_eq!(
        sorted,
        [
            "link R2C5 External { target: \"https://example.com/outside\", tooltip: None }",
            "link R3C3 External { target: \"https://example.com/first\", tooltip: None }",
            "note B2 second",
            "note B3 first",
            "note E2 outside",
        ]
        .join("\n")
    );
    model.undo().unwrap();
    assert_eq!(placed(&model), before);
    model.redo().unwrap();
    assert_eq!(placed(&model), sorted);
}

#[test]
fn sorted_rows_are_undone_from_their_diffs() {
    let mut model = notes_and_links();
    let before = placed(&model);
    model.move_row_anchors(0, 2, 3, &[(2, 3), (3, 2)]).unwrap();
    let change = model.flush_send_queue();
    let sorted = placed(&model);
    model
        .apply_external_diffs(&UserModel::invert_diffs(&change).unwrap())
        .unwrap();
    assert_eq!(placed(&model), before);
    model.apply_external_diffs(&change).unwrap();
    assert_eq!(placed(&model), sorted);
}
