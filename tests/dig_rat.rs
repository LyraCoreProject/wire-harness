use wire_client::compare::compare;
use wire_client::trace::{GoldenTrace, RecordedField as Field, Trace};

const SCENARIO: &str = include_str!("../scenarios/loot_dig_rat.toml");

fn with_items(trace: &Trace, items: Vec<Field>) -> Trace {
    let mut copy = trace.clone();
    let packet = copy.packets.iter_mut().find(|p| p.opcode == 352).unwrap();
    packet.fields.insert("items".into(), Field::List(items));
    copy
}

fn item(entry: u64, display: u64, count: u64) -> Field {
    Field::Object(
        [
            ("entry", entry),
            ("display", display),
            ("count", count),
            ("slot", 0),
            ("slot_type", 0),
            ("random_property", 0),
            ("unknown", 0),
        ]
        .into_iter()
        .map(|(key, value)| (key.into(), Field::Unsigned(value)))
        .collect(),
    )
}

#[test]
fn dig_rat_checks_the_complete_drop_on_each_side() {
    let trace = Trace::parse(include_bytes!("../traces/loot_dig_rat.json")).unwrap();
    let first = item(5051, 7107, 1);
    let second = item(5052, 6705, 1);
    let golden = GoldenTrace::new(SCENARIO, trace.clone()).unwrap();
    for valid in [&first, &second] {
        let other = with_items(&trace, vec![valid.clone()]);
        assert!(compare(&golden, &other, &[]).unwrap().is_match());
        let reference = GoldenTrace::new(SCENARIO, other).unwrap();
        assert!(compare(&reference, &trace, &[]).unwrap().is_match());
    }
    for invalid in [
        vec![],
        vec![first, second],
        vec![item(5051, 6705, 1)],
        vec![item(5052, 7107, 1)],
        vec![item(5051, 7107, 2)],
        vec![item(5053, 7107, 1)],
    ] {
        let other = with_items(&trace, invalid);
        let reference = GoldenTrace::new(SCENARIO, other.clone()).unwrap();
        for (left, right) in [
            (&golden, &other),
            (&reference, &trace),
            (&reference, &other),
        ] {
            let result = compare(left, right, &[]).unwrap();
            assert!(!result.is_match());
            assert!(result.differences.iter().any(|d| d.rule == "dig_rat_drop"));
        }
    }
}
