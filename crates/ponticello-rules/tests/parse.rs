use ponticello_rules::rule::{
    parse_lists, DateField, Limit, LimitUnit, NumberField, NumberOp, Pick, Rule, RuleError,
    SmartList, Unit,
};

fn one(rule: &str) -> String {
    format!(r#"[{{"id":"x","name":"X","rule":{rule}}}]"#)
}

fn bad(json: &str) -> String {
    match parse_lists(json) {
        Err(RuleError::Bad(m)) => m,
        other => panic!("expected Bad, got {other:?}"),
    }
}

#[test]
fn the_rotation_parses() {
    let json = r#"[{"id":"rot","name":"Rotation","onlyChecked":false,"rule":{"all":[{"number":{"field":"rating","op":"is","value":80}},{"inTheLast":{"field":"lastSkipped","count":3,"unit":"months","not":true}},{"inTheLast":{"field":"lastPlayed","count":1,"unit":"months","not":true}}]}}]"#;
    let lists: Vec<SmartList> = parse_lists(json).expect("parses");
    assert_eq!(
        lists[0].rule,
        Rule::All(vec![
            Rule::Number {
                field: NumberField::Rating,
                op: NumberOp::Is,
                value: 80,
            },
            Rule::InTheLast {
                field: DateField::LastSkipped,
                count: 3,
                unit: Unit::Months,
                not: true,
            },
            Rule::InTheLast {
                field: DateField::LastPlayed,
                count: 1,
                unit: Unit::Months,
                not: true,
            },
        ])
    );
}

#[test]
fn a_list_of_lists_parses() {
    let json = r#"[{"id":"any","name":"Any four","onlyChecked":true,"limit":{"amount":30000,"unit":"megabytes","pick":"highestRating"},"rule":{"any":[{"inPlaylist":{"id":"p1","not":false}},{"inPlaylist":{"id":"p2","not":false}},{"inPlaylist":{"id":"p3","not":false}},{"inPlaylist":{"id":"p4","not":false}}]}}]"#;
    let lists = parse_lists(json).expect("parses");
    let list = &lists[0];
    assert!(list.only_checked);
    assert_eq!(
        list.limit,
        Some(Limit {
            amount: 30000,
            unit: LimitUnit::Megabytes,
            pick: Pick::HighestRating,
        })
    );
    let ids = ["p1", "p2", "p3", "p4"]
        .iter()
        .map(|id| Rule::InPlaylist {
            id: id.to_string(),
            not: false,
        })
        .collect::<Vec<Rule>>();
    assert_eq!(list.rule, Rule::Any(ids));
}

#[test]
fn an_unknown_field_is_named() {
    let m = bad(&one(r#"{"number":{"field":"mood","op":"is","value":1}}"#));
    assert!(m.contains("mood"), "{m}");
}

#[test]
fn an_unknown_key_is_refused() {
    let json = r#"[{"id":"x","name":"X","lmit":{"amount":1,"unit":"songs","pick":"highestRating"},"rule":{"all":[{"flag":{"field":"favorite","value":true}}]}}]"#;
    bad(json);
}

#[test]
fn one_id_twice_is_refused() {
    let json = r#"[{"id":"pl-a","name":"A","rule":{"all":[{"flag":{"field":"favorite","value":true}}]}},{"id":"pl-a","name":"B","rule":{"all":[{"flag":{"field":"checked","value":true}}]}}]"#;
    let m = bad(json);
    assert!(m.contains("pl-a"), "{m}");
}

#[test]
fn an_empty_all_is_refused() {
    bad(&one(r#"{"all":[]}"#));
}

#[test]
fn a_limit_of_zero_is_refused() {
    let json = r#"[{"id":"x","name":"X","limit":{"amount":0,"unit":"songs","pick":"highestRating"},"rule":{"all":[{"flag":{"field":"favorite","value":true}}]}}]"#;
    bad(json);
}

#[test]
fn zero_days_is_refused() {
    bad(&one(
        r#"{"inTheLast":{"field":"lastPlayed","count":0,"unit":"days","not":false}}"#,
    ));
}
