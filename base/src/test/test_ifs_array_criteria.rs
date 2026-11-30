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

#[test]
fn an_element_stops_at_an_error_in_the_sum_range_where_its_walk_alone_stops() {
    let after_a_matched_error = [
        ("=SUMIFS(C1:C3,A1:A3,{\"x\";\"y\"},B1:B3,1)", "7"),
        ("=AVERAGEIFS(C1:C3,A1:A3,{\"x\";\"y\"},B1:B3,1)", "7"),
        ("=MAXIFS(C1:C3,A1:A3,{\"x\";\"y\"},B1:B3,1)", "7"),
        ("=MINIFS(C1:C3,A1:A3,{\"x\";\"y\"},B1:B3,1)", "7"),
    ];
    for (formula, second) in after_a_matched_error {
        let mut model = new_empty_model();
        for (cell, input) in [
            ("A1", "x"),
            ("B1", "1"),
            ("C1", "=1/0"),
            ("A2", "y"),
            ("B2", "1"),
            ("C2", "7"),
            ("A3", "x"),
            ("B3", "=D1"),
            ("C3", "5"),
            ("D1", formula),
        ] {
            model._set(cell, input);
        }
        model.evaluate();
        assert_eq!(
            [
                model._get_text("D1"),
                model._get_text("D2"),
                model._get_text("B3")
            ],
            ["#DIV/0!", second, "#DIV/0!"],
            "{formula}"
        );
    }

    let mut model = new_empty_model();
    for (cell, input) in [
        ("A1", "x"),
        ("A2", "y"),
        ("A3", "=D1"),
        ("C1", "=1/0"),
        ("C2", "=NA()"),
        ("C3", "5"),
        ("D1", "=SUMIF(A1:A3,{\"x\";\"y\"},C1:C3)"),
    ] {
        model._set(cell, input);
    }
    model.evaluate();
    assert_eq!(
        [
            model._get_text("D1"),
            model._get_text("D2"),
            model._get_text("A3")
        ],
        ["#DIV/0!", "#N/A", "#DIV/0!"]
    );
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

const SEEDED_VALUES: [&str; 12] = [
    "1", "2", "x", "y", "", "0", "=1/0", "=NA()", "=E1", "=E1+1", "=E1*2", "TRUE",
];

const SEEDED_CRITERIA: [&str; 10] = [
    "1", "2", "\"x\"", "\"y\"", "\"<2\"", "\"*\"", "\"<>\"", "\"\"", "TRUE", "\">=0\"",
];

fn circular(model: &crate::model::Model, rows: usize) -> bool {
    (1..=rows.max(6)).any(|row| {
        ["A", "B", "C", "E"]
            .iter()
            .any(|column| model._get_text(&format!("{column}{row}")) == "#CIRC!")
    })
}

#[test]
fn array_criteria_read_what_the_walks_of_their_elements_read() {
    let seeds: u64 = std::env::var("IRONCALC_FUZZ_SEEDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(300);
    for seed in 1..=seeds {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let rows = 1 + random.below(6);
        let mut inputs: Vec<(String, String)> = Vec::new();
        for row in 1..=rows {
            for column in ["A", "B", "C"] {
                let value = random.pick(&SEEDED_VALUES);
                if !value.is_empty() {
                    inputs.push((format!("{column}{row}"), value.to_owned()));
                }
            }
        }
        let elements = 1 + random.below(4);
        let first: Vec<&str> = (0..elements)
            .map(|_| random.pick(&SEEDED_CRITERIA))
            .collect();
        let second: Vec<&str> = (0..elements)
            .map(|_| random.pick(&SEEDED_CRITERIA))
            .collect();
        let scalar = random.pick(&SEEDED_CRITERIA);
        let whole = random.below(4) == 0;
        let (a, b, c) = if whole {
            ("A:A".to_owned(), "B:B".to_owned(), "C:C".to_owned())
        } else {
            (
                format!("A1:A{rows}"),
                format!("B1:B{rows}"),
                format!("C1:C{rows}"),
            )
        };
        let shapes = [
            "COUNTIFS(@a,@1)",
            "COUNTIFS(@a,@1,@b,@s)",
            "COUNTIFS(@a,@s,@b,@1)",
            "COUNTIFS(@a,@1,@b,@2)",
            "SUMIFS(@c,@a,@1)",
            "SUMIFS(@c,@a,@1,@b,@s)",
            "SUMIFS(@c,@a,@s,@b,@1)",
            "SUMIFS(@c,@a,@1,@b,@2)",
            "AVERAGEIFS(@c,@a,@1,@b,@s)",
            "MAXIFS(@c,@a,@1,@b,@2)",
            "MINIFS(@c,@b,@1,@a,@s)",
            "SUMIF(@a,@1,@c)",
        ];
        let shape = random.pick(&shapes);
        let formula = |one: &str, two: &str| {
            format!(
                "={}",
                shape
                    .replace("@a", &a)
                    .replace("@b", &b)
                    .replace("@c", &c)
                    .replace("@s", scalar)
                    .replace("@1", one)
                    .replace("@2", two)
            )
        };
        let array = formula(
            &format!("{{{}}}", first.join(";")),
            &format!("{{{}}}", second.join(";")),
        );
        let build = |anchor: &str| {
            let mut model = new_empty_model();
            for (cell, input) in &inputs {
                model._set(cell, input);
            }
            model._set("E1", anchor);
            model.evaluate();
            model
        };
        let together = build(&array);
        let alone: Vec<_> = (0..elements)
            .map(|place| build(&formula(first[place], second[place])))
            .collect();
        let any_alone_circular = alone.iter().any(|model| circular(model, rows));
        let context = format!("seed {seed}: E1 {array}, cells {inputs:?}");
        assert_eq!(
            circular(&together, rows),
            any_alone_circular,
            "{context}: circular together {:?}, alone {:?}",
            (1..=elements)
                .map(|row| together._get_text(&format!("E{row}")))
                .collect::<Vec<_>>(),
            alone
                .iter()
                .map(|model| model._get_text("E1"))
                .collect::<Vec<_>>()
        );
        if any_alone_circular {
            continue;
        }
        for (place, model) in alone.iter().enumerate() {
            assert_eq!(
                together._get_text(&format!("E{}", place + 1)),
                model._get_text("E1"),
                "{context}: element {}",
                place + 1
            );
        }
    }
}
