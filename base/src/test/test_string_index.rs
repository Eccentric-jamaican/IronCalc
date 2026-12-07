#![allow(clippy::unwrap_used)]

use std::hash::{BuildHasher, Hasher};

use crate::string_index::StringIndex;
use crate::test::util::new_empty_model;

#[derive(Clone, Default)]
struct OneHash;

struct Zero;

impl Hasher for Zero {
    fn finish(&self) -> u64 {
        0
    }

    fn write(&mut self, _bytes: &[u8]) {}
}

impl BuildHasher for OneHash {
    type Hasher = Zero;

    fn build_hasher(&self) -> Zero {
        Zero
    }
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn every_string_is_found_at_its_place_in_the_list() {
    let list = strings(&["apple", "pear", ""]);
    let index = StringIndex::new(&list);
    assert_eq!(index.get(&list, "apple"), Some(0));
    assert_eq!(index.get(&list, "pear"), Some(1));
    assert_eq!(index.get(&list, ""), Some(2));
    assert_eq!(index.get(&list, "plum"), None);
    assert_eq!(index.get(&list, "Apple"), None);
}

#[test]
fn of_two_equal_strings_in_the_list_the_later_is_found() {
    let list = strings(&["a", "b", "a"]);
    let index = StringIndex::new(&list);
    assert_eq!(index.get(&list, "a"), Some(2));
    assert_eq!(index.get(&list, "b"), Some(1));
}

#[test]
fn strings_whose_hashes_collide_are_each_found_at_their_own_place() {
    let mut list = strings(&["apple", "pear", "apple"]);
    let mut index = StringIndex::with_hasher(&list, OneHash);
    assert_eq!(index.get(&list, "apple"), Some(2));
    assert_eq!(index.get(&list, "pear"), Some(1));
    assert_eq!(index.get(&list, "plum"), None);

    list.push("plum".to_string());
    index.insert(&list, 3);
    assert_eq!(index.get(&list, "plum"), Some(3));
    assert_eq!(index.get(&list, "apple"), Some(2));
    assert_eq!(index.get(&list, "pear"), Some(1));

    list.push("pear".to_string());
    index.insert(&list, 4);
    assert_eq!(index.get(&list, "pear"), Some(4));
    assert_eq!(index.get(&list, "plum"), Some(3));
}

#[test]
fn a_place_past_the_end_of_the_list_is_never_found() {
    let list = strings(&["apple", "pear"]);
    let index = StringIndex::new(&list);
    assert_eq!(index.get(&list[..1], "pear"), None);
    assert_eq!(index.get(&list[..1], "apple"), Some(0));
}

#[test]
fn a_string_typed_again_reuses_its_place_in_the_list() {
    let mut model = new_empty_model();
    model.set_user_input(0, 1, 1, "apple".to_string()).unwrap();
    model.set_user_input(0, 2, 1, "pear".to_string()).unwrap();
    model.set_user_input(0, 3, 1, "apple".to_string()).unwrap();
    model.set_user_input(0, 4, 1, "pear".to_string()).unwrap();
    assert_eq!(model.workbook.shared_strings, strings(&["apple", "pear"]));
    assert_eq!(model.get_formatted_cell_value(0, 3, 1).unwrap(), "apple");
    assert_eq!(model.get_formatted_cell_value(0, 4, 1).unwrap(), "pear");
}
