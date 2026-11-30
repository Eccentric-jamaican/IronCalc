#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

const VALUES: [&str; 22] = [
    "1",
    "1.0000000000000002",
    "'1",
    "2",
    "abc",
    "ABC",
    "abcd",
    "TRUE",
    "FALSE",
    "=1/0",
    "=NA()",
    "",
    "0",
    "3",
    "x*y",
    "1/2/2020",
    "43832",
    "=\"\"",
    "-1",
    "a",
    "'2",
    "=1+0",
];

const CRITERIA: [&str; 26] = [
    "1",
    "'1",
    "'=1",
    "1.0000000000000002",
    "abc",
    "'=abc",
    "ab*",
    "a?c",
    "'<2",
    "'>=1",
    "'<>abc",
    "TRUE",
    "'true",
    "=1/0",
    "'#N/A",
    "",
    "'=",
    "0",
    "'1/2/2020",
    "'<>",
    "x~*y",
    "'43832",
    "-1",
    "'2",
    "=NA()",
    "FALSE",
];

#[test]
fn each_element_of_array_criteria_matches_the_same_criterion_alone() {
    let mut model = new_empty_model();
    let n = CRITERIA.len();
    for (row, value) in VALUES.iter().enumerate() {
        model._set(&format!("A{}", row + 1), value);
        let sum = match row {
            4 => "=1/0".to_owned(),
            6 => "text".to_owned(),
            _ => format!("{}", row * 3 + 1),
        };
        model._set(&format!("B{}", row + 1), &sum);
    }
    for (row, criterion) in CRITERIA.iter().enumerate() {
        model._set(&format!("C{}", row + 1), criterion);
        model._set(&format!("D{}", row + 1), CRITERIA[(row * 7 + 3) % n]);
    }
    let pairs = [
        ("COUNTIFS(A1:A22,{})", "E", "F"),
        ("COUNTIFS(A1:A22,{},B1:B22,\">3\")", "G", "H"),
        ("COUNTIFS(A:A,{})", "I", "J"),
        ("SUMIFS(B1:B22,A1:A22,{})", "K", "L"),
        ("SUMIFS(B:B,A:A,{})", "M", "N"),
        ("MAXIFS(B1:B22,A1:A22,{},B1:B22,\"<40\")", "O", "P"),
        ("AVERAGEIFS(B1:B22,A1:A22,{})", "Q", "R"),
        ("SUMIF(A1:A22,{},B1:B22)", "S", "T"),
        ("MINIFS(B:B,A:A,{})", "U", "V"),
    ];
    for (formula, array, single) in pairs {
        model._set(
            &format!("{array}1"),
            &format!("={}", formula.replace("{}", &format!("C1:C{n}"))),
        );
        for row in 1..=n {
            model._set(
                &format!("{single}{row}"),
                &format!("={}", formula.replace("{}", &format!("C{row}"))),
            );
        }
    }
    model._set("W1", &format!("=COUNTIFS(A1:A22,C1:C{n},A1:A22,D1:D{n})"));
    for row in 1..=n {
        model._set(
            &format!("X{row}"),
            &format!("=COUNTIFS(A1:A22,C{row},A1:A22,D{row})"),
        );
    }
    model.evaluate();
    for (formula, array, single) in pairs.iter().chain(&[("paired COUNTIFS", "W", "X")]) {
        for row in 1..=n {
            assert_eq!(
                model._get_text(&format!("{array}{row}")),
                model._get_text(&format!("{single}{row}")),
                "{formula} with criterion {:?}",
                CRITERIA[row - 1]
            );
        }
    }
}

#[test]
fn array_criteria_never_read_a_row_an_earlier_criterion_excluded() {
    let cases = [
        ("=COUNTIFS(A1:A2,{1;2},B1:B2,1)", "0"),
        ("=SUMIFS(C1:C2,A1:A2,{1;2},B1:B2,1)", "0"),
        ("=AVERAGEIFS(C1:C2,A1:A2,{1;2},B1:B2,1)", "#DIV/0!"),
        ("=MAXIFS(C1:C2,A1:A2,{1;2},B1:B2,1)", "0"),
        ("=MINIFS(C1:C2,A1:A2,{1;2},B1:B2,1)", "0"),
        ("=SUMIF(A1:A2,{1;2},B1:B2)", "0"),
        ("=COUNTIFS(A1:A2,0,C1:C2,{6;7},B1:B2,1)", "0"),
        ("=COUNTIFS(F1:F2,{1;2},E1:E2,{2;1},B1:B2,1)", "0"),
        ("=SUMIFS(C1:C2,F1:F2,{1;2},E1:E2,{2;1},B1:B2,1)", "0"),
    ];
    for (formula, expected) in cases {
        let mut model = new_empty_model();
        for (cell, input) in [
            ("A1", "0"),
            ("A2", "0"),
            ("B1", "=D1"),
            ("B2", "1"),
            ("C1", "5"),
            ("C2", "5"),
            ("E1", "1"),
            ("E2", "2"),
            ("F1", "1"),
            ("F2", "2"),
            ("D1", formula),
        ] {
            model._set(cell, input);
        }
        model.evaluate();
        assert_eq!(
            [
                model._get_text("D1"),
                model._get_text("D2"),
                model._get_text("B1")
            ],
            [expected, expected, expected],
            "{formula}"
        );
    }
}
