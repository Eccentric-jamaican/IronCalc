#![allow(clippy::unwrap_used)]

use std::io::Cursor;

use ironcalc::export::save_xlsx_to_writer;
use ironcalc::import::load_from_xlsx_bytes;
use ironcalc_base::Model;

#[test]
fn an_author_name_with_markup_characters_is_written_as_text() {
    let mut model = Model::new_empty("props", "en", "UTC", "en").unwrap();
    model.workbook.metadata.creator = "Ada & Co <Lending> \"Main\"".to_string();
    model.workbook.metadata.created = "2026-01-02T03:04:05Z".to_string();
    let bytes = save_xlsx_to_writer(&model, Cursor::new(Vec::new()))
        .unwrap()
        .into_inner();
    let back = load_from_xlsx_bytes(&bytes, "props", "en", "UTC").unwrap();
    assert_eq!(back.metadata.creator, "Ada & Co <Lending> \"Main\"");
    assert_eq!(back.metadata.created, "2026-01-02T03:04:05Z");
}
